//! Wardens: blind, they follow what they hear, and remember who annoys them.

use super::{Turn, in_reach, somewhere, strike};
use crate::entity::Harm;
use crate::entity::mob::{self, bit};
use crate::entity::{Entity, Pose};
use crate::geo::{V3, add, dist2, flat2, len, scale, sub, unit};
use crate::pos::{BlockPos, PosExt, block_at};
use crate::sculk::{self, Ear};
use crate::world::World;
use vs_data::ids::{attribute as attr, damage, entity, particle, sound};
use vs_math::random::RandomSource;

const ANGRY: i32 = 80;
const EMERGE: i32 = 134;
const ROAR: i32 = 84;
const SNIFF: i32 = 84;
const DIG: i32 = 100;
const BOOM: i32 = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Free,
    Emerge,
    Dig,
    Roar,
    Sniff,
}

/// Times are ticks of the world at which something ends.
#[derive(Debug, Default)]
pub struct Warden {
    pub ear: Ear,
    /// Who annoys it, and how much.
    suspects: Vec<(u128, i32)>,
    phase: Phase,
    /// Ticks since the phase began.
    at: i32,
    roar: Option<i32>,
    place: Option<(BlockPos, i64)>,
    dig: i64,
    sniff: i64,
    touch: i64,
    deaf: i64,
    shot: i64,
    boom: i64,
    booming: i32,
    hit: i64,
    rest: i64,
    near: Option<i32>,
    path: i32,
    known: bool,
    pub shown: i32,
}

crate::saved!(Warden { suspects });

/// Whom wardens care about at all.
/// This also asks whether they are on the same side.
fn hunts(w: &World, e: &Entity, t: &Entity) -> bool {
    minds(t) && !w.allied(e, t) && w.env.border().has_box(&t.aabb())
}

pub fn minds(t: &Entity) -> bool {
    t.living.is_some()
        && !t.is_dead()
        && !t.removed
        && !t.untouchable()
        && !matches!(t.kind, entity::ARMOR_STAND | entity::WARDEN)
        && t.player().is_none_or(|p| !p.mode.invulnerable())
}

fn state(e: &mut Entity) -> &mut Warden {
    e.m().warden.get_or_insert_default()
}

fn hidden(e: &Entity) -> bool {
    matches!(e.pose, Pose::Digging | Pose::Emerging)
}

pub fn listens(e: &Entity, now: i64) -> bool {
    !e.is_dead() && !hidden(e) && !e.has_bit(bit::NO_AI) && mob::of(e).and_then(|m| m.warden.as_ref()).is_none_or(|x| x.deaf <= now && !x.ear.busy())
}

/// Whether nothing can hurt it now.
pub fn untouchable(e: &Entity) -> bool {
    e.kind == entity::WARDEN && hidden(e)
}

pub fn emerge(e: &mut Entity, w: &mut World) {
    take(e, Phase::Emerge);
    e.sound(w, sound::ENTITY_WARDEN_AGITATED, 5.0, 1.0);
}

fn take(e: &mut Entity, p: Phase) {
    let x = state(e);
    (x.phase, x.at) = (p, 0);
    e.set_pose(match p {
        Phase::Free => Pose::Standing,
        Phase::Emerge => Pose::Emerging,
        Phase::Dig => Pose::Digging,
        Phase::Roar => Pose::Roaring,
        Phase::Sniff => Pose::Sniffing,
    });
}

/// The most annoying one: the angry before the calm, players before others.
fn worst(e: &Entity, w: &World) -> Option<i32> {
    let me = e.id;
    let all = mob::of(e)?.warden.as_ref()?.suspects.iter().filter_map(|(u, n)| {
        let t = w.entities.by_uuid(*u).filter(|t| *t != me).and_then(|t| w.entities.get(t)).filter(|t| hunts(w, e, t))?;
        Some(((*n >= ANGRY, t.player().is_some(), *n), t.id))
    });
    all.fold(None, |a: Option<((bool, bool, i32), i32)>, b| if a.is_none_or(|a| b.0 > a.0) { Some(b) } else { a }).map(|a| a.1)
}

fn anger(e: &mut Entity, w: &World) -> i32 {
    let target = e.m().target.and_then(|t| w.entities.get(t)).map(|t| t.uuid);
    let all = &state(e).suspects;
    match target {
        Some(u) => all.iter().find(|s| s.0 == u).map_or(0, |s| s.1),
        None => all.iter().map(|s| s.1).max().unwrap_or(0),
    }
}

fn listen_sound(e: &mut Entity, w: &mut World) {
    if e.pose != Pose::Roaring {
        let s = if anger(e, w) >= ANGRY { sound::ENTITY_WARDEN_LISTENING_ANGRY } else { sound::ENTITY_WARDEN_LISTENING };
        let pitch = e.spread() * 0.2 + 1.0;
        e.sound(w, s, 10.0, pitch);
    }
}

fn stay(e: &mut Entity, now: i64) {
    let x = state(e);
    if x.dig > now {
        x.dig = now + 1200;
    }
}

/// `increaseAngerAt`. `t` may be the one that is acting and thus out of the arena, so it comes by value.
fn annoy(e: &mut Entity, w: &mut World, t: (u128, bool), n: i32, aloud: bool) {
    if e.has_bit(bit::NO_AI) {
        return;
    }
    stay(e, w.env.game_time);
    let free = e.m().target.and_then(|t| w.entities.get(t)).is_none_or(|t| t.player().is_none());
    let all = &mut state(e).suspects;
    let now = match all.iter_mut().find(|s| s.0 == t.0) {
        Some(s) => {
            s.1 = (s.1 + n).min(150);
            s.1
        }
        None => {
            all.push((t.0, n.min(150)));
            n
        }
    };
    if t.1 && free && now >= ANGRY {
        e.m().target = None;
    }
    if aloud {
        listen_sound(e, w);
    }
}

fn known(w: &World, e: &Entity, id: Option<i32>) -> Option<(u128, bool)> {
    id.and_then(|i| w.entities.get(i)).filter(|t| hunts(w, e, t)).map(|t| (t.uuid, t.player().is_some()))
}

/// Remembers where it heard something.
fn look_into(e: &mut Entity, w: &World, p: BlockPos) {
    let now = w.env.game_time;
    if e.m().target.is_some() || anger(e, w) >= ANGRY && worst(e, w).is_some() {
        return;
    }
    stay(e, now);
    let x = state(e);
    (x.sniff, x.place, x.path) = (now + 100, Some((p, now + 100)), 0);
}

fn attack(e: &mut Entity, now: i64, t: i32) {
    e.m().target = Some(t);
    let x = state(e);
    (x.roar, x.boom, x.path) = (None, now + 200, 0);
}

/// Whom it is angry at, for plugins.
pub fn describe(e: &Entity, c: &mut vs_net::nbt::Compound) {
    if let Some(x) = mob::of(e).and_then(|m| m.warden.as_ref()) {
        c.set("suspects", x.suspects.iter().map(|(u, n)| vs_net::nbt::Compound::new().with("who", crate::claims::uuid(*u)).with("n", *n).into()).collect::<Vec<vs_net::nbt::Nbt>>());
    }
}

/// Plugins have it get angry at somebody, by `n` more or at all by `n`.
pub fn told(e: &mut Entity, w: &mut World, who: u128, player: bool, n: i32, more: bool) {
    if !more {
        state(e).suspects.retain(|s| s.0 != who);
        if n <= 0 {
            return;
        }
    }
    annoy(e, w, (who, player), n, false);
}

pub fn told_of_noise(e: &mut Entity, w: &World, p: BlockPos) {
    look_into(e, w, p);
}

/// Somebody hurt it, or tried to.
pub fn hurt(e: &mut Entity, w: &mut World, by: &Harm) {
    if hidden(e) || by.by == Some(e.id) {
        return;
    }
    let acts = by.foe.filter(|f| f.living && !f.invulnerable && !matches!(f.who.kind, entity::ARMOR_STAND | entity::WARDEN)).map(|f| (f.uuid, f.player));
    let Some(t) = acts.or_else(|| known(w, e, by.by)) else { return };
    annoy(e, w, t, ANGRY + 20, false);
    let (id, now) = (by.by.unwrap_or(0), w.env.game_time);
    let close = by.by == by.direct || w.entities.get(id).is_some_and(|t| dist2(t.pos, e.pos) < 25.0);
    if e.m().target.is_none() && close {
        attack(e, now, id);
    }
}

/// Something bumps into it.
pub fn bumped(e: &mut Entity, w: &mut World, id: i32) {
    let now = w.env.game_time;
    if state(e).touch > now {
        return;
    }
    state(e).touch = now + 20;
    if let Some(t) = known(w, e, Some(id)) {
        annoy(e, w, t, 35, true);
    }
    if let Some(p) = w.entities.get(id).map(Entity::block) {
        look_into(e, w, p);
    }
}

fn hear(e: &mut Entity, w: &mut World, n: sculk::Noise) {
    let now = w.env.game_time;
    state(e).deaf = now + 40;
    e.event(w, 61);
    let pitch = e.spread() * 0.2 + 1.0;
    e.sound(w, sound::ENTITY_WARDEN_TENDRIL_CLICKS, 5.0, pitch);
    let mut p = block_at(n.at);
    if let Some(o) = n.cause.shooter.and_then(|o| w.entities.get(o)) {
        let (close, at) = (dist2(o.pos, e.pos) < 900.0, o.block());
        let t = known(w, e, n.cause.shooter);
        if close {
            let again = state(e).shot > now;
            if again && t.is_some() {
                p = at;
            }
            if let Some(t) = t {
                annoy(e, w, t, if again { 35 } else { 10 }, true);
            }
        }
        state(e).shot = now + 100;
    } else if let Some(t) = known(w, e, n.cause.by) {
        annoy(e, w, t, 35, true);
    }
    if anger(e, w) < ANGRY {
        let top = worst(e, w);
        if n.cause.shooter.is_some() || top.is_none() || top == n.cause.by {
            look_into(e, w, p);
        }
    }
}

/// Runs even while it cannot think. Keeps its ears registered.
pub fn always(e: &mut Entity, w: &mut World) {
    if !std::mem::replace(&mut state(e).known, true) {
        if !w.ears.mobs.contains(&e.id) {
            w.ears.mobs.push(e.id);
        }
        if state(e).dig == 0 {
            state(e).dig = w.env.game_time + 1200;
        }
    }
    if w.env.game_time % 200 == 0 {
        let gone: Vec<i32> = w.ears.mobs.iter().copied().filter(|i| *i != e.id && w.entities.get(*i).is_none()).collect();
        w.ears.mobs.retain(|i| !gone.contains(i));
    }
    if let Some(n) = sculk::arrives(e, w)
        && !e.is_dead()
    {
        hear(e, w, n);
    }
    if e.has_bit(bit::STAYS) || e.name.is_some() {
        stay(e, w.env.game_time);
    }
}

fn close_to(a: V3, b: V3, wide: f64, high: f64) -> bool {
    flat2(sub(a, b)) < wide * wide && (a[1] - b[1]).abs() < high
}

impl Turn<'_> {
    /// Everything a warden does by itself.
    pub(super) fn warden(&mut self) {
        let now = self.w.env.game_time;
        if (self.e.ticks + self.e.id) % 120 == 0 {
            sculk::darken(self.w, self.e.pos, 20.0, Some(self.e));
        }
        if self.e.ticks % 20 == 0 {
            let w = &*self.w;
            let all = mob::of(self.e).and_then(|m| m.warden.as_ref()).into_iter().flat_map(|x| &x.suspects);
            let friends: Vec<u128> = all.map(|s| s.0).filter(|u| w.entities.by_uuid(*u).and_then(|i| w.entities.get(i)).is_some_and(|t| w.allied(self.e, t))).collect();
            let x = state(self.e);
            // Whoever is not loaded calms down all the same.
            x.suspects.retain_mut(|(u, n)| {
                *n -= 1;
                *n > 0 && !friends.contains(u) && w.entities.by_uuid(*u).and_then(|i| w.entities.get(i)).is_none_or(minds)
            });
            let n = anger(self.e, self.w);
            state(self.e).shown = n;
            self.smell();
        }
        if state(self.e).place.is_some_and(|p| p.1 <= now) {
            state(self.e).place = None;
        }
        let roar = state(self.e).roar;
        if roar.is_some_and(|t| self.w.entities.get(t).is_none_or(|t| !hunts(self.w, self.e, t))) {
            state(self.e).roar = None;
        }
        let (phase, at) = (state(self.e).phase, state(self.e).at);
        state(self.e).at += 1;
        match phase {
            Phase::Emerge => {
                self.c.halt();
                if at == 0 {
                    self.e.sound(self.w, sound::ENTITY_WARDEN_EMERGE, 5.0, 1.0);
                }
                if at >= EMERGE {
                    take(self.e, Phase::Free);
                }
                return;
            }
            Phase::Dig => {
                self.c.halt();
                if at >= DIG {
                    self.e.removed = true;
                }
                return;
            }
            Phase::Roar => return self.roar(at, now),
            Phase::Sniff => {
                self.face_place(roar);
                if self.find_foe() {
                    state(self.e).phase = Phase::Free;
                } else if self.c.idle() {
                    if at == 0 {
                        self.e.sound(self.w, sound::ENTITY_WARDEN_SNIFF, 5.0, 1.0);
                    }
                    if at >= SNIFF {
                        take(self.e, Phase::Free);
                        self.sniffed();
                    }
                }
                return;
            }
            Phase::Free => {}
        }
        if self.e.pose == Pose::Sniffing {
            self.e.set_pose(Pose::Standing);
        }
        let target = self.e.m().target;
        if target.is_none() && state(self.e).roar.is_none() && state(self.e).dig <= now {
            if self.c.idle() {
                if self.e.vehicle.is_some() {
                    let e = &mut *self.e;
                    self.w.dismount(e);
                }
                if self.e.on_ground {
                    take(self.e, Phase::Dig);
                    self.e.sound(self.w, sound::ENTITY_WARDEN_DIG, 5.0, 1.0);
                } else if self.e.in_water() || self.e.lava.height > 0.0 {
                    self.e.sound(self.w, sound::ENTITY_WARDEN_AGITATED, 5.0, 1.0);
                    self.e.removed = true;
                }
            }
            return;
        }
        if let Some(t) = target {
            return self.warden_fight(t, now);
        }
        state(self.e).booming = 0;
        if state(self.e).roar.is_some() || self.find_foe() {
            take(self.e, Phase::Roar);
            return self.roar(0, now);
        }
        self.face_place(None);
        if let Some((p, _)) = state(self.e).place {
            let here = self.e.block();
            let d = [p.x - here.x, p.y - here.y, p.z - here.z];
            if d.iter().map(|v| v * v).sum::<i32>() >= 4 && (self.c.idle() || state(self.e).path == 0) {
                state(self.e).path = 1;
                let mut near = || self.e.rng.next_int_bounded(3) - 1;
                let to = p.add(near(), 0, near());
                self.set_out(to, 2, 0.7);
            }
            return;
        }
        if state(self.e).sniff <= now && state(self.e).near.is_some() {
            let wait = 100 + self.w.random(101) as i64;
            state(self.e).sniff = now + wait;
            self.c.halt();
            take(self.e, Phase::Sniff);
            return;
        }
        if self.c.idle() && state(self.e).rest <= now {
            if self.w.random(3) < 2 {
                if let Some(to) = somewhere(self.e, self.w, 10, 7, true, None) {
                    self.c.to(self.e, self.w, to, 0.5);
                }
            } else {
                let wait = 30 + self.w.random(31) as i64;
                state(self.e).rest = now + wait;
            }
        }
    }

    /// The nearest player, or else the nearest creature.
    fn smell(&mut self) {
        let e = &*self.e;
        let far = e.attr(attr::FOLLOW_RANGE);
        let area = crate::geo::grow(e.aabb(), far);
        let mut best: Option<((bool, f64), i32)> = None;
        self.w.entities.visit(&area, |t| {
            if t.id != e.id && hunts(self.w, e, t) {
                let key = (t.player().is_none(), dist2(t.pos, e.pos));
                if best.is_none_or(|b| key < b.0) {
                    best = Some((key, t.id));
                }
            }
            false
        });
        state(self.e).near = best.map(|b| b.1);
    }

    fn find_foe(&mut self) -> bool {
        if anger(self.e, self.w) < ANGRY {
            return false;
        }
        let t = worst(self.e, self.w);
        state(self.e).roar = t;
        t.is_some()
    }

    fn face_place(&mut self, t: Option<i32>) {
        let at = t.and_then(|t| self.w.entities.get(t)).map(|t| t.block().center());
        if let Some(at) = at.or_else(|| state(self.e).place.map(|p| p.0.center())) {
            self.c.look_with(at, 10.0, 40.0);
        }
    }

    fn roar(&mut self, at: i32, now: i64) {
        let t = state(self.e).roar;
        self.c.halt();
        self.face_place(t);
        if at == 0
            && let Some(u) = known(self.w, self.e, t)
        {
            annoy(self.e, self.w, u, 20, false);
        }
        if at == 25 {
            self.e.sound(self.w, sound::ENTITY_WARDEN_ROAR, 3.0, 1.0);
        }
        if at >= ROAR || t.is_none() {
            take(self.e, Phase::Free);
            if let Some(t) = t {
                attack(self.e, now, t);
            }
        }
    }

    fn sniffed(&mut self) {
        let Some(t) = state(self.e).near else { return };
        let Some((at, p)) = self.w.entities.get(t).filter(|t| hunts(self.w, self.e, t)).map(|t| (t.pos, t.block())) else { return };
        if close_to(at, self.e.pos, 6.0, 20.0)
            && let Some(u) = known(self.w, self.e, Some(t))
        {
            annoy(self.e, self.w, u, 35, true);
        }
        if state(self.e).place.is_none() {
            look_into(self.e, self.w, p);
        }
    }

    fn warden_fight(&mut self, t: i32, now: i64) {
        stay(self.e, now);
        let fine = self.w.entities.get(t).is_some_and(minds);
        if !fine || anger(self.e, self.w) < ANGRY {
            if !fine && let Some(u) = self.w.entities.get(t).map(|t| t.uuid) {
                state(self.e).suspects.retain(|s| s.0 != u);
            }
            self.e.m().target = None;
            state(self.e).booming = 0;
            self.c.halt();
            return;
        }
        self.watch(t, 10.0, 40.0);
        let sees = self.c.sees(self.w, self.e, t);
        let reach = in_reach(self.w, self.e, t);
        if reach && sees {
            self.c.halt();
        } else {
            let x = state(self.e);
            x.path -= 1;
            if x.path <= 0 {
                x.path = 4;
                self.c.to_entity(self.e, self.w, t, 0, 1.2);
            }
        }
        let Some(at) = self.w.entities.get(t).map(|t| t.pos) else { return };
        let close = close_to(at, self.e.pos, 15.0, 20.0);
        let booming = state(self.e).booming;
        if booming > 0 {
            state(self.e).booming += 1;
            if booming == 35 && close {
                self.boom(t);
            }
            if booming > BOOM {
                let x = state(self.e);
                (x.booming, x.boom) = (0, now + 40);
            }
        } else if close && state(self.e).boom <= now {
            let x = state(self.e);
            (x.booming, x.hit) = (1, now + BOOM as i64);
            self.e.event(self.w, 62);
            self.e.sound(self.w, sound::ENTITY_WARDEN_SONIC_CHARGE, 3.0, 1.0);
        }
        if reach && sees && state(self.e).hit <= now {
            state(self.e).hit = now + 18;
            self.e.swing(self.w, false, true);
            self.e.event(self.w, 4);
            let pitch = self.e.spread() * 0.2 + 1.0;
            self.e.sound(self.w, sound::ENTITY_WARDEN_ATTACK_IMPACT, 10.0, pitch);
            state(self.e).boom = now + 40;
            strike(self.e, self.w, t);
        }
    }

    fn boom(&mut self, t: i32) {
        let from = add(self.e.pos, [0.0, 1.6f32 as f64, 0.0]);
        let Some(to) = self.w.entities.get(t).map(Entity::eyes) else { return };
        let d = sub(to, from);
        let way = unit(d);
        for i in 1..len(d).floor() as i32 + 7 {
            self.w.particles(particle::SONIC_BOOM, add(from, scale(way, i as f64)), 1, [0.0; 3], 0.0);
        }
        self.e.sound(self.w, sound::ENTITY_WARDEN_SONIC_BOOM, 3.0, 1.0);
        let by = Harm::from(damage::SONIC_BOOM, self.e);
        self.w.with_entity(t, |w, o| {
            if w.lending(self.e, |w| o.hurt(w, by, 10.0)) {
                let f = 1.0 - o.attr(attr::KNOCKBACK_RESISTANCE);
                o.push([way[0] * 2.5 * f, way[1] * 0.5 * f, way[2] * 2.5 * f]);
            }
        });
    }
}
