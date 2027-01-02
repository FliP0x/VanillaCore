//! Water and lava.

use super::face_cover;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::ids::{BlockTag as T, Kind, Prop, block, fluid, game_event, sound};
use vs_data::{AIR, State, default_state};

/// Water or lava, with the numbers that differ between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fluid {
    lava: bool,
}

const WATER: Fluid = Fluid { lava: false };
const LAVA: Fluid = Fluid { lava: true };

/// What a fluid block holds: height 1 to 8, still or not, falling or not. Height 0 is no fluid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Level {
    amount: u8,
    source: bool,
    falling: bool,
}

const EMPTY: Level = Level { amount: 0, source: false, falling: false };

impl Fluid {
    pub fn of(s: State) -> Option<Fluid> {
        match s.info().fluid {
            0 => None,
            fluid::LAVA => Some(LAVA),
            _ => Some(WATER),
        }
    }

    #[inline]
    fn is_in(self, s: State) -> bool {
        if self.lava { s.is_lava() } else { s.is_water() }
    }

    #[inline]
    fn source_in(self, s: State) -> bool {
        self.is_in(s) && s.is_source()
    }

    fn drop_off(self, w: &World) -> i32 {
        if self.lava && !w.env.is_hot() { 2 } else { 1 }
    }

    fn reach(self, w: &World) -> i32 {
        if self.lava && !w.env.is_hot() { 2 } else { 4 }
    }

    pub fn delay(self, w: &World) -> i32 {
        match (self.lava, w.env.is_hot()) {
            (false, _) => 5,
            (true, true) => 10,
            (true, false) => 30,
        }
    }

    fn block(self, l: Level) -> State {
        if l.amount == 0 {
            return AIR;
        }
        let level = if l.source { 0 } else { 8 - l.amount + if l.falling { 8 } else { 0 } };
        default_state(if self.lava { block::LAVA } else { block::WATER }).with(Prop::Level, level)
    }

    fn id(self) -> u8 {
        if self.lava { fluid::LAVA } else { fluid::WATER }
    }
}

fn level_of(s: State) -> Level {
    let falling = s.is_liquid_block() && s.val(Prop::Level) >= 8;
    Level { amount: s.info().fluid_amount, source: s.is_source(), falling }
}

/// Blocks that take in water themselves instead of being washed away.
pub fn holds_liquid(s: State) -> bool {
    use Kind::*;
    s.get(Prop::Waterlogged).is_some()
        || matches!(s.kind(), KelpBlock | KelpPlantBlock | SeagrassBlock | TallSeagrassBlock)
}

/// `LiquidBlockContainer.canPlaceLiquid`.
fn takes(s: State, f: Fluid, source: bool) -> bool {
    use Kind::*;
    if !holds_liquid(s) {
        return true;
    }
    match s.kind() {
        KelpBlock | KelpPlantBlock | SeagrassBlock | TallSeagrassBlock | BarrierBlock => false,
        SlabBlock | WeatheringCopperSlabBlock if s.val(Prop::Type) == vs_data::ids::val::DOUBLE => false,
        _ => !f.lava && source,
    }
}

/// Puts water into a block that can hold it. Returns whether that worked.
pub fn fill(w: &mut World, s: State, p: BlockPos, source_water: bool) -> bool {
    if !source_water || !takes(s, WATER, true) || s.on(Prop::Waterlogged) {
        return false;
    }
    let mut new = s.with_bool(Prop::Waterlogged, true);
    let sound = match s.kind() {
        Kind::CampfireBlock => sound::ENTITY_GENERIC_EXTINGUISH_FIRE,
        Kind::CandleBlock => sound::BLOCK_CANDLE_EXTINGUISH,
        _ => 0,
    };
    if sound != 0 && s.on(Prop::Lit) {
        new = new.with_bool(Prop::Lit, false);
        w.sound(None, p, sound, 1.0, 1.0);
        w.notice(game_event::BLOCK_CHANGE, p);
    }
    w.set_all(p, new);
    w.schedule_water(p);
    true
}

fn can_hold_any(s: State) -> bool {
    holds_liquid(s) || s.tag(T::WashedAwayByFluids)
}

/// Whether the shapes of both blocks leave a gap between them.
#[inline]
fn passes(d: Dir, from: State, to: State) -> bool {
    let (a, b) = (from.info().collision, to.info().collision);
    if a == b && from.collision().is_empty() {
        return true;
    }
    if super::full_collision(from) || super::full_collision(to) {
        return false;
    }
    if from.collision().is_empty() && to.collision().is_empty() {
        return true;
    }
    !face_cover(a, b, d)
}

struct Spread<'a> {
    w: &'a World,
    f: Fluid,
}

impl Spread<'_> {
    /// `canMaybePassThrough`.
    fn may_pass(&self, d: Dir, from: State, to: State) -> bool {
        !self.f.source_in(to) && can_hold_any(to) && passes(d, from, to)
    }

    fn is_hole(&self, top: State, p: BlockPos) -> bool {
        let below = self.w.get(p.rel(Dir::Down));
        passes(Dir::Down, top, below) && (self.f.is_in(below) || can_hold_any(below) && takes(below, self.f, false))
    }

    /// `getNewLiquid`: what the neighbours make of position `p`.
    fn new_level(&self, p: BlockPos, s: State) -> Level {
        let (mut best, mut sources) = (0, 0);
        for d in Dir::HORIZONTAL {
            let n = self.w.get(p.rel(d));
            if self.f.is_in(n) && passes(d, s, n) {
                sources += n.is_source() as i32;
                best = best.max(n.info().fluid_amount as i32);
            }
        }
        if sources >= 2 && if self.f.lava { self.w.env.rules.lava_sources } else { self.w.env.rules.water_sources } {
            let below = self.w.get(p.rel(Dir::Down));
            if below.solid() || self.f.source_in(below) {
                return Level { amount: 8, source: true, falling: false };
            }
        }
        let above = self.w.get(p.rel(Dir::Up));
        if self.f.is_in(above) && passes(Dir::Up, s, above) {
            return Level { amount: 8, source: false, falling: true };
        }
        let amount = best - self.f.drop_off(self.w);
        if amount <= 0 { EMPTY } else { Level { amount: amount as u8, source: false, falling: false } }
    }

    /// Steps to the nearest drop, searching breadth first. The search space is small, so a grid is enough.
    fn slope(&self, origin: BlockPos, first: Dir, start: State) -> i32 {
        const SIZE: usize = 11;
        let mut seen = [false; SIZE * SIZE];
        let cell = |p: BlockPos| (p.x - origin.x + 5) as usize * SIZE + (p.z - origin.z + 5) as usize;
        let mut edge = vec![(origin.rel(first), start)];
        // Mojang walks every path but only refuses to turn straight back, so the way through the origin counts.
        seen[cell(origin.rel(first))] = true;
        for pass in 1..=self.f.reach(self.w) {
            let mut next = Vec::with_capacity(edge.len() * 2);
            for (p, s) in edge {
                for d in Dir::HORIZONTAL {
                    if pass == 1 && d == first.opposite() {
                        continue;
                    }
                    let to = p.rel(d);
                    if seen[cell(to)] {
                        continue;
                    }
                    let n = self.w.get(to);
                    if !self.may_pass(d, s, n) || !takes(n, self.f, false) {
                        continue;
                    }
                    if self.is_hole(n, to) {
                        return pass;
                    }
                    seen[cell(to)] = true;
                    next.push((to, n));
                }
            }
            edge = next;
        }
        1000
    }

    /// `getSpread`: the sides the fluid flows to.
    fn sides(&self, p: BlockPos, s: State) -> Vec<(Dir, Level)> {
        let mut lowest = 1000;
        let mut out = Vec::with_capacity(4);
        for d in Dir::HORIZONTAL {
            let at = p.rel(d);
            let n = self.w.get(at);
            if !self.may_pass(d, s, n) || self.w.fenced(p, at) {
                continue;
            }
            let new = self.new_level(at, n);
            if !takes(n, self.f, new.source) {
                continue;
            }
            let far = if self.is_hole(n, at) { 0 } else { self.slope(p, d, n) };
            if far < lowest {
                out.clear();
            }
            if far <= lowest {
                if self.gives_way(n, at, Dir::North) {
                    out.push((d, new));
                }
                lowest = far;
            }
        }
        out.sort_by_key(|(d, _)| d.id());
        out
    }

    /// `FluidState.canBeReplacedWith`.
    fn gives_way(&self, there: State, p: BlockPos, d: Dir) -> bool {
        if !there.has_fluid() {
            true
        } else if there.is_lava() {
            let full = self.w.get(p.rel(Dir::Up)).is_lava();
            !self.f.lava && (full || there.info().fluid_amount as f32 / 9.0 >= 0.444_444_45)
        } else {
            d == Dir::Down && self.f.lava
        }
    }
}

fn spread_to(w: &mut World, f: Fluid, p: BlockPos, there: State, d: Dir, new: Level) {
    if !crate::plugins::allow_here(w, vs_plugin::kit::On::Flow, p) {
        return;
    }
    if f.lava && d == Dir::Down && there.is_water() {
        if there.is_liquid_block() {
            w.set_all(p, default_state(block::STONE));
        }
        w.level_event(None, 1501, p, 0);
        return;
    }
    if holds_liquid(there) {
        fill(w, there, p, !f.lava && new.source);
        return;
    }
    if !there.is_air() {
        if f.lava {
            w.level_event(None, 1501, p, 0);
        }
        crate::rare::broken_by(p.rel(d.opposite()), || w.destroy(p, true));
    }
    w.set_all(p, f.block(new));
}

fn spread(w: &mut World, f: Fluid, p: BlockPos, s: State, level: Level) {
    let below = p.rel(Dir::Down);
    let b = w.get(below);
    let q = Spread { w, f };
    if q.may_pass(Dir::Down, s, b) {
        let new = q.new_level(below, b);
        if q.gives_way(b, below, Dir::Down) && takes(b, f, new.source) {
            spread_to(w, f, below, b, Dir::Down, new);
            let sources = Dir::HORIZONTAL.iter().filter(|d| f.source_in(w.get(p.rel(**d)))).count();
            if sources >= 3 {
                spread_sides(w, f, p, s, level);
            }
            return;
        }
    }
    let hole = passes(Dir::Down, s, b) && (f.is_in(b) || can_hold_any(b) && takes(b, f, false));
    if level.source || !hole {
        spread_sides(w, f, p, s, level);
    }
}

fn spread_sides(w: &mut World, f: Fluid, p: BlockPos, s: State, level: Level) {
    let amount = if level.falling { 7 } else { level.amount as i32 - f.drop_off(w) };
    if amount <= 0 {
        return;
    }
    for (d, new) in (Spread { w, f }).sides(p, s) {
        let at = p.rel(d);
        let there = w.get(at);
        spread_to(w, f, at, there, d, new);
    }
}

pub fn tick(w: &mut World, s: State, p: BlockPos) {
    let Some(f) = Fluid::of(s) else { return };
    let (mut state, mut level) = (s, level_of(s));
    if !level.source {
        let new = Spread { w, f }.new_level(p, s);
        let mut delay = f.delay(w);
        if f.lava && new.amount > 0 && !level.falling && !new.falling {
            let covered = w.get(p.rel(Dir::Up)).is_lava();
            if !covered && new.amount > level.amount && w.random(4) != 0 {
                delay *= 4;
            }
        }
        if new.amount == 0 {
            (state, level) = (AIR, EMPTY);
            w.set_all(p, AIR);
        } else if new != level {
            state = f.block(new);
            level = new;
            w.set_all(p, state);
            w.schedule_fluid(p, f.id(), delay);
        }
    }
    if level.amount > 0 {
        spread(w, f, p, state, level);
    }
}

// ---- the liquid block ----

fn takes_bubbles(s: State) -> bool {
    s.is_water_source() && s.is_liquid_block()
}

fn makes_bubbles(below: State) -> bool {
    below.tag(T::EnablesBubbleColumnDragDown) || below.tag(T::EnablesBubbleColumnPushUp)
}

/// Lava turns to stone next to water, water to brittle ice next to blue ice. Returns whether the fluid is still there and may flow.
fn still_flows(w: &mut World, s: State, p: BlockPos) -> bool {
    if !s.is_lava() {
        let freezes = Dir::HORIZONTAL.iter().any(|d| w.get(p.rel(*d)).is(block::BLUE_ICE));
        if freezes {
            w.set_all(p, default_state(block::BRITTLE_ICE));
        }
        return !freezes;
    }
    let soul = w.get(p.rel(Dir::Down)).is(block::SOUL_SOIL);
    // Everything but below, in the order Mojang looks: up, north, south, west, east.
    for d in [Dir::Up, Dir::North, Dir::South, Dir::West, Dir::East] {
        let n = w.get(p.rel(d));
        let to = if n.is_water() {
            if w.get(p).is_source() { block::OBSIDIAN } else { block::COBBLESTONE }
        } else if soul && n.is(block::BLUE_ICE) {
            block::BASALT
        } else {
            continue;
        };
        w.set_all(p, default_state(to));
        w.level_event(None, 1501, p, 0);
        return false;
    }
    true
}

/// A liquid was placed, or something next to it changed.
pub fn check(w: &mut World, s: State, p: BlockPos) {
    if still_flows(w, s, p) {
        schedule(w, s, p);
    }
    if takes_bubbles(s) && makes_bubbles(w.get(p.rel(Dir::Down))) {
        w.schedule(p, s.block(), 20);
    }
}

pub fn schedule(w: &mut World, s: State, p: BlockPos) {
    if let Some(f) = Fluid::of(s) {
        let delay = f.delay(w);
        w.schedule_fluid(p, s.info().fluid, delay);
    }
}

pub fn shape(w: &mut World, s: State, p: BlockPos, d: Dir, n: State) {
    if s.is_source() || n.is_source() {
        schedule(w, s, p);
    }
    if d == Dir::Down && takes_bubbles(s) && makes_bubbles(n) {
        w.schedule(p, s.block(), 20);
    }
}

pub fn can_occupy(s: State) -> bool {
    s.is(block::BUBBLE_COLUMN) || takes_bubbles(s)
}

/// `BubbleColumnBlock.updateColumn`.
pub fn update_column(w: &mut World, p: BlockPos) {
    let here = w.get(p);
    if !can_occupy(here) {
        return;
    }
    let below = w.get(p.rel(Dir::Down));
    let column = default_state(block::BUBBLE_COLUMN);
    let new = if below.is(block::BUBBLE_COLUMN) {
        below
    } else if below.tag(T::EnablesBubbleColumnPushUp) {
        column.with_bool(Prop::Drag, false)
    } else if below.tag(T::EnablesBubbleColumnDragDown) {
        column.with_bool(Prop::Drag, true)
    } else if here.is(block::BUBBLE_COLUMN) {
        default_state(block::WATER)
    } else {
        here
    };
    w.set(p, new, 2);
    let mut at = p.rel(Dir::Up);
    while can_occupy(w.get(at)) && w.set(at, new, 2) {
        at = at.rel(Dir::Up);
    }
}

/// Lava sets things around it on fire.
pub fn lava_random_tick(w: &mut World, p: BlockPos) {
    let passes = w.random(3);
    let step = |w: &mut World, y: i32, from: BlockPos| {
        let x = w.random(3) - 1;
        let z = w.random(3) - 1;
        from.add(x, y, z)
    };
    if passes > 0 {
        let mut at = p;
        for _ in 0..passes {
            at = step(w, 1, at);
            if !w.loaded(at) {
                return;
            }
            let s = w.get(at);
            if s.is_air() {
                if !w.fire_proof(at) && Dir::ALL.iter().any(|d| w.get(at.rel(*d)).burns()) {
                    let fire = super::fire::fire_for(w, at);
                    w.set_all(at, fire);
                    return;
                }
            } else if s.tag(T::BlocksLavaFireSpread) {
                return;
            }
        }
        return;
    }
    for _ in 0..3 {
        let at = step(w, 0, p);
        if !w.loaded(at) {
            return;
        }
        let up = at.rel(Dir::Up);
        if w.get(up).is_air() && w.get(at).burns() && !w.fire_proof(at) {
            // The kind of fire is chosen for the block below the flame.
            let fire = super::fire::fire_for(w, at);
            w.set_all(up, fire);
        }
    }
}

/// Whether a bucket of water can be emptied into the block itself.
pub fn accepts_water(s: State) -> bool {
    holds_liquid(s) && takes(s, WATER, true)
}

/// Whether liquid from a bucket takes the place of the block.
pub fn may_replace(s: State) -> bool {
    s.replaceable() || !s.solid()
}
