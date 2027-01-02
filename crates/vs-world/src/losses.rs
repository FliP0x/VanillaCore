//! What players dropped where they died: how much is left of it, and for how long.

use crate::entity::{Body, Entity};
use crate::game::Game;
use crate::item::Stack;
use crate::pos::{BlockPos, ChunkPos, PosExt};
use rustc_hash::FxHashSet;
use vs_data::Dimension;
use vs_net::nbt::{Compound, Nbt};

/// Deaths that are followed for each player.
const MOST: usize = 3;
/// Ticks after which items disappear.
const LIFE: i32 = 6000;

/// Items a player has just dropped by dying.
pub struct Loss {
    pub who: u128,
    pub world: Dimension,
    pub at: BlockPos,
    pub items: Vec<i32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Death {
    pub who: u128,
    pub world: Dimension,
    pub at: BlockPos,
    /// The entities.
    items: FxHashSet<u128>,
    /// What is left, by kind.
    pub left: Vec<(u16, i32)>,
    /// Ticks until the first of it disappears, and whether they are running: nothing ages where nobody is near.
    pub ticks: i32,
    pub running: bool,
}

impl Game {
    /// Once a second.
    pub(crate) fn tend_losses(&mut self) {
        let mut new = Vec::new();
        for w in self.islands_mut() {
            for l in std::mem::take(&mut w.losses) {
                let items = l.items.iter().filter_map(|i| w.entities.get(*i)).map(|e| e.uuid).collect();
                new.push(Death { who: l.who, world: l.world, at: l.at, items, left: Vec::new(), ticks: LIFE, running: true });
            }
        }
        for d in new {
            let mine = self.deaths.iter().filter(|o| o.who == d.who).count();
            if mine >= MOST && let Some(i) = self.deaths.iter().position(|o| o.who == d.who) {
                self.deaths.remove(i);
            }
            self.deaths.push(d);
        }
        // Those that are over have been told about by now.
        self.deaths.retain(|d| !d.items.is_empty());
        let mut all = std::mem::take(&mut self.deaths);
        for d in &mut all {
            let Some(w) = self.home_of(d.world, d.at.chunk()) else {
                d.running = false;
                continue;
            };
            let c = d.at.chunk();
            d.running = w.chunks.get(&c).is_some_and(|c| c.active);
            let mut found = FxHashSet::default();
            let (mut left, mut ticks) = (Vec::<(u16, i32)>::new(), LIFE);
            for i in 0..25 {
                for e in w.entities.in_chunk(ChunkPos::new(c.x + i % 5 - 2, c.z + i / 5 - 2)).into_iter().filter_map(|i| w.entities.get(i)) {
                    if let Body::Show(s) = &e.body && let Some(g) = &s.grave && d.items.contains(&e.uuid) {
                        found.insert(e.uuid);
                        ticks = if g.until > 0 { (g.until - w.env.game_time).clamp(1, i32::MAX as i64) as i32 } else { i32::MAX };
                        for s in g.items.iter().filter(|s| !s.is_empty()) {
                            match left.iter_mut().find(|l| l.0 == s.item) {
                                Some(l) => l.1 += s.count,
                                None => left.push((s.item, s.count)),
                            }
                        }
                        continue;
                    }
                    let Entity { uuid, body: Body::Item(x), .. } = e else { continue };
                    if !d.items.contains(uuid) || x.stack.is_empty() {
                        continue;
                    }
                    found.insert(*uuid);
                    ticks = ticks.min(LIFE - x.age);
                    match left.iter_mut().find(|l| l.0 == x.stack.item) {
                        Some(l) => l.1 += x.stack.count,
                        None => left.push((x.stack.item, x.stack.count)),
                    }
                }
            }
            (d.items, d.left, d.ticks) = (found, left, ticks);
            // A grave that never falls apart is in no hurry.
            d.running &= ticks != i32::MAX;
        }
        self.deaths = all;
    }

    pub(crate) fn save_deaths(&self) -> Compound {
        let long = |v: u128| [(v >> 64) as i64, v as i64];
        let one = |d: &Death| {
            let ids: Vec<i64> = std::iter::once(d.who).chain(d.items.iter().copied()).flat_map(long).collect();
            let left: Vec<Nbt> = d.left.iter().map(|l| Stack::new(l.0, l.1).nbt().into()).collect();
            Nbt::from(Compound::new().with("world", d.world.name()).with("at", vec![d.at.x, d.at.y, d.at.z]).with("ids", Nbt::LongArray(ids)).with("rest", left).with("ticks", d.ticks))
        };
        Compound::new().with("deaths", self.deaths.iter().map(one).collect::<Vec<_>>())
    }
}

pub(crate) fn load(c: &Compound) -> Vec<Death> {
    let one = |n: &Nbt| {
        let c = n.as_compound()?;
        let ints = |k: &str| match c.get(k) {
            Some(Nbt::IntArray(v)) => v.clone(),
            _ => Vec::new(),
        };
        let mut ids = c.longs("ids")?.chunks_exact(2).map(|p| (p[0] as u64 as u128) << 64 | p[1] as u64 as u128);
        let who = ids.next()?;
        let [x, y, z] = ints("at")[..] else { return None };
        // Worlds of 26.3 have numbers.
        let old = ints("left");
        let old = old.chunks_exact(2).filter_map(|p| Some((vs_data::moved::item(p[0])?, p[1])));
        let left = c.list("rest").iter().filter_map(Nbt::as_compound).map(Stack::read_nbt).map(|s| (s.item, s.count)).chain(old).collect();
        Some(Death { who, world: Dimension::named(c.str("world")?)?, at: BlockPos::new(x, y, z), items: ids.collect(), left, ticks: c.int("ticks")? as i32, running: false })
    };
    c.list("deaths").iter().filter_map(one).collect()
}
