//! Gradient noise.

use serde_json::Value as Json;
use crate::seeds::{Dice, Seeds};
use vs_math::random::{LegacyRandom, RandomSource};

/// Blocks at regular distances. The values of a volume lie in one array, y fastest, then x, then z.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    pub size: [usize; 3],
    pub min: [i32; 3],
    pub step: [i32; 3],
}

impl Volume {
    pub fn new(size: [usize; 3], min: [i32; 3]) -> Self {
        Self { size, min, step: [1; 3] }
    }

    pub fn len(&self) -> usize {
        self.size[0] * self.size[1] * self.size[2]
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn block(&self, axis: usize, i: usize) -> i32 {
        self.min[axis] + i as i32 * self.step[axis]
    }

    #[inline]
    pub fn index(&self, x: usize, y: usize, z: usize) -> usize {
        y + (x + z * self.size[0]) * self.size[1]
    }

    /// Where the value of a block is, if the volume has it.
    pub fn index_of(&self, at: [i32; 3]) -> Option<usize> {
        let mut i = [0; 3];
        for a in 0..3 {
            let d = at[a] - self.min[a];
            if d < 0 || d % self.step[a] != 0 || d / self.step[a] >= self.size[a] as i32 {
                return None;
            }
            i[a] = (d / self.step[a]) as usize;
        }
        Some(self.index(i[0], i[1], i[2]))
    }
}

const GRADIENTS: [[f32; 3]; 16] = [
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [1.0, 0.0, -1.0],
    [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0],
    [0.0, -1.0, 1.0],
    [0.0, 1.0, -1.0],
    [0.0, -1.0, -1.0],
    [1.0, 1.0, 0.0],
    [0.0, -1.0, 1.0],
    [-1.0, 1.0, 0.0],
    [0.0, -1.0, -1.0],
];

#[inline(always)]
pub fn lerp(a: f32, x: f32, y: f32) -> f32 {
    x + a * (y - x)
}

#[inline(always)]
fn smooth(x: f32) -> f32 {
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

#[inline(always)]
fn wrap(x: f64) -> f64 {
    const HALF: f64 = 1.6777216e7;
    if (-HALF..HALF).contains(&x) { x } else { x - (x / 3.3554432e7 + 0.5).floor() * 3.3554432e7 }
}

/// One octave of noise. With `smear`, heights snap to steps, as in very old versions of the game.
struct Perlin {
    p: [u8; 256],
    offset: [f64; 3],
    smear: f64,
}

struct Heights {
    /// Steps that share a cell: the first after it, and the cell.
    runs: Vec<(u32, i32)>,
    rel: Vec<f32>,
    alpha: Vec<f32>,
}

impl Perlin {
    fn new(r: &mut impl RandomSource, smear: f64) -> Self {
        let offset = std::array::from_fn(|_| r.next_double() * 256.0);
        let mut p: [u8; 256] = std::array::from_fn(|i| i as u8);
        for i in 0..256 {
            p.swap(i, i + r.next_int_bounded(256 - i as i32) as usize);
        }
        Self { p, offset, smear }
    }

    #[inline(always)]
    fn at(&self, i: i32) -> i32 {
        self.p[(i & 255) as usize] as i32
    }

    #[inline(always)]
    fn gradient(&self, i: i32) -> &'static [f32; 3] {
        &GRADIENTS[(self.p[(i & 255) as usize] & 15) as usize]
    }

    fn smeared(&self, y: f64, rel: f64) -> f64 {
        if self.smear == 0.0 {
            return rel;
        }
        let limit = if y >= 0.0 && y < rel { y } else { rel };
        rel - (limit / self.smear + 1.0e-7f32 as f64).floor() * self.smear
    }

    fn get(&self, at: [f64; 3]) -> f32 {
        let [x, y, z]: [f64; 3] = std::array::from_fn(|i| wrap(at[i]) + self.offset[i]);
        let (fx, fy, fz) = (x.floor(), y.floor(), z.floor());
        let (rx, rz) = ((x - fx) as f32, (z - fz) as f32);
        let ry = self.smeared(at[1], y - fy) as f32;
        let (fx, cy, fz) = (fx as i32, fy as i32, fz as i32);
        let (x0, x1) = (self.at(fx), self.at(fx + 1));
        let corners = [self.at(x0 + cy), self.at(x1 + cy), self.at(x0 + cy + 1), self.at(x1 + cy + 1)];
        let d: [f32; 8] = std::array::from_fn(|i| {
            let g = self.gradient(corners[i & 3] + fz + (i >> 2) as i32);
            let (x, y, z) = (rx - (i & 1) as f32, ry - (i >> 1 & 1) as f32, rz - (i >> 2) as f32);
            g[0] * x + g[1] * y + g[2] * z
        });
        lerp3(smooth(rx), smooth((y - fy) as f32), smooth(rz), &d)
    }

    fn heights(&self, v: &Volume, scale: f64, h: &mut Heights) {
        h.runs.clear();
        h.rel.clear();
        h.alpha.clear();
        for i in 0..v.size[1] {
            let own = v.block(1, i) as f64 * scale;
            let y = wrap(own) + self.offset[1];
            let floor = y.floor();
            let cell = floor as i32;
            h.alpha.push(smooth((y - floor) as f32));
            h.rel.push(self.smeared(own, y - floor) as f32);
            match h.runs.last_mut() {
                Some(r) if r.1 == cell => r.0 = i as u32 + 1,
                _ => h.runs.push((i as u32 + 1, cell)),
            }
        }
    }

    fn add(&self, out: &mut [f32], v: &Volume, scale: [f64; 2], amplitude: f32, h: &mut Heights) {
        self.heights(v, scale[1], h);
        let xs = |i: usize| {
            let x = wrap(v.block(0, i) as f64 * scale[0]) + self.offset[0];
            (x.floor() as i32, (x - x.floor()) as f32)
        };
        for (iz, plane) in out.chunks_exact_mut(v.size[0] * v.size[1]).enumerate() {
            let z = wrap(v.block(2, iz) as f64 * scale[0]) + self.offset[2];
            let (fz, rz) = (z.floor() as i32, (z - z.floor()) as f32);
            let az = smooth(rz);
            for (ix, column) in plane.chunks_exact_mut(v.size[1]).enumerate() {
                let (fx, rx) = xs(ix);
                let ax = smooth(rx);
                let (x0, x1) = (self.at(fx), self.at(fx + 1));
                let mut from = 0;
                for &(to, cell) in &h.runs {
                    let corners = [self.at(x0 + cell), self.at(x1 + cell), self.at(x0 + cell + 1), self.at(x1 + cell + 1)];
                    let mut flat = [0.0f32; 8];
                    let mut up = [0.0f32; 8];
                    for i in 0..8 {
                        let g = self.gradient(corners[i & 3] + fz + (i >> 2) as i32);
                        flat[i] = g[0] * (rx - (i & 1) as f32) + g[2] * (rz - (i >> 2) as f32);
                        up[i] = g[1];
                    }
                    let to = to as usize;
                    for ((o, ry), ay) in column[from..to].iter_mut().zip(&h.rel[from..to]).zip(&h.alpha[from..to]) {
                        let top = *ry - 1.0;
                        let d = [
                            flat[0] + up[0] * ry,
                            flat[1] + up[1] * ry,
                            flat[2] + up[2] * top,
                            flat[3] + up[3] * top,
                            flat[4] + up[4] * ry,
                            flat[5] + up[5] * ry,
                            flat[6] + up[6] * top,
                            flat[7] + up[7] * top,
                        ];
                        *o += amplitude * lerp3(ax, *ay, az, &d);
                    }
                    from = to;
                }
            }
        }
    }
}

#[inline(always)]
fn lerp3(ax: f32, ay: f32, az: f32, d: &[f32; 8]) -> f32 {
    let low = lerp(ay, lerp(ax, d[0], d[1]), lerp(ax, d[2], d[3]));
    let high = lerp(ay, lerp(ax, d[4], d[5]), lerp(ax, d[6], d[7]));
    lerp(az, low, high)
}

struct Layer {
    noise: Perlin,
    frequency: f64,
    amplitude: f32,
}

/// Several octaves on top of each other.
pub struct Noise(Vec<Layer>);

/// The sum as Java's streams work it out.
fn careful_sum(v: impl Iterator<Item = f64>) -> f64 {
    let (mut sum, mut lost) = (0.0f64, 0.0f64);
    for n in v {
        let n = n - lost;
        let next = sum + n;
        lost = (next - sum) - n;
        sum = next;
    }
    sum - lost
}

impl Noise {
    /// `NormalNoise`: two layers for each octave of the description.
    pub fn new(j: &Json, r: &mut Dice) -> Self {
        let seeds = [r.fork_positional(), r.fork_positional()];
        Self::build(j, |i, name| seeds[i].from_hash_of(name))
    }

    /// The noises behind the biomes of the Nether, whose octaves take their numbers one after the other.
    pub fn nether(j: &Json, seed: i64) -> Self {
        let (factor, octaves) = Self::shape(j);
        let base = j["base_octave"].as_i64().unwrap_or(0) as i32;
        let count = j["octave_count"].as_i64().unwrap_or(1) as i32;
        assert!(base + count <= 0 && octaves.len() == count as usize, "such a noise is not supported");
        let factor = (factor * j["base_amplitude"].as_f64().unwrap_or(1.0)) as f32;
        let mut r = LegacyRandom::new(seed);
        let mut layers = Vec::new();
        for stretch in [1.0, 1.0181268882175227] {
            // The octave of whole blocks comes first and is not used, then the others follow downwards.
            let mut made: Vec<Perlin> = Vec::new();
            let first = Perlin::new(&mut r, 0.0);
            if base + count == 1 {
                made.push(first);
            }
            for octave in (base..0).rev() {
                if octave < base + count {
                    made.push(Perlin::new(&mut r, 0.0));
                } else {
                    (0..262).for_each(|_| _ = r.next_int());
                }
            }
            let mut value = 2f64.powi(count - 1) / (2f64.powi(count) - 1.0);
            for (i, noise) in made.into_iter().rev().enumerate() {
                layers.push(Layer { noise, frequency: 2f64.powi(base + i as i32) * stretch, amplitude: value as f32 * factor });
                value /= 2.0;
            }
        }
        Self(layers)
    }

    /// The noises of plants and geodes, which still use the old generator.
    pub fn legacy(j: &Json, seed: i64) -> Self {
        let mut r = LegacyRandom::new(seed);
        let seeds = [r.fork_positional(), r.fork_positional()];
        Self::build(j, |i, name| seeds[i].from_hash_of(name))
    }

    /// What all values are multiplied by, and the octaves with their share.
    fn shape(j: &Json) -> (f64, Vec<(i32, f64)>) {
        let base = j["base_octave"].as_i64().unwrap_or(0) as i32;
        let count = j["octave_count"].as_i64().unwrap_or(1) as i32;
        let start = j["base_amplitude"].as_f64().unwrap_or(1.0);
        let change = |i: i32| j["amplitude_modifiers"].get(i as usize).and_then(Json::as_f64).unwrap_or(1.0);
        let mut amplitude = start;
        if j["normalize"].as_bool() != Some(false) {
            amplitude *= 2f64.powi(count - 1) / (2f64.powi(count) - 1.0);
        }
        let octaves: Vec<(i32, f64)> = (0..count).map(|i| (base + i, amplitude * 0.5f64.powi(i) * change(i))).filter(|o| o.1 != 0.0).collect();
        let target = careful_sum(octaves.iter().map(|o| o.1.abs()));
        let mut spread = 0.0;
        for o in &octaves {
            let d = 0.2702247831245211 * o.1.abs();
            spread += d * d;
        }
        let spread = f64::sqrt(spread);
        let mut factor = if spread == 0.0 { 0.0 } else { target * 0.3333333333333333 / (spread * 2f64.sqrt()) };
        if j["normalize"].as_str() == Some("legacy") && factor != 0.0 {
            let used: Vec<i32> = (0..count).filter(|i| change(*i) != 0.0).collect();
            let span = used.last().unwrap_or(&0) - used.first().unwrap_or(&0);
            factor = start * 0.5 * 0.3333333333333333 / (0.1 * (1.0 + 1.0 / (span + 1) as f64));
        }
        (factor, octaves)
    }

    fn build<R: RandomSource>(j: &Json, random: impl Fn(usize, &str) -> R) -> Self {
        let (factor, octaves) = Self::shape(j);
        let mut layers = Vec::with_capacity(octaves.len() * 2);
        for (octave, amplitude) in octaves {
            let name = format!("octave_{octave}");
            let frequency = 2f64.powi(octave);
            let amplitude = (factor * amplitude) as f32;
            layers.push(Layer { noise: Perlin::new(&mut random(0, &name), 0.0), frequency, amplitude });
            layers.push(Layer { noise: Perlin::new(&mut random(1, &name), 0.0), frequency: frequency * 1.0181268882175227, amplitude });
        }
        Self(layers)
    }

    /// Reads a description by name and seeds it.
    pub fn load(read: &impl Fn(&str, &str) -> Json, name: &str, seeds: &Seeds) -> Self {
        let name = name.trim_start_matches("minecraft:");
        Self::new(&read("noise", name), &mut seeds.from_hash_of(&format!("minecraft:{name}")))
    }

    /// The noise that old versions made terrain with.
    pub fn smeared(r: &mut Dice, first: i32, smear: f64, value: f64) -> Self {
        let octaves = 1 - first;
        let mut value = value / (2f64.powi(octaves) - 1.0);
        let mut factor = 1.0;
        let mut layers = Vec::new();
        for _ in 0..octaves {
            layers.push(Layer { noise: Perlin::new(r, smear * factor), frequency: factor, amplitude: value as f32 });
            factor /= 2.0;
            value *= 2.0;
        }
        Self(layers)
    }

    pub fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        let mut v = 0.0;
        for l in &self.0 {
            v += l.amplitude * l.noise.get([x * l.frequency, y * l.frequency, z * l.frequency]);
        }
        v
    }

    /// Adds the noise at every place of a volume.
    pub fn add(&self, out: &mut [f32], v: &Volume, xz_scale: f64, y_scale: f64, amplitude: f32) {
        let mut h = Heights { runs: Vec::new(), rel: Vec::new(), alpha: Vec::new() };
        for l in &self.0 {
            l.noise.add(out, v, [xz_scale * l.frequency, y_scale * l.frequency], amplitude * l.amplitude, &mut h);
        }
    }
}

/// The noise that decides where the outer islands of the End are. Only its flat form is needed.
pub struct Simplex([u8; 256]);

impl Simplex {
    pub fn islands(seed: i64) -> Self {
        let mut r = LegacyRandom::new(seed);
        (0..17292).for_each(|_| _ = r.next_int());
        // Mojang leaves out the offset, but the numbers for it are drawn.
        Self(Perlin::new(&mut r, 0.0).p)
    }

    #[inline(always)]
    fn at(&self, i: i32) -> i32 {
        self.0[(i & 255) as usize] as i32
    }

    pub fn get(&self, x: f64, y: f64) -> f32 {
        let root = 3f64.sqrt();
        let (f2, g2) = (0.5 * (root - 1.0), (3.0 - root) / 6.0);
        let s = (x + y) * f2;
        let (i, j) = ((x + s).floor() as i32, (y + s).floor() as i32);
        let t = i.wrapping_add(j) as f64 * g2;
        let (x0, y0) = (x - (i as f64 - t), y - (j as f64 - t));
        let (i1, j1) = if x0 > y0 { (1, 0) } else { (0, 1) };
        let corner = |g: i32, x: f64, y: f64| {
            let t = 0.5 - x * x - y * y - 0.0;
            if t < 0.0 {
                return 0.0;
            }
            let t = t * t;
            let g = &GRADIENTS[(g % 12) as usize];
            t * t * (g[0] as f64 * x + g[1] as f64 * y + g[2] as f64 * 0.0)
        };
        let (ii, jj) = (i & 255, j & 255);
        let n0 = corner(self.at(ii + self.at(jj)), x0, y0);
        let n1 = corner(self.at(ii + i1 + self.at(jj + j1)), x0 - i1 as f64 + g2, y0 - j1 as f64 + g2);
        let n2 = corner(self.at(ii + 1 + self.at(jj + 1)), x0 - 1.0 + 2.0 * g2, y0 - 1.0 + 2.0 * g2);
        (70.0 * (n0 + n1 + n2)) as f32
    }
}
