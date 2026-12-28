//! The simulated world: chunks, light, blocks, and what they do.

pub mod accounts;
pub mod advance;
pub mod block_entity;
pub mod blocks;
pub mod book;
pub mod bundle;
pub mod chunk;
pub mod dashboard;
pub mod settings;
pub mod shops;
pub mod stock;
pub mod claims;
pub mod climate;
pub mod command;
pub mod combat;
pub mod dig;
pub mod enchant;
pub mod entity;
pub mod feature;
pub mod game;
pub mod heat;
pub mod history;
pub mod journal;
pub mod losses;
pub mod people;
pub mod ways;
pub mod trading;
pub mod ease;
pub mod discord;
pub mod care;
pub mod repay;
pub mod search;
pub mod geo;
pub mod interact;
pub mod inventory;
pub mod islands;
pub mod item;
pub mod light;
pub mod locator;
pub mod log;
pub mod loot;
pub mod making;
pub mod maps;
pub mod menu;
pub mod nursery;
pub mod places;
pub mod player;
pub mod points;
pub mod pos;
pub mod fight;
pub mod float;
pub mod gather;
pub mod raid;
pub mod recipe;
pub mod save;
#[cfg(test)]
mod same;
pub mod schedule;
pub mod sculk;
pub mod section;
pub mod snbt;
pub mod spawn;
pub mod spear;
pub mod structure;
pub mod syntax;
pub mod update;
pub mod visitors;
pub mod travel;
pub mod world;

pub use chunk::Chunk;
pub use pos::{BlockPos, ChunkPos, Dir, PosExt};
pub use world::World;

/// Loads everything taken from the game's data. Needed once, before a world is made.
pub fn load(root: &std::path::Path) -> Result<(), vs_data::DataError> {
    vs_data::game::load(root)?;
    log::load_words(root);
    recipe::load(root)?;
    book::load(root)?;
    loot::load(root)?;
    advance::load(root)?;
    maps::load(root)?;
    blocks::trial::load(root)?;
    enchant::load(root)?;
    interact::load(root)?;
    climate::load(root)?;
    feature::load(root)?;
    entity::vehicle::load(root)?;
    entity::trade::load(root)
}
