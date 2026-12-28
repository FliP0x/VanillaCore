//! Weather, and what happens at random to every loaded chunk.

use crate::blocks::grow;
use crate::chunk::{Chunk, Height};
use crate::entity::{bolt, mob};
use crate::feature::Count;
use crate::geo::{grow as widen, overlap};
use crate::light::Layer;
use crate::pos::{BlockPos, ChunkPos, Dir, MIN_Y, PosExt};
use crate::world::World;
use serde_json::Value as Json;
use std::path::Path;
use std::sync::OnceLock;
use vs_data::ids::{Kind, Prop, block, entity};
use vs_data::{DataError, State, data, default_state};
use vs_math::random::{LegacyRandom, RandomSource, mix_stafford13};

pub const SEA_LEVEL: i32 = 63;

/// What spawns where: kind, group size, weight.
pub struct Spawn {
    pub kind: u16,
    pub count: Count,
    pub weight: i32,
}

pub struct Biome {
    pub temperature: f32,
    pub downfall: f32,
    pub wet: bool,
    /// Frozen seas have warmer spots.
    pub patchy: bool,
    /// By `spawn::CATEGORIES`.
    pub spawns: Vec<Vec<Spawn>>,
    /// What some kinds cost here, so that they stay apart: charge and budget.
    pub costs: Vec<(u16, f64, f64)>,
    /// Chance for each herd in a new chunk.
    pub herds: f32,
}

static BIOMES: OnceLock<Vec<Biome>> = OnceLock::new();

pub fn load(root: &Path) -> Result<(), DataError> {
    if BIOMES.get().is_some() {
        return Ok(());
    }
    let dir = root.join("datagen/generated/data/minecraft/worldgen/biome");
    let read = |name: &str| {
        let j: Json = vs_data::read_json(&dir.join(format!("{name}.json")))?;
        let num = |k: &str| j[k].as_f64().unwrap_or(0.0) as f32;
        let own = &j["attributes"]["minecraft:gameplay/natural_mob_spawns"]["argument"];
        let lists = &own["spawns_by_category"];
        let costs = own["spawn_costs"].as_object().into_iter().flatten().filter_map(|(k, c)| {
            Some((data().entity_id(k.trim_start_matches("minecraft:"))?, c["charge"].as_f64()?, c["energy_budget"].as_f64()?))
        });
        let spawns = crate::spawn::CATEGORIES.iter().map(|c| {
            let list = lists[c.name].as_array().into_iter().flatten();
            list.filter_map(|e| {
                let kind = data().entity_id(e["type"].as_str()?.trim_start_matches("minecraft:"))?;
                Some(Spawn { kind, count: Count::read(&e["count"]), weight: e["weight"].as_i64()? as i32 })
            })
            .collect()
        });
        Ok(Biome {
            temperature: num("temperature"),
            downfall: num("downfall"),
            wet: j["has_precipitation"] == true,
            patchy: j["temperature_modifier"] == "frozen",
            spawns: spawns.collect(),
            costs: costs.collect(),
            herds: j["attributes"]["minecraft:gameplay/creature_world_gen_spawn_probability"].as_f64().unwrap_or(0.1) as f32,
        })
    };
    let all = data().entries("worldgen/biome").iter().map(|n| read(n)).collect::<Result<_, DataError>>()?;
    _ = BIOMES.set(all);
    Ok(())
}

/// Whether it snows in a biome at this place.
pub fn cold_in(biome: u8, p: BlockPos) -> bool {
    let b = &BIOMES.get().expect("climate::load runs at start")[biome as usize];
    vs_gen::temperature::is_cold(b.temperature, b.patchy, p.x, p.y, p.z)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fall {
    None,
    Rain,
    Snow,
}

/// `Level.getBlockRandomPos`: scatters without touching the world's random numbers.
#[inline]
fn spot(scatter: &mut i32, c: ChunkPos, y: i32, mask: i32) -> BlockPos {
    *scatter = scatter.wrapping_mul(3).wrapping_add(1013904223);
    let v = *scatter >> 2;
    BlockPos::new(c.x * 16 + (v & 15), y + (v >> 16 & mask), c.z * 16 + (v >> 8 & 15))
}

/// Every chunk has its own dice in every tick, so that no chunk has to wait for another.
pub(crate) fn dice(base: i64, c: ChunkPos) -> LegacyRandom {
    let n = (c.x as u32 as u64) << 32 | c.z as u32 as u64;
    LegacyRandom::new(mix_stafford13((base ^ mix_stafford13(n as i64)).wrapping_add(0x2545_F491_4F6C_DD1D)))
}

/// Whether `World::tick_chunk` would do anything with these dice.
fn stirs(c: &Chunk, mut dice: LegacyRandom, speed: i32) -> bool {
    let mut scatter = dice.next_int();
    if (0..speed).any(|_| dice.next_int_bounded(48) == 0) {
        return true;
    }
    c.sections.iter().enumerate().filter(|(_, s)| s.has_random_ticks()).any(|(_, s)| {
        (0..speed).any(|_| {
            let p = spot(&mut scatter, ChunkPos::new(0, 0), 0, 15);
            s.get((p.y << 8 | p.z << 4 | p.x) as usize).random_ticks()
        })
    })
}

impl Biome {
    /// `getMobSpawnCost`: charge and budget.
    pub fn cost(&self, kind: u16) -> Option<(f64, f64)> {
        self.costs.iter().find(|c| c.0 == kind).map(|c| (c.1, c.2))
    }
}

impl World {
    pub fn climate(&self, p: BlockPos) -> &'static Biome {
        let all = BIOMES.get().expect("climate::load runs at start");
        &all[(self.biome(p) as usize).min(all.len() - 1)]
    }

    /// Whether it snows rather than rains here.
    pub fn is_cold(&self, p: BlockPos) -> bool {
        let b = self.climate(p);
        vs_gen::temperature::is_cold(b.temperature, b.patchy, p.x, p.y, p.z)
    }

    pub fn weather_at(&self, p: BlockPos) -> Fall {
        match self.climate(p).wet {
            false => Fall::None,
            true if self.is_cold(p) => Fall::Snow,
            true => Fall::Rain,
        }
    }

    /// What is falling on this block right now.
    pub fn falling_on(&self, p: BlockPos) -> Fall {
        if !self.env.raining || !self.sees_sky(p) || self.height(Height::MotionBlocking, p) > p.y {
            return Fall::None;
        }
        self.weather_at(p)
    }

    pub fn rains_at(&self, p: BlockPos) -> bool {
        self.falling_on(p) == Fall::Rain
    }

    pub fn sees_sky(&self, p: BlockPos) -> bool {
        self.light_at(Layer::Sky, p) == 15
    }

    pub fn light_at(&self, l: Layer, p: BlockPos) -> i32 {
        self.chunk(p).map_or(if l == Layer::Sky && self.env.dimension.has_sky() { 15 } else { 0 }, |c| c.light(l, p.x as usize & 15, p.y, p.z as usize & 15)) as i32
    }

    pub fn block_light(&self, p: BlockPos) -> i32 {
        self.light_at(Layer::Block, p)
    }

    /// The first free height above everything a height map counts.
    pub fn height(&self, h: Height, p: BlockPos) -> i32 {
        self.chunk(p).map_or(self.low(), |c| c.height(h, p.x as usize & 15, p.z as usize & 15))
    }

    pub fn ground_height(&self, p: BlockPos) -> i32 {
        self.height(Height::MotionBlockingNoLeaves, p)
    }

    /// The biome of a block. Borders between biomes are ragged.
    pub fn biome(&self, p: BlockPos) -> u8 {
        let Some(own) = self.chunk(p) else { return 0 };
        let y = p.y.clamp(self.low(), self.high() - 1);
        let section = own.section_at(y);
        if let crate::section::Biomes::Single(b) = section.biomes
            && [p.x, y, p.z].iter().all(|v| (2..14).contains(&(v & 15)))
        {
            return b;
        }
        vs_gen::terrain::zoomed(self.env.zoom, p.x, p.y, p.z, |[x, y, z]| {
            let at = ChunkPos::new(x >> 2, z >> 2);
            let c = if at == own.pos { own } else { self.chunks.get(&at).map_or(own, |c| c) };
            let y = (y * 4).clamp(self.low(), self.high() - 1);
            c.section_at(y).biome((x as usize & 3) * 4, y as usize & 15, (z as usize & 3) * 4)
        })
    }

    fn spot(&mut self, c: ChunkPos, y: i32, mask: i32) -> BlockPos {
        spot(&mut self.scatter, c, y, mask)
    }

    /// Everything Mojang's chunk source does in a tick: spawning, then random ticks.
    pub(crate) fn tick_chunks(&mut self) {
        crate::spawn::tick(self);
        let speed = self.env.rules.random_tick_speed;
        if speed > 0 {
            let base = self.rng.next_long();
            // In most chunks nothing happens. Finding out takes the time, but changes nothing, so many can do it at once.
            // The others then get their turn one after the other, with the same dice.
            let all: Vec<(ChunkPos, &Chunk)> = self.chunks.iter().map(|(p, c)| (*p, &**c)).collect();
            let busy = self.ask_all(&all, 128, |_, (p, c)| c.active.then(|| stirs(c, dice(base, *p), speed)));
            let all: Vec<(ChunkPos, bool)> = all.iter().zip(busy).filter_map(|((p, _), b)| Some((*p, b?))).collect();
            // What one chunk does may give another one something to do.
            self.touched = Some(Default::default());
            for (c, busy) in all {
                if busy || self.thorough() || self.touched.as_ref().is_some_and(|t| t.contains(&c)) {
                    let since = self.clock();
                    self.tick_chunk(c, dice(base, c), speed);
                    self.clocked(c, since);
                }
            }
            self.touched = None;
        }
    }

    /// Tries places in a section until one holds a block that changes at random.
    fn next_random_tick(&self, scatter: &mut i32, c: ChunkPos, bottom: i32, left: &mut i32) -> Option<(State, BlockPos)> {
        if *left == 0 {
            return None;
        }
        let chunk = self.chunks.get(&c);
        while *left > 0 {
            *left -= 1;
            let p = spot(scatter, c, bottom, 15);
            if let Some(s) = chunk.map(|c| c.get(p.x as usize & 15, p.y, p.z as usize & 15)).filter(|s| s.random_ticks()) {
                return Some((s, p));
            }
        }
        None
    }

    fn tick_chunk(&mut self, c: ChunkPos, mut dice: LegacyRandom, speed: i32) {
        let mut scatter = dice.next_int();
        for _ in 0..speed {
            if dice.next_int_bounded(48) == 0 {
                let p = spot(&mut scatter, c, 0, 15);
                self.freeze_or_snow(p);
            }
        }
        let mut i = 0;
        // Most sections have nothing to do, and looking up the chunk is what costs time. So it is only looked up again
        // after something may have changed it.
        while let Some(n) = self.chunks.get(&c).and_then(|c| c.sections[i..].iter().position(|s| s.has_random_ticks())) {
            let bottom = MIN_Y + (i + n) as i32 * 16;
            i += n + 1;
            let mut left = speed;
            while let Some((s, p)) = self.next_random_tick(&mut scatter, c, bottom, &mut left) {
                grow::random_tick(self, s, p);
                // Lava is both a block and a fluid and gets two turns.
                if s.is_lava() {
                    grow::random_tick(self, s, p);
                }
            }
        }
    }

    /// `tickPrecipitation`.
    fn freeze_or_snow(&mut self, p: BlockPos) {
        let top = BlockPos::new(p.x, self.height(Height::MotionBlocking, p), p.z);
        let below = top.rel(Dir::Down);
        if self.freezes(below) {
            self.set_all(below, default_state(block::ICE));
        }
        if !self.env.raining {
            return;
        }
        let most = self.env.rules.snow_height;
        if most > 0 && self.snow_settles(top) {
            let s = self.get(top);
            if s.is(block::SNOW) {
                let layers = s.val(Prop::Layers) as i32;
                if layers < most.min(8) {
                    let new = s.with(Prop::Layers, layers as u8 + 1);
                    self.push_entities_up(top, s, new);
                    self.set_all(top, new);
                }
            } else {
                self.set_all(top, default_state(block::SNOW));
            }
        }
        match self.weather_at(below) {
            Fall::None => {}
            f => self.fill_cauldron(below, f),
        }
    }

    /// Water that would turn into ice, at the edge of other water or not.
    /// The biome is that of another place: Mojang asks for the one of the block above.
    pub(crate) fn may_freeze(&self, p: BlockPos, biome: BlockPos) -> bool {
        let s = self.get(p);
        s.is_liquid_block() && s.is_water_source() && self.block_light(p) < 10 && {
            let b = self.climate(biome);
            vs_gen::temperature::is_cold(b.temperature, b.patchy, p.x, p.y, p.z)
        }
    }

    fn freezes(&self, p: BlockPos) -> bool {
        self.may_freeze(p, p.rel(Dir::Up)) && !Dir::HORIZONTAL.iter().all(|d| self.get(p.rel(*d)).is_water())
    }

    pub(crate) fn snow_settles(&self, p: BlockPos) -> bool {
        let s = self.get(p);
        self.inside(p.y)
            && (s.is_air() || s.is(block::SNOW))
            && self.weather_at(p) == Fall::Snow
            && self.block_light(p) < 10
            && self.can_survive(default_state(block::SNOW), p)
    }

    fn fill_cauldron(&mut self, p: BlockPos, f: Fall) {
        let s = self.get(p);
        let (chance, full) = if f == Fall::Rain { (0.05, block::WATER_CAULDRON) } else { (0.1, block::POWDER_SNOW_CAULDRON) };
        match s.kind() {
            Kind::CauldronBlock => {
                if self.rng.next_float() < chance {
                    self.set_all(p, default_state(full));
                    self.notice(vs_data::ids::game_event::BLOCK_CHANGE, p);
                }
            }
            Kind::LayeredCauldronBlock => {
                if self.rng.next_float() < chance && s.val(Prop::Level) != 3 && s.is(full) {
                    self.set_all(p, s.with(Prop::Level, s.val(Prop::Level) + 1));
                    self.notice(vs_data::ids::game_event::BLOCK_CHANGE, p);
                }
            }
            _ => {}
        }
    }

    /// `tickThunder`: maybe lightning.
    /// Whether something came down.
    pub(crate) fn thunder(&mut self, c: ChunkPos) -> bool {
        if !self.env.raining || !self.env.thundering || self.random(100_000) != 0 {
            return false;
        }
        let p = self.spot(c, 0, 15);
        let p = self.lightning_target(p);
        if !self.rains_at(p) {
            return false;
        }
        let odds = mob::local_difficulty(self) as f64 * 0.01;
        let rod = matches!(self.get(p.rel(Dir::Down)).kind(), Kind::LightningRodBlock | Kind::WeatheringLightningRodBlock);
        let trap = self.env.rules.spawn_mobs && self.rng.next_double() < odds && !rod;
        let at = p.center();
        let at = [at[0], p.y as f64, at[2]];
        if trap {
            mob::spawn_trap(self, at);
        }
        bolt::lightning(self, at, trap);
        true
    }

    fn lightning_target(&mut self, p: BlockPos) -> BlockPos {
        let top = BlockPos::new(p.x, self.height(Height::MotionBlocking, p), p.z);
        if let Some(rod) = self.nearest_rod(top) {
            return rod.rel(Dir::Up);
        }
        let c = top.corner();
        let b = widen([c[0], c[1], c[2], c[0] + 1.0, self.high() as f64 + 1.0, c[2] + 1.0], 3.0);
        let found = self.entities.find(&b, |e| e.info().is_living() && e.alive() && !e.is_dead() && self.sees_sky(e.block()) && overlap(&e.aabb(), &b));
        if !found.is_empty() {
            let i = self.random(found.len() as i32) as usize;
            if let Some(e) = self.entities.get(found[i]) {
                return e.block();
            }
        }
        if top.y == self.low() - 1 { top.add(0, 2, 0) } else { top }
    }

    /// The closest lightning rod under the open sky within 128 blocks.
    fn nearest_rod(&self, p: BlockPos) -> Option<BlockPos> {
        let far = |q: &BlockPos| (q.x - p.x).pow(2) + (q.y - p.y).pow(2) + (q.z - p.z).pow(2);
        let mut best: Option<BlockPos> = None;
        for x in (p.x - 128) >> 4..=(p.x + 128) >> 4 {
            for z in (p.z - 128) >> 4..=(p.z + 128) >> 4 {
                let Some(c) = self.chunks.get(&ChunkPos::new(x, z)) else { continue };
                let rod = |s: State| matches!(s.kind(), Kind::LightningRodBlock | Kind::WeatheringLightningRodBlock);
                if !c.sections.iter().any(|s| s.may_contain(rod)) {
                    continue;
                }
                for i in 0..256 {
                    let y = c.height(Height::WorldSurface, i & 15, i >> 4) - 1;
                    let q = BlockPos::new(x * 16 + (i as i32 & 15), y, z * 16 + (i as i32 >> 4));
                    if rod(self.get(q)) && far(&q) <= 128 * 128 && best.is_none_or(|b| far(&q) < far(&b)) {
                        best = Some(q);
                    }
                }
            }
        }
        best
    }
}

/// The trap horse of a thunderstorm.
pub const TRAP: u16 = entity::SKELETON_HORSE;
