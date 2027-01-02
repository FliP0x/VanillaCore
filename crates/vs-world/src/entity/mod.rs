//! Everything in the world that is not a block.

pub mod ai;
pub mod bolt;
pub mod born;
pub mod display;
pub mod eye;
pub mod falling;
pub mod fangs;
pub mod inside;
pub mod item;
pub mod lead;
pub mod living;
pub mod mob;
pub mod path;
mod steps;
pub mod physics;
pub mod shot;
pub mod tnt;
pub mod track;
mod parting;
mod tread;
mod voice;
pub mod trade;
mod dismount;
pub mod vehicle;
pub mod whim;
pub mod xp;

use vs_plugin::kit::Event;
use crate::rare::{self, Rare};
use crate::geo::{Aabb, V3, overlap};
use crate::item::Stack;
use crate::player::Player;
use crate::pos::{BlockPos, ChunkPos, block_at};
use crate::islands::Ids;
use crate::world::World;
use rustc_hash::FxHashMap;
use std::sync::Arc;
use vs_data::ids::{EntityTag, entity};
use vs_data::{EntityInfo, State, data};
use vs_math::random::{LegacyRandom, RandomSource};
use vs_net::nbt::Nbt;

/// Values of `Entity.pose`, numbered as clients know them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Pose {
    Standing,
    FallFlying,
    Sleeping,
    Swimming,
    SpinAttack,
    Crouching,
    LongJumping,
    Dying,
    Croaking,
    UsingTongue,
    Sitting,
    Roaring,
    Sniffing,
    Emerging,
    Digging,
    Sliding,
    Shooting,
    Inhaling,
}

/// How deep an entity is in one fluid.
#[derive(Clone, Copy, Debug, Default)]
pub struct Depth {
    pub height: f64,
    pub eyes: bool,
}

pub struct Entity {
    pub id: i32,
    pub uuid: u128,
    pub kind: u16,
    pub body: Body,
    /// Health and the like, for everything alive.
    pub living: Option<Box<living::Living>>,

    pub pos: V3,
    /// Position at the start of the tick.
    pub old: V3,
    pub vel: V3,
    pub yaw: f32,
    pub pitch: f32,
    pub head: f32,
    pub width: f32,
    pub height: f32,
    pub eye: f32,
    pub pose: Pose,

    pub on_ground: bool,
    pub hit_wall: bool,
    pub hit_y: bool,
    pub landed: bool,
    /// The block that carries the entity.
    pub support: Option<BlockPos>,
    pub unsupported: bool,
    pub fall: f64,
    /// Slowed down for the next move, by cobwebs and the like.
    pub stuck: V3,
    pub no_physics: bool,
    /// Moves since the effects of blocks were last applied: from, to, and what was intended.
    pub moves: Vec<(V3, V3, Option<V3>)>,
    pub last_moves: Vec<(V3, V3, Option<V3>)>,
    pub walked: f32,
    flown: f32,
    next_flap: f32,
    chimed: i32,
    pub next_step: f32,
    piston: (i64, V3),

    pub water: Depth,
    pub lava: Depth,
    pub was_in_water: bool,
    /// Passed through water since the last look at the fluids.
    pub touched_water: bool,
    /// Ticks until going out makes a sound again.
    pub quiet_fire: i32,
    pub in_powder_snow: bool,
    pub was_in_powder_snow: bool,

    pub ticks: i32,
    pub first_tick: bool,
    pub fire: i32,
    pub frozen: i32,
    /// Nothing hurts it before it is this old.
    pub safe_until: i32,
    pub air: i32,
    pub flags: Flags,
    pub name: Option<Nbt>,
    /// Marks from `/tag`.
    pub tags: Vec<String>,
    /// What plugins made for Paper keep for it.
    pub kept: Option<Box<vs_net::nbt::Compound>>,
    /// What plugins want otherwise about it.
    pub whim: Option<Box<whim::Whim>>,
    /// Why it came into the world, in the words of Paper; empty until it has.
    pub why: &'static str,
    pub lead: Option<Box<lead::Lead>>,
    pub vehicle: Option<i32>,
    pub riders: Vec<i32>,
    pub boarding: i32,
    pub removed: bool,
    /// The portal it stands in.
    pub passage: Option<crate::travel::Passage>,
    /// Ticks until portals work again.
    pub portal_wait: i32,
    /// On the way to another dimension: here in name only.
    pub away: bool,
    pub rng: LegacyRandom,

    /// Position or speed changed in a way clients cannot guess.
    pub needs_sync: bool,
    pub sync_pos: bool,
    pub sync_vel: bool,
    /// Ids of the players who see this entity.
    pub seen_by: Vec<i32>,
    pub sent: track::Sent,
    section: (i32, i32, i32),
    /// Set while an item lies still.
    rest: Option<item::Rest>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Flags {
    pub sneaking: bool,
    pub sprinting: bool,
    pub swimming: bool,
    pub invisible: bool,
    pub glowing: bool,
    pub gliding: bool,
    pub silent: bool,
    pub no_gravity: bool,
    /// Neither pushes nor is pushed, because a plugin wants it so.
    pub apart: bool,
    pub invulnerable: bool,
    pub name_shown: bool,
}

pub enum Body {
    /// Nothing beyond the common part.
    Plain,
    Item(item::Item),
    Falling(falling::Falling),
    Tnt(tnt::Tnt),
    Xp(xp::Orb),
    Player(Box<Player>),
    Mob(Box<mob::Mob>),
    Shot(Box<shot::Shot>),
    Vehicle(Box<vehicle::Vehicle>),
    Cloud(Box<shot::Cloud>),
    Bolt(bolt::Bolt),
    Eye(eye::Eye),
    Fangs(fangs::Fangs),
    /// Something hovering over players of an ominous trial.
    Drop(crate::blocks::trial::Drop),
    /// A sample above a shop, or a grave.
    Show(Box<crate::float::Show>),
    /// One that a command or a plugin put there.
    Display(Box<display::Display>),
    /// An invisible box that notices clicks.
    Touch(Box<display::Touch>),
}

impl Entity {
    /// An entity that is not in the world yet. It gets its id when it is added.
    pub fn new(w: &mut World, kind: u16, pos: V3, body: Body) -> Self {
        let mut rng = LegacyRandom::new(w.entities.seed());
        let info = &data().entities[kind as usize];
        let uuid = (rng.next_long() as u64 as u128) << 64 | rng.next_long() as u64 as u128;
        Self {
            id: 0,
            uuid: uuid & !(0xF << 76) & !(0x3 << 62) | 0x4 << 76 | 0x2 << 62,
            kind,
            body,
            living: info.is_living().then(|| Box::new(living::Living::new(kind))),
            pos,
            old: pos,
            vel: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            head: 0.0,
            width: info.width,
            height: info.height,
            eye: info.eye,
            pose: Pose::Standing,
            on_ground: false,
            hit_wall: false,
            hit_y: false,
            landed: false,
            support: None,
            unsupported: false,
            fall: 0.0,
            stuck: [0.0; 3],
            no_physics: false,
            moves: Vec::new(),
            last_moves: Vec::new(),
            walked: 0.0,
            next_step: 1.0,
            flown: 0.0,
            next_flap: 1.0,
            chimed: -20,
            piston: (0, [0.0; 3]),
            water: Depth::default(),
            lava: Depth::default(),
            was_in_water: false,
            touched_water: false,
            quiet_fire: 0,
            in_powder_snow: false,
            was_in_powder_snow: false,
            ticks: 0,
            first_tick: true,
            fire: 0,
            frozen: 0,
            safe_until: 0,
            air: match kind {
                vs_data::ids::entity::DOLPHIN => 4800,
                vs_data::ids::entity::AXOLOTL => 6000,
                _ => 300,
            },
            flags: Flags::default(),
            name: None,
            tags: Vec::new(),
            kept: None,
            whim: None,
            why: "",
            lead: None,
            vehicle: None,
            riders: Vec::new(),
            boarding: 0,
            removed: false,
            passage: None,
            portal_wait: 0,
            away: false,
            rng,
            needs_sync: false,
            sync_pos: false,
            sync_vel: false,
            seen_by: Vec::new(),
            sent: track::Sent::default(),
            section: (0, 0, 0),
            rest: None,
        }
    }

    #[inline]
    pub fn info(&self) -> &'static EntityInfo {
        &data().entities[self.kind as usize]
    }

    #[inline]
    pub fn tag(&self, t: EntityTag) -> bool {
        data().entity_tag(t, self.kind)
    }

    #[inline]
    pub fn aabb(&self) -> Aabb {
        self.aabb_at(self.pos)
    }

    #[inline]
    pub fn aabb_at(&self, p: V3) -> Aabb {
        if let Body::Vehicle(v) = &self.body
            && let Some(h) = v.half()
        {
            return [p[0] - h[0], p[1] - h[1], p[2] - h[2], p[0] + h[0], p[1] + h[1], p[2] + h[2]];
        }
        if self.kind == entity::SHULKER
            && let Body::Mob(m) = &self.body
        {
            return ai::shulker::bounds(self, m, p);
        }
        let (w, h) = ((self.width / 2.0) as f64, self.height as f64);
        [p[0] - w, p[1], p[2] - w, p[0] + w, p[1] + h, p[2] + w]
    }

    #[inline]
    pub fn block(&self) -> BlockPos {
        block_at(self.pos)
    }

    #[inline]
    pub fn chunk(&self) -> ChunkPos {
        ChunkPos::new((self.pos[0].floor() as i32) >> 4, (self.pos[2].floor() as i32) >> 4)
    }

    pub fn eyes(&self) -> V3 {
        [self.pos[0], self.pos[1] + self.eye as f64, self.pos[2]]
    }

    pub fn look(&self) -> V3 {
        look_vector(self.yaw, self.pitch)
    }

    /// `isInvulnerable`, for good or for a while.
    #[inline]
    pub fn untouchable(&self) -> bool {
        self.flags.invulnerable || self.safe_until > self.ticks
    }

    #[inline]
    pub fn in_water(&self) -> bool {
        self.water.height > 0.0
    }

    #[inline]
    pub fn in_lava(&self) -> bool {
        self.lava.height > 0.0
    }

    #[inline]
    pub fn alive(&self) -> bool {
        !self.removed
    }

    pub fn fire_immune(&self) -> bool {
        self.info().fire_immune
    }

    pub fn player(&self) -> Option<&Player> {
        match &self.body {
            Body::Player(p) => Some(p),
            _ => None,
        }
    }

    pub fn player_mut(&mut self) -> Option<&mut Player> {
        match &mut self.body {
            Body::Player(p) => Some(p),
            _ => None,
        }
    }

    /// A player who lies dead or watches the credits: online, but in no world for the moment.
    pub fn has_left(&self) -> bool {
        self.away && self.player().is_some_and(|p| p.credits || self.is_dead())
    }

    pub fn is_spectator(&self) -> bool {
        self.player().is_some_and(|p| p.mode == crate::player::Mode::Spectator)
    }

    /// `Entity.push`: adds to the speed and tells clients soon.
    pub fn push(&mut self, by: V3) {
        if by.iter().all(|c| c.is_finite()) {
            self.vel = crate::geo::add(self.vel, by);
            self.needs_sync = true;
        }
    }

    /// Between -1 and 1, more often near 0.
    pub fn spread(&mut self) -> f32 {
        self.rng.next_float() - self.rng.next_float()
    }

    /// `BLOCKS_BUILDING`: whether blocks cannot be placed where the entity stands.
    pub(crate) fn blocks_building(&self) -> bool {
        let living = self.info().is_living();
        let solid = matches!(self.kind, entity::TNT | entity::FALLING_BLOCK | entity::END_CRYSTAL);
        !self.removed && !self.is_spectator() && !self.is_marker() && (living || solid || self.is_vehicle_kind())
    }

    pub fn is_vehicle_kind(&self) -> bool {
        let n = &self.info().name;
        n.contains("minecart") || self.is_boat()
    }

    pub fn is_boat(&self) -> bool {
        self.info().name.ends_with("boat") || self.info().name.ends_with("raft")
    }
}

/// `Entity.calculateViewVector`.
pub fn look_vector(yaw: f32, pitch: f32) -> V3 {
    const RAD: f32 = std::f32::consts::PI / 180.0;
    let (x, y) = (pitch * RAD, -yaw * RAD);
    let (cos_y, sin_y) = (vs_math::mth::cos(y as f64), vs_math::mth::sin(y as f64));
    let (cos_x, sin_x) = (vs_math::mth::cos(x as f64), vs_math::mth::sin(x as f64));
    [(sin_y * cos_x) as f64, -sin_x as f64, (cos_y * cos_x) as f64]
}

/// Owns all entities. While one of them ticks it is taken out, so it can change the world and others freely.
type Sections = FxHashMap<(i32, i32, i32), Vec<i32>>;

pub struct Entities {
    slots: Vec<Option<Box<Entity>>>,
    ids: FxHashMap<i32, u32>,
    free: Vec<u32>,
    /// Ids in ticking order. Ids of removed entities stay until the next clean-up.
    order: Vec<i32>,
    sections: Sections,
    /// Those that others cannot walk through, in the same order. Rare, but everything that moves asks for them.
    solid: Sections,
    pub players: Vec<i32>,
    /// Ender dragons, which are hit by their parts.
    pub dragons: Vec<i32>,
    /// Ender pearls, which keep chunks awake.
    pub pearls: Vec<i32>,
    uuids: FxHashMap<u128, i32>,
    /// Unused ids that belong to this island, without the end.
    own_ids: (i32, i32),
    /// Whose tick it is.
    at_work: i32,
    ids_left: Arc<Ids>,
    seeds: LegacyRandom,
}

impl Entities {
    pub fn new(seed: i64) -> Self {
        Self {
            slots: Vec::new(),
            ids: FxHashMap::default(),
            free: Vec::new(),
            order: Vec::new(),
            sections: Default::default(),
            solid: Default::default(),
            players: Vec::new(),
            dragons: Vec::new(),
            pearls: Vec::new(),
            uuids: FxHashMap::default(),
            own_ids: (0, 0),
            at_work: 0,
            ids_left: Default::default(),
            seeds: LegacyRandom::new(seed),
        }
    }

    /// Random numbers that Mojang takes from a generator nobody can predict.
    pub fn dice(&mut self) -> &mut LegacyRandom {
        &mut self.seeds
    }

    /// What was added last.
    pub fn newest(&self) -> Option<i32> {
        self.order.last().copied()
    }

    /// Who is being worked on under this number.
    pub fn away(&self, id: i32) -> Option<u128> {
        self.uuids.iter().find(|u| *u.1 == id).map(|u| *u.0)
    }

    pub fn by_uuid(&self, u: u128) -> Option<i32> {
        // Not while it is being worked on.
        self.uuids.get(&u).copied().filter(|id| self.get(*id).is_some())
    }

    /// Everything in a chunk, in ticking order.
    pub fn in_chunk(&self, c: crate::pos::ChunkPos) -> Vec<i32> {
        let low = section_of([0.0, crate::pos::MIN_Y as f64 - 64.0, 0.0]).1;
        let high = section_of([0.0, crate::pos::MAX_Y as f64 + 256.0, 0.0]).1;
        let mut out: Vec<i32> = (low..=high).filter_map(|y| self.sections.get(&(c.x, y, c.z))).flatten().copied().collect();
        out.sort_unstable();
        out
    }

    fn seed(&mut self) -> i64 {
        self.seeds.next_long()
    }

    #[inline]
    pub fn has(&self, id: i32) -> bool {
        self.ids.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn ids(&self) -> Vec<i32> {
        self.order.iter().copied().filter(|id| self.ids.contains_key(id)).collect()
    }

    /// Several at once, in the order of the numbers, none of which may come twice.
    pub(crate) fn many_mut(&mut self, ids: &[i32]) -> Vec<&mut Entity> {
        let mut all: Vec<Option<&mut Entity>> = self.slots.iter_mut().map(|e| e.as_deref_mut()).collect();
        ids.iter().filter_map(|id| all[*self.ids.get(id)? as usize].take()).collect()
    }

    /// Everything, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = &Entity> {
        self.slots.iter().flatten().map(|e| &**e)
    }

    #[inline]
    pub fn get(&self, id: i32) -> Option<&Entity> {
        self.slots[*self.ids.get(&id)? as usize].as_deref()
    }

    #[inline]
    pub fn get_mut(&mut self, id: i32) -> Option<&mut Entity> {
        self.slots[*self.ids.get(&id)? as usize].as_deref_mut()
    }

    pub fn player(&mut self, id: i32) -> Option<&mut Player> {
        self.get_mut(id)?.player_mut()
    }

    pub fn new_id(&mut self) -> i32 {
        if self.own_ids.0 == self.own_ids.1 {
            self.own_ids = self.ids_left.some();
        }
        self.own_ids.0 += 1;
        self.own_ids.0 - 1
    }

    /// The first of `n` ids in a row.
    fn new_ids(&mut self, n: i32) -> i32 {
        while self.own_ids.1 - self.own_ids.0 < n {
            self.own_ids = self.ids_left.some();
        }
        self.own_ids.0 += n;
        self.own_ids.0 - n
    }

    /// The dragon and its part that clients know by this id.
    pub fn dragon_part(&self, id: i32) -> Option<(i32, usize)> {
        self.dragons.iter().find(|d| (**d + 1..=**d + ai::dragon::PARTS).contains(&id)).map(|d| (*d, (id - d - 1) as usize))
    }

    /// Makes sure an island does not need more ids during its tick, when it would depend on others which it gets.
    pub(crate) fn stock_ids(&mut self) {
        if self.own_ids.1 - self.own_ids.0 < 1024 {
            self.ids_left.give_back(self.own_ids);
            self.own_ids = self.ids_left.some();
            while self.own_ids.1 - self.own_ids.0 < 1024 {
                self.own_ids = self.ids_left.some();
            }
        }
    }

    pub(crate) fn share_ids(&mut self, with: &Entities) {
        self.ids_left = with.ids_left.clone();
    }

    /// Takes in all entities of another island, behind its own.
    pub(crate) fn absorb(&mut self, o: Entities) {
        self.ids_left.give_back(o.own_ids);
        self.order.extend(o.order);
        self.players.extend(o.players);
        self.dragons.extend(o.dragons);
        self.pearls.extend(o.pearls);
        self.uuids.extend(o.uuids);
        for (to, from) in [(&mut self.sections, o.sections), (&mut self.solid, o.solid)] {
            for (s, l) in from {
                to.entry(s).or_default().extend(l);
            }
        }
        for e in o.slots.into_iter().flatten() {
            self.store(e);
        }
    }

    /// Hands entities to other islands. `part` 0 stays.
    pub(crate) fn split(&mut self, part: impl Fn(i32) -> usize, to: &mut [Box<World>]) {
        for id in std::mem::take(&mut self.order) {
            let Some(slot) = self.ids.get(&id).copied() else { continue };
            let n = part(id);
            if n == 0 {
                self.order.push(id);
                continue;
            }
            let Some(e) = self.slots[slot as usize].take() else { continue };
            self.ids.remove(&id);
            self.free.push(slot);
            self.uuids.remove(&e.uuid);
            let o = &mut to[n - 1].entities;
            o.order.push(id);
            o.uuids.insert(e.uuid, id);
            o.store(e);
        }
        for id in std::mem::take(&mut self.players) {
            match part(id) {
                0 => self.players.push(id),
                n => to[n - 1].entities.players.push(id),
            }
        }
        for id in std::mem::take(&mut self.dragons) {
            match part(id) {
                0 => self.dragons.push(id),
                n => to[n - 1].entities.dragons.push(id),
            }
        }
        for id in std::mem::take(&mut self.pearls) {
            match part(id) {
                0 => self.pearls.push(id),
                n => to[n - 1].entities.pearls.push(id),
            }
        }
        for (which, own) in [&mut self.sections, &mut self.solid].into_iter().enumerate() {
            own.retain(|s, l| {
                l.retain(|id| match part(*id) {
                    0 => true,
                    n => {
                        let o = &mut to[n - 1].entities;
                        let o = if which == 0 { &mut o.sections } else { &mut o.solid };
                        o.entry(*s).or_default().push(*id);
                        false
                    }
                });
                !l.is_empty()
            });
        }
    }

    fn store(&mut self, e: Box<Entity>) {
        let id = e.id;
        let slot = match self.free.pop() {
            Some(s) => {
                self.slots[s as usize] = Some(e);
                s
            }
            None => {
                self.slots.push(Some(e));
                self.slots.len() as u32 - 1
            }
        };
        self.ids.insert(id, slot);
    }

    /// Drops an old place in the ticking order, before the same id comes back.
    pub fn forget_order(&mut self, id: i32) {
        self.order.retain(|i| *i != id);
    }

    pub fn add(&mut self, mut e: Entity) -> i32 {
        let dragon = e.kind == entity::ENDER_DRAGON;
        if e.id == 0 {
            e.id = if dragon { self.new_ids(1 + ai::dragon::PARTS) } else { self.new_id() };
        }
        let id = e.id;
        e.section = section_of(e.pos);
        self.enter_section(e.section, &e);
        self.order.push(id);
        if e.player().is_some() {
            self.players.push(id);
        }
        if dragon {
            self.dragons.push(id);
        }
        if e.kind == entity::ENDER_PEARL {
            self.pearls.push(id);
        }
        self.uuids.insert(e.uuid, id);
        self.store(Box::new(e));
        id
    }

    /// Takes an entity out to work on it. It must go back with `put`.
    #[inline]
    pub fn take(&mut self, id: i32) -> Option<Box<Entity>> {
        self.slots[*self.ids.get(&id)? as usize].take()
    }

    /// Puts an entity back, wherever it is now.
    pub fn put(&mut self, mut e: Box<Entity>) {
        let now = section_of(e.pos);
        if now != e.section {
            self.leave_section(&e);
            self.enter_section(now, &e);
            e.section = now;
        }
        let slot = self.ids[&e.id] as usize;
        self.slots[slot] = Some(e);
    }

    fn enter_section(&mut self, s: (i32, i32, i32), e: &Entity) {
        self.sections.entry(s).or_default().push(e.id);
        if e.is_solid_kind() {
            self.solid.entry(s).or_default().push(e.id);
        }
    }

    fn leave_section(&mut self, e: &Entity) {
        let maps = [Some(&mut self.sections), e.is_solid_kind().then_some(&mut self.solid)];
        for m in maps.into_iter().flatten() {
            if let Some(l) = m.get_mut(&e.section) {
                l.retain(|x| *x != e.id);
                if l.is_empty() {
                    m.remove(&e.section);
                }
            }
        }
    }

    fn remove(&mut self, id: i32) -> Option<Box<Entity>> {
        let slot = self.ids.remove(&id)?;
        let e = self.slots[slot as usize].take()?;
        self.free.push(slot);
        if self.uuids.get(&e.uuid) == Some(&id) {
            self.uuids.remove(&e.uuid);
        }
        self.leave_section(&e);
        self.players.retain(|p| *p != id);
        self.dragons.retain(|d| *d != id);
        self.pearls.retain(|p| *p != id);
        Some(e)
    }

    /// Calls `f` for every entity touching the box, in Mojang's order, until it returns false.
    pub fn visit<'a>(&'a self, b: &Aabb, f: impl FnMut(&'a Entity) -> bool) {
        self.visit_in(&self.sections, b, f);
    }

    /// The same for those others cannot walk through.
    pub fn without_solid(&self, b: &Aabb) -> bool {
        let mut none = true;
        self.visit_solid(b, |_| {
            none = false;
            false
        });
        none
    }

    pub fn visit_solid<'a>(&'a self, b: &Aabb, mut f: impl FnMut(&'a Entity) -> bool) {
        // Happy ghasts only while they wait.
        self.visit_in(&self.solid, b, |e| e.removed || e.kind == vs_data::ids::entity::HAPPY_GHAST && !ai::glad::carries(e) || f(e));
    }

    #[inline]
    fn visit_in<'a>(&'a self, sections: &Sections, b: &Aabb, mut f: impl FnMut(&'a Entity) -> bool) {
        if sections.is_empty() {
            return;
        }
        let at = |c: f64| (c.floor() as i32) >> 4;
        let (y0, y1) = (at(b[1] - 4.0), at(b[4]));
        let (z0, z1) = (at(b[2] - 2.0), at(b[5] + 2.0));
        // Negative coordinates come after positive ones, since Mojang sorts by packed numbers.
        let order = |a: i32, b: i32| (a.max(0)..=b).chain(a..=b.min(-1));
        for x in at(b[0] - 2.0)..=at(b[3] + 2.0) {
            for z in order(z0, z1) {
                for y in order(y0, y1) {
                    let Some(l) = sections.get(&(x, y, z)) else { continue };
                    for id in l {
                        if let Some(e) = self.get(*id)
                            && overlap(&e.aabb(), b)
                            && !f(e)
                        {
                            return;
                        }
                    }
                }
            }
        }
    }

    pub fn find(&self, b: &Aabb, mut test: impl FnMut(&Entity) -> bool) -> Vec<i32> {
        let mut out = Vec::new();
        self.visit(b, |e| {
            if test(e) {
                out.push(e.id);
            }
            true
        });
        out
    }

    pub fn any(&self, b: &Aabb, mut test: impl FnMut(&Entity) -> bool) -> bool {
        let mut found = false;
        self.visit(b, |e| {
            found = test(e);
            !found
        });
        found
    }
}

fn section_of(p: V3) -> (i32, i32, i32) {
    let at = |c: f64| (c.floor() as i32) >> 4;
    (at(p[0]), at(p[1]), at(p[2]))
}

impl World {
    pub fn add_entity(&mut self, mut e: Entity) -> i32 {
        if e.living.is_some() && e.player().is_none() {
            if e.why.is_empty() {
                e.why = rare::origin(rare::reason());
            }
            if self.heeds(vs_plugin::kit::On::Spawn) {
                let id = self.entities.add(e);
                if !rare::may_come(self, id) {
                    self.entities.remove(id);
                    return -1;
                }
                self.appears(id);
                return id;
            }
        }
        if e.kind == vs_data::ids::entity::ITEM && !self.rare_ok(Some(&mut e), Rare::Lies, |_, e| e.map_or_else(rare::some, rare::about)) {
            return -1;
        }
        self.put_entity(e)
    }

    /// Something that was there before comes back, without anybody being asked.
    pub(crate) fn put_entity(&mut self, e: Entity) -> i32 {
        let id = self.entities.add(e);
        self.appears(id);
        id
    }

    fn appears(&mut self, id: i32) {
        if rare::on(Rare::Came) {
            let ev = rare::about(&self.entities.get(id).expect("it was just added"));
            self.rarely(None, Rare::Came, |_, _| ev);
        }
        self.start_tracking(id);
    }

    /// Runs `f` on an entity while the rest of the world stays usable.
    pub fn with_entity<R>(&mut self, id: i32, f: impl FnOnce(&mut World, &mut Entity) -> R) -> Option<R> {
        let e = self.entities.take(id)?;
        let mut out = Out { w: self, e: Some(e) };
        let r = out.with(f);
        drop(out);
        self.sweep(id);
        Some(r)
    }

    /// Something went wrong while an entity did something. Without it the world can go on.
    pub(crate) fn drop_broken(&mut self, id: i32) {
        self.actor = None;
        self.hand = None;
        let Some(e) = self.entities.get_mut(id) else { return };
        let p = e.block();
        let what = data().entities[e.kind as usize].name.as_str();
        let at = format!("{} {} {} in {}", p.x, p.y, p.z, crate::log::place(self.env.dimension));
        if let Some(p) = e.player_mut() {
            crate::warning!("{} is sent away, as something broke at {at}", p.profile.name);
            p.kick_with(crate::log::SORRY.into());
            return;
        }
        crate::warning!("a {what} at {at} is gone, as something broke");
        self.remove_entity(id);
    }

    /// Removes the entity if it wants to be gone.
    fn sweep(&mut self, id: i32) {
        if self.entities.get(id).is_some_and(|e| e.removed) {
            self.remove_entity(id);
        }
    }

    pub fn remove_entity(&mut self, id: i32) -> Option<Box<Entity>> {
        if rare::on(Rare::Gone)
            && let Some(ev) = self.entities.get(id).map(rare::about)
        {
            self.rarely(None, Rare::Gone, |_, _| ev);
        }
        let mut e = self.entities.remove(id)?;
        // Only what is gone for good, not what has been left behind or goes to another world.
        if e.removed && e.player().is_none() && self.env.board.knows(e.uuid) {
            self.score_news.push(crate::score::News::Gone(e.uuid));
        }
        e.removed = true;
        ai::village::leave_places(&e, self);
        for r in e.riders.clone() {
            self.with_entity(r, |w, r| w.get_off(r, &mut e));
        }
        e.riders.clear();
        if let Some(v) = e.vehicle.take().and_then(|v| self.entities.get_mut(v)) {
            v.riders.retain(|r| *r != id);
        }
        self.stop_tracking(&mut e);
        Some(e)
    }

    pub(crate) fn tick_entities(&mut self) {
        if !self.upset.is_empty() {
            ai::nether::react(self);
        }
        // Neighbours in this list are often neighbours in the world, too.
        let mut last: Option<(ChunkPos, bool)> = None;
        // Entities added from here on have their first tick next time.
        for i in 0..self.entities.order.len() {
            let id = self.entities.order[i];
            let Some(e) = self.entities.get(id) else { continue };
            if e.away {
                continue;
            }
            let (is_player, at) = (e.player().is_some(), e.chunk());
            if !is_player {
                if self.env.still && !self.carries_player(e) {
                    continue;
                }
                let active = match last {
                    Some((c, a)) if c == at => a,
                    _ => self.chunks.get(&at).is_some_and(|c| c.active),
                };
                last = Some((at, active));
                if !active {
                    continue;
                }
            }
            if let Some(v) = e.vehicle {
                if self.entities.get(v).is_some_and(|v| v.riders.contains(&id)) {
                    continue;
                }
                if let Some(e) = self.entities.get_mut(id) {
                    e.vehicle = None;
                }
            }
            let since = self.clock();
            self.entities.at_work = id;
            if crate::log::caught(|| self.tick_tree(id, false)).is_none() {
                self.drop_broken(self.entities.at_work);
            }
            self.clocked(at, since);
        }
        let ids = &self.entities.ids;
        self.entities.order.retain(|id| ids.contains_key(id));
    }

    fn carries_player(&self, e: &Entity) -> bool {
        e.riders.iter().filter_map(|r| self.entities.get(*r)).any(|r| r.player().is_some() || self.carries_player(r))
    }

    /// Ticks an entity, then everything riding it.
    fn tick_tree(&mut self, id: i32, riding: bool) {
        let Some(e) = self.entities.take(id) else { return };
        self.entities.at_work = id;
        let mut out = Out { w: self, e: Some(e) };
        let (riders, is_vehicle) = out.with(|w, e| e.tick_seated(w, riding));
        drop(out);
        if is_vehicle {
            vehicle::after_tick(self, id);
        }
        self.sweep(id);
        for r in riders {
            if self.entities.get(r).is_some_and(|r| r.vehicle == Some(id)) {
                self.tick_tree(r, true);
            }
        }
    }

    /// Whether nothing stands where the block would go.
    pub fn unobstructed(&self, s: State, p: BlockPos) -> bool {
        let at = [p.x as f64, p.y as f64, p.z as f64];
        let by = crate::blocks::shift(s, p).unwrap_or([0.0; 2]);
        s.collision().iter().all(|b| {
            let b = crate::geo::shifted(*b, [at[0] + by[0], at[1], at[2] + by[1]]);
            !self.entities.any(&b, Entity::blocks_building)
        })
    }
}

/// An entity that is out of the world while something works on it. It always goes back, even if that breaks.
struct Out<'a> {
    w: &'a mut World,
    e: Option<Box<Entity>>,
}

impl Out<'_> {
    #[inline]
    fn with<R>(&mut self, f: impl FnOnce(&mut World, &mut Entity) -> R) -> R {
        match &mut self.e {
            Some(e) => f(self.w, e),
            None => unreachable!("only empty once it is dropped"),
        }
    }
}

impl Drop for Out<'_> {
    #[inline]
    fn drop(&mut self) {
        if let Some(e) = self.e.take() {
            self.w.entities.put(e);
        }
    }
}

impl Entity {
    /// One tick, on top of something else or not. Gives who sits on it, and whether it is a vehicle.
    fn tick_seated(&mut self, w: &mut World, riding: bool) -> (Vec<i32>, bool) {
        self.old = self.pos;
        self.ticks += 1;
        if riding {
            if self.flags.sneaking && self.player().is_some() {
                w.dismount(self);
            }
            self.vel = [0.0; 3];
        }
        self.tick(w);
        if rare::on(Rare::Walk) && self.old != self.pos && self.living.is_some() && self.player().is_none() {
            let ev = Event { to: Some(rare::spot(w, self.old)), ..rare::about(self) };
            if w.rare(Some(&mut *self), Rare::Walk, ev).is_none() {
                self.pos = self.old;
                self.needs_sync = true;
            }
        }
        if riding && let Some(v) = self.vehicle.and_then(|v| w.entities.get(v)) {
            let (to, kind) = (vehicle::seat(v, self), v.kind);
            self.carried(kind, to);
        }
        (self.riders.clone(), matches!(self.body, Body::Vehicle(_)))
    }

    /// Its vehicle takes it there. Counts how far players ride.
    pub(crate) fn carried(&mut self, on: u16, to: crate::geo::V3) {
        if self.player().is_some()
            && to != self.pos
            && let Some(what) = crate::stats::riding(on)
        {
            let far = crate::geo::len(crate::geo::sub(to, self.pos)) as f32;
            self.count(crate::stats::Stat::general(what), (far * 100.0).round() as i32);
        }
        self.pos = to;
    }

    fn tick(&mut self, w: &mut World) {
        match self.body {
            // Breaks, to see what becomes of the rest.
            #[cfg(test)]
            Body::Plain if self.fire == i32::MAX => _ = w.with_entity(self.riders[0], |_, _| self.m().love),
            Body::Plain => self.base_tick(w),
            Body::Item(_) => item::tick(self, w),
            Body::Falling(_) => falling::tick(self, w),
            Body::Tnt(_) => tnt::tick(self, w),
            Body::Xp(_) => xp::tick(self, w),
            Body::Player(_) => crate::player::tick(self, w),
            Body::Mob(_) => ai::tick(self, w),
            Body::Shot(_) => shot::tick(self, w),
            Body::Vehicle(_) => vehicle::tick(self, w),
            Body::Cloud(_) => shot::tick_cloud(self, w),
            Body::Bolt(_) => bolt::tick(self, w),
            Body::Eye(_) => eye::tick(self, w),
            Body::Fangs(_) => fangs::tick(self, w),
            Body::Drop(_) => crate::blocks::trial::tick_drop(self, w),
            Body::Show(_) => crate::float::tick(self, w),
            Body::Display(_) | Body::Touch(_) => {}
        }
    }

    /// Everything common to all entities at the start of a tick.
    pub fn base_tick(&mut self, w: &mut World) {
        self.boarding = (self.boarding - 1).max(0);
        if self.passage.is_some() || self.portal_wait > 0 {
            self.handle_portal(w);
        }
        self.quiet_fire -= 1;
        self.was_in_powder_snow = self.in_powder_snow;
        self.in_powder_snow = false;
        self.update_fluids(w);
        if self.player().is_some() {
            let was = self.flags.swimming;
            self.update_swimming(w);
            let now = self.flags.swimming;
            if was != now && !w.rare_ok(Some(&mut *self), Rare::Swim, |_, e| Event { number: now as i32 as f64, ..e.map_or_else(rare::some, rare::about) }) {
                self.flags.swimming = was;
            }
        }
        if self.fire > 0 {
            if self.fire_immune() {
                self.fire = 0;
            } else {
                if self.fire % 20 == 0 && !self.in_lava() {
                    self.hurt(w, Harm::plain(vs_data::ids::damage::ON_FIRE), 1.0);
                }
                self.fire -= 1;
            }
        }
        let bend = if w.env.bends.is_empty() { Default::default() } else { w.env.bend(w.env.dimension) };
        if self.pos[1] < w.low() as f64 + bend.void_from.unwrap_or(-64.0) && !bend.void_off {
            self.fell_out(w, bend.void.unwrap_or(4.0));
        }
        self.first_tick = false;
    }

    fn fell_out(&mut self, w: &mut World, harm: f32) {
        if self.info().is_living() {
            self.hurt(w, Harm::plain(vs_data::ids::damage::OUT_OF_WORLD), harm);
        } else {
            self.removed = true;
        }
    }

    pub fn ignite(&mut self, ticks: i32) {
        self.fire = self.fire.max(ticks);
        self.frozen = 0;
    }

    pub fn clear_fire(&mut self) {
        self.fire = self.fire.min(0);
    }

    /// `Entity.hurtServer`. Returns whether the damage had any effect.
    pub fn hurt(&mut self, w: &mut World, by: Harm, amount: f32) -> bool {
        if self.removed || self.untouchable() && !data().damage_tag(vs_data::ids::DamageTag::BypassesInvulnerability, by.kind) {
            return false;
        }
        if !w.land.is_empty() && w.sheltered(self, &by) {
            return false;
        }
        if self.kind == entity::ENDER_DRAGON {
            return ai::dragon::hurt(self, w, by, amount);
        }
        let back = self.hit_back(w, &by, amount);
        if self.fire_immune() && data().damage_tag(vs_data::ids::DamageTag::IsFire, by.kind) && !back {
            return false;
        }
        match &mut self.body {
            Body::Item(_) => item::hurt(self, w, by, amount),
            Body::Xp(o) => {
                o.health -= amount as i32;
                self.removed |= o.health <= 0;
                true
            }
            Body::Mob(_) if self.kind == entity::ARMOR_STAND => mob::hurt_stand(self, w, by),
            Body::Mob(_) if self.kind == entity::SHULKER => {
                let hurt = self.hurt_living(w, by, amount);
                if hurt && !self.is_dead() {
                    ai::shulker::hurt(self, w, by.kind);
                }
                hurt
            }
            Body::Mob(_) if matches!(self.kind, entity::SQUID | entity::GLOW_SQUID) => {
                // Only a blow that somebody is to blame for counts.
                let hurt = self.hurt_living(w, by, amount) && self.living.as_ref().is_some_and(|l| l.attacker.is_some());
                if hurt {
                    mob::squirt(self, w);
                }
                // They stop glowing for a while.
                if hurt && self.kind == entity::GLOW_SQUID {
                    self.m().clock = 100;
                }
                hurt
            }
            Body::Mob(_) if matches!(self.kind, entity::ZOMBIE | entity::HUSK | entity::DROWNED | entity::FROSTBITE | entity::ZOMBIE_VILLAGER) => ai::grudge::hurt_zombie(self, w, by, amount),
            Body::Mob(_) if self.kind == entity::ENDERMAN => ai::grudge::hurt(self, w, by, amount),
            Body::Player(_) | Body::Mob(_) => self.hurt_living(w, by, amount),
            Body::Vehicle(_) => vehicle::hurt(self, w, by, amount),
            Body::Shot(_) if self.kind == entity::SHULKER_BULLET => {
                shot::pop(self, w);
                true
            }
            _ => false,
        }
    }
}

/// Where damage comes from.
#[derive(Clone, Copy, Debug)]
pub struct Harm {
    /// One of `ids::damage`.
    pub kind: u8,
    /// What touched the victim, such as an arrow, and who is behind it.
    pub direct: Option<i32>,
    pub by: Option<i32>,
    pub at: Option<V3>,
    /// Which way it flew, along x and z.
    pub dir: Option<[f64; 2]>,
    /// Who is behind it, if they are acting right now and nobody can look them up.
    pub foe: Option<Foe>,
}

/// Somebody who deals a blow.
#[derive(Clone, Copy, Debug)]
pub struct Foe {
    pub id: i32,
    pub uuid: u128,
    pub player: bool,
    pub creative: bool,
    /// Cannot be hurt or chased, as in creative mode.
    pub invulnerable: bool,
    /// Not in adventure mode.
    pub builds: bool,
    pub living: bool,
    /// For how many seconds its blows keep others from blocking: `getSecondsToDisableBlocking`.
    pub breaks: f32,
    pub who: crate::loot::Who,
    pub feet: V3,
    pub eyes: V3,
    pub look: V3,
}

impl Foe {
    pub fn of(e: &Entity) -> Self {
        let p = e.player();
        Self {
            id: e.id,
            uuid: e.uuid,
            player: p.is_some(),
            creative: p.is_some_and(Player::creative),
            invulnerable: p.is_some_and(|p| p.mode.invulnerable()),
            builds: p.is_some_and(|p| p.mode.may_build()),
            living: e.info().is_living(),
            breaks: match e.kind {
                vs_data::ids::entity::WARDEN => 5.0,
                _ if e.living.as_ref().is_none_or(|l| l.using.as_ref().is_some_and(|u| u.off_hand)) => 0.0,
                _ => e.gear(living::Gear::Hand).info().breaks_shield,
            },
            who: e.sketch(),
            feet: e.pos,
            eyes: e.eyes(),
            look: e.look(),
        }
    }
}

impl Harm {
    pub fn plain(kind: u8) -> Self {
        Self { kind, direct: None, by: None, at: None, dir: None, foe: None }
    }

    pub fn from(kind: u8, e: &Entity) -> Self {
        Self { kind, direct: Some(e.id), by: Some(e.id), at: Some(e.pos), dir: None, foe: Some(Foe::of(e)) }
    }

    /// Who is behind it.
    pub fn foe(&self, w: &World) -> Option<Foe> {
        self.foe.or_else(|| w.entities.get(self.by?).map(Foe::of))
    }

    /// Whether a living thing other than a player is behind it.
    pub fn by_mob(&self, w: &World) -> bool {
        self.foe(w).is_some_and(|f| f.living && !f.player)
    }
}

/// Throws an item into the world the way blocks do.
impl World {
    pub fn spawn_item(&mut self, at: V3, stack: Stack) {
        let r = self.entities.dice();
        let speed = [r.next_double() * 0.2 - 0.1, 0.2, r.next_double() * 0.2 - 0.1];
        self.throw_item(at, speed, stack);
    }

    /// The same by an entity, which plugins may forbid.
    pub fn let_fall(&mut self, e: &mut Entity, at: V3, stack: Stack) {
        let r = self.entities.dice();
        let speed = [r.next_double() * 0.2 - 0.1, 0.2, r.next_double() * 0.2 - 0.1];
        let Some(id) = self.drop_item(at, speed, stack, 10).filter(|_| crate::rare::on(Rare::Lets)) else { return };
        let ok = self.rare_ok(Some(e), Rare::Lets, |w, e| Event { by: crate::rare::who(w, Some(id)), ..e.map_or_else(crate::rare::some, crate::rare::about) });
        if !ok && let Some(o) = self.entities.get_mut(id) {
            o.removed = true;
        }
    }

    pub fn throw_item(&mut self, at: V3, speed: V3, stack: Stack) {
        self.drop_item(at, speed, stack, 10);
    }

    /// Adds an item that can be picked up after `delay` ticks.
    pub fn drop_item(&mut self, at: V3, speed: V3, stack: Stack, delay: i32) -> Option<i32> {
        if stack.is_empty() {
            return None;
        }
        if let Some((all, _)) = &mut self.caught {
            all.push(stack);
            return None;
        }
        let mut e = Entity::new(self, entity::ITEM, at, Body::Item(item::Item::new(stack, delay)));
        e.vel = speed;
        e.yaw = e.rng.next_float() * 360.0;
        Some(self.add_entity(e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::Chunk;
    use crate::pos::ChunkPos;
    use vs_data::ids::entity;

    /// The one that breaks is gone, and everybody else is still there, even those it was busy with.
    #[test]
    fn the_world_goes_on() {
        crate::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1")).unwrap();
        crate::log::GO_ON.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut w = World::new(crate::world::Env::default(), 0);
        for i in 0..9 {
            let c = ChunkPos::new(i % 3 - 1, i / 3 - 1);
            w.chunks.insert(c, Box::new(Chunk::flat(c, 0)));
        }
        w.chunks.values_mut().for_each(|c| c.active = true);
        let at = [0.5, -60.0, 0.5];
        let cow = mob::spawn(&mut w, entity::COW, at, mob::Why::Other);
        let mut bad = Entity::new(&mut w, entity::PIG, at, Body::Plain);
        bad.fire = i32::MAX;
        bad.riders.push(cow);
        let bad = w.add_entity(bad);
        let late = mob::spawn(&mut w, entity::SHEEP, at, mob::Why::Other);
        w.tick_entities();
        assert!(!w.entities.has(bad));
        assert_eq!([cow, late].map(|i| w.entities.get(i).map(|e| e.ticks)), [Some(1), Some(1)]);
        w.tick_entities();
        assert_eq!([cow, late].map(|i| w.entities.get(i).map(|e| e.ticks)), [Some(2), Some(2)]);
    }
}
