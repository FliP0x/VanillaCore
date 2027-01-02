//! Items lying around.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use super::physics::{Mover, Mover3};
use super::{Body, Entity, Harm};
use crate::geo::{V3, center, dist2, flat2, grow, inflate, mul};
use crate::item::Stack;
use crate::world::World;
use vs_data::ids::DamageTag;
use vs_data::data;

#[derive(Default)]
pub struct Item {
    pub stack: Stack,
    pub age: i32,
    pub delay: i32,
    pub health: i32,
    pub thrower: Option<u128>,
    /// The only one who may pick it up.
    pub owner: Option<u128>,
}

/// Picking up is not possible at all.
pub const NEVER: i32 = 32767;
/// Does not age.
pub const FOREVER: i32 = -32768;

impl Item {
    pub fn new(stack: Stack, delay: i32) -> Self {
        Self { stack, age: 0, delay, health: 5, thrower: None, owner: None }
    }

    fn mergeable(&self) -> bool {
        self.delay != NEVER && self.age != FOREVER && self.age < 6000 && self.stack.count < self.stack.max_stack()
    }
}

/// An item that lay still for a whole tick with nothing around it that matters. As long as neither it nor a block in the chunk
/// changes, the same will happen again, so there is no need to work it out.
#[derive(Clone, Copy, Debug)]
pub struct Rest {
    pos: V3,
    /// `Chunk::version`.
    version: u32,
    /// The speed before and after falling on the floor.
    speed: (V3, V3),
}

impl Rest {
    /// Called after a tick with a fall that ended where it began.
    fn of(e: &Entity, w: &World, before: V3) -> Option<Self> {
        if !e.still(w) || e.vel[0] != 0.0 || e.vel[2] != 0.0 || before[0] != 0.0 || before[2] != 0.0 {
            return None;
        }
        let b = grow(e.aabb(), 1.0e-3);
        // Everything an item looks at has to be in its own chunk.
        let c = e.chunk();
        let inside = [(b[0], b[2]), (b[3], b[5])].iter().all(|(x, z)| (x.floor() as i32 >> 4, z.floor() as i32 >> 4) == (c.x, c.z));
        if !inside || e.fall != 0.0 || e.last_moves.len() != 1 || e.last_moves[0].0 != e.pos || e.last_moves[0].1 != e.pos {
            return None;
        }
        let floor = w.get(e.ground_block(w, 0.2));
        if w.any_block(&b, super::inside::reacts) || super::inside::minds_steps(floor) {
            return None;
        }
        Some(Self { pos: e.pos, version: w.chunks.get(&c)?.version, speed: (before, e.vel) })
    }
}

impl Entity {
    /// What has to be so at the start and at the end of a tick at rest.
    fn still(&self, w: &World) -> bool {
        let dry = |d: &super::Depth| d.height == 0.0 && !d.eyes;
        self.on_ground && !self.removed && !self.no_physics && self.fire == 0 && self.passage.is_none() && self.portal_wait <= 0 && self.stuck == [0.0; 3] && self.moves.is_empty()
            && dry(&self.water) && dry(&self.lava) && !self.was_in_water && !self.first_tick && !self.in_powder_snow
            && self.vehicle.is_none() && self.riders.is_empty() && w.moving_blocks == 0
    }

    /// A tick of an item that lies still. Returns false if it has to be worked out after all.
    fn keep_still(&mut self, w: &mut World) -> bool {
        let Some(r) = self.rest else { return false };
        let falls = self.ticks.wrapping_add(self.id) % 4 == 0;
        let same = r.pos == self.pos && self.still(w) && self.vel[0] == 0.0 && self.vel[2] == 0.0 && (!falls || self.vel == r.speed.0)
            && w.chunks.get(&self.chunk()).is_some_and(|c| c.version == r.version);
        // Boats and the like are not blocks.
        if !same || w.thorough() || !w.entities.without_solid(&grow(self.aabb(), 0.5)) {
            self.rest = None;
            return false;
        }
        self.boarding = (self.boarding - 1).max(0);
        self.was_in_powder_snow = false;
        self.touched_water = false;
        self.quiet_fire -= 1;
        self.old = self.pos;
        let before = self.vel;
        self.fall_faster();
        if falls {
            self.vel = r.speed.1;
        }
        if self.ticks % 40 == 0 {
            merge_around(self, w);
        }
        self.needs_sync |= dist2(self.vel, before) > 0.01;
        self.grow_old(w);
        true
    }

    fn grow_old(&mut self, w: &mut World) {
        let Body::Item(i) = &mut self.body else { return };
        if i.age != FOREVER {
            i.age += 1;
        }
        if i.age >= 6000 {
            // Plugins that keep it are asked again after a while, as in Paper.
            if !w.rare_ok(Some(&mut *self), Rare::Despawn, |_, e| e.map_or_else(rare::some, rare::about)) {
                let Body::Item(i) = &mut self.body else { return };
                i.age = 0;
                return;
            }
            self.removed = true;
        }
    }
}

pub fn tick(e: &mut Entity, w: &mut World) {
    let Body::Item(i) = &mut e.body else { return };
    if i.stack.is_empty() {
        e.removed = true;
        return;
    }
    if i.delay > 0 && i.delay != NEVER {
        i.delay -= 1;
    }
    if e.keep_still(w) {
        return;
    }
    e.base_tick(w);
    if e.removed {
        return;
    }
    e.old = e.pos;
    let before = e.vel;
    let slow = 0.1f32 as f64;
    if e.water.height > slow || e.lava.height > slow && e.water.height <= 0.0 {
        let f = if e.water.height > slow { 0.99f32 } else { 0.95f32 } as f64;
        e.vel[0] *= f;
        e.vel[2] *= f;
        if e.vel[1] < 0.06f32 as f64 {
            e.vel[1] += 5.0e-4f32 as f64;
        }
    } else {
        e.fall_faster();
    }
    // An item at rest skips most of its movement, so its surroundings are only looked at when it moves.
    let b = e.aabb();
    e.no_physics = !w.is_free(&grow(b, -1e-7), Mover3::of(e), e.id);
    if e.no_physics {
        let mid = center(&b);
        e.squeeze_out(w, [e.pos[0], mid[1], e.pos[2]]);
    }
    let mut fell = false;
    if e.on_ground && flat2(e.vel) <= 1.0e-5f32 as f64 && e.ticks.wrapping_add(e.id) % 4 != 0 {
        e.touch_blocks_again(w);
    } else {
        fell = true;
        e.travel(w, Mover::Own, e.vel);
        e.touch_blocks(w);
        let air = e.air_drag();
        let ground = if e.on_ground { air * w.get(e.ground_block(w, 0.999_999)).block_info().friction } else { air };
        e.vel = mul(e.vel, [ground as f64, air as f64, ground as f64]);
        if e.on_ground && e.vel[1] < 0.0 {
            e.vel[1] *= -0.5;
        }
    }
    let moved = (0..3).any(|a| e.old[a].floor() != e.pos[a].floor());
    if e.ticks % if moved { 2 } else { 40 } == 0 && !e.removed {
        merge_around(e, w);
    }
    e.needs_sync |= e.update_fluids(w);
    e.needs_sync |= dist2(e.vel, before) > 0.01;
    e.grow_old(w);
    if fell && e.pos == e.old {
        e.rest = Rest::of(e, w, before);
    }
}

/// Joins piles of the same item lying next to each other.
fn merge_around(e: &mut Entity, w: &mut World) {
    let id = e.id;
    let near = inflate(e.aabb(), [0.5, 0.0, 0.5]);
    let Body::Item(i) = &mut e.body else { return };
    if !i.mergeable() {
        return;
    }
    let others = w.entities.find(&near, |o| o.id != id && !o.removed && matches!(&o.body, Body::Item(o) if o.mergeable()));
    for o in others {
        if rare::on(Rare::Merge) {
            let fits = |a: &Item, b: &Item| a.mergeable() && b.mergeable() && a.owner == b.owner && a.stack.same(&b.stack) && a.stack.count + b.stack.count <= a.stack.max_stack();
            let (Body::Item(a), Some(Body::Item(b))) = (&e.body, w.entities.get(o).map(|o| &o.body)) else { continue };
            if !fits(a, b) {
                continue;
            }
            // The bigger heap stays.
            let ev = if b.stack.count < a.stack.count { Event { by: Some(crate::plugins::being(e)), target: rare::who(w, Some(o)), ..rare::some() } } else { Event { by: rare::who(w, Some(o)), ..rare::about(e) } };
            if w.rare(Some(e), Rare::Merge, ev).is_none() {
                continue;
            }
        }
        let Body::Item(i) = &mut e.body else { return };
        if !i.mergeable() {
            return;
        }
        let Some(other) = w.entities.get_mut(o) else { continue };
        let Body::Item(j) = &mut other.body else { continue };
        if i.owner != j.owner || !i.stack.same(&j.stack) || i.stack.count + j.stack.count > j.stack.max_stack() {
            continue;
        }
        let (keep, gone) = if j.stack.count < i.stack.count { (&mut *i, &mut *j) } else { (&mut *j, &mut *i) };
        keep.stack.count += gone.stack.count;
        gone.stack = Stack::EMPTY;
        keep.delay = keep.delay.max(gone.delay);
        keep.age = keep.age.min(gone.age);
        if j.stack.is_empty() {
            w.remove_entity(o);
        } else {
            e.removed = true;
            return;
        }
    }
}

/// Whether an item survives this kind of damage, such as netherite in lava.
pub fn resists(s: &Stack, kind: u8) -> bool {
    let types = &s.info().components["minecraft:damage_resistant"]["types"];
    let Some(tag) = types.as_str() else { return false };
    match tag {
        "#minecraft:is_fire" => data().damage_tag(DamageTag::IsFire, kind),
        "#minecraft:is_explosion" => data().damage_tag(DamageTag::IsExplosion, kind),
        _ => false,
    }
}

pub fn hurt(e: &mut Entity, w: &mut World, by: Harm, amount: f32) -> bool {
    let from_mob = by.by_mob(w);
    if !w.env.rules.mob_griefing && from_mob {
        return false;
    }
    let at = e.pos;
    let Body::Item(i) = &mut e.body else { return false };
    if resists(&i.stack, by.kind) {
        return false;
    }
    e.sync_vel = true;
    w.notice_from(vs_data::ids::game_event::ENTITY_DAMAGE, at, by.by);
    i.health = (i.health as f32 - amount) as i32;
    if i.health <= 0 {
        // Containers spill what they held.
        let held = match i.stack.get(vs_data::ids::component::CONTAINER) {
            Some(crate::item::Value::Items(l)) => l.clone(),
            _ => crate::bundle::items(&i.stack).to_vec(),
        };
        e.removed = true;
        for s in held {
            w.spawn_item(at, s);
        }
    }
    true
}

impl Entity {
}

crate::saved!(Item { stack, age, delay, health, thrower, owner });
