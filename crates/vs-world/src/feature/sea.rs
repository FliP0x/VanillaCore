//! Things in the sea: ice, coral, magma.

use super::land::between;
use super::{Placed, shuffle};
use crate::blocks::face_hides;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::world::World;
use vs_data::ids::block;
use vs_data::{AIR, State, default_state};
use vs_gen::temperature::SEA_LEVEL;
use vs_math::java;
use vs_math::random::RandomSource;

pub fn blue_ice(w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
    let is = |w: &World, q: BlockPos, b: u16| w.get(q).is(b);
    if p.y > SEA_LEVEL - 1
        || !is(w, p, block::WATER) && !is(w, p.rel(Dir::Down), block::WATER)
        || !Dir::ALL.iter().any(|d| *d != Dir::Down && is(w, p.rel(*d), block::PACKED_ICE))
    {
        return false;
    }
    let blue = default_state(block::BLUE_ICE);
    w.set(p, blue, flag::CLIENTS);
    for _ in 0..200 {
        let y = r.next_int_bounded(5) - r.next_int_bounded(6);
        let wide = if y < 2 { 3 + y / 2 } else { 3 };
        if wide < 1 {
            continue;
        }
        let x = r.next_int_bounded(wide) - r.next_int_bounded(wide);
        let z = r.next_int_bounded(wide) - r.next_int_bounded(wide);
        let q = p.add(x, y, z);
        let s = w.get(q);
        if (s.is_air() || [block::WATER, block::PACKED_ICE, block::ICE].contains(&s.block())) && Dir::ALL.iter().any(|d| is(w, q.rel(*d), block::BLUE_ICE)) {
            w.set(q, blue, flag::CLIENTS);
        }
    }
    true
}

fn icy(s: State) -> bool {
    [block::PACKED_ICE, block::SNOW_BLOCK, block::BLUE_ICE].contains(&s.block())
}

fn square(v: f64) -> f64 {
    v * v
}

/// An ellipse, turned and moved.
#[derive(Clone, Copy)]
struct Oval {
    sin: f64,
    cos: f64,
    at: (i32, i32),
}

impl Oval {
    fn new(angle: f64, at: (i32, i32)) -> Self {
        Self { sin: java::sin(angle), cos: java::cos(angle), at }
    }

    /// Negative inside.
    fn distance(self, x: i32, z: i32, a: i32, c: i32) -> f64 {
        let (x, z) = ((x - self.at.0) as f64, (z - self.at.1) as f64);
        square((x * self.cos - z * self.sin) / a as f64) + square((x * self.sin + z * self.cos) / c as f64) - 1.0
    }
}

fn round_radius(r: &mut impl RandomSource, y: i32, tall: i32, wide: i32) -> i32 {
    let k = 3.5 - r.next_float();
    let mut scale = (1.0 - (y * y) as f32 / (tall as f32 * k)) * wide as f32;
    if tall > 15 + r.next_int_bounded(5) {
        let y = if y < 3 + r.next_int_bounded(6) { y / 2 } else { y };
        scale = (1.0 - y as f32 / (tall as f32 * k * 0.4)) * wide as f32;
    }
    (scale / 2.0).ceil() as i32
}

fn steep_radius(r: &mut impl RandomSource, y: i32, tall: i32, wide: i32) -> i32 {
    let k = 1.0 + r.next_float() / 2.0;
    ((1.0 - y as f32 / (tall as f32 * k)) * wide as f32 / 2.0).ceil() as i32
}

struct Berg {
    ice: State,
    snowy: bool,
    oval: bool,
    turn: Oval,
    /// The short radius of an oval one.
    narrow: i32,
}

impl Berg {
    /// One block of the iceberg, if the place is inside it.
    #[allow(clippy::too_many_arguments)]
    fn block(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos, [x, y, z]: [i32; 3], tall: i32, radius: i32, a: i32) {
        let d = if self.oval {
            let c = if y > 0 && tall - y <= 3 { self.narrow - (4 - (tall - y)) } else { self.narrow };
            self.turn.distance(x, z, a, c)
        } else {
            let off = 10.0 * r.next_float().clamp(0.2, 0.8) / radius as f32;
            off as f64 + square(x as f64) + square(z as f64) - square(radius as f64)
        };
        if d >= 0.0 {
            return;
        }
        let edge = if self.oval { -0.5 } else { (-6 - r.next_int_bounded(3)) as f64 };
        if d > edge && r.next_double() > 0.9 {
            return;
        }
        let q = p.add(x, y, z);
        let old = w.get(q);
        if !old.is_air() && ![block::SNOW_BLOCK, block::ICE, block::WATER].contains(&old.block()) {
            return;
        }
        let even = !self.oval || r.next_double() > 0.05;
        let part = if self.oval { 3 } else { 2 };
        let snow = self.snowy
            && !old.is(block::WATER)
            && (tall - y) as f64 <= r.next_int_bounded((tall / part).max(1)) as f64 + tall as f64 * 0.6
            && even;
        w.set_all(q, if snow { default_state(block::SNOW_BLOCK) } else { self.ice });
    }

    fn cut(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos, wide: i32, tall: i32, long: i32, angle: f64) {
        let sx = if r.next_bool() { -1 } else { 1 };
        let sz = if r.next_bool() { -1 } else { 1 };
        let off = |r: &mut _| {
            let n = RandomSource::next_int_bounded(r, (wide / 2 - 2).max(1));
            if RandomSource::next_bool(r) { wide / 2 + 1 - RandomSource::next_int_bounded(r, (wide - wide / 2 - 1).max(1)) } else { n }
        };
        let (mut x, mut z) = (off(r), off(r));
        if self.oval {
            x = r.next_int_bounded((long - 5).max(1));
            z = x;
        }
        let angle = if self.oval { angle + std::f64::consts::FRAC_PI_2 } else { r.next_double() * 2.0 * std::f64::consts::PI };
        let hole = Oval::new(angle, (sx * x, sz * z));
        for y in 0..(tall - 3).max(0) {
            let n = round_radius(r, y, tall, wide);
            self.carve(w, p, n, y, hole, long);
        }
        let mut y = -1;
        while y > -tall + r.next_int_bounded(5) {
            let n = steep_radius(r, -y, tall, wide);
            self.carve(w, p, n, y, hole, long);
            y -= 1;
        }
    }

    fn carve(&self, w: &mut World, p: BlockPos, n: i32, y: i32, hole: Oval, long: i32) {
        let a = n + 1 + long / 3;
        let c = (n - 3).min(3) + self.narrow / 2 - 1;
        for x in -a..a {
            for z in -a..a {
                let q = p.add(x, y, z);
                if hole.distance(x, z, a, c) >= 0.0 || !icy(w.get(q)) {
                    continue;
                }
                if y < 0 {
                    w.set_all(q, default_state(block::WATER));
                } else {
                    w.set_all(q, AIR);
                    if w.get(q.rel(Dir::Up)).is(block::SNOW) {
                        w.set_all(q.rel(Dir::Up), AIR);
                    }
                }
            }
        }
    }

    fn smooth(&self, w: &mut World, p: BlockPos, wide: i32, tall: i32, long: i32) {
        let a = if self.oval { long } else { wide / 2 };
        for x in -a..=a {
            for z in -a..=a {
                for y in 0..=tall {
                    let q = p.add(x, y, z);
                    let s = w.get(q);
                    if !icy(s) && !s.is(block::SNOW) {
                        continue;
                    }
                    if w.get(q.rel(Dir::Down)).is_air() {
                        w.set_all(q, AIR);
                        w.set_all(q.rel(Dir::Up), AIR);
                    } else if icy(s) && Dir::HORIZONTAL.iter().filter(|d| !icy(w.get(q.rel(**d)))).count() >= 3 {
                        w.set_all(q, AIR);
                    }
                }
            }
        }
    }
}

pub fn iceberg(w: &mut World, r: &mut impl RandomSource, p: BlockPos, ice: State) -> bool {
    let p = BlockPos::new(p.x, SEA_LEVEL, p.z);
    let snowy = r.next_double() > 0.7;
    let angle = r.next_double() * 2.0 * std::f64::consts::PI;
    let long = 11 - r.next_int_bounded(5);
    let narrow = 3 + r.next_int_bounded(3);
    let oval = r.next_double() > 0.7;
    let mut tall = if oval { r.next_int_bounded(6) + 6 } else { r.next_int_bounded(15) + 3 };
    if !oval && r.next_double() > 0.9 {
        tall += r.next_int_bounded(19) + 7;
    }
    let deep = (tall + r.next_int_bounded(11)).min(18);
    let wide = (tall + r.next_int_bounded(7) - r.next_int_bounded(5)).min(11);
    let a = if oval { long } else { 11 };
    let berg = Berg { ice, snowy, oval, turn: Oval::new(angle, (0, 0)), narrow };
    for x in -a..a {
        for z in -a..a {
            for y in 0..tall {
                let n = if oval { ((1.0 - (y * y) as f32 / tall as f32) * wide as f32 / 2.0).ceil() as i32 } else { round_radius(r, y, tall, wide) };
                if oval || x < n {
                    berg.block(w, r, p, [x, y, z], tall, n, a);
                }
            }
        }
    }
    berg.smooth(w, p, wide, tall, long);
    for x in -a..a {
        for z in -a..a {
            for y in (1 - deep..0).rev() {
                let long = if oval { (a as f32 * (1.0 - (y * y) as f32 / (deep as f32 * 8.0))).ceil() as i32 } else { a };
                let n = steep_radius(r, -y, deep, wide);
                if x < n {
                    berg.block(w, r, p, [x, y, z], deep, n, long);
                }
            }
        }
    }
    if r.next_double() > if oval { 0.1 } else { 0.7 } {
        berg.cut(w, r, p, wide, tall, long, angle);
    }
    true
}

pub fn coral_tree(w: &mut World, r: &mut impl RandomSource, mut p: BlockPos, coral: &Placed) -> bool {
    for _ in 0..r.next_int_bounded(3) + 1 {
        if !coral.place(w, r, p) {
            return true;
        }
        p = p.rel(Dir::Up);
    }
    let n = r.next_int_bounded(3) + 2;
    let mut ways = Dir::HORIZONTAL;
    shuffle(&mut ways, r);
    for d in &ways[..n as usize] {
        let mut q = p.rel(*d);
        let mut run = 0;
        for i in 0..r.next_int_bounded(5) + 2 {
            if !coral.place(w, r, q) {
                break;
            }
            run += 1;
            q = q.rel(Dir::Up);
            if i == 0 || run >= 2 && r.next_float() < 0.25 {
                q = q.rel(*d);
                run = 0;
            }
        }
    }
    true
}

pub fn coral_claw(w: &mut World, r: &mut impl RandomSource, p: BlockPos, coral: &Placed) -> bool {
    if !coral.place(w, r, p) {
        return false;
    }
    let claw = Dir::HORIZONTAL[r.next_int_bounded(4) as usize];
    let n = r.next_int_bounded(2) + 2;
    let mut ways = [claw, claw.clockwise(), claw.clockwise().opposite()];
    shuffle(&mut ways, r);
    for d in &ways[..n as usize] {
        let side = r.next_int_bounded(2) + 1;
        let mut q = p.rel(*d);
        let (way, inward) = if *d == claw {
            (claw, r.next_int_bounded(3) + 2)
        } else {
            q = q.rel(Dir::Up);
            let way = [*d, Dir::Up][r.next_int_bounded(2) as usize];
            (way, r.next_int_bounded(3) + 3)
        };
        for _ in 0..side {
            if !coral.place(w, r, q) {
                break;
            }
            q = q.rel(way);
        }
        q = q.rel(way.opposite()).rel(Dir::Up);
        for _ in 0..inward {
            q = q.rel(claw);
            if !coral.place(w, r, q) {
                break;
            }
            if r.next_float() < 0.25 {
                q = q.rel(Dir::Up);
            }
        }
    }
    true
}

/// Magma on the ground below water.
pub fn magma(w: &mut World, r: &mut impl RandomSource, p: BlockPos, reach: i32, wide: i32, chance: f32) -> bool {
    let water = |s: State| s.is(block::WATER);
    let Some((Some(ground), _)) = super::cave::column(w, p, reach, water, |s| !water(s)) else { return false };
    let p = BlockPos::new(p.x, ground, p.z);
    let open = |w: &World, q: BlockPos, d: Dir| !face_hides(w.get(q), d);
    let mut any = false;
    for q in between(p.add(-wide, -wide, -wide), p.add(wide, wide, wide)) {
        if r.next_float() >= chance {
            continue;
        }
        let s = w.get(q);
        if water(s) || s.is_air() || open(w, q.rel(Dir::Down), Dir::Up) || Dir::HORIZONTAL.iter().any(|d| open(w, q.rel(*d), d.opposite())) {
            continue;
        }
        w.set(q, default_state(block::MAGMA_BLOCK), flag::CLIENTS);
        any = true;
    }
    any
}

