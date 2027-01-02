//! Ice that cracks: what frost walker boots make, and brittle ice.

use crate::entity::Entity;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::world::World;
use vs_data::ids::{EntityTag, Kind, Prop, block, game_event as ev, sound};
use vs_data::{Dimension, State, default_state};

/// Brittle ice breaks, all other ice turns to water.
pub fn melt(w: &mut World, s: State, p: BlockPos) {
    if s.kind() == Kind::BrittleIceBlock {
        w.destroy(p, false);
        return;
    }
    w.notice(ev::BLOCK_DESTROY, p);
    if w.env.is_hot() {
        w.remove(p, false);
        return;
    }
    w.set_all(p, default_state(block::WATER));
    w.update_one(p, block::WATER);
}

/// One step closer to melting. Returns whether nothing is left.
fn crack(w: &mut World, s: State, p: BlockPos) -> bool {
    let age = s.val(Prop::Age);
    if age == 3 {
        melt(w, s, p);
        return true;
    }
    w.set(p, s.with(Prop::Age, age + 1), flag::CLIENTS);
    if s.kind() == Kind::BrittleIceBlock {
        w.sound(None, p, sound::BLOCK_BRITTLE_ICE_CRACK, 1.0, 1.0);
        if age == 0 {
            w.level_event(None, 2014, p, s.0 as i32);
        }
    }
    w.notice(ev::BLOCK_CHANGE, p);
    false
}

fn pause(w: &mut World, s: State) -> i32 {
    if s.kind() == Kind::BrittleIceBlock { 24 } else { w.random(21) + 20 }
}

/// The same ice around a molten block cracks too.
fn spread(w: &mut World, s: State, p: BlockPos) {
    for d in Dir::ALL {
        let q = p.rel(d);
        let n = w.get(q);
        if n.is(s.block()) && !crack(w, n, q) {
            let wait = pause(w, s);
            w.schedule(q, s.block(), wait);
        }
    }
}

/// The scheduled tick of ice made by frost walker boots.
pub fn frosted(w: &mut World, s: State, p: BlockPos) {
    let alone = |w: &World| Dir::ALL.into_iter().filter(|d| w.get(p.rel(*d)).is(s.block())).count() < 4;
    let warm = |w: &World| {
        let light = if w.env.dimension.kind() == Dimension::End { w.block_light(p) } else { w.raw_brightness(p, w.env.sky_darken()) };
        light > 11 - s.val(Prop::Age) as i32 - s.info().dampening as i32
    };
    if (w.random(3) == 0 || alone(w)) && warm(w) && crack(w, s, p) {
        return spread(w, s, p);
    }
    let wait = pause(w, s);
    w.schedule(p, s.block(), wait);
}

/// Somebody stands on brittle ice. It cracks at most once in 24 ticks, for which the scheduled tick is there.
pub fn stepped_on(e: &Entity, w: &mut World, s: State, p: BlockPos) {
    if !e.info().is_living() || e.tag(EntityTag::DoesNotBreakBrittleIce) || w.is_scheduled(p, s.block()) {
        return;
    }
    if !if e.player().is_some() { !w.protected(p, e.uuid) } else { w.griefing(p) } {
        return;
    }
    if crack(w, s, p) {
        spread(w, s, p);
    }
    w.schedule(p, s.block(), 24);
}
