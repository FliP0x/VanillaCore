//! The wither: three heads that shoot by themselves, and nothing around it stays whole.

use super::*;
use crate::entity::tnt::Blast;
use vs_data::ids::{DamageTag, play_out};
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

/// How long a new one gathers strength.
pub const BIRTH: i32 = 220;

#[derive(Debug, Default)]
pub struct Wither {
    /// Ticks until it wakes. Nothing hurts it before.
    pub birth: i32,
    /// Whom each head aims at.
    pub heads: [i32; 3],
    /// When the two small heads look around again.
    next: [i32; 2],
    idle: [i32; 2],
    /// Ticks until it breaks the blocks around it.
    breaks: i32,
    shown: f32,
    name: Option<Nbt>,
}

crate::saved!(Wither { birth, breaks });

fn state(e: &mut Entity) -> &mut Wither {
    e.m().wither.get_or_insert_default()
}

fn birth(e: &Entity) -> i32 {
    mob::of(e).and_then(|m| m.wither.as_ref()).map_or(0, |s| s.birth)
}

/// `isPowered`: arrows bounce off once it has lost half its health.
fn powered(e: &Entity) -> bool {
    e.living.as_ref().is_some_and(|l| l.health <= e.attr(attr::MAX_HEALTH) as f32 / 2.0)
}

pub fn asleep(e: &Entity) -> bool {
    birth(e) > 0
}

pub fn gather(e: &mut Entity) {
    state(e).birth = BIRTH;
    let most = e.attr(attr::MAX_HEALTH) as f32;
    if let Some(l) = &mut e.living {
        l.health = most / 3.0;
    }
}

// ---- the bar on top of the screen ----

fn progress(e: &Entity) -> f32 {
    match birth(e) {
        0 => e.living.as_ref().map_or(0.0, |l| (l.health / e.attr(attr::MAX_HEALTH) as f32).clamp(0.0, 1.0)),
        n => 1.0 - n as f32 / BIRTH as f32,
    }
}

/// `what`: 0 shows the bar, 1 takes it away, 2 is about its length and 3 about the name.
pub fn bar(e: &Entity, what: i32) -> Writer {
    let mut w = Writer::packet(play_out::BOSS_EVENT);
    w.uuid(e.uuid ^ 1).varint(what);
    if what == 0 || what == 3 {
        e.name.clone().unwrap_or_else(|| Compound::new().with("translate", "entity.minecraft.wither").into()).write(&mut w);
    }
    if what == 0 || what == 2 {
        w.f32(progress(e));
    }
    if what == 0 {
        // Purple, in one piece, and the sky gets darker.
        w.varint(5).varint(0).u8(1);
    }
    w
}

fn tell(e: &Entity, w: &mut World, what: i32) {
    if !e.seen_by.is_empty() {
        w.shouts.push(crate::world::Shout { to: crate::world::To::These(e.seen_by.clone()), packet: bar(e, what) });
    }
}

fn update_bar(e: &mut Entity, w: &mut World) {
    let now = progress(e);
    if state(e).shown != now {
        state(e).shown = now;
        tell(e, w, 2);
    }
    let name = e.name.clone();
    if state(e).name != name {
        state(e).name = name;
        tell(e, w, 3);
    }
}

// ---- moving ----

/// The start of `aiStep`: it hangs in the air above its prey and drifts towards it.
pub fn chase(e: &mut Entity, w: &World) {
    e.vel[1] *= 0.6;
    let head = state(e).heads[0];
    if let Some(t) = w.entities.get(head).filter(|_| head > 0) {
        if e.pos[1] < t.pos[1] || !powered(e) && e.pos[1] < t.pos[1] + 5.0 {
            let up = e.vel[1].max(0.0);
            e.vel[1] = up + (0.3 - up * 0.6f32 as f64);
        }
        let d = [t.pos[0] - e.pos[0], 0.0, t.pos[2] - e.pos[2]];
        if flat2(d) > 9.0 {
            let d = unit(d);
            e.vel[0] += d[0] * 0.3 - e.vel[0] * 0.6;
            e.vel[2] += d[2] * 0.3 - e.vel[2] * 0.6;
        }
    }
    if flat2(e.vel) > 0.05 {
        e.yaw = yaw_of(e.vel[0], e.vel[2]);
    }
}

/// `customServerAiStep`.
pub fn tick(e: &mut Entity, w: &mut World) {
    if birth(e) > 0 {
        state(e).birth -= 1;
        if birth(e) == 0 {
            let at = e.eyes();
            let blast = Blast { at, power: 7.0, source: Some(e.id), side: Some(e.uuid), cause: Some(e.kind), owner: Some(e.id), foe: Some(crate::entity::Foe::of(e)), breaks: w.griefing(e.block()), decay: w.env.rules.mob_decay, ..Blast::default() };
            w.lending(e, |w| w.explode(&blast));
            if !e.flags.silent {
                w.global_event(1023, e.block());
            }
        }
        if e.ticks % 10 == 0 {
            e.heal(10.0);
        }
        return update_bar(e, w);
    }
    for i in 0..2 {
        if e.ticks >= state(e).next[i] {
            look_around(e, w, i);
        }
    }
    let t = e.m().target.unwrap_or(0);
    state(e).heads[0] = t;
    if state(e).breaks > 0 {
        state(e).breaks -= 1;
        if state(e).breaks == 0 {
            smash(e, w);
        }
    }
    if e.ticks % 20 == 0 {
        e.heal(1.0);
    }
    update_bar(e, w);
}

fn look_around(e: &mut Entity, w: &mut World, i: usize) {
    let now = e.ticks;
    let wait = 10 + e.rng.next_int_bounded(10);
    let s = state(e);
    s.next[i] = now + wait;
    if w.env.difficulty >= 2 {
        s.idle[i] += 1;
        if s.idle[i] > 16 {
            s.idle[i] = 0;
            // Bored heads shoot anywhere.
            let mut near = |c: f64, by: f64| c - by + e.rng.next_double() * by * 2.0;
            let to = [near(e.pos[0], 10.0), near(e.pos[1], 5.0), near(e.pos[2], 10.0)];
            shoot(e, w, i + 1, to, true);
        }
    }
    let head = state(e).heads[i + 1];
    if head > 0 {
        let good = |t: &Entity| may_attack(w, e, t) && dist2(t.pos, e.pos) <= 900.0 && crate::combat::sees(w, e, t);
        if w.entities.get(head).is_some_and(good) {
            shoot_at(e, w, i + 1, head);
            let wait = 40 + e.rng.next_int_bounded(20);
            let s = state(e);
            (s.next[i], s.idle[i]) = (now + wait, 0);
        } else {
            state(e).heads[i + 1] = 0;
        }
        return;
    }
    let area = inflate(e.aabb(), [20.0, 8.0, 20.0]);
    let near = w.entities.find(&area, |t| {
        let far = (20.0 * visible(t, e.kind)).max(2.0);
        fights(t.kind) && may_attack(w, e, t) && dist2(t.pos, e.pos) <= far * far && crate::combat::sees(w, e, t)
    });
    if !near.is_empty() {
        let t = near[e.rng.next_int_bounded(near.len() as i32) as usize];
        state(e).heads[i + 1] = t;
    }
}

/// Everything but the undead and armour stands.
pub(super) fn fights(kind: u16) -> bool {
    !data().entity_tag(EntityTag::WitherFriends, kind) && kind != entity::ARMOR_STAND
}

/// It frees itself when it was hurt.
fn smash(e: &mut Entity, w: &mut World) {
    if !w.env.rules.mob_griefing {
        return;
    }
    let (p, r, h) = (e.block(), (e.width / 2.0 + 1.0).floor() as i32, e.height.floor() as i32);
    let mut any = false;
    for z in -r..=r {
        for y in 0..=h {
            for x in -r..=r {
                let q = p.add(x, y, z);
                let s = w.get(q);
                if !s.is_air() && !s.tag(T::WitherImmune) && w.griefing(q) {
                    any |= w.destroy(q, true);
                }
            }
        }
    }
    if any && !e.flags.silent {
        w.level_event(None, 1022, p, 0);
    }
}

// ---- shooting ----

fn head(e: &Entity, i: usize) -> V3 {
    if i == 0 {
        return [e.pos[0], e.pos[1] + 3.0, e.pos[2]];
    }
    let body = e.living.as_ref().map_or(e.yaw, |l| l.body_yaw);
    let a = ((body + 180.0 * (i as i32 - 1) as f32) * (std::f32::consts::PI / 180.0)) as f64;
    [e.pos[0] + mth::cos(a) as f64 * 1.3, e.pos[1] + 2.2f32 as f64, e.pos[2] + mth::sin(a) as f64 * 1.3]
}

pub(super) fn shoot_at(e: &mut Entity, w: &mut World, i: usize, t: i32) {
    let Some(to) = w.entities.get(t).map(|t| [t.pos[0], t.pos[1] + t.eye as f64 * 0.5, t.pos[2]]) else { return };
    let strong = i == 0 && e.rng.next_float() < 0.001;
    shoot(e, w, i, to, strong);
}

fn shoot(e: &mut Entity, w: &mut World, i: usize, to: V3, strong: bool) {
    if !e.flags.silent {
        w.level_event(None, 1024, e.block(), 0);
    }
    let at = head(e, i);
    shot::skull(w, at, sub(to, at), e.id, strong);
}

// ---- being hit ----

/// Whether it does not care about a hit.
pub fn shrugs_off(e: &mut Entity, w: &World, by: &Harm) -> bool {
    let is = |t| data().damage_tag(t, by.kind);
    let foe = by.foe(w).map(|f| f.who.kind);
    if is(DamageTag::WitherImmuneTo)
        || asleep(e) && !is(DamageTag::BypassesInvulnerability)
        || powered(e)
            && (matches!(by.kind, damage::ARROW | damage::TRIDENT | damage::WIND_CHARGE) || by.direct.and_then(|d| w.entities.get(d)).is_some_and(|d| d.kind == entity::ICE_BALL))
        || foe.is_some_and(|k| k == entity::WITHER || data().entity_tag(EntityTag::WitherFriends, k))
    {
        return true;
    }
    let s = state(e);
    if s.breaks <= 0 {
        s.breaks = 20;
    }
    s.idle.iter_mut().for_each(|n| *n += 3);
    false
}
