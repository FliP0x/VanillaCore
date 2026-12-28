//! Vanilla's two random number generators.

use crate::{hash::java_string_hash, java, mth::position_seed};
use md5::{Digest, Md5};

const FLOAT_UNIT: f32 = 5.9604645E-8;
const DOUBLE_UNIT: f64 = 1.1102230246251565E-16;

pub trait RandomSource {
    fn set_seed(&mut self, seed: i64);
    fn next_int(&mut self) -> i32;
    fn next_int_bounded(&mut self, bound: i32) -> i32;
    fn next_long(&mut self) -> i64;
    fn next_bool(&mut self) -> bool;
    fn next_float(&mut self) -> f32;
    fn next_double(&mut self) -> f64;
    fn next_gaussian(&mut self) -> f64;

    fn next_int_between_inclusive(&mut self, min: i32, max: i32) -> i32 {
        self.next_int_bounded(max.wrapping_sub(min).wrapping_add(1))
            .wrapping_add(min)
    }

    fn triangle(&mut self, mean: f64, spread: f64) -> f64 {
        mean + spread * (self.next_double() - self.next_double())
    }
}

fn polar_gaussian(spare: &mut Option<f64>, mut next_double: impl FnMut() -> f64) -> f64 {
    if let Some(v) = spare.take() {
        return v;
    }
    loop {
        let x = 2.0 * next_double() - 1.0;
        let y = 2.0 * next_double() - 1.0;
        let r = x * x + y * y;
        if r < 1.0 && r != 0.0 {
            let m = (-2.0 * java::log(r) / r).sqrt();
            *spare = Some(y * m);
            return x * m;
        }
    }
}

const LCG_MULTIPLIER: i64 = 25214903917;
const LCG_MASK: i64 = (1 << 48) - 1;

/// `LegacyRandomSource`: the generator behind world and entity randomness.
#[derive(Clone, Debug)]
pub struct LegacyRandom {
    seed: i64,
    spare: Option<f64>,
}

impl LegacyRandom {
    pub fn new(seed: i64) -> Self {
        Self {
            seed: (seed ^ LCG_MULTIPLIER) & LCG_MASK,
            spare: None,
        }
    }

    /// The scrambled state, for comparing generators.
    pub fn seed(&self) -> i64 {
        self.seed
    }

    #[inline]
    fn bits(&mut self, bits: u32) -> i32 {
        self.seed = self.seed.wrapping_mul(LCG_MULTIPLIER).wrapping_add(11) & LCG_MASK;
        (self.seed >> (48 - bits)) as i32
    }

    pub fn fork(&mut self) -> Self {
        Self::new(self.next_long())
    }

    pub fn fork_positional(&mut self) -> LegacyPositional {
        LegacyPositional(self.next_long())
    }
}

/// Everything `BitRandomSource` builds from a number of random bits.
macro_rules! from_bits {
    () => {
        fn next_int(&mut self) -> i32 {
            self.bits(32)
        }

        fn next_int_bounded(&mut self, bound: i32) -> i32 {
            assert!(bound > 0, "bound must be positive");
            if bound & (bound - 1) == 0 {
                return ((bound as i64 * self.bits(31) as i64) >> 31) as i32;
            }
            loop {
                let sample = self.bits(31);
                let modulo = sample % bound;
                if sample.wrapping_sub(modulo).wrapping_add(bound - 1) >= 0 {
                    return modulo;
                }
            }
        }

        fn next_long(&mut self) -> i64 {
            let upper = self.bits(32) as i64;
            let lower = self.bits(32) as i64;
            (upper << 32).wrapping_add(lower)
        }

        fn next_bool(&mut self) -> bool {
            self.bits(1) != 0
        }

        fn next_float(&mut self) -> f32 {
            self.bits(24) as f32 * FLOAT_UNIT
        }

        fn next_double(&mut self) -> f64 {
            let upper = self.bits(26) as i64;
            let lower = self.bits(27) as i64;
            ((upper << 27) + lower) as f64 * DOUBLE_UNIT
        }

        fn next_gaussian(&mut self) -> f64 {
            let mut spare = self.spare.take();
            let v = polar_gaussian(&mut spare, || self.next_double());
            self.spare = spare;
            v
        }
    };
}

impl RandomSource for LegacyRandom {
    fn set_seed(&mut self, seed: i64) {
        *self = Self::new(seed);
    }

    from_bits!();
}

/// `WorldgenRandom` over the generator behind terrain: what places everything on top of it.
#[derive(Clone, Debug)]
pub struct WorldgenRandom {
    from: XoroshiroRandom,
    /// Not reset with a new seed, just like Mojang's.
    spare: Option<f64>,
}

impl WorldgenRandom {
    pub fn new(seed: i64) -> Self {
        Self { from: XoroshiroRandom::new(seed), spare: None }
    }

    #[inline]
    fn bits(&mut self, bits: u32) -> i32 {
        (self.from.next_long() as u64 >> (64 - bits)) as i32
    }
}

impl RandomSource for WorldgenRandom {
    fn set_seed(&mut self, seed: i64) {
        self.from.set_seed(seed);
    }

    from_bits!();
}

#[derive(Clone, Copy, Debug)]
pub struct LegacyPositional(i64);

impl LegacyPositional {
    pub fn at(&self, x: i32, y: i32, z: i32) -> LegacyRandom {
        LegacyRandom::new(position_seed(x, y, z) ^ self.0)
    }

    pub fn from_hash_of(&self, name: &str) -> LegacyRandom {
        LegacyRandom::new(java_string_hash(name) as i64 ^ self.0)
    }
}

pub fn mix_stafford13(z: i64) -> i64 {
    let mut z = z as u64;
    z = (z ^ (z >> 30)).wrapping_mul(-4658895280553007687i64 as u64);
    z = (z ^ (z >> 27)).wrapping_mul(-7723592293110705685i64 as u64);
    (z ^ (z >> 31)) as i64
}

const GOLDEN_RATIO: i64 = -7046029254386353131;
const SILVER_RATIO: i64 = 7640891576956012809;

/// `XoroshiroRandomSource`: the generator behind terrain.
#[derive(Clone, Debug)]
pub struct XoroshiroRandom {
    lo: u64,
    hi: u64,
    spare: Option<f64>,
}

impl XoroshiroRandom {
    pub fn new(seed: i64) -> Self {
        let lo = seed ^ SILVER_RATIO;
        let hi = lo.wrapping_add(GOLDEN_RATIO);
        Self::from_state(mix_stafford13(lo), mix_stafford13(hi))
    }

    pub fn from_state(lo: i64, hi: i64) -> Self {
        let (lo, hi) = if lo | hi == 0 {
            (GOLDEN_RATIO, SILVER_RATIO)
        } else {
            (lo, hi)
        };
        Self {
            lo: lo as u64,
            hi: hi as u64,
            spare: None,
        }
    }

    /// `RandomSequence`: the stream that belongs to one loot table of a world.
    pub fn sequence(world_seed: i64, name: &str) -> Self {
        let lo = world_seed ^ SILVER_RATIO;
        let hi = lo.wrapping_add(GOLDEN_RATIO);
        let digest = Md5::digest(name.as_bytes());
        let half = |i: usize| i64::from_be_bytes(digest[i..i + 8].try_into().unwrap());
        Self::from_state(mix_stafford13(lo ^ half(0)), mix_stafford13(hi ^ half(8)))
    }

    fn next(&mut self) -> u64 {
        let s0 = self.lo;
        let s1 = self.hi ^ s0;
        let result = s0.wrapping_add(self.hi).rotate_left(17).wrapping_add(s0);
        self.lo = s0.rotate_left(49) ^ s1 ^ (s1 << 21);
        self.hi = s1.rotate_left(28);
        result
    }

    pub fn fork(&mut self) -> Self {
        let lo = self.next_long();
        let hi = self.next_long();
        Self::from_state(lo, hi)
    }

    pub fn fork_positional(&mut self) -> XoroshiroPositional {
        XoroshiroPositional {
            lo: self.next_long(),
            hi: self.next_long(),
        }
    }
}

impl RandomSource for XoroshiroRandom {
    fn set_seed(&mut self, seed: i64) {
        *self = Self::new(seed);
    }

    fn next_int(&mut self) -> i32 {
        self.next() as i32
    }

    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        let bound = bound as u32;
        let mut product = self.next() as u32 as u64 * bound as u64;
        if (product as u32) < bound {
            let threshold = bound.wrapping_neg() % bound;
            while (product as u32) < threshold {
                product = self.next() as u32 as u64 * bound as u64;
            }
        }
        (product >> 32) as i32
    }

    fn next_long(&mut self) -> i64 {
        self.next() as i64
    }

    fn next_bool(&mut self) -> bool {
        self.next() & 1 != 0
    }

    fn next_float(&mut self) -> f32 {
        (self.next() >> 40) as f32 * FLOAT_UNIT
    }

    fn next_double(&mut self) -> f64 {
        (self.next() >> 11) as f64 * DOUBLE_UNIT
    }

    fn next_gaussian(&mut self) -> f64 {
        let mut spare = self.spare.take();
        let v = polar_gaussian(&mut spare, || self.next_double());
        self.spare = spare;
        v
    }
}

#[derive(Clone, Copy, Debug)]
pub struct XoroshiroPositional {
    lo: i64,
    hi: i64,
}

impl XoroshiroPositional {
    pub fn at(&self, x: i32, y: i32, z: i32) -> XoroshiroRandom {
        XoroshiroRandom::from_state(position_seed(x, y, z) ^ self.lo, self.hi)
    }

    pub fn from_hash_of(&self, name: &str) -> XoroshiroRandom {
        let digest = Md5::digest(name.as_bytes());
        let lo = i64::from_be_bytes(digest[..8].try_into().unwrap());
        let hi = i64::from_be_bytes(digest[8..].try_into().unwrap());
        XoroshiroRandom::from_state(lo ^ self.lo, hi ^ self.hi)
    }
}
