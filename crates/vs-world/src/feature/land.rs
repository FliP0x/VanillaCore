//! Things in and on the ground: ores, lakes, springs, rocks, snow.

use super::provider::{block_set, state};
use super::{Count, Files, Provider, Test, int, list, num};
use super::template::Match;
use crate::chunk::Height;
use crate::pos::{BlockPos, ChunkPos, Dir, MIN_Y, PosExt};
use crate::section::index;
use crate::update::flag;
use crate::world::World;
use serde_json::Value as Json;
use vs_data::ids::{BlockTag as T, Prop, block};
use vs_data::game::Support;
use vs_data::{DataError, State, data, default_state};
use vs_math::random::RandomSource;
use vs_math::{java, mth};

const PI: f32 = std::f32::consts::PI;

/// Positions of a box in Mojang's order: x fastest, then y, then z.
pub fn between(a: BlockPos, b: BlockPos) -> impl Iterator<Item = BlockPos> {
    (a.z..=b.z).flat_map(move |z| (a.y..=b.y).flat_map(move |y| (a.x..=b.x).map(move |x| BlockPos::new(x, y, z))))
}

pub fn floor(v: f64) -> i32 {
    v.floor() as i32
}

pub fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

pub struct Ore {
    into: Vec<(Match, State)>,
    size: usize,
    /// Chance to leave a block out next to air.
    shy: f32,
}

impl Ore {
    pub fn read(j: &Json) -> Self {
        Self {
            into: list(&j["targets"]).map(|t| (Match::read(&t["target"]), state(&t["state"]))).collect(),
            size: int(j, "size", 1) as usize,
            shy: num(j, "discard_chance_on_air_exposure", 0.0),
        }
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let dir = (r.next_float() * PI) as f64;
        let spread = self.size as f32 / 8.0;
        let reach = ((self.size as f32 / 16.0 * 2.0 + 1.0) / 2.0).ceil() as i32;
        let (dx, dz) = (java::sin(dir) * spread as f64, java::cos(dir) * spread as f64);
        let xs = [p.x as f64 + dx, p.x as f64 - dx];
        let zs = [p.z as f64 + dz, p.z as f64 - dz];
        let ys = [0; 2].map(|_: i32| (p.y + r.next_int_bounded(3) - 2) as f64);
        let out = spread.ceil() as i32 + reach;
        let low = BlockPos::new(p.x - out, p.y - 2 - reach, p.z - out);
        let wide = 2 * out;
        // Under the open sky there is nothing to fill.
        let covered = (low.x..low.x + wide).any(|x| (low.z..low.z + wide).any(|z| low.y <= w.bare_height(true, BlockPos::new(x, 0, z))));
        covered && self.fill(w, r, [xs, ys, zs], low, wide)
    }

    fn fill(&self, w: &mut World, r: &mut impl RandomSource, [xs, ys, zs]: [[f64; 2]; 3], low: BlockPos, wide: i32) -> bool {
        let mut balls: Vec<[f64; 4]> = (0..self.size)
            .map(|i| {
                let step = i as f32 / self.size as f32;
                let t = step as f64;
                let n = r.next_double() * self.size as f64 / 16.0;
                let radius = ((mth::sin((PI * step) as f64) + 1.0) as f64 * n + 1.0) / 2.0;
                [lerp(t, xs[0], xs[1]), lerp(t, ys[0], ys[1]), lerp(t, zs[0], zs[1]), radius]
            })
            .collect();
        // Balls inside others are left out. They lie on a line, so their numbers tell how far apart they are.
        let widest = balls.iter().fold(0.0f64, |a, b| a.max(b[3]));
        let d = [xs, ys, zs].map(|v| v[1] - v[0]);
        let step = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() / self.size as f64;
        for a in 0..balls.len() {
            if balls[a][3] <= 0.0 {
                continue;
            }
            for b in a + 1..balls.len() {
                if balls[b][3] <= 0.0 {
                    continue;
                }
                let apart = (b - a) as f64 * step;
                let differ = balls[a][3] - balls[b][3];
                if differ * differ > apart * apart {
                    if differ <= 0.0 {
                        balls[a][3] = -1.0;
                        break;
                    }
                    balls[b][3] = -1.0;
                }
                if apart > widest {
                    break;
                }
            }
        }
        // Every column is filled from its lowest to its highest block.
        let mut spans = vec![(i32::MAX, i32::MIN); (wide * wide) as usize];
        for [cx, cy, cz, n] in balls {
            if n < 0.0 {
                continue;
            }
            let range = |c: f64, low: i32| {
                let from = floor(c - n).max(low);
                from..=floor(c + n).clamp(from, low + wide - 1)
            };
            for x in range(cx, low.x) {
                let dx = x as f64 + 0.5 - cx;
                let left = n * n - dx * dx;
                if left <= 0.0 {
                    continue;
                }
                for z in range(cz, low.z) {
                    let dz = z as f64 + 0.5 - cz;
                    let left = left - dz * dz;
                    if left <= 0.0 {
                        continue;
                    }
                    let half = left.sqrt();
                    let from = (floor(cy - 0.5 - half) + 1).max(w.low());
                    let to = ((cy - 0.5 + half).ceil() as i32 - 1).min(w.high() - 1);
                    if from <= to {
                        let s = &mut spans[((x - low.x) * wide + z - low.z) as usize];
                        *s = (s.0.min(from), s.1.max(to));
                    }
                }
            }
        }
        let mut placed = false;
        for (i, (from, to)) in spans.into_iter().enumerate() {
            let (x, z) = (low.x + i as i32 / wide, low.z + i as i32 % wide);
            for y in from..=to {
                placed |= self.put(w, r, BlockPos::new(x, y, z));
            }
        }
        placed
    }

    /// `ScatteredOreFeature`: a few single blocks.
    pub fn scatter(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let n = r.next_int_bounded(self.size as i32 + 1);
        for i in 0..n {
            let far = i.min(7) as f32;
            let [x, y, z] = [0; 3].map(|_| {
                let d = r.next_float();
                ((d - r.next_float()) * far + 0.5).floor() as i32
            });
            self.put(w, r, p.add(x, y, z));
        }
        true
    }

    /// Ores replace one full block by another, so heights stay as they are.
    fn put(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        if !w.makes(p) {
            return false;
        }
        let old = w.get(p);
        for (what, new) in &self.into {
            if !what.fits(old, p.y, r) {
                continue;
            }
            let bold = self.shy <= 0.0 || self.shy < 1.0 && r.next_float() >= self.shy;
            if !bold && Dir::ALL.iter().any(|d| w.get(p.rel(*d)).is_air()) {
                return false;
            }
            if let Some(c) = w.chunks.get_mut(&ChunkPos::new(p.x >> 4, p.z >> 4)) {
                let row = (p.y - MIN_Y) as usize;
                c.sections[row >> 4].set(index(p.x as usize & 15, row & 15, p.z as usize & 15), *new);
            }
            return true;
        }
        false
    }
}

/// A flat round patch, as of sand or clay.
pub struct Disk {
    what: Provider,
    target: Test,
    radius: Count,
    half: i32,
}

impl Disk {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        Ok(Self { what: f.provider(&j["state_provider"])?, target: Test::read(&j["target"]), radius: Count::read(&j["radius"]), half: int(j, "half_height", 0) })
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let n = self.radius.pick(r);
        let mut any = false;
        for z in -n..=n {
            for x in -n..=n {
                if x * x + z * z > n * n {
                    continue;
                }
                let mut above = false;
                for y in (-self.half..=self.half).rev() {
                    let q = p.add(x, y, z);
                    if !self.target.holds(w, q) {
                        above = false;
                    } else if let Some(s) = self.what.maybe(w, r, q) {
                        w.set(q, s, flag::CLIENTS);
                        if !above {
                            w.mark_above(q);
                        }
                        any = true;
                        above = true;
                    }
                }
            }
        }
        any
    }
}

pub fn blob(w: &mut World, r: &mut impl RandomSource, mut p: BlockPos, what: State, ground: &Test) -> bool {
    while p.y > w.low() + 3 && !ground.holds(w, p.rel(Dir::Down)) {
        p = p.rel(Dir::Down);
    }
    if p.y <= w.low() + 3 {
        return false;
    }
    for _ in 0..3 {
        let [x, y, z] = [0; 3].map(|_: i32| r.next_int_bounded(2));
        let reach = (x + y + z) as f32 * 0.333 + 0.5;
        for q in between(p.add(-x, -y, -z), p.add(x, y, z)) {
            let d = [q.x - p.x, q.y - p.y, q.z - p.z];
            if d.iter().map(|v| v * v).sum::<i32>() as f64 <= (reach * reach) as f64 {
                w.set_all(q, what);
            }
        }
        let x = r.next_int_bounded(2) - 1;
        let y = -r.next_int_bounded(2);
        p = p.add(x, y, r.next_int_bounded(2) - 1);
    }
    true
}

/// A spike of ice, which goes down as far as up.
pub fn spike(w: &mut World, r: &mut impl RandomSource, mut p: BlockPos, what: State, ground: &Test, through: &Test) -> bool {
    while w.get(p).is_air() && p.y > w.low() + 2 {
        p = p.rel(Dir::Down);
    }
    if !ground.holds(w, p) {
        return false;
    }
    p = p.add(0, r.next_int_bounded(4), 0);
    let tall = r.next_int_bounded(4) + 7;
    let wide = tall / 4 + r.next_int_bounded(2);
    if wide > 1 && r.next_int_bounded(60) == 0 {
        p = p.add(0, 10 + r.next_int_bounded(30), 0);
    }
    let put = |w: &mut World, q: BlockPos| {
        if w.get(q).is_air() || through.holds(w, q) {
            w.set_all(q, what);
        }
    };
    for y in 0..tall {
        let scale = (1.0 - y as f32 / tall as f32) * wide as f32;
        let n = scale.ceil() as i32;
        for x in -n..=n {
            let dx = x.abs() as f32 - 0.25;
            for z in -n..=n {
                let dz = z.abs() as f32 - 0.25;
                let inside = x == 0 && z == 0 || dx * dx + dz * dz <= scale * scale;
                let edge = x.abs() == n || z.abs() == n;
                if !inside || edge && r.next_float() > 0.75 {
                    continue;
                }
                put(w, p.add(x, y, z));
                if y != 0 && n > 1 {
                    put(w, p.add(x, -y, z));
                }
            }
        }
    }
    let n = (wide - 1).clamp(0, 1);
    for x in -n..=n {
        for z in -n..=n {
            let mut q = p.add(x, -1, z);
            let mut run = if x.abs() == 1 && z.abs() == 1 { r.next_int_bounded(5) } else { 50 };
            while q.y > 50 {
                let s = w.get(q);
                if !s.is_air() && !through.holds(w, q) && s != what {
                    break;
                }
                w.set_all(q, what);
                q = q.rel(Dir::Down);
                run -= 1;
                if run <= 0 {
                    q = q.add(0, -(r.next_int_bounded(5) + 1), 0);
                    run = r.next_int_bounded(5);
                }
            }
        }
    }
    true
}

pub struct Lake {
    fluid: Provider,
    barrier: Provider,
    may_place: Test,
    hollows: Test,
    walls: Test,
}

impl Lake {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        Ok(Self {
            fluid: f.provider(&j["fluid"])?,
            barrier: f.provider(&j["barrier"])?,
            may_place: Test::read(&j["can_place_feature"]),
            hollows: Test::read(&j["can_replace_with_air_or_fluid"]),
            walls: Test::read(&j["can_replace_with_barrier"]),
        })
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        if p.y <= w.low() + 4 {
            return false;
        }
        let p = p.add(-8, -4, -8);
        let mut grid = [false; 2048];
        let index = |x: i32, y: i32, z: i32| ((x * 16 + z) * 8 + y) as usize;
        for _ in 0..r.next_int_bounded(4) + 4 {
            let xr = r.next_double() * 6.0 + 3.0;
            let yr = r.next_double() * 4.0 + 2.0;
            let zr = r.next_double() * 6.0 + 3.0;
            let xp = r.next_double() * (16.0 - xr - 2.0) + 1.0 + xr / 2.0;
            let yp = r.next_double() * (8.0 - yr - 4.0) + 2.0 + yr / 2.0;
            let zp = r.next_double() * (16.0 - zr - 2.0) + 1.0 + zr / 2.0;
            for x in 1..15 {
                for z in 1..15 {
                    for y in 1..7 {
                        let dx = (x as f64 - xp) / (xr / 2.0);
                        let dy = (y as f64 - yp) / (yr / 2.0);
                        let dz = (z as f64 - zp) / (zr / 2.0);
                        if dx * dx + dy * dy + dz * dz < 1.0 {
                            grid[index(x, y, z)] = true;
                        }
                    }
                }
            }
        }
        let all = || (0..16).flat_map(|x| (0..16).flat_map(move |z| (0..8).map(move |y| (x, y, z))));
        let shore = |(x, y, z): (i32, i32, i32)| {
            let at = |x: i32, y: i32, z: i32| (0..16).contains(&x) && (0..16).contains(&z) && (0..8).contains(&y) && grid[index(x, y, z)];
            !at(x, y, z) && (at(x + 1, y, z) || at(x - 1, y, z) || at(x, y, z + 1) || at(x, y, z - 1) || at(x, y + 1, z) || at(x, y - 1, z))
        };
        let fluid = self.fluid.pick(w, r, p);
        for c in all().filter(|c| shore(*c)) {
            let q = p.add(c.0, c.1, c.2);
            let s = w.get(q);
            let liquid = s.is_liquid_block() || s.is(block::BUBBLE_COLUMN);
            if c.1 >= 4 && liquid || c.1 < 4 && !s.solid() && s != fluid || !self.may_place.holds(w, q) {
                return false;
            }
        }
        for (x, y, z) in all().filter(|c| grid[index(c.0, c.1, c.2)]) {
            let q = p.add(x, y, z);
            if self.hollows.holds(w, q) {
                w.set(q, if y >= 4 { default_state(block::CAVE_AIR) } else { fluid }, flag::CLIENTS);
                if y >= 4 {
                    w.schedule(q, block::CAVE_AIR, 0);
                    w.mark_above(q);
                }
            }
        }
        let barrier = self.barrier.pick(w, r, p);
        if !barrier.is_air() {
            for c in all().filter(|c| shore(*c)) {
                if c.1 >= 4 && r.next_int_bounded(2) == 0 {
                    continue;
                }
                let q = p.add(c.0, c.1, c.2);
                if w.get(q).solid() && self.walls.holds(w, q) {
                    w.set(q, barrier, flag::CLIENTS);
                    w.mark_above(q);
                }
            }
        }
        if fluid.is_water() {
            for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
                let q = p.add(x, 4, z);
                if w.may_freeze(q, q) && self.hollows.holds(w, q) {
                    w.set(q, default_state(block::ICE), flag::CLIENTS);
                }
            }
        }
        true
    }
}

pub struct Spring {
    fluid: State,
    needs_ground: bool,
    rocks: usize,
    holes: usize,
    within: Vec<bool>,
}

impl Spring {
    pub fn read(j: &Json) -> Self {
        Self {
            fluid: state(&serde_json::json!({ "id": j["state"]["id"] })),
            needs_ground: j["requires_block_below"] != false,
            rocks: int(j, "rock_count", 4) as usize,
            holes: int(j, "hole_count", 1) as usize,
            within: block_set(&j["valid_blocks"]),
        }
    }

    pub fn place(&self, w: &mut World, p: BlockPos) -> bool {
        let rock = |s: State| self.within[s.block() as usize];
        let here = w.get(p);
        if !rock(w.get(p.rel(Dir::Up))) || self.needs_ground && !rock(w.get(p.rel(Dir::Down))) || !here.is_air() && !rock(here) {
            return false;
        }
        let around = [Dir::West, Dir::East, Dir::North, Dir::South, Dir::Down].map(|d| w.get(p.rel(d)));
        let count = |f: &dyn Fn(State) -> bool| around.iter().filter(|s| f(**s)).count();
        if count(&rock) != self.rocks || count(&State::is_air) != self.holes {
            return false;
        }
        w.set(p, self.fluid, flag::CLIENTS);
        w.schedule_fluid(p, self.fluid.info().fluid, 0);
        true
    }
}

fn bamboo_with(leaves: &str, stage: &str) -> State {
    let props = [("age", "1"), ("leaves", leaves), ("stage", stage)];
    data().blocks[block::BAMBOO as usize].state_with(props.into_iter())
}

pub fn bamboo(w: &mut World, r: &mut impl RandomSource, p: BlockPos, podzol: f32) -> bool {
    if !w.get(p).is_air() {
        return false;
    }
    if w.can_survive(default_state(block::BAMBOO), p) {
        let tall = r.next_int_bounded(12) + 5;
        if r.next_float() < podzol {
            let n = r.next_int_bounded(4) + 1;
            for x in -n..=n {
                for z in -n..=n {
                    if x * x + z * z <= n * n {
                        let q = p.add(x, 0, z);
                        let q = BlockPos::new(q.x, w.height(Height::WorldSurface, q) - 1, q.z);
                        if w.get(q).tag(T::BeneathBambooPodzolReplaceable) {
                            w.set(q, default_state(block::PODZOL), flag::CLIENTS);
                        }
                    }
                }
            }
        }
        let mut q = p;
        for _ in 0..tall {
            if !w.get(q).is_air() {
                break;
            }
            w.set(q, bamboo_with("none", "0"), flag::CLIENTS);
            q = q.rel(Dir::Up);
        }
        if q.y - p.y >= 3 {
            for (i, s) in [bamboo_with("large", "1"), bamboo_with("large", "0"), bamboo_with("small", "0")].into_iter().enumerate() {
                w.set(q.add(0, -(i as i32), 0), s, flag::CLIENTS);
            }
        }
    }
    true
}

/// Snow and ice all over the chunk.
pub fn freeze(w: &mut World, p: BlockPos) -> bool {
    for i in 0..256 {
        let q = p.add(i >> 4, 0, i & 15);
        let top = BlockPos::new(q.x, w.height(Height::MotionBlocking, q), q.z);
        let below = top.rel(Dir::Down);
        if w.may_freeze(below, top) {
            w.set(below, default_state(block::ICE), flag::CLIENTS);
        }
        if w.snow_settles(top) {
            w.set(top, default_state(block::SNOW), flag::CLIENTS);
            let s = w.get(below);
            if s.get(Prop::Snowy).is_some() {
                w.set(below, s.with_bool(Prop::Snowy, true), flag::CLIENTS);
            }
        }
    }
    true
}

pub fn vines(w: &mut World, p: BlockPos) -> bool {
    if !w.get(p).is_air() {
        return false;
    }
    // Vines grow on what is not a vine: only the face of the neighbour counts here.
    let side = Dir::ALL.into_iter().find(|d| *d != Dir::Down && crate::blocks::connect::face_holds(w, w.get(p.rel(*d)), p.rel(*d), *d));
    side.is_some_and(|d| w.set(p, super::small::vine(d), flag::CLIENTS))
}

/// A heap of blocks, as in villages.
pub fn pile(w: &mut World, r: &mut impl RandomSource, p: BlockPos, what: &Provider) -> bool {
    if p.y < w.low() + 5 {
        return false;
    }
    let (wide, long) = (2 + r.next_int_bounded(2), 2 + r.next_int_bounded(2));
    for z in -long..=long {
        for y in 0..=1 {
            for x in -wide..=wide {
                let near = (x * x + z * z) as f32 <= r.next_float() * 10.0 - r.next_float() * 6.0;
                if !near && r.next_float() as f64 >= 0.031 {
                    continue;
                }
                let q = p.add(x, y, z);
                if !w.get(q).is_air() {
                    continue;
                }
                let floor = w.get(q.rel(Dir::Down));
                if if floor.is(block::DIRT_PATH) { r.next_bool() } else { floor.sturdy(Dir::Up.id(), Support::Full) } {
                    let s = what.pick(w, r, q);
                    w.set(q, s, 260);
                }
            }
        }
    }
    true
}
