//! Structures from files: small ones that decorate the land, and the parts of large ones.

use super::provider::{block_set, state};
use super::{Count, Files, Weighted, int, list, name, num, shuffle};
use crate::block_entity::read_state;
use crate::blocks::{self, full_collision};
use crate::pos::{BlockPos, Dir, MAX_Y, MIN_Y, PosExt};
use crate::save;
use crate::update::flag;
use crate::world::World;
use rustc_hash::FxHashMap;
use serde_json::Value as Json;
use std::sync::{Arc, LazyLock, Mutex};
use vs_data::ids::{BlockTag as T, Kind, Prop, block, val};
use vs_data::{DataError, State, data, default_state};
use vs_math::mth::position_seed;
use vs_math::random::{LegacyRandom, RandomSource};
use vs_net::nbt::{Compound, Nbt};

// ---- conditions on single blocks ----

/// `RuleTest`: whether a block may be replaced.
pub enum Match {
    Any,
    Blocks(Vec<bool>),
    State(State),
    /// Only now and then.
    Chance(Box<Match>, f32),
    Not(Box<Match>),
    All(Vec<Match>),
    OneOf(Vec<Match>),
    Height(i32, i32),
    None,
}

impl Match {
    pub fn read(j: &Json) -> Self {
        let many = |k: &str| list(&j[k]).map(Match::read).collect();
        let chance = |m: Match| Match::Chance(Box::new(m), num(j, "probability", 0.0));
        match name(&j["predicate_type"]) {
            "always_true" => Match::Any,
            "block_match" => Match::Blocks(block_set(&j["block"])),
            "tag_match" => Match::Blocks(block_set(&Json::from(format!("#{}", j["tag"].as_str().unwrap_or_default())))),
            "blockstate_match" => Match::State(state(&j["block_state"])),
            "random_block_match" => chance(Match::Blocks(block_set(&j["block"]))),
            "random_blockstate_match" => chance(Match::State(state(&j["block_state"]))),
            "not" => Match::Not(Box::new(Match::read(if j["predicate"].is_null() { &j["rule"] } else { &j["predicate"] }))),
            "all_of" => Match::All(many(if j["predicates"].is_null() { "rules" } else { "predicates" })),
            "any_of" => Match::OneOf(many(if j["predicates"].is_null() { "rules" } else { "predicates" })),
            "height_match" => Match::Height(int(j, "min_inclusive", i32::MIN), int(j, "max_inclusive", i32::MAX)),
            _ => Match::None,
        }
    }

    pub fn fits(&self, s: State, y: i32, r: &mut impl RandomSource) -> bool {
        match self {
            Match::Any => true,
            Match::Blocks(set) => set[s.block() as usize],
            Match::State(t) => s == *t,
            Match::Chance(m, n) => m.fits(s, y, r) && r.next_float() < *n,
            Match::Not(m) => !m.fits(s, y, r),
            Match::All(l) => l.iter().all(|m| m.fits(s, y, r)),
            Match::OneOf(l) => l.iter().any(|m| m.fits(s, y, r)),
            Match::Height(low, high) => (*low..=*high).contains(&y),
            Match::None => false,
        }
    }
}

// ---- changes on the way into the world ----

pub enum Extra {
    Keep,
    Clear,
    Loot(String),
}

pub struct Swap {
    from: Match,
    onto: Match,
    /// Chance by the distance from the start along an axis: chances, distances, axis.
    far: Option<([f32; 2], [i32; 2], usize)>,
    to: State,
    extra: Extra,
}

/// `StructureProcessor`.
pub enum Change {
    /// Leaves out blocks at random.
    Rot(Option<Vec<bool>>, f32),
    /// Does not replace these.
    Spare(Vec<bool>),
    Skip(Vec<bool>),
    Swap(Vec<Swap>),
    /// Puts what they stand for in the place of jigsaw blocks.
    Joints,
    /// Lets columns follow the ground (or the sea floor), at some distance from it.
    Fall(bool, i32),
    /// Changes only so many blocks of the whole template.
    Few(Box<Change>, Count),
    /// Cracks and mosses stone bricks.
    Age(f32),
    /// Lava stays where a block would not fill its place.
    Sink,
    /// Blackstone in the place of stone.
    Blacken,
}

impl Files {
    /// A list of processors, by name or in place.
    pub fn changes(&self, j: &Json) -> Result<Vec<Change>, DataError> {
        let j = &self.open("processor_list", j)?;
        Ok(list(if j["processors"].is_null() { j } else { &j["processors"] }).filter_map(Change::read).collect())
    }
}

impl Change {
    fn read(j: &Json) -> Option<Self> {
        Some(match name(&j["processor_type"]) {
            "block_rot" => Change::Rot((!j["rottable_blocks"].is_null()).then(|| block_set(&j["rottable_blocks"])), num(j, "integrity", 1.0)),
            "protected_blocks" => Change::Spare(block_set(&j["value"])),
            "block_ignore" => Change::Skip(block_set(&j["blocks"])),
            "rule" => Change::Swap(list(&j["rules"]).map(Swap::read).collect()),
            "capped" => Change::Few(Box::new(Change::read(&j["delegate"])?), Count::read(&j["limit"])),
            _ => return None,
        })
    }
}

/// `BlockAgeProcessor`.
fn aged(s: State, moss: f32, p: BlockPos) -> State {
    let r = &mut LegacyRandom::new(position_seed(p.x, p.y, p.z));
    let stairs = |r: &mut LegacyRandom, b: u16| {
        let s = default_state(b).with(Prop::Facing, Dir::HORIZONTAL[r.next_int_bounded(4) as usize].id());
        s.with(Prop::Half, [val::TOP, val::BOTTOM][r.next_int_bounded(2) as usize])
    };
    match s.block() {
        block::STONE_BRICKS | block::STONE | block::CHISELED_STONE_BRICKS => {
            if r.next_float() >= 0.5 {
                return s;
            }
            let plain = [default_state(block::CRACKED_STONE_BRICKS), stairs(r, block::STONE_BRICK_STAIRS)];
            let mossy = [default_state(block::MOSSY_STONE_BRICKS), stairs(r, block::MOSSY_STONE_BRICK_STAIRS)];
            let from = if r.next_float() < moss { mossy } else { plain };
            from[r.next_int_bounded(2) as usize]
        }
        _ if s.tag(T::Stairs) => {
            if r.next_float() >= 0.5 {
                return s;
            }
            let plain = [default_state(block::STONE_SLAB), default_state(block::STONE_BRICK_SLAB)];
            let mossy = [default_state(block::MOSSY_STONE_BRICK_STAIRS).copy_from(s), default_state(block::MOSSY_STONE_BRICK_SLAB)];
            let from = if r.next_float() < moss { mossy } else { plain };
            from[r.next_int_bounded(2) as usize]
        }
        _ if s.tag(T::Slabs) && r.next_float() < moss => default_state(block::MOSSY_STONE_BRICK_SLAB).copy_from(s),
        _ if s.tag(T::Walls) && r.next_float() < moss => default_state(block::MOSSY_STONE_BRICK_WALL).copy_from(s),
        block::OBSIDIAN if r.next_float() < 0.15 => default_state(block::CRYING_OBSIDIAN),
        _ => s,
    }
}

/// `BlackstoneReplaceProcessor`.
fn blackened(s: State) -> State {
    use block::*;
    let new = default_state(match s.block() {
        COBBLESTONE | MOSSY_COBBLESTONE => BLACKSTONE,
        STONE => POLISHED_BLACKSTONE,
        STONE_BRICKS | MOSSY_STONE_BRICKS => POLISHED_BLACKSTONE_BRICKS,
        COBBLESTONE_STAIRS | MOSSY_COBBLESTONE_STAIRS => BLACKSTONE_STAIRS,
        STONE_STAIRS => POLISHED_BLACKSTONE_STAIRS,
        STONE_BRICK_STAIRS | MOSSY_STONE_BRICK_STAIRS => POLISHED_BLACKSTONE_BRICK_STAIRS,
        COBBLESTONE_SLAB | MOSSY_COBBLESTONE_SLAB => BLACKSTONE_SLAB,
        SMOOTH_STONE_SLAB | STONE_SLAB => POLISHED_BLACKSTONE_SLAB,
        STONE_BRICK_SLAB | MOSSY_STONE_BRICK_SLAB => POLISHED_BLACKSTONE_BRICK_SLAB,
        STONE_BRICK_WALL | MOSSY_STONE_BRICK_WALL => POLISHED_BLACKSTONE_BRICK_WALL,
        COBBLESTONE_WALL | MOSSY_COBBLESTONE_WALL => BLACKSTONE_WALL,
        CHISELED_STONE_BRICKS => CHISELED_POLISHED_BLACKSTONE,
        CRACKED_STONE_BRICKS => CRACKED_POLISHED_BLACKSTONE_BRICKS,
        IRON_BARS => IRON_CHAIN,
        _ => return s,
    });
    if s.tag(T::Stairs) {
        new.with(Prop::Facing, s.val(Prop::Facing)).with(Prop::Half, s.val(Prop::Half))
    } else if s.tag(T::Slabs) {
        new.with(Prop::Type, s.val(Prop::Type))
    } else {
        new
    }
}

/// A block on its way into the world.
struct Load {
    /// Its number in the template.
    part: usize,
    at: BlockPos,
    /// Not turned yet.
    state: State,
    data: Option<Compound>,
}

impl Change {
    /// Returns whether the block stays.
    fn apply(&self, w: &World, way: &Way, start: BlockPos, part: &Part, l: &mut Load, r: &mut impl RandomSource) -> bool {
        let q = l.at;
        match self {
            Change::Rot(set, keep) => {
                if set.as_ref().is_none_or(|set| set[l.state.block() as usize]) {
                    let n = if way.fixed || way.seeded { LegacyRandom::new(position_seed(q.x, q.y, q.z)).next_float() } else { r.next_float() };
                    return n <= *keep;
                }
            }
            Change::Spare(set) => return !set[w.get(q).block() as usize],
            Change::Skip(set) => return !set[l.state.block() as usize],
            Change::Swap(rules) => {
                let mut own = LegacyRandom::new(position_seed(q.x, q.y, q.z));
                if let Some(rule) = rules.iter().find(|rule| rule.fits(w, l.state, q, start, &mut own)) {
                    l.state = rule.to;
                    match &rule.extra {
                        Extra::Keep => {}
                        Extra::Clear => l.data = Some(Compound::new()),
                        Extra::Loot(table) => {
                            let mut c = l.data.take().unwrap_or_default();
                            c.set("LootTable", table.as_str());
                            c.set("LootTableSeed", own.next_long());
                            l.data = Some(c);
                        }
                    }
                }
            }
            Change::Joints => {
                if l.state.is(block::JIGSAW) && l.data.is_some() {
                    let Some(s) = part.becomes else { return false };
                    (l.state, l.data) = (s, None);
                }
            }
            Change::Fall(floor, off) => l.at.y = w.bare_height(*floor, q) + off + part.at.y,
            // Comes at the end.
            Change::Few(..) => {}
            Change::Blacken => l.state = blackened(l.state),
            Change::Age(moss) => l.state = aged(l.state, *moss, q),
            Change::Sink => {
                if w.get(q).is(block::LAVA) && !crate::blocks::full_outline(l.state) {
                    l.state = default_state(block::LAVA);
                }
            }
        }
        true
    }
}

impl Swap {
    pub fn plain(from: Match, to: State) -> Self {
        Self { from, onto: Match::Any, far: None, to, extra: Extra::Keep }
    }

    /// Hides something from a loot table in a block.
    pub fn hide(from: Vec<bool>, to: State, table: &str) -> Self {
        Self { extra: Extra::Loot(format!("minecraft:{table}")), ..Self::plain(Match::Blocks(from), to) }
    }

    fn read(j: &Json) -> Self {
        let (at, m) = (&j["position_predicate"], &j["block_entity_modifier"]);
        let axis = ["x", "y", "z"].iter().position(|a| at["axis"] == *a).unwrap_or(1);
        let far = [[num(at, "min_chance", 0.0), num(at, "max_chance", 0.0)].into(), None][at.is_null() as usize]
            .filter(|_| name(&at["predicate_type"]) == "axis_aligned_linear_pos")
            .map(|c| (c, [int(at, "min_dist", 0), int(at, "max_dist", 0)], axis));
        Self {
            from: Match::read(&j["input_predicate"]),
            onto: Match::read(&j["location_predicate"]),
            far,
            to: state(&j["output_state"]),
            extra: match name(&m["type"]) {
                "clear" => Extra::Clear,
                "append_loot" => Extra::Loot(name(&m["loot_table"]).to_owned()),
                _ => Extra::Keep,
            },
        }
    }

    fn fits(&self, w: &World, s: State, p: BlockPos, start: BlockPos, r: &mut impl RandomSource) -> bool {
        self.from.fits(s, p.y, r)
            && self.onto.fits(w.get(p), p.y, r)
            && self.far.as_ref().is_none_or(|(c, d, axis)| {
                let n = [(p.x - start.x).abs(), (p.y - start.y).abs(), (p.z - start.z).abs()][*axis] as f32;
                let part = ((n - d[0] as f32) / (d[1] - d[0]) as f32).clamp(0.0, 1.0);
                r.next_float() <= c[0] + part * (c[1] - c[0])
            })
    }
}

// ---- templates ----

struct Part {
    at: BlockPos,
    /// By quarter turns.
    states: [State; 4],
    data: Option<Compound>,
    /// What a jigsaw block turns into, if anything.
    becomes: Option<State>,
}

/// Where another template can be attached.
#[derive(Clone, Copy, Debug)]
pub struct Joint {
    pub at: BlockPos,
    pub front: Dir,
    pub top: Dir,
    pub rolls: bool,
    /// Names, as numbers. No name fits everything.
    pub name: Option<u32>,
    pub target: u32,
    pub pool: u32,
    /// Joints with higher numbers are used, or continued from, first.
    pub choose: i32,
    pub place: i32,
}

/// Something alive, or at least not a block.
struct Being {
    at: [f64; 3],
    block: BlockPos,
    data: Compound,
}

pub struct Template {
    pub size: [i32; 3],
    palettes: Vec<Vec<Part>>,
    /// By quarter turns.
    joints: [Vec<Joint>; 4],
    /// Places with a meaning that is up to the structure.
    pub notes: Vec<(BlockPos, String)>,
    beings: Vec<Being>,
}

/// Names that are only compared, as numbers.
pub fn token(name: &str) -> u32 {
    static ALL: LazyLock<Mutex<FxHashMap<String, u32>>> = LazyLock::new(Default::default);
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    let next = all.len() as u32;
    *all.entry(name.trim_start_matches("minecraft:").to_owned()).or_insert(next)
}

/// Which way a template is flipped before it is turned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mirror {
    #[default]
    None,
    /// North and south change places.
    LeftRight,
    /// West and east change places.
    FrontBack,
}

/// How to place a template.
#[derive(Default)]
pub struct Way<'a> {
    /// Clockwise quarter turns.
    pub turns: u8,
    /// Lowest and highest corner of where blocks may go.
    pub bounds: Option<(BlockPos, BlockPos)>,
    pub changes: Vec<&'a Change>,
    /// Where distances are counted from, if not from the corner.
    pub start: Option<BlockPos>,
    pub mirror: Mirror,
    /// The column everything turns around.
    pub pivot: (i32, i32),
    /// Blocks fit together already and take no notice of their surroundings. Chances depend on the place alone.
    pub fixed: bool,
    /// Chances depend on the place alone, but blocks do fit themselves to their surroundings.
    pub seeded: bool,
    /// Water stays out.
    pub dry: bool,
    /// Whether mobs and the like come along.
    pub beings: bool,
}

/// `StructureTemplate.transform`.
pub fn moved(p: BlockPos, mirror: Mirror, turns: u8, (px, pz): (i32, i32)) -> BlockPos {
    let (x, z) = match mirror {
        Mirror::None => (p.x, p.z),
        Mirror::LeftRight => (p.x, -p.z),
        Mirror::FrontBack => (-p.x, p.z),
    };
    let (x, z) = match turns & 3 {
        0 => (x, z),
        1 => (px + pz - z, pz - px + x),
        2 => (px + px - x, pz + pz - z),
        _ => (px - pz + z, px + pz - x),
    };
    BlockPos::new(x, p.y, z)
}

/// The block seen in a mirror.
pub fn mirrored(s: State, m: Mirror) -> State {
    let (a, b) = match m {
        Mirror::None => return s,
        Mirror::LeftRight => (Dir::North, Dir::South),
        Mirror::FrontBack => (Dir::West, Dir::East),
    };
    let side = |d: Dir| [Prop::Down, Prop::Up, Prop::North, Prop::South, Prop::West, Prop::East][d as usize];
    let flip = |v: u8| if v == a.id() { b.id() } else if v == b.id() { a.id() } else { v };
    let mut out = s;
    let info = s.block_info();
    if s.tag(T::Rails) {
        let old = vs_data::value_name(Prop::Shape, s.val(Prop::Shape));
        let (n, m) = if m == Mirror::LeftRight { ("north", "south") } else { ("west", "east") };
        let parts: Vec<&str> = old.split('_').map(|w| if w == n { m } else if w == m { n } else { w }).collect();
        // Straight ones look the same from both sides.
        return match old.as_str() {
            "north_south" | "east_west" => s,
            _ => info.parse("shape", &parts.join("_")).map_or(s, |(p, v)| s.with(p, v)),
        };
    }
    if s.tag(T::Stairs) {
        let facing = s.val(Prop::Facing);
        if flip(facing) == facing {
            return s;
        }
        use val::{INNER_LEFT, INNER_RIGHT, OUTER_LEFT, OUTER_RIGHT};
        let shape = match s.val(Prop::Shape) {
            OUTER_LEFT => OUTER_RIGHT,
            OUTER_RIGHT => OUTER_LEFT,
            // Inner corners only change in one of the two mirrors.
            INNER_LEFT if m == Mirror::LeftRight => INNER_RIGHT,
            INNER_RIGHT if m == Mirror::LeftRight => INNER_LEFT,
            v => v,
        };
        return s.with(Prop::Facing, flip(facing)).with(Prop::Shape, shape);
    }
    for (p, v) in info.properties(s) {
        out = match p {
            Prop::Facing => out.with(p, flip(v)),
            Prop::Rotation if m == Mirror::FrontBack => out.with(p, (16 - v) & 15),
            Prop::Rotation => out.with(p, (24 - v) & 15),
            Prop::Hinge => out.cycle(p),
            _ if p == side(a) => out.with(side(b), v),
            _ if p == side(b) => out.with(side(a), v),
            _ => out,
        };
    }
    out
}

/// A property value after quarter turns to the right, by its saved name.
fn turned_name(v: &str, turns: u8) -> String {
    const ROUND: [&str; 4] = ["north", "east", "south", "west"];
    let turn = |s: &str| ROUND.iter().position(|d| *d == s).map(|i| ROUND[(i + turns as usize) % 4]);
    let parts: Vec<&str> = v.split('_').map(|s| turn(s).unwrap_or(s)).collect();
    // Straight and curved rails have a fixed spelling.
    match parts[..] {
        ["south", "north"] => "north_south".into(),
        ["west", "east"] => "east_west".into(),
        ["east", b @ ("north" | "south")] => format!("{b}_east"),
        ["west", b @ ("north" | "south")] => format!("{b}_west"),
        _ => parts.join("_"),
    }
}

/// The block turned to the right.
pub fn turned(s: State, turns: u8) -> State {
    let turns = turns & 3;
    if turns == 0 {
        return s;
    }
    let info = s.block_info();
    let sides = [Prop::North, Prop::East, Prop::South, Prop::West];
    let mut out = s;
    for (p, v) in info.properties(s) {
        out = match p {
            Prop::Axis if turns & 1 == 1 && v != 1 => out.with(p, 2 - v),
            Prop::Rotation => out.with(p, (v + turns * 4) & 15),
            Prop::North | Prop::East | Prop::South | Prop::West => {
                let i = sides.iter().position(|q| *q == p).unwrap_or(0);
                out.with(sides[(i + turns as usize) % 4], v)
            }
            Prop::Facing | Prop::Shape | Prop::Orientation => {
                let new = turned_name(&vs_data::value_name(p, v), turns);
                info.parse(Prop::NAMES[p as usize], &new).map_or(out, |(p, v)| out.with(p, v))
            }
            _ => out,
        };
    }
    out
}

/// A position turned around the origin.
pub fn turned_pos(p: BlockPos, turns: u8) -> BlockPos {
    match turns & 3 {
        0 => p,
        1 => BlockPos::new(-p.z, p.y, p.x),
        2 => BlockPos::new(-p.x, p.y, -p.z),
        _ => BlockPos::new(p.z, p.y, -p.x),
    }
}

static LOADED: LazyLock<Mutex<FxHashMap<String, Arc<Template>>>> = LazyLock::new(Default::default);

impl Files {
    pub fn template(&self, id: &str) -> Result<Arc<Template>, DataError> {
        let id = id.trim_start_matches("minecraft:");
        let mut all = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = all.get(id) {
            return Ok(t.clone());
        }
        let path = self.structures.join(format!("{id}.nbt"));
        // Some names in Mojang's own lists have no file. They stand for nothing.
        let c = if vs_data::files::exists(&path) { vs_data::files::read(&path).and_then(|b| save::store::unpacked(&*b)) } else { Ok(Compound::new()) }.map_err(|e| DataError::Invalid(format!("{}: {e}", path.display())))?;
        let t = Arc::new(Template::read(&c));
        all.insert(id.to_owned(), t.clone());
        Ok(t)
    }
}

fn three(list: &[Nbt]) -> [i32; 3] {
    std::array::from_fn(|i| list.get(i).and_then(Nbt::as_int).unwrap_or(0) as i32)
}

impl Template {
    fn read(c: &Compound) -> Self {
        let several = c.list("palettes");
        let palettes: Vec<&[Nbt]> = if several.is_empty() && c.get("palette").is_none() {
            Vec::new()
        } else if several.is_empty() {
            vec![c.list("palette")]
        } else {
            several.iter().map(|p| if let Nbt::List(l) = p { &l[..] } else { &[] }).collect()
        };
        let read = |palette: &&[Nbt]| {
            let states: Vec<[State; 4]> = palette
                .iter()
                .map(|s| {
                    let s = s.as_compound().and_then(read_state).unwrap_or(default_state(0));
                    std::array::from_fn(|t| turned(s, t as u8))
                })
                .collect();
            let mut parts: Vec<(u8, Part)> = c
                .list("blocks")
                .iter()
                .filter_map(Nbt::as_compound)
                .map(|b| {
                    let [x, y, z] = three(b.list("pos"));
                    let states = states[b.int("state").unwrap_or(0) as usize];
                    let data = b.compound("nbt").cloned();
                    // Full blocks first, those with data last.
                    let rank = if data.is_some() { 2 } else { !full_collision(states[0]) as u8 };
                    let becomes = data
                        .as_ref()
                        .filter(|_| states[0].is(block::JIGSAW))
                        .and_then(|d| state_of(d.str("final_state").unwrap_or("air")))
                        .filter(|s| !s.is(block::STRUCTURE_VOID));
                    (rank, Part { at: BlockPos::new(x, y, z), states, data, becomes })
                })
                .collect();
            parts.sort_by_key(|(rank, p)| (*rank, p.at.y, p.at.x, p.at.z));
            parts.into_iter().map(|p| p.1).collect()
        };
        let palettes: Vec<Vec<Part>> = palettes.iter().map(read).collect();
        let joint = |turns: u8, p: &Part| {
            let d = p.data.as_ref().filter(|_| p.states[0].is(block::JIGSAW))?;
            let way = vs_data::value_name(Prop::Orientation, p.states[turns as usize].val(Prop::Orientation));
            let mut dirs = way.split('_').map(|n| ["down", "up", "north", "south", "west", "east"].iter().position(|d| *d == n).unwrap_or(0));
            let mut dir = || Dir::from_id(dirs.next().unwrap_or(0) as u8);
            let (front, top) = (dir(), dir());
            let num = |k: &str| d.int(k).unwrap_or(0) as i32;
            Some(Joint {
                at: turned_pos(p.at, turns),
                front,
                top,
                rolls: d.str("joint").map_or(!front.is_horizontal(), |j| j == "rollable"),
                name: Some(token(d.str("name").unwrap_or("empty"))),
                target: token(d.str("target").unwrap_or("empty")),
                pool: token(d.str("pool").unwrap_or("empty")),
                choose: num("selection_priority"),
                place: num("placement_priority"),
            })
        };
        let first = palettes.first();
        let notes = first.into_iter().flatten().filter(|p| p.states[0].is(block::STRUCTURE_BLOCK));
        let numbers = |c: &Compound, k: &str| -> [f64; 3] { std::array::from_fn(|i| c.list(k).get(i).and_then(Nbt::as_float).unwrap_or(0.0)) };
        Self {
            size: three(c.list("size")),
            joints: std::array::from_fn(|t| first.into_iter().flatten().filter_map(|p| joint(t as u8, p)).collect()),
            notes: notes
                .filter_map(|p| p.data.as_ref().filter(|d| d.str("mode") == Some("DATA")).map(|d| (p.at, d.str("metadata").unwrap_or_default().to_owned())))
                .collect(),
            beings: c
                .list("entities")
                .iter()
                .filter_map(Nbt::as_compound)
                .map(|e| {
                    let [x, y, z] = three(e.list("blockPos"));
                    Being { at: numbers(e, "pos"), block: BlockPos::new(x, y, z), data: e.compound("nbt").cloned().unwrap_or_default() }
                })
                .collect(),
            palettes,
        }
    }

    /// The joints of the turned template in random order, the preferred ones first.
    pub fn joints(&self, turns: u8, r: &mut impl RandomSource) -> Vec<Joint> {
        let mut out = self.joints[(turns & 3) as usize].clone();
        shuffle(&mut out, r);
        if out.iter().any(|j| j.choose != 0) {
            out.sort_by_key(|j| std::cmp::Reverse(j.choose));
        }
        out
    }

    /// Lowest and highest corner in the world, however the template is placed.
    pub fn bounds_of(&self, p: BlockPos, way: &Way) -> (BlockPos, BlockPos) {
        let a = moved(BlockPos::default(), way.mirror, way.turns, way.pivot);
        let b = moved(BlockPos::new(self.size[0] - 1, self.size[1] - 1, self.size[2] - 1), way.mirror, way.turns, way.pivot);
        (p.add(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z)), p.add(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z)))
    }

    /// Lowest and highest corner of the template in the world.
    pub fn bounds(&self, p: BlockPos, turns: u8) -> (BlockPos, BlockPos) {
        let far = turned_pos(BlockPos::new(self.size[0] - 1, self.size[1] - 1, self.size[2] - 1), turns);
        (p.add(far.x.min(0), far.y.min(0), far.z.min(0)), p.add(far.x.max(0), far.y.max(0), far.z.max(0)))
    }

    /// Where to place the turned template so that `corner` becomes its lowest corner.
    pub fn from_corner(&self, corner: BlockPos, turns: u8) -> BlockPos {
        let (x, z) = (self.size[0] - 1, self.size[2] - 1);
        let (dx, dz) = [(0, 0), (z, 0), (x, z), (0, x)][(turns & 3) as usize];
        corner.add(dx, 0, dz)
    }

    /// Places the template and lets it meet what is around it.
    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos, way: &Way, flags: u32) -> bool {
        let palettes = self.palettes.len().max(1) as i32;
        let palette = if way.fixed || way.seeded { LegacyRandom::new(position_seed(p.x, p.y, p.z)).next_int_bounded(palettes) } else { r.next_int_bounded(palettes) };
        let Some(parts) = self.palettes.get(palette as usize) else { return false };
        if parts.is_empty() && (!way.beings || self.beings.is_empty()) {
            return false;
        }
        let inside = |q: BlockPos| {
            way.bounds.is_none_or(|(a, b)| (a.x..=b.x).contains(&q.x) && (a.y..=b.y).contains(&q.y) && (a.z..=b.z).contains(&q.z))
        };
        let start = way.start.unwrap_or(p);
        // Some changes need to see all blocks, even those that somebody else places.
        let whole = way.changes.iter().any(|c| matches!(c, Change::Few(..)));
        let mut list: Vec<Load> = Vec::with_capacity(parts.len());
        for (i, part) in parts.iter().enumerate() {
            let v = moved(part.at, way.mirror, way.turns, way.pivot);
            let q = p.add(v.x, v.y, v.z);
            if !whole && !inside(q) {
                continue;
            }
            let mut l = Load { part: i, at: q, state: part.states[0], data: part.data.clone() };
            if way.changes.iter().all(|c| c.apply(w, way, start, part, &mut l, r)) {
                list.push(l);
            }
        }
        for c in &way.changes {
            let Change::Few(change, most) = c else { continue };
            if list.is_empty() {
                continue;
            }
            let own = &mut LegacyRandom::new(w.env.seed).fork_positional().at(p.x, p.y, p.z);
            let mut left = most.pick(own);
            if left < 1 {
                continue;
            }
            let mut order: Vec<usize> = (0..list.len()).collect();
            shuffle(&mut order, own);
            for i in order {
                let old = &list[i];
                let mut new = Load { data: old.data.clone(), ..*old };
                if change.apply(w, way, start, &parts[old.part], &mut new, own) && (new.at, new.state, &new.data) != (old.at, old.state, &old.data) {
                    list[i] = new;
                    left -= 1;
                    if left == 0 {
                        break;
                    }
                }
            }
        }
        let list = list.into_iter().filter(|l| inside(l.at)).map(|l| {
            let plain = way.mirror == Mirror::None && l.state == parts[l.part].states[0];
            let s = if plain { parts[l.part].states[(way.turns & 3) as usize] } else { turned(mirrored(l.state, way.mirror), way.turns) };
            (l.at, s, l.data)
        });

        let mut placed = Vec::with_capacity(list.size_hint().0);
        let (mut locked, mut dry) = (Vec::new(), Vec::new());
        for (q, s, data) in list {
            let old = w.get(q);
            if data.is_some() {
                w.set(q, default_state(block::BARRIER), 820);
            }
            if !w.set(q, s, flags) {
                continue;
            }
            placed.push(q);
            if let Some(mut c) = data
                && s.has_block_entity()
            {
                if holds_loot(s) {
                    c.set("LootTableSeed", r.next_long());
                }
                w.set_block_entity(q, s, save::chunk::load_block_entity(s, &c));
            }
            if way.dry {
                continue;
            }
            if s.is_source() {
                locked.push(q);
            } else if s.get(Prop::Waterlogged).is_some() {
                if old.is_water_source() {
                    soak(w, q);
                } else {
                    dry.push(q);
                }
            }
        }
        // Water next to it runs into what it can fill.
        const FROM: [(i32, i32, i32); 5] = [(0, 1, 0), (0, 0, -1), (1, 0, 0), (0, 0, 1), (-1, 0, 0)];
        let mut more = true;
        while more && !dry.is_empty() {
            more = false;
            dry.retain(|q| {
                let wet = w.get(*q).is_water_source()
                    || FROM.iter().any(|(x, y, z)| {
                        let n = q.add(*x, *y, *z);
                        w.get(n).is_water_source() && !locked.contains(&n)
                    });
                if wet {
                    soak(w, *q);
                    more = true;
                }
                !wet
            });
        }
        if way.beings {
            self.let_out(w, p, way, inside);
        }
        if way.fixed {
            return true;
        }
        let Some(first) = placed.first().copied() else { return true };
        let (low, high) = placed.iter().fold((first, first), |(a, b), p| {
            (BlockPos::new(a.x.min(p.x), a.y.min(p.y), a.z.min(p.z)), BlockPos::new(b.x.max(p.x), b.y.max(p.y), b.z.max(p.z)))
        });
        let size = [high.x - low.x + 1, high.y - low.y + 1, high.z - low.z + 1];
        let mut full = vec![false; (size[0] * size[1] * size[2]) as usize];
        for q in &placed {
            full[(((q.x - low.x) * size[1] + q.y - low.y) * size[2] + q.z - low.z) as usize] = true;
        }
        blocks::meet_around(w, low, size, &full, flags & !flag::NEIGHBORS);
        for q in placed {
            let s = w.get(q);
            let new = w.fit(s, q);
            if new != s {
                w.set(q, new, flags & !flag::NEIGHBORS | flag::NO_SHAPES);
            }
            w.update_around(q, new.block());
        }
        true
    }
}

impl Template {
    /// What jigsaw blocks become, for structures that leave them in at first.
    pub fn leftovers(&self) -> impl Iterator<Item = (BlockPos, State)> {
        let joints = self.palettes.first().into_iter().flatten().filter(|p| p.states[0].is(block::JIGSAW) && p.data.is_some());
        joints.map(|p| (p.at, p.becomes.unwrap_or(default_state(block::STRUCTURE_VOID))))
    }

    /// Puts the beings of the template into the chunks they belong to. They come alive once those are finished.
    fn let_out(&self, w: &mut World, p: BlockPos, way: &Way, inside: impl Fn(BlockPos) -> bool) {
        for b in &self.beings {
            let v = moved(b.block, way.mirror, way.turns, way.pivot);
            let q = p.add(v.x, v.y, v.z);
            if !inside(q) {
                continue;
            }
            let [x, y, z] = b.at;
            let (x, z) = match way.mirror {
                Mirror::None => (x, z),
                Mirror::LeftRight => (x, 1.0 - z),
                Mirror::FrontBack => (1.0 - x, z),
            };
            let (px, pz) = (way.pivot.0 as f64, way.pivot.1 as f64);
            let (x, z) = match way.turns & 3 {
                0 => (x, z),
                1 => (px + pz + 1.0 - z, pz - px + x),
                2 => (px + px + 1.0 - x, pz + pz + 1.0 - z),
                _ => (px - pz + z, px + pz + 1.0 - x),
            };
            let at = [p.x as f64 + x, p.y as f64 + y, p.z as f64 + z];
            let yaw = b.data.list("Rotation").first().and_then(Nbt::as_float).unwrap_or(0.0) as f32;
            let yaw = match way.mirror {
                Mirror::None => yaw,
                Mirror::LeftRight => 180.0 - yaw,
                Mirror::FrontBack => -yaw,
            };
            let mut data = b.data.clone();
            data.remove("UUID");
            // Mobs of villages and the like still get their looks.
            if way.fixed {
                data.set(crate::structure::WHY, 1i8);
            }
            if data.get("block_pos").is_some() {
                data.set("block_pos", vec![q.x, q.y, q.z]);
            }
            w.born(data, at, yaw + way.turns as f32 * 90.0);
        }
    }
}

/// A block as commands spell it: `name[property=value,…]`.
pub fn state_of(text: &str) -> Option<State> {
    let (name, rest) = text.split_once('[').unwrap_or((text, ""));
    let mut s = default_state(data().block_id(name)?);
    for pair in rest.trim_end_matches(']').split(',').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=')?;
        let (p, v) = s.block_info().parse(k.trim(), v.trim())?;
        s = s.with(p, v);
    }
    Some(s)
}

fn soak(w: &mut World, p: BlockPos) {
    let s = w.get(p);
    if s.get(Prop::Waterlogged).is_some() && !s.on(Prop::Waterlogged) {
        w.set_all(p, s.with_bool(Prop::Waterlogged, true));
        w.schedule_water(p);
    }
}

/// `RandomizableContainer`.
fn holds_loot(s: State) -> bool {
    use Kind::*;
    matches!(
        s.kind(),
        ChestBlock | TrappedChestBlock | CopperChestBlock | WeatheringCopperChestBlock | BarrelBlock | DispenserBlock | DropperBlock | HopperBlock
            | ShulkerBoxBlock | CrafterBlock | DecoratedPotBlock
    )
}

// ---- features made of templates ----

pub struct Set {
    list: Weighted<(Arc<Template>, Vec<u8>)>,
    changes: Vec<Change>,
}

fn turns_of(j: &Json) -> u8 {
    match j.as_str().unwrap_or_default() {
        "clockwise_90" => 1,
        "180" | "clockwise_180" => 2,
        "counterclockwise_90" => 3,
        _ => 0,
    }
}

impl Set {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        let one = |e: &Json| {
            let d = &e["data"];
            let turns = if d["rotations"].is_null() { vec![0, 1, 2, 3] } else { list(&d["rotations"]).map(turns_of).collect() };
            Ok(((f.template(d["id"].as_str().unwrap_or_default())?, turns), int(e, "weight", 1)))
        };
        Ok(Self {
            list: Weighted::new(list(&j["templates"]).map(one).collect::<Result<_, DataError>>()?),
            changes: if j["processors"].is_null() { Vec::new() } else { f.changes(&j["processors"])? },
        })
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let Some((t, turns)) = self.list.pick(r) else { return false };
        let turns = turns[r.next_int_bounded(turns.len() as i32) as usize];
        let off = turned_pos(BlockPos::new(-(t.size[0] / 2), 0, -(t.size[2] / 2)), turns);
        let way = Way { turns, changes: self.changes.iter().collect(), ..Way::default() };
        t.place(w, r, p.add(off.x, 0, off.z), &way, flag::ALL)
    }
}

pub struct Fossil {
    /// The bones, and what they are partly made of instead.
    list: Vec<[Arc<Template>; 2]>,
    changes: [Vec<Change>; 2],
    most_open: usize,
}

impl Fossil {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        let load = |n: &Json| f.template(n.as_str().unwrap_or_default());
        let pairs = list(&j["fossil_structures"]).zip(list(&j["overlay_structures"]));
        Ok(Self {
            list: pairs.map(|(a, b)| Ok([load(a)?, load(b)?])).collect::<Result<_, DataError>>()?,
            changes: [f.changes(&j["fossil_processors"])?, f.changes(&j["overlay_processors"])?],
            most_open: int(j, "max_empty_corners_allowed", 0) as usize,
        })
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let turns = r.next_int_bounded(4) as u8;
        let both = &self.list[r.next_int_bounded(self.list.len() as i32) as usize];
        let (cx, cz) = (p.x & !15, p.z & !15);
        let [a, _, b] = both[0].size;
        let (wide, long) = if turns & 1 == 0 { (a, b) } else { (b, a) };
        let corner = p.add(-(wide / 2), 0, -(long / 2));
        let mut low = p.y;
        for x in 0..wide {
            for z in 0..long {
                low = low.min(w.bare_height(true, corner.add(x, 0, z)));
            }
        }
        let y = (low - 15 - r.next_int_bounded(10)).max(MIN_Y + 10);
        let at = both[0].from_corner(BlockPos::new(corner.x, y, corner.z), turns);
        let (a, b) = both[0].bounds(at, turns);
        let open = |i: usize| {
            let s = w.get(BlockPos::new([a.x, b.x][i & 1], [a.y, b.y][i >> 1 & 1], [a.z, b.z][i >> 2]));
            s.is_air() || s.is(block::LAVA) || s.is(block::WATER)
        };
        if (0..8).filter(|i| open(*i)).count() > self.most_open {
            return false;
        }
        let bounds = Some((BlockPos::new(cx - 16, MIN_Y, cz - 16), BlockPos::new(cx + 31, MAX_Y - 1, cz + 31)));
        for (t, changes) in both.iter().zip(&self.changes) {
            t.place(w, r, at, &Way { turns, bounds, changes: changes.iter().collect(), ..Way::default() }, flag::KEEP_CONTENTS | 4);
        }
        true
    }
}
