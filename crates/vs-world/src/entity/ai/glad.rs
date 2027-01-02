//! Happy ghasts: those grown up drift about their home, come for a harness and hold still for whoever stands on them.
//! The young ones fly after players and other animals. Also how ghasts of both kinds see whether their way is free.

use super::*;
use crate::geo::{Aabb, expand};
use vs_data::ids::BlockTag;

/// Ticks a happy ghast still waits, so that players can get on or walk about on it.
pub fn waits(e: &Entity) -> i32 {
    wild::of(e).map_or(0, |w| w.state)
}

fn wait(e: &mut Entity, ticks: i32) {
    if (waits(e) > 0) != (ticks > 0) {
        e.needs_sync = true;
    }
    e.m().wild.get_or_insert_default().state = ticks;
}

/// Whether others bump into it and can stand on it.
pub fn carries(e: &Entity) -> bool {
    !e.is_baby() && !e.is_dead() && waits(e) > 0
}

/// `scanPlayerAboveGhast`.
fn has_guests(e: &Entity, w: &World) -> bool {
    let b = e.aabb();
    let deck = [b[0] - 1.0, b[4] - 1e-5f32 as f64, b[2] - 1.0, b[3] + 1.0, b[4] + (b[4] - b[1]) / 2.0, b[5] + 1.0];
    w.entities.players.iter().filter_map(|p| w.entities.get(*p)).filter(|p| !p.is_spectator()).any(|p| {
        let mut root = p;
        while let Some(v) = root.vehicle.and_then(|v| w.entities.get(v)) {
            root = v;
        }
        // The one that is asked is not in the arena just now.
        let aboard = root.kind == entity::HAPPY_GHAST || root.vehicle == Some(e.id);
        !aboard && (0..3).all(|a| root.pos[a] >= deck[a] && root.pos[a] < deck[a + 3])
    })
}

pub fn boarded(e: &mut Entity, w: &mut World) {
    if e.riders.len() == 1 {
        e.sound(w, sound::ENTITY_HAPPY_GHAST_HARNESS_GOGGLES_DOWN, 1.0, 1.0);
    }
    let ticks = if has_guests(e, w) { waits(e).min(10) } else { 0 };
    wait(e, ticks);
}

pub fn left(e: &mut Entity, w: &mut World) {
    wait(e, 10);
    if e.riders.is_empty() {
        e.m().bound = None;
        e.sound(w, sound::ENTITY_HAPPY_GHAST_HARNESS_GOGGLES_UP, 1.0, 1.0);
    }
}

/// At the end of every tick.
pub(super) fn tick(e: &mut Entity, w: &mut World) {
    let mut n = waits(e);
    if n > 0 && e.ticks > 60 {
        n -= 1;
    }
    if has_guests(e, w) {
        n = 10;
    }
    if n != waits(e) {
        wait(e, n);
    }
    e.sent.precise = n > 0;
    e.m().ropes = (e.m().ropes - 1).max(0);
    let hurt = e.living.as_ref().is_some_and(|l| l.health < e.attr(attr::MAX_HEALTH) as f32);
    if hurt && e.ticks % 20 == 0 {
        let clouds = w.env.dimension.kind() == vs_data::Dimension::Overworld && (192.33 - e.height as f64..=196.33).contains(&e.pos[1]);
        if e.ticks % 600 == 0 || clouds || w.falling_on(e.block()) != crate::climate::Fall::None {
            e.heal(1.0);
        }
    }
}

/// Whether a box that moves by `d` touches another one.
fn sweeps(b: &Aabb, d: V3, c: &Aabb) -> bool {
    let (mut from, mut to) = (0.0f64, 1.0f64);
    for a in 0..3 {
        let (before, behind) = (c[a] - b[a + 3] + 1e-7, c[a + 3] - b[a] - 1e-7);
        if d[a].abs() < 1e-9 {
            if before >= 0.0 || behind <= 0.0 {
                return false;
            }
            continue;
        }
        let (x, y) = (before / d[a], behind / d[a]);
        (from, to) = (from.max(x.min(y)), to.min(x.max(y)));
    }
    from < to
}

fn cells(b: &Aabb) -> impl Iterator<Item = BlockPos> {
    let n = |c: f64| c.floor() as i32;
    let (lo, hi) = ([n(b[0] + 1e-7), n(b[1] + 1e-7), n(b[2] + 1e-7)], [n(b[3] - 1e-7), n(b[4] - 1e-7), n(b[5] - 1e-7)]);
    (lo[0]..=hi[0]).flat_map(move |x| (lo[2]..=hi[2]).flat_map(move |z| (lo[1]..=hi[1]).map(move |y| BlockPos::new(x, y, z))))
}

/// `GhastMoveControl.canReach`. Careful ones also keep away from water, lava and whatever hurts.
pub(super) fn can_reach(e: &Entity, w: &World, d: V3, careful: bool) -> bool {
    let b = e.aabb();
    let end = crate::geo::shifted(b, d);
    if careful {
        let blocked = |p: BlockPos| {
            let s = w.get(p);
            !s.is_air() && (s.tag(BlockTag::HappyGhastAvoids) || s.is_water() || s.is_lava() || !s.collision().is_empty())
        };
        if cells(&grow(end, 1.0)).any(blocked) {
            return false;
        }
    }
    let (wet, hot) = (e.in_water(), e.in_lava());
    let cube = |p: BlockPos, top: f64| [p.x as f64, p.y as f64, p.z as f64, p.x as f64 + 1.0, p.y as f64 + top, p.z as f64 + 1.0];
    let steps = d.iter().fold(1.0f64, |m, c| m.max(c.abs())).ceil();
    let mut before = b;
    for i in 0..steps as i32 {
        let part = expand(crate::geo::shifted(b, scale(d, i as f64 / steps)), scale(d, 1.0 / steps));
        for p in cells(&part) {
            let s = w.get(p);
            if s.is_air() || overlap(&before, &cube(p, 1.0)) {
                continue;
            }
            if careful && (s.tag(BlockTag::HappyGhastAvoids) && sweeps(&b, d, &cube(p, 1.0)) || (s.is_water() && !wet || s.is_lava() && !hot) && sweeps(&b, d, &cube(p, 8.0 / 9.0))) {
                return false;
            }
            let at = p.corner();
            if s.collision().iter().any(|c| sweeps(&b, d, &crate::geo::shifted(*c, at))) {
                return false;
            }
        }
        before = part;
        if i == 0 {
            // What it is stuck in already does not count, but what the first step touches beyond that does.
            before = b;
        }
    }
    true
}

impl Ctl {
    /// `HappyGhastLookControl`.
    pub(super) fn look_glad(&mut self, e: &mut Entity) {
        if waits(e) > 0 {
            let r = e.yaw.rem_euclid(90.0);
            e.yaw -= if r >= 45.0 { r - 90.0 } else { r };
        } else if self.looking > 0 {
            self.looking -= 1;
            let d = sub(self.look, e.pos);
            e.yaw = -(mth::atan2(d[0], d[2]) as f32).to_degrees();
        } else {
            e.yaw = -(mth::atan2(e.vel[0], e.vel[2]) as f32).to_degrees();
        }
        e.head = e.yaw;
        if let Some(l) = &mut e.living {
            l.body_yaw = e.yaw;
        }
    }

    pub(super) fn move_glad(&mut self, e: &mut Entity, w: &World) {
        if let Some(l) = &mut e.living {
            l.input = [0.0; 3];
        }
        if waits(e) > 0 {
            self.step = Step::Wait;
            self.halt();
            e.vel = [0.0; 3];
            return;
        }
        self.push_ghost(e, w, true);
    }

    /// `GhastMoveControl`: a push towards the goal now and then.
    pub(super) fn push_ghost(&mut self, e: &mut Entity, w: &World, careful: bool) {
        if self.step != Step::Go {
            return;
        }
        self.hop -= 1;
        if self.hop >= 0 {
            return;
        }
        self.hop += e.rng.next_int_bounded(5) + 2;
        let d = sub(self.want, e.pos);
        if can_reach(e, w, d, careful) {
            e.vel = add(e.vel, scale(unit(d), e.attr(attr::FLYING_SPEED) * 5.0 / 3.0));
            e.needs_sync = true;
        } else {
            self.step = Step::Wait;
        }
    }
}

impl Turn<'_> {
    /// `checkRestriction`: where it belongs, and how far it goes from there.
    fn settle_home(&mut self) -> f64 {
        let far = if !self.e.is_baby() && self.e.gear(Gear::Body).is_empty() { 64 } else { 32 };
        if self.e.leash().is_none() {
            settle_bound(self.e, far, 16);
        }
        bound(self.e).map_or(far, |b| b.1) as f64
    }

    fn at_home(&self, p: V3, far: f64) -> bool {
        bound(self.e).is_none_or(|(h, _)| dist2(h.center(), p) < far * far)
    }

    /// The grown up: comes to whoever holds what it likes, and drifts about otherwise.
    pub(super) fn drift_about(&mut self, m: &mut Memo) {
        let far = self.settle_home();
        if (self.e.ticks + self.e.id) % 2 != 0 {
            return;
        }
        if m.who.is_none() {
            if m.a > 0 {
                m.a -= 1;
            } else {
                m.who = self.tempter();
            }
        } else {
            m.who = self.tempter();
            if m.who.is_none() {
                m.a = half(100);
                self.c.step = Step::Wait;
            }
        }
        if let Some(p) = m.who {
            let (neck, tilt) = (neck(self.e) + 20.0, self.tilt());
            self.watch(p, neck, tilt);
            if self.far(p) < 49.0 {
                self.c.step = Step::Wait;
            } else {
                let to = scale(sub(self.eyes_of(p), self.e.pos), self.e.rng.next_double());
                self.c.go(add(self.e.pos, to), 1.0);
            }
            return;
        }
        if self.c.step == Step::Go && (1.0..=3600.0).contains(&dist2(self.c.want, self.e.pos)) {
            return;
        }
        let to = self.somewhere_nice(far);
        self.c.go(to, 1.0);
    }

    /// `getSuitableFlyToPosition`: in the open, but with something within 16 blocks.
    fn somewhere_nice(&mut self, far: f64) -> V3 {
        let from = self.e.pos;
        let mut last = None;
        let any = |t: &mut Self| {
            let mut r = || ((t.e.rng.next_float() * 2.0 - 1.0) * 16.0) as f64;
            add(from, [r(), r(), r()])
        };
        for _ in 0..64 {
            let p = any(self);
            last = self.at_home(p, far).then_some(p);
            let Some(p) = last else { continue };
            let q = block_at(p);
            let mut arms = [q; 6];
            let near = |_| {
                Dir::ALL.iter().zip(&mut arms).any(|(d, p)| {
                    *p = p.rel(*d);
                    !self.w.get(*p).is_air()
                })
            };
            if self.w.get(q).is_air() && (1..16).any(near) {
                return p;
            }
        }
        let mut p = last.unwrap_or_else(|| any(self));
        let q = block_at(p);
        let top = self.w.height(crate::chunk::Height::MotionBlocking, q);
        if top < q.y && top > self.w.low() {
            p[1] = from[1] - (from[1] - p[1]).abs();
        }
        p
    }

    /// The young: after players, then after other animals, then wherever it likes. It finishes each trip first.
    pub(super) fn tag_along(&mut self, m: &mut Memo) {
        let far = self.settle_home();
        // Who is near, looked up once a second.
        if (self.e.ticks + self.e.id) % 20 == 0 {
            let (e, w, c) = (&*self.e, &*self.w, &mut *self.c);
            let mut near = |who: &Who, test: &dyn Fn(&Entity) -> bool| nearest(w, e, who, [16.0; 3], |t| !t.is_spectator() && test(t) && c.sees(w, e, t.id));
            m.a = near(&Who::Player, &|_| true).unwrap_or(-1);
            m.b = near(&Who::Any, &|t| t.tag(EntityTag::FollowableFriendlyMobs) && !t.is_baby()).unwrap_or(-1);
        }
        // They are so weak that they hardly move on a diagonal. After a while they give up.
        m.path -= 1;
        if m.path <= 0 {
            m.who = None;
            self.c.halt();
        }
        if let Some(t) = m.who {
            self.watch(t, 10.0, 40.0);
            let goal = self.w.entities.get(t).filter(|t| !t.is_spectator()).map(|_| block_at(self.eyes_of(t)));
            let Some(goal) = goal.filter(|g| steps(*g, self.e.block()) > 2 && !self.c.idle()) else {
                m.who = None;
                self.c.halt();
                return;
            };
            if dist2(goal.center(), m.at) > 4.0 {
                m.at = goal.center();
                self.fly_to(goal);
            }
            return;
        }
        if !self.c.idle() {
            return;
        }
        m.path = 150 + self.e.rng.next_int_bounded(101);
        for t in [m.a, m.b] {
            if t >= 0 && (9.0..289.0).contains(&self.far(t)) && self.w.entities.get(t).is_some() {
                let goal = block_at(self.eyes_of(t));
                (m.who, m.at) = (Some(t), goal.center());
                self.fly_to(goal);
                return;
            }
        }
        let look = self.e.look();
        if let Some(p) = self.fly_ahead(look, false, 10, 7).filter(|p| self.at_home(*p, far)) {
            self.c.to(self.e, self.w, p, 1.0);
        }
    }

    fn fly_to(&mut self, goal: BlockPos) {
        let p = self.c.plan(self.e, self.w, goal, 0);
        self.c.follow(self.e, self.w, p, 1.1);
    }
}

fn steps(a: BlockPos, b: BlockPos) -> i32 {
    (a.x - b.x).abs() + (a.y - b.y).abs() + (a.z - b.z).abs()
}
