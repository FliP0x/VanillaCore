//! Port of the parts of `net.minecraft.util.Mth` that depend on exact rounding.

use crate::java;
use std::sync::LazyLock;

const SIN_SCALE: f64 = 10430.378350470453;

static SIN: LazyLock<Vec<f32>> = LazyLock::new(|| {
    let mut all: Vec<f32> = (0..65536).map(|i| java::sin(i as f64 / SIN_SCALE) as f32).collect();
    // Quarter turns are exact.
    for (i, v) in [(0, 0.0), (16384, 1.0), (32768, 0.0), (49152, -1.0)] {
        all[i] = v;
    }
    all
});

struct AtanTables {
    asin: [f64; 257],
    cos: [f64; 257],
}

static ATAN: LazyLock<AtanTables> = LazyLock::new(|| {
    let mut t = AtanTables {
        asin: [0.0; 257],
        cos: [0.0; 257],
    };
    for i in 0..257 {
        let a = java::asin(i as f64 / 256.0);
        t.asin[i] = a;
        t.cos[i] = java::cos(a);
    }
    t
});

/// Table-based sine of the nearest entry. Rust's float-to-integer casts saturate exactly like Java's.
pub fn sin(i: f64) -> f32 {
    let v = SIN[((i.abs() * SIN_SCALE + 0.5) as i64 & 65535) as usize];
    if i >= 0.0 { v } else { -v }
}

pub fn cos(i: f64) -> f32 {
    SIN[((i.abs() * SIN_SCALE + 16384.0 + 0.5) as i64 & 65535) as usize]
}

pub fn fast_inv_sqrt(x: f64) -> f64 {
    let half = 0.5 * x;
    let guess = f64::from_bits(6910469410427058090i64.wrapping_sub(x.to_bits() as i64 >> 1) as u64);
    guess * (1.5 - half * guess * guess)
}

pub fn atan2(mut y: f64, mut x: f64) -> f64 {
    let d2 = x * x + y * y;
    if d2.is_nan() {
        return f64::NAN;
    }
    let neg_y = y < 0.0;
    if neg_y {
        y = -y;
    }
    let neg_x = x < 0.0;
    if neg_x {
        x = -x;
    }
    let steep = y > x;
    if steep {
        std::mem::swap(&mut x, &mut y);
    }
    let rinv = fast_inv_sqrt(d2);
    x *= rinv;
    y *= rinv;
    let bias = f64::from_bits(4805340802404319232);
    let yp = bias + y;
    let index = yp.to_bits() as i32 as usize;
    let phi = ATAN.asin[index];
    let c_phi = ATAN.cos[index];
    let s_phi = yp - bias;
    let sd = y * c_phi - x * s_phi;
    let d = (6.0 + sd * sd) * sd * 0.16666666666666666;
    let mut theta = phi + d;
    if steep {
        theta = std::f64::consts::FRAC_PI_2 - theta;
    }
    if neg_x {
        theta = std::f64::consts::PI - theta;
    }
    if neg_y {
        theta = -theta;
    }
    theta
}

/// Seed for position-based randomness. The x product is 32-bit in Java, the z product 64-bit.
pub fn position_seed(x: i32, y: i32, z: i32) -> i64 {
    let s = x.wrapping_mul(3129871) as i64 ^ (z as i64).wrapping_mul(116129781) ^ y as i64;
    let s = s
        .wrapping_mul(s)
        .wrapping_mul(42317861)
        .wrapping_add(s.wrapping_mul(11));
    s >> 16
}
