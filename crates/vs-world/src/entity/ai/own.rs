//! Goals that only a few kinds of mobs have: raiders, vexes, phantoms and wandering traders.
//!
//! They work like the common ones: whether a mob wants to start, whether it goes on, and what it does then.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use super::*;
use crate::chunk::Height;
use crate::entity::living::Using;
use crate::entity::mob::Why;
use crate::points::{BELL, HOME, JOBS};
use crate::raid::{self, Raid};
use vs_data::ids::play_out;
use vs_net::Writer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Spell {
    Vexes = 1,
    Fangs,
    Wololo,
    Vanish,
    Blind,
}

impl Spell {
    /// Ticks before it works, while casting, and until the next one.
    fn times(self) -> (i32, i32, i32) {
        match self {
            Spell::Vexes => (20, 100, 340),
            Spell::Fangs => (20, 40, 100),
            Spell::Wololo => (40, 60, 140),
            Spell::Vanish => (20, 20, 340),
            Spell::Blind => (20, 20, 180),
        }
    }

    fn sound(self) -> u16 {
        match self {
            Spell::Vexes => sound::ENTITY_EVOKER_PREPARE_SUMMON,
            Spell::Fangs => sound::ENTITY_EVOKER_PREPARE_ATTACK,
            Spell::Wololo => sound::ENTITY_EVOKER_PREPARE_WOLOLO,
            Spell::Vanish => sound::ENTITY_ILLUSIONER_PREPARE_MIRROR,
            Spell::Blind => sound::ENTITY_ILLUSIONER_PREPARE_BLINDNESS,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Own {
    // Raiders.
    Banner,
    ToRaid,
    Patrol { speed: f64, leader: f64 },
    Beds { speed: f64 },
    Cheer,
    Hold { far: f64 },
    BreakDoor { hard: bool },
    Casting,
    Cast(Spell),
    HealRaiders,
    // Vexes.
    Charge,
    Haunt,
    OwnersTarget,
    // Phantoms.
    Swoop,
    Sweep,
    Circle,
    Prey,
    // Wandering traders.
    Drink { milk: bool },
    Trading,
    LookAtCustomer,
    WanderTo { speed: f64 },
    // Others.
    GoHome { speed: f64 },
    Village { speed: f64, far: f64 },
}

const VILLAGE: u32 = JOBS | 1 << HOME | 1 << BELL;

pub(super) fn always(o: &Own) -> bool {
    matches!(o, Own::Hold { .. } | Own::BreakDoor { .. } | Own::Charge)
}

fn wooden_door(w: &World, p: BlockPos) -> bool {
    let s = w.get(p);
    matches!(s.kind(), Kind::DoorBlock | Kind::WeatheringCopperDoorBlock) && !s.is(block::IRON_DOOR)
}

impl Turn<'_> {
    fn raid(&self) -> Option<&Raid> {
        self.w.raids.get(raid::band(self.e)?.raid?)
    }

    /// Part of a raid that is still being fought.
    fn raids(&self) -> bool {
        self.raid().is_some_and(|r| r.is_active() && !r.is_over())
    }

    fn driven_by_mob(&self) -> bool {
        self.e.riders.first().and_then(|r| self.w.entities.get(*r)).is_some_and(|r| mob::of(r).is_some())
    }

    fn mark(&mut self, b: u32, on: bool) {
        self.e.m().mark(b, on);
    }

    fn towards(&mut self, to: V3, wide: i32, high: i32, cone: f32) -> Option<V3> {
        let d = sub(to, self.e.pos);
        somewhere_in(self.e, self.w, wide, high, false, Some(d), cone)
    }

    fn anchor(&mut self) -> BlockPos {
        let p = self.e.block();
        *self.e.m().home.get_or_insert(p)
    }

    fn above_target(&mut self) {
        if self.e.m().home.is_none() {
            return;
        }
        let Some(t) = self.target().and_then(|t| self.w.entities.get(t)).map(Entity::block) else { return };
        let mut p = t.add(0, 20 + self.e.rng.next_int_bounded(20), 0);
        if p.y < crate::climate::SEA_LEVEL {
            p.y = crate::climate::SEA_LEVEL + 1;
        }
        self.e.m().home = Some(p);
    }

    fn preys(&mut self) -> bool {
        self.target().is_some_and(|t| self.w.entities.get(t).is_some_and(|o| may_attack(self.w, self.e, o)) && self.c.sees(self.w, self.e, t))
    }

    fn circle_on(&mut self, m: &mut Memo) {
        // at: distance, height and angle, b: direction.
        let c = self.anchor().corner();
        m.at[2] += (m.b as f32 * 15.0 * (std::f32::consts::PI / 180.0)) as f64;
        let a = m.at[2];
        self.c.want = [c[0] + m.at[0] * mth::cos(a) as f64, c[1] - 4.0 + m.at[1], c[2] + m.at[0] * mth::sin(a) as f64];
    }

    fn customer(&self) -> Option<i32> {
        mob::of(self.e)?.trade.as_ref()?.customer.filter(|c| self.w.entities.get(*c).is_some_and(|c| !c.is_dead()))
    }

    fn visits(&mut self, most: usize) {
        if let Some(b) = raid::band_mut(self.e)
            && b.visited.len() > most
        {
            b.visited.remove(0);
        }
    }

    /// Where a door is in the way.
    fn door_ahead(&self) -> Option<BlockPos> {
        if !self.e.hit_wall {
            return None;
        }
        let p = self.c.nav.path.as_ref().filter(|p| !p.done())?;
        for (n, _) in p.nodes.iter().take(p.next + 2) {
            let d = n.add(0, 1, 0);
            if dist2([d.x as f64, self.e.pos[1], d.z as f64], self.e.pos) <= 2.25 && wooden_door(self.w, d) {
                return Some(d);
            }
        }
        Some(self.e.block().rel(Dir::Up)).filter(|d| wooden_door(self.w, *d))
    }

    pub(super) fn own_wants(&mut self, o: Own, m: &mut Memo) -> bool {
        match o {
            Own::Banner => {
                if !self.may_lead() {
                    return false;
                }
                let far = self.e.attr(attr::FOLLOW_RANGE);
                let now = self.w.env.game_time;
                let near = self.w.entities.find(&inflate(self.e.aabb(), [far, 8.0, far]), |i| matches!(&i.body, Body::Item(i) if i.delay == 0 && raid::is_banner(&i.stack)));
                if near.is_empty() {
                    return false;
                }
                let old = raid::band_mut(self.e).map(|b| std::mem::take(&mut b.lost)).unwrap_or_default();
                let mut lost = Vec::new();
                for i in near {
                    if let Some(l) = old.iter().find(|l| l.0 == i && now < l.1) {
                        lost.push(*l);
                        continue;
                    }
                    let to = self.w.entities.get(i).map(Entity::block).unwrap_or_default();
                    let p = self.c.plan(self.e, self.w, to, 1);
                    if p.as_ref().is_some_and(|p| p.reached) {
                        self.c.nav.path = p;
                        m.who = Some(i);
                        return true;
                    }
                    lost.push((i, now + 600));
                }
                if let Some(b) = raid::band_mut(self.e) {
                    b.lost = lost;
                }
                false
            }
            Own::ToRaid => self.target().is_none() && !self.driven_by_mob() && self.raids() && !self.w.is_village(self.e.block()),
            Own::Patrol { .. } => {
                let goes = raid::band(self.e).is_some_and(|b| b.patrols && b.goal.is_some());
                goes && self.target().is_none() && !self.driven_by_mob() && self.w.env.game_time as i32 >= m.a
            }
            Own::Beds { .. } => {
                self.visits(2);
                if !self.raids() {
                    return false;
                }
                // Mojang picks one at random and only then looks for enemies, so the order of dice stays the same.
                let mut beds = self.w.points(self.e.block(), 48, 1 << HOME);
                beds.retain(|p| raid::band(self.e).is_some_and(|b| !b.visited.contains(&p.1.at)));
                if beds.is_empty() {
                    return false;
                }
                m.at = beds[self.e.rng.next_int_bounded(beds.len() as i32) as usize].1.at.corner();
                self.target().is_none()
            }
            Own::Cheer => self.target().is_none() && self.raid().is_some_and(Raid::is_lost),
            Own::Hold { .. } => {
                let b = raid::band(self.e);
                let hurt = self.e.living.as_ref().and_then(|l| l.attacker).and_then(|a| self.w.entities.get(a));
                b.is_some_and(|b| b.raid.is_none() && b.patrols)
                    && !self.e.has_bit(bit::ANGRY)
                    && hurt.is_none_or(|h| h.player().is_none())
                    && self.target().is_some()
            }
            Own::BreakDoor { hard } => {
                if hard && !self.e.has_bit(bit::BREAKS_DOORS) || !hard && !(self.raids() && self.chance(half(10))) {
                    return false;
                }
                let Some(d) = self.door_ahead() else { return false };
                m.at = d.corner();
                self.w.griefing(d) && self.w.env.difficulty >= if hard { 3 } else { 2 } && !self.w.get(d).on(Prop::Open)
            }
            Own::Casting => raid::band(self.e).is_some_and(|b| b.cast > 0),
            Own::Cast(s) => self.may_cast(s, m),
            Own::HealRaiders => {
                let now = self.w.env.game_time;
                let ready = raid::band(self.e).is_some_and(|b| b.heals_at <= now);
                if !ready || !self.e.rng.next_bool() || !self.raid().is_some_and(Raid::is_active) {
                    return false;
                }
                let far = range(self.e);
                let (e, w, c) = (&*self.e, &*self.w, &mut *self.c);
                let kinds = Who::Kinds(vec![entity::PILLAGER, entity::VINDICATOR, entity::EVOKER, entity::ILLUSIONER, entity::RAVAGER]);
                m.who = nearest(w, e, &kinds, [far; 3], |t| good_target(c, w, e, t.id, far, true));
                m.who.is_some()
            }
            Own::Charge => self.target().is_some_and(|t| self.c.step != Step::Go && self.chance(half(7)) && self.far(t) > 4.0),
            Own::Haunt => self.c.step != Step::Go && self.chance(half(7)),
            Own::OwnersTarget => {
                let o = self.e.m().owner.and_then(|o| self.w.entities.by_uuid(o)).and_then(|o| self.w.entities.get(o));
                m.who = o.and_then(mob::of).and_then(|o| o.target);
                m.who.and_then(|t| self.w.entities.get(t)).is_some_and(|t| may_attack(self.w, self.e, t))
            }
            Own::Swoop => self.preys(),
            Own::Sweep => self.e.has_bit(bit::BUSY) && self.target().is_some(),
            Own::Circle => !self.e.has_bit(bit::BUSY) || self.target().is_none(),
            Own::Prey => {
                if m.b == 0 {
                    (m.a, m.b) = (half(20), 1);
                }
                if m.a > 0 {
                    m.a -= 1;
                    return false;
                }
                m.a = half(60);
                let area = inflate(self.e.aabb(), [16.0, 64.0, 16.0]);
                let mut near: Vec<(f64, i32)> = Vec::new();
                for p in self.w.entities.players.clone() {
                    let inside = self.w.entities.get(p).is_some_and(|p| overlap(&area, &p.aabb()));
                    if inside && good_target(self.c, self.w, self.e, p, 64.0, true) {
                        near.push((self.w.entities.get(p).map_or(0.0, |p| p.pos[1]), p));
                    }
                }
                near.sort_by(|a, b| b.0.total_cmp(&a.0));
                m.who = near.first().map(|p| p.1);
                m.who.is_some()
            }
            Own::Drink { milk } => milk == self.e.flags.invisible && milk != self.w.env.is_dark(),
            Own::Trading => {
                let hurt = self.e.living.as_ref().is_some_and(|l| l.hurt_time > 0);
                !self.e.in_water() && self.e.on_ground && !hurt && self.customer().is_some_and(|c| self.far(c) <= 16.0)
            }
            Own::LookAtCustomer => {
                m.who = self.customer();
                m.who.is_some()
            }
            Own::WanderTo { .. } => {
                let pos = self.e.pos;
                self.e.m().flower.is_some_and(|p| dist2(p.center(), pos) >= 4.0)
            }
            Own::GoHome { .. } => {
                let p = self.e.block();
                let Some((h, _)) = bound(self.e).filter(|_| !within_bound(self.e, p)) else { return false };
                let to = [h.x as f64 + 0.5, h.y as f64, h.z as f64 + 0.5];
                self.towards(to, 16, 7, std::f32::consts::FRAC_PI_2).is_some_and(|p| {
                    m.at = p;
                    true
                })
            }
            Own::Village { .. } => self.finds_village(m),
        }
    }

    fn may_lead(&self) -> bool {
        let Some(b) = raid::band(self.e) else { return false };
        raid::can_lead(self.e.kind)
            && self.raids()
            && !raid::is_banner(self.e.gear(Gear::Head))
            && alive(self.w, self.raid().and_then(|r| r.leader(b.wave))).is_none()
    }

    fn finds_village(&mut self, m: &mut Memo) -> bool {
        // b: when to look again if there is no village around at all.
        let now = self.w.env.game_time as i32;
        if !self.w.env.is_dark() || now < m.b {
            return false;
        }
        let at = self.e.block();
        if !self.w.near_village(at, 6) {
            m.b = now + 100;
            return false;
        }
        let been = self.e.m().visited.clone();
        let find = |w: &World, p: BlockPos| w.points(p, 10, VILLAGE).into_iter().find(|q| q.1.taken > 0 && !been.contains(&q.1.at)).map(|q| q.1.at);
        let mut best: Option<(i64, BlockPos)> = None;
        for _ in 0..10 {
            let mut r = |n: i32| self.e.rng.next_int_bounded(2 * n + 1) - n;
            let mut p = at.add(r(15), r(7), r(15));
            while p.y < self.w.high() && self.w.get(p).solid() {
                p = p.rel(Dir::Up);
            }
            if self.w.get(p).is_water() || path::cost(self.e.kind, path::way_at(self.w, p.x, p.y, p.z)) != 0.0 || !self.w.is_village(p) {
                continue;
            }
            if let Some(q) = find(self.w, p) {
                let d = [q.x - at.x, q.y - at.y, q.z - at.z].map(i64::from);
                let d = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, q));
                }
            }
        }
        let Some((_, q)) = best else { return false };
        m.at = q.corner();
        let mut p = self.c.plan(self.e, self.w, q, 0);
        if p.is_none() {
            let to = [q.x as f64 + 0.5, q.y as f64, q.z as f64 + 0.5];
            let Some(step) = self.towards(to, 10, 7, std::f32::consts::FRAC_PI_2) else { return false };
            p = self.c.plan(self.e, self.w, block_at(step), 0);
        }
        let ok = p.is_some();
        self.c.nav.path = p;
        ok
    }

    fn may_cast(&mut self, s: Spell, m: &mut Memo) -> bool {
        let casts = raid::band(self.e).is_none_or(|b| b.cast > 0);
        if casts || self.e.ticks < m.b {
            return false;
        }
        if s == Spell::Wololo {
            if self.target().is_some() || !self.w.griefing(self.e.block()) {
                return false;
            }
            let blue = |o: &Entity| o.kind == entity::SHEEP && !o.is_dead() && mob::of(o).is_some_and(|m| m.colour == 11);
            let mut near = self.w.entities.find(&inflate(self.e.aabb(), [16.0, 4.0, 16.0]), blue);
            near.retain(|i| self.far(*i) <= 256.0 && self.c.sees(self.w, self.e, *i));
            if near.is_empty() {
                return false;
            }
            self.e.m().lover = Some(near[self.e.rng.next_int_bounded(near.len() as i32) as usize]);
            return true;
        }
        let Some(t) = self.target() else { return false };
        match s {
            Spell::Vexes => {
                let pos = self.e.pos;
                let near = self.w.entities.find(&grow(self.e.aabb(), 16.0), |o| o.kind == entity::VEX && !o.is_dead() && dist2(o.pos, pos) <= 256.0).len();
                self.e.rng.next_int_bounded(8) + 1 > near as i32
            }
            Spell::Vanish => self.e.effect(effect::INVISIBILITY).is_none(),
            Spell::Blind => m.who != Some(t) && m.c != t && mob::local_difficulty(self.w) > 2.0,
            _ => true,
        }
    }

    pub(super) fn own_goes_on(&mut self, o: Own, m: &mut Memo) -> bool {
        match o {
            Own::Banner => m.who.is_some_and(|i| self.w.entities.get(i).is_some()) && !self.c.idle() && self.may_lead(),
            Own::ToRaid => self.raids() && !self.w.is_village(self.e.block()),
            Own::Beds { .. } => {
                let near = self.e.width as f64 + 1.0;
                !self.c.idle() && self.target().is_none() && dist2(add(m.at, [0.5; 3]), self.e.pos) >= near * near
            }
            Own::BreakDoor { hard } => {
                let d = block_at(m.at);
                let shut = wooden_door(self.w, d) && !self.w.get(d).on(Prop::Open);
                (hard || self.raids()) && m.a <= 240 && shut && dist2(d.center(), self.e.pos) < 4.0 && self.w.env.difficulty >= if hard { 3 } else { 2 }
            }
            Own::Cast(Spell::Wololo) => m.a > 0 && self.e.m().lover.is_some(),
            Own::Cast(_) => m.a > 0 && self.target().is_some(),
            Own::HealRaiders | Own::OwnersTarget => self.keeps_target(&Goal::Own(o), m),
            Own::Charge => self.c.step == Step::Go && self.e.has_bit(bit::BUSY) && self.target().is_some(),
            Own::Haunt => false,
            Own::Prey => self.preys(),
            Own::Sweep => {
                let ok = self.own_wants(o, m) && self.target().and_then(|t| self.w.entities.get(t)).is_some_and(|t| t.player().is_none_or(|p| !p.mode.invulnerable()));
                if !ok {
                    return false;
                }
                if self.e.ticks > m.a {
                    m.a = self.e.ticks + 20;
                    let cats = self.w.entities.find(&grow(self.e.aabb(), 16.0), |c| c.kind == entity::CAT && !c.is_dead());
                    for c in &cats {
                        self.w.with_entity(*c, |w, c| {
                            let s = c.own_sound("hiss").unwrap_or(sound::ENTITY_CAT_HISS);
                            c.say(w, s);
                        });
                    }
                    m.b = !cats.is_empty() as i32;
                }
                m.b == 0
            }
            Own::Drink { .. } => self.e.living.as_ref().is_some_and(|l| l.using.is_some()),
            Own::GoHome { .. } => !self.c.idle(),
            Own::Village { far, .. } => {
                let near = self.e.width as f64 + far;
                !self.c.idle() && dist2(add(m.at, [0.5; 3]), self.e.pos) >= near * near
            }
            _ => self.own_wants(o, m),
        }
    }

    pub(super) fn own_begin(&mut self, o: Own, m: &mut Memo) {
        match o {
            Own::Banner => {
                let p = self.c.nav.path.take();
                self.c.follow(self.e, self.w, p, 1.15);
            }
            Own::Beds { speed } => {
                self.e.m().idle = 0;
                self.c.to(self.e, self.w, m.at, speed);
            }
            Own::Village { speed, .. } => {
                let p = self.c.nav.path.take();
                self.c.follow(self.e, self.w, p, speed);
            }
            Own::Cheer => {
                if let Some(b) = raid::band_mut(self.e) {
                    b.cheers = true;
                }
            }
            Own::Hold { .. } => {
                self.c.halt();
                self.rally(false);
            }
            Own::BreakDoor { hard } => {
                (m.a, m.b) = (0, -1);
                if !hard {
                    self.e.m().idle = 0;
                }
            }
            Own::Casting | Own::Trading => self.c.halt(),
            Own::Cast(s) => {
                let (warm, time, next) = s.times();
                m.a = half(warm);
                m.b = self.e.ticks + next;
                m.c = self.e.m().target.unwrap_or(0);
                self.e.sound(self.w, s.sound(), 1.0, 1.0);
                if let Some(b) = raid::band_mut(self.e) {
                    (b.cast, b.spell) = (time, s as u8);
                }
            }
            Own::HealRaiders | Own::OwnersTarget => {
                m.c = 0;
                set_target(self.e, self.w, m.who);
                let now = self.w.env.game_time;
                if let Some(b) = raid::band_mut(self.e) {
                    b.heals_at = now + half(200) as i64;
                }
            }
            Own::Charge => {
                if let Some(t) = self.target() {
                    let at = self.eyes_of(t);
                    self.c.go(at, 1.0);
                }
                self.mark(bit::BUSY, true);
                self.e.sound(self.w, sound::ENTITY_VEX_CHARGE, 1.0, 1.0);
            }
            Own::Swoop => {
                m.a = half(10);
                self.mark(bit::BUSY, false);
                self.above_target();
            }
            Own::Circle => {
                m.at[0] = (5.0 + self.e.rng.next_float() * 10.0) as f64;
                m.at[1] = (-4.0 + self.e.rng.next_float() * 9.0) as f64;
                m.b = if self.e.rng.next_bool() { 1 } else { -1 };
                self.circle_on(m);
            }
            Own::Prey => set_target(self.e, self.w, m.who),
            Own::Drink { milk } => {
                let it = if milk { Some(Stack::new(item::MILK_BUCKET, 1)) } else { data().entry("potion", "invisibility").map(|p| Stack::new(item::POTION, 1).with_potion(p)) };
                let Some(stack) = it else { return };
                if let Some(g) = self.e.gear_mut(Gear::Hand) {
                    *g = stack.clone();
                }
                if let Some(l) = &mut self.e.living {
                    l.using = Some(Using { off_hand: false, left: 32, total: 32, stack });
                }
            }
            Own::GoHome { speed } => _ = self.c.to(self.e, self.w, m.at, speed),
            _ => {}
        }
    }

    /// Points all raiders around at the same target.
    fn rally(&mut self, angry: bool) {
        let t = self.target();
        let (me, pos) = (self.e.id, self.e.pos);
        let near = self.w.entities.find(&grow(self.e.aabb(), 8.0), |o| o.id != me && raid::is_raider(o.kind) && !o.is_dead() && dist2(o.pos, pos) <= 64.0);
        for r in near {
            self.w.with_entity(r, |w, r| {
                set_target(r, w, t);
                if angry {
                    r.m().mark(bit::ANGRY, true);
                }
            });
        }
    }

    pub(super) fn own_end(&mut self, o: Own, m: &mut Memo) {
        match o {
            Own::Beds { .. } => {
                let near = dist2(add(m.at, [0.5; 3]), self.e.pos) < 1.0;
                let p = block_at(m.at);
                if near && let Some(b) = raid::band_mut(self.e) {
                    b.visited.push(p);
                }
            }
            Own::Village { far, .. } => {
                if self.c.idle() || dist2(add(m.at, [0.5; 3]), self.e.pos) < far * far {
                    let v = &mut self.e.m().visited;
                    v.push(block_at(m.at));
                    if v.len() > 15 {
                        v.remove(0);
                    }
                }
            }
            Own::Cheer => {
                if let Some(b) = raid::band_mut(self.e) {
                    b.cheers = false;
                }
            }
            Own::Hold { .. } if self.target().is_some() => {
                self.rally(true);
                self.mark(bit::ANGRY, true);
            }
            Own::BreakDoor { .. } => self.crack(block_at(m.at), -1),
            Own::Casting => {
                if let Some(b) = raid::band_mut(self.e) {
                    b.spell = 0;
                }
            }
            Own::Cast(Spell::Wololo) => self.e.m().lover = None,
            Own::HealRaiders | Own::OwnersTarget => self.e.m().target = None,
            Own::Charge => self.mark(bit::BUSY, false),
            Own::Swoop => {
                if let Some(h) = self.e.m().home {
                    let y = self.w.height(Height::MotionBlocking, h) + 10 + self.e.rng.next_int_bounded(20);
                    self.e.m().home = Some(BlockPos::new(h.x, y, h.z));
                }
            }
            Own::Sweep => {
                self.e.m().target = None;
                self.mark(bit::BUSY, false);
            }
            Own::Drink { milk } => {
                if let Some(g) = self.e.gear_mut(Gear::Hand) {
                    *g = Stack::EMPTY;
                }
                let s = if milk { sound::ENTITY_WANDERING_TRADER_REAPPEARED } else { sound::ENTITY_WANDERING_TRADER_DISAPPEARED };
                let pitch = self.e.rng.next_float() * 0.2 + 0.9;
                self.e.sound(self.w, s, 1.0, pitch);
            }
            Own::WanderTo { .. } => {
                self.e.m().flower = None;
                self.c.halt();
            }
            _ => {}
        }
    }

    fn crack(&mut self, p: BlockPos, stage: i32) {
        let mut o = Writer::packet(play_out::BLOCK_DESTRUCTION);
        o.varint(self.e.id).pos(p.x, p.y, p.z).u8(stage as i8 as u8);
        self.w.shout(None, p.corner(), 32.0, o);
    }

    pub(super) fn own_work(&mut self, o: Own, m: &mut Memo) {
        match o {
            Own::Banner => {
                if let Some(i) = m.who
                    && self.far(i) < 1.414 * 1.414
                {
                    raid::take_banner(self.e, self.w, i);
                }
            }
            Own::ToRaid => {
                let Some((id, center)) = raid::band(self.e).and_then(|b| b.raid).and_then(|r| Some((r, self.w.raids.get(r)?.center))) else { return };
                if self.e.ticks > m.a {
                    m.a = self.e.ticks + 20;
                    let me = self.e.id;
                    let near = self.w.entities.find(&grow(self.e.aabb(), 16.0), |o| {
                        o.id != me && raid::is_raider(o.kind) && raid::band(o).is_some_and(|b| b.raid.is_none()) && raid::may_join(o)
                    });
                    for r in near {
                        self.w.with_entity(r, |w, r| raid::join(w, id, r));
                    }
                }
                if self.c.idle() {
                    let to = [center.x as f64 + 0.5, center.y as f64, center.z as f64 + 0.5];
                    if let Some(p) = self.towards(to, 15, 4, std::f32::consts::FRAC_PI_2) {
                        self.c.to(self.e, self.w, p, 1.0);
                    }
                }
            }
            Own::Patrol { speed, leader } => self.patrol(m, speed, leader),
            Own::Beds { speed } => {
                if self.c.idle() {
                    let to = add(m.at, [0.5, 0.0, 0.5]);
                    let p = self.towards(to, 16, 7, std::f32::consts::PI / 10.0).or_else(|| self.towards(to, 8, 7, std::f32::consts::FRAC_PI_2));
                    if let Some(p) = p {
                        self.c.to(self.e, self.w, p, speed);
                    }
                }
            }
            Own::Cheer => {
                if self.chance(half(100)) {
                    self.e.voice(self.w, Voice::Cheer);
                }
                if self.e.vehicle.is_none() && self.chance(half(50)) {
                    self.c.jump = true;
                }
            }
            Own::Hold { far } => {
                let Some(t) = self.target() else { return };
                if self.far(t) > far * far {
                    self.watch(t, 30.0, 30.0);
                    if self.chance(50) {
                        self.e.voice(self.w, Voice::Ambient);
                    }
                } else {
                    self.mark(bit::ANGRY, true);
                }
            }
            Own::BreakDoor { .. } => {
                let d = block_at(m.at);
                if self.chance(20) {
                    if !self.e.flags.silent {
                        self.w.level_event(None, 1019, d, 0);
                    }
                    self.e.swing(self.w, false, false);
                }
                m.a += 1;
                let stage = m.a * 10 / 240;
                if stage != m.b {
                    m.b = stage;
                    self.crack(d, stage);
                }
                if m.a == 240 && self.w.rare_ok(Some(&mut *self.e), Rare::BreakDoor, |w, e| Event { block: rare::at(w, d).block, ..e.map_or_else(rare::some, rare::about) }) {
                    self.w.remove(d, false);
                    if !self.e.flags.silent {
                        self.w.level_event(None, 1021, d, 0);
                    }
                    let now = self.w.get(d);
                    self.e.shatter(self.w, d, now);
                }
            }
            Own::Casting => {
                if let Some(t) = self.target().or(self.e.m().lover) {
                    let i = self.e.info().mob.as_ref();
                    let (turn, tilt) = (i.map_or(75.0, |i| i.head_yaw), i.map_or(40.0, |i| i.head_pitch));
                    self.watch(t, turn, tilt);
                }
            }
            Own::Cast(s) => {
                m.a -= 1;
                if m.a == 0 {
                    self.cast(s);
                    let s = if self.e.kind == entity::EVOKER { sound::ENTITY_EVOKER_CAST_SPELL } else { sound::ENTITY_ILLUSIONER_CAST_SPELL };
                    self.e.sound(self.w, s, 1.0, 1.0);
                }
            }
            Own::Charge => {
                let Some(t) = self.target() else { return };
                if self.w.entities.get(t).is_some_and(|t| overlap(&self.e.aabb(), &t.aabb())) {
                    strike(self.e, self.w, t);
                    self.mark(bit::BUSY, false);
                } else if self.far(t) < 9.0 {
                    let at = self.eyes_of(t);
                    self.c.go(at, 1.0);
                }
            }
            Own::Haunt => {
                let p = self.e.block();
                let from = self.e.m().home.unwrap_or(p);
                for _ in 0..3 {
                    let mut r = |n: i32| self.e.rng.next_int_bounded(2 * n + 1) - n;
                    let q = from.add(r(7), r(5), r(7));
                    if self.w.get(q).is_air() {
                        self.c.go(q.center(), 0.25);
                        if self.target().is_none() {
                            self.c.look_with(q.center(), 180.0, 20.0);
                        }
                        break;
                    }
                }
            }
            Own::Swoop => {
                if self.e.has_bit(bit::BUSY) {
                    return;
                }
                m.a -= 1;
                if m.a <= 0 {
                    self.mark(bit::BUSY, true);
                    self.above_target();
                    m.a = half((8 + self.e.rng.next_int_bounded(4)) * 20);
                    let pitch = 0.95 + self.e.rng.next_float() * 0.1;
                    self.e.sound(self.w, sound::ENTITY_PHANTOM_SWOOP, 10.0, pitch);
                }
            }
            Own::Sweep => {
                let Some(t) = self.target() else { return };
                let Some(b) = self.w.entities.get(t).map(|t| (t.pos, t.height as f64, t.aabb())) else { return };
                self.c.want = [b.0[0], b.0[1] + b.1 * 0.5, b.0[2]];
                if overlap(&grow(self.e.aabb(), 0.2f32 as f64), &b.2) {
                    self.mark(bit::BUSY, false);
                    // Not through a wall.
                    if self.c.sees(self.w, self.e, t) {
                        strike(self.e, self.w, t);
                        if !self.e.flags.silent {
                            self.w.level_event(None, 1039, self.e.block(), 0);
                        }
                    }
                } else if self.e.hit_wall || self.e.living.as_ref().is_some_and(|l| l.hurt_time > 0) {
                    self.mark(bit::BUSY, false);
                }
            }
            Own::Circle => {
                if self.chance(half(350)) {
                    m.at[1] = (-4.0 + self.e.rng.next_float() * 9.0) as f64;
                }
                if self.chance(half(250)) {
                    m.at[0] += 1.0;
                    if m.at[0] > 15.0 {
                        m.at[0] = 5.0;
                        m.b = -m.b;
                    }
                }
                if self.chance(half(450)) {
                    m.at[2] = (self.e.rng.next_float() * std::f32::consts::TAU) as f64;
                    self.circle_on(m);
                }
                if dist2(self.c.want, self.e.pos) < 4.0 {
                    self.circle_on(m);
                }
                let p = self.e.block();
                if self.c.want[1] < self.e.pos[1] && !self.w.get(p.rel(Dir::Down)).is_air() {
                    m.at[1] = m.at[1].max(1.0);
                    self.circle_on(m);
                }
                if self.c.want[1] > self.e.pos[1] && !self.w.get(p.rel(Dir::Up)).is_air() {
                    m.at[1] = m.at[1].min(-1.0);
                    self.circle_on(m);
                }
            }
            Own::LookAtCustomer => {
                if let Some(c) = m.who {
                    let at = self.eyes_of(c);
                    self.c.look_at(self.e, at);
                }
            }
            Own::WanderTo { speed } => {
                let Some(goal) = self.e.m().flower.filter(|_| self.c.idle()) else { return };
                let to = if dist2(goal.center(), self.e.pos) >= 100.0 {
                    add(self.e.pos, scale(unit(sub(goal.corner(), self.e.pos)), 10.0))
                } else {
                    goal.corner()
                };
                self.c.to(self.e, self.w, to, speed);
            }
            _ => {}
        }
    }

    fn patrol(&mut self, m: &mut Memo, speed: f64, leader: f64) {
        if !self.c.idle() {
            return;
        }
        let Some((leads, goal)) = raid::band(self.e).and_then(|b| Some((b.leader, b.goal?))) else { return };
        let me = self.e.id;
        let friends = self.w.entities.find(&grow(self.e.aabb(), 16.0), |o| {
            o.id != me && raid::band(o).is_some_and(|b| if o.kind == entity::WITCH { b.raid.is_none() && b.patrols } else { b.raid.is_none() })
        });
        if friends.is_empty() {
            if let Some(b) = raid::band_mut(self.e) {
                b.patrols = false;
            }
            return;
        }
        if leads && dist2(goal.center(), self.e.pos) < 100.0 {
            let mut r = || self.e.rng.next_int_bounded(1000) - 500;
            let (x, z) = (r(), r());
            let p = self.e.block().add(x, 0, z);
            if let Some(b) = raid::band_mut(self.e) {
                (b.goal, b.patrols) = (Some(p), true);
            }
            return;
        }
        // Not straight ahead, but in a slight curve.
        let to = [goal.x as f64 + 0.5, goal.y as f64, goal.z as f64 + 0.5];
        let d = sub(self.e.pos, to);
        let (cos, sin) = (mth::cos(90.0) as f64, mth::sin(90.0) as f64);
        let side = scale([d[0] * cos + d[2] * sin, d[1], d[2] * cos - d[0] * sin], 0.4);
        let step = add(scale(unit(sub(add(to, side), self.e.pos)), 10.0), self.e.pos);
        let mut p = block_at(step);
        p.y = self.w.ground_height(p);
        if !self.c.to(self.e, self.w, p.corner(), if leads { leader } else { speed }) {
            let mut r = || self.e.rng.next_int_bounded(16) - 8;
            let (x, z) = (r(), r());
            let mut q = self.e.block().add(x, 0, z);
            q.y = self.w.ground_height(q);
            self.c.to(self.e, self.w, q.corner(), speed);
            m.a = self.w.env.game_time as i32 + 200;
        } else if leads {
            for f in friends {
                if let Some(b) = self.w.entities.get_mut(f).and_then(raid::band_mut) {
                    (b.goal, b.patrols) = (Some(p), true);
                }
            }
        }
    }

    fn cast(&mut self, s: Spell) {
        let e = &mut *self.e;
        match s {
            Spell::Vexes => {
                for _ in 0..3 {
                    let (x, z) = (e.rng.next_int_bounded(5) - 2, e.rng.next_int_bounded(5) - 2);
                    let p = e.block().add(x, 1, z);
                    let mut v = mob::make(self.w, entity::VEX, [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5], 0.0);
                    mob::settle(&mut v, self.w, Why::Other);
                    let life = 20 * (30 + e.rng.next_int_bounded(90));
                    let m = v.m();
                    (m.owner, m.home, m.clock) = (Some(e.uuid), Some(p), life);
                    self.w.enlist(v.uuid, e);
                    v.why = "spell";
                    self.w.add_entity(v);
                    self.w.notice_by(vs_data::ids::game_event::ENTITY_PLACE, p, e);
                }
            }
            Spell::Fangs => {
                let Some(t) = e.m().target.and_then(|t| self.w.entities.get(t)).map(|t| t.pos) else { return };
                let (low, high) = (t[1].min(e.pos[1]), t[1].max(e.pos[1]) + 1.0);
                let a = mth::atan2(t[2] - e.pos[2], t[0] - e.pos[0]) as f32;
                let pi = std::f32::consts::PI;
                let mut bite = |angle: f32, far: f64, delay: i32| {
                    let (x, z) = (e.pos[0] + mth::cos(angle as f64) as f64 * far, e.pos[2] + mth::sin(angle as f64) as f64 * far);
                    crate::entity::fangs::rise(self.w, x, z, low, high, angle, delay, e.id);
                };
                if dist2(t, e.pos) < 9.0 {
                    (0..5).for_each(|i| bite(a + i as f32 * pi * 0.4, 1.5, 0));
                    (0..8).for_each(|i| bite(a + i as f32 * pi * 2.0 / 8.0 + pi * 2.0 / 5.0, 2.5, 3));
                } else {
                    (0..16).for_each(|i| bite(a, 1.25 * (i + 1) as f64, i));
                }
            }
            Spell::Wololo => {
                if let Some(o) = e.m().lover.and_then(|o| self.w.entities.get_mut(o)).filter(|o| !o.is_dead()) {
                    o.m().colour = 14;
                }
            }
            Spell::Vanish => _ = crate::rare::because("illusion", || e.add_effect(self.w, effect::INVISIBILITY, 1200, 0)),
            Spell::Blind => {
                if let Some(t) = e.m().target {
                    self.w.with_entity(t, |w, t| crate::rare::because("attack", || t.add_effect(w, effect::BLINDNESS, 400, 0)));
                }
            }
        }
    }
}

// ---- moving in the air ----

impl Ctl {
    pub(super) fn move_vex(&mut self, e: &mut Entity, w: &World) {
        if self.step != Step::Go {
            return;
        }
        let d = sub(self.want, e.pos);
        let far = len(d);
        let b = e.aabb();
        if far < (b[3] - b[0] + b[4] - b[1] + b[5] - b[2]) / 3.0 {
            self.step = Step::Wait;
            e.vel = scale(e.vel, 0.5);
            return;
        }
        e.vel = add(e.vel, scale(d, self.speed * 0.05 / far));
        let to = match mob::of(e).and_then(|m| m.target).and_then(|t| w.entities.get(t)) {
            Some(t) => sub(t.pos, e.pos),
            None => e.vel,
        };
        e.yaw = -(mth::atan2(to[0], to[2]) as f32).to_degrees();
        if let Some(l) = &mut e.living {
            l.body_yaw = e.yaw;
        }
    }

    pub(super) fn move_phantom(&mut self, e: &mut Entity) {
        if e.hit_wall {
            e.yaw += 180.0;
            self.pace = 0.1;
        }
        let [mut x, y, mut z] = sub(self.want, e.pos);
        let mut flat = (x * x + z * z).sqrt();
        if flat.abs() <= 1e-5f32 as f64 {
            return;
        }
        let f = 1.0 - (y * 0.7f32 as f64).abs() / flat;
        (x, z) = (x * f, z * f);
        flat = (x * x + z * z).sqrt();
        let whole = (x * x + z * z + y * y).sqrt();
        let deg = 180.0 / std::f32::consts::PI;
        let rad = std::f32::consts::PI / 180.0;
        let was = e.yaw;
        let to = wrap_degrees(mth::atan2(z, x) as f32 * deg);
        e.yaw = turn_to(wrap_degrees(e.yaw + 90.0), to, 4.0) - 90.0;
        if let Some(l) = &mut e.living {
            l.body_yaw = e.yaw;
        }
        let near = |a: f32, to: f32, by: f32| if a < to { (a + by).min(to) } else { (a - by).max(to) };
        self.pace = if wrap_degrees(e.yaw - was).abs() < 3.0 { near(self.pace, 1.8, 0.005 * (1.8 / self.pace)) } else { near(self.pace, 0.2, 0.025) };
        e.pitch = -((mth::atan2(-y, flat) * deg as f64) as f32);
        let a = ((e.yaw + 90.0) * rad) as f64;
        let s = self.pace;
        let to = [
            (s * mth::cos(a) as f32) as f64 * (x / whole).abs(),
            (s * mth::sin((e.pitch * rad) as f64) as f32) as f64 * (y / whole).abs(),
            (s * mth::sin(a) as f32) as f64 * (z / whole).abs(),
        ];
        e.vel = add(e.vel, scale(sub(to, e.vel), 0.2));
    }
}

// ---- things that happen besides goals ----

/// Before thinking.
pub(super) fn before(e: &mut Entity, w: &mut World) {
    match e.kind {
        entity::WITCH => {
            sip(e, w);
            raid::tick_raider(e, w);
        }
        entity::ELDER_GUARDIAN => {
            if (e.ticks + e.id) % 1200 == 0 {
                let x = crate::entity::living::Effect { kind: effect::MINING_FATIGUE, time: 6000, level: 2, ambient: false, visible: true };
                for id in crate::sculk::curse(w, e.pos, 50.0, Some(e), x, 1200) {
                    let loud = !e.flags.silent;
                    w.entities.player(id).into_iter().for_each(|p| p.send(&crate::game::game_event(10, loud as i32 as f32)));
                }
            }
            let p = e.block();
            e.m().bound.get_or_insert((p, 16));
        }
        entity::NAUTILUS | entity::ZOMBIE_NAUTILUS if e.leash().is_none() && e.riders.is_empty() && e.has_bit(bit::TAME) => {
            let far = if !e.is_baby() && e.gear(Gear::Saddle).is_empty() { 32 } else { 16 };
            settle_bound(e, far, 8);
        }
        k if raid::is_raider(k) => raid::tick_raider(e, w),
        _ => {}
    }
    if let Some(b) = raid::band_mut(e) {
        b.cast = (b.cast - 1).max(0);
    }
}

/// A witch drinks what helps it.
fn sip(e: &mut Entity, w: &mut World) {
    if e.has_bit(bit::BUSY) {
        e.m().clock -= 1;
        if e.m().clock >= 0 {
            return;
        }
        e.m().mark(bit::BUSY, false);
        let it = e.gear_mut(Gear::Hand).map(Stack::take).unwrap_or_default();
        if it.is(item::POTION)
            && let Some(p) = it.potion()
        {
            for x in crate::interact::potion_effects(p) {
                crate::rare::because("potion_drink", || e.add_effect_with(w, x));
            }
        }
        if let Some(l) = &mut e.living {
            l.set_base(&[(attr::MOVEMENT_SPEED, 0.25)]);
        }
        w.notice_at(vs_data::ids::game_event::DRINK, e.pos, e, None);
        return witch_sparks(e, w);
    }
    let mut luck = |n: f32| e.rng.next_float() < n;
    let (wet, hot, hurt, far) = (luck(0.15), luck(0.15), luck(0.05), luck(0.5));
    let has = |e: &Entity, k| e.effect(k).is_some();
    let burnt = e.fire > 0
        || e.living.as_ref().and_then(|l| l.last_harm).is_some_and(|(k, at)| e.ticks - at <= 40 && data().damage_tag(vs_data::ids::DamageTag::IsFire, k));
    let distant = || mob::of(e).and_then(|m| m.target).and_then(|t| w.entities.get(t)).is_some_and(|t| dist2(t.pos, e.pos) > 121.0);
    let what = if wet && e.water.eyes && !has(e, effect::WATER_BREATHING) {
        "water_breathing"
    } else if hot && burnt && !has(e, effect::FIRE_RESISTANCE) {
        "fire_resistance"
    } else if hurt && e.living.as_ref().is_some_and(|l| (l.health as f64) < e.attr(attr::MAX_HEALTH)) {
        "healing"
    } else if far && !has(e, effect::SPEED) && distant() {
        "swiftness"
    } else {
        return witch_sparks(e, w);
    };
    let Some(p) = data().entry("potion", what) else { return };
    if let Some(g) = e.gear_mut(Gear::Hand) {
        *g = Stack::new(item::POTION, 1).with_potion(p);
    }
    e.m().clock = 32;
    e.m().mark(bit::BUSY, true);
    let pitch = 0.8 + e.rng.next_float() * 0.4;
    e.sound(w, sound::ENTITY_WITCH_DRINK, 1.0, pitch);
    if let Some(l) = &mut e.living {
        l.set_base(&[(attr::MOVEMENT_SPEED, 0.0)]);
    }
    witch_sparks(e, w);
}

fn witch_sparks(e: &mut Entity, w: &mut World) {
    if e.rng.next_float() < 7.5e-4 {
        e.event(w, 15);
    }
}

/// A trader finishes its drink.
pub(super) fn swallow(e: &mut Entity, w: &mut World) {
    let Some(u) = e.living.as_ref().and_then(|l| l.using.as_ref()) else { return };
    let (used, left, milk) = (u.total - u.left, u.left, u.stack.is(item::MILK_BUCKET));
    if left > 0 {
        if used > 7 && used % 4 == 0 {
            let s = if milk { sound::ENTITY_WANDERING_TRADER_DRINK_MILK } else { sound::ENTITY_WANDERING_TRADER_DRINK_POTION };
            let pitch = e.rng.next_float() * 0.1 + 0.9;
            e.sound(w, s, 0.5, pitch);
        }
        return;
    }
    let potion = u.stack.potion();
    if let Some(l) = &mut e.living {
        l.using = None;
    }
    if milk {
        crate::rare::because("milk", || e.clear_effects(w));
    } else if let Some(p) = potion {
        for x in crate::interact::potion_effects(p) {
            crate::rare::because("potion_drink", || e.add_effect_with(w, x));
        }
    }
}

/// Wandering traders and their llamas leave after a while. True if it is gone.
pub(super) fn leaves(e: &mut Entity, w: &World) -> bool {
    if e.kind == entity::WANDERING_TRADER {
        let trades = e.m().trade.as_ref().is_some_and(|t| t.customer.is_some());
        if e.m().clock > 0 && !trades {
            e.m().clock -= 1;
            return e.m().clock == 0;
        }
        return false;
    }
    let ridden = matches!(e.riders[..], [r] if w.entities.get(r).is_some_and(|r| r.player().is_some()));
    let led = e.leash();
    let m = e.m();
    let trader = led.and_then(|l| w.entities.get(l)).filter(|l| l.kind == entity::WANDERING_TRADER).and_then(mob::of).map(|t| t.clock);
    if ridden || m.is(bit::TAME | bit::STAYS | bit::AGE_LOCKED) || led.is_some() && trader.is_none() {
        return false;
    }
    m.clock = trader.unwrap_or(m.clock) - 1;
    let over = m.clock <= 0;
    if over {
        e.lead = None;
    }
    over
}
