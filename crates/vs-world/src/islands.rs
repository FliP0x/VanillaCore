//! Islands: groups of loaded chunks far enough apart that nothing in one can reach another within a tick.
//!
//! Each island is a `World` of its own that one worker ticks alone. Between ticks they are joined where chunks
//! come close to each other, and split where they no longer do. What still spans several of them (a pet whose
//! owner is far away, say) is left as an errand and done between ticks with everything in one piece.

use crate::entity::Entity;
use crate::nursery::Loaded;
use crate::pos::{BlockPos, ChunkPos, PosExt};
use crate::world::{Shout, To, World};
use rustc_hash::FxHashMap;
use std::sync::{Arc, Mutex};
use vs_data::ids::play_out;
use vs_math::random::RandomSource;
use vs_net::Writer;

/// Something that needs the world in one piece.
pub type Errand = Box<dyn FnOnce(&mut World) + Send + Sync>;

/// Chunks are grouped by squares of four by four. Islands keep at least one empty square between them, 64 blocks.
pub type Cell = (i32, i32);

pub fn cell(c: ChunkPos) -> Cell {
    (c.x >> 2, c.z >> 2)
}

/// Mobs of each category and the area where they may appear, for the limits that hold for the whole dimension.
#[derive(Clone, Copy, Debug, Default)]
pub struct Crowd {
    pub mobs: [i32; 7],
    pub area: i32,
}

/// Hands out entity ids in blocks, so islands never use the same one and need not talk to each other.
#[derive(Debug)]
pub struct Ids(Mutex<(i32, Vec<(i32, i32)>)>);

const BLOCK: i32 = 4096;

impl Default for Ids {
    fn default() -> Self {
        Self(Mutex::new((1, Vec::new())))
    }
}

impl Ids {
    /// A range of unused ids, without the end.
    pub fn some(&self) -> (i32, i32) {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.1.pop().unwrap_or_else(|| {
            s.0 += BLOCK;
            (s.0 - BLOCK, s.0)
        })
    }

    pub fn give_back(&self, r: (i32, i32)) {
        if r.0 < r.1 {
            self.0.lock().unwrap_or_else(|e| e.into_inner()).1.push(r);
        }
    }
}

impl Shout {
    /// Whether players on other islands may have to hear it.
    pub(crate) fn goes_far(&self) -> bool {
        match self.to {
            To::All | To::Loud { .. } => true,
            To::Near { range, .. } => range > 160.0,
            _ => false,
        }
    }
}

/// Which part of a splitting island something belongs to.
struct Parts {
    cells: FxHashMap<Cell, u32>,
    entities: FxHashMap<i32, u32>,
    count: usize,
}

impl Parts {
    /// Places without chunks stay with the largest part, which is number 0.
    fn chunk(&self, c: ChunkPos) -> usize {
        self.cells.get(&cell(c)).map_or(0, |p| *p as usize)
    }

    fn block(&self, p: BlockPos) -> usize {
        self.chunk(p.chunk())
    }

    fn entity(&self, id: i32) -> usize {
        self.entities.get(&id).map_or(0, |p| *p as usize)
    }
}

/// Moves out what does not belong to part 0.
fn deal<T>(list: &mut Vec<T>, part: impl Fn(&T) -> usize, mut give: impl FnMut(usize, T)) {
    if list.iter().all(|x| part(x) == 0) {
        return;
    }
    for x in std::mem::take(list) {
        match part(&x) {
            0 => list.push(x),
            n => give(n - 1, x),
        }
    }
}

impl World {
    /// Whether a chunk is so close that it has to be part of this island.
    pub fn touches(&self, c: ChunkPos) -> bool {
        let (x, z) = cell(c);
        (0..9).any(|i| self.cells.contains_key(&(x + i % 3 - 1, z + i / 3 - 1)))
    }

    /// Takes in a new chunk at the start of the next tick.
    pub fn expect(&mut self, l: Loaded) {
        *self.cells.entry(cell(l.chunk.pos)).or_default() += 1;
        self.arrivals.push(l);
    }

    /// Adds the chunks that have arrived.
    pub fn welcome(&mut self) {
        let now = self.env.game_time;
        for mut l in std::mem::take(&mut self.arrivals) {
            let pos = l.chunk.pos;
            l.chunk.block_ticks.shift(now);
            l.chunk.fluid_ticks.shift(now);
            l.chunk.had_entities = !l.entities.is_empty();
            self.add_chunk(l.chunk);
            if l.new {
                self.awaken(&l.entities);
                crate::spawn::herds(self, pos);
            } else {
                self.load_entities(&l.entities);
            }
            for x in -1..=1 {
                for z in -1..=1 {
                    self.settle_if_ready(ChunkPos::new(pos.x + x, pos.z + z));
                }
            }
            self.centers = None;
        }
    }

    /// An empty island next to this one.
    pub fn fork(&mut self) -> Box<World> {
        let mut w = World::new(self.env.clone(), self.rng.next_long());
        w.entities.share_ids(&self.entities);
        w.sequences = self.sequences.clone();
        w.structures = self.structures.clone();
        w.maps = self.maps.clone();
        w.land = self.land.clone();
        w.tickets = self.tickets.clone();
        w.raids.share_ids(&self.raids);
        (w.tick_order, w.next_ticker) = (self.tick_order, self.next_ticker);
        w.many = true;
        w.helpers = self.helpers.clone();
        Box::new(w)
    }

    /// Joins another island to this one. Both must have delivered their packets.
    pub fn absorb(&mut self, mut o: World) {
        debug_assert!(self.shouts.is_empty() && self.missed.is_empty() && o.missed.is_empty() && o.shouts.is_empty() && o.afar.is_empty());
        self.welcome();
        o.welcome();
        self.deliver();
        o.deliver();
        self.afar.append(&mut o.afar);
        self.chunks.extend(o.chunks);
        for (c, n) in o.cells {
            *self.cells.entry(c).or_default() += n;
        }
        self.loose |= o.loose;
        self.centers = None;
        self.want = true;
        self.tick_order = self.tick_order.max(o.tick_order);
        self.next_ticker = self.next_ticker.max(o.next_ticker);
        self.dark.append(&mut o.dark);
        self.block_chunks.extend(o.block_chunks);
        self.fluid_chunks.extend(o.fluid_chunks);
        self.changed_chunks.append(&mut o.changed_chunks);
        self.tickers.append(&mut o.tickers);
        self.new_tickers.append(&mut o.new_tickers);
        self.path_news.append(&mut o.path_news);
        self.links.append(&mut o.links);
        self.errands.append(&mut o.errands);
        self.charmed.append(&mut o.charmed);
        self.landed.append(&mut o.landed);
        self.feats.append(&mut o.feats);
        self.counted.append(&mut o.counted);
        self.feats_near.append(&mut o.feats_near);
        self.trips.append(&mut o.trips);
        self.journal.append(&mut o.journal);
        self.slain.append(&mut o.slain);
        self.for_plugins.append(&mut o.for_plugins);
        self.sales.append(&mut o.sales);
        self.losses.append(&mut o.losses);
        self.posts.append(&mut o.posts);
        if let (Some(a), Some(b)) = (&mut self.meter, o.meter) {
            a.absorb(b);
        }
        self.events.absorb(o.events);
        // Torches forget from the front, so the oldest has to stay there.
        self.torch_toggles.append(&mut o.torch_toggles);
        self.torch_toggles.make_contiguous().sort_by_key(|t| t.1);
        self.entities.absorb(o.entities);
        self.raids.absorb(o.raids);
        self.fight = self.fight.take().or(o.fight);
        self.ears.absorb(o.ears);
    }

    /// Finds groups of chunks that have lost touch with each other.
    fn parts(&self) -> Option<Parts> {
        let mut starts: Vec<Cell> = self.cells.keys().copied().collect();
        starts.sort_unstable();
        let mut cells: FxHashMap<Cell, u32> = FxHashMap::default();
        let mut sizes: Vec<usize> = Vec::new();
        let mut open = Vec::new();
        for start in starts {
            if cells.contains_key(&start) {
                continue;
            }
            let me = sizes.len() as u32;
            sizes.push(0);
            cells.insert(start, me);
            open.push(start);
            while let Some((x, z)) = open.pop() {
                sizes[me as usize] += 1;
                for i in 0..9 {
                    let n = (x + i % 3 - 1, z + i / 3 - 1);
                    if self.cells.contains_key(&n) && !cells.contains_key(&n) {
                        cells.insert(n, me);
                        open.push(n);
                    }
                }
            }
        }
        if sizes.len() < 2 {
            return None;
        }
        // The largest part stays where it is, since moving costs time.
        let most = (0..sizes.len()).max_by_key(|i| (sizes[*i], std::cmp::Reverse(*i)))? as u32;
        for p in cells.values_mut() {
            *p = if *p == most { 0 } else if *p == 0 { most } else { *p };
        }
        let mut parts = Parts { cells, entities: FxHashMap::default(), count: sizes.len() };
        for id in self.entities.ids() {
            let mut root = self.entities.get(id)?;
            while let Some(v) = root.vehicle.and_then(|v| self.entities.get(v)) {
                root = v;
            }
            let p = parts.chunk(root.chunk()) as u32;
            parts.entities.insert(id, p);
        }
        Some(parts)
    }

    /// Splits off everything that has lost touch.
    pub fn split(&mut self) -> Vec<Box<World>> {
        self.loose = false;
        if self.cells.len() < 2 {
            return Vec::new();
        }
        self.welcome();
        let Some(parts) = self.parts() else { return Vec::new() };
        // Whoever went away loses sight of what they left behind.
        for id in self.entities.players.clone() {
            self.with_entity(id, |w, e| crate::menu::close_if_invalid(e, w));
        }
        let arena = parts.chunk(ChunkPos::new(0, 0));
        if let Some(f) = &mut self.fight {
            f.bar.part(|id| parts.entity(id) == arena, &mut self.shouts);
        }
        self.raids.part_viewers(|at| parts.block(at), |id| parts.entity(id), &mut self.shouts);
        let mut lost: FxHashMap<i32, Vec<i32>> = FxHashMap::default();
        for id in self.entities.ids() {
            let here = parts.entity(id);
            let Some(e) = self.entities.get_mut(id) else { continue };
            e.seen_by.retain(|p| {
                let sees = parts.entity(*p) == here;
                if !sees {
                    lost.entry(*p).or_default().push(id);
                }
                sees
            });
        }
        for (p, ids) in lost {
            for e in ids.iter().filter_map(|i| self.entities.get(*i)).filter(|e| e.kind == vs_data::ids::entity::WITHER) {
                self.shouts.push(Shout { to: To::These(vec![p]), packet: crate::entity::ai::wither::bar(e, 1) });
            }
            let mut w = Writer::packet(play_out::REMOVE_ENTITIES);
            w.varint(ids.len() as i32);
            ids.iter().for_each(|i| _ = w.varint(*i));
            self.shouts.push(Shout { to: To::These(vec![p]), packet: w });
        }
        self.deliver();

        let mut new: Vec<Box<World>> = (1..parts.count).map(|_| self.fork()).collect();
        let away: Vec<ChunkPos> = self.chunks.keys().copied().filter(|c| parts.chunk(*c) != 0).collect();
        for c in away {
            let n = &mut new[parts.chunk(c) - 1];
            if let Some(chunk) = self.chunks.remove(&c) {
                n.chunks.insert(c, chunk);
            }
            if self.block_chunks.remove(&c) {
                n.block_chunks.insert(c);
            }
            if self.fluid_chunks.remove(&c) {
                n.fluid_chunks.insert(c);
            }
        }
        for (c, n) in std::mem::take(&mut self.cells) {
            match parts.cells[&c] {
                0 => &mut self.cells,
                p => &mut new[p as usize - 1].cells,
            }
            .insert(c, n);
        }
        deal(&mut self.dark, |p| parts.block(*p), |n, p| new[n].dark.push(p));
        deal(&mut self.changed_chunks, |c| parts.chunk(*c), |n, c| new[n].changed_chunks.push(c));
        deal(&mut self.tickers, |t| parts.block(t.0), |n, t| new[n].tickers.push(t));
        deal(&mut self.new_tickers, |t| parts.block(t.0), |n, t| new[n].new_tickers.push(t));
        deal(&mut self.path_news, |p| parts.block(*p), |n, p| new[n].path_news.push(p));
        deal(&mut self.links, |l| parts.entity(l.0), |n, l| new[n].links.push(l));
        let mut torches = Vec::from(std::mem::take(&mut self.torch_toggles));
        deal(&mut torches, |t| parts.block(t.0), |n, t| new[n].torch_toggles.push_back(t));
        self.torch_toggles = torches.into();
        let mut events = self.events.take();
        deal(&mut events, |e| parts.block(e.pos), |n, e| new[n].event(e.pos, e.block, e.a, e.b));
        events.into_iter().for_each(|e| self.event(e.pos, e.block, e.a, e.b));
        self.entities.split(|id| parts.entity(id), &mut new);
        self.raids.split(|at| parts.block(at), &mut new);
        if arena != 0 {
            new[arena - 1].fight = self.fight.take();
        }
        self.ears.split(|p| parts.block(p), |id| parts.entity(id), &mut new);
        for w in new.iter_mut().map(|w| &mut **w).chain([self]) {
            w.centers = None;
            w.want = true;
        }
        new
    }

    /// Whether a player is on another island.
    pub fn is_abroad(&self, who: impl Fn(i32, u128) -> bool) -> Option<i32> {
        if !self.many {
            return None;
        }
        self.everyone.iter().find(|(id, u)| who(*id, *u) && self.entities.get(*id).is_none()).map(|p| p.0)
    }

    /// Whether a player is in another dimension.
    pub fn is_elsewhere(&self, id: i32) -> bool {
        self.online.iter().any(|p| p.0 == id) && self.everyone.iter().all(|p| p.0 != id)
    }

    /// Leaves something to be done once all islands are one, right after this tick.
    pub fn errand(&mut self, f: impl FnOnce(&mut World) + Send + Sync + 'static) {
        self.errands.push(Box::new(f));
    }

    /// Where something is that belongs to another island: the places of players and of raids whose village is
    /// loaded over there.
    pub fn strays(&self) -> Vec<ChunkPos> {
        let players = self.entities.players.iter().filter_map(|p| self.entities.get(*p)).map(Entity::chunk);
        let pearls = self.entities.pearls.iter().filter_map(|p| self.entities.get(*p)).map(Entity::chunk);
        let arena = self.fight.iter().map(|_| ChunkPos::new(0, 0));
        players.chain(pearls).chain(self.raids.centers().map(|p| p.chunk())).chain(arena).filter(|c| !self.chunks.contains_key(c)).collect()
    }
}

/// Everyone on the server, as id and account.
pub type Everyone = Arc<Vec<(i32, u128)>>;
