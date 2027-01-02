//! What keeps the server going well by itself: a shorter simulation distance while it is too slow, and players who
//! are away from their keyboard.

use crate::game::Game;
use vs_data::ids::play_out;
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

/// Protection from lag.
#[derive(Debug, Default)]
pub(crate) struct Relief {
    /// Chunks taken off the simulation distance.
    pub less: i32,
    /// Seconds it has been too slow, or fast enough to go back.
    slow: i32,
    fast: i32,
    /// How often going back was too early. Each time it takes longer.
    relapses: i32,
}

/// What to do after another second.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Stay,
    Shorter,
    Longer,
}

/// Part of the limit below which one more chunk is likely to fit.
const ROOM: f32 = 0.6;

impl Relief {
    fn step(&mut self, mean: f32, limit: f32, seconds: i32, may_shrink: bool) -> Step {
        if mean > limit {
            self.fast = 0;
            // This runs every 20 ticks, and slow ticks make those longer than a second.
            self.slow += (mean / 50.0).round().max(1.0) as i32;
            if self.slow >= seconds && may_shrink {
                self.slow = 0;
                self.less += 1;
                self.relapses = (self.relapses + 1).min(6);
                return Step::Shorter;
            }
            return Step::Stay;
        }
        self.slow = 0;
        if self.less == 0 {
            self.fast += 1;
            // A long quiet time makes up for earlier trouble.
            if self.fast >= seconds * 20 {
                (self.fast, self.relapses) = (0, 0);
            }
            return Step::Stay;
        }
        self.fast = if mean < limit * ROOM { self.fast + 1 } else { 0 };
        if self.fast < seconds * self.relapses.max(1) {
            return Step::Stay;
        }
        self.fast = 0;
        self.less -= 1;
        Step::Longer
    }
}

impl Game {
    /// Within how many chunks of a player the world moves right now.
    pub(crate) fn near(&self) -> i32 {
        self.config.settings.near - self.relief.less
    }

    pub(crate) fn tend_relief(&mut self) {
        let s = &self.config.settings;
        let least = s.lag_least.min(s.near);
        if !s.lag_guard || self.relief.less > s.near - least {
            if self.relief.less != 0 {
                self.relief = Relief { less: if s.lag_guard { s.near - least } else { 0 }, ..Relief::default() };
                self.tell_near();
            }
            return;
        }
        // Running ahead on purpose is no sign of trouble.
        if self.pace.sprints() || self.times.len() < 100 {
            return;
        }
        let mean = self.times.iter().sum::<f32>() / self.times.len() as f32;
        let (limit, seconds) = (s.lag_limit as f32, s.lag_seconds);
        let text = match self.relief.step(mean, limit, seconds, self.relief.less < s.near - least) {
            Step::Stay => return,
            Step::Shorter => {
                let worst = self.heat.list.first().map_or(String::new(), |(d, w)| format!(" The costliest chunk is at {} {} in {}.", w.at.x * 16 + 8, w.at.z * 16 + 8, crate::log::place(*d)));
                format!("Lag protection: ticks took {mean:.0} ms on average for {seconds} s, more than {limit:.0}. Things now move within {} chunks of players instead of {}.{worst}", self.near(), s.near)
            }
            Step::Longer if self.relief.less == 0 => format!("Lag protection: the server keeps up again ({mean:.0} ms), so things move within {} chunks as usual", self.near()),
            Step::Longer => format!("Lag protection: the server keeps up again ({mean:.0} ms), so things move within {} chunks", self.near()),
        };
        crate::say!("{text}");
        self.tell_near();
        let text: Nbt = Compound::new().with("text", text).with("color", "gold").into();
        for w in self.islands_mut() {
            for id in w.entities.players.clone() {
                if let Some(p) = w.entities.player(id).filter(|p| p.operator) {
                    p.tell(text.clone());
                }
            }
        }
    }

    pub(crate) fn tell_near(&mut self) {
        let mut w = Writer::packet(play_out::SET_SIMULATION_DISTANCE);
        w.varint(self.near());
        self.broadcast(w);
    }

    /// Notices who has not touched anything for a while.
    pub(crate) fn tend_idlers(&mut self) {
        let s = &self.config.settings;
        let (minutes, mark, kick) = (s.afk_minutes as i64, s.afk_tab, s.afk_kick as i64);
        let now = self.world.env.now;
        let mut changed = Vec::new();
        for w in self.islands_mut() {
            for id in w.entities.players.clone() {
                let Some(p) = w.entities.player(id) else { continue };
                let quiet = now - p.touched;
                let idle = minutes > 0 && quiet >= minutes * 60_000;
                if idle && kick > 0 && quiet >= (minutes + kick) * 60_000 {
                    crate::say!("{} was away for too long", p.profile.name);
                    p.kick_with(Compound::new().with("text", "You were away for too long").into());
                }
                let marked = idle && mark;
                if marked != p.marked_idle {
                    p.marked_idle = marked;
                    changed.push((p.profile.uuid, p.shown_name()));
                }
                p.idle = idle;
            }
        }
        if changed.is_empty() {
            return;
        }
        let mut w = Writer::packet(play_out::PLAYER_INFO_UPDATE);
        // Only the names shown.
        w.u8(1 << 5).varint(changed.len() as i32);
        for (who, name) in changed {
            w.uuid(who).bool(name.is_some());
            name.iter().for_each(|n| n.write(&mut w));
        }
        self.broadcast(w);
    }

    /// `afk`
    pub(crate) fn go_idle(&mut self, id: i32) -> Result<String, String> {
        let minutes = self.config.settings.afk_minutes as i64;
        if minutes == 0 {
            return Err("Nobody counts as away on this server".into());
        }
        let now = self.world.env.now;
        let p = self.home(id).entities.player(id).ok_or("Only players can use this")?;
        p.touched = now - minutes * 60_000;
        Ok("You are away until you touch something".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relief_waits_and_goes_back_slowly() {
        let mut r = Relief::default();
        let run = |r: &mut Relief, mean: f32, n: i32| (0..n).map(|_| r.step(mean, 50.0, 30, true)).filter(|s| *s != Step::Stay).count();
        assert_eq!((run(&mut r, 80.0, 14), r.less), (0, 0));
        // One good second starts the count anew.
        assert_eq!((run(&mut r, 20.0, 1), run(&mut r, 80.0, 14), r.less), (0, 0, 0));
        // Ticks of 80 ms: every 20 of them count as two seconds.
        assert_eq!((run(&mut r, 80.0, 16), r.less), (2, 2));
        // Good, but without room for more.
        assert_eq!((run(&mut r, 40.0, 500), r.less), (0, 2));
        assert_eq!((run(&mut r, 20.0, 59), r.less), (0, 2));
        assert_eq!((run(&mut r, 20.0, 61), r.less), (2, 0));
        assert_eq!(Relief { less: 6, ..Relief::default() }.step(90.0, 50.0, 1, false), Step::Stay);
    }
}
