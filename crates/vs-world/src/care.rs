//! What the server does by itself: land made ready while nobody plays, and restarts.

use crate::game::Game;
use crate::pos::{ChunkPos, PosExt};
use chrono::{Local, Timelike};
use std::time::Duration;
use vs_data::Dimension;
use vs_net::nbt::{Compound, Nbt};

/// Chunks asked for at once.
const BATCH: usize = 256;

/// How far the land around the spawn is ready. The chunks are counted in rings.
pub struct Ahead {
    middle: ChunkPos,
    next: u32,
    /// Asked for and not there yet.
    waiting: Vec<(u32, ChunkPos)>,
    /// The number of chunks at which it was last said that everything is ready.
    told: u32,
}

/// The chunk with a number, going round the middle.
fn ring(m: ChunkPos, n: u32) -> ChunkPos {
    if n == 0 {
        return m;
    }
    let r = ((n as f64).sqrt() as i32 + 1) / 2;
    let i = n as i32 - (2 * r - 1).pow(2);
    let (side, at) = (i / (2 * r), i % (2 * r));
    let (x, z) = match side {
        0 => (-r + at, -r),
        1 => (r, -r + at),
        2 => (r - at, r),
        _ => (-r, r - at),
    };
    ChunkPos::new(m.x + x, m.z + z)
}

impl Default for Ahead {
    fn default() -> Self {
        Self { middle: ChunkPos::new(0, 0), next: 0, waiting: Vec::new(), told: 0 }
    }
}

impl Ahead {
    pub fn load(c: &Compound) -> Self {
        let n = |k: &str| c.int(k).unwrap_or(0);
        Self { middle: ChunkPos::new(n("x") as i32, n("z") as i32), next: n("next") as u32, ..Self::default() }
    }

    pub fn save(&self) -> Compound {
        let next = self.waiting.iter().map(|w| w.0).min().unwrap_or(self.next);
        Compound::new().with("x", self.middle.x).with("z", self.middle.z).with("next", next as i64)
    }

    pub fn arrived(&mut self, c: ChunkPos) -> bool {
        let n = self.waiting.len();
        self.waiting.retain(|w| w.1 != c);
        n != self.waiting.len()
    }

    /// Whether an unfinished chunk is part of this work.
    pub fn uses(&self, c: ChunkPos) -> bool {
        self.waiting.iter().any(|w| (w.1.x - c.x).abs() <= 2 && (w.1.z - c.z).abs() <= 2)
    }

    pub fn list(&self) -> impl Iterator<Item = ChunkPos> {
        self.waiting.iter().map(|w| w.1)
    }
}

/// A restart on its way.
pub struct Restart {
    /// Seconds since 1970.
    pub at: i64,
    /// Seconds before it at which players hear of it next.
    warn: Vec<i64>,
}

const WARNINGS: [i64; 6] = [600, 300, 60, 30, 10, 5];

impl Restart {
    pub fn new(at: i64) -> Self {
        let left = at - crate::save::backup::now();
        Self { at, warn: WARNINGS.into_iter().filter(|w| *w <= left).collect() }
    }
}

impl Game {
    fn most_ahead(&self) -> u32 {
        (2 * self.config.settings.pregenerate as u32 + 1).pow(2)
    }

    /// Whether there is land to prepare, and nobody who needs the computer for playing.
    pub(crate) fn works_ahead(&self) -> bool {
        self.config.settings.pregenerate > 0 && !self.config.flat && self.config.folder.is_some() && self.player_count() == 0
    }

    pub(crate) fn tend_land_ahead(&mut self) {
        let middle = self.world.env.spawn.chunk();
        if self.ahead.middle != middle {
            self.ahead = Ahead { middle, ..Ahead::default() };
        }
        if !self.works_ahead() || self.ahead.waiting.len() > BATCH / 2 {
            return;
        }
        let most = self.most_ahead();
        while self.ahead.waiting.len() < BATCH && self.ahead.next < most {
            let (n, c) = (self.ahead.next, ring(middle, self.ahead.next));
            self.ahead.next += 1;
            if !self.islands().any(|w| w.env.dimension == Dimension::Overworld && w.chunks.contains_key(&c)) && !self.writing.contains_key(&(Dimension::Overworld, c)) {
                self.ahead.waiting.push((n, c));
            }
            self.world.want = true;
        }
        if self.ahead.waiting.is_empty() && self.ahead.next >= most && self.ahead.told < most {
            // Only news if there was something to do.
            if self.ahead.told > 0 {
                crate::say!("the land around the spawn is ready, {} chunks in each direction", self.config.settings.pregenerate);
            }
            self.ahead.told = most;
        } else if !self.ahead.waiting.is_empty() && self.ahead.told == 0 {
            crate::say!("making the land around the spawn ready while nobody plays ({}% done); /settings pregenerate 0 switches this off", self.ahead_percent());
            self.ahead.told = 1;
        }
    }

    pub(crate) fn ahead_percent(&self) -> u32 {
        let done = self.ahead.next.saturating_sub(self.ahead.waiting.len() as u32);
        (done as u64 * 100 / self.most_ahead() as u64).min(100) as u32
    }

    /// Whether whoever started this program will start it again.
    fn may_restart() -> bool {
        std::env::var_os("VOXSPIRE_RESTARTS").is_some()
    }

    /// Once a second.
    pub(crate) fn tend_restart(&mut self) {
        let now = crate::save::backup::now();
        let s = &self.config.settings;
        if s.restart && self.restart.is_none() && self.running() > Duration::from_secs(3600) {
            let t = Local::now();
            let left = (s.restart_hour as i64 * 3600 - t.num_seconds_from_midnight() as i64).rem_euclid(86400);
            // One that was called off is not planned again at once.
            if (1..=WARNINGS[0]).contains(&left) && now > self.no_restart_until {
                if Self::may_restart() {
                    self.restart = Some(Restart::new(now + left));
                } else {
                    self.no_restart_until = now + left + 60;
                    crate::warning!("the daily restart is left out, because the server was not started with start.bat, which would start it again");
                }
            }
        }
        let Some(r) = &mut self.restart else { return };
        let left = r.at - now;
        let mut say = None;
        while r.warn.first().is_some_and(|w| *w >= left) {
            say = Some(r.warn.remove(0));
        }
        if left <= 0 {
            self.restarts = true;
        } else if say.is_some() {
            let text = if left >= 60 { format!("The server restarts in {} min", (left + 30) / 60) } else { format!("The server restarts in {left} s") };
            crate::say!("{text}");
            self.announce(Nbt::from(Compound::new().with("text", text).with("color", "gold")));
        }
    }

    /// `restart`: now, in some minutes, or not after all.
    pub(crate) fn restart_command(&mut self, words: &[&str]) -> Result<String, String> {
        let now = crate::save::backup::now();
        match words {
            ["cancel"] => {
                let r = self.restart.take().ok_or("No restart is coming")?;
                self.no_restart_until = r.at + 60;
                let text = "The restart has been called off";
                self.announce(Nbt::from(Compound::new().with("text", text).with("color", "gold")));
                Ok(text.into())
            }
            _ if !Self::may_restart() => Err("The server was not started with start.bat, so nothing would start it again".into()),
            [] => {
                self.restart = Some(Restart::new(now + 10));
                Ok("Restarting in 10 s; /restart cancel stops it".into())
            }
            [n] => {
                let n = n.parse::<i64>().ok().filter(|n| (1..=1440).contains(n)).ok_or("The minutes go from 1 to 1440")?;
                self.restart = Some(Restart::new(now + n * 60));
                Ok(format!("Restarting in {n} min; /restart cancel stops it"))
            }
            _ => Err("Write restart, restart <minutes> or restart cancel".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_have_no_holes() {
        let m = ChunkPos::new(5, -3);
        let mut all: Vec<_> = (0..81).map(|n| ring(m, n)).map(|c| (c.x - 5, c.z + 3)).collect();
        assert!(all.iter().enumerate().all(|(i, c)| c.0.abs().max(c.1.abs()) == [0, 1, 9, 25, 49, 81].iter().skip(1).position(|e| i < *e).unwrap() as i32));
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 81);
    }
}
