//! Bee nests and hives.

use crate::block_entity::Data;
use crate::entity::physics::Mover3;
use crate::entity::{Entity, mob};
use crate::geo::{V3, dist2, inflate, overlap, shifted};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::rare::{self, Rare};
use crate::world::World;
use vs_data::State;
use vs_data::ids::{BlockTag, Prop, entity, game_event, sound};
use vs_math::random::RandomSource;
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Writer};

#[derive(Clone, Debug, Default)]
pub struct Hive {
    pub bees: Vec<Stay>,
    pub flower: Option<BlockPos>,
    /// How many fit in, if a plugin has a say.
    pub most: Option<usize>,
}

/// A bee inside a hive. Keeping only what sets bees apart costs far less than an entity.
#[derive(Clone, Debug, Default)]
pub struct Stay {
    age: i32,
    health: f32,
    nectar: bool,
    stung: bool,
    name: Option<Nbt>,
    inside: i32,
    least: i32,
}

/// Why bees leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Delivered,
    Released,
    Emergency,
}

impl Stay {
    fn nbt(&self) -> Compound {
        let mut c = Compound::new()
            .with("id", "minecraft:bee")
            .with("Age", self.age)
            .with("Health", self.health)
            .with("HasNectar", self.nectar)
            .with("HasStung", self.stung);
        if let Some(n) = &self.name {
            c.set("CustomName", n.clone());
        }
        c
    }

    /// With how long it has been and has to be inside.
    pub fn whole(&self) -> Compound {
        Compound::new().with("entity_data", self.nbt()).with("ticks_in_hive", self.inside).with("min_ticks_in_hive", self.least)
    }

    fn read(c: &Compound, inside: i32, least: i32) -> Self {
        Self {
            age: c.int("Age").unwrap_or(0) as i32,
            health: c.float("Health").unwrap_or(10.0) as f32,
            nectar: c.int("HasNectar") == Some(1),
            stung: c.int("HasStung") == Some(1),
            name: c.get("CustomName").cloned(),
            inside,
            least,
        }
    }
}

impl Hive {
    /// The `bees` component.
    pub fn component(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.varint(self.bees.len() as i32);
        for b in &self.bees {
            w.varint(entity::BEE as i32);
            Nbt::from(b.nbt()).write(&mut w);
            w.varint(b.inside).varint(b.least);
        }
        w.0
    }

    pub fn from_component(raw: &[u8]) -> Self {
        let mut r = Reader::new(raw);
        let n = r.count(64).unwrap_or(0);
        let mut one = || {
            r.varint().ok()?;
            let c = Nbt::read(&mut r).ok()??;
            Some(Stay::read(c.as_compound()?, r.varint().ok()?, r.varint().ok()?))
        };
        Self { bees: (0..n.min(3)).map_while(|_| one()).collect(), flower: None, most: None }
    }
}

fn hive_of(w: &mut World, p: BlockPos) -> Option<&mut Hive> {
    match &mut w.block_entity(p)?.data {
        Data::Hive(h) => Some(h),
        _ => None,
    }
}

/// How many bees are at home.
pub fn count(w: &World, p: BlockPos) -> i32 {
    match w.block_data(p) {
        Some(Data::Hive(h)) => h.bees.len() as i32,
        _ => 0,
    }
}

pub fn is_empty(w: &World, p: BlockPos) -> bool {
    !matches!(w.block_data(p), Some(Data::Hive(h)) if !h.bees.is_empty())
}

pub fn is_full(w: &World, p: BlockPos) -> bool {
    matches!(w.block_data(p), Some(Data::Hive(h)) if h.bees.len() >= h.most.unwrap_or(3))
}

/// A bee that has been in its nest since the world was made.
pub fn add(w: &mut World, p: BlockPos, inside: i32) {
    if let Some(h) = hive_of(w, p)
        && h.bees.len() < h.most.unwrap_or(3)
    {
        h.bees.push(Stay { age: 0, health: 10.0, nectar: false, stung: false, name: None, inside, least: 600 });
    }
}

/// `addOccupant`. The bee leaves the world.
pub fn enter(e: &mut Entity, w: &mut World, p: BlockPos) {
    if is_full(w, p) || hive_of(w, p).is_none() {
        return;
    }
    if !w.rare_ok(Some(&mut *e), Rare::Enter, |w, e| vs_plugin::kit::Event { block: rare::at(w, p).block, ..e.map_or_else(rare::some, rare::about) }) {
        return;
    }
    let nectar = e.has_bit(mob::bit::NECTAR);
    let stay = Stay {
        age: e.m().age,
        health: e.living.as_ref().map_or(10.0, |l| l.health),
        nectar,
        stung: e.has_bit(mob::bit::STUNG),
        name: e.name.clone(),
        inside: 0,
        least: if nectar { 2400 } else { 600 },
    };
    let flower = e.m().flower;
    let known = hive_of(w, p).is_some_and(|h| h.flower.is_some());
    let replace = flower.is_some() && (!known || w.rng.next_bool());
    if let Some(h) = hive_of(w, p) {
        h.bees.push(stay);
        if replace {
            h.flower = flower;
        }
    }
    w.sound_at(None, p.corner(), sound::BLOCK_BEEHIVE_ENTER, crate::update::Source::Blocks, 1.0, 1.0);
    w.notice(game_event::BLOCK_CHANGE, p);
    e.removed = true;
    w.block_entity_changed(p);
}

/// Bees stay at home at night and in the rain.
pub fn stay_home(w: &World) -> bool {
    w.env.raining || w.env.dimension.kind() == vs_data::Dimension::Overworld && !w.env.monsters_burn()
}

/// `releaseOccupant`. Returns the bee's id if it got out.
fn release(w: &mut World, p: BlockPos, s: State, b: &Stay, flower: Option<BlockPos>, why: Why) -> Option<i32> {
    if stay_home(w) && why != Why::Emergency {
        return None;
    }
    let d = Dir::from_id(s.val(Prop::Facing));
    let front = p.rel(d);
    let mut parts = Vec::new();
    w.solid_parts(w.get(front), front, Mover3::NOBODY, &mut parts);
    let blocked = !parts.is_empty();
    if blocked && why != Why::Emergency {
        return None;
    }
    let mut e = mob::make(w, entity::BEE, p.center(), 0.0);
    let m = e.m();
    m.age = if b.age < 0 { (b.age + b.inside).min(0) } else { (b.age - b.inside).max(0) };
    m.mark(mob::bit::NECTAR, b.nectar);
    m.mark(mob::bit::STUNG, b.stung);
    m.home = Some(p);
    if flower.is_some() && w.rng.next_float() < 0.9 {
        m.flower = flower;
    }
    if why == Why::Delivered {
        m.mark(mob::bit::NECTAR, false);
        let now = w.get(p);
        let level = now.get(Prop::HoneyLevel).unwrap_or(5);
        if level < 5 {
            let more = if w.random(100) == 0 { 2 } else { 1 };
            w.set_all(p, now.with(Prop::HoneyLevel, (level + more).min(5)));
        }
    }
    e.name = b.name.clone();
    if let Some(l) = &mut e.living {
        l.health = b.health;
    }
    e.resize();
    let far = if blocked { 0.0 } else { 0.55 + (e.width / 2.0) as f64 };
    let (dx, _, dz) = d.offset();
    e.pos = [p.x as f64 + 0.5 + far * dx as f64, p.y as f64 + 0.5 - (e.height / 2.0) as f64, p.z as f64 + 0.5 + far * dz as f64];
    e.old = e.pos;
    w.sound(None, p, sound::BLOCK_BEEHIVE_EXIT, 1.0, 1.0);
    w.notice(game_event::BLOCK_CHANGE, p);
    e.why = "beehive";
    Some(w.add_entity(e))
}

pub fn tick(w: &mut World, p: BlockPos) {
    let Some(h) = hive_of(w, p) else { return };
    if h.bees.is_empty() {
        return;
    }
    let flower = h.flower;
    let mut ready = false;
    for b in &mut h.bees {
        ready |= b.inside > b.least;
        b.inside += 1;
    }
    if ready {
        let s = w.get(p);
        let mut bees = hive_of(w, p).map(|h| std::mem::take(&mut h.bees)).unwrap_or_default();
        let before = bees.len();
        bees.retain(|b| {
            let why = if b.nectar { Why::Delivered } else { Why::Released };
            b.inside <= b.least + 1 || release(w, p, s, b, flower, why).is_none()
        });
        let changed = bees.len() != before;
        if let Some(h) = hive_of(w, p) {
            h.bees = bees;
        }
        if changed {
            w.block_entity_changed(p);
        }
    }
    if !is_empty(w, p) && w.rng.next_double() < 0.005 {
        let c = p.center();
        w.sound_at(None, [c[0], p.y as f64, c[2]], sound::BLOCK_BEEHIVE_WORK, crate::update::Source::Blocks, 1.0, 1.0);
    }
}

/// `emptyAllLivingFromHive`. `by` is a player, who is not in the world while clicking.
pub fn empty(w: &mut World, s: State, p: BlockPos, by: Option<(i32, V3)>, why: Why) {
    let Some(h) = hive_of(w, p) else { return };
    let (bees, flower) = (std::mem::take(&mut h.bees), h.flower);
    if bees.is_empty() {
        return;
    }
    let mut out = Vec::new();
    let mut left = Vec::new();
    for b in bees {
        match release(w, p, s, &b, flower, why) {
            Some(id) => out.push(id),
            None => left.push(b),
        }
    }
    if let Some(h) = hive_of(w, p) {
        h.bees = left;
    }
    if out.is_empty() {
        return;
    }
    w.block_entity_changed(p);
    let Some((id, at)) = by else { return };
    let calm = smoky(w, p);
    for b in out {
        if let Some(b) = w.entities.get_mut(b)
            && dist2(at, b.pos) <= 16.0
        {
            if calm { b.m().clock = 400 } else { provoke(b.m(), id) }
        }
    }
}

fn provoke(m: &mut mob::Mob, by: i32) {
    m.target = Some(by);
}

/// `isSmokeyPos`: a campfire below keeps bees calm.
pub fn smoky(w: &World, p: BlockPos) -> bool {
    let burns = |s: State| s.tag(BlockTag::Campfires) && s.on(Prop::Lit);
    for n in 1..=5 {
        let q = p.rel_n(Dir::Down, n);
        let s = w.get(q);
        if burns(s) {
            return true;
        }
        if s.collision().iter().any(|b| overlap(b, &[0.375, 0.0, 0.375, 0.625, 1.0, 0.625])) {
            return burns(w.get(q.rel(Dir::Down)));
        }
    }
    false
}

/// `angerNearbyBees`. `who` is a player who is not in the world right now.
pub fn anger(w: &mut World, p: BlockPos, who: Option<(i32, V3)>) {
    let area = inflate(shifted([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], p.corner()), [8.0, 6.0, 8.0]);
    let bees = w.entities.find(&area, |o| o.kind == entity::BEE);
    if bees.is_empty() {
        return;
    }
    let mut players = w.entities.find(&area, |o| o.player().is_some());
    players.extend(who.map(|w| w.0));
    if players.is_empty() {
        return;
    }
    for b in bees {
        if w.entities.get(b).and_then(mob::of).is_some_and(|m| m.target.is_none()) {
            let by = players[w.random(players.len() as i32) as usize];
            if let Some(m) = w.entities.get_mut(b).and_then(mob::of_mut) {
                provoke(m, by);
            }
        }
    }
}

/// A player took honey.
pub fn harvested(w: &mut World, s: State, p: BlockPos, who: (i32, V3)) {
    let calm = smoky(w, p);
    if !calm && !is_empty(w, p) {
        anger(w, p, Some(who));
    }
    let s = s.with(Prop::HoneyLevel, 0);
    w.set_all(p, s);
    if !calm {
        empty(w, s, p, Some(who), Why::Emergency);
    }
}

/// A dispenser took honey.
pub fn drained(w: &mut World, s: State, p: BlockPos) {
    let s = s.with(Prop::HoneyLevel, 0);
    w.set_all(p, s);
    empty(w, s, p, None, Why::Released);
}

crate::saved!(Hive { bees, flower });
crate::saved!(Stay { age, health, nectar, stung, name, inside, least });
