//! Makes the overworld, the Nether and the End, chunk by chunk.
//!
//! A chunk follows from the seed alone, so workers can make any number of them at once. The results are those of
//! Mojang's generator, down to the rounding of its floats. What differs is the way there: density is worked out
//! for whole volumes over flat arrays, branches that no block needs are left out, and every chunk finds the biomes
//! around it on its own instead of waiting for its neighbours.

pub mod aquifer;
pub mod carver;
pub mod climate;
pub mod density;
pub mod noise;
pub mod provider;
pub mod seeds;
pub mod surface;
pub mod temperature;
pub mod terrain;

pub use terrain::{Generator, Terrain};

/// The heights of the overworld. Chunks of the other worlds are stored in the same way and leave the rest empty.
pub const MIN_Y: i32 = -64;
pub const HEIGHT: usize = 384;
