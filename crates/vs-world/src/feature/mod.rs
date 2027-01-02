//! Trees, giant mushrooms, plant patches: things the game's data describes and grows into the world.
//!
//! The descriptions are read once at start into plain enums, so growing something does no lookups by name.

pub mod cave;
pub(crate) mod end;
mod land;
mod nether;
mod place;
pub mod provider;
pub mod sculk;
mod sea;
mod small;
pub mod spread;
pub mod template;
mod tree;

use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
pub use provider::{Count, Provider, Test, Weighted, block_set, state as state_from};
pub use tree::shuffle;
use rustc_hash::FxHashMap;
use serde_json::Value as Json;
use std::path::Path;
use std::sync::OnceLock;
use vs_data::ids::{BlockTag as T, Kind, Prop, block, val};
use vs_data::{DataError, Dimension, State, data};
use vs_math::random::{LegacyRandom, RandomSource};

/// Neighbours and clients hear of it, but shapes are only fitted at the end.
const GROW: u32 = 19;

pub enum Feature {
    Tree(Box<tree::Tree>),
    Mushroom(small::Mushroom),
    Block { what: Provider, tick: bool },
    Patch(Box<small::Patch>),
    Fungus(Box<small::Fungus>),
    Column(small::Column),
    /// The first that its chance picks, or the last one.
    Chances(Vec<(f32, Placed)>, Box<Placed>),
    Pick(Weighted<Placed>),
    All(Vec<Placed>),
    /// Stops at the first that finds no place.
    Chain(Vec<Placed>),
    Either(Box<[Placed; 2]>),
    Ore(land::Ore),
    Disk(land::Disk),
    Blob { what: State, ground: Test },
    Spike { what: State, ground: Test, through: Test },
    Iceberg(State),
    BlueIce,
    Lake(Box<land::Lake>),
    Spring(Box<land::Spring>),
    Bamboo(f32),
    Fallen(Box<tree::Fallen>),
    Freeze,
    CoralTree(Box<Placed>),
    CoralClaw(Box<Placed>),
    Magma { reach: i32, wide: i32, chance: f32 },
    Vines,
    Pile(Box<Provider>),
    Growth(Box<cave::Growth>),
    Geode(Box<cave::Geode>),
    Dungeon,
    Dripstone(Box<cave::Dripstone>),
    Crevasse(Box<cave::Crevasse>),
    Drips(Box<cave::Drips>),
    Drip(Box<cave::Drip>),
    Roots(Box<cave::Roots>),
    Sculk(sculk::Patch),
    Template(Box<template::Set>),
    Fossil(Box<template::Fossil>),
    Spread(Box<nether::Spread>),
    /// Single ores with nothing but stone around them.
    Scattered(land::Ore),
    Delta(Box<nether::Delta>),
    Blobs { from: u16, to: State, radius: Count },
    Pillar(Box<nether::Pillar>),
    Patchy(Box<nether::Patchy>),
    Columns(Box<nether::Columns>),
    EndSpikes,
    EndPlatform,
    Gateway(Option<BlockPos>, bool),
    Chorus,
    EndIsland,
    Nothing,
    /// Not implemented: nothing grows.
    Unknown(String),
}

/// A feature with rules about where around the given place it goes.
pub struct Placed {
    rules: Vec<place::Rule>,
    what: Feature,
}

pub struct Files {
    dir: std::path::PathBuf,
    pub dimension: Dimension,
    structures: std::path::PathBuf,
}

impl Files {
    pub fn new(root: &Path) -> Self {
        Self::of(root, Dimension::Overworld)
    }

    /// Heights in some descriptions depend on the world.
    pub fn of(root: &Path, dimension: Dimension) -> Self {
        Self { dimension, dir: root.join("datagen/generated/data/minecraft/worldgen"), structures: root.join("source/data/minecraft/structure") }
    }

    pub fn read(&self, kind: &str, name: &str) -> Result<Json, DataError> {
        let name = name.trim_start_matches("minecraft:");
        vs_data::read_json(&self.dir.join(kind).join(format!("{name}.json")))
    }

    /// The names of everything of one kind, in alphabetical order.
    pub fn names(&self, kind: &str) -> Result<Vec<String>, DataError> {
        fn walk(dir: &Path, before: &str, out: &mut Vec<String>) -> std::io::Result<()> {
            for (path, folder) in vs_data::files::list(dir)? {
                let name = format!("{before}{}", path.file_name().unwrap_or_default().to_string_lossy());
                if folder {
                    walk(&path, &format!("{name}/"), out)?;
                } else if let Some(n) = name.strip_suffix(".json") {
                    out.push(n.to_owned());
                }
            }
            Ok(())
        }
        let mut out = Vec::new();
        let dir = self.dir.join(kind);
        walk(&dir, "", &mut out).map_err(|e| DataError::Invalid(format!("{}: {e}", dir.display())))?;
        out.sort();
        Ok(out)
    }

    /// Entries are either written out in place or refer to a file.
    fn open(&self, kind: &str, j: &Json) -> Result<Json, DataError> {
        match j {
            Json::String(name) => self.read(kind, name),
            _ => Ok(j.clone()),
        }
    }

    pub fn feature(&self, j: &Json) -> Result<Feature, DataError> {
        let j = &self.open("feature", j)?;
        let placed = |j: &Json| self.placed(j);
        Ok(match name(&j["type"]) {
            "tree" => Feature::Tree(Box::new(tree::Tree::read(self, j)?)),
            k @ ("huge_red_mushroom" | "huge_brown_mushroom") => Feature::Mushroom(small::Mushroom::read(self, j, k == "huge_red_mushroom")?),
            "simple_block" => Feature::Block { what: self.provider(&j["to_place"])?, tick: j["schedule_tick"] == true },
            "vegetation_patch" => Feature::Patch(Box::new(small::Patch::read(self, j)?)),
            "huge_fungus" => Feature::Fungus(Box::new(small::Fungus::read(self, j))),
            "block_column" => Feature::Column(small::Column::read(self, j)?),
            "random_selector" => {
                let list = list(&j["features"]).map(|f| Ok((f["chance"].as_f64().unwrap_or(0.0) as f32, placed(&f["feature"])?)));
                Feature::Chances(list.collect::<Result<_, DataError>>()?, Box::new(placed(&j["default"])?))
            }
            "weighted_random_selector" => {
                let list = list(&j["features"]).map(|f| Ok((placed(&f["data"])?, f["weight"].as_i64().unwrap_or(1) as i32)));
                Feature::Pick(Weighted::new(list.collect::<Result<_, DataError>>()?))
            }
            "simple_random_selector" => {
                let list = list(&j["features"]).map(|f| Ok((placed(f)?, 1)));
                Feature::Pick(Weighted::new(list.collect::<Result<_, DataError>>()?))
            }
            "overlay" => Feature::All(list(&j["features"]).map(placed).collect::<Result<_, _>>()?),
            "sequence" => Feature::Chain(list(&j["features"]).map(placed).collect::<Result<_, _>>()?),
            "random_boolean_selector" => Feature::Either(Box::new([placed(&j["feature_false"])?, placed(&j["feature_true"])?])),
            "waterlogged_vegetation_patch" => Feature::Patch(Box::new(small::Patch::read(self, j)?)),
            "ore" => Feature::Ore(land::Ore::read(j)),
            "disk" => Feature::Disk(land::Disk::read(self, j)?),
            "block_blob" => Feature::Blob { what: provider::state(&j["state"]), ground: Test::read(&j["can_place_on"]) },
            "spike" => Feature::Spike { what: provider::state(&j["state"]), ground: Test::read(&j["can_place_on"]), through: Test::read(&j["can_replace"]) },
            "iceberg" => Feature::Iceberg(provider::state(&j["state"])),
            "blue_ice" => Feature::BlueIce,
            "lake" => Feature::Lake(Box::new(land::Lake::read(self, j)?)),
            "spring_feature" => Feature::Spring(Box::new(land::Spring::read(j))),
            "bamboo" => Feature::Bamboo(num(j, "probability", 0.0)),
            "fallen_tree" => Feature::Fallen(Box::new(tree::Fallen::read(self, j)?)),
            "freeze_top_layer" => Feature::Freeze,
            "coral_tree" => Feature::CoralTree(Box::new(placed(&j["feature"])?)),
            "coral_claw" => Feature::CoralClaw(Box::new(placed(&j["feature"])?)),
            "underwater_magma" => Feature::Magma {
                reach: int(j, "floor_search_range", 0),
                wide: int(j, "placement_radius_around_floor", 0),
                chance: num(j, "placement_probability_per_valid_position", 0.0),
            },
            "vines" => Feature::Vines,
            "block_pile" => Feature::Pile(Box::new(self.provider(&j["state_provider"])?)),
            "multiface_growth" => Feature::Growth(Box::new(cave::Growth::read(j))),
            "geode" => Feature::Geode(Box::new(cave::Geode::read(self, j)?)),
            "monster_room" => Feature::Dungeon,
            "large_speleothem" => Feature::Dripstone(Box::new(cave::Dripstone::read(j))),
            "crevasse" => Feature::Crevasse(Box::new(cave::Crevasse::read(self, j)?)),
            "speleothem_cluster" => Feature::Drips(Box::new(cave::Drips::read(j))),
            "speleothem" => Feature::Drip(Box::new(cave::Drip::read(j))),
            "root_system" => Feature::Roots(Box::new(cave::Roots::read(self, j)?)),
            "sculk_patch" => Feature::Sculk(sculk::Patch::read(j)),
            "template" => Feature::Template(Box::new(template::Set::read(self, j)?)),
            "fossil" => Feature::Fossil(Box::new(template::Fossil::read(self, j)?)),
            "random_neighbor_spread" => Feature::Spread(Box::new(nether::Spread::read(self, j)?)),
            "scattered_ore" => Feature::Scattered(land::Ore::read(j)),
            "delta_feature" => Feature::Delta(Box::new(nether::Delta::read(j))),
            "netherrack_replace_blobs" => Feature::Blobs { from: provider::state(&j["target"]).block(), to: provider::state(&j["state"]), radius: Count::read(&j["radius"]) },
            "single_block_pillar" => Feature::Pillar(Box::new(nether::Pillar::read(self, j)?)),
            "projected_random_patchy_square" => Feature::Patchy(Box::new(nether::Patchy::read(self, j)?)),
            "stepped_column_cluster" => Feature::Columns(Box::new(nether::Columns::read(self, j)?)),
            "end_spike" => Feature::EndSpikes,
            "end_platform" => Feature::EndPlatform,
            "end_gateway" => {
                let exit = j["exit"].as_array().map(|p| p.iter().map(|v| v.as_i64().unwrap_or(0) as i32).collect::<Vec<_>>());
                Feature::Gateway(exit.map(|p| BlockPos::new(p[0], p[1], p[2])), j["exact"] == true)
            }
            "chorus_plant" => Feature::Chorus,
            "end_island" => Feature::EndIsland,
            "no_op" => Feature::Nothing,
            k => Feature::Unknown(k.to_owned()),
        })
    }

    pub fn placed(&self, j: &Json) -> Result<Placed, DataError> {
        let j = &self.open("placed_feature", j)?;
        let rules = list(&j["placement"]).map(|j| place::Rule::read(j, self.dimension));
        Ok(Placed { rules: rules.collect(), what: self.feature(&j["feature"])? })
    }
}

/// A value without the game's own prefix.
pub(crate) fn name(j: &Json) -> &str {
    j.as_str().unwrap_or_default().trim_start_matches("minecraft:")
}

pub(crate) fn int(j: &Json, k: &str, or: i32) -> i32 {
    j[k].as_i64().map_or(or, |v| v as i32)
}

pub(crate) fn num(j: &Json, k: &str, or: f32) -> f32 {
    j[k].as_f64().map_or(or, |v| v as f32)
}

/// The game writes lists of one element without brackets.
pub(crate) fn list(j: &Json) -> impl Iterator<Item = &Json> {
    let many = j.as_array();
    many.into_iter().flatten().chain((many.is_none() && !j.is_null()).then_some(j))
}

impl Placed {
    pub(crate) fn missing(&self, out: &mut std::collections::BTreeSet<String>) {
        self.what.missing(out);
    }
}

impl Feature {
    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        match self {
            Feature::Tree(t) => t.grow(w, r, p),
            Feature::Mushroom(m) => m.grow(w, r, p),
            Feature::Block { what, tick } => small::block(w, r, p, what, *tick),
            Feature::Patch(f) => f.grow(w, r, p),
            Feature::Fungus(f) => f.grow(w, r, p),
            Feature::Column(c) => c.grow(w, r, p),
            Feature::Chances(list, rest) => {
                let picked = list.iter().find(|(chance, _)| r.next_float() < *chance);
                picked.map_or(&**rest, |(_, f)| f).place(w, r, p)
            }
            Feature::Pick(list) => list.pick(r).is_some_and(|f| f.place(w, r, p)),
            Feature::All(list) => list.iter().fold(false, |any, f| f.place(w, r, p) | any),
            Feature::Chain(list) => list.iter().all(|f| f.place(w, r, p)),
            Feature::Either(two) => two[r.next_bool() as usize].place(w, r, p),
            Feature::Ore(o) => o.place(w, r, p),
            Feature::Disk(d) => d.place(w, r, p),
            Feature::Blob { what, ground } => land::blob(w, r, p, *what, ground),
            Feature::Spike { what, ground, through } => land::spike(w, r, p, *what, ground, through),
            Feature::Iceberg(s) => sea::iceberg(w, r, p, *s),
            Feature::BlueIce => sea::blue_ice(w, r, p),
            Feature::Lake(l) => l.place(w, r, p),
            Feature::Spring(s) => s.place(w, p),
            Feature::Bamboo(podzol) => land::bamboo(w, r, p, *podzol),
            Feature::Fallen(t) => t.place(w, r, p),
            Feature::Freeze => land::freeze(w, p),
            Feature::CoralTree(f) => sea::coral_tree(w, r, p, f),
            Feature::CoralClaw(f) => sea::coral_claw(w, r, p, f),
            Feature::Magma { reach, wide, chance } => sea::magma(w, r, p, *reach, *wide, *chance),
            Feature::Vines => land::vines(w, p),
            Feature::Pile(what) => land::pile(w, r, p, what),
            Feature::Growth(g) => g.place(w, r, p),
            Feature::Geode(g) => g.place(w, r, p),
            Feature::Dungeon => cave::dungeon(w, r, p),
            Feature::Dripstone(d) => d.place(w, r, p),
            Feature::Crevasse(c) => c.place(w, r, p),
            Feature::Drips(d) => d.place(w, r, p),
            Feature::Drip(d) => d.place(w, r, p),
            Feature::Roots(f) => f.place(w, r, p),
            Feature::Sculk(s) => s.place(w, r, p),
            Feature::Template(t) => t.place(w, r, p),
            Feature::Fossil(f) => f.place(w, r, p),
            Feature::Spread(f) => f.place(w, r, p),
            Feature::Scattered(o) => o.scatter(w, r, p),
            Feature::Delta(d) => d.place(w, r, p),
            Feature::Blobs { from, to, radius } => nether::blobs(w, r, p, *from, *to, radius),
            Feature::Pillar(f) => f.place(w, r, p),
            Feature::Patchy(f) => f.place(w, r, p),
            Feature::Columns(f) => f.place(w, r, p),
            Feature::EndSpikes => end::spikes(w, r, p),
            Feature::EndPlatform => end::platform(w, p),
            Feature::Gateway(exit, exact) => end::gateway(w, p, *exit, *exact),
            Feature::Chorus => end::chorus(w, r, p),
            Feature::EndIsland => end::island(w, r, p),
            Feature::Nothing => true,
            Feature::Unknown(_) => false,
        }
    }

    /// Collects the kinds that have no code.
    fn missing(&self, out: &mut std::collections::BTreeSet<String>) {
        match self {
            Feature::Unknown(k) => _ = out.insert(k.clone()),
            Feature::All(l) | Feature::Chain(l) => l.iter().for_each(|f| f.missing(out)),
            Feature::Chances(l, rest) => l.iter().map(|f| &f.1).chain([&**rest]).for_each(|f| f.missing(out)),
            Feature::Pick(l) => l.iter().for_each(|f| f.missing(out)),
            Feature::Either(two) => two.iter().for_each(|f| f.missing(out)),
            _ => {}
        }
    }

    /// Height of the shortest trunk.
    fn low(&self) -> i32 {
        if let Feature::Tree(t) = self { t.low() } else { 0 }
    }
}

/// Lets something draw from the world's own random numbers while it changes the world.
pub fn with_world_random<R>(w: &mut World, f: impl FnOnce(&mut World, &mut LegacyRandom) -> R) -> R {
    let mut r = std::mem::replace(&mut w.rng, LegacyRandom::new(0));
    let out = f(w, &mut r);
    w.rng = r;
    out
}

// ---- things that grow from a block ----

/// What a sapling becomes.
struct Grower {
    trees: Weighted<Feature>,
    /// Needs four saplings in a square.
    mega: Weighted<Feature>,
    /// Used when flowers are near, so that bees come.
    flowers: Weighted<Feature>,
    /// Room needed above for bone meal to work.
    low: i32,
}

struct All {
    /// By sapling block.
    growers: FxHashMap<u16, Grower>,
    /// By name, for the few that blocks refer to.
    others: FxHashMap<&'static str, Feature>,
    /// What bone meal grows next to grass, by biome.
    meadow: Vec<Vec<Feature>>,
    root: std::path::PathBuf,
    names: Vec<String>,
}

static ALL: OnceLock<All> = OnceLock::new();

type Names = &'static [(&'static str, i32)];
const GROWERS: [(&str, Names, Names, Names); 11] = [
    ("oak_sapling", &[("oak", 9), ("fancy_oak", 1)], &[], &[("oak_bees_005", 9), ("fancy_oak_bees_005", 1)]),
    ("spruce_sapling", &[("spruce", 1)], &[("mega_spruce", 1), ("mega_pine", 1)], &[]),
    ("mangrove_propagule", &[("mangrove", 15), ("tall_mangrove", 85)], &[], &[]),
    ("azalea", &[("azalea_tree", 1)], &[], &[]),
    ("birch_sapling", &[("birch", 1)], &[], &[("birch_bees_005", 1)]),
    ("jungle_sapling", &[("jungle_tree_no_vine", 1)], &[("mega_jungle_tree", 1)], &[]),
    ("acacia_sapling", &[("acacia", 1)], &[], &[]),
    ("cherry_sapling", &[("cherry", 1)], &[], &[("cherry_bees_005", 1)]),
    ("dark_oak_sapling", &[], &[("dark_oak", 1)], &[]),
    ("pale_oak_sapling", &[], &[("pale_oak_bonemeal", 1)], &[]),
    ("poplar_sapling", &[("red_poplar", 1), ("orange_poplar", 1), ("yellow_poplar", 1)], &[], &[]),
];

const OTHERS: [&str; 9] = [
    "huge_red_mushroom", "huge_brown_mushroom", "moss_patch_bonemeal", "pale_moss_patch_bonemeal", "pale_moss_patch", "crimson_fungus_planted",
    "warped_fungus_planted", "nylium_bonemeal", "grass",
];

pub fn load(root: &Path) -> Result<(), DataError> {
    if ALL.get().is_some() {
        return Ok(());
    }
    let files = Files::new(root);
    let some = |names: Names| -> Result<Weighted<Feature>, DataError> {
        let list = names.iter().map(|(n, weight)| Ok((files.feature(&Json::from(*n))?, *weight)));
        Ok(Weighted::new(list.collect::<Result<_, DataError>>()?))
    };
    let mut growers = FxHashMap::default();
    for (sapling, trees, mega, flowers) in GROWERS {
        let trees = some(trees)?;
        let low = trees.first().map_or(0, Feature::low);
        let Some(b) = data().block_id(sapling) else { continue };
        growers.insert(b, Grower { trees, mega: some(mega)?, flowers: some(flowers)?, low });
        if b == block::AZALEA {
            growers.insert(block::FLOWERING_AZALEA, Grower { trees: some(&[("azalea_tree", 1)])?, mega: some(&[])?, flowers: some(&[])?, low });
        }
    }
    let mut others = FxHashMap::default();
    for n in OTHERS {
        others.insert(n, files.feature(&Json::from(n))?);
    }
    let mut meadow = Vec::new();
    for biome in data().entries("worldgen/biome") {
        let j = files.read("biome", biome)?;
        meadow.push(files.bone_meal(&j)?);
    }
    _ = ALL.set(All { growers, others, meadow, root: root.to_owned(), names: files.names("feature")? });
    Ok(())
}

impl Files {
    /// The flower features of a biome.
    fn bone_meal(&self, biome: &Json) -> Result<Vec<Feature>, DataError> {
        let mut out = Vec::new();
        let tagged = self.read("../tags/worldgen/feature", "can_spawn_from_bone_meal")?;
        for f in list(&biome["features"]).flat_map(list) {
            let placed = self.open("placed_feature", f)?;
            self.flowers(&tagged, &placed["feature"], &mut out)?;
        }
        Ok(out)
    }

    fn flowers(&self, tagged: &Json, f: &Json, out: &mut Vec<Feature>) -> Result<(), DataError> {
        if f.is_string() && list(&tagged["values"]).any(|t| name(t) == name(f)) {
            out.push(self.feature(f)?);
        }
        let j = self.open("feature", f)?;
        for part in list(&j["features"]).chain(list(&j["default"])) {
            // Choices wrap the feature together with its chance or weight.
            let part = if !part["chance"].is_null() {
                &part["feature"]
            } else if !part["weight"].is_null() {
                &part["data"]
            } else {
                part
            };
            let placed = self.open("placed_feature", part)?;
            self.flowers(tagged, &placed["feature"], out)?;
        }
        Ok(())
    }
}

fn all() -> &'static All {
    ALL.get().expect("feature::load runs at start")
}

pub fn named(n: &str) -> Option<&'static Feature> {
    all().others.get(n)
}

/// The names of all features there are.
pub fn all_named() -> &'static [String] {
    &all().names
}

/// Any feature, read when somebody asks for it.
pub fn read(name: &str, d: Dimension) -> Option<Feature> {
    all().names.iter().any(|n| n == name).then(|| Files::of(&all().root, d).feature(&Json::from(name)).ok()).flatten()
}

pub fn flowers_of(biome: u8) -> &'static [Feature] {
    all().meadow.get(biome as usize).map_or(&[], |v| v)
}

fn flowers_near(w: &World, p: BlockPos) -> bool {
    cube(p, 2, 1).any(|q| w.get(q).tag(T::Flowers))
}

/// Positions around `p` in the order the game walks through a box.
pub fn cube(p: BlockPos, wide: i32, high: i32) -> impl Iterator<Item = BlockPos> {
    (-wide..=wide).flat_map(move |z| (-high..=high).flat_map(move |y| (-wide..=wide).map(move |x| p.add(x, y, z))))
}

/// The corner of a square of four equal saplings that includes `p`.
fn square(w: &World, s: State, p: BlockPos) -> Option<BlockPos> {
    const CORNERS: [(i32, i32); 4] = [(0, 0), (0, -1), (-1, 0), (-1, -1)];
    let of = |c: BlockPos| [c, c.add(1, 0, 0), c.add(0, 0, 1), c.add(1, 0, 1)];
    CORNERS.iter().map(|(x, z)| p.add(*x, 0, *z)).find(|c| of(*c).iter().all(|q| w.get(*q).is(s.block())))
}

/// Room for the tree this sapling may become.
pub fn may_grow(w: &mut World, s: State, p: BlockPos) -> bool {
    let Some(g) = all().growers.get(&s.block()) else { return false };
    let bees = flowers_near(w, p) && !g.flowers.is_empty();
    let small = if bees { &g.flowers } else { &g.trees }.pick(&mut w.rng).is_some();
    let mega = g.mega.pick(&mut w.rng).is_some();
    if !small && mega && square(w, s, p).is_none() {
        return false;
    }
    p.y + g.low < w.high()
}

pub fn low(b: u16) -> i32 {
    all().growers.get(&b).map_or(0, |g| g.low)
}

/// Turns a sapling into a tree if there is room.
pub fn grow_tree(w: &mut World, s: State, p: BlockPos) -> bool {
    let Some(g) = all().growers.get(&s.block()) else { return false };
    with_world_random(w, |w, r| {
        let clear = |w: &mut World, q: BlockPos| {
            let empty = crate::update::FluidBlock::fluid_block(w.get(q));
            w.set(q, empty, 818);
        };
        if let Some(tree) = g.mega.pick(r)
            && let Some(c) = square(w, s, p)
        {
            let four = [c, c.add(1, 0, 0), c.add(0, 0, 1), c.add(1, 0, 1)];
            let old = four.map(|q| w.get(q));
            four.iter().for_each(|q| clear(w, *q));
            if tree.place(w, r, c) {
                return true;
            }
            for (q, s) in four.iter().zip(old) {
                w.set(*q, s, 260);
            }
            return false;
        }
        let bees = flowers_near(w, p) && !g.flowers.is_empty();
        let Some(tree) = if bees { &g.flowers } else { &g.trees }.pick(r) else { return false };
        clear(w, p);
        if tree.place(w, r, p) {
            return true;
        }
        w.set(p, s, 260);
        false
    })
}

/// Turns a small mushroom into a giant one.
pub fn grow_mushroom(w: &mut World, s: State, p: BlockPos) -> bool {
    let Some(f) = named(if s.is(block::RED_MUSHROOM) { "huge_red_mushroom" } else { "huge_brown_mushroom" }) else { return false };
    w.remove(p, false);
    if with_world_random(w, |w, r| f.place(w, r, p)) {
        return true;
    }
    w.set_all(p, s);
    false
}

/// Both halves of a tall plant.
pub fn place_double(w: &mut World, s: State, p: BlockPos, flags: u32) {
    let wet = |w: &World, s: State, p: BlockPos| match s.get(Prop::Waterlogged) {
        Some(_) => s.with_bool(Prop::Waterlogged, w.get(p).is_water()),
        None => s,
    };
    let up = p.rel(Dir::Up);
    let low = wet(w, s.with(Prop::Half, val::LOWER), p);
    w.set(p, low, flags);
    let high = wet(w, s.with(Prop::Half, val::UPPER), up);
    w.set(up, high, flags);
}

fn is_double(s: State) -> bool {
    s.block_info().extends("DoublePlantBlock") || s.kind() == Kind::DoublePlantBlock
}
