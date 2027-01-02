//! Villages, mineshafts, temples and all the other things that are larger than a chunk.
//!
//! What a structure looks like follows from the seed and the chunk it starts in. So nothing about it is passed on
//! from chunk to chunk: whoever needs a structure works it out, and the result is kept for the others. The few
//! things that depend on the order in which chunks are made are kept apart, in a `Memory`, and saved.

mod beard;
mod end_city;
mod fortress;
mod mansion;
mod mine;
mod monument;
mod paint;
mod pool;
mod small;
mod stronghold;
mod temple;

pub use paint::WHY;

use crate::climate::Spawn;
use crate::feature::{self, Count, Files, int};
use crate::making::{BiomeSet, has_biome};
use crate::pos::{BlockPos, ChunkPos, MIN_Y, PosExt};
use crate::world::World;
pub use beard::Ground;
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::Value as Json;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use vs_data::{DataError, Dimension, data};
use vs_gen::Generator;
use vs_net::nbt::{Compound, Nbt};
use vs_gen::temperature::SEA_LEVEL;
use vs_math::random::{LegacyRandom, RandomSource, WorldgenRandom};

/// A box of blocks, both corners included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub low: [i32; 3],
    pub high: [i32; 3],
}

impl Area {
    pub const NONE: Area = Area { low: [i32::MAX; 3], high: [i32::MIN; 3] };

    pub fn new(a: [i32; 3], b: [i32; 3]) -> Self {
        Self { low: std::array::from_fn(|i| a[i].min(b[i])), high: std::array::from_fn(|i| a[i].max(b[i])) }
    }

    pub fn of((a, b): (BlockPos, BlockPos)) -> Self {
        Self { low: [a.x, a.y, a.z], high: [b.x, b.y, b.z] }
    }

    /// The part of a chunk where structures may change blocks.
    pub fn chunk(d: Dimension, c: ChunkPos) -> Self {
        Self { low: [c.x * 16, d.min_y() + 1, c.z * 16], high: [c.x * 16 + 15, d.max_y() - 1, c.z * 16 + 15] }
    }

    pub fn corners(&self) -> (BlockPos, BlockPos) {
        let p = |c: [i32; 3]| BlockPos::new(c[0], c[1], c[2]);
        (p(self.low), p(self.high))
    }

    pub fn has(&self, p: BlockPos) -> bool {
        let p = [p.x, p.y, p.z];
        (0..3).all(|i| (self.low[i]..=self.high[i]).contains(&p[i]))
    }

    pub fn meets(&self, o: &Area) -> bool {
        (0..3).all(|i| self.high[i] >= o.low[i] && self.low[i] <= o.high[i])
    }

    /// Whether they share a column.
    pub fn over(&self, o: &Area) -> bool {
        [0, 2].iter().all(|i| self.high[*i] >= o.low[*i] && self.low[*i] <= o.high[*i])
    }

    pub fn holds(&self, o: &Area) -> bool {
        (0..3).all(|i| self.low[i] <= o.low[i] && self.high[i] >= o.high[i])
    }

    pub fn with(&self, o: &Area) -> Area {
        Area { low: std::array::from_fn(|i| self.low[i].min(o.low[i])), high: std::array::from_fn(|i| self.high[i].max(o.high[i])) }
    }

    pub fn grown(&self, n: i32) -> Area {
        Area { low: self.low.map(|v| v - n), high: self.high.map(|v| v + n) }
    }

    pub fn moved(&self, by: [i32; 3]) -> Area {
        Area { low: std::array::from_fn(|i| self.low[i] + by[i]), high: std::array::from_fn(|i| self.high[i] + by[i]) }
    }

    pub fn span(&self, axis: usize) -> i32 {
        self.high[axis] - self.low[axis] + 1
    }

    pub fn center(&self) -> BlockPos {
        let c = |i: usize| self.low[i] + self.span(i) / 2;
        BlockPos::new(c(0), c(1), c(2))
    }
}

/// What a piece needs to put its blocks into a chunk.
pub struct Site<'a> {
    pub w: &'a mut World,
    pub r: &'a mut WorldgenRandom,
    pub all: &'a Structures,
    /// Where blocks may change.
    pub area: Area,
    pub center: ChunkPos,
    /// The bottom of the middle of the first piece.
    pub start: BlockPos,
    pub memory: &'a mut Memory,
    /// Number of the piece.
    pub piece: usize,
}

/// What pieces only find out while they are placed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    /// By piece: how far it was moved up.
    pub lifted: Vec<Option<i32>>,
    /// By piece: things that exist only once and are already there.
    pub done: Vec<u32>,
}

impl Memory {
    pub fn lift(&self, piece: usize) -> Option<i32> {
        self.lifted.get(piece).copied().flatten()
    }

    pub fn set_lift(&mut self, piece: usize, by: i32) {
        if self.lifted.len() <= piece {
            self.lifted.resize(piece + 1, None);
        }
        self.lifted[piece] = Some(by);
    }

    pub fn is_done(&self, piece: usize, bit: u32) -> bool {
        self.done.get(piece).is_some_and(|d| d >> bit & 1 == 1)
    }

    /// Notes that something is done. Returns whether it was not before.
    pub fn first(&mut self, piece: usize, bit: u32) -> bool {
        if self.done.len() <= piece {
            self.done.resize(piece + 1, 0);
        }
        let new = self.done[piece] >> bit & 1 == 0;
        self.done[piece] |= 1 << bit;
        new
    }
}

pub trait Part: Send + Sync {
    fn place(&self, s: &mut Site, area: &Area);
    /// Asked of the first piece when all pieces have been placed in a chunk.
    fn after(&self, _: &mut Site, _: &Start) {}
}

pub struct Piece {
    pub area: Area,
    pub part: Box<dyn Part>,
    /// How the ground meets the piece, by the height of its floor above its bottom. Pieces without follow the ground
    /// themselves.
    pub floor: Option<i32>,
    /// Where other pieces are attached.
    pub joins: Vec<[i32; 3]>,
}

impl Piece {
    pub fn new(area: Area, part: impl Part + 'static) -> Self {
        Self { area, part: Box::new(part), floor: Some(0), joins: Vec::new() }
    }
}

pub struct Start {
    /// Number of the structure.
    pub kind: usize,
    pub chunk: ChunkPos,
    /// Everything the structure has an effect on.
    pub area: Area,
    pub pieces: Vec<Piece>,
    pub memory: Arc<Mutex<Memory>>,
    pub spawns: Arc<[Spawns]>,
}

impl std::fmt::Debug for Start {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "structure {} at {} {}", self.kind, self.chunk.x, self.chunk.z)
    }
}

impl Start {
    /// Whether a place is inside one of the pieces.
    pub fn has_piece_at(&self, p: BlockPos) -> bool {
        let memory = lock(&self.memory);
        self.area.over(&Area::of((p, p))) && self.pieces.iter().enumerate().any(|(i, q)| q.area.moved([0, memory.lift(i).unwrap_or(0), 0]).has(p))
    }

    pub fn has(&self, p: BlockPos, whole: bool) -> bool {
        if whole { self.area.has(p) } else { self.has_piece_at(p) }
    }
}

/// How the ground is changed to fit a structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adapt {
    None,
    Bury,
    Thin,
    Box,
    Enclose,
}

/// Mobs that appear in a structure instead of the usual ones.
pub struct Spawns {
    /// Number of the category.
    pub category: usize,
    /// Anywhere between the pieces, or only inside of them.
    pub whole: bool,
    pub list: Vec<Spawn>,
}

pub struct Structure {
    pub name: String,
    make: Kind,
    biomes: BiomeSet,
    step: usize,
    pub adapt: Adapt,
    pub spawns: Arc<[Spawns]>,
}

enum Kind {
    Pool(Box<pool::Assembly>),
    Built(Box<dyn Fn(&mut Plan) -> Option<Vec<Piece>> + Send + Sync>),
    /// Of other dimensions.
    None,
}

enum Thin {
    Default,
    Old1,
    Old2,
    Old3,
}

enum Spread {
    /// One in every square of so many chunks: distance, how close neighbours may come, whether the middle is
    /// preferred.
    Squares(i32, i32, bool),
    Rings(FxHashSet<ChunkPos>),
}

/// Structures that share their places.
struct Set {
    pub name: String,
    spread: Spread,
    salt: i32,
    chance: f32,
    thin: Thin,
    /// Another set and how far away it has to be.
    avoid: Option<(usize, i32)>,
    list: Vec<(usize, i32)>,
}

type Starts = Arc<[Arc<Start>]>;

/// All structures of a world.
pub struct Structures {
    seed: i64,
    pub terrain: Arc<Generator>,
    pub files: Files,
    pools: pool::Pools,
    /// In the order of the game's registry.
    pub all: Vec<Structure>,
    sets: Vec<Set>,
    tags: FxHashMap<String, Vec<usize>>,
    /// By biome: whether mineshafts end there.
    no_mines: Vec<bool>,
    /// Where monuments may stand.
    monument_waters: BiomeSet,
    starts: [Mutex<FxHashMap<ChunkPos, Arc<OnceLock<Starts>>>>; 16],
    memories: Mutex<FxHashMap<(usize, ChunkPos), Arc<Mutex<Memory>>>>,
    /// The plugins, which may have a say in what is built.
    pub asks: OnceLock<Arc<crate::plugins::Hub>>,
}

/// `WorldgenRandom.setLargeFeatureSeed`.
pub fn large_seed(seed: i64, c: ChunkPos) -> i64 {
    let mut r = LegacyRandom::new(seed);
    let (a, b) = (r.next_long(), r.next_long());
    (c.x as i64).wrapping_mul(a) ^ (c.z as i64).wrapping_mul(b) ^ seed
}

/// `WorldgenRandom.setLargeFeatureWithSalt`.
fn salted(seed: i64, x: i32, z: i32, salt: i32) -> i64 {
    (x as i64).wrapping_mul(341873128712).wrapping_add((z as i64).wrapping_mul(132897987541)).wrapping_add(seed).wrapping_add(salt as i64)
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What is needed to lay out a structure.
pub struct Plan<'a> {
    pub all: &'a Structures,
    pub what: &'a Structure,
    pub chunk: ChunkPos,
    pub r: LegacyRandom,
}

impl Plan<'_> {
    /// Whether the structure belongs here.
    pub fn fits(&self, p: BlockPos) -> bool {
        has_biome(&self.what.biomes, self.all.terrain.biome(p.x >> 2, p.y >> 2, p.z >> 2))
    }

    /// Whether it could belong somewhere in a column.
    pub fn may_fit(&self, x: i32, z: i32) -> bool {
        self.all.terrain.biomes_in([x >> 2, self.world().min_y() >> 2, z >> 2], [1, (self.world().max_y() - self.world().min_y()) as usize >> 2, 1]).iter().any(|b| has_biome(&self.what.biomes, *b))
    }

    pub fn height(&self, x: i32, z: i32, floor: bool) -> i32 {
        self.all.terrain.base_height(x, z, floor)
    }

    /// `Structure.onTopOfChunkCenter`: a place where the structure belongs.
    pub fn on_top(&self, floor: bool) -> Option<BlockPos> {
        let (x, z) = (self.chunk.x * 16 + 8, self.chunk.z * 16 + 8);
        if !self.may_fit(x, z) {
            return None;
        }
        Some(BlockPos::new(x, self.height(x, z, floor) - 1, z)).filter(|p| self.fits(*p))
    }
}

impl Plan<'_> {
    pub fn world(&self) -> Dimension {
        self.all.terrain.dimension
    }

    /// The height of the topmost blocks at the corners of a rectangle.
    pub fn corners(&self, x: i32, wide: i32, z: i32, deep: i32) -> [i32; 4] {
        [(0, 0), (0, deep), (wide, 0), (wide, deep)].map(|(a, b)| self.height(x + a, z + b, false) - 1)
    }
}

/// `StructurePiecesBuilder.moveBelowSeaLevel`: how far to move something so that it is under the ground.
fn below_sea(a: &Area, r: &mut LegacyRandom) -> i32 {
    let most = SEA_LEVEL - 10;
    let mut top = a.span(1) + MIN_Y + 1;
    if top < most {
        top += r.next_int_bounded(most - top);
    }
    top - a.high[1]
}

fn biome_set(j: &Json) -> BiomeSet {
    let mut out = [0u64; 4];
    for n in feature::list(j) {
        let n = n.as_str().unwrap_or_default();
        let ids = match n.strip_prefix('#') {
            Some(tag) => data().tagged("worldgen/biome", tag.trim_start_matches("minecraft:")),
            None => data().entry("worldgen/biome", n.trim_start_matches("minecraft:")).into_iter().collect(),
        };
        ids.iter().for_each(|b| out[*b as usize >> 6] |= 1 << (b & 63));
    }
    out
}

const STEPS: [&str; 11] = [
    "raw_generation", "lakes", "local_modifications", "underground_structures", "surface_structures", "strongholds", "underground_ores",
    "underground_decoration", "fluid_springs", "vegetal_decoration", "top_layer_modification",
];

impl Structures {
    /// `possible` are the biomes of the world.
    pub fn new(root: &Path, terrain: Arc<Generator>, possible: &BiomeSet) -> Result<Self, DataError> {
        let files = Files::of(root, terrain.dimension);
        let seed = terrain.seed();
        let names = |kind: &str| -> Result<Vec<String>, DataError> { files.names(kind) };
        let mut pools = pool::Pools::default();
        let mut all = Vec::new();
        for name in names("structure")? {
            let j = files.read("structure", &name)?;
            let spawns = j["spawn_overrides"].as_object().into_iter().flatten().filter_map(|(k, v)| {
                let category = crate::spawn::CATEGORIES.iter().position(|c| c.name == k)?;
                let one = |s: &Json| Some(Spawn { kind: data().entity_id(feature::name(&s["type"]))?, weight: int(s, "weight", 1), count: Count::read(&s["count"]) });
                Some(Spawns { category, whole: v["bounding_box"] == "full", list: feature::list(&v["spawns"]).filter_map(one).collect() })
            });
            let biomes = biome_set(&j["biomes"]);
            let here = (0..4).any(|i| biomes[i] & possible[i] != 0);
            all.push(Structure {
                make: if here { Kind::read(&files, &mut pools, &j)? } else { Kind::None },
                biomes,
                step: STEPS.iter().position(|s| j["step"] == *s).unwrap_or(4),
                adapt: match j["terrain_adaptation"].as_str().unwrap_or("none") {
                    "bury" => Adapt::Bury,
                    "beard_thin" => Adapt::Thin,
                    "beard_box" => Adapt::Box,
                    "encapsulate" => Adapt::Enclose,
                    _ => Adapt::None,
                },
                spawns: spawns.collect(),
                name,
            });
        }
        let set_names = names("structure_set")?;
        let mut sets = Vec::new();
        for name in &set_names {
            let j = files.read("structure_set", name)?;
            let p = &j["placement"];
            let list: Vec<(usize, i32)> = feature::list(&j["structures"])
                .filter_map(|s| Some((all.iter().position(|a| a.name == feature::name(&s["structure"]))?, int(s, "weight", 1))))
                .collect();
            if !list.iter().any(|(i, _)| (0..4).any(|k| all[*i].biomes[k] & possible[k] != 0)) {
                continue;
            }
            let zone = &p["exclusion_zone"];
            sets.push(Set {
                name: name.clone(),
                spread: match feature::name(&p["type"]) {
                    "concentric_rings" => Spread::Rings(rings(&terrain, p)),
                    _ => Spread::Squares(int(p, "spacing", 1), int(p, "separation", 0), p["spread_type"] == "triangular"),
                },
                salt: int(p, "salt", 0),
                chance: feature::num(p, "frequency", 1.0),
                thin: match p["frequency_reduction_method"].as_str().unwrap_or("default") {
                    "legacy_type_1" => Thin::Old1,
                    "legacy_type_2" => Thin::Old2,
                    "legacy_type_3" => Thin::Old3,
                    _ => Thin::Default,
                },
                avoid: None,
                list,
            });
            if !zone.is_null() {
                let other = feature::name(&zone["other_set"]);
                let i = set_names.iter().position(|n| n == other).unwrap_or(usize::MAX);
                sets.last_mut().expect("just added").avoid = Some((i, int(zone, "chunk_count", 0)));
            }
        }
        // The other set may have been left out.
        let at: Vec<Option<usize>> = set_names.iter().map(|n| sets.iter().position(|s| s.name == *n)).collect();
        sets.iter_mut().for_each(|s| s.avoid = s.avoid.and_then(|(i, n)| Some((at.get(i).copied().flatten()?, n))));
        pools.finish(&files)?;
        let mut tags = FxHashMap::default();
        let dir = root.join("datagen/generated/data/minecraft/tags/worldgen/structure");
        let mut lists: FxHashMap<String, Vec<String>> = FxHashMap::default();
        for (path, _) in vs_data::files::list(&dir).into_iter().flatten() {
            let j: Json = vs_data::read_json(&path)?;
            let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            lists.insert(name, feature::list(&j["values"]).filter_map(|v| v.as_str()).map(|v| v.replace("minecraft:", "")).collect());
        }
        for name in lists.keys() {
            let (mut open, mut out) = (vec![format!("#{name}")], Vec::new());
            while let Some(n) = open.pop() {
                match n.strip_prefix('#') {
                    Some(t) => open.extend(lists.get(t).into_iter().flatten().cloned()),
                    None => out.extend(all.iter().position(|a| a.name == n)),
                }
            }
            tags.insert(name.clone(), out);
        }
        let tag = |name: &str| data().tagged("worldgen/biome", name);
        let mut no_mines = vec![false; 256];
        tag("mineshaft_blocking").iter().for_each(|b| no_mines[*b as usize] = true);
        let monument_waters = biome_set(&Json::from("#minecraft:required_ocean_monument_surrounding"));
        Ok(Self { seed, terrain, files, pools, all, sets, tags, no_mines, monument_waters, starts: Default::default(), memories: Mutex::default(), asks: OnceLock::new() })
    }

    /// Structures that cannot be made yet.
    pub fn missing(&self) -> Vec<&str> {
        let used = self.sets.iter().flat_map(|s| &s.list).map(|(i, _)| &self.all[*i]);
        used.filter(|s| matches!(s.make, Kind::None)).map(|s| s.name.as_str()).collect()
    }

    /// `StructurePlacement.isStructureChunk`.
    fn chosen(&self, set: &Set, c: ChunkPos) -> bool {
        let here = match &set.spread {
            Spread::Rings(list) => list.contains(&c),
            Spread::Squares(..) => self.square(set, c) == c,
        };
        here && (set.chance >= 1.0 || self.lucky(set, c)) && !set.avoid.is_some_and(|(other, far)| {
            let other = &self.sets[other];
            (-far..=far).any(|x| (-far..=far).any(|z| self.chosen(other, ChunkPos::new(c.x + x, c.z + z))))
        })
    }

    /// Numbers of the structures of a tag, or of the one with this name.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.all.iter().map(|s| &*s.name)
    }

    pub fn named(&self, name: &str) -> Vec<usize> {
        let name = name.trim_start_matches("minecraft:");
        match name.strip_prefix('#') {
            Some(tag) => self.tags.get(tag.trim_start_matches("minecraft:")).cloned().unwrap_or_default(),
            None => self.all.iter().position(|s| s.name == name).into_iter().collect(),
        }
    }

    /// `ChunkGenerator.findNearestMapStructure`: the nearest of several kinds, up to so many squares away.
    /// If `fresh`, only those nobody has been led to before, and this one is then taken.
    pub fn locate(&self, kinds: &[usize], from: BlockPos, reach: i32, fresh: bool) -> Option<(BlockPos, usize)> {
        let home = from.chunk();
        let far = |c: ChunkPos, y: i32| {
            let (x, y, z) = ((c.x * 16 - from.x) as i64, (y - from.y) as i64, (c.z * 16 - from.z) as i64);
            x * x + y * y + z * z
        };
        let begins = |set: &Set, c: ChunkPos| {
            let s = self.chosen(set, c).then(|| self.begin(set, c)).flatten().filter(|s| kinds.contains(&s.kind))?;
            (!fresh || !lock(&s.memory).is_done(0, 31)).then_some(s)
        };
        let mut best: Option<(i64, Arc<Start>)> = None;
        let mut take = |s: Arc<Start>| {
            let d = far(s.chunk, 0);
            if best.as_ref().is_none_or(|b| d < b.0) {
                best = Some((d, s));
            }
        };
        let sets: Vec<&Set> = self.sets.iter().filter(|s| s.list.iter().any(|(k, _)| kinds.contains(k))).collect();
        for set in &sets {
            let Spread::Rings(list) = &set.spread else { continue };
            let mut list: Vec<ChunkPos> = list.iter().copied().collect();
            list.sort_by_key(|c| (far(*c, 32), c.x, c.z));
            if let Some(s) = list.into_iter().find_map(|c| begins(set, c)) {
                take(s);
            }
        }
        for r in 0..=reach {
            let mut found = false;
            for set in &sets {
                let Spread::Squares(apart, ..) = &set.spread else { continue };
                let one = (-r..=r).find_map(|x| {
                    (-r..=r).filter(|z| x.abs() == r || z.abs() == r).find_map(|z| {
                        begins(set, self.square(set, ChunkPos::new(home.x + apart * x, home.z + apart * z)))
                    })
                });
                if let Some(s) = one {
                    found = true;
                    take(s);
                }
            }
            if found {
                break;
            }
        }
        let (_, s) = best?;
        if fresh {
            lock(&s.memory).first(0, 31);
        }
        let off = if self.all[s.kind].name == "buried_treasure" { 9 } else { 0 };
        Some((BlockPos::new(s.chunk.x * 16 + off, 0, s.chunk.z * 16 + off), s.kind))
    }

    /// Notes that somebody was led to the structure they are in.
    pub fn claim(&self, kinds: &[usize], at: BlockPos) {
        if let Some(s) = self.around(at.chunk()).into_iter().find(|s| kinds.contains(&s.kind) && s.has_piece_at(at)) {
            lock(&s.memory).first(0, 31);
        }
    }

    /// The only chunk of a square that can hold a structure of a set.
    fn square(&self, set: &Set, c: ChunkPos) -> ChunkPos {
        let Spread::Squares(apart, close, middle) = &set.spread else { return c };
        let (x, z) = (c.x.div_euclid(*apart), c.z.div_euclid(*apart));
        let mut r = LegacyRandom::new(salted(self.seed, x, z, set.salt));
        let most = apart - close;
        let mut pick = || if *middle { (r.next_int_bounded(most) + r.next_int_bounded(most)) / 2 } else { r.next_int_bounded(most) };
        let (dx, dz) = (pick(), pick());
        ChunkPos::new(x * apart + dx, z * apart + dz)
    }

    fn lucky(&self, set: &Set, c: ChunkPos) -> bool {
        match set.thin {
            // The arguments are in another order than usual, as in Mojang's code.
            Thin::Default => LegacyRandom::new(salted(self.seed, set.salt, c.x, c.z)).next_float() < set.chance,
            Thin::Old1 => {
                let (x, z) = (c.x >> 4, c.z >> 4);
                let mut r = LegacyRandom::new((x ^ z << 4) as i64 ^ self.seed);
                r.next_int();
                r.next_int_bounded((1.0 / set.chance) as i32) == 0
            }
            Thin::Old2 => LegacyRandom::new(salted(self.seed, c.x, c.z, 10387320)).next_float() < set.chance,
            Thin::Old3 => LegacyRandom::new(large_seed(self.seed, c)).next_double() < set.chance as f64,
        }
    }

    /// The structures that start in a chunk.
    pub fn starts(&self, c: ChunkPos) -> Starts {
        let slot = {
            let mut shard = lock(&self.starts[((c.x & 3) << 2 | c.z & 3) as usize]);
            // Everything can be worked out again.
            if shard.len() > 4096 {
                shard.clear();
            }
            shard.entry(c).or_default().clone()
        };
        slot.get_or_init(|| self.sets.iter().filter(|s| self.chosen(s, c)).filter_map(|s| self.begin(s, c)).filter(|s| self.agreed(s)).collect()).clone()
    }

    /// Whether plugins let a structure be made. They are only asked where it starts.
    fn agreed(&self, s: &Start) -> bool {
        use crate::rare::{Rare, on};
        !on(Rare::Build) || self.asks.get().is_none_or(|hub| crate::ground::may_build(hub, self.terrain.dimension, &self.all[s.kind].name, s.chunk, &s.area))
    }

    fn begin(&self, set: &Set, c: ChunkPos) -> Option<Arc<Start>> {
        let mut left = set.list.clone();
        if let [(one, _)] = left[..] {
            return self.make(one, c);
        }
        let mut r = LegacyRandom::new(large_seed(self.seed, c));
        while !left.is_empty() {
            let mut n = r.next_int_bounded(left.iter().map(|s| s.1).sum());
            let i = left.iter().position(|s| {
                n -= s.1;
                n < 0
            })?;
            if let Some(s) = self.make(left[i].0, c) {
                return Some(s);
            }
            left.remove(i);
        }
        None
    }

    fn make(&self, kind: usize, chunk: ChunkPos) -> Option<Arc<Start>> {
        let what = &self.all[kind];
        let mut plan = Plan { all: self, what, chunk, r: LegacyRandom::new(large_seed(self.seed, chunk)) };
        let pieces = match &what.make {
            Kind::Pool(a) => a.lay_out(&mut plan)?,
            Kind::Built(f) => f(&mut plan)?,
            Kind::None => return None,
        };
        let area = pieces.iter().fold(None, |a: Option<Area>, p| Some(a.map_or(p.area, |a| a.with(&p.area))))?;
        let area = if what.adapt == Adapt::None { area } else { area.grown(12) };
        let memory = lock(&self.memories).entry((kind, chunk)).or_default().clone();
        Some(Arc::new(Start { kind, chunk, area, pieces, memory, spawns: what.spawns.clone() }))
    }

    /// The structures that reach into a chunk, sorted by kind. Among those of one kind the order is that of Mojang's
    /// server.
    pub fn around(&self, c: ChunkPos) -> Vec<Arc<Start>> {
        let column = Area::chunk(self.terrain.dimension, c);
        let mut out: Vec<Arc<Start>> = Vec::new();
        for x in c.x - 8..=c.x + 8 {
            for z in c.z - 8..=c.z + 8 {
                out.extend(self.starts(ChunkPos::new(x, z)).iter().filter(|s| s.area.over(&column)).cloned());
            }
        }
        out.sort_by_key(|s| s.kind);
        for same in out.chunk_by_mut(|a, b| a.kind == b.kind) {
            if same.len() > 1 {
                hash_order(same);
            }
        }
        out
    }

    /// What cannot be worked out again, for the disk.
    pub fn save(&self) -> Compound {
        let all = lock(&self.memories);
        let one = |((kind, c), m): (&(usize, ChunkPos), &Arc<Mutex<Memory>>)| {
            let m = lock(m);
            if m.lifted.is_empty() && m.done.is_empty() {
                return None;
            }
            let lifted = m.lifted.iter().map(|l| l.unwrap_or(i32::MIN)).collect();
            let done = m.done.iter().map(|d| *d as i32).collect();
            let c = Compound::new().with("what", self.all[*kind].name.as_str()).with("x", c.x).with("z", c.z).with("lifted", Nbt::IntArray(lifted)).with("done", Nbt::IntArray(done));
            Some(Nbt::from(c))
        };
        Compound::new().with("starts", all.iter().filter_map(one).collect::<Vec<_>>())
    }

    pub fn load(&self, c: &Compound) {
        let mut all = lock(&self.memories);
        for s in c.list("starts").iter().filter_map(Nbt::as_compound) {
            let Some(kind) = self.all.iter().position(|a| Some(a.name.as_str()) == s.str("what")) else { continue };
            let list = |k: &str| match s.get(k) {
                Some(Nbt::IntArray(v)) => v.clone(),
                _ => Vec::new(),
            };
            let m = Memory { lifted: list("lifted").into_iter().map(|l| (l != i32::MIN).then_some(l)).collect(), done: list("done").into_iter().map(|d| d as u32).collect() };
            let at = ChunkPos::new(s.int("x").unwrap_or(0) as i32, s.int("z").unwrap_or(0) as i32);
            all.insert((kind, at), Arc::new(Mutex::new(m)));
        }
    }

    /// Places everything of one step that reaches into the middle chunk. `base` is the seed of its decoration.
    pub fn place(&self, w: &mut World, r: &mut WorldgenRandom, center: ChunkPos, near: &[Arc<Start>], step: usize, base: i64) {
        for start in near.iter().filter(|s| self.all[s.kind].step == step) {
            let i = self.all[..start.kind].iter().filter(|s| s.step == step).count();
            let first = near.iter().find(|s| s.kind == start.kind).is_some_and(|s| Arc::ptr_eq(s, start));
            if first {
                r.set_seed(base.wrapping_add(i as i64).wrapping_add(10000 * step as i64));
            }
            let mut memory = lock(&start.memory);
            let (a, area) = (&start.pieces[0].area, Area::chunk(self.terrain.dimension, center));
            let from = BlockPos::new(a.center().x, a.low[1], a.center().z);
            for (piece, p) in start.pieces.iter().enumerate() {
                let own = p.area.moved([0, memory.lift(piece).unwrap_or(0), 0]);
                if own.meets(&area) {
                    p.part.place(&mut Site { w, r, all: self, area, center, start: from, memory: &mut memory, piece }, &own);
                }
            }
            start.pieces[0].part.after(&mut Site { w, r, all: self, area, center, start: from, memory: &mut memory, piece: 0 }, start);
        }
    }

    /// Forgets structures nobody has asked for lately. They come out the same again.
    pub fn tidy(&self) {
        self.starts.iter().for_each(|s| lock(s).clear());
    }
}

/// Puts structures into the order of a `LongOpenHashSet` of their chunks.
fn hash_order(list: &mut [Arc<Start>]) {
    let mut size = 32usize;
    let mut table: Vec<Option<usize>> = vec![None; size];
    let mix = |k: i64| {
        let h = k.wrapping_mul(0x9E3779B97F4A7C15u64 as i64);
        let h = h ^ (h as u64 >> 32) as i64;
        h ^ (h as u64 >> 16) as i64
    };
    let key = |s: &Start| (s.chunk.x as u32 as u64 | (s.chunk.z as u32 as u64) << 32) as i64;
    let put = |table: &mut Vec<Option<usize>>, i: usize, list: &[Arc<Start>]| {
        let mask = table.len() - 1;
        let mut at = mix(key(&list[i])) as usize & mask;
        while table[at].is_some() {
            at = (at + 1) & mask;
        }
        table[at] = Some(i);
    };
    let mut zero = None;
    let mut n = 0;
    for i in 0..list.len() {
        if key(&list[i]) == 0 {
            zero = Some(i);
            continue;
        }
        put(&mut table, i, list);
        n += 1;
        if n > size * 3 / 4 {
            // Growing takes the old table from its end.
            size *= 2;
            let old: Vec<usize> = table.iter().rev().flatten().copied().collect();
            table = vec![None; size];
            old.into_iter().for_each(|i| put(&mut table, i, list));
        }
    }
    let order: Vec<usize> = zero.into_iter().chain(table.iter().rev().flatten().copied()).collect();
    let sorted: Vec<Arc<Start>> = order.into_iter().map(|i| list[i].clone()).collect();
    list.clone_from_slice(&sorted);
}

/// `ChunkGeneratorStructureState.generateRingPositions`. Mojang's server searches each place anew; here a whole
/// neighbourhood of biomes is worked out at once, for several places at the same time.
fn rings(terrain: &Generator, p: &Json) -> FxHashSet<ChunkPos> {
    let (far, count, mut spread) = (int(p, "distance", 32), int(p, "count", 128), int(p, "spread", 3));
    let wanted = biome_set(&p["preferred_biomes"]);
    let mut r = LegacyRandom::new(terrain.seed());
    let mut angle = r.next_double() * std::f64::consts::PI * 2.0;
    let (mut in_ring, mut ring) = (0, 0);
    let mut places = Vec::new();
    for i in 0..count {
        let d = (4 * far + far * ring * 6) as f64 + (r.next_double() - 0.5) * (far as f64 * 2.5);
        // `Math.round`.
        let round = |v: f64| (v + 0.5).floor() as i32;
        let c = ChunkPos::new(round(vs_math::java::cos(angle) * d), round(vs_math::java::sin(angle) * d));
        places.push((c, r.fork()));
        angle += std::f64::consts::PI * 2.0 / spread as f64;
        in_ring += 1;
        if in_ring == spread {
            ring += 1;
            in_ring = 0;
            spread = (spread + 2 * spread / (ring + 1)).min(count - i);
            angle += r.next_double() * std::f64::consts::PI * 2.0;
        }
    }
    const REACH: i32 = 112 >> 2;
    const WIDE: usize = REACH as usize * 2 + 1;
    let search = |(c, r): &(ChunkPos, LegacyRandom)| {
        let mut r = r.clone();
        let (x, z) = ((c.x * 16 + 8) >> 2, (c.z * 16 + 8) >> 2);
        let biomes = terrain.biomes_in([x - REACH, 0, z - REACH], [WIDE, 1, WIDE]);
        let (mut found, mut best) = (0, None);
        for (i, _) in biomes.iter().enumerate().filter(|(_, b)| has_biome(&wanted, **b)) {
            if best.is_none() || r.next_int_bounded(found + 1) == 0 {
                best = Some(((i % WIDE) as i32 + x - REACH, (i / WIDE) as i32 + z - REACH));
            }
            found += 1;
        }
        best.map_or(*c, |(x, z)| ChunkPos::new((x * 4) >> 4, (z * 4) >> 4))
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|s| {
        let parts: Vec<_> = places.chunks(places.len().div_ceil(threads).max(1)).map(|p| s.spawn(move || p.iter().map(search).collect::<Vec<_>>())).collect();
        parts.into_iter().flat_map(|p| p.join().expect("the search does not fail")).collect()
    })
}

impl Kind {
    fn read(f: &Files, pools: &mut pool::Pools, j: &Json) -> Result<Self, DataError> {
        Ok(match feature::name(&j["type"]) {
            "jigsaw" => Kind::Pool(Box::new(pool::Assembly::read(f, pools, j)?)),
            "swamp_hut" => Kind::Built(Box::new(small::hut)),
            "buried_treasure" => Kind::Built(Box::new(small::treasure)),
            "igloo" => Kind::Built(Box::new(small::igloo)),
            "shipwreck" => {
                let beached = j["is_beached"] == true;
                Kind::Built(Box::new(move |p| small::wreck(p, beached)))
            }
            "ocean_ruin" => {
                let ruins = small::Ruins::read(j);
                Kind::Built(Box::new(move |p| ruins.lay_out(p)))
            }
            "ruined_portal" => {
                let portals = small::Portals::read(j);
                Kind::Built(Box::new(move |p| portals.lay_out(p)))
            }
            "jungle_temple" => Kind::Built(Box::new(temple::jungle)),
            "desert_pyramid" => Kind::Built(Box::new(temple::desert)),
            "mineshaft" => {
                let mesa = j["mineshaft_type"] == "mesa";
                Kind::Built(Box::new(move |p| mine::lay_out(p, mesa)))
            }
            "stronghold" => Kind::Built(Box::new(stronghold::lay_out)),
            "ocean_monument" => Kind::Built(Box::new(monument::lay_out)),
            "woodland_mansion" => Kind::Built(Box::new(mansion::lay_out)),
            "fortress" => Kind::Built(Box::new(fortress::lay_out)),
            "nether_fossil" => Kind::Built(Box::new(small::nether_fossil)),
            "end_city" => Kind::Built(Box::new(end_city::lay_out)),
            _ => Kind::None,
        })
    }
}
