//! Ground that rises to structures and makes room for them.

use super::{Adapt, Area, Start, Structures};
use crate::pos::{BlockPos, ChunkPos};
use std::sync::{Arc, LazyLock};
use vs_gen::density::Beard;
use vs_gen::noise::Volume;
use vs_math::mth::fast_inv_sqrt;

/// `Beardifier`: how the structures around a chunk change its ground.
pub struct Ground {
    pieces: Vec<(Area, Adapt, i32)>,
    joins: Vec<[i32; 3]>,
    /// Outside of this nothing changes.
    area: Area,
}

const REACH: i32 = 12;
const WIDE: usize = 24;

static KERNEL: LazyLock<Vec<f32>> = LazyLock::new(|| {
    let one = |i: usize| {
        let at = |v: usize| v as f64 - REACH as f64;
        let (z, x, y) = (at(i / WIDE / WIDE), at(i / WIDE % WIDE), at(i % WIDE) + 0.5);
        vs_math::java::pow(std::f64::consts::E, -(x * x + y * y + z * z) / 16.0) as f32
    };
    (0..WIDE * WIDE * WIDE).map(one).collect()
});

fn bury(x: f32, y: f32, z: f32) -> f32 {
    let d = x * x + y * y + z * z;
    if d >= 36.0 { 0.0 } else { 1.0 - d.sqrt() / 6.0 }
}

fn beard(kernel: &[f32], x: i32, y: i32, z: i32, above: i32) -> f32 {
    let (i, j, k) = (x + REACH, y + REACH, z + REACH);
    let inside = |v: i32| (0..WIDE as i32).contains(&v);
    if !inside(i) || !inside(j) || !inside(k) {
        return 0.0;
    }
    let up = above as f32 + 0.5;
    let d = (x * x) as f32 + up * up + (z * z) as f32;
    let v = -up * fast_inv_sqrt((d / 2.0) as f64) as f32 / 2.0;
    v * kernel[(k as usize * WIDE + i as usize) * WIDE + j as usize]
}

/// Distance of a value from a range.
fn off(v: i32, low: i32, high: i32) -> i32 {
    (low - v).max(v - high).max(0)
}

impl Ground {
    /// Gives nothing if no structure changes the ground.
    pub fn new(all: &Structures, near: &[Arc<Start>], c: ChunkPos) -> Option<Self> {
        let (x, z) = (c.x * 16, c.z * 16);
        let mut out = Self { pieces: Vec::new(), joins: Vec::new(), area: Area::NONE };
        for s in near {
            let adapt = all.all[s.kind].adapt;
            if adapt == Adapt::None {
                continue;
            }
            for p in &s.pieces {
                let a = &p.area;
                if a.high[0] < x - REACH || a.low[0] > x + 15 + REACH || a.high[2] < z - REACH || a.low[2] > z + 15 + REACH {
                    continue;
                }
                if let Some(floor) = p.floor {
                    out.pieces.push((*a, adapt, floor));
                    out.area = out.area.with(a);
                }
                for j in &p.joins {
                    if j[0] > x - REACH && j[2] > z - REACH && j[0] < x + 15 + REACH && j[2] < z + 15 + REACH {
                        out.joins.push(*j);
                        out.area = out.area.with(&Area { low: *j, high: *j });
                    }
                }
            }
        }
        (out.area != Area::NONE).then(|| Self { area: out.area.grown(WIDE as i32), ..out })
    }

    fn piece(kernel: &[f32], (a, adapt, floor): &(Area, Adapt, i32), [x, y, z]: [i32; 3]) -> f32 {
        let (dx, dz) = (off(x, a.low[0], a.high[0]), off(z, a.low[2], a.high[2]));
        let ground = a.low[1] + floor;
        let above = y - ground;
        match adapt {
            Adapt::None => 0.0,
            Adapt::Bury => bury(dx as f32, above as f32 / 2.0, dz as f32),
            Adapt::Thin => beard(kernel, dx, above, dz, above) * 0.8,
            Adapt::Box => beard(kernel, dx, (ground - y).max(y - a.high[1]).max(0), dz, above) * 0.8,
            Adapt::Enclose => bury(dx as f32 / 2.0, off(y, a.low[1], a.high[1]) as f32 / 2.0, dz as f32 / 2.0) * 0.8,
        }
    }
}

impl Beard for Ground {
    fn at(&self, at: [i32; 3]) -> f32 {
        if !self.area.has(BlockPos::new(at[0], at[1], at[2])) {
            return 0.0;
        }
        let k = &KERNEL;
        let sum = self.pieces.iter().fold(0.0, |s, p| s + Self::piece(k, p, at));
        self.joins.iter().fold(sum, |s, j| s + beard(k, at[0] - j[0], at[1] - j[1], at[2] - j[2], at[1] - j[1]) * 0.4)
    }

    /// Goes from piece to piece instead of block to block, since each one matters only close to it.
    fn fill(&self, out: &mut [f32], v: &Volume) -> bool {
        let last = |i: usize| v.block(i, v.size[i] - 1);
        if (0..3).any(|i| self.area.high[i] < v.min[i] || self.area.low[i] > last(i)) {
            return false;
        }
        out.fill(0.0);
        let range = |i: usize, low: i32, high: i32| {
            let step = v.step[i];
            let from = (low.max(self.area.low[i]) - v.min[i]).max(0).div_euclid(step) as usize;
            let to = (high.min(self.area.high[i]) - v.min[i]).div_euclid(step).min(v.size[i] as i32 - 1);
            from..(to + 1).max(0) as usize
        };
        let k = &KERNEL;
        let mut add = |low: [i32; 3], high: [i32; 3], f: &dyn Fn([i32; 3]) -> f32| {
            let ys = range(1, low[1], high[1]);
            for z in range(2, low[2], high[2]) {
                for x in range(0, low[0], high[0]) {
                    for y in ys.clone() {
                        out[v.index(x, y, z)] += f([v.block(0, x), v.block(1, y), v.block(2, z)]);
                    }
                }
            }
        };
        for p in &self.pieces {
            let (a, floor) = (&p.0, p.0.low[1] + p.2);
            // Never closer than the reach, on either side of the floor and the ceiling.
            let (low, high) = (a.low[1].min(floor), a.high[1].max(floor));
            add([a.low[0] - REACH, low - REACH, a.low[2] - REACH], [a.high[0] + REACH, high + REACH, a.high[2] + REACH], &|at| Self::piece(k, p, at));
        }
        for j in &self.joins {
            add(j.map(|v| v - REACH), j.map(|v| v + REACH), &|at| beard(k, at[0] - j[0], at[1] - j[1], at[2] - j[2], at[1] - j[1]) * 0.4);
        }
        true
    }
}
