//! Worlds beyond the three of Minecraft, which plugins open and close. Each has its own time, weather, rules, difficulty,
//! border and spawn, as on Paper.
//!
//! The server works with one set of these, that of the Overworld. Whatever is done to another world happens while the
//! game wears the set of that world, so that no command and no clock has to know that there is more than one.

use crate::border::Border;
use crate::chunk::{Chunk, Height, Stage};
use crate::game::{Game, Weather, structures_file};
use crate::ground::{Ground, Wants};
use crate::making::Maker;
use crate::nursery::Nursery;
use crate::pos::{BlockPos, ChunkPos, Dir, PosExt};
use crate::save::writer::Job;
use crate::travel::Realm;
use crate::world::{Env, Rules};
use std::sync::{Arc, mpsc};
use vs_data::ids::block;
use vs_data::{AIR, Dimension, State, default_state};
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

/// The ground of a world without hills: blocks from the bottom up, and one biome.
#[derive(Clone, Debug, PartialEq)]
pub struct Flat {
    pub layers: Vec<(State, i32)>,
    pub biome: u8,
}

impl Flat {
    fn biome(name: &str) -> u8 {
        vs_data::data().entry("worldgen/biome", name.trim_start_matches("minecraft:")).unwrap_or(0) as u8
    }

    /// Minecraft's own.
    pub fn usual() -> Self {
        let l = [(block::BEDROCK, 1), (block::DIRT, 2), (block::GRASS_BLOCK, 1)];
        Self { layers: l.map(|(b, n)| (default_state(b), n)).into(), biome: Self::biome("plains") }
    }

    /// From text like `bedrock 1,dirt 2,grass_block 1;plains`.
    pub fn read(s: &str) -> Option<Self> {
        let (l, biome) = s.split_once(';')?;
        let layers = l.split(',').filter(|l| !l.is_empty()).map(|l| {
            let (b, n) = l.rsplit_once(' ')?;
            Some((crate::feature::template::state_of(b)?, n.parse().ok()?))
        });
        Some(Self { layers: layers.collect::<Option<_>>()?, biome: Self::biome(biome) })
    }

    fn make(&self, d: Dimension, pos: ChunkPos) -> Box<Chunk> {
        let mut c = Chunk::empty_in(d, pos, self.biome);
        let mut y = d.min_y();
        for (s, n) in &self.layers {
            for y in y..(y + n).min(d.max_y()) {
                if *s != AIR {
                    (0..256).for_each(|i| _ = c.set(i & 15, y, i >> 4, *s));
                }
            }
            y += n;
        }
        c.rebuild_heights();
        c.stage = Stage::Full;
        Box::new(c)
    }
}

/// What a world is made of. Written down with it, so that it always opens the same.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Make {
    pub seed: i64,
    /// As `Flat::read` takes it. Nothing for Minecraft's own hills.
    pub flat: Option<String>,
    pub structures: bool,
    /// `amplified`, `large_biomes` or nothing.
    pub style: String,
}

pub(crate) struct Extra {
    pub d: Dimension,
    pub open: bool,
    pub make: Make,
    /// Only what belongs to one world counts, see `swap`.
    pub env: Env,
    pub weather: Weather,
    pub sleepers: (i32, i32),
}

/// Exchanges everything that each world has for itself.
fn swap(a: &mut Env, b: &mut Env) {
    macro_rules! each { ($($f:ident)*) => { $(std::mem::swap(&mut a.$f, &mut b.$f);)* } }
    each!(seed zoom spawn difficulty rules day_time pace end_time end_pace raining thundering rain thunder borders);
}

fn file_of(d: Dimension) -> String {
    format!("dimensions/{}/world.dat", d.path())
}

/// The list in `level.dat`: names and kinds, in the order of their numbers.
pub(crate) fn list() -> Vec<Nbt> {
    Dimension::all().skip(3).map(|d| Compound::new().with("name", d.name()).with("kind", d.kind().name()).into()).collect()
}

/// Names and kinds from there.
pub(crate) fn known(level: &Compound) -> Vec<(String, Dimension)> {
    let own = level.compound("Data").and_then(|c| c.compound(crate::save::OWN));
    let list = own.map(|c| c.list("worlds")).unwrap_or_default();
    list.iter().filter_map(|n| n.as_compound()).filter_map(|c| Some((c.str("name")?.to_owned(), Dimension::named(c.str("kind")?)?))).collect()
}

impl Game {
    pub fn is_open(&self, d: Dimension) -> bool {
        !d.is_extra() || self.extras.get(d.i() - 3).is_some_and(|e| e.open)
    }

    /// Everything that can be entered.
    pub fn open_worlds(&self) -> impl Iterator<Item = Dimension> {
        Dimension::all().filter(|d| self.is_open(*d))
    }

    pub(crate) fn is_flat(&self, d: Dimension) -> bool {
        match self.extras.get(d.i().wrapping_sub(3)) {
            Some(e) => e.make.flat.is_some(),
            None => self.config.flat && d == Dimension::Overworld,
        }
    }

    /// Everybody has a number and a place in the lists, whether open or not.
    pub(crate) fn number_worlds(&mut self) {
        for d in Dimension::all().skip(3 + self.extras.len()) {
            let nursery = Nursery::new(d, None, None, self.pool.clone(), 0, 0);
            nursery.close();
            self.realms.push(Realm::new(nursery, None, &[]));
            self.extras.push(Extra { d, open: false, make: Make::default(), env: Env::default(), weather: Weather::default(), sleepers: (0, 0) });
        }
    }

    /// Puts on the time, weather and rules of another world, or takes them off again.
    fn wear(&mut self, d: Dimension) {
        if let Some(e) = self.extras.get_mut(d.i().wrapping_sub(3)) {
            swap(&mut self.world.env, &mut e.env);
            std::mem::swap(&mut self.weather, &mut e.weather);
            std::mem::swap(&mut self.sleepers, &mut e.sleepers);
        }
    }

    /// From now on, `self.world.env` has the time, weather and rules of this world. Returns whether there was anything to
    /// do, which has to be undone.
    pub(crate) fn dress(&mut self, d: Dimension) -> bool {
        if self.worn.is_some() || !d.is_extra() || !self.is_open(d) {
            return false;
        }
        self.wear(d);
        self.worn = Some(d);
        true
    }

    pub(crate) fn undress(&mut self, d: Dimension) {
        self.worn = None;
        self.wear(d);
        let env = self.env_of(d);
        self.others.iter_mut().filter(|w| w.env.dimension == d).for_each(|w| w.env = env.clone());
    }

    /// What holds in a world.
    pub(crate) fn env_of(&self, d: Dimension) -> Env {
        let mut env = self.world.env.of(d);
        if let Some(e) = self.extras.get(d.i().wrapping_sub(3)).filter(|_| self.worn != Some(d)) {
            let own = &e.env;
            macro_rules! each { ($($f:ident)*) => { $(env.$f = own.$f.clone();)* } }
            each!(seed zoom spawn difficulty rules day_time pace end_time end_pace borders);
            if d.kind() == Dimension::Overworld {
                each!(raining thundering rain thunder);
            }
        }
        env
    }

    /// The world whose time and rules count at the moment.
    pub(crate) fn worn(&self) -> Dimension {
        self.worn.unwrap_or_default()
    }

    /// Whether the clock and the rules of `self.world` are those of this world.
    pub(crate) fn follows(&self, d: Dimension) -> bool {
        if d.is_extra() { self.worn == Some(d) } else { self.worn.is_none() }
    }

    /// Tells everybody who lives by the same clock and rules.
    pub(crate) fn tell_followers(&mut self, packet: Writer) {
        if self.extras.iter().all(|e| !e.open) {
            return self.broadcast(packet);
        }
        for d in self.open_worlds().filter(|d| self.follows(*d)).collect::<Vec<_>>() {
            self.broadcast_in(d, packet.clone());
        }
    }

    /// Time and weather of the other worlds go on.
    pub(crate) fn tend_worlds(&mut self, runs: bool) {
        for i in 0..self.extras.len() {
            let e = &self.extras[i];
            if !e.open {
                continue;
            }
            let (d, there) = (e.d, self.others.iter().any(|w| w.env.dimension == e.d));
            if !there && self.beats % 20 != 0 && !runs {
                continue;
            }
            self.wear(d);
            self.worn = Some(d);
            if runs {
                if d.kind() == Dimension::Overworld {
                    self.advance_weather();
                    self.sleep();
                }
                self.advance_clocks();
            }
            if self.beats % 20 == 0 {
                let w = self.time_packet();
                self.broadcast_in(d, w);
            }
            self.worn = None;
            self.wear(d);
        }
    }

    /// Opens a world, or makes a new one. One that is on the disk stays what it was, whatever is asked for.
    pub fn open_world(&mut self, name: &str, kind: Dimension, make: Make, wants: Option<Wants>) -> Result<Dimension, String> {
        if self.worn.is_some() {
            return Err("Another world is being changed right now".into());
        }
        let mut d = Dimension::add(name, kind).ok_or(format!("A world cannot be called {name}"))?;
        // Somebody has deleted its files. Claims, homes and backups of the old one must not turn up in the new one.
        let used = |d: Dimension| self.disk.as_ref().is_none_or(|s| s.store.root().join("dimensions").join(d.path()).exists());
        if !self.is_open(d) && d.i() < self.realms.len() && (!used(d) || d.kind() != kind) {
            d.bury();
            d = Dimension::add(name, kind).ok_or("There are too many worlds")?;
        }
        self.number_worlds();
        if self.is_open(d) {
            return Ok(d);
        }
        self.unite();
        self.written();
        let begin = std::time::Instant::now();
        let store = self.store();
        let mut weather = Weather::default();
        let mut env = Env { day_time: 0, difficulty: self.world.env.difficulty, rules: Rules::default(), ..Env::new(make.seed) };
        let mut make = make;
        let saved = store.as_ref().and_then(|s| s.read_file(&file_of(d)));
        if let Some(c) = &saved {
            crate::save::level::load(c, &mut env, &mut weather);
            if let Some(m) = c.compound("made") {
                make = Make { seed: env.seed, flat: m.str("flat").map(str::to_owned), structures: m.int("structures") != Some(0), style: m.str("style").unwrap_or_default().to_owned() };
            }
        }
        env.zoom = vs_gen::terrain::zoom_seed(env.seed);
        let flat = match &make.flat {
            Some(f) => Some(Flat::read(f).ok_or(format!("This is no ground for a world: {f}"))?),
            None => None,
        };
        let hills = wants.is_none_or(|w| w.hills || w.decorate);
        let maker = match flat {
            Some(_) => None,
            None if !hills => None,
            None => Some(Arc::new(Maker::new(&self.root, env.seed, d, make.structures, &make.style).map_err(|e| e.to_string())?)),
        };
        let made = begin.elapsed();
        let origin = maker.as_ref().filter(|_| d.kind() == Dimension::Overworld).map_or((0, 0), |m| m.terrain.origin());
        let structures = maker.as_ref().and_then(|m| m.structures.clone());
        if let (Some(s), Some(c)) = (&structures, store.as_ref().and_then(|s| s.read_file(&structures_file(d)))) {
            s.load(&c);
        }
        let own = maker.clone();
        // Whoever makes the ground without Minecraft's decoration gets none.
        let maker = maker.filter(|_| wants.is_none_or(|w| w.decorate));
        let mut nursery = Nursery::new(d, maker, store.clone(), self.pool.clone(), self.workers, env.zoom);
        if let Some(wants) = wants {
            let g = Arc::new(Ground { hub: self.world.env.plugins.clone(), world: d, wants });
            let (h, seed) = (g.clone(), env.seed);
            let below = move |c| match (&flat, &own) {
                _ if !wants.hills => None,
                (Some(f), _) => Some(f.make(d, c)),
                (_, Some(m)) => Some(m.ground(c)),
                _ => None,
            };
            nursery.lay(Box::new(move |c| g.make(c, below(c))), wants.populate.then(|| Box::new(move |c, l| h.populate(c, seed, l)) as _));
        } else if let Some(f) = flat {
            nursery.lay(Box::new(move |c| f.make(d, c)), None);
        }
        let portals = store.as_ref().and_then(|s| s.read_file("vc_portals.dat"));
        structures.iter().for_each(|s| _ = s.asks.set(self.world.env.plugins.clone()));
        self.realms[d.i()] = Realm::new(nursery, structures, match portals.as_ref().and_then(|c| c.get(d.name())) {
            Some(Nbt::IntArray(v)) => v,
            _ => &[],
        });
        self.extras[d.i() - 3] = Extra { d, open: true, make, env, weather, sleepers: (0, 0) };
        if saved.is_none() {
            let spawn = self.spawn_of_new(d, ChunkPos::new(origin.0, origin.1));
            self.extras[d.i() - 3].env.spawn = spawn;
            self.save_world(d);
            self.save_level();
        }
        crate::say!("The world {} is open ({} ms, of which {} for its rules of terrain)", d.name(), begin.elapsed().as_millis(), made.as_millis());
        Ok(d)
    }

    /// Where one arrives in a new world.
    fn spawn_of_new(&mut self, d: Dimension, origin: ChunkPos) -> BlockPos {
        if d.kind() == Dimension::Overworld {
            return self.first_spawn(d, origin);
        }
        self.need_in(d, origin);
        let Some(w) = self.home_of(d, origin) else { return BlockPos::new(0, 64, 0) };
        let top = |x: i32, z: i32| w.height(Height::MotionBlocking, BlockPos::new(x, 0, z));
        let firm = |p: BlockPos| w.get(p).is_air() && w.get(p.rel(Dir::Up)).is_air() && w.get(p.rel(Dir::Down)).solid();
        let columns = || (0..256).map(|i| (origin.x * 16 + (i & 15), origin.z * 16 + (i >> 4)));
        let found = match d.kind() {
            Dimension::Nether => (32..120).find_map(|y| columns().map(|(x, z)| BlockPos::new(x, y, z)).find(|p| firm(*p))),
            _ => columns().map(|(x, z)| BlockPos::new(x, top(x, z), z)).find(|p| p.y > w.low() && firm(*p)),
        };
        found.unwrap_or(BlockPos::new(0, 64, 0))
    }

    pub(crate) fn save_worlds(&mut self) {
        self.extras.iter().filter(|e| e.open).map(|e| e.d).collect::<Vec<_>>().into_iter().for_each(|d| self.save_world(d));
    }

    fn save_world(&mut self, d: Dimension) {
        let (Some(to), Some(e)) = (self.disk(), self.extras.get(d.i() - 3)) else { return };
        let mut c = crate::save::level::save(&e.env, &e.weather, e.make.flat.is_some());
        let mut made = Compound::new().with("structures", e.make.structures).with("style", e.make.style.as_str());
        e.make.flat.iter().for_each(|f| made.set("flat", f.as_str()));
        c.set("made", made);
        to.send(Job::File { name: file_of(d), data: c });
    }

    /// Closes a world. Its files are free afterwards, so that whoever asked may delete or copy them.
    pub fn close_world(&mut self, d: Dimension, save: bool) -> Result<(), String> {
        if !d.is_extra() {
            return Err(format!("{} always stays open", d.name()));
        }
        if !self.is_open(d) {
            return Err(format!("{} is not open", d.name()));
        }
        self.unite();
        if self.islands().any(|w| w.env.dimension == d && !w.entities.players.is_empty()) {
            return Err(format!("There are still players in {}", d.name()));
        }
        self.realms[d.i()].nursery.close();
        for l in self.realms[d.i()].nursery.take(false) {
            self.admit(d, l);
        }
        self.unite();
        if save {
            let all: Vec<_> = self.islands().filter(|w| w.env.dimension == d).flat_map(|w| w.chunks.keys().map(|c| (d, *c))).collect();
            all.into_iter().for_each(|c| self.save_chunk(c));
            if let (Some(to), Some(s)) = (self.disk(), &self.realms[d.i()].structures) {
                to.send(Job::File { name: structures_file(d), data: s.save() });
            }
            self.save_world(d);
        }
        self.save_level();
        self.others.retain(|w| w.env.dimension != d);
        if let Some(to) = self.disk() {
            let (done, wait) = mpsc::channel();
            to.send(Job::Tell(done));
            _ = wait.recv();
            to.store.let_go(d);
        }
        self.written();
        let e = &mut self.extras[d.i() - 3];
        e.open = false;
        let nursery = Nursery::new(d, None, None, self.pool.clone(), 0, 0);
        nursery.close();
        // Where its portals are stays known, for when it is opened again.
        self.realms[d.i()].nursery = nursery;
        self.realms[d.i()].structures = None;
        crate::say!("The world {} is closed", d.name());
        Ok(())
    }

    /// The border of a world.
    pub(crate) fn border_of(&self, d: Dimension) -> Border {
        match self.extras.get(d.i().wrapping_sub(3)).filter(|_| self.worn != Some(d)) {
            Some(e) => e.env.borders[d.kind().i()],
            None => self.world.env.borders[d.kind().i()],
        }
    }

    /// Where one arrives in a world without going anywhere special.
    pub fn arrival_in(&mut self, d: Dimension) -> [f64; 3] {
        if !d.is_extra() {
            return self.spawn_place();
        }
        let p = self.env_of(d).spawn;
        [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5]
    }
}

#[test]
fn ground() {
    crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
    let f = Flat::read("bedrock 1,stone 3,air 2,oak_log[axis=x] 1;the_void").unwrap();
    assert_eq!(f.layers.len(), 4);
    assert_eq!(Flat::read(";the_void").unwrap().layers, []);
    assert_eq!(Flat::read("no_such_thing 1;plains"), None);
    let c = f.make(Dimension::Overworld, ChunkPos::new(3, -2));
    assert!(c.get(4, -64, 5).is(block::BEDROCK) && c.get(4, -61, 5).is(block::STONE) && c.get(4, -60, 5).is_air() && c.get(15, -58, 15).is(block::OAK_LOG));
}
