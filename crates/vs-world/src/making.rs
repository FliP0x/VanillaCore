//! Turns bare terrain into finished chunks: ores, lakes, plants and everything else that is placed.
//!
//! A chunk is decorated inside a small world of its own, made of the chunk and its eight neighbours. In such a
//! world blocks only change; nothing hears about it and no light moves. So workers can decorate chunks at the
//! same time as long as their neighbourhoods do not overlap.

use crate::blocks;
use crate::chunk::{Chunk, Height, Stage};
use crate::feature::{Files, Placed};
use crate::pos::{BlockPos, ChunkPos, Dir, PosExt, SECTIONS};
use crate::section::{Biomes, Section};
use crate::structure::{Ground, Structures};
use crate::update::flag;
use crate::world::{Env, World};
use rustc_hash::FxHashMap;
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use vs_data::ids::block;
use vs_data::{AIR, DataError, Dimension, State, data};
use vs_gen::noise::Noise;
use vs_net::nbt::{Compound, Nbt};
use vs_gen::{Generator, Terrain};
use vs_gen::seeds::{Dice, Seeds};
use vs_math::random::{RandomSource, WorldgenRandom};

/// One bit per biome.
pub type BiomeSet = [u64; 4];

#[inline]
pub fn has_biome(set: &BiomeSet, b: u8) -> bool {
    set[b as usize >> 6] >> (b & 63) & 1 != 0
}

fn add_biome(set: &mut BiomeSet, b: u8) {
    set[b as usize >> 6] |= 1 << (b & 63);
}

/// What a world knows while it is only there to be decorated.
pub struct Making {
    pub center: ChunkPos,
    /// Random numbers of the region itself, apart from those of its features.
    pub rng: Dice,
    pub geodes: Arc<Noise>,
    /// Where the feature being placed belongs.
    pub biomes: BiomeSet,
}

/// A feature as part of the list of all features of its step.
struct Entry {
    what: Placed,
    biomes: BiomeSet,
}

/// Everything needed to finish chunks of one world.
pub struct Maker {
    pub terrain: Arc<Generator>,
    env: Env,
    steps: Vec<Vec<Entry>>,
    region: Seeds,
    geodes: Arc<Noise>,
    /// `None` if the world has none.
    pub structures: Option<Arc<Structures>>,
}

/// Puts the features of all biomes into one order that agrees with that of each biome.
/// Gives the names by step.
fn order(biomes: &[Vec<Vec<String>>]) -> Vec<Vec<String>> {
    type Key = (usize, usize);
    let mut numbers: FxHashMap<&str, usize> = FxHashMap::default();
    let mut names: Vec<&str> = Vec::new();
    let mut edges: BTreeMap<Key, BTreeSet<Key>> = BTreeMap::new();
    for b in biomes {
        let list: Vec<Key> = b
            .iter()
            .enumerate()
            .flat_map(|(step, l)| l.iter().map(move |n| (step, n.as_str())))
            .map(|(step, n)| {
                let next = numbers.len();
                let i = *numbers.entry(n).or_insert(next);
                if i == next {
                    names.push(n);
                }
                (step, i)
            })
            .collect();
        for (i, k) in list.iter().enumerate() {
            edges.entry(*k).or_default().extend(list.get(i + 1));
        }
    }
    fn visit(edges: &BTreeMap<Key, BTreeSet<Key>>, done: &mut BTreeSet<Key>, out: &mut Vec<Key>, k: Key) {
        if done.insert(k) {
            edges[&k].iter().for_each(|n| visit(edges, done, out, *n));
            out.push(k);
        }
    }
    let (mut done, mut sorted) = (BTreeSet::new(), Vec::new());
    edges.keys().for_each(|k| visit(&edges, &mut done, &mut sorted, *k));
    let mut out = vec![Vec::new(); biomes.iter().map(Vec::len).max().unwrap_or(0)];
    sorted.iter().rev().for_each(|(step, i)| out[*step].push(names[*i].to_owned()));
    out
}

impl Maker {
    pub fn new(root: &Path, seed: i64, dimension: Dimension, structures: bool) -> Result<Self, DataError> {
        let terrain = Generator::of(root, seed, dimension)?;
        let files = Files::of(root, dimension);
        let names: Vec<String> = if dimension == Dimension::End {
            ["the_end", "end_highlands", "end_midlands", "small_end_islands", "end_barrens"].map(str::to_owned).into()
        } else {
            let file = if dimension == Dimension::Nether { "nether" } else { "overworld" };
            let places: Json = vs_data::read_json(&root.join(format!("datagen/generated/reports/biome_parameters/minecraft/{file}.json")))?;
            places["biomes"].as_array().into_iter().flatten().map(|b| crate::feature::name(&b["biome"]).to_owned()).collect()
        };
        let mut biomes: Vec<(u8, Vec<Vec<String>>)> = Vec::new();
        for name in &names {
            let id = data().entry("worldgen/biome", name).unwrap_or(0) as u8;
            if biomes.iter().any(|b| b.0 == id) {
                continue;
            }
            let j = files.read("biome", name)?;
            let steps = j["features"].as_array().into_iter().flatten();
            biomes.push((id, steps.map(|s| crate::feature::list(s).map(|n| crate::feature::name(n).to_owned()).collect()).collect()));
        }
        let lists: Vec<Vec<Vec<String>>> = biomes.iter().map(|b| b.1.clone()).collect();
        let mut steps = Vec::new();
        for names in order(&lists) {
            let mut step = Vec::new();
            for n in names {
                let mut set = [0; 4];
                biomes.iter().filter(|b| b.1.iter().any(|s| s.contains(&n))).for_each(|b| add_biome(&mut set, b.0));
                step.push(Entry { what: files.placed(&Json::from(n))?, biomes: set });
            }
            steps.push(step);
        }
        let mut possible: BiomeSet = [0; 4];
        biomes.iter().for_each(|b| add_biome(&mut possible, b.0));
        let structures = structures.then(|| Structures::new(root, terrain.clone(), &possible).map(Arc::new)).transpose()?;
        let noise = serde_json::json!({ "base_octave": -4, "base_amplitude": 0.955388882960065 });
        Ok(Self {
            terrain,
            env: Env { dimension, ..Env::new(seed) },
            steps,
            region: Dice::new(seed, dimension != Dimension::Overworld).fork_positional().from_hash_of("minecraft:worldgen_region_random").fork_positional(),
            geodes: Arc::new(Noise::legacy(&noise, seed)),
            structures,
        })
    }

    /// Features that have no code yet.
    pub fn missing(&self) -> Vec<String> {
        let mut out = BTreeSet::new();
        self.steps.iter().flatten().for_each(|e| e.what.missing(&mut out));
        out.into_iter().collect()
    }

    /// The bare ground of a chunk.
    pub fn ground(&self, pos: ChunkPos) -> Box<Chunk> {
        let ground = self.structures.as_ref().and_then(|s| Ground::new(s, &s.around(pos), pos));
        Box::new(Chunk::from_terrain(self.env.dimension, pos, self.terrain.terrain(pos.x, pos.z, ground.as_ref().map(|g| g as _))))
    }

    /// Places everything that belongs to the middle one of nine chunks. They are given and come back row by row
    /// along x.
    pub fn decorate(&self, center: ChunkPos, chunks: Vec<Box<Chunk>>) -> Vec<Box<Chunk>> {
        let mut w = World::new(self.env.clone(), 0);
        let mut found: BiomeSet = [0; 4];
        for c in chunks {
            for s in &c.sections {
                match &s.biomes {
                    Biomes::Single(b) => add_biome(&mut found, *b),
                    Biomes::Mixed(all) => all.iter().for_each(|b| add_biome(&mut found, *b)),
                }
            }
            w.chunks.insert(c.pos, c);
        }
        let origin = BlockPos::new(center.x * 16, self.env.dimension.min_y(), center.z * 16);
        w.making = Some(Box::new(Making {
            center,
            rng: self.region.at(origin.x, 0, origin.z),
            geodes: self.geodes.clone(),
            biomes: found,
        }));
        let mut r = WorldgenRandom::new(self.env.seed);
        let (a, b) = (r.next_long() | 1, r.next_long() | 1);
        let base = (origin.x as i64).wrapping_mul(a).wrapping_add((origin.z as i64).wrapping_mul(b)) ^ self.env.seed;
        let near = self.structures.as_ref().map(|s| (s, s.around(center)));
        for (step, list) in self.steps.iter().enumerate() {
            if let Some((all, near)) = &near {
                all.place(&mut w, &mut r, center, near, step, base);
            }
            for (i, e) in list.iter().enumerate() {
                if (0..4).all(|k| e.biomes[k] & found[k] == 0) {
                    continue;
                }
                r.set_seed(base.wrapping_add(i as i64).wrapping_add(10000 * step as i64));
                if let Some(m) = &mut w.making {
                    m.biomes = e.biomes;
                }
                e.what.place(&mut w, &mut r, origin);
            }
        }
        let mut take = |x: i32, z: i32| w.chunks.remove(&ChunkPos::new(center.x + x, center.z + z)).expect("put in above");
        let mut out: Vec<Box<Chunk>> = (0..9).map(|i| take(i % 3 - 1, i / 3 - 1)).collect();
        out[4].stage = Stage::Decorated;
        out[4].unsaved = true;
        out
    }
}

impl Chunk {
    fn from_terrain(dimension: Dimension, pos: ChunkPos, t: Terrain) -> Self {
        let mut c = Chunk::empty_in(dimension, pos, 0);
        let mut states = Box::new([AIR; 4096]);
        for (i, s) in c.sections.iter_mut().enumerate() {
            for (column, blocks) in t.blocks.chunks_exact(SECTIONS * 16).enumerate() {
                for y in 0..16 {
                    states[y << 8 | column] = blocks[i * 16 + y];
                }
            }
            let own = &t.biomes[i * 64..(i + 1) * 64];
            let biomes = if own.iter().all(|b| *b == own[0]) {
                Biomes::Single(own[0])
            } else {
                Biomes::Mixed(Box::new(own.try_into().expect("64 biomes")))
            };
            *s = Section::from_states(&states, biomes);
        }
        c.rebuild_heights();
        c.keep_bare();
        c.marks = t.flows.iter().map(|(x, y, z)| Chunk::key(BlockPos::new(*x as i32, *y as i32, *z as i32))).collect();
        c.stage = Stage::Terrain;
        // It would come out the same again.
        c.unsaved = false;
        c
    }

    /// Remembers the heights before decoration.
    pub fn keep_bare(&mut self) {
        self.bare = Some(Box::new([*self.heights[Height::OceanFloor as usize], *self.heights[Height::WorldSurface as usize]]));
    }

    /// Heights of the bare ground: the first free place above the sea floor, or above any block.
    pub fn bare_height(&self, floor: bool, x: usize, z: usize) -> i32 {
        match &self.bare {
            Some(b) => b[!floor as usize][z << 4 | x] as i32,
            None => self.height(if floor { Height::OceanFloor } else { Height::WorldSurface }, x, z),
        }
    }
}

impl World {
    /// Changes a block of a world that is being made. Nothing outside the nine chunks can change.
    pub(crate) fn make(&mut self, p: BlockPos, s: State, flags: u32) -> bool {
        if !self.makes(p) {
            return false;
        }
        if !self.inside(p.y) {
            return true;
        }
        let Some(c) = self.chunks.get_mut(&p.chunk()) else { return false };
        let old = c.set(p.x as usize & 15, p.y, p.z as usize & 15, s);
        c.unsaved = true;
        if s.has_block_entity() {
            // The same block keeps what it holds, like a chest that fills with water.
            match self.block_entity(p) {
                Some(e) if old.is(s.block()) => e.state = s,
                _ => {
                    if let Some(d) = blocks::new_block_entity(s) {
                        self.set_block_entity(p, s, d);
                    }
                }
            }
        } else if old.has_block_entity() {
            self.remove_block_entity(p);
        }
        if flags & flag::NO_SHAPES == 0 {
            match s.block() {
                block::BROWN_MUSHROOM | block::RED_MUSHROOM => self.mark(p),
                block::SOUL_SAND | block::MAGMA_BLOCK => self.mark(p.rel(Dir::Up)),
                _ => {}
            }
        }
        true
    }

    /// Whether blocks can change here while chunks are made.
    pub(crate) fn makes(&self, p: BlockPos) -> bool {
        let c = p.chunk();
        self.making.as_ref().is_none_or(|m| (c.x - m.center.x).abs() <= 1 && (c.z - m.center.z).abs() <= 1)
    }

    /// Lets a block fit itself to its neighbours once its chunk is finished. In a running world this happens
    /// by itself.
    pub(crate) fn mark(&mut self, p: BlockPos) {
        if self.making.is_some()
            && self.inside(p.y)
            && let Some(c) = self.chunks.get_mut(&p.chunk())
        {
            c.marks.push(Chunk::key(p));
            c.unsaved = true;
        }
    }

    /// Leaves somebody in a chunk that is being made, who comes alive when it is finished.
    pub(crate) fn born(&mut self, mut data: Compound, at: [f64; 3], yaw: f32) {
        let c = BlockPos::new(at[0].floor() as i32, 0, at[2].floor() as i32).chunk();
        data.set("Pos", at.map(Nbt::Double).to_vec());
        data.set("Rotation", vec![Nbt::Float(yaw), Nbt::Float(0.0)]);
        if let Some(c) = self.chunks.get_mut(&c).filter(|_| self.making.is_some()) {
            c.born.push(data.into());
            c.unsaved = true;
        }
    }

    /// Marks up to two blocks above a place, for plants that lost their ground.
    pub(crate) fn mark_above(&mut self, p: BlockPos) {
        for i in 1..=2 {
            let q = p.rel_n(Dir::Up, i);
            if self.get(q).is_air() {
                return;
            }
            self.mark(q);
        }
    }

    /// Settles a chunk that waits for it, if its neighbours are all there.
    pub fn settle_if_ready(&mut self, pos: ChunkPos) {
        let waits = self.chunks.get(&pos).is_some_and(|c| !c.marks.is_empty());
        if waits && (0..9).all(|i| self.chunks.contains_key(&ChunkPos::new(pos.x + i % 3 - 1, pos.z + i / 3 - 1))) {
            self.settle(pos);
        }
    }

    /// Settles what was marked while the chunk was made. It must be part of the running world by now.
    /// Needs all chunks around it.
    pub fn settle(&mut self, pos: ChunkPos) {
        let Some(c) = self.chunks.get_mut(&pos) else { return };
        c.unsaved = true;
        let mut marks = std::mem::take(&mut c.marks);
        marks.sort_by_key(|k| k >> 12);
        for k in marks {
            let p = self.chunks[&pos].unkey(k);
            let s = self.get(p);
            if s.has_fluid() {
                blocks::fluid::tick(self, s, p);
            }
            if s.is_liquid_block() {
                blocks::tick(self, s, p);
            } else {
                let new = self.fit(s, p);
                if new != s {
                    self.set(p, new, flag::NO_SHAPES | flag::KEEP_CONTENTS | 4);
                }
            }
        }
    }
}
