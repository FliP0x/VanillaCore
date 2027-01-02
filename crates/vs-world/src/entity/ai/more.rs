//! Habits of bees, iron golems, turtles, schools of fish, silverfish, foxes, cats, rabbits, dolphins and creakings.

use super::*;
use crate::blocks::{grow, hive};
use crate::entity::physics::Mover3;
use crate::loot::Case;
use std::f32::consts::{FRAC_PI_2, PI};
use vs_data::ids::{game_event, val};

/// What such a mob keeps in mind beyond its current goals.
#[derive(Debug, Default)]
pub struct More {
    /// Ticks until a bee looks for a flower or a hive again, or a rabbit wants carrots.
    cool: i32,
    hive_cool: i32,
    /// Ticks since a bee last had nectar.
    tired: i32,
    since_sting: i32,
    pub grown: i32,
    wet: i32,
    /// Working on a flower; a turtle on its way home.
    busy: bool,
    /// Places it could not reach, and until when to leave them alone.
    avoid: Vec<(BlockPos, i64)>,
    leader: Option<i32>,
    followers: i32,
    /// Counts up while a turtle digs, a puffer fish is alarmed, or a fox holds food.
    count: i32,
    calm: i32,
    /// Flags of a fox as its player sees them.
    pub flags: u8,
    pub frozen: bool,
    pub active: bool,
    pub torn: bool,
    flash: i32,
    stuck: i32,
    pub kept: super::habits::Kept,
}

impl More {
    /// Ticks until a bee looks for its hive again, since it last had nectar, and since it stung.
    pub fn bee(&self) -> (i32, i32, i32) {
        (self.hive_cool, self.tired, self.since_sting)
    }

    pub fn set_bee(&mut self, which: usize, n: i32) {
        *[&mut self.hive_cool, &mut self.tired, &mut self.since_sting][which] = n;
    }
}

crate::saved!(More { cool, hive_cool, tired, since_sting, grown, kept });

#[derive(Clone, Copy, Debug)]
pub(super) enum Act {
    EnterHive,
    Pollinate,
    FindHive,
    ToHive,
    ToFlower,
    Grow,
    Flower,
    Defend,
    LayEgg { speed: f64 },
    ToWater { speed: f64 },
    HomeBeach { speed: f64 },
    Travel { speed: f64 },
    School,
    Merge,
    Wake,
    Puff,
    Garden,
    OnBed { speed: f64 },
    OnBlock { speed: f64 },
    WithOwner,
    Treasure,
    WithPlayer,
    Jump,
    Breathe,
    Toy,
    DropToy,
    Sleep,
    Berries,
    Items,
    Stalk,
    Spring,
    Creak,
}

/// Flags of a fox.
mod fox {
    pub const CROUCHING: u8 = 4;
    pub const INTERESTED: u8 = 8;
    pub const POUNCING: u8 = 16;
    pub const SLEEPING: u8 = 32;
    pub const FACEPLANTED: u8 = 64;
}

pub(super) fn always(a: &Act) -> bool {
    use Act::*;
    matches!(a, Pollinate | LayEgg { .. } | ToWater { .. } | Garden | OnBed { .. } | OnBlock { .. } | WithPlayer | Jump | Berries | Spring | Creak)
}

/// Goals by the name of Mojang's class.
pub(super) fn translate(kind: u16, name: &str, speed: f64) -> Option<(u8, Act)> {
    use Act::*;
    Some(match name {
        "BeeEnterHiveGoal" => (0, EnterHive),
        "BeePollinateGoal" => (MOVE, Pollinate),
        "BeeLocateHiveGoal" => (0, FindHive),
        "BeeGoToHiveGoal" => (MOVE, ToHive),
        "BeeGoToKnownFlowerGoal" => (MOVE, ToFlower),
        "BeeGrowCropGoal" => (0, Grow),
        "OfferFlowerGoal" => (MOVE | LOOK, Flower),
        "DefendVillageTargetGoal" => (AIM, Defend),
        "TurtleLayEggGoal" => (MOVE | JUMP, LayEgg { speed }),
        "TurtleGoToWaterGoal" => (MOVE | JUMP, ToWater { speed }),
        "TurtleGoHomeGoal" => (0, HomeBeach { speed }),
        "TurtleTravelGoal" => (0, Travel { speed }),
        "FollowFlockLeaderGoal" => (0, School),
        "SilverfishMergeWithStoneGoal" => (MOVE, Merge),
        "SilverfishWakeUpFriendsGoal" => (0, Wake),
        "PufferfishPuffGoal" => (0, Puff),
        "RaidGardenGoal" => (MOVE | JUMP, Garden),
        "CatLieOnBlockGoal" | "CatLieOnBedGoal" if kind == entity::CAT => (MOVE | JUMP, OnBed { speed }),
        "CatSitOnBlockGoal" => (MOVE | JUMP, OnBlock { speed }),
        "CatRelaxOnOwnerGoal" => (0, WithOwner),
        "DolphinSwimToTreasureGoal" => (MOVE | LOOK, Treasure),
        "DolphinSwimWithPlayerGoal" => (MOVE | LOOK, WithPlayer),
        "DolphinJumpGoal" => (MOVE | JUMP, Jump),
        "BreathAirGoal" => (MOVE | LOOK, Breathe),
        "MoveToItemGoal" => (MOVE, Toy),
        "PlayWithItemsGoal" => (0, DropToy),
        "SleepGoal" => (MOVE | LOOK | JUMP, Sleep),
        "FoxEatBerriesGoal" => (MOVE | JUMP, Berries),
        "FoxSearchForItemsGoal" => (MOVE, Items),
        "StalkPreyGoal" => (MOVE | LOOK, Stalk),
        "FoxPounceGoal" => (MOVE | JUMP, Spring),
        _ => return None,
    })
}

pub(super) const HOST: [(u16, u16); 7] = [
    (block::STONE, block::INFESTED_STONE),
    (block::COBBLESTONE, block::INFESTED_COBBLESTONE),
    (block::STONE_BRICKS, block::INFESTED_STONE_BRICKS),
    (block::MOSSY_STONE_BRICKS, block::INFESTED_MOSSY_STONE_BRICKS),
    (block::CRACKED_STONE_BRICKS, block::INFESTED_CRACKED_STONE_BRICKS),
    (block::CHISELED_STONE_BRICKS, block::INFESTED_CHISELED_STONE_BRICKS),
    (block::DEEPSLATE, block::INFESTED_DEEPSLATE),
];

/// The same block with or without a silverfish in it.
fn swap_host(s: vs_data::State, into: bool) -> Option<vs_data::State> {
    let pair = HOST.iter().find(|h| s.is(if into { h.0 } else { h.1 }))?;
    let new = default_state(if into { pair.1 } else { pair.0 });
    Some(match s.get(Prop::Axis) {
        Some(a) => new.with(Prop::Axis, a),
        None => new,
    })
}

/// All offsets within so many steps, nearest first.
static AROUND: LazyLock<Vec<(i8, i8, i8)>> = LazyLock::new(|| {
    let mut l: Vec<_> = (-5..=5).flat_map(|y| (-5..=5).flat_map(move |x| (-5..=5).map(move |z| (x as i8, y as i8, z as i8)))).collect();
    l.sort_by_key(|o| o.0.unsigned_abs() + o.1.unsigned_abs() + o.2.unsigned_abs());
    l
});

pub fn attracts_bees(s: vs_data::State) -> bool {
    s.tag(T::BeeAttractive) && !s.on(Prop::Waterlogged) && (!s.is(block::SUNFLOWER) || s.val(Prop::Half) == val::UPPER)
}

/// Where a bee flies to when it has nothing better to do.
pub(super) fn heading(e: &Entity, w: &World) -> Option<V3> {
    let m = mob::of(e)?;
    let h = m.home.filter(|h| e.kind == entity::BEE && w.get(*h).kind() == Kind::BeehiveBlock)?;
    (dist2(h.corner(), e.block().corner()) >= 24.0 * 24.0).then(|| unit(sub(h.center(), e.pos)))
}

/// Whether this turtle, fish or fox is free to wander.
pub(super) fn may_wander(e: &Entity) -> bool {
    let m = mob::of(e);
    let more = m.and_then(|m| m.more.as_deref());
    match e.kind {
        entity::TURTLE => !e.in_water() && !e.has_bit(bit::HAS_EGG) && !more.is_some_and(|m| m.busy),
        entity::COD | entity::SALMON | entity::TROPICAL_FISH => more.is_none_or(|m| m.leader.is_none()),
        _ => true,
    }
}

impl Turn<'_> {
    fn more(&mut self) -> &mut More {
        self.e.m().more.get_or_insert_default()
    }

    /// `closerThan` between whole blocks.
    fn by(&self, p: BlockPos, far: f64) -> bool {
        dist2(p.corner(), self.e.block().corner()) < far * far
    }

    fn angry(&self) -> bool {
        mob::of(self.e).is_some_and(|m| m.anger > self.w.env.game_time)
    }

    fn hive(&self) -> Option<BlockPos> {
        mob::of(self.e)?.home.filter(|h| self.by(*h, 48.0) && self.w.get(*h).kind() == Kind::BeehiveBlock)
    }

    /// `wantsToEnterHive`.
    fn homesick(&mut self) -> bool {
        let m = self.e.m();
        let (free, full) = (m.clock <= 0 && m.target.is_none() && !m.is(bit::STUNG), m.is(bit::NECTAR));
        let more = self.more();
        if !free || more.busy || !(full || more.tired > 3600 || hive::stay_home(self.w)) {
            return false;
        }
        let Some(h) = self.hive() else { return true };
        let w = &*self.w;
        !(0..27).any(|i| matches!(w.get(h.add(i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1)).kind(), Kind::FireBlock | Kind::SoulFireBlock))
    }

    fn drop_flower(&mut self) {
        self.e.m().flower = None;
        self.more().cool = 20 + self.e.rng.next_int_bounded(41);
    }

    fn drop_hive(&mut self) {
        self.e.m().home = None;
        self.more().hive_cool = 200;
    }

    /// `pathfindRandomlyTowards`.
    fn drift_to(&mut self, p: BlockPos) {
        let at = self.e.block();
        let up = match p.y - at.y {
            3.. => 4,
            ..=-3 => -4,
            _ => 0,
        };
        let far = (p.x - at.x).abs() + (p.y - at.y).abs() + (p.z - at.z).abs();
        let (wide, high) = if far < 15 { (far / 2, far / 2) } else { (6, 8) };
        let d = sub(p.center(), self.e.pos);
        let middle = mth::atan2(d[2], d[0]) - FRAC_PI_2 as f64;
        for _ in 0..10 {
            let a = middle + ((2.0 * self.e.rng.next_float() - 1.0) * PI / 10.0) as f64;
            let r = self.e.rng.next_double().sqrt() * wide as f64 * std::f32::consts::SQRT_2 as f64;
            let y = self.e.rng.next_int_bounded(2 * high + 1) - high + up;
            let (x, z) = (-r * a.sin(), r * a.cos());
            if x.abs() > wide as f64 || z.abs() > wide as f64 {
                continue;
            }
            let q = block_at(add(self.e.pos, [x, y as f64, z]));
            if self.w.loaded(q) && self.w.get(q).is_air() {
                self.set_out(q, 1, 1.0);
                return;
            }
        }
    }

    fn flower_near(&mut self) -> Option<BlockPos> {
        let at = self.e.block();
        let now = self.w.env.game_time;
        self.more().avoid.retain(|a| a.1 > now);
        for (x, y, z) in AROUND.iter() {
            let p = at.add(*x as i32, *y as i32, *z as i32);
            if !attracts_bees(self.w.get(p)) || self.more().avoid.iter().any(|a| a.0 == p) {
                continue;
            }
            if self.can_reach(p, 1) {
                return Some(p);
            }
            self.more().avoid.push((p, now + 600));
        }
        None
    }

    /// `MoveToBlockGoal.findNearestBlock`.
    pub(super) fn spot(&self, far: i32, high: i32, from: i32, good: impl Fn(&World, BlockPos) -> bool) -> Option<BlockPos> {
        let at = self.e.block();
        let mut y = from;
        while y <= high {
            for r in 0..far {
                let mut x = 0;
                while x <= r {
                    let mut z = if x < r && x > -r { r } else { 0 };
                    while z <= r {
                        let p = at.add(x, y - 1, z);
                        if within_bound(self.e, p) && good(self.w, p) {
                            return Some(p);
                        }
                        z = if z > 0 { -z } else { 1 - z };
                    }
                    x = if x > 0 { -x } else { 1 - x };
                }
            }
            y = if y > 0 { -y } else { 1 - y };
        }
        None
    }

    /// Looks for a block to go to, but only now and then.
    pub(super) fn seek(&mut self, m: &mut Memo, wait: i32, far: i32, high: i32, from: i32, good: impl Fn(&World, BlockPos) -> bool) -> bool {
        if m.path > 0 {
            m.path -= 1;
            return false;
        }
        m.path = if wait > 0 { wait } else { half(200 + self.e.rng.next_int_bounded(200)) };
        match self.spot(far, high, from, good) {
            Some(p) => {
                m.at = p.corner();
                true
            }
            None => false,
        }
    }

    pub(super) fn seek_begin(&mut self, m: &mut Memo, speed: f64) {
        let p = block_at(m.at);
        self.set_out(p.rel(Dir::Up), 1, speed);
        let n = self.e.rng.next_int_bounded(1200) + 1200;
        (m.a, m.b, m.c) = (0, self.e.rng.next_int_bounded(n) + 1200, 0);
    }

    pub(super) fn seek_goes_on(&self, m: &Memo, good: bool) -> bool {
        m.a >= -m.b && m.a <= 1200 && good
    }

    /// Whether it has arrived.
    pub(super) fn seek_work(&mut self, m: &mut Memo, speed: f64, near: f64, again: i32) -> bool {
        let to = block_at(m.at).rel(Dir::Up);
        if dist2(to.center(), self.e.pos) < near * near {
            m.a -= 1;
            return true;
        }
        m.a += 1;
        if m.a % again == 0 {
            self.set_out(to, 1, speed);
        }
        false
    }

    fn egg_ground(w: &World, p: BlockPos) -> bool {
        w.get(p.rel(Dir::Up)).is_air() && w.get(p).tag(T::Sand)
    }

    /// Swims or walks a leg towards a far place. False if there is no way.
    fn leg(&mut self, to: V3, speed: f64) -> bool {
        let d = sub(to, self.e.pos);
        let (e, w) = (&mut *self.e, &*self.w);
        let next = somewhere_in(e, w, 16, 3, false, Some(d), PI / 10.0).or_else(|| somewhere_in(e, w, 8, 7, false, Some(d), FRAC_PI_2));
        let Some(p) = next.filter(|p| w.loaded(block_at(*p))) else { return false };
        self.c.to(self.e, self.w, p, speed);
        true
    }

    fn sand(w: &World, p: BlockPos, bed: bool) -> bool {
        let s = w.get(p);
        if !w.get(p.rel(Dir::Up)).is_air() {
            return false;
        }
        if bed {
            return s.tag(T::CatsCanLieOn);
        }
        match s.kind() {
            _ if !s.tag(T::CatsCanSitOn) => false,
            Kind::FurnaceBlock => s.on(Prop::Lit),
            Kind::BedBlock => s.val(Prop::Part) != val::HEAD,
            Kind::ChestBlock => w.holder_at(p, false).is_none_or(|h| !{ _ = h; crate::blocks::container::viewers(w, p) > 0 }),
            _ => true,
        }
    }

    fn sitting_pose(&mut self, on: bool) {
        self.e.m().mark(bit::BUSY, on);
    }

    /// The owner, asleep in a bed close by, and where to lie down.
    fn sleeper(&self) -> Option<(i32, BlockPos)> {
        let m = mob::of(self.e).filter(|m| m.is(bit::TAME) && !m.sitting)?;
        m.owner?;
        let o = self.w.entities.get(self.owner()?)?;
        o.living.as_ref()?.sleeping?;
        if dist2(o.pos, self.e.pos) > 100.0 {
            return None;
        }
        let s = self.w.get(o.block());
        if !s.tag(T::CatsCanLieOn) {
            return None;
        }
        let p = s.get(Prop::Facing).map_or(o.block(), |d| o.block().rel(Dir::from_id(d).opposite()));
        let taken = self.w.entities.find(&inflate(crate::geo::shifted([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], p.corner()), [2.0; 3]), |c| {
            c.kind == entity::CAT && c.id != self.e.id && c.has_bit(bit::RESTING)
        });
        taken.is_empty().then_some((o.id, p))
    }

    fn toy(&self, far: f64) -> Option<i32> {
        let mut l = self.w.entities.find(&grow(self.e.aabb(), far), |o| matches!(&o.body, Body::Item(i) if i.delay == 0));
        (!l.is_empty()).then(|| l.swap_remove(0))
    }

    fn spit_out(&mut self) -> bool {
        let Some(it) = self.e.gear_mut(Gear::Hand).map(std::mem::take).filter(|i| !i.is_empty()) else { return false };
        let mut at = self.e.eyes();
        at[1] -= 0.3;
        let (yaw, pitch) = (self.e.yaw.to_radians() as f64, self.e.pitch.to_radians() as f64);
        let (turn, far) = ((self.e.rng.next_float() * std::f32::consts::TAU) as f64, 0.02 * self.e.rng.next_float() as f64);
        let v = [
            0.3 * -yaw.sin() * pitch.cos() + turn.cos() * far,
            0.3 * pitch.sin() * 1.5,
            0.3 * yaw.cos() * pitch.cos() + turn.sin() * far,
        ];
        self.w.drop_item(at, v, it, 40);
        true
    }

    /// Players a creaking could go for, and whether one of them holds it with a look.
    fn onlookers(&mut self) -> (Option<i32>, bool, bool) {
        let active = self.more().active;
        let (mut any, mut woken) = (false, None);
        for id in self.w.entities.players.clone() {
            let Some(p) = self.w.entities.get(id).filter(|p| !p.is_dead() && !p.is_spectator() && dist2(p.pos, self.e.pos) < 1024.0) else { continue };
            if p.player().is_some_and(|p| p.mode.invulnerable()) || self.w.env.difficulty == 0 {
                continue;
            }
            if self.w.allied(self.e, p) {
                continue;
            }
            any = true;
            if active && p.gear(Gear::Head).is(item::CARVED_PUMPKIN) || !self.looks_at_me(p) {
                continue;
            }
            if active {
                return (None, true, true);
            }
            if dist2(p.pos, self.e.pos) < 144.0 {
                woken = Some(id);
                break;
            }
        }
        (woken, woken.is_some(), any)
    }

    /// `isLookingAtMe` for the eyes, the middle and the feet of a creaking.
    fn looks_at_me(&self, p: &Entity) -> bool {
        let look = crate::entity::look_vector(p.head, p.pitch);
        let (y, eye) = (self.e.pos[1], self.e.eyes()[1]);
        [eye, y + 0.5, (eye + y) / 2.0].iter().any(|h| {
            let to = [self.e.pos[0], *h, self.e.pos[2]];
            let d = sub(to, p.eyes());
            crate::geo::dot(look, unit(d)) > 0.5 && len(d) <= 128.0 && self.w.trace(p.eyes(), to, Aim::Visual, Mover3::NOBODY).is_none()
        })
    }

    pub(super) fn more_wants(&mut self, a: Act, m: &mut Memo) -> bool {
        let bee = self.e.kind == entity::BEE;
        if bee && self.angry() {
            return false;
        }
        match a {
            Act::EnterHive => {
                let Some(h) = self.e.m().home.filter(|h| dist2(h.center(), self.e.pos) < 4.0) else { return false };
                if !self.homesick() || self.hive().is_none() {
                    return false;
                }
                if hive::is_full(self.w, h) {
                    self.e.m().home = None;
                    return false;
                }
                true
            }
            Act::Pollinate => {
                if self.more().cool > 0 || self.e.has_bit(bit::NECTAR) || self.w.env.raining {
                    return false;
                }
                let f = self.flower_near();
                match f {
                    Some(p) => self.e.m().flower = Some(p),
                    None => self.more().cool = 20 + self.e.rng.next_int_bounded(41),
                }
                f.is_some()
            }
            Act::FindHive => self.e.m().home.is_none() && self.more().hive_cool == 0 && self.homesick(),
            Act::ToHive => {
                let Some(h) = self.hive().filter(|_| bound(self.e).is_none()) else { return false };
                self.homesick() && !self.by(h, 2.0) && !self.c.nav.path.as_ref().is_some_and(|p| self.c.nav.target == Some(h) && p.reached && p.done())
            }
            Act::ToFlower => bound(self.e).is_none() && self.more().tired > 600 && self.e.m().flower.is_some_and(|f| !self.by(f, 2.0)),
            Act::Grow => self.more().grown < 10 && self.e.rng.next_float() >= 0.3 && self.e.has_bit(bit::NECTAR) && self.hive().is_some(),
            Act::Flower => {
                if self.w.env.sky_darken() >= 4 || self.e.rng.next_int_bounded(8000) != 0 {
                    return false;
                }
                let e = &*self.e;
                let c = &mut *self.c;
                m.who = nearest(self.w, e, &Who::Any, [6.0, 2.0, 6.0], |t| t.tag(EntityTag::CandidateForIronGolemGift) && dist2(t.pos, e.pos) <= 36.0 && c.sees(self.w, e, t.id));
                m.who.is_some()
            }
            Act::Defend => {
                let b = inflate(self.e.aabb(), [10.0, 8.0, 10.0]);
                let mut players = self.w.entities.find(&b, |o| o.player().is_some_and(|p| !p.mode.invulnerable()) && !o.is_dead());
                players.retain(|p| self.c.sees(self.w, self.e, *p));
                if players.is_empty() {
                    return false;
                }
                let folk = self.w.entities.find(&b, |o| o.kind == entity::VILLAGER && !o.is_dead());
                m.who = players.into_iter().find(|p| {
                    let id = self.w.entities.get(*p).map_or(0, |p| p.uuid);
                    folk.iter().filter_map(|v| mob::of(self.w.entities.get(*v)?)?.trade.as_ref()).any(|t| t.opinion(id) <= -100)
                });
                m.who.is_some_and(|t| self.w.entities.get(t).is_some_and(|t| may_attack(self.w, self.e, t)))
            }
            Act::LayEgg { .. } => {
                let near = self.e.m().home.is_some_and(|h| dist2(h.center(), self.e.pos) < 81.0);
                self.e.has_bit(bit::HAS_EGG) && near && self.seek(m, 0, 16, 1, 0, Self::egg_ground)
            }
            Act::ToWater { .. } => {
                let free = self.e.is_baby() || !self.e.has_bit(bit::HAS_EGG) && !self.more().busy;
                !self.e.in_water() && free && self.seek(m, 0, 24, 1, -1, |w, p| w.get(p).is(block::WATER))
            }
            Act::HomeBeach { .. } => {
                if self.e.is_baby() {
                    return false;
                }
                let Some(h) = self.e.m().home else { return false };
                self.e.has_bit(bit::HAS_EGG) || self.chance(half(700)) && dist2(h.center(), self.e.pos) >= 4096.0
            }
            Act::Travel { .. } => self.e.in_water() && !self.e.has_bit(bit::HAS_EGG) && !self.more().busy,
            Act::School => {
                if self.more().followers > 0 {
                    return false;
                }
                if self.more().leader.is_some() {
                    return true;
                }
                if m.path > 0 {
                    m.path -= 1;
                    return false;
                }
                m.path = half(200 + self.e.rng.next_int_bounded(200) % 20);
                self.join_school()
            }
            Act::Merge => {
                if self.e.m().target.is_some() || !self.c.idle() {
                    return false;
                }
                m.a = 0;
                if self.w.griefing(self.e.block()) && self.chance(half(10)) {
                    let p = block_at(add(self.e.pos, [0.0, 0.5, 0.0])).rel(Dir::from_id(self.e.rng.next_int_bounded(6) as u8));
                    if swap_host(self.w.get(p), true).is_some() {
                        (m.a, m.at) = (1, p.corner());
                        return true;
                    }
                }
                self.chance(half(10)) && self.stroll_to(None).is_some_and(|p| {
                    m.at = p;
                    true
                })
            }
            Act::Wake => self.more().count > 0,
            Act::Puff => {
                let e = &*self.e;
                let near = self.w.entities.find(&grow(e.aabb(), 2.0), |t| scary(t) && t.id != e.id);
                near.iter().any(|t| self.c.sees(self.w, self.e, *t))
            }
            Act::Garden => {
                if m.path <= 0 && !self.w.griefing(self.e.block()) {
                    return false;
                }
                let hungry = self.more().cool <= 0;
                self.seek(m, 0, 16, 1, 0, |w, p| hungry && ripe_carrots(w, p))
            }
            Act::OnBed { .. } => {
                self.e.has_bit(bit::TAME) && !self.e.m().sitting && !self.e.has_bit(bit::RESTING) && self.seek(m, 40, 8, 6, -2, |w, p| Self::sand(w, p, true))
            }
            Act::OnBlock { .. } => self.e.has_bit(bit::TAME) && !self.e.m().sitting && self.seek(m, 0, 8, 1, 0, |w, p| Self::sand(w, p, false)),
            Act::WithOwner => self.sleeper().is_some_and(|(o, p)| {
                (m.who, m.at) = (Some(o), p.corner());
                true
            }),
            Act::Treasure => self.e.has_bit(bit::BUSY) && self.e.air >= 100,
            Act::WithPlayer => {
                let e = &*self.e;
                m.who = nearest(self.w, e, &Who::Player, [0.0; 3], |p| !p.is_spectator() && dist2(p.pos, e.pos) < 100.0);
                m.who.and_then(|p| self.w.entities.get(p)).is_some_and(|p| p.flags.swimming) && self.e.m().target != m.who
            }
            Act::Jump => {
                if !self.chance(half(10)) {
                    return false;
                }
                let (x, _, z) = Dir::from_yaw(self.e.yaw).offset();
                let d = [x, z];
                let at = self.e.block();
                let clear = [0, 1, 4, 5, 6, 7].iter().all(|i| {
                    let p = at.add(d[0] * i, 0, d[1] * i);
                    let s = self.w.get(p);
                    s.is_water() && !s.tag(T::BlocksDolphinJump) && (1..3).all(|y| self.w.get(p.add(0, y, 0)).is_air())
                });
                m.at = [d[0] as f64, 0.0, d[1] as f64];
                clear
            }
            Act::Breathe => self.e.air < 140,
            Act::Toy => m.c <= self.e.ticks && self.toy(8.0).is_some(),
            Act::DropToy => !self.e.gear(Gear::Hand).is_empty(),
            Act::Sleep => {
                let still = self.e.living.as_ref().is_some_and(|l| l.input == [0.0; 3]);
                still && (self.more().flags & fox::SLEEPING != 0 || self.can_sleep(m))
            }
            Act::Berries => {
                self.more().flags & fox::SLEEPING == 0
                    && self.seek(m, 0, 12, 1, 0, |w, p| {
                        let s = w.get(p);
                        s.is(block::SWEET_BERRY_BUSH) && s.val(Prop::Age) >= 2 || matches!(s.kind(), Kind::CaveVinesBlock | Kind::CaveVinesPlantBlock) && s.on(Prop::Berries)
                    })
            }
            Act::Items => {
                let hurt = self.e.living.as_ref().is_some_and(|l| l.last_harm.is_some_and(|h| self.e.ticks - h.1 < 100));
                self.e.gear(Gear::Hand).is_empty() && self.target().is_none() && !hurt && self.more().flags & 0x60 == 0 && self.chance(half(10)) && self.toy(8.0).is_some()
            }
            Act::Stalk => {
                let Some(t) = self.target() else { return false };
                let prey = self.w.entities.get(t).is_some_and(|t| matches!(t.kind, entity::CHICKEN | entity::RABBIT));
                prey && self.far(t) > 36.0 && self.more().flags & (fox::SLEEPING | fox::CROUCHING | fox::INTERESTED) == 0
            }
            Act::Spring => {
                let Some(t) = self.target() else { return false };
                if self.more().flags & fox::CROUCHING == 0 || self.more().count < 15 {
                    return false;
                }
                let clear = self.path_clear(t);
                if !clear {
                    self.more().flags &= !(fox::CROUCHING | fox::INTERESTED);
                }
                clear
            }
            Act::Creak => self.target().is_some(),
        }
    }

    fn path_clear(&self, t: i32) -> bool {
        let Some(t) = self.w.entities.get(t) else { return false };
        let (dx, dz) = (t.pos[0] - self.e.pos[0], t.pos[2] - self.e.pos[2]);
        let r = if dx.abs() < 1e-9 { f64::MAX } else { dz / dx };
        (0..6).all(|i| {
            let z = if r.abs() >= 1e9 { dz * i as f64 / 6.0 } else { r * (dx * i as f64 / 6.0) };
            let x = if r.abs() >= 1e9 { 0.0 } else { dx * i as f64 / 6.0 };
            (1..4).all(|y| self.w.get(block_at(add(self.e.pos, [x, y as f64, z]))).replaceable())
        })
    }

    fn can_sleep(&mut self, m: &mut Memo) -> bool {
        if m.path > 0 {
            m.path -= 1;
            return false;
        }
        if self.w.env.sky_darken() >= 4 || self.e.in_powder_snow {
            return false;
        }
        let top = block_at([self.e.pos[0], self.e.pos[1] + self.e.height as f64, self.e.pos[2]]);
        if self.w.sees_sky(top) || likes(self.e, self.w, top) < 0.0 {
            return false;
        }
        !self.wary()
    }

    /// `alertable`: whether somebody is around who keeps a fox awake.
    pub(super) fn wary(&self) -> bool {
        let me = self.e.pos;
        !self.w.entities.find(&inflate(self.e.aabb(), [12.0, 6.0, 12.0]), |o| {
            if dist2(o.pos, me) > 144.0 || o.is_dead() || o.kind == entity::FOX {
                return false;
            }
            match o.player() {
                Some(p) => !p.mode.invulnerable() && !o.flags.sneaking && !super::habits::trusts(self.e, o) && o.living.as_ref().is_some_and(|l| l.sleeping.is_none()),
                None => matches!(o.kind, entity::CHICKEN | entity::RABBIT) || o.info().category == "monster" || matches!(o.kind, entity::WOLF | entity::CAT | entity::PARROT) && !o.has_bit(bit::TAME),
            }
        })
        .is_empty()
    }

    fn join_school(&mut self) -> bool {
        let kind = self.e.kind;
        let most = if kind == entity::SALMON { 5 } else { 8 };
        let near = self.w.entities.find(&grow(self.e.aabb(), 8.0), |o| o.kind == kind);
        let state = |w: &World, id: i32| w.entities.get(id).and_then(mob::of).and_then(|m| m.more.as_ref()).map_or((false, 0), |m| (m.leader.is_some(), m.followers));
        let leader = near.iter().copied().filter(|i| *i != self.e.id).find(|i| {
            let s = state(self.w, *i);
            s.1 > 0 && s.1 + 1 < most
        });
        let (id, mut size) = match leader {
            Some(l) => (l, state(self.w, l).1 + 1),
            None => (self.e.id, 1),
        };
        if leader.is_some() {
            self.more().leader = leader;
            size += 1;
        }
        for i in near {
            if size >= most || i == id || i == self.e.id || state(self.w, i) != (false, 0) {
                continue;
            }
            if let Some(o) = self.w.entities.get_mut(i) {
                o.m().more.get_or_insert_default().leader = Some(id);
                size += 1;
            }
        }
        match leader.and_then(|l| self.w.entities.get_mut(l)) {
            Some(l) => l.m().more.get_or_insert_default().followers = size - 1,
            None => self.more().followers = size - 1,
        }
        leader.is_some()
    }

    fn leave_school(&mut self) {
        if let Some(l) = self.more().leader.take()
            && let Some(m) = self.w.entities.get_mut(l).and_then(mob::of_mut).and_then(|m| m.more.as_mut())
        {
            m.followers = (m.followers - 1).max(0);
        }
    }

    pub(super) fn more_goes_on(&mut self, a: Act, m: &mut Memo) -> bool {
        if self.e.kind == entity::BEE && self.angry() {
            return false;
        }
        match a {
            Act::EnterHive | Act::FindHive | Act::Defend => matches!(a, Act::Defend) && self.target().is_some(),
            Act::Pollinate => {
                let long = m.a > 400;
                self.more().busy && self.e.m().flower.is_some() && !self.w.env.raining && (!long || self.e.rng.next_float() < 0.2)
            }
            Act::ToHive | Act::ToFlower | Act::Grow | Act::Wake | Act::Puff | Act::Breathe | Act::DropToy => self.more_wants(a, m),
            Act::Flower => m.a > 0,
            Act::LayEgg { .. } => {
                let near = self.e.m().home.is_some_and(|h| dist2(h.center(), self.e.pos) < 81.0);
                let good = Self::egg_ground(self.w, block_at(m.at));
                self.seek_goes_on(m, good) && self.e.has_bit(bit::HAS_EGG) && near
            }
            Act::ToWater { .. } => !self.e.in_water() && m.a <= 1200 && self.w.get(block_at(m.at)).is(block::WATER),
            Act::HomeBeach { .. } => m.b == 0 && m.a <= half(600) && self.e.m().home.is_some_and(|h| dist2(h.center(), self.e.pos) >= 49.0),
            Act::Travel { .. } => !self.c.idle() && m.b == 0 && !self.more().busy && self.e.m().love <= 0 && !self.e.has_bit(bit::HAS_EGG),
            Act::School => self.more().leader.is_some_and(|l| alive(self.w, Some(l)).is_some() && self.far(l) <= 121.0),
            Act::Merge => m.a == 0 && !self.c.idle(),
            Act::Garden => m.c == 0 && self.seek_goes_on(m, ripe_carrots(self.w, block_at(m.at))),
            Act::OnBed { .. } => !self.e.m().sitting && self.seek_goes_on(m, Self::sand(self.w, block_at(m.at), true)),
            Act::OnBlock { .. } => !self.e.m().sitting && self.seek_goes_on(m, Self::sand(self.w, block_at(m.at), false)),
            Act::WithOwner => self.sleeper().is_some_and(|s| Some(s.0) == m.who),
            Act::Treasure => {
                let d = [m.at[0] - self.e.pos[0], m.at[2] - self.e.pos[2]];
                m.a == 0 && self.e.air >= 100 && d[0] * d[0] + d[1] * d[1] >= 16.0
            }
            Act::WithPlayer => m.who.is_some_and(|p| self.w.entities.get(p).is_some_and(|o| o.flags.swimming) && self.far(p) < 256.0),
            Act::Jump => {
                let y = self.e.vel[1];
                (y * y >= 0.03 || self.e.pitch == 0.0 || self.e.pitch.abs() >= 10.0 || !self.e.in_water()) && !self.e.on_ground
            }
            Act::Toy => !self.c.idle() || self.toy(8.0).is_some() && self.e.gear(Gear::Hand).is_empty(),
            Act::Sleep => self.can_sleep(m),
            Act::Berries => {
                let s = self.w.get(block_at(m.at));
                let ripe = s.is(block::SWEET_BERRY_BUSH) && s.val(Prop::Age) >= 2 || s.get(Prop::Berries).is_some() && s.on(Prop::Berries);
                self.seek_goes_on(m, ripe)
            }
            Act::Items => self.more_wants(a, m),
            Act::Stalk => self.more_wants(a, m),
            Act::Spring => {
                let y = self.e.vel[1];
                self.target().is_some() && (y * y >= 0.05 || self.e.pitch.abs() >= 15.0 || !self.e.on_ground) && self.more().flags & fox::FACEPLANTED == 0
            }
            Act::Creak => self.target().is_some(),
        }
    }

    pub(super) fn more_begin(&mut self, a: Act, m: &mut Memo) {
        match a {
            Act::EnterHive => {
                if let Some(h) = self.hive() {
                    let (e, w) = (&mut *self.e, &mut *self.w);
                    super::super::lead::release(e, w, true);
                    hive::enter(e, w, h);
                }
            }
            Act::Pollinate => {
                self.c.halt();
                (m.a, m.b, m.c, m.path) = (0, 0, 0, 0);
                let s = self.more();
                (s.busy, s.tired) = (true, 0);
            }
            Act::FindHive => {
                self.more().hive_cool = 200;
                let at = self.e.block();
                let l: Vec<BlockPos> = self.w.points(at, 20, 1 << 15 | 1 << 16).into_iter().map(|p| p.1.at).filter(|p| !hive::is_full(self.w, *p)).collect();
                let avoid = &mut self.e.m().more.get_or_insert_default().avoid;
                let best = l.iter().find(|p| !avoid.iter().any(|a| a.0 == **p)).copied();
                if best.is_none() {
                    avoid.clear();
                }
                self.e.m().home = best.or(l.first().copied());
            }
            Act::ToHive | Act::ToFlower => (m.a, m.b) = (0, 0),
            Act::Flower => {
                m.a = half(400);
                self.e.event(self.w, 11);
            }
            Act::Defend => set_target(self.e, self.w, m.who),
            Act::LayEgg { speed } | Act::OnBlock { speed } | Act::OnBed { speed } => {
                self.seek_begin(m, speed);
                if self.e.kind == entity::CAT {
                    self.sitting_pose(false);
                }
            }
            Act::ToWater { speed } => {
                let speed = if self.e.is_baby() { 2.0 } else { speed };
                self.seek_begin(m, speed);
            }
            Act::Garden => self.seek_begin(m, 0.7),
            Act::Berries => {
                self.seek_begin(m, 1.2);
                m.c = 0;
            }
            Act::HomeBeach { .. } => {
                self.more().busy = true;
                (m.a, m.b) = (0, 0);
            }
            Act::Travel { speed } => {
                let mut r = |n: i32| self.e.rng.next_int_bounded(2 * n + 1) - n;
                let (x, mut y, z) = (r(512) as f64, r(4) as f64, r(512) as f64);
                if y + self.e.pos[1] > 62.0 {
                    y = 0.0;
                }
                m.at = add(self.e.pos, [x, y, z]);
                m.b = !self.leg(m.at, speed) as i32;
            }
            Act::School => m.a = 0,
            Act::Merge => {
                if m.a == 0 {
                    self.c.to(self.e, self.w, m.at, 1.0);
                } else if let Some(s) = swap_host(self.w.get(block_at(m.at)), true) {
                    self.w.set_all(block_at(m.at), s);
                    self.e.event(self.w, 20);
                    self.e.removed = true;
                }
            }
            Act::Puff => {
                let s = self.more();
                (s.count, s.calm) = (1, 0);
            }
            Act::WithOwner => {
                self.sitting_pose(false);
                m.a = 0;
                self.set_out(block_at(m.at), 1, 1.1);
            }
            Act::Treasure => {
                self.c.halt();
                m.a = 0;
                let all = self.w.structures.clone();
                let from = self.e.block();
                match all.and_then(|all| self.w.seek(Some(&mut *self.e), rare::Search { kinds: all.named("#dolphin_located"), all: &all, from, reach: 50, fresh: false })) {
                    Some((p, _)) => {
                        m.at = p.center();
                        self.e.event(self.w, 38);
                    }
                    None => m.a = 1,
                }
            }
            Act::WithPlayer => self.grace(m),
            Act::Jump => {
                self.e.vel = add(self.e.vel, [m.at[0] * 0.6, 0.7, m.at[2] * 0.6]);
                self.c.halt();
                m.a = 0;
            }
            Act::Toy | Act::Items => {
                if let Some(t) = self.toy(8.0) {
                    self.c.to_entity(self.e, self.w, t, 0, 1.2);
                }
                if matches!(a, Act::Toy) {
                    self.noise(sound::ENTITY_DOLPHIN_PLAY);
                }
            }
            Act::Sleep => {
                self.c.halt();
                self.c.step = Step::Wait;
                self.more().flags = fox::SLEEPING;
            }
            Act::Stalk => self.more().flags &= !fox::FACEPLANTED,
            Act::Spring => {
                self.c.jump = true;
                self.more().flags = self.more().flags & !fox::INTERESTED | fox::POUNCING;
                if let Some(at) = self.target().and_then(|t| self.w.entities.get(t)).map(|t| t.pos) {
                    let d = unit(sub(at, self.e.pos));
                    self.e.vel = add(self.e.vel, [d[0] * 0.8, 0.9, d[2] * 0.8]);
                }
                self.c.halt();
            }
            Act::Creak => (m.a, m.path) = (0, 0),
            Act::Grow | Act::Wake | Act::Breathe | Act::DropToy => {}
        }
    }

    fn grace(&mut self, m: &Memo) {
        if let Some(p) = m.who {
            self.w.with_entity(p, |w, p| crate::rare::because("dolphin", || p.add_effect(w, effect::DOLPHINS_GRACE, 100, 0)));
        }
    }

    pub(super) fn more_end(&mut self, a: Act, m: &mut Memo) {
        match a {
            Act::Pollinate => {
                if m.a > 400 {
                    self.e.m().mark(bit::NECTAR, true);
                    self.more().tired = 0;
                }
                let s = self.more();
                (s.busy, s.cool) = (false, 200);
                self.c.halt();
            }
            Act::ToHive | Act::ToFlower | Act::WithPlayer => self.c.halt(),
            Act::Flower => {
                self.e.event(self.w, 34);
                let b = inflate(self.e.aabb(), [6.0, 2.0, 6.0]);
                if m.a <= 0
                    && let Some(o) = m.who.and_then(|t| self.w.entities.get_mut(t))
                    && o.tag(EntityTag::AcceptsIronGolemGift)
                    && overlap(&b, &o.aabb())
                    && let Some(s) = o.gear_mut(Gear::Saddle).filter(|s| s.is_empty())
                {
                    *s = Stack::new(item::POPPY, 1);
                    o.m().drops[Gear::Saddle as usize] = 2.0;
                }
            }
            Act::HomeBeach { .. } => self.more().busy = false,
            Act::School => self.leave_school(),
            Act::Puff => self.more().count = 0,
            Act::OnBlock { .. } => self.sitting_pose(false),
            Act::OnBed { .. } => self.e.m().mark(bit::RESTING, false),
            Act::WithOwner => {
                self.e.m().mark(bit::RESTING, false);
                self.c.halt();
                let slept = m.who.and_then(|o| self.w.entities.get(o)?.player()).is_some_and(|p| p.sleep >= 100);
                if slept && self.w.rng.next_float() < 0.7 {
                    self.morning_gift();
                }
            }
            Act::Treasure => {
                let d = [m.at[0] - self.e.pos[0], m.at[2] - self.e.pos[2]];
                if m.a == 1 || d[0] * d[0] + d[1] * d[1] < 16.0 {
                    self.e.m().mark(bit::BUSY, false);
                }
            }
            Act::Jump => self.e.pitch = 0.0,
            Act::Toy => {
                if self.spit_out() {
                    m.c = self.e.ticks + self.e.rng.next_int_bounded(100);
                }
            }
            Act::DropToy => _ = self.spit_out(),
            Act::Sleep => {
                m.path = self.e.rng.next_int_bounded(half(140));
                self.more().flags = 0;
            }
            Act::Stalk => {
                let clear = self.target().is_some_and(|t| self.path_clear(t));
                let s = self.more();
                if clear {
                    s.flags |= fox::INTERESTED | fox::CROUCHING;
                    self.c.halt();
                } else {
                    s.flags &= !(fox::INTERESTED | fox::CROUCHING);
                }
            }
            Act::Spring => self.more().flags &= !(fox::CROUCHING | fox::INTERESTED | fox::POUNCING),
            Act::Creak => self.c.halt(),
            _ => {}
        }
    }

    fn morning_gift(&mut self) {
        let at = self.e.block();
        let mut r = |n: i32| self.e.rng.next_int_bounded(n);
        let p = at.add(r(11) - 5, r(5) - 2, r(11) - 5);
        mob::land_at(self.e, self.w, p.corner(), T::CatDoesNotTeleportTo);
        let yaw = self.e.yaw.to_radians() as f64;
        let p = self.e.block();
        let case = Case { pos: p, this: Some(self.e.describe(self.w)), ..Default::default() };
        let gifts = self.w.loot("gameplay/cat_morning_gift", &case);
        for g in gifts {
            self.w.spawn_item([p.x as f64 - yaw.sin(), p.y as f64, p.z as f64 + yaw.cos()], g);
        }
    }

    pub(super) fn more_work(&mut self, a: Act, m: &mut Memo) {
        match a {
            Act::EnterHive | Act::FindHive | Act::Defend | Act::DropToy | Act::Puff | Act::Merge => {}
            Act::Pollinate => self.pollinate(m),
            Act::ToHive => {
                let Some(h) = self.e.m().home else { return };
                m.a += 1;
                if m.a > half(2400) {
                    self.shun_hive(h);
                } else if self.c.idle() {
                    if !self.by(h, 16.0) {
                        self.drift_to(h);
                        return;
                    }
                    let reach = if self.by(h, 3.0) { 1 } else { 2 };
                    let ok = self.set_out(h, reach, 1.0) && self.c.nav.path.as_ref().is_some_and(|p| p.reached);
                    m.b += 1;
                    if !ok {
                        self.shun_hive(h);
                    } else if m.b > 60 {
                        self.drop_hive();
                    }
                }
            }
            Act::ToFlower => {
                let Some(f) = self.e.m().flower else { return };
                m.a += 1;
                if m.a > half(2400) || !self.by(f, 48.0) {
                    self.drop_flower();
                } else if self.c.idle() {
                    self.drift_to(f);
                }
            }
            Act::Grow => {
                if !self.chance(half(30)) {
                    return;
                }
                for i in 1..=2 {
                    let p = self.e.block().add(0, -i, 0);
                    let s = self.w.get(p);
                    if !s.tag(T::BeeGrowables) {
                        continue;
                    }
                    let grew = match s.kind() {
                        Kind::CaveVinesBlock | Kind::CaveVinesPlantBlock => !s.on(Prop::Berries) && grow::bone_meal(self.w, p),
                        Kind::StemBlock | Kind::SweetBerryBushBlock => {
                            let (age, most) = (s.val(Prop::Age), if s.kind() == Kind::StemBlock { 7 } else { 3 });
                            age < most && {
                                self.w.set_all(p, s.with(Prop::Age, age + 1));
                                true
                            }
                        }
                        _ if grow::is_crop(s) && !grow::ripe(s) => {
                            self.w.set_all(p, s.with(Prop::Age, s.val(Prop::Age) + 1));
                            true
                        }
                        _ => false,
                    };
                    if grew {
                        self.w.level_event(None, 2011, p, 15);
                        self.more().grown += 1;
                    }
                }
            }
            Act::Flower => {
                if let Some(t) = m.who.filter(|t| alive(self.w, Some(*t)).is_some()) {
                    self.watch(t, 30.0, 30.0);
                }
                m.a -= 1;
            }
            Act::LayEgg { speed } => {
                let there = self.seek_work(m, speed, 1.0, 40);
                if self.e.in_water() || !there {
                    return;
                }
                let n = self.more().count;
                if n >= 1 && n % 5 == 0 {
                    let p = self.e.block();
                    let below = self.w.get(p.rel(Dir::Down));
                    if below.tag(T::Sand) {
                        self.e.shatter(self.w, p, below);
                        self.w.notice_at(game_event::ENTITY_ACTION, self.e.pos, self.e, None);
                    }
                }
                if n < 1 {
                    self.e.m().mark(bit::BUSY, true);
                    self.more().count = 1;
                } else if n > 200 {
                    let p = block_at(m.at).rel(Dir::Up);
                    let pitch = 0.9 + self.w.rng.next_float() * 0.2;
                    if !self.e.flags.silent {
                        self.w.sound(None, self.e.block(), sound::ENTITY_TURTLE_LAY_EGG, 0.3, pitch);
                    }
                    let eggs = self.e.rng.next_int_bounded(4) as u8 + 1;
                    self.w.set_all(p, default_state(block::TURTLE_EGG).with(Prop::Eggs, eggs));
                    self.w.notice(game_event::BLOCK_PLACE, p);
                    let b = self.e.m();
                    b.mark(bit::BUSY | bit::HAS_EGG, false);
                    b.love = 600;
                    self.more().count = 0;
                } else {
                    self.more().count += 1;
                    if n % 5 == 0 {
                        let under = self.w.get(block_at(m.at));
                        self.e.shatter(self.w, block_at(m.at).rel(Dir::Up), under);
                    }
                }
            }
            Act::ToWater { speed } => {
                let speed = if self.e.is_baby() { 2.0 } else { speed };
                self.seek_work(m, speed, 1.0, 160);
            }
            Act::HomeBeach { speed } => {
                let Some(h) = self.e.m().home else { return };
                if dist2(h.center(), self.e.pos) < 256.0 {
                    m.a += 1;
                }
                if self.c.idle() && !self.leg([h.x as f64 + 0.5, h.y as f64, h.z as f64 + 0.5], speed) {
                    m.b = 1;
                }
            }
            Act::Travel { speed } => {
                if self.c.idle() && !self.leg(m.at, speed) {
                    m.b = 1;
                }
            }
            Act::School => {
                m.a -= 1;
                if m.a <= 0 {
                    m.a = half(10);
                    if let Some(l) = self.more().leader {
                        self.c.to_entity(self.e, self.w, l, 1, 1.0);
                    }
                }
            }
            Act::Wake => {
                self.more().count -= 1;
                if self.more().count <= 0 {
                    self.wake_friends();
                }
            }
            Act::Garden => {
                let there = self.seek_work(m, 0.7, 1.0, 40);
                let at = add(m.at, [0.5, 1.0, 0.5]);
                self.c.look_at(self.e, at);
                if there {
                    let p = block_at(m.at).rel(Dir::Up);
                    let s = self.w.get(p);
                    if s.is(block::CARROTS) {
                        let age = s.val(Prop::Age);
                        if age == 0 {
                            self.w.destroy(p, true);
                        } else {
                            self.w.set(p, s.with(Prop::Age, age - 1), crate::update::flag::CLIENTS);
                            self.w.notice(game_event::BLOCK_CHANGE, p);
                            self.e.shatter(self.w, p, s);
                        }
                        self.more().cool = 40;
                    }
                    (m.c, m.path) = (1, 10);
                }
            }
            Act::OnBed { speed } => {
                let there = self.seek_work(m, speed, 1.0, 40);
                self.sitting_pose(false);
                self.e.m().mark(bit::RESTING, there);
            }
            Act::OnBlock { speed } => {
                let there = self.seek_work(m, speed, 1.0, 40);
                self.sitting_pose(there);
            }
            Act::WithOwner => {
                self.sitting_pose(false);
                self.set_out(block_at(m.at), 1, 1.1);
                let Some(o) = m.who else { return };
                if self.far(o) < 2.5 {
                    m.a += 1;
                    if m.a > half(16) {
                        self.e.m().mark(bit::RESTING, true);
                    } else {
                        self.watch(o, 45.0, 45.0);
                    }
                } else {
                    self.e.m().mark(bit::RESTING, false);
                }
            }
            Act::Treasure => {
                if self.c.idle() || self.c.nav.target.is_some_and(|t| dist2(t.center(), self.e.pos) < 144.0) {
                    if !self.leg(m.at, 1.3) {
                        m.a = 1;
                        return;
                    }
                    if self.w.random(half(80)) == 0 {
                        self.e.event(self.w, 38);
                    }
                }
                self.c.look_at(self.e, m.at);
            }
            Act::WithPlayer => {
                let Some(p) = m.who else { return };
                let (neck, tilt) = (neck(self.e) + 20.0, self.tilt());
                self.watch(p, neck, tilt);
                if self.far(p) < 6.25 { self.c.halt() } else { _ = self.c.to_entity(self.e, self.w, p, 1, 4.0) }
                if self.w.random(6) == 0 {
                    self.grace(m);
                }
            }
            Act::Jump => {
                if m.a == 0 && self.w.get(self.e.block()).is_water() {
                    m.a = 1;
                    self.noise(sound::ENTITY_DOLPHIN_JUMP);
                }
                let v = self.e.vel;
                if v[1] * v[1] < 0.03 && self.e.pitch != 0.0 {
                    self.e.pitch -= wrap_degrees(self.e.pitch) * 0.2;
                } else if len(v) > 1e-5 {
                    self.e.pitch = (-v[1]).atan2(flat2(v).sqrt()).to_degrees() as f32;
                }
            }
            Act::Breathe => {
                let at = self.e.block();
                let airy = |s: vs_data::State| (!s.has_fluid() || s.is(block::BUBBLE_COLUMN)) && !s.solid();
                let up = (0..=8).map(|y| at.add(0, y, 0)).find(|p| airy(self.w.get(*p))).unwrap_or(at.add(0, 8, 0));
                self.set_out(up.rel(Dir::Up), 1, 1.0);
                let input = self.e.living.as_ref().map_or([0.0; 3], |l| l.input);
                self.e.vel = add(self.e.vel, crate::entity::physics::input_vector(input, 0.02, self.e.yaw));
                self.e.travel(self.w, crate::entity::physics::Mover::Own, self.e.vel);
            }
            Act::Toy | Act::Items => {
                if let Some(t) = self.toy(8.0) {
                    self.c.to_entity(self.e, self.w, t, 0, 1.2);
                    if in_reach(self.w, self.e, t) && self.e.gear(Gear::Hand).is_empty() {
                        self.take_toy(t);
                    }
                }
            }
            Act::Sleep => self.c.halt(),
            Act::Berries => {
                if self.seek_work(m, 1.2, 2.0, 100) {
                    m.c += 1;
                    if m.c > 40 && self.w.griefing(self.e.block()) {
                        self.pick_berries(block_at(m.at));
                    }
                } else if self.e.rng.next_float() < 0.05 {
                    self.noise(sound::ENTITY_FOX_SNIFF);
                }
            }
            Act::Stalk => {
                let Some(t) = self.target() else { return };
                let (neck, tilt) = (neck(self.e), self.tilt());
                self.watch(t, neck, tilt);
                if self.far(t) <= 36.0 {
                    self.more().flags |= fox::INTERESTED | fox::CROUCHING;
                    self.c.halt();
                } else {
                    self.c.to_entity(self.e, self.w, t, 1, 1.5);
                }
            }
            Act::Spring => {
                let Some(t) = self.target() else { return };
                self.watch(t, 60.0, 30.0);
                let v = self.e.vel;
                let flat = flat2(v).sqrt();
                if v[1] * v[1] >= 0.03 && flat + v[1].abs() > 1e-5 {
                    self.e.pitch = (-v[1]).atan2(flat).to_degrees() as f32;
                }
                if self.far(t) <= 4.0 {
                    strike(self.e, self.w, t);
                } else if self.e.pitch > 0.0 && self.e.on_ground && v[1] != 0.0 && self.w.get(self.e.block()).is(block::SNOW) {
                    self.e.pitch = 60.0;
                    self.e.m().target = None;
                    self.more().flags |= fox::FACEPLANTED;
                    m.a = 40;
                }
            }
            Act::Creak => {
                let Some(t) = self.target() else { return };
                self.watch(t, 45.0, 90.0);
                m.path -= 1;
                if in_reach(self.w, self.e, t) {
                    self.c.halt();
                    if m.a <= 0 && self.c.sees(self.w, self.e, t) {
                        m.a = 40;
                        self.e.event(self.w, 4);
                        strike(self.e, self.w, t);
                    }
                } else if m.path <= 0 {
                    m.path = 4;
                    self.c.to_entity(self.e, self.w, t, 0, 1.0);
                }
                m.a -= 1;
            }
        }
    }

    fn shun_hive(&mut self, h: BlockPos) {
        let until = self.w.env.game_time + 12000;
        self.more().avoid.push((h, until));
        self.drop_hive();
    }

    fn take_toy(&mut self, t: i32) {
        let Some(o) = self.w.entities.get_mut(t) else { return };
        let Body::Item(i) = &mut o.body else { return };
        let it = i.stack.clone();
        let rest = it.count - 1;
        if self.e.kind == entity::FOX && rest > 0 {
            i.stack.count = rest;
        } else {
            self.w.remove_entity(t);
        }
        
        let one = if self.e.kind == entity::FOX { it.with_count(1) } else { it };
        if let Some(s) = self.e.gear_mut(Gear::Hand) {
            *s = one;
        }
        self.e.m().drops[Gear::Hand as usize] = 2.0;
        self.more().count = 0;
    }

    fn pick_berries(&mut self, p: BlockPos) {
        let s = self.w.get(p);
        if s.is(block::SWEET_BERRY_BUSH) {
            let mut n = 1 + self.w.random(2) + (s.val(Prop::Age) == 3) as i32;
            if let Some(h) = self.e.gear_mut(Gear::Hand).filter(|h| h.is_empty()) {
                *h = Stack::new(item::SWEET_BERRIES, 1);
                n -= 1;
            }
            if n > 0 {
                self.w.pop_item(p, Stack::new(item::SWEET_BERRIES, n));
            }
            self.noise(sound::BLOCK_SWEET_BERRY_BUSH_PICK_BERRIES);
            self.w.set(p, s.with(Prop::Age, 1), crate::update::flag::CLIENTS);
        } else if s.get(Prop::Berries).is_some() && s.on(Prop::Berries) {
            self.w.pop_item(p, Stack::new(item::GLOW_BERRIES, 1));
            self.w.sound(None, p, sound::BLOCK_CAVE_VINES_PICK_BERRIES, 1.0, 1.0);
            self.w.set(p, s.with_bool(Prop::Berries, false), crate::update::flag::CLIENTS);
        }
        self.w.notice(game_event::BLOCK_CHANGE, p);
    }

    fn wake_friends(&mut self) {
        let at = self.e.block();
        let order = |n: i32| std::iter::successors(Some(0), move |i: &i32| Some(if *i <= 0 { 1 - i } else { -i })).take_while(move |i| i.abs() <= n);
        for y in order(5) {
            for x in order(10) {
                for z in order(10) {
                    let p = at.add(x, y, z);
                    let Some(host) = swap_host(self.w.get(p), false) else { continue };
                    if self.w.griefing(p) {
                        self.w.destroy(p, true);
                    } else {
                        self.w.set_all(p, host);
                    }
                    if self.e.rng.next_bool() {
                        return;
                    }
                }
            }
        }
    }

    fn pollinate(&mut self, m: &mut Memo) {
        let Some(f) = self.e.m().flower else { return };
        m.b += 1;
        if m.b > 600 {
            self.drop_flower();
            let s = self.more();
            (s.busy, s.cool) = (false, 200);
            return;
        }
        let over = [f.x as f64 + 0.5, f.y as f64 + 0.6, f.z as f64 + 0.5];
        if dist2(over, self.e.pos) > 1.0 {
            (m.at, m.path) = (over, 1);
            self.c.go(over, 0.35);
            return;
        }
        if m.path == 0 {
            (m.at, m.path) = (over, 1);
        }
        let mut go = true;
        if dist2(self.e.pos, m.at) <= 0.01 {
            if self.e.rng.next_int_bounded(25) == 0 {
                let mut r = || ((self.e.rng.next_float() * 2.0 - 1.0) / 3.0) as f64;
                m.at = [over[0] + r(), over[1], over[2] + r()];
            } else {
                go = false;
            }
            self.c.look_at(self.e, over);
        }
        if go {
            self.c.go(m.at, 0.35);
        }
        m.a += 1;
        if self.e.rng.next_float() < 0.05 && m.a > m.c + 60 {
            m.c = m.a;
            self.noise(sound::ENTITY_BEE_POLLINATE);
        }
    }

    /// What happens every tick. Returns whether the mob stands still.
    fn more_tick(&mut self) -> bool {
        use entity::*;
        match self.e.kind {
            BEE => self.tick_bee(),
            TURTLE => {
                let at = self.e.block();
                self.e.m().home.get_or_insert(at);
                if !self.e.has_bit(bit::HAS_EGG) && self.e.has_bit(bit::BUSY) {
                    self.e.m().mark(bit::BUSY, false);
                }
            }
            COD | SALMON | TROPICAL_FISH => {
                if self.more().followers > 0 && self.w.random(200) == 1 {
                    let kind = self.e.kind;
                    if self.w.entities.find(&grow(self.e.aabb(), 8.0), |o| o.kind == kind).len() <= 1 {
                        self.more().followers = 0;
                    }
                }
            }
            PUFFERFISH => self.tick_puffer(),
            RABBIT => {
                if self.more().cool > 0 {
                    let n = self.e.rng.next_int_bounded(3);
                    self.more().cool = (self.more().cool - n).max(0);
                }
            }
            DOLPHIN => {
                if !self.e.water.eyes {
                    self.e.air = 4800;
                }
                if self.e.in_water() || self.e.in_rain(self.w) {
                    self.more().wet = 2400;
                } else {
                    self.more().wet -= 1;
                    if self.more().wet <= 0 {
                        self.e.hurt(self.w, Harm::plain(damage::DRY_OUT), 1.0);
                    }
                    if self.e.on_ground {
                        let mut r = || ((self.e.rng.next_float() * 2.0 - 1.0) * 0.2) as f64;
                        let (x, z) = (r(), r());
                        self.e.vel = add(self.e.vel, [x, 0.5, z]);
                        self.e.yaw = self.e.rng.next_float() * 360.0;
                        self.e.on_ground = false;
                    }
                }
            }
            FOX => return self.tick_fox(),
            CREAKING => return self.tick_creaking(),
            _ => {}
        }
        false
    }

    fn tick_bee(&mut self) {
        let now = self.w.env.game_time;
        // `updatePersistentAnger`: whoever it goes for, it stays angry at.
        if let Some(t) = self.e.m().target
            && let Some(u) = self.w.entities.get(t).map(|t| t.uuid)
            && self.e.m().hates != Some(u)
            && !self.e.has_bit(bit::STUNG)
        {
            let until = now + 400 + self.e.rng.next_int_bounded(381) as i64;
            let m = self.e.m();
            (m.hates, m.anger) = (Some(u), until);
        }
        if self.e.m().anger <= now && self.e.m().hates.take().is_some() {
            self.e.m().target = None;
        }
        self.e.m().clock = (self.e.m().clock - 1).max(0);
        let (nectar, stung, wet) = (self.e.has_bit(bit::NECTAR), self.e.has_bit(bit::STUNG), self.e.in_water());
        let s = self.more();
        s.cool = (s.cool - 1).max(0);
        s.hive_cool = (s.hive_cool - 1).max(0);
        s.wet = if wet { s.wet + 1 } else { 0 };
        s.tired += !nectar as i32;
        s.since_sting += stung as i32;
        let (drowns, age) = (s.wet > 20, s.since_sting);
        if drowns {
            self.e.hurt(self.w, Harm::plain(damage::DROWN), 1.0);
        }
        if stung && age % 5 == 0 && self.e.rng.next_int_bounded((1200 - age).clamp(1, 1200)) == 0 {
            self.e.hurt(self.w, Harm::plain(damage::GENERIC), f32::MAX);
        }
        if self.e.ticks % 20 == 0 {
            if self.e.m().home.is_some() && self.hive().is_none() {
                self.drop_hive();
            }
            if let Some(f) = self.e.m().flower
                && self.w.loaded(f)
                && !attracts_bees(self.w.get(f))
            {
                self.drop_flower();
            }
        }
        let t = self.e.m().target;
        let rolls = t.is_some_and(|t| self.far(t) < 4.0) && self.angry() && !stung;
        self.e.m().mark(bit::ANGRY, false);
        self.more().flags = if rolls { 2 } else { 0 };
    }

    fn tick_puffer(&mut self) {
        let size = self.e.m().look;
        let s = self.more();
        let mut new = size;
        if s.count > 0 {
            if size == 0 {
                new = 1;
            } else if s.count > 40 && size == 1 {
                new = 2;
            }
            s.count += 1;
        } else if size != 0 {
            if s.calm > 60 && size == 2 {
                new = 1;
            } else if s.calm > 100 && size == 1 {
                new = 0;
            }
            s.calm += 1;
        }
        if new != size {
            self.noise(if new > size { sound::ENTITY_PUFFER_FISH_BLOW_UP } else { sound::ENTITY_PUFFER_FISH_BLOW_OUT });
            self.e.m().look = new;
            self.e.resize();
        }
        if new == 0 {
            return;
        }
        let id = self.e.id;
        for t in self.w.entities.find(&grow(self.e.aabb(), 0.3), |t| t.id != id && scary(t) && !self.w.spares(self.e, t)) {
            let by = Harm::from(damage::MOB_ATTACK, self.e);
            let hit = self.w.with_entity(t, |w, t| {
                let hit = w.lending(self.e, |w| t.hurt(w, by, 1.0 + new as f32));
                if hit {
                    crate::rare::because("attack", || t.add_effect(w, effect::POISON, 60 * new, 0));
                }
                hit
            });
            if hit == Some(true) {
                self.noise(sound::ENTITY_PUFFER_FISH_STING);
            }
        }
    }

    fn tick_fox(&mut self) -> bool {
        let busy = self.target().is_some();
        if (self.e.in_water() || busy || self.w.env.thundering) && self.more().flags & fox::SLEEPING != 0 {
            self.more().flags &= !fox::SLEEPING;
        }
        if !busy {
            self.more().flags &= !(fox::CROUCHING | fox::INTERESTED);
        }
        let held = self.e.gear(Gear::Hand).clone();
        let s = self.more();
        s.count += 1;
        let (n, flags) = (s.count, s.flags);
        if flags & fox::CROUCHING == 0 && busy {
            s.count = 0;
        }
        if flags & fox::FACEPLANTED != 0 {
            if self.w.random(100) < 20 {
                let p = self.e.block();
                let s = self.w.get(p);
                self.e.shatter(self.w, p, s);
            }
            if n > 40 {
                self.more().flags &= !fox::FACEPLANTED;
            }
            return true;
        }
        if !held.is_empty() && held.info().food.is_some() && !busy && self.e.on_ground && flags & fox::SLEEPING == 0 {
            if n > 600 {
                if let Some(h) = self.e.gear_mut(Gear::Hand) {
                    h.shrink(1);
                }
                self.more().count = 0;
            } else if n > 560 && self.e.rng.next_float() < 0.1 {
                self.noise(sound::ENTITY_FOX_EAT);
                self.e.event(self.w, 45);
            }
        }
        false
    }

    fn tick_creaking(&mut self) -> bool {
        let id = self.e.uuid;
        if let Some(h) = self.e.m().home {
            // Lives only as long as its heart.
            if !crate::blocks::heart::guards(self.w, h, id) && self.w.loaded(h) {
                self.more().torn = true;
                if let Some(l) = &mut self.e.living {
                    l.health = 0.0;
                }
                return true;
            }
        }
        let (woken, still, any) = self.onlookers();
        let s = self.more();
        s.flash = (s.flash - 1).max(0);
        let (was_active, was_frozen) = (s.active, s.frozen);
        s.frozen = still;
        if woken.is_some() {
            s.active = true;
        } else if !any {
            s.active = false;
        }
        let active = s.active;
        if active != was_active {
            self.noise(if active { sound::ENTITY_CREAKING_ACTIVATE } else { sound::ENTITY_CREAKING_DEACTIVATE });
            self.w.notice_at(game_event::ENTITY_ACTION, self.e.pos, self.e, None);
            self.e.m().target = woken;
        }
        if still != was_frozen {
            self.noise(if still { sound::ENTITY_CREAKING_FREEZE } else { sound::ENTITY_CREAKING_UNFREEZE });
            self.w.notice_at(game_event::ENTITY_ACTION, self.e.pos, self.e, None);
            if still {
                self.c.halt();
                self.e.vel = [0.0, self.e.vel[1].min(0.0), 0.0];
            }
        }
        // Whoever hides or may not be attacked any more is left alone.
        if active
            && (self.e.ticks + self.e.id) % 20 == 0
            && let Some(t) = self.target()
            && !self.w.entities.get(t).is_some_and(|p| {
                p.player().is_some() && dist2(p.pos, self.e.pos) < 1024.0 && may_attack(self.w, self.e, p) && self.c.sees(self.w, self.e, t)
            })
        {
            self.e.m().target = None;
        }
        if active && self.target().is_none() {
            let e = &*self.e;
            let c = &mut *self.c;
            let w = &*self.w;
            let t = nearest(w, e, &Who::Player, [0.0; 3], |p| dist2(p.pos, e.pos) < 1024.0 && may_attack(w, e, p) && c.sees(w, e, p.id));
            self.e.m().target = t;
        }
        if still && let Some(l) = &mut self.e.living {
            (l.speed, l.input) = (0.0, [0.0; 3]);
        }
        still
    }
}

/// Whether a player stands with the head inside of this creaking.
pub fn traps(e: &mut Entity, w: &World) -> bool {
    let b = e.aabb();
    let inside = w.entities.players.iter().filter_map(|p| w.entities.get(*p)).any(|p| {
        let y = p.eyes();
        !p.is_spectator() && (0..3).all(|i| (b[i]..b[i + 3]).contains(&y[i]))
    });
    let s = e.m().more.get_or_insert_default();
    s.stuck = if inside { s.stuck + 1 } else { 0 };
    s.stuck > 4
}

fn ripe_carrots(w: &World, p: BlockPos) -> bool {
    let s = w.get(p.rel(Dir::Up));
    w.get(p).tag(T::SupportsCrops) && s.is(block::CARROTS) && s.val(Prop::Age) == 7
}

/// Whom puffer fish are afraid of.
fn scary(t: &Entity) -> bool {
    !t.is_dead()
        && match t.player() {
            Some(p) => !p.mode.invulnerable(),
            None => t.info().is_living() && !t.tag(EntityTag::NotScaryForPufferfish),
        }
}

pub fn has_habits(kind: u16) -> bool {
    use entity::*;
    matches!(kind, BEE | TURTLE | COD | SALMON | TROPICAL_FISH | PUFFERFISH | RABBIT | DOLPHIN | FOX | CREAKING)
}

pub(super) fn tick(t: &mut Turn) -> bool {
    has_habits(t.e.kind) && t.more_tick()
}

/// Silverfish call their friends when they are hurt. Creakings only shake.
/// Returns whether the blow does nothing else.
pub fn hit(e: &mut Entity, w: &mut World, by: &Harm) -> Option<bool> {
    match e.kind {
        entity::SILVERFISH => {
            let s = e.m().more.get_or_insert_default();
            if s.count == 0 && by.by.is_some() {
                s.count = half(20);
            }
            None
        }
        entity::PANDA => {
            super::habits::hurt(e);
            None
        }
        entity::FOX => {
            e.m().more.get_or_insert_default().flags &= !fox::SLEEPING;
            None
        }
        entity::CREAKING => {
            let home = e.m().home?;
            if data().damage_tag(vs_data::ids::DamageTag::BypassesInvulnerability, by.kind) {
                return None;
            }
            if e.m().more.get_or_insert_default().flash > 0 || by.by.is_none() && by.direct.is_none() {
                return Some(false);
            }
            e.m().more.get_or_insert_default().flash = 8;
            e.event(w, 66);
            w.notice_at(game_event::ENTITY_ACTION, e.pos, e, None);
            e.sound(w, sound::ENTITY_CREAKING_SWAY, 1.0, 1.0);
            if by.by.and_then(|b| w.entities.get(b)).is_some_and(|b| b.player().is_some()) || by.by.is_some() {
                crate::blocks::heart::hurt(w, home, e);
            }
            Some(true)
        }
        _ => None,
    }
}
