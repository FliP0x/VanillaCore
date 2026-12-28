//! Potent sulfur and its geysers.

use crate::block_entity::Data;
use crate::entity::living::Effect;
use crate::entity::physics::{Aim, Mover3};
use crate::geo::{V3, dist2};
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::world::World;
use vs_data::State;
use vs_data::ids::{BlockTag as T, EntityTag, Prop, block, effect, game_event, sound, val};
use vs_math::random::{RandomSource, XoroshiroRandom};

pub fn valid_state(w: &World, s: State, p: BlockPos) -> State {
    let to = |v| s.with(Prop::PotentSulfurState, v);
    if !w.get(p.rel(Dir::Up)).is_water_source() {
        return to(val::DRY);
    }
    let below = w.get(p.rel(Dir::Down));
    let still = !below.has_fluid() || below.is_source();
    if still && below.tag(T::CausesContinuousGeyserEruptions) {
        to(val::CONTINUOUS)
    } else if still && below.tag(T::CausesPeriodicGeyserEruptions) {
        if s.val(Prop::PotentSulfurState) == val::ERUPTING { s } else { to(val::DORMANT) }
    } else {
        to(val::WET)
    }
}

/// Seconds until a geyser starts or stops, or -1.
fn wait_of(w: &mut World, p: BlockPos) -> Option<&mut i32> {
    match &mut w.block_entity(p)?.data {
        Data::Geyser(n) => Some(n),
        _ => None,
    }
}

fn free(w: &World, p: BlockPos, feet: i32) -> bool {
    let s = w.get(p);
    if s.is_air() || s.is(block::WATER) {
        return true;
    }
    let mut parts = Vec::new();
    w.solid_parts(s, p, Mover3 { feet: feet as f64, ..Mover3::NOBODY }, &mut parts);
    parts.is_empty()
}

/// The open spot above the water, where the gas comes out.
fn vent(w: &World, p: BlockPos) -> Option<BlockPos> {
    for y in p.y + 1..=p.y + 5 {
        let q = BlockPos::new(p.x, y, p.z);
        let open = free(w, q, p.y);
        if !(w.get(q).is_water_source() && open) {
            return open.then_some(q);
        }
    }
    None
}

pub fn placed(w: &mut World, s: State, p: BlockPos) {
    let on = s.val(Prop::PotentSulfurState);
    if on != val::ERUPTING && on != val::CONTINUOUS {
        return;
    }
    w.event(p, s.block(), 0, 0);
    let snd = if on == val::CONTINUOUS { sound::BLOCK_POTENT_SULFUR_GEYSER_CONTINUOUS_ERUPTION } else { sound::BLOCK_POTENT_SULFUR_GEYSER_ERUPTION };
    w.sound(None, p, snd, 1.0, 1.0);
    w.notice(game_event::BLOCK_ACTIVATE, p);
}

pub fn tick(w: &mut World, p: BlockPos) {
    let s = w.get(p);
    let (now, on) = (w.env.game_time, s.val(Prop::PotentSulfurState));
    let erupts = on == val::ERUPTING || on == val::CONTINUOUS;
    let counts = (on == val::ERUPTING || on == val::DORMANT) && now % 20 == 0;
    let stinks = (on == val::WET || on == val::DORMANT) && now % 10 == 0;
    if on == val::DRY || on == val::WET {
        // Counting starts anew when it becomes a geyser again.
        if let Some(n) = wait_of(w, p) {
            *n = -1;
        }
    }
    if !(erupts || counts || stinks) {
        return;
    }
    let Some(top) = vent(w, p) else { return };
    if erupts {
        lift(w, p, top.y - p.y - 1);
    }
    if counts {
        count(w, s, p, top.y - p.y - 1);
    }
    if stinks {
        let c = top.corner();
        let area = [c[0] - 2.5, c[1], c[2] - 2.5, c[0] + 3.5, c[1] + 1.0, c[2] + 3.5];
        for id in w.entities.find(&area, |e| e.living.is_some() && !e.is_spectator() && !e.is_dead()) {
            if w.entities.get(id).is_some_and(|e| smells(w, top, e.eyes())) {
                w.with_entity(id, |w, e| e.add_effect_with(w, Effect { kind: effect::NAUSEA, time: 80, level: 0, ambient: true, visible: true }));
            }
        }
    }
}

/// `canBeReachedByNoxiousGas`: the gas spreads along the surface of the water.
fn smells(w: &World, top: BlockPos, eyes: V3) -> bool {
    let q = block_at(eyes);
    if !free(w, q, q.y - 1) || dist2(eyes, top.center()) > 9.0 {
        return false;
    }
    let below = [eyes[0], eyes[1] - 1.0, eyes[2]];
    w.get(block_at(below)).is_water_source() && w.trace(top.rel(Dir::Down).center(), below, Aim::Solid, Mover3::NOBODY).is_none()
}

fn lift(w: &mut World, p: BlockPos, water: i32) {
    let up = p.rel(Dir::Up);
    let high = (0..6 * water).find(|i| !free(w, up.add(0, *i, 0), p.y)).unwrap_or(6 * water);
    let c = up.corner();
    let top = c[1] + 1.0 + (high - 1) as f64;
    let area = [c[0], c[1].min(top), c[2], c[0] + 1.0, c[1].max(top), c[2] + 1.0];
    let most = (0.3f32 as f64) + water as f64 * 0.1;
    for id in w.entities.find(&area, |e| !e.is_spectator() && !e.is_dead()) {
        w.with_entity(id, |_, e| {
            if e.vel[1] > -0.5 && e.fall > 1.0 {
                e.fall = 1.0;
            }
            // The clients of players move them on their own.
            if e.player().is_none() && e.vehicle.is_none() && !e.tag(EntityTag::NotAffectedByGeysers) && e.vel[1] < most {
                e.vel[1] += 0.2f32 as f64;
            }
        });
    }
}

fn count(w: &mut World, s: State, p: BlockPos, water: i32) {
    let sleeps = s.val(Prop::PotentSulfurState) == val::DORMANT;
    let mut n = wait_of(w, p).map_or(-1, |n| *n);
    if n <= 0 {
        // Each geyser has times of its own, given by the seed.
        let mut r = XoroshiroRandom::new(w.env.seed ^ -904011478).fork_positional().at(p.x, p.y, p.z);
        n = if sleeps {
            10 * (water - 1) + r.next_int_between_inclusive(15, 30)
        } else {
            r.next_int();
            water - 1 + r.next_int_between_inclusive(1, 2)
        };
    }
    if n > 0 {
        n -= 1;
    }
    if let Some(x) = wait_of(w, p) {
        *x = n;
    }
    w.block_entity_changed(p);
    if n == 0 {
        w.set_all(p, s.with(Prop::PotentSulfurState, if sleeps { val::ERUPTING } else { val::DORMANT }));
        if !sleeps {
            w.notice(game_event::BLOCK_DEACTIVATE, p);
        }
    }
}
