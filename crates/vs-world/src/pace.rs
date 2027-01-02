//! How fast time goes: `/tick freeze`, `step`, `sprint` and `rate`.
use std::time::{Duration, Instant};
use vs_data::ids::play_out;
use vs_net::Writer;

pub struct Pace {
    /// Ticks in a second.
    rate: f32,
    frozen: bool,
    /// Ticks to go on for, though frozen.
    steps: i32,
    sprint: Option<Sprint>,
    /// Whether the last tick was one for players only.
    still: bool,
}

struct Sprint {
    ticks: i32,
    left: i32,
    was_frozen: bool,
    since: Instant,
    /// Time spent on ticks, without what lies between them.
    spent: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self { rate: 20.0, frozen: false, steps: 0, sprint: None, still: false }
    }
}

impl Pace {
    /// A tick begins. True if only players have one.
    pub fn begin(&mut self) -> bool {
        let still = self.frozen && self.steps == 0;
        self.steps = (self.steps - 1).max(0);
        // The tick that thaws the world is not one of those asked for.
        let thaws = std::mem::replace(&mut self.still, still) && !still;
        if let Some(s) = &mut self.sprint {
            s.left -= !thaws as i32;
            s.since = Instant::now();
        }
        still
    }

    /// A tick is over. What to say about a sprint that has ended with it.
    pub fn end(&mut self) -> Option<String> {
        let s = self.sprint.as_mut()?;
        s.spent += s.since.elapsed();
        if s.left > 0 { None } else { self.finish() }
    }

    fn finish(&mut self) -> Option<String> {
        let s = self.sprint.take()?;
        self.frozen = s.was_frozen;
        let (done, ms) = (s.ticks - s.left, (s.spent.as_secs_f64() * 1000.0).max(1e-6));
        let each = if done == 0 { self.length().as_secs_f64() * 1000.0 } else { ms / done as f64 };
        Some(format!("Sprint completed with {} ticks per second, or {each:.2} ms per tick", (1000.0 * done as f64 / ms) as i32))
    }

    pub fn sprints(&self) -> bool {
        self.sprint.is_some()
    }

    /// How long a tick should take.
    pub fn length(&self) -> Duration {
        Duration::from_secs_f64(1.0 / self.rate as f64)
    }

    pub fn state(&self, mean: f32) -> &'static str {
        match () {
            _ if self.sprints() => "The game is sprinting",
            _ if self.frozen => "The game is frozen",
            _ if mean > self.length().as_secs_f32() * 1000.0 => "The game is running, but can't keep up with the target tick rate",
            _ => "The game is running normally",
        }
    }

    /// Tells a client about it.
    /// For plugins.
    pub fn show(&self, mean: f32, c: &mut vs_net::nbt::Compound) {
        c.set("rate", self.rate);
        c.set("frozen", self.frozen);
        c.set("tps", if mean > 0.0 { (1000.0 / mean as f64).min(self.rate as f64) } else { self.rate as f64 });
    }

    pub fn packets(&self) -> [Writer; 2] {
        let mut state = Writer::packet(play_out::TICKING_STATE);
        state.f32(self.rate).bool(self.frozen);
        let mut step = Writer::packet(play_out::TICKING_STEP);
        step.varint(self.steps);
        [state, step]
    }

    pub fn command(&mut self, what: &str, arg: Option<&str>, ticks: impl Fn(&str) -> Result<i32, String>) -> Result<String, String> {
        let fail = |s: &str| Err(s.to_owned());
        match (what, arg) {
            ("freeze", None) => {
                let report = self.finish();
                (self.frozen, self.steps) = (true, 0);
                Ok(report.map_or(String::new(), |r| r + ". ") + "The game is frozen")
            }
            ("unfreeze", None) => {
                self.frozen = false;
                Ok("The game is running normally".into())
            }
            ("step", Some("stop")) if self.steps == 0 => fail("No tick step in progress"),
            ("step", Some("stop")) => {
                self.steps = 0;
                Ok("Interrupted the current tick step".into())
            }
            ("step", _) if !self.frozen => fail("Unable to step the game - the game must be frozen first"),
            ("step", n) => {
                self.steps = n.map_or(Ok(1), ticks)?;
                Ok(format!("Stepping {} tick(s)", self.steps))
            }
            ("sprint", Some("stop")) => match self.finish() {
                Some(report) => Ok(format!("{report}. Interrupted the current tick sprint")),
                None => fail("No tick sprint in progress"),
            },
            ("sprint", Some(n)) => {
                let n = ticks(n)?;
                let old = self.sprint.take();
                // A second sprint forgets that the world was frozen before the first one, as Mojang's does.
                let was_frozen = self.frozen;
                self.frozen = false;
                self.sprint = Some(Sprint { ticks: n, left: n, was_frozen, since: Instant::now(), spent: Duration::ZERO });
                Ok(if old.is_some() { "Interrupted the current tick sprint. The game is sprinting" } else { "The game is sprinting" }.into())
            }
            ("rate", Some(n)) => {
                let rate: f32 = n.parse().map_err(|_| format!("Not a number: {n}"))?;
                if !(1.0..=10000.0).contains(&rate) {
                    return Err("The rate has to be between 1 and 10000".into());
                }
                self.rate = rate;
                Ok(format!("Set the target tick rate to {rate:.1} per second"))
            }
            _ => fail("Use query, rate <ticks per second>, freeze, unfreeze, step [time|stop] or sprint <time|stop>"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(p: &mut Pace, words: &str) -> String {
        let mut w = words.split(' ');
        p.command(w.next().unwrap(), w.next(), |s| s.parse().map_err(|_| s.to_owned())).unwrap_or_else(|e| format!("! {e}"))
    }

    #[test]
    fn freezes_and_steps() {
        let mut p = Pace::default();
        assert!(say(&mut p, "step 3").starts_with('!'));
        assert!(!p.begin());
        say(&mut p, "freeze");
        assert!(p.begin());
        say(&mut p, "step 2");
        assert_eq!([p.begin(), p.begin(), p.begin()], [false, false, true]);
        // A sprint goes on in spite of it, and leaves the world as it was.
        say(&mut p, "sprint 2");
        assert_eq!((p.begin(), p.end().is_some()), (false, false));
        assert_eq!((p.begin(), p.end().is_some()), (false, false));
        assert_eq!((p.begin(), p.end().is_some(), p.sprints()), (false, true, false));
        assert!(p.begin());
        say(&mut p, "unfreeze");
        assert!(!p.begin());
        assert!(say(&mut p, "rate 0").starts_with('!'));
        say(&mut p, "rate 40");
        assert_eq!(p.length(), Duration::from_millis(25));
    }
}
