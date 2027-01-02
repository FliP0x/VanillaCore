//! Falling sand, anvils and stalactites.

use super::physics::{Aim, Mover, Mover3};
use super::{Body, Entity, Harm};
use crate::block_entity::Data;
use crate::blocks::falling::{concrete, is_free, touches_water};
use crate::geo::{center, len2, scale};
use crate::item::Stack;
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::world::World;
use vs_data::ids::{BlockTag as T, Kind, Prop, block, damage, entity, play_out};
use vs_data::{State, default_state};
use vs_math::random::RandomSource;
use vs_net::Writer;

#[derive(Default)]
pub struct Falling {
    pub state: State,
    pub time: i32,
    pub drops: bool,
    /// Vanishes on landing, like an anvil that broke.
    pub breaks: bool,
    /// Damage per block fallen, and the most it can be.
    pub hurts: Option<(f32, i32)>,
    pub data: Option<Data>,
    pub start: BlockPos,
}

impl World {
    /// `FallingBlockEntity.fall`: turns the block into a falling entity.
    pub fn fall(&mut self, p: BlockPos, s: State) {
        let hurts = s.tag(T::Anvil).then_some((2.0, 40));
        let breaks = s.kind() == Kind::BrushableBlock;
        self.start_fall(p, s, hurts, breaks);
    }

    pub fn start_fall(&mut self, p: BlockPos, s: State, hurts: Option<(f32, i32)>, breaks: bool) {
        use crate::update::FluidBlock;
        self.set_all(p, s.fluid_block());
        let state = s.with_bool(Prop::Waterlogged, false);
        let body = Body::Falling(Falling { state, time: 0, drops: true, breaks, hurts, data: None, start: p });
        let e = Entity::new(self, entity::FALLING_BLOCK, [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5], body);
        self.add_entity(e);
    }
}

/// A block that falls because a command or a plugin says so.
pub fn loose(w: &mut World, at: crate::geo::V3, state: State, c: &vs_net::nbt::Compound) -> Entity {
    let on = |k: &str, or: bool| c.int(k).map_or(or, |n| n != 0);
    let hurts = on("HurtEntities", state.tag(T::Anvil)).then(|| (c.float("FallHurtAmount").unwrap_or(2.0) as f32, c.int("FallHurtMax").unwrap_or(40) as i32));
    let start = BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32);
    let body = Body::Falling(Falling { state, time: c.int("Time").unwrap_or(1) as i32, drops: on("DropItem", true), breaks: on("CancelDrop", false), hurts, data: None, start });
    let mut e = Entity::new(w, entity::FALLING_BLOCK, at, body);
    super::born::number(&mut e, w, c);
    e
}

fn is_powder(s: State) -> bool {
    s.kind() == Kind::ConcretePowderBlock
}

pub fn tick(e: &mut Entity, w: &mut World) {
    let Body::Falling(f) = &mut e.body else { return };
    if f.state.is_air() {
        e.removed = true;
        return;
    }
    f.time += 1;
    let time = f.time;
    e.fall_faster();
    e.travel(w, Mover::Own, e.vel);
    e.touch_blocks(w);
    if !e.removed && (e.passage.is_some() || e.portal_wait > 0) && e.handle_portal(w) {
        e.leave_a_copy(w);
    }
    if !e.removed {
        let Body::Falling(f) = &e.body else { return };
        let powder = is_powder(f.state);
        let mut p = e.block();
        let mut soaked = powder && w.get(p).is_water();
        if powder && len2(e.vel) > 1.0 {
            let hit = w.trace(e.old, e.pos, Aim::SolidOrSource, Mover3::of(e));
            if let Some(h) = hit.filter(|h| w.get(h.block).is_water()) {
                (p, soaked) = (h.block, true);
            }
        }
        if !e.on_ground && !soaked {
            if time > 100 && (p.y <= w.low() || p.y > w.high() - 1) || time > 600 {
                drop_as_item(e, w);
                e.removed = true;
            }
        } else {
            e.vel = [e.vel[0] * 0.7, e.vel[1] * -0.5, e.vel[2] * 0.7];
            let here = w.get(p);
            if !here.is(block::MOVING_PISTON) {
                land(e, w, p, here, soaked);
            }
        }
    }
    e.vel = scale(e.vel, e.air_drag() as f64);
    e.sent.precise = e.hit_wall || e.hit_y;
}

fn drop_as_item(e: &mut Entity, w: &mut World) {
    let Body::Falling(f) = &e.body else { return };
    if f.drops && w.env.rules.entity_drops {
        let item = Stack::new(f.state.block_info().item, 1);
        w.let_fall(e, e.pos, item);
    }
}

fn land(e: &mut Entity, w: &mut World, p: BlockPos, here: State, soaked: bool) {
    let Body::Falling(f) = &e.body else { return };
    let mut s = f.state;
    let powder = is_powder(s);
    e.removed = true;
    if f.breaks {
        broken(e, w, p);
        return;
    }
    let replaceable = here.replaceable() && !(here.is(s.block()) && s.kind() == Kind::SnowLayerBlock);
    let goes_on = is_free(w.get(p.rel(Dir::Down))) && (!powder || !soaked);
    if replaceable && !goes_on && w.can_survive(s, p) {
        if s.get(Prop::Waterlogged).is_some() && here.is_water_source() {
            s = s.with_bool(Prop::Waterlogged, true);
        }
        let (data, drops) = (f.data.clone(), f.drops);
        if w.may_change(e, p, s) && w.set_all(p, s) {
            let mut show = Writer::packet(play_out::BLOCK_UPDATE);
            show.pos(p.x, p.y, p.z).varint(w.get(p).0 as i32);
            e.tell(w, show);
            if s.tag(T::Anvil) {
                w.level_event(None, 1031, p, 0);
            }
            if powder && (here.is_water() || touches_water(w, p)) {
                w.set_all(p, concrete(s));
            }
            if let Some(d) = data
                && let Some(b) = w.block_entity(p)
            {
                b.data = d;
            }
            return;
        }
        // Someone else changed the block meanwhile.
        if !(drops && w.env.rules.entity_drops) {
            e.removed = false;
            return;
        }
    }
    if matches!(&e.body, Body::Falling(f) if f.drops) && w.env.rules.entity_drops {
        broken(e, w, p);
        drop_as_item(e, w);
    }
}

fn broken(e: &Entity, w: &mut World, p: BlockPos) {
    let Body::Falling(f) = &e.body else { return };
    match f.state.kind() {
        Kind::AnvilBlock => w.level_event(None, 1029, p, 0),
        Kind::PointedDripstoneBlock => w.level_event(None, 1045, p, 0),
        Kind::SulfurSpikeBlock => w.level_event(None, 1052, p, 0),
        Kind::IcicleBlock => w.level_event(None, 1055, p, 0),
        Kind::BrushableBlock => {
            let at = block_at(center(&e.aabb()));
            w.level_event(None, 2001, at, f.state.0 as i32);
            w.notice_at(vs_data::ids::game_event::BLOCK_DESTROY, center(&e.aabb()), e, None);
        }
        _ => {}
    }
}

/// Hurts whoever is below.
pub fn hit(e: &mut Entity, w: &mut World, far: f64) -> bool {
    let Body::Falling(f) = &mut e.body else { return false };
    let Some((per_block, most)) = f.hurts else { return false };
    let far = (far - 1.0).ceil() as i32;
    if far < 0 {
        return false;
    }
    let kind = match f.state.kind() {
        Kind::AnvilBlock => damage::FALLING_ANVIL,
        Kind::PointedDripstoneBlock | Kind::SulfurSpikeBlock | Kind::IcicleBlock => damage::FALLING_STALACTITE,
        _ => damage::FALLING_BLOCK,
    };
    let amount = ((far as f32 * per_block).floor() as i32).min(most) as f32;
    let anvil = f.state.tag(T::Anvil);
    if anvil && amount > 0.0 && e.rng.next_float() < 0.05 + far as f32 * 0.05 {
        match worn_anvil(f.state) {
            Some(s) => f.state = s,
            None => f.breaks = true,
        }
    }
    let harm = Harm { kind, direct: Some(e.id), by: None, at: Some(e.pos), dir: None, foe: None };
    let below = w.entities.find(&e.aabb(), |o| o.info().is_living() && !o.is_dead() && o.can_be_hurt());
    for o in below {
        w.with_entity(o, |w, o| o.hurt(w, harm, amount));
    }
    false
}

/// An anvil after some wear, or nothing if it breaks.
pub fn worn_anvil(s: State) -> Option<State> {
    let b = match s.block() {
        block::ANVIL => block::CHIPPED_ANVIL,
        block::CHIPPED_ANVIL => block::DAMAGED_ANVIL,
        _ => return None,
    };
    Some(default_state(b).copy_from(s))
}

crate::saved!(Falling { state, time, drops, breaks, hurts, start });
