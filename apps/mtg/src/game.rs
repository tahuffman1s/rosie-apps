//! The game on the table: life, poison, commander damage and commander tax per player.

use std::path::Path;

use serde::{Deserialize, Serialize};

pub const MAX_PLAYERS: usize = 4;
/// Starting life totals offered in setup.
pub const START_LIVES: [i32; 4] = [20, 25, 30, 40];
pub const LETHAL_POISON: u32 = 10;
pub const LETHAL_COMMANDER: u32 = 21;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    /// May go below zero.
    pub life: i32,
    pub poison: u32,
    /// Times the commander was cast from the command zone (tax is twice this).
    pub casts: u32,
    /// Commander damage taken from each seat.
    pub cmd: [u32; MAX_PLAYERS],
}

/// What a line of the game's log is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    Life,
    Poison,
    /// Commander casts.
    Casts,
    /// Commander damage from this seat.
    Commander(u8),
}

/// One change in the game's log. Quick taps on the same counter are one line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub player: u8,
    pub what: What,
    pub delta: i32,
    /// The counter after the change.
    pub total: i32,
    /// The player's life after the change.
    pub life: i32,
}

impl Entry {
    /// "Life −7 → 33".
    pub fn text(&self) -> String {
        let d = if self.delta < 0 {
            format!("\u{2212}{}", -self.delta)
        } else {
            format!("+{}", self.delta)
        };
        match self.what {
            What::Life => format!("Life {d}  \u{2192}  {}", self.total),
            What::Poison => format!("Poison {d}  \u{2192}  {}", self.total),
            What::Casts => format!(
                "Commander cast {d}  \u{2192}  {} (tax {})",
                self.total,
                self.total * 2
            ),
            What::Commander(from) => format!(
                "Commander damage from Player {} {d}  \u{2192}  {}, life {}",
                from + 1,
                self.total,
                self.life
            ),
        }
    }
}

/// Lines kept in the log.
pub const MAX_LOG: usize = 400;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    pub players: Vec<Player>,
    pub start: i32,
    /// Draw the far side of the table upside down, for players sitting across.
    pub facing: bool,
    /// Draw the table turned a quarter, for the device lying on its long side.
    #[serde(default = "yes")]
    pub landscape: bool,
    /// What happened, oldest first.
    #[serde(default)]
    pub log: Vec<Entry>,
    /// Add the next change to the last line when it is about the same counter (set by the
    /// app while taps follow each other quickly).
    #[serde(skip)]
    pub merge: bool,
}

fn yes() -> bool {
    true
}

impl Default for Game {
    fn default() -> Self {
        Game::new(4, 40)
    }
}

impl Game {
    pub fn new(players: usize, start: i32) -> Game {
        let n = players.clamp(2, MAX_PLAYERS);
        Game {
            players: vec![
                Player {
                    life: start,
                    ..Player::default()
                };
                n
            ],
            start,
            facing: true,
            landscape: true,
            log: Vec::new(),
            merge: false,
        }
    }

    /// A fresh game with the same setup.
    pub fn reset(&mut self) {
        let (facing, landscape) = (self.facing, self.landscape);
        *self = Game::new(self.players.len(), self.start);
        (self.facing, self.landscape) = (facing, landscape);
    }

    /// Write a change into the log.
    fn note(&mut self, i: usize, what: What, delta: i32, total: i32) {
        if delta == 0 {
            return;
        }
        let life = self.players[i].life;
        match self
            .log
            .last_mut()
            .filter(|e| self.merge && e.player as usize == i && e.what == what)
        {
            Some(e) => {
                e.delta += delta;
                e.total = total;
                e.life = life;
                if e.delta == 0 {
                    self.log.pop();
                }
            }
            None => self.log.push(Entry {
                player: i as u8,
                what,
                delta,
                total,
                life,
            }),
        }
        if self.log.len() > MAX_LOG {
            self.log.remove(0);
        }
    }

    fn add_life(&mut self, i: usize, delta: i32) -> i32 {
        let p = &mut self.players[i];
        let old = p.life;
        p.life = old.saturating_add(delta).clamp(-9999, 9999);
        p.life - old
    }

    pub fn life(&mut self, i: usize, delta: i32) {
        if i < self.players.len() {
            let d = self.add_life(i, delta);
            self.note(i, What::Life, d, self.players[i].life);
        }
    }

    pub fn poison(&mut self, i: usize, delta: i32) {
        if let Some(p) = self.players.get_mut(i) {
            let old = p.poison;
            p.poison = step(old, delta, 99);
            let (d, t) = (p.poison as i32 - old as i32, p.poison as i32);
            self.note(i, What::Poison, d, t);
        }
    }

    pub fn casts(&mut self, i: usize, delta: i32) {
        if let Some(p) = self.players.get_mut(i) {
            let old = p.casts;
            p.casts = step(old, delta, 49);
            let (d, t) = (p.casts as i32 - old as i32, p.casts as i32);
            self.note(i, What::Casts, d, t);
        }
    }

    /// Commander damage to `i` from seat `from`. It is damage, so life moves with it.
    pub fn commander(&mut self, i: usize, from: usize, delta: i32) {
        if from >= MAX_PLAYERS || from >= self.players.len() || from == i {
            return;
        }
        let Some(p) = self.players.get_mut(i) else {
            return;
        };
        let old = p.cmd[from];
        p.cmd[from] = step(old, delta, 999);
        let (dealt, total) = (p.cmd[from] as i32 - old as i32, p.cmd[from] as i32);
        self.add_life(i, -dealt);
        self.note(i, What::Commander(from as u8), dealt, total);
    }

    /// The most commander damage `i` has taken from one opponent.
    pub fn worst_commander(&self, i: usize) -> u32 {
        self.players
            .get(i)
            .map_or(0, |p| p.cmd.iter().copied().max().unwrap_or(0))
    }

    /// Why player `i` has lost, if so.
    pub fn out(&self, i: usize) -> Option<&'static str> {
        let p = self.players.get(i)?;
        if p.life <= 0 {
            Some("No life left")
        } else if p.poison >= LETHAL_POISON {
            Some("Poisoned")
        } else if self.worst_commander(i) >= LETHAL_COMMANDER {
            Some("Commander damage")
        } else {
            None
        }
    }

    /// Whether anything has happened since the game started.
    pub fn touched(&self) -> bool {
        self.players.iter().any(|p| {
            *p != Player {
                life: self.start,
                ..Player::default()
            }
        })
    }

    fn valid(&self) -> bool {
        (2..=MAX_PLAYERS).contains(&self.players.len()) && (1..=999).contains(&self.start)
    }

    /// The saved game, or a new one when there is none or it cannot be used.
    pub fn load(path: &Path) -> Game {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Game>(&b).ok())
            .filter(Game::valid)
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        write_atomic(path, &serde_json::to_vec(self).unwrap_or_default());
    }
}

fn step(v: u32, delta: i32, max: u32) -> u32 {
    (v as i64 + delta as i64).clamp(0, max as i64) as u32
}

/// Write through a temporary file so a power cut leaves the old file whole. Errors are ignored:
/// the app works without its files.
pub fn write_atomic(path: &Path, bytes: &[u8]) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn life_goes_below_zero() {
        let mut g = Game::new(2, 20);
        g.life(0, -25);
        assert_eq!(g.players[0].life, -5);
        assert_eq!(g.out(0), Some("No life left"));
        assert_eq!(g.out(1), None);
    }

    #[test]
    fn commander_damage_takes_life_and_gives_it_back() {
        let mut g = Game::new(4, 40);
        g.commander(0, 2, 21);
        assert_eq!((g.players[0].life, g.players[0].cmd[2]), (19, 21));
        assert_eq!(g.out(0), Some("Commander damage"));
        g.commander(0, 2, -30); // only 21 to take back
        assert_eq!((g.players[0].life, g.players[0].cmd[2]), (40, 0));
        g.commander(0, 0, 5); // not from yourself
        g.commander(0, 7, 5);
        assert_eq!(g.players[0].life, 40);
    }

    #[test]
    fn poison_and_tax_stay_in_range() {
        let mut g = Game::new(3, 40);
        g.poison(1, -1);
        assert_eq!(g.players[1].poison, 0);
        g.poison(1, 10);
        assert_eq!(g.out(1), Some("Poisoned"));
        g.casts(1, 2);
        assert_eq!(g.players[1].casts, 2);
        assert!(g.touched());
        g.reset();
        assert!(!g.touched());
        assert_eq!(g.players.len(), 3);
    }

    #[test]
    fn log_lines_and_quick_taps_as_one() {
        let mut g = Game::new(4, 40);
        g.life(0, -1);
        g.merge = true;
        g.life(0, -1);
        g.life(0, -5);
        g.life(1, 2);
        g.merge = false;
        g.life(1, 1);
        g.commander(2, 0, 3);
        g.poison(3, 1);
        g.merge = true;
        g.poison(3, -1);
        let lines: Vec<String> = g
            .log
            .iter()
            .map(|e| format!("P{} {}", e.player + 1, e.text()))
            .collect();
        assert_eq!(
            lines,
            [
                "P1 Life \u{2212}7  \u{2192}  33",
                "P2 Life +2  \u{2192}  42",
                "P2 Life +1  \u{2192}  43",
                "P3 Commander damage from Player 1 +3  \u{2192}  3, life 37",
            ],
            "a change taken back at once leaves no line"
        );
    }

    #[test]
    fn saved_game_comes_back_and_junk_is_ignored() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("game.json");
        let mut g = Game::new(3, 30);
        g.life(2, -7);
        g.facing = false;
        g.save(&f);
        assert_eq!(Game::load(&f), g);
        std::fs::write(&f, b"{\"players\":[],\"start\":20,\"facing\":true}").unwrap();
        assert_eq!(Game::load(&f), Game::default());
        std::fs::write(&f, b"junk").unwrap();
        assert_eq!(Game::load(&f), Game::default());
    }
}
