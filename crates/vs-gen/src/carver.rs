//! Caves and canyons dug as winding tunnels.

use crate::provider::{Float, Int, anchor_in, kind};
use crate::{HEIGHT, MIN_Y};
use serde_json::Value as Json;
use std::f32::consts::PI;
use vs_math::mth::{cos, sin};
use vs_math::random::{LegacyRandom, RandomSource};

/// How many chunks away a tunnel can start.
const REACH: i32 = 8;

/// The dug out blocks of a chunk: a bit for each, by column (x first) and height.
pub struct Mask {
    bits: Box<[[u64; 6]; 256]>,
    pub any: bool,
}

impl Mask {
    #[inline]
    fn set(&mut self, x: usize, y: i32, z: usize) {
        let i = (y - MIN_Y) as usize;
        self.bits[x << 4 | z][i >> 6] |= 1 << (i & 63);
        self.any = true;
    }

    /// The runs of a column from the bottom up: lowest and highest block.
    pub fn runs(&self, x: usize, z: usize, mut f: impl FnMut(i32, i32)) {
        let column = &self.bits[x << 4 | z];
        if *column == [0; 6] {
            return;
        }
        let mut start = None;
        for i in 0..=HEIGHT {
            let set = i < HEIGHT && column[i >> 6] >> (i & 63) & 1 != 0;
            match (set, start) {
                (true, None) => start = Some(i),
                (false, Some(s)) => {
                    f(MIN_Y + s as i32, MIN_Y + i as i32 - 1);
                    start = None;
                }
                _ => {}
            }
        }
    }
}

struct Cave {
    count: Int,
    thickness: Float,
    weird: bool,
    room_y: Float,
    radius_x: Float,
    radius_y: Float,
    start_y: Float,
    floor: Float,
}

struct Canyon {
    rotation: Float,
    distance: Float,
    thickness: Float,
    smoothness: i32,
    radius_x: Float,
    radius_y: f32,
    radius_y_center: f32,
    y_scale: Float,
}

enum Shape {
    Cave(Cave),
    Canyon(Canyon),
}

pub struct Carver {
    probability: f32,
    y: (i32, i32),
    shape: Shape,
}

/// The chunk being dug.
struct Dig<'a> {
    cx: i32,
    cz: i32,
    /// The lowest and the highest block that may go.
    limits: (i32, i32),
    mask: &'a mut Mask,
}

impl Dig<'_> {
    fn middle(&self) -> (f64, f64) {
        ((self.cx * 16 + 8) as f64, (self.cz * 16 + 8) as f64)
    }

    fn can_reach(&self, x: f64, z: f64, left: i32, thickness: f32) -> bool {
        let (mx, mz) = self.middle();
        let (dx, dz, left) = (x - mx, z - mz, left as f64);
        let r = (thickness + 2.0 + 16.0) as f64;
        dx * dx + dz * dz - left * left <= r * r
    }

    fn ellipsoid(&mut self, [x, y, z]: [f64; 3], rx: f64, ry: f64, skip: impl Fn(f64, f64, i32) -> bool) {
        let (mx, mz) = self.middle();
        let most = 16.0 + rx * 2.0;
        if (x - mx).abs() > most || (z - mz).abs() > most {
            return;
        }
        let range = |v: f64, chunk: i32| {
            let min = chunk * 16;
            (((v - rx).floor() as i32 - min - 1).max(0), ((v + rx).floor() as i32 - min).min(15))
        };
        let ((x0, x1), (z0, z1)) = (range(x, self.cx), range(z, self.cz));
        let (y0, y1) = (((y - ry).floor() as i32 - 1).max(self.limits.0), ((y + ry).floor() as i32 + 1).min(self.limits.1));
        for bx in x0..=x1 {
            let dx = ((self.cx * 16 + bx) as f64 + 0.5 - x) / rx;
            for bz in z0..=z1 {
                let dz = ((self.cz * 16 + bz) as f64 + 0.5 - z) / rx;
                let flat = dx * dx + dz * dz;
                if flat >= 1.0 {
                    continue;
                }
                for by in y0 + 1..=y1 {
                    let dy = (by as f64 - 0.5 - y) / ry;
                    if !skip(flat, dy, by) {
                        self.mask.set(bx as usize, by, bz as usize);
                    }
                }
            }
        }
    }
}

/// A tunnel's course.
#[derive(Clone, Copy)]
struct Tunnel {
    seed: i64,
    at: [f64; 3],
    radius: (f64, f64),
    thickness: f32,
    yaw: f32,
    pitch: f32,
    step: i32,
    length: i32,
    y_scale: f64,
    floor: f64,
}

impl Tunnel {
    fn advance(&mut self) {
        let level = cos(self.pitch as f64);
        self.at[0] += (cos(self.yaw as f64) * level) as f64;
        self.at[1] += sin(self.pitch as f64) as f64;
        self.at[2] += (sin(self.yaw as f64) * level) as f64;
    }

    fn dig(mut self, d: &mut Dig) {
        let mut r = LegacyRandom::new(self.seed);
        let split = r.next_int_bounded(self.length / 2) + self.length / 4;
        let steep = r.next_int_bounded(6) == 0;
        let (mut turn, mut tilt) = (0.0f32, 0.0f32);
        let floor = self.floor;
        for step in self.step..self.length {
            let rx = 1.5 + (sin((PI * step as f32 / self.length as f32) as f64) * self.thickness) as f64;
            let ry = rx * self.y_scale;
            self.advance();
            self.pitch *= if steep { 0.92 } else { 0.7 };
            self.pitch += tilt * 0.1;
            self.yaw += turn * 0.1;
            tilt *= 0.9;
            turn *= 0.75;
            tilt += (r.next_float() - r.next_float()) * r.next_float() * 2.0;
            turn += (r.next_float() - r.next_float()) * r.next_float() * 4.0;
            if step == split && self.thickness > 1.0 {
                for side in [-1.0, 1.0] {
                    let seed = r.next_long();
                    let thickness = r.next_float() * 0.5 + 0.5;
                    let yaw = self.yaw + side * (PI / 2.0);
                    Tunnel { seed, thickness, yaw, pitch: self.pitch / 3.0, step, y_scale: 1.0, ..self }.dig(d);
                }
                return;
            }
            if r.next_int_bounded(4) != 0 {
                if !d.can_reach(self.at[0], self.at[2], self.length - step, self.thickness) {
                    return;
                }
                d.ellipsoid(self.at, rx * self.radius.0, ry * self.radius.1, |flat, dy, _| dy <= floor || flat_sum(flat, dy) >= 1.0);
            }
        }
    }
}

#[inline(always)]
fn flat_sum(flat: f64, dy: f64) -> f64 {
    flat + dy * dy
}

impl Carver {
    /// Reads a description for terrain from height `low` on.
    pub fn read(j: &Json, low: i32, height: usize) -> Self {
        let float = |k: &str| Float::read(&j[k]);
        let shape = match kind(j) {
            "cave" => Shape::Cave(Cave {
                count: Int::read(&j["count"]),
                thickness: float("thickness"),
                weird: j["weird_thickness_bias"] == true,
                room_y: float("room_vertical_radius_multiplier"),
                radius_x: float("horizontal_radius_multiplier"),
                radius_y: float("vertical_radius_multiplier"),
                start_y: float("start_vertical_radius_multiplier"),
                floor: float("floor_level"),
            }),
            "canyon" => {
                let s = &j["shape"];
                let part = |k: &str| Float::read(&s[k]);
                let num = |k: &str| s[k].as_f64().unwrap_or(0.0) as f32;
                Shape::Canyon(Canyon {
                    rotation: float("vertical_rotation"),
                    distance: part("distance_factor"),
                    thickness: part("thickness"),
                    smoothness: num("width_smoothness") as i32,
                    radius_x: part("horizontal_radius_factor"),
                    radius_y: num("vertical_radius_default_factor"),
                    radius_y_center: num("vertical_radius_center_factor"),
                    y_scale: part("y_scale"),
                })
            }
            k => panic!("unknown carver {k}"),
        };
        let y = &j["y"];
        assert_eq!(kind(y), "uniform", "tunnels start at evenly spread heights");
        Self { probability: j["probability"].as_f64().unwrap_or(0.0) as f32, y: (anchor_in(&y["min_inclusive"], low, height), anchor_in(&y["max_inclusive"], low, height)), shape }
    }

    fn start(&self, r: &mut LegacyRandom, x: i32, z: i32) -> [f64; 3] {
        let x = x * 16 + r.next_int_bounded(16);
        let y = r.next_int_between_inclusive(self.y.0, self.y.1);
        let z = z * 16 + r.next_int_bounded(16);
        [x as f64, y as f64, z as f64]
    }

    fn carve(&self, r: &mut LegacyRandom, (x, z): (i32, i32), d: &mut Dig) {
        const LONGEST: i32 = (4 * 2 - 1) * 16;
        match &self.shape {
            Shape::Cave(c) => {
                for _ in 0..c.count.get(r) {
                    let at = self.start(r, x, z);
                    let radius = (c.radius_x.get(r) as f64, c.radius_y.get(r) as f64);
                    let y_scale = c.start_y.get(r) as f64;
                    let floor = c.floor.get(r) as f64;
                    let mut tunnels = 1;
                    if r.next_int_bounded(4) == 0 {
                        let scale = c.room_y.get(r) as f64;
                        let thickness = 1.0 + r.next_float() * 6.0;
                        let rx = 1.5 + (sin((PI / 2.0) as f64) * thickness) as f64;
                        d.ellipsoid([at[0] + 1.0, at[1], at[2]], rx, rx * scale, |flat, dy, _| dy <= floor || flat_sum(flat, dy) >= 1.0);
                        tunnels += r.next_int_bounded(4);
                    }
                    for _ in 0..tunnels {
                        let yaw = r.next_float() * (PI * 2.0);
                        let pitch = (r.next_float() - 0.5) / 4.0;
                        let mut thickness = c.thickness.get(r);
                        if c.weird && r.next_int_bounded(10) == 0 {
                            thickness *= r.next_float() * r.next_float() * 3.0 + 1.0;
                        }
                        let length = LONGEST - r.next_int_bounded(LONGEST / 4);
                        let seed = r.next_long();
                        Tunnel { seed, at, radius, thickness, yaw, pitch, step: 0, length, y_scale, floor }.dig(d);
                    }
                }
            }
            Shape::Canyon(c) => {
                let at = self.start(r, x, z);
                let yaw = r.next_float() * (PI * 2.0);
                let pitch = c.rotation.get(r);
                let y_scale = c.y_scale.get(r) as f64;
                let thickness = c.thickness.get(r);
                let length = (LONGEST as f32 * c.distance.get(r)) as i32;
                let seed = r.next_long();
                c.dig(Tunnel { seed, at, radius: (1.0, 1.0), thickness, yaw, pitch, step: 0, length, y_scale, floor: 0.0 }, d);
            }
        }
    }
}

impl Canyon {
    fn dig(&self, mut t: Tunnel, d: &mut Dig) {
        let mut r = LegacyRandom::new(t.seed);
        let mut width = 1.0f32;
        let widths: [f32; HEIGHT] = std::array::from_fn(|i| {
            if i == 0 || r.next_int_bounded(self.smoothness) == 0 {
                width = 1.0 + r.next_float() * r.next_float();
            }
            width * width
        });
        let (mut turn, mut tilt) = (0.0f32, 0.0f32);
        for step in 0..t.length {
            let mut rx = 1.5 + (sin((step as f32 * PI / t.length as f32) as f64) * t.thickness) as f64;
            let mut ry = rx * t.y_scale;
            rx *= self.radius_x.get(&mut r) as f64;
            let middle = 1.0 - (0.5 - step as f32 / t.length as f32).abs() * 2.0;
            let factor = self.radius_y + self.radius_y_center * middle;
            ry = factor as f64 * ry * (r.next_float() * (1.0 - 0.75) + 0.75) as f64;
            t.advance();
            t.pitch *= 0.7;
            t.pitch += tilt * 0.05;
            t.yaw += turn * 0.05;
            tilt *= 0.8;
            turn *= 0.5;
            tilt += (r.next_float() - r.next_float()) * r.next_float() * 2.0;
            turn += (r.next_float() - r.next_float()) * r.next_float() * 4.0;
            if r.next_int_bounded(4) != 0 {
                if !d.can_reach(t.at[0], t.at[2], t.length - step, t.thickness) {
                    return;
                }
                d.ellipsoid(t.at, rx, ry, |flat, dy, y| flat * widths[(y - MIN_Y - 1) as usize] as f64 + dy * dy / 6.0 >= 1.0);
            }
        }
    }
}

/// Everything dug into a chunk by tunnels that start in it or around it.
pub fn carve(carvers: &[Carver], seed: i64, limits: (i32, i32), cx: i32, cz: i32) -> Mask {
    let mut mask = Mask { bits: Box::new([[0; 6]; 256]), any: false };
    let scales: Vec<(i64, i64, i64)> = (0..carvers.len() as i64)
        .map(|i| {
            let seed = seed.wrapping_add(i);
            let mut r = LegacyRandom::new(seed);
            (seed, r.next_long(), r.next_long())
        })
        .collect();
    for x in cx - REACH..=cx + REACH {
        for z in cz - REACH..=cz + REACH {
            for (c, (seed, sx, sz)) in carvers.iter().zip(&scales) {
                let mut r = LegacyRandom::new((x as i64).wrapping_mul(*sx) ^ (z as i64).wrapping_mul(*sz) ^ seed);
                if r.next_float() <= c.probability {
                    c.carve(&mut r, (x, z), &mut Dig { cx, cz, limits, mask: &mut mask });
                }
            }
        }
    }
    mask
}
