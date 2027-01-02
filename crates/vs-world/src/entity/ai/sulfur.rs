//! Sulfur cubes: slimes that swallow blocks and then behave like balls made of them.

use crate::entity::living::{Gear, Voice};
use crate::entity::mob;
use crate::entity::{Entity, Foe, Harm, tnt};
use crate::geo::{add, flat2, len, len2, scale, sub, unit};
use crate::item::Stack;
use crate::world::World;
use std::sync::LazyLock;
use vs_data::ids::{DamageTag, ItemTag, attribute as attr, damage, entity, game_event, sound};
use vs_data::data;
use vs_math::mth;
use vs_math::random::RandomSource;

/// `SulfurCubeArchetype`: what a kind of block does to a cube.
pub struct Stuff {
    name: &'static str,
    /// Against being pushed, by blows as well as by explosions.
    pub resists: f64,
    pub bounce: f64,
    pub grip: f64,
    pub drag: f64,
    /// How far blows send it, along the ground and upwards.
    power: (f32, f32),
    hit: u16,
    pushed: u16,
    /// Pushes weaker than this make no sound, and then it is quiet for a while.
    loud: f32,
    pause: i32,
    floats: bool,
    pub explodes: bool,
    hot: bool,
    /// Freezes the water it slides over.
    pub cold: bool,
}

const FUSE: i32 = 120;

static STUFF: [Stuff; 13] = [
    Stuff {
        name: "bouncy",
        resists: -2.0,
        bounce: 0.8999999761581421,
        grip: -0.699999988079071,
        drag: -0.9900000002235174,
        power: (0.4125, 0.105),
        hit: sound::ENTITY_SULFUR_CUBE_BOUNCY_HIT,
        pushed: sound::ENTITY_SULFUR_CUBE_BOUNCY_PUSH,
        loud: 0.3,
        pause: 14,
        floats: true,
        explodes: false,
        hot: false,
        cold: false,
    },
    Stuff {
        name: "cold",
        resists: 0.5,
        bounce: 0.10000000149011612,
        grip: -0.9499999992549419,
        drag: -0.9900000002235174,
        power: (0.6625, 0.09),
        hit: sound::ENTITY_SULFUR_CUBE_FAST_SLIDING_HIT,
        pushed: sound::ENTITY_SULFUR_CUBE_FAST_SLIDING_PUSH,
        loud: 0.05,
        pause: 20,
        floats: false,
        explodes: false,
        hot: false,
        cold: true,
    },
    Stuff {
        name: "explosive",
        resists: -1.0,
        bounce: 0.5,
        grip: -0.699999988079071,
        drag: -0.699999988079071,
        power: (0.4125, 0.09),
        hit: sound::ENTITY_SULFUR_CUBE_EXPLOSIVE_HIT,
        pushed: sound::ENTITY_SULFUR_CUBE_EXPLOSIVE_PUSH,
        loud: 0.1,
        pause: 14,
        floats: true,
        explodes: true,
        hot: false,
        cold: false,
    },
    Stuff {
        name: "fast_flat",
        resists: -1.0,
        bounce: 0.5,
        grip: -0.7999999970197678,
        drag: -0.9900000002235174,
        power: (0.9125, 0.09),
        hit: sound::ENTITY_SULFUR_CUBE_FAST_FLAT_HIT,
        pushed: sound::ENTITY_SULFUR_CUBE_FAST_FLAT_PUSH,
        loud: 0.03,
        pause: 18,
        floats: false,
        explodes: false,
        hot: false,
        cold: false,
    },
    Stuff {
        name: "fast_sliding",
        resists: 0.5,
        bounce: 0.10000000149011612,
        grip: -0.9499999992549419,
        drag: -0.9900000002235174,
        power: (0.6625, 0.09),
        hit: sound::ENTITY_SULFUR_CUBE_FAST_SLIDING_HIT,
        pushed: sound::ENTITY_SULFUR_CUBE_FAST_SLIDING_PUSH,
        loud: 0.05,
        pause: 20,
        floats: false,
        explodes: false,
        hot: false,
        cold: false,
    },
    Stuff {
        name: "high_resistance",
        resists: 0.699999988079071,
        bounce: 0.20000000298023224,
        grip: 0.0,
        drag: -0.9900000002235174,
        power: (0.4125, 0.09),
        hit: sound::ENTITY_SULFUR_CUBE_HIGH_RESISTANCE_HIT,
        pushed: sound::ENTITY_SULFUR_CUBE_HIGH_RESISTANCE_PUSH,
        loud: 0.03,
        pause: 14,
        floats: false,
        explodes: false,
        hot: false,
        cold: false,
    },
    Stuff {
        name: "hot",
        resists: -1.0,
        bounce: 0.5,
        grip: -0.699999988079071,
        drag: -0.8999999985098839,
        power: (0.4125, 0.09),
        hit: sound::ENTITY_SULFUR_CUBE_HOT_HIT,
        pushed: sound::ENTITY_SULFUR_CUBE_HOT_PUSH,
        loud: 0.2,
        pause: 14,
        floats: true,
        explodes: false,
        hot: true,
        cold: false,
    },
    Stuff {
        name: "light",
        resists: -1.0,
        bounce: 1.0,
        grip: -0.699999988079071,
        drag: 0.7999999523162842,
        power: (0.4125, 0.18),
        hit: sound::ENTITY_SULFUR_CUBE_LIGHT_HIT,
        pushed: sound::ENTITY_SULFUR_CUBE_LIGHT_PUSH,
        loud: 0.2,
        pause: 14,
        floats: true,
        explodes: false,
        hot: false,
        cold: false,
    },
    Stuff {
        name: "regular",
        resists: -1.0,
        bounce: 0.5,
        grip: -0.699999988079071,
        drag: -0.8999999985098839,
        power: (0.4125, 0.09),
        hit: sound::ENTITY_SULFUR_CUBE_REGULAR_HIT,
        pushed: sound::ENTITY_SULFUR_CUBE_REGULAR_PUSH,
        loud: 0.2,
        pause: 10,
        floats: true,
        explodes: false,
        hot: false,
        cold: false,
    },
    Stuff {
        name: "slow_bouncy",
        resists: 0.4000000059604645,
        bounce: 0.6000000238418579,
        grip: -0.699999988079071,
        drag: -0.9499999992549419,
        power: (0.4125, 0.24),
        hit: sound::ENTITY_SULFUR_CUBE_SLOW_BOUNCY_HIT,
        pushed: sound::ENTITY_SULFUR_CUBE_SLOW_BOUNCY_PUSH,
        loud: 0.05,
        pause: 10,
        floats: false,
        explodes: false,
        hot: false,
        cold: false,
    },
    Stuff {
        name: "slow_flat",
        resists: 0.5,
        bounce: 0.4000000059604645,
        grip: -0.5999999940395355,
        drag: -0.8999999985098839,
        power: (0.4125, 0.105),
        hit: sound::ENTITY_SULFUR_CUBE_SLOW_FLAT_HIT,
        pushed: sound::ENTITY_SULFUR_CUBE_SLOW_FLAT_PUSH,
        loud: 0.03,
        pause: 18,
        floats: false,
        explodes: false,
        hot: false,
        cold: false,
    },
    Stuff {
        name: "slow_sliding",
        resists: 0.800000011920929,
        bounce: 0.10000000149011612,
        grip: -0.9499999992549419,
        drag: -0.9900000002235174,
        power: (0.4125, 0.09),
        hit: sound::ENTITY_SULFUR_CUBE_SLOW_SLIDING_HIT,
        pushed: sound::ENTITY_SULFUR_CUBE_SLOW_SLIDING_PUSH,
        loud: 0.02,
        pause: 20,
        floats: false,
        explodes: false,
        hot: false,
        cold: false,
    },
    Stuff {
        name: "sticky",
        resists: -2.0,
        bounce: 0.0,
        grip: 1.0,
        drag: -0.9900000002235174,
        power: (0.4125, 0.09),
        hit: sound::ENTITY_SULFUR_CUBE_STICKY_HIT,
        pushed: sound::ENTITY_SULFUR_CUBE_STICKY_PUSH,
        loud: 0.05,
        pause: 10,
        floats: false,
        explodes: false,
        hot: false,
        cold: false,
    },
];

/// Looked up often, so every item has its answer ready.
static OF_ITEM: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut out = vec![u8::MAX; data().items.len()];
    for (n, s) in STUFF.iter().enumerate() {
        for i in data().tagged("item", &format!("sulfur_cube_archetype/{}", s.name)) {
            out[i as usize] = n as u8;
        }
    }
    out
});

pub fn stuff(e: &Entity) -> Option<&'static Stuff> {
    if e.kind != entity::SULFUR_CUBE {
        return None;
    }
    let s = e.gear(Gear::Body);
    if s.is_empty() { None } else { STUFF.get(OF_ITEM[s.item as usize] as usize) }
}

/// Whether this is a cube with a block inside.
#[inline]
pub fn full(e: &Entity) -> bool {
    e.kind == entity::SULFUR_CUBE && !e.gear(Gear::Body).is_empty()
}

pub fn edible(s: &Stack) -> bool {
    s.tag(ItemTag::SulfurCubeSwallowable)
}

pub fn primed(e: &Entity) -> bool {
    mob::of(e).is_some_and(|m| m.swell > 0)
}

fn may_explode(e: &Entity) -> bool {
    stuff(e).is_some_and(|s| s.explodes) && !e.is_dead() && !primed(e)
}

/// `primeTime`. `soon` is after another explosion.
pub fn prime(e: &mut Entity, w: &mut World, soon: bool) -> bool {
    if !may_explode(e) || !w.env.rules.tnt_explodes {
        return false;
    }
    let fuse = if soon { e.rng.next_int_bounded(FUSE / 4) + FUSE / 8 } else { FUSE };
    e.flags.invulnerable = true;
    let m = e.m();
    // Zero stands for a fuse that does not burn.
    (m.swell, m.swell_dir) = (fuse + 1, fuse + 1);
    e.sound(w, sound::ENTITY_TNT_PRIMED, 1.0, 1.0);
    w.notice_at(game_event::PRIME_FUSE, e.pos, e, None);
    true
}

/// The start of a tick. True if the cube is gone.
pub fn burn(e: &mut Entity, w: &mut World) -> bool {
    let Some(s) = stuff(e).filter(|s| s.explodes) else { return false };
    if primed(e) {
        e.m().swell -= 1;
        if e.m().swell == 1 {
            super::super::lead::release(e, w, true);
            if w.env.rules.tnt_explodes {
                let at = [e.pos[0], e.pos[1] + e.height as f64 * 0.0625, e.pos[2]];
                let breaks = w.env.rules.mob_griefing;
                let blast = tnt::Blast { at, power: 3.0, source: Some(e.id), side: Some(e.uuid), cause: Some(e.kind), owner: Some(e.id), foe: Some(Foe::of(e)), breaks, decay: w.env.rules.tnt_decay, ..Default::default() };
                w.lending(e, |w| w.explode(&blast));
                e.part(w);
            }
            e.removed = true;
            return true;
        }
    } else if s.explodes {
        let p = e.block();
        if w.has_signal(p) || crate::blocks::signal::own_power(w, p) > 0 {
            prime(e, w, false);
        }
    }
    false
}

/// `equipItem`: swallows a block, and spits out the one before.
pub fn swallow(e: &mut Entity, w: &mut World, s: &Stack) -> bool {
    if e.is_baby() || primed(e) || e.is_dead() || e.gear(Gear::Body).is(s.item) || !edible(s) {
        return false;
    }
    let old = e.gear_mut(Gear::Body).map(|g| std::mem::replace(g, s.with_count(1)));
    if let Some(old) = old.filter(|s| !s.is_empty()) {
        w.spawn_item([e.pos[0], e.pos[1] + e.height as f64, e.pos[2]], old);
    }
    changed(e);
    e.sound(w, sound::ENTITY_SULFUR_CUBE_ABSORB, 1.0, 1.0);
    true
}

/// After another block went in or out.
pub fn changed(e: &mut Entity) {
    e.m().drops[Gear::Body as usize] = 2.0;
    if let Some(l) = &mut e.living {
        l.stale = true;
        l.speed = 0.0;
        (l.jumping, l.input) = (false, [0.0; 3]);
    }
    e.m().brain.stop();
}

/// Shears take the block out.
pub fn emptied(e: &mut Entity, w: &mut World) -> Stack {
    let s = e.gear_mut(Gear::Body).map(Stack::take).unwrap_or(Stack::EMPTY);
    changed(e);
    w.spawn_item([e.pos[0], e.pos[1] + e.height as f64, e.pos[2]], s.clone());
    e.sound(w, sound::ENTITY_SULFUR_CUBE_EJECT, 1.0, 1.0);
    e.m().clock = 100;
    s
}

/// `pickUpItem`: empty cubes swallow blocks that lie around.
pub fn gather(e: &mut Entity, w: &mut World) {
    let m = e.m();
    m.clock = (m.clock - 1).max(0);
    m.temper = (m.temper - 1).max(0);
    if m.clock > 0 || full(e) || e.is_baby() || e.is_dead() || !w.env.rules.mob_griefing {
        return;
    }
    let near = w.entities.find(&crate::geo::inflate(e.aabb(), [1.0, 0.0, 1.0]), lies);
    let Some(id) = near.first().copied() else { return };
    let taken = w.with_entity(id, |_, o| match &mut o.body {
        crate::entity::Body::Item(i) => {
            let one = i.stack.split(1);
            o.removed = i.stack.is_empty();
            (one, i.thrower)
        }
        _ => (Stack::EMPTY, None),
    });
    let Some((s, from)) = taken.filter(|t| !t.0.is_empty()) else { return };
    if swallow(e, w, &s) {
        e.tell_all(w, crate::player::take_packet(id, e.id, 1));
        if let Some(p) = from.and_then(|u| w.entities.by_uuid(u)) {
            w.feat(p, crate::advance::Feat::Gave(crate::advance::Snap::of(e), s.item));
        }
    }
}

/// A block on the ground that a cube could swallow.
pub fn lies(o: &Entity) -> bool {
    matches!(&o.body, crate::entity::Body::Item(i) if i.delay == 0 && edible(&i.stack)) && !o.removed
}

/// Before anything else is done about damage. `Some` if that was all.
pub fn hurt(e: &mut Entity, w: &mut World, by: &Harm, amount: f32) -> Option<bool> {
    if !full(e) {
        return None;
    }
    let is = |t| data().damage_tag(t, by.kind);
    if may_explode(e) {
        let burning = |i| w.entities.get(i).is_some_and(|o| o.fire > 0 && matches!(o.kind, entity::ARROW | entity::SPECTRAL_ARROW | entity::TRIDENT));
        if is(DamageTag::IsFire) || by.direct.is_some_and(burning) {
            prime(e, w, false);
        } else if is(DamageTag::IsExplosion) {
            prime(e, w, true);
        }
    }
    if !is(DamageTag::SulfurCubeWithBlockImmuneTo) {
        return None;
    }
    if !is(DamageTag::NoKnockback) {
        e.default_knockback(w, by, amount);
    }
    Some(true)
}

fn turned(v: [f32; 2], angle: f32) -> [f32; 2] {
    let (cos, sin) = (mth::cos(angle as f64), mth::sin(angle as f64));
    [v[0] * cos - v[1] * sin, v[1] * cos + v[0] * sin]
}

/// `SulfurCube.knockback`: where a blow lands decides where the ball flies. `extra` pushes come from sprinting and enchantments.
pub fn kick(e: &mut Entity, w: &mut World, by: &Foe, push: f64, x: f64, z: f64, damage: f32, extra: bool) {
    let Some(s) = stuff(e) else { return };
    let (h0, v0) = s.power;
    let look = unit(by.look);
    let mid = [e.pos[0], e.pos[1] + e.height as f64 * 0.5, e.pos[2]];
    let to = unit(sub(mid, by.eyes));
    let off = mth::atan2(look[0] * to[2] - look[2] * to[0], look[0] * to[0] + look[2] * to[2]) as f32;
    let dir = turned([x as f32, z as f32], off * 1.6);
    // Blows from below lift it.
    let half = (0.5 * e.height) as f64;
    let top = unit(sub(add(mid, [0.0, half, 0.0]), by.eyes))[1];
    let low = unit(sub(add(mid, [0.0, -half, 0.0]), by.eyes))[1];
    let t = (look[1] - top) / (low - top);
    let at = (if t < 0.0 { -1.0 } else if t > 1.0 { 1.0 } else { -1.0 + t * 2.0 }) as f32;
    let part = at * 0.5;
    let (h, v) = (h0 * (1.0 - part), v0 * (1.0 + part));
    // So does standing below it.
    let d = sub(e.pos, by.feet);
    let slope = mth::atan2(-d[1], flat2(d).sqrt()) as f32;
    let mut p = turned([h, v], -slope * 0.8);
    let most = (if h0 > 0.0 { p[0].abs() / h0 } else { 0.0 }).max(if v0 > 0.0 { p[1].abs() / v0 } else { 0.0 });
    if most > 1.0 {
        p = p.map(|c| c * (1.0 / most));
    }
    let force = damage.sqrt() * if extra { push as f32 * 0.25 } else { 1.0 } * (1.0 - e.attr(attr::KNOCKBACK_RESISTANCE)) as f32;
    let flat = (p[0] * force * 0.4).clamp(-128.0, 128.0);
    let up = (p[1] * force).clamp(-128.0, 128.0);
    let way = scale(unit([dir[0] as f64, 0.0, dir[1] as f64]), flat as f64);
    e.vel = [e.vel[0] - way[0], e.vel[1] + up as f64 * 1.2, e.vel[2] - way[2]];
    e.needs_sync = true;
    e.sound(w, s.hit, 1.0, 1.0);
}

/// `playerPush`: walking into a full cube rolls it along.
pub fn pushed(e: &mut Entity, w: &mut World, by: &mut Entity) {
    let Some(s) = stuff(e) else { return };
    let rides = by.vehicle.and_then(|v| w.entities.get(v)).map(|v| (v.pos, v.height, len(sub(v.pos, v.old))));
    let (pos, height, speed) = rides.unwrap_or_else(|| (by.pos, by.height, len(by.p().known_move)));
    let d = sub(e.pos, pos);
    let top = e.pos[1] + e.height as f64;
    if flat2(d).sqrt() >= 1.3f32 as f64 || pos[1] > top || pos[1] + height as f64 <= e.pos[1] {
        return;
    }
    let ease = (1.0 - e.attr(attr::KNOCKBACK_RESISTANCE)).max(0.0);
    let way = scale(unit([d[0], 0.0, d[2]]), ease);
    let speed = (speed * 2.0 * if rides.is_some() { 0.16f32 } else { 0.3 } as f64).clamp(0.0, 0.5);
    let push = scale([way[0], if e.on_ground { ease * 0.3f32 as f64 } else { 0.0 }, way[2]], speed);
    e.needs_sync = true;
    if len2(push) > (s.loud * s.loud) as f64 && e.m().temper <= 0 {
        e.m().temper = s.pause;
        e.sound(w, s.pushed, 1.0, 1.0);
    }
    e.vel = add(e.vel, push);
    burns(e, w, by);
}

/// `applyContactDamage`.
pub fn burns(e: &Entity, w: &mut World, who: &mut Entity) {
    if !stuff(e).is_some_and(|s| s.hot) {
        return;
    }
    let by = if who.player().is_some() { Harm::from(damage::SULFUR_CUBE_HOT, e) } else { Harm::plain(damage::SULFUR_CUBE_HOT) };
    who.hurt(w, by, 1.0);
}

/// A full cube does not think. It lies still, along the grid.
pub fn rest(e: &mut Entity) {
    let off = (e.yaw + 45.0).rem_euclid(90.0) - 45.0;
    e.yaw -= off;
    e.head = e.yaw;
    if let Some(l) = &mut e.living {
        l.body_yaw = e.yaw;
        l.speed = 0.0;
        (l.jumping, l.input) = (false, [0.0; 3]);
    }
}

/// Light blocks swim.
pub fn buoy(e: &mut Entity) {
    if !stuff(e).is_some_and(|s| s.floats) {
        return;
    }
    let deep = if e.in_water() { e.water.height } else { e.lava.height };
    let over = deep - e.height as f64 * 0.2 + (0.2 * mth::sin((e.ticks as f32 * 0.4) as f64)) as f64;
    if over > 0.0 {
        e.vel[1] += over.min(1.0) * 0.04f32 as f64;
    }
}

// ---- all cubes ----

pub fn is_cube(kind: u16) -> bool {
    matches!(kind, entity::SLIME | entity::MAGMA_CUBE | entity::SULFUR_CUBE)
}

/// Sounds of slimes and their kin depend on their size.
pub fn voice(e: &Entity, v: Voice) -> u16 {
    let tiny = mob::of(e).map_or(1, |m| m.size) <= 1;
    let pick = |small: u16, big: u16| if tiny { small } else { big };
    let dies = matches!(v, Voice::Death);
    match (e.kind, dies) {
        (entity::SLIME, true) => pick(sound::ENTITY_SLIME_DEATH_SMALL, sound::ENTITY_SLIME_DEATH),
        (entity::SLIME, _) => pick(sound::ENTITY_SLIME_HURT_SMALL, sound::ENTITY_SLIME_HURT),
        (entity::MAGMA_CUBE, true) => pick(sound::ENTITY_MAGMA_CUBE_DEATH_SMALL, sound::ENTITY_MAGMA_CUBE_DEATH),
        (entity::MAGMA_CUBE, _) => pick(sound::ENTITY_MAGMA_CUBE_HURT_SMALL, sound::ENTITY_MAGMA_CUBE_HURT),
        (_, true) => pick(sound::ENTITY_SMALL_SULFUR_CUBE_DEATH, sound::ENTITY_SULFUR_CUBE_DEATH),
        _ => pick(sound::ENTITY_SMALL_SULFUR_CUBE_HURT, sound::ENTITY_SULFUR_CUBE_HURT),
    }
}

pub fn volume(e: &Entity) -> f32 {
    0.4 * mob::of(e).map_or(1, |m| m.size) as f32
}

/// The sound of a hop.
pub fn hops(e: &mut Entity, w: &mut World) {
    let tiny = e.m().size <= 1;
    let snd = match e.kind {
        entity::SLIME if tiny => sound::ENTITY_SLIME_JUMP_SMALL,
        entity::SLIME => sound::ENTITY_SLIME_JUMP,
        entity::MAGMA_CUBE => sound::ENTITY_MAGMA_CUBE_JUMP,
        _ if tiny => sound::ENTITY_SMALL_SULFUR_CUBE_JUMP,
        _ => sound::ENTITY_SULFUR_CUBE_JUMP,
    };
    let pitch = (e.spread() * 0.2 + 1.0) * if tiny { 1.4 } else { 0.8 };
    e.sound(w, snd, volume(e), pitch);
}

/// The sound of a landing. The clients add the particles.
pub fn lands(e: &mut Entity, w: &mut World) {
    let tiny = e.m().size <= 1;
    let snd = match e.kind {
        entity::SLIME if tiny => sound::ENTITY_SLIME_SQUISH_SMALL,
        entity::SLIME => sound::ENTITY_SLIME_SQUISH,
        entity::MAGMA_CUBE if tiny => sound::ENTITY_MAGMA_CUBE_SQUISH_SMALL,
        entity::MAGMA_CUBE => sound::ENTITY_MAGMA_CUBE_SQUISH,
        _ if tiny => sound::ENTITY_SMALL_SULFUR_CUBE_SQUISH,
        _ if full(e) => sound::ENTITY_SULFUR_CUBE_BOUNCE,
        _ => sound::ENTITY_SULFUR_CUBE_SQUISH,
    };
    let pitch = (e.spread() * 0.2 + 1.0) / 0.8;
    e.sound(w, snd, volume(e), pitch);
}
