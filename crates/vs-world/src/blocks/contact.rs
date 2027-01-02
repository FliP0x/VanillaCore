//! Blocks and entities touching each other.

use crate::block_entity::Moving;
use crate::entity::Entity;
use crate::entity::physics::Mover;
use crate::geo::{Aabb, overlap, shifted};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::world::World;
use vs_data::ids::{Kind, Prop, block, entity, game_event, sound, val};
use vs_data::{State, default_state};
use vs_math::random::RandomSource;

fn is_arrow(e: &Entity) -> bool {
    matches!(e.kind, entity::ARROW | entity::SPECTRAL_ARROW | entity::TRIDENT)
}

/// The whole shape of a block as one box.
fn bounds(parts: &[Aabb]) -> Option<Aabb> {
    parts.iter().copied().reduce(|a, b| std::array::from_fn(|i| if i < 3 { a[i].min(b[i]) } else { a[i].max(b[i]) }))
}

/// Whether an arrow sticks in the block. `who` is an entity that is ticking right now.
pub fn arrow_in(w: &World, s: State, p: BlockPos, who: Option<&Entity>) -> bool {
    let Some(b) = bounds(s.outline()).map(|b| shifted(b, p.corner())) else { return false };
    touching(w, &b, who, is_arrow)
}

fn touching(w: &World, b: &Aabb, who: Option<&Entity>, test: impl Fn(&Entity) -> bool) -> bool {
    who.is_some_and(|e| overlap(&e.aabb(), b) && test(e)) || w.entities.any(b, test)
}

/// Whether a minecart is on the rail.
pub fn cart_on(w: &World, p: BlockPos, who: Option<&Entity>) -> bool {
    let b = shifted([0.2, 0.0, 0.2, 0.8, 0.8, 0.8], p.corner());
    touching(w, &b, who, |e| e.info().name.ends_with("minecart"))
}

// ---- pressure plates and tripwire ----

pub fn plate_signal(s: State) -> i32 {
    if s.kind() == Kind::WeightedPressurePlateBlock { s.val(Prop::Power) as i32 } else { s.on(Prop::Powered) as i32 * 15 }
}

/// Bats and players in spectator mode do not trigger anything.
fn triggers(e: &Entity) -> bool {
    !e.is_spectator() && e.kind != entity::BAT
}

/// `BasePressurePlateBlock.checkPressed`.
pub fn press_plate(w: &mut World, s: State, p: BlockPos, who: Option<&Entity>) {
    let old = plate_signal(s);
    let weighted = s.kind() == Kind::WeightedPressurePlateBlock;
    let area = shifted([0.0625, 0.0, 0.0625, 0.9375, 0.25, 0.9375], p.corner());
    let sounds = &s.block_info().sounds;
    let new = if weighted {
        let most = if s.is(block::LIGHT_WEIGHTED_PRESSURE_PLATE) { 15 } else { 150 };
        let mut n = who.is_some_and(|e| overlap(&e.aabb(), &area) && triggers(e) && !w.stranger(p, e)) as i32;
        w.entities.visit(&area, |e| {
            n += (triggers(e) && !w.stranger(p, e)) as i32;
            n < most
        });
        (n as f32 / most as f32 * 15.0).ceil() as i32
    } else {
        let all = sounds.everything;
        touching(w, &area, who, |e| triggers(e) && !w.stranger(p, e) && (all || e.info().is_living())) as i32 * 15
    };
    if new != old {
        let next = if weighted { s.with(Prop::Power, new as u8) } else { s.with_bool(Prop::Powered, new > 0) };
        w.set(p, next, flag::CLIENTS);
        w.update_around(p, s.block());
        w.update_around(p.rel(Dir::Down), s.block());
    }
    if (new > 0) != (old > 0) {
        w.sound(None, p, if new > 0 { sounds.plate_on } else { sounds.plate_off }, 1.0, 1.0);
        let c = who.map(|e| crate::sculk::Cause::of(e, w)).unwrap_or_default();
        w.tell(if new > 0 { game_event::BLOCK_ACTIVATE } else { game_event::BLOCK_DEACTIVATE }, p.center(), c);
    }
    if new > 0 {
        w.schedule(p, s.block(), if weighted { 10 } else { 20 });
    }
}

/// `TripWireBlock.checkPressed`. A moving entity counts by itself, wherever it is by now.
pub fn press_wire(w: &mut World, p: BlockPos, who: Option<&Entity>) {
    let s = w.get(p);
    let was = s.on(Prop::Powered);
    let now = match who {
        Some(e) => triggers(e) && !w.stranger(p, e),
        None => {
            let area = bounds(s.outline()).map(|b| shifted(b, p.corner()));
            area.is_some_and(|b| w.entities.any(&b, |e| triggers(e) && !w.stranger(p, e)))
        }
    };
    if now != was {
        let s = s.with_bool(Prop::Powered, now);
        w.set_all(p, s);
        super::redstone::wire_source(w, p, s);
    }
    if now {
        w.schedule(p, block::TRIPWIRE, 10);
    } else if was {
        w.schedule(p, block::TRIPWIRE, 1);
    }
}

// ---- big dripleaf ----

/// `setTiltAndScheduleTick`.
pub fn tilt(w: &mut World, s: State, p: BlockPos, to: u8) {
    w.set_all(p, s.with(Prop::Tilt, to));
    if to != val::NONE {
        w.notice(game_event::BLOCK_CHANGE, p);
    }
    if matches!(to, val::PARTIAL | val::FULL) {
        let pitch = w.rng.next_float() * 0.4 + 0.8;
        w.sound(None, p, sound::BLOCK_BIG_DRIPLEAF_TILT_DOWN, 1.0, pitch);
    }
    let delay = match to {
        val::UNSTABLE | val::PARTIAL => 10,
        val::FULL => 100,
        _ => return,
    };
    w.schedule(p, s.block(), delay);
}

pub fn tilt_tick(w: &mut World, s: State, p: BlockPos) {
    let old = s.val(Prop::Tilt);
    let next = match old {
        _ if w.has_signal(p) => val::NONE,
        val::UNSTABLE => val::PARTIAL,
        val::PARTIAL => val::FULL,
        val::FULL => val::NONE,
        _ => return,
    };
    if next == val::NONE {
        w.set_all(p, s.with(Prop::Tilt, val::NONE));
        if old != val::NONE {
            let pitch = w.rng.next_float() * 0.4 + 0.8;
            w.sound(None, p, sound::BLOCK_BIG_DRIPLEAF_TILT_UP, 1.0, pitch);
        }
    } else {
        tilt(w, s, p, next);
    }
}

/// `LayeredCauldronBlock.lowerFillLevel`.
pub fn lower_cauldron(w: &mut World, s: State, p: BlockPos) {
    let left = s.val(Prop::Level) - 1;
    w.set_all(p, if left == 0 { default_state(block::CAULDRON) } else { s.with(Prop::Level, left) });
    w.notice_alone(game_event::BLOCK_CHANGE, p);
}

// ---- lifting and pushing ----

/// How far an entity standing in the grown part of a block is lifted.
pub fn lift_by(b: &Aabb, old: State, new: State, p: BlockPos) -> Option<f64> {
    let top = |s: State| s.collision().iter().map(|b| b[4]).fold(0.0, f64::max);
    let (low, high) = (top(old), top(new));
    if high <= low {
        return None;
    }
    let grown = shifted([0.0, low, 0.0, 1.0, high, 1.0], p.corner());
    overlap(b, &grown).then(|| grown[4] - b[1])
}

impl World {
    /// `Block.pushEntitiesUp`.
    pub fn push_entities_up(&mut self, p: BlockPos, old: State, new: State) {
        let area = shifted([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], p.corner());
        for id in self.entities.find(&area, |_| true) {
            self.with_entity(id, |_, e| {
                let before = e.pos;
                e.lift(old, new, p);
                let (at, yaw, pitch) = (e.pos, e.yaw, e.pitch);
                if at != before && e.player().is_some() {
                    e.teleport(at, yaw, pitch);
                }
            });
        }
    }
}

/// `PistonMovingBlockEntity.moveCollidedEntities` and `moveStuckEntities`.
pub fn push_entities(w: &mut World, p: BlockPos, m: &Moving, to: f32) {
    if w.entities.is_empty() {
        return;
    }
    let dir = if m.extending { m.dir } else { m.dir.opposite() };
    let by = (to - m.progress) as f64;
    let far = if m.extending { m.progress - 1.0 } else { 1.0 - m.progress } as f64;
    let (x, y, z) = m.dir.offset();
    let base = [p.x as f64 + x as f64 * far, p.y as f64 + y as f64 * far, p.z as f64 + z as f64 * far];
    let piston = matches!(m.state.kind(), Kind::PistonBaseBlock);
    let shape = if !m.extending && m.source && piston {
        default_state(block::PISTON_HEAD)
            .with_bool(Prop::Short, m.progress > 0.25)
            .with(Prop::Type, if m.state.is(block::STICKY_PISTON) { val::STICKY } else { val::NORMAL })
            .with(Prop::Facing, m.state.val(Prop::Facing))
    } else {
        m.state
    };
    let parts = shape.collision();
    if let Some(all) = bounds(parts) {
        let all = shifted(all, base);
        let area = path(&all, dir, by);
        let area = std::array::from_fn(|i| if i < 3 { area[i].min(all[i]) } else { area[i].max(all[i]) });
        let slime = m.state.is(block::SLIME_BLOCK);
        for id in w.entities.find(&area, |e| !ignores_pistons(e)) {
            w.with_entity(id, |w, e| {
                let a = dir.axis() as usize;
                if slime && e.simulated() {
                    e.vel[a] = if dir.positive() { 1.0 } else { -1.0 };
                    e.needs_sync = true;
                }
                let mut push = 0.0f64;
                for part in parts {
                    let area = path(&shifted(*part, base), dir, by);
                    if overlap(&area, &e.aabb()) {
                        push = push.max(way_out(&area, dir, &e.aabb()));
                        if push >= by {
                            break;
                        }
                    }
                }
                if push <= 0.0 {
                    return;
                }
                shove(w, e, dir, push.min(by) + 0.01, dir);
                if !m.extending && m.source {
                    free_from_base(w, e, p, dir, by);
                }
            });
        }
    }
    if m.state.is(block::HONEY_BLOCK) && dir.is_horizontal() {
        let top = 0.9375;
        let area = shifted([0.0, top, 0.0, 1.0, 1.500_001_000_000_000_1, 1.0], base);
        let stuck = |e: &Entity| {
            let above = e.pos[0] >= area[0] && e.pos[0] <= area[3] && e.pos[2] >= area[2] && e.pos[2] <= area[5];
            !ignores_pistons(e) && e.on_ground && (e.support == Some(p) || above)
        };
        for id in w.entities.find(&area, stuck) {
            w.with_entity(id, |w, e| shove(w, e, dir, by, dir));
        }
    }
}

fn ignores_pistons(e: &Entity) -> bool {
    e.is_spectator() || e.is_marker() || e.no_physics && e.player().is_some() || matches!(e.kind, entity::MARKER | entity::AREA_EFFECT_CLOUD | entity::INTERACTION | entity::BLOCK_DISPLAY | entity::ITEM_DISPLAY | entity::TEXT_DISPLAY)
}

/// `PistonMath.getMovementArea`: the space a box sweeps over, in front of it.
fn path(b: &Aabb, d: Dir, by: f64) -> Aabb {
    let mut out = *b;
    let a = d.axis() as usize;
    if d.positive() {
        out[a] = b[a + 3];
        out[a + 3] = b[a + 3] + by;
    } else {
        out[a] = b[a] - by;
        out[a + 3] = b[a];
    }
    out
}

fn way_out(area: &Aabb, d: Dir, e: &Aabb) -> f64 {
    let a = d.axis() as usize;
    if d.positive() { area[a + 3] - e[a] } else { e[a + 3] - area[a] }
}

fn shove(w: &mut World, e: &mut Entity, piston: Dir, far: f64, d: Dir) {
    // The block that pushes must not get in the way.
    w.pushing = Some(piston);
    let from = e.pos;
    let mut by = [0.0; 3];
    by[d.axis() as usize] = if d.positive() { far } else { -far };
    e.travel(w, Mover::Piston, by);
    let to = e.pos;
    e.touch_between(w, from, to);
    e.moves.pop();
    w.pushing = None;
}

/// Gets an entity out of the piston itself.
fn free_from_base(w: &mut World, e: &mut Entity, p: BlockPos, d: Dir, by: f64) {
    let cube = shifted([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], p.corner());
    let b = e.aabb();
    if !overlap(&b, &cube) {
        return;
    }
    let back = d.opposite();
    let common = std::array::from_fn(|i| if i < 3 { b[i].max(cube[i]) } else { b[i].min(cube[i]) });
    let far = way_out(&cube, back, &b) + 0.01;
    if (far - (way_out(&cube, back, &common) + 0.01)).abs() < 0.01 {
        shove(w, e, d, far.min(by) + 0.01, back);
    }
}
