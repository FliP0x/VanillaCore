//! Pointed dripstone and sulfur spikes.

use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::ids::{BlockTag as T, Prop, val};
use vs_data::{State, Support};

pub fn tip(s: State) -> Dir {
    if s.val(Prop::VerticalDirection) == val::UP { Dir::Up } else { Dir::Down }
}

pub fn points(s: State, d: Dir) -> bool {
    s.tag(T::Speleothems) && tip(s) == d
}

pub fn fits(w: &World, p: BlockPos, b: u16, d: Dir) -> bool {
    let behind = w.get(p.rel(d.opposite()));
    w.firm(behind, p.rel(d.opposite()), d, Support::Full) || points(behind, d) && behind.is(b)
}

pub fn thickness(w: &World, p: BlockPos, b: u16, d: Dir, merge: bool) -> u8 {
    let front = w.get(p.rel(d));
    if points(front, d.opposite()) && front.is(b) {
        let merged = merge || front.val(Prop::Thickness) == val::TIP_MERGE;
        return if merged { val::TIP_MERGE } else { val::TIP };
    }
    if !points(front, d) {
        return val::TIP;
    }
    if matches!(front.val(Prop::Thickness), val::TIP | val::TIP_MERGE) {
        return val::FRUSTUM;
    }
    if points(w.get(p.rel(d.opposite())), d) { val::MIDDLE } else { val::BASE }
}

pub fn state_for(w: &World, base: State, p: BlockPos, wanted: Dir, merge: bool) -> Option<State> {
    let b = base.block();
    let d = [wanted, wanted.opposite()].into_iter().find(|d| fits(w, p, b, *d))?;
    Some(base.with(Prop::VerticalDirection, d.id()).with(Prop::Thickness, thickness(w, p, b, d, merge)))
}

pub fn updated(w: &mut World, s: State, p: BlockPos, d: Dir) -> State {
    if d.is_horizontal() {
        return s;
    }
    let (b, tip) = (s.block(), tip(s));
    if tip == Dir::Down && w.is_scheduled(p, b) {
        return s;
    }
    if d == tip.opposite() && !w.can_survive(s, p) {
        w.schedule(p, b, if tip == Dir::Down { 2 } else { 1 });
        return s;
    }
    let merge = s.val(Prop::Thickness) == val::TIP_MERGE;
    s.with(Prop::Thickness, thickness(w, p, b, tip, merge))
}
