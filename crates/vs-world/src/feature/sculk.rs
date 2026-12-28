//! Sculk, spreading as charges that wander over blocks.

use super::shuffle;
use super::spread::{Creeper, VEIN};
use crate::blocks::connect::{self, side_prop};
use crate::blocks::full_collision;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use serde_json::Value as Json;
use vs_data::ids::{BlockTag as T, Kind, Prop, block, sound};
use vs_data::{AIR, State, Support, default_state};
use vs_math::random::RandomSource;

const IN_PLACE: Creeper = Creeper { block: block::SCULK_VEIN, near: true };
const FLOOD: i32 = 1000;
const MOST: usize = 32;

/// How charges behave.
struct Habit {
    growth_cost: i32,
    /// Nothing grows this close to the start.
    bare: f64,
    decay: i32,
    more_decay: i32,
    food: T,
    /// Around a catalyst, not in a new chunk.
    live: bool,
}

const NEW: Habit = Habit { growth_cost: 50, bare: 1.0, decay: 5, more_decay: 10, food: T::SculkReplaceableWorldGen, live: false };
const LIVE: Habit = Habit { growth_cost: 10, bare: 4.0, decay: 10, more_decay: 5, food: T::SculkReplaceable, live: true };

/// The charges of a catalyst.
#[derive(Clone, Debug, Default)]
pub struct Spreader {
    charges: Vec<Charge>,
    pub known: bool,
}

crate::saved!(Spreader { charges });
crate::saved!(Charge { p, left, wait, decay, faces });

pub struct Patch {
    charges: i32,
    amount: i32,
    tries: i32,
    growing: i32,
    spreading: i32,
}

#[derive(Clone, Debug, Default)]
struct Charge {
    p: BlockPos,
    left: i32,
    wait: i32,
    decay: i32,
    faces: Option<Vec<Dir>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Ground {
    Sculk,
    Vein,
    Other,
}

/// Whether charges can sit on the block, and how it treats them.
fn ground(s: State) -> Ground {
    match s.kind() {
        Kind::SculkBlock => Ground::Sculk,
        Kind::SculkVeinBlock => Ground::Vein,
        _ => Ground::Other,
    }
}

fn holds_charge(s: State) -> bool {
    matches!(s.kind(), Kind::SculkBlock | Kind::SculkVeinBlock)
}

fn faces(s: State) -> Vec<Dir> {
    if s.is(block::SCULK_VEIN) { Dir::ALL.into_iter().filter(|d| s.on(side_prop(*d))).collect() } else { Vec::new() }
}

impl Patch {
    pub fn read(j: &Json) -> Self {
        let n = |k: &str| super::int(j, k, 0);
        Self { charges: n("charge_count"), amount: n("amount_per_charge"), tries: n("spread_attempts"), growing: n("growth_rounds"), spreading: n("spread_rounds") }
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let s = w.get(p);
        let still = s.is_air() || s.is(block::WATER) && s.is_water_source();
        if !holds_charge(s) && !(still && Dir::ALL.iter().any(|d| full_collision(w.get(p.rel(*d))))) {
            return false;
        }
        for round in 0..self.spreading + self.growing {
            let mut all = Vec::new();
            for _ in 0..self.charges {
                let mut left = self.amount;
                while left > 0 && all.len() < MOST {
                    all.push(Charge { p, left: left.min(FLOOD), wait: 0, decay: 1, faces: None });
                    left -= FLOOD;
                }
            }
            for _ in 0..self.tries {
                for c in &mut all {
                    c.step(w, r, p, round < self.spreading, &NEW);
                }
                all.retain(|c| c.left > 0);
            }
        }
        true
    }
}

fn noise(w: &mut World, p: BlockPos, h: &Habit) {
    if h.live {
        w.sound(None, p, sound::BLOCK_SCULK_SPREAD, 1.0, 1.0);
    }
}

impl Spreader {
    pub fn idle(&self) -> bool {
        self.charges.is_empty()
    }

    pub fn feed(&mut self, p: BlockPos, mut n: i32) {
        while n > 0 {
            if self.charges.len() < MOST {
                self.charges.push(Charge { p, left: n.min(FLOOD), wait: 0, decay: 1, faces: None });
            }
            n -= FLOOD;
        }
    }

    /// `updateCursors`: one tick of a catalyst.
    pub fn grow(&mut self, w: &mut World, r: &mut impl RandomSource, origin: BlockPos) {
        let mut kept: Vec<Charge> = Vec::with_capacity(self.charges.len());
        for mut c in std::mem::take(&mut self.charges) {
            if [c.p.x - origin.x, c.p.y - origin.y, c.p.z - origin.z].iter().any(|d| d.abs() > 1024) {
                continue;
            }
            c.step(w, r, origin, true, &LIVE);
            if c.left <= 0 {
                w.level_event(None, 3006, c.p, 0);
                continue;
            }
            // Charges that meet become one, as long as it is not too much. At most 32, so a search is fine.
            let same = kept.iter_mut().filter(|k| k.p == c.p).min_by_key(|k| k.left);
            match same {
                Some(k) if k.left + c.left <= FLOOD => {
                    k.left += c.left;
                    k.wait = k.wait.min(c.wait);
                }
                _ => kept.push(c),
            }
        }
        for (i, c) in kept.iter().enumerate() {
            if kept[..i].iter().any(|k| k.p == c.p) {
                continue;
            }
            let least = kept.iter().filter(|k| k.p == c.p).min_by_key(|k| k.left);
            let Some(f) = least.and_then(|c| c.faces.as_ref()) else { continue };
            let sum: i32 = kept.iter().filter(|k| k.p == c.p).map(|k| k.left).sum();
            let n = ((sum as f64).ln_1p() / 2.3f32 as f64) as i32 + 1;
            let bits = f.iter().fold(0, |a, d| a | 1 << d.id());
            w.level_event(None, 3006, c.p, (n << 6) + bits);
        }
        self.charges = kept;
    }
}

impl Charge {
    fn step(&mut self, w: &mut World, r: &mut impl RandomSource, origin: BlockPos, veins: bool, h: &Habit) {
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        let mut s = w.get(self.p);
        let mut on = ground(s);
        if veins && self.cover(w, s, on, !h.live) {
            if on != Ground::Sculk {
                s = w.get(self.p);
                on = ground(s);
            }
            noise(w, self.p, h);
        }
        self.left = match on {
            Ground::Sculk => self.on_sculk(w, r, origin, h),
            Ground::Vein if veins && eat(w, r, self.p, h) => self.left - 1,
            Ground::Vein if r.next_int_bounded(h.decay) == 0 => (self.left as f32 * 0.5).floor() as i32,
            Ground::Vein => self.left,
            Ground::Other if self.decay > 0 => self.left,
            Ground::Other => 0,
        };
        if self.left <= 0 {
            if on == Ground::Vein {
                shed(w, s, self.p);
            }
            return;
        }
        let to = next_place(w, r, self.p, origin, h);
        if on == Ground::Vein && (to.is_some() || !h.live) {
            shed(w, s, self.p);
        }
        match to {
            Some(to) => {
                self.p = to;
                s = w.get(to);
            }
            None if h.live => {}
            None => {
                self.left = 0;
                return;
            }
        }
        if holds_charge(s) {
            self.faces = Some(faces(s));
        }
        self.decay = if on == Ground::Other { (self.decay - 1).max(0) } else { 1 };
        self.wait = 1;
    }

    /// Lets veins grow out of the block the charge is on.
    fn cover(&self, w: &mut World, s: State, on: Ground, marks: bool) -> bool {
        match (&self.faces, on) {
            (None, Ground::Other) => IN_PLACE.flood(w, s, self.p, marks),
            (Some(f), Ground::Other) if !f.is_empty() => (s.is_air() || s.is_water_source()) && regrow(w, self.p, s, f),
            _ => VEIN.flood(w, s, self.p, marks),
        }
    }

    fn on_sculk(&self, w: &mut World, r: &mut impl RandomSource, origin: BlockPos, h: &Habit) -> i32 {
        if self.left == 0 || r.next_int_bounded(h.decay) != 0 {
            return self.left;
        }
        let d = [self.p.x - origin.x, self.p.y - origin.y, self.p.z - origin.z];
        let far = d.iter().map(|v| v * v).sum::<i32>() as f64;
        let close = far < h.bare * h.bare;
        if !close && may_grow(w, self.p) {
            if r.next_int_bounded(h.growth_cost) < self.left {
                let up = self.p.rel(Dir::Up);
                let s = if r.next_int_bounded(11) == 0 {
                    default_state(block::SCULK_SHRIEKER).with_bool(Prop::CanSummon, !h.live)
                } else {
                    default_state(block::SCULK_SENSOR)
                };
                let wet = w.get(up).has_fluid();
                w.set_all(up, if wet { s.with_bool(Prop::Waterlogged, true) } else { s });
                if h.live {
                    w.sound(None, self.p, s.block_info().place_sound, 1.0, 1.0);
                }
            }
            return (self.left - h.growth_cost).max(0);
        }
        if r.next_int_bounded(h.more_decay) != 0 {
            return self.left;
        }
        let part = (far.sqrt() as f32 - h.bare as f32).powi(2) / (24.0 - h.bare as f32).powi(2);
        self.left - if close { 1 } else { ((self.left as f32 * part.min(1.0) * 0.5) as i32).max(1) }
    }
}

fn may_grow(w: &World, p: BlockPos) -> bool {
    let up = w.get(p.rel(Dir::Up));
    if !up.is_air() && !(up.is(block::WATER) && up.is_water_source()) {
        return false;
    }
    let near = super::land::between(p.add(-4, 0, -4), p.add(4, 2, 4)).filter(|q| w.get(*q).tag(T::SculkGrowthInhibitors));
    near.take(3).count() <= 2
}

fn regrow(w: &mut World, p: BlockPos, old: State, faces: &[Dir]) -> bool {
    let holding: Vec<Dir> = faces.iter().copied().filter(|d| connect::face_holds(w, w.get(p.rel(*d)), p.rel(*d), *d)).collect();
    if holding.is_empty() {
        return false;
    }
    let s = holding.iter().fold(default_state(block::SCULK_VEIN), |s, d| s.with_bool(side_prop(*d), true));
    w.set_all(p, s.with_bool(Prop::Waterlogged, old.has_fluid()));
    true
}

/// Drops the faces of a vein that lie on sculk.
fn shed(w: &mut World, s: State, p: BlockPos) {
    if !s.is(block::SCULK_VEIN) {
        return;
    }
    let s = faces(s).into_iter().filter(|d| w.get(p.rel(*d)).is(block::SCULK)).fold(s, |s, d| s.with_bool(side_prop(d), false));
    let new = if !faces(s).is_empty() {
        s
    } else if w.get(p).has_fluid() {
        default_state(block::WATER)
    } else {
        AIR
    };
    w.set_all(p, new);
}

/// Turns a block that a vein lies on into sculk.
fn eat(w: &mut World, r: &mut impl RandomSource, p: BlockPos, h: &Habit) -> bool {
    let s = w.get(p);
    let mut ways = Dir::ALL;
    shuffle(&mut ways, r);
    let on = |d: &Dir| s.is(block::SCULK_VEIN) && s.on(side_prop(*d)) && w.get(p.rel(*d)).tag(h.food);
    let Some(d) = ways.into_iter().find(on) else { return false };
    let q = p.rel(d);
    let sculk = default_state(block::SCULK);
    let old = w.get(q);
    w.set_all(q, sculk);
    if h.live {
        w.push_entities_up(q, old, sculk);
    }
    noise(w, q, h);
    VEIN.flood(w, sculk, q, !h.live);
    for side in Dir::ALL.into_iter().filter(|s| *s != d.opposite()) {
        let at = q.rel(side);
        let s = w.get(at);
        shed(w, s, at);
    }
    true
}

/// Where a charge goes next: the last fitting neighbour, or the first with something to eat.
fn next_place(w: &World, r: &mut impl RandomSource, p: BlockPos, origin: BlockPos, h: &Habit) -> Option<BlockPos> {
    let mut near = [(0, 0, 0); 18];
    let mut n = 0;
    for (z, y, x) in (0..27).map(|i| (i / 9 - 1, i / 3 % 3 - 1, i % 3 - 1)) {
        if (x == 0 || y == 0 || z == 0) && (x, y, z) != (0, 0, 0) {
            near[n] = (x, y, z);
            n += 1;
        }
    }
    shuffle(&mut near, r);
    let mut found = None;
    for (x, y, z) in near {
        let q = p.add(x, y, z);
        if !h.live && (origin.x - q.x).pow(2) + (origin.z - q.z).pow(2) > 144 {
            continue;
        }
        let s = w.get(q);
        if !holds_charge(s) || !reachable(w, p, x, y, z) {
            continue;
        }
        found = Some(q);
        if faces(s).iter().any(|d| w.get(q.rel(*d)).tag(T::SculkReplaceable)) {
            break;
        }
    }
    found
}

/// Around corners, at least one of the two ways must be free.
fn reachable(w: &World, p: BlockPos, x: i32, y: i32, z: i32) -> bool {
    if x.abs() + y.abs() + z.abs() == 1 {
        return true;
    }
    let free = |axis: u8, v: i32| {
        let d = Dir::of_axis(axis, v >= 0);
        let q = p.rel(d);
        !w.firm(w.get(q), q, d.opposite(), Support::Full)
    };
    match (x, y) {
        (0, _) => free(1, y) || free(2, z),
        (_, 0) => free(0, x) || free(2, z),
        _ => free(0, x) || free(1, y),
    }
}
