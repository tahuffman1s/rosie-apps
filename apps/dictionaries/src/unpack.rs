//! Turns a downloaded archive into a StarDict dictionary the reader can open: `<base>.ifo`,
//! `<base>.idx` (plain), `<base>.dict` (plain: the reader cannot yet read dictzip), an optional `<base>.syn` and the
//! licence files. Streams everything: the archive is never held in memory and a
//! `.dict.dz` is gunzipped on the fly, never written to disk as an archive copy. Input is untrusted.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use flate2::{Compress, Compression, Crc, FlushCompress, Status};

use crate::archive::{deb_data, each_tar_file, gz_reader, xz_reader, ArchiveError, Limits};
use crate::catalog::Format;

/// What `unpack` produced.
#[derive(Debug, Clone)]
pub struct Unpacked {
    pub ifo: PathBuf,
    pub docs: Vec<PathBuf>,
    /// Total bytes written in the output directory.
    pub bytes: u64,
    pub words: u32,
}

#[derive(Debug)]
pub enum UnpackError {
    Archive(ArchiveError),
    Io(String),
    NoSpace,
    NoDictionary,
    Many,
    Corrupt(String),
    Cancelled,
}

impl UnpackError {
    /// A short sentence for the user.
    pub fn message(&self) -> String {
        match self {
            UnpackError::Archive(ArchiveError::Unsafe(_)) => {
                "The download contains unsafe file names.".into()
            }
            UnpackError::Archive(ArchiveError::TooLarge) => {
                "The download is too large to install.".into()
            }
            UnpackError::Archive(ArchiveError::Corrupt(_)) => {
                "The download is damaged or in an unsupported format.".into()
            }
            UnpackError::Archive(ArchiveError::Io(e)) if is_nospace(e) => {
                UnpackError::NoSpace.message()
            }
            UnpackError::Archive(ArchiveError::Io(_)) => "The download could not be read.".into(),
            UnpackError::Archive(ArchiveError::Cancelled) | UnpackError::Cancelled => {
                "Cancelled.".into()
            }
            UnpackError::Io(e) => format!("Could not write the dictionary: {e}"),
            UnpackError::NoSpace => "Not enough free space on the reader.".into(),
            UnpackError::NoDictionary => "No dictionary was found in the download.".into(),
            UnpackError::Many => {
                "The download holds several dictionaries; only one can be installed at a time."
                    .into()
            }
            UnpackError::Corrupt(e) => format!("The dictionary data is damaged: {e}"),
        }
    }
}

impl std::fmt::Display for UnpackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UnpackError::Archive(e) => write!(f, "{e}"),
            other => write!(f, "{}", other.message()),
        }
    }
}

impl std::error::Error for UnpackError {}

impl From<ArchiveError> for UnpackError {
    fn from(e: ArchiveError) -> UnpackError {
        match e {
            ArchiveError::Cancelled => UnpackError::Cancelled,
            ArchiveError::Io(e) if is_nospace(&e) => UnpackError::NoSpace,
            e => UnpackError::Archive(e),
        }
    }
}

fn is_nospace(e: &io::Error) -> bool {
    e.raw_os_error() == Some(libc::ENOSPC) || e.kind() == io::ErrorKind::StorageFull
}

/// A failed write (or other output-side operation).
fn wio(e: io::Error) -> UnpackError {
    if is_nospace(&e) {
        UnpackError::NoSpace
    } else {
        UnpackError::Io(e.to_string())
    }
}

/// A failed read of archive data.
fn rio(e: io::Error) -> UnpackError {
    ArchiveError::from(e).into()
}

fn corrupt(m: &str) -> UnpackError {
    UnpackError::Corrupt(m.to_string())
}

const DOC_MAX: u64 = 1 << 20;
const IFO_MAX: u64 = 64 << 10;

/// Compares like StarDict sorts its index: `g_ascii_strcasecmp`, then bytewise.
pub fn stardict_cmp(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    let la = a.iter().map(|c| c.to_ascii_lowercase());
    let lb = b.iter().map(|c| c.to_ascii_lowercase());
    la.cmp(lb).then_with(|| a.cmp(b))
}

/// Copies at most `limit` bytes (more is `TooLarge`), checking `cancel` between blocks.
fn copy_limited(
    src: &mut dyn Read,
    dst: &mut dyn Write,
    limit: u64,
    cancel: &AtomicBool,
) -> Result<u64, UnpackError> {
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(UnpackError::Cancelled);
        }
        let n = match src.read(&mut buf) {
            Ok(0) => return Ok(total),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(rio(e)),
        };
        total += n as u64;
        if total > limit {
            return Err(ArchiveError::TooLarge.into());
        }
        dst.write_all(&buf[..n]).map_err(wio)?;
    }
}

fn create(p: &Path) -> Result<BufWriter<File>, UnpackError> {
    Ok(BufWriter::with_capacity(
        64 * 1024,
        File::create(p).map_err(wio)?,
    ))
}

fn finish(mut w: BufWriter<File>) -> Result<(), UnpackError> {
    w.flush().map_err(wio)
}

// ---------------------------------------------------------------------------------------
// dictzip

/// Uncompressed bytes per dictzip chunk (what `dictzip` uses: the compressed chunk then
/// always fits 16 bits, also for incompressible data).
const CHLEN: usize = 58315;
/// How many chunk sizes fit the 16-bit extra-field length.
const MAX_CHUNKS: u64 = (65535 - 4 - 6) / 2;

/// Writes `size` bytes from `src` as a dictzip file (gzip with a random-access chunk table,
/// as `dictzip` does it). Returns the bytes written.
pub fn dictzip_write(
    src: &mut dyn Read,
    size: u64,
    out: &Path,
    cancel: &AtomicBool,
) -> Result<u64, UnpackError> {
    let chunks = size.div_ceil(CHLEN as u64).max(1);
    if chunks > MAX_CHUNKS {
        return Err(corrupt("too large to compress as dictzip"));
    }
    let n = chunks as usize;
    let mut w = create(out)?;
    let ra_len = 6 + 2 * n;
    let mut head = vec![0x1f, 0x8b, 8, 4, 0, 0, 0, 0, 0, 3];
    head.extend_from_slice(&((ra_len + 4) as u16).to_le_bytes());
    head.extend_from_slice(b"RA");
    head.extend_from_slice(&(ra_len as u16).to_le_bytes());
    head.extend_from_slice(&1u16.to_le_bytes());
    head.extend_from_slice(&(CHLEN as u16).to_le_bytes());
    head.extend_from_slice(&(n as u16).to_le_bytes());
    let table_at = head.len() as u64;
    head.resize(head.len() + 2 * n, 0);
    w.write_all(&head).map_err(wio)?;

    let mut comp = Compress::new(Compression::default(), false);
    let mut crc = Crc::new();
    let mut buf = vec![0u8; CHLEN];
    let mut out_buf: Vec<u8> = Vec::with_capacity(CHLEN + 8192);
    let mut sizes = Vec::with_capacity(n);
    let mut left = size;
    for i in 0..n {
        if cancel.load(Ordering::Relaxed) {
            return Err(UnpackError::Cancelled);
        }
        let want = left.min(CHLEN as u64) as usize;
        src.read_exact(&mut buf[..want]).map_err(rio)?;
        left -= want as u64;
        crc.update(&buf[..want]);
        deflate_chunk(&mut comp, &buf[..want], &mut out_buf, i + 1 == n)?;
        sizes.push(out_buf.len() as u16);
        w.write_all(&out_buf).map_err(wio)?;
    }
    w.write_all(&crc.sum().to_le_bytes()).map_err(wio)?;
    w.write_all(&(size as u32).to_le_bytes()).map_err(wio)?;
    let mut f = w.into_inner().map_err(|e| wio(e.into_error()))?;
    let len = f.stream_position().map_err(wio)?;
    f.seek(SeekFrom::Start(table_at)).map_err(wio)?;
    let mut table = Vec::with_capacity(2 * n);
    for s in sizes {
        table.extend_from_slice(&s.to_le_bytes());
    }
    f.write_all(&table).map_err(wio)?;
    f.flush().map_err(wio)?;
    Ok(len)
}

/// One chunk as raw deflate: `Z_FULL_FLUSH` (decodable on its own, the dictionary is reset)
/// or, for the last, `Z_FINISH`. `out` gets exactly this chunk's bytes.
fn deflate_chunk(
    c: &mut Compress,
    input: &[u8],
    out: &mut Vec<u8>,
    last: bool,
) -> Result<(), UnpackError> {
    out.clear();
    let mut rest = input;
    loop {
        let before = c.total_in();
        let flush = if last {
            FlushCompress::Finish
        } else {
            FlushCompress::Full
        };
        let st = c
            .compress_vec(rest, out, flush)
            .map_err(|e| UnpackError::Corrupt(e.to_string()))?;
        rest = &rest[(c.total_in() - before) as usize..];
        if out.len() > u16::MAX as usize || out.len() == out.capacity() {
            return Err(corrupt("a dictzip chunk did not fit 16 bits"));
        }
        if last {
            if st == Status::StreamEnd {
                return Ok(());
            }
        } else if rest.is_empty() {
            return Ok(());
        }
    }
}

/// Writes everything `src` yields (at most `limit` bytes) to `dest`; returns the length.
fn spool(
    src: &mut dyn Read,
    dest: &Path,
    limit: u64,
    cancel: &AtomicBool,
) -> Result<u64, UnpackError> {
    let mut w = create(dest)?;
    let n = copy_limited(src, &mut w, limit, cancel)?;
    finish(w)?;
    Ok(n)
}

/// Bytes still allowed for one more file.
fn room(limits: &Limits, written: u64) -> u64 {
    limits
        .max_total
        .saturating_sub(written)
        .min(limits.max_file)
}

// ---------------------------------------------------------------------------------------
// dictd

fn b64(s: &[u8]) -> Option<u64> {
    if s.is_empty() || s.len() > 11 {
        return None;
    }
    let mut v = 0u64;
    for &c in s {
        let d = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        v = (v << 6) | d as u64;
    }
    Some(v)
}

struct Ent {
    start: u32,
    len: u8,
    off: u64,
    size: u32,
}

/// Converts a dictd database (`index` lines `headword<TAB>offset<TAB>length`, base64 numbers,
/// and the `.dict.dz` they point into) into `<base>.ifo`, `<base>.idx` and a plain `<base>.dict`
/// in `out`. Returns the number of headwords.
pub fn dictd_to_stardict(
    index: &mut dyn BufRead,
    dict_dz: &Path,
    out: &Path,
    base: &str,
    bookname: &str,
) -> Result<u32, UnpackError> {
    dictd_convert(
        index,
        dict_dz,
        out,
        base,
        bookname,
        &Limits::default(),
        &AtomicBool::new(false),
    )
}

fn dictd_convert(
    index: &mut dyn BufRead,
    dict_dz: &Path,
    out: &Path,
    base: &str,
    bookname: &str,
    limits: &Limits,
    cancel: &AtomicBool,
) -> Result<u32, UnpackError> {
    const MAX_LINE: u64 = 64 * 1024;
    let mut words: Vec<u8> = Vec::new();
    let mut ents: Vec<Ent> = Vec::new();
    let mut line = Vec::new();
    let mut scratch = Vec::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(UnpackError::Cancelled);
        }
        line.clear();
        let n = (&mut *index)
            .take(MAX_LINE)
            .read_until(b'\n', &mut line)
            .map_err(rio)?;
        if n == 0 {
            break;
        }
        if line.last() != Some(&b'\n') && n as u64 == MAX_LINE {
            // Absurdly long line: drop the rest of it.
            loop {
                scratch.clear();
                let m = (&mut *index)
                    .take(MAX_LINE)
                    .read_until(b'\n', &mut scratch)
                    .map_err(rio)?;
                if m == 0 || scratch.last() == Some(&b'\n') {
                    break;
                }
            }
            continue;
        }
        while matches!(line.last(), Some(b'\n' | b'\r')) {
            line.pop();
        }
        let mut it = line.rsplitn(3, |&b| b == b'\t');
        let (Some(size_s), Some(off_s), Some(word)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        if word.is_empty()
            || word.len() > 255
            || word.contains(&0)
            || std::str::from_utf8(word).is_err()
        {
            continue;
        }
        if word.starts_with(b"00database") || word.starts_with(b"00-database") {
            continue;
        }
        let (Some(off), Some(size)) = (b64(off_s), b64(size_s)) else {
            continue;
        };
        let Ok(size) = u32::try_from(size) else {
            continue;
        };
        if words.len() > (1 << 30) || ents.len() > 20_000_000 {
            return Err(corrupt("the index is too large"));
        }
        ents.push(Ent {
            start: words.len() as u32,
            len: word.len() as u8,
            off,
            size,
        });
        words.extend_from_slice(word);
    }
    if ents.is_empty() {
        return Err(UnpackError::NoDictionary);
    }
    let word_of = |e: &Ent| &words[e.start as usize..e.start as usize + e.len as usize];
    ents.sort_by(|a, b| stardict_cmp(word_of(a), word_of(b)));
    let wide = ents.iter().any(|e| e.off > u32::MAX as u64);

    // The index offsets refer to the uncompressed data: gunzip the dictd data file.
    let dest = out.join(format!("{base}.dict"));
    {
        let f = File::open(dict_dz).map_err(wio)?;
        spool(&mut gz_reader(f), &dest, limits.max_file, cancel)?;
    }
    let _ = fs::remove_file(dict_dz);

    let mut w = create(&out.join(format!("{base}.idx")))?;
    let mut idx_bytes = 0u64;
    for e in &ents {
        let word = word_of(e);
        w.write_all(word).map_err(wio)?;
        w.write_all(&[0]).map_err(wio)?;
        if wide {
            w.write_all(&e.off.to_be_bytes()).map_err(wio)?;
        } else {
            w.write_all(&(e.off as u32).to_be_bytes()).map_err(wio)?;
        }
        w.write_all(&e.size.to_be_bytes()).map_err(wio)?;
        idx_bytes += word.len() as u64 + 1 + if wide { 8 } else { 4 } + 4;
    }
    finish(w)?;
    let name: String = bookname
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut ifo = format!(
        "StarDict's dict ifo file\nversion=2.4.2\nbookname={name}\nwordcount={}\nidxfilesize={idx_bytes}\nsametypesequence=m\n",
        ents.len()
    );
    if wide {
        ifo.push_str("idxoffsetbits=64\n");
    }
    fs::write(out.join(format!("{base}.ifo")), ifo).map_err(wio)?;
    Ok(ents.len() as u32)
}

// ---------------------------------------------------------------------------------------
// the archive walk

/// Counts the compressed bytes read from the archive file (the readers run on other threads,
/// so the count is shared).
struct CountRead<R> {
    inner: R,
    n: Arc<AtomicU64>,
}

impl<R: Read> Read for CountRead<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let k = self.inner.read(b)?;
        self.n.fetch_add(k as u64, Ordering::Relaxed);
        Ok(k)
    }
}

/// Reports progress from the thread that consumes the decompressed stream.
struct Ticker<'a> {
    inner: Box<dyn Read>,
    n: Arc<AtomicU64>,
    last: u64,
    progress: &'a mut dyn FnMut(u64),
}

impl Read for Ticker<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let k = self.inner.read(b)?;
        let c = self.n.load(Ordering::Relaxed);
        if c >= self.last + 256 * 1024 {
            self.last = c;
            (self.progress)(c);
        }
        Ok(k)
    }
}

type Handler<'a> = &'a mut dyn FnMut(&Path, u64, &mut dyn Read) -> Result<(), UnpackError>;

/// `each_tar_file` with a handler that speaks `UnpackError`.
fn walk(
    stream: &mut dyn Read,
    limits: &Limits,
    cancel: &AtomicBool,
    handler: Handler,
) -> Result<(), UnpackError> {
    let mut pending: Option<UnpackError> = None;
    let r = each_tar_file(
        stream,
        limits,
        cancel,
        &mut |p, s, r| match handler(p, s, r) {
            Ok(()) => Ok(()),
            Err(UnpackError::Archive(a)) => Err(a),
            Err(UnpackError::Cancelled) => Err(ArchiveError::Cancelled),
            Err(e) => {
                pending = Some(e);
                Err(ArchiveError::Corrupt("stopped".into()))
            }
        },
    );
    match r {
        Ok(()) => Ok(()),
        Err(a) => Err(pending.take().unwrap_or_else(|| a.into())),
    }
}

fn is_doc(lower: &str) -> bool {
    [
        "copying", "license", "licence", "readme", "authors", "notice",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
        || lower == "copyright"
}

/// Writes a licence/readme into `out` under `name`, or `name-2`, ... if taken.
fn write_doc(
    out: &Path,
    reserved: &[PathBuf],
    name: &str,
    r: &mut dyn Read,
    limits: &Limits,
    cancel: &AtomicBool,
) -> Result<PathBuf, UnpackError> {
    let mut path = out.join(name);
    let mut k = 2;
    while path.exists() || reserved.contains(&path) {
        path = out.join(format!("{name}-{k}"));
        k += 1;
    }
    let mut w = create(&path)?;
    copy_limited(r, &mut w, DOC_MAX.min(limits.max_file), cancel)?;
    finish(w)?;
    Ok(path)
}

struct Names {
    ifo: PathBuf,
    idx: PathBuf,
    dict: PathBuf,
    syn: PathBuf,
}

impl Names {
    fn new(out: &Path, base: &str) -> Names {
        Names {
            ifo: out.join(format!("{base}.ifo")),
            idx: out.join(format!("{base}.idx")),
            dict: out.join(format!("{base}.dict")),
            syn: out.join(format!("{base}.syn")),
        }
    }
    fn all(&self) -> Vec<PathBuf> {
        vec![
            self.ifo.clone(),
            self.idx.clone(),
            self.dict.clone(),
            self.syn.clone(),
        ]
    }
}

fn stardict_walk(
    stream: &mut dyn Read,
    out: &Path,
    base: &str,
    limits: &Limits,
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>, UnpackError> {
    let names = Names::new(out, base);
    let reserved = names.all();
    let (mut ifo, mut idx, mut dict, mut syn) = (false, false, false, false);
    let mut written = 0u64;
    let mut docs = Vec::new();
    walk(stream, limits, cancel, &mut |rel, size, r| {
        let Some(file) = rel.file_name() else {
            return Ok(());
        };
        let orig = file.to_string_lossy().into_owned();
        let lower = orig.to_lowercase();
        if lower.ends_with(".ifo") {
            if ifo {
                return Err(UnpackError::Many);
            }
            if size > IFO_MAX {
                return Err(corrupt("the .ifo file is too large"));
            }
            let mut w = create(&names.ifo)?;
            copy_limited(r, &mut w, IFO_MAX, cancel)?;
            finish(w)?;
            ifo = true;
        } else if lower.ends_with(".idx.gz") || lower.ends_with(".idx") {
            if idx {
                return Ok(());
            }
            written += if lower.ends_with(".gz") {
                spool(
                    &mut gz_reader(&mut *r),
                    &names.idx,
                    room(limits, written),
                    cancel,
                )?
            } else {
                spool(r, &names.idx, room(limits, written), cancel)?
            };
            idx = true;
        } else if lower.ends_with(".dict.dz") || lower.ends_with(".dict") {
            if dict {
                return Ok(());
            }
            let n = if lower.ends_with(".dz") {
                spool(
                    &mut gz_reader(&mut *r),
                    &names.dict,
                    room(limits, written),
                    cancel,
                )?
            } else {
                spool(r, &names.dict, room(limits, written), cancel)?
            };
            written += n;
            dict = true;
        } else if lower.ends_with(".syn.gz") || lower.ends_with(".syn") {
            if syn {
                return Ok(());
            }
            written += if lower.ends_with(".gz") {
                spool(
                    &mut gz_reader(&mut *r),
                    &names.syn,
                    room(limits, written),
                    cancel,
                )?
            } else {
                spool(r, &names.syn, room(limits, written), cancel)?
            };
            syn = true;
        } else if is_doc(&lower) && size > 0 && size <= DOC_MAX && orig.len() <= 200 {
            docs.push(write_doc(out, &reserved, &orig, r, limits, cancel)?);
        }
        Ok(())
    })?;
    if !(ifo && idx && dict) {
        return Err(UnpackError::NoDictionary);
    }
    Ok(docs)
}

fn dictd_walk(
    stream: &mut dyn Read,
    out: &Path,
    base: &str,
    bookname: &str,
    limits: &Limits,
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>, UnpackError> {
    let reserved = Names::new(out, base).all();
    let index_tmp = out.join(format!("{base}.index.tmp"));
    let dz_tmp = out.join(format!("{base}.dict.dz.tmp"));
    let (mut index_stem, mut dz_stem): (Option<String>, Option<String>) = (None, None);
    let mut docs = Vec::new();
    let r = walk(stream, limits, cancel, &mut |rel, size, r| {
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let p: Vec<&str> = parts.iter().map(|s| s.as_str()).collect();
        match p.as_slice() {
            ["usr", "share", "dictd", file] => {
                if let Some(stem) = file.strip_suffix(".index") {
                    if index_stem.is_some() {
                        return Err(UnpackError::Many);
                    }
                    let mut w = create(&index_tmp)?;
                    copy_limited(r, &mut w, limits.max_file, cancel)?;
                    finish(w)?;
                    index_stem = Some(stem.to_string());
                } else if let Some(stem) = file.strip_suffix(".dict.dz") {
                    if dz_stem.is_some() {
                        return Err(UnpackError::Many);
                    }
                    let mut w = create(&dz_tmp)?;
                    copy_limited(r, &mut w, limits.max_file, cancel)?;
                    finish(w)?;
                    dz_stem = Some(stem.to_string());
                }
            }
            ["usr", "share", "doc", _, "copyright"] if size > 0 && size <= DOC_MAX => {
                docs.push(write_doc(out, &reserved, "copyright", r, limits, cancel)?);
            }
            _ => {}
        }
        Ok(())
    });
    let result = r.and_then(|()| {
        if index_stem.is_none() || dz_stem.is_none() || index_stem != dz_stem {
            return Err(UnpackError::NoDictionary);
        }
        let mut idx = BufReader::new(File::open(&index_tmp).map_err(wio)?);
        dictd_convert(&mut idx, &dz_tmp, out, base, bookname, limits, cancel).map(|_| ())
    });
    let _ = fs::remove_file(&index_tmp);
    let _ = fs::remove_file(&dz_tmp);
    result?;
    Ok(docs)
}

/// Unpacks `archive` (of the given `format`) into the empty directory `out` as a StarDict
/// dictionary named `base`. `bookname` titles a dictd conversion. `progress` gets the number of
/// compressed archive bytes consumed (every ~256 KiB and once at the end).
#[allow(clippy::too_many_arguments)]
pub fn unpack(
    format: Format,
    archive: &Path,
    out: &Path,
    base: &str,
    bookname: Option<&str>,
    limits: &Limits,
    progress: &mut dyn FnMut(u64),
    cancel: &AtomicBool,
) -> Result<Unpacked, UnpackError> {
    let file = File::open(archive).map_err(|e| UnpackError::Archive(ArchiveError::Io(e)))?;
    let n = Arc::new(AtomicU64::new(0));
    let src = CountRead {
        inner: file,
        n: n.clone(),
    };
    let stream: Box<dyn Read> = match format {
        Format::StardictTarXz => Box::new(xz_reader(src)),
        Format::StardictTarGz => Box::new(gz_reader(src)),
        Format::DictdDeb => deb_data(src)?,
    };
    let mut ticker = Ticker {
        inner: stream,
        n: n.clone(),
        last: 0,
        progress,
    };
    let docs = match format {
        Format::DictdDeb => dictd_walk(
            &mut ticker,
            out,
            base,
            bookname.unwrap_or(base),
            limits,
            cancel,
        )?,
        _ => stardict_walk(&mut ticker, out, base, limits, cancel)?,
    };
    drop(ticker.inner);
    (ticker.progress)(n.load(Ordering::Relaxed));

    let ifo = out.join(format!("{base}.ifo"));
    let mut words = 0u32;
    if let Ok(text) = fs::read_to_string(&ifo) {
        for l in text.lines() {
            if let Some(v) = l.strip_prefix("wordcount=") {
                words = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut bytes = 0;
    for e in fs::read_dir(out).map_err(wio)?.flatten() {
        bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
    }
    Ok(Unpacked {
        ifo,
        docs,
        bytes,
        words,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::tests::{ar_of, gz, raw_entry, rng, tar_of, xz};
    use flate2::read::GzDecoder;
    use std::process::Command;

    /// Inflates one dictzip chunk on its own (raw deflate, sync-flush aware). Returns the data
    /// and whether the chunk ended with a final block.
    fn inflate_chunk(comp: &[u8]) -> (Vec<u8>, bool) {
        let mut d = flate2::Decompress::new(false);
        let mut out = Vec::with_capacity(CHLEN + 1024);
        let st = d
            .decompress_vec(comp, &mut out, flate2::FlushDecompress::Sync)
            .expect("chunk inflates");
        assert_eq!(d.total_in() as usize, comp.len(), "whole chunk consumed");
        (out, st == Status::StreamEnd)
    }

    fn lookup_text(ifo: &Path, word: &str) -> String {
        let d = rosie_dict::Dictionary::open(ifo).unwrap();
        let e = d.lookup(word).unwrap();
        assert_eq!(e.len(), 1, "{word}");
        e[0].text.clone()
    }

    fn no_cancel() -> AtomicBool {
        AtomicBool::new(false)
    }

    fn dz_bytes(data: &[u8]) -> Vec<u8> {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.dz");
        dictzip_write(&mut &data[..], data.len() as u64, &p, &no_cancel()).unwrap();
        fs::read(p).unwrap()
    }

    /// (idx, dict, words) for `n` entries w0000.. with ~100 byte definitions.
    fn make_dict(n: usize) -> (Vec<u8>, Vec<u8>, Vec<(String, String)>) {
        let (mut idx, mut dict, mut words) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..n {
            let w = format!("w{i:04}");
            let d = format!("definition of {w}: {}", "lorem ipsum dolor ".repeat(5));
            idx.extend_from_slice(w.as_bytes());
            idx.push(0);
            idx.extend_from_slice(&(dict.len() as u32).to_be_bytes());
            idx.extend_from_slice(&(d.len() as u32).to_be_bytes());
            dict.extend_from_slice(d.as_bytes());
            words.push((w, d));
        }
        (idx, dict, words)
    }

    fn ifo_text(name: &str, n: usize, idx_len: usize) -> Vec<u8> {
        format!("StarDict's dict ifo file\nversion=2.4.2\nbookname={name}\nwordcount={n}\nidxfilesize={idx_len}\nsametypesequence=m\n").into_bytes()
    }

    fn run(
        format: Format,
        archive: &Path,
        out: &Path,
        base: &str,
    ) -> Result<Unpacked, UnpackError> {
        unpack(
            format,
            archive,
            out,
            base,
            Some("Test Book"),
            &Limits::default(),
            &mut |_| {},
            &no_cancel(),
        )
    }

    fn listing(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    /// A scratch area: `arch` holds the archive, `out` is the empty output dir, and the parent
    /// must stay as it is.
    struct Area {
        _d: tempfile::TempDir,
        root: PathBuf,
    }
    impl Area {
        fn new() -> Area {
            let d = tempfile::tempdir().unwrap();
            let root = d.path().to_path_buf();
            fs::create_dir(root.join("out")).unwrap();
            fs::create_dir(root.join("arch")).unwrap();
            Area { _d: d, root }
        }
        fn out(&self) -> PathBuf {
            self.root.join("out")
        }
        fn archive(&self, bytes: &[u8]) -> PathBuf {
            let p = self.root.join("arch/a.bin");
            fs::write(&p, bytes).unwrap();
            p
        }
        fn untouched(&self) {
            assert_eq!(listing(&self.root), ["arch", "out"]);
        }
    }

    // ---- dictzip ----

    fn parse_dz(b: &[u8]) -> (usize, Vec<usize>) {
        assert_eq!(&b[..4], &[0x1f, 0x8b, 8, 4]);
        let xlen = u16::from_le_bytes([b[10], b[11]]) as usize;
        let ex = &b[12..12 + xlen];
        assert_eq!(&ex[..2], b"RA");
        let ralen = u16::from_le_bytes([ex[2], ex[3]]) as usize;
        assert_eq!(ralen + 4, xlen);
        let ra = &ex[4..];
        assert_eq!(u16::from_le_bytes([ra[0], ra[1]]), 1);
        let chlen = u16::from_le_bytes([ra[2], ra[3]]) as usize;
        let cnt = u16::from_le_bytes([ra[4], ra[5]]) as usize;
        let mut starts = vec![12 + xlen];
        for i in 0..cnt {
            let s = u16::from_le_bytes([ra[6 + 2 * i], ra[7 + 2 * i]]) as usize;
            starts.push(starts[i] + s);
        }
        // The trailer follows the last chunk.
        assert_eq!(*starts.last().unwrap() + 8, b.len());
        (chlen, starts)
    }

    #[test]
    fn dictzip_round_trips() {
        let comp = |n: usize| -> Vec<u8> {
            (0..n)
                .map(|i| b"the quick brown fox jumps over the lazy dog. "[(i * 7 / 3) % 45])
                .collect()
        };
        let sizes = [
            0,
            1,
            CHLEN - 1,
            CHLEN,
            CHLEN + 1,
            2 * CHLEN,
            3 * CHLEN + 17,
            700_000,
        ];
        for (kind, gen) in [
            ("compressible", &comp as &dyn Fn(usize) -> Vec<u8>),
            ("random", &|n| rng(n as u64 + 5, n)),
        ] {
            for &n in &sizes {
                let data = gen(n);
                let dz = dz_bytes(&data);
                // A valid gzip stream as a whole.
                let mut back = Vec::new();
                GzDecoder::new(&dz[..]).read_to_end(&mut back).unwrap();
                assert!(back == data, "{kind} {n}: gzip round trip");
                // Every chunk decodes alone, from its own offset, as rosie-dict reads it.
                let (chlen, starts) = parse_dz(&dz);
                assert_eq!(chlen, CHLEN);
                assert_eq!(starts.len() - 1, n.div_ceil(CHLEN).max(1));
                for c in 0..starts.len() - 1 {
                    let (raw, proper) = inflate_chunk(&dz[starts[c]..starts[c + 1]]);
                    // Only the last chunk is finished.
                    assert_eq!(
                        proper,
                        c + 1 == starts.len() - 1,
                        "{kind} {n}: chunk {c} end"
                    );
                    let from = (c * CHLEN).min(n);
                    let to = ((c + 1) * CHLEN).min(n);
                    assert!(raw == data[from..to], "{kind} {n}: chunk {c}");
                }
                if kind == "random" && n >= CHLEN {
                    let biggest = (0..starts.len() - 1)
                        .map(|c| starts[c + 1] - starts[c])
                        .max()
                        .unwrap();
                    assert!(biggest < 65535, "incompressible chunk {biggest}");
                }
            }
        }
    }

    #[test]
    fn dictzip_passes_gzip_t() {
        let Ok(st) = Command::new("gzip").arg("--version").output() else {
            return;
        };
        if !st.status.success() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let data = rng(9, 200_000);
        let mut data2 = data.clone();
        data2.extend(std::iter::repeat_n(b'a', 300_000));
        for (i, dat) in [data, data2, Vec::new()].iter().enumerate() {
            let p = d.path().join(format!("t{i}.dz"));
            dictzip_write(&mut &dat[..], dat.len() as u64, &p, &no_cancel()).unwrap();
            let o = Command::new("gzip").arg("-t").arg(&p).output().unwrap();
            assert!(
                o.status.success(),
                "gzip -t: {}",
                String::from_utf8_lossy(&o.stderr)
            );
            let o = Command::new("gzip").arg("-dc").arg(&p).output().unwrap();
            assert!(o.stdout == *dat);
        }
    }

    #[test]
    fn dictzip_short_source_and_too_large() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.dz");
        let r = dictzip_write(&mut &[1u8; 10][..], 100, &p, &no_cancel());
        assert!(
            matches!(r, Err(UnpackError::Archive(ArchiveError::Corrupt(_)))),
            "{r:?}"
        );
        // More chunks than the table can hold: refused before anything is read.
        let r = dictzip_write(
            &mut io::empty(),
            (MAX_CHUNKS + 1) * CHLEN as u64,
            &p,
            &no_cancel(),
        );
        assert!(matches!(r, Err(UnpackError::Corrupt(_))));
        let r = dictzip_write(&mut &[1u8; 10][..], 10, &p, &AtomicBool::new(true));
        assert!(matches!(r, Err(UnpackError::Cancelled)));
    }

    #[test]
    fn dictzip_no_space_maps() {
        if !Path::new("/dev/full").exists() {
            return;
        }
        let r = dictzip_write(
            &mut &[7u8; 1000][..],
            1000,
            Path::new("/dev/full"),
            &no_cancel(),
        );
        assert!(matches!(r, Err(UnpackError::NoSpace)), "{r:?}");
    }

    #[test]
    fn stardict_cmp_order() {
        use std::cmp::Ordering::*;
        assert_eq!(stardict_cmp(b"apple", b"Banana"), Less);
        assert_eq!(stardict_cmp(b"Apple", b"apple"), Less);
        assert_eq!(stardict_cmp(b"a", b"A"), Greater);
        assert_eq!(stardict_cmp(b"ab", b"a"), Greater);
        assert_eq!(stardict_cmp(b"x", b"x"), Equal);
        assert_eq!(stardict_cmp(b"Zed", b"apple"), Greater);
    }

    // ---- StarDict archives ----

    type Files = Vec<(String, Vec<u8>)>;
    fn stardict_files(n: usize) -> (Files, Vec<(String, String)>) {
        let (idx, dict, words) = make_dict(n);
        let files = vec![
            (
                "eng-foo/eng-foo.ifo".to_string(),
                ifo_text("Foo", n, idx.len()),
            ),
            ("eng-foo/eng-foo.idx.gz".to_string(), gz(&idx)),
            ("eng-foo/eng-foo.dict".to_string(), dict),
            ("eng-foo/README".to_string(), Vec::new()),
            ("eng-foo/COPYING".to_string(), b"GPL text".to_vec()),
            ("eng-foo/INSTALL".to_string(), b"ignore me".to_vec()),
            (
                "eng-foo/sub/COPYING".to_string(),
                b"second licence".to_vec(),
            ),
        ];
        (files, words)
    }

    fn as_refs(f: &[(String, Vec<u8>)]) -> Vec<(&str, &[u8])> {
        f.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect()
    }

    #[test]
    fn stardict_tar_xz_unpacks_and_opens() {
        let (files, words) = stardict_files(3000);
        let xzd = xz(&tar_of(&as_refs(&files)));
        let a = Area::new();
        let arch = a.archive(&xzd);
        let mut calls = Vec::new();
        let u = unpack(
            Format::StardictTarXz,
            &arch,
            &a.out(),
            "foo",
            None,
            &Limits::default(),
            &mut |d| calls.push(d),
            &no_cancel(),
        )
        .unwrap();
        assert_eq!(
            listing(&a.out()),
            ["COPYING", "COPYING-2", "foo.dict", "foo.idx", "foo.ifo"]
        );
        assert!(fs::read(a.out().join("foo.dict")).unwrap() == files[2].1);
        assert_eq!(u.words, 3000);
        assert_eq!(u.docs.len(), 2);
        assert_eq!(
            fs::read(a.out().join("COPYING-2")).unwrap(),
            b"second licence"
        );
        let total: u64 = listing(&a.out())
            .iter()
            .map(|n| fs::metadata(a.out().join(n)).unwrap().len())
            .sum();
        assert_eq!(u.bytes, total);
        assert_eq!(*calls.last().unwrap(), xzd.len() as u64);
        assert!(calls.windows(2).all(|w| w[0] <= w[1]));
        let d = rosie_dict::Dictionary::open(&u.ifo).unwrap();
        assert_eq!(d.word_count(), 3000);
        for i in [0, 1, 999, 1500, 2999] {
            assert_eq!(lookup_text(&u.ifo, &words[i].0), words[i].1.trim());
        }

        a.untouched();
    }

    #[test]
    fn stardict_tar_gz_with_dz_plain_gz_and_syn() {
        let (idx, dict, words) = make_dict(1500);
        let mut syn = b"zzz\0".to_vec();
        syn.extend_from_slice(&7u32.to_be_bytes());
        for plain_gz in [false, true] {
            let dz = if plain_gz { gz(&dict) } else { dz_bytes(&dict) };
            let files: Vec<(String, Vec<u8>)> = vec![
                ("d.dict.dz".into(), dz),
                ("d.syn.gz".into(), gz(&syn)),
                ("d.idx".into(), idx.clone()),
                ("d.ifo".into(), ifo_text("D", 1500, idx.len())),
                ("LICENSE.txt".into(), b"mit".to_vec()),
            ];
            let a = Area::new();
            let arch = a.archive(&gz(&tar_of(&as_refs(&files))));
            let u = run(Format::StardictTarGz, &arch, &a.out(), "d").unwrap();
            assert_eq!(
                listing(&a.out()),
                ["LICENSE.txt", "d.dict", "d.idx", "d.ifo", "d.syn"]
            );
            assert!(fs::read(a.out().join("d.dict")).unwrap() == dict);
            let d = rosie_dict::Dictionary::open(&u.ifo).unwrap();
            assert_eq!(d.word_count(), 1500);
            assert_eq!(fs::read(a.out().join("d.syn")).unwrap(), syn);
            assert_eq!(lookup_text(&u.ifo, "w1499"), words[1499].1.trim());
            assert_eq!(lookup_text(&u.ifo, "w0007"), words[7].1.trim());
            assert!(listing(&a.out())
                .iter()
                .all(|n| !n.ends_with(".plain") && !n.ends_with(".new")));
        }
    }

    #[test]
    fn two_dictionaries_is_many_and_missing_parts_is_none() {
        let (mut files, _) = stardict_files(10);
        files.push(("other/other.ifo".into(), ifo_text("O", 1, 1)));
        let a = Area::new();
        let arch = a.archive(&xz(&tar_of(&as_refs(&files))));
        assert!(matches!(
            run(Format::StardictTarXz, &arch, &a.out(), "foo"),
            Err(UnpackError::Many)
        ));

        let (mut files, _) = stardict_files(10);
        files.retain(|(n, _)| !n.ends_with(".dict"));
        let a = Area::new();
        let arch = a.archive(&xz(&tar_of(&as_refs(&files))));
        assert!(matches!(
            run(Format::StardictTarXz, &arch, &a.out(), "foo"),
            Err(UnpackError::NoDictionary)
        ));

        let a = Area::new();
        let arch = a.archive(&xz(&tar_of(&[("readme", b"just docs")])));
        assert!(matches!(
            run(Format::StardictTarXz, &arch, &a.out(), "foo"),
            Err(UnpackError::NoDictionary)
        ));
    }

    #[test]
    fn hostile_archives_write_nothing_outside() {
        let (files, _) = stardict_files(10);
        // Unsafe member names.
        for bad in ["../evil", "/etc/evil", "a/../../evil"] {
            let mut f = files.clone();
            f.push((bad.to_string(), b"x".to_vec()));
            let a = Area::new();
            let arch = a.archive(&gz(&tar_of(&as_refs(&f))));
            let r = run(Format::StardictTarGz, &arch, &a.out(), "foo");
            assert!(
                matches!(r, Err(UnpackError::Archive(ArchiveError::Unsafe(_)))),
                "{bad}: {r:?}"
            );
            a.untouched();
        }
        // A symlink named like the .ifo, a hard link, a device: skipped, never created.
        let mut b = tar::Builder::new(Vec::new());
        raw_entry(
            &mut b,
            "x/x.ifo",
            tar::EntryType::Symlink,
            Some("/etc/passwd"),
            b"",
        );
        raw_entry(
            &mut b,
            "x/x.idx",
            tar::EntryType::Link,
            Some("x/other"),
            b"",
        );
        raw_entry(&mut b, "x/x.dict", tar::EntryType::Char, None, b"");
        let a = Area::new();
        let arch = a.archive(&gz(&b.into_inner().unwrap()));
        let r = run(Format::StardictTarGz, &arch, &a.out(), "x");
        assert!(matches!(r, Err(UnpackError::NoDictionary)), "{r:?}");
        assert!(listing(&a.out()).is_empty());
        a.untouched();
        // Declared sizes and counts over the limits.
        let a = Area::new();
        let arch = a.archive(&gz(&tar_of(&as_refs(&files))));
        for lim in [
            Limits {
                max_file: 100,
                ..Limits::default()
            },
            Limits {
                max_total: 100,
                ..Limits::default()
            },
            Limits {
                max_entries: 3,
                ..Limits::default()
            },
        ] {
            let r = unpack(
                Format::StardictTarGz,
                &arch,
                &a.out(),
                "foo",
                None,
                &lim,
                &mut |_| {},
                &no_cancel(),
            );
            assert!(
                matches!(r, Err(UnpackError::Archive(ArchiveError::TooLarge))),
                "{r:?}"
            );
        }
        assert!(UnpackError::Archive(ArchiveError::TooLarge)
            .message()
            .contains("too large"));
    }

    #[test]
    fn damaged_archives_are_corrupt() {
        let (files, _) = stardict_files(3000);
        let tar = tar_of(&as_refs(&files));
        let good = xz(&tar);
        let a = Area::new();
        let arch = a.archive(&good[..good.len() / 2]);
        let r = run(Format::StardictTarXz, &arch, &a.out(), "foo");
        assert!(
            matches!(r, Err(UnpackError::Archive(ArchiveError::Corrupt(_)))),
            "truncated xz {r:?}"
        );
        let mut bad = good.clone();
        for b in &mut bad[300..340] {
            *b ^= 0xa5;
        }
        let arch = a.archive(&bad);
        let r = run(Format::StardictTarXz, &arch, &a.out(), "foo");
        assert!(
            matches!(r, Err(UnpackError::Archive(ArchiveError::Corrupt(_)))),
            "corrupt xz {r:?}"
        );
        let arch = a.archive(&gz(&tar[..tar.len() / 2]));
        let r = run(Format::StardictTarGz, &arch, &a.out(), "foo");
        assert!(
            matches!(r, Err(UnpackError::Archive(ArchiveError::Corrupt(_)))),
            "truncated tar {r:?}"
        );
        let arch = a.archive(b"this is not an archive");
        for f in [
            Format::StardictTarXz,
            Format::StardictTarGz,
            Format::DictdDeb,
        ] {
            assert!(run(f, &arch, &a.out(), "foo").is_err());
        }
        assert!(!UnpackError::Archive(ArchiveError::Corrupt("x".into()))
            .message()
            .is_empty());
    }

    #[test]
    fn cancel_midway() {
        let big = rng(11, 3_000_000);
        let ifo = ifo_text("Big", 1, 8);
        let tar = tar_of(&[
            ("b.ifo", &ifo),
            ("b.idx", b"a\0\0\0\0\0\0\0\0\x01"),
            ("b.dict", &big),
        ]);
        let a = Area::new();
        let arch = a.archive(&gz(&tar));
        let cancel = AtomicBool::new(false);
        let mut ticks = 0;
        let r = unpack(
            Format::StardictTarGz,
            &arch,
            &a.out(),
            "b",
            None,
            &Limits::default(),
            &mut |_| {
                ticks += 1;
                cancel.store(true, Ordering::Relaxed);
            },
            &cancel,
        );
        assert!(ticks >= 1);
        assert!(matches!(r, Err(UnpackError::Cancelled)), "{r:?}");
        assert!(UnpackError::Cancelled.message().contains("ancel"));
    }

    // ---- dictd .deb ----

    fn b64e(mut v: u64) -> String {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut d = Vec::new();
        loop {
            d.push(A[(v & 63) as usize]);
            v >>= 6;
            if v == 0 {
                break;
            }
        }
        d.reverse();
        String::from_utf8(d).unwrap()
    }

    fn dictd_deb(entries: &[(&str, &str)], pkg: &str, comp: &str) -> (Vec<u8>, Vec<u8>) {
        let (mut index, mut dict) = (String::new(), Vec::new());
        index.push_str(&format!("00-database-short\t{}\t{}\n", b64e(0), b64e(3)));
        for (w, d) in entries {
            index.push_str(&format!(
                "{w}\t{}\t{}\n",
                b64e(dict.len() as u64),
                b64e(d.len() as u64)
            ));
            dict.extend_from_slice(d.as_bytes());
        }
        index.push_str("00database-info\t0\t0\nbroken line without tabs\nbad\t!!!\t???\n");
        let dz = gz(&dict);
        let tar = tar_of(&[
            ("./usr/share/dictd/x.index", index.as_bytes()),
            ("./usr/share/dictd/x.dict.dz", &dz),
            (
                &format!("./usr/share/doc/{pkg}/copyright"),
                b"Licence: free",
            ),
            ("./usr/share/doc/other/changelog", b"nope"),
        ]);
        let data = if comp == "xz" { xz(&tar) } else { tar };
        let name = if comp == "xz" {
            "data.tar.xz"
        } else {
            "data.tar"
        };
        (
            ar_of(&[
                ("debian-binary", b"2.0\n"),
                (
                    "control.tar.xz",
                    &xz(&tar_of(&[("./control", b"Package: x\n")])),
                ),
                (name, &data),
            ]),
            dict,
        )
    }

    #[test]
    fn dictd_deb_converts_and_opens() {
        let entries = [
            ("house", "a building"),
            ("Apple", "a fruit"),
            ("banana", "yellow fruit"),
            ("apple", "lowercase apple"),
            ("Zebra", "striped"),
        ];
        for comp in ["xz", "plain"] {
            let (deb, _) = dictd_deb(&entries, "dict-x", comp);
            let a = Area::new();
            let arch = a.archive(&deb);
            let u = run(Format::DictdDeb, &arch, &a.out(), "devil").unwrap();
            assert_eq!(
                listing(&a.out()),
                ["copyright", "devil.dict", "devil.idx", "devil.ifo"]
            );
            assert_eq!(u.words, 5);
            assert_eq!(u.docs.len(), 1);
            let ifo = fs::read_to_string(&u.ifo).unwrap();
            assert!(
                ifo.contains("bookname=Test Book\n")
                    && ifo.contains("wordcount=5\n")
                    && ifo.contains("sametypesequence=m\n")
            );
            let idx = fs::read(a.out().join("devil.idx")).unwrap();
            assert!(ifo.contains(&format!("idxfilesize={}\n", idx.len())));
            // Mixed case order: case-insensitive, ties bytewise (uppercase first).
            let mut order = Vec::new();
            let mut p = 0;
            while p < idx.len() {
                let z = idx[p..].iter().position(|&b| b == 0).unwrap();
                order.push(String::from_utf8(idx[p..p + z].to_vec()).unwrap());
                p += z + 9;
            }
            assert_eq!(order, ["Apple", "apple", "banana", "house", "Zebra"]);
            let d = rosie_dict::Dictionary::open(&u.ifo).unwrap();
            assert_eq!(d.lookup("house").unwrap()[0].text, "a building");
            assert_eq!(d.lookup("zebra").unwrap()[0].text, "striped");
            assert!(d.lookup("00-database-short").unwrap().is_empty());
            a.untouched();
        }
    }

    #[test]
    fn dictd_deb_problems() {
        let (deb, _) = dictd_deb(&[("a", "b")], "p", "xz");
        // data.tar.zst
        let zst = ar_of(&[
            ("debian-binary", b"2.0\n"),
            ("data.tar.zst", b"\x28\xb5\x2f\xfd...."),
        ]);
        let a = Area::new();
        let r = run(Format::DictdDeb, &a.archive(&zst), &a.out(), "d");
        assert!(
            matches!(r, Err(UnpackError::Archive(ArchiveError::Corrupt(m))) if m == "unsupported package compression"),
            "zst"
        );
        // Truncated deb.
        let r = run(
            Format::DictdDeb,
            &a.archive(&deb[..deb.len() - 40]),
            &a.out(),
            "d",
        );
        assert!(
            matches!(r, Err(UnpackError::Archive(ArchiveError::Corrupt(_)))),
            "{r:?}"
        );
        // Two databases.
        let tar = tar_of(&[
            ("./usr/share/dictd/a.index", b"x\t0\t1\n"),
            ("./usr/share/dictd/b.index", b"x\t0\t1\n"),
        ]);
        let two = ar_of(&[("debian-binary", b"2.0\n"), ("data.tar.xz", &xz(&tar))]);
        let r = run(Format::DictdDeb, &a.archive(&two), &a.out(), "d");
        assert!(matches!(r, Err(UnpackError::Many)), "{r:?}");
        // No database at all.
        let tar = tar_of(&[("./usr/share/doc/p/copyright", b"c")]);
        let none = ar_of(&[("debian-binary", b"2.0\n"), ("data.tar.xz", &xz(&tar))]);
        let r = run(Format::DictdDeb, &a.archive(&none), &a.out(), "d");
        assert!(matches!(r, Err(UnpackError::NoDictionary)), "{r:?}");
        assert!(!a.out().join("d.index.tmp").exists() && !a.out().join("d.dict.dz.tmp").exists());
    }

    #[test]
    fn dictd_64bit_offsets_and_garbage_lines() {
        let d = tempfile::tempdir().unwrap();
        let dz = d.path().join("in.dz");
        fs::write(&dz, dz_bytes(b"hello")).unwrap();
        let index = format!(
            "big\t{}\t{}\nsmall\t{}\t{}\n\tAA\tAB\nno\ttab\n{}\tAA\tAB\nlong\t{}\tAB\n",
            b64e(5_000_000_000),
            b64e(5),
            b64e(0),
            b64e(5),
            "x".repeat(300),
            "A".repeat(20)
        );
        let mut r = io::Cursor::new(index.into_bytes());
        let n = dictd_to_stardict(&mut r, &dz, d.path(), "z", "Bk\nname").unwrap();
        assert_eq!(n, 2);
        let ifo = fs::read_to_string(d.path().join("z.ifo")).unwrap();
        assert!(ifo.contains("idxoffsetbits=64\n") && ifo.contains("bookname=Bk name\n"));
        let idx = fs::read(d.path().join("z.idx")).unwrap();
        assert_eq!(idx.len(), (3 + 1 + 8 + 4) + (5 + 1 + 8 + 4));
        assert_eq!(&idx[..3], b"big");
        assert_eq!(fs::read(d.path().join("z.dict")).unwrap(), b"hello");
        assert!(!dz.exists());
    }

    #[test]
    fn dictd_rejects_non_gzip_dict() {
        let d = tempfile::tempdir().unwrap();
        let dz = d.path().join("in.dz");
        fs::write(&dz, b"definitely not gzip data").unwrap();
        let mut r = io::Cursor::new(b"a\tA\tB\n".to_vec());
        assert!(matches!(
            dictd_to_stardict(&mut r, &dz, d.path(), "z", "n"),
            Err(UnpackError::Archive(ArchiveError::Corrupt(_)))
        ));
    }

    // ---- the real downloads ----

    #[test]
    #[ignore]
    fn real_samples() {
        let base = "/tmp/claude-1000/s/373520343660/scratchpad/dl";
        for (format, file, name, word) in [
            (Format::StardictTarXz, "fd1/a.tar.xz", "eng-swe", "house"),
            (Format::DictdDeb, "deb/devil.deb", "devil", "lawyer"),
        ] {
            let arch = Path::new(base).join(file);
            if !arch.exists() {
                eprintln!("{arch:?} missing, skipped");
                continue;
            }
            let d = tempfile::tempdir().unwrap();
            let t = std::time::Instant::now();
            let mut last = 0;
            let u = unpack(
                format,
                &arch,
                d.path(),
                name,
                Some(name),
                &Limits::default(),
                &mut |n| last = n,
                &no_cancel(),
            )
            .unwrap();
            let el = t.elapsed();
            eprintln!(
                "{name}: {:?} archive {} B (progress {last}), out {} B, {} words, {:?}",
                el,
                fs::metadata(&arch).unwrap().len(),
                u.bytes,
                u.words,
                listing(d.path())
            );
            for n in listing(d.path()) {
                eprintln!("   {n}: {}", fs::metadata(d.path().join(&n)).unwrap().len());
            }
            let dict = rosie_dict::Dictionary::open(&u.ifo).unwrap();
            let _ = dict;
            let text = lookup_text(&u.ifo, word);
            assert!(!text.is_empty(), "{word} not found");
            eprintln!(
                "   {word}: {}",
                text.chars()
                    .take(80)
                    .collect::<String>()
                    .replace('\n', " | ")
            );
        }
    }
}
