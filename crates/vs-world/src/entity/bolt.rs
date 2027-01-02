//! Lightning.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use super::{Body, Entity, Harm};
use crate::advance::{Feat, Snap};
use crate::blocks::fire;
use crate::geo::V3;
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::world::World;
use vs_net::nbt::Compound;
use vs_data::ids::{Kind, Prop, damage, entity};
use vs_data::default_state;
use vs_math::random::RandomSource;

pub struct Bolt {
    life: i32,
    flashes: i32,
    /// Only for show: part of a skeleton trap.
    harmless: bool,
    /// Whose trident called it.
    by: Option<i32>,
    fires: i32,
    struck: Vec<i32>,
}

/// Below zero if plugins do not let it strike.
pub fn lightning(w: &mut World, at: V3, harmless: bool) -> i32 {
    if !w.rare_ok(None, Rare::Lightning, |w, _| Event { to: Some(rare::spot(w, at)), number: harmless as i32 as f64, screen: rare::why(), ..rare::some() }) {
        return -1;
    }
    let mut e = Entity::new(w, entity::LIGHTNING_BOLT, at, Body::Bolt(Bolt { life: 2, flashes: 1, harmless, by: None, fires: 0, struck: Vec::new() }));
    let flashes = e.rng.next_int_bounded(3) + 1;
    if let Body::Bolt(b) = &mut e.body {
        b.flashes = flashes;
    }
    w.add_entity(e)
}

/// Remembers who called a bolt down.
pub fn blame(w: &mut World, bolt: i32, who: Option<i32>) {
    if let Some(Body::Bolt(b)) = w.entities.get_mut(bolt).map(|e| &mut e.body) {
        b.by = who;
    }
}

/// What is told about it, and changed: the same words both ways.
pub fn describe(e: &Entity, c: &mut Compound) {
    if let Body::Bolt(b) = &e.body {
        c.set("life", b.life);
        c.set("flashes", b.flashes);
        c.set("effect", b.harmless);
    }
}

pub fn told(e: &mut Entity, c: &Compound) {
    let Body::Bolt(b) = &mut e.body else { return };
    c.int("life").into_iter().for_each(|n| b.life = n as i32);
    c.int("flashes").into_iter().for_each(|n| b.flashes = n as i32);
}

pub fn called_by(e: &mut Entity, who: Option<i32>) {
    if let Body::Bolt(b) = &mut e.body {
        b.by = who;
    }
}

pub fn caller(b: &Bolt) -> Option<i32> {
    b.by
}

/// Players far around notice when a bolt is over, and who stood by.
fn seen(e: &Entity, w: &mut World, b: &Bolt) {
    let [x, y, z] = e.pos;
    let near = w.entities.find(&[x - 15.0, y - 15.0, z - 15.0, x + 15.0, y + 21.0, z + 15.0], |o| o.alive() && !b.struck.contains(&o.id));
    let around: Vec<Snap> = near.into_iter().filter_map(|o| w.entities.get(o)).map(Snap::of).collect();
    let mut bolt = Snap::thing(e.kind, e.pos);
    bolt.fires = b.fires;
    for id in w.entities.players.clone() {
        if w.entities.get(id).is_some_and(|p| crate::geo::dist2(p.pos, e.pos) < 65536.0) {
            w.feat(id, Feat::Lightning { bolt, around: around.clone() });
        }
    }
}

pub fn tick(e: &mut Entity, w: &mut World) {
    let Body::Bolt(b) = &mut e.body else { return };
    let harmless = b.harmless;
    if b.life == 2 {
        w.notice_at(vs_data::ids::game_event::LIGHTNING_STRIKE, e.pos, e, None);
    }
    let Body::Bolt(b) = &mut e.body else { return };
    let mut fires = None;
    if b.life == 2 {
        if w.env.difficulty >= 2 {
            fires = Some(4);
        }
        strike(w, block_at([e.pos[0], e.pos[1] - 1e-6, e.pos[2]]));
    }
    b.life -= 1;
    if b.life < 0 {
        if b.flashes == 0 {
            let b = std::mem::replace(b, Bolt { life: -1, flashes: 0, harmless: true, by: None, fires: 0, struck: Vec::new() });
            e.removed = true;
            if w.env.achievements {
                seen(e, w, &b);
            }
            return;
        } else if b.life < -e.rng.next_int_bounded(10) {
            b.flashes -= 1;
            b.life = 1;
            fires = Some(0);
        }
    }
    let burns = b.life >= 0 && !harmless;
    if let Some(more) = fires.filter(|_| !harmless) {
        set_fires(e, w, more);
    }
    if burns {
        let [x, y, z] = e.pos;
        let all = w.entities.find(&[x - 3.0, y - 3.0, z - 3.0, x + 3.0, y + 9.0, z + 3.0], Entity::alive);
        if let Body::Bolt(b) = &mut e.body {
            if let Some(by) = b.by {
                let hit = all.iter().filter_map(|o| w.entities.get(*o)).map(Snap::of).collect();
                w.feat(by, Feat::Channeled(hit));
            }
            b.struck.extend(&all);
        }
        for id in all {
            w.with_entity(id, |w, o| hit(o, w, e));
        }
    }
}

/// `Entity.thunderHit`.
fn hit(o: &mut Entity, w: &mut World, bolt: &Entity) {
    if super::mob::of(o).is_some() && super::mob::struck(o, w) {
        return;
    }
    if o.kind == entity::CUSHION {
        super::vehicle::burnt_by_lightning(o, w);
        return;
    }
    o.fire += 1;
    if o.fire == 0 {
        o.kindle(w, 160, "lightning", None);
    }
    o.hurt(w, Harm { direct: Some(bolt.id), by: None, at: Some(bolt.pos), kind: damage::LIGHTNING_BOLT, dir: None, foe: None }, 5.0);
}

fn set_fires(e: &mut Entity, w: &mut World, more: i32) {
    let p = e.block();
    if !w.fire_may_spread(p) {
        return;
    }
    let mut lit = 0;
    let mut light = |w: &mut World, q: BlockPos| {
        if w.fire_proof(q) {
            return;
        }
        let f = fire::fire_for(w, q);
        if w.get(q).is_air() && w.can_survive(f, q) {
            w.set_all(q, f);
            lit += 1;
        }
    };
    light(w, p);
    for _ in 0..more {
        let mut near = || e.rng.next_int_bounded(3) - 1;
        let (x, y, z) = (near(), near(), near());
        light(w, p.add(x, y, z));
    }
    if let Body::Bolt(b) = &mut e.body {
        b.fires += lit;
    }
}

/// Powers a lightning rod and cleans copper.
fn strike(w: &mut World, p: BlockPos) {
    let s = w.get(p);
    if matches!(s.kind(), Kind::LightningRodBlock | Kind::WeatheringLightningRodBlock) {
        w.set_all(p, s.with_bool(Prop::Powered, true));
        crate::blocks::redstone::rod_update(w, s, p);
        w.schedule(p, s.block(), 8);
        w.level_event(None, 3002, p, Dir::from_id(s.val(Prop::Facing)).axis() as i32);
    }
    let s = w.get(p);
    let waxed = s.block_info().name.starts_with("waxed_");
    let rusts = crate::blocks::grow::rusty(s.kind());
    if !waxed && !rusts {
        return;
    }
    if rusts {
        let mut first = s;
        while let Some(b) = crate::blocks::grow::less_rusty(first) {
            first = default_state(b).copy_from(first);
        }
        w.set_all(p, first);
    }
    for _ in 0..w.random(3) + 3 {
        let mut at = p;
        for _ in 0..w.random(8) + 1 {
            let found = (0..10).find_map(|_| {
                let (x, y, z) = (w.random(3) - 1, w.random(3) - 1, w.random(3) - 1);
                let q = at.add(x, y, z);
                crate::blocks::grow::rusty(w.get(q).kind()).then_some(q)
            });
            let Some(q) = found else { break };
            let s = w.get(q);
            if let Some(b) = crate::blocks::grow::less_rusty(s) {
                w.set_all(q, default_state(b).copy_from(s));
            }
            w.level_event(None, 3002, q, -1);
            at = q;
        }
    }
}
