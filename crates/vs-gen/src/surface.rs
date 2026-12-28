//! What the ground is made of: grass, sand, terracotta bands, ore veins, deepslate and bedrock.

use crate::climate::Last;
use crate::density::{Graph, Id, Sampler};
use crate::noise::Volume;
use crate::provider::{anchor_in, kind};
use crate::temperature::{self, SEA_LEVEL};
use crate::terrain::{Biomes, Column};
use crate::{HEIGHT, MIN_Y};
use serde_json::Value as Json;
use std::collections::HashMap;
use vs_data::ids::{biome, block};
use vs_data::{State, data, default_state};
use crate::seeds::Seeds;
use vs_math::random::RandomSource;

type BiomeSet = [u64; 4];

fn has(s: &BiomeSet, b: u8) -> bool {
    s[(b >> 6) as usize] >> (b & 63) & 1 != 0
}

pub fn biome_set(all: impl Iterator<Item = u8>) -> BiomeSet {
    let mut s = [0; 4];
    all.for_each(|b| s[(b >> 6) as usize] |= 1 << (b & 63));
    s
}

/// Used for depths and heights without water above.
const DRY: i32 = i32::MIN;

#[derive(Clone, Debug)]
enum When {
    Always(bool),
    Not(Box<When>),
    AboveSurface,
    Biome(BiomeSet),
    Hole,
    Noise { slot: usize, deep: bool, min: f64, max: f64 },
    Steep,
    Depth { ceiling: bool, offset: i32, add_surface: bool, second: i32 },
    Cold,
    Gradient { seeds: usize, all: i32, none: i32 },
    Water { offset: i32, times: i32, add_depth: bool },
    Above { y: i32, times: i32, add_depth: bool },
}

#[derive(Clone, Debug)]
struct Vein {
    ore: State,
    raw: State,
    filler: State,
    raw_chance: f32,
    density: Id,
    richness: Id,
    gap: Id,
    slot: usize,
}

#[derive(Clone, Debug)]
enum Rule {
    Block(State),
    Bands,
    When(When, Box<Rule>),
    Sequence(Vec<Rule>),
    Vein(Vein),
}

/// The noises that shape special places.
struct Shapes {
    depth: usize,
    second: usize,
    band_offset: usize,
    pillar: usize,
    pillar_roof: usize,
    pillar_surface: usize,
    ice: usize,
    ice_roof: usize,
    ice_surface: usize,
}

pub struct Surface {
    rule: Rule,
    noises: Vec<usize>,
    seeds: Vec<Seeds>,
    veins: usize,
    ore: Seeds,
    random: Seeds,
    bands: [State; 192],
    shapes: Shapes,
    level: Id,
    /// Temperature, and whether it has warm patches, by biome.
    climates: Vec<(f32, bool)>,
}

struct Reader<'a> {
    read: &'a dyn Fn(&str, &str) -> Json,
    graph: &'a mut Graph,
    random: &'a Seeds,
    noises: Vec<usize>,
    seeds: Vec<Seeds>,
    seed_names: HashMap<String, usize>,
    veins: usize,
    /// Where terrain begins, and how high it is.
    span: (i32, usize),
}

fn state(j: &Json) -> State {
    let name = j.as_str().or(j["id"].as_str()).or(j["Name"].as_str()).unwrap_or_default();
    let block = data().block_id(name).unwrap_or_else(|| panic!("unknown block {name}"));
    let props = j["properties"].as_object().or(j["Properties"].as_object());
    let props = props.into_iter().flatten().filter_map(|(k, v)| Some((k.as_str(), v.as_str()?)));
    data().blocks[block as usize].state_with(props)
}

fn biome_id(name: &str) -> u8 {
    data().entry("worldgen/biome", name.trim_start_matches("minecraft:")).unwrap_or_else(|| panic!("unknown biome {name}")) as u8
}

impl Reader<'_> {
    fn named(&self, folder: &str, j: &Json) -> Option<Json> {
        Some((self.read)(folder, j.as_str()?.trim_start_matches("minecraft:")))
    }

    fn rule(&mut self, j: &Json) -> Rule {
        if let Some(j) = self.named("material_rule", j) {
            return self.rule(&j);
        }
        match kind(j) {
            "block" => Rule::Block(state(&j["result_state"])),
            "bandlands" => Rule::Bands,
            "sequence" => Rule::Sequence(j["sequence"].as_array().into_iter().flatten().map(|r| self.rule(r)).collect()),
            "condition" => Rule::When(self.when(&j["if_true"]), Box::new(self.rule(&j["then_run"]))),
            "ore_vein" => {
                let mut load = |k: &str| self.graph.load(self.read, &j[k]);
                let (density, richness, gap) = (load("density"), load("richness"), load("filler_gap"));
                self.veins += 1;
                Rule::Vein(Vein {
                    ore: state(&j["ore_block"]),
                    raw: state(&j["raw_ore_block"]),
                    filler: state(&j["filler_block"]),
                    raw_chance: j["raw_ore_chance"].as_f64().unwrap_or(0.0) as f32,
                    density,
                    richness,
                    gap,
                    slot: self.veins - 1,
                })
            }
            k => panic!("unknown material rule {k}"),
        }
    }

    fn when(&mut self, j: &Json) -> When {
        if let Some(j) = self.named("material_condition", j) {
            return self.when(&j);
        }
        let int = |k: &str| j[k].as_i64().unwrap_or(0) as i32;
        let on = |k: &str| j[k] == true;
        match kind(j) {
            "not" => When::Not(Box::new(self.when(&j["invert"]))),
            "above_preliminary_surface" => When::AboveSurface,
            "hole" => When::Hole,
            "steep" => When::Steep,
            "temperature" => When::Cold,
            "biome" => {
                let b = &j["biome_is"];
                let names = b.as_str().into_iter().chain(b.as_array().into_iter().flatten().filter_map(Json::as_str));
                let ids = names.flat_map(|n| match n.strip_prefix('#') {
                    Some(tag) => data().tagged("worldgen/biome", tag).into_iter().map(|b| b as u8).collect(),
                    None => vec![biome_id(n)],
                });
                When::Biome(biome_set(ids))
            }
            "noise_threshold" => {
                let noise = self.graph.noise(self.read, j["noise"].as_str().unwrap_or_default());
                let slot = self.noises.iter().position(|n| *n == noise).unwrap_or_else(|| {
                    self.noises.push(noise);
                    self.noises.len() - 1
                });
                let limit = |k: &str| j[k].as_f64().unwrap_or(0.0);
                When::Noise { slot, deep: on("is_3d"), min: limit("min_threshold"), max: limit("max_threshold") }
            }
            "stone_depth" => When::Depth {
                ceiling: j["surface_type"] == "ceiling",
                offset: int("offset"),
                add_surface: on("add_surface_depth"),
                second: int("secondary_depth_range"),
            },
            "vertical_gradient" => {
                let name = j["random_name"].as_str().unwrap_or_default().to_owned();
                let seeds = *self.seed_names.entry(name.clone()).or_insert_with(|| {
                    self.seeds.push(self.random.from_hash_of(&name).fork_positional());
                    self.seeds.len() - 1
                });
                When::Gradient { seeds, all: anchor_in(&j["true_at_and_below"], self.span.0, self.span.1), none: anchor_in(&j["false_at_and_above"], self.span.0, self.span.1) }
            }
            "water" => When::Water { offset: int("offset"), times: int("surface_depth_multiplier"), add_depth: on("add_stone_depth") },
            "y_above" => When::Above { y: anchor_in(&j["anchor"], self.span.0, self.span.1), times: int("surface_depth_multiplier"), add_depth: on("add_stone_depth") },
            k => panic!("unknown material condition {k}"),
        }
    }
}

fn bands(r: &mut impl RandomSource) -> [State; 192] {
    let of = |b| default_state(b);
    let mut bands = [of(block::TERRACOTTA); 192];
    let mut i = 0;
    while i < bands.len() {
        i += r.next_int_bounded(5) as usize + 1;
        if i < bands.len() {
            bands[i] = of(block::ORANGE_TERRACOTTA);
        }
        i += 1;
    }
    for (width, block) in [(1, block::YELLOW_TERRACOTTA), (2, block::BROWN_TERRACOTTA), (1, block::RED_TERRACOTTA)] {
        for _ in 0..r.next_int_between_inclusive(6, 15) {
            let width = width + r.next_int_bounded(3) as usize;
            let start = r.next_int_bounded(192) as usize;
            bands[start..(start + width).min(192)].fill(of(block));
        }
    }
    let count = r.next_int_between_inclusive(9, 15);
    let (mut i, mut start) = (0, 0usize);
    while i < count && start < bands.len() {
        bands[start] = of(block::WHITE_TERRACOTTA);
        if start > 1 && r.next_bool() {
            bands[start - 1] = of(block::LIGHT_GRAY_TERRACOTTA);
        }
        if start + 1 < bands.len() && r.next_bool() {
            bands[start + 1] = of(block::LIGHT_GRAY_TERRACOTTA);
        }
        i += 1;
        start += r.next_int_bounded(16) as usize + 4;
    }
    bands
}

impl Surface {
    pub fn new(read: &dyn Fn(&str, &str) -> Json, graph: &mut Graph, random: Seeds, rule: &Json, level: Id, span: (i32, usize)) -> Self {
        let mut r = Reader { read, graph, random: &random, noises: Vec::new(), seeds: Vec::new(), seed_names: HashMap::new(), veins: 0, span };
        let rule = r.rule(rule);
        let (noises, seeds, veins) = (r.noises, r.seeds, r.veins);
        let mut noise = |n: &str| graph.noise(read, n);
        let shapes = Shapes {
            depth: noise("surface"),
            second: noise("surface_secondary"),
            band_offset: noise("clay_bands_offset"),
            pillar: noise("badlands_pillar"),
            pillar_roof: noise("badlands_pillar_roof"),
            pillar_surface: noise("badlands_surface"),
            ice: noise("iceberg_pillar"),
            ice_roof: noise("iceberg_pillar_roof"),
            ice_surface: noise("iceberg_surface"),
        };
        let climates = data().entries("worldgen/biome").iter().map(|n| {
            let j = read("biome", n);
            (j["temperature"].as_f64().unwrap_or(0.0) as f32, j["temperature_modifier"] == "frozen")
        });
        Self {
            rule,
            noises,
            seeds,
            veins,
            ore: random.from_hash_of("minecraft:ore").fork_positional(),
            random,
            bands: bands(&mut random.from_hash_of("minecraft:clay_bands")),
            shapes,
            level,
            climates: climates.collect(),
        }
    }
}

/// The rules that can matter with the biomes around, with known conditions left out.
fn simplify(rule: &Rule, biomes: &BiomeSet) -> Option<Rule> {
    match rule {
        Rule::When(w, then) => match narrow(w, biomes) {
            When::Always(false) => None,
            When::Always(true) => simplify(then, biomes),
            w => Some(Rule::When(w, Box::new(simplify(then, biomes)?))),
        },
        Rule::Sequence(all) => {
            let mut out = Vec::new();
            for r in all {
                match simplify(r, biomes) {
                    Some(Rule::Sequence(more)) => out.extend(more),
                    Some(r) => out.push(r),
                    None => {}
                }
                // Nothing comes after a rule that always applies.
                if matches!(out.last(), Some(Rule::Block(_) | Rule::Bands)) {
                    break;
                }
            }
            match out.len() {
                0 => None,
                1 => out.pop(),
                _ => Some(Rule::Sequence(out)),
            }
        }
        r => Some(r.clone()),
    }
}

fn narrow(w: &When, biomes: &BiomeSet) -> When {
    match w {
        When::Biome(set) => {
            if (0..4).all(|i| set[i] & biomes[i] == 0) {
                When::Always(false)
            } else if (0..4).all(|i| biomes[i] & !set[i] == 0) {
                When::Always(true)
            } else {
                w.clone()
            }
        }
        When::Not(w) => match narrow(w, biomes) {
            When::Always(v) => When::Always(!v),
            w => When::Not(Box::new(w)),
        },
        w => w.clone(),
    }
}

/// Values that are worked out when first needed.
struct Context<'c, 'a> {
    surface: &'c Surface,
    sampler: &'c mut Sampler<'a>,
    biomes: &'c mut Biomes,
    volume: Volume,
    veins: Vec<Option<[Vec<f32>; 2]>>,
    levels: Vec<f32>,
    x: i32,
    y: i32,
    z: i32,
    slope: (i32, i32),
    depth: i32,
    second: Option<f64>,
    lowest: Option<i32>,
    flat: Vec<Option<f64>>,
    deep: Vec<(i32, f64)>,
    biome: Option<u8>,
    water: i32,
    above: i32,
    below: i32,
}

/// The surface of one chunk, kept for the carvers that uncover more of it.
pub struct Painter<'c, 'a> {
    c: Context<'c, 'a>,
    rule: Option<Rule>,
}

impl Context<'_, '_> {
    fn noise(&self, n: usize, x: f64, z: f64) -> f64 {
        self.sampler.graph.noise_at(n, x, 0.0, z) as f64
    }

    fn column(&mut self, x: i32, z: i32, slope: (i32, i32)) {
        (self.x, self.z, self.slope) = (x, z, slope);
        let n = self.noise(self.surface.shapes.depth, x as f64, z as f64);
        self.depth = (n * 2.75 + 3.0 + self.surface.random.at(x, 0, z).next_double() * 0.25) as i32;
        (self.second, self.lowest, self.biome) = (None, None, None);
        self.flat.fill(None);
        self.deep.fill((i32::MIN, 0.0));
    }

    fn at_height(&mut self, y: i32, above: i32, below: i32, water: i32) {
        (self.y, self.above, self.below, self.water, self.biome) = (y, above, below, water, None);
    }

    fn lowest(&mut self) -> i32 {
        if let Some(l) = self.lowest {
            return l;
        }
        let flat = Volume { size: [16, 1, 16], min: [self.volume.min[0], 0, self.volume.min[2]], step: [1; 3] };
        if self.levels.is_empty() {
            self.levels = self.sampler.volume(self.surface.level, &flat);
        }
        let i = flat.index_of([self.x, 0, self.z]).expect("a block of this chunk");
        let l = self.levels[i].floor() as i32 + self.depth - 8;
        self.lowest = Some(l);
        l
    }

    fn biome(&mut self) -> u8 {
        if let Some(b) = self.biome {
            return b;
        }
        let b = self.biomes.zoomed(self.x, self.y, self.z);
        self.biome = Some(b);
        b
    }

    fn test(&mut self, w: &When) -> bool {
        match w {
            When::Always(v) => *v,
            When::Not(w) => !self.test(w),
            When::AboveSurface => self.y >= self.lowest(),
            When::Biome(set) => has(set, self.biome()),
            When::Hole => self.depth <= 0,
            When::Noise { slot, deep, min, max } => {
                let n = self.surface.noises[*slot];
                let v = if *deep {
                    if self.deep[*slot].0 != self.y {
                        self.deep[*slot] = (self.y, self.sampler.graph.noise_at(n, self.x as f64, self.y as f64, self.z as f64) as f64);
                    }
                    self.deep[*slot].1
                } else {
                    let v = self.flat[*slot].unwrap_or_else(|| self.noise(n, self.x as f64, self.z as f64));
                    self.flat[*slot] = Some(v);
                    v
                };
                v >= *min && v <= *max
            }
            When::Steep => self.slope.0 <= -4 || self.slope.1 >= 4,
            When::Depth { ceiling, offset, add_surface, second } => {
                let depth = if *ceiling { self.below } else { self.above };
                let more = if *add_surface { self.depth } else { 0 };
                let extra = if *second == 0 {
                    0
                } else {
                    let v = self.second.unwrap_or_else(|| self.noise(self.surface.shapes.second, self.x as f64, self.z as f64));
                    self.second = Some(v);
                    ((v - -1.0) / (1.0 - -1.0) * *second as f64) as i32
                };
                depth <= 1 + offset + more + extra
            }
            When::Cold => {
                let (t, patchy) = self.surface.climates[self.biome() as usize];
                temperature::is_cold(t, patchy, self.x, self.y, self.z)
            }
            When::Gradient { seeds, all, none } => {
                if self.y <= *all || self.y >= *none {
                    return self.y <= *all;
                }
                let chance = 1.0 + (self.y - all) as f64 / (none - all) as f64 * -1.0;
                (self.surface.seeds[*seeds].at(self.x, self.y, self.z).next_float() as f64) < chance
            }
            When::Water { offset, times, add_depth } => {
                self.water == DRY || self.y + if *add_depth { self.above } else { 0 } >= self.water + offset + self.depth * times
            }
            When::Above { y, times, add_depth } => self.y + if *add_depth { self.above } else { 0 } >= y + self.depth * times,
        }
    }

    fn vein(&mut self, v: &Vein) -> Option<State> {
        let at = [self.x, self.y, self.z];
        if self.veins[v.slot].is_none() {
            let volumes = [v.density, v.richness].map(|id| self.sampler.volume(id, &self.volume));
            self.veins[v.slot] = Some(volumes);
        }
        let i = self.volume.index_of(at)?;
        let [density, richness] = self.veins[v.slot].as_ref()?;
        let (density, richness) = (density[i], richness[i]);
        if density <= 0.0 {
            return None;
        }
        let mut r = self.surface.ore.at(at[0], at[1], at[2]);
        if r.next_float() > density {
            return None;
        }
        if r.next_float() < richness && self.sampler.at(v.gap, at) < 0.0 {
            return Some(if r.next_float() < v.raw_chance { v.raw } else { v.ore });
        }
        Some(v.filler)
    }

    fn apply(&mut self, r: &Rule) -> Option<State> {
        match r {
            Rule::Block(s) => Some(*s),
            Rule::Bands => {
                let n = self.sampler.graph.noise_at(self.surface.shapes.band_offset, self.x as f64, 0.0, self.z as f64) * 4.0;
                let offset = (n + 0.5).floor() as i32;
                Some(self.surface.bands[((self.y + offset + 192) % 192) as usize])
            }
            Rule::When(w, then) => {
                if self.test(w) {
                    self.apply(then)
                } else {
                    None
                }
            }
            Rule::Sequence(all) => all.iter().find_map(|r| self.apply(r)),
            Rule::Vein(v) => self.vein(v),
        }
    }
}

impl<'c, 'a> Painter<'c, 'a> {
    pub fn new(surface: &'c Surface, sampler: &'c mut Sampler<'a>, biomes: &'c mut Biomes, cx: i32, cz: i32, height: usize) -> Self {
        let rule = simplify(&surface.rule, &biomes.all());
        let c = Context {
            surface,
            sampler,
            biomes,
            volume: Volume::new([16, height, 16], [cx * 16, MIN_Y, cz * 16]),
            veins: vec![None; surface.veins],
            levels: Vec::new(),
            x: 0,
            y: 0,
            z: 0,
            slope: (0, 0),
            depth: 0,
            second: None,
            lowest: None,
            flat: vec![None; surface.noises.len()],
            deep: vec![(i32::MIN, 0.0); surface.noises.len()],
            biome: None,
            water: DRY,
            above: 0,
            below: 0,
        };
        Self { c, rule }
    }

    /// Lets the carvers ask for single densities in between.
    pub fn sampler(&mut self) -> &mut Sampler<'a> {
        self.c.sampler
    }

    /// Covers one column. Runs x first, then z.
    pub fn paint(&mut self, chunk: &mut Column, x: usize, z: usize) {
        let (bx, bz) = (self.c.volume.min[0] + x as i32, self.c.volume.min[2] + z as i32);
        let start = chunk.height(x, z);
        let on_top = self.c.biomes.zoomed(bx, start, bz);
        if on_top == biome::ERODED_BADLANDS {
            self.pillars(chunk, (x, z), bx, bz, start);
        }
        self.c.column(bx, bz, chunk.slope(x, z));
        let height = chunk.height(x, z);
        let (mut above, mut water, mut ceiling) = (0, DRY, i32::MAX);
        for y in (MIN_Y..height).rev() {
            let old = chunk.get(x, y, z);
            if old.is_air() {
                (above, water) = (0, DRY);
            } else if old.has_fluid() {
                if water == DRY {
                    water = y + 1;
                }
            } else {
                if ceiling >= y {
                    ceiling = MIN_Y;
                    for look in (MIN_Y..y).rev() {
                        let s = chunk.get(x, look, z);
                        if s.is_air() || s.has_fluid() {
                            ceiling = look + 1;
                            break;
                        }
                    }
                }
                above += 1;
                self.c.at_height(y, above, y - ceiling + 1, water);
                if let Some(s) = self.rule.as_ref().and_then(|r| self.c.apply(r)) {
                    chunk.set(x, y, z, s);
                    if s.has_fluid() {
                        chunk.mark(x, y, z);
                    }
                }
            }
        }
        if on_top == biome::FROZEN_OCEAN || on_top == biome::DEEP_FROZEN_OCEAN {
            self.icebergs(chunk, (x, z), bx, bz, start, on_top);
        }
    }

    /// What newly uncovered dirt turns into.
    pub fn uncovered(&mut self, chunk: &Column, x: usize, y: i32, z: usize, under_fluid: bool) -> Option<State> {
        let (bx, bz) = (self.c.volume.min[0] + x as i32, self.c.volume.min[2] + z as i32);
        self.c.column(bx, bz, chunk.slope(x, z));
        self.c.at_height(y, 1, 1, if under_fluid { y + 1 } else { DRY });
        self.c.apply(self.rule.as_ref()?)
    }

    fn pillars(&mut self, chunk: &mut Column, (x, z): (usize, usize), bx: i32, bz: i32, height: i32) {
        let n = &self.c.surface.shapes;
        let (fx, fz) = (bx as f64, bz as f64);
        let wide = (self.c.noise(n.pillar_surface, fx, fz) * 8.25).abs();
        let size = wide.min((self.c.noise(n.pillar, fx * 0.2, fz * 0.2) as f32 * 15.0) as f64);
        if size <= 0.0 {
            return;
        }
        let floor = (self.c.noise(n.pillar_roof, fx * 0.75, fz * 0.75) * 1.5).abs();
        let top = 64.0 + (size * size * 2.5).min((floor * 50.0).ceil() + 24.0);
        let top = top.floor() as i32;
        if height > top {
            return;
        }
        for y in (MIN_Y..=top).rev() {
            let s = chunk.get(x, y, z);
            if s.is(block::STONE) {
                break;
            }
            if s.is(block::WATER) {
                return;
            }
        }
        for y in (MIN_Y..=top).rev() {
            if !chunk.get(x, y, z).is_air() {
                break;
            }
            chunk.set(x, y, z, default_state(block::STONE));
        }
    }

    fn icebergs(&mut self, chunk: &mut Column, (x, z): (usize, usize), bx: i32, bz: i32, height: i32, biome: u8) {
        let n = &self.c.surface.shapes;
        let (fx, fz) = (bx as f64, bz as f64);
        let wide = (self.c.noise(n.ice_surface, fx, fz) * 8.25).abs();
        let size = wide.min((self.c.noise(n.ice, fx * 1.28, fz * 1.28) as f32 * 15.0) as f64);
        if size <= 1.8 {
            return;
        }
        let roof = (self.c.noise(n.ice_roof, fx * 1.17, fz * 1.17) * 1.5).abs();
        let mut top = (size * size * 1.2).min((roof * 40.0).ceil() + 14.0);
        let (t, patchy) = self.c.surface.climates[biome as usize];
        if temperature::at(t, patchy, bx, SEA_LEVEL, bz) > 0.1 {
            top -= 2.0;
        }
        if top <= 2.0 {
            return;
        }
        let bottom = (SEA_LEVEL as f64 - top - 7.0) as i32;
        let top = (top + SEA_LEVEL as f64) as i32;
        let mut r = self.c.surface.random.at(bx, 0, bz);
        let most_snow = 2 + r.next_int_bounded(4);
        let snow_from = SEA_LEVEL + 18 + r.next_int_bounded(10);
        let mut snow = 0;
        for y in (self.c.lowest()..=height.max(top + 1)).rev() {
            let s = chunk.get(x, y, z);
            let fills = s.is_air() && y < top && r.next_double() > 0.01
                || s.is(block::WATER) && y > bottom && y < SEA_LEVEL && r.next_double() > 0.15;
            if fills {
                let snowy = snow <= most_snow && y > snow_from;
                snow += snowy as i32;
                chunk.set(x, y, z, default_state(if snowy { block::SNOW_BLOCK } else { block::PACKED_ICE }));
            }
        }
    }
}

/// Where a search for biomes left off.
pub type Search = Last;

const _: () = assert!(HEIGHT == 384);
