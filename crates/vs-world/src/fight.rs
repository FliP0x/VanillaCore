//! The fight against the ender dragon: its crystals, what appears when it dies, and how it is called back.

use crate::chunk::Height;
use crate::entity::ai::dragon;
use crate::entity::tnt::Blast;
use crate::entity::{Entity, Harm, mob, vehicle};
use crate::feature::end::{self, Spike};
use crate::pos::{BlockPos, ChunkPos, Dir, PosExt};
use crate::raid::Bar;
use crate::update::flag;
use crate::world::World;
use vs_data::default_state;
use vs_data::ids::{block, entity};
use vs_math::random::{LegacyRandom, RandomSource};
use vs_net::nbt::{Compound, Nbt};

pub const MIDDLE: BlockPos = BlockPos { x: 0, y: 0, z: 0 };
/// Where a dragon appears, and where the beams of the crystals meet.
const HIGH: BlockPos = BlockPos { x: 0, y: 128, z: 0 };
/// How far around the middle chunks are kept awake.
pub const ARENA: i32 = 7;
const PINK: i32 = 0;
/// Music and fog.
const LOOKS: u8 = 6;

/// How far calling the dragon back has come.
const RESTING: i32 = 0;
const START: i32 = 1;
const PREPARING: i32 = 2;
const PILLARS: i32 = 3;
const SUMMONING: i32 = 4;

#[derive(Debug)]
pub struct Fight {
    /// Whether it has looked at what is there.
    scanned: bool,
    pub killed: bool,
    pub killed_before: bool,
    stage: i32,
    time: i32,
    pub dragon: Option<u128>,
    exit: Option<BlockPos>,
    /// Gateways that have not opened yet, the next one last.
    gateways: Vec<i32>,
    /// The four crystals that call it back.
    callers: Vec<u128>,
    pub crystals: i32,
    unseen: i32,
    uncounted: i32,
    unlooked: i32,
    pub bar: Bar,
}

crate::saved!(Fight { scanned, killed, killed_before, stage, time, dragon, exit, gateways, callers });

fn title() -> Nbt {
    Compound::new().with("translate", "entity.minecraft.ender_dragon").into()
}

impl Default for Fight {
    fn default() -> Self {
        Self {
            scanned: false,
            killed: false,
            killed_before: false,
            stage: RESTING,
            time: 0,
            dragon: None,
            exit: None,
            gateways: Vec::new(),
            callers: Vec::new(),
            crystals: 0,
            unseen: 0,
            uncounted: 0,
            unlooked: 21,
            bar: Bar::new(0x6472_6167_6F6E_4000_8000_0000_0000_0001, title(), PINK, 0, LOOKS),
        }
    }
}

impl Fight {
    pub fn new(seed: i64) -> Self {
        let mut gateways: Vec<i32> = (0..20).collect();
        crate::feature::shuffle(&mut gateways, &mut LegacyRandom::new(seed));
        Self { gateways, ..Self::default() }
    }

    /// Whether somebody is so close that the fight goes on.
    pub fn near(e: &Entity) -> bool {
        !e.is_dead() && crate::geo::dist2(e.pos, [0.0, 128.0, 0.0]) < 192.0 * 192.0
    }

    pub fn tick(&mut self, w: &mut World) {
        self.bar.show(w, !self.killed);
        self.unlooked += 1;
        if self.unlooked >= 20 {
            self.unlooked = 0;
            let now = w.entities.players.iter().filter(|p| w.entities.get(**p).is_some_and(Self::near)).copied().collect();
            self.bar.show_to(w, now);
        }
        if self.bar.players.is_empty() || !arena_ready(w) {
            return;
        }
        if !self.scanned {
            self.scan(w);
            self.scanned = true;
        }
        if self.stage != RESTING {
            let callers: Vec<i32> = self.callers.iter().filter_map(|c| w.entities.by_uuid(*c)).collect();
            if callers.is_empty() {
                return self.give_up(w);
            }
            let time = self.time;
            self.time += 1;
            self.call(w, &callers, time);
        }
        if !self.killed {
            self.unseen += 1;
            if self.dragon.is_none() || self.unseen >= 1200 {
                self.unseen = 0;
                match w.entities.dragons.first().and_then(|d| w.entities.get(*d)) {
                    Some(d) => self.dragon = Some(d.uuid),
                    None => self.summon(w, false),
                }
            }
            self.uncounted += 1;
            if self.uncounted >= 100 {
                self.count(w);
            }
        }
    }

    /// `scanState`: finds out how things stand in a world that has never seen the fight.
    fn scan(&mut self, w: &mut World) {
        let open = portals(w).next().is_some();
        self.killed_before = open;
        if !open && self.find_exit(w).is_none() {
            self.build_exit(w, false);
        }
        match w.entities.dragons.first().copied() {
            None => self.killed = open,
            Some(id) => {
                self.killed = false;
                self.dragon = w.entities.get(id).map(|d| d.uuid);
                if !open {
                    w.remove_entity(id);
                    self.dragon = None;
                }
            }
        }
    }

    /// `again` when players called it back, which is worth an achievement.
    fn summon(&mut self, w: &mut World, again: bool) {
        let yaw = w.rng.next_float() * 360.0;
        let mut e = mob::make(w, entity::ENDER_DRAGON, [0.0, 128.0, 0.0], yaw);
        dragon::wake(&mut e);
        self.dragon = Some(e.uuid);
        let made = crate::advance::Snap::of(&e);
        for id in w.entities.players.clone() {
            if again && w.entities.get(id).is_some_and(|p| p.pos[0].hypot(p.pos[2]) < 192.0) {
                w.feat(id, crate::advance::Feat::Summoned(made));
            }
        }
        w.add_entity(e);
    }

    /// `updateCrystalCount`.
    fn count(&mut self, w: &World) {
        self.uncounted = 0;
        self.crystals = end::all_spikes(w.env.seed).iter().map(|s| crystals_on(w, s).len() as i32).sum();
    }

    /// `updateDragon`: news from the dragon itself.
    pub fn hear(&mut self, w: &mut World, e: &Entity, health: f32) {
        if self.dragon != Some(e.uuid) {
            return;
        }
        self.unseen = 0;
        self.bar.progress(w, health);
        if let Some(n) = &e.name {
            self.bar.rename(w, n.clone());
        }
    }

    /// `setDragonKilled`.
    pub fn won(&mut self, w: &mut World, e: &Entity) {
        if self.dragon != Some(e.uuid) {
            return;
        }
        self.bar.progress(w, 0.0);
        self.bar.show(w, false);
        self.build_exit(w, true);
        if let Some(n) = self.gateways.pop() {
            let a = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 20.0 * n as f64);
            let (x, z) = (96.0 * vs_math::java::cos(a), 96.0 * vs_math::java::sin(a));
            let p = BlockPos::new(x.floor() as i32, 75, z.floor() as i32);
            w.level_event(None, 3000, p, 0);
            end::gateway(w, p, None, false);
        }
        if !self.killed_before {
            let p = BlockPos::new(MIDDLE.x, w.height(Height::MotionBlocking, MIDDLE), MIDDLE.z);
            w.set_all(p, default_state(block::DRAGON_EGG));
        }
        (self.killed_before, self.killed) = (true, true);
    }

    /// `onCrystalDestroyed`.
    pub fn crystal_gone(&mut self, w: &mut World, e: &Entity, by: &Harm) {
        if self.stage != RESTING && self.callers.contains(&e.uuid) {
            return self.give_up(w);
        }
        self.count(w);
        if let Some(id) = self.dragon.and_then(|d| w.entities.by_uuid(d)) {
            let (crystal, at) = (e.id, e.block());
            let at = [at.x as f64, at.y as f64, at.z as f64];
            w.with_entity(id, |w, d| dragon::lost_crystal(d, w, crystal, at, by));
        }
    }

    // ---- the exit ----

    /// `spawnExitPortal`.
    fn build_exit(&mut self, w: &mut World, open: bool) {
        let p = *self.exit.get_or_insert_with(|| {
            let mut p = BlockPos::new(MIDDLE.x, w.ground_height(MIDDLE) - 1, MIDDLE.z);
            while w.get(p).is(block::BEDROCK) && p.y > 63 {
                p.y -= 1;
            }
            p.y = p.y.max(w.low() + 1);
            p
        });
        end::podium(w, p, open);
    }

    /// `findExitPortal`.
    fn find_exit(&mut self, w: &World) -> Option<BlockPos> {
        let around = |p: BlockPos| (-3..=3).flat_map(move |x| (-3..=3).map(move |z| p.add(x, 0, z)));
        let by_portal = portals(w).flat_map(around).find(|p| is_exit(w, *p));
        let found = by_portal.or_else(|| {
            let top = w.height(Height::MotionBlocking, MIDDLE);
            (w.low() + 1..=top).rev().map(|y| BlockPos::new(MIDDLE.x, y, MIDDLE.z)).find(|p| is_exit(w, *p))
        })?;
        self.exit.get_or_insert(found);
        Some(found)
    }

    // ---- calling it back ----

    /// `tryRespawn`: a crystal was placed; maybe it was the fourth one.
    pub fn try_call(&mut self, w: &mut World) {
        if !self.killed || self.stage != RESTING {
            return;
        }
        if self.exit.is_none() && self.find_exit(w).is_none() {
            self.build_exit(w, true);
        }
        let Some(exit) = self.exit else { return };
        let mut callers = Vec::new();
        for d in Dir::HORIZONTAL {
            let c = exit.rel(Dir::Up).rel_n(d, 3).corner();
            let b = [c[0], c[1], c[2], c[0] + 1.0, c[1] + 1.0, c[2] + 1.0];
            let found = w.entities.find(&b, |e| e.kind == entity::END_CRYSTAL);
            if found.is_empty() {
                return;
            }
            callers.extend(found.iter().filter_map(|c| w.entities.get(*c)).map(|c| c.uuid));
        }
        while let Some(p) = self.find_exit(w) {
            for q in crate::feature::cube(p.add(0, 1, 0), 3, 2) {
                let s = w.get(q);
                if s.is(block::BEDROCK) || s.is(block::END_PORTAL) {
                    w.set_all(q, default_state(block::END_STONE));
                }
            }
        }
        (self.stage, self.time, self.callers) = (START, 0, callers);
        self.build_exit(w, false);
    }

    fn give_up(&mut self, w: &mut World) {
        (self.stage, self.time) = (RESTING, 0);
        free_crystals(w);
        self.build_exit(w, true);
    }

    fn enter(&mut self, stage: i32) {
        (self.stage, self.time) = (stage, 0);
    }

    /// `DragonRespawnStage.tick`.
    fn call(&mut self, w: &mut World, callers: &[i32], time: i32) {
        let rays = |w: &mut World, to: Option<BlockPos>| callers.iter().for_each(|c| _ = w.with_entity(*c, |_, e| vehicle::beam(e, to)));
        let roar = |w: &mut World| w.level_event(None, 3001, HIGH, 0);
        match self.stage {
            START => {
                rays(w, Some(HIGH));
                self.enter(PREPARING);
            }
            PREPARING if time < 100 => {
                if matches!(time, 0 | 50 | 51 | 52 | 95..) {
                    roar(w);
                }
            }
            PREPARING => self.enter(PILLARS),
            PILLARS => {
                let spikes = end::all_spikes(w.env.seed);
                let Some(s) = spikes.get((time / 40) as usize) else {
                    if time % 40 == 0 {
                        self.enter(SUMMONING);
                    }
                    return;
                };
                if time % 40 == 0 {
                    rays(w, Some(BlockPos::new(s.x, s.height + 1, s.z)));
                } else if time % 40 == 39 {
                    for q in crate::feature::cube(BlockPos::new(s.x, s.height, s.z), 10, 10) {
                        if !w.get(q).is_air() {
                            w.remove(q, false);
                        }
                    }
                    let at = [s.x as f64 + 0.5, s.height as f64, s.z as f64 + 0.5];
                    w.explode(&Blast { at, power: 5.0, decay: w.env.rules.block_decay, ..Blast::default() });
                    let turn = w.rng.next_float() * 360.0;
                    end::spike(w, s, turn, Some(HIGH));
                }
            }
            _ => match time {
                100.. => {
                    self.enter(RESTING);
                    self.killed = false;
                    self.summon(w, true);
                    free_crystals(w);
                    for c in callers {
                        let Some(at) = w.entities.get(*c).map(|e| e.pos) else { continue };
                        w.explode(&Blast { at, power: 6.0, source: Some(*c), breaks: false, ..Blast::default() });
                        w.remove_entity(*c);
                    }
                }
                80.. => roar(w),
                0 => rays(w, Some(HIGH)),
                1..5 => roar(w),
                _ => {}
            },
        }
    }
}

fn arena_ready(w: &World) -> bool {
    (-8..=8).all(|x| (-8..=8).all(|z| w.chunks.contains_key(&ChunkPos::new(x, z))))
}

/// All End portal blocks around the middle.
fn portals(w: &World) -> impl Iterator<Item = BlockPos> {
    let chunks = (-8..=8).flat_map(|x| (-8..=8).map(move |z| ChunkPos::new(x, z)));
    chunks.filter_map(|c| w.chunks.get(&c)).flat_map(|c| c.entities.keys().map(|k| c.unkey(*k))).filter(|p| w.get(*p).is(block::END_PORTAL))
}

/// Whether the bedrock of an exit stands here, with `p` in the middle of its rim.
fn is_exit(w: &World, p: BlockPos) -> bool {
    const RIM: [&str; 7] = ["  ###  ", " #   # ", "#     #", "#  #  #", "#     #", " #   # ", "  ###  "];
    const BASE: [&str; 7] = ["       ", "  ###  ", " ##### ", " ##### ", " ##### ", "  ###  ", "       "];
    let rock = |x: i32, y: i32, z: i32| w.get(p.add(x, y, z)).is(block::BEDROCK);
    let fits = |rows: &[&str; 7], y: i32| {
        rows.iter().zip(-3..).all(|(r, z)| r.bytes().zip(-3..).all(|(c, x)| c != b'#' || rock(x, y, z)))
    };
    (0..4).all(|y| rock(0, y, 0)) && fits(&RIM, 0) && fits(&BASE, -1)
}

fn crystals_on(w: &World, s: &Spike) -> Vec<i32> {
    let (x, z, r) = (s.x as f64, s.z as f64, s.radius as f64);
    let b = [x - r, w.low() as f64, z - r, x + r, w.high() as f64, z + r];
    w.entities.find(&b, |e| e.kind == entity::END_CRYSTAL)
}

/// `resetSpikeCrystals`.
fn free_crystals(w: &mut World) {
    for s in end::all_spikes(w.env.seed) {
        for c in crystals_on(w, &s) {
            w.with_entity(c, |_, e| {
                e.flags.invulnerable = false;
                vehicle::beam(e, None);
            });
        }
    }
}

impl World {
    pub(crate) fn tick_fight(&mut self) {
        if let Some(mut f) = self.fight.take() {
            f.tick(self);
            self.fight = Some(f);
        }
    }

    /// Takes the dragon's bar from a player who goes to another world.
    pub(crate) fn leave_fight(&mut self, id: i32) {
        if let Some(mut f) = self.fight.take() {
            if f.bar.players.contains(&id) {
                let rest = f.bar.players.iter().copied().filter(|p| *p != id).collect();
                f.bar.show_to(self, rest);
            }
            self.fight = Some(f);
        }
    }
}

/// What an End crystal does when it is placed on the exit.
pub fn crystal_placed(w: &mut World) {
    if let Some(mut f) = w.fight.take() {
        f.try_call(w);
        w.fight = Some(f);
    }
}

pub fn crystal_gone(w: &mut World, e: &Entity, by: &Harm) {
    if let Some(mut f) = w.fight.take() {
        f.crystal_gone(w, e, by);
        w.fight = Some(f);
    }
}

/// Burns on top of its pillar.
pub fn crystal_burns(w: &mut World, p: BlockPos) {
    if w.env.dimension.kind() == vs_data::Dimension::End && w.get(p).is_air() {
        let f = crate::blocks::fire::fire_for(w, p);
        w.set(p, f, flag::ALL);
    }
}
