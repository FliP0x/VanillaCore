//! Eyes of ender, which show the way to strongholds.

use super::{Body, Entity};
use crate::geo::V3;
use crate::item::Stack;
use crate::update::Source;
use crate::world::World;
use vs_data::ids::{block, entity, item, sound};
use vs_math::random::RandomSource;

pub struct Eye {
    target: V3,
    life: i32,
    stays: bool,
}

/// Throws an eye. Returns whether there is something to find.
pub fn throw(e: &mut Entity, w: &mut World) -> bool {
    let Some(all) = w.structures.clone() else { return false };
    let Some((p, _)) = all.locate(&all.named("#eye_of_ender_located"), e.block(), 100, false) else { return false };
    let at = [e.pos[0], e.pos[1] + e.height as f64 * 0.5, e.pos[2]];
    let (x, z) = (p.x as f64 - at[0], p.z as f64 - at[2]);
    let far = x.hypot(z);
    let target = if far > 12.0 { [at[0] + x / far * 12.0, at[1] + 8.0, at[2] + z / far * 12.0] } else { [p.x as f64, p.y as f64, p.z as f64] };
    let mut o = Entity::new(w, entity::EYE_OF_ENDER, at, Body::Eye(Eye { target, life: 0, stays: false }));
    let stays = o.rng.next_int_bounded(5) > 0;
    if let Body::Eye(b) = &mut o.body {
        b.stays = stays;
    }
    let from = o.pos;
    w.add_entity(o);
    w.notice_at(vs_data::ids::game_event::PROJECTILE_SHOOT, from, e, None);
    let pitch = 0.33 + w.rng.next_float() * 0.17;
    w.sound_at(None, e.pos, sound::ENTITY_ENDER_EYE_LAUNCH, Source::Neutral, 1.0, pitch);
    true
}

/// Whether a click goes to a portal frame instead.
pub fn is_frame(w: &World, p: crate::pos::BlockPos) -> bool {
    w.get(p).is(block::END_PORTAL_FRAME)
}

pub fn tick(e: &mut Entity, w: &mut World) {
    let Body::Eye(b) = &mut e.body else { return };
    b.life += 1;
    let (t, over, stays) = (b.target, b.life > 80, b.stays);
    let new = [e.pos[0] + e.vel[0], e.pos[1] + e.vel[1], e.pos[2] + e.vel[2]];
    let (x, z) = (t[0] - new[0], t[2] - new[2]);
    let far = x.hypot(z);
    let old = e.vel[0].hypot(e.vel[2]);
    let (mut speed, mut up) = (old + 0.0025 * (far - old), e.vel[1]);
    if far < 1.0 {
        speed *= 0.8;
        up *= 0.8;
    }
    let wish = if new[1] - e.vel[1] < t[1] { 1.0 } else { -1.0 };
    e.vel = [x * speed / far, up + (wish - up) * 0.015, z * speed / far];
    e.pos = new;
    if over {
        e.sound(w, sound::ENTITY_ENDER_EYE_DEATH, 1.0, 1.0);
        e.removed = true;
        if stays {
            w.drop_item(e.pos, [0.0; 3], Stack::new(item::ENDER_EYE, 1), 0);
        } else {
            w.level_event(None, 2003, e.block(), 0);
        }
    }
}
