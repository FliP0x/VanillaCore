//! Lichen and sculk veins: growths on the faces of blocks, and how they spread.

use super::shuffle;
use crate::blocks::connect::{self, side_prop};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::world::World;
use vs_data::ids::{BlockTag as T, Prop, block};
use vs_data::{State, Support, default_state};
use vs_math::random::RandomSource;

/// The growth that spreads, and how.
#[derive(Clone, Copy)]
pub struct Creeper {
    pub block: u16,
    /// Stay on the faces around the same place.
    pub near: bool,
}

pub const VEIN: Creeper = Creeper { block: block::SCULK_VEIN, near: false };

impl Creeper {
    fn enters(self, w: &World, from: BlockPos, to: BlockPos, face: Dir) -> bool {
        let old = w.get(to);
        let plain = old.is_air() || old.is(self.block) || old.is(block::WATER) && old.is_water_source();
        let free = if self.block == block::SCULK_VEIN {
            let ground = w.get(to.rel(face));
            if ground.is(block::SCULK) || ground.is(block::SCULK_CATALYST) || ground.is(block::MOVING_PISTON) {
                return false;
            }
            if (from.x - to.x).abs() + (from.y - to.y).abs() + (from.z - to.z).abs() == 2 {
                let side = from.rel(face.opposite());
                if w.firm(w.get(side), side, face, Support::Full) {
                    return false;
                }
            }
            // Flowing water keeps veins out, still water does not.
            !(old.has_fluid() && !old.is_water_source()) && !old.tag(T::Fire) && (old.replaceable() || plain)
        } else {
            plain
        };
        free && connect::face_fits(w, self.block, old, to, face)
    }

    /// Whether anything can spread from this face of the block.
    fn leaves(self, s: State, face: Dir) -> bool {
        self.other(s) || s.is(self.block) && s.on(side_prop(face))
    }

    /// Veins also come out of whole blocks of sculk.
    fn other(self, s: State) -> bool {
        self.block == block::SCULK_VEIN && !s.is(block::SCULK_VEIN)
    }

    /// Where the growth on `face` gets to when it spreads towards `d`.
    pub fn target(self, w: &World, s: State, p: BlockPos, face: Dir, d: Dir) -> Option<(BlockPos, Dir)> {
        let has = |d: Dir| s.is(self.block) && s.on(side_prop(d));
        if d.axis() == face.axis() || !(self.other(s) || has(face) && !has(d)) {
            return None;
        }
        let ways = [(p, d), (p.rel(d), face), (p.rel(d).rel(face), d.opposite())];
        ways[..if self.near { 1 } else { 3 }].iter().copied().find(|(q, f)| self.enters(w, p, *q, *f))
    }

    /// The growth added to what is at a place already.
    pub fn on(self, old: State, face: Dir) -> State {
        let base = if old.is(self.block) { old } else { default_state(self.block).with_bool(Prop::Waterlogged, old.is_water_source()) };
        base.with_bool(side_prop(face), true)
    }

    fn step(self, w: &mut World, s: State, p: BlockPos, face: Dir, d: Dir, marks: bool) -> bool {
        let Some((q, face)) = self.target(w, s, p, face, d) else { return false };
        let new = self.on(w.get(q), face);
        if marks {
            w.mark(q);
        }
        w.set(q, new, flag::CLIENTS)
    }

    /// Spreads once from a face, in the first direction that works.
    pub fn creep(self, w: &mut World, r: &mut impl RandomSource, s: State, p: BlockPos, face: Dir, marks: bool) -> bool {
        let mut ways = Dir::ALL;
        shuffle(&mut ways, r);
        ways.into_iter().any(|d| self.step(w, s, p, face, d, marks))
    }

    /// Spreads from all faces in all directions.
    pub fn flood(self, w: &mut World, s: State, p: BlockPos, marks: bool) -> bool {
        let mut any = false;
        for face in Dir::ALL.into_iter().filter(|f| self.leaves(s, *f)) {
            for d in Dir::ALL {
                any |= self.step(w, s, p, face, d, marks);
            }
        }
        any
    }
}
