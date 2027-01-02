//! Mobs that only fight whom they are angry with, above all endermen and zombified piglins.

use super::*;
use vs_data::ids::{DamageTag, game_event};

/// Who holds a grudge, and whether it lasts for as long as they see their target.
fn lasting(kind: u16) -> Option<bool> {
    use entity::*;
    match kind {
        WOLF | POLAR_BEAR | ZOMBIFIED_PIGLIN | IRON_GOLEM | ENDERMAN => Some(true),
        BEE => Some(false),
        _ => None,
    }
}

pub fn holds(kind: u16) -> bool {
    lasting(kind).is_some()
}

fn forgive(e: &mut Entity) {
    if let Some(l) = &mut e.living {
        l.attacker = None;
    }
    let m = e.m();
    (m.target, m.hates, m.anger) = (None, None, 0);
}

/// `forgetCurrentTargetAndRefreshUniversalAnger`, also for its kind around it.
pub fn hate_all(e: &mut Entity, w: &mut World, others: bool) {
    let rage = |e: &mut Entity, now: i64| {
        forgive(e);
        e.m().anger = now + 400 + e.rng.next_int_bounded(391) as i64;
    };
    let now = w.env.game_time;
    rage(e, now);
    if others {
        let (p, far) = (e.pos, e.attr(attr::FOLLOW_RANGE));
        let area = inflate([p[0], p[1], p[2], p[0] + 1.0, p[1] + 1.0, p[2] + 1.0], [far, 10.0, far]);
        for o in w.entities.find(&area, |o| o.kind == e.kind && o.id != e.id) {
            w.with_entity(o, |_, o| rage(o, now));
        }
    }
}

/// `updatePersistentAnger`.
fn remember(e: &mut Entity, w: &World, lasts: bool) {
    let now = w.env.game_time;
    let (target, hates) = (e.m().target, e.m().hates);
    if target.is_none() && hates.is_none() {
        return;
    }
    let old = target.and_then(|t| w.entities.get(t));
    if old.is_some_and(|t| t.is_dead() && t.player().is_none() && hates == Some(t.uuid)) {
        return forgive(e);
    }
    let now_at = alive(w, target);
    if let Some(u) = now_at.map(|t| t.uuid)
        && (lasts || hates != Some(u))
    {
        let more = e.rng.next_int_bounded(391) as i64;
        let m = e.m();
        (m.hates, m.anger) = (Some(u), now + 400 + more);
    }
    let fair = |t: &Entity| t.player().is_some_and(|p| !p.mode.invulnerable() && w.env.difficulty > 0);
    let over = hates.is_some() && e.m().anger <= now && !(lasts && now_at.is_some_and(fair));
    let gone = hates.and_then(|u| w.entities.by_uuid(u)).and_then(|i| w.entities.get(i)).is_some_and(|t| {
        // A player who died close by is forgiven, if the rules say so.
        let d = sub(t.pos, e.pos);
        let rests = t.is_dead() && w.env.rules.forgive_dead_players && d[0].abs() <= 33.0 && d[1].abs() <= 12.0 && d[2].abs() <= 33.0;
        t.player().is_some() && (rests || !fair(t))
    });
    if over || gone {
        forgive(e);
    }
}

/// What they do once a tick.
pub fn tick(e: &mut Entity, w: &mut World) {
    let Some(lasts) = lasting(e.kind) else { return };
    let hot = if e.kind == entity::ZOMBIFIED_PIGLIN {
        let hot = e.m().anger > w.env.game_time;
        call_others(e, w);
        hot
    } else {
        e.m().target.is_some()
    };
    remember(e, w, lasts);
    if !matches!(e.kind, entity::ENDERMAN | entity::ZOMBIFIED_PIGLIN) {
        return;
    }
    let (t, now, ender) = (e.m().target.unwrap_or(0), e.ticks, e.kind == entity::ENDERMAN);
    let m = e.m();
    if m.swell != t && ender {
        // Remembers when it chose somebody else.
        (m.swell, m.swell_dir) = (t, if t == 0 { 0 } else { now });
        if t == 0 {
            m.mark(bit::STARED_AT, false);
        }
    }
    if m.is(bit::CREEPY) != hot {
        // They run faster.
        m.mark(bit::CREEPY, hot);
        if let Some(l) = &mut e.living {
            l.stale = true;
        }
    }
}

/// An angry zombified piglin grunts, and every few seconds brings along all others around it.
fn call_others(e: &mut Entity, w: &mut World) {
    let t = e.m().target;
    if t.is_some() && e.m().swell == 0 {
        let (grunt, call) = (e.rng.next_int_bounded(21), e.rng.next_int_bounded(41) + 80);
        let m = e.m();
        (m.swell_dir, m.clock) = (grunt, call);
    }
    e.m().swell = t.is_some() as i32;
    if e.m().anger > w.env.game_time && e.m().swell_dir > 0 {
        e.m().swell_dir -= 1;
        if e.m().swell_dir == 0 {
            let pitch = (e.spread() * 0.2 + if e.is_baby() { 1.5 } else { 1.0 }) * 1.8;
            e.sound(w, sound::ENTITY_ZOMBIFIED_PIGLIN_ANGRY, e.info().volume * 2.0, pitch);
        }
    }
    let Some(t) = t else { return };
    if e.m().clock > 0 {
        e.m().clock -= 1;
        return;
    }
    e.m().clock = e.rng.next_int_bounded(41) + 80;
    if !w.entities.get(t).is_some_and(|o| crate::combat::sees(w, e, o)) {
        return;
    }
    let (p, far) = (e.pos, e.attr(attr::FOLLOW_RANGE));
    let area = inflate([p[0], p[1], p[2], p[0] + 1.0, p[1] + 1.0, p[2] + 1.0], [far, 10.0, far]);
    let idle = |o: &Entity| o.kind == entity::ZOMBIFIED_PIGLIN && o.id != e.id && mob::of(o).is_some_and(|m| m.target.is_none());
    for o in w.entities.find(&area, idle) {
        w.with_entity(o, |w, o| {
            if !w.entities.get(t).is_some_and(|t| w.allied(o, t)) {
                set_target(o, w, Some(t));
            }
        });
    }
}

// ---- zombies ----

/// On hard difficulty zombies that get hurt call others out of the dark.
pub fn hurt_zombie(e: &mut Entity, w: &mut World, by: Harm, n: f32) -> bool {
    if !e.hurt_living(w, by, n) {
        return false;
    }
    if w.env.difficulty != 3 {
        return true;
    }
    let Some(t) = e.m().target.or_else(|| by.foe(w).filter(|f| f.living).map(|f| f.id)) else { return true };
    if e.rng.next_float() as f64 >= e.attr(attr::SPAWN_REINFORCEMENTS) || !w.env.rules.monsters() {
        return true;
    }
    let from = e.block();
    let one = |rng: &mut vs_math::random::LegacyRandom| rng.next_int_between_inclusive(7, 40) * rng.next_int_between_inclusive(-1, 1);
    for _ in 0..50 {
        let p = from.add(one(&mut e.rng), one(&mut e.rng), one(&mut e.rng));
        if !w.loaded(p) || !crate::spawn::place_ok(w, e.kind, p) || !crate::spawn::rules_ok(w, e.kind, p, crate::spawn::By::Nature) {
            continue;
        }
        let at = p.corner();
        let watched = w.entities.players.iter().filter_map(|i| w.entities.get(*i)).any(|o| !o.is_dead() && !o.is_spectator() && crate::geo::dist2(o.pos, at) < 49.0);
        if watched {
            continue;
        }
        let mut new = mob::make(w, e.kind, at, e.rng.next_float() * 360.0);
        let b = new.aabb();
        let taken = w.entities.any(&b, |o| o.living.is_some() && !o.is_dead() && !o.is_spectator());
        if taken || !w.is_free(&b, Mover3::NOBODY, 0) || e.kind != entity::DROWNED && w.any_liquid(&b) {
            continue;
        }
        mob::settle(&mut new, w, mob::Why::Other);
        let less = |e: &mut Entity| {
            if let Some(l) = &mut e.living {
                let n = l.base(attr::SPAWN_REINFORCEMENTS) - 0.05;
                l.set_base(&[(attr::SPAWN_REINFORCEMENTS, n)]);
            }
        };
        less(&mut new);
        less(e);
        set_target(&mut new, w, Some(t));
        new.why = "reinforcements";
        mob::enter(new, w);
        break;
    }
    true
}

// ---- endermen ----

/// `Enderman.teleport`: to the ground below a place.
fn warp(e: &mut Entity, w: &mut World, to: V3) -> bool {
    if e.vehicle.is_some() || e.is_dead() {
        return false;
    }
    let Some(at) = mob::settle_down(e, w, to, Some(T::EndermanDoesNotTeleportTo)) else { return false };
    if w.get(block_at(at).rel(Dir::Down)).is_water() {
        return false;
    }
    let Some(at) = rare::hop(e, w, at) else { return false };
    let (old, from) = (e.pos, e.block());
    mob::go(e, at);
    e.event_all(w, 46);
    if let Some(m) = &mut e.m().brain.mind {
        m.ctl.halt();
    }
    w.notice_at(game_event::TELEPORT, old, e, None);
    if !e.flags.silent {
        w.level_event(None, 2018, from, mob::packed(from, e.block()));
        w.sound_at(None, old, sound::ENTITY_ENDERMAN_TELEPORT, e.sound_source(), 1.0, 1.0);
        e.sound(w, sound::ENTITY_ENDERMAN_TELEPORT, 1.0, 1.0);
    }
    true
}

/// One try to get to a random place.
pub fn blink(e: &mut Entity, w: &mut World) -> bool {
    let p = e.pos;
    let x = p[0] + (e.rng.next_double() - 0.5) * 64.0;
    let y = p[1] + (e.rng.next_int_bounded(64) - 32) as f64;
    let z = p[2] + (e.rng.next_double() - 0.5) * 64.0;
    warp(e, w, [x, y, z])
}

fn flee(e: &mut Entity, w: &mut World) {
    if e.vehicle.is_none() {
        _ = (0..64).any(|_| blink(e, w));
    }
}

/// `teleportTowards`.
pub fn close_in(e: &mut Entity, w: &mut World, eyes: V3) -> bool {
    let p = e.pos;
    let d = unit(sub([p[0], p[1] + e.height as f64 * 0.5, p[2]], eyes));
    let x = p[0] + (e.rng.next_double() - 0.5) * 8.0 - d[0] * 16.0;
    let y = p[1] + (e.rng.next_int_bounded(16) - 8) as f64 - d[1] * 16.0;
    let z = p[2] + (e.rng.next_double() - 0.5) * 8.0 - d[2] * 16.0;
    warp(e, w, [x, y, z])
}

/// Nothing that flies ever hits an enderman.
pub fn hurt(e: &mut Entity, w: &mut World, by: Harm, n: f32) -> bool {
    if e.immune_to(w, by.kind) {
        return false;
    }
    if data().damage_tag(DamageTag::IsProjectile, by.kind) && e.vehicle.is_none() {
        flee(e, w);
        return false;
    }
    let hurt = e.hurt_living(w, by, n);
    if !by.foe(w).is_some_and(|f| f.living) && e.rng.next_int_bounded(10) != 0 {
        blink(e, w);
    }
    hurt
}

/// A potion broke next to it. Only water does any harm.
pub fn splashed(e: &mut Entity, w: &mut World, by: Harm, water: bool) {
    if !e.immune_to(w, by.kind) {
        if water {
            e.hurt_living(w, by, 1.0);
        }
        flee(e, w);
    }
}

/// By day they go somewhere else, unless they have just chosen a target.
pub fn shuns_light(e: &mut Entity, w: &mut World) {
    if !w.env.monsters_burn() || e.ticks < e.m().swell_dir + 600 {
        return;
    }
    let b = brightness(w, e.block());
    if b > 0.5 && w.sees_sky(e.block()) && e.rng.next_float() * 30.0 < (b - 0.4) * 2.0 {
        e.m().target = None;
        blink(e, w);
    }
}
