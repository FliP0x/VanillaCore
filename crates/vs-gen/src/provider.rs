//! Random numbers as descriptions spell them out.

use serde_json::Value as Json;
use vs_math::random::RandomSource;

pub fn kind(j: &Json) -> &str {
    j["type"].as_str().unwrap_or_default().trim_start_matches("minecraft:")
}

#[derive(Clone, Copy, Debug)]
pub enum Float {
    Constant(f32),
    Uniform(f32, f32),
    Trapezoid { min: f32, max: f32, plateau: f32 },
    Bell { mean: f32, spread: f32, min: f32, max: f32 },
}

impl Float {
    pub fn read(j: &Json) -> Self {
        let f = |k: &str| j[k].as_f64().unwrap_or(0.0) as f32;
        match kind(j) {
            "" => Float::Constant(j.as_f64().unwrap_or(1.0) as f32),
            "constant" => Float::Constant(f("value")),
            "uniform" => Float::Uniform(f("min_inclusive"), f("max_exclusive")),
            "trapezoid" => Float::Trapezoid { min: f("min"), max: f("max"), plateau: f("plateau") },
            "clamped_normal" => Float::Bell { mean: f("mean"), spread: f("deviation"), min: f("min"), max: f("max") },
            k => panic!("unknown float provider {k}"),
        }
    }

    pub fn get(self, r: &mut impl RandomSource) -> f32 {
        match self {
            Float::Constant(v) => v,
            Float::Uniform(min, max) => r.next_float() * (max - min) + min,
            Float::Trapezoid { min, max, plateau } => {
                let range = max - min;
                let start = (range - plateau) / 2.0;
                let end = range - start;
                min + r.next_float() * end + r.next_float() * start
            }
            Float::Bell { mean, spread, min, max } => (mean + r.next_gaussian() as f32 * spread).clamp(min, max),
        }
    }
}

/// How the numbers of a range are spread.
#[derive(Clone, Copy, Debug)]
enum Spread {
    Even,
    Low,
    VeryLow,
}

#[derive(Clone, Copy, Debug)]
pub struct Int {
    min: i32,
    max: i32,
    spread: Spread,
}

impl Int {
    pub fn read(j: &Json) -> Self {
        let get = |k: &str| j[k].as_i64().unwrap_or(0) as i32;
        let spread = match kind(j) {
            "" => {
                let v = j.as_i64().unwrap_or(0) as i32;
                return Self { min: v, max: v, spread: Spread::Even };
            }
            "uniform" => Spread::Even,
            "biased_to_bottom" => Spread::Low,
            "very_biased_to_bottom" => Spread::VeryLow,
            k => panic!("unknown int provider {k}"),
        };
        Self { min: get("min_inclusive"), max: get("max_inclusive"), spread }
    }

    pub fn get(self, r: &mut impl RandomSource) -> i32 {
        let mut n = self.max - self.min + 1;
        let rounds = match self.spread {
            _ if n == 1 && matches!(self.spread, Spread::Even) => return self.min,
            Spread::Even => 1,
            Spread::Low => 2,
            Spread::VeryLow => 3,
        };
        for _ in 0..rounds {
            n = r.next_int_bounded(n) + 1;
        }
        self.min + n - 1
    }
}

/// A height, counted from the zero level, the bottom or the top.
pub fn anchor(j: &Json) -> i32 {
    anchor_in(j, crate::MIN_Y, crate::HEIGHT)
}

/// The same where terrain begins at another height.
pub fn anchor_in(j: &Json, low: i32, height: usize) -> i32 {
    let get = |k: &str| j[k].as_i64().map(|v| v as i32);
    let top = low + height as i32 - 1;
    get("absolute").or(get("above_bottom").map(|v| low + v)).or(get("below_top").map(|v| top - v)).expect("a height")
}
