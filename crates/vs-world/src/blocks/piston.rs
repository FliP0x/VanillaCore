//! Pistons and the blocks they move.

use super::redstone::facing;
use super::signal;
use crate::block_entity::{Data, Moving};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::world::World;
use vs_data::ids::{Prop, block, game_event, sound, val};
use vs_data::{AIR, Push, State, Support, default_state};
use vs_math::hash::JavaHashSet;
use vs_math::random::RandomSource;

const LIMIT: usize = 12;

fn is_piston(s: State) -> bool {
    matches!(s.block(), block::PISTON | block::STICKY_PISTON)
}

/// Pistons also react to power one block above them, which contraptions use a lot.
fn has_power(w: &World, p: BlockPos, front: Dir) -> bool {
    let above = p.rel(Dir::Up);
    Dir::ALL.iter().any(|d| *d != front && signal::power(w, p.rel(*d), *d) > 0)
        || signal::power(w, p, Dir::Down) > 0
        || Dir::ALL.iter().any(|d| *d != Dir::Down && signal::power(w, above.rel(*d), *d) > 0)
}

pub fn check(w: &mut World, s: State, p: BlockPos) {
    let d = facing(s);
    let power = has_power(w, p, d);
    let extended = s.on(Prop::Extended);
    if power && !extended {
        if Structure::resolve(w, p, d, true).is_some() {
            w.event(p, s.block(), 0, d.id());
        }
    } else if !power && extended {
        let front = p.rel_n(d, 2);
        let n = w.get(front);
        // Pulling back while the arm still pushes drops the block: a short pulse.
        let short = n.is(block::MOVING_PISTON)
            && facing(n) == d
            && matches!(w.block_data(front), Some(Data::Moving(m)) if m.extending
                && (m.old_progress < 0.5 || w.env.game_time == m.last_ticked || w.in_block_phase));
        w.event(p, s.block(), if short { 2 } else { 1 }, d.id());
    }
}

pub fn placed(w: &mut World, s: State, p: BlockPos, old: State) {
    if !old.is(s.block()) && w.block_data(p).is_none() {
        check(w, s, p);
    }
}

fn pushable(w: &World, s: State, p: BlockPos, d: Dir, breakable: bool, from: Dir) -> bool {
    if !w.inside(p.y) || !w.env.border().has(p) {
        return false;
    }
    if s.is_air() {
        return true;
    }
    if d == Dir::Down && p.y == w.low() || d == Dir::Up && p.y == w.high() - 1 {
        return false;
    }
    if is_piston(s) {
        return !s.on(Prop::Extended) && !s.has_block_entity();
    }
    let i = s.info();
    let ok = match i.push {
        Push::Immovable => false,
        Push::Popped => return i.hardness != -1.0 && breakable,
        Push::Push => return i.hardness != -1.0 && d == from,
        _ => true,
    };
    ok && i.hardness != -1.0 && !s.has_block_entity()
}

fn sticky(s: State) -> bool {
    matches!(s.block(), block::SLIME_BLOCK | block::HONEY_BLOCK)
}

fn stick_together(a: State, b: State) -> bool {
    (sticky(a) || sticky(b)) && !(sticky(a) && sticky(b) && a.block() != b.block())
}

/// Everything one piston movement affects.
struct Structure {
    piston: BlockPos,
    dir: Dir,
    push: Vec<BlockPos>,
    destroy: Vec<BlockPos>,
}

impl Structure {
    fn resolve(w: &World, piston: BlockPos, facing: Dir, extending: bool) -> Option<Self> {
        let (dir, start) = if extending { (facing, piston.rel(facing)) } else { (facing.opposite(), piston.rel_n(facing, 2)) };
        let mut r = Self { piston, dir, push: Vec::with_capacity(LIMIT), destroy: Vec::new() };
        let first = w.get(start);
        if !pushable(w, first, start, dir, false, facing) {
            return if extending && first.info().push == Push::Popped {
                r.destroy.push(start);
                Some(r)
            } else {
                None
            };
        }
        if !r.add_line(w, start, dir) {
            return None;
        }
        let mut i = 0;
        while i < r.push.len() {
            if !r.add_stuck(w, r.push[i]) {
                return None;
            }
            i += 1;
        }
        // Pistons do not reach over to the land of somebody else.
        if !w.land.is_empty() && r.push.iter().any(|p| w.fenced(piston, *p) || w.fenced(piston, p.rel(dir))) || r.destroy.iter().any(|p| w.fenced(piston, *p)) {
            return None;
        }
        Some(r)
    }

    fn add_line(&mut self, w: &World, start: BlockPos, from: Dir) -> bool {
        let mut s = w.get(start);
        if s.is_air() || !pushable(w, s, start, self.dir, false, from) || start == self.piston || self.push.contains(&start) {
            return true;
        }
        let back = self.dir.opposite();
        let mut count = 1;
        if count + self.push.len() > LIMIT {
            return false;
        }
        while sticky(s) {
            let at = start.rel_n(back, count as i32);
            let before = s;
            s = w.get(at);
            if s.is_air() || !stick_together(before, s) || !pushable(w, s, at, self.dir, false, back) || at == self.piston {
                break;
            }
            count += 1;
            if count + self.push.len() > LIMIT {
                return false;
            }
        }
        self.push.extend((0..count as i32).rev().map(|i| start.rel_n(back, i)));
        let mut added = count;
        for i in 1.. {
            let at = start.rel_n(self.dir, i);
            if let Some(hit) = self.push.iter().position(|p| *p == at) {
                // The new line runs into an older one and has to move before it.
                let from = self.push.len() - added;
                self.push[hit..].rotate_left(from - hit);
                for j in 0..=hit + added {
                    if !self.add_stuck(w, self.push[j]) {
                        return false;
                    }
                }
                return true;
            }
            let s = w.get(at);
            if s.is_air() {
                return true;
            }
            if !pushable(w, s, at, self.dir, true, self.dir) || at == self.piston {
                return false;
            }
            if s.info().push == Push::Popped {
                self.destroy.push(at);
                return true;
            }
            if self.push.len() >= LIMIT {
                return false;
            }
            self.push.push(at);
            added += 1;
        }
        true
    }

    /// Blocks hanging on slime or honey.
    fn add_stuck(&mut self, w: &World, p: BlockPos) -> bool {
        let s = w.get(p);
        if !sticky(s) {
            return true;
        }
        let axis = self.dir.axis();
        Dir::ALL.into_iter().filter(|d| d.axis() != axis).all(|d| {
            let at = p.rel(d);
            !stick_together(w.get(at), s) || self.add_line(w, at, d)
        })
    }
}

fn moving(s: State, d: Dir, extending: bool, source: bool) -> Data {
    Data::Moving(Moving { state: s, dir: d, extending, source, progress: 0.0, old_progress: 0.0, last_ticked: 0 })
}

fn kind_of(piston: u16) -> u8 {
    if piston == block::STICKY_PISTON { val::STICKY } else { val::NORMAL }
}

fn moving_state(piston: u16, d: Dir) -> State {
    default_state(block::MOVING_PISTON).with(Prop::Facing, d.id()).with(Prop::Type, kind_of(piston))
}

fn move_blocks(w: &mut World, piston: u16, p: BlockPos, d: Dir, extending: bool) -> bool {
    if !crate::plugins::allow_here(w, vs_plugin::kit::On::Piston, p) {
        return false;
    }
    let arm = p.rel(d);
    if !extending && w.get(arm).is(block::PISTON_HEAD) {
        w.set(arm, AIR, flag::NO_SHAPES | flag::KEEP_CONTENTS | 4);
    }
    let Some(r) = Structure::resolve(w, p, d, extending) else { return false };
    let states: Vec<State> = r.push.iter().map(|p| w.get(*p)).collect();
    // Left behind empty once everything has moved. The order of a Java hash map again.
    let mut emptied = JavaHashSet::new();
    r.push.iter().for_each(|p| _ = emptied.insert(*p));
    let mut broken = Vec::with_capacity(r.destroy.len());
    for at in r.destroy.iter().rev() {
        let s = w.get(*at);
        w.drop_block(s, *at);
        w.set(*at, AIR, flag::CLIENTS | flag::NO_SHAPES);
        w.notice(game_event::BLOCK_DESTROY, *at);
        broken.push((*at, s));
    }
    let placeholder = default_state(block::MOVING_PISTON).with(Prop::Facing, d.id());
    for (from, s) in r.push.iter().zip(&states).rev() {
        let to = from.rel(r.dir);
        emptied.remove(&to);
        w.set(to, placeholder, flag::MOVED | flag::KEEP_CONTENTS | 4);
        w.set_block_entity(to, placeholder, moving(*s, d, extending, false));
    }
    if extending {
        let head = default_state(block::PISTON_HEAD).with(Prop::Facing, d.id()).with(Prop::Type, kind_of(piston));
        let s = moving_state(piston, d);
        emptied.remove(&arm);
        w.set(arm, s, flag::MOVED | flag::KEEP_CONTENTS | 4);
        w.set_block_entity(arm, s, moving(head, d, true, true));
    }
    let emptied: Vec<(BlockPos, State)> =
        emptied.iter().map(|p| (*p, r.push.iter().position(|q| q == p).map_or(AIR, |i| states[i]))).collect();
    for (at, _) in &emptied {
        w.set(*at, AIR, flag::CLIENTS | flag::NO_SHAPES | flag::MOVED);
    }
    const LIMIT: i32 = 512;
    for (at, old) in &emptied {
        super::wire::far_shapes(w, *old, *at, flag::CLIENTS, LIMIT);
        w.shapes_around(*at, AIR, flag::CLIENTS, LIMIT);
    }
    for (at, s) in broken {
        super::removed(w, s, at, false);
        super::wire::far_shapes(w, s, at, flag::CLIENTS, LIMIT);
        w.update_around(at, s.block());
    }
    for (at, s) in r.push.iter().zip(&states).rev() {
        w.update_around(*at, s.block());
    }
    if extending {
        w.update_around(arm, block::PISTON_HEAD);
    }
    true
}

pub fn event(w: &mut World, s: State, p: BlockPos, what: u8, b: u8) -> bool {
    let d = facing(s);
    let piston = s.block();
    let extended = s.with_bool(Prop::Extended, true);
    let power = has_power(w, p, d);
    if power && what != 0 {
        w.set(p, extended, flag::CLIENTS);
        return false;
    }
    if !power && what == 0 {
        return false;
    }
    let front = p.rel(d);
    if what == 0 {
        if !move_blocks(w, piston, p, d, true) {
            return false;
        }
        w.set(p, extended, flag::ALL | flag::MOVED);
        let pitch = w.rng.next_float() * 0.25 + 0.6;
        w.sound(None, p, sound::BLOCK_PISTON_EXTEND, 0.5, pitch);
        w.notice(game_event::BLOCK_ACTIVATE, p);
        return true;
    }
    finish(w, front);
    let m = moving_state(piston, d);
    w.set(p, m, flag::NO_SHAPES | flag::KEEP_CONTENTS | 4);
    let base = default_state(piston).with(Prop::Facing, Dir::from_id(b & 7).id());
    w.set_block_entity(p, m, moving(base, d, false, true));
    w.update_around(p, block::MOVING_PISTON);
    w.shapes_around(p, m, flag::CLIENTS, 512);
    if piston == block::STICKY_PISTON {
        let two = p.rel_n(d, 2);
        let n = w.get(two);
        let own_arm = n.is(block::MOVING_PISTON) && matches!(w.block_data(two), Some(Data::Moving(m)) if m.dir == d && m.extending);
        if own_arm {
            finish(w, two);
        } else if what != 1
            || n.is_air()
            || !pushable(w, n, two, d.opposite(), false, d)
            || n.info().push != Push::PushPull && !is_piston(n)
        {
            w.remove(front, false);
        } else {
            move_blocks(w, piston, p, d, false);
        }
    } else {
        w.remove(front, false);
    }
    let pitch = w.rng.next_float() * 0.15 + 0.6;
    w.sound(None, p, sound::BLOCK_PISTON_CONTRACT, 0.5, pitch);
    w.notice(game_event::BLOCK_DEACTIVATE, p);
    true
}

/// `PistonMovingBlockEntity.finalTick`: puts a moving block down right away.
pub fn finish(w: &mut World, p: BlockPos) {
    let Some(Data::Moving(m)) = w.block_data(p) else { return };
    if m.old_progress >= 1.0 {
        return;
    }
    let (state, source) = (m.state, m.source);
    w.remove_block_entity(p);
    if w.get(p).is(block::MOVING_PISTON) {
        let s = if source { AIR } else { w.fit(state, p) };
        w.set_all(p, s);
        w.update_one(p, s.block());
    }
}

pub fn tick_entity(w: &mut World, p: BlockPos) {
    let now = w.env.game_time;
    let Some(e) = w.block_entity(p) else { return };
    let Data::Moving(m) = &mut e.data else { return };
    m.last_ticked = now;
    m.old_progress = m.progress;
    if m.old_progress < 1.0 {
        let next = m.progress + 0.5;
        let copy = m.clone();
        super::contact::push_entities(w, p, &copy, next);
        if let Some(Data::Moving(m)) = w.block_entity(p).map(|e| &mut e.data) {
            m.progress = next.min(1.0);
        }
        return;
    }
    let moved = m.state;
    w.remove_block_entity(p);
    if !w.get(p).is(block::MOVING_PISTON) {
        return;
    }
    let s = w.fit(moved, p);
    if s.is_air() {
        w.set(p, moved, flag::KEEP_CONTENTS | flag::MOVED | flag::NO_SHAPES | 4);
        w.replace_all(p, moved, s, flag::ALL);
    } else {
        let s = if s.on(Prop::Waterlogged) { s.with_bool(Prop::Waterlogged, false) } else { s };
        w.set(p, s, flag::ALL | flag::MOVED);
        w.update_one(p, s.block());
    }
}

fn fits_base(head: State, base: State) -> bool {
    let b = if head.val(Prop::Type) == val::STICKY { block::STICKY_PISTON } else { block::PISTON };
    base.is(b) && base.on(Prop::Extended) && facing(base) == facing(head)
}

pub fn head_can_stay(w: &World, s: State, p: BlockPos) -> bool {
    let base = w.get(p.rel(facing(s).opposite()));
    fits_base(s, base) || base.is(block::MOVING_PISTON) && facing(base) == facing(s)
}

pub fn head_removed(w: &mut World, s: State, p: BlockPos) {
    let at = p.rel(facing(s).opposite());
    if fits_base(s, w.get(at)) {
        w.destroy(at, true);
    }
}

pub fn head_neighbor(w: &mut World, s: State, p: BlockPos, source: u16) {
    if w.can_survive(s, p) {
        w.update_one(p.rel(facing(s).opposite()), source);
    }
}

/// The collision shape of a block a piston is moving, which is where the block is right now.
pub fn moving_shape(w: &World, p: BlockPos) -> Vec<[f64; 6]> {
    let Some(Data::Moving(m)) = w.block_data(p) else { return Vec::new() };
    let mut boxes = Vec::new();
    if !m.extending && m.source && is_piston(m.state) {
        boxes.extend_from_slice(m.state.with_bool(Prop::Extended, true).collision());
    }
    // What a piston is pushing right now is not stopped by the block that pushes it.
    if m.progress < 1.0 && w.pushing == Some(if m.extending { m.dir } else { m.dir.opposite() }) {
        return boxes;
    }
    let carried = if m.source {
        let short = m.extending != (1.0 - m.progress < 0.25);
        default_state(block::PISTON_HEAD).with(Prop::Facing, m.dir.id()).with_bool(Prop::Short, short)
    } else {
        m.state
    };
    let far = if m.extending { m.progress - 1.0 } else { 1.0 - m.progress } as f64;
    let (axis, by) = (m.dir.axis() as usize, if m.dir.positive() { far } else { -far });
    boxes.extend(carried.collision().iter().map(|b| {
        let mut b = *b;
        b[axis] += by;
        b[axis + 3] += by;
        b
    }));
    boxes
}

/// Whether `boxes` cover all of `part` (u0, v0, u1, v1).
fn covered(boxes: &[[f64; 4]], part: [f64; 4]) -> bool {
    let cuts = |a: usize| {
        let inner = boxes.iter().flat_map(|b| [b[a], b[a + 2]]).filter(|v| *v > part[a] && *v < part[a + 2]);
        let mut c: Vec<f64> = inner.chain([part[a], part[a + 2]]).collect();
        c.sort_by(f64::total_cmp);
        c.dedup();
        c.windows(2).map(|w| (w[0] + w[1]) / 2.0).collect::<Vec<_>>()
    };
    let vs = cuts(1);
    cuts(0).iter().all(|u| vs.iter().all(|v| boxes.iter().any(|b| b[0] < *u && *u < b[2] && b[1] < *v && *v < b[3])))
}

#[cold]
fn moving_firm(w: &World, p: BlockPos, face: Dir, support: Support) -> bool {
    let axis = face.axis() as usize;
    let (u, v) = [(1, 2), (0, 2), (0, 1)][axis];
    let at = if face.positive() { 1.0 - 1e-7 } else { 1e-7 };
    let slice: Vec<[f64; 4]> =
        moving_shape(w, p).iter().filter(|b| b[axis] <= at && at < b[axis + 3]).map(|b| [b[u], b[v], b[u + 3], b[v + 3]]).collect();
    let all = |parts: &[[f64; 4]]| parts.iter().all(|part| covered(&slice, part.map(|c| c / 16.0)));
    match support {
        // Exactly the whole face: something sticking out sideways spoils it.
        Support::Full => all(&[[0.0, 0.0, 16.0, 16.0]]) && slice.iter().all(|b| b.iter().all(|c| (0.0..=1.0).contains(c))),
        Support::Rigid => all(&[[0.0, 0.0, 16.0, 2.0], [0.0, 14.0, 16.0, 16.0], [0.0, 0.0, 2.0, 16.0], [14.0, 0.0, 16.0, 16.0]]),
        Support::Center => all(&[match axis {
            0 => [0.0, 7.0, 10.0, 9.0],
            1 => [7.0, 7.0, 9.0, 9.0],
            _ => [7.0, 0.0, 9.0, 10.0],
        }]),
    }
}

impl World {
    /// `isFaceSturdy` for the block `s` at `p`: whether that face can carry something.
    #[inline]
    pub fn firm(&self, s: State, p: BlockPos, face: Dir, support: Support) -> bool {
        if s.is(block::MOVING_PISTON) { moving_firm(self, p, face, support) } else { s.sturdy(face.id(), support) }
    }

    #[inline]
    pub fn firm_at(&self, p: BlockPos, face: Dir, support: Support) -> bool {
        self.firm(self.get(p), p, face, support)
    }
}
