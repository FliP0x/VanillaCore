//! How cold a place is.

use std::sync::LazyLock;
use vs_math::random::{LegacyRandom, RandomSource};

pub const SEA_LEVEL: i32 = 63;

/// The flat noise that decides about temperature and some plants. It is the same in every world.
pub struct Simplex([u8; 256]);

impl Simplex {
    fn new(r: &mut LegacyRandom) -> Self {
        for _ in 0..3 {
            r.next_double();
        }
        let mut p: [u8; 256] = std::array::from_fn(|i| i as u8);
        for i in 0..256 {
            p.swap(i, i + r.next_int_bounded(256 - i as i32) as usize);
        }
        Self(p)
    }

    fn at(&self, i: i32) -> i32 {
        self.0[(i & 255) as usize] as i32
    }

    pub fn get(&self, x: f64, y: f64) -> f32 {
        const GRADIENTS: [[f64; 2]; 12] = [
            [1.0, 1.0],
            [-1.0, 1.0],
            [1.0, -1.0],
            [-1.0, -1.0],
            [1.0, 0.0],
            [-1.0, 0.0],
            [1.0, 0.0],
            [-1.0, 0.0],
            [0.0, 1.0],
            [0.0, -1.0],
            [0.0, 1.0],
            [0.0, -1.0],
        ];
        let root = 3f64.sqrt();
        let (f2, g2) = (0.5 * (root - 1.0), (3.0 - root) / 6.0);
        let s = (x + y) * f2;
        let (i, j) = ((x + s).floor() as i32, (y + s).floor() as i32);
        let t = i.wrapping_add(j) as f64 * g2;
        let (x0, y0) = (x - (i as f64 - t), y - (j as f64 - t));
        let (i1, j1) = if x0 > y0 { (1, 0) } else { (0, 1) };
        let corner = |di: i32, dj: i32, x: f64, y: f64| {
            let mut t = 0.5 - x * x - y * y - 0.0;
            if t < 0.0 {
                return 0.0;
            }
            let g = GRADIENTS[(self.at((i & 255) + di + self.at((j & 255) + dj)) % 12) as usize];
            t *= t;
            t * t * (g[0] * x + g[1] * y)
        };
        let n0 = corner(0, 0, x0, y0);
        let n1 = corner(i1, j1, x0 - i1 as f64 + g2, y0 - j1 as f64 + g2);
        let n2 = corner(1, 1, x0 - 1.0 + 2.0 * g2, y0 - 1.0 + 2.0 * g2);
        (70.0 * (n0 + n1 + n2)) as f32
    }
}

static HEIGHT: LazyLock<Simplex> = LazyLock::new(|| Simplex::new(&mut LegacyRandom::new(1234)));
static FROZEN: LazyLock<[Simplex; 3]> = LazyLock::new(|| {
    let mut r = LegacyRandom::new(3456);
    std::array::from_fn(|_| Simplex::new(&mut r))
});
/// Used by many plants as well.
pub static INFO: LazyLock<Simplex> = LazyLock::new(|| Simplex::new(&mut LegacyRandom::new(2345)));

/// The temperature at a block, from that of its biome. Frozen seas have warmer patches.
pub fn at(base: f32, patchy: bool, x: i32, y: i32, z: i32) -> f32 {
    let mut t = base;
    if patchy {
        let (px, pz) = (x as f64 * 0.05, z as f64 * 0.05);
        let mut large = 0.0;
        for (n, (f, a)) in FROZEN.iter().zip([(1.0, 0.14285715f32), (0.5, 0.2857143), (0.25, 0.5714286)]) {
            large += a * n.get(px * f, pz * f);
        }
        let edge = INFO.get(x as f64 * 0.2, z as f64 * 0.2);
        if ((large * 7.0) as f64 + edge as f64) < 0.3 && (INFO.get(x as f64 * 0.09, z as f64 * 0.09) as f64) < 0.8 {
            t = 0.2;
        }
    }
    let snow = SEA_LEVEL + 17;
    if y <= snow {
        return t;
    }
    let v = HEIGHT.get((x as f32 / 8.0) as f64, (z as f32 / 8.0) as f64) * 8.0;
    t - (v + y as f32 - snow as f32) * 0.05 / 40.0
}

/// Whether it snows here rather than rains.
pub fn is_cold(base: f32, patchy: bool, x: i32, y: i32, z: i32) -> bool {
    at(base, patchy, x, y, z) < 0.15
}
