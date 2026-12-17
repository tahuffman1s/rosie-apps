//! Runs every test program under a folder and prints one line each.
use inkboy::core::{model_for_test, GameBoy};
use std::path::{Path, PathBuf};

fn find(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            find(&p, out);
        } else if matches!(p.extension().and_then(|e| e.to_str()), Some("gb" | "gbc")) {
            out.push(p);
        }
    }
}

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).unwrap());
    let kind = std::env::args().nth(2).unwrap();
    let mut all = Vec::new();
    find(&dir, &mut all);
    all.sort();
    let (mut pass, mut n) = (0, 0);
    for p in all {
        let rom = std::fs::read(&p).unwrap();
        let name = p.strip_prefix(&dir).unwrap().display().to_string();
        // The file name may say which console the program is written for.
        let made = match model_for_test(&name) {
            Some(model) => GameBoy::with_model(rom, None, model),
            None => GameBoy::new(rom, None),
        };
        let Ok(mut gb) = made else {
            println!("SKIP {name}");
            continue;
        };
        gb.listen_serial();
        let ok = match kind.as_str() {
            "fib" => match gb.run_to_marker(7200) {
                Some([3, 5, 8, 13, 21, 34]) => "PASS".to_string(),
                Some(r) => format!("FAIL {r:02x?}"),
                None => "TIME".to_string(),
            },
            "micro" => {
                for _ in 0..4 {
                    gb.run_frame(false);
                }
                match gb.peek(0xFF82) {
                    1 => "PASS".to_string(),
                    0xFF => format!(
                        "FAIL got {:02x} want {:02x}",
                        gb.peek(0xFF80),
                        gb.peek(0xFF81)
                    ),
                    v => format!("???? {v:02x}"),
                }
            }
            _ => {
                let mut v = "TIME".to_string();
                for _ in 0..7200 {
                    gb.run_frame(false);
                    let mut text = String::from_utf8_lossy(gb.serial()).to_string();
                    if gb.peek(0xA001) == 0xDE
                        && gb.peek(0xA002) == 0xB0
                        && gb.peek(0xA003) == 0x61
                        && gb.peek(0xA000) != 0x80
                    {
                        text = (0xA004..0xC000)
                            .map(|a| gb.peek(a))
                            .take_while(|b| *b != 0)
                            .map(|b| b as char)
                            .collect();
                    }
                    if text.contains("Passed") {
                        v = "PASS".into();
                        break;
                    }
                    if text.contains("Failed") {
                        v = format!("FAIL {}", text.trim().replace('\n', " | "));
                        break;
                    }
                }
                v
            }
        };
        n += 1;
        if ok == "PASS" {
            pass += 1;
        }
        println!("{} {name}", ok);
    }
    println!("== {pass}/{n}");
}
