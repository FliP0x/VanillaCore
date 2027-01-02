//! The jaws an evoker calls out of the ground.

use super::{Body, Entity, Harm};
use crate::geo::inflate;
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::world::World;
use vs_data::ids::{damage, entity};

#[derive(Debug)]
pub struct Fangs {
    wait: i32,
    left: i32,
    shown: bool,
    owner: i32,
}

/// Puts them on the highest floor between two heights.
#[allow(clippy::too_many_arguments)]
pub fn rise(w: &mut World, x: f64, z: f64, low: f64, high: f64, angle: f32, wait: i32, owner: i32) {
    let mut p: BlockPos = block_at([x, high, z]);
    loop {
        if w.get(p.rel(Dir::Down)).sturdy(Dir::Up.id(), vs_data::Support::Full) {
            break;
        }
        p = p.rel(Dir::Down);
        if p.y < low.floor() as i32 - 1 {
            return;
        }
    }
    let top = w.get(p).collision().iter().map(|b| b[4]).fold(0.0, f64::max);
    let mut e = Entity::new(w, entity::EVOKER_FANGS, [x, p.y as f64 + top, z], Body::Fangs(Fangs { wait, left: 22, shown: false, owner }));
    e.yaw = angle * (180.0 / std::f32::consts::PI);
    w.add_entity(e);
}

pub fn tick(e: &mut Entity, w: &mut World) {
    e.base_tick(w);
    let Body::Fangs(f) = &mut e.body else { return };
    f.wait -= 1;
    if f.wait >= 0 {
        return;
    }
    let (bites, tell) = (f.wait == -8, !std::mem::replace(&mut f.shown, true));
    f.left -= 1;
    let (over, owner) = (f.left < 0, f.owner);
    if bites {
        let by = w.entities.get(owner).map(|o| o.id);
        let harm = Harm { kind: if by.is_some() { damage::INDIRECT_MAGIC } else { damage::MAGIC }, direct: by.map(|_| e.id), by, at: by.map(|_| e.pos), dir: None, foe: None };
        let near = w.entities.find(&inflate(e.aabb(), [0.2, 0.0, 0.2]), |o| o.living.is_some() && !o.is_dead() && Some(o.id) != by && !by.and_then(|b| w.entities.get(b)).is_some_and(|b| w.allied(b, o)));
        for id in near {
            w.with_entity(id, |w, o| w.lending(e, |w| o.hurt(w, harm, 6.0)));
        }
    }
    if tell {
        e.event(w, 4);
    }
    e.removed |= over;
}
