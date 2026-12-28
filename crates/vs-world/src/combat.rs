//! Hitting things.

use crate::entity::living::{ENCHANTS, Gear};
use crate::entity::physics::Mover3;
use crate::entity::{Body, Entity, Harm};
use crate::entity::ai::dragon;
use crate::geo::{Aabb, dist2, dist2_to, flat2, inflate, scale, sub};
use crate::item::Stack;
use crate::update::Source;
use crate::world::World;
use vs_data::ids::{EntityTag, ItemTag, attribute as attr, damage, effect, entity, particle, play_out, sound};
use vs_math::mth;
use vs_math::random::RandomSource;
use vs_net::Writer;

/// What enchantments on a weapon add to its damage.
pub fn bonus(s: &Stack, target: &Entity) -> f32 {
    let e = &*ENCHANTS;
    let mut out = 0.0;
    for (id, l) in s.enchantments() {
        let l = *l as f32;
        match *id {
            i if i == e.sharpness => out += 0.5 * l + 0.5,
            i if i == e.smite && target.tag(EntityTag::SensitiveToSmite) => out += 2.5 * l,
            i if i == e.bane && target.tag(EntityTag::SensitiveToBaneOfArthropods) => out += 2.5 * l,
            _ => {}
        }
    }
    out
}

/// What a hit does besides hurting: fire, thorns and the like.
pub fn after_hit(w: &mut World, attacker: &mut Entity, victim: &mut Entity, weapon: &Stack) {
    let fire = weapon.enchantment(Some(ENCHANTS.fire_aspect));
    if fire > 0 {
        victim.ignite(fire * 80);
    }
    if weapon.enchantment(Some(ENCHANTS.bane)) > 0 && victim.tag(EntityTag::SensitiveToBaneOfArthropods) {
        let l = weapon.enchantment(Some(ENCHANTS.bane));
        let time = 20.0 * (1.5 + victim.rng.next_float() * (0.5 * l as f32));
        victim.add_effect(w, effect::SLOWNESS, time as i32, 3);
    }
    thorns(w, victim, attacker);
}

fn thorns(w: &mut World, victim: &mut Entity, attacker: &mut Entity) {
    for g in Gear::ARMOR {
        let l = victim.gear(g).enchantment(Some(ENCHANTS.thorns));
        if l > 0 && victim.rng.next_float() < 0.15 * l as f32 {
            let n = 1.0 + victim.rng.next_float() * 4.0;
            w.strikes(victim, attacker);
            attacker.hurt(w, Harm::from(damage::THORNS, victim), n);
            victim.wear_down(w, g, 2);
        }
    }
}

/// How ready the arm is for the next hit, from 0 to 1.
pub fn readiness(e: &mut Entity) -> f32 {
    let wait = (1.0 / e.attr(attr::ATTACK_SPEED) * 20.0) as f32;
    ((e.p().charge as f32 + 0.5) / wait).clamp(0.0, 1.0)
}

/// `ServerGamePacketListenerImpl.handleAttack` and `Player.attack`.
pub fn attack(e: &mut Entity, w: &mut World, id: i32) {
    let part = w.entities.dragon_part(id);
    let id = part.map_or(id, |p| p.0);
    let Some(t) = w.entities.get(id) else { return };
    let far = e.attr(attr::ENTITY_INTERACTION_RANGE) + 3.0;
    let area = part.and_then(|p| dragon::boxes(t).nth(p.1)).map_or(t.aabb(), |b| b.1);
    if e.is_spectator() || dist2_to(&area, e.eyes()) > far * far {
        return;
    }
    let arrow = matches!(t.kind, entity::ARROW | entity::SPECTRAL_ARROW | entity::TRIDENT);
    if matches!(t.body, Body::Item(_) | Body::Xp(_)) || arrow || id == e.id {
        e.p().kick("multiplayer.disconnect.invalid_entity_attacked");
        return;
    }
    if t.player().is_some_and(|p| p.mode.invulnerable()) || t.player().is_some() && !w.env.rules.pvp {
        return;
    }
    if t.is_property() && w.protected(t.block(), e.uuid) {
        e.refuse();
        return;
    }
    let weapon = e.gear(Gear::Hand);
    w.wields = Some((e.id, weapon.item, weapon.enchantment(Some(ENCHANTS.breach))));
    w.with_entity(id, |w, t| {
        if let Some((_, i)) = part {
            dragon::aim_at(t, i);
        }
        strike(e, w, t, &area)
    });
    w.wields = None;
}

/// `area` is what was hit, which may only be a part of a dragon.
fn strike(e: &mut Entity, w: &mut World, t: &mut Entity, area: &Aabb) {
    let weapon = e.gear(Gear::Hand).clone();
    if matches!(t.body, Body::Vehicle(_)) && crate::entity::vehicle::punched(t, e, w) {
        return;
    }
    if t.tag(EntityTag::RedirectableProjectile) {
        e.p().charge = 0;
        crate::entity::shot::redirect(t, e.look(), Some(e.id));
        noise(e, w, sound::ENTITY_PLAYER_ATTACK_NODAMAGE);
        return;
    }
    let ready = readiness(e);
    e.p().charge = 0;
    let base = e.attr(attr::ATTACK_DAMAGE) as f32;
    let extra = bonus(&weapon, t) * ready;
    let mut n = base * (0.2 + ready * ready * 0.8);
    if n <= 0.0 && extra <= 0.0 {
        return;
    }
    let full = ready > 0.9;
    let mut push = 0.0;
    if e.flags.sprinting && full {
        noise(e, w, sound::ENTITY_PLAYER_ATTACK_KNOCKBACK);
        push = 0.5;
    }
    let smash = weapon.is(vs_data::ids::item::MACE) && e.fall > 1.5 && !e.flags.gliding;
    if smash {
        n += mace(e) + if smash { (0.5 * weapon.enchantment(Some(ENCHANTS.density)) as f64 * e.fall) as f32 } else { 0.0 };
    }
    let falling = e.fall > 0.0 && !e.on_ground && !e.climbing(w) && !e.in_water() && e.vehicle.is_none();
    let crit = full && falling && e.effect(effect::BLINDNESS).is_none() && t.living.is_some() && t.kind != entity::ENDER_DRAGON && !e.flags.sprinting;
    if crit {
        n *= 1.5;
    }
    let total = n + extra;
    let slow = {
        let most = e.walk_speed() as f64 * 2.5;
        flat2(e.p().known_move) < most * most
    };
    let sweep = full && !crit && push == 0.0 && e.on_ground && slow && weapon.tag(ItemTag::Swords);
    let before = t.living.as_ref().map_or(0.0, |l| l.health);
    let old_vel = t.vel;
    w.strikes(e, t);
    let by = Harm::from(if smash { damage::MACE_SMASH } else { damage::PLAYER_ATTACK }, e);
    if !t.hurt(w, by, total) {
        noise(e, w, sound::ENTITY_PLAYER_ATTACK_NODAMAGE);
        return;
    }
    let push = push + weapon.enchantment(Some(ENCHANTS.knockback)) as f64 * 0.5;
    if push > 0.0 {
        let a = (e.yaw * (std::f32::consts::PI / 180.0)) as f64;
        let (x, z) = (mth::sin(a) as f64, -mth::cos(a) as f64);
        if t.kind == entity::ENDER_DRAGON {
            // Its parts do not move.
        } else if t.living.is_some() {
            t.knock_by(w, &by, push, x, z, total, true)
        } else {
            t.push([-x * push, 0.1, -z * push])
        }
        e.vel = [e.vel[0] * 0.6, e.vel[1], e.vel[2] * 0.6];
        e.flags.sprinting = false;
        if let Some(l) = &mut e.living {
            l.shown_attrs = false;
        }
    }
    if sweep {
        sweep_around(e, w, area, n, ready);
    }
    if t.player().is_some() && t.sync_vel {
        // The hit player moves on their own, so the server keeps the old speed.
        let m = t.motion_packet(t.vel);
        t.p().send(&m);
        t.sync_vel = false;
        t.vel = old_vel;
    }
    if crit {
        noise(e, w, sound::ENTITY_PLAYER_ATTACK_CRIT);
        let a = animation(t.id, 1);
        t.tell(w, a);
    } else if !sweep {
        noise(e, w, if full { sound::ENTITY_PLAYER_ATTACK_STRONG } else { sound::ENTITY_PLAYER_ATTACK_WEAK });
    }
    if extra > 0.0 {
        let a = animation(t.id, 2);
        t.tell(w, a);
    }
    if let Some(l) = &mut e.living {
        l.last_target = Some(t.id);
    }
    if weapon.info().weapon_damage > 0 && !weapon.is_empty() && t.living.is_some() {
        e.wear_down(w, Gear::Hand, weapon.info().weapon_damage);
    }
    if smash && t.living.is_some() {
        pound(e, w, t);
    }
    after_hit(w, e, t, &weapon);
    let gust = weapon.enchantment(Some(ENCHANTS.wind_burst));
    if gust > 0 && e.fall >= 1.5 && !e.p().flying {
        let strong = [1.2, 1.75, 2.2].get(gust as usize - 1).copied().unwrap_or(1.5 + 0.35 * (gust - 1) as f32);
        let b = crate::entity::tnt::Blast { at: e.pos, power: 3.5, wind: Some(strong), ..Default::default() };
        w.explode_at(&b, &mut [&mut *e, &mut *t]);
    }
    if smash && t.living.is_some() {
        e.fall = 0.0;
    }
    if let Some(l) = t.living.as_ref().filter(|_| t.kind != entity::ENDER_DRAGON) {
        let lost = before - l.health;
        if lost > 2.0 {
            let at = [t.pos[0], t.pos[1] + t.height as f64 * 0.5, t.pos[2]];
            w.particles(particle::DAMAGE_INDICATOR, at, (lost as f64 * 0.5) as i32, [0.1, 0.0, 0.1], 0.2);
        }
    }
    e.p().exhaust(0.1);
}

fn mace(e: &Entity) -> f32 {
    if e.fall <= 1.5 || e.flags.gliding {
        return 0.0;
    }
    let f = e.fall;
    (if f <= 3.0 { 4.0 * f } else if f <= 8.0 { 12.0 + 2.0 * (f - 3.0) } else { 22.0 + f - 8.0 }) as f32
}

/// `MaceItem.hurtEnemy`: falling onto something with a mace stops the fall and throws others away.
fn pound(e: &mut Entity, w: &mut World, t: &mut Entity) {
    e.vel[1] = 0.01f32 as f64;
    let (y, hard) = (e.pos[1], e.fall > 5.0);
    let from = e.p().cushion.filter(|c| *c <= y).unwrap_or(y);
    e.p().shield_fall(from);
    let m = e.motion_packet(e.vel);
    e.p().send(&m);
    if t.on_ground {
        e.p().dusty = true;
    }
    let snd = match (t.on_ground, hard) {
        (true, true) => sound::ITEM_MACE_SMASH_GROUND_HEAVY,
        (true, false) => sound::ITEM_MACE_SMASH_GROUND,
        _ => sound::ITEM_MACE_SMASH_AIR,
    };
    noise(e, w, snd);
    let under = t.ground_block(w, 1.0e-5);
    w.level_event(None, 2013, under, 750);
    let (me, at) = (e.uuid, t.pos);
    for id in w.entities.find(&inflate(t.aabb(), [3.5; 3]), |o| o.living.is_some() && !o.is_spectator() && dist2(o.pos, at) <= 12.25) {
        w.with_entity(id, |_, o| {
            let mine = crate::entity::mob::of(o).is_some_and(|m| m.owner == Some(me));
            if mine || o.player().is_some_and(|p| p.mode == crate::player::Mode::Creative && p.flying) {
                return;
            }
            let d = crate::geo::sub(o.pos, at);
            let far = crate::geo::len(d);
            let power = (3.5 - far) * 0.7f32 as f64 * if hard { 2.0 } else { 1.0 } * (1.0 - o.attr(attr::KNOCKBACK_RESISTANCE));
            if power > 0.0 {
                let d = crate::geo::scale(crate::geo::unit(d), power);
                o.push([d[0], 0.7f32 as f64, d[2]]);
                o.sync_vel = true;
            }
        });
    }
}

fn sweep_around(e: &mut Entity, w: &mut World, area: &Aabb, n: f32, ready: f32) {
    let hit = 1.0 + e.attr(attr::SWEEPING_DAMAGE_RATIO) as f32 * n;
    let area = inflate(*area, [1.0, 0.25, 1.0]);
    let me = e.id;
    let near = w.entities.find(&area, |o| o.id != me && o.living.is_some() && !o.is_dead() && !o.is_spectator());
    let a = (e.yaw * (std::f32::consts::PI / 180.0)) as f64;
    let (x, z) = (mth::sin(a) as f64, -mth::cos(a) as f64);
    for id in near {
        let by = Harm::from(damage::PLAYER_ATTACK, e);
        let from = e.pos;
        w.with_entity(id, |w, o| {
            if o.kind == entity::ARMOR_STAND || dist2(from, o.pos) >= 9.0 {
                return;
            }
            w.strikes(e, o);
            if o.hurt(w, by, hit * ready) {
                o.knock_by(w, &by, 0.4f32 as f64, x, z, hit * ready, false);
            }
        });
    }
    noise(e, w, sound::ENTITY_PLAYER_ATTACK_SWEEP);
    let d = [-mth::sin(a) as f64, 0.0, mth::cos(a) as f64];
    let at = [e.pos[0] + d[0], e.pos[1] + e.height as f64 * 0.5, e.pos[2] + d[2]];
    w.particles(particle::SWEEP_ATTACK, at, 0, [d[0], 0.0, d[2]], 0.0);
}

/// `ClientboundAnimatePacket`: 1 are the stars of a critical hit, 2 those of an enchanted weapon.
fn animation(id: i32, what: u8) -> Writer {
    let mut p = Writer::packet(play_out::ANIMATE);
    p.varint(id).u8(what);
    p
}

fn noise(e: &Entity, w: &mut World, s: u16) {
    w.sound_at(None, e.pos, s, Source::Players, 1.0, 1.0);
}

/// Whether nothing solid lies between two entities' eyes.
pub fn sees(w: &World, a: &Entity, b: &Entity) -> bool {
    let (from, to) = (a.eyes(), b.eyes());
    dist2(from, to) <= 128.0 * 128.0 && w.trace(from, to, crate::entity::physics::Aim::Solid, Mover3::NOBODY).is_none()
}

/// Direction from one place to another, one block long.
pub fn towards(from: [f64; 3], to: [f64; 3]) -> [f64; 3] {
    scale(crate::geo::unit(sub(to, from)), 1.0)
}
