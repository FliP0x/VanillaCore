//! The ender dragon: how it flies, fights and dies. The fight around it is in `fight.rs`.
//!
//! It is one entity to the server and nine to clients: the numbers after its own belong to its parts, and only
//! those can be hit.

use super::*;
use crate::chunk::Height;
use crate::geo::{Aabb, dot, len2};
use std::sync::atomic::{AtomicI8, Ordering::Relaxed};
use vs_data::ids::DamageTag;

pub const PARTS: i32 = 8;
const HEAD: usize = 0;
const NECK: usize = 1;
const BODY: usize = 2;
const TAIL: usize = 3;
const WINGS: [usize; 2] = [6, 7];
/// Width and height of head, neck, body, three pieces of tail and two wings.
const SIZES: [(f64, f64); 8] = [(1.0, 1.0), (3.0, 3.0), (5.0, 3.0), (2.0, 2.0), (2.0, 2.0), (2.0, 2.0), (4.0, 2.0), (4.0, 2.0)];

pub const CIRCLING: i32 = 0;
const STRAFING: i32 = 1;
const APPROACHING: i32 = 2;
const LANDING: i32 = 3;
const LEAVING: i32 = 4;
const FLAMING: i32 = 5;
const SCANNING: i32 = 6;
const ROARING: i32 = 7;
const CHARGING: i32 = 8;
const DYING: i32 = 9;
const HOVERING: i32 = 10;

type Node = [i32; 3];

pub struct Dragon {
    pub phase: i32,
    /// Ticks since it died.
    death: i32,
    /// Damage it took since it sat down.
    sat: f32,
    /// Height and direction during the last ticks, for the parts that trail behind.
    past: [(f64, f32); 64],
    head: Option<usize>,
    parts: [V3; 8],
    /// Which part is hit next, or none for the body.
    struck: AtomicI8,
    turn: f32,
    in_wall: bool,
    crystal: Option<i32>,
    nodes: Option<Vec<Node>>,
    /// Where it flies.
    to: Option<V3>,
    path: Option<(Vec<Node>, usize)>,
    clockwise: [bool; 2],
    first: bool,
    time: i32,
    flames: i32,
    prey: Option<i32>,
    cloud: Option<i32>,
}

crate::saved!(Dragon { phase, death, sat });

impl Default for Dragon {
    fn default() -> Self {
        Self {
            phase: HOVERING,
            death: 0,
            sat: 0.0,
            past: [(0.0, 0.0); 64],
            head: None,
            parts: [[0.0; 3]; 8],
            struck: AtomicI8::new(-1),
            turn: 0.0,
            in_wall: false,
            crystal: None,
            nodes: None,
            to: None,
            path: None,
            clockwise: [false; 2],
            first: true,
            time: 0,
            flames: 0,
            prey: None,
            cloud: None,
        }
    }
}

impl std::fmt::Debug for Dragon {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Dragon {{ phase: {} }}", self.phase)
    }
}

fn state(e: &Entity) -> Option<&Dragon> {
    mob::of(e)?.dragon.as_deref()
}

fn sits(phase: i32) -> bool {
    matches!(phase, FLAMING | SCANNING | ROARING | HOVERING)
}

fn part_box(p: V3, i: usize) -> Aabb {
    let (r, h) = (SIZES[i].0 / 2.0, SIZES[i].1);
    [p[0] - r, p[1], p[2] - r, p[0] + r, p[1] + h, p[2] + r]
}

/// The boxes of all parts.
pub fn boxes(e: &Entity) -> impl Iterator<Item = (usize, Aabb)> {
    state(e).into_iter().flat_map(|d| d.parts.iter().enumerate().map(|(i, p)| (i, part_box(*p, i))))
}

/// Says which part the next blow hits.
pub fn aim_at(e: &Entity, part: usize) {
    if let Some(d) = state(e) {
        d.struck.store(part as i8, Relaxed);
    }
}

/// The part that a line meets first, and where. The next blow goes there.
pub fn met(e: &Entity, margin: f64, a: V3, z: V3) -> Option<V3> {
    let hits = boxes(e).filter_map(|(i, b)| crate::geo::clip(std::iter::once(grow(b, margin)), a, z).map(|h| (h.0, i)));
    let (t, i) = hits.min_by(|x, y| x.0.total_cmp(&y.0))?;
    aim_at(e, i);
    Some(add(a, scale(sub(z, a), t)))
}

// ---- being hit ----

/// `EnderDragon.hurt`.
pub fn hurt(e: &mut Entity, w: &mut World, by: Harm, mut n: f32) -> bool {
    let Some(d) = e.m().dragon.as_mut() else { return false };
    let part = d.struck.swap(-1, Relaxed);
    if d.phase == DYING {
        return false;
    }
    if matches!(d.phase, FLAMING | SCANNING | ROARING) && data().damage_tag(DamageTag::CannotHurtPerchingEnderDragon, by.kind) {
        if let Some(o) = by.direct {
            w.with_entity(o, |_, o| o.ignite(20));
        }
        return false;
    }
    if part != HEAD as i8 && part != NECK as i8 {
        n = n / 4.0 + n.min(1.0);
    }
    if n < 0.01 {
        return false;
    }
    if by.foe(w).is_some_and(|f| f.player) || data().damage_tag(DamageTag::AlwaysHurtsEnderDragons, by.kind) {
        let before = health(e);
        e.hurt_living(w, by, n);
        let (lost, most) = (before - health(e), e.attr(attr::MAX_HEALTH) as f32);
        let Some(d) = e.m().dragon.as_mut() else { return true };
        if sits(d.phase) {
            d.sat += lost;
            if d.sat > 0.25 * most {
                d.sat = 0.0;
                change(e, w, LEAVING);
            }
        }
    }
    true
}

fn health(e: &Entity) -> f32 {
    e.living.as_ref().map_or(0.0, |l| l.health)
}

fn set_health(e: &mut Entity, n: f32) {
    if let Some(l) = &mut e.living {
        l.health = n;
    }
}

/// In the air it does not die at once, but flies to the middle first.
pub fn falls(e: &mut Entity, w: &mut World) -> bool {
    if state(e).is_none_or(|d| sits(d.phase)) {
        return false;
    }
    set_health(e, 1.0);
    change(e, w, DYING);
    true
}

pub fn holds_ground(e: &Entity) -> bool {
    state(e).is_some_and(|d| sits(d.phase))
}

/// `tickDeath`.
pub fn fade(e: &mut Entity, w: &mut World) {
    report(e, w);
    let Some(d) = e.m().dragon.as_mut() else { return };
    d.death += 1;
    let time = d.death;
    let first = w.fight.as_ref().is_some_and(|f| f.dragon == Some(e.uuid) && !f.killed_before);
    let xp = if first { 12000.0f32 } else { 500.0 };
    let drops = w.env.rules.mob_drops;
    if time > 150 && time % 5 == 0 && drops {
        w.spawn_experience(e.pos, (xp * 0.08).floor() as i32);
    }
    if time == 1 && !e.flags.silent {
        w.global_event(1028, e.block());
    }
    e.pos[1] += 0.1f32 as f64;
    e.m().dragon.iter_mut().for_each(|d| d.parts.iter_mut().for_each(|p| p[1] += 0.1f32 as f64));
    if time >= 200 {
        if drops {
            w.spawn_experience(e.pos, (xp * 0.2).floor() as i32);
        }
        gone(e, w);
        w.notice_at(vs_data::ids::game_event::ENTITY_DIE, e.pos, e, None);
    }
}

/// It is dead for good, also when a command did it.
pub fn gone(e: &mut Entity, w: &mut World) {
    e.removed = true;
    if let Some(mut f) = w.fight.take() {
        f.won(w, e);
        w.fight = Some(f);
    }
}

fn report(e: &Entity, w: &mut World) {
    if let Some(mut f) = w.fight.take() {
        f.hear(w, e, health(e) / e.attr(attr::MAX_HEALTH) as f32);
        w.fight = Some(f);
    }
}

/// One of the crystals it lives on was destroyed.
pub fn lost_crystal(e: &mut Entity, w: &mut World, crystal: i32, at: V3, by: &Harm) {
    let player = by.foe(w).filter(|f| f.player);
    let who = player.map(|f| f.id).or_else(|| closest(w, None, at, 0.0, false, |_| true));
    if state(e).is_some_and(|d| d.crystal == Some(crystal)) {
        aim_at(e, HEAD);
        let kind = if who.is_some() { damage::PLAYER_EXPLOSION } else { damage::EXPLOSION };
        hurt(e, w, Harm { kind, direct: Some(crystal), by: who, at: Some(at), dir: None, foe: player }, 10.0);
    }
    let fair = player.map_or(who.is_some(), |f| !f.invulnerable);
    if state(e).is_some_and(|d| d.phase == CIRCLING) && fair && let Some(p) = who {
        fly(e, w, |f| f.strafe(p));
    }
}

pub fn change(e: &mut Entity, w: &mut World, phase: i32) {
    fly(e, w, |f| f.enter(phase));
}

pub fn wake(e: &mut Entity) {
    e.m().dragon.get_or_insert_default().phase = CIRCLING;
}

// ---- senses ----

/// The nearest player it may fight, counted from `at`. A range of 0 has no end.
fn closest(w: &World, e: Option<&Entity>, at: V3, range: f64, see: bool, test: impl Fn(&Entity) -> bool) -> Option<i32> {
    if w.env.difficulty == 0 {
        return None;
    }
    let good = |t: &&Entity| {
        let fair = !t.is_dead() && !t.untouchable() && t.player().is_some_and(|p| !p.mode.invulnerable()) && test(t);
        let near = || {
            let Some(e) = e.filter(|_| range > 0.0) else { return true };
            let far = (range * visible(t, e.kind)).max(2.0);
            dist2(e.pos, t.pos) <= far * far
        };
        fair && near() && (!see || e.is_none_or(|e| crate::combat::sees(w, e, t)))
    };
    let all = w.entities.players.iter().filter_map(|p| w.entities.get(*p)).filter(good);
    all.min_by(|a, b| dist2(a.pos, at).total_cmp(&dist2(b.pos, at))).map(|t| t.id)
}

fn heading(yaw: f32) -> (f32, f32) {
    let a = (yaw * (std::f32::consts::PI / 180.0)) as f64;
    (mth::sin(a), mth::cos(a))
}

/// Above the pillar in the middle.
fn perch(w: &World) -> BlockPos {
    let p = crate::fight::MIDDLE;
    BlockPos::new(p.x, w.ground_height(p), p.z)
}

fn foot(p: BlockPos) -> V3 {
    [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5]
}

// ---- the graph it flies along ----

const LINKS: [u32; 24] = [
    6146, 8197, 8202, 16404, 32808, 32848, 65696, 131392, 131712, 263424, 526848, 525313, 1581057, 3166214, 2138120, 6373424, 4358208, 12910976, 9044480,
    9706496, 15216640, 13688832, 11763712, 8257536,
];

/// Three rings around the middle: twelve points outside, eight further in and four close by.
fn nodes(w: &World) -> Vec<Node> {
    use std::f32::consts::PI;
    let at = |i: i32| {
        let (r, step, n, up) = match i {
            0..12 => (60.0f32, PI / 12.0, i, 5),
            12..20 => (40.0, PI / 8.0, i - 12, 15),
            _ => (20.0, PI / 4.0, i - 20, 5),
        };
        let a = (2.0f32 * (-PI + step * n as f32)) as f64;
        let (x, z) = ((r * mth::cos(a)).floor() as i32, (r * mth::sin(a)).floor() as i32);
        [x, (w.ground_height(BlockPos::new(x, 0, z)) + up).max(73), z]
    };
    (0..24).map(at).collect()
}

fn apart(a: Node, b: Node) -> f32 {
    let d = [0, 1, 2].map(|i| (a[i] - b[i]) as f32);
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// The shortest way from one point to another, or to the closest that can be reached.
fn route(nodes: &[Node], from: usize, to: usize, low: usize, end: Option<Node>) -> Option<(Vec<Node>, usize)> {
    #[derive(Clone, Copy)]
    struct Seen {
        cost: f32,
        guess: f32,
        before: usize,
        open: bool,
        closed: bool,
    }
    let mut seen = [Seen { cost: 0.0, guess: 0.0, before: usize::MAX, open: false, closed: false }; 24];
    let left = |i: usize| apart(nodes[i], nodes[to]);
    (seen[from].guess, seen[from].open) = (left(from), true);
    let mut best = from;
    while let Some(at) = (0..24).filter(|i| seen[*i].open).min_by(|a, b| seen[*a].guess.total_cmp(&seen[*b].guess)) {
        if at == to {
            best = to;
            break;
        }
        if left(at) < left(best) {
            best = at;
        }
        (seen[at].open, seen[at].closed) = (false, true);
        for i in (low..24).filter(|i| LINKS[at] >> i & 1 != 0) {
            let cost = seen[at].cost + apart(nodes[at], nodes[i]);
            if !seen[i].closed && (!seen[i].open || cost < seen[i].cost) {
                seen[i] = Seen { cost, guess: cost + left(i), before: at, open: true, closed: false };
            }
        }
    }
    if best == from && from != to {
        return None;
    }
    let mut list: Vec<Node> = end.into_iter().collect();
    let mut at = best;
    while at != usize::MAX {
        list.push(nodes[at]);
        at = seen[at].before;
    }
    list.reverse();
    Some((list, 0))
}

// ---- flying ----

/// The dragon at work, with its state beside it.
struct Flight<'a> {
    e: &'a mut Entity,
    w: &'a mut World,
    d: &'a mut Dragon,
    /// How many crystals are left, if there is a fight at all.
    crystals: Option<i32>,
}

fn fly<R>(e: &mut Entity, w: &mut World, f: impl FnOnce(&mut Flight) -> R) -> R {
    let mut d = e.m().dragon.take().unwrap_or_default();
    let crystals = w.fight.as_ref().filter(|f| f.dragon == Some(e.uuid)).map(|f| f.crystals);
    let r = f(&mut Flight { e, w, d: &mut d, crystals });
    e.m().dragon = Some(d);
    r
}

impl Flight<'_> {
    fn enter(&mut self, phase: i32) {
        if self.d.phase == phase {
            return;
        }
        if let Some(c) = self.d.cloud.take().filter(|_| self.d.phase == FLAMING) {
            self.w.remove_later(c);
        }
        let d = &mut *self.d;
        d.phase = phase;
        (d.to, d.path, d.prey, d.time, d.first) = (None, None, None, 0, true);
        d.flames += (phase == FLAMING) as i32;
    }

    fn done(&self) -> bool {
        self.d.path.as_ref().is_some_and(|p| p.1 >= p.0.len())
    }

    fn no_path(&self) -> bool {
        self.d.path.is_none() || self.done()
    }

    fn low(&self) -> usize {
        if self.crystals.unwrap_or(0) == 0 { 12 } else { 0 }
    }

    /// `findClosestNode`.
    fn node(&mut self, at: V3) -> usize {
        let low = self.low();
        let w = &*self.w;
        let nodes = self.d.nodes.get_or_insert_with(|| nodes(w));
        let p = at.map(|c| c.floor() as i32);
        let far = |i: usize| {
            let d = [0, 1, 2].map(|k| (nodes[i][k] - p[k]) as f32);
            d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
        };
        (low..24).filter(|i| far(*i) < 10000.0).min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(0)
    }

    fn route(&mut self, from: usize, to: usize, end: Option<Node>) {
        let low = self.low();
        self.d.path = self.d.nodes.as_ref().and_then(|n| route(n, from, to, low, end));
        self.advance();
    }

    fn advance(&mut self) {
        if let Some(p) = &mut self.d.path {
            p.1 += 1;
        }
    }

    /// `navigateToNextPathNode`.
    fn next(&mut self) {
        let Some(at) = self.d.path.as_ref().and_then(|p| p.0.get(p.1).copied()) else { return };
        self.advance();
        let y = at[1] as f32 + self.e.rng.next_float() * 20.0;
        self.d.to = Some([at[0] as f64, y as f64, at[2] as f64]);
    }

    /// Whether it has come close to where it was going, or lost its way.
    fn arrived(&self) -> bool {
        let far = self.d.to.map_or(0.0, |t| dist2(t, self.e.pos));
        !(100.0..=22500.0).contains(&far)
    }

    /// Goes on around the middle, sometimes the other way.
    fn circle(&mut self, which: usize, outside: bool) {
        let at = self.node(self.e.pos);
        let mut to = at as i32;
        if self.e.rng.next_int_bounded(8) == 0 {
            self.d.clockwise[which] ^= true;
            to += 6;
        }
        to += if self.d.clockwise[which] { 1 } else { -1 };
        let to = if outside { to.rem_euclid(12) } else { (to - 12 & 7) + 12 };
        self.route(at, to as usize, None);
    }

    fn strafe(&mut self, t: i32) {
        self.enter(STRAFING);
        let Some(p) = self.w.entities.get(t).map(|t| t.pos) else { return };
        self.d.prey = Some(t);
        let (from, to) = (self.node(self.e.pos), self.node(p));
        let end = p.map(|c| c.floor() as i32);
        let far = (end[0] as f64 - self.e.pos[0]).hypot(end[2] as f64 - self.e.pos[2]);
        let up = (0.4f32 as f64 + far / 80.0 - 1.0).min(10.0);
        self.route(from, to, Some([end[0], (p[1] + up).floor() as i32, end[2]]));
        self.next();
    }

    /// `doServerTick` of each phase.
    fn act(&mut self) {
        match self.d.phase {
            CIRCLING if self.arrived() => self.circling(),
            STRAFING => self.strafing(),
            APPROACHING if self.arrived() => {
                if self.no_path() {
                    let from = self.node(self.e.pos);
                    let egg = perch(self.w);
                    let foe = closest(self.w, None, [egg.x as f64, egg.y as f64, egg.z as f64], 0.0, false, |_| true);
                    let to = match foe.and_then(|t| self.w.entities.get(t)).map(|t| t.pos) {
                        // From behind the player.
                        Some(p) => {
                            let d = unit([p[0], 0.0, p[2]]);
                            self.node([-d[0] * 40.0, 105.0, -d[2] * 40.0])
                        }
                        None => self.node([40.0, egg.y as f64, 0.0]),
                    };
                    self.route(from, to, Some([egg.x, egg.y, egg.z]));
                }
                self.next();
                if self.done() {
                    self.enter(LANDING);
                }
            }
            LANDING => {
                let w = &*self.w;
                let to = *self.d.to.get_or_insert_with(|| foot(perch(w)));
                if dist2(to, self.e.pos) < 1.0 {
                    self.d.flames = 0;
                    self.enter(SCANNING);
                }
            }
            LEAVING => {
                if !self.d.first && self.d.path.is_some() {
                    if dist2(perch(self.w).center(), self.e.pos) >= 100.0 {
                        self.enter(CIRCLING);
                    }
                    return;
                }
                self.d.first = false;
                let from = self.node(self.e.pos);
                let d = self.gaze();
                let to = self.node([-d[0] * 40.0, 105.0, -d[2] * 40.0]) as i32;
                let to = if self.crystals.unwrap_or(0) > 0 { to.rem_euclid(12) } else { (to - 12 & 7) + 12 };
                self.route(from, to as usize, None);
                self.next();
            }
            FLAMING => self.flaming(),
            SCANNING => self.scanning(),
            ROARING => {
                self.d.time += 1;
                if self.d.time > 40 {
                    self.enter(FLAMING);
                }
            }
            CHARGING => {
                if self.d.to.is_none() {
                    return self.enter(CIRCLING);
                }
                if self.d.time > 0 {
                    self.d.time += 1;
                    if self.d.time > 10 {
                        return self.enter(CIRCLING);
                    }
                }
                self.d.time += self.arrived() as i32;
            }
            DYING => {
                let w = &*self.w;
                let to = *self.d.to.get_or_insert_with(|| {
                    let p = crate::fight::MIDDLE;
                    foot(BlockPos::new(p.x, w.height(Height::MotionBlocking, p), p.z))
                });
                let far = dist2(to, self.e.pos);
                set_health(self.e, if (100.0..=22500.0).contains(&far) { 1.0 } else { 0.0 });
            }
            HOVERING => _ = self.d.to.get_or_insert(self.e.pos),
            _ => {}
        }
    }

    fn circling(&mut self) {
        if self.done() {
            let crystals = self.crystals.unwrap_or(0);
            if self.e.rng.next_int_bounded(crystals + 3) == 0 {
                return self.enter(APPROACHING);
            }
            let egg = perch(self.w);
            let foe = closest(self.w, None, [egg.x as f64, egg.y as f64, egg.z as f64], 0.0, false, |_| true);
            if let Some((t, at)) = foe.and_then(|t| Some((t, self.w.entities.get(t)?.pos))) {
                let far = dist2(egg.center(), at) / 512.0;
                if self.e.rng.next_int_bounded((far + 2.0) as i32) == 0 || self.e.rng.next_int_bounded(crystals + 2) == 0 {
                    return self.strafe(t);
                }
            }
        }
        if self.no_path() {
            self.circle(0, self.crystals.is_some());
        }
        self.next();
    }

    fn strafing(&mut self) {
        let prey = self.d.prey.and_then(|t| self.w.entities.get(t)).filter(|t| !t.is_dead());
        let Some((t, p, h)) = prey.map(|t| (t.id, t.pos, t.height as f64)) else { return self.enter(CIRCLING) };
        if self.done() {
            let far = (p[0] - self.e.pos[0]).hypot(p[2] - self.e.pos[2]);
            self.d.to = Some([p[0], p[1] + (0.4f32 as f64 + far / 80.0 - 1.0).min(10.0), p[2]]);
        }
        if self.arrived() {
            if self.no_path() {
                self.circle(1, self.crystals.unwrap_or(0) > 0);
            }
            self.next();
        }
        let seen = dist2(p, self.e.pos) < 4096.0 && self.w.entities.get(t).is_some_and(|t| crate::combat::sees(self.w, self.e, t));
        if !seen {
            self.d.time = (self.d.time - 1).max(0);
            return;
        }
        self.d.time += 1;
        if self.d.time < 5 || self.off_course(p) >= 10.0 {
            return;
        }
        let look = self.e.look();
        let m = self.d.parts[HEAD];
        let at = [m[0] - look[0], m[1] + SIZES[HEAD].1 * 0.5 + 0.5, m[2] - look[2]];
        if !self.e.flags.silent {
            self.w.level_event(None, 1017, self.e.block(), 0);
        }
        shot::fireball(self.w, entity::DRAGON_FIREBALL, at, sub([p[0], p[1] + h * 0.5, p[2]], at), Some(self.e.id), 0.0);
        self.enter(CIRCLING);
    }

    /// How many degrees it would have to turn to look at a place.
    fn off_course(&self, p: V3) -> f32 {
        let aim = unit([p[0] - self.e.pos[0], 0.0, p[2] - self.e.pos[2]]);
        let (s, c) = heading(self.e.yaw);
        let d = dot(unit([s as f64, 0.0, -c as f64]), aim) as f32;
        ((d as f64).acos() * 180.0 / std::f32::consts::PI as f64) as f32 + 0.5
    }

    fn scanning(&mut self) {
        self.d.time += 1;
        let y = self.e.pos[1];
        let near = closest(self.w, Some(self.e), self.e.pos, 20.0, true, |t| (t.pos[1] - y).abs() <= 10.0);
        if let Some(p) = near.and_then(|t| self.w.entities.get(t)).map(|t| t.pos) {
            if self.d.time > 25 {
                return self.enter(ROARING);
            }
            let off = self.off_course(p);
            if !(0.0..=10.0).contains(&off) {
                let m = self.d.parts[HEAD];
                let (x, z) = (p[0] - m[0], p[2] - m[2]);
                let by = wrap(180.0 - mth::atan2(x, z) * 180.0 / std::f32::consts::PI as f64 - self.e.yaw as f64).clamp(-100.0, 100.0);
                self.d.turn *= 0.8;
                let far = (x * x + z * z).sqrt() as f32 + 1.0;
                self.d.turn += by as f32 * (0.7 / far.min(40.0) / far);
                self.e.yaw += self.d.turn;
            }
        } else if self.d.time >= 100 {
            let foe = closest(self.w, Some(self.e), self.e.pos, 150.0, true, |_| true);
            self.enter(LEAVING);
            if let Some(p) = foe.and_then(|t| self.w.entities.get(t)).map(|t| t.pos) {
                self.enter(CHARGING);
                self.d.to = Some(p);
            }
        }
    }

    fn flaming(&mut self) {
        self.d.time += 1;
        if self.d.time >= 200 {
            return self.enter(if self.d.flames >= 4 { LEAVING } else { SCANNING });
        }
        if self.d.time != 10 {
            return;
        }
        let m = self.d.parts[HEAD];
        let look = unit([m[0] - self.e.pos[0], 0.0, m[2] - self.e.pos[2]]);
        let (x, z) = (m[0] + look[0] * 2.5, m[2] + look[2] * 2.5);
        let top = m[1] + SIZES[HEAD].1 * 0.5;
        let mut y = top;
        while self.w.get(block_at([x, y, z])).is_air() {
            y -= 1.0;
            if y < 0.0 {
                y = top;
                break;
            }
        }
        self.d.cloud = Some(shot::breath(self.w, [x, y.floor() + 1.0, z], Some(self.e.id), 5.0, 200, 0.0, 0));
    }

    /// `getHeadLookVector`.
    fn gaze(&self) -> V3 {
        let up = match self.d.phase {
            LANDING | LEAVING => {
                let far = (dist2(perch(self.w).center(), self.e.pos).sqrt() as f32 / 4.0).max(1.0);
                -(6.0 / far) * 1.5 * 5.0
            }
            p if sits(p) => -45.0,
            _ => self.e.pitch,
        };
        crate::entity::look_vector(self.e.yaw, up)
    }

    /// The speed limit up and down, and how sharply it turns.
    fn agility(&self) -> (f64, f32) {
        let fast = flat2(self.e.vel).sqrt() as f32 + 1.0;
        let turn = if self.d.phase == LANDING { fast.min(40.0) / fast } else { 0.7 / fast.min(40.0) / fast };
        let climb = match self.d.phase {
            CHARGING | DYING => 3.0,
            LANDING => 1.5,
            HOVERING => 1.0,
            _ => 0.6f32 as f64,
        };
        (climb, turn)
    }

    fn glide(&mut self, to: V3) {
        const RAD: f32 = std::f32::consts::PI / 180.0;
        let mut d = sub(to, self.e.pos);
        let far = len2(d);
        let flat = flat2(d).sqrt();
        let (climb, sharp) = self.agility();
        if flat > 0.0 {
            d[1] = (d[1] / flat).clamp(-climb, climb);
        }
        let e = &mut *self.e;
        e.vel[1] += d[1] * 0.1;
        e.yaw = wrap(e.yaw as f64) as f32;
        let aim = unit(sub(to, e.pos));
        let (s, c) = heading(e.yaw);
        let way = unit([s as f64, e.vel[1], -c as f64]);
        let good = ((dot(way, aim) as f32 + 0.5) / 1.5).max(0.0);
        if d[0].abs() > 1.0e-5f32 as f64 || d[2].abs() > 1.0e-5f32 as f64 {
            let by = wrap((180.0 - mth::atan2(d[0], d[2]) as f32 * (180.0 / std::f32::consts::PI) - e.yaw) as f64) as f32;
            self.d.turn = self.d.turn * 0.8 + by.clamp(-50.0, 50.0) * sharp;
            e.yaw += self.d.turn * 0.1;
        }
        let span = (2.0 / (far + 1.0)) as f32;
        let push = (0.06 * (good * span + (1.0 - span))) as f64;
        let a = (e.yaw * RAD) as f64;
        e.vel[0] += mth::sin(a) as f64 * push;
        e.vel[2] -= mth::cos(a) as f64 * push;
        // Nothing stands in its way.
        e.pos = add(e.pos, if self.d.in_wall { scale(e.vel, 0.8f32 as f64) } else { e.vel });
        let slide = 0.8 + 0.15 * (dot(unit(e.vel), way) + 1.0) / 2.0;
        e.vel = [e.vel[0] * slide, e.vel[1] * 0.91f32 as f64, e.vel[2] * slide];
    }

    fn before(&self, ticks: usize) -> (f64, f32) {
        self.d.past[(self.d.head.unwrap_or(0) + 64 - ticks) & 63]
    }

    fn place(&mut self, i: usize, by: [f32; 3], up: f64) {
        self.d.parts[i] = add(self.e.pos, [by[0] as f64, by[1] as f64 + up, by[2] as f64]);
    }

    /// The rest of `aiStep`: everything but flying.
    fn follow(&mut self) {
        const RAD: f32 = std::f32::consts::PI / 180.0;
        let yaw = self.e.yaw;
        self.e.head = yaw;
        if let Some(l) = &mut self.e.living {
            l.body_yaw = yaw;
        }
        let tilt = ((self.before(5).0 - self.before(10).0) as f32 * 10.0 * RAD) as f64;
        let (ct, st) = (mth::cos(tilt), mth::sin(tilt));
        let (s, c) = heading(yaw);
        self.place(BODY, [s * 0.5, 0.0, -c * 0.5], 0.0);
        self.place(WINGS[0], [c * 4.5, 0.0, s * 4.5], 2.0);
        self.place(WINGS[1], [c * -4.5, 0.0, s * -4.5], 2.0);
        if self.e.living.as_ref().is_some_and(|l| l.hurt_time <= 0) {
            WINGS.into_iter().for_each(|i| self.flap_away(i));
            [HEAD, NECK].into_iter().for_each(|i| self.bite(i));
        }
        let a = (yaw * RAD - self.d.turn * 0.01) as f64;
        let (hs, hc) = (mth::sin(a), mth::cos(a));
        let up = if sits(self.d.phase) { -1.0 } else { (self.before(5).0 - self.before(0).0) as f32 };
        self.place(HEAD, [hs * 6.5 * ct, up + st * 6.5, -hc * 6.5 * ct], 0.0);
        self.place(NECK, [hs * 5.5 * ct, up + st * 5.5, -hc * 5.5 * ct], 0.0);
        let mid = self.before(5);
        for i in 0..3 {
            let then = self.before(12 + i * 2);
            let turn = yaw * RAD + wrap((then.1 - mid.1) as f64) as f32 * RAD;
            let (ts, tc) = (mth::sin(turn as f64), mth::cos(turn as f64));
            let far = (i + 1) as f32 * 2.0;
            let y = then.0 - mid.0 - ((far + 1.5) * st) as f64 + 1.5;
            self.place(TAIL + i, [-(s * 1.5 + ts * far) * ct, 0.0, (c * 1.5 + tc * far) * ct], y);
        }
        let mut wall = false;
        for i in [HEAD, NECK, BODY] {
            wall |= self.crash(part_box(self.d.parts[i], i));
        }
        self.d.in_wall = wall;
    }

    fn victims(&self, b: &Aabb) -> Vec<i32> {
        self.w.entities.find(b, |o| o.living.is_some() && !o.is_dead() && !o.removed && !o.player().is_some_and(|p| p.mode.invulnerable()) && !self.w.spares(self.e, o))
    }

    /// The wings throw everything away from the body.
    fn flap_away(&mut self, i: usize) {
        let b = inflate(part_box(self.d.parts[i], i), [4.0, 2.0, 4.0]);
        let b = [b[0], b[1] - 2.0, b[2], b[3], b[4] - 2.0, b[5]];
        let m = self.d.parts[BODY];
        let by = Harm::from(damage::MOB_ATTACK, self.e);
        let calm = sits(self.d.phase);
        for id in self.victims(&b) {
            self.w.with_entity(id, |w, o| {
                let (x, z) = (o.pos[0] - m[0], o.pos[2] - m[2]);
                let far = (x * x + z * z).max(0.1);
                o.push([x / far * 4.0, 0.2f32 as f64, z / far * 4.0]);
                if !calm && o.living.as_ref().is_some_and(|l| l.attacked_at < o.ticks - 2) {
                    w.lending(self.e, |w| o.hurt(w, by, 5.0));
                }
            });
        }
    }

    fn bite(&mut self, i: usize) {
        let b = grow(part_box(self.d.parts[i], i), 1.0);
        let by = Harm::from(damage::MOB_ATTACK, self.e);
        for id in self.victims(&b) {
            self.w.with_entity(id, |w, o| w.lending(self.e, |w| o.hurt(w, by, 10.0)));
        }
    }

    /// `checkWalls`: it breaks what it touches. Returns whether something withstands.
    fn crash(&mut self, b: Aabb) -> bool {
        let c = b.map(|c| c.floor() as i32);
        let (mut wall, mut broke) = (false, false);
        for x in c[0]..=c[3] {
            for y in c[1]..=c[4] {
                for z in c[2]..=c[5] {
                    let p = BlockPos::new(x, y, z);
                    let s = self.w.get(p);
                    if s.is_air() || s.tag(T::DragonTransparent) {
                        continue;
                    }
                    if !s.tag(T::DragonImmune) && self.w.griefing(p) {
                        broke |= self.w.remove(p, false);
                    } else {
                        wall = true;
                    }
                }
            }
        }
        if broke {
            let mut r = |a: usize| c[a] + self.e.rng.next_int_bounded(c[a + 3] - c[a] + 1);
            let p = BlockPos::new(r(0), r(1), r(2));
            self.w.level_event(None, 2008, p, 0);
        }
        wall
    }

    /// `checkCrystals`: the closest crystal heals it.
    fn feed(&mut self) {
        if let Some(c) = self.d.crystal {
            if self.w.entities.get(c).is_none() {
                self.d.crystal = None;
            } else if self.e.ticks % 10 == 0 && health(self.e) < self.e.attr(attr::MAX_HEALTH) as f32 {
                self.e.heal(1.0);
            }
        }
        if self.e.rng.next_int_bounded(10) == 0 {
            let (p, mut best) = (self.e.pos, None);
            self.w.entities.visit(&grow(self.e.aabb(), 32.0), |o| {
                let far = dist2(o.pos, p);
                if o.kind == entity::END_CRYSTAL && best.is_none_or(|b: (f64, i32)| far < b.0) {
                    best = Some((far, o.id));
                }
                true
            });
            self.d.crystal = best.map(|b| b.1);
        }
    }

    fn step(&mut self) {
        self.feed();
        if self.e.has_bit(bit::NO_AI) {
            return;
        }
        self.e.yaw = wrap(self.e.yaw as f64) as f32;
        let now = (self.e.pos[1], self.e.yaw);
        match self.d.head {
            Some(h) => self.d.head = Some(h + 1 & 63),
            None => (self.d.head, self.d.past) = (Some(0), [now; 64]),
        }
        self.d.past[self.d.head.unwrap_or(0)] = now;
        let phase = self.d.phase;
        self.act();
        if self.d.phase != phase {
            self.act();
        }
        if let Some(to) = self.d.to {
            self.glide(to);
        }
        self.follow();
    }
}

fn wrap(a: f64) -> f64 {
    let a = (a + 180.0).rem_euclid(360.0) - 180.0;
    if a.is_finite() { a } else { 0.0 }
}

pub fn tick(e: &mut Entity, w: &mut World) {
    e.no_physics = true;
    if let Some(d) = state(e) {
        // Something else may have been in the way of what was aimed at it.
        d.struck.store(-1, Relaxed);
    }
    e.base_tick(w);
    if !e.is_dead() {
        let n = e.rng.next_int_bounded(1000);
        let m = e.m();
        m.quiet += 1;
        if n < m.quiet - 1 {
            m.quiet = -80;
            e.voice(w, Voice::Ambient);
        }
    }
    e.tick_living(w);
    if e.removed || e.is_dead() {
        return;
    }
    fly(e, w, |f| f.step());
    if !e.removed {
        report(e, w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring() -> Vec<Node> {
        use std::f32::consts::PI;
        let at = |i: i32| {
            let (r, step, n) = if i < 12 { (60.0f32, PI / 12.0, i) } else if i < 20 { (40.0, PI / 8.0, i - 12) } else { (20.0, PI / 4.0, i - 20) };
            let a = (2.0f32 * (-PI + step * n as f32)) as f64;
            [(r * mth::cos(a)).floor() as i32, 73, (r * mth::sin(a)).floor() as i32]
        };
        (0..24).map(at).collect()
    }

    #[test]
    fn links_go_both_ways() {
        for (a, l) in LINKS.iter().enumerate() {
            (0..24).filter(|b| l >> b & 1 != 0).for_each(|b| assert!(LINKS[b] >> a & 1 != 0, "{a} {b}"));
        }
    }

    #[test]
    fn neighbours_are_one_step_apart() {
        let n = ring();
        let (p, next) = route(&n, 3, 4, 0, None).unwrap();
        assert_eq!((p, next), (vec![n[3], n[4]], 0));
    }

    #[test]
    fn the_outer_ring_is_closed_without_crystals() {
        let n = ring();
        let (p, _) = route(&n, 12, 16, 12, Some([0, 65, 0])).unwrap();
        assert_eq!((p[0], p[p.len() - 1], p[p.len() - 2]), (n[12], [0, 65, 0], n[16]));
        assert!(p[..p.len() - 1].iter().all(|q| !n[..12].contains(q)));
    }
}
