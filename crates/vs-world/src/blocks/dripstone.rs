//! Pointed dripstone, sulfur spikes and icicles.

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

/// Whether the spike begins with this block.
pub fn starts(w: &World, s: State, p: BlockPos) -> bool {
    !w.get(p.rel(tip(s).opposite())).is(s.block())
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

/// The scheduled tick of a spike that lost its hold: standing ones break, hanging ones fall.
pub fn tick(w: &mut World, s: State, p: BlockPos) {
    if tip(s) == Dir::Up {
        if !w.can_survive(s, p) {
            w.destroy(p, true);
        }
        return;
    }
    fall(w, p);
}

/// The hanging spike falls from here down to its end, one block after the other. The end hurts.
pub fn fall(w: &mut World, p: BlockPos) {
    let mut q = p;
    loop {
        let s = w.get(q);
        if !points(s, Dir::Down) {
            return;
        }
        let end = matches!(s.val(Prop::Thickness), val::TIP | val::TIP_MERGE);
        let hurts = end.then(|| ((1 + p.y - q.y).max(6) as f32, 40));
        w.start_fall(q, s, hurts, false);
        if end {
            return;
        }
        q = q.rel(Dir::Down);
    }
}
