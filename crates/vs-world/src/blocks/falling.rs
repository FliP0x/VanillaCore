//! Sand, gravel, concrete powder and other blocks that fall.

use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::ids::Kind;
use vs_data::{State, Support, default_state};

pub fn is_free(s: State) -> bool {
    s.is_air() || s.tag(vs_data::ids::BlockTag::Fire) || s.is_liquid_block() || s.replaceable()
}

pub fn touches_water(w: &World, p: BlockPos) -> bool {
    // Mojang checks the space below only if the block itself is in water.
    let dirs = Dir::ALL.into_iter().filter(|d| *d != Dir::Down || w.get(p).is_water());
    dirs.map(|d| (d, w.get(p.rel(d)))).any(|(d, n)| n.is_water() && !n.sturdy(d.opposite().id(), Support::Full))
}

pub fn concrete(powder: State) -> State {
    powder.block_info().other("concrete").map_or(powder, default_state)
}

pub fn powder_for(w: &World, base: State, p: BlockPos) -> State {
    if w.get(p).is_water() || touches_water(w, p) { concrete(base) } else { base }
}

/// Ticks until a falling block checks whether it still has support.
pub fn delay(s: State) -> i32 {
    match s.kind() {
        Kind::DragonEggBlock => 5,
        _ => 2,
    }
}
