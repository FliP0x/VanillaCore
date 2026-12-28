//! Random numbers of either kind: the overworld uses the new generator, the Nether and the End still the old one.

use vs_math::random::{LegacyPositional, LegacyRandom, RandomSource, XoroshiroPositional, XoroshiroRandom};

#[derive(Clone, Debug)]
pub enum Dice {
    New(XoroshiroRandom),
    Old(LegacyRandom),
}

/// Gives every place and every name random numbers of its own.
#[derive(Clone, Copy, Debug)]
pub enum Seeds {
    New(XoroshiroPositional),
    Old(LegacyPositional),
}

impl Seeds {
    #[inline]
    pub fn at(&self, x: i32, y: i32, z: i32) -> Dice {
        match self {
            Seeds::New(s) => Dice::New(s.at(x, y, z)),
            Seeds::Old(s) => Dice::Old(s.at(x, y, z)),
        }
    }

    pub fn from_hash_of(&self, name: &str) -> Dice {
        match self {
            Seeds::New(s) => Dice::New(s.from_hash_of(name)),
            Seeds::Old(s) => Dice::Old(s.from_hash_of(name)),
        }
    }
}

impl Dice {
    pub fn new(seed: i64, old: bool) -> Self {
        if old { Dice::Old(LegacyRandom::new(seed)) } else { Dice::New(XoroshiroRandom::new(seed)) }
    }

    pub fn fork_positional(&mut self) -> Seeds {
        match self {
            Dice::New(r) => Seeds::New(r.fork_positional()),
            Dice::Old(r) => Seeds::Old(r.fork_positional()),
        }
    }
}

macro_rules! either {
    ($($name:ident($($arg:ident: $kind:ty)?) -> $out:ty;)*) => {
        $(#[inline]
        fn $name(&mut self $(, $arg: $kind)?) -> $out {
            match self {
                Dice::New(r) => r.$name($($arg)?),
                Dice::Old(r) => r.$name($($arg)?),
            }
        })*
    };
}

impl RandomSource for Dice {
    either! {
        set_seed(seed: i64) -> ();
        next_int() -> i32;
        next_int_bounded(bound: i32) -> i32;
        next_long() -> i64;
        next_bool() -> bool;
        next_float() -> f32;
        next_double() -> f64;
        next_gaussian() -> f64;
    }
}
