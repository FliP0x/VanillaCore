//! Redstone dust.

use vs_plugin::kit::{Event, On};
use super::connect::side_prop;
use super::signal::{self, attracts_wire};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::world::World;
use vs_data::ids::{Kind, Prop, block, val};
use vs_data::{AIR, State, Support, default_state};
use vs_math::hash::JavaHashSet;

const WIRE: u16 = block::REDSTONE_WIRE;

fn joined(s: State, d: Dir) -> bool {
    s.val(side_prop(d)) != val::NONE
}

fn is_cross(s: State) -> bool {
    Dir::HORIZONTAL.iter().all(|d| joined(s, *d))
}

fn is_dot(s: State) -> bool {
    !Dir::HORIZONTAL.iter().any(|d| joined(s, *d))
}

fn cross() -> State {
    Dir::HORIZONTAL.into_iter().fold(default_state(WIRE), |s, d| s.with(side_prop(d), val::SIDE))
}

pub fn stands_on(w: &World, ground: State, at: BlockPos) -> bool {
    w.firm(ground, at, Dir::Up, Support::Full) || ground.is(block::HOPPER)
}

/// How dust at `p` connects in direction `d`. `open` means no solid block is above the dust.
fn side(w: &World, p: BlockPos, d: Dir, open: bool) -> u8 {
    let at = p.rel(d);
    let n = w.get(at);
    if open {
        let holds = matches!(n.kind(), Kind::TrapDoorBlock | Kind::WeatheringCopperTrapDoorBlock) || stands_on(w, n, at);
        if holds && attracts_wire(w.get(at.rel(Dir::Up)), None) {
            return if w.firm(n, at, d.opposite(), Support::Full) { val::UP } else { val::SIDE };
        }
    }
    if attracts_wire(n, Some(d)) || !n.conductor() && attracts_wire(w.get(at.rel(Dir::Down)), None) {
        val::SIDE
    } else {
        val::NONE
    }
}

fn connected(w: &World, s: State, p: BlockPos) -> State {
    let open = !w.get(p.rel(Dir::Up)).conductor();
    let mut out = default_state(WIRE).with(Prop::Power, s.val(Prop::Power));
    for d in Dir::HORIZONTAL {
        out = out.with(side_prop(d), side(w, p, d, open));
    }
    if is_dot(s) && is_dot(out) {
        return out;
    }
    let [n, e, so, we] = Dir::HORIZONTAL.map(|d| joined(out, d));
    let fill = |s: State, d: Dir, yes: bool| if yes { s.with(side_prop(d), val::SIDE) } else { s };
    let (ns, ew) = (!n && !so, !e && !we);
    let out = fill(out, Dir::West, !we && ns);
    let out = fill(out, Dir::East, !e && ns);
    let out = fill(out, Dir::North, !n && ew);
    fill(out, Dir::South, !so && ew)
}

pub fn placed_state(w: &World, p: BlockPos) -> State {
    connected(w, cross(), p)
}

pub fn shape(w: &World, s: State, p: BlockPos, d: Dir, n: State) -> State {
    if d == Dir::Down {
        return if stands_on(w, n, p.rel(d)) { s } else { AIR };
    }
    if d == Dir::Up {
        return connected(w, s, p);
    }
    let new = side(w, p, d, !w.get(p.rel(Dir::Up)).conductor());
    if (new != val::NONE) == joined(s, d) && !is_cross(s) {
        s.with(side_prop(d), new)
    } else {
        connected(w, cross().with(Prop::Power, s.val(Prop::Power)).with(side_prop(d), new), p)
    }
}

/// `updateIndirectNeighbourShapes`: dust one block higher or lower around the corner.
#[inline]
pub fn far_shapes(w: &mut World, s: State, p: BlockPos, flags: u32, limit: i32) {
    if !s.is(WIRE) {
        return;
    }
    for d in Dir::HORIZONTAL {
        if !joined(s, d) || w.get(p.rel(d)).is(WIRE) {
            continue;
        }
        for v in [Dir::Down, Dir::Up] {
            let at = p.rel(d).rel(v);
            if w.get(at).is(WIRE) {
                let from = w.get(at.rel(d.opposite()));
                w.shape_update(at, d.opposite(), from, flags, limit);
            }
        }
    }
}

pub fn weak(w: &World, s: State, p: BlockPos, d: Dir) -> i32 {
    if w.wires_silent || d == Dir::Down {
        return 0;
    }
    let power = s.val(Prop::Power) as i32;
    if power == 0 || d == Dir::Up || joined(connected(w, s, p), d.opposite()) { power } else { 0 }
}

fn target_power(w: &mut World, p: BlockPos) -> u8 {
    w.wires_silent = true;
    let from_blocks = signal::best_around(w, p);
    w.wires_silent = false;
    if from_blocks == 15 {
        return 15;
    }
    let of = |s: State| if s.is(WIRE) { s.val(Prop::Power) as i32 } else { 0 };
    let open = !w.get(p.rel(Dir::Up)).conductor();
    let mut best = 0;
    for d in Dir::HORIZONTAL {
        let at = p.rel(d);
        let n = w.get(at);
        best = best.max(of(n));
        if n.conductor() {
            if open {
                best = best.max(of(w.get(at.rel(Dir::Up))));
            }
        } else {
            best = best.max(of(w.get(at.rel(Dir::Down))));
        }
    }
    from_blocks.max(best - 1) as u8
}

fn update_power(w: &mut World, s: State, p: BlockPos) {
    let mut target = target_power(w, p);
    if s.val(Prop::Power) == target {
        return;
    }
    if w.heeds(On::Power) {
        let ev = Event { block: crate::plugins::block(w, p, s), number: target as f64, text: s.val(Prop::Power).to_string(), ..crate::plugins::event(On::Power) };
        target = crate::plugins::ask(None, w, ev).map_or(target, |e| e.number as u8);
        if s.val(Prop::Power) == target {
            return;
        }
    }
    if w.get(p) == s {
        w.set(p, s.with(Prop::Power, target), flag::CLIENTS);
    }
    // Which of the seven positions comes first depends on their hash codes, and contraptions rely on it.
    let mut around = JavaHashSet::new();
    around.insert(p);
    Dir::ALL.iter().for_each(|d| _ = around.insert(p.rel(*d)));
    for at in around.iter() {
        w.update_around(*at, WIRE);
    }
}

fn corner(w: &mut World, p: BlockPos) {
    if w.get(p).is(WIRE) {
        w.update_around(p, WIRE);
        Dir::ALL.iter().for_each(|d| w.update_around(p.rel(*d), WIRE));
    }
}

fn wires_around(w: &mut World, p: BlockPos) {
    for d in Dir::HORIZONTAL {
        corner(w, p.rel(d));
    }
    for d in Dir::HORIZONTAL {
        let at = p.rel(d);
        let v = if w.get(at).conductor() { Dir::Up } else { Dir::Down };
        corner(w, at.rel(v));
    }
}

pub fn placed(w: &mut World, s: State, p: BlockPos, old: State) {
    if old.is(WIRE) {
        return;
    }
    update_power(w, s, p);
    for d in [Dir::Up, Dir::Down] {
        w.update_around(p.rel(d), WIRE);
    }
    wires_around(w, p);
}

pub fn removed(w: &mut World, s: State, p: BlockPos, moved: bool) {
    if moved {
        return;
    }
    Dir::ALL.iter().for_each(|d| w.update_around(p.rel(*d), WIRE));
    update_power(w, s, p);
    wires_around(w, p);
}

pub fn neighbor(w: &mut World, s: State, p: BlockPos) {
    if w.can_survive(s, p) {
        update_power(w, s, p);
    } else {
        w.drop_block(s, p);
        w.remove(p, false);
    }
}

/// A click switches between a dot and a cross.
pub fn click(w: &mut World, s: State, p: BlockPos) -> bool {
    if !is_cross(s) && !is_dot(s) {
        return false;
    }
    let to = if is_cross(s) { default_state(WIRE) } else { cross() };
    let new = connected(w, to.with(Prop::Power, s.val(Prop::Power)), p);
    if new == s {
        return false;
    }
    w.set_all(p, new);
    for d in Dir::HORIZONTAL {
        let at = p.rel(d);
        if joined(s, d) != joined(new, d) && w.get(at).conductor() {
            w.update_around_except(at, WIRE, d.opposite());
        }
    }
    true
}
