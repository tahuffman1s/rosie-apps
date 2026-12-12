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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    pub players: Vec<Player>,
    pub start: i32,
    /// Draw the far side of the table upside down, for players sitting across.
    pub facing: bool,
}

impl Default for Game {
    fn default() -> Self {
        Game::new(4, 40)
    }
}

impl Game {
    pub fn new(players: usize, start: i32) -> Game {
        let n = players.clamp(2, MAX_PLAYERS);
        Game { players: vec![Player { life: start, ..Player::default() }; n], start, facing: true }
    }

    /// A fresh game with the same setup.
    pub fn reset(&mut self) {
        let facing = self.facing;
        *self = Game::new(self.players.len(), self.start);
        self.facing = facing;
    }

    pub fn life(&mut self, i: usize, delta: i32) {
        if let Some(p) = self.players.get_mut(i) {
            p.life = p.life.saturating_add(delta).clamp(-9999, 9999);
        }
    }

    pub fn poison(&mut self, i: usize, delta: i32) {
        if let Some(p) = self.players.get_mut(i) {
            p.poison = step(p.poison, delta, 99);
        }
    }

    pub fn casts(&mut self, i: usize, delta: i32) {
        if let Some(p) = self.players.get_mut(i) {
            p.casts = step(p.casts, delta, 49);
        }
    }

    /// Commander damage to `i` from seat `from`. It is damage, so life moves with it.
    pub fn commander(&mut self, i: usize, from: usize, delta: i32) {
        if from >= MAX_PLAYERS || from >= self.players.len() || from == i {
            return;
        }
        let Some(p) = self.players.get_mut(i) else { return };
        let old = p.cmd[from];
        p.cmd[from] = step(old, delta, 999);
        let dealt = p.cmd[from] as i32 - old as i32;
        self.life(i, -dealt);
    }

    /// The most commander damage `i` has taken from one opponent.
    pub fn worst_commander(&self, i: usize) -> u32 {
        self.players.get(i).map_or(0, |p| p.cmd.iter().copied().max().unwrap_or(0))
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
        self.players.iter().any(|p| *p != Player { life: self.start, ..Player::default() })
    }

    fn valid(&self) -> bool {
        (2..=MAX_PLAYERS).contains(&self.players.len()) && (1..=999).contains(&self.start)
    }

    /// The saved game, or a new one when there is none or it cannot be used.
    pub fn load(path: &Path) -> Game {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Game>(&b).ok()).filter(Game::valid).unwrap_or_default()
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
