//! Keeping the world on disk, in the folders and region files that Vanilla uses.
//!
//! Blocks, ticks and the common parts of entities have Vanilla's names. What only this server knows is stored next
//! to them under `vanillacore`, by field name, so fields can be added without breaking old saves.

pub mod backup;
pub mod chunk;
pub mod entity;
pub mod region;
pub mod level;
pub mod older;
pub mod store;
pub mod writer;

use crate::item::Stack;
use crate::pos::{BlockPos, Dir};
use vs_data::State;
use vs_net::nbt::{Compound, Nbt};

/// The version of the game whose worlds these are.
pub const VERSION_NAME: &str = "26.4.1";

/// Goes to disk and back. `load` changes a fresh value, so anything missing keeps its default.
pub trait Save {
    fn save(&self) -> Nbt;
    fn load(&mut self, n: &Nbt);

    /// Whether there is nothing to write.
    fn is_none(&self) -> bool {
        false
    }
}

/// Saves the listed fields of a struct under their names.
#[macro_export]
macro_rules! saved {
    ($t:ty { $($f:ident),* $(,)? }) => {
        impl $crate::save::Save for $t {
            fn save(&self) -> vs_net::nbt::Nbt {
                let mut c = vs_net::nbt::Compound::new();
                $(if !$crate::save::Save::is_none(&self.$f) {
                    c.0.push((stringify!($f).to_owned(), $crate::save::Save::save(&self.$f)));
                })*
                c.into()
            }
            fn load(&mut self, n: &vs_net::nbt::Nbt) {
                let Some(c) = n.as_compound() else { return };
                $(if let Some(v) = c.get(stringify!($f)) {
                    $crate::save::Save::load(&mut self.$f, v);
                })*
            }
        }
    };
}

macro_rules! whole {
    ($($t:ty => $as:ty),*) => { $(impl Save for $t {
        fn save(&self) -> Nbt { (*self as $as).into() }
        fn load(&mut self, n: &Nbt) { if let Some(v) = n.as_int() { *self = v as $t; } }
    })* };
}
whole!(i8 => i8, u8 => i8, i16 => i16, u16 => i16, i32 => i32, u32 => i32, i64 => i64, usize => i64);

impl Save for String {
    fn save(&self) -> Nbt {
        self.as_str().into()
    }
    fn load(&mut self, n: &Nbt) {
        if let Some(s) = n.as_str() {
            *self = s.to_owned();
        }
    }
}

impl Save for f32 {
    fn save(&self) -> Nbt {
        (*self).into()
    }
    fn load(&mut self, n: &Nbt) {
        if let Some(v) = n.as_float() {
            *self = v as f32;
        }
    }
}

impl Save for f64 {
    fn save(&self) -> Nbt {
        (*self).into()
    }
    fn load(&mut self, n: &Nbt) {
        if let Some(v) = n.as_float() {
            *self = v;
        }
    }
}

impl Save for bool {
    fn save(&self) -> Nbt {
        (*self).into()
    }
    fn load(&mut self, n: &Nbt) {
        *self = n.as_int().unwrap_or(0) != 0;
    }
}

impl Save for u128 {
    fn save(&self) -> Nbt {
        (0..4).map(|i| (*self >> (96 - i * 32)) as u32 as i32).collect::<Vec<i32>>().into()
    }
    fn load(&mut self, n: &Nbt) {
        if let Nbt::IntArray(v) = n {
            *self = v.iter().fold(0, |a, i| a << 32 | *i as u32 as u128);
        }
    }
}

impl Save for BlockPos {
    fn save(&self) -> Nbt {
        vec![self.x, self.y, self.z].into()
    }
    fn load(&mut self, n: &Nbt) {
        if let Nbt::IntArray(v) = n
            && let [x, y, z] = v[..]
        {
            *self = BlockPos::new(x, y, z);
        }
    }
}

impl Save for Dir {
    fn save(&self) -> Nbt {
        (self.id() as i8).into()
    }
    fn load(&mut self, n: &Nbt) {
        *self = Dir::from_id(n.as_int().unwrap_or(0).clamp(0, 5) as u8);
    }
}

impl Save for State {
    fn save(&self) -> Nbt {
        crate::block_entity::state_nbt(*self).into()
    }
    fn load(&mut self, n: &Nbt) {
        *self = n.as_compound().and_then(crate::block_entity::read_state).unwrap_or(vs_data::AIR);
    }
}

impl Save for Stack {
    fn save(&self) -> Nbt {
        if self.is_empty() { Compound::new().into() } else { self.nbt().into() }
    }
    fn load(&mut self, n: &Nbt) {
        *self = n.as_compound().filter(|c| !c.0.is_empty()).map_or(Stack::EMPTY, Stack::read_nbt);
    }
}

impl Save for Nbt {
    fn save(&self) -> Nbt {
        self.clone()
    }
    fn load(&mut self, n: &Nbt) {
        *self = n.clone();
    }
}

impl<T: Save + Default> Save for Vec<T> {
    fn save(&self) -> Nbt {
        self.iter().map(Save::save).collect::<Vec<_>>().into()
    }
    fn load(&mut self, n: &Nbt) {
        self.clear();
        if let Nbt::List(l) = n {
            for n in l {
                let mut v = T::default();
                v.load(n);
                self.push(v);
            }
        }
    }
}

impl<T: Save + Default> Save for Option<T> {
    fn save(&self) -> Nbt {
        self.as_ref().map_or(Nbt::Byte(0), Save::save)
    }
    fn load(&mut self, n: &Nbt) {
        let mut v = T::default();
        v.load(n);
        *self = Some(v);
    }
    fn is_none(&self) -> bool {
        self.is_none()
    }
}

impl<T: Save> Save for Box<T> {
    fn save(&self) -> Nbt {
        (**self).save()
    }
    fn load(&mut self, n: &Nbt) {
        (**self).load(n);
    }
}

impl<T: Save, const N: usize> Save for [T; N] {
    fn save(&self) -> Nbt {
        self.iter().map(Save::save).collect::<Vec<_>>().into()
    }
    fn load(&mut self, n: &Nbt) {
        if let Nbt::List(l) = n {
            self.iter_mut().zip(l).for_each(|(v, n)| v.load(n));
        }
    }
}

macro_rules! tuple {
    ($($t:ident $i:tt),*) => {
        impl<$($t: Save),*> Save for ($($t,)*) {
            fn save(&self) -> Nbt {
                let mut c = Compound::new();
                $(if !self.$i.is_none() { c.set(stringify!($i), self.$i.save()); })*
                c.into()
            }
            fn load(&mut self, n: &Nbt) {
                let Some(c) = n.as_compound() else { return };
                $(if let Some(v) = c.get(stringify!($i)) { self.$i.load(v); })*
            }
        }
    };
}
tuple!(A 0, B 1);
tuple!(A 0, B 1, C 2);

/// The part of a compound that belongs to this server. The project was once called VanillaCore, and saved worlds keep
/// the old names (this one, `vc_*.dat`, `VCPACK01` and others), so that worlds and backups work with old and new versions.
pub const OWN: &str = "vanillacore";
