//! Rules about where features go.

use super::{Count, Placed, Test, int, list, name, num};
use crate::chunk::Height;
use crate::making::has_biome;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use serde_json::Value as Json;
use vs_data::ids::block;
use vs_data::{Dimension, State};
use vs_gen::provider::anchor_in;
use vs_gen::temperature::INFO;
use vs_math::random::RandomSource;

/// One of the game's height maps.
#[derive(Clone, Copy)]
pub enum Map {
    Now(Height),
    /// From before decoration: the sea floor, or else the surface.
    Bare(bool),
}

impl Map {
    pub fn read(j: &Json) -> Map {
        match j.as_str().unwrap_or_default() {
            "OCEAN_FLOOR_WG" => Map::Bare(true),
            "WORLD_SURFACE_WG" => Map::Bare(false),
            "OCEAN_FLOOR" => Map::Now(Height::OceanFloor),
            "WORLD_SURFACE" => Map::Now(Height::WorldSurface),
            "MOTION_BLOCKING_NO_LEAVES" => Map::Now(Height::MotionBlockingNoLeaves),
            _ => Map::Now(Height::MotionBlocking),
        }
    }

    pub fn at(self, w: &World, p: BlockPos) -> i32 {
        match self {
            Map::Now(h) => w.height(h, p),
            Map::Bare(floor) => w.bare_height(floor, p),
        }
    }
}

impl World {
    /// The height of the ground before decoration.
    pub fn bare_height(&self, floor: bool, p: BlockPos) -> i32 {
        self.chunk(p).map_or(self.low(), |c| c.bare_height(floor, p.x as usize & 15, p.z as usize & 15))
    }
}

/// A random height.
pub enum Span {
    Even(i32, i32),
    /// Lowest, highest, width of the flat top.
    Hill(i32, i32, i32),
    Low(i32, i32, i32),
    VeryLow(i32, i32, i32),
}

impl Span {
    fn read(j: &Json, world: Dimension) -> Span {
        let anchor = |j: &Json| anchor_in(j, world.min_y(), world.land_height() as usize);
        if j["type"].is_null() {
            let y = anchor(j);
            return Span::Even(y, y);
        }
        let (low, high) = (anchor(&j["min_inclusive"]), anchor(&j["max_inclusive"]));
        match name(&j["type"]) {
            "trapezoid" => Span::Hill(low, high, int(j, "plateau", 0)),
            "biased_to_bottom" => Span::Low(low, high, int(j, "inner", 1)),
            "very_biased_to_bottom" => Span::VeryLow(low, high, int(j, "inner", 1)),
            _ => Span::Even(low, high),
        }
    }

    fn pick(&self, r: &mut impl RandomSource) -> i32 {
        // `Mth.nextInt`, which draws nothing if there is no choice.
        let within = |r: &mut _, a: i32, b: i32| if a >= b { a } else { RandomSource::next_int_bounded(r, b - a + 1) + a };
        match *self {
            Span::Even(low, high) if low > high => low,
            Span::Even(low, high) => r.next_int_between_inclusive(low, high),
            Span::Hill(low, high, _) if low > high => low,
            Span::Hill(low, high, flat) => Count::hill(r, low, high, flat),
            Span::Low(low, high, inner) | Span::VeryLow(low, high, inner) if high - low - inner < 0 => low,
            Span::Low(low, high, inner) => {
                let limit = r.next_int_bounded(high - low - inner + 1);
                r.next_int_bounded(limit + inner) + low
            }
            Span::VeryLow(low, high, inner) => {
                let top = within(r, low + inner, high);
                let top = within(r, low, top - 1);
                within(r, low, top - 1 + inner)
            }
        }
    }
}

pub enum Rule {
    Count(Count),
    Offset(Count, Count, Count),
    Filter(Test),
    Chance(f32),
    /// Anywhere in the chunk.
    Square,
    Height(Span),
    Top(Map),
    Biome,
    Shallow(i32),
    Relative(Map, i64, i64),
    NoiseCount { ratio: f64, factor: f64, offset: f64 },
    NoiseSteps { level: f64, below: i32, above: i32 },
    Scan { way: Dir, target: Test, through: Test, steps: i32 },
    OneOf(Vec<Rule>),
    Cuboid { wide: Count, high: Count, edges: bool, inside: bool },
    /// On every floor, from the top down.
    EveryLayer(Count),
    /// At these places, if they are in the chunk.
    Fixed(Vec<BlockPos>),
    /// A rule nobody knows lets nothing through.
    Unknown,
}

impl Rule {
    pub fn read(j: &Json, world: Dimension) -> Rule {
        let double = |k: &str| j[k].as_f64().unwrap_or(0.0);
        match name(&j["type"]) {
            "count" => Rule::Count(Count::read(&j["count"])),
            "offset" => Rule::Offset(Count::read(&j["x"]), Count::read(&j["y"]), Count::read(&j["z"])),
            "block_predicate_filter" => Rule::Filter(Test::read(&j["predicate"])),
            "rarity_filter" => Rule::Chance(1.0 / int(j, "chance", 1) as f32),
            "random_chance" => Rule::Chance(num(j, "chance", 1.0)),
            "in_square" => Rule::Square,
            "height_range" => Rule::Height(Span::read(&j["height"], world)),
            "heightmap" => Rule::Top(Map::read(&j["heightmap"])),
            "biome" => Rule::Biome,
            "surface_water_depth_filter" => Rule::Shallow(int(j, "max_water_depth", 0)),
            "surface_relative_threshold_filter" => Rule::Relative(
                Map::read(&j["heightmap"]),
                int(j, "min_inclusive", i32::MIN) as i64,
                int(j, "max_inclusive", i32::MAX) as i64,
            ),
            "noise_based_count" => {
                Rule::NoiseCount { ratio: double("noise_to_count_ratio"), factor: double("noise_factor"), offset: double("noise_offset") }
            }
            "noise_threshold_count" => Rule::NoiseSteps { level: double("noise_level"), below: int(j, "below_noise", 0), above: int(j, "above_noise", 0) },
            "environment_scan" => Rule::Scan {
                way: super::provider::direction(&j["direction_of_search"]),
                target: Test::read(&j["target_condition"]),
                through: if j["allowed_search_condition"].is_null() { Test::Always } else { Test::read(&j["allowed_search_condition"]) },
                steps: int(j, "max_steps", 1),
            },
            "randomly_selected" => Rule::OneOf(list(&j["placements"]).map(|j| Rule::read(j, world)).collect()),
            "cuboid" => Rule::Cuboid {
                wide: Count::read(&j["xz_size"]),
                high: Count::read(&j["y_size"]),
                edges: j["include_edges"] != false,
                inside: j["include_interior"] != false,
            },
            "count_on_every_layer" => Rule::EveryLayer(Count::read(&j["count"])),
            "fixed_placement" => {
                let at = |p: &Json| BlockPos::new(p[0].as_i64().unwrap_or(0) as i32, p[1].as_i64().unwrap_or(0) as i32, p[2].as_i64().unwrap_or(0) as i32);
                Rule::Fixed(list(&j["positions"]).map(at).collect())
            }
            _ => Rule::Unknown,
        }
    }
}

impl Placed {
    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        self.step(w, r, p, 0)
    }

    fn step(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos, i: usize) -> bool {
        match self.rules.get(i) {
            None => self.what.place(w, r, p),
            Some(rule) => self.apply(rule, w, r, p, i + 1),
        }
    }

    fn apply(&self, rule: &Rule, w: &mut World, r: &mut impl RandomSource, p: BlockPos, next: usize) -> bool {
        let q = match rule {
            Rule::Count(n) => return self.repeat(n.pick(r), w, r, p, next),
            Rule::NoiseCount { ratio, factor, offset } => {
                let n = INFO.get(p.x as f64 / factor, p.z as f64 / factor) as f64;
                return self.repeat(((n + offset) * ratio).ceil() as i32, w, r, p, next);
            }
            Rule::NoiseSteps { level, below, above } => {
                let n = INFO.get(p.x as f64 / 200.0, p.z as f64 / 200.0) as f64;
                return self.repeat(if n < *level { *below } else { *above }, w, r, p, next);
            }
            Rule::Cuboid { wide, high, edges, inside } => {
                let (h, a, b) = (high.pick(r), wide.pick(r), wide.pick(r));
                let mut any = false;
                for x in 0..a {
                    for y in 0..h {
                        for z in 0..b {
                            let borders = [x == 0 || x == a - 1, y == 0 || y == h - 1, z == 0 || z == b - 1].iter().filter(|e| **e).count();
                            if (*edges || borders < 2) && (*inside || borders > 0) {
                                any |= self.step(w, r, p.add(x, y, z), next);
                            }
                        }
                    }
                }
                return any;
            }
            Rule::EveryLayer(n) => {
                // All places are chosen before anything is built.
                let mut all = Vec::new();
                for layer in 0.. {
                    let (before, mut i) = (all.len(), 0);
                    while i < n.pick(r) {
                        let x = p.x + r.next_int_bounded(16);
                        let z = p.z + r.next_int_bounded(16);
                        all.extend(floor(w, x, z, layer).map(|y| BlockPos::new(x, y, z)));
                        i += 1;
                    }
                    if all.len() == before {
                        break;
                    }
                }
                return all.into_iter().fold(false, |any, q| self.step(w, r, q, next) | any);
            }
            Rule::Fixed(all) => {
                let here = all.iter().filter(|q| q.chunk() == p.chunk());
                return here.fold(false, |any, q| self.step(w, r, *q, next) | any);
            }
            Rule::OneOf(rules) => {
                let i = r.next_int_bounded(rules.len() as i32) as usize;
                return self.apply(&rules[i], w, r, p, next);
            }
            Rule::Offset(x, y, z) => {
                let (x, y, z) = (x.pick(r), y.pick(r), z.pick(r));
                Some(p.add(x, y, z))
            }
            Rule::Filter(t) => t.holds(w, p).then_some(p),
            Rule::Chance(n) => (r.next_float() < *n).then_some(p),
            Rule::Square => {
                let x = r.next_int_bounded(16);
                Some(p.add(x, 0, r.next_int_bounded(16)))
            }
            Rule::Height(s) => Some(BlockPos::new(p.x, s.pick(r), p.z)),
            Rule::Top(m) => Some(m.at(w, p)).filter(|y| *y > w.low()).map(|y| BlockPos::new(p.x, y, p.z)),
            Rule::Biome => w.making.as_ref().is_none_or(|m| has_biome(&m.biomes, w.biome(p))).then_some(p),
            Rule::Shallow(most) => (w.height(Height::WorldSurface, p) - w.height(Height::OceanFloor, p) <= *most).then_some(p),
            Rule::Relative(m, low, high) => {
                let top = m.at(w, p) as i64;
                (top + low..=top + high).contains(&(p.y as i64)).then_some(p)
            }
            Rule::Scan { way, target, through, steps } => scan(w, p, *way, target, through, *steps),
            Rule::Unknown => None,
        };
        q.is_some_and(|q| self.step(w, r, q, next))
    }

    fn repeat(&self, n: i32, w: &mut World, r: &mut impl RandomSource, p: BlockPos, next: usize) -> bool {
        (0..n).fold(false, |any, _| self.step(w, r, p, next) | any)
    }
}

/// The free place above one of the floors of a column, counted from the top.
fn floor(w: &World, x: i32, z: i32, mut layer: i32) -> Option<i32> {
    let empty = |s: State| s.is_air() || s.is(block::WATER) || s.is(block::LAVA);
    let c = w.chunk(BlockPos::new(x, 0, z))?;
    let (lx, lz) = (x as usize & 15, z as usize & 15);
    let mut y = c.height(Height::MotionBlocking, lx, lz);
    let mut above = empty(c.get(lx, y, lz));
    while y > w.low() {
        let s = c.get(lx, y - 1, lz);
        let here = empty(s);
        if above && !here && !s.is(block::BEDROCK) {
            if layer == 0 {
                return Some(y);
            }
            layer -= 1;
        }
        above = here;
        y -= 1;
    }
    None
}

fn scan(w: &World, mut p: BlockPos, way: Dir, target: &Test, through: &Test, steps: i32) -> Option<BlockPos> {
    if !through.holds(w, p) {
        return None;
    }
    for _ in 0..steps {
        if target.holds(w, p) {
            return Some(p);
        }
        p = p.rel(way);
        if !w.inside(p.y) {
            return None;
        }
        if !through.holds(w, p) {
            break;
        }
    }
    target.holds(w, p).then_some(p)
}
