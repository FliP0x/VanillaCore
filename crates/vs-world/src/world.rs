//! One island of the world: everything a worker needs to simulate it alone.

use crate::chunk::Chunk;
use crate::light::{Layer, LightQueues, Window, changes_light};
use crate::entity::{Entities, mob};
use crate::pos::{BlockPos, ChunkPos, Dir, MAX_Y, MIN_Y, PosExt};
use crate::blocks::{signal, survive};
use crate::item::{Stack, Value};
use crate::loot::{Case, Who};
use crate::schedule::Running;
use crate::update::{Events, Updates};
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::VecDeque;
use vs_data::ids::{Kind, entity, play_out};
use vs_data::{AIR, Dimension, State};
use vs_math::random::{LegacyRandom, RandomSource, XoroshiroRandom};
use vs_net::Writer;
use vs_net::nbt::Nbt;

/// State shared by the whole dimension, copied to every island at the start of a tick.
#[derive(Clone, Debug)]
pub struct Env {
    pub dimension: Dimension,
    pub game_time: i64,
    pub day_time: i64,
    pub seed: i64,
    pub spawn: BlockPos,
    pub raining: bool,
    pub thundering: bool,
    pub difficulty: i32,
    pub rules: Rules,
    /// How far the weather has turned, from 0 to 1.
    pub rain: f32,
    pub thunder: f32,
    /// Milliseconds since the server started, for measuring connections.
    pub now: i64,
    /// Whether players may use the sorting mod, and AppleSkin gets exact numbers.
    pub sorting: bool,
    /// Everything else that can be switched.
    pub set: std::sync::Arc<crate::settings::Settings>,
    pub achievements: bool,
    pub appleskin: bool,
    /// Whether changes are written down, and players hear what became of the things they dropped as they died.
    pub history: bool,
    pub death_info: bool,
    /// Shapes the borders between biomes.
    pub zoom: i64,
}

impl Default for Env {
    fn default() -> Self {
        Self {
            dimension: Dimension::Overworld,
            game_time: 0,
            day_time: 1000,
            seed: 0,
            spawn: BlockPos::new(0, 64, 0),
            raining: false,
            thundering: false,
            difficulty: 2,
            rules: Rules::default(),
            rain: 0.0,
            thunder: 0.0,
            sorting: true,
            set: std::sync::Arc::default(),
            achievements: true,
            appleskin: true,
            history: true,
            death_info: true,
            now: 0,
            zoom: 0,
        }
    }
}

/// Game rules that the simulation asks for.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub random_tick_speed: i32,
    pub block_drops: bool,
    pub entity_drops: bool,
    pub mob_drops: bool,
    pub spawn_mobs: bool,
    pub spawn_wardens: bool,
    pub mob_griefing: bool,
    pub tnt_explodes: bool,
    pub advance_time: bool,
    pub advance_weather: bool,
    pub keep_inventory: bool,
    pub natural_regeneration: bool,
    pub fall_damage: bool,
    pub fire_damage: bool,
    pub drowning_damage: bool,
    pub freeze_damage: bool,
    pub pvp: bool,
    /// How near a player must be for fire to spread. Negative means it always spreads.
    pub fire_spread_radius: i32,
    pub snow_height: i32,
    pub sleeping_percentage: i32,
    /// Ticks players have to stand in a Nether portal, also in creative mode.
    pub portal_delay: i32,
    pub portal_delay_creative: i32,
    pub enter_nether: bool,
    pub spread_vines: bool,
    pub spawner_blocks_work: bool,
    pub raids: bool,
    /// Some events are heard everywhere.
    pub global_sounds: bool,
    pub spawn_phantoms: bool,
    pub spawn_patrols: bool,
    pub spawn_traders: bool,
    pub universal_anger: bool,
    /// Mobs stop being angry at players who have died.
    pub forgive_dead_players: bool,
    pub locator_bar: bool,
    pub pearls_vanish: bool,
    pub immediate_respawn: bool,
    pub respawn_radius: i32,
    pub limited_crafting: bool,
    pub lava_sources: bool,
    pub water_sources: bool,
    /// Whether explosions destroy part of what they break loose.
    pub block_decay: bool,
    pub mob_decay: bool,
    pub tnt_decay: bool,
    pub shots_break: bool,
    pub show_deaths: bool,
    pub show_advancements: bool,
    /// Together with `spawn_mobs`.
    pub spawn_monsters: bool,
    /// How many creatures fit into one spot before they get hurt. Zero means any number.
    pub max_cramming: i32,
    /// How many blocks one command may change.
    pub max_changes: i32,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            random_tick_speed: 3,
            block_drops: true,
            entity_drops: true,
            mob_drops: true,
            spawn_mobs: true,
            spawn_wardens: true,
            mob_griefing: true,
            tnt_explodes: true,
            advance_time: true,
            advance_weather: true,
            keep_inventory: false,
            natural_regeneration: true,
            fall_damage: true,
            fire_damage: true,
            drowning_damage: true,
            freeze_damage: true,
            pvp: true,
            fire_spread_radius: 128,
            snow_height: 1,
            sleeping_percentage: 100,
            portal_delay: 80,
            portal_delay_creative: 0,
            enter_nether: true,
            spread_vines: true,
            spawner_blocks_work: true,
            raids: true,
            global_sounds: true,
            spawn_phantoms: true,
            spawn_patrols: true,
            spawn_traders: true,
            universal_anger: false,
            forgive_dead_players: true,
            locator_bar: true,
            pearls_vanish: true,
            immediate_respawn: false,
            respawn_radius: 10,
            limited_crafting: false,
            lava_sources: false,
            water_sources: true,
            block_decay: true,
            mob_decay: true,
            tnt_decay: false,
            shots_break: true,
            show_deaths: true,
            show_advancements: true,
            spawn_monsters: true,
            max_cramming: 24,
            max_changes: 32768,
        }
    }
}

/// A game rule by its name.
pub enum Rule<'a> {
    Flag(&'a mut bool),
    Number(&'a mut i32),
}

impl Rules {
    /// `isSpawningMonsters`.
    pub fn monsters(&self) -> bool {
        self.spawn_mobs && self.spawn_monsters
    }

    pub fn named(&mut self, name: &str) -> Option<Rule<'_>> {
        Some(Rule::Flag(match name {
            "allow_entering_nether_using_portals" => &mut self.enter_nether,
            "block_drops" => &mut self.block_drops,
            "entity_drops" => &mut self.entity_drops,
            "mob_drops" => &mut self.mob_drops,
            "spawn_mobs" => &mut self.spawn_mobs,
            "spawn_wardens" => &mut self.spawn_wardens,
            "mob_griefing" => &mut self.mob_griefing,
            "tnt_explodes" => &mut self.tnt_explodes,
            "advance_time" => &mut self.advance_time,
            "advance_weather" => &mut self.advance_weather,
            "keep_inventory" => &mut self.keep_inventory,
            "natural_health_regeneration" => &mut self.natural_regeneration,
            "fall_damage" => &mut self.fall_damage,
            "fire_damage" => &mut self.fire_damage,
            "drowning_damage" => &mut self.drowning_damage,
            "freeze_damage" => &mut self.freeze_damage,
            "pvp" => &mut self.pvp,
            "spread_vines" => &mut self.spread_vines,
            "spawner_blocks_work" => &mut self.spawner_blocks_work,
            "raids" => &mut self.raids,
            "global_sound_events" => &mut self.global_sounds,
            "spawn_phantoms" => &mut self.spawn_phantoms,
            "spawn_patrols" => &mut self.spawn_patrols,
            "spawn_wandering_traders" => &mut self.spawn_traders,
            "universal_anger" => &mut self.universal_anger,
            "forgive_dead_players" => &mut self.forgive_dead_players,
            "locator_bar" => &mut self.locator_bar,
            "ender_pearls_vanish_on_death" => &mut self.pearls_vanish,
            "immediate_respawn" => &mut self.immediate_respawn,
            "limited_crafting" => &mut self.limited_crafting,
            "lava_source_conversion" => &mut self.lava_sources,
            "water_source_conversion" => &mut self.water_sources,
            "block_explosion_drop_decay" => &mut self.block_decay,
            "mob_explosion_drop_decay" => &mut self.mob_decay,
            "tnt_explosion_drop_decay" => &mut self.tnt_decay,
            "projectiles_can_break_blocks" => &mut self.shots_break,
            "show_death_messages" => &mut self.show_deaths,
            "show_advancement_messages" => &mut self.show_advancements,
            "spawn_monsters" => &mut self.spawn_monsters,
            _ => {
                return Some(Rule::Number(match name {
                    "random_tick_speed" => &mut self.random_tick_speed,
                    "players_nether_portal_default_delay" => &mut self.portal_delay,
                    "players_nether_portal_creative_delay" => &mut self.portal_delay_creative,
                    "players_sleeping_percentage" => &mut self.sleeping_percentage,
                    "max_snow_accumulation_height" => &mut self.snow_height,
                    "fire_spread_radius_around_player" => &mut self.fire_spread_radius,
                    "max_entity_cramming" => &mut self.max_cramming,
                    "respawn_radius" => &mut self.respawn_radius,
                    "max_block_modifications" => &mut self.max_changes,
                    _ => return None,
                }));
            }
        }))
    }
}

impl Env {
    /// The state of a new world.
    pub fn new(seed: i64) -> Self {
        Self { seed, zoom: vs_gen::terrain::zoom_seed(seed), ..Self::default() }
    }

    pub fn time_of_day(&self) -> i64 {
        self.day_time.rem_euclid(24000)
    }

    /// Night-time from the `day` timeline, for things that switch at dusk.
    fn between(&self, from: i64, to: i64) -> bool {
        self.dimension == Dimension::Overworld && (from..to).contains(&self.time_of_day())
    }

    pub fn creaking_active(&self) -> bool {
        self.between(12600, 23401)
    }

    pub fn eyeblossoms_open(&self) -> bool {
        self.between(12600, 23401)
    }

    pub fn monsters_burn(&self) -> bool {
        self.dimension == Dimension::Overworld && !self.between(12542, 23460)
    }

    /// The same as another world of this server sees it.
    pub fn of(&self, dimension: Dimension) -> Self {
        let e = Self { dimension, ..self.clone() };
        if dimension == Dimension::Overworld { e } else { Self { raining: false, thundering: false, rain: 0.0, thunder: 0.0, ..e } }
    }

    /// Lava runs further and faster, and water turns to steam.
    #[inline]
    pub fn is_hot(&self) -> bool {
        self.dimension == Dimension::Nether
    }

    /// `skyDarken`: how much weaker the sky is than at noon.
    pub fn sky_darken(&self) -> i32 {
        match self.dimension {
            Dimension::Overworld => {}
            Dimension::Nether => return 11,
            Dimension::End => return 0,
        }
        let t = self.time_of_day() as f32;
        const NIGHT: f32 = 0.266_666_68;
        let day = match t {
            133.0..=11867.0 => 1.0,
            11867.0..13670.0 => 1.0 + (NIGHT - 1.0) * ((t - 11867.0) / 1803.0),
            13670.0..=22330.0 => NIGHT,
            _ => NIGHT + (1.0 - NIGHT) * (if t < 133.0 { t + 1670.0 } else { t - 22330.0 } / 1803.0),
        };
        let mix = |v: f32, by: f32, much: f32| v + by * much * (NIGHT - v);
        let day = mix(day, self.rain - self.thunder, 0.3125);
        let day = mix(day, self.thunder, 0.527_343_75);
        (15.0 - 15.0 * day) as i32
    }

    /// Dark enough for players to sleep.
    pub fn is_dark(&self) -> bool {
        self.dimension == Dimension::Overworld && self.sky_darken() >= 4
    }
}

/// Who gets a packet.
#[derive(Clone, Debug)]
pub enum To {
    Near { except: Option<i32>, at: [f64; 3], range: f64 },
    These(Vec<i32>),
    All,
    /// Everyone on the server hears this level event.
    Loud { kind: i32, at: BlockPos, home: vs_data::Dimension },
    /// All players of this island, for news that every island gets.
    Here,
    /// Everyone who has this chunk.
    Chunk(ChunkPos),
}

/// A packet on its way to some players.
#[derive(Clone, Debug)]
pub struct Shout {
    pub to: To,
    pub packet: Writer,
}

pub struct World {
    pub env: Env,
    pub chunks: FxHashMap<ChunkPos, Box<Chunk>>,
    pub rng: LegacyRandom,
    /// Blocks whose light properties changed and still need a light update.
    pub(crate) dark: Vec<BlockPos>,
    queues: LightQueues,
    pub(crate) updates: Updates,
    pub(crate) events: Events,
    pub(crate) tick_order: i64,
    /// Chunks with waiting ticks.
    pub(crate) block_chunks: FxHashSet<ChunkPos>,
    pub(crate) fluid_chunks: FxHashSet<ChunkPos>,
    pub(crate) running_blocks: Running,
    pub(crate) running_fluids: Running,
    /// Block entities that tick, in order.
    pub(crate) tickers: Vec<(BlockPos, u32)>,
    pub(crate) new_tickers: Vec<(BlockPos, u32)>,
    pub(crate) next_ticker: u32,
    pub(crate) sound_seed: i64,
    /// Set while redstone dust looks for power from anything but dust.
    pub(crate) wires_silent: bool,
    /// True from block ticks to block events.
    pub(crate) in_block_phase: bool,
    pub(crate) torch_toggles: VecDeque<(BlockPos, i64)>,
    /// Chunks with blocks to send.
    pub changed_chunks: Vec<ChunkPos>,
    pub shouts: Vec<Shout>,
    /// Packets for players who were busy when the others got theirs.
    pub(crate) missed: Vec<(i32, Shout)>,
    /// Random streams of the loot tables used so far.
    pub(crate) sequences: Sequences,
    pub entities: Entities,
    /// Set while a piston pushes entities this way, so its own blocks let them through.
    pub(crate) pushing: Option<Dir>,
    /// Number of block entities being moved by pistons.
    pub(crate) moving_blocks: usize,
    /// Mojang's generator for random positions in chunks.
    pub(crate) scatter: i32,
    later: Vec<i32>,
    /// Entities from files whose other half is still missing.
    pub(crate) links: Vec<(i32, crate::save::entity::Link, u128)>,
    /// Blocks whose collision shape changed, for mobs on their way.
    pub(crate) path_news: Vec<BlockPos>,
    /// Where structures are. `None` in flat worlds.
    pub structures: Option<std::sync::Arc<crate::structure::Structures>>,
    pub maps: crate::maps::Shared,
    /// Entities that want to go to another dimension.
    pub(crate) trips: Vec<crate::travel::Trip>,
    /// Chunks that stay awake for a while because something came through a portal.
    pub(crate) tickets: std::sync::Arc<Vec<(ChunkPos, i32)>>,
    /// Claims and parties.
    pub land: std::sync::Arc<crate::claims::Land>,
    pub raids: crate::raid::Raids,
    /// On the island in the middle of the End.
    pub fight: Option<Box<crate::fight::Fight>>,
    pub(crate) ears: crate::sculk::Ears,
    /// The player whose packet is being worked on.
    pub(crate) actor: Option<crate::sculk::Cause>,
    pub(crate) blow: Option<crate::player::Blow>,
    /// Who is behind what changes now, if that is to be remembered, and what has changed in this tick.
    pub(crate) hand: Option<crate::journal::Hand>,
    pub(crate) journal: Vec<crate::journal::Entry>,
    /// News for Discord.
    pub(crate) posts: Vec<(crate::discord::About, String)>,
    /// Items that players lost by dying in this tick.
    /// Who killed something, for the rankings.
    pub(crate) slain: Vec<i32>,
    /// What shops have sold.
    pub(crate) sales: Vec<crate::shops::Sale>,
    pub(crate) losses: Vec<crate::losses::Loss>,
    /// Time spent on each chunk, while somebody wants to know.
    pub(crate) meter: Option<crate::heat::Meter>,
    /// What piglins and hoglins still have to react to.
    pub(crate) upset: Vec<crate::entity::ai::nether::Upset>,
    /// Set while new chunks are decorated, before they become part of a running world.
    pub(crate) making: Option<Box<crate::making::Making>>,
    /// Which squares of chunks the island covers, and how many chunks are in each.
    pub(crate) cells: FxHashMap<crate::islands::Cell, u32>,
    /// Whether chunks have gone, so that the rest may have come apart.
    pub(crate) loose: bool,
    /// New chunks to be added at the start of the tick.
    pub(crate) arrivals: Vec<crate::nursery::Loaded>,
    /// Whether there are other islands.
    pub(crate) many: bool,
    /// Packets that players on other islands may need as well.
    pub(crate) afar: Vec<Shout>,
    /// Whom ender pearls bring here from other dimensions, and whether they have to wait at portals afterwards.
    /// What players did in this tick.
    pub(crate) feats: Vec<(i32, crate::advance::Feat)>,
    /// The same for all players in a box.
    pub(crate) feats_near: Vec<(crate::geo::Aabb, crate::advance::Feat)>,
    /// What flies and hits something just now, and what somebody holds who strikes: they are out of the world meanwhile.
    pub(crate) flies: Option<(i32, u16)>,
    pub(crate) wields: Option<(i32, u16, i32)>,
    pub(crate) landed: Vec<(i32, [f64; 3], bool)>,
    pub(crate) errands: Vec<crate::islands::Errand>,
    pub everyone: crate::islands::Everyone,
    /// Mobs on this island at the last count, and on all others.
    pub(crate) crowd: crate::islands::Crowd,
    pub(crate) others: crate::islands::Crowd,
    /// Mobs that keep others of their kind away, here and on the other islands.
    pub(crate) charges: Vec<(BlockPos, f64)>,
    pub(crate) far_charges: Vec<(BlockPos, f64)>,
    /// Where players were when the active chunks were last marked.
    pub(crate) centers: Option<Vec<ChunkPos>>,
    /// How far around them the world moved in the last tick.
    pub(crate) reach: i32,
    /// Whether players need other chunks than those asked for last.
    pub(crate) want: bool,
    /// How long the last tick took.
    pub took: std::time::Duration,
    /// Chunks whose blocks changed, while somebody keeps account.
    pub(crate) touched: Option<FxHashSet<ChunkPos>>,
    /// Tries everything, even what is known to come to nothing.
    #[cfg(test)]
    pub(crate) thorough: bool,
    /// Threads that take parts of the work. The result never depends on them.
    pub helpers: Option<std::sync::Arc<vs_sched::pool::Pool>>,
}

#[derive(Clone, Default)]
pub(crate) struct Sequences(FxHashMap<&'static str, XoroshiroRandom>);

impl Sequences {
    pub fn remove(&mut self, name: &str) -> Option<XoroshiroRandom> {
        self.0.remove(name)
    }

    pub fn insert(&mut self, name: &'static str, r: XoroshiroRandom) {
        self.0.insert(name, r);
    }
}

impl World {
    pub fn new(env: Env, seed: i64) -> Self {
        Self {
            env,
            chunks: FxHashMap::default(),
            rng: LegacyRandom::new(seed),
            dark: Vec::new(),
            queues: LightQueues::default(),
            updates: Updates::default(),
            events: Events::default(),
            tick_order: 0,
            block_chunks: FxHashSet::default(),
            fluid_chunks: FxHashSet::default(),
            running_blocks: Running::default(),
            running_fluids: Running::default(),
            tickers: Vec::new(),
            new_tickers: Vec::new(),
            next_ticker: 0,
            sound_seed: seed,
            wires_silent: false,
            in_block_phase: false,
            torch_toggles: VecDeque::new(),
            changed_chunks: Vec::new(),
            shouts: Vec::new(),
            missed: Vec::new(),
            sequences: Sequences::default(),
            entities: Entities::new(seed ^ 0x5DEE_CE66),
            pushing: None,
            moving_blocks: 0,
            scatter: seed as i32,
            later: Vec::new(),
            links: Vec::new(),
            path_news: Vec::new(),
            making: None,
            structures: None,
            maps: Default::default(),
            trips: Vec::new(),
            tickets: Default::default(),
            land: Default::default(),
            raids: Default::default(),
            fight: None,
            ears: Default::default(),
            actor: None,
            blow: None,
            hand: None,
            journal: Vec::new(),
            posts: Vec::new(),
            slain: Vec::new(),
            sales: Vec::new(),
            losses: Vec::new(),
            meter: None,
            upset: Vec::new(),
            cells: FxHashMap::default(),
            loose: false,
            arrivals: Vec::new(),
            many: false,
            afar: Vec::new(),
            feats: Vec::new(),
            feats_near: Vec::new(),
            flies: None,
            wields: None,
            landed: Vec::new(),
            errands: Vec::new(),
            everyone: Default::default(),
            crowd: Default::default(),
            others: Default::default(),
            charges: Vec::new(),
            far_charges: Vec::new(),
            centers: None,
            reach: 0,
            want: true,
            took: Default::default(),
            touched: None,
            #[cfg(test)]
            thorough: false,
            helpers: None,
        }
    }

    #[inline]
    pub(crate) fn thorough(&self) -> bool {
        #[cfg(test)]
        return self.thorough;
        #[cfg(not(test))]
        false
    }

    /// Asks something about many things, on several threads if there are enough of them. The answers keep the order.
    pub(crate) fn ask_all<T: Sync, R: Send>(&self, items: &[T], size: usize, ask: impl Fn(&World, &T) -> R + Sync) -> Vec<R> {
        match &self.helpers {
            Some(h) if items.len() > size => h.map(items, size, |i| ask(self, i)),
            _ => items.iter().map(|i| ask(self, i)).collect(),
        }
    }

    /// The lowest height for blocks.
    #[inline]
    pub fn low(&self) -> i32 {
        self.env.dimension.min_y()
    }

    /// The first height above all blocks.
    #[inline]
    pub fn high(&self) -> i32 {
        self.env.dimension.max_y()
    }

    /// Whether there can be blocks at this height.
    #[inline]
    pub fn inside(&self, y: i32) -> bool {
        (self.low()..self.high()).contains(&y)
    }

    #[inline]
    pub fn chunk(&self, p: BlockPos) -> Option<&Chunk> {
        self.chunks.get(&p.chunk()).map(|c| &**c)
    }

    /// The block at a position. Unloaded positions and those outside the build height read as air.
    #[inline]
    pub fn get(&self, p: BlockPos) -> State {
        if !(MIN_Y..MAX_Y).contains(&p.y) {
            return AIR;
        }
        self.chunk(p).map_or(AIR, |c| c.get(p.x as usize & 15, p.y, p.z as usize & 15))
    }

    /// A random number from 0 up to but not including `n`.
    #[inline]
    pub fn random(&mut self, n: i32) -> i32 {
        self.rng.next_int_bounded(n)
    }

    /// The brighter of block light and sky light, with the sky dimmed by `darken`.
    pub fn raw_brightness(&self, p: BlockPos, darken: i32) -> i32 {
        let Some(c) = self.chunk(p) else { return if self.env.dimension.has_sky() { (15 - darken).max(0) } else { 0 } };
        let (x, z) = (p.x as usize & 15, p.z as usize & 15);
        (c.light(Layer::Sky, x, p.y, z) as i32 - darken).max(c.light(Layer::Block, x, p.y, z) as i32)
    }

    #[inline]
    pub fn can_survive(&self, s: State, p: BlockPos) -> bool {
        survive::can_survive(self, s, p)
    }

    #[inline]
    pub fn has_signal(&self, p: BlockPos) -> bool {
        signal::powered(self, p)
    }

    #[inline]
    pub fn loaded(&self, p: BlockPos) -> bool {
        self.chunks.contains_key(&p.chunk())
    }

    /// Changes a block without any consequences other than light and height maps. Returns the previous
    /// state, or `None` if nothing changed.
    pub fn put(&mut self, p: BlockPos, s: State) -> Option<State> {
        if !self.inside(p.y) {
            return None;
        }
        let old = self.chunks.get_mut(&p.chunk())?.set(p.x as usize & 15, p.y, p.z as usize & 15, s);
        if let Some(t) = &mut self.touched {
            t.insert(p.chunk());
        }
        if old == s {
            return None;
        }
        if old.info().collision != s.info().collision {
            self.path_news.push(p);
        }
        if changes_light(old, s) {
            self.dark.push(p);
        }
        if self.hand.is_some() && !old.is(s.block()) {
            self.remember(p, old, s);
        }
        Some(old)
    }

    /// Adds a chunk that has been lit on its own, and lets light cross its borders.
    pub fn add_chunk(&mut self, c: Box<Chunk>) {
        let pos = c.pos;
        if !c.block_ticks.is_empty() {
            self.block_chunks.insert(pos);
        }
        if !c.fluid_ticks.is_empty() {
            self.fluid_chunks.insert(pos);
        }
        let mut ticking: Vec<_> = c.entities.iter().filter(|e| e.1.ticker > 0).map(|(k, e)| (e.ticker, *k)).collect();
        ticking.sort_unstable();
        self.chunks.insert(pos, c);
        let c = self.chunks.get_mut(&pos).expect("just added");
        for (_, k) in ticking {
            self.next_ticker += 1;
            c.entities.get_mut(&k).expect("listed above").ticker = self.next_ticker;
            self.new_tickers.push((c.unkey(k), self.next_ticker));
        }
        self.with_window(pos, |w| w.join_edges());
    }

    /// Takes a chunk and everything in it out of the world.
    pub fn remove_chunk(&mut self, pos: ChunkPos) -> Option<(Box<Chunk>, Vec<vs_net::nbt::Nbt>)> {
        let mut c = self.chunks.remove(&pos)?;
        let cell = crate::islands::cell(pos);
        if let Some(n) = self.cells.get_mut(&cell) {
            *n -= 1;
            if *n == 0 {
                self.cells.remove(&cell);
                self.loose = true;
            }
        }
        self.centers = None;
        let entities = self.save_entities(pos);
        for id in self.entities.in_chunk(pos) {
            if self.entities.get(id).is_some_and(|e| e.player().is_none()) {
                self.remove_entity(id);
            }
        }
        self.block_chunks.remove(&pos);
        self.fluid_chunks.remove(&pos);
        self.changed_chunks.retain(|p| *p != pos);
        self.dark.retain(|p| p.chunk() != pos);
        c.changed.clear();
        Some((c, entities))
    }

    /// Runs `f` with the 3x3 chunks around `center`.
    fn with_window(&mut self, center: ChunkPos, f: impl FnOnce(&mut Window)) {
        let at = |i: i32| ChunkPos::new(center.x + i % 3 - 1, center.z + i / 3 - 1);
        // Taking the chunks out of the map gives plain mutable access to all nine at once.
        let mut taken: [Option<Box<Chunk>>; 9] = std::array::from_fn(|i| self.chunks.remove(&at(i as i32)));
        f(&mut Window { chunks: taken.each_mut().map(|c| c.as_deref_mut()), queues: &mut self.queues });
        for c in taken.into_iter().flatten() {
            self.chunks.insert(c.pos, c);
        }
    }

    /// Brings light up to date with all block changes so far.
    pub fn update_light(&mut self) {
        while let Some(first) = self.dark.first() {
            let center = first.chunk();
            let mut group = Vec::new();
            self.dark.retain(|p| {
                let here = p.chunk() == center;
                if here {
                    group.push((p.x - center.x * 16 + 16, p.y, p.z - center.z * 16 + 16));
                }
                !here
            });
            self.with_window(center, |w| w.blocks_changed(&group));
        }
    }
}

/// The game tick.
impl World {
    /// Runs one tick of this island in Vanilla's order. The clocks in `env` have already moved on.
    pub fn tick(&mut self) {
        self.update_light();
        self.in_block_phase = true;
        self.run_scheduled(false);
        self.run_scheduled(true);
        self.tick_raids();
        self.tick_chunks();
        self.deliver();
        self.show_changes();
        self.track_entities();
        self.run_events();
        self.in_block_phase = false;
        self.tick_fight();
        self.tick_entities();
        self.path_news.clear();
        self.tick_block_entities();
        for id in self.entities.players.clone() {
            self.with_entity(id, |w, e| crate::player::late_tick(e, w));
        }
        self.settle_feats();
        for id in self.entities.players.clone() {
            self.with_entity(id, |w, e| crate::advance::tell(e, w));
        }
        for id in std::mem::take(&mut self.later) {
            self.remove_entity(id);
        }
        self.deliver();
    }

    /// Removes an entity once nothing works on it any more.
    pub fn remove_later(&mut self, id: i32) {
        if let Some(e) = self.entities.get_mut(id) {
            e.removed = true;
        }
        self.later.push(id);
    }

    /// Tells players about changed blocks and light.
    fn show_changes(&mut self) {
        for pos in std::mem::take(&mut self.changed_chunks) {
            let Some(c) = self.chunks.get_mut(&pos) else { continue };
            let mut keys = std::mem::take(&mut c.changed);
            keys.sort_unstable();
            keys.dedup();
            let c = &self.chunks[&pos];
            let mut out = Vec::new();
            for group in keys.chunk_by(|a, b| a >> 12 == b >> 12) {
                if let [one] = group {
                    let p = c.unkey(*one);
                    let mut w = Writer::packet(play_out::BLOCK_UPDATE);
                    w.pos(p.x, p.y, p.z).varint(self.get(p).0 as i32);
                    out.push(w);
                } else {
                    let y = (MIN_Y >> 4) + (group[0] >> 12) as i32;
                    let mut w = Writer::packet(play_out::SECTION_BLOCKS_UPDATE);
                    w.i64((pos.x as i64 & 0x3F_FFFF) << 42 | (pos.z as i64 & 0x3F_FFFF) << 20 | y as i64 & 0xF_FFFF);
                    w.varint(group.len() as i32);
                    for k in group {
                        let s = self.get(c.unkey(*k)).0 as i64;
                        // The section keeps y, z, x; the packet wants x, z, y.
                        w.varlong(s << 12 | ((*k & 15) << 8 | *k & 0xF0 | *k >> 8 & 15) as i64);
                    }
                    out.push(w);
                }
                for k in group {
                    let p = c.unkey(*k);
                    if self.get(p).has_block_entity() {
                        out.extend(self.block_entity_packet(p));
                    }
                }
            }
            self.shouts.extend(out.into_iter().map(|packet| Shout { to: To::Chunk(pos), packet }));
        }
        let lit: Vec<ChunkPos> = self.chunks.values().filter(|c| c.light_changed != [0; 2]).map(|c| c.pos).collect();
        for pos in lit {
            let Some(c) = self.chunks.get_mut(&pos) else { continue };
            let masks = std::mem::take(&mut c.light_changed);
            // Clients work out light themselves, except where they lack the chunk it comes from.
            let edge = |id: &i32| self.entities.get(*id).and_then(|e| e.player()).is_some_and(|p| p.has_edge(pos));
            let to: Vec<i32> = self.entities.players.iter().copied().filter(edge).collect();
            if to.is_empty() {
                continue;
            }
            let c = &self.chunks[&pos];
            let mut w = Writer::packet(play_out::LIGHT_UPDATE);
            w.varint(pos.x).varint(pos.z);
            c.write_light(&mut w, masks);
            self.shouts.push(Shout { to: To::These(to), packet: w });
        }
        self.deliver();
    }

    /// The packet that shows clients what a block entity holds, for kinds they learn about when it changes.
    pub fn block_entity_packet(&self, p: BlockPos) -> Option<Writer> {
        if !crate::block_entity::type_of(self.get(p)).is_some_and(crate::block_entity::shows_changes) {
            return None;
        }
        let (kind, nbt) = self.shown_block_entity(p)?;
        let mut w = Writer::packet(play_out::BLOCK_ENTITY_DATA);
        w.pos(p.x, p.y, p.z).varint(kind);
        Nbt::from(nbt).write(&mut w);
        Some(w)
    }

    /// Sends a block entity to everyone who sees it.
    pub fn show_block_entity(&mut self, p: BlockPos) {
        if let Some(packet) = self.block_entity_packet(p) {
            self.shouts.push(Shout { to: To::Chunk(p.chunk()), packet });
        }
    }

    /// `ServerLevel.sendParticles`.
    pub fn particles(&mut self, kind: impl Into<i32>, at: [f64; 3], count: i32, spread: [f64; 3], speed: f64) {
        self.particles_with(kind, |_| {}, at, count, spread, speed);
    }

    /// Particles made of a block.
    pub fn block_particles(&mut self, kind: impl Into<i32>, s: State, at: [f64; 3], count: i32, spread: [f64; 3], speed: f64) {
        self.particles_with(kind, |w| _ = w.varint(s.0 as i32), at, count, spread, speed);
    }

    /// Crumbs of an item.
    pub fn item_particles(&mut self, s: &crate::item::Stack, at: [f64; 3], count: i32, spread: [f64; 3], speed: f64) {
        self.particles_with(vs_data::ids::particle::ITEM, |w| _ = w.varint(s.item as i32).varint(1).varint(0).varint(0), at, count, spread, speed);
    }

    /// A spark that flies to `to`.
    pub fn trail_particle(&mut self, at: [f64; 3], to: [f64; 3], colour: i32, time: i32) {
        let more = |w: &mut Writer| {
            to.iter().for_each(|c| _ = w.f64(*c));
            w.i32(colour).varint(time);
        };
        self.particles_with(vs_data::ids::particle::TRAIL, more, at, 1, [0.0; 3], 0.0);
    }

    pub fn particles_with(&mut self, kind: impl Into<i32>, more: impl Fn(&mut Writer), at: [f64; 3], count: i32, spread: [f64; 3], speed: f64) {
        let mut w = Writer::packet(play_out::LEVEL_PARTICLES);
        w.varint(kind.into());
        more(&mut w);
        w.bool(false).bool(false);
        at.iter().for_each(|c| _ = w.f64(*c));
        spread.iter().for_each(|c| _ = w.f32(*c as f32));
        (0..3).for_each(|_| _ = w.f32(speed as f32));
        w.varint(count).varint(0);
        self.shouts.push(Shout { to: To::Near { except: None, at, range: 32.0 }, packet: w });
    }
}

/// Hooks into entities, items and weather.
impl World {
    /// Drops what the block gives when broken without a tool.
    pub fn drop_block(&mut self, s: State, p: BlockPos) {
        // Whatever breaks it, a shulker box keeps what is inside.
        let (kept, pot) = if s.has_block_entity() { (crate::blocks::container::kept(self, p), crate::dig::decorated_drops(self, p)) } else { Default::default() };
        self.drop_block_full(s, p, None, None, kept, pot);
    }

    /// Drops what the block gives when `who` breaks it with `tool`.
    pub fn drop_block_with(&mut self, s: State, p: BlockPos, who: Option<Who>, tool: Option<&Stack>) {
        self.drop_block_full(s, p, who, tool, Vec::new(), Vec::new());
    }

    /// The same for a block that had a block entity: `kept` goes along with the item, `pot` is what else falls out.
    pub fn drop_block_full(&mut self, s: State, p: BlockPos, who: Option<Who>, tool: Option<&Stack>, kept: Vec<(u8, Value)>, pot: Vec<Stack>) {
        let bare = Stack::EMPTY;
        let tool = tool.unwrap_or(&bare);
        let loot = self.block_loot(&Case { state: s, pos: p, tool: Some(tool), this: who, kept, dynamic: pot, ..Case::default() });
        for stack in loot {
            self.pop_item(p, stack);
        }
        self.block_experience(s, p, Some(tool));
    }

    /// `spawnAfterBreak`: experience, and what hides in infested stone.
    pub fn block_experience(&mut self, s: State, p: BlockPos, tool: Option<&Stack>) {
        let (low, high) = match s.kind() {
            Kind::RedStoneOreBlock => (1, 5),
            Kind::SculkSensorBlock | Kind::CalibratedSculkSensorBlock | Kind::SculkShriekerBlock => (5, 5),
            Kind::SpawnerBlock => {
                let n = 15 + self.random(15) + self.random(15);
                if self.env.rules.block_drops {
                    self.spawn_experience(p.center(), n);
                }
                return;
            }
            Kind::InfestedBlock | Kind::InfestedRotatedPillarBlock => {
                if self.env.rules.block_drops && tool.is_none_or(|t| t.enchantment_named("silk_touch") == 0) {
                    let at = [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5];
                    mob::spawn(self, entity::SILVERFISH, at, mob::Why::Other);
                }
                return;
            }
            _ => s.block_info().experience,
        };
        if high <= 0 {
            return;
        }
        let n = if low == high { low } else { self.rng.next_int_between_inclusive(low, high) };
        if n > 0 && tool.is_none_or(|t| t.enchantment_named("silk_touch") == 0) && self.env.rules.block_drops {
            self.spawn_experience(p.center(), n);
        }
    }

    /// `Block.popResource`: an item jumps out of a block.
    pub fn pop_item(&mut self, p: BlockPos, stack: Stack) {
        let mut near = |c: i32| c as f64 + 0.5 + (self.rng.next_double() * 0.5 - 0.25);
        let at = [near(p.x), near(p.y) - 0.125, near(p.z)];
        if self.env.rules.block_drops && !stack.is_empty() {
            self.spawn_item(at, stack);
        }
    }

    pub fn to_dirt(&mut self, s: State, p: BlockPos) {
        let dirt = vs_data::default_state(vs_data::ids::block::DIRT);
        self.push_entities_up(p, s, dirt);
        self.set_all(p, dirt);
        self.notice(vs_data::ids::game_event::BLOCK_CHANGE, p);
    }

    /// Whether a player is near enough for fire to spread.
    pub fn fire_may_spread(&self, p: BlockPos) -> bool {
        let r = self.env.rules.fire_spread_radius;
        r < 0 || self.nearest_player(p.center(), r as f64).is_some()
    }

    /// Humid biomes put out fires sooner.
    pub fn fire_burns_out_faster(&self, p: BlockPos) -> bool {
        self.climate(p).downfall > 0.85
    }
}
