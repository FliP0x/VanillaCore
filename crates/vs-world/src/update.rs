//! Changing blocks, and telling the neighbours about it.

use crate::rare::{self, Rare};
use crate::block_entity::{BlockEntity, Data};
use crate::blocks;
use crate::chunk::Chunk;
use crate::pos::{BlockPos, Dir, MIN_Y, PosExt};
use crate::schedule::{Tick, priority};
use crate::world::{Shout, To, World};
use rustc_hash::FxHashSet;
use std::collections::VecDeque;
use vs_data::ids::{Kind, block, play_out, sound};
use vs_data::{AIR, State, data, default_state};
use vs_net::Writer;

/// Flags for `World::set`, as in Mojang's code since contraptions rely on every combination.
pub mod flag {
    pub const NEIGHBORS: u32 = 1;
    pub const CLIENTS: u32 = 2;
    pub const ALL: u32 = 3;
    pub const NO_SHAPES: u32 = 16;
    pub const NO_DROPS: u32 = 32;
    pub const MOVED: u32 = 64;
    pub const NO_WIRE_SHAPES: u32 = 128;
    pub const KEEP_CONTENTS: u32 = 256;
    pub const NO_ON_PLACE: u32 = 512;
}

/// How far shape updates may spread from one change.
const SHAPE_LIMIT: i32 = 512;
/// Neighbour updates triggered by each other before the server gives up.
const MAX_CHAIN: usize = 1_000_000;

#[derive(Clone, Copy, Debug)]
enum Update {
    Shape { at: BlockPos, dir: Dir, from: State, flags: u32, limit: i32 },
    One { at: BlockPos, source: u16 },
    Known { at: BlockPos, state: State, source: u16, moved: bool },
    Around { center: BlockPos, source: u16, skip: Option<Dir>, next: u8 },
}

/// Neighbour updates run depth first, without recursion.
#[derive(Debug, Default)]
pub struct Updates {
    stack: Vec<Update>,
    added: Vec<Update>,
    count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Event {
    pub pos: BlockPos,
    pub block: u16,
    pub a: u8,
    pub b: u8,
}

/// Block events in order, each at most once.
#[derive(Debug, Default)]
pub struct Events {
    queue: VecDeque<Event>,
    present: FxHashSet<Event>,
}

impl Events {
    pub fn take(&mut self) -> Vec<Event> {
        self.present.clear();
        self.queue.drain(..).collect()
    }

    pub fn absorb(&mut self, o: Events) {
        self.queue.extend(o.queue);
        self.present.extend(o.present);
    }
}

impl World {
    /// `Level.setBlock`. Returns whether anything changed.
    #[inline]
    pub fn set(&mut self, p: BlockPos, s: State, flags: u32) -> bool {
        self.set_limited(p, s, flags, SHAPE_LIMIT)
    }

    /// The usual way to change a block: neighbours and clients hear about it.
    #[inline]
    pub fn set_all(&mut self, p: BlockPos, s: State) -> bool {
        self.set_limited(p, s, flag::ALL, SHAPE_LIMIT)
    }

    pub fn set_limited(&mut self, p: BlockPos, s: State, flags: u32, limit: i32) -> bool {
        if self.making.is_some() {
            return self.make(p, s, flags);
        }
        if self.wary != crate::plugins::Wary::No && !self.agrees(p, s) {
            return false;
        }
        let Some(old) = self.put(p, s) else { return false };
        let changed = !old.is(s.block());
        let moved = flags & flag::MOVED != 0;
        if changed && old.has_block_entity() && !blocks::keeps_contents(old, s) {
            if flags & flag::KEEP_CONTENTS == 0 {
                blocks::before_removal(self, p, old);
            }
            match self.remove_block_entity(p).map(|e| e.data) {
                Some(Data::Beacon(b)) => {
                    if b.levels > 0 {
                        self.rarely(None, Rare::Shines, |w, _| vs_plugin::kit::Event { number: 0.0, ..rare::at(w, p) });
                    }
                    self.sound_at(None, p.center(), sound::BLOCK_BEACON_DEACTIVATE, Source::Blocks, 1.0, 1.0);
                }
                Some(Data::Items(_)) if old.kind() == Kind::JukeboxBlock => blocks::container::silence(self, p),
                _ => {}
            }
        }
        if flags & (flag::NEIGHBORS | flag::MOVED) != 0 && (changed || blocks::rails::is_rail(s)) {
            blocks::removed(self, old, p, moved);
        }
        // From here on, the block may already have been replaced again by its own side effects.
        if !self.get(p).is(s.block()) {
            return false;
        }
        if flags & flag::NO_ON_PLACE == 0 {
            blocks::placed(self, s, p, old, moved);
        }
        if s.has_block_entity() && self.get(p).is(s.block()) {
            match self.block_entity(p) {
                Some(e) => e.state = s,
                None => {
                    if let Some(d) = blocks::new_block_entity(s) {
                        self.set_block_entity(p, s, d);
                    }
                }
            }
        }

        if self.get(p) == s {
            if flags & flag::CLIENTS != 0 {
                self.show(p);
            }
            if flags & flag::NEIGHBORS != 0 {
                self.update_around(p, old.block());
                if s.has_analog() {
                    self.update_comparators(p, s.block());
                }
            }
            if flags & flag::NO_SHAPES == 0 && limit > 0 {
                let flags = flags & !(flag::NEIGHBORS | flag::NO_DROPS);
                blocks::wire::far_shapes(self, old, p, flags, limit - 1);
                self.shapes_around(p, s, flags, limit - 1);
                blocks::wire::far_shapes(self, s, p, flags, limit - 1);
            }
        }
        true
    }

    /// Marks a block for sending to the clients that see it.
    pub fn show(&mut self, p: BlockPos) {
        if !self.inside(p.y) {
            return;
        }
        if let Some(c) = self.chunks.get_mut(&p.chunk()) {
            if c.changed.is_empty() {
                self.changed_chunks.push(p.chunk());
            }
            c.changed.push(Chunk::key(p));
        }
    }

    /// `removeBlock`: leaves the fluid that was in the block.
    pub fn remove(&mut self, p: BlockPos, moved: bool) -> bool {
        let s = self.get(p).fluid_block();
        self.set(p, s, flag::ALL | if moved { flag::MOVED } else { 0 })
    }

    pub fn destroy(&mut self, p: BlockPos, drops: bool) -> bool {
        self.destroy_limited(p, drops, SHAPE_LIMIT)
    }

    fn destroy_limited(&mut self, p: BlockPos, drops: bool, limit: i32) -> bool {
        let s = self.get(p);
        if s.is_air() || self.wary != crate::plugins::Wary::No && !self.agrees(p, s.fluid_block()) {
            return false;
        }
        let mut drops = drops;
        if rare::on(Rare::Destroy) {
            let ev = vs_plugin::kit::Event { screen: crate::paper::state_name(s.fluid_block()), number: drops as i32 as f64, ..rare::at(self, p) };
            match self.rare(None, Rare::Destroy, ev) {
                Some(ev) => drops = ev.number != 0.0,
                None => return false,
            }
        }
        if !matches!(s.kind(), Kind::FireBlock | Kind::SoulFireBlock) {
            self.level_event(None, 2001, p, s.0 as i32);
        }
        if drops {
            self.drop_block(s, p);
        }
        let done = self.set_limited(p, s.fluid_block(), flag::ALL, limit);
        if done {
            self.tell(vs_data::ids::game_event::BLOCK_DESTROY, crate::pos::PosExt::center(p), crate::sculk::Cause::default().on(s));
        }
        done
    }

    /// Shape updates from a changed block to its six neighbours.
    pub fn shapes_around(&mut self, p: BlockPos, s: State, flags: u32, limit: i32) {
        for d in Dir::SHAPE_ORDER {
            self.shape_update(p.rel(d), d.opposite(), s, flags, limit);
        }
    }

    /// Tells the block at `at` that its neighbour in direction `dir` is now `from`.
    pub fn shape_update(&mut self, at: BlockPos, dir: Dir, from: State, flags: u32, limit: i32) {
        self.queue(Update::Shape { at, dir, from, flags, limit });
    }

    pub fn update_around(&mut self, p: BlockPos, source: u16) {
        if self.making.is_some() {
            return;
        }
        self.queue(Update::Around { center: p, source, skip: None, next: 0 });
    }

    pub fn update_around_except(&mut self, p: BlockPos, source: u16, skip: Dir) {
        self.queue(Update::Around { center: p, source, skip: Some(skip), next: 0 });
    }

    pub fn update_one(&mut self, p: BlockPos, source: u16) {
        self.queue(Update::One { at: p, source });
    }

    pub fn update_known(&mut self, p: BlockPos, state: State, source: u16, moved: bool) {
        self.queue(Update::Known { at: p, state, source, moved });
    }

    /// Comparators next to a container, or behind a full block next to it.
    pub fn update_comparators(&mut self, p: BlockPos, source: u16) {
        for d in Dir::HORIZONTAL {
            let mut at = p.rel(d);
            let mut s = self.get(at);
            if !s.is(block::COMPARATOR) && s.conductor() {
                at = at.rel(d);
                s = self.get(at);
            }
            if s.is(block::COMPARATOR) {
                self.update_known(at, s, source, false);
            }
        }
    }

    #[inline]
    fn queue(&mut self, u: Update) {
        let running = self.updates.count > 0;
        let room = self.updates.count < MAX_CHAIN;
        self.updates.count += 1;
        if room {
            if running { self.updates.added.push(u) } else { self.updates.stack.push(u) }
        }
        if !running {
            self.run_updates();
            self.updates.count = 0;
        }
    }

    fn run_updates(&mut self) {
        while let Some(mut u) = self.updates.stack.pop() {
            loop {
                let more = self.run_update(&mut u);
                if self.updates.added.is_empty() && more {
                    continue;
                }
                if more {
                    self.updates.stack.push(u);
                }
                break;
            }
            while let Some(a) = self.updates.added.pop() {
                self.updates.stack.push(a);
            }
        }
    }

    /// Runs one step. Returns whether the update has more steps.
    fn run_update(&mut self, u: &mut Update) -> bool {
        match u {
            Update::Shape { at, dir, from, flags, limit } => {
                let s = self.get(*at);
                if *flags & flag::NO_WIRE_SHAPES == 0 || !s.is(block::REDSTONE_WIRE) {
                    let new = blocks::shape(self, s, *at, *dir, *from);
                    // Of all the neighbours that hear of something, plugins only learn of those that become another.
                    if new != s && rare::on(Rare::Physics) {
                        let (at, by, now) = (*at, at.rel(*dir), crate::paper::state_name(*from));
                        if !self.rare_ok(None, Rare::Physics, |w, _| vs_plugin::kit::Event { screen: now, to: Some(rare::spot(w, by.center())), ..rare::at(w, at) }) {
                            return false;
                        }
                    }
                    self.replace(*at, s, new, *flags, *limit);
                }
                false
            }
            Update::One { at, source } => {
                let s = self.get(*at);
                blocks::neighbor(self, s, *at, *source, false);
                false
            }
            Update::Known { at, state, source, moved } => {
                blocks::neighbor(self, *state, *at, *source, *moved);
                false
            }
            Update::Around { center, source, skip, next } => {
                let skipped = |n: u8| Dir::UPDATE_ORDER.get(n as usize).copied() == *skip && skip.is_some();
                if skipped(*next) {
                    *next += 1;
                }
                let at = center.rel(Dir::UPDATE_ORDER[*next as usize]);
                *next += 1;
                let s = self.get(at);
                blocks::neighbor(self, s, at, *source, false);
                if skipped(*next) {
                    *next += 1;
                }
                (*next as usize) < Dir::UPDATE_ORDER.len()
            }
        }
    }

    /// `Block.updateOrDestroy`.
    pub fn replace(&mut self, p: BlockPos, old: State, new: State, flags: u32, limit: i32) {
        if new == old {
        } else if new.is_air() {
            self.destroy_limited(p, flags & flag::NO_DROPS == 0, limit);
        } else {
            self.set_limited(p, new, flags & !flag::NO_DROPS, limit);
        }
    }

    pub fn replace_all(&mut self, p: BlockPos, old: State, new: State, flags: u32) {
        self.replace(p, old, new, flags, SHAPE_LIMIT);
    }

    /// `Block.updateFromNeighbourShapes`.
    pub fn fit(&mut self, s: State, p: BlockPos) -> State {
        Dir::SHAPE_ORDER.into_iter().fold(s, |s, d| {
            let n = self.get(p.rel(d));
            blocks::shape(self, s, p, d, n)
        })
    }

    // ---- scheduled ticks ----

    #[inline]
    pub fn schedule(&mut self, p: BlockPos, b: u16, delay: i32) {
        self.schedule_with(p, b, delay, priority::NORMAL);
    }

    pub fn schedule_with(&mut self, p: BlockPos, b: u16, delay: i32, priority: i8) {
        self.add_tick(p, b, delay, priority, false);
    }

    pub fn schedule_fluid(&mut self, p: BlockPos, fluid: u8, delay: i32) {
        self.add_tick(p, fluid as u16, delay, priority::NORMAL, true);
    }

    pub fn schedule_water(&mut self, p: BlockPos) {
        self.schedule_fluid(p, vs_data::ids::fluid::WATER, 5);
    }

    fn add_tick(&mut self, p: BlockPos, what: u16, delay: i32, priority: i8, fluid: bool) {
        self.tick_order += 1;
        if !self.inside(p.y) {
            return;
        }
        let t = Tick { time: self.env.game_time + delay as i64, priority, order: self.tick_order, key: Chunk::key(p), what };
        let at = p.chunk();
        let Some(c) = self.chunks.get_mut(&at) else { return };
        let (q, waiting) = if fluid { (&mut c.fluid_ticks, &mut self.fluid_chunks) } else { (&mut c.block_ticks, &mut self.block_chunks) };
        if q.is_empty() {
            waiting.insert(at);
        }
        q.add(t);
        c.unsaved = true;
    }

    pub fn is_scheduled(&self, p: BlockPos, b: u16) -> bool {
        self.inside(p.y) && self.chunk(p).is_some_and(|c| c.block_ticks.has(Chunk::key(p), b))
    }

    /// Whether the block will still tick during the current game tick.
    #[inline]
    pub fn ticks_now(&mut self, p: BlockPos, b: u16) -> bool {
        self.running_blocks.has(p, b)
    }

    pub fn run_scheduled(&mut self, fluid: bool) {
        const MAX: usize = 65536;
        let now = self.env.game_time;
        let (chunks, run) = if fluid { (&mut self.fluid_chunks, &mut self.running_fluids) } else { (&mut self.block_chunks, &mut self.running_blocks) };
        let world_chunks = &mut self.chunks;
        chunks.retain(|at| {
            let Some(c) = world_chunks.get_mut(at) else { return false };
            if !c.active {
                return true;
            }
            let base = BlockPos::new(at.x * 16, MIN_Y, at.z * 16);
            let q = if fluid { &mut c.fluid_ticks } else { &mut c.block_ticks };
            run.collect(q, now, |k| {
                let k = k as i32;
                base.add(k & 15, (k >> 12) * 16 + (k >> 8 & 15), k >> 4 & 15)
            });
            !q.is_empty()
        });
        run.sort();
        for (priority, order, p, what) in run.cut(MAX) {
            let c = world_chunks.get_mut(&p.chunk()).expect("the tick was just taken from this chunk");
            let q = if fluid { &mut c.fluid_ticks } else { &mut c.block_ticks };
            q.add(Tick { time: now, priority, order, key: Chunk::key(p), what });
            chunks.insert(p.chunk());
        }
        if fluid {
            while let Some((p, what)) = self.running_fluids.pop() {
                let s = self.get(p);
                if s.info().fluid as u16 == what {
                    let since = self.clock();
                    blocks::fluid::tick(self, s, p);
                    self.clocked_at(p, since);
                }
            }
        } else {
            while let Some((p, what)) = self.running_blocks.pop() {
                let s = self.get(p);
                if s.is(what) {
                    let since = self.clock();
                    blocks::tick(self, s, p);
                    self.clocked_at(p, since);
                }
            }
        }
    }

    // ---- block events ----

    pub fn event(&mut self, pos: BlockPos, block: u16, a: u8, b: u8) {
        let e = Event { pos, block, a, b };
        if self.events.present.insert(e) {
            self.events.queue.push_back(e);
        }
    }

    pub fn run_events(&mut self) {
        let mut later = Vec::new();
        while let Some(e) = self.events.queue.pop_front() {
            self.events.present.remove(&e);
            if !self.chunk(e.pos).is_some_and(|c| c.active) {
                later.push(e);
                continue;
            }
            let s = self.get(e.pos);
            let since = self.clock();
            let done = s.is(e.block) && blocks::event(self, s, e.pos, e.a, e.b);
            self.clocked_at(e.pos, since);
            if done {
                let mut w = Writer::packet(play_out::BLOCK_EVENT);
                w.pos(e.pos.x, e.pos.y, e.pos.z).u8(e.a).u8(e.b).varint(e.block as i32);
                self.shout(None, e.pos.corner(), 64.0, w);
            }
        }
        for e in later {
            self.event(e.pos, e.block, e.a, e.b);
        }
    }

    // ---- block entities ----

    pub fn block_entity(&mut self, p: BlockPos) -> Option<&mut BlockEntity> {
        if !self.inside(p.y) {
            return None;
        }
        self.chunks.get_mut(&p.chunk())?.entities.get_mut(&Chunk::key(p))
    }

    pub fn block_data(&self, p: BlockPos) -> Option<&Data> {
        if !self.inside(p.y) {
            return None;
        }
        self.chunk(p)?.entities.get(&Chunk::key(p)).map(|e| &e.data)
    }

    pub fn block_entity_ref(&self, p: BlockPos) -> Option<&BlockEntity> {
        if self.inside(p.y) { self.chunk(p)?.entities.get(&Chunk::key(p)) } else { None }
    }

    pub fn set_block_entity(&mut self, p: BlockPos, state: State, data: Data) {
        if matches!(data, Data::Listener(_) | Data::Spreader(_)) {
            self.ears.add(p);
        }
        let ticks = blocks::entity_ticks(&data);
        let Some(c) = self.chunks.get_mut(&p.chunk()) else { return };
        let key = Chunk::key(p);
        // A replaced entity hands its place in the order to the new one.
        let mut ticker = c.entities.get(&key).map_or(0, |e| e.ticker);
        if ticks && ticker == 0 {
            self.next_ticker += 1;
            ticker = self.next_ticker;
            self.new_tickers.push((p, ticker));
        }
        c.entities.insert(key, BlockEntity { state, data, ticker: if ticks { ticker } else { 0 } });
        c.unsaved = true;
    }

    pub fn remove_block_entity(&mut self, p: BlockPos) -> Option<BlockEntity> {
        let c = self.chunks.get_mut(&p.chunk())?;
        c.unsaved = true;
        c.entities.remove(&Chunk::key(p))
    }

    /// Type number and content of a block entity, as clients see it.
    pub fn shown_block_entity(&self, p: BlockPos) -> Option<(i32, vs_net::nbt::Compound)> {
        let e = self.chunk(p)?.entities.get(&Chunk::key(p))?;
        Some((crate::block_entity::type_of(self.get(p))? as i32, e.shown()))
    }

    pub fn tick_block_entities(&mut self) {
        let mut list = std::mem::take(&mut self.tickers);
        list.append(&mut self.new_tickers);
        list.retain(|&(p, ticker)| {
            let Some(c) = self.chunks.get(&p.chunk()) else { return false };
            let Some(e) = c.entities.get(&Chunk::key(p)) else { return false };
            if e.ticker != ticker {
                return false;
            }
            if c.active && self.env.border().has(p) {
                let since = self.clock();
                blocks::tick_entity(self, p);
                self.clocked_at(p, since);
            }
            true
        });
        self.tickers = list;
    }

    // ---- sound and effects ----

    /// Sends a packet to everyone within `range`, except one player.
    pub fn shout(&mut self, except: Option<i32>, at: [f64; 3], range: f64, packet: Writer) {
        if self.making.is_some() {
            return;
        }
        self.shouts.push(Shout { to: To::Near { except, at, range }, packet });
    }

    pub fn level_event(&mut self, except: Option<i32>, kind: i32, p: BlockPos, value: i32) {
        let mut w = Writer::packet(play_out::LEVEL_EVENT);
        w.i32(kind).pos(p.x, p.y, p.z).i32(value).bool(false);
        self.shout(except, p.corner(), 64.0, w);
    }

    /// `globalLevelEvent`: everyone on the server hears it.
    pub fn global_event(&mut self, kind: i32, p: BlockPos) {
        if self.env.rules.global_sounds {
            self.shouts.push(Shout { to: To::Loud { kind, at: p, home: self.env.dimension }, packet: Writer::new() });
        } else {
            self.level_event(None, kind, p, 0);
        }
    }

    pub fn sound(&mut self, except: Option<i32>, p: BlockPos, sound: impl Into<i32>, volume: f32, pitch: f32) {
        self.sound_at(except, p.center(), sound, Source::Blocks, volume, pitch);
    }

    pub fn sound_at(&mut self, except: Option<i32>, at: [f64; 3], sound: impl Into<i32>, source: Source, volume: f32, pitch: f32) {
        let mut w = Writer::packet(play_out::SOUND);
        w.varint(sound.into() + 1).varint(source as i32);
        at.iter().for_each(|c| _ = w.i32((c * 8.0) as i32));
        self.sound_seed = self.sound_seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
        w.f32(volume).f32(pitch).i64(self.sound_seed);
        self.shout(except, at, if volume > 1.0 { 16.0 * volume as f64 } else { 16.0 }, w);
    }

}

#[derive(Clone, Copy, Debug)]
#[repr(u8)]
pub enum Source {
    Master,
    Music,
    Records,
    Weather,
    Blocks,
    Hostile,
    Neutral,
    Players,
    Ambient,
    Voice,
    Ui,
}

/// The fluid inside a block, as a block of its own.
pub trait FluidBlock {
    fn fluid_block(self) -> State;
}

impl FluidBlock for State {
    #[inline]
    fn fluid_block(self) -> State {
        if !self.has_fluid() {
            AIR
        } else if self.is_liquid_block() {
            self
        } else {
            default_state(if self.is_lava() { block::LAVA } else { block::WATER })
        }
    }
}

/// Name of a block, for messages.
pub fn name(b: u16) -> &'static str {
    &data().blocks[b as usize].name
}
