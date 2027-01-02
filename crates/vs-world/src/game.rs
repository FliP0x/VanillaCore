//! The whole server state between network and islands.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use crate::save::Save;
use crate::chunk::Chunk;
use crate::discord::About;
use crate::entity::{Body, Entity};
use crate::islands::{Crowd, Errand};
use crate::making::Maker;
use crate::nursery::{Loaded, Nursery};
use crate::player::{COMPRESSION, Player, Profile, Said, Settings, in_view, within};
use crate::pos::{BlockPos, ChunkPos, Dir, PosExt};
use crate::save::store::Store;
use crate::travel::{Journey, Realm};
use crate::save::writer::{Job, Leaf, SaveThread};
use crate::visitors::Visitors;
use crate::world::{Env, Shout, To, World};
use bytes::Bytes;
use rustc_hash::FxHashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use vs_data::{Dimension, data};
use vs_data::ids::play_out;
use vs_plugin::kit::On;
use vs_net::nbt::{Compound, Nbt};
use vs_math::random::RandomSource;
use vs_net::{Reader, Writer, frame};
use vs_sched::pool::Pool;

/// Identifies a connection for as long as the server runs.
pub type ConnId = u64;

/// What the network tells the game.
pub enum Input {
    Join { conn: ConnId, profile: Profile, settings: Settings, sink: Box<dyn Sink> },
    Packet { conn: ConnId, data: Bytes },
    Leave { conn: ConnId },
}

/// The sending half of a connection.
pub trait Sink: Send {
    /// Queues packets. Returns false once the connection is gone or hopelessly behind.
    fn send(&mut self, packets: Vec<frame::Outgoing>) -> bool;
    /// Whether much of what was sent still waits for the client.
    fn is_behind(&self) -> bool;
    fn close(&mut self);
}

#[derive(Clone, Debug)]
pub struct Config {
    pub settings: crate::settings::Settings,
    /// Where changed settings are kept.
    pub settings_file: Option<std::path::PathBuf>,
    pub max_players: i32,
    pub online: bool,
    pub flat: bool,
    pub seed: i64,
    /// Folder of the world. Without one nothing is kept.
    pub folder: Option<std::path::PathBuf>,
    pub plugins: Option<std::path::PathBuf>,
    /// Folder of its backups.
    pub backups: Option<std::path::PathBuf>,
}

/// How far a backup has come. The world is saved bit by bit first, so that little is left for the moment itself.
enum Backing {
    Not,
    Asked(String),
    Saving(String),
}

struct Session {
    entity: i32,
    sink: Box<dyn Sink>,
    since: Instant,
}

/// Timers of the weather.
#[derive(Clone, Copy, Debug, Default)]
pub struct Weather {
    pub clear: i32,
    pub rain: i32,
    pub thunder: i32,
}

/// Time between two rounds of saving.
const SAVE_EVERY: i64 = 6000;
/// Milliseconds from which a tick is worth a warning: players start to notice.
const SLOW: f32 = 100.0;
/// Chunks that may wait for the disk before the world stops growing.
const MOST_WRITING: usize = 4000;

pub struct Game {
    pub config: Config,
    /// The first island. It has the clocks, and the whole Overworld after `unite`.
    pub world: Box<World>,
    /// All other islands, of any dimension.
    pub(crate) others: Vec<Box<World>>,
    pub visitors: Visitors,
    pub(crate) locator: crate::locator::Locator,
    pub(crate) pool: Arc<Pool>,
    pub weather: Weather,
    sessions: FxHashMap<ConnId, Session>,
    /// What belongs to one dimension each.
    pub(crate) realms: Vec<Realm>,
    /// The worlds beyond Minecraft's three, by their number less three.
    pub(crate) extras: Vec<crate::worlds::Extra>,
    /// The one of them whose time and rules `world` has right now.
    pub(crate) worn: Option<Dimension>,
    pub(crate) root: std::path::PathBuf,
    pub(crate) workers: usize,
    pub(crate) journeys: Vec<Journey>,
    /// Operators waiting for the land they picked on the map.
    pub(crate) leaps: Vec<crate::travel::Leap>,
    /// The fight against the dragon while nobody is near it.
    fight: Option<Box<crate::fight::Fight>>,
    pub(crate) disk: Option<SaveThread>,
    pub land: Arc<crate::claims::Land>,
    pub guests: FxHashMap<i32, crate::claims::play::Guest>,
    /// Who may join, unless anybody may.
    pub accounts: Option<Arc<dyn crate::accounts::Gate>>,
    /// Chunks being written, and how often.
    pub(crate) writing: FxHashMap<(Dimension, ChunkPos), u32>,
    /// Chunks nobody was near when this second began.
    leaving: Vec<(Dimension, ChunkPos)>,
    /// Chunks still to be looked at in this round of saving.
    round: Vec<(Dimension, ChunkPos)>,
    /// Players of this session as they left.
    left: FxHashMap<u128, Compound>,
    start: Instant,
    /// Synchronized recipes, as Mojang's server sends them.
    recipes: Vec<u8>,
    /// Active and sleeping players at the last count.
    pub(crate) sleepers: (i32, i32),
    /// Somebody has to hear anew which commands there are.
    pub(crate) commands_stale: bool,
    pub pace: crate::pace::Pace,
    /// Ticks since the server was started, on top of the age of the world then. It goes on while the world is frozen.
    pub(crate) beats: i64,
    /// How long the last ticks took, in milliseconds.
    pub times: std::collections::VecDeque<f32>,
    /// Slow ticks not told yet: how many, the slowest, and when the next line may come.
    slow: (u32, f32, i64),
    pub(crate) stats: crate::dashboard::Stats,
    backing: Backing,
    /// Whether anybody has played since the last backup.
    played: bool,
    /// Nothing is written at regular times, because somebody is copying the world.
    keeps_still: bool,
    /// When the last backup began, by the clock.
    backed: i64,
    pub(crate) history: crate::history::History,
    pub(crate) deaths: Vec<crate::losses::Death>,
    pub(crate) people: FxHashMap<u128, crate::people::Person>,
    pub(crate) trips: Vec<crate::ways::Trip>,
    pub(crate) waystones: Vec<crate::places::Waystone>,
    /// The lodestone that somebody is giving a name.
    pub(crate) naming: FxHashMap<i32, BlockPos>,
    pub board: crate::score::Board,
    /// Functions that wait for their time, and more that data packs need.
    pub(crate) later: crate::command::pack::Later,
    pub bars: crate::bossbar::Bars,
    /// Asks Mojang about names, and the commands that wait for an answer.
    pub who_is: Option<crate::accounts::WhoIs>,
    /// The name in the command that runs now is known to exist.
    pub(crate) sure: bool,
    /// Answers for the window of the server, if it has one.
    pub told: Option<Vec<Told>>,
    pub(crate) asked: Vec<crate::command::Asked>,
    pub(crate) tables: Vec<crate::trading::Table>,
    pub(crate) requests: Vec<crate::ways::Request>,
    pub(crate) request: i32,
    pub(crate) relief: crate::ease::Relief,
    pub(crate) heat: crate::heat::Heat,
    pub(crate) wants_heat: bool,
    pub(crate) discord: Option<crate::discord::Link>,
    pub(crate) ahead: crate::care::Ahead,
    pub(crate) restart: Option<crate::care::Restart>,
    pub(crate) no_restart_until: i64,
    /// What plugins keep for the whole server.
    pub(crate) plugin_data: crate::plugins::Store,
    pub(crate) plugins_unsaved: bool,
    pub(crate) plugins_changed: bool,
    pub(crate) plugins_started: bool,
    pub(crate) plugin_timers: Vec<crate::plugins::Timer>,
    /// Players who have to be saved together with it.
    pub(crate) tied: rustc_hash::FxHashSet<u128>,
    /// Set when the program is to end and be started again.
    pub restarts: bool,
}

/// Figures about the whole world.
#[derive(Debug, Default)]
pub struct Sight {
    pub chunks: usize,
    pub entities: usize,
    /// Name, dimension, and milliseconds to the player and back.
    pub players: Vec<(String, &'static str, i32)>,
    pub operators: Vec<String>,
}

/// What a command typed into the console was answered.
#[derive(Clone, Debug, Default)]
pub struct Told {
    pub text: String,
    pub refused: bool,
    /// Something to copy.
    pub copy: Option<String>,
}

/// Whether the client leaves places out of its debug screen.
pub fn short_info(id: i32, on: bool) -> Writer {
    let mut w = Writer::packet(play_out::ENTITY_EVENT);
    w.i32(id).u8(if on { 22 } else { 23 });
    w
}

/// A text that a plugin may have changed. Nothing if it wants none.
pub(crate) fn message(t: &str) -> Option<Nbt> {
    (!t.is_empty()).then(|| crate::snbt::parse(t).map_or_else(|_| Nbt::from(t), |n| n.0))
}

impl Game {
    /// Everybody gets to know anew what may go into ovens and the like.
    pub(crate) fn tell_recipes(&mut self) {
        let packet = Writer(crate::recipe::tell(&self.recipes));
        for w in self.islands_mut() {
            for id in w.entities.players.clone() {
                if let Some(e) = w.entities.get_mut(id) {
                    e.p().send(&packet);
                }
            }
        }
    }

    pub fn new(root: &std::path::Path, mut config: Config, pool: Arc<Pool>, workers: usize, recipes: Vec<u8>) -> std::io::Result<Self> {
        let mut env = Env { spawn: BlockPos::new(0, -60, 0), day_time: 0, ..Env::new(config.seed) };
        let mut weather = Weather::default();
        let mut known = false;
        let disk = match &config.folder {
            Some(f) => {
                let store = Store::new(f)?;
                crate::save::older::keep(f, &store)?;
                Some(SaveThread::new(store, config.backups.as_deref())?)
            }
            None => None,
        };
        if let Some(c) = disk.as_ref().and_then(|d| d.store.read_file("level.dat"))
            && let Some(flat) = crate::save::level::load(&c, &mut env, &mut weather)
        {
            config.flat = flat;
            crate::worlds::known(&c).iter().for_each(|(n, k)| _ = Dimension::add(n, *k));
            known = true;
        }
        config.seed = env.seed;
        let seed = env.seed;
        env.zoom = vs_gen::terrain::zoom_seed(env.seed);
        let make = |d| Maker::new(root, env.seed, d, true, "").map(Arc::new).map_err(|e| std::io::Error::other(e.to_string()));
        let maker = if config.flat { None } else { Some(make(Dimension::Overworld)?) };
        let origin = maker.as_ref().filter(|_| !known).map(|m| m.terrain.origin());
        let mut makers = [maker, Some(make(Dimension::Nether)?), Some(make(Dimension::End)?)];
        let known_portals = disk.as_ref().and_then(|d| d.store.read_file("vc_portals.dat"));
        let realms = Dimension::ALL.into_iter().map(|d| {
            let maker = makers[d.i()].take();
            let structures = maker.as_ref().and_then(|m| m.structures.clone());
            if let (Some(s), Some(disk)) = (&structures, &disk)
                && let Some(c) = disk.store.read_file(&structures_file(d))
            {
                s.load(&c);
            }
            let nursery = Nursery::new(d, maker, disk.as_ref().map(|d| d.store.clone()), pool.clone(), workers, env.zoom);
            Realm::new(nursery, structures, match known_portals.as_ref().and_then(|c| c.get(d.name())) {
                Some(Nbt::IntArray(v)) => v,
                _ => &[],
            })
        }).collect();
        let maps = crate::maps::Maps::load(|name| disk.as_ref()?.store.read_file(name));
        let sagas = disk.as_ref().and_then(|d| d.store.read_file("vc_raids.dat"));
        let land = disk.as_ref().and_then(|d| d.store.read_file("vc_claims.dat")).map(|c| crate::claims::Land::load(&c));
        let mut g = Self {
            config,
            world: {
                let mut w = World::new(env, seed_now());
                w.helpers = Some(pool.clone());
                Box::new(w)
            },
            others: Vec::new(),
            visitors: Visitors::default(),
            locator: Default::default(),
            pool: pool.clone(),
            weather,
            land: Arc::default(),
            guests: FxHashMap::default(),
            accounts: None,
            disk,
            writing: FxHashMap::default(),
            leaving: Vec::new(),
            round: Vec::new(),
            left: FxHashMap::default(),
            sessions: FxHashMap::default(),
            realms,
            extras: Vec::new(),
            worn: None,
            root: root.to_owned(),
            workers,
            journeys: Vec::new(),
            leaps: Vec::new(),
            fight: Some(Box::new(crate::fight::Fight::new(seed))),
            start: Instant::now(),
            recipes,
            sleepers: (0, 0),
            commands_stale: false,
            pace: Default::default(),
            beats: 0,
            times: Default::default(),
            slow: Default::default(),
            stats: Default::default(),
            backing: Backing::Not,
            played: false,
            keeps_still: false,
            backed: 0,
            history: Default::default(),
            deaths: Vec::new(),
            people: Default::default(),
            trips: Vec::new(),
            waystones: Vec::new(),
            naming: FxHashMap::default(),
            board: Default::default(),
            later: Default::default(),
            bars: Default::default(),
            who_is: None,
            asked: Vec::new(),
            told: None,
            sure: false,
            tables: Vec::new(),
            requests: Vec::new(),
            request: 0,
            relief: Default::default(),
            heat: Default::default(),
            wants_heat: false,
            discord: None,
            ahead: Default::default(),
            restart: None,
            no_restart_until: 0,
            restarts: false,
            plugin_data: Default::default(),
            plugins_unsaved: false,
            plugins_changed: false,
            plugins_started: false,
            plugin_timers: Vec::new(),
            tied: Default::default(),
        };
        g.number_worlds();
        g.open_plugins();
        g.beats = g.world.env.game_time;
        g.world.structures = g.realms[0].structures.clone();
        g.world.maps = maps;
        if let Some(land) = land {
            g.change_land(|l| *l = land);
        }
        // The world decides about mobs, not the file.
        g.config.settings.mobs = g.world.env.rules.spawn_mobs;
        g.config.settings.sleep_percent = g.world.env.rules.sleeping_percentage;
        g.apply_settings();
        if let Some(f) = &g.config.folder {
            g.history.keeper = Some(crate::journal::Keeper::new(f.join("history"), g.config.settings.history_days)?);
        }
        if let Some(s) = g.store() {
            g.deaths = s.read_file("vc_deaths.dat").map(|c| crate::losses::load(&c)).unwrap_or_default();
            g.people = s.read_file(crate::people::FILE).map(|c| crate::people::load(&c)).unwrap_or_default();
            g.waystones = s.read_file(crate::places::FILE).map(|c| crate::places::load(&c)).unwrap_or_default();
            g.board = s.read_file(crate::score::FILE).map(|c| crate::score::Board::load(&c)).unwrap_or_default();
            g.bars = s.read_file(crate::bossbar::FILE).map(|c| crate::bossbar::Bars::load(&c, || g.world.new_uuid())).unwrap_or_default();
            if let Some(c) = s.read_file(crate::command::pack::FILE) {
                g.later = crate::command::pack::Later::load(&c);
                for (d, list) in c.list("kept").iter().filter_map(Nbt::as_compound).filter_map(|c| Some((Dimension::named(c.str("in")?.trim_start_matches("minecraft:"))?, c.get("chunks")?))) {
                    if let Nbt::IntArray(l) = list
                        && g.is_open(d)
                    {
                        g.keep_loaded(d, Some(&l.chunks_exact(2).map(|c| ChunkPos::new(c[0], c[1])).collect::<Vec<_>>()), true);
                    }
                }
            }
            g.ahead = s.read_file("vc_ahead.dat").map(|c| crate::care::Ahead::load(&c)).unwrap_or_default();
        }
        g.link_discord();
        g.post(About::Server, || "The server is up".into());
        if let Some(c) = sagas {
            c.compound("raids").into_iter().for_each(|c| g.world.raids.load(c));
            c.get("visitors").into_iter().for_each(|n| g.visitors.load(n));
            if let Some(n) = c.get("dragon") {
                let mut f = Box::<crate::fight::Fight>::default();
                f.load(n);
                g.fight = Some(f);
            }
        }
        if let Some((x, z)) = origin {
            g.world.env.spawn = g.first_spawn(Dimension::Overworld, ChunkPos::new(x, z));
            g.save_level();
        }
        Ok(g)
    }

    /// `MinecraftServer.setInitialSpawn`: walks in a spiral around the origin.
    pub(crate) fn first_spawn(&mut self, d: Dimension, origin: ChunkPos) -> BlockPos {
        let (mut x, mut z, mut dx, mut dz) = (0i32, 0i32, 0, -1);
        for _ in 0..121 {
            if x.abs() <= 5 && z.abs() <= 5 {
                let c = ChunkPos::new(origin.x + x, origin.z + z);
                self.need_in(d, c);
                let w = self.home_of(d, c);
                let found = w.and_then(|w| (0..256).find_map(|i| crate::spawn::standing_place(w, c.x * 16 + (i >> 4), c.z * 16 + (i & 15))));
                if let Some(p) = found {
                    return p;
                }
            }
            if x == z || x < 0 && x == -z || x > 0 && x == 1 - z {
                (dx, dz) = (-dz, dx);
            }
            x += dx;
            z += dz;
        }
        BlockPos::new(origin.x * 16 + 8, 64, origin.z * 16 + 8)
    }

    /// `getWorldBorderAdjustedRespawnData`: the spawn point, or the middle of the world if that is beyond the border.
    pub fn spawn_point(&self) -> BlockPos {
        let (at, b) = (self.world.env.spawn, &self.world.env.borders[0]);
        if b.has(at) {
            return at;
        }
        let [x, z] = b.center().map(|v| v.floor() as i32);
        let c = BlockPos::new(x, at.y, z);
        let there = self.islands().find(|w| w.env.dimension == Dimension::Overworld && w.chunks.contains_key(&c.chunk()));
        BlockPos::new(x, there.map_or(at.y, |w| w.height(crate::chunk::Height::MotionBlocking, c)), z)
    }

    /// `PlayerSpawnFinder`: a free place near the spawn point, another one for everybody.
    pub(crate) fn spawn_place(&mut self) -> [f64; 3] {
        let at = self.spawn_point();
        let mut radius = self.world.env.rules.respawn_radius.clamp(0, 1024);
        // Not beyond the world border.
        let edge = self.world.env.borders[0].distance(at.x as f64, at.z as f64).floor() as i32;
        radius = if edge <= 1 { 1 } else { radius.min(edge) };
        let wide = radius * 2 + 1;
        let first = self.world.random(wide * wide);
        let found = (0..wide * wide).find_map(|i| {
            let v = (first + 17 * i) % (wide * wide);
            let (x, z) = (at.x + v % wide - radius, at.z + v / wide - radius);
            self.need(ChunkPos::new(x >> 4, z >> 4));
            crate::spawn::standing_place(&self.world, x, z).filter(|p| crate::spawn::room_for_player(&self.world, *p))
        });
        let mut p = found.unwrap_or(at);
        if found.is_none() {
            self.need(p.chunk());
            while !crate::spawn::room_for_player(&self.world, p) && p.y < self.world.high() - 1 {
                p = p.rel(Dir::Up);
            }
            p = p.rel(Dir::Down);
            while crate::spawn::room_for_player(&self.world, p) && p.y > self.world.low() {
                p = p.rel(Dir::Down);
            }
            p = p.rel(Dir::Up);
        }
        [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5]
    }

    /// Waits for a chunk of the Overworld.
    fn need(&mut self, c: ChunkPos) {
        self.need_in(Dimension::Overworld, c);
    }

    pub(crate) fn need_in(&mut self, d: Dimension, c: ChunkPos) {
        self.unite();
        if !self.is_open(d) {
            return;
        }
        while self.home_of(d, c).is_none() {
            if self.writing.contains_key(&(d, c)) {
                self.written();
                std::thread::yield_now();
                continue;
            }
            self.realms[d.i()].nursery.hurry(c);
            for l in self.realms[d.i()].nursery.take(true) {
                self.admit(d, l);
            }
            self.unite();
        }
    }

    /// Hands a finished chunk to the island it belongs to.
    pub(crate) fn admit(&mut self, d: Dimension, l: Loaded) {
        let c = l.chunk.pos;
        if d == Dimension::Overworld {
            self.ahead.arrived(c);
        }
        self.realms[d.i()].learn(&l.chunk);
        if self.world.heeds(On::Chunk) {
            self.chunk_moved(d, c, 1 + l.new as u8);
        }
        let mut near: Vec<usize> = (0..self.others.len()).filter(|i| self.others[*i].env.dimension == d && self.others[*i].touches(c)).collect();
        if near.is_empty() && d != Dimension::Overworld {
            // Somebody may be waiting there for the first chunks.
            near.extend(self.others.iter().position(|w| w.env.dimension == d && w.cells.is_empty()));
        }
        let home = d == Dimension::Overworld && self.world.touches(c);
        if home || d == Dimension::Overworld && near.is_empty() && self.world.cells.is_empty() {
            // From the back, so the places of the others stay right.
            near.into_iter().rev().for_each(|i| self.join_islands(None, i));
            self.world.expect(l);
        } else if let [first, more @ ..] = &near[..] {
            more.iter().rev().for_each(|i| self.join_islands(Some(*first), *i));
            self.others[*first].expect(l);
        } else {
            self.found(d).expect(l);
        }
    }

    /// Adds an empty island.
    fn found(&mut self, d: Dimension) -> &mut World {
        let mut new = self.world.fork();
        if d != Dimension::Overworld {
            new.env = self.env_of(d);
            new.structures = self.realms[d.i()].structures.clone();
        }
        new.tickets = self.realms[d.i()].awake.clone();
        self.world.many = true;
        self.others.push(new);
        self.others.last_mut().expect("just added")
    }

    /// Some island of a dimension. After `unite` it is all of it.
    pub(crate) fn part_of(&mut self, d: Dimension) -> &mut World {
        if d == Dimension::Overworld {
            return &mut self.world;
        }
        match self.others.iter().position(|w| w.env.dimension == d) {
            Some(i) => &mut self.others[i],
            None => self.found(d),
        }
    }

    pub(crate) fn islands(&self) -> impl Iterator<Item = &World> {
        std::iter::once(&*self.world).chain(self.others.iter().map(|w| &**w))
    }

    /// Passes on what happened at the door.
    fn tell_operators(&mut self) {
        if let Some(a) = &self.accounts {
            a.heed(&self.config.settings);
        }
        let news = self.accounts.as_ref().map_or(Vec::new(), |a| a.news());
        news.into_iter().for_each(|n| self.tell_admins(n, "gold"));
    }

    /// Says something to the console and to all operators in the game.
    fn tell_admins(&mut self, n: String, colour: &str) {
        crate::say!("{n}");
        let text: Nbt = Compound::new().with("text", n).with("color", colour).into();
        for w in self.islands_mut() {
            for id in w.entities.players.clone() {
                if let Some(p) = w.entities.player(id).filter(|p| p.operator) {
                    p.tell(text.clone());
                }
            }
        }
    }

    pub(crate) fn islands_mut(&mut self) -> impl Iterator<Item = &mut World> {
        std::iter::once(&mut *self.world).chain(self.others.iter_mut().map(|w| &mut **w))
    }

    /// The island of an entity.
    pub(crate) fn home(&mut self, id: i32) -> &mut World {
        match self.others.iter().position(|w| w.entities.has(id)) {
            Some(i) => &mut self.others[i],
            None => &mut self.world,
        }
    }

    /// Somebody or something, wherever it is.
    pub(crate) fn entity(&self, id: i32) -> Option<&Entity> {
        self.islands().find_map(|w| w.entities.get(id))
    }

    pub(crate) fn everybody(&self) -> Vec<i32> {
        self.islands().flat_map(|w| w.entities.players.iter().copied()).collect()
    }

    /// Where structures of a world are. `None` in flat worlds.
    pub(crate) fn structures_of(&self, d: Dimension) -> Option<Arc<crate::structure::Structures>> {
        self.realms[d.i()].structures.clone()
    }

    /// The island of a chunk.
    pub(crate) fn home_of(&mut self, d: Dimension, c: ChunkPos) -> Option<&mut World> {
        self.islands_mut().find(|w| w.env.dimension == d && w.chunks.contains_key(&c))
    }

    /// Delivers all packets, also those that have to cross over to other islands.
    pub(crate) fn deliver(&mut self) {
        self.islands_mut().for_each(World::deliver);
        if self.others.is_empty() {
            self.world.afar.clear();
            return;
        }
        for from in 0..=self.others.len() {
            let w = match from {
                0 => &mut self.world,
                n => &mut self.others[n - 1],
            };
            let d = w.env.dimension;
            for s in std::mem::take(&mut w.afar) {
                let all = matches!(s.to, To::All | To::Loud { .. });
                self.islands_mut().enumerate().filter(|(i, w)| *i != from && (all || w.env.dimension == d)).for_each(|(_, w)| w.give(&s));
            }
        }
    }

    /// Joins another island to the first one or to one with a lower number.
    fn join_islands(&mut self, to: Option<usize>, from: usize) {
        self.deliver();
        let o = self.others.remove(from);
        match to {
            Some(i) => self.others[i].absorb(*o),
            None => self.world.absorb(*o),
        }
        self.world.many = !self.others.is_empty();
    }

    /// Brings the islands of each dimension together, for rare things that may concern any of them. The next tick
    /// takes them apart.
    pub fn unite(&mut self) {
        if !self.others.is_empty() {
            self.deliver();
            for o in std::mem::take(&mut self.others) {
                let d = o.env.dimension;
                let to = match self.others.iter_mut().find(|w| w.env.dimension == d) {
                    _ if d == Dimension::Overworld => &mut self.world,
                    Some(w) => w,
                    None => {
                        self.others.push(o);
                        continue;
                    }
                };
                to.absorb(*o);
                to.loose = true;
            }
            self.world.many = !self.others.is_empty();
        }
        self.islands_mut().for_each(World::welcome);
    }

    /// Joins islands where somebody has come to another one, and splits those that have come apart.
    fn arrange(&mut self) {
        if self.fight.is_some() {
            let middle = ChunkPos::new(0, 0);
            if let Some(w) = self.others.iter_mut().find(|w| w.env.dimension == Dimension::End && w.chunks.contains_key(&middle)) {
                w.fight = self.fight.take();
            }
        }
        while !self.others.is_empty() {
            let meet = self.islands().enumerate().find_map(|(i, w)| {
                let d = w.env.dimension;
                w.strays().into_iter().find_map(|c| Some((i, self.islands().position(|w| w.env.dimension == d && w.chunks.contains_key(&c))?)))
            });
            let Some((a, b)) = meet else { break };
            let (a, b) = (a.min(b), a.max(b));
            self.join_islands(a.checked_sub(1), b - 1);
            match a {
                0 => self.world.loose = true,
                n => self.others[n - 1].loose = true,
            }
            self.part();
        }
        self.part();
        // Nothing is left where the last player went away.
        for i in (0..self.others.len()).rev() {
            if self.others[i].cells.is_empty() && self.others[i].entities.is_empty() {
                self.fight = self.others[i].fight.take().or(self.fight.take());
                self.join_islands(None, i);
            }
        }
    }

    fn part(&mut self) {
        let mut new: Vec<Box<World>> = self.islands_mut().filter(|w| w.loose).flat_map(World::split).collect();
        self.others.append(&mut new);
        self.world.many = !self.others.is_empty();
    }

    /// Runs the tick of every island, at the same time if that is worth it.
    fn run_islands(&mut self) {
        let (near, view) = (self.near(), self.config.settings.view);
        let run = move |w: &mut Box<World>| {
            let start = Instant::now();
            w.run(near, view);
            w.took = start.elapsed();
        };
        if self.others.is_empty() {
            run(&mut self.world);
            return;
        }
        let env = self.world.env.clone();
        // Dimensions know nothing of each other.
        let shared: Vec<_> = Dimension::all().map(|d| {
            let mut all = Crowd::default();
            let mut everyone = Vec::new();
            for w in self.islands().filter(|w| w.env.dimension == d) {
                all.area += w.crowd.area;
                all.mobs.iter_mut().zip(w.crowd.mobs).for_each(|(a, n)| *a += n);
                everyone.extend(w.entities.players.iter().filter_map(|p| w.entities.get(*p)).map(|e| (e.id, e.uuid)));
            }
            (all, Arc::new(everyone), self.env_of(d))
        }).collect();
        let online = Arc::new(shared.iter().flat_map(|s| s.1.iter().copied()).collect::<Vec<_>>());
        for w in self.islands_mut() {
            let (all, everyone, env) = &shared[w.env.dimension.i()];
            w.env = env.clone();
            w.many = true;
            w.everyone = everyone.clone();
            w.online = online.clone();
            w.others = Crowd { area: all.area - w.crowd.area, mobs: std::array::from_fn(|i| all.mobs[i] - w.crowd.mobs[i]) };
            w.entities.stock_ids();
        }
        // Only the Nether has such mobs.
        let charged: Vec<_> = self.islands().enumerate().filter(|(_, w)| !w.charges.is_empty()).map(|(i, w)| (i, w.env.dimension, w.charges.clone())).collect();
        for (i, w) in self.islands_mut().enumerate() {
            w.far_charges.clear();
            for c in charged.iter().filter(|c| c.0 != i && c.1 == w.env.dimension) {
                w.far_charges.extend_from_slice(&c.2);
            }
        }
        // Waking workers costs more than a few quiet islands take.
        const WORTH_IT: Duration = Duration::from_micros(150);
        let most = self.islands().map(|w| w.took).max().unwrap_or_default();
        let sum: Duration = self.islands().map(|w| w.took).sum();
        if sum - most < WORTH_IT {
            run(&mut self.world);
            self.others.iter_mut().for_each(run);
            return;
        }
        let first = std::mem::replace(&mut self.world, Box::new(World::new(env, 0)));
        let list = std::iter::once(first).chain(self.others.drain(..)).collect();
        match self.pool.tick(list, |w: &Box<World>| w.took, run) {
            Ok((mut list, _)) => {
                self.world = list.remove(0);
                self.others = list;
            }
            Err(e) => panic!("island {} broke: {}", e.island, e.message),
        }
    }

    pub fn island_count(&self) -> usize {
        self.others.len() + 1
    }

    /// How many players there may be.
    pub fn places(&self) -> i32 {
        self.config.max_players
    }

    /// What the window of the server shows.
    pub fn sight(&self) -> Sight {
        let mut s = Sight::default();
        for w in self.islands() {
            s.chunks += w.chunks.len();
            s.entities += w.entities.len();
            let place = ["Overworld", "Nether", "End"][w.env.dimension.kind().i()];
            s.operators.extend(w.entities.players.iter().filter_map(|p| w.entities.get(*p)?.player()).filter(|p| p.operator).map(|p| p.profile.name.clone()));
            s.players.extend(w.entities.players.iter().filter_map(|p| w.entities.get(*p)?.player()).map(|p| (p.profile.name.clone(), place, p.latency)));
        }
        s.players.sort_unstable();
        s
    }

    /// Answers the console.
    pub(crate) fn tell_console(&mut self, text: String, refused: bool, copy: Option<String>) {
        if let Some(all) = self.told.as_mut().filter(|t| t.len() < 100) {
            all.push(Told { text: text.clone(), refused, copy: copy.clone() });
        }
        crate::log::line(crate::log::To::Console, copy.map_or(text.clone(), |c| format!("{text}\n\n{c}\n")));
    }

    pub fn player_count(&self) -> usize {
        self.sessions.len()
    }

    /// The player of a session.
    fn player(&mut self, conn: ConnId) -> Option<&mut Player> {
        let id = self.sessions.get(&conn)?.entity;
        self.home(id).entities.player(id)
    }

    pub fn find_player(&self, name: &str) -> Option<i32> {
        let named = |id: &i32| self.entity(*id).and_then(Entity::player).is_some_and(|p| p.profile.name.eq_ignore_ascii_case(name));
        self.everybody().into_iter().find(named)
    }

    pub fn handle(&mut self, input: Input) {
        match input {
            Input::Join { conn, profile, settings, sink } => self.join(conn, profile, settings, sink),
            Input::Leave { conn } => self.leave(conn),
            Input::Packet { conn, data } => {
                let Some(id) = self.sessions.get(&conn).map(|s| s.entity) else { return };
                let home = self.home(id);
                let done = crate::log::caught(|| {
                    home.with_entity(id, |w, e| {
                        let mut r = Reader::new(&data);
                        if !w.ears.quiet() {
                            w.actor = Some(crate::sculk::Cause::of(e, w));
                        }
                        if w.env.history {
                            w.hand = Some(crate::journal::Hand::of(e.p()));
                        }
                        let done = r.varint().and_then(|id| crate::player::packet(e, w, id, &mut r));
                        w.actor = None;
                        w.hand = None;
                        done
                    })
                });
                let Some(done) = done else {
                    crate::warning!("that was packet {:02x?}", &data[..data.len().min(64)]);
                    return self.home(id).drop_broken(id);
                };
                if let Some(Err(why)) = done
                    && let Some(p) = self.player(conn)
                {
                    crate::warning!("{} sent a packet that makes no sense ({:02x?}): {why}", p.profile.name, &data[..data.len().min(16)]);
                    p.gone = true;
                }
                crate::interact::finish_ride(self.home(id), id);
                self.listen(id);
                self.revive(id);
            }
        }
    }

    pub fn broadcast(&mut self, packet: Writer) {
        if self.others.is_empty() {
            self.world.shouts.push(Shout { to: To::Here, packet });
            return;
        }
        self.islands_mut().for_each(|w| w.shouts.push(Shout { to: To::Here, packet: packet.clone() }));
    }

    /// Only for the players of one dimension.
    pub(crate) fn broadcast_in(&mut self, d: Dimension, packet: Writer) {
        self.islands_mut().filter(|w| w.env.dimension == d).for_each(|w| w.shouts.push(Shout { to: To::Here, packet: packet.clone() }));
    }

    /// Somebody came or went, under the name the team gives them.
    fn moved(&self, key: &str, name: &str) -> Nbt {
        let shown = self.board.team_of(name).map_or_else(|| name.into(), |t| t.dress(name.into()));
        Compound::new().with("translate", key).with("color", "yellow").with("with", vec![shown]).into()
    }

    /// Goes out at once, so that it stays in order with answers to commands.
    pub fn announce(&mut self, text: Nbt) {
        for id in self.everybody() {
            self.home(id).entities.player(id).into_iter().for_each(|p| p.tell(text.clone()));
        }
    }

    fn join(&mut self, conn: ConnId, profile: Profile, settings: Settings, sink: Box<dyn Sink>) {
        self.unite();
        if let Some(why) = self.banned(profile.uuid, &profile.name) {
            crate::say!("{} is banned and was turned away", profile.name);
            let (mut sink, mut w) = (sink, Writer::packet(play_out::DISCONNECT));
            why.write(&mut w);
            sink.send(vec![frame::Outgoing::new(w.0, crate::player::COMPRESSION)]);
            sink.close();
            return;
        }
        // Operators always find room.
        let here = self.sessions.len();
        if here >= self.config.max_players.max(0) as usize || rare::on(Rare::Crowded) {
            let full = here >= self.config.max_players.max(0) as usize && !profile.operator;
            let who = vs_plugin::kit::Player { id: profile.uuid, name: profile.name.clone(), operator: profile.operator };
            let said = self.plugins_hear(vs_plugin::kit::Event { text: Rare::Crowded.name().into(), player: Some(who), number: !full as i32 as f64, ..rare::some() }, None);
            let no = match said {
                Ok(ev) if !rare::on(Rare::Crowded) || ev.number != 0.0 => (full && !rare::on(Rare::Crowded)).then(|| Compound::new().with("translate", "multiplayer.disconnect.server_full")),
                Ok(ev) if ev.screen.is_empty() => Some(Compound::new().with("translate", "multiplayer.disconnect.server_full")),
                Ok(ev) => Some(Compound::new().with("text", ev.screen.as_str())),
                Err(why) => Some(Compound::new().with("text", why.as_str())),
            };
            if let Some(why) = no {
                crate::say!("{} was turned away, because the server is full", profile.name);
                let (mut sink, mut w) = (sink, Writer::packet(play_out::DISCONNECT));
                Nbt::from(why).write(&mut w);
                sink.send(vec![frame::Outgoing::new(w.0, crate::player::COMPRESSION)]);
                sink.close();
                return;
            }
        }
        let asks = vs_plugin::kit::Player { id: profile.uuid, name: profile.name.clone(), operator: profile.operator };
        if let Err(why) = self.plugins_hear(vs_plugin::kit::Event { player: Some(asks), text: settings.address.clone(), list: vec![settings.language.clone(), settings.view_distance.to_string(), settings.skin_parts.to_string(), settings.left_handed.to_string()], ..crate::plugins::event(On::Enter) }, None) {
            crate::say!("{} was turned away by a plugin: {why}", profile.name);
            let (mut sink, mut w) = (sink, Writer::packet(play_out::DISCONNECT));
            Nbt::from(Compound::new().with("text", why.as_str())).write(&mut w);
            sink.send(vec![frame::Outgoing::new(w.0, crate::player::COMPRESSION)]);
            sink.close();
            return;
        }
        // The same account can only be connected once. The newer connection wins.
        let twin = |s: &Session| self.entity(s.entity).and_then(Entity::player).is_some_and(|p| p.profile.uuid == profile.uuid);
        if let Some(old) = self.sessions.iter().find(|(_, s)| twin(s)).map(|(c, _)| *c) {
            self.leave(old);
        }
        for w in self.islands_mut() {
            Arc::make_mut(&mut w.env.names).insert(profile.uuid, profile.name.clone());
        }
        let spawn = self.world.env.spawn;
        let known = self.file_of(profile.uuid);
        let at = if known.is_some() { spawn.center() } else { self.spawn_place() };
        let name = profile.name.clone();
        let told = self.moved("multiplayer.player.joined", &name);
        // Plugins may want to say something else, which they can only do once somebody is there.
        let later = self.world.heeds(On::Joined);
        if !later {
            self.announce(told.clone());
        }
        self.post(About::Joins, || format!("**{}** joined", crate::discord::plain(&name)));
        let mut e = Entity::new(&mut self.world, vs_data::ids::entity::PLAYER, at, Body::Player(Box::new(Player::new(profile, settings))));
        e.uuid = e.p().profile.uuid;
        e.p().touched = self.world.env.now;
        let id = self.world.entities.new_id();
        e.id = id;
        match &known {
            Some(c) => crate::save::entity::load_player(&mut e, c),
            None => e.p().enchant_seed = self.world.rng.next_int(),
        }
        let d = known.as_ref().and_then(|c| Dimension::named(c.str("Dimension")?.trim_start_matches("minecraft:"))).unwrap_or_default();
        // The world somebody left from may not be there any more, or not yet.
        let d = if self.is_open(d) {
            d
        } else {
            e.pos = self.spawn_place();
            Dimension::Overworld
        };
        let (at, look) = (e.pos, (e.yaw, e.pitch));

        let mut w = Writer::packet(play_out::LOGIN);
        w.i32(id).bool(false).varint(self.open_worlds().count() as i32);
        self.open_worlds().for_each(|d| _ = w.str(&d.full()));
        w.varint(self.config.max_players).varint(self.config.settings.view).varint(self.near());
        let rules = &self.world.env.rules;
        w.bool(rules.short_info).bool(!rules.immediate_respawn).bool(rules.limited_crafting);
        self.spawn_info(&mut w, d, e.p());
        w.bool(self.config.online).bool(false);
        let p = e.p();
        p.send(&w);
        let mut w = Writer::packet(play_out::CHANGE_DIFFICULTY);
        w.varint(self.world.env.difficulty).bool(false);
        p.send(&w);
        p.abilities();
        let mut w = Writer::packet(play_out::SET_HELD_SLOT);
        w.varint(p.inv.selected as i32);
        p.send(&w);
        p.send(&Writer(crate::recipe::tell(&self.recipes)));
        // Operators see more commands.
        let mut w = Writer::packet(play_out::ENTITY_EVENT);
        w.i32(id).u8(if p.operator { 28 } else { 24 });
        p.send(&w);
        if !self.world.heeds(On::Names) {
            p.send(&crate::syntax::tree(p.operator, &[]));
        }
        p.book.introduce().iter().for_each(|w| p.send(w));
        e.teleport(at, look.0, look.1);

        let add = player_info(e.player().into_iter());
        self.broadcast(add);
        self.islands_mut().for_each(World::deliver);
        let others = self.islands().flat_map(|w| w.entities.players.iter().filter_map(|p| w.entities.get(*p)?.player()));
        let all = player_info(others.chain(e.player()));
        e.p().send(&all);
        let p = e.p();
        crate::say!("{} joined{} at {:.0} {:.0} {:.0} in {} ({:?}{})", name, if known.is_some() { "" } else { " for the first time" }, at[0], at[1], at[2], crate::log::place(d), p.mode, if p.operator { ", operator" } else { "" });
        self.level_info(d, e.p());
        self.board.welcome().iter().for_each(|w| e.p().send(w));
        self.bars_for(id, e.p().profile.uuid).iter().for_each(|w| e.p().send(w));
        // Whoever is on a team is known by name until they are here.
        self.board.stale = true;
        if self.world.env.sorting {
            e.p().send(&crate::dashboard::channels(true));
        }
        let aside = std::mem::take(&mut e.p().aside);
        self.part_of(d).add_entity(e);
        if !aside.is_empty() {
            self.home(id).with_entity(id, |w, e| aside.into_iter().for_each(|s| e.give(w, s)));
        }
        self.show_board();
        self.played = true;
        self.sessions.insert(conn, Session { entity: id, sink, since: Instant::now() });
        self.greet(id);
        self.receive(id, known.is_none());
        if let Some(c) = &known {
            self.return_pearls(id, c);
            self.home(id).return_mount(id, c);
        }
        if later {
            self.say_of(On::Joined, id, told);
        }
        if self.world.heeds(On::Names) {
            self.show_commands(id);
        }
    }

    /// Tells plugins about somebody, and then everybody, in the words that plugins have chosen.
    fn say_of(&mut self, on: On, id: i32, text: Nbt) {
        if let Some(t) = self.plugin_event(on, Some(id), &crate::snbt::show(&text)).ok().and_then(|e| message(&e.text)) {
            self.announce(t);
        }
    }

    /// `PlayerList.sendLevelInfo`: what a client has to know about the dimension it enters.
    pub(crate) fn level_info(&self, d: Dimension, p: &mut Player) {
        let env = &self.env_of(d);
        p.send(&env.border().all());
        p.send(&time_of(env));
        p.send(&spawn_packet(d, env.spawn));
        if d.kind() == Dimension::Overworld && env.rain > 0.2 {
            for (kind, v) in [(1, 0.0), (7, env.rain), (8, env.thunder)] {
                p.send(&game_event(kind, v));
            }
        }
        p.send(&game_event(13, 0.0));
        self.pace.packets().iter().for_each(|w| p.send(w));
    }

    /// `CommonPlayerSpawnInfo`.
    pub(crate) fn spawn_info(&self, w: &mut Writer, d: Dimension, p: &Player) {
        let kind = data().dimension_types.iter().position(|n| n == d.kind().name()).unwrap_or(0);
        w.varint(kind as i32).str(&d.full()).varint(p.mode as i32).varint(0);
        w.bool(self.is_flat(d));
        w.bool(p.died_at.is_some());
        if let Some((d, at)) = p.died_at {
            w.str(&d.full()).pos(at.x, at.y, at.z);
        }
        w.varint(0).varint(d.sea_level());
    }

    pub fn time_packet(&self) -> Writer {
        time_of(&self.world.env)
    }

    fn leave(&mut self, conn: ConnId) {
        let Some(mut s) = self.sessions.remove(&conn) else { return };
        s.sink.close();
        self.unite();
        self.leave_bars(s.entity);
        self.home(s.entity).with_entity(s.entity, |w, e| {
            crate::menu::close(e, w, false);
            e.tick_off(vs_data::ids::custom_stat::LEAVE_GAME);
            if e.living.as_ref().is_some_and(|l| l.sleeping.is_some()) {
                e.wake(w);
            }
            if e.vehicle.and_then(|v| w.entities.get(v)).is_some_and(|v| matches!(v.body, crate::entity::Body::Show(_))) {
                w.dismount(e);
            }
        });
        self.farewell(s.entity);
        let told = self.home(s.entity).entities.player(s.entity).map(|p| p.profile.name.clone()).map(|n| self.moved("multiplayer.player.left", &n));
        let told = match told {
            Some(t) if self.world.heeds(On::Left) => self.plugin_event(On::Left, Some(s.entity), &crate::snbt::show(&t)).ok().and_then(|e| message(&e.text)),
            t => t,
        };
        self.save_player(s.entity);
        let w = self.home(s.entity);
        let mount = w.own_mount(s.entity).map(|v| v.id);
        w.with_entity(s.entity, |w, e| w.dismount(e));
        if let Some(v) = mount {
            w.remove_tree(v);
        }
        self.take_pearls(s.entity);
        let Some(e) = self.home(s.entity).remove_entity(s.entity) else { return };
        let Some(p) = e.player() else { return };
        let mut w = Writer::packet(play_out::PLAYER_INFO_REMOVE);
        w.varint(1).uuid(p.profile.uuid);
        self.broadcast(w);
        self.post(About::Joins, || format!("**{}** left", crate::discord::plain(&p.profile.name)));
        crate::say!("{} left after {}", p.profile.name, crate::log::span(s.since.elapsed()));
        told.into_iter().for_each(|t| self.announce(t));
    }

    pub fn tick(&mut self) {
        let start = Instant::now();
        self.advance();
        if self.times.len() == 100 {
            self.times.pop_front();
        }
        let ms = start.elapsed().as_secs_f32() * 1000.0;
        self.times.push_back(ms);
        self.keep_log(ms);
    }

    /// Slow ticks, and now and then how things are going.
    fn keep_log(&mut self, ms: f32) {
        if ms > SLOW {
            self.slow.0 += 1;
            self.slow.1 = self.slow.1.max(ms);
        }
        let now = self.beats;
        // Many slow ticks make one line.
        if self.slow.0 > 0 && now >= self.slow.2 {
            let (n, most, _) = std::mem::replace(&mut self.slow, (0, 0.0, now + 600));
            crate::warning!("{n} slow tick{}, the slowest took {most:.0} ms (a tick has 50 ms); {}", if n == 1 { "" } else { "s" }, self.state());
        }
        if now % SAVE_EVERY == 0 && !self.sessions.is_empty() {
            crate::note!("State: {}", self.state());
        }
    }

    fn advance(&mut self) {
        self.world.env.now = self.start.elapsed().as_millis() as i64;
        self.beats += 1;
        self.world.env.still = self.pace.begin();
        let runs = !self.world.env.still;
        if runs {
            self.begin_packs();
            self.advance_weather();
        }
        self.sleep();
        if runs {
            let env = &mut self.world.env;
            env.game_time += 1;
            self.tend_packs();
            self.advance_clocks();
        }
        self.tend_worlds(runs);
        if self.beats % 20 == 0 {
            let w = self.time_packet();
            self.tell_operators();
            self.tend_losses();
            self.tend_heat();
            self.tend_restart();
            self.tend_relief();
            self.tend_idlers();
            self.tend_people();
            self.tend_sales();
            self.tend_places();
            self.show_stats();
            self.tell_followers(w);
        }
        self.arrange();
        self.arrivals();
        self.travel();
        self.tend_trips();
        self.tend_tables();
        self.mind_heat();
        let start = Instant::now();
        self.run_islands();
        self.stats.note(start, start.elapsed().as_secs_f32() * 1000.0, 1 + self.others.len());
        if runs && self.world.env.rules.spawn_mobs {
            let mut all: Vec<&mut World> = std::iter::once(&mut *self.world).chain(self.others.iter_mut().map(|w| &mut **w)).filter(|w| w.env.dimension == Dimension::Overworld).collect();
            self.visitors.tick(&mut all);
        }
        self.run_errands();
        self.reward();
        self.tend_plugins();
        self.tend_scores();
        crate::command::answered(self);
        self.tend_history();
        for (about, text) in self.islands_mut().flat_map(|w| std::mem::take(&mut w.posts)).collect::<Vec<_>>() {
            self.post(about, || crate::discord::plain(&text));
        }
        self.tend_land_ahead();
        self.locate();
        self.tend_claims();
        if self.islands_mut().fold(false, |a, w| a | std::mem::take(&mut w.want)) || self.beats % 20 == 0 {
            self.ask_for_chunks();
        }
        self.unload();
        self.save_some();
        self.mind_backups();
        self.deliver();
        self.flush();
        if let Some(report) = self.pace.end() {
            self.tell_pace();
            self.tell_admins(report, "gray");
        }
    }

    /// Clients go on by themselves between two packets, so they need to know how fast.
    pub fn tell_pace(&mut self) {
        for w in self.pace.packets() {
            self.broadcast(w);
        }
    }

    /// Takes in the chunks that are done.
    fn arrivals(&mut self) {
        for d in Dimension::all() {
            for l in self.realms[d.i()].nursery.take(false) {
                self.admit(d, l);
            }
        }
    }

    /// Does what needed more than one island.
    fn run_errands(&mut self) {
        let list: Vec<(Dimension, Errand)> = self.islands_mut().flat_map(|w| {
            let d = w.env.dimension;
            std::mem::take(&mut w.errands).into_iter().map(move |f| (d, f))
        }).collect();
        if !list.is_empty() {
            self.unite();
            list.into_iter().for_each(|(d, f)| f(self.part_of(d)));
        }
    }

    pub(crate) fn advance_clocks(&mut self) {
        let mut arrived = Vec::new();
        let env = &mut self.world.env;
        for i in 0..env.borders.len() {
            if let Some((from, to, over)) = env.borders[i].tick() {
                arrived.push((i, from, to, over));
            }
        }
        if env.rules.advance_time {
            env.pace.tick(&mut env.day_time);
            env.end_pace.tick(&mut env.end_time);
        }
        for (i, from, to, over) in arrived {
            let d = if self.world.env.dimension.is_extra() { self.world.env.dimension } else { [Dimension::Overworld, Dimension::Nether, Dimension::End][i.min(2)] };
            self.border_changes(d, "done", vec![from.to_string(), to.to_string(), over.to_string()]);
        }
    }

    /// What plugins say to another border of a world: the new numbers, or nothing if it has to stay as it is.
    pub(crate) fn border_changes(&mut self, d: Dimension, what: &str, mut list: Vec<String>) -> Option<Vec<f64>> {
        list.insert(0, what.into());
        let to = vs_plugin::kit::Spot { world: d.name().into(), ..rare::vector([0.0; 3]) };
        let ev = self.rare_ok(None, Rare::Border, |_| vs_plugin::kit::Event { list, to: Some(to), ..rare::some() })?;
        Some(ev.list.iter().skip(1).filter_map(|n| n.parse().ok()).collect())
    }

    /// `advanceWeatherCycle`.
    pub(crate) fn advance_weather(&mut self) {
        let before = (self.world.env.raining, self.world.env.thundering);
        let env = &mut self.world.env;
        let rng = &mut self.world.rng;
        let t = &mut self.weather;
        let was = env.rain > 0.2;
        if env.rules.advance_weather {
            if t.clear > 0 {
                t.clear -= 1;
                t.thunder = !env.thundering as i32;
                t.rain = !env.raining as i32;
                (env.thundering, env.raining) = (false, false);
            } else {
                let mut turn = |left: &mut i32, on: &mut bool, lasts: (i32, i32), waits: (i32, i32)| {
                    if *left > 0 {
                        *left -= 1;
                        *on ^= *left == 0;
                    } else {
                        let (a, b) = if *on { lasts } else { waits };
                        *left = rng.next_int_between_inclusive(a, b);
                    }
                };
                turn(&mut t.thunder, &mut env.thundering, (3600, 15600), (12000, 180000));
                turn(&mut t.rain, &mut env.raining, (12000, 24000), (12000, 180000));
            }
        }
        let next = (env.raining, env.thundering);
        if next != before {
            (env.raining, env.thundering) = before;
            let next = self.plugin_weather(next.0, next.1);
            (self.world.env.raining, self.world.env.thundering) = next;
        }
        let env = &mut self.world.env;
        let old = (env.rain, env.thunder);
        let step = |v: f32, on: bool| (v + if on { 0.01 } else { -0.01 }).clamp(0.0, 1.0);
        env.thunder = step(env.thunder, env.thundering);
        env.rain = step(env.rain, env.raining);
        let (rain, thunder) = (env.rain, env.thunder);
        if old.0 != rain {
            self.broadcast_in(self.worn(), game_event(7, rain));
        }
        if old.1 != thunder {
            self.broadcast_in(self.worn(), game_event(8, thunder));
        }
        if was != (rain > 0.2) {
            for w in [game_event(if was { 2 } else { 1 }, 0.0), game_event(7, rain), game_event(8, thunder)] {
                self.broadcast_in(self.worn(), w);
            }
        }
    }

    /// Skips the night once enough players sleep.
    pub(crate) fn sleep(&mut self) {
        let here = self.worn();
        let (mut active, mut asleep, mut deep) = (0, 0, 0);
        let players = self.islands().filter(|w| w.env.dimension == here).flat_map(|w| w.entities.players.iter().filter_map(|p| w.entities.get(*p)));
        let patient = !self.config.settings.afk_sleep;
        for e in players.filter(|e| !e.is_spectator() && !e.has_left() && (patient || !e.player().is_some_and(|p| p.idle) || e.living.as_ref().is_some_and(|l| l.sleeping.is_some()))) {
            active += 1;
            if e.living.as_ref().is_some_and(|l| l.sleeping.is_some()) {
                asleep += 1;
                deep += e.player().is_some_and(|p| p.sleep >= 100) as i32;
            }
        }
        let share = self.world.env.rules.sleeping_percentage;
        let need = ((active * share) as f32 / 100.0).ceil().max(1.0) as i32;
        let old = std::mem::replace(&mut self.sleepers, (active, asleep));
        if (old.1 > 0 || asleep > 0) && old != self.sleepers && share <= 100 {
            let text = if asleep >= need {
                Compound::new().with("translate", "sleep.skipping_night")
            } else {
                Compound::new().with("translate", "sleep.players_sleeping").with("with", vec![Nbt::from(asleep.to_string().as_str()), Nbt::from(need.to_string().as_str())])
            };
            let mut w = Writer::packet(play_out::SYSTEM_CHAT);
            Nbt::from(text).write(&mut w);
            w.bool(true);
            self.broadcast_in(self.worn(), w);
        }
        if asleep < need || deep < need {
            return;
        }
        let env = &mut self.world.env;
        if env.rules.advance_time {
            let mut by = (env.day_time.div_euclid(24000) + 1) * 24000 - env.day_time;
            if rare::on(Rare::Skip) {
                match self.rare_ok(None, Rare::Skip, |_| Event { number: by as f64, screen: "NIGHT_SKIP".into(), ..rare::some() }) {
                    Some(ev) => by = ev.number as i64,
                    None => return,
                }
            }
            let env = &mut self.world.env;
            env.day_time += by;
            env.pace.part = 0.0;
        }
        let env = &mut self.world.env;
        if env.rules.advance_weather && env.rain > 0.2 {
            (env.raining, env.thundering) = (false, false);
            self.weather = Weather::default();
        }
        self.sleepers.1 = 0;
        self.unite();
        for id in self.world.entities.players.clone() {
            self.world.with_entity(id, |w, e| {
                if e.living.as_ref().is_some_and(|l| l.sleeping.is_some()) {
                    e.wake(w);
                }
            });
        }
        let w = self.time_packet();
        self.broadcast(w);
    }

    fn is_for_party(&mut self, id: i32) -> bool {
        self.config.settings.party_chat && self.home(id).entities.player(id).is_some_and(|p| p.to_party)
    }

    /// Chat and commands.
    fn listen(&mut self, id: i32) {
        let Some(p) = self.home(id).entities.player(id) else { return };
        if p.said.is_empty() {
            return;
        }
        let name = p.profile.name.clone();
        for mut s in std::mem::take(&mut p.said) {
            let about = match &mut s {
                Said::Chat(t) => Some((On::Chat, t)),
                Said::Command(t) => Some((On::Command, t)),
                _ => None,
            };
            if let Some((on, text)) = about {
                match self.plugin_event(on, Some(id), text) {
                    Ok(ev) => *text = ev.text,
                    Err(why) => {
                        self.tell_player(id, Compound::new().with("text", why.as_str()).with("color", "red"));
                        continue;
                    }
                }
            }
            match s {
                Said::Chat(text) if self.is_for_party(id) => {
                    if !self.guests.get(&id).map(|g| g.who).is_some_and(|who| self.party_chat(who, &text)) {
                        // Rather nobody than everybody.
                        if let Some(p) = self.home(id).entities.player(id) {
                            p.to_party = false;
                        }
                        self.tell_player(id, Compound::new().with("text", "Nobody got that: you are not in a party any more. From now on everybody can read what you write").with("color", "red"));
                    }
                }
                Said::Chat(text) => {
                    crate::say!("<{name}> {text}");
                    self.post(About::Chat, || format!("**{}**: {}", crate::discord::plain(&name), crate::discord::plain(&text)));
                    let shown = self.holder(id).and_then(|h| h.shown).unwrap_or_else(|| name.as_str().into());
                    let with = vec![shown, Nbt::from(text.as_str())];
                    self.announce(Compound::new().with("translate", "chat.type.text").with("with", with).into());
                }
                Said::Command(text) => _ = crate::command::run(self, Some(id), &text),
                Said::Complete(n, line) => {
                    let words = self.plugin_words(Some(id), &line);
                    let answer = crate::syntax::words(n, &line, words);
                    self.send_to(id, &[answer]);
                }
                Said::Map(data) => self.hear_map(id, &data),
                Said::Stone(p) => self.use_waystone(id, p),
                Said::Button(what, form) => self.hear_waystone(id, &what, form.as_ref()),
                Said::Trade(other) => {
                    let Some(name) = self.guests.get(&other).map(|g| g.name.clone()) else { continue };
                    let (t, colour) = match self.ask(id, &name, crate::ways::Wish::Trade) {
                        Ok(t) => (t, "green"),
                        Err(t) => (t, "red"),
                    };
                    if let Some(p) = self.home(id).entities.player(id).filter(|_| !t.is_empty()) {
                        p.hint(Compound::new().with("text", t).with("color", colour).into());
                    }
                }
                Said::Form(form) => {
                    self.unite();
                    let Some(p) = self.home(id).entities.player(id).filter(|p| p.operator) else { continue };
                    let who = p.profile.name.clone();
                    let (t, colour) = match self.hear_dashboard(&form) {
                        Ok(t) => (t, "green"),
                        Err(t) => (t, "red"),
                    };
                    crate::say!("{who}: {t}");
                    if let Some(p) = self.home(id).entities.player(id) {
                        p.tell(Compound::new().with("text", t).with("color", colour).into());
                    }
                }
            }
        }
    }

    /// What each player sees: the middle and how far.
    fn views(&self, d: Dimension) -> Vec<(ChunkPos, i32)> {
        let here = self.islands().filter(|w| w.env.dimension == d);
        let mut out: Vec<(ChunkPos, i32)> = here.flat_map(|w| w.entities.players.iter().filter_map(|i| w.entities.get(*i)?.player()?.view)).collect();
        out.extend(self.land.loaded.iter().filter(|c| c.0 == d).map(|c| (c.1, 1)));
        out.extend(self.realms[d.i()].views());
        out
    }

    /// Tells the nursery what the players need: what they see, and one row more, since a new chunk is only done
    /// once it has met its neighbours.
    fn ask_for_chunks(&mut self) {
        // The disk has to keep up, or everything waiting for it would fill the memory.
        if self.writing.len() > MOST_WRITING {
            self.realms.iter().for_each(|r| r.nursery.want(Vec::new()));
            return;
        }
        Dimension::all().for_each(|d| self.ask_in(d));
    }

    fn ask_in(&mut self, d: Dimension) {
        let views = self.views(d);
        let mut best: FxHashMap<ChunkPos, i32> = FxHashMap::default();
        let known = |c: &ChunkPos| self.islands().any(|w| w.env.dimension == d && w.chunks.contains_key(c)) || self.writing.contains_key(&(d, *c));
        for (m, r) in &views {
            for x in -r - 2..=r + 2 {
                for z in -r - 2..=r + 2 {
                    let c = ChunkPos::new(m.x + x, m.z + z);
                    if within(*m, *r, c, 3) && !known(&c) {
                        let far = x * x + z * z;
                        best.entry(c).and_modify(|d| *d = far.min(*d)).or_insert(far);
                    }
                }
            }
        }
        if d == Dimension::Overworld && self.works_ahead() {
            let m = self.world.env.spawn.chunk();
            // After everything that somebody waits for.
            best.extend(self.ahead.list().filter(|c| !known(c)).map(|c| (c, 1_000_000 + (c.x - m.x).pow(2) + (c.z - m.z).pow(2))));
        }
        let mut list: Vec<ChunkPos> = best.keys().copied().collect();
        list.sort_unstable_by_key(|c| (best[c], c.x, c.z));
        self.realms[d.i()].nursery.want(list);
    }

    /// Notes which chunks have reached the disk.
    pub(crate) fn written(&mut self) {
        let Some(d) = &self.disk else { return };
        while let Ok(p) = d.done.try_recv() {
            if let Some(n) = self.writing.get_mut(&p) {
                *n -= 1;
                if *n == 0 {
                    self.writing.remove(&p);
                }
            }
        }
    }

    /// Lets go of chunks nobody is near any more.
    fn unload(&mut self) {
        self.written();
        let step = self.beats.rem_euclid(20) as usize;
        if step != 0 && self.leaving.is_empty() {
            return;
        }
        let views: Vec<_> = Dimension::all().map(|d| self.views(d)).collect();
        // Two chunks of margin, so walking back and forth over an edge loads nothing twice.
        let wanted = |(d, c): &(Dimension, ChunkPos)| views[d.i()].iter().any(|(m, r)| (c.x - m.x).abs().max((c.z - m.z).abs()) <= r + 3);
        if step == 0 {
            for (i, (r, views)) in self.realms.iter().zip(&views).enumerate() {
                r.nursery.tidy(|c| i == 0 && self.ahead.uses(c) || views.iter().any(|(m, r)| (c.x - m.x).abs().max((c.z - m.z).abs()) <= r + 6));
            }
            self.leaving = self.islands().flat_map(|w| w.chunks.keys().map(|c| (w.env.dimension, *c))).filter(|c| !wanted(c)).collect();
        }
        // All of them within a second, however many. If fewer went than came, the trails of fast players would never end.
        let share = self.leaving.len().div_ceil(20 - step);
        for (d, pos) in self.leaving.split_off(self.leaving.len() - share) {
            if wanted(&(d, pos)) {
                continue;
            }
            let Some((c, entities)) = self.home_of(d, pos).and_then(|w| w.remove_chunk(pos)) else { continue };
            self.realms[d.i()].learn(&c);
            if self.world.heeds(On::Chunk) {
                self.chunk_moved(d, pos, 0);
            }
            let had = c.had_entities;
            let blocks = needs_saving(&c).then_some(c);
            self.write_chunk((d, pos), blocks, entities, had);
        }
    }

    /// Without `had`, an empty list of entities is written only if there is something to replace.
    fn write_chunk(&mut self, (world, pos): (Dimension, ChunkPos), blocks: Option<Box<Chunk>>, entities: Vec<Nbt>, had: bool) {
        let Some(d) = &self.disk else { return };
        let entities = Some(entities).filter(|l| !l.is_empty() || had);
        if blocks.is_none() && entities.is_none() {
            return;
        }
        *self.writing.entry((world, pos)).or_default() += 1;
        d.send(Job::Chunk(Leaf { world, pos, blocks, entities, now: self.world.env.game_time }));
    }

    /// Saves everything that changed, a few chunks per tick.
    fn save_some(&mut self) {
        if self.disk.is_none() || self.keeps_still {
            return;
        }
        if self.beats % SAVE_EVERY == 0 {
            self.begin_round();
        }
        // A round takes a minute at most.
        let n = self.round.len().min(self.islands().map(|w| w.chunks.len()).sum::<usize>() / 1200 + 1);
        for pos in self.round.split_off(self.round.len() - n) {
            self.save_chunk(pos);
        }
    }

    /// `save-all`: everything within one tick, so that all files belong to the same moment.
    pub(crate) fn save_now(&mut self) -> Result<String, String> {
        if self.disk.is_none() {
            return Err("Unable to save the game (is there enough disk space?)".into());
        }
        self.begin_round();
        for c in std::mem::take(&mut self.round) {
            self.save_chunk(c);
        }
        Ok("Saved the game".into())
    }

    /// `save-off` and `save-on`.
    pub(crate) fn pause_saving(&mut self, off: bool) -> Result<String, String> {
        if self.keeps_still == off {
            return Err(format!("Saving is already turned {}", if off { "off" } else { "on" }));
        }
        self.keeps_still = off;
        Ok(format!("Automatic saving is now {}", if off { "disabled" } else { "enabled" }))
    }

    fn begin_round(&mut self) {
        self.unite();
        self.round = self.islands().flat_map(|w| w.chunks.keys().map(|c| (w.env.dimension, *c))).collect();
        self.save_level();
        self.realms.iter().for_each(|r| r.nursery.save());
        for id in self.everybody() {
            self.save_player(id);
        }
    }

    /// Starts a backup when it is time, or carries on with one.
    fn mind_backups(&mut self) {
        let Some(state) = self.disk.as_ref().and_then(|d| d.backups.clone()) else { return };
        match std::mem::replace(&mut self.backing, Backing::Not) {
            Backing::Not if self.beats % 20 == 0 => {
                self.played |= !self.sessions.is_empty();
                let s = &self.config.settings;
                let last = state.lock().unwrap_or_else(|e| e.into_inner()).list.last().map_or(0, |b| b.1).max(self.backed);
                if s.backups && self.played && crate::save::backup::now() - last >= s.backup_minutes as i64 * 60 {
                    self.backing = Backing::Asked("regular".into());
                }
            }
            Backing::Not => {}
            // Only one at a time.
            b if state.lock().unwrap_or_else(|e| e.into_inner()).busy => self.backing = b,
            Backing::Asked(why) => {
                self.begin_round();
                self.backing = Backing::Saving(why);
            }
            Backing::Saving(why) if !self.round.is_empty() => self.backing = Backing::Saving(why),
            Backing::Saving(why) => {
                // Everything within one tick, or a chest and the bag it was emptied into could disagree.
                let start = Instant::now();
                self.unite();
                let all: Vec<_> = self.islands().flat_map(|w| w.chunks.keys().map(|c| (w.env.dimension, *c))).collect();
                all.into_iter().for_each(|c| self.save_chunk(c));
                self.save_level();
                for id in self.everybody() {
                    self.save_player(id);
                }
                self.played = false;
                self.backed = crate::save::backup::now();
                if let Some(d) = &self.disk {
                    d.send(Job::Backup { why, last: false });
                }
                crate::note!("saved everything for a backup within {:.1} ms", start.elapsed().as_secs_f32() * 1000.0);
            }
        }
    }

    /// `backup now`.
    pub(crate) fn ask_for_backup(&mut self) -> Result<String, String> {
        if self.disk.as_ref().is_none_or(|d| d.backups.is_none()) {
            return Err("This server keeps no backups".into());
        }
        if !matches!(self.backing, Backing::Not) {
            return Err("A backup is being made already".into());
        }
        self.backing = Backing::Asked("asked for".into());
        Ok("The world is being backed up. This takes a minute or two and does not disturb the game; /backup shows when it is done".into())
    }

    /// `backup`: the last ones.
    pub(crate) fn tell_backups(&self) -> Result<String, String> {
        let state = self.disk.as_ref().and_then(|d| d.backups.as_ref()).ok_or("This server keeps no backups")?;
        let s = state.lock().unwrap_or_else(|e| e.into_inner());
        let lines = s.list.iter().rev().take(8).map(|(id, time, why, added, chunks)| format!("{id}: {} ({why}), {chunks} chunks changed, {}", crate::save::backup::when(*time), crate::save::backup::size(*added)));
        let set = &self.config.settings;
        let head = format!("{} backups, {} together. {}", s.list.len(), crate::save::backup::size(s.size), if set.backups { format!("A new one every {} minutes while somebody plays, and at the end", set.backup_minutes) } else { "New ones are switched off".into() });
        let busy = s.busy || !matches!(self.backing, Backing::Not);
        Ok(std::iter::once(head).chain(busy.then(|| "One is being made now".into())).chain(lines).collect::<Vec<_>>().join("\n"))
    }

    pub(crate) fn save_chunk(&mut self, (d, pos): (Dimension, ChunkPos)) {
        let Some(w) = self.home_of(d, pos) else { return };
        let Some(c) = w.chunks.get_mut(&pos) else { return };
        let blocks = needs_saving(c).then(|| c.snapshot());
        c.unsaved = false;
        let had = c.had_entities;
        let entities = w.save_entities(pos);
        if let Some(c) = w.chunks.get_mut(&pos) {
            c.had_entities = !entities.is_empty();
        }
        self.write_chunk((d, pos), blocks, entities, had);
    }

    pub(crate) fn save_claims(&mut self) {
        self.change_land(|l| l.unsaved = false);
        if let Some(d) = &self.disk {
            d.send(Job::File { name: "vc_claims.dat".into(), data: self.land.save() });
        }
    }

    pub(crate) fn save_level(&mut self) {
        if rare::on(Rare::Save) {
            self.rare_ok(None, Rare::Save, |_| rare::some());
        }
        self.save_together(&[]);
        let portals = self.known_portals();
        if self.land.unsaved {
            self.save_claims();
        }
        self.save_worlds();
        let packs = self.later.save().map(|c| {
            let one = |d: Dimension| {
                let l: Vec<i32> = self.realms[d.i()].kept().flat_map(|c| [c.x, c.z]).collect();
                (!l.is_empty()).then(|| Nbt::from(Compound::new().with("in", d.name()).with("chunks", Nbt::IntArray(l))))
            };
            c.with("kept", Dimension::all().filter_map(one).collect::<Vec<_>>())
        });
        if let Some(d) = &self.disk {
            packs.into_iter().for_each(|data| d.send(Job::File { name: crate::command::pack::FILE.into(), data }));
            let data = crate::save::level::save(&self.world.env, &self.weather, self.config.flat);
            d.send(Job::File { name: "level.dat".into(), data });
            for (r, world) in self.realms.iter().zip(Dimension::all()) {
                if let Some(s) = &r.structures {
                    d.send(Job::File { name: structures_file(world), data: s.save() });
                }
            }
            d.send(Job::File { name: "vc_portals.dat".into(), data: portals });
            d.send(Job::File { name: "vc_deaths.dat".into(), data: self.save_deaths() });
            d.send(Job::File { name: crate::people::FILE.into(), data: crate::people::save(&self.people) });
            d.send(Job::File { name: crate::places::FILE.into(), data: crate::places::save(&self.waystones) });
            d.send(Job::File { name: "vc_ahead.dat".into(), data: self.ahead.save() });
            if std::mem::take(&mut self.board.unsaved) {
                d.send(Job::File { name: crate::score::FILE.into(), data: self.board.save() });
            }
            if std::mem::take(&mut self.bars.unsaved) {
                d.send(Job::File { name: crate::bossbar::FILE.into(), data: self.bars.save() });
            }
            let fight = self.fight.as_ref().or_else(|| self.others.iter().find_map(|w| w.fight.as_ref())).map(|f| f.save());
            let mut sagas = Compound::new().with("raids", self.world.raids.save()).with("visitors", self.visitors.save());
            fight.into_iter().for_each(|f| sagas.set("dragon", f));
            d.send(Job::File { name: "vc_raids.dat".into(), data: sagas });
            for (name, data) in crate::maps::Maps::take_changed(&self.world.maps) {
                d.send(Job::File { name, data });
            }
        }
    }

    /// Saves players so that a crash cannot come between them, together with everybody and everything they are tied to.
    pub(crate) fn save_together(&mut self, ids: &[i32]) {
        let tied = std::mem::take(&mut self.tied);
        let mut files = Vec::new();
        if std::mem::take(&mut self.plugins_unsaved) {
            files.push((crate::plugins::FILE.to_owned(), crate::plugins::save(&self.plugin_data)));
        }
        for id in self.everybody() {
            if ids.contains(&id) || self.entity(id).is_some_and(|e| tied.contains(&e.uuid)) {
                files.extend(self.player_data(id));
            }
        }
        if let Some(d) = self.disk.as_ref().filter(|_| !files.is_empty()) {
            d.send(Job::Together(files));
        }
    }

    pub(crate) fn save_player(&mut self, id: i32) {
        if self.entity(id).is_some_and(|e| self.tied.contains(&e.uuid)) {
            return self.save_together(&[id]);
        }
        if let (Some((name, data)), Some(d)) = (self.player_data(id), &self.disk) {
            d.send(Job::File { name, data });
        }
    }

    /// The file of a player and what belongs into it.
    fn player_data(&mut self, id: i32) -> Option<(String, Compound)> {
        let pearls = self.pearls_of(id);
        let w = self.home(id);
        let d = w.env.dimension;
        let mount = w.entities.get(id).and_then(|e| e.vehicle).and_then(|v| w.entities.get(v)).map(|v| v.uuid);
        let root = w.own_mount(id).and_then(|v| crate::save::entity::save(w, v));
        let e = w.entities.get_mut(id)?;
        let mut data = crate::save::entity::save_player(e);
        if let (Some(on), Some(root)) = (mount, root) {
            data.set("RootVehicle", Compound::new().with("Attach", on.save()).with("Entity", root));
        }
        if !pearls.is_empty() {
            data.set("ender_pearls", pearls);
        }
        let data = data.with("Dimension", d.full().as_str());
        let uuid = e.p().profile.uuid;
        self.left.insert(uuid, data.clone());
        Some((player_file(uuid), data))
    }

    /// What is known of a player who is not here.
    /// Whether a chunk has been saved. Another thread may still be writing it.
    pub(crate) fn on_disk(&self, d: Dimension, c: ChunkPos) -> bool {
        self.writing.contains_key(&(d, c)) || self.disk.as_ref().is_some_and(|s| s.store.read(d, crate::save::store::Kind::Blocks, c).is_ok_and(|c| c.is_some()))
    }

    pub(crate) fn file_of(&self, uuid: u128) -> Option<Compound> {
        self.left.get(&uuid).cloned().or_else(|| self.disk.as_ref()?.store.read_file(&player_file(uuid)))
    }

    pub(crate) fn keep_file(&mut self, uuid: u128, data: Compound) {
        self.left.insert(uuid, data.clone());
        if let Some(d) = &self.disk {
            d.send(Job::File { name: player_file(uuid), data });
        }
    }

    pub(crate) fn disk(&self) -> Option<&SaveThread> {
        self.disk.as_ref()
    }

    pub(crate) fn store(&self) -> Option<Arc<Store>> {
        self.disk.as_ref().map(|d| d.store.clone())
    }

    /// How long the server has been up.
    pub(crate) fn running(&self) -> Duration {
        self.start.elapsed()
    }

    /// Saves everything and waits until it is on the disk.
    /// Saves everything. A last backup may take longer than there is time.
    pub fn stop(&mut self, backup: bool) {
        _ = self.plugin_event(On::Stopping, None, "");
        for c in self.sessions.keys().copied().collect::<Vec<_>>() {
            self.leave(c);
        }
        self.post(About::Server, || if self.restarts { "The server restarts" } else { "The server has stopped" }.into());
        self.end_journeys();
        self.realms.iter().for_each(|r| r.nursery.close());
        self.arrivals();
        self.unite();
        for c in self.islands().flat_map(|w| w.chunks.keys().map(|c| (w.env.dimension, *c))).collect::<Vec<_>>() {
            self.save_chunk(c);
        }
        self.save_level();
        if let Some(d) = self.disk.take() {
            d.send(Job::Sync);
            if backup && d.backups.is_some() && self.config.settings.backups && self.played {
                crate::say!("keeping a backup of what has changed");
                d.send(Job::Backup { why: "at the end".into(), last: true });
            }
        }
        self.tend_history();
        self.history.keeper = None;
        if let Some(d) = self.discord.take() {
            d.close();
        }
    }

    /// Whether a sprint makes ticks faster than some player can take them.
    pub fn outruns_players(&self) -> bool {
        self.sessions.values().any(|s| s.sink.is_behind())
    }

    fn flush(&mut self) {
        let mut gone = Vec::new();
        for (conn, s) in &mut self.sessions {
            let islands = std::iter::once(&mut self.world).chain(&mut self.others);
            let Some(p) = islands.filter(|w| w.entities.has(s.entity)).find_map(|w| w.entities.player(s.entity)) else { continue };
            let packets = std::mem::take(&mut p.out);
            let sent = packets.is_empty() || s.sink.send(packets);
            if p.gone || !sent {
                gone.push(*conn);
            }
        }
        gone.into_iter().for_each(|c| self.leave(c));
    }
}

fn needs_saving(c: &Chunk) -> bool {
    c.unsaved || !c.entities.is_empty() || !c.block_ticks.is_empty() || !c.fluid_ticks.is_empty()
}

fn player_file(uuid: u128) -> String {
    let h = format!("{uuid:032x}");
    format!("players/data/{}-{}-{}-{}-{}.dat", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

pub(crate) fn structures_file(d: Dimension) -> String {
    match d {
        Dimension::Overworld => "vc_structures.dat".into(),
        Dimension::Nether => "vc_structures_nether.dat".into(),
        Dimension::End => "vc_structures_end.dat".into(),
        d => format!("dimensions/{}/structures.dat", d.path()),
    }
}

fn time_of(env: &Env) -> Writer {
    let mut w = Writer::packet(play_out::SET_TIME);
    let clocks = [("overworld", env.day_time, env.pace), ("the_end", env.end_time, env.end_pace)];
    w.i64(env.game_time).varint(clocks.len() as i32);
    for (name, time, pace) in clocks {
        let clock = data().clocks.iter().position(|d| d == name).unwrap_or(0);
        w.varint(clock as i32).varlong(time).f32(pace.part).f32(if env.rules.advance_time && !pace.paused { pace.rate } else { 0.0 });
    }
    w
}

pub(crate) fn spawn_packet(d: Dimension, at: BlockPos) -> Writer {
    let mut w = Writer::packet(play_out::SET_DEFAULT_SPAWN_POSITION);
    w.str(&d.full()).pos(at.x, at.y, at.z).f32(0.0).f32(0.0);
    w
}

fn seed_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as i64)
}

fn forget(c: ChunkPos) -> Writer {
    let mut w = Writer::packet(play_out::FORGET_LEVEL_CHUNK);
    // A chunk position is one long here: x in the low half.
    w.i64((c.x as u32 as i64) | (c.z as i64) << 32);
    w
}

pub fn game_event(kind: u8, v: f32) -> Writer {
    let mut w = Writer::packet(play_out::GAME_EVENT);
    w.u8(kind).f32(v);
    w
}

impl World {
    /// The tick of one island, together with what its players need.
    fn run(&mut self, simulation: i32, view: i32) {
        let bend = self.env.bend(self.env.dimension);
        let (simulation, view) = (bend.near.unwrap_or(simulation), bend.view.unwrap_or(view));
        self.welcome();
        self.tie();
        self.activate(simulation);
        self.tick();
        self.stream_chunks(view);
        self.keep_alive();
        self.deliver();
    }

    /// Marks the chunks near players, the only ones where things happen.
    fn activate(&mut self, far: i32) {
        let mut now: Vec<ChunkPos> = self.entities.players.iter().filter_map(|p| self.entities.get(*p)).filter(|e| !e.has_left()).map(Entity::chunk).collect();
        now.sort_unstable_by_key(|c| (c.x, c.z));
        now.dedup();
        let d = self.env.dimension;
        let World { centers, chunks, land, tickets, reach, .. } = self;
        let near = |c: ChunkPos| now.iter().any(|p| (p.x - c.x).abs().max((p.z - c.z).abs()) <= far) || land.loaded.contains(&(d, c)) || tickets.iter().any(|t| (t.0.x - c.x).abs().max((t.0.z - c.z).abs()) <= t.1);
        match centers {
            Some(old) if *reach == far => {
                if *old == now {
                    return;
                }
                // Only what is around players who came or went can have changed.
                let key = |c: &ChunkPos| (c.x, c.z);
                let not_in = |l: &[ChunkPos], c: &ChunkPos| l.binary_search_by_key(&key(c), key).is_err();
                let moved: Vec<ChunkPos> = old.iter().filter(|c| not_in(&now, c)).chain(now.iter().filter(|c| not_in(old, c))).copied().collect();
                if moved.len() as i32 * (2 * far + 1).pow(2) < 2 * chunks.len() as i32 {
                    for m in moved {
                        for x in m.x - far..=m.x + far {
                            for z in m.z - far..=m.z + far {
                                let c = ChunkPos::new(x, z);
                                if let Some(c) = chunks.get_mut(&c) {
                                    c.active = near(c.pos);
                                }
                            }
                        }
                    }
                } else {
                    chunks.values_mut().for_each(|c| c.active = near(c.pos));
                }
            }
            _ => chunks.values_mut().for_each(|c| c.active = near(c.pos)),
        }
        *reach = far;
        *centers = Some(now);
    }

    fn keep_alive(&mut self) {
        let now = self.env.now;
        let time = self.env.game_time;
        if time % 20 != 0 {
            return;
        }
        for id in self.entities.players.clone() {
            let Some(p) = self.entities.player(id) else { continue };
            match p.keep_alive {
                Some((_, since)) if now - since > 30_000 => {
                    crate::warning!("{} did not answer for 30 seconds", p.profile.name);
                    p.gone = true;
                }
                Some(_) => {}
                None if time % 200 == 0 => {
                    p.keep_alive = Some((now, now));
                    let mut w = Writer::packet(play_out::KEEP_ALIVE);
                    w.i64(now);
                    p.send(&w);
                }
                None => {}
            }
        }
    }

    fn stream_chunks(&mut self, view: i32) {
        let bent = !self.env.bends.is_empty();
        for id in self.entities.players.clone() {
            let World { entities, chunks, want, .. } = &mut *self;
            let Some(e) = entities.get_mut(id) else { continue };
            let (center, left, dead) = (e.chunk(), e.has_left(), e.is_dead());
            let p = e.p();
            if left {
                if p.view.take().is_some() {
                    p.waiting.clear();
                    // The land stays in sight behind the death screen.
                    for c in std::mem::take(&mut p.sent).into_iter().filter(|_| !dead) {
                        p.send(&forget(c));
                    }
                    for e in self.entities.ids() {
                        self.update_sight(id, e);
                    }
                }
                continue;
            }
            let radius = p.settings.view_distance.clamp(2, view);
            if p.view != Some((center, radius)) {
                // Where plugins let players see further than elsewhere, clients have to make room for that.
                if bent && p.view.map(|v| v.1) != Some(radius) {
                    let mut w = Writer::packet(play_out::SET_CHUNK_CACHE_RADIUS);
                    w.varint(view);
                    p.send(&w);
                }
                if p.view.map(|v| v.0) != Some(center) {
                    let mut w = Writer::packet(play_out::SET_CHUNK_CACHE_CENTER);
                    w.varint(center.x).varint(center.z);
                    p.send(&w);
                }
                p.view = Some((center, radius));
                *want = true;
                p.waiting.retain(|c| in_view(center, radius, *c));
                let old: Vec<_> = p.sent.iter().copied().filter(|c| !in_view(center, radius, *c)).collect();
                for c in old {
                    p.sent.remove(&c);
                    p.send(&forget(c));
                }
                for x in center.x - radius - 1..=center.x + radius + 1 {
                    for z in center.z - radius - 1..=center.z + radius + 1 {
                        let c = ChunkPos::new(x, z);
                        if in_view(center, radius, c) && !p.sent.contains(&c) {
                            p.waiting.insert(c);
                        }
                    }
                }
            }
            let budget = p.chunk_budget();
            if budget == 0 || p.waiting.is_empty() {
                continue;
            }
            let mut near: Vec<_> = p.waiting.iter().copied().filter(|c| chunks.get(c).is_some_and(|c| c.marks.is_empty())).collect();
            let far = |c: &ChunkPos| (c.x - center.x).pow(2) + (c.z - center.z).pow(2);
            near.sort_unstable_by_key(|c| (far(c), c.x, c.z));
            near.truncate(budget);
            let ready = near.iter().map(|pos| (*pos, self.chunk_packet(*pos))).collect();
            if let Some(p) = self.entities.player(id) {
                p.send_chunks(ready);
            }
            if rare::on(Rare::ChunkShown) {
                for c in &near {
                    let to = Some(rare::spot(self, [c.x as f64 * 16.0, 0.0, c.z as f64 * 16.0]));
                    self.with_entity(id, |w, e| w.rarely(Some(e), Rare::ChunkShown, |_, _| Event { to, ..rare::some() }));
                }
            }
            self.chunks_shown(id, &near);
        }
    }

    /// The sections of a chunk that are fully lit from above and touch only air, as a mask. Clients assume so
    /// when they hear nothing.
    fn open_sky(&self, pos: ChunkPos) -> u32 {
        let mut around = Vec::with_capacity(9);
        for (x, z) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
            match self.chunks.get(&ChunkPos::new(pos.x + x, pos.z + z)) {
                Some(c) => around.push(c),
                None => return 0,
            }
        }
        // Light has one section more than blocks at both ends.
        let empty = |s: usize| s == 0 || around.iter().all(|c| c.sections.get(s - 1).is_none_or(|s| s.is_empty()));
        let light = &self.chunks[&pos].sky_light;
        let open = |s: &usize| light[*s] == crate::light::Levels::Uniform(15) && (s.saturating_sub(1)..=s + 1).all(empty);
        (0..light.len()).rev().take_while(open).fold(0, |m, s| m | 1 << s)
    }

    /// A whole chunk with its block entities, ready to send.
    fn chunk_packet(&self, pos: ChunkPos) -> frame::Outgoing {
        let c = &self.chunks[&pos];
        let shown: Vec<_> = c.entities.keys().map(|k| c.unkey(*k)).filter_map(|p| Some((p, self.shown_block_entity(p)?))).collect();
        let packet = c.packet(!self.open_sky(pos), |w| {
            w.varint(shown.len() as i32);
            for (p, (kind, nbt)) in &shown {
                w.u8(((p.x & 15) << 4 | p.z & 15) as u8).i16(p.y as i16).varint(*kind);
                Nbt::from(nbt.clone()).write(w);
            }
        });
        frame::Outgoing::new(packet.0, COMPRESSION)
    }
}

/// Translated text with one argument.
pub fn translate(key: &str, color: &str, arg: &str) -> Nbt {
    Compound::new().with("translate", key).with("color", color).with("with", vec![Nbt::from(arg)]).into()
}

pub fn player_info<'a>(players: impl Iterator<Item = &'a Player>) -> Writer {
    let mut list = Writer::new();
    let mut n = 0;
    for p in players {
        n += 1;
        list.uuid(p.profile.uuid).str(&p.profile.name);
        p.profile.write_properties(&mut list);
        // No chat session, game mode, listed, latency, name to show, list order, hat.
        let name = p.shown_name();
        list.bool(false).varint(p.mode as i32).bool(true).varint(p.latency).bool(name.is_some());
        name.iter().for_each(|n| n.write(&mut list));
        list.varint(0).bool(p.settings.skin_parts & 0x40 != 0);
    }
    let mut w = Writer::packet(play_out::PLAYER_INFO_UPDATE);
    w.u8(0xFF).varint(n).bytes(&list.0);
    w
}

