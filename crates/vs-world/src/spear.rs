//! Spears: the jab, and the charge while the item is in use.

use crate::combat::{after_hit, bonus_by, readiness, shove};
use crate::entity::ai::dragon;
use crate::entity::living::{ENCHANTS, Gear};
use crate::entity::physics::{Aim, Mover3};
use crate::entity::{Body, Entity, Harm};
use crate::geo::{Aabb, V3, add, clip, dist2, dot, expand, grow, inside, center, scale, sub};
use crate::item::Stack;
use crate::update::Source;
use crate::world::World;
use serde_json::Value;
use vs_data::ids::{EntityTag, attribute as attr, damage, sound};
use vs_math::mth;

#[derive(Clone, Copy, Default)]
struct Does {
    damage: bool,
    push: bool,
    dismount: bool,
}

fn num(v: &Value, or: f64) -> f64 {
    v.as_f64().unwrap_or(or)
}

fn snd(e: &Entity, w: &mut World, v: &Value) {
    if let Some(s) = v.as_str().and_then(vs_data::sound_id) {
        w.sound_at(None, e.pos, s, source(e), 1.0, 1.0);
    }
}

/// `ProjectileUtil.getHitEntitiesAlong`: everything on the line in front of the weapon.
fn targets(e: &Entity, w: &World, it: &Stack) -> Vec<i32> {
    let r = &it.info().components["minecraft:attack_range"];
    let reach = e.attr(attr::ENTITY_INTERACTION_RANGE) as f32 as f64;
    let (min, max) = if e.creative() { ("min_creative_reach", "max_creative_reach") } else { ("min_reach", "max_reach") };
    let factor = if e.player().is_some() { 1.0 } else { num(&r["mob_factor"], 1.0) };
    let margin = num(&r["hitbox_margin"], 0.0);
    let look = e.look();
    let eyes = e.eyes();
    let near = num(&r[min], 0.0) * factor;
    let from = add(eyes, scale(look, near));
    let mut to = add(eyes, scale(look, num(&r[max], reach) * factor + dot(speed(e, w), look).max(0.0)));
    let mover = Mover3::NOBODY;
    if let Some(h) = w.trace_within(eyes, to, Aim::Solid, mover) {
        to = h.at;
        if dist2(eyes, to) < dist2(eyes, from) {
            return Vec::new();
        }
    }
    let half = margin / 2.0;
    let start = [from[0] - half, from[1] - half, from[2] - half, from[0] + half, from[1] + half, from[2] + half];
    let area = grow(expand(start, sub(to, from)), 1.0);
    let me = e.id;
    let at = |b, a: V3, z: V3| clip(std::iter::once(b), a, z).map(|(t, ..)| add(a, scale(sub(z, a), t)));
    let reached = |b: Aabb| {
        inside(&b, from)
            || at(b, from, to).is_some()
            || margin > 0.0
                && at(grow(b, margin), from, to).is_some_and(|p| {
                    // The edge only counts where no block covers the target itself.
                    let mid = center(&b);
                    let z = w.trace(p, mid, Aim::Solid, mover).map_or(mid, |h| h.at);
                    at(b, p, z).is_some()
                })
    };
    let ride = w.bottom(e);
    let mut out = w.entities.find(&area, |o| {
        if o.kind == vs_data::ids::entity::ENDER_DRAGON || o.id == me || o.is_dead() || o.is_spectator() || !target(o) || (o.vehicle.is_some() || !o.riders.is_empty()) && w.bottom(o) == ride {
            return false;
        }
        if o.player().is_some_and(|p| p.mode.invulnerable() || e.player().is_some() && (!w.env.rules.pvp || w.spares(e, o))) {
            return false;
        }
        reached(o.aabb())
    });
    for d in w.entities.dragons.iter().filter_map(|d| w.entities.get(*d)).filter(|d| !d.is_dead()) {
        if let Some((i, _)) = dragon::boxes(d).find(|b| reached(b.1)) {
            dragon::aim_at(d, i);
            out.push(d.id);
        }
    }
    out
}

/// `getKnownSpeed`.
fn speed(e: &Entity, w: &World) -> V3 {
    if let Some(v) = e.vehicle.and_then(|v| w.entities.get(v)) {
        return v.vel;
    }
    e.player().map_or(e.vel, |p| p.known_move)
}

/// `stabAttack`.
fn hit(e: &mut Entity, w: &mut World, t: &mut Entity, off: bool, base: f32, charging: bool, does: Does) -> bool {
    if matches!(t.body, Body::Item(_) | Body::Xp(_)) {
        return false;
    }
    let weapon = e.gear(if off { Gear::OffHand } else { Gear::Hand }).clone();
    let by = Harm::from(damage::SPEAR, e);
    let (mut base, mut extra) = (base, bonus_by(w, &weapon, t, e, &by, base));
    if e.player().is_some() && !charging {
        let ready = readiness(e);
        extra *= ready;
        base *= 0.2 + ready * ready * 0.8;
    }
    let old_vel = t.vel;
    w.strikes(e, t);
    let hurt = does.damage && w.lending(e, |w| t.hurt(w, by, base + extra));
    if does.push {
        let more = shove(w, &weapon, t, e, &by, e.attr(attr::ATTACK_KNOCKBACK) as f32) / 2.0;
        let a = (e.yaw * (std::f32::consts::PI / 180.0)) as f64;
        let (x, z) = (mth::sin(a) as f64, -mth::cos(a) as f64);
        for push in [0.4f32, more].into_iter().filter(|p| *p > 0.0).map(|p| p as f64) {
            if t.living.is_some() { t.knock_by(w, &by, push, x, z, base + extra, true) } else { t.push([-x * push, 0.1, -z * push]) }
            e.vel = [e.vel[0] * 0.6, e.vel[1], e.vel[2] * 0.6];
            e.flags.sprinting = false;
        }
        crate::combat::push_player(e, w, t, old_vel);
    }
    let off_mount = does.dismount && t.vehicle.is_some() && !t.tag(EntityTag::CannotBeDismountedByItemUsage);
    if off_mount {
        w.dismount(t);
    }
    if !hurt && !does.push && !off_mount {
        return false;
    }
    if let Some(l) = &mut e.living {
        l.last_target = Some(t.id);
    }
    if t.living.is_some() {
        e.wear_down(w, if off { Gear::OffHand } else { Gear::Hand }, weapon.info().weapon_damage);
    }
    if hurt {
        after_hit(w, e, t, &weapon, &by);
    }
    if e.player().is_some() {
        e.tire(w, 0.1, "ATTACK");
    }
    true
}

/// `PiercingWeapon.attack`.
pub fn jab(e: &mut Entity, w: &mut World) {
    let it = e.gear(Gear::Hand).clone();
    let c = &it.info().components;
    let kind = &c["minecraft:piercing_weapon"];
    if it.is_empty() || kind.is_null() || e.is_spectator() {
        return;
    }
    if e.player().is_some() {
        let need = num(&c["minecraft:minimum_attack_charge"], 0.0) as f32;
        let wait = (1.0 / e.attr(attr::ATTACK_SPEED) * 20.0) as f32;
        if need > 0.0 && (e.p().charge as f32 + 5.0) / wait < need {
            return;
        }
    }
    let does = Does {
        damage: true,
        push: kind["deals_knockback"].as_bool().unwrap_or(true),
        dismount: kind["dismounts"].as_bool().unwrap_or(false),
    };
    let base = e.attr(attr::ATTACK_DAMAGE) as f32;
    let mut any = false;
    for id in targets(e, w, &it) {
        any |= w.with_entity(id, |w, t| hit(e, w, t, false, base, false, does)).unwrap_or(false);
    }
    if e.player().is_some() {
        e.p().charge = 0;
    }
    lunge(e, w, &it);
    if any {
        snd(e, w, &kind["hit_sound"]);
    }
    snd(e, w, &kind["sound"]);
    e.swing(w, false, false);
}

fn lunge(e: &mut Entity, w: &mut World, it: &Stack) {
    crate::charms::pierced(w, e, it);
    let l = it.enchantment(Some(ENCHANTS.lunge));
    let fed = e.player().is_none_or(|p| p.mode == crate::player::Mode::Creative || p.food.level >= 7);
    if l <= 0 || e.vehicle.is_some() || e.flags.gliding || e.in_water() || !fed {
        return;
    }
    e.wear_down(w, Gear::Hand, 1);
    if e.player().is_some() {
        e.tire(w, 4.0 * l as f32, "ENCHANTMENT_EFFECT");
    }
    let look = e.look();
    let by = 0.458 * l as f64;
    e.push([look[0] * by, 0.0, look[2] * by]);
    e.sync_vel = true;
    let s = [sound::ITEM_SPEAR_LUNGE_1, sound::ITEM_SPEAR_LUNGE_2, sound::ITEM_SPEAR_LUNGE_3][(l as usize - 1).min(2)];
    w.sound_at(None, e.pos, s, source(e), 1.0, 1.0);
}

/// `KineticWeapon.damageEntities`: every tick of a charge.
pub fn charge(e: &mut Entity, w: &mut World, it: &Stack, off: bool, used: i32) {
    let kind = &it.info().components["minecraft:kinetic_weapon"];
    let used = used - kind["delay_ticks"].as_i64().unwrap_or(0) as i32;
    if used < 0 {
        return;
    }
    let look = e.look();
    let mine = dot(look, speed(e, w)) * 20.0;
    let factor = if e.player().is_some() { 1.0 } else { 0.2 };
    let base = e.living.as_ref().map_or(1.0, |l| l.base(attr::ATTACK_DAMAGE));
    let rest = kind["contact_cooldown_ticks"].as_i64().unwrap_or(10);
    let now = w.env.game_time;
    let mut any = false;
    for id in targets(e, w, it) {
        let Some(l) = &mut e.living else { return };
        let recent = l.stabbed.iter().any(|(t, at)| *t == id && now - at < rest);
        if recent {
            continue;
        }
        l.stabbed.retain(|(t, _)| *t != id);
        l.stabbed.push((id, now));
        let Some(theirs) = w.entities.get(id).map(|t| dot(look, speed(t, w)) * 20.0) else { continue };
        let relative = (mine - theirs).max(0.0);
        let ok = |name: &str| {
            let c = &kind[name];
            !c.is_null()
                && used as i64 <= c["max_duration_ticks"].as_i64().unwrap_or(0)
                && mine >= num(&c["min_speed"], 0.0) * factor
                && relative >= num(&c["min_relative_speed"], 0.0) * factor
        };
        let does = Does { damage: ok("damage_conditions"), push: ok("knockback_conditions"), dismount: ok("dismount_conditions") };
        if does.damage || does.push || does.dismount {
            let n = base as f32 + (relative * num(&kind["damage_multiplier"], 1.0)).floor() as f32;
            any |= w.with_entity(id, |w, t| hit(e, w, t, off, n, true, does)).unwrap_or(false);
        }
    }
    if any {
        if e.player().is_some() {
            let n = e.living.as_ref().map_or(0, |l| l.stabbed.iter().filter(|(t, _)| w.entities.get(*t).is_none_or(|t| t.living.is_some())).count());
            w.feat(e.id, crate::advance::Feat::Speared(n as i32));
        }
        e.event(w, 2);
    }
}

/// Starts a charge.
pub fn ready(e: &mut Entity, w: &mut World, it: &Stack) {
    e.living.iter_mut().for_each(|l| l.stabbed.clear());
    snd(e, w, &it.info().components["minecraft:kinetic_weapon"]["sound"]);
}

fn source(e: &Entity) -> Source {
    if e.player().is_some() { Source::Players } else { Source::Hostile }
}

/// `canBeHitByProjectile`.
fn target(o: &Entity) -> bool {
    !matches!(o.body, Body::Item(_) | Body::Xp(_) | Body::Shot(_))
}
