//! The simulated world: chunks, light, blocks, and what they do.

/// Of the game, as both sides tell each other when they meet.
pub const PROTOCOL: i32 = 779;

pub mod accounts;
pub mod members;
pub mod advance;
pub mod block_entity;
pub mod blocks;
pub mod book;
pub mod border;
pub mod bossbar;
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
pub mod ground;
pub mod heat;
pub mod charms;
pub mod history;
pub mod journal;
pub mod losses;
pub mod pace;
pub mod orders;
pub mod packs;
pub mod paper;
pub mod path;
pub mod people;
pub mod plugins;
pub mod ways;
pub mod told;
pub mod twigs;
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
pub mod pred;
pub mod raid;
pub mod rare;
pub mod recipe;
pub mod save;
#[cfg(test)]
mod same;
pub mod schedule;
pub mod score;
pub mod sculk;
pub mod section;
pub mod snbt;
pub mod spawn;
pub mod spear;
pub mod stats;
pub mod structure;
pub mod syntax;
pub mod update;
pub mod visitors;
pub mod travel;
pub mod world;
pub mod worlds;

pub use chunk::Chunk;
pub use pos::{BlockPos, ChunkPos, Dir, PosExt};
pub use world::World;

/// Loads everything taken from the game's data. Needed once, before a world is made.
pub fn load(root: &std::path::Path) -> Result<(), vs_data::DataError> {
    vs_data::game::load(root)?;
    log::load_words(root);
    pred::load(root)?;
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
