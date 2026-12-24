use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::{parse_script, run_with, AppEnv};
use rosie_files::ui::FilesApp;
use std::fs;
use std::path::PathBuf;

struct Fx {
    _d: tempfile::TempDir,
    books: PathBuf,
    sd: PathBuf,
    sim: tempfile::TempDir,
}

/// books: sub/, a.epub, b.txt (listed in that order); sd: empty.
fn fx() -> Fx {
    let d = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(d.path()).unwrap();
    let (books, sd) = (base.join("books"), base.join("sd"));
    fs::create_dir_all(books.join("sub")).unwrap();
    fs::create_dir_all(&sd).unwrap();
    fs::write(books.join("a.epub"), "BOOK").unwrap();
    fs::write(books.join("b.txt"), "text").unwrap();
    Fx {
        _d: d,
        books,
        sd,
        sim: tempfile::tempdir().unwrap(),
    }
}

fn play(f: &Fx, script: &str) -> i32 {
    let (p, h) = headless_in(f.sim.path());
    h.borrow_mut().script = parse_script(script).unwrap();
    let sd = f.sd.clone();
    let app = FilesApp::new(
        f.books.clone(),
        Box::new(move || vec![("SD card".to_string(), sd.clone())]),
    );
    run_with(app, p, AppEnv::from_lookup(|_| None)).unwrap()
}

const ROOT0: &str = "tap 400 175\n";
const ROW1: &str = "400 333"; // second row of a listing
const ROW2: &str = "400 428";

#[test]
fn copy_to_the_sd_card_via_select_confirm_paste() {
    let f = fx();
    let script = format!(
        "{ROOT0}long {ROW1}\ntap 150 1143\ntap 60 152\ntap 400 337\ntap 412 1143\ntap 600 1120\nkey home\n"
    );
    assert_eq!(play(&f, &script), 0);
    assert_eq!(fs::read_to_string(f.sd.join("a.epub")).unwrap(), "BOOK");
    assert!(f.books.join("a.epub").exists(), "copy keeps the source");
}

#[test]
fn cut_paste_moves_and_delete_removes() {
    let f = fx();
    // select a.epub and b.txt, cut; SD card; paste; confirm
    let script = format!(
        "{ROOT0}long {ROW1}\ntap {ROW2}\ntap 412 1143\ntap 60 152\ntap 400 337\ntap 412 1143\ntap 600 1120\n"
    );
    play(&f, &script);
    assert!(f.sd.join("a.epub").exists() && f.sd.join("b.txt").exists());
    assert!(!f.books.join("a.epub").exists());
    // delete the folder "sub": select, Delete, confirm
    play(
        &f,
        &format!("{ROOT0}long 400 238\ntap 663 1143\ntap 600 1120\n"),
    );
    assert!(!f.books.join("sub").exists());
}

#[test]
fn cancel_on_confirm_changes_nothing() {
    let f = fx();
    play(
        &f,
        &format!("{ROOT0}long {ROW1}\ntap 663 1143\ntap 200 1120\n"),
    );
    assert!(f.books.join("a.epub").exists());
}

#[test]
fn new_folder_and_rename_with_the_keyboard() {
    let f = fx();
    // New folder: type "x" (z x c row), Create (enter key)
    play(
        &f,
        &format!("{ROOT0}tap 160 1143\ntap 208 1078\ntap 728 1155\n"),
    );
    assert!(f.books.join("x").is_dir());
    // Rename the selected first row (now "sub"): rename button is 3rd of 4; append "x"
    play(
        &f,
        &format!("{ROOT0}long 400 238\ntap 510 1143\ntap 208 1078\ntap 728 1155\n"),
    );
    assert!(f.books.join("subx").is_dir() && !f.books.join("sub").exists());
}

#[test]
fn open_in_rosie_writes_the_request_and_exits() {
    let f = fx();
    let data = tempfile::tempdir().unwrap();
    let (p, h) = headless_in(f.sim.path());
    h.borrow_mut().script = parse_script(&format!("{ROOT0}tap {ROW1}\ntap 412 330\n")).unwrap();
    let sd = f.sd.clone();
    let app = FilesApp::new(
        f.books.clone(),
        Box::new(move || vec![("SD card".to_string(), sd.clone())]),
    );
    let d = data.path().to_path_buf();
    let env = AppEnv::from_lookup(|k| (k == "ROSIE_APP_DATA").then(|| d.display().to_string()));
    assert_eq!(run_with(app, p, env).unwrap(), 0);
    let req = fs::read_to_string(data.path().join("request.toml")).unwrap();
    assert!(req.contains("open") && req.contains("a.epub"), "{req}");
}

#[test]
fn cannot_leave_the_root_with_back() {
    let f = fx();
    // Up from the root listing returns to the roots screen; Back key then does nothing.
    assert_eq!(play(&f, &format!("{ROOT0}key back\nkey back\n")), 0);
}
