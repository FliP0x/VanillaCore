//! Features other than trees.

use super::provider::{block_set, direction, state};
use super::{Count, Files, Placed, Provider, Test, is_double, list, name, place_double};
use crate::blocks::{connect, connect::side_prop};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::world::World;
use serde_json::Value as Json;
use vs_data::ids::{BlockTag as T, Kind, Prop, block};
use vs_data::{AIR, DataError, State, Support, default_state};
use vs_math::hash::JavaHashSet;
use vs_math::random::RandomSource;

/// A single block or tall plant.
pub fn block(w: &mut World, r: &mut impl RandomSource, p: BlockPos, what: &Provider, tick: bool) -> bool {
    let Some(s) = what.maybe(w, r, p) else { return false };
    if !w.can_survive(s, p) {
        return false;
    }
    if is_double(s) {
        let up = w.get(p.rel(Dir::Up));
        let same_fluid = s.is_water() == up.is_water() && !up.is_lava();
        if !up.is_air() && (!same_fluid || !up.replaceable()) {
            return false;
        }
        place_double(w, s, p, flag::CLIENTS);
    } else if s.kind() == Kind::MossyCarpetBlock {
        // In a new chunk, moss has random numbers of its own.
        match w.making.as_ref().map(|m| m.rng.clone()) {
            Some(mut own) => {
                place_carpet(w, &mut own, p);
                if let Some(m) = &mut w.making {
                    m.rng = own;
                }
            }
            None => place_carpet(w, r, p),
        }
    } else {
        w.set(p, s, flag::CLIENTS);
    }
    if tick {
        let b = w.get(p).block();
        w.schedule(p, b, 1);
    }
    true
}

/// Pale moss, climbing up walls at random.
pub fn place_carpet(w: &mut World, r: &mut impl RandomSource, p: BlockPos) {
    let base = default_state(block::PALE_MOSS_CARPET);
    let low = connect::mossy_carpet(w, base, p, true);
    w.set(p, low, flag::CLIENTS);
    if let Some(top) = connect::carpet_topper(w, p, |_| r.next_bool()) {
        w.set(p.rel(Dir::Up), top, flag::CLIENTS);
        let new = connect::mossy_carpet(w, low, p, true);
        w.set(p, new, flag::CLIENTS);
    }
}

pub struct Mushroom {
    red: bool,
    cap: Provider,
    stem: Provider,
    ground: Test,
    radius: i32,
}

impl Mushroom {
    pub fn read(f: &Files, j: &Json, red: bool) -> Result<Self, DataError> {
        let radius = j["foliage_radius"].as_i64().unwrap_or(if red { 2 } else { 3 }) as i32;
        Ok(Self { red, cap: f.provider(&j["cap_provider"])?, stem: f.provider(&j["stem_provider"])?, ground: Test::read(&j["can_place_on"]), radius })
    }

    pub fn grow(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let mut tall = r.next_int_bounded(3) + 4;
        if r.next_int_bounded(12) == 0 {
            tall *= 2;
        }
        if p.y < w.low() + 1 || p.y + tall + 1 > w.high() - 1 || !self.ground.holds(w, p.rel(Dir::Down)) {
            return false;
        }
        for y in 0..=tall {
            // The red one asks for the height of a tree of height -1 here, so it only checks its middle.
            let wide = if self.red || y <= 3 { 0 } else { self.radius };
            for x in -wide..=wide {
                for z in -wide..=wide {
                    let s = w.get(p.add(x, y, z));
                    if !s.is_air() && !s.tag(T::Leaves) {
                        return false;
                    }
                }
            }
        }
        if self.red { self.red_cap(w, r, p, tall) } else { self.brown_cap(w, r, p, tall) }
        for y in 0..tall {
            let s = self.stem.pick(w, r, p);
            put(w, p.add(0, y, 0), s);
        }
        true
    }

    fn red_cap(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos, tall: i32) {
        let middle = self.radius - 2;
        for y in tall - 3..=tall {
            let wide = if y < tall { self.radius } else { self.radius - 1 };
            for x in -wide..=wide {
                for z in -wide..=wide {
                    if y < tall && (x.abs() == wide) == (z.abs() == wide) {
                        continue;
                    }
                    let s = self.cap.pick(w, r, p);
                    let s = sides(s, x < -middle, x > middle, z < -middle, z > middle);
                    let s = if s.get(Prop::Up).is_some() { s.with_bool(Prop::Up, y >= tall - 1) } else { s };
                    put(w, p.add(x, y, z), s);
                }
            }
        }
    }

    fn brown_cap(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos, tall: i32) {
        let n = self.radius;
        for x in -n..=n {
            for z in -n..=n {
                let (ex, ez) = (x.abs() == n, z.abs() == n);
                if ex && ez {
                    continue;
                }
                let s = self.cap.pick(w, r, p);
                let s = sides(s, x == -n || ez && x == 1 - n, x == n || ez && x == n - 1, z == -n || ex && z == 1 - n, z == n || ex && z == n - 1);
                put(w, p.add(x, tall, z), s);
            }
        }
    }
}

fn sides(s: State, west: bool, east: bool, north: bool, south: bool) -> State {
    if s.get(Prop::West).is_none() {
        return s;
    }
    s.with_bool(Prop::West, west).with_bool(Prop::East, east).with_bool(Prop::North, north).with_bool(Prop::South, south)
}

fn put(w: &mut World, p: BlockPos, s: State) {
    let old = w.get(p);
    if old.is_air() || old.tag(T::ReplaceableByMushrooms) {
        w.set_all(p, s);
    }
}

/// Ground turned into something else, with plants on it: moss.
pub struct Patch {
    replaces: Vec<bool>,
    ground: Provider,
    plants: Placed,
    inward: Dir,
    depth: Count,
    extra_bottom: f32,
    reach: i32,
    chance: f32,
    radius: Count,
    edge: f32,
    /// Filled with water where the ground holds it.
    pool: bool,
}

impl Patch {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        let num = |k: &str| j[k].as_f64().unwrap_or(0.0) as f32;
        Ok(Self {
            replaces: block_set(&j["replaceable"]),
            ground: f.provider(&j["ground_state"])?,
            plants: f.placed(&j["vegetation_feature"])?,
            inward: if j["surface"] == "ceiling" { Dir::Up } else { Dir::Down },
            depth: Count::read(&j["depth"]),
            extra_bottom: num("extra_bottom_block_chance"),
            reach: j["vertical_range"].as_i64().unwrap_or(1) as i32,
            chance: num("vegetation_chance"),
            radius: Count::read(&j["xz_radius"]),
            edge: num("extra_edge_column_chance"),
            pool: name(&j["type"]) == "waterlogged_vegetation_patch",
        })
    }

    pub fn grow(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let (rx, rz) = (self.radius.pick(r) + 1, self.radius.pick(r) + 1);
        let out = self.inward.opposite();
        let mut done = JavaHashSet::new();
        for x in -rx..=rx {
            for z in -rz..=rz {
                let (ex, ez) = (x.abs() == rx, z.abs() == rz);
                if ex && ez || (ex || ez) && (self.edge == 0.0 || r.next_float() > self.edge) {
                    continue;
                }
                let mut q = p.add(x, 0, z);
                for _ in 0..self.reach {
                    if !w.get(q).is_air() {
                        break;
                    }
                    q = q.rel(self.inward);
                }
                for _ in 0..self.reach {
                    if w.get(q).is_air() {
                        break;
                    }
                    q = q.rel(out);
                }
                let ground = q.rel(self.inward);
                if !w.get(q).is_air() || !w.firm(w.get(ground), ground, out, Support::Full) {
                    continue;
                }
                let more = self.extra_bottom > 0.0 && r.next_float() < self.extra_bottom;
                let depth = self.depth.pick(r) + more as i32;
                if self.lay(w, r, ground, depth) {
                    done.insert(ground);
                }
            }
        }
        if self.pool {
            let mut wet = JavaHashSet::new();
            const SIDES: [Dir; 5] = [Dir::North, Dir::East, Dir::South, Dir::West, Dir::Down];
            for g in done.iter() {
                if SIDES.iter().all(|d| w.firm(w.get(g.rel(*d)), g.rel(*d), d.opposite(), Support::Full)) {
                    wet.insert(*g);
                }
            }
            wet.iter().for_each(|g| _ = w.set(*g, default_state(block::WATER), flag::CLIENTS));
            done = wet;
        }
        for g in done.iter() {
            if self.chance > 0.0 && r.next_float() < self.chance {
                // Plants in a pool stand on its ground, below the water.
                let at = if self.pool { *g } else { g.rel(out) };
                if self.plants.place(w, r, at) && self.pool {
                    let s = w.get(at);
                    if s.get(Prop::Waterlogged).is_some() && !s.on(Prop::Waterlogged) {
                        w.set(at, s.with_bool(Prop::Waterlogged, true), flag::CLIENTS);
                    }
                }
            }
        }
        !done.is_empty()
    }

    fn lay(&self, w: &mut World, r: &mut impl RandomSource, mut p: BlockPos, depth: i32) -> bool {
        for i in 0..depth {
            let (new, old) = (self.ground.pick(w, r, p), w.get(p));
            if new.is(old.block()) {
                continue;
            }
            if !self.replaces[old.block() as usize] {
                return i != 0;
            }
            w.set(p, new, flag::CLIENTS);
            p = p.rel(self.inward);
        }
        true
    }
}

pub struct Column {
    layers: Vec<(Count, Provider)>,
    grows: Dir,
    into: Test,
    keep_tip: bool,
}

impl Column {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        let layers = list(&j["layers"]).map(|l| Ok((Count::read(&l["height"]), f.provider(&l["provider"])?)));
        Ok(Self {
            layers: layers.collect::<Result<_, DataError>>()?,
            grows: direction(&j["direction"]),
            into: Test::read(&j["allowed_placement"]),
            keep_tip: j["prioritize_tip"] == true,
        })
    }

    pub fn grow(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let mut tall: Vec<i32> = self.layers.iter().map(|l| l.0.pick(r)).collect();
        let total: i32 = tall.iter().sum();
        if total == 0 {
            return false;
        }
        let room = (0..total).find(|i| !self.into.holds(w, p.rel_n(self.grows, i + 1))).unwrap_or(total);
        let mut cut = total - room;
        let n = tall.len();
        for i in 0..n {
            let l = &mut tall[if self.keep_tip { i } else { n - 1 - i }];
            let less = cut.min(*l);
            cut -= less;
            *l -= less;
        }
        let mut at = p;
        for (n, (_, what)) in tall.iter().zip(&self.layers) {
            for _ in 0..*n {
                let s = what.pick(w, r, at);
                w.set(at, s, flag::CLIENTS);
                at = at.rel(self.grows);
            }
        }
        true
    }
}

/// The giant fungi of the Nether.
pub struct Fungus {
    base: State,
    stem: State,
    hat: State,
    decor: State,
    replaces: Test,
    planted: bool,
}

impl Fungus {
    pub fn read(_: &Files, j: &Json) -> Self {
        Self {
            base: state(&j["valid_base_block"]),
            stem: state(&j["stem_state"]),
            hat: state(&j["hat_state"]),
            decor: state(&j["decor_state"]),
            replaces: Test::read(&j["replaceable_blocks"]),
            planted: j["planted"] == true,
        }
    }

    pub fn grow(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        if !w.get(p.rel(Dir::Down)).is(self.base.block()) {
            return false;
        }
        let mut tall = r.next_int_between_inclusive(4, 13);
        if r.next_int_bounded(12) == 0 {
            tall *= 2;
        }
        if !self.planted && p.y + tall + 1 >= w.env.dimension.land_height() {
            return false;
        }
        let huge = !self.planted && r.next_float() < 0.06;
        w.set(p, AIR, 260);
        let clear = |w: &mut World, q: BlockPos| {
            if self.planted && !w.get(q.rel(Dir::Down)).is_air() {
                w.destroy(q, true);
            }
        };
        let n = huge as i32;
        for x in -n..=n {
            for z in -n..=n {
                let corner = huge && x.abs() == n && z.abs() == n;
                for y in 0..tall {
                    let q = p.add(x, y, z);
                    if !w.get(q).replaceable() && !self.replaces.holds(w, q) {
                        continue;
                    }
                    clear(w, q);
                    if !corner || r.next_float() < 0.1 {
                        w.set_all(q, self.stem);
                    }
                }
            }
        }
        self.hat(w, r, p, tall, huge, clear);
        true
    }

    fn hat(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos, tall: i32, huge: bool, clear: impl Fn(&mut World, BlockPos)) {
        let vines = self.hat.is(block::NETHER_WART_BLOCK);
        let high = (r.next_int_bounded(1 + tall / 3) + 5).min(tall);
        let from = tall - high;
        for y in from..=tall {
            let mut n = if y < tall - r.next_int_bounded(3) { 2 } else { 1 };
            if high > 8 && y < from + 4 {
                n = 3;
            }
            n += huge as i32;
            for x in -n..=n {
                for z in -n..=n {
                    let (ex, ez) = (x.abs() == n, z.abs() == n);
                    let inside = !ex && !ez && y != tall;
                    let q = p.add(x, y, z);
                    if !w.get(q).replaceable() {
                        continue;
                    }
                    clear(w, q);
                    let vine = |f: f32| if vines { f } else { 0.0 };
                    if y < from + 3 {
                        if !inside {
                            self.hang(w, r, q, vines);
                        }
                    } else if inside {
                        self.fill(w, r, q, 0.1, 0.2, vine(0.1));
                    } else if ex && ez {
                        self.fill(w, r, q, 0.01, 0.7, vine(0.083));
                    } else {
                        self.fill(w, r, q, 5.0e-4, 0.98, vine(0.07));
                    }
                }
            }
        }
    }

    fn fill(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos, decor: f32, hat: f32, vine: f32) {
        if r.next_float() < decor {
            w.set_all(p, self.decor);
        } else if r.next_float() < hat {
            w.set_all(p, self.hat);
            if r.next_float() < vine {
                weeping_vines(w, r, p);
            }
        }
    }

    fn hang(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos, vines: bool) {
        if w.get(p.rel(Dir::Down)).is(self.hat.block()) {
            w.set_all(p, self.hat);
        } else if (r.next_float() as f64) < 0.15 {
            w.set_all(p, self.hat);
            if vines && r.next_int_bounded(11) == 0 {
                weeping_vines(w, r, p);
            }
        }
    }
}

fn weeping_vines(w: &mut World, r: &mut impl RandomSource, p: BlockPos) {
    let mut at = p.rel(Dir::Down);
    if !w.get(at).is_air() {
        return;
    }
    let mut long = r.next_int_between_inclusive(1, 5);
    if r.next_int_bounded(7) == 0 {
        long *= 2;
    }
    for i in 0..=long {
        if w.get(at).is_air() {
            if i == long || !w.get(at.rel(Dir::Down)).is_air() {
                let age = r.next_int_between_inclusive(23, 25) as u8;
                w.set(at, default_state(block::WEEPING_VINES).with(Prop::Age, age), flag::CLIENTS);
                break;
            }
            w.set(at, default_state(block::WEEPING_VINES_PLANT), flag::CLIENTS);
        }
        at = at.rel(Dir::Down);
    }
}

/// The side property of a vine that faces `d`.
pub fn vine(d: Dir) -> State {
    default_state(block::VINE).with_bool(side_prop(d), true)
}
