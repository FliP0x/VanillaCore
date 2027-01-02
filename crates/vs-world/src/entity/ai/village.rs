//! The life of a villager: work, talk, food, children, sleep, and the golems they call.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use super::super::mob::{Why, of_mut};
use super::super::trade::{self, NITWIT, NONE, Rumour};
use super::*;
use crate::points::{BELL, HOME, JOBS, near, NOTHING};
use vs_data::ids::ItemKind;

const FARMER: u8 = 5;
const SPEED: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Idle,
    Work,
    Meet,
    Play,
    Rest,
}

/// What a villager does instead of following the day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Day,
    Panic,
    /// Between the waves of a raid, and during them.
    Alert,
    Raid,
    /// Somebody rang the bell.
    Hide,
}

/// Goods held up for a player with the right thing in hand.
#[derive(Clone, Debug)]
struct Display {
    to: i32,
    held: u16,
    goods: Vec<Stack>,
    at: usize,
    turn: i32,
    left: i32,
}

/// A bed to jump on.
#[derive(Clone, Copy, Debug)]
struct Bounce {
    bed: BlockPos,
    patience: i32,
    jumps: i32,
    rest: i32,
}

/// The day of a villager, in ticks since sunrise.
fn schedule(time: i64, baby: bool) -> Does {
    match (time.rem_euclid(24000), baby) {
        (10..2000, _) => Does::Idle,
        (2000..9000, false) => Does::Work,
        (9000..11000, false) => Does::Meet,
        (11000..12000, false) => Does::Idle,
        (3000..6000 | 10000..12000, true) => Does::Play,
        (2000..12000, true) => Does::Idle,
        _ => Does::Rest,
    }
}

/// A place that could not be reached, and when to try it again.
#[derive(Clone, Copy, Debug)]
struct Retry {
    at: BlockPos,
    last: i64,
    wait: i64,
}

#[derive(Clone, Debug, Default)]
struct Search {
    next: i64,
    failed: Vec<Retry>,
}

#[derive(Clone, Copy, Debug)]
struct Walk {
    to: BlockPos,
    reach: i32,
}

#[derive(Debug, Default)]
pub struct Life {
    /// Bed, work block, bell, and a work block on the way to be taken.
    pub home: Option<BlockPos>,
    pub site: Option<BlockPos>,
    pub bell: Option<BlockPos>,
    pub wanted: Option<BlockPos>,
    wanted_since: i64,
    searches: [Search; 3],
    pub slept: Option<i64>,
    pub woken: i64,
    golem_until: i64,
    pub food: i32,
    pub bag: Vec<Stack>,
    walk: Option<Walk>,
    lost_since: Option<i64>,
    rest_until: i64,
    /// Whom it talks to, and with whom it has a child and when.
    pub talks: Option<i32>,
    mate: Option<(i32, i64)>,
    looked_for_work: i64,
    strolls: [i64; 3],
    crop: Option<BlockPos>,
    crop_next: i64,
    crop_left: i32,
    pub gossiped: i64,
    pub decayed: i64,
    foe: Option<i32>,
    item: Option<i32>,
    fields: Vec<BlockPos>,
    mode: Mode,
    /// When a bell rang last, where to hide from what it warns of, and for how long already.
    pub alarm: Option<i64>,
    hiding: Option<BlockPos>,
    hidden: i32,
    cheers: Option<i64>,
    gift_in: Option<i32>,
    gift_since: Option<i64>,
    display: Option<Display>,
    bounce: Option<Bounce>,
    kids: Vec<i32>,
    stares: Option<(i32, i64)>,
    fed: Option<BlockPos>,
    fed_next: i64,
    fed_for: i32,
    fed_last: i32,
    /// No new way is looked for before then.
    puzzled: i64,
    /// Since when it talks, until when a talk holds it in place, and who wants to talk to it.
    talking: Option<i64>,
    held: i64,
    called: Option<i32>,
}

fn nutrition(s: &Stack) -> i32 {
    if s.is_empty() { 0 } else { s.info().components["minecraft:villager_food"]["nutrition"].as_i64().unwrap_or(0) as i32 }
}

fn requested(job: u8, s: &Stack) -> bool {
    job == FARMER && matches!(s.item, item::WHEAT | item::WHEAT_SEEDS | item::BEETROOT_SEEDS | item::BONE_MEAL)
}

impl Life {
    fn stock(&self) -> i32 {
        self.bag.iter().map(|s| nutrition(s) * s.count).sum()
    }

    pub fn count(&self, i: u16) -> i32 {
        self.bag.iter().filter(|s| s.is(i)).map(|s| s.count).sum()
    }

    /// Puts what fits into the bag and returns the rest.
    fn stow(&mut self, mut s: Stack) -> Stack {
        for o in &mut self.bag {
            if o.same(&s) {
                let n = (o.max_stack() - o.count).clamp(0, s.count);
                o.count += n;
                s.shrink(n);
            }
        }
        if !s.is_empty() && self.bag.len() < 8 {
            self.bag.push(std::mem::replace(&mut s, Stack::EMPTY));
        }
        s
    }

    fn has_room(&self, s: &Stack) -> bool {
        self.bag.len() < 8 || self.bag.iter().any(|o| o.same(s) && o.count < o.max_stack())
    }

    fn tidy(&mut self) {
        self.bag.retain(|s| !s.is_empty());
    }

    fn eat(&mut self) {
        for s in &mut self.bag {
            let n = nutrition(s);
            while n > 0 && self.food < 12 && !s.is_empty() {
                self.food += n;
                s.shrink(1);
            }
        }
        self.tidy();
    }
}

fn life(e: &Entity) -> Option<&Life> {
    mob::of(e)?.life.as_deref()
}

fn can_breed(e: &Entity) -> bool {
    let asleep = e.living.as_ref().is_some_and(|l| l.sleeping.is_some());
    !asleep && !e.is_dead() && mob::of(e).is_some_and(|m| m.age == 0) && life(e).is_some_and(|l| l.food + l.stock() >= 12)
}

fn wants_golem(e: &Entity, now: i64) -> bool {
    life(e).is_some_and(|l| l.slept.is_some_and(|s| now - s < 24000) && now >= l.golem_until)
}

/// Lets go of every place, when the villager is gone.
pub fn leave_places(e: &Entity, w: &mut World) {
    let Some(l) = life(e) else { return };
    for (p, kinds) in [(l.home, 1 << HOME), (l.site, JOBS), (l.wanted, JOBS), (l.bell, 1 << BELL)] {
        if let Some(p) = p.filter(|p| w.point(*p).is_some_and(|q| kinds >> q.kind & 1 != 0)) {
            w.release_point(p);
        }
    }
}

/// Takes the places of a villager again that came out of a saved file.
pub fn return_to_places(e: &Entity, w: &mut World) {
    let Some(l) = life(e) else { return };
    for p in [l.home, l.site, l.wanted, l.bell].into_iter().flatten() {
        w.take_point(p);
    }
}

fn job(e: &Entity) -> u8 {
    mob::of(e).and_then(|m| m.trade.as_ref()).map_or(NONE, |t| t.job)
}

fn seat(job: u8) -> u8 {
    // The professions follow the work blocks, with the nitwit in between.
    match job {
        NONE | NITWIT => NOTHING,
        j if j < NITWIT => j - 1,
        j => j - 2,
    }
}

fn job_of(seat: u8) -> u8 {
    if seat + 1 < NITWIT { seat + 1 } else { seat + 2 }
}

impl Turn<'_> {
    fn job(&self) -> u8 {
        job(self.e)
    }

    /// Runs in every tick, whatever else the villager does.
    pub(super) fn villager_mind(&mut self) {
        let mut l = self.e.m().life.take().unwrap_or_default();
        let now = self.w.env.game_time;
        self.places(&mut l, now);
        if (self.e.ticks + self.e.id) % 20 == 0 {
            l.foe = self.foe();
            l.item = self.wanted_item(&l);
        }
        if (self.e.ticks + self.e.id) % 200 == 0 {
            let area = grow(self.e.aabb(), 16.0);
            if !self.w.entities.find(&area, |o| o.kind == entity::IRON_GOLEM && !o.is_dead()).is_empty() {
                l.golem_until = now + 599;
            }
        }
        if self.e.is_baby() && (self.e.ticks + self.e.id) % 20 == 0 {
            l.kids = self.others(16.0);
            l.kids.retain(|i| self.w.entities.get(*i).is_some_and(Entity::is_baby));
        }
        if l.decayed == 0 {
            l.decayed = now;
        } else if now >= l.decayed + 24000 {
            l.decayed = now;
            if let Some(t) = &mut self.e.m().trade {
                t.forget_a_little();
            }
        }
        self.take_items(&mut l);
        self.moods(&mut l);
        let panics = l.mode == Mode::Panic;
        let up = l.mode != Mode::Day && self.e.living.as_ref().is_some_and(|l| l.sleeping.is_some());
        let clears = l.display.as_ref().is_some_and(|d| panics || self.w.entities.get(d.to).is_none());
        if clears {
            self.put_away(&mut l);
        }
        self.e.m().life = Some(l);
        if up {
            self.wake_up(now);
        }
        if panics && now % 100 == 0 {
            self.call_golem(now, 3);
        }
        let here = self.e.block();
        if self.e.rng.next_int_bounded(100) == 0 && self.w.raids.at(here).is_some_and(|r| r.1.is_active() && !r.1.is_over()) {
            self.e.event(self.w, 42);
        }
    }

    /// Fear, alarms and raids come before the day's work.
    fn moods(&mut self, l: &mut Life) {
        let hurt = self.e.living.as_ref().and_then(|l| l.last_harm).is_some_and(|h| self.e.ticks - h.1 <= 40);
        let scared = hurt || l.foe.is_some();
        let old = l.mode;
        if scared && l.mode != Mode::Hide {
            l.mode = Mode::Panic;
        } else if l.mode == Mode::Panic {
            let me = self.e.pos;
            let close = self.e.living.as_ref().and_then(|l| l.attacker).and_then(|a| self.w.entities.get(a)).is_some_and(|a| dist2(a.pos, me) <= 36.0);
            if !close {
                l.mode = Mode::Day;
            }
        }
        let here = self.e.block();
        if l.alarm.is_some() && self.w.raids.at(here).is_none() {
            l.mode = Mode::Hide;
        }
        if self.w.rng.next_int_bounded(20) == 0 {
            match self.w.raids.at(here) {
                Some((_, r)) if r.has_begun() && !r.between_waves() => l.mode = Mode::Raid,
                Some(_) => l.mode = Mode::Alert,
                None if matches!(l.mode, Mode::Raid | Mode::Alert) => l.mode = Mode::Day,
                None => {}
            }
            if matches!(l.mode, Mode::Raid | Mode::Alert) && self.w.raids.at(here).is_some_and(|r| r.1.is_lost()) {
                l.mode = Mode::Day;
            }
        }
        if l.mode != old {
            l.cheers = None;
            if l.mode != Mode::Day {
                self.c.halt();
                (l.walk, l.talks, l.mate, l.crop, l.bounce, l.gift_since) = (None, None, None, None, None, None);
                self.stop_feeding(l);
            }
        }
    }

    fn wake_up(&mut self, now: i64) {
        self.e.wake(self.w);
        if let Some(l) = &mut self.e.m().life {
            l.woken = now;
        }
    }

    fn foe(&mut self) -> Option<i32> {
        use entity::*;
        let far = |k: u16| match k {
            DROWNED | FROSTBITE | HUSK | VEX | ZOMBIE | ZOMBIE_VILLAGER => 8.0,
            VINDICATOR | ZOGLIN => 10.0,
            EVOKER | ILLUSIONER | RAVAGER => 12.0,
            PILLAGER => 15.0,
            _ => 0.0f64,
        };
        let area = grow(self.e.aabb(), 15.0);
        let me = self.e.pos;
        let near = self.w.entities.find(&area, |o| {
            let f = far(o.kind);
            f > 0.0 && !o.is_dead() && dist2(o.pos, me) <= f * f
        });
        near.into_iter().find(|id| self.c.sees(self.w, self.e, *id))
    }

    // ---- places ----

    fn places(&mut self, l: &mut Life, now: i64) {
        let me = self.e.pos;
        let asleep = self.e.living.as_ref().is_some_and(|l| l.sleeping.is_some());
        let job = self.job();
        // Forget what is no longer there.
        let own = seat(job);
        let jobs = if job == NONE { JOBS } else if own == NOTHING { 0 } else { 1 << own };
        let gone = |w: &World, p: BlockPos, kinds: u32| near(p, me, 16.0) && !w.point(p).is_some_and(|q| kinds >> q.kind & 1 != 0);
        if l.site.is_some_and(|p| gone(self.w, p, if own == NOTHING { 0 } else { 1 << own })) {
            l.site = None;
        }
        if l.wanted.is_some_and(|p| gone(self.w, p, jobs)) {
            l.wanted = None;
        }
        if let Some(p) = l.home {
            let taken = near(p, me, 16.0) && !asleep && self.w.get(p).tag(T::VillagersCanSleepOnBed) && self.w.get(p).on(Prop::Occupied);
            if gone(self.w, p, 1 << HOME) {
                l.home = None;
            } else if taken && schedule(self.w.env.day_time, self.e.is_baby()) == Does::Rest {
                l.home = None;
                let by = [p.x as f64, p.y as f64, p.z as f64, p.x as f64 + 1.0, p.y as f64 + 1.0, p.z as f64 + 1.0];
                if self.w.entities.find(&by, |o| o.kind == entity::VILLAGER && o.living.as_ref().is_some_and(|l| l.sleeping.is_some())).is_empty() {
                    self.w.release_point(p);
                }
            }
        }
        if l.bell.is_some_and(|p| gone(self.w, p, 1 << BELL)) {
            l.bell = None;
        }
        let adult = !self.e.is_baby();
        if adult && l.site.is_none() && l.wanted.is_none() && jobs != 0
            && let Some(p) = self.search(&mut l.searches[0], jobs, now, false)
        {
            l.wanted = Some(p);
            l.wanted_since = now;
        }
        if l.home.is_none()
            && let Some(p) = self.search(&mut l.searches[1], 1 << HOME, now, true)
        {
            l.home = Some(p);
            self.e.event(self.w, 14);
        }
        if adult && l.bell.is_none()
            && let Some(p) = self.search(&mut l.searches[2], 1 << BELL, now, false)
        {
            l.bell = Some(p);
            self.e.event(self.w, 14);
        }
        // Take the job.
        if let Some(p) = l.wanted
            && near(p, me, 2.0)
        {
            (l.wanted, l.site) = (None, Some(p));
            self.e.event(self.w, 14);
            if job == NONE
                && let Some(q) = self.w.point(p)
                && let Some(j) = self.new_job(job_of(q.kind))
                && let Some(t) = &mut self.e.m().trade
            {
                t.set_job(j);
            }
        } else if let Some(p) = l.wanted
            && job == NONE
            && (self.e.ticks + self.e.id) % 20 == 0
            && let Some(i) = self.who_lost(p)
        {
            // Somebody nearby had this profession and lost the place for it.
            l.wanted = None;
            l.walk = None;
            self.c.halt();
            if let Some(o) = self.w.entities.get_mut(i).and_then(of_mut).and_then(|m| m.life.as_mut()) {
                (o.wanted, o.wanted_since) = (Some(p), now);
            }
        } else if let Some(p) = l.wanted
            && now > l.wanted_since + 1200
        {
            self.w.release_point(p);
            l.wanted = None;
        }
        if l.site.is_none()
            && !matches!(job, NONE | NITWIT)
            && self.e.m().trade.as_ref().is_some_and(|t| !t.is_bound())
            && let Some(j) = self.new_job(NONE)
            && let Some(t) = &mut self.e.m().trade
        {
            t.set_job(j);
        }
    }

    /// What plugins make of a new profession, if they allow it.
    fn new_job(&mut self, job: u8) -> Option<u8> {
        if !rare::on(Rare::Career) {
            return Some(job);
        }
        let all = data().entries("villager_profession");
        let ev = Event { screen: all[job as usize].clone(), ..rare::about(self.e) };
        let ev = self.w.rare(Some(&mut *self.e), Rare::Career, ev)?;
        Some(all.iter().position(|n| *n == ev.screen).map_or(job, |n| n as u8))
    }

    fn who_lost(&self, p: BlockPos) -> Option<i32> {
        let kind = self.w.point(p)?.kind;
        let id = self.e.id;
        let all = self.w.entities.find(&grow(self.e.aabb(), 16.0), |o| {
            o.kind == entity::VILLAGER && o.id != id && !o.is_dead() && seat(job(o)) == kind && life(o).is_some_and(|l| l.wanted.is_none() && l.site.is_none())
        });
        all.into_iter().min_by(|a, b| self.far(*a).total_cmp(&self.far(*b)))
    }

    /// `AcquirePoi`: looks for a free place that can be walked to.
    fn search(&mut self, s: &mut Search, kinds: u32, now: i64, bed: bool) -> Option<BlockPos> {
        if s.next == 0 {
            s.next = now + self.w.rng.next_int_bounded(20) as i64;
            return None;
        }
        if now < s.next {
            return None;
        }
        s.next = now + 20 + self.w.rng.next_int_bounded(20) as i64;
        s.failed.retain(|r| now - r.last < 400);
        let from = self.e.block();
        let mut tried = Vec::new();
        for (_, p) in self.w.points(from, 48, kinds) {
            if !p.free() {
                continue;
            }
            if let Some(r) = s.failed.iter_mut().find(|r| r.at == p.at) {
                if now < r.last + r.wait {
                    continue;
                }
                r.last = now;
                r.wait = (r.wait + self.w.rng.next_int_bounded(40) as i64 + 40).min(400);
            }
            tried.push(p.at);
            if tried.len() == 5 {
                break;
            }
        }
        if bed {
            tried.retain(|p| {
                let s = self.w.get(*p);
                s.tag(T::VillagersCanSleepOnBed) && !s.on(Prop::Occupied)
            });
        }
        for p in &tried {
            if self.reaches(*p) && self.w.take_point(*p) {
                s.failed.clear();
                return Some(*p);
            }
        }
        for at in tried {
            if !s.failed.iter().any(|r| r.at == at) {
                let wait = self.w.rng.next_int_bounded(40) as i64 + 40;
                s.failed.push(Retry { at, last: now, wait });
            }
        }
        None
    }

    fn reaches(&mut self, p: BlockPos) -> bool {
        let (old, target) = (self.c.nav.path.take(), self.c.nav.target.take());
        let reach = self.c.plan(self.e, self.w, p, 1).is_some_and(|p| p.reached);
        (self.c.nav.path, self.c.nav.target) = (old, target);
        reach
    }

    // ---- things ----

    fn picks(&self, l: &Life, s: &Stack) -> bool {
        (s.tag(ItemTag::VillagerPicksUp) || nutrition(s) > 0 || requested(self.job(), s)) && l.has_room(s)
    }

    fn wanted_item(&mut self, l: &Life) -> Option<i32> {
        let area = grow(self.e.aabb(), 4.0);
        let me = self.e.pos;
        let mut near = self.w.entities.find(&area, |o| matches!(&o.body, Body::Item(i) if self.picks(l, &i.stack)) && dist2(o.pos, me) <= 16.0);
        near.sort_by(|a, b| self.far(*a).total_cmp(&self.far(*b)));
        near.into_iter().next()
    }

    fn take_items(&mut self, l: &mut Life) {
        if !self.w.env.rules.mob_griefing || self.e.is_dead() {
            return;
        }
        let area = crate::geo::inflate(self.e.aabb(), [1.0, 0.0, 1.0]);
        for id in self.w.entities.find(&area, |o| matches!(&o.body, Body::Item(i) if i.delay == 0)) {
            let Some(Body::Item(i)) = self.w.entities.get(id).map(|o| &o.body) else { continue };
            let s = i.stack.clone();
            if !self.picks(l, &s) {
                continue;
            }
            let rest = l.stow(s.clone());
            let took = crate::player::take_packet(id, self.e.id, s.count - rest.count);
            self.e.tell_all(self.w, took);
            if rest.is_empty() {
                self.w.remove_entity(id);
            } else if let Some(Body::Item(i)) = self.w.entities.get_mut(id).map(|o| &mut o.body) {
                i.stack = rest;
            }
        }
    }

    /// Throws half of a pile to another villager.
    fn share(&mut self, l: &mut Life, to: i32, test: impl Fn(&Stack) -> bool) {
        let Some(s) = l.bag.iter_mut().find(|s| test(s) && (s.count > s.max_stack() / 2 || s.count > 24)) else { return };
        let n = if s.count > s.max_stack() / 2 { s.count / 2 } else { s.count - 24 };
        let part = s.split(n);
        l.tidy();
        self.toss(to, part);
    }

    fn toss(&mut self, to: i32, it: Stack) {
        let Some(to) = self.w.entities.get(to).map(|t| t.pos) else { return };
        let from = [self.e.pos[0], self.e.pos[1] + self.e.eye as f64 - 0.3f32 as f64, self.e.pos[2]];
        let way = scale(unit(sub(to, self.e.pos)), 0.3f32 as f64);
        self.w.throw_item(from, way, it);
    }

    // ---- golems ----

    fn call_golem(&mut self, now: i64, need: usize) {
        if !wants_golem(self.e, now) {
            return;
        }
        let area = grow(self.e.aabb(), 10.0);
        let all = self.w.entities.find(&area, |o| o.kind == entity::VILLAGER && o.id != self.e.id);
        let agree = 1 + all.iter().filter(|i| self.w.entities.get(**i).is_some_and(|o| wants_golem(o, now))).take(4).count();
        if agree < need || !self.make_golem() {
            return;
        }
        if let Some(l) = &mut self.e.m().life {
            l.golem_until = now + 599;
        }
        for i in all {
            if let Some(l) = self.w.entities.get_mut(i).and_then(of_mut).and_then(|m| m.life.as_mut()) {
                l.golem_until = now + 599;
            }
        }
    }

    /// `SpawnUtil.trySpawnMob` with the old rules for golems.
    fn make_golem(&mut self) -> bool {
        let start = self.e.block();
        for _ in 0..10 {
            let x = self.w.rng.next_int_between_inclusive(-8, 8);
            let z = self.w.rng.next_int_between_inclusive(-8, 8);
            let mut p = start.add(x, 6, z);
            if !self.w.env.border().has(p) {
                continue;
            }
            let mut above = self.w.get(p);
            let mut found = false;
            for _ in 0..13 {
                p = p.rel(Dir::Down);
                let s = self.w.get(p);
                let k = s.kind();
                let bad = matches!(k, Kind::WebBlock | Kind::CactusBlock | Kind::StainedGlassPaneBlock | Kind::StainedGlassBlock | Kind::ConduitBlock | Kind::IceBlock | Kind::TntBlock)
                    || s.is(block::GLASS_PANE)
                    || s.tag(T::Leaves);
                if !bad && (above.is_air() || above.has_fluid()) && (s.solid() || s.is(block::POWDER_SNOW)) {
                    p = p.rel(Dir::Up);
                    found = true;
                    break;
                }
                above = s;
            }
            if !found {
                continue;
            }
            let at = [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5];
            let yaw = self.w.rng.next_float() * 360.0;
            let mut g = mob::make(self.w, entity::IRON_GOLEM, at, yaw);
            mob::settle(&mut g, self.w, Why::Other);
            if crate::spawn::golem_fits(self.w, &g, p) {
                g.why = "village_defense";
                self.w.add_entity(g);
                return true;
            }
        }
        false
    }

    // ---- the day ----

    /// One tick of what a villager wants to do.
    pub(super) fn live(&mut self) {
        let mut l = self.e.m().life.take().unwrap_or_default();
        self.live_with(&mut l);
        self.e.m().life = Some(l);
    }

    fn live_with(&mut self, l: &mut Life) {
        let now = self.w.env.game_time;
        // Work needs a work block, and a meeting a bell.
        let does = match schedule(self.w.env.day_time, self.e.is_baby()) {
            Does::Work if l.site.is_none() => Does::Idle,
            Does::Meet if l.bell.is_none() => Does::Idle,
            d => d,
        };
        if let Some(bed) = self.e.living.as_ref().and_then(|l| l.sleeping) {
            let good = l.mode == Mode::Day && does == Does::Rest && l.home == Some(bed) && self.e.pos[1] > bed.y as f64 + 0.4 && near(bed, self.e.pos, 1.14);
            if !good {
                self.e.wake(self.w);
                l.woken = now;
            }
            return;
        }
        if let Some(c) = self.e.m().trade.as_ref().and_then(|t| t.customer) {
            self.c.halt();
            l.walk = None;
            self.look_to(c);
            return self.put_away(l);
        }
        if let Some(w) = l.walk {
            let there = l.mode == Mode::Day && (now <= l.held || w.reach > 0 && dist_steps(w.to, self.e.block()) <= w.reach);
            if there {
                self.c.halt();
            }
            if there || self.c.idle() {
                l.walk = None;
                if dist_steps(w.to, self.e.block()) <= w.reach {
                    l.lost_since = None;
                }
            } else if self.c.looking <= 0 {
                let at = add(w.to.center(), [0.0, 1.0, 0.0]);
                self.c.look_at(self.e, at);
            }
        }
        if let Some(at) = l.called.take().filter(|_| l.mode == Mode::Day).and_then(|i| self.w.entities.get(i)).map(Entity::block) {
            self.walk(l, at, SPEED, 2, now);
        }
        if l.walk.is_none() {
            if let Some(p) = l.wanted.filter(|_| l.mode == Mode::Day && does != Does::Rest && does != Does::Meet) {
                self.walk(l, p, SPEED, 1, now);
            } else if let Some(at) = l.item.take().and_then(|i| self.w.entities.get(i)).map(Entity::block) {
                self.walk(l, at, SPEED, 0, now);
            }
        }
        match l.mode {
            Mode::Day => {}
            Mode::Panic => return self.flee(l, now),
            Mode::Alert => return self.brace(l, now),
            Mode::Raid => return self.endure(l, now),
            Mode::Hide => return self.hide(l, now),
        }
        if matches!(does, Does::Work | Does::Meet | Does::Idle) {
            self.thank_hero(l, now);
            self.show_goods(l);
        } else {
            l.gift_since = None;
            self.put_away(l);
        }
        match does {
            Does::Rest => self.rest(l, now),
            Does::Work => self.do_work(l, now),
            Does::Meet => self.meet(l, now),
            Does::Idle => self.idle_about(l, now),
            Does::Play => self.play(l, now),
        }
        if does != Does::Work {
            l.crop = None;
            self.stop_feeding(l);
        }
        if !matches!(does, Does::Meet | Does::Idle) {
            l.mate = None;
            if does != Does::Play {
                l.talks = None;
            }
        }
        if !matches!(does, Does::Play | Does::Idle) {
            l.bounce = None;
        }
        self.look_about(l, now);
    }

    // ---- danger ----

    /// `VillageBoundRandomStroll`: anywhere in a village, and back to it from outside.
    fn stroll(&mut self, l: &mut Life, speed: f64, wide: i32, high: i32, now: i64) -> bool {
        let here = self.e.block();
        let mut way = None;
        if !self.w.is_village(here) && self.w.near_village(here, 3) {
            const VILLAGE: u32 = JOBS | 1 << HOME | 1 << BELL;
            let near = self.w.points(here, 64, VILLAGE).into_iter().find(|p| p.1.taken > 0);
            way = near.map(|p| sub(p.1.at.center(), self.e.pos));
        }
        match somewhere(self.e, self.w, wide, high, true, way) {
            Some(p) => self.walk(l, block_at(p), speed, 0, now),
            None => false,
        }
    }

    fn flee(&mut self, l: &mut Life, now: i64) {
        if l.walk.is_none() {
            let hurt_by = self.e.living.as_ref().and_then(|l| l.attacker);
            for foe in [l.foe, hurt_by].into_iter().flatten() {
                let Some(at) = self.w.entities.get(foe).map(|o| o.pos) else { continue };
                if dist2(at, self.e.pos) >= 36.0 {
                    continue;
                }
                let away = sub(self.e.pos, at);
                let to = (0..10).find_map(|_| somewhere(self.e, self.w, 16, 7, true, Some(away)));
                if let Some(p) = to
                    && self.walk(l, block_at(p), SPEED * 1.5, 0, now)
                {
                    break;
                }
            }
        }
        if l.walk.is_none() {
            self.stroll(l, SPEED * 1.5, 2, 2, now);
        }
        self.glance(l, now);
    }

    /// A raid is coming: off to the bell, to ring it.
    fn brace(&mut self, l: &mut Life, now: i64) {
        if let Some(b) = l.bell
            && self.w.rng.next_float() > 0.95
            && dist2(b.corner(), self.e.block().corner()) < 9.0
        {
            let s = self.w.get(b);
            if s.is(block::BELL) {
                crate::blocks::redstone::ring(self.w, s, b, Dir::from_id(s.val(Prop::Facing)));
            }
        }
        if l.walk.is_none() {
            if self.w.rng.next_int_bounded(8) < 6 && l.bell.is_some() {
                if let Some(b) = l.bell
                    && !self.head_at(l, b, SPEED * 1.5, 2, 150, 200, now)
                {
                    l.bell = None;
                }
            } else {
                self.stroll(l, SPEED * 1.5, 10, 7, now);
            }
        }
        self.glance(l, now);
    }

    fn endure(&mut self, l: &mut Life, now: i64) {
        let here = self.e.block();
        let (won, over) = self.w.raids.at(here).map_or((false, true), |r| (r.1.is_won(), r.1.is_over()));
        if won || l.cheers.is_some() {
            self.cheer(l, now, won);
        } else if !over {
            self.find_shelter(l, 24, SPEED * 1.4, 1, now);
        }
        self.glance(l, now);
    }

    fn under_open_sky(&self, p: BlockPos) -> bool {
        self.w.sees_sky(p) && self.w.height(crate::chunk::Height::MotionBlocking, p) as f64 <= self.e.pos[1]
    }

    /// The raid is won: out of the houses, and up with the fireworks.
    fn cheer(&mut self, l: &mut Life, now: i64, won: bool) {
        let here = self.e.block();
        if won && l.walk.is_none() {
            if self.w.rng.next_int_bounded(7) < 5 {
                if !self.w.sees_sky(here) {
                    for _ in 0..10 {
                        let r = &mut self.e.rng;
                        let p = here.add(r.next_int_bounded(20) - 10, r.next_int_bounded(6) - 3, r.next_int_bounded(20) - 10);
                        if self.under_open_sky(p) {
                            self.walk(l, p, SPEED, 0, now);
                            break;
                        }
                    }
                }
            } else {
                self.stroll(l, SPEED * 1.1, 10, 7, now);
            }
        }
        let Some(since) = l.cheers else {
            if won && self.under_open_sky(here) {
                l.cheers = Some(now);
            }
            return;
        };
        if now - since > 600 || self.w.raids.at(here).is_none() {
            (l.cheers, l.mode) = (None, Mode::Day);
            return;
        }
        if self.e.rng.next_int_bounded(100) == 0 {
            self.e.voice(self.w, crate::entity::living::Voice::Cheer);
        }
        if self.e.rng.next_int_bounded(200) == 0 && self.under_open_sky(here) {
            const COLOURS: [i32; 16] =
                [15790320, 15435844, 12801229, 6719955, 14602026, 4312372, 14188952, 4408131, 11250603, 2651799, 8073150, 2437522, 5320730, 3887386, 11743532, 1973019];
            let colour = COLOURS[self.e.rng.next_int_bounded(16) as usize];
            let mut b = vs_net::Writer::new();
            b.varint(self.e.rng.next_int_bounded(3)).varint(1).varint(4).varint(1).i32(colour).varint(0).bool(false).bool(false);
            let mut it = Stack::new(item::FIREWORK_ROCKET, 1);
            it.set(vs_data::ids::component::FIREWORKS, crate::item::Value::Raw(b.0.into()));
            let at = [self.e.pos[0], self.e.pos[1] + self.e.eye as f64, self.e.pos[2]];
            super::super::shot::firework(self.w, at, &it, Some(self.e.id), false, false);
        }
    }

    fn hide(&mut self, l: &mut Life, now: i64) {
        if let (Some(p), Some(since)) = (l.hiding, l.alarm) {
            if l.hidden > 300 || since + 300 <= now {
                (l.alarm, l.hiding, l.hidden, l.mode) = (None, None, 0, Mode::Day);
                return;
            }
            if dist2(p.corner(), self.e.block().corner()) < 9.0 {
                l.hidden += 1;
            }
        } else if l.alarm.is_none_or(|a| a + 300 <= now) {
            // Without any bed around there is nowhere to hide.
            (l.alarm, l.mode) = (None, Mode::Day);
            return;
        }
        self.find_shelter(l, 32, SPEED * 1.25, 2, now);
        self.glance(l, now);
    }

    /// `LocateHidingPlace`: any bed will do.
    fn find_shelter(&mut self, l: &mut Life, far: i32, speed: f64, close: i32, now: i64) {
        if l.walk.is_some() || now < l.puzzled {
            return;
        }
        let here = self.e.block();
        let me = self.e.pos;
        let at = self.w.points(here, close + 1, 1 << HOME).first().map(|p| p.1.at).filter(|p| near(*p, me, close as f64));
        let at = at.or_else(|| {
            let all = self.w.points(here, far, 1 << HOME);
            (!all.is_empty()).then(|| all[self.e.rng.next_int_bounded(all.len() as i32) as usize].1.at)
        });
        let Some(p) = at.or(l.home) else { return };
        l.hiding = Some(p);
        if !near(p, me, close as f64) {
            self.walk(l, p, speed, close, now);
        }
    }

    // ---- players ----

    /// `GiveGiftToHero`.
    fn thank_hero(&mut self, l: &mut Life, now: i64) {
        let heroes = self.w.entities.players.iter().any(|p| self.w.entities.get(*p).is_some_and(|p| p.effect(effect::HERO_OF_THE_VILLAGE).is_some()));
        if !heroes && l.gift_since.is_none() {
            return;
        }
        let me = self.e.pos;
        let hero = nearest(self.w, self.e, &Who::Player, [48.0; 3], |o| dist2(o.pos, me) <= 48.0 * 48.0);
        let hero = hero.filter(|h| self.w.entities.get(*h).is_some_and(|p| p.effect(effect::HERO_OF_THE_VILLAGE).is_some()) && self.c.sees(self.w, self.e, *h));
        let mut done = hero.is_none() || l.gift_since.is_some_and(|s| now - s > 100);
        if let Some(h) = hero {
            let Some(since) = l.gift_since else {
                let n = l.gift_in.get_or_insert(600);
                if *n > 0 {
                    *n -= 1;
                } else {
                    l.gift_since = Some(now);
                }
                return;
            };
            self.look_to(h);
            let at = self.w.entities.get(h).map(Entity::block).unwrap_or_default();
            if dist2(at.corner(), self.e.block().corner()) >= 25.0 {
                if l.walk.is_none() {
                    self.walk(l, at, SPEED, 5, now);
                }
            } else if now - since > 20 {
                let job = self.job();
                let kind = if self.e.is_baby() {
                    "baby"
                } else if matches!(job, NONE | NITWIT) {
                    "unemployed"
                } else {
                    vs_data::data().entries("villager_profession")[job as usize].trim_start_matches("minecraft:")
                };
                let case = crate::loot::Case { pos: self.e.block(), this: Some(self.e.describe(self.w)), ..Default::default() };
                for s in self.w.loot(&format!("gameplay/hero_of_the_village/{kind}_gift"), &case) {
                    self.toss(h, s);
                }
                done = true;
            }
        }
        if done && l.gift_since.take().is_some() {
            l.gift_in = Some(600 + self.w.rng.next_int_bounded(6001));
        }
    }

    fn put_away(&mut self, l: &mut Life) {
        if l.display.take().is_some_and(|d| !d.goods.is_empty()) {
            self.hold(Stack::EMPTY, 0.085);
        }
    }

    fn hold(&mut self, it: Stack, drops: f32) {
        if let Some(h) = self.e.gear_mut(Gear::Hand) {
            *h = it;
        }
        self.e.m().drops[Gear::Hand as usize] = drops;
    }

    /// `ShowTradesToPlayer`: holds up what a player next to it could buy.
    fn show_goods(&mut self, l: &mut Life) {
        if self.e.is_baby() || l.fed.is_some() {
            return self.put_away(l);
        }
        let me = self.e.pos;
        if l.display.is_none() {
            if (self.e.ticks + self.e.id) % 20 != 0 || l.talks.is_some() {
                return;
            }
            let Some(p) = nearest(self.w, self.e, &Who::Player, [4.0; 3], |o| dist2(o.pos, me) <= 16.0) else { return };
            if !self.c.sees(self.w, self.e, p) {
                return;
            }
            l.display = Some(Display { to: p, held: 0, goods: Vec::new(), at: 0, turn: 0, left: 40 });
        }
        let Some(d) = &mut l.display else { return };
        let held = self.w.entities.get(d.to).filter(|p| !p.is_dead() && dist2(p.pos, me) <= 17.0).map(|p| p.gear(Gear::Hand).item);
        let Some(held) = held.filter(|_| d.left > 0) else { return self.put_away(l) };
        d.left -= 1;
        let to = d.to;
        let mut show = None;
        if held != d.held {
            let had = !d.goods.is_empty();
            d.held = held;
            d.goods = trade::goods_for(self.e, self.w, held);
            if let Some(g) = d.goods.first() {
                (d.left, d.at, d.turn) = (900, 0, 0);
                show = Some((g.clone(), 0.0));
            } else if had {
                show = Some((Stack::EMPTY, 0.085));
            }
        }
        if d.goods.is_empty() {
            d.left = d.left.min(40);
        } else if d.goods.len() > 1 {
            d.turn += 1;
            if d.turn >= 40 {
                (d.turn, d.at) = (0, (d.at + 1) % d.goods.len());
                show = Some((d.goods[d.at].clone(), 0.0));
            }
        }
        if let Some((it, n)) = show {
            self.hold(it, n);
        }
        self.look_to(to);
    }

    // ---- children ----

    /// Draws an order in which to try several things, the weightier ones earlier.
    pub(super) fn order<const N: usize>(&mut self, weights: [i32; N]) -> [usize; N] {
        let keys = weights.map(|n| -(self.w.rng.next_float() as f64).powf(1.0 / n as f64));
        let mut all: [usize; N] = std::array::from_fn(|i| i);
        all.sort_by(|a, b| keys[*a].total_cmp(&keys[*b]));
        all
    }

    fn play(&mut self, l: &mut Life, now: i64) {
        l.kids.retain(|i| self.w.entities.get(*i).is_some_and(|o| !o.is_dead()));
        if !l.kids.is_empty() {
            if l.walk.is_none() && self.w.rng.next_int_bounded(10) == 0 {
                self.play_tag(l, now);
            }
            return;
        }
        if self.bounces(l) || now < l.rest_until {
            return;
        }
        for k in self.order([2, 1, 1, 1, 2, 2]) {
            let begins = match k {
                0 => self.go_see(l, entity::VILLAGER, now),
                1 => self.go_see(l, entity::CAT, now),
                2 => l.walk.is_none() && (self.stroll(l, SPEED, 10, 7, now) || true),
                3 => self.follow_look(l, now),
                4 => self.find_bounce(l, now),
                _ => {
                    l.rest_until = now + 20 + self.w.rng.next_int_bounded(21) as i64;
                    true
                }
            };
            if begins {
                break;
            }
        }
    }

    /// `PlayTagWithOtherKids`.
    fn play_tag(&mut self, l: &mut Life, now: i64) {
        let id = self.e.id;
        let chases = |w: &World, i: i32| w.entities.get(i).and_then(life).and_then(|l| l.talks);
        if l.kids.iter().any(|k| chases(self.w, *k) == Some(id)) {
            for _ in 0..10 {
                if let Some(p) = somewhere(self.e, self.w, 20, 8, true, None).map(block_at)
                    && self.w.is_village(p)
                {
                    self.walk(l, p, 0.6, 0, now);
                    return;
                }
            }
            return;
        }
        let mut chased: Vec<(i32, i32)> = Vec::new();
        for t in l.kids.iter().filter_map(|k| chases(self.w, *k)) {
            match chased.iter_mut().find(|c| c.1 == t) {
                Some(c) => c.0 += 1,
                None => chased.push((1, t)),
            }
        }
        chased.retain(|c| c.0 <= 5 && c.1 != id);
        let to = chased.iter().min_by_key(|c| c.0).map(|c| c.1).or(l.kids.first().copied());
        if let Some(t) = to
            && let Some(at) = self.w.entities.get(t).map(Entity::block)
        {
            l.talks = Some(t);
            self.look_to(t);
            self.walk(l, at, 0.6, 1, now);
        }
    }

    fn springy(&self, p: BlockPos) -> bool {
        self.w.get(p).tag(T::VillagerBabiesCanJumpOnBed)
    }

    /// `JumpOnBed`: looks for a bed to jump on.
    fn find_bounce(&mut self, l: &mut Life, now: i64) -> bool {
        if !self.e.is_baby() || l.walk.is_some() || now < l.puzzled {
            return false;
        }
        let here = self.e.block();
        let beds: Vec<BlockPos> = self.w.points(here, 48, 1 << HOME).into_iter().take(5).map(|p| p.1.at).collect();
        let Some(bed) = beds.into_iter().find(|b| self.reaches(*b)) else {
            l.puzzled = now + 40;
            return false;
        };
        let jumps = 3 + self.w.rng.next_int_bounded(4);
        l.bounce = Some(Bounce { bed, patience: 100, jumps, rest: 0 });
        self.walk(l, bed, SPEED, 0, now);
        true
    }

    fn bounces(&mut self, l: &mut Life) -> bool {
        let Some(mut b) = l.bounce else { return false };
        let here = self.e.block();
        let on = self.springy(here);
        let over = on || self.springy(here.rel(Dir::Down));
        if !self.e.is_baby() || !self.springy(b.bed) || !over && b.patience <= 0 || over && b.jumps <= 0 {
            l.bounce = None;
            return false;
        }
        if !over {
            b.patience -= 1;
        } else if b.rest > 0 {
            b.rest -= 1;
        } else if on {
            self.c.jump = true;
            b.jumps -= 1;
            b.rest = 5;
        }
        l.bounce = Some(b);
        true
    }

    /// `InteractWith` for those one only walks up to.
    fn go_see(&mut self, l: &mut Life, kind: u16, now: i64) -> bool {
        if l.walk.is_some() {
            return false;
        }
        let me = self.e.pos;
        let who = nearest(self.w, self.e, &Who::Kinds(vec![kind]), [8.0; 3], |o| dist2(o.pos, me) <= 64.0);
        let Some(i) = who.filter(|i| self.c.sees(self.w, self.e, *i)) else { return false };
        l.stares = Some((i, now + 45));
        self.look_to(i);
        if let Some(at) = self.w.entities.get(i).map(Entity::block) {
            self.walk(l, at, SPEED, 2, now);
        }
        true
    }

    fn follow_look(&mut self, l: &mut Life, now: i64) -> bool {
        let Some((i, _)) = l.stares.filter(|s| l.walk.is_none() && now < s.1) else { return false };
        let Some(at) = self.w.entities.get(i).map(Entity::block) else { return false };
        self.walk(l, at, SPEED, 2, now);
        true
    }

    fn look_to(&mut self, id: i32) {
        let at = self.eyes_of(id);
        self.c.look_at(self.e, at);
    }

    fn look_about(&mut self, l: &mut Life, now: i64) {
        self.stare(l, now, vec![entity::VILLAGER, entity::CAT]);
    }

    /// The same for one that has other things to worry about.
    fn glance(&mut self, l: &mut Life, now: i64) {
        self.stare(l, now, vec![entity::VILLAGER]);
    }

    fn stare(&mut self, l: &mut Life, now: i64, kinds: Vec<u16>) {
        match l.stares {
            Some((i, until)) if now < until && self.w.entities.get(i).is_some() => {
                if self.c.looking <= 0 {
                    self.look_to(i);
                }
                return;
            }
            _ => l.stares = None,
        }
        if self.c.looking <= 0 && self.e.rng.next_int_bounded(60) == 0 {
            let me = self.e.pos;
            let who = if self.e.rng.next_bool() { Who::Player } else { Who::Kinds(kinds) };
            if let Some(i) = nearest(self.w, self.e, &who, [8.0, 3.0, 8.0], |o| dist2(o.pos, me) <= 64.0) {
                l.stares = Some((i, now + 45 + self.e.rng.next_int_bounded(46) as i64));
                self.look_to(i);
            }
        }
    }

    /// Sets out for a place. A place that cannot be reached is remembered.
    fn walk(&mut self, l: &mut Life, to: BlockPos, speed: f64, reach: i32, now: i64) -> bool {
        if dist_steps(to, self.e.block()) <= reach {
            l.lost_since = None;
            return true;
        }
        if now <= l.held && l.mode == Mode::Day {
            return true;
        }
        if now < l.puzzled {
            return false;
        }
        let p = self.c.plan(self.e, self.w, to, reach);
        match &p {
            Some(p) if p.reached => l.lost_since = None,
            _ => _ = l.lost_since.get_or_insert(now),
        }
        let ok = self.c.follow(self.e, self.w, p, speed);
        if ok {
            l.walk = Some(Walk { to, reach });
        } else {
            // Looking for a way that is not there costs the most, so it waits a moment.
            l.puzzled = now + 10;
        }
        ok
    }

    /// `SetWalkTargetFromBlockMemory`. False if the place was given up.
    fn head_for(&mut self, l: &mut Life, at: BlockPos, close: i32, far: i32, patience: i64, now: i64) -> bool {
        self.head_at(l, at, SPEED, close, far, patience, now)
    }

    #[allow(clippy::too_many_arguments)]
    fn head_at(&mut self, l: &mut Life, at: BlockPos, speed: f64, close: i32, far: i32, patience: i64, now: i64) -> bool {
        if l.walk.is_some() {
            return true;
        }
        if l.lost_since.is_some_and(|s| now - s > patience) {
            l.lost_since = Some(now);
            self.w.release_point(at);
            return false;
        }
        let steps = dist_steps(at, self.e.block());
        if steps > far {
            let way = sub(at.center(), self.e.pos);
            if let Some(p) = somewhere(self.e, self.w, 15, 7, true, Some(way)) {
                self.walk(l, block_at(p), speed, close, now);
            }
        } else if steps > close {
            self.walk(l, at, speed, close, now);
        }
        true
    }

    fn rest(&mut self, l: &mut Life, now: i64) {
        let Some(bed) = l.home else {
            return self.homeless(l, now);
        };
        if !self.head_for(l, bed, 1, 150, 1200, now) {
            l.home = None;
            return;
        }
        let s = self.w.get(bed);
        let woken = now - l.woken;
        if near(bed, self.e.pos, 2.0) && s.tag(T::VillagersCanSleepOnBed) && !s.on(Prop::Occupied) && !(1..100).contains(&woken) {
            self.c.halt();
            l.walk = None;
            crate::interact::fall_asleep(self.e, self.w, bed);
            l.slept = Some(now);
        }
    }

    /// A night without a bed: near one, or under a roof at least.
    fn homeless(&mut self, l: &mut Life, now: i64) {
        if now < l.rest_until {
            return;
        }
        if l.walk.is_some() {
            // It begins to rest while it still walks.
            l.rest_until = now + 20 + self.w.rng.next_int_bounded(21) as i64;
            return;
        }
        let here = self.e.block();
        for k in self.order([1, 4, 2, 2]) {
            let begins = match k {
                0 if now >= l.puzzled => {
                    let beds: Vec<BlockPos> = self.w.points(here, 48, 1 << HOME).into_iter().take(5).map(|p| p.1.at).collect();
                    let far = beds.first().is_some_and(|b| dist2(b.corner(), here.corner()) > 4.0);
                    let bed = if far { beds.into_iter().find(|b| self.reaches(*b)) } else { None };
                    if far && bed.is_none() {
                        l.puzzled = now + 20;
                    }
                    bed.is_some_and(|b| self.walk(l, b, SPEED, 1, now))
                }
                1 if !self.w.sees_sky(here) => {
                    let n = self.w.rng.next_int_bounded(27);
                    let p = here.add(n % 3 - 1, n / 9 - 1, n / 3 % 3 - 1);
                    if !self.w.sees_sky(p) && self.w.get(p.rel(Dir::Down)).solid() && !self.w.get(p).solid() {
                        self.walk(l, p, SPEED, 0, now);
                    }
                    true
                }
                2 if !self.w.is_village(here) => {
                    if self.stroll(l, SPEED, 15, 7, now)
                        && let Some(w) = &mut l.walk
                    {
                        w.reach = 4;
                    }
                    true
                }
                3 => {
                    l.rest_until = now + 20 + self.w.rng.next_int_bounded(21) as i64;
                    true
                }
                _ => false,
            };
            if begins {
                break;
            }
        }
    }

    fn do_work(&mut self, l: &mut Life, now: i64) {
        let Some(site) = l.site else {
            return;
        };
        if !self.head_for(l, site, 9, 100, 1200, now) {
            l.site = None;
            return;
        }
        if l.crop.is_some() {
            return self.farm(l, now);
        }
        if l.fed.is_some() {
            return self.feed_crops(l, now);
        }
        let farmer = self.job() == FARMER;
        // One of several things at a time, the likelier ones first.
        match self.w.rng.next_int_bounded(if farmer { 25 } else { 19 }) {
            0..7 => {
                if now - l.looked_for_work >= 300 && self.w.rng.next_int_bounded(2) == 0 {
                    l.looked_for_work = now;
                    if near(site, self.e.pos, 1.73) {
                        self.at_work(l, site, now);
                    }
                }
            }
            7..9 => {
                if near(site, self.e.pos, 4.0) && now > l.strolls[0] {
                    l.strolls[0] = now + 180;
                    if let Some(p) = somewhere(self.e, self.w, 8, 6, true, None) {
                        self.walk(l, block_at(p), 0.4, 1, now);
                    }
                }
            }
            9..14 => {
                if near(site, self.e.pos, 10.0) && now > l.strolls[1] {
                    l.strolls[1] = now + 80;
                    self.walk(l, site, 0.4, 1, now);
                }
            }
            14..19 => {
                if farmer && near(site, self.e.pos, 6.0) && now > l.strolls[2] {
                    l.strolls[2] = now + 100;
                    self.find_fields(l);
                    if !l.fields.is_empty() {
                        let p = l.fields[self.w.rng.next_int_bounded(l.fields.len() as i32) as usize];
                        self.walk(l, p, SPEED, 1, now);
                    }
                }
            }
            _ => {
                if self.e.ticks % 10 == 0 && l.walk.is_none() && (l.fed_last == 0 || l.fed_last + 160 <= self.e.ticks) && l.count(item::BONE_MEAL) > 0 {
                    l.fed = self.hungry_crop();
                    if let Some(p) = l.fed {
                        self.hold(Stack::new(item::BONE_MEAL, 1), 0.085);
                        (l.fed_next, l.fed_for) = (now, 0);
                        self.c.look_at(self.e, p.center());
                        self.walk(l, p, SPEED, 1, now);
                        return;
                    }
                }
                if l.walk.is_none() && now > l.crop_next && self.w.env.rules.mob_griefing {
                    l.crop = self.ripe();
                    l.crop_left = 200;
                    if let Some(p) = l.crop {
                        self.walk(l, p, SPEED, 1, now);
                    }
                }
            }
        }
    }

    /// A crop next to the farmer that could still grow.
    fn hungry_crop(&mut self) -> Option<BlockPos> {
        let me = self.e.block();
        let (mut found, mut n) = (None, 0);
        for i in 0..27 {
            let p = me.add(i / 9 - 1, i / 3 % 3 - 1, i % 3 - 1);
            if crate::blocks::grow::is_crop(self.w.get(p)) && !crate::blocks::grow::ripe(self.w.get(p)) {
                n += 1;
                if self.w.rng.next_int_bounded(n) == 0 {
                    found = Some(p);
                }
            }
        }
        found
    }

    fn stop_feeding(&mut self, l: &mut Life) {
        if l.fed.take().is_some() {
            self.hold(Stack::EMPTY, 0.085);
            l.fed_last = self.e.ticks;
        }
    }

    /// `UseBonemeal`.
    fn feed_crops(&mut self, l: &mut Life, now: i64) {
        let Some(p) = l.fed.filter(|_| l.fed_for < 80) else { return self.stop_feeding(l) };
        if now < l.fed_next {
            return;
        }
        if !near(p, self.e.pos, 1.0) {
            // Out of reach for good.
            if l.walk.is_none() {
                self.stop_feeding(l);
            }
            return;
        }
        if let Some(i) = l.bag.iter().position(|s| s.is(item::BONE_MEAL))
            && crate::blocks::grow::bone_meal(self.w, p)
        {
            l.bag[i].shrink(1);
            l.tidy();
            self.w.level_event(None, 1505, p, 15);
            l.fed = self.hungry_crop();
            l.fed_next = now + 40;
            match l.fed {
                Some(p) => _ = self.walk(l, p, SPEED, 1, now),
                None => {
                    self.hold(Stack::EMPTY, 0.085);
                    l.fed_last = self.e.ticks;
                }
            }
        }
        l.fed_for += 1;
    }

    /// Farmland within four blocks.
    fn find_fields(&mut self, l: &mut Life) {
        let p = self.e.block();
        l.fields.clear();
        for x in -4..=4 {
            for y in -2..=2 {
                for z in -4..=4 {
                    let q = p.add(x, y, z);
                    if self.w.get(q).is(block::FARMLAND) {
                        l.fields.push(q);
                    }
                }
            }
        }
    }

    fn at_work(&mut self, l: &mut Life, site: BlockPos, now: i64) {
        self.c.look_at(self.e, site.center());
        let snd = trade::work_sound(self.job());
        if let Some(s) = snd {
            self.e.sound(self.w, s, 1.0, 1.0);
        }
        if self.job() == FARMER && self.w.get(site).is(block::COMPOSTER) {
            self.bake(l);
            self.compost(l, site);
        }
        let day = self.w.env.day_time / 24000;
        trade::restock(self.e, self.w, now, day);
    }

    fn bake(&mut self, l: &mut Life) {
        if l.count(item::BREAD) > 36 {
            return;
        }
        let n = (l.count(item::WHEAT) / 3).min(3);
        let mut used = n * 3;
        for s in l.bag.iter_mut().filter(|s| s.is(item::WHEAT)) {
            let k = used.min(s.count);
            s.shrink(k);
            used -= k;
        }
        l.tidy();
        if n > 0 {
            let rest = l.stow(Stack::new(item::BREAD, n));
            if !rest.is_empty() {
                self.w.spawn_item(add(self.e.pos, [0.0, 0.5, 0.0]), rest);
            }
        }
    }

    fn compost(&mut self, l: &mut Life, site: BlockPos) {
        if self.w.get(site).get(Prop::Level) == Some(8) {
            crate::blocks::container::harvest_composter(self.w, site);
        }
        let before = self.w.get(site);
        let mut left = 20;
        let mut seen = [0; 2];
        for i in (0..l.bag.len()).rev() {
            let Some(k) = [item::WHEAT_SEEDS, item::BEETROOT_SEEDS].iter().position(|i2| l.bag[i].is(*i2)) else { continue };
            seen[k] += l.bag[i].count;
            for _ in 0..(seen[k] - 10).min(left).min(l.bag[i].count) {
                left -= 1;
                let s = self.w.get(site);
                let it = l.bag[i].clone();
                crate::blocks::container::compost(Some(&mut *self.e), self.w, s, site, &it, true);
                l.bag[i].shrink(1);
                if self.w.get(site).get(Prop::Level) == Some(7) {
                    left = 0;
                    break;
                }
            }
            if left == 0 {
                break;
            }
        }
        l.tidy();
        let changed = self.w.get(site) != before;
        self.w.level_event(None, 1500, site, changed as i32);
    }

    fn workable(&self, p: BlockPos) -> bool {
        let s = self.w.get(p);
        s.is_air() && self.w.get(p.rel(Dir::Down)).is(block::FARMLAND) || crate::blocks::grow::ripe(s)
    }

    /// A field next to the farmer that has something to do.
    fn ripe(&mut self) -> Option<BlockPos> {
        let me = self.e.block();
        let mut out = Vec::new();
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let p = me.add(x, y, z);
                    if self.workable(p) {
                        out.push(p);
                    }
                }
            }
        }
        if out.is_empty() { None } else { Some(out[self.w.rng.next_int_bounded(out.len() as i32) as usize]) }
    }

    /// `HarvestFarmland.tick`.
    fn farm(&mut self, l: &mut Life, now: i64) {
        let Some(p) = l.crop else { return };
        l.crop_left -= 1;
        if l.crop_left <= 0 || l.walk.is_none() && !near(p, self.e.pos, 1.5) {
            l.crop = None;
            l.crop_next = now + 40;
            return;
        }
        if !near(p, self.e.pos, 1.0) && l.walk.is_some() || now <= l.crop_next {
            return;
        }
        let s = self.w.get(p);
        if crate::blocks::grow::ripe(s) {
            self.w.destroy(p, true);
        }
        if s.is_air() && self.w.get(p.rel(Dir::Down)).is(block::FARMLAND) {
            let seed = l.bag.iter_mut().find(|s| s.tag(ItemTag::VillagerPlantableSeeds) && s.info().kind == ItemKind::BlockItem);
            if let Some(it) = seed
                && let Some(b) = it.info().block
            {
                self.w.set_all(p, vs_data::default_state(b));
                self.w.notice_by(vs_data::ids::game_event::BLOCK_PLACE, p, self.e);
                self.w.sound(None, p, sound::ITEM_CROP_PLANT, 1.0, 1.0);
                it.shrink(1);
                l.tidy();
            }
        }
        l.crop = self.ripe();
        l.crop_next = now + if l.crop.is_some() { 20 } else { 40 };
        if let Some(p) = l.crop {
            self.walk(l, p, SPEED, 1, now);
        }
    }

    // ---- other villagers ----

    fn others(&mut self, far: f64) -> Vec<i32> {
        let me = self.e.pos;
        let id = self.e.id;
        let area = grow(self.e.aabb(), far);
        let mut v = self.w.entities.find(&area, |o| o.kind == entity::VILLAGER && o.id != id && !o.is_dead() && dist2(o.pos, me) <= far * far);
        v.sort_by(|a, b| self.far(*a).total_cmp(&self.far(*b)));
        v.retain(|i| self.c.sees(self.w, self.e, *i));
        v
    }

    fn meet(&mut self, l: &mut Life, now: i64) {
        if let Some(b) = l.bell
            && !self.head_for(l, b, 6, 100, 200, now)
        {
            l.bell = None;
        }
        if l.talks.is_none()
            && let Some(b) = l.bell
        {
            if self.w.rng.next_int_bounded(2) == 0 {
                if near(b, self.e.pos, 40.0) && now > l.strolls[0] {
                    l.strolls[0] = now + 180;
                    if let Some(p) = somewhere(self.e, self.w, 8, 6, true, None) {
                        self.walk(l, block_at(p), 0.4, 1, now);
                    }
                }
            } else if self.w.rng.next_int_bounded(100) == 0 && near(b, self.e.pos, 4.0) {
                l.talks = self.others(32f64.sqrt()).first().copied();
            }
        }
        self.talk(l, now);
    }

    fn idle_about(&mut self, l: &mut Life, now: i64) {
        self.talk(l, now);
        self.court(l, now);
        if self.bounces(l) || now < l.rest_until {
            return;
        }
        for k in self.order([2, 1, 1, 1, 1, 1, 1]) {
            let begins = match k {
                0 => {
                    let seen = l.walk.is_none() && self.go_see(l, entity::VILLAGER, now);
                    if let Some(s) = l.stares.filter(|_| seen && l.display.is_none()) {
                        l.talks = Some(s.0);
                    }
                    seen
                }
                1 => self.woo(l, now),
                2 => self.go_see(l, entity::CAT, now),
                3 => l.walk.is_none() && (self.stroll(l, SPEED, 10, 7, now) || true),
                4 => self.follow_look(l, now),
                5 => self.find_bounce(l, now),
                _ => {
                    l.rest_until = now + 30 + self.w.rng.next_int_bounded(31) as i64;
                    true
                }
            };
            if begins {
                break;
            }
        }
    }

    fn woo(&mut self, l: &mut Life, now: i64) -> bool {
        if l.walk.is_some() || l.mate.is_some() || !can_breed_now(self.e, l) {
            return false;
        }
        let mate = self.others(8.0).into_iter().find(|i| self.w.entities.get(*i).is_some_and(can_breed));
        let Some(i) = mate else { return false };
        l.mate = Some((i, now + 275 + self.e.rng.next_int_bounded(50) as i64));
        self.both(i, 18);
        true
    }

    /// Walks up to somebody. True once they are close.
    fn meet_up(&mut self, l: &mut Life, id: i32, now: i64) -> bool {
        self.look_to(id);
        let far = self.far(id);
        if l.walk.is_none() && far > 4.0
            && let Some(at) = self.w.entities.get(id).map(Entity::block)
        {
            self.walk(l, at, SPEED, 2, now);
        }
        far <= 5.0
    }

    /// Two that are busy with each other stay where they are.
    fn hold_both(&mut self, l: &mut Life, id: i32, now: i64) {
        l.held = now + 1;
        if let Some(o) = self.w.entities.get_mut(id).and_then(of_mut).and_then(|m| m.life.as_mut()) {
            o.held = now + 1;
        }
    }

    fn both(&mut self, other: i32, code: u8) {
        self.w.with_entity(other, |w, o| o.event(w, code));
        self.e.event(self.w, code);
    }

    /// `TradeWithVillager`.
    fn talk(&mut self, l: &mut Life, now: i64) {
        let Some(id) = l.talks else { return l.talking = None };
        if l.talking.is_none() {
            // Both set out for each other.
            if let Some(o) = self.w.entities.get_mut(id).and_then(of_mut).and_then(|m| m.life.as_mut()) {
                o.called = Some(self.e.id);
            }
        }
        let since = *l.talking.get_or_insert(now);
        let there = self.w.entities.get(id).is_some_and(|o| !o.is_dead()) && self.far(id) < 256.0;
        if !there || now > since + 60 {
            (l.talks, l.talking) = (None, None);
            return;
        }
        self.look_to(id);
        if since == now {
            let at = self.w.entities.get(id).map_or(self.e.block(), Entity::block);
            self.walk(l, at, SPEED, 2, now);
        }
        if self.far(id) > 5.0 {
            return;
        }
        self.hold_both(l, id, now);
        let rested = |t: i64| now < t || now >= t + 1200;
        let theirs = self.w.entities.get(id).and_then(life).map(|o| (o.gossiped, o.stock()));
        let Some((last, stock)) = theirs else { return };
        if rested(l.gossiped) && rested(last) {
            self.hear(id);
            l.gossiped = now;
            if let Some(o) = self.w.entities.get_mut(id).and_then(of_mut).and_then(|m| m.life.as_mut()) {
                o.gossiped = now;
            }
            // The meeting may convince them that they need a golem.
            let own = std::mem::take(l);
            self.e.m().life = Some(Box::new(own));
            self.call_golem(now, 5);
            *l = *self.e.m().life.take().unwrap_or_default();
        }
        let farmer = self.job() == FARMER;
        if l.stock() >= 24 && (farmer || stock < 12) {
            self.share(l, id, |s| nutrition(s) > 0);
        }
        if farmer && l.count(item::WHEAT) > 32 {
            self.share(l, id, |s| s.is(item::WHEAT));
        }
        let theirs = self.w.entities.get(id).map_or(NONE, job);
        let mine = self.job();
        self.share(l, id, |s| requested(theirs, s) && !requested(mine, s));
    }

    fn hear(&mut self, id: i32) {
        let Some(from) = self.w.entities.get(id).and_then(mob::of).and_then(|m| m.trade.as_ref()).map(|t| t.rumours()) else { return };
        let e = &mut *self.e;
        let mut own = e.m().trade.take();
        if let Some(t) = &mut own {
            t.listen(&from, &mut e.rng);
        }
        e.m().trade = own;
    }

    /// `VillagerMakeLove`.
    fn court(&mut self, l: &mut Life, now: i64) {
        let Some((id, birth)) = l.mate else { return };
        let ok = now <= birth && can_breed_now(self.e, l) && self.w.entities.get(id).is_some_and(can_breed);
        if !ok {
            l.mate = None;
            return;
        }
        if !self.meet_up(l, id, now) {
            return;
        }
        self.hold_both(l, id, now);
        if now < birth {
            if self.e.rng.next_int_bounded(35) == 0 {
                self.both(id, 12);
            }
            return;
        }
        l.mate = None;
        l.eat();
        l.food -= 12;
        if let Some(o) = self.w.entities.get_mut(id).and_then(of_mut).and_then(|m| m.life.as_mut()) {
            o.eat();
            o.food -= 12;
        }
        let from = self.e.block();
        let bed = self.w.points(from, 48, 1 << HOME).into_iter().map(|p| p.1).filter(|p| p.free()).map(|p| p.at).find(|p| self.reaches(*p));
        let Some(bed) = bed.filter(|b| self.w.take_point(*b)) else { return self.both(id, 13) };
        let mut c = mob::make(self.w, entity::VILLAGER, self.e.pos, 0.0);
        mob::settle(&mut c, self.w, Why::Bred);
        let roll = self.e.rng.next_double();
        let biome = |e: &Entity| mob::of(e).and_then(|m| m.trade.as_ref()).map_or(trade::PLAINS, |t| t.biome);
        let look = if roll < 0.5 {
            trade::climate_of(self.w.biome(from))
        } else if roll < 0.75 {
            biome(self.e)
        } else {
            self.w.entities.get(id).map_or(trade::PLAINS, biome)
        };
        if let Some(t) = &mut c.m().trade {
            t.biome = look;
        }
        c.m().age = -24000;
        c.m().life = Some(Box::new(Life { home: Some(bed), ..Life::default() }));
        c.resize();
        self.e.m().age = 6000;
        if let Some(m) = self.w.entities.get_mut(id).and_then(of_mut) {
            m.age = 6000;
        }
        let c = self.w.add_entity(c);
        self.w.with_entity(c, |w, c| c.event(w, 12));
    }
}

fn can_breed_now(e: &Entity, l: &Life) -> bool {
    !e.is_dead() && mob::of(e).is_some_and(|m| m.age == 0) && l.food + l.stock() >= 12
}

fn dist_steps(a: BlockPos, b: BlockPos) -> i32 {
    (a.x - b.x).abs() + (a.y - b.y).abs() + (a.z - b.z).abs()
}

/// A player hurt this villager.
pub fn hurt(e: &mut Entity, w: &mut World, by: u128) {
    if let Some(t) = &mut e.m().trade {
        t.remember(by, Rumour::MinorNegative, 25);
    }
    if !e.is_dead() {
        e.event(w, 13);
    }
}

/// Everybody who sees a villager get killed remembers who did it.
pub fn killed(e: &mut Entity, w: &mut World, by: u128) {
    let area = grow(e.aabb(), 16.0);
    let id = e.id;
    for i in w.entities.find(&area, |o| o.kind == entity::VILLAGER && o.id != id) {
        if w.entities.get(i).is_some_and(|o| crate::combat::sees(w, o, e))
            && let Some(t) = w.entities.get_mut(i).and_then(of_mut).and_then(|m| m.trade.as_mut())
        {
            t.remember(by, Rumour::MajorNegative, 25);
        }
    }
}

crate::saved!(Life { home, site, bell, wanted, slept, woken, food, bag, gossiped, decayed });
