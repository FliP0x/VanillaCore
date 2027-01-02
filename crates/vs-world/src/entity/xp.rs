//! Experience orbs.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use super::physics::{Mover, Mover3};
use super::{Body, Entity};
use crate::geo::{V3, add, center, dist2, dot, grow, len2, scale, shifted, sub, unit};
use crate::world::World;
use vs_data::ids::entity;
use vs_math::random::RandomSource;

#[derive(Default)]
pub struct Orb {
    pub value: i32,
    /// How many orbs this one stands for.
    pub count: i32,
    pub age: i32,
    pub health: i32,
    target: Option<i32>,
}

fn part(amount: i32) -> i32 {
    [2477, 1237, 617, 307, 149, 73, 37, 17, 7, 3].into_iter().find(|s| amount >= *s).unwrap_or(1)
}

/// One orb that lies at a place.
pub fn orb(w: &mut World, at: V3, value: i32) -> Entity {
    Entity::new(w, entity::EXPERIENCE_ORB, at, Body::Xp(Orb { value, count: 1, age: 0, health: 5, target: None }))
}

impl World {
    /// `ExperienceOrb.award`.
    pub fn spawn_experience(&mut self, at: V3, amount: i32) {
        self.spawn_experience_towards(at, [0.0; 3], amount);
    }

    pub fn spawn_experience_towards(&mut self, at: V3, dir: V3, mut amount: i32) {
        if let Some((_, xp)) = &mut self.caught {
            *xp += amount.max(0);
            return;
        }
        while amount > 0 {
            let value = part(amount);
            amount -= value;
            let near = [at[0] - 0.5, at[1] - 0.5, at[2] - 0.5, at[0] + 0.5, at[1] + 0.5, at[2] + 0.5];
            let id = self.random(40);
            let twin = self.entities.find(&near, |e| (e.id - id) % 40 == 0 && matches!(&e.body, Body::Xp(o) if o.value == value));
            if let Some(Body::Xp(o)) = twin.first().and_then(|t| self.entities.get_mut(*t)).map(|e| &mut e.body) {
                o.count += 1;
                o.age = 0;
                continue;
            }
            let mut e = orb(self, at, value);
            e.yaw = e.rng.next_float() * 360.0;
            let mut r = || e.rng.next_double() * 0.2;
            let mut v = [(r() - 0.1) * 2.0, r() * 2.0, (r() - 0.1) * 2.0];
            if len2(dir) > 0.0 && dot(dir, v) < 0.0 {
                v = scale(v, -1.0);
            }
            e.vel = v;
            e.pos = add(at, scale(unit(dir), e.width as f64 * 0.5));
            self.add_entity(e);
        }
    }
}

pub fn tick(e: &mut Entity, w: &mut World) {
    e.base_tick(w);
    if e.removed {
        return;
    }
    let stuck = !w.is_free(&e.aabb(), Mover3::NOBODY, e.id);
    if e.water.eyes {
        let f = 0.99f32 as f64;
        e.vel = [e.vel[0] * f, (e.vel[1] + 5.0e-4f32 as f64).min(0.06f32 as f64), e.vel[2] * f];
    } else if !stuck {
        e.fall_faster();
    }
    if w.get(e.block()).is_lava() {
        // Clients roll the same numbers.
        let mut r = e.shared_random(w);
        let mut wide = || ((r.next_float() - r.next_float()) * 0.2) as f64;
        e.vel = [wide(), 0.2f32 as f64, wide()];
        e.needs_sync = true;
    }
    let (id, uuid, ticks, here) = (e.id, e.uuid, e.ticks, e.aabb());
    let Body::Xp(o) = &mut e.body else { return };
    if ticks % 20 == 1 {
        let same = |x: &Entity| x.id != id && (x.id - id) % 40 == 0 && matches!(&x.body, Body::Xp(p) if p.value == o.value);
        for twin in w.entities.find(&grow(here, 0.5), same) {
            if rare::on(Rare::Orbs) {
                let ev = Event { by: rare::who(w, Some(twin)), ..rare::some() };
                let me = vs_plugin::kit::Being { id: uuid, kind: "experience_orb".into(), name: String::new() };
                if w.rare(None, Rare::Orbs, Event { target: Some(me), ..ev }).is_none() {
                    continue;
                }
            }
            if let Some(Body::Xp(p)) = w.remove_entity(twin).map(|t| t.body) {
                o.count += p.count;
                o.age = o.age.min(p.age);
            }
        }
    }
    let fits = |p: &Entity| !p.is_spectator() && !p.is_dead();
    if !o.target.and_then(|t| w.entities.get(t)).is_some_and(|p| fits(p) && dist2(p.pos, e.pos) <= 64.0) {
        o.target = w.nearest_player(e.pos, 8.0).filter(|p| w.entities.get(*p).is_some_and(fits));
    }
    if let Some(p) = o.target.and_then(|t| w.entities.get(t)) {
        let d = sub([p.pos[0], p.pos[1] + p.eye as f64 / 2.0, p.pos[2]], e.pos);
        let power = 1.0 - len2(d).sqrt() / 8.0;
        e.vel = add(e.vel, scale(unit(d), power * power * 0.1));
    } else if stuck && !w.is_free(&shifted(here, e.vel), Mover3::NOBODY, id) {
        let mid = center(&here);
        e.squeeze_out(w, [e.pos[0], mid[1], e.pos[2]]);
        e.needs_sync = true;
    }
    let falling = e.vel[1];
    e.travel(w, Mover::Own, e.vel);
    e.touch_blocks(w);
    let mut f = e.air_drag();
    if e.on_ground {
        f *= w.get(e.ground_block(w, 0.999_999)).block_info().friction;
    }
    e.vel = scale(e.vel, f as f64);
    if e.landed && falling < -e.gravity() {
        e.vel[1] = -falling * 0.4;
    }
    let Body::Xp(o) = &mut e.body else { return };
    o.age += 1;
    e.removed |= o.age >= 6000;
}

crate::saved!(Orb { value, count, age, health });
