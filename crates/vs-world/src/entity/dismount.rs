//! Where somebody stands after getting off, and in which pose.

use super::physics::Mover3;
use super::vehicle::is_cart;
use super::{Body, Entity, Pose};
use crate::geo::{Aabb, V3, inflate};
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::world::World;
use vs_data::ids::{BlockTag, Kind, Prop, entity};
use vs_math::mth;

/// `getDismountPoses`.
fn poses(e: &Entity) -> &'static [Pose] {
    if e.player().is_some() { &[Pose::Standing, Pose::Crouching, Pose::Swimming] } else { &[Pose::Standing] }
}

/// Somebody who gets off `v`. `None` for things, which stay where they are.
pub fn spot(w: &World, rider: &mut Entity, v: &Entity) -> Option<V3> {
    rider.living.as_ref()?;
    if let Some(at) = crate::float::stand_up(w, rider, v) {
        return Some(at);
    }
    let gone = v.removed || w.get(v.block()).tag(BlockTag::Portals);
    let found = if gone { Some((unstuck(w, rider, v.pos[1]), None)) } else { around(w, rider, v) };
    let (at, pose) = found.unwrap_or_else(|| ([v.pos[0], v.aabb()[4], v.pos[2]], None));
    if let Some(p) = pose {
        rider.set_pose(p);
    }
    Some(at)
}

type Found = (V3, Option<Pose>);

fn around(w: &World, rider: &Entity, v: &Entity) -> Option<Found> {
    use entity::*;
    match &v.body {
        Body::Vehicle(_) if is_cart(v.kind) => cart(w, rider, v),
        Body::Vehicle(_) if !super::vehicle::is_hung(v) && v.kind != END_CRYSTAL => boat(w, rider, v),
        Body::Mob(m) => match v.kind {
            HORSE | DONKEY | MULE | SKELETON_HORSE | ZOMBIE_HORSE | CAMEL | CAMEL_HUSK | LLAMA | TRADER_LLAMA => horse(w, rider, v),
            STRIDER => strider(w, rider, v),
            HAPPY_GHAST => None,
            _ if m.is_animal() => animal(w, rider, v),
            _ => None,
        },
        _ => None,
    }
}

/// How high the block goes, from its bottom on; nothing for blocks without a shape.
fn top(w: &World, p: BlockPos, climbed: bool) -> Option<f64> {
    let s = w.get(p);
    let ladder = || s.tag(BlockTag::Climbable) || matches!(s.kind(), Kind::TrapDoorBlock | Kind::WeatheringCopperTrapDoorBlock) && s.on(Prop::Open);
    if climbed && ladder() {
        return None;
    }
    let mut parts = Vec::new();
    w.solid_parts(s, p, Mover3::NOBODY, &mut parts);
    parts.iter().map(|b| b[4] - p.y as f64).reduce(f64::max)
}

/// `getBlockFloorHeight`, if somebody can stand there.
fn floor(w: &World, p: BlockPos, climbed: bool) -> Option<f64> {
    let high = match top(w, p, climbed) {
        Some(y) => y,
        None => top(w, p.rel(Dir::Down), climbed).filter(|y| *y >= 1.0)? - 1.0,
    };
    (high < 1.0).then_some(high)
}

fn room(w: &World, rider: &Entity, at: V3, wide: f32, high: f32) -> bool {
    let r = (wide / 2.0) as f64;
    let space = [at[0] - r, at[1], at[2] - r, at[0] + r, at[1] + high as f64, at[2] + r];
    let mut free = w.env.border().has_box(&space);
    w.each_wall(&space, Mover3::of(rider).boundless(), |_, _| {
        free = false;
        false
    });
    free
}

fn fits(w: &World, rider: &Entity, at: V3, p: Pose) -> bool {
    let (wide, high, _) = rider.size(p);
    room(w, rider, at, wide, high)
}

fn middle(p: BlockPos, up: f64) -> V3 {
    [p.x as f64 + 0.5, p.y as f64 + up, p.z as f64 + 0.5]
}

/// `getCollisionHorizontalEscapeVector`: how far to go in a direction to stand clear of the vehicle.
fn clear_of(wide: f64, rider: f32, yaw: f32) -> [f64; 2] {
    let far = (wide + rider as f64 + 1e-5f32 as f64) / 2.0;
    let a = (yaw * (std::f64::consts::PI / 180.0) as f32) as f64;
    let (x, z) = (-mth::sin(a), mth::cos(a));
    let most = x.abs().max(z.abs()) as f64;
    [x as f64 * far / most, z as f64 * far / most]
}

/// The blocks around, in the order in which they are tried.
fn ring(p: BlockPos, d: Dir) -> [BlockPos; 8] {
    let (right, back) = (d.clockwise(), d.opposite());
    let left = right.opposite();
    let (b, f) = (p.rel(back), p.rel(d));
    [p.rel(right), p.rel(left), b.rel(right), b.rel(left), f.rel(right), f.rel(left), b, f]
}

fn animal(w: &World, rider: &Entity, v: &Entity) -> Option<Found> {
    let ring = ring(v.block(), Dir::from_yaw(v.yaw));
    poses(rider).iter().find_map(|pose| {
        let at = ring.iter().filter_map(|p| Some(middle(*p, floor(w, *p, false)?))).find(|at| fits(w, rider, *at, *pose))?;
        Some((at, Some(*pose)))
    })
}

fn cart(w: &World, rider: &Entity, v: &Entity) -> Option<Found> {
    let d = Dir::from_yaw(v.yaw);
    let ring = ring(v.block(), if super::vehicle::is_flipped(v) { d.opposite().clockwise() } else { d.clockwise() });
    for pose in poses(rider) {
        let (wide, high, _) = rider.size(*pose);
        let heights: &[i32] = if *pose == Pose::Swimming { &[0, 1] } else { &[0, 1, -1] };
        for up in heights {
            for p in ring.iter().map(|p| BlockPos::new(p.x, p.y + up, p.z)) {
                let Some(y) = floor(w, p, true) else { continue };
                let at = middle(p, y);
                if room(w, rider, at, wide.min(1.0), high) {
                    return Some((at, Some(*pose)));
                }
            }
        }
    }
    // On top of the cart, as tall as there is room for.
    let top = v.aabb()[4];
    let base = v.block();
    let base = BlockPos::new(base.x, top.floor() as i32, base.z);
    let pose = poses(rider).iter().copied().find(|pose| {
        let high = rider.size(*pose).1 as f64;
        let n = (top - base.y as f64 + high).ceil() as i32;
        let mut parts = Vec::new();
        let roof = (0..n).find_map(|y| {
            let p = BlockPos::new(base.x, base.y + y, base.z);
            w.solid_parts(w.get(p), p, Mover3::NOBODY, &mut parts);
            parts.iter().map(|b| b[1]).reduce(f64::min)
        });
        roof.is_none_or(|r| top + high <= r)
    });
    Some(([v.pos[0], top, v.pos[2]], pose))
}

fn boat(w: &World, rider: &Entity, v: &Entity) -> Option<Found> {
    let [x, z] = clear_of((v.width * std::f32::consts::SQRT_2) as f64, rider.width, rider.yaw);
    let (x, z) = (v.pos[0] + x, v.pos[2] + z);
    let p = block_at([x, v.aabb()[4], z]);
    let below = p.rel(Dir::Down);
    if w.get(below).is_water() {
        return None;
    }
    let spots = [p, below].map(|p| Some([x, p.y as f64 + floor(w, p, false)?, z]));
    poses(rider).iter().find_map(|pose| {
        let at = spots.iter().flatten().find(|at| fits(w, rider, **at, *pose))?;
        Some((*at, Some(*pose)))
    })
}

fn horse(w: &World, rider: &Entity, v: &Entity) -> Option<Found> {
    let body = v.aabb();
    let most = body[4] + 0.75;
    let main = if rider.player().is_some_and(|p| p.settings.left_handed) { -90.0 } else { 90.0 };
    for turn in [main, -main] {
        let [x, z] = clear_of(v.width as f64, rider.width, v.yaw + turn);
        let (x, z) = (v.pos[0] + x, v.pos[2] + z);
        for pose in poses(rider) {
            let mut p = block_at([x, body[1], z]);
            loop {
                let high = top(w, p, false).or_else(|| Some(top(w, p.rel(Dir::Down), false).filter(|y| *y >= 1.0)? - 1.0));
                if let Some(y) = high {
                    let at = [x, p.y as f64 + y, z];
                    if at[1] > most {
                        break;
                    }
                    if y < 1.0 && fits(w, rider, at, *pose) {
                        return Some((at, Some(*pose)));
                    }
                }
                p = p.rel(Dir::Up);
                if p.y as f64 >= most {
                    break;
                }
            }
        }
    }
    Some((v.pos, None))
}

fn strider(w: &World, rider: &Entity, v: &Entity) -> Option<Found> {
    let body = v.aabb();
    for turn in [0.0, -22.5, 22.5, -45.0, 45.0] {
        let [x, z] = clear_of(v.width as f64, rider.width, rider.yaw + turn);
        let mut p = block_at([v.pos[0] + x, body[4], v.pos[2] + z]);
        let mut y = body[4];
        while y > body[1] - 0.5 {
            if !w.get(p).is_lava()
                && let Some(up) = floor(w, p, false)
            {
                let at = middle(p, up);
                if let Some(pose) = poses(rider).iter().find(|pose| fits(w, rider, at, **pose)) {
                    return Some((at, Some(*pose)));
                }
            }
            p = p.rel(Dir::Down);
            y -= 1.0;
        }
    }
    None
}

/// The vehicle is gone, or stands in a portal: the free place nearest to where the rider sat, as `findFreePosition` has it.
fn unstuck(w: &World, rider: &Entity, floor: f64) -> V3 {
    let at = [rider.pos[0], rider.pos[1].max(floor), rider.pos[2]];
    if rider.width > 4.0 || rider.height > 4.0 {
        return at;
    }
    let size = [rider.width as f64, rider.height as f64, rider.width as f64];
    free_place(w, rider, size, size, [at[0], at[1] + size[1] / 2.0, at[2]]).map_or(at, |c| [c[0], c[1] - size[1] / 2.0, c[2]])
}

/// `findFreePosition`: where the middle of something of this size can be, at most half of `spread` away from `want`.
fn free_place(w: &World, e: &Entity, size: V3, spread: V3, want: V3) -> Option<V3> {
    let all: Aabb = std::array::from_fn(|i| if i < 3 { want[i] - spread[i] / 2.0 } else { want[i - 3] + spread[i - 3] / 2.0 });
    let half = size.map(|s| s / 2.0);
    let mut walls: Vec<Aabb> = Vec::new();
    w.each_wall(&inflate(all, size), Mover3::of(e).boundless(), |parts, _| {
        walls.extend(parts.iter().map(|b| inflate(*b, half)));
        true
    });
    walls.retain(|b| (0..3).all(|i| b[i] < all[i + 3] && b[i + 3] > all[i]));
    nearest_free(&all, &walls, want)
}

/// `fudgePositionAfterSizeChange`: whoever became bigger than `old`, wide and high, steps out of the walls.
pub fn step_out(w: &World, e: &mut Entity, old: [f32; 2]) {
    let new = [e.width, e.height];
    if new.iter().any(|s| *s > 4.0) || new[0] <= old[0] && new[1] <= old[1] {
        return;
    }
    let more = |i: usize| (new[i] - old[i]).max(0.0) as f64 + 1e-6;
    let high = old[1] as f64 / 2.0;
    let want = [e.pos[0], e.pos[1] + high, e.pos[2]];
    let [wide, tall] = new.map(|s| s as f64);
    if let Some(c) = free_place(w, e, [wide, tall, wide], [more(0), more(1), more(0)], want) {
        e.pos = [c[0], c[1] - tall / 2.0, c[2]];
    } else if new[0] > old[0]
        && new[1] > old[1]
        && let Some(c) = free_place(w, e, [wide, old[1] as f64, wide], [more(0), 1e-6, more(0)], want)
    {
        e.pos = [c[0], c[1] - high + 1e-6, c[2]];
    }
}

/// The point in `all`, but in none of the `walls`, that is nearest to `want`.
fn nearest_free(all: &Aabb, walls: &[Aabb], want: V3) -> Option<V3> {
    if !walls.iter().any(|b| (0..3).all(|i| b[i] < want[i] && want[i] < b[i + 3])) {
        return Some(want);
    }
    let cuts: [Vec<f64>; 3] = std::array::from_fn(|i| {
        let mut c: Vec<f64> = walls.iter().flat_map(|b| [b[i], b[i + 3]]).filter(|x| *x > all[i] && *x < all[i + 3]).chain([all[i], all[i + 3]]).collect();
        c.sort_by(f64::total_cmp);
        c.dedup_by(|a, b| *a - *b < 1e-7);
        c
    });
    let mut best: Option<(f64, V3)> = None;
    for y in cuts[1].windows(2) {
        for x in cuts[0].windows(2) {
            for z in cuts[2].windows(2) {
                let cell = [x, y, z];
                let mid = cell.map(|c| (c[0] + c[1]) / 2.0);
                if walls.iter().any(|b| (0..3).all(|i| b[i] < mid[i] && mid[i] < b[i + 3])) {
                    continue;
                }
                let at: V3 = std::array::from_fn(|i| want[i].clamp(cell[i][0], cell[i][1]));
                let far = crate::geo::dist2(at, want);
                if best.is_none_or(|(d, _)| far < d) {
                    best = Some((far, at));
                }
            }
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_places() {
        let all = [0.0, 0.0, 0.0, 1.0, 2.0, 1.0];
        let want = [0.5, 1.0, 0.5];
        assert_eq!(nearest_free(&all, &[], want), Some(want));
        // Stuck in the ground a little: up.
        assert_eq!(nearest_free(&all, &[[-1.0, -1.0, -1.0, 2.0, 1.2, 2.0]], want), Some([0.5, 1.2, 0.5]));
        // Between floor and wall: past the wall.
        assert_eq!(nearest_free(&all, &[[-1.0, -1.0, -1.0, 0.6, 3.0, 2.0]], want), Some([0.6, 1.0, 0.5]));
        assert_eq!(nearest_free(&all, &[[-1.0, -1.0, -1.0, 2.0, 3.0, 2.0]], want), None);
    }
}
