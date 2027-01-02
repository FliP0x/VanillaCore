//! The frame of a Nether portal.

use vs_plugin::kit::On;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use crate::update::flag;
use vs_data::ids::{BlockTag, Prop, block, val};
use vs_data::{State, default_state};

const MAX: i32 = 21;

/// A frame around empty space.
pub struct Frame {
    pub corner: BlockPos,
    /// Direction from `corner` along the portal's width.
    pub right: Dir,
    pub width: i32,
    pub height: i32,
    /// Number of portal blocks inside.
    pub filled: i32,
}

fn frame(s: State) -> bool {
    s.is(block::OBSIDIAN)
}

fn open(s: State) -> bool {
    s.is_air() || s.tag(BlockTag::Fire) || s.is(block::NETHER_PORTAL)
}

/// Steps from `p` to the frame's edge, walking along its floor.
fn edge(w: &World, p: BlockPos, d: Dir) -> i32 {
    for i in 0..=MAX {
        let at = p.rel_n(d, i);
        let s = w.get(at);
        if !open(s) {
            return if frame(s) { i } else { 0 };
        }
        if !frame(w.get(at.rel(Dir::Down))) {
            return 0;
        }
    }
    0
}

/// `PortalShape.findAnyShape`: the frame around `p`, if there is a valid one.
pub fn find(w: &World, mut p: BlockPos, axis: u8) -> Option<Frame> {
    let right = if axis == val::X { Dir::West } else { Dir::South };
    let lowest = p.y - MAX;
    while p.y > lowest && open(w.get(p.rel(Dir::Down))) && p.y > w.low() {
        p = p.rel(Dir::Down);
    }
    let left = edge(w, p, right.opposite()) - 1;
    if left < 0 {
        return None;
    }
    let corner = p.rel_n(right.opposite(), left);
    let width = edge(w, corner, right);
    if !(2..=MAX).contains(&width) {
        return None;
    }
    let mut filled = 0;
    let mut height = 0;
    'rows: while height < MAX {
        let row = corner.rel_n(Dir::Up, height);
        if !frame(w.get(row.rel_n(right, -1))) || !frame(w.get(row.rel_n(right, width))) {
            break;
        }
        for i in 0..width {
            let s = w.get(row.rel_n(right, i));
            if !open(s) {
                break 'rows;
            }
            filled += s.is(block::NETHER_PORTAL) as i32;
        }
        height += 1;
    }
    let top = corner.rel_n(Dir::Up, height);
    let closed = (0..width).all(|i| frame(w.get(top.rel_n(right, i))));
    (height >= 3 && closed).then_some(Frame { corner, right, width, height, filled })
}

/// Whether the overworld or the Nether, the only ones with such portals.
fn has_portals(w: &World) -> bool {
    w.env.dimension.kind() != vs_data::Dimension::End
}

/// `PortalShape.findEmptyPortalShape`: a frame around `p` without any portal in it.
fn find_empty(w: &World, p: BlockPos, first: u8) -> Option<(Frame, u8)> {
    let other = if first == val::X { val::Z } else { val::X };
    [first, other].into_iter().find_map(|a| Some((find(w, p, a).filter(|f| f.filled == 0)?, a)))
}

/// Fire has come to `p`: turns the frame around it, if there is one, into a portal.
pub fn light(w: &mut World, p: BlockPos) -> bool {
    if !has_portals(w) {
        return false;
    }
    let Some((f, axis)) = find_empty(w, p, val::X) else { return false };
    if !crate::plugins::allow_here(w, On::Portal, p) {
        return false;
    }
    let s = default_state(block::NETHER_PORTAL).with(Prop::Axis, axis);
    for x in 0..f.width {
        for y in 0..f.height {
            w.set(f.corner.rel_n(f.right, x).add(0, y, 0), s, flag::CLIENTS | flag::NO_SHAPES);
        }
    }
    crate::say!("A Nether portal was lit at {} {} {} in {} ({} wide, {} high)", p.x, p.y, p.z, crate::log::place(w.env.dimension), f.width, f.height);
    true
}

/// Whether fire may be put at `p` only because it would light a portal.
pub fn may_light(w: &mut World, p: BlockPos, towards: Dir) -> bool {
    if !has_portals(w) || !Dir::ALL.into_iter().any(|d| frame(w.get(p.rel(d)))) {
        return false;
    }
    let first = match towards {
        // Both directions are tried; Vanilla only leaves to chance which one comes first.
        Dir::Up | Dir::Down => [val::X, val::Z][w.random(2) as usize],
        d => d.counter_clockwise().axis(),
    };
    find_empty(w, p, first).is_some()
}

pub fn complete(w: &World, p: BlockPos, axis: u8) -> bool {
    find(w, p, axis).is_some_and(|f| f.filled == f.width * f.height)
}
