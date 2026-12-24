//! Writes small ZIM files, for the tests and the demo scenes (the app itself only reads).
//! Both directory layouts and all three ways a cluster is stored can be asked for, so the
//! reader is tested against each without large files in the repository.

use std::io::Write;

/// How the clusters of a written file are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pack {
    Stored,
    Zstd,
    Xz,
}

enum Body {
    Content(String, Vec<u8>),
    Redirect(u8, String),
}

struct Item {
    ns: u8,
    path: String,
    title: String,
    body: Body,
    front: bool,
}

pub struct Writer {
    items: Vec<Item>,
    main: Option<String>,
    /// The old layout: articles in `A`, pictures in `I`.
    pub old_ns: bool,
    pub pack: Pack,
    /// Blobs per cluster.
    pub per_cluster: usize,
}

impl Default for Writer {
    fn default() -> Self {
        Writer {
            items: Vec::new(),
            main: None,
            old_ns: false,
            pack: Pack::Zstd,
            per_cluster: 4,
        }
    }
}

impl Writer {
    pub fn new() -> Writer {
        Writer::default()
    }

    fn content_ns(&self, mime: &str) -> u8 {
        match (self.old_ns, mime.starts_with("text/html")) {
            (false, _) => b'C',
            (true, true) => b'A',
            (true, false) => b'I',
        }
    }

    /// An article at `path` (as links name it, without a namespace letter).
    pub fn article(&mut self, path: &str, title: &str, html: &str) -> &mut Self {
        let ns = self.content_ns("text/html");
        self.items.push(Item {
            ns,
            path: path.into(),
            title: title.into(),
            body: Body::Content("text/html".into(), html.as_bytes().to_vec()),
            front: true,
        });
        self
    }

    pub fn file(&mut self, path: &str, mime: &str, bytes: &[u8]) -> &mut Self {
        let ns = self.content_ns(mime);
        self.items.push(Item {
            ns,
            path: path.into(),
            title: String::new(),
            body: Body::Content(mime.into(), bytes.to_vec()),
            front: false,
        });
        self
    }

    pub fn redirect(&mut self, path: &str, title: &str, to: &str) -> &mut Self {
        let ns = self.content_ns("text/html");
        self.items.push(Item {
            ns,
            path: path.into(),
            title: title.into(),
            body: Body::Redirect(ns, to.into()),
            front: true,
        });
        self
    }

    pub fn meta(&mut self, name: &str, value: &str) -> &mut Self {
        self.items.push(Item {
            ns: b'M',
            path: name.into(),
            title: String::new(),
            body: Body::Content("text/plain".into(), value.as_bytes().to_vec()),
            front: false,
        });
        self
    }

    pub fn main_page(&mut self, path: &str) -> &mut Self {
        self.main = Some(path.into());
        self
    }

    pub fn write(&mut self, to: &std::path::Path) -> std::io::Result<()> {
        std::fs::write(to, self.bytes())
    }

    pub fn bytes(&mut self) -> Vec<u8> {
        let art = self.content_ns("text/html");
        let mut items = std::mem::take(&mut self.items);
        // The layout may have been chosen after the entries were added. In the old one
        // articles are in A and pictures in I (a page names them "../I/name").
        for i in items
            .iter_mut()
            .filter(|i| matches!(i.ns, b'A' | b'I' | b'C'))
        {
            let html = match &i.body {
                Body::Content(mime, _) => mime.starts_with("text/html"),
                Body::Redirect(..) => true,
            };
            i.ns = self.content_ns(if html { "text/html" } else { "" });
            if let Body::Redirect(ns, _) = &mut i.body {
                *ns = art;
            }
            if self.old_ns && !html {
                if let Some(rest) = i.path.strip_prefix("I/") {
                    i.path = rest.to_string();
                }
            }
        }
        // The listing of front articles needs the final order, so it is added (empty) first.
        if !self.old_ns {
            items.push(Item {
                ns: b'X',
                path: "listing/titleOrdered/v1".into(),
                title: String::new(),
                body: Body::Content("application/octet-stream+zimlisting".into(), Vec::new()),
                front: false,
            });
        }
        items.sort_by(|a, b| (a.ns, a.path.as_bytes()).cmp(&(b.ns, b.path.as_bytes())));
        items.dedup_by(|a, b| a.ns == b.ns && a.path == b.path);
        let key = |i: &Item| {
            (
                i.ns,
                if i.title.is_empty() {
                    i.path.clone().into_bytes()
                } else {
                    i.title.clone().into_bytes()
                },
            )
        };
        let mut by_title: Vec<u32> = (0..items.len() as u32).collect();
        by_title.sort_by_key(|i| key(&items[*i as usize]));
        if !self.old_ns {
            let listing: Vec<u8> = by_title
                .iter()
                .filter(|i| items[**i as usize].front)
                .flat_map(|i| i.to_le_bytes())
                .collect();
            let at = items.iter().position(|i| i.ns == b'X').unwrap();
            items[at].body = Body::Content("application/octet-stream+zimlisting".into(), listing);
        }
        let index_of = |ns: u8, path: &str| {
            items
                .iter()
                .position(|i| i.ns == ns && i.path == path)
                .map(|i| i as u32)
        };

        let mut mimes: Vec<String> = Vec::new();
        for i in &items {
            if let Body::Content(m, _) = &i.body {
                if !mimes.contains(m) {
                    mimes.push(m.clone());
                }
            }
        }
        // Clusters: the listing alone and stored (as real files have it), the rest packed.
        let mut clusters: Vec<(Pack, Vec<&[u8]>)> = Vec::new();
        let mut place: Vec<(u32, u32)> = vec![(0, 0); items.len()];
        for (n, i) in items.iter().enumerate() {
            let Body::Content(_, bytes) = &i.body else {
                continue;
            };
            let alone = i.ns == b'X';
            let open = clusters.last().is_some_and(|(p, blobs)| {
                !alone && *p == self.pack && blobs.len() < self.per_cluster.max(1)
            });
            if !open {
                clusters.push((if alone { Pack::Stored } else { self.pack }, Vec::new()));
            }
            let c = clusters.len() - 1;
            place[n] = (c as u32, clusters[c].1.len() as u32);
            clusters[c].1.push(bytes);
            if alone {
                // Nothing joins the listing's cluster.
                clusters.push((self.pack, Vec::new()));
            }
        }

        let mut dirents: Vec<Vec<u8>> = Vec::new();
        for (n, i) in items.iter().enumerate() {
            let mut d = Vec::new();
            match &i.body {
                Body::Content(m, _) => {
                    d.extend((mimes.iter().position(|x| x == m).unwrap() as u16).to_le_bytes());
                    d.extend([0, i.ns]);
                    d.extend(0u32.to_le_bytes());
                    d.extend(place[n].0.to_le_bytes());
                    d.extend(place[n].1.to_le_bytes());
                }
                Body::Redirect(ns, to) => {
                    d.extend(0xffffu16.to_le_bytes());
                    d.extend([0, i.ns]);
                    d.extend(0u32.to_le_bytes());
                    d.extend(index_of(*ns, to).unwrap_or(0).to_le_bytes());
                }
            }
            d.extend(i.path.as_bytes());
            d.push(0);
            d.extend(i.title.as_bytes());
            d.push(0);
            dirents.push(d);
        }

        let mut out = vec![0u8; 80];
        let mime_pos = out.len() as u64;
        for m in &mimes {
            out.extend(m.as_bytes());
            out.push(0);
        }
        out.push(0);
        let mut ptrs: Vec<u64> = Vec::new();
        for d in &dirents {
            ptrs.push(out.len() as u64);
            out.extend(d);
        }
        let path_ptr = out.len() as u64;
        ptrs.iter().for_each(|p| out.extend(p.to_le_bytes()));
        let title_ptr = out.len() as u64;
        by_title.iter().for_each(|i| out.extend(i.to_le_bytes()));
        let mut cptrs: Vec<u64> = Vec::new();
        for (pack, blobs) in &clusters {
            cptrs.push(out.len() as u64);
            let mut raw = Vec::new();
            let mut off = (blobs.len() as u32 + 1) * 4;
            for b in blobs {
                raw.extend(off.to_le_bytes());
                off += b.len() as u32;
            }
            raw.extend(off.to_le_bytes());
            blobs.iter().for_each(|b| raw.extend(*b));
            match pack {
                Pack::Stored => {
                    out.push(1);
                    out.extend(raw);
                }
                Pack::Zstd => {
                    out.push(5);
                    out.extend(ruzstd::encoding::compress_to_vec(
                        &raw[..],
                        ruzstd::encoding::CompressionLevel::Fastest,
                    ));
                }
                Pack::Xz => {
                    out.push(4);
                    let mut packed = Vec::new();
                    lzma_rs::xz_compress(&mut &raw[..], &mut packed).expect("xz");
                    out.extend(packed);
                }
            }
        }
        let cluster_ptr = out.len() as u64;
        cptrs.iter().for_each(|p| out.extend(p.to_le_bytes()));
        let checksum = out.len() as u64;
        out.extend([0u8; 16]);

        let main = self
            .main
            .as_deref()
            .and_then(|p| index_of(art, p))
            .unwrap_or(u32::MAX);
        let mut h = Vec::with_capacity(80);
        h.extend(0x044d_495au32.to_le_bytes());
        h.extend(6u16.to_le_bytes());
        h.extend((if self.old_ns { 0u16 } else { 1 }).to_le_bytes());
        h.extend([7u8; 16]);
        h.extend((items.len() as u32).to_le_bytes());
        h.extend((clusters.len() as u32).to_le_bytes());
        for v in [path_ptr, title_ptr, cluster_ptr, mime_pos] {
            h.extend(v.to_le_bytes());
        }
        h.extend(main.to_le_bytes());
        h.extend(u32::MAX.to_le_bytes());
        h.extend(checksum.to_le_bytes());
        (&mut out[..80]).write_all(&h).unwrap();
        self.items = items;
        out
    }
}
