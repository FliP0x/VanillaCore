//! Wire format of Minecraft 26.3: primitive values, NBT and packet framing.

mod buf;
pub mod frame;
pub mod nbt;

pub use buf::{DecodeError, Reader, Result, Writer};
