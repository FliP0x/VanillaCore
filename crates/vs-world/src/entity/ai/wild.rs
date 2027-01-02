//! What sets goats, frogs, armadillos, sniffers, axolotls, allays, copper golems and camels apart.
//!
//! Each of these is one goal that keeps its own state, so that nothing is looked up while nothing happens.

use super::*;
use crate::blocks::container::{self, Holder};
use crate::entity::Pose;
use crate::entity::physics::Mover3;
use crate::loot::Case;

/// Ticks until a new frog notices that it is in water.
const UNAWARE: i32 = 10;

/// State that goes beyond what goals remember.
#[derive(Debug, Default)]
pub struct Wild {
    /// What the player sees: rolled up, digging, reaching into a chest.
    pub state: i32,
    /// Ticks spent like that.
    since: i32,
    /// Ticks until the main habit and until the next long jump.
    cool: i32,
    leap: i32,
    /// Ticks for which an armadillo stays rolled up, or an axolotl plays dead.
    pub danger: i32,
    spot: Option<BlockPos>,
    /// Whom a plugin wants a goat to ram.
    pub prey: Option<i32>,
    /// Places already seen to, and those out of reach.
    seen: Vec<BlockPos>,
    lost: Vec<BlockPos>,
    /// The player an allay belongs to, and the note block it listens to.
    pub likes: Option<u128>,
    note: Option<BlockPos>,
    note_for: i32,
    pub dances: bool,
    disc: Option<BlockPos>,
    pub twins: i32,
    /// When a copper golem turns greener. Below zero: never.
    pub greens_at: i64,
    pub seed_at: i32,
    /// When a camel sat down, as a negative number, or stood up.
    pub posed_at: i64,
    begun: bool,
    /// Whom it looks at, and what it made up its mind to do next.
    pub gaze: Option<i32>,
    mood: Mood,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Mood {
    #[default]
    None,
    Sit,
    Croak,
    Scent,
    Sniff,
}

crate::saved!(Wild { state, cool, leap, danger, seen, likes, note, note_for, twins, greens_at });

/// `Camel.refuseToMove`: it sits, or is about to sit down or stand up.
pub(super) fn lies(e: &Entity, w: &World) -> bool {
    let Some(x) = mob::of(e).and_then(|m| m.wild.as_ref()).filter(|_| matches!(e.kind, entity::CAMEL | entity::CAMEL_HUSK)) else { return false };
    let sits = x.posed_at < 0;
    sits || w.env.game_time - x.posed_at.abs() < 52
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Does {
    Ram,
    Leap { high: i32, wide: i32, frog: bool },
    Tongue,
    Spawn,
    Croak,
    Ashore { far: i32, speed: f64 },
    BallUp,
    Dig,
    PlayDead,
    Hunt,
    IntoWater,
    Serve,
    Carry,
    Sit,
    /// What it does while there is nothing to do: walks about, walks up to whom it looks at, rests, or one of its habits.
    Mull { speed: f64 },
    /// Happy ghasts, grown up and young.
    Drift,
    Tag,
}

/// States of a sniffer.
mod nose {
    pub const IDLE: i32 = 0;
    pub const HAPPY: i32 = 1;
    pub const SCENTING: i32 = 2;
    pub const SNIFFING: i32 = 3;
    pub const SEARCHING: i32 = 4;
    pub const DIGGING: i32 = 5;
    pub const RISING: i32 = 6;
}

/// States of an armadillo.
mod ball {
    pub const IDLE: i32 = 0;
    pub const ROLLING: i32 = 1;
    pub const SCARED: i32 = 2;
    pub const UNROLLING: i32 = 3;
}

pub fn of(e: &Entity) -> Option<&Wild> {
    mob::of(e)?.wild.as_deref()
}

pub fn of_mut(e: &mut Entity) -> Option<&mut Wild> {
    mob::of_mut(e)?.wild.as_deref_mut()
}

/// A goat or frog that did not go through `finalizeSpawn` has nothing to wait for.
pub fn unprepared(e: &mut Entity) {
    if matches!(e.kind, entity::GOAT | entity::FROG) {
        e.m().wild.get_or_insert_default().begun = true;
    }
}

pub fn has_habits(kind: u16) -> bool {
    use entity::*;
    matches!(kind, GOAT | FROG | ARMADILLO | SNIFFER | AXOLOTL | ALLAY | COPPER_GOLEM | CAMEL)
}

fn between(r: &mut impl RandomSource, a: i32, b: i32) -> i32 {
    a + r.next_int_bounded(b - a + 1)
}

impl Turn<'_> {
    fn wild(&mut self) -> &mut Wild {
        self.e.m().wild.get_or_insert_default()
    }

    fn busy_breeding(&mut self) -> bool {
        self.e.m().love > 0
    }

    fn afraid(&self) -> bool {
        self.e.living.as_ref().and_then(|l| l.last_harm).is_some_and(|h| self.e.ticks - h.1 <= 40)
    }

    fn state(&mut self, s: i32) {
        let w = self.wild();
        (w.state, w.since) = (s, 0);
    }

    pub(super) fn noise(&mut self, s: u16) {
        self.e.sound(self.w, s, 1.0, 1.0);
    }

    /// Whether a mob of this kind could stand here without trouble.
    fn footing(&self, p: BlockPos) -> bool {
        self.w.get(p.rel(Dir::Down)).solid_render() && path::cost(self.e.kind, path::way_at(self.w, p.x, p.y, p.z)) == 0.0
    }

    /// Whether there is a way, without setting out.
    pub(super) fn can_reach(&mut self, p: BlockPos, reach: i32) -> bool {
        let (old, target) = (self.c.nav.path.take(), self.c.nav.target.take());
        let yes = self.c.plan(self.e, self.w, p, reach).is_some_and(|p| p.reached);
        (self.c.nav.path, self.c.nav.target) = (old, target);
        yes
    }

    pub(super) fn set_out(&mut self, p: BlockPos, reach: i32, speed: f64) -> bool {
        let way = self.c.plan(self.e, self.w, p, reach);
        self.c.follow(self.e, self.w, way, speed)
    }

    pub(super) fn wild_wants(&mut self, d: Does, m: &mut Memo) -> bool {
        match d {
            Does::Ram => {
                if let Some(t) = self.wild().prey.take().filter(|t| self.w.entities.get(*t).is_some_and(|t| !t.is_dead())) {
                    (m.who, m.a) = (Some(t), 4);
                    return true;
                }
                if self.wild().cool > 0 || self.busy_breeding() || self.afraid() {
                    return false;
                }
                let far = range(self.e);
                let grief = self.w.env.rules.mob_griefing;
                let (e, w, c) = (&*self.e, &*self.w, &mut *self.c);
                let who = Who::Any;
                m.who = nearest(w, e, &who, [far; 3], |t| t.kind != entity::GOAT && (grief || t.kind != entity::ARMOR_STAND) && w.env.border().has_box(&t.aabb()) && good_target(c, w, e, t.id, far, true));
                m.a = 0;
                if self.ram_place(m) {
                    return true;
                }
                self.e.event(self.w, 59);
                let n = if self.e.m().look == 1 { 100 } else { 600 };
                self.wild().cool = n;
                false
            }
            Does::Leap { .. } => {
                if self.wild().leap > 0 || self.busy_breeding() || self.afraid() || !self.c.idle() {
                    return false;
                }
                let ok = self.e.on_ground && !self.e.in_water() && !self.e.in_lava() && !self.w.get(self.e.block()).is(block::HONEY_BLOCK);
                if !ok {
                    self.rest_from_leaps(true);
                }
                ok
            }
            Does::Tongue => {
                if (self.e.ticks + self.e.id) % 10 != 0 || self.busy_breeding() || self.afraid() {
                    return false;
                }
                let me = self.e.pos;
                let (e, w, c) = (&*self.e, &*self.w, &mut *self.c);
                let who = nearest(w, e, &Who::Any, [10.0; 3], |t| edible(t) && dist2(t.pos, me) <= 100.0 && c.sees(w, e, t.id));
                let Some(t) = who else { return false };
                if m.a == t && self.e.ticks < m.b {
                    return false;
                }
                let at = self.w.entities.get(t).map(|t| (t.block(), t.pos)).unwrap_or_default();
                let p = self.c.plan(self.e, self.w, at.0, 0);
                let near = p.as_ref().is_some_and(|p| p.nodes.last().is_some_and(|n| dist2(add(n.0.corner(), [0.5, 0.0, 0.5]), at.1) < 1.75 * 1.75) || p.reached);
                if !near && dist2(me, at.1) >= 1.75 * 1.75 {
                    // Out of reach: left alone for five seconds.
                    (m.a, m.b) = (t, self.e.ticks + 100);
                    return false;
                }
                m.who = Some(t);
                true
            }
            Does::Spawn => self.e.has_bit(bit::HAS_EGG),
            Does::Croak => self.c.idle() && !self.e.in_water() && self.e.pose == Pose::Standing && self.in_mood(Mood::Croak),
            Does::Ashore { far, .. } => {
                let now = self.e.ticks;
                if !self.c.idle() || !self.w.get(self.e.block()).is_water() {
                    return false;
                }
                // It takes a moment to notice the water. Until then it looks for land the way it does ashore.
                let far = if now < UNAWARE {
                    6
                } else {
                    // Asking too early puts it off once more, as in the original. So swimmers seldom come ashore.
                    let early = now < m.b;
                    m.b = now + 60;
                    if early {
                        return false;
                    }
                    far
                };
                self.near_place(far, |w, p| !w.get(p).has_fluid() && !w.get(p).solid() && w.get(p.rel(Dir::Down)).sturdy(Dir::Up.id(), vs_data::Support::Full))
                    .is_some_and(|p| {
                        m.at = p.corner();
                        true
                    })
            }
            Does::IntoWater => {
                let now = self.e.ticks;
                if self.w.get(self.e.block()).is_water_source() || !self.c.idle() {
                    return false;
                }
                if now < m.b {
                    m.b = now + 22;
                    return false;
                }
                m.b = now + 40;
                // Open water before water under something.
                let covered = std::cell::Cell::new(None);
                let at = self.e.pos;
                let open = self.near_place(6, |w, p| {
                    let s = w.get(p);
                    if !s.is_liquid_block() || !s.is_water_source() {
                        return false;
                    }
                    if w.get(p.rel(Dir::Up)).is_air() {
                        return true;
                    }
                    if covered.get().is_none() && dist2(p.center(), at) >= 1.5 * 1.5 {
                        covered.set(Some(p));
                    }
                    false
                });
                open.or(covered.get()).is_some_and(|p| {
                    m.at = p.corner();
                    true
                })
            }
            Does::BallUp => self.wild().danger > 0 && self.e.on_ground && self.can_ball_up(),
            Does::Dig => {
                let state = self.wild().state;
                if state == nose::DIGGING || state == nose::SEARCHING {
                    self.state(nose::IDLE);
                }
                let mood = self.wild().mood;
                if !matches!(mood, Mood::Scent | Mood::Sniff) || !self.c.idle() {
                    return false;
                }
                let ok = !self.afraid() && !self.busy_breeding() && (mood == Mood::Scent || !self.e.is_baby() && self.wild().cool <= 0 && self.may_sniff());
                if !ok {
                    self.wild().mood = Mood::None;
                }
                ok
            }
            Does::PlayDead => self.wild().danger > 0 && self.e.in_water(),
            Does::Hunt => {
                if (self.e.ticks + self.e.id) % 10 != 0 || self.busy_breeding() {
                    return false;
                }
                let hungry = self.wild().cool <= 0;
                let me = self.e.pos;
                let (e, w, c) = (&*self.e, &*self.w, &mut *self.c);
                m.who = nearest(w, e, &Who::Any, [8.0; 3], |t| {
                    dist2(t.pos, me) <= 64.0
                        && t.in_water()
                        && (t.tag(EntityTag::AxolotlAlwaysHostiles) || hungry && t.tag(EntityTag::AxolotlHuntTargets))
                        && good_target(c, w, e, t.id, 8.0, true)
                });
                m.who.is_some()
            }
            Does::Serve => !self.afraid(),
            Does::Drift => !self.e.is_baby(),
            Does::Tag => self.e.is_baby(),
            Does::Carry => self.wild().cool <= 0 && !self.afraid() && self.e.leash().is_none(),
            Does::Sit => {
                let idle = !self.e.in_water() && self.e.on_ground && self.e.riders.is_empty() && self.e.leash().is_none();
                idle && self.c.idle() && self.wild().cool <= 0 && self.in_mood(Mood::Sit)
            }
            Does::Mull { .. } => self.mull(m),
        }
    }

    pub(super) fn wild_goes_on(&mut self, d: Does, m: &mut Memo) -> bool {
        match d {
            Does::Ram => m.who.is_some_and(|t| m.a == 2 || self.w.entities.get(t).is_some_and(|t| !t.is_dead())) && m.a != 3 && m.b < 200,
            Does::Leap { .. } => m.a < 3,
            Does::Tongue => m.a >= 0 && m.a < 3 && m.b < 100 && !self.afraid() && alive(self.w, m.who).is_some(),
            Does::Spawn => self.e.has_bit(bit::HAS_EGG),
            Does::Croak => m.a < 60 && !self.afraid(),
            Does::Ashore { .. } | Does::IntoWater => m.path > 0 && !self.c.idle(),
            Does::BallUp => self.wild().state != ball::IDLE && self.can_ball_up(),
            Does::Dig => self.wild().state != nose::IDLE && !self.afraid(),
            Does::PlayDead => self.wild().danger > 0 && self.e.in_water(),
            Does::Hunt => m.b < 600 && alive(self.w, m.who).is_some_and(Entity::in_water),
            Does::Serve => !self.afraid(),
            Does::Carry => self.wild().cool <= 0 && !self.afraid() && self.e.leash().is_none(),
            Does::Drift => !self.e.is_baby(),
            Does::Tag => self.e.is_baby(),
            Does::Sit => self.wild().state == 1 || self.wild().since < 52,
            Does::Mull { .. } => self.e.ticks < m.a && !self.c.idle() && m.who.is_none_or(|p| self.steps_to(p) > 3),
        }
    }

    pub(super) fn wild_begin(&mut self, d: Does, m: &mut Memo) {
        match d {
            // Because a plugin says so, at once and without a run-up.
            Does::Ram if m.a == 4 => {
                let Some(at) = m.who.and_then(|t| self.w.entities.get(t)).map(|t| t.pos) else { return };
                let me = self.e.pos;
                let d = unit([me[0] - at[0], 0.0, me[2] - at[2]]);
                (m.a, m.b, m.at) = (2, 0, at);
                (m.c, m.path) = ((d[0] * 1000.0) as i32, (d[2] * 1000.0) as i32);
                self.c.to(self.e, self.w, at, 3.0);
            }
            Does::Ram => (m.a, m.b, m.c) = (1, 0, -1),
            Does::Leap { high, wide, frog } => {
                self.c.halt();
                (m.a, m.b, m.at) = (0, 0, self.e.pos);
                let list = self.landings(high, wide, frog);
                self.c.landings = list;
            }
            Does::Tongue => {
                (m.a, m.b, m.c) = (0, 0, 0);
                self.e.m().target = m.who;
                self.towards_prey(m);
            }
            Does::Croak => {
                m.a = 0;
                self.c.halt();
                self.e.pose = Pose::Croaking;
            }
            Does::Ashore { speed, .. } => {
                m.path = half(150 + self.e.rng.next_int_bounded(101));
                self.set_out(block_at(m.at), 1, if self.e.ticks < UNAWARE { 1.0 } else { speed });
            }
            Does::IntoWater => {
                m.path = half(150 + self.e.rng.next_int_bounded(101));
                self.set_out(block_at(m.at), 0, 0.15);
            }
            Does::BallUp => {
                self.c.halt();
                self.e.m().love = 0;
                self.noise(sound::ENTITY_ARMADILLO_ROLL);
                self.act();
                self.state(ball::ROLLING);
                m.a = 0;
            }
            Does::Dig => {
                self.c.halt();
                let sniffs = self.wild().mood == Mood::Sniff;
                self.wild().mood = Mood::None;
                self.noise(if sniffs { sound::ENTITY_SNIFFER_SNIFFING } else { sound::ENTITY_SNIFFER_SCENTING });
                self.state(if sniffs { nose::SNIFFING } else { nose::SCENTING });
                m.a = between(&mut self.e.rng, 40, 80);
            }
            Does::PlayDead => {
                self.c.halt();
                crate::rare::because("axolotl", || self.e.add_effect(self.w, effect::REGENERATION, 200, 0));
            }
            Does::Hunt => (m.a, m.b, m.c) = (0, 0, 0),
            Does::Carry => {
                let w = self.wild();
                (w.spot, w.since, w.state) = (None, 0, 0);
                m.a = 0;
            }
            Does::Sit => {
                self.c.halt();
                self.noise(sound::ENTITY_CAMEL_SIT);
                self.act();
                self.state(1);
                let now = self.w.env.game_time.max(1);
                self.wild().posed_at = -now;
                self.e.pose = Pose::Sitting;
                m.a = 400;
                // From then on it either gets up or rests a little longer.
                while self.e.rng.next_bool() {
                    m.a += between(&mut self.e.rng, 30, 60);
                }
            }
            Does::Mull { speed } => {
                m.a = self.e.ticks + between(&mut self.e.rng, 150, 250);
                m.path = 10;
                match m.who {
                    Some(p) => _ = self.c.to_entity(self.e, self.w, p, 0, speed),
                    None => _ = self.set_out(block_at(m.at), 0, speed),
                }
            }
            Does::Spawn | Does::Serve => m.path = 0,
            Does::Drift => (m.who, m.a, m.path) = (None, 0, 0),
            Does::Tag => (m.who, m.a, m.b, m.path) = (None, -1, -1, 0),
        }
    }

    pub(super) fn wild_end(&mut self, d: Does, m: &mut Memo) {
        match d {
            Does::Ram => {
                self.e.event(self.w, 59);
                self.c.halt();
                let screams = self.e.m().look == 1;
                let n = match (m.a == 3, screams) {
                    (true, true) => between(&mut self.w.rng, 100, 300),
                    (true, false) => between(&mut self.w.rng, 600, 6000),
                    (false, true) => 100,
                    (false, false) => 600,
                };
                self.wild().cool = n;
            }
            Does::Leap { .. } => {
                if m.a != 3 {
                    self.rest_from_leaps(true);
                }
                self.glide(false);
                self.c.landings = Vec::new();
            }
            Does::Tongue => {
                self.e.m().target = None;
                self.e.pose = Pose::Standing;
                self.c.halt();
            }
            Does::Croak => self.e.pose = Pose::Standing,
            Does::Ashore { .. } | Does::IntoWater => self.c.halt(),
            Does::BallUp => {
                if self.wild().state != ball::IDLE {
                    self.noise(sound::ENTITY_ARMADILLO_UNROLL_FINISH);
                    self.act();
                    self.state(ball::IDLE);
                }
            }
            Does::Dig => {
                self.state(nose::IDLE);
                self.c.halt();
            }
            Does::Hunt => {
                let hunted = m.who.and_then(|t| self.w.entities.get(t)).filter(|t| t.is_dead());
                let by = hunted.and_then(|t| t.living.as_ref()).and_then(|l| l.killer);
                if let Some(p) = by
                    && self.far(p) <= 400.0
                {
                    self.w.with_entity(p, |w, p| help(p, w));
                }
                self.wild().cool = 2400;
                self.c.halt();
            }
            Does::Carry => {
                self.shut();
                self.wild().state = 0;
                self.c.halt();
            }
            Does::Sit if self.wild().state == 1 => stand_up(self.e, self.w),
            Does::Sit => {}
            Does::Mull { .. } => {
                self.c.halt();
                // Goats and sniffers begin to rest while they still walk.
                if matches!(self.e.kind, entity::GOAT | entity::SNIFFER) {
                    let most = if self.e.kind == entity::GOAT { 45 } else { 12 };
                    m.b = self.e.ticks + self.e.rng.next_int_bounded(most);
                }
            }
            _ => {}
        }
    }

    pub(super) fn wild_work(&mut self, d: Does, m: &mut Memo) {
        match d {
            Does::Ram => self.ram(m),
            Does::Leap { .. } => self.leap(m),
            Does::Tongue => self.tongue(m),
            Does::Spawn => self.lay_spawn(m),
            Does::Croak => m.a += 1,
            Does::Ashore { .. } | Does::IntoWater => m.path -= 1,
            Does::BallUp => self.stay_rolled_up(m),
            Does::Dig => self.dig(m),
            Does::Hunt => {
                m.b += 1;
                m.a -= 1;
                let Some(t) = m.who else { return };
                self.look_to_mob(t);
                if in_reach(self.w, self.e, t) {
                    self.c.halt();
                    if m.a <= 0 {
                        m.a = 20;
                        self.e.swing(self.w, false, false);
                        strike(self.e, self.w, t);
                    }
                } else if m.b % 10 == 1
                    && let Some(p) = self.w.entities.get(t).map(|t| t.pos)
                {
                    let speed = if self.e.in_water() { 0.6 } else { 0.15 };
                    self.c.to(self.e, self.w, p, speed);
                }
            }
            Does::Serve => self.serve(m),
            Does::Drift => self.drift_about(m),
            Does::Tag => self.tag_along(m),
            Does::Mull { speed } => {
                m.path -= 1;
                if let Some(p) = m.who.filter(|_| m.path <= 0) {
                    m.path = 10;
                    self.c.to_entity(self.e, self.w, p, 0, speed);
                }
            }
            Does::Carry => self.carry(m),
            Does::Sit => {
                self.c.halt();
                m.a -= 1;
                if self.wild().state == 1 && (m.a <= 0 || !self.e.riders.is_empty() || self.e.in_water() || self.afraid()) {
                    stand_up(self.e, self.w);
                }
            }
            _ => {}
        }
    }

    fn in_mood(&mut self, mood: Mood) -> bool {
        self.wild().mood == mood && {
            self.wild().mood = Mood::None;
            true
        }
    }

    /// Draws what comes next. The drawing goes on while something drawn is not possible just now.
    fn mull(&mut self, m: &mut Memo) -> bool {
        const STROLL: usize = 0;
        const JOIN: usize = 1;
        const REST: usize = 2;
        const NOTHING: usize = 3;
        const HABIT: usize = 4;
        const SNIFF: usize = 5;
        if self.e.ticks < m.b || self.driven() || lies(self.e, self.w) || !self.c.idle() {
            return false;
        }
        let wet = self.e.in_water();
        let mut odds: [i32; 6] = match self.e.kind {
            // A swimming frog that found nowhere to swim to.
            entity::FROG if wet => [1, 0, 0, 0, 0, 0],
            entity::FROG => [1, 1, 0, 2, 3, 0],
            entity::GOAT => [2, 2, 1, 0, 0, 0],
            entity::SNIFFER => [1, 2, 2, 1, 1, 1],
            entity::CAMEL => [1, 1, 1, 0, 1, 0],
            _ => [1, 1, 1, 0, 0, 0],
        };
        loop {
            let all: i32 = odds.iter().sum();
            if all <= 0 {
                return false;
            }
            let mut n = self.e.rng.next_int_bounded(all);
            let i = odds.iter().position(|o| {
                n -= o;
                n < 0
            });
            let i = i.unwrap_or(NOTHING);
            odds[i] = 0;
            match i {
                STROLL => {
                    m.who = None;
                    let at = somewhere(self.e, self.w, 10, 7, true, None);
                    m.at = at.unwrap_or_default();
                    return at.is_some();
                }
                JOIN => {
                    let Some(p) = self.wild().gaze.filter(|p| self.w.entities.get(*p).is_some()) else { continue };
                    m.who = Some(p);
                    return self.steps_to(p) > 3;
                }
                REST => {
                    let (lo, hi) = if self.e.kind == entity::SNIFFER { (5, 20) } else { (30, 60) };
                    m.b = self.e.ticks + between(&mut self.e.rng, lo, hi);
                    return false;
                }
                NOTHING => return false,
                _ => {
                    let mood = match (self.e.kind, i) {
                        (entity::FROG, _) => Mood::Croak,
                        (entity::CAMEL, _) if self.wild().cool > 0 => continue,
                        (entity::CAMEL, _) => Mood::Sit,
                        (_, SNIFF) if self.e.is_baby() || self.wild().cool > 0 => continue,
                        (_, SNIFF) => Mood::Sniff,
                        (_, HABIT) => Mood::Scent,
                        _ => Mood::None,
                    };
                    self.wild().mood = mood;
                    return false;
                }
            }
        }
    }

    fn look_to_mob(&mut self, id: i32) {
        let at = self.eyes_of(id);
        self.c.look_at(self.e, at);
    }

    /// The closest place around, sideways and by few steps first.
    fn near_place(&self, far: i32, good: impl Fn(&World, BlockPos) -> bool) -> Option<BlockPos> {
        let me = self.e.block();
        for steps in 1..=far * 2 {
            for y in 0..=steps.min(far) {
                for x in 0..=(steps - y).min(far) {
                    let z = steps - y - x;
                    if z > far || x == 0 && z == 0 {
                        continue;
                    }
                    for i in 0..8 {
                        if i & 1 != 0 && x == 0 || i & 2 != 0 && z == 0 || i & 4 != 0 && y == 0 {
                            continue;
                        }
                        let sign = |b: i32, v: i32| if i & b != 0 { -v } else { v };
                        let p = me.add(sign(1, x), sign(4, y), sign(2, z));
                        if self.w.loaded(p) && good(self.w, p) {
                            return Some(p);
                        }
                    }
                }
            }
        }
        None
    }

    // ---- goats ----

    /// Finds a place to charge from. Where the target stands goes into `m.at`.
    fn ram_place(&mut self, m: &mut Memo) -> bool {
        let Some(t) = m.who.and_then(|t| self.w.entities.get(t)).map(Entity::block) else { return false };
        m.c = -1;
        m.at = t.corner();
        if !self.footing(t) {
            return false;
        }
        let mut from = Vec::new();
        for d in [Dir::North, Dir::East, Dir::South, Dir::West] {
            let mut p = t;
            let mut n = 0;
            while n < 7 && self.footing(p.rel(d)) {
                p = p.rel(d);
                n += 1;
            }
            if n >= 4 {
                from.push(p);
            }
        }
        let me = self.e.block().corner();
        from.sort_by(|a, b| dist2(a.corner(), me).total_cmp(&dist2(b.corner(), me)));
        let Some(p) = from.into_iter().find(|p| self.can_reach(*p, 0)) else { return false };
        self.wild().spot = Some(p);
        self.set_out(p, 0, 1.25);
        true
    }

    fn ram(&mut self, m: &mut Memo) {
        m.b += 1;
        let screams = self.e.m().look == 1;
        if m.a == 1 {
            let Some((id, at)) = m.who.and_then(|t| self.w.entities.get(t)).map(|t| (t.id, t.block())) else { return };
            self.look_to_mob(id);
            if m.b > 160 {
                m.b = 200;
                return;
            }
            if at != block_at(m.at) {
                self.e.event(self.w, 59);
                self.c.halt();
                if !self.ram_place(m) {
                    m.b = 200;
                }
                return;
            }
            let me = self.e.block();
            if self.wild().spot != Some(me) {
                if self.c.idle()
                    && let Some(p) = self.wild().spot
                {
                    self.set_out(p, 0, 1.25);
                }
                return;
            }
            self.e.event(self.w, 58);
            if m.c < 0 {
                m.c = m.b;
            }
            if m.b - m.c >= 20 {
                let c = at.corner();
                let edge = [c[0] + 0.5 + 0.5 * ((at.x - me.x).signum() as f64), c[1], c[2] + 0.5 + 0.5 * ((at.z - me.z).signum() as f64)];
                self.noise(if screams { sound::ENTITY_GOAT_SCREAMING_PREPARE_RAM } else { sound::ENTITY_GOAT_PREPARE_RAM });
                (m.a, m.b, m.at) = (2, 0, edge);
                // The way it charges, seen from the target.
                let d = unit([me.x as f64 - edge[0], 0.0, me.z as f64 - edge[2]]);
                (m.c, m.path) = ((d[0] * 1000.0) as i32, (d[2] * 1000.0) as i32);
                self.c.to(self.e, self.w, edge, 3.0);
            }
            return;
        }
        let b = self.e.aabb();
        let me = self.e.id;
        let grief = self.w.env.rules.mob_griefing;
        let hits = self.w.entities.find(&b, |o| o.id != me && o.kind != entity::GOAT && (grief || o.kind != entity::ARMOR_STAND) && may_attack(self.w, self.e, o));
        let impact = if screams { sound::ENTITY_GOAT_SCREAMING_RAM_IMPACT } else { sound::ENTITY_GOAT_RAM_IMPACT };
        if let Some(t) = hits.first().copied() {
            let n = self.e.attr(attr::ATTACK_DAMAGE) as f32;
            let level = |e: &Entity, k| e.effect(k).map_or(0, |x| x.level + 1);
            let boost = 0.25 * (level(self.e, effect::SPEED) - level(self.e, effect::SLOWNESS)) as f32;
            let own = self.e.living.as_ref().map_or(0.0, |l| l.speed);
            let power = (own * 1.65).clamp(0.2, 3.0) + boost;
            let force = if self.e.is_baby() { 1.0 } else { 2.5 };
            let by = Harm::from(damage::MOB_ATTACK_NO_AGGRO, self.e);
            let (x, z) = (m.c as f64 / 1000.0, m.path as f64 / 1000.0);
            self.w.with_entity(t, |w, t| {
                w.lending(self.e, |w| t.hurt(w, by, n));
                let blocks = t.block_with_shield(w, &by, n).is_some();
                t.knock_back(if blocks { 0.5 } else { 1.0 } * power as f64 * force, x, z);
                t.sync_vel = true;
            });
            self.noise(impact);
            m.a = 3;
            return;
        }
        let v = self.e.vel;
        let d = if v[0] == 0.0 && v[2] == 0.0 { [0.0; 3] } else { unit([v[0], 0.0, v[2]]) };
        let ahead = block_at(add(self.e.pos, d));
        if self.w.get(ahead).tag(T::SnapsGoatHorn) || self.w.get(ahead.rel(Dir::Up)).tag(T::SnapsGoatHorn) {
            self.noise(impact);
            if self.lose_horn() {
                self.noise(sound::ENTITY_GOAT_HORN_BREAK);
            }
            m.a = 3;
        } else if self.c.idle() {
            m.a = 3;
        }
    }

    fn lose_horn(&mut self) -> bool {
        // The two lowest bits say which horns are gone.
        let gone = self.e.m().look2;
        if self.e.is_baby() || gone & 3 == 3 {
            return false;
        }
        let bit = match gone & 3 {
            1 => 2,
            2 => 1,
            _ if self.e.rng.next_bool() => 1,
            _ => 2,
        };
        self.e.m().look2 |= bit;
        let screams = self.e.m().look == 1;
        let all = vs_data::data().entries("instrument");
        let list: Vec<usize> = (0..all.len()).filter(|i| ["ponder", "sing", "seek", "feel"].iter().any(|n| all[*i].trim_start_matches("minecraft:").starts_with(n)) != screams).collect();
        let mut horn = Stack::new(item::GOAT_HORN, 1);
        if !list.is_empty() {
            let mut b = vs_net::Writer::new();
            b.varint(list[self.e.rng.next_int_bounded(list.len() as i32) as usize] as i32 + 1);
            horn.set(vs_data::ids::component::INSTRUMENT, crate::item::Value::Raw(b.0.into()));
        }
        let r = &mut self.e.rng;
        let mut roll = |a: f32, b: f32| (a + r.next_float() * (b - a)) as f64;
        let v = [roll(-0.2, 0.2), roll(0.3, 0.7), roll(-0.2, 0.2)];
        self.w.drop_item(self.e.pos, v, horn, 0);
        true
    }

    // ---- long jumps ----

    fn rest_from_leaps(&mut self, failed: bool) {
        let (a, b) = if self.e.kind == entity::FROG { (100, 140) } else { (600, 1200) };
        let n = between(&mut self.w.rng, a, b);
        self.wild().leap = if failed { n / 2 } else { n };
    }

    pub(super) fn glide(&mut self, on: bool) {
        if let Some(l) = &mut self.e.living {
            l.glides = on;
        }
        self.e.pose = if on { Pose::LongJumping } else { Pose::Standing };
    }

    /// Every place to land on, in the order in which they are tried.
    ///
    /// Mojang draws from a weighted list again and again; one key for each place gives the same odds in one go.
    fn landings(&mut self, high: i32, wide: i32, frog: bool) -> Vec<BlockPos> {
        let me = self.e.block();
        let liked = frog && self.e.rng.next_float() < 0.5;
        let mut all = Vec::new();
        for x in -wide..=wide {
            for y in -high..=high {
                for z in -wide..=wide {
                    let p = me.add(x, y, z);
                    if x == 0 && z == 0 || !self.w.loaded(p) {
                        continue;
                    }
                    let below = self.w.get(p.rel(Dir::Down));
                    let good = if frog {
                        let s = self.w.get(p);
                        if s.has_fluid() || below.has_fluid() || self.w.get(p.rel(Dir::Up)).has_fluid() {
                            continue;
                        }
                        s.tag(T::FrogPreferJumpTo) || below.tag(T::FrogPreferJumpTo) || self.footing(p)
                    } else {
                        self.footing(p)
                    };
                    if good {
                        let weight = (x * x + y * y + z * z) as f64;
                        let key = -(self.w.rng.next_double().max(1e-300).ln()) / weight;
                        all.push((liked && !below.tag(T::FrogPreferJumpTo), key, p));
                    }
                }
            }
        }
        // The last one is taken first.
        all.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
        all.into_iter().map(|a| a.2).collect()
    }

    fn leap(&mut self, m: &mut Memo) {
        match m.a {
            0 => {
                m.b += 1;
                if m.b > 20 || dist2(m.at, self.e.pos) > 1e-9 {
                    m.a = 4;
                    return;
                }
                // Only a few paths are looked for in one tick.
                let mut ways = 4;
                while ways > 0 {
                    let Some(p) = self.c.landings.pop() else {
                        m.a = 4;
                        return;
                    };
                    let Some(v) = self.throw_to(p.center()) else { continue };
                    ways -= 1;
                    if self.can_reach(p, 0) {
                        continue;
                    }
                    self.c.look_at(self.e, p.center());
                    self.c.aim = (v, p.center());
                    (m.a, m.b) = (1, 0);
                    return;
                }
            }
            1 => {
                m.b += 1;
                self.c.look_at(self.e, self.c.aim.1);
                if dist2(m.at, self.e.pos) > 1e-9 || self.e.in_water() {
                    m.a = 4;
                } else if m.b >= 40 {
                    let v = self.c.aim.0;
                    let l = len(v);
                    let boost = self.e.effect(effect::JUMP_BOOST).map_or(0.0, |x| 0.1 * (x.level + 1) as f64);
                    if let Some(l) = &self.e.living {
                        self.e.yaw = l.body_yaw;
                    }
                    self.e.vel = scale(v, (l + boost) / l);
                    self.e.on_ground = false;
                    self.e.needs_sync = true;
                    self.glide(true);
                    let who = (self.e.kind, self.e.m().look);
                    self.noise(match who {
                        (entity::FROG, _) => sound::ENTITY_FROG_LONG_JUMP,
                        (_, 1) => sound::ENTITY_GOAT_SCREAMING_LONG_JUMP,
                        _ => sound::ENTITY_GOAT_LONG_JUMP,
                    });
                    (m.a, m.b) = (2, 0);
                }
            }
            2 => {
                m.b += 1;
                if self.e.on_ground || m.b > 100 {
                    if self.e.on_ground {
                        self.e.vel = [self.e.vel[0] * 0.1, self.e.vel[1], self.e.vel[2] * 0.1];
                        let s = if self.e.kind == entity::FROG { sound::ENTITY_FROG_STEP } else { sound::ENTITY_GOAT_STEP };
                        self.e.sound(self.w, s, 2.0, 1.0);
                    }
                    self.rest_from_leaps(false);
                    m.a = 3;
                }
            }
            _ => {}
        }
    }

    /// `LongJumpUtil`: how to jump off to land there, trying several angles.
    fn throw_to(&mut self, to: V3) -> Option<V3> {
        let mut angles = [65.0f32, 70.0, 75.0, 80.0];
        for i in (1..4).rev() {
            angles.swap(i, self.e.rng.next_int_bounded(i as i32 + 1) as usize);
        }
        let most = (self.e.attr(attr::JUMP_STRENGTH) * 3.571_428_8f32 as f64) as f32;
        angles.into_iter().find_map(|a| self.throw_at(to, most as f64, a))
    }

    pub(super) fn throw_at(&self, to: V3, most: f64, angle: f32) -> Option<V3> {
        let me = self.e.pos;
        let flat = scale(unit([to[0] - me[0], 0.0, to[2] - me[2]]), 0.5);
        let d = sub(sub(to, flat), me);
        let a = (angle * std::f32::consts::PI / 180.0) as f64;
        let r2 = d[0] * d[0] + d[2] * d[2];
        let r = r2.sqrt();
        let g = self.e.gravity();
        let v2 = r2 * g / (r * (2.0 * a).sin() - 2.0 * d[1] * a.cos() * a.cos());
        if !(0.0..=most * most).contains(&v2) || r == 0.0 {
            return None;
        }
        let v = v2.sqrt();
        let (along, up) = (v * a.cos(), v * a.sin());
        let (x, z) = (d[0] / r, d[2] / r);
        let n = (r / along).ceil() as i32 * 2;
        let half = (self.e.width / 2.0) as f64;
        let small = self.e.width.min(self.e.height) as f64;
        let mut last: Option<V3> = None;
        for i in 1..n {
            let ri = r / n as f64 * i as f64;
            let y = a.tan() * ri - ri * ri * g / (2.0 * v2 * a.cos() * a.cos());
            let p = [me[0] + ri * x, me[1] + y, me[2] + ri * z];
            if let Some(q) = last {
                let way = sub(p, q);
                let checks = (len(way) / small).ceil() as i32;
                for k in 1..=checks {
                    let c = if k == checks { p } else { add(q, scale(unit(way), small * 0.9 * k as f64)) };
                    let b = [c[0] - half, c[1], c[2] - half, c[0] + half, c[1] + self.e.height as f64, c[2] + half];
                    if !self.w.is_free(&b, Mover3::of(self.e), self.e.id) {
                        return None;
                    }
                }
            }
            last = Some(p);
        }
        Some(scale([along * x, up, along * z], 0.95f32 as f64))
    }

    // ---- frogs ----

    fn towards_prey(&mut self, m: &mut Memo) {
        if let Some(p) = m.who.and_then(|t| self.w.entities.get(t)).map(|t| t.pos) {
            self.c.to(self.e, self.w, p, 2.0);
        }
        m.c = 10;
    }

    fn tongue(&mut self, m: &mut Memo) {
        m.b += 1;
        let Some(t) = m.who else { return };
        self.look_to_mob(t);
        if m.a == 0 {
            if self.far(t) < 1.75 * 1.75 {
                self.e.sound(self.w, sound::ENTITY_FROG_TONGUE, 2.0, 1.0);
                self.e.pose = Pose::UsingTongue;
                self.c.halt();
                let me = self.e.pos;
                if let Some(t) = self.w.entities.get_mut(t) {
                    t.vel = scale(unit(sub(me, t.pos)), 0.75);
                    t.needs_sync = true;
                }
                (m.a, m.c) = (1, 0);
            } else if m.c <= 0 {
                self.towards_prey(m);
            } else {
                m.c -= 1;
            }
            return;
        }
        m.c += 1;
        if m.a == 1 && m.c > 6 {
            m.a = 2;
            self.e.sound(self.w, sound::ENTITY_FROG_EAT, 2.0, 1.0);
            strike(self.e, self.w, t);
            if self.w.entities.get(t).is_some_and(Entity::is_dead) {
                self.w.remove_entity(t);
                m.a = 3;
                self.e.pose = Pose::Standing;
            }
        } else if m.a == 2 && m.c >= 10 {
            m.a = 3;
        }
    }

    fn lay_spawn(&mut self, m: &mut Memo) {
        if !self.e.in_water() && self.e.on_ground {
            let below = self.e.block().rel(Dir::Down);
            for d in [Dir::North, Dir::East, Dir::South, Dir::West] {
                let p = below.rel(d);
                let s = self.w.get(p);
                if (s.is_water_source() || s.tag(T::SupportsFrogspawn)) && !s.solid() && self.w.get(p.rel(Dir::Up)).is_air() {
                    self.w.set_all(p.rel(Dir::Up), vs_data::default_state(block::FROGSPAWN));
                    self.w.notice_by(vs_data::ids::game_event::BLOCK_PLACE, p.rel(Dir::Up), self.e);
                    self.e.sound(self.w, sound::ENTITY_FROG_LAY_SPAWN, 1.0, 1.0);
                    self.e.m().mark(bit::HAS_EGG, false);
                    return;
                }
            }
        }
        m.path -= 1;
        if self.c.idle() && m.path <= 0 {
            m.path = 40;
            let shore = self.near_place(8, |w, p| {
                let wet = |d: Dir| w.get(p.rel(Dir::Down).rel(d)).is_water_source() && w.get(p.rel(d)).is_air();
                !w.get(p).has_fluid()
                    && !w.get(p).solid()
                    && w.get(p.rel(Dir::Down)).sturdy(Dir::Up.id(), vs_data::Support::Full)
                    && [Dir::North, Dir::East, Dir::South, Dir::West].into_iter().any(wet)
            });
            let went = shore.is_some_and(|p| self.set_out(p, 0, 1.0));
            if !went && let Some(p) = somewhere(self.e, self.w, 10, 7, false, None) {
                self.c.to(self.e, self.w, p, 1.0);
            }
        }
    }

    /// Sculk hears what it does.
    fn act(&mut self) {
        self.w.notice_at(vs_data::ids::game_event::ENTITY_ACTION, self.e.pos, self.e, None);
    }

    // ---- armadillos ----

    fn can_ball_up(&self) -> bool {
        let env = self.e.living.as_ref().and_then(|l| l.last_harm).is_some_and(|h| self.e.ticks - h.1 <= 40 && vs_data::data().damage_tag(vs_data::ids::DamageTag::PanicEnvironmentalCauses, h.0));
        !env && !self.e.in_water() && !self.e.in_lava() && self.e.vehicle.is_none() && self.e.riders.is_empty() && self.e.leash().is_none()
    }

    fn stay_rolled_up(&mut self, m: &mut Memo) {
        self.c.halt();
        m.a = (m.a - 1).max(0);
        let peek = |t: &mut Self| 50 + between(&mut t.e.rng, 100, 400);
        let (state, since, danger) = {
            let w = self.wild();
            (w.state, w.since, w.danger)
        };
        if state == ball::ROLLING {
            if since > 10 {
                self.state(ball::SCARED);
                self.noise(sound::ENTITY_ARMADILLO_LAND);
            }
            return;
        }
        let around = danger > 75;
        if around != (m.b != 0) {
            m.a = peek(self);
            m.b = around as i32;
        }
        if state == ball::SCARED {
            if m.a == 0 && self.e.on_ground && around {
                self.e.event(self.w, 64);
                m.a = peek(self);
            }
            if danger < 30 {
                self.noise(sound::ENTITY_ARMADILLO_UNROLL_START);
                self.state(ball::UNROLLING);
            }
        } else if state == ball::UNROLLING {
            if danger > 30 {
                self.state(ball::SCARED);
            } else if danger <= 0 {
                self.noise(sound::ENTITY_ARMADILLO_UNROLL_FINISH);
                self.act();
                self.state(ball::IDLE);
            }
        }
    }

    // ---- sniffers ----

    fn may_sniff(&mut self) -> bool {
        !self.afraid() && !self.e.in_water() && !self.busy_breeding() && self.e.on_ground && self.e.vehicle.is_none() && self.e.leash().is_none()
    }

    fn nose_at(&self) -> BlockPos {
        let a = self.e.yaw.to_radians() as f64;
        block_at([self.e.pos[0] - a.sin() * 2.25, self.e.pos[1] + 0.2f32 as f64, self.e.pos[2] + a.cos() * 2.25])
    }

    fn diggable(&mut self, p: BlockPos) -> bool {
        self.w.get(p).tag(T::SnifferDiggableBlock) && !self.wild().seen.contains(&p) && self.can_reach(p.rel(Dir::Up), 1)
    }

    fn dig(&mut self, m: &mut Memo) {
        m.a -= 1;
        let state = self.wild().state;
        if !matches!(state, nose::HAPPY | nose::RISING) && !self.may_sniff() {
            return self.state(nose::IDLE);
        }
        match state {
            nose::SCENTING | nose::HAPPY if m.a <= 0 => self.state(nose::IDLE),
            nose::SNIFFING if m.a <= 0 => {
                for i in 0..5 {
                    let Some(p) = somewhere(self.e, self.w, 10 + 2 * i, 3, true, None).map(block_at) else { continue };
                    if self.w.env.border().has(p) && self.diggable(p.rel(Dir::Down)) && self.set_out(p, 0, 1.25) {
                        self.state(nose::SEARCHING);
                        m.a = 600;
                        return;
                    }
                }
                self.state(nose::IDLE);
            }
            nose::SEARCHING => {
                if self.e.ticks % 20 == 0 {
                    self.noise(sound::ENTITY_SNIFFER_SEARCHING);
                }
                if self.c.idle() || m.a <= 0 {
                    let p = self.nose_at().rel(Dir::Down);
                    if self.diggable(p) {
                        self.c.halt();
                        self.state(nose::DIGGING);
                        self.wild().seed_at = self.e.ticks + 120;
                        self.noise(sound::ENTITY_SNIFFER_DIGGING);
                        m.a = between(&mut self.e.rng, 160, 180);
                    } else {
                        self.state(nose::IDLE);
                    }
                }
            }
            nose::DIGGING => {
                // Its nose works in the ground from the second until the sixth second.
                let dug = self.e.ticks + 120 - self.wild().seed_at;
                if dug > 34 && dug < 120 && self.e.ticks % 10 == 0 {
                    let p = self.nose_at();
                    self.w.notice_by(vs_data::ids::game_event::ENTITY_ACTION, p, self.e);
                }
                if self.wild().seed_at == self.e.ticks {
                    let p = self.nose_at();
                    let case = Case { pos: p, this: Some(self.e.describe(self.w)), ..Case::default() };
                    for s in self.w.loot("gameplay/sniffer_digging", &case) {
                        self.w.spawn_item(p.corner(), s);
                    }
                    self.noise(sound::ENTITY_SNIFFER_DROP_SEED);
                }
                if m.a <= 0 {
                    self.noise(sound::ENTITY_SNIFFER_DIGGING_STOP);
                    self.state(nose::RISING);
                    self.wild().cool = 9600;
                    m.a = 40;
                }
            }
            nose::RISING if m.a <= 0 => {
                let p = self.e.block().rel(Dir::Down);
                let seen = &mut self.wild().seen;
                seen.insert(0, p);
                seen.truncate(21);
                self.noise(sound::ENTITY_SNIFFER_HAPPY);
                self.state(nose::HAPPY);
                m.a = between(&mut self.e.rng, 40, 100);
            }
            _ => {}
        }
    }

    // ---- allays ----

    /// Where an allay brings what it found: to its note block, or else to its player.
    fn customer_at(&mut self) -> Option<V3> {
        let me = self.e.block();
        if let Some(n) = self.wild().note {
            let near = dist2(n.corner(), me.corner()) <= 1024.0 * 1024.0;
            if near && self.w.get(n).is(block::NOTE_BLOCK) && self.wild().note_for > 0 {
                return Some(add(n.center(), [0.0, 1.0, 0.0]));
            }
            self.wild().note = None;
        }
        let likes = self.wild().likes?;
        let p = self.w.entities.by_uuid(likes).and_then(|p| self.w.entities.get(p))?;
        (!p.is_spectator() && !p.is_dead() && dist2(p.pos, self.e.pos) < 64.0 * 64.0).then(|| p.eyes())
    }

    fn serve(&mut self, m: &mut Memo) {
        let held = self.e.gear(Gear::Hand).clone();
        let bag = self.e.m().items.as_ref().and_then(|i| i.first()).cloned().unwrap_or(Stack::EMPTY);
        m.path -= 1;
        let mut going = false;
        if !held.is_empty() && self.wild().cool <= 0 && self.w.env.rules.mob_griefing {
            let wants = |s: &Stack| s.is(held.item) && s.get(vs_data::ids::component::POTION_CONTENTS) == held.get(vs_data::ids::component::POTION_CONTENTS) && (bag.is_empty() || bag.same(s) && bag.count < bag.max_stack());
            // Close ones are picked up in passing.
            let touch = grow(self.e.aabb(), 1.0);
            for i in self.w.entities.find(&touch, |o| matches!(&o.body, Body::Item(i) if i.delay == 0 && wants(&i.stack))) {
                self.pick_up(i);
            }
            if m.path <= 0 {
                m.path = 20;
                let area = grow(self.e.aabb(), 32.0);
                let mut found = self.w.entities.find(&area, |o| matches!(&o.body, Body::Item(i) if wants(&i.stack)));
                found.sort_by(|a, b| self.far(*a).total_cmp(&self.far(*b)));
                m.who = found.into_iter().find(|i| self.c.sees(self.w, self.e, *i));
                if let Some(at) = m.who.and_then(|i| self.w.entities.get(i)).map(|o| o.pos) {
                    self.c.look_at(self.e, at);
                    self.c.to(self.e, self.w, at, 1.75);
                }
            }
            going = m.who.is_some_and(|i| self.w.entities.get(i).is_some());
        }
        let Some(to) = (if going { None } else { self.customer_at() }) else { return self.flit(going) };
        let far = dist2(to, self.e.eyes());
        if !bag.is_empty() {
            self.c.look_at(self.e, to);
            if far < 9.0 {
                self.wild().cool = 60;
                let one = self.e.m().items.as_mut().and_then(|i| i.first_mut()).map(|s| s.split(1));
                if let Some(s) = one {
                    let from = [self.e.pos[0], self.e.pos[1] + self.e.eye as f64 - 0.3f32 as f64, self.e.pos[2]];
                    let d = unit(sub(add(to, [0.0, 1.0, 0.0]), self.e.pos));
                    let (gave, me) = (s.clone(), self.e.uuid);
                    let id = self.w.drop_item(from, [d[0] * 0.2f32 as f64, d[1] * 0.3f32 as f64, d[2] * 0.2f32 as f64], s, 10);
                    if let Some(Body::Item(i)) = id.and_then(|i| self.w.entities.get_mut(i)).map(|o| &mut o.body) {
                        i.thrower = Some(me);
                    }
                    let friend = self.wild().likes.and_then(|u| self.w.entities.by_uuid(u));
                    if let Some(p) = friend.filter(|p| self.w.entities.get(*p).is_some_and(|p| !p.is_spectator() && dist2(p.pos, self.e.pos) < 4096.0)) {
                        self.w.feat(p, crate::advance::Feat::Dropped(block_at([to[0], to[1] - 1.0, to[2]]), gave));
                    }
                    if self.w.env.game_time % 7 == 0 && self.w.rng.next_double() < 0.9 {
                        self.noise(sound::ENTITY_ALLAY_ITEM_THROWN);
                    }
                }
            } else if self.c.idle() || self.e.ticks % 20 == 0 {
                self.c.to(self.e, self.w, to, 2.25);
            }
        } else if far > 256.0 {
            if self.c.idle() || self.e.ticks % 20 == 0 {
                self.c.look_at(self.e, to);
                self.c.to(self.e, self.w, to, 2.25);
            }
        } else {
            self.flit(false);
        }
    }

    /// Flies about when there is nothing to do.
    fn flit(&mut self, going: bool) {
        if !going && self.c.idle() && self.e.rng.next_int_bounded(20) == 0
            && let Some(p) = self.fly_ahead(self.e.look(), false, 10, 7)
        {
            self.c.to(self.e, self.w, p, 1.0);
        }
    }

    fn pick_up(&mut self, id: i32) {
        let Some(Body::Item(i)) = self.w.entities.get(id).map(|o| &o.body) else { return };
        let mut s = i.stack.clone();
        let bag = self.e.m().items.get_or_insert_with(|| vec![Stack::EMPTY]);
        let before = s.count;
        if bag[0].is_empty() {
            bag[0] = std::mem::replace(&mut s, Stack::EMPTY);
        } else if bag[0].same(&s) {
            let n = (bag[0].max_stack() - bag[0].count).min(s.count);
            bag[0].count += n;
            s.shrink(n);
        }
        let took = before - s.count.min(before);
        if took <= 0 {
            return;
        }
        let packet = crate::player::take_packet(id, self.e.id, took);
        self.e.tell_all(self.w, packet);
        if s.is_empty() {
            self.w.remove_entity(id);
        } else if let Some(Body::Item(i)) = self.w.entities.get_mut(id).map(|o| &mut o.body) {
            i.stack = s;
        }
    }

    // ---- copper golems ----

    fn shut(&mut self) {
        if let Some(p) = self.wild().spot
            && self.wild().since > 0
        {
            container::watch(self.w, p, self.e.id, false);
        }
    }

    /// `TransportItemsBetweenContainers`: from copper chests to ordinary ones that hold the same.
    fn carry(&mut self, m: &mut Memo) {
        let empty = self.e.gear(Gear::Hand).is_empty();
        let Some(p) = self.wild().spot else {
            let Some(p) = self.next_chest(empty) else {
                return self.give_up();
            };
            if !self.w.rare_ok(Some(&mut *self.e), Rare::Chest, |w, e| vs_plugin::kit::Event { block: rare::at(w, p).block, ..e.map_or_else(rare::some, rare::about) }) {
                // Neither this one nor another in the same moment.
                return self.lose_chest(p);
            }
            let w = self.wild();
            (w.spot, w.since, w.state) = (Some(p), 0, 0);
            w.seen.push(p);
            if w.seen.len() > 10 {
                return self.give_up();
            }
            // Chests under something are reached from the side.
            let ok = self.set_out(p, 1, 1.0);
            if !ok && !self.at_chest(p, 0.5) {
                self.lose_chest(p);
            }
            m.a = 0;
            return;
        };
        let s = self.w.get(p);
        if !chest_for(s, empty) && self.wild().since == 0 || self.w.lid_blocked(p) {
            self.shut();
            self.wild().spot = None;
            return;
        }
        if self.wild().since == 0 {
            m.a += 1;
            let taken = container::viewers(self.w, p) > 0;
            if taken && self.at_chest(p, 3.0) {
                self.c.halt();
                return;
            }
            if !self.at_chest(p, if self.c.idle() { 1.0 } else { 0.5 }) {
                if self.c.idle() && !self.set_out(p, 1, 1.0) || m.a > 1200 {
                    self.lose_chest(p);
                }
                return;
            }
        }
        self.c.halt();
        self.c.look_at(self.e, p.center());
        let Some(h) = self.w.any_holder_at(p, p.center()) else { return self.lose_chest(p) };
        let n = self.w.holder_size(h);
        let wild = self.wild();
        wild.since += 1;
        let since = wild.since;
        if since == 1 {
            let held = self.e.gear(Gear::Hand).item;
            let any = (0..n).any(|i| !self.w.holder_slot(h, i).is_empty());
            let fits = !any || (0..n).any(|i| self.w.holder_slot(h, i).is(held));
            // Getting something, getting nothing, dropping something, dropping nothing.
            self.wild().state = match (empty, any, fits) {
                (true, true, _) => 1,
                (true, false, _) => 2,
                (false, _, true) => 3,
                (false, _, false) => 4,
            };
            container::watch(self.w, p, self.e.id, true);
        } else if since == 9 {
            let s = match self.wild().state {
                1 => sound::ENTITY_COPPER_GOLEM_NO_ITEM_GET,
                2 => sound::ENTITY_COPPER_GOLEM_NO_ITEM_NO_GET,
                3 => sound::ENTITY_COPPER_GOLEM_ITEM_DROP,
                _ => sound::ENTITY_COPPER_GOLEM_ITEM_NO_DROP,
            };
            self.noise(s);
        } else if since >= 60 {
            self.shut();
            let done = if empty { self.take_from(h, n) } else { self.put_into(h, n) };
            let w = self.wild();
            (w.spot, w.since, w.state) = (None, 0, 0);
            if done {
                w.seen.clear();
                w.lost.clear();
            }
        }
    }

    fn give_up(&mut self) {
        let w = self.wild();
        (w.cool, w.spot, w.state) = (140, None, 0);
        w.seen.clear();
        w.lost.clear();
    }

    fn lose_chest(&mut self, p: BlockPos) {
        let w = self.wild();
        (w.spot, w.since, w.state) = (None, 0, 0);
        w.seen.retain(|q| *q != p);
        w.lost.push(p);
        if w.lost.len() > 50 {
            self.give_up();
        }
    }

    fn at_chest(&self, p: BlockPos, far: f64) -> bool {
        let c = p.corner();
        let e = 0.0625;
        let b = [c[0] + e - far, c[1] - 0.5, c[2] + e - far, c[0] + 1.0 - e + far, c[1] + 0.875 + 0.5, c[2] + 1.0 - e + far];
        overlap(&b, &self.e.aabb())
    }

    fn next_chest(&mut self, source: bool) -> Option<BlockPos> {
        let me = self.e.block();
        let pos = self.e.pos;
        let (wide, high) = if self.e.vehicle.is_some() { (1, 1) } else { (32, 8) };
        let mut best: Option<(f64, BlockPos)> = None;
        let Some(wild) = of(self.e) else { return None };
        for x in (me.x - wide) >> 4..=(me.x + wide) >> 4 {
            for z in (me.z - wide) >> 4..=(me.z + wide) >> 4 {
                let Some(c) = self.w.chunks.get(&crate::pos::ChunkPos { x, z }) else { continue };
                for (k, _) in c.entities.iter().filter(|b| b.1.data.items().is_some()) {
                    let p = c.unkey(*k);
                    let d = dist2(p.center(), pos);
                    let inside = (p.x - me.x).abs() <= wide && (p.y - me.y).abs() <= high && (p.z - me.z).abs() <= wide;
                    if !inside || best.is_some_and(|b| b.0 <= d) {
                        continue;
                    }
                    let s = self.w.get(p);
                    if !chest_for(s, source) {
                        continue;
                    }
                    let other = (s.val(Prop::Type) != vs_data::ids::val::SINGLE).then(|| p.rel(crate::blocks::connect::chest_other(s)));
                    let known = |q: &BlockPos| *q == p || Some(*q) == other;
                    if !wild.seen.iter().any(known) && !wild.lost.iter().any(known) {
                        best = Some((d, p));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    fn take_from(&mut self, h: Holder, n: usize) -> bool {
        let Some(i) = (0..n).find(|i| !self.w.holder_slot(h, *i).is_empty()) else { return false };
        let Some(s) = self.w.holder_slot_mut(h, i) else { return false };
        let k = s.count.min(16);
        let it = s.split(k);
        self.w.holder_changed(h);
        if let Some(g) = self.e.gear_mut(Gear::Hand) {
            *g = it;
        }
        self.e.m().drops[Gear::Hand as usize] = 2.0;
        true
    }

    fn put_into(&mut self, h: Holder, n: usize) -> bool {
        let mut it = self.e.gear(Gear::Hand).clone();
        let any = (0..n).any(|i| !self.w.holder_slot(h, i).is_empty());
        if any && !(0..n).any(|i| self.w.holder_slot(h, i).is(it.item)) {
            return false;
        }
        for i in 0..n {
            let Some(s) = self.w.holder_slot_mut(h, i) else { continue };
            if s.is_empty() {
                *s = std::mem::replace(&mut it, Stack::EMPTY);
            } else if s.same(&it) && s.count < s.max_stack() {
                let k = (s.max_stack() - s.count).min(it.count);
                s.count += k;
                it.shrink(k);
            }
            if it.is_empty() {
                break;
            }
        }
        self.w.holder_changed(h);
        let done = it.is_empty();
        if let Some(g) = self.e.gear_mut(Gear::Hand) {
            *g = it;
        }
        done
    }
}

fn chest_for(s: vs_data::State, source: bool) -> bool {
    match s.kind() {
        Kind::CopperChestBlock | Kind::WeatheringCopperChestBlock => source,
        Kind::ChestBlock | Kind::TrappedChestBlock => !source,
        _ => false,
    }
}

fn edible(t: &Entity) -> bool {
    t.tag(EntityTag::FrogFood) && !t.is_dead() && mob::of(t).is_some_and(|m| m.size <= 1)
}

/// An axolotl rewards whoever killed its prey.
fn help(p: &mut Entity, w: &mut World) {
    let left = p.effect(effect::REGENERATION).map_or(0, |x| x.time);
    if (0..2400).contains(&left) {
        crate::rare::because("axolotl", || p.add_effect(w, effect::REGENERATION, (100 + left).min(2400), 0));
    }
    p.remove_effect(effect::MINING_FATIGUE);
    let by = crate::advance::Snap::thing(entity::AXOLOTL, p.pos);
    w.feat(p.id, crate::advance::Feat::Affected(Some(by)));
}

/// Runs in every tick, before the goals.
pub(super) fn tick(e: &mut Entity, w: &mut World) {
    let now = e.ticks;
    let mut wild = e.m().wild.take().unwrap_or_default();
    if !std::mem::replace(&mut wild.begun, true) && wild.cool == 0 && wild.leap == 0 {
        let screams = e.m().look == 1;
        (wild.cool, wild.leap) = match e.kind {
            entity::GOAT if screams => (between(&mut e.rng, 100, 300), between(&mut e.rng, 600, 1200)),
            entity::GOAT => (between(&mut e.rng, 600, 6000), between(&mut e.rng, 600, 1200)),
            entity::FROG => (0, between(&mut e.rng, 100, 140)),
            entity::CAMEL => (347, 0),
            entity::COPPER_GOLEM => (60 + e.rng.next_int_bounded(40), 0),
            _ => (0, 0),
        };
    }
    wild.since += (e.kind != entity::COPPER_GOLEM) as i32;
    wild.cool = (wild.cool - 1).max(0);
    wild.leap = (wild.leap - 1).max(0);
    wild.danger = (wild.danger - 1).max(0);
    match e.kind {
        entity::ARMADILLO if (now + e.id) % 5 == 0 => {
            let area = inflate(e.aabb(), [7.0, 2.0, 7.0]);
            let foe = e.living.as_ref().and_then(|l| l.attacker);
            let scared = w.entities.find(&area, |o| {
                let runs = o.player().is_some_and(|_| !o.is_spectator() && (o.flags.sprinting || o.vehicle.is_some()));
                o.id != e.id && o.info().is_living() && !o.is_dead() && (o.tag(EntityTag::Undead) || Some(o.id) == foe || runs)
            });
            if scared.into_iter().any(|i| w.entities.get(i).is_some_and(|o| crate::combat::sees(w, e, o))) {
                wild.danger = 80;
            }
        }
        entity::ALLAY => {
            wild.note_for = (wild.note_for - 1).max(0);
            wild.twins = (wild.twins - 1).max(0);
            if now % 10 == 0 {
                e.heal(1.0);
            }
            if wild.dances && now % 20 == 0 {
                let on = wild.disc.is_some_and(|p| w.get(p).is(block::JUKEBOX) && dist2(p.center(), e.pos) <= 100.0);
                wild.dances = on;
            }
        }
        entity::COPPER_GOLEM if wild.greens_at >= 0 => {
            let time = w.env.game_time;
            if wild.greens_at == 0 {
                wild.greens_at = time + between(&mut w.rng, 504_000, 552_000) as i64;
            } else if time >= wild.greens_at && e.m().look < 3 {
                e.m().look += 1;
                wild.greens_at += between(&mut w.rng, 504_000, 552_000) as i64;
            }
            if e.m().look == 3 && w.get(e.block()).is_air() && w.rng.next_float() <= 0.0058 {
                e.m().wild = Some(wild);
                return petrify(e, w);
            }
        }
        _ => {}
    }
    e.m().wild = Some(wild);
}

/// `Camel.standUp`.
fn stand_up(e: &mut Entity, w: &mut World) {
    e.sound(w, sound::ENTITY_CAMEL_STAND, 1.0, 1.0);
    w.notice_at(vs_data::ids::game_event::ENTITY_ACTION, e.pos, e, None);
    e.pose = Pose::Standing;
    let x = e.m().wild.get_or_insert_default();
    (x.state, x.since, x.cool, x.posed_at) = (0, 0, 400, w.env.game_time);
}

/// A lead pulls a camel to its feet, unless it is just sitting down.
pub fn pulled_up(e: &mut Entity, w: &mut World) {
    if of(e).is_some_and(|x| x.posed_at < 0 && w.env.game_time + x.posed_at >= 40) {
        stand_up(e, w);
    }
}

fn petrify(e: &mut Entity, w: &mut World) {
    let p = e.block();
    let pose = e.rng.next_int_bounded(4) as usize;
    use vs_data::ids::val;
    let s = vs_data::default_state(block::OXIDIZED_COPPER_GOLEM_STATUE)
        .with(Prop::CopperGolemPose, [val::STANDING, val::SITTING, val::RUNNING, val::STAR][pose])
        .with(Prop::Facing, Dir::from_yaw(e.yaw).id());
    w.set_all(p, s);
    if let (Some(n), Some(crate::block_entity::Data::Other(c))) = (e.name.clone(), w.block_entity(p).map(|b| &mut b.data)) {
        c.set("CustomName", n);
    }
    let held = e.gear_mut(Gear::Hand).map(Stack::take).unwrap_or(Stack::EMPTY);
    w.let_fall(e, e.pos, held);
    e.sound(w, sound::ENTITY_COPPER_GOLEM_BECOME_STATUE, 1.0, 1.0);
    let drops = w.env.rules.entity_drops;
    super::super::lead::release(e, w, drops);
    e.removed = true;
}

/// How much of a blow gets through, and what it sets off.
/// The same, just looking.
pub fn is_curled(e: &Entity) -> bool {
    of(e).is_some_and(|w| w.state != ball::IDLE)
}

/// Whether a sniffer looks for something, which keeps it quiet.
pub fn seeks(e: &Entity) -> bool {
    of(e).is_some_and(|w| matches!(w.state, nose::SEARCHING | nose::DIGGING))
}

/// Whether an armadillo hides.
pub fn rolled_up(e: &mut Entity) -> bool {
    of_mut(e).is_some_and(|w| w.state != ball::IDLE)
}

pub fn hit(e: &mut Entity, by: &Harm, n: f32) -> f32 {
    let wet = e.in_water();
    let (health, most) = (e.living.as_ref().map_or(0.0, |l| l.health), e.attr(attr::MAX_HEALTH) as f32);
    let kind = e.kind;
    let roll = |e: &mut Entity| e.rng.next_int_bounded(3);
    if kind == entity::AXOLOTL {
        let plays = roll(e) == 0 && ((roll(e) as f32) < n || health / most < 0.5) && n < health && wet && by.by.or(by.direct).is_some();
        if plays && let Some(w) = of_mut(e).filter(|w| w.danger <= 0) {
            w.danger = 200;
        }
    }
    if kind == entity::ARMADILLO
        && let Some(w) = of_mut(e)
    {
        let hidden = match w.state {
            ball::ROLLING => w.since > 5,
            ball::SCARED => true,
            ball::UNROLLING => w.since < 26,
            _ => false,
        };
        if by.by.is_some() {
            w.danger = 80;
        }
        if hidden {
            return (n - 1.0) / 2.0;
        }
    }
    n
}

/// A record starts or stops playing.
pub fn record(w: &mut World, p: BlockPos, on: bool) {
    let c = p.center();
    let near = w.entities.find(&[c[0] - 10.0, c[1] - 10.0, c[2] - 10.0, c[0] + 10.0, c[1] + 10.0, c[2] + 10.0], |e| e.kind == entity::ALLAY && dist2(e.pos, c) <= 100.0);
    for i in near {
        if let Some(a) = w.entities.get_mut(i).and_then(of_mut) {
            if on && !a.dances {
                (a.disc, a.dances) = (Some(p), true);
            } else if !on && a.disc.is_none_or(|d| d == p) {
                (a.disc, a.dances) = (None, false);
            }
        }
    }
}

/// A note block plays.
pub fn note(w: &mut World, p: BlockPos) {
    let c = p.center();
    let near = w.entities.find(&[c[0] - 16.0, c[1] - 16.0, c[2] - 16.0, c[0] + 16.0, c[1] + 16.0, c[2] + 16.0], |e| e.kind == entity::ALLAY && dist2(e.pos, c) <= 256.0);
    for i in near {
        if let Some(a) = w.entities.get_mut(i).and_then(of_mut)
            && a.note.is_none_or(|n| n == p)
        {
            (a.note, a.note_for) = (Some(p), 600);
        }
    }
}

/// A player uses an allay. `None` leaves it to the rest.
pub fn used_allay(t: &mut Entity, w: &mut World, by: u128, it: &Stack, giver: i32) -> Option<bool> {
    let held = t.gear(Gear::Hand).clone();
    let wild = t.m().wild.get_or_insert_default();
    if wild.dances && it.tag(ItemTag::DuplicatesAllays) && wild.twins == 0 {
        wild.twins = 6000;
        let mut a = mob::make(w, entity::ALLAY, t.pos, t.rng.next_float() * 360.0);
        a.m().mark(bit::STAYS, true);
        a.m().wild = Some(Box::new(Wild { twins: 6000, begun: true, ..Wild::default() }));
        a.why = "duplication";
        w.add_entity(a);
        t.event(w, 18);
        t.sound(w, sound::BLOCK_AMETHYST_BLOCK_CHIME, 2.0, 1.0);
        return Some(true);
    }
    if held.is_empty() && !it.is_empty() {
        wild.likes = Some(by);
        if let Some(g) = t.gear_mut(Gear::Hand) {
            *g = it.with_count(1);
        }
        t.m().drops[Gear::Hand as usize] = 2.0;
        t.m().mark(bit::STAYS, true);
        w.sound_at(Some(giver), t.pos, sound::ENTITY_ALLAY_ITEM_GIVEN, crate::update::Source::Neutral, 2.0, 1.0);
        return Some(true);
    }
    None
}

