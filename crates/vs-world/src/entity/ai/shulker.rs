//! Shulkers: boxes that cling to walls, peek out, shoot and jump away.
//!
//! In `Mob`, `look` is the side it holds on to, `look2` how far it wants to be open in percent, and `swell`
//! how far it is, in twentieths.

use super::*;
use crate::geo::Aabb;
use vs_data::Support;

/// How far the lid is out for `n` twentieths.
fn lid(n: i32) -> f64 {
    (0.5 - mth::sin(((0.5 + n as f32 * 0.05) * std::f32::consts::PI) as f64) * 0.5) as f64
}

pub fn side(e: &Entity) -> Dir {
    Dir::from_id(mob::of(e).map_or(0, |m| m.look as u8))
}

/// The block at `p` with the lid moved out by `far`.
fn shape(p: V3, side: Dir, far: f64) -> Aabb {
    let (x, y, z) = side.opposite().offset();
    let mut b = [p[0] - 0.5, p[1], p[2] - 0.5, p[0] + 0.5, p[1] + 1.0, p[2] + 0.5];
    for (i, d) in [x, y, z].into_iter().enumerate() {
        match d {
            1 => b[i + 3] += far,
            -1 => b[i] -= far,
            _ => {}
        }
    }
    b
}

pub fn bounds(e: &Entity, m: &mob::Mob, p: V3) -> Aabb {
    shape(p, Dir::from_id(m.look as u8), if e.vehicle.is_some() { 0.0 } else { lid(m.swell) })
}

pub fn closed(e: &Entity) -> bool {
    mob::of(e).is_some_and(|m| m.look2 == 0)
}

/// `canStayAt`.
fn holds(e: &Entity, w: &World, p: BlockPos, side: Dir) -> bool {
    let s = w.get(p);
    if !s.is_air() && !(s.is(block::MOVING_PISTON) && p == e.block()) {
        return false;
    }
    let q = p.rel(side);
    if !w.loaded(q) || !w.get(q).sturdy(side.opposite().id(), Support::Full) {
        return false;
    }
    let at = [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5];
    w.is_free(&grow(shape(at, side, 1.0), -1.0e-6), Mover3::of(e), e.id)
}

fn find_side(e: &Entity, w: &World, p: BlockPos) -> Option<Dir> {
    (0..6).map(Dir::from_id).find(|d| holds(e, w, p, *d))
}

/// `setRawPeekAmount`.
fn open(e: &mut Entity, w: &mut World, n: i32) {
    let shut = n == 0;
    let m = e.m();
    m.look2 = n;
    // Closed ones wear thick armour.
    m.mark(bit::BUSY, shut);
    if let Some(l) = &mut e.living {
        l.stale = true;
    }
    e.sound(w, if shut { sound::ENTITY_SHULKER_CLOSE } else { sound::ENTITY_SHULKER_OPEN }, 1.0, 1.0);
    use vs_data::ids::game_event as ev;
    w.notice_at(if shut { ev::CONTAINER_CLOSE } else { ev::CONTAINER_OPEN }, e.pos, e, None);
}

/// `teleportSomewhere`.
pub fn jump(e: &mut Entity, w: &mut World) -> bool {
    if e.has_bit(bit::NO_AI) || e.is_dead() {
        return false;
    }
    let from = e.block();
    for _ in 0..5 {
        let mut r = || e.rng.next_int_bounded(17) - 8;
        let p = from.add(r(), r(), r());
        if p.y <= w.low() || !w.loaded(p) || !w.env.border().has(p) || !w.get(p).is_air() {
            continue;
        }
        let at = [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5];
        if !w.is_free(&grow(shape(at, Dir::Down, 0.0), -1.0e-6), Mover3::of(e), e.id) {
            continue;
        }
        let Some(d) = find_side(e, w, p).filter(|d| !w.get(p.rel(*d)).tag(T::ShulkerDoesNotTeleportTo)) else { continue };
        let Some(at) = rare::hop(e, w, at) else { return false };
        if e.vehicle.is_some() {
            w.dismount(e);
        }
        e.sound(w, sound::ENTITY_SHULKER_TELEPORT, 1.0, 1.0);
        let old = e.pos;
        mob::go(e, at);
        w.notice_at(vs_data::ids::game_event::TELEPORT, old, e, None);
        let way = [p.x - from.x, p.y - from.y, p.z - from.z].iter().fold(0, |n, d| n << 8 | (d + 8) & 255);
        w.level_event(None, 2016, from, way);
        let m = e.m();
        (m.look, m.look2, m.target) = (d.id() as i32, 0, None);
        return true;
    }
    false
}

/// Whatever moved it: it sits in the middle of a block and never drifts.
pub fn settle(e: &mut Entity) {
    e.vel = [0.0; 3];
    if e.vehicle.is_some() {
        return;
    }
    let p = [e.pos[0].floor() + 0.5, (e.pos[1] + 0.5).floor(), e.pos[2].floor() + 0.5];
    if p != e.pos {
        if e.ticks > 0 && block_at(p) != block_at(e.old) {
            e.m().look2 = 0;
        }
        e.pos = p;
        e.needs_sync = true;
    }
}

pub fn tick(e: &mut Entity, w: &mut World) {
    if e.removed {
        return;
    }
    settle(e);
    if e.vehicle.is_some() {
        e.m().look = 0;
    } else if !holds(e, w, e.block(), side(e)) {
        match find_side(e, w, e.block()) {
            Some(d) => e.m().look = d.id() as i32,
            None => _ = jump(e, w),
        }
    }
    if side(e) == Dir::Down {
        let p = e.block().rel(Dir::Down);
        let s = w.get(p);
        if s.is(block::BRITTLE_ICE) {
            crate::entity::inside::step_on(e, w, s, p);
        }
    }
    let m = e.m();
    let (old, to) = (m.swell, m.look2 / 5);
    if old == to {
        return;
    }
    m.swell += (to - old).signum();
    let push = lid(m.swell) - lid(old);
    e.resize();
    if push <= 0.0 {
        return;
    }
    // The lid pushes away what stands in front of it.
    let d = side(e).opposite();
    let (x, y, z) = d.offset();
    let front = shape(e.pos, side(e), lid(e.m().swell));
    let by = [x as f64 * push, y as f64 * push, z as f64 * push];
    let near = w.entities.find(&front, |o| o.kind != entity::SHULKER && !o.is_spectator() && !o.no_physics);
    for id in near {
        if e.riders.contains(&id) || e.vehicle == Some(id) {
            continue;
        }
        w.with_entity(id, |w, o| {
            o.travel(w, Mover::Own, by);
            o.needs_sync = true;
        });
    }
}

/// Arrows bounce off closed ones.
pub fn shrugs_off(e: &Entity, kind: u8) -> bool {
    closed(e) && matches!(kind, damage::ARROW | damage::TRIDENT)
}

/// After it was hurt.
pub fn hurt(e: &mut Entity, w: &mut World, kind: u8) {
    let weak = e.living.as_ref().is_some_and(|l| (l.health as f64) < e.attr(attr::MAX_HEALTH) * 0.5);
    if weak && e.rng.next_int_bounded(4) == 0 {
        jump(e, w);
    } else if kind == damage::MOB_PROJECTILE {
        // One hit by a shulker's bullet leaves a second one behind.
        let (at, near) = (e.pos, grow(e.aabb(), 8.0));
        if closed(e) || !jump(e, w) {
            return;
        }
        let mut n = 0;
        w.entities.visit(&near, |o| {
            n += (o.kind == entity::SHULKER && !o.is_dead()) as i32;
            true
        });
        // It is itself not found while it acts.
        n += crate::geo::overlap(&near, &e.aabb()) as i32;
        if w.rng.next_float() < (n - 1) as f32 / 5.0 {
            return;
        }
        let mut c = mob::make(w, entity::SHULKER, at, 0.0);
        c.m().colour = e.m().colour;
        c.why = "breeding";
        w.add_entity(c);
    }
}

/// The head turns around the side it holds on to.
pub(super) fn yaw_to(e: &Entity, d: V3) -> Option<f32> {
    let (right, forward) = match side(e) {
        Dir::Down => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        Dir::Up => ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        s => {
            // `up` across `forward`, which points down here.
            let (x, _, z) = s.opposite().offset();
            ([z as f64, 0.0, -x as f64], [0.0, -1.0, 0.0])
        }
    };
    let (r, f) = (crate::geo::dot(right, d), crate::geo::dot(forward, d));
    (r.abs() > 1.0e-5 || f.abs() > 1.0e-5).then(|| (mth::atan2(-r, f) * 180.0 / std::f32::consts::PI as f64) as f32)
}

/// Where it looks for players: far along its wall, but not away from it.
pub(super) fn in_view(e: &Entity, t: &Entity, far: f64) -> bool {
    let by = match side(e) {
        Dir::West | Dir::East => [4.0, far, far],
        Dir::North | Dir::South => [far, far, 4.0],
        _ => [far, 4.0, far],
    };
    overlap(&inflate(e.aabb(), by), &t.aabb())
}

impl Turn<'_> {
    pub(super) fn peeks(&mut self) -> bool {
        self.target().is_none() && self.e.rng.next_int_bounded(half(40)) == 0 && holds(self.e, self.w, self.e.block(), side(self.e))
    }

    pub(super) fn opens(&mut self, n: i32) {
        open(self.e, self.w, n);
    }

    pub(super) fn fire_at_will(&mut self, m: &mut Memo) {
        if self.w.env.difficulty == 0 {
            return;
        }
        m.a -= 1;
        let Some(t) = self.target() else { return };
        self.watch(t, 180.0, 180.0);
        if self.far(t) >= 400.0 {
            self.e.m().target = None;
        } else if m.a <= 0 {
            m.a = 20 + self.e.rng.next_int_bounded(10) * 10;
            shot::seeker(self.e, self.w, t, side(self.e));
            let pitch = self.e.spread() * 0.2 + 1.0;
            self.e.sound(self.w, sound::ENTITY_SHULKER_SHOOT, 2.0, pitch);
        }
    }
}
