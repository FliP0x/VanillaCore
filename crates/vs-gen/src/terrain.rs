//! Puts the parts together: rock and fluids, the ground on top, caves.

use crate::aquifer::{self, Aquifer, Fluid};
use crate::carver::{self, Carver};
use crate::climate::{Climate, Last, Table, quantize};
use crate::density::{Beard, Graph, Id, Sampler};
use crate::noise::Volume;
use crate::surface::{Painter, Surface, biome_set};
use crate::seeds::{Dice, Seeds};
use crate::{HEIGHT, MIN_Y};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Arc;
use vs_data::ids::block;
use vs_data::{DataError, Dimension, State, data, default_state};

/// Everything about a world that follows from its seed.
pub struct Generator {
    pub dimension: Dimension,
    /// Where terrain begins, and how high it can be.
    low: i32,
    height: usize,
    seed: i64,
    zoom: i64,
    graph: Graph,
    source: Source,
    /// In the order of `Climate`.
    climate: [Id; 6],
    density: Id,
    /// Without it, there is only one sea.
    aquifer: Option<aquifer::Config>,
    sea: (i32, Fluid),
    aquifer_random: Seeds,
    surface: Surface,
    carvers: Vec<Carver>,
}

/// Where biomes come from.
enum Source {
    Climate(Table),
    /// The main island, highlands, midlands, small islands and barrens.
    End([u8; 5]),
}

/// A chunk of bare terrain.
pub struct Terrain {
    /// Columns of blocks, bottom first, x fastest among them.
    pub blocks: Vec<State>,
    /// One entry per section, bottom first.
    pub biomes: Vec<Fine>,
    /// Fluids that start to flow once the chunk is part of the world: x, y, z.
    pub flows: Vec<(u8, i16, u8)>,
}

/// What a place of the bare terrain holds.
pub mod bare {
    pub const AIR: u8 = 0;
    pub const WATER: u8 = 1;
    pub const LAVA: u8 = 2;
    pub const ROCK: u8 = 3;
}

/// The bare terrain of a chunk, before anything decides which rock it is.
pub struct Bare {
    /// Columns of places, bottom first, x fastest among them.
    kinds: Vec<u8>,
    /// Fluids that start to flow, by column.
    flows: Box<[[u64; 6]; 256]>,
    /// The first height with only air from there on.
    tops: [i32; 256],
}

impl Bare {
    /// The places of one column, bottom first.
    pub fn column(&self, x: usize, z: usize) -> &[u8; HEIGHT] {
        self.kinds.as_chunks().0.get(z << 4 | x).expect("a column of the chunk")
    }

    pub fn flows(&self, x: usize, z: usize) -> &[u64; 6] {
        &self.flows[z << 4 | x]
    }

    pub fn top(&self, x: usize, z: usize) -> i32 {
        self.tops[z << 4 | x]
    }

    pub fn slope(&self, x: usize, z: usize) -> (i32, i32) {
        let along_x = self.top((x + 1).min(15), z) - self.top(x.saturating_sub(1), z);
        (along_x, self.top(x, (z + 1).min(15)) - self.top(x, z.saturating_sub(1)))
    }
}

/// A chunk in the making.
pub struct Column {
    blocks: Vec<State>,
    flows: Vec<(u8, i16, u8)>,
}

impl Column {
    fn index(x: usize, y: i32, z: usize) -> usize {
        (z << 4 | x) * HEIGHT + (y - MIN_Y) as usize
    }

    pub fn get(&self, x: usize, y: i32, z: usize) -> State {
        if (MIN_Y..MIN_Y + HEIGHT as i32).contains(&y) { self.blocks[Self::index(x, y, z)] } else { State(0) }
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: i32, z: usize, s: State) {
        self.blocks[Self::index(x, y, z)] = s;
    }

    pub fn mark(&mut self, x: usize, y: i32, z: usize) {
        self.flows.push((x as u8, y as i16, z as u8));
    }
}

const QUARTS: usize = HEIGHT / 4;
/// The columns of biomes needed for one chunk: its own four, and one more on each side.
const WIDE: usize = 6;

/// The biomes in and next to a chunk.
pub struct Biomes {
    all: Vec<u8>,
    fine: Vec<Fine>,
}

/// The biomes of the blocks of a section, by height, then z, then x.
#[derive(Clone, Debug)]
pub enum Fine {
    One(u8),
    Many(Box<[u8; 4096]>),
}

impl Fine {
    #[inline]
    pub fn at(&self, i: usize) -> u8 {
        match self {
            Fine::One(b) => *b,
            Fine::Many(all) => all[i],
        }
    }
}

fn scramble(v: i64, by: i64) -> i64 {
    v.wrapping_mul(v.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407)).wrapping_add(by)
}

impl Biomes {
    fn index(x: usize, y: usize, z: usize) -> usize {
        y + (x + z * WIDE) * QUARTS
    }

    /// Every biome that can show up in the chunk.
    pub fn all(&self) -> [u64; 4] {
        biome_set(self.all.iter().copied())
    }

    fn new(zoom: i64, from: [i32; 2], all: Vec<u8>) -> Self {
        let cell = |c: [i32; 3]| {
            let y = (c[1] - MIN_Y / 4).clamp(0, QUARTS as i32 - 1);
            all[Self::index((c[0] - from[0]) as usize, y as usize, (c[2] - from[1]) as usize)]
        };
        let section = |i| refine(zoom, [(from[0] + 1) >> 2, MIN_Y / 16 + i, (from[1] + 1) >> 2], cell);
        let fine = (0..QUARTS as i32 / 4).map(section).collect();
        Self { all, fine }
    }

    /// The biome of a block in the chunk.
    #[inline]
    pub fn at(&self, x: i32, y: i32, z: i32) -> u8 {
        let y = (y - MIN_Y).clamp(0, HEIGHT as i32 - 1) as usize;
        self.fine[y >> 4].at((y & 15) << 8 | (z as usize & 15) << 4 | x as usize & 15)
    }
}

/// Works out the biomes of a section's blocks, where `cell` gives those of cells of four blocks. Far from borders, or
/// where eight neighbours are alike, there is nothing to work out.
pub fn refine(zoom: i64, [sx, sy, sz]: [i32; 3], cell: impl Fn([i32; 3]) -> u8) -> Fine {
    const N: usize = 6;
    let around: [u8; N * N * N] = std::array::from_fn(|i| cell([sx * 4 - 1 + (i % N) as i32, sy * 4 - 1 + (i / (N * N)) as i32, sz * 4 - 1 + (i / N % N) as i32]));
    if around.iter().all(|b| *b == around[0]) {
        return Fine::One(around[0]);
    }
    let mut out = Box::new([0; 4096]);
    let side = |c: usize| (c * 4).saturating_sub(2)..(c * 4 + 2).min(16);
    for i in 0..125 {
        let c = [i % 5, i / 25, i / 5 % 5];
        let corner = |k: usize| [c[0] + (k >> 2 & 1), c[1] + (k >> 1 & 1), c[2] + (k & 1)];
        let eight: [u8; 8] = std::array::from_fn(|k| corner(k)).map(|[x, y, z]: [usize; 3]| around[(y * N + z) * N + x]);
        let alike = eight.iter().all(|b| *b == eight[0]);
        let off = if alike { [[0.0; 3]; 8] } else { std::array::from_fn(|k| {
            let [x, y, z] = corner(k);
            fiddle(zoom, [sx * 4 - 1 + x as i32, sy * 4 - 1 + y as i32, sz * 4 - 1 + z as i32])
        }) };
        for y in side(c[1]) {
            for z in side(c[2]) {
                for x in side(c[0]) {
                    out[y << 8 | z << 4 | x] = if alike { eight[0] } else {
                        eight[nearest([x, y, z].map(|v| ((v + 2) & 3) as f64 / 4.0), &off)]
                    };
                }
            }
        }
    }
    Fine::Many(out)
}

/// How far the corner of a cell is moved, along x, y and z.
fn fiddle(zoom: i64, corner: [i32; 3]) -> [f64; 3] {
    let mut v = zoom;
    for _ in 0..2 {
        for c in corner {
            v = scramble(v, c as i64);
        }
    }
    std::array::from_fn(|i| {
        if i > 0 {
            v = scramble(v, zoom);
        }
        (((v >> 24) & 1023) as f64 / 1024.0 - 0.5) * 0.9
    })
}

/// Which of the eight corners of a cell is nearest to a place in it.
fn nearest(part: [f64; 3], off: &[[f64; 3]; 8]) -> usize {
    let mut best = (f64::INFINITY, 0);
    for (i, f) in off.iter().enumerate() {
        let d: [f64; 3] = std::array::from_fn(|a| part[a] - (i >> (2 - a) & 1) as f64 + f[a]);
        let d = d[2] * d[2] + d[1] * d[1] + d[0] * d[0];
        if d < best.0 {
            best = (d, i);
        }
    }
    best.1
}

/// What the ragged borders between biomes are made from.
pub fn zoom_seed(seed: i64) -> i64 {
    i64::from_le_bytes(Sha256::digest(seed.to_le_bytes())[..8].try_into().expect("eight bytes"))
}

/// The biome of a single block, where `cell` gives those of whole cells of four blocks.
pub fn zoomed(zoom: i64, x: i32, y: i32, z: i32, cell: impl Fn([i32; 3]) -> u8) -> u8 {
    let at = [x - 2, y - 2, z - 2];
    let corner = |i: usize| -> [i32; 3] { std::array::from_fn(|a| (at[a] >> 2) + (i >> (2 - a) & 1) as i32) };
    let eight: [u8; 8] = std::array::from_fn(|i| cell(corner(i)));
    // Among eight equal biomes there is nothing to choose.
    if eight.iter().all(|b| *b == eight[0]) {
        return eight[0];
    }
    eight[nearest(at.map(|v| (v & 3) as f64 / 4.0), &std::array::from_fn(|i| fiddle(zoom, corner(i))))]
}

impl Generator {
    /// Reads the descriptions below `worldgen`, and the list of biomes, for the given seed.
    pub fn new(root: &Path, seed: i64) -> Result<Arc<Self>, DataError> {
        Self::of(root, seed, Dimension::Overworld)
    }

    pub fn of(root: &Path, seed: i64, dimension: Dimension) -> Result<Arc<Self>, DataError> {
        Self::styled(root, seed, dimension, "")
    }

    /// `style` may be `amplified` or `large_biomes`, for worlds like the Overworld.
    pub fn styled(root: &Path, seed: i64, dimension: Dimension, style: &str) -> Result<Arc<Self>, DataError> {
        let generated = root.join("datagen/generated");
        let dir = generated.join("data/minecraft/worldgen");
        let read = |folder: &str, name: &str| -> Json {
            let path = dir.join(folder).join(format!("{}.json", name.trim_start_matches("minecraft:")));
            vs_data::read_json(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        };
        let settings: Json = vs_data::read_json(&dir.join(match (dimension.kind(), style) {
            (Dimension::Overworld, "amplified") => "noise_settings/amplified.json",
            (Dimension::Overworld, "large_biomes") => "noise_settings/large_biomes.json",
            (Dimension::Overworld, _) => "noise_settings/overworld.json",
            (Dimension::Nether, _) => "noise_settings/nether.json",
            _ => "noise_settings/end.json",
        }))?;
        let old = settings["legacy_random_source"] == true;
        let (low, height) = (settings["noise"]["min_y"].as_i64().unwrap_or(0) as i32, settings["noise"]["height"].as_u64().unwrap_or(0) as usize);
        let id = |n: &str| data().entry("worldgen/biome", n.trim_start_matches("minecraft:")).unwrap_or(0) as u8;
        let source = match dimension.kind() {
            Dimension::End => Source::End(["the_end", "end_highlands", "end_midlands", "small_end_islands", "end_barrens"].map(id)),
            _ => {
                let name = if dimension.kind() == Dimension::Nether { "nether" } else { "overworld" };
                let list: Json = vs_data::read_json(&generated.join(format!("reports/biome_parameters/minecraft/{name}.json")))?;
                Source::Climate(Table::read(&list, id))
            }
        };
        let random = Dice::new(seed, old).fork_positional();
        let mut graph = Graph::new(random, seed);
        let router = &settings["noise_router"];
        let climate = ["temperature", "vegetation", "continents", "erosion", "depth", "ridges"].map(|k| graph.load(&read, &router[k]));
        let density = graph.load(&read, &router["final_density"]);
        let level = graph.load(&read, &router["chunk_surface_level"]);
        let mut fluid = |k: &str| graph.load(&read, &settings["aquifers"][k]);
        let aquifer = settings["aquifers"].is_object().then(|| aquifer::Config {
            barrier: fluid("barrier"),
            floodedness: fluid("fluid_level_floodedness"),
            spread: fluid("fluid_level_spread"),
            lava: fluid("lava"),
            exclusion: fluid("exclusion"),
            surface: fluid("surface_level"),
        });
        let filled = settings["default_fluid"].as_str().or(settings["default_fluid"]["id"].as_str()).unwrap_or_default();
        let fluid = match filled.trim_start_matches("minecraft:") {
            "water" => Fluid::Water,
            "lava" => Fluid::Lava,
            _ => Fluid::None,
        };
        let sea = (settings["sea_level"].as_i64().unwrap_or(0) as i32, fluid);
        let surface = Surface::new(&read, &mut graph, random, &settings["material_rule"], level, (low, height));
        // All biomes of a world have the same ones.
        let carvers: &[&str] = match dimension.kind() {
            Dimension::Overworld => &["cave", "cave_extra_underground", "canyon"],
            Dimension::Nether => &["nether_cave"],
            _ => &[],
        };
        Ok(Arc::new(Self {
            dimension,
            low,
            height,
            seed,
            zoom: zoom_seed(seed),
            graph,
            source,
            climate,
            density,
            aquifer,
            sea,
            aquifer_random: random.from_hash_of("minecraft:aquifer").fork_positional(),
            surface,
            carvers: carvers.iter().map(|n| Carver::read(&read("carver", n), low, height)).collect(),
        }))
    }

    pub fn seed(&self) -> i64 {
        self.seed
    }

    fn biomes(&self, s: &mut Sampler, cx: i32, cz: i32) -> Biomes {
        let from = [cx * 4 - 1, cz * 4 - 1];
        if self.dimension.kind() != Dimension::Overworld {
            // These are the same at every height.
            let flat = self.flat_biomes(s, [from[0], from[1]], [WIDE, WIDE]);
            let all = flat.into_iter().flat_map(|b| [b; QUARTS]).collect();
            return Biomes::new(self.zoom, from, all);
        }
        let v = Volume { size: [WIDE, QUARTS, WIDE], min: [from[0] * 4, MIN_Y, from[1] * 4], step: [4; 3] };
        let climate = self.climate.map(|id| s.volume(id, &v));
        let mut last = Last::default();
        let mut all = vec![0; v.len()];
        // Of two biomes that fit equally well the last one found wins, so the order matters.
        for y in (0..QUARTS).step_by(4) {
            for i in 0..WIDE * 4 * WIDE {
                let i = Biomes::index(i / (4 * WIDE), y + i / WIDE % 4, i % WIDE);
                let c: Climate = std::array::from_fn(|k| quantize(climate[k][i]));
                all[i] = self.table().find(&c, &mut last);
            }
        }
        climate.into_iter().for_each(|v| s.give(v));
        Biomes::new(self.zoom, from, all)
    }

    fn table(&self) -> &Table {
        match &self.source {
            Source::Climate(t) => t,
            Source::End(_) => panic!("the End has no climates"),
        }
    }

    /// The biomes of columns of cells in the Nether or the End, x fastest.
    fn flat_biomes(&self, s: &mut Sampler, from: [i32; 2], size: [usize; 2]) -> Vec<u8> {
        let mut last = Last::default();
        let mut known: Option<([i32; 2], u8)> = None;
        let v = Volume { size: [size[0], 1, size[1]], min: [from[0] * 4, 0, from[1] * 4], step: [4; 3] };
        let climate = matches!(self.source, Source::Climate(_)).then(|| self.climate.map(|id| s.volume(id, &v)));
        let mut one = |i: usize| match (&self.source, &climate) {
            (Source::Climate(t), Some(c)) => t.find(&std::array::from_fn(|k| quantize(c[k][i])), &mut last),
            (Source::End(all), _) => {
                let chunk = [(from[0] + (i % size[0]) as i32) >> 2, (from[1] + (i / size[0]) as i32) >> 2];
                match known {
                    Some((c, b)) if c == chunk => b,
                    _ => {
                        let b = self.end_biome(s, all, chunk);
                        known = Some((chunk, b));
                        b
                    }
                }
            }
            _ => 0,
        };
        // Neighbours in x are asked for one after the other, so in the End each chunk is looked at once per row.
        (0..v.len()).map(&mut one).collect()
    }

    /// `TheEndBiomeSource`: by how far the chunk lies inside an island.
    fn end_biome(&self, s: &mut Sampler, all: &[u8; 5], [x, z]: [i32; 2]) -> u8 {
        if x as i64 * x as i64 + z as i64 * z as i64 <= 4096 {
            return all[0];
        }
        let erosion = s.at(self.climate[3], [(x * 2 + 1) * 8, 0, (z * 2 + 1) * 8]) as f64;
        all[match erosion {
            e if e > 0.25 => 1,
            e if e >= -0.0625 => 2,
            e if e < -0.21875 => 3,
            _ => 4,
        }]
    }

    /// The biomes of a chunk in cells of four blocks, by height, then z, then x.
    pub fn cells(&self, cx: i32, cz: i32) -> Vec<u8> {
        let all = self.biomes_in([cx * 4, MIN_Y / 4, cz * 4], [4, QUARTS, 4]);
        (0..QUARTS * 16).map(|i| all[(i >> 4) + ((i & 3) + (i >> 2 & 3) * 4) * QUARTS]).collect()
    }

    /// The biome of a cell of four blocks.
    pub fn biome(&self, x: i32, y: i32, z: i32) -> u8 {
        let mut s = Sampler::new(&self.graph, None);
        if self.dimension.kind() != Dimension::Overworld {
            return self.flat_biomes(&mut s, [x, z], [1, 1])[0];
        }
        let c = self.climate.map(|id| quantize(s.at(id, [x * 4, y * 4, z * 4])));
        self.table().find(&c, &mut Last::default())
    }

    /// The biomes of a box of cells, given by their lowest corner, y fastest, then x, then z.
    pub fn biomes_in(&self, min: [i32; 3], size: [usize; 3]) -> Vec<u8> {
        let mut s = Sampler::new(&self.graph, None);
        if self.dimension.kind() != Dimension::Overworld {
            let flat = self.flat_biomes(&mut s, [min[0], min[2]], [size[0], size[2]]);
            return flat.into_iter().flat_map(|b| std::iter::repeat_n(b, size[1])).collect();
        }
        let v = Volume { size, min: min.map(|v| v * 4), step: [4; 3] };
        let climate = self.climate.map(|id| s.volume(id, &v));
        let mut last = Last::default();
        (0..v.len()).map(|i| self.table().find(&std::array::from_fn(|k| quantize(climate[k][i])), &mut last)).collect()
    }

    fn fluids(&self, s: &mut Sampler, cx: i32, cz: i32) -> Aquifer<'_> {
        match &self.aquifer {
            Some(a) => Aquifer::new(a, s, &self.aquifer_random, cx, cz),
            None => Aquifer::flat(self.sea.0, self.sea.1),
        }
    }

    /// Goes down a single column of rock, air and fluids, as it is before caves are dug, until told to stop.
    fn descend(&self, x: i32, z: i32, mut see: impl FnMut(i32, State) -> bool) {
        let mut s = Sampler::new(&self.graph, None);
        let mut fluids = self.fluids(&mut s, x >> 4, z >> 4);
        let states = [State(0), default_state(block::WATER), default_state(block::LAVA)];
        // Which rock does not matter to anyone who asks.
        let stone = default_state(block::STONE);
        // Most columns end far above the bottom, so the rest is only worked out on demand.
        const PART: usize = 64;
        for part in (0..self.height / PART).rev() {
            let low = self.low + (part * PART) as i32;
            let density = s.volume(self.density, &Volume::new([1, PART, 1], [x, low, z]));
            for i in (0..PART).rev() {
                let y = low + i as i32;
                let fluid = if density[i] > 0.0 { None } else { fluids.fill(&mut s, [x, y, z], density[i] as f64) };
                if !see(y, fluid.map_or(stone, |f| states[f as usize])) {
                    return;
                }
            }
            s.give(density);
        }
    }

    /// The first free height above the ground (or the sea floor) of bare rock.
    pub fn base_height(&self, x: i32, z: i32, floor: bool) -> i32 {
        let mut out = self.dimension.min_y();
        self.descend(x, z, |y, s| {
            let hit = !s.is_air() && !(floor && s.has_fluid());
            if hit {
                out = y + 1;
            }
            !hit
        });
        out
    }

    /// The blocks of a column of bare rock, bottom first.
    pub fn base_column(&self, x: i32, z: i32) -> Vec<State> {
        let mut out = vec![State(0); HEIGHT];
        self.descend(x, z, |y, s| {
            out[(y - MIN_Y) as usize] = s;
            true
        });
        out
    }

    /// Whether Mojang's server could make this chunk in more than one way. Slow; for tests.
    pub fn undecided(&self, cx: i32, cz: i32) -> bool {
        let Source::Climate(table) = &self.source else { return false };
        let mut s = Sampler::new(&self.graph, None);
        let v = Volume { size: [WIDE, QUARTS, WIDE], min: [cx * 16 - 4, MIN_Y, cz * 16 - 4], step: [4; 3] };
        let climate = self.climate.map(|id| s.volume(id, &v));
        (0..v.len()).any(|i| table.undecided(&std::array::from_fn(|k| quantize(climate[k][i]))))
    }

    /// The middle of the search for a good place to start, as a chunk.
    pub fn origin(&self) -> (i32, i32) {
        let mut s = Sampler::new(&self.graph, None);
        // Temperature, plants, land, erosion, depth and weirdness: inland, but not in a river.
        const LAND: (i64, i64) = (-1100, 10000);
        let mut fitness = |x: i32, z: i32| {
            let at = [x >> 2 << 2, 0, z >> 2 << 2];
            let mut v = |i: usize| quantize(s.at(self.climate[i], at)) as i64;
            let off = |v: i64, (low, high): (i64, i64)| (v - high + 1).max(low - v).max(0).pow(2);
            let same = off(v(0), (-10000, 10000)) + off(v(1), (-10000, 10000)) + off(v(2), LAND) + off(v(3), (-10000, 10000));
            let ridge = v(5);
            let best = same + off(ridge, (-10000, -1600)).min(off(ridge, (1600, 10000)));
            best * 2048 * 2048 + (x as i64).pow(2) + (z as i64).pow(2)
        };
        let mut best = (fitness(0, 0), 0, 0);
        for (most, step) in [(2048.0f32, 512.0f32), (512.0, 32.0)] {
            let (mut angle, mut radius) = (0.0f32, step);
            let (_, mx, mz) = best;
            while radius <= most {
                let x = mx + (vs_math::java::sin(angle as f64) * radius as f64) as i32;
                let z = mz + (vs_math::java::cos(angle as f64) * radius as f64) as i32;
                let f = fitness(x, z);
                if f < best.0 {
                    best = (f, x, z);
                }
                angle += step / radius;
                if angle as f64 > std::f64::consts::PI * 2.0 {
                    angle = 0.0;
                    radius += step;
                }
            }
        }
        (best.1 >> 4, best.2 >> 4)
    }

    /// Makes the terrain of a chunk.
    pub fn terrain(&self, cx: i32, cz: i32, beard: Option<&dyn Beard>) -> Terrain {
        let mut sampler = Sampler::new(&self.graph, beard);
        let s = &mut sampler;
        let mut biomes = self.biomes(s, cx, cz);
        let mut fluids = self.fluids(s, cx, cz);
        let bare = self.bare(s, &mut fluids, cx, cz);
        let mask = (!self.carvers.is_empty()).then(|| {
            // The lowest layer and the seven at the top stay.
            carver::carve(&self.carvers, self.seed, (self.low + 1, self.low + self.height as i32 - 8), cx, cz)
        });
        let mask = mask.filter(|m| m.any);

        let mut chunk = Column { blocks: vec![State(0); 256 * HEIGHT], flows: Vec::new() };
        let highest = bare.tops.iter().max().expect("256 columns");
        let mut painter = Painter::new(&self.surface, s, &mut biomes, cx, cz, (self.low, (highest - self.low).max(1) as usize));
        for x in 0..16 {
            for z in 0..16 {
                painter.paint(&mut chunk, &bare, mask.as_ref().map_or(&[0; 6], |m| m.column(x, z)), &mut fluids, x, z);
            }
        }
        Terrain { biomes: biomes.fine, blocks: chunk.blocks, flows: chunk.flows }
    }

    fn bare(&self, s: &mut Sampler, fluids: &mut Aquifer, cx: i32, cz: i32) -> Bare {
        let v = Volume::new([16, self.height, 16], [cx * 16, self.low, cz * 16]);
        let density = s.volume(self.density, &v);
        let mut bare = Bare { kinds: vec![bare::AIR; 256 * HEIGHT], flows: Box::new([[0; 6]; 256]), tops: [self.low; 256] };
        for z in 0..16 {
            for x in 0..16 {
                let from = v.index(x, 0, z);
                let to = Column::index(x, self.low, z);
                for i in (0..self.height).rev() {
                    let d = density[from + i];
                    let y = self.low + i as i32;
                    let kind = match d > 0.0 {
                        true => bare::ROCK,
                        false => match fluids.fill(s, [v.block(0, x), y, v.block(2, z)], d as f64) {
                            None => bare::ROCK,
                            Some(Fluid::None) => continue,
                            Some(f) => {
                                if fluids.flows {
                                    let i = (y - MIN_Y) as usize;
                                    bare.flows[z << 4 | x][i >> 6] |= 1 << (i & 63);
                                }
                                f as u8
                            }
                        },
                    };
                    bare.kinds[to + i] = kind;
                    let top = &mut bare.tops[z << 4 | x];
                    *top = (*top).max(y + 1);
                }
            }
        }
        s.give(density);
        bare
    }
}
