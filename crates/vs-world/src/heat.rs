//! Which chunks take the time: measured only while an operator looks.

use crate::entity::Body;
use crate::game::Game;
use crate::pos::{BlockPos, ChunkPos, PosExt};
use crate::world::World;
use rustc_hash::FxHashMap;
use std::time::{Duration, Instant};
use vs_data::{Dimension, data};

/// Nanoseconds since somebody last asked.
#[derive(Default)]
pub struct Meter(FxHashMap<ChunkPos, u64>);

impl Meter {
    pub fn add(&mut self, c: ChunkPos, t: Duration) {
        *self.0.entry(c).or_default() += t.as_nanos() as u64;
    }

    pub fn absorb(&mut self, o: Meter) {
        o.0.into_iter().for_each(|(c, n)| *self.0.entry(c).or_default() += n);
    }
}

impl World {
    #[inline]
    pub(crate) fn clock(&self) -> Option<Instant> {
        self.meter.as_ref().map(|_| Instant::now())
    }

    #[inline]
    pub(crate) fn clocked(&mut self, c: ChunkPos, since: Option<Instant>) {
        if let (Some(t), Some(m)) = (since, &mut self.meter) {
            m.add(c, t.elapsed());
        }
    }

    #[inline]
    pub(crate) fn clocked_at(&mut self, p: BlockPos, since: Option<Instant>) {
        self.clocked(p.chunk(), since);
    }

    /// What there is most of in a chunk, among the things that cost time.
    fn crowd_in(&self, c: ChunkPos) -> String {
        let mut n: FxHashMap<&str, usize> = FxHashMap::default();
        for e in self.entities.in_chunk(c).into_iter().filter_map(|i| self.entities.get(i)).filter(|e| !matches!(e.body, Body::Player(_))) {
            *n.entry(data().entities[e.kind as usize].name.as_str()).or_default() += 1;
        }
        for e in self.chunks.get(&c).into_iter().flat_map(|c| c.entities.values()).filter(|e| e.ticker > 0) {
            *n.entry(e.state.block_info().name.as_str()).or_default() += 1;
        }
        let mut all: Vec<_> = n.into_iter().collect();
        all.sort_unstable_by_key(|(k, n)| (std::cmp::Reverse(*n), *k));
        all.iter().take(3).map(|(k, n)| format!("{n} {}", k.replace('_', " "))).collect::<Vec<_>>().join(", ")
    }
}

pub struct Warm {
    pub at: ChunkPos,
    /// Microseconds in each tick.
    pub cost: f32,
    /// For the costliest ones, what is there.
    pub why: String,
}

#[derive(Default)]
pub struct Heat {
    /// The mean of the last seconds.
    mean: FxHashMap<(Dimension, ChunkPos), f32>,
    since: i64,
    /// The costliest first.
    pub list: Vec<(Dimension, Warm)>,
}

impl Game {
    /// Switches measuring on and off, for all islands there are now.
    pub(crate) fn mind_heat(&mut self) {
        let on = self.wants_heat;
        for w in self.islands_mut() {
            if w.meter.is_some() != on {
                w.meter = on.then(Meter::default);
            }
        }
    }

    /// Once a second: gathers what was measured.
    pub(crate) fn tend_heat(&mut self) {
        let looking = self.islands().any(|w| w.entities.players.iter().filter_map(|p| w.entities.get(*p)?.player()).any(|p| p.overlay.is_some()));
        self.wants_heat = looking || self.map_wants_heat();
        if !self.wants_heat {
            self.heat = Heat::default();
            return;
        }
        let now = self.world.env.game_time;
        let ticks = (now - self.heat.since).clamp(1, 40) as f32;
        let first = self.heat.since == 0;
        self.heat.since = now;
        let mut seen: FxHashMap<(Dimension, ChunkPos), f32> = FxHashMap::default();
        for w in self.islands_mut() {
            let d = w.env.dimension;
            if let Some(m) = &mut w.meter {
                m.0.drain().for_each(|(c, n)| *seen.entry((d, c)).or_default() += n as f32 / 1000.0 / ticks);
            }
        }
        if first {
            return;
        }
        let mean = &mut self.heat.mean;
        mean.iter_mut().for_each(|(k, v)| *v = *v * 0.7 + seen.remove(k).unwrap_or(0.0) * 0.3);
        // What is new counts fully at once.
        mean.extend(seen);
        mean.retain(|_, v| *v >= 0.5);
        let mut list: Vec<_> = mean.iter().map(|(k, v)| (*k, *v)).collect();
        list.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
        list.truncate(600);
        self.heat.list = list.into_iter().enumerate().map(|(i, ((d, at), cost))| {
            let why = if i < 20 { self.islands().find(|w| w.env.dimension == d && w.chunks.contains_key(&at)).map_or(String::new(), |w| w.crowd_in(at)) } else { String::new() };
            (d, Warm { at, cost, why })
        }).collect();
    }
}
