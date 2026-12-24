//! What is kept: the settings, the best run, and the run that is not over.

use std::path::Path;

use crate::pace::{QUICK_MS, SMOOTH_MS, STEADY_MS};
use crate::world::{Run, BOONS};

#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    /// How fast the foes are: 0 calm, 1 brisk, 2 fierce.
    pub pace: usize,
    pub steady: bool,
    /// The picture is looked at 60 times a second and sent at once.
    pub quick: bool,
    /// Blue noise in the place of the ordered pattern.
    pub blue: bool,
    /// A picture that stands still is shown once more in greys, which takes the quick
    /// mode's shadows away.
    pub clean: bool,
    pub best_score: u32,
    pub best_floor: u32,
    pub runs: u32,
    /// The run to go on with, as it was when its floor began.
    pub run: Option<Run>,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept {
            pace: 1,
            steady: false,
            quick: true,
            blue: false,
            clean: false,
            best_score: 0,
            best_floor: 0,
            runs: 0,
            run: None,
        }
    }
}

impl Kept {
    pub fn pace_name(&self) -> &'static str {
        ["CALM", "BRISK", "FIERCE"][self.pace.min(2)]
    }
    pub fn speed(&self) -> f32 {
        [0.72, 0.92, 1.15][self.pace.min(2)]
    }
    pub fn gap_ms(&self) -> u64 {
        if self.quick {
            QUICK_MS
        } else if self.steady {
            STEADY_MS
        } else {
            SMOOTH_MS
        }
    }
    pub fn motion_name(&self) -> &'static str {
        if self.quick {
            "QUICK"
        } else if self.steady {
            "STEADY"
        } else {
            "SMOOTH"
        }
    }
    /// The next way of the three: smooth, steady, quick.
    pub fn next_motion(&mut self) {
        (self.steady, self.quick) = match (self.steady, self.quick) {
            (false, false) => (true, false),
            (true, false) => (false, true),
            _ => (false, false),
        };
    }
    /// How often the picture is looked at (ms): 25 times a second, or 60.
    pub fn look_ms(&self) -> u64 {
        if self.quick {
            16
        } else {
            40
        }
    }

    pub fn text(&self) -> String {
        let mut t = format!(
            "pace={}\nsteady={}\nquick={}\nblue={}\nclean={}\nbest_score={}\nbest_floor={}\nruns={}\ntuned=1\n",
            self.pace, self.steady as u8, self.quick as u8, self.blue as u8, self.clean as u8, self.best_score, self.best_floor, self.runs
        );
        if let Some(r) = &self.run {
            t += &format!(
                "run={} {} {} {} {} {}",
                r.seed, r.floor, r.hp, r.most_hp, r.score, r.kills
            );
            for b in r.boons {
                t += &format!(" {b}");
            }
            t.push('\n');
        }
        t
    }

    /// What cannot be read is left as it is in a new file.
    pub fn parse(text: &str) -> Kept {
        let mut k = Kept::default();
        // What was kept before the quick way became the one it comes with is taken to it
        // once; what is chosen after that is kept.
        let tuned = text.lines().any(|l| l.starts_with("tuned="));
        for line in text.lines() {
            let Some((name, v)) = line.split_once('=') else {
                continue;
            };
            let n: u32 = v.trim().parse().unwrap_or(0);
            match name {
                "pace" => k.pace = (n as usize).min(2),
                "steady" => k.steady = n == 1,
                "quick" => k.quick = n == 1,
                "blue" => k.blue = n == 1,
                "clean" => k.clean = n == 1,
                "best_score" => k.best_score = n,
                "best_floor" => k.best_floor = n,
                "runs" => k.runs = n,
                "run" => k.run = parse_run(v),
                _ => {}
            }
        }
        if !tuned {
            (k.steady, k.quick) = (false, true);
        }
        k
    }

    pub fn load(dir: &Path) -> Kept {
        Kept::parse(&std::fs::read_to_string(dir.join("inkblade.txt")).unwrap_or_default())
    }

    /// Through a second file, so that a flat battery leaves one or the other.
    pub fn save(&self, dir: &Path) {
        let new = dir.join("inkblade.new");
        let done = std::fs::create_dir_all(dir)
            .and_then(|_| std::fs::write(&new, self.text()))
            .and_then(|_| std::fs::rename(&new, dir.join("inkblade.txt")));
        if let Err(e) = done {
            eprintln!("inkblade: not kept: {e}");
        }
    }
}

fn parse_run(v: &str) -> Option<Run> {
    let n: Vec<u32> = v
        .split_whitespace()
        .map(|x| x.parse().ok())
        .collect::<Option<_>>()?;
    if n.len() != 6 + BOONS.len() {
        return None;
    }
    let most_hp = n[3].clamp(1, 10) as i32;
    let mut run = Run {
        seed: n[0],
        floor: n[1].clamp(1, 9999),
        hp: (n[2].min(99) as i32).clamp(1, most_hp),
        most_hp,
        score: n[4],
        kills: n[5],
        boons: [0; BOONS.len()],
    };
    for (b, v) in run.boons.iter_mut().zip(&n[6..]) {
        *b = (*v).min(255) as u8;
    }
    Some(run)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_comes_back_and_rubbish_does_not() {
        let mut k = Kept {
            pace: 2,
            steady: true,
            quick: false,
            blue: true,
            clean: true,
            best_score: 4321,
            ..Kept::default()
        };
        let mut run = Run::new(99);
        run.floor = 7;
        run.boons[3] = 2;
        k.run = Some(run);
        let d = tempfile::tempdir().unwrap();
        k.save(d.path());
        assert_eq!(Kept::load(d.path()), k);
        let bad = Kept::parse("run=1 2 3\npace=77\nxx\nbest_score=-4\n");
        assert_eq!((bad.run, bad.pace, bad.best_score), (None, 2, 0));
    }
}
