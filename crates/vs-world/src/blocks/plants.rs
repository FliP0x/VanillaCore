//! Plants that grow in columns, leaves and scaffolding.

use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::ids::{BlockTag as T, Kind, Prop, block, val};
use vs_data::{State, Support, default_state};

/// The vine-like plants: tip, stem and direction of growth.
#[derive(Clone, Copy, Debug)]
pub struct Vine {
    pub head: u16,
    pub body: u16,
    pub grows: Dir,
    pub water: bool,
}

pub const KELP: Vine = Vine { head: block::KELP, body: block::KELP_PLANT, grows: Dir::Up, water: true };
const TWISTING: Vine = Vine { head: block::TWISTING_VINES, body: block::TWISTING_VINES_PLANT, grows: Dir::Up, water: false };
const WEEPING: Vine = Vine { head: block::WEEPING_VINES, body: block::WEEPING_VINES_PLANT, grows: Dir::Down, water: false };
const CAVE: Vine = Vine { head: block::CAVE_VINES, body: block::CAVE_VINES_PLANT, grows: Dir::Down, water: false };

pub fn vine_of(b: u16) -> Vine {
    match b {
        block::KELP | block::KELP_PLANT => KELP,
        block::TWISTING_VINES | block::TWISTING_VINES_PLANT => TWISTING,
        block::WEEPING_VINES | block::WEEPING_VINES_PLANT => WEEPING,
        _ => CAVE,
    }
}

pub fn head_of(b: u16) -> u16 {
    vine_of(b).head
}

/// A tip with a random age, as when placed.
pub fn new_tip(w: &mut World, head: u16) -> State {
    let age = w.random(25) as u8;
    default_state(head).with(Prop::Age, age)
}

pub fn vine_head_for(w: &mut World, b: u16, p: BlockPos) -> State {
    let v = vine_of(b);
    let next = w.get(p.rel(v.grows));
    if next.is(v.head) || next.is(v.body) { default_state(v.body) } else { new_tip(w, v.head) }
}

pub fn vine_can_stay(w: &World, s: State, p: BlockPos) -> bool {
    let v = vine_of(s.block());
    let root = w.get(p.rel(v.grows.opposite()));
    if v.water && root.tag(T::CannotSupportKelp) {
        return false;
    }
    root.is(v.head) || root.is(v.body) || w.firm(root, p.rel(v.grows.opposite()), v.grows, Support::Full)
}

/// A tip or stem after its neighbour in direction `d` changed.
pub fn vine_updated(w: &mut World, s: State, p: BlockPos, d: Dir, n: State) -> State {
    let v = vine_of(s.block());
    let part = |n: State| n.is(v.head) || n.is(v.body);
    let berries = |to: State| if v.head == block::CAVE_VINES { to.with_bool(Prop::Berries, s.on(Prop::Berries)) } else { to };
    let stays = d != v.grows.opposite() || w.can_survive(s, p);
    if !stays {
        w.schedule(p, s.block(), 1);
    }
    if s.is(v.head) {
        if d == v.grows && part(n) || d == v.grows.opposite() && stays && part(w.get(p.rel(v.grows))) {
            return berries(default_state(v.body));
        }
    } else if d == v.grows && !part(n) {
        return berries(new_tip(w, v.head));
    }
    if v.water {
        w.schedule_water(p);
    }
    s
}

pub fn bamboo_for(w: &World, p: BlockPos) -> Option<State> {
    if w.get(p).has_fluid() {
        return None;
    }
    let below = w.get(p.rel(Dir::Down));
    let bamboo = default_state(block::BAMBOO);
    if !below.tag(T::SupportsBamboo) {
        None
    } else if below.is(block::BAMBOO_SAPLING) {
        Some(bamboo.with(Prop::Age, 0))
    } else if below.is(block::BAMBOO) {
        Some(bamboo.with(Prop::Age, (below.val(Prop::Age) > 0) as u8))
    } else {
        let above = w.get(p.rel(Dir::Up));
        Some(if above.is(block::BAMBOO) { bamboo.with(Prop::Age, above.val(Prop::Age)) } else { default_state(block::BAMBOO_SAPLING) })
    }
}

/// Distance of a neighbour from the nearest log.
#[inline]
pub fn log_distance(n: State) -> u8 {
    if n.tag(T::PreventsNearbyLeafDecay) {
        0
    } else if n.block_info().leaves {
        n.val(Prop::Distance)
    } else {
        7
    }
}

/// Whether both blocks of a tall plant are there.
pub fn other_half(w: &World, s: State, p: BlockPos) -> bool {
    let half = s.val(Prop::Half);
    let o = w.get(p.rel(if half == val::LOWER { Dir::Up } else { Dir::Down }));
    o.is(s.block()) && o.val(Prop::Half) != half
}

pub fn leaf_distance(w: &World, s: State, p: BlockPos) -> State {
    let near = Dir::ALL.iter().map(|d| log_distance(w.get(p.rel(*d))) + 1).min().unwrap_or(7);
    s.with(Prop::Distance, near.min(7))
}

pub fn scaffold_distance(w: &World, p: BlockPos) -> u8 {
    let below = w.get(p.rel(Dir::Down));
    let mut best = 7;
    if below.is(block::SCAFFOLDING) {
        best = below.val(Prop::Distance);
    } else if w.firm(below, p.rel(Dir::Down), Dir::Up, Support::Full) {
        return 0;
    }
    for d in Dir::HORIZONTAL {
        let n = w.get(p.rel(d));
        if n.is(block::SCAFFOLDING) {
            best = best.min(n.val(Prop::Distance) + 1);
        }
        if best == 1 {
            break;
        }
    }
    best
}

pub fn scaffold(w: &World, s: State, p: BlockPos) -> State {
    let far = scaffold_distance(w, p);
    let bottom = far > 0 && !w.get(p.rel(Dir::Down)).is(block::SCAFFOLDING);
    s.with(Prop::Distance, far).with_bool(Prop::Bottom, bottom)
}

pub fn near_water(w: &World, p: BlockPos) -> bool {
    Dir::ALL.iter().any(|d| w.get(p.rel(*d)).is_water())
}

/// Small corals also live when they stand in water themselves.
pub fn coral_wet(w: &World, s: State, p: BlockPos) -> bool {
    s.on(Prop::Waterlogged) || near_water(w, p)
}

/// Corals out of water die after a while.
pub fn coral_dries(w: &mut World, s: State, p: BlockPos) {
    let block = s.kind() == Kind::CoralBlock;
    if if block { !near_water(w, p) } else { !coral_wet(w, s, p) } {
        let delay = 60 + w.random(40);
        w.schedule(p, s.block(), delay);
    }
}

/// Both halves of a two-block plant: the state after a neighbour changed.
pub fn double_updated(w: &World, s: State, p: BlockPos, d: Dir, n: State) -> State {
    let lower = s.val(Prop::Half) == val::LOWER;
    let partner = d == if lower { Dir::Up } else { Dir::Down };
    let whole = !partner || n.is(s.block()) && n.val(Prop::Half) != s.val(Prop::Half);
    // Vegetation rules apply first to whatever the half itself says.
    if !whole || !w.can_survive(s, p) { vs_data::AIR } else { s }
}
