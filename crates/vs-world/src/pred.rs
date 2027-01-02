//! Conditions as data packs write them, on anything. Mojang's own files need few of these, and what checks those is made
//! for them alone (`loot`, `advance`); whatever goes beyond that ends up here.

use crate::entity::Entity;
use crate::entity::living::Gear;
use crate::geo::{V3, dist2};
use crate::item::Stack;
use crate::path::{Path, holds};
use crate::pos::{BlockPos, block_at};
use crate::world::World;
use rustc_hash::FxHashMap;
use serde_json::Value as Json;
use std::sync::{Arc, OnceLock, RwLock};
use vs_data::{Dimension, State, data};
use vs_net::nbt::{Compound, Nbt};

/// The circumstances. What nobody knows fulfils nothing.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub w: &'a World,
    /// It, who attacked it, and what did so directly.
    pub who: [Option<&'a Entity>; 3],
    pub at: V3,
    pub tool: Option<&'a Stack>,
    pub damage: Option<u8>,
    pub by_player: bool,
    pub blast: Option<f32>,
    pub state: Option<State>,
    /// What is still known of those that are not at hand.
    pub known: [Option<crate::loot::Who>; 3],
    /// The level of the enchantment that asks, and whether it was at work already.
    pub level: Option<i32>,
    pub active: Option<bool>,
}

impl<'a> Scene<'a> {
    pub fn at(w: &'a World, at: V3) -> Self {
        Self { w, who: [None; 3], at, tool: None, damage: None, by_player: false, blast: None, state: None, known: [None; 3], level: None, active: None }
    }

    /// Everything seen from one entity.
    pub fn of(w: &'a World, e: &'a Entity) -> Self {
        Self { who: [Some(e), None, None], ..Self::at(w, e.pos) }
    }
}

pub type Luck<'a> = &'a mut dyn FnMut() -> f32;

#[derive(Clone, Copy, Debug)]
struct Range(f64, f64);

impl Range {
    fn read(j: &Json) -> Self {
        match j.as_f64() {
            Some(n) => Self(n, n),
            None => Self(j["min"].as_f64().unwrap_or(f64::MIN), j["max"].as_f64().unwrap_or(f64::MAX)),
        }
    }

    fn has(self, v: f64) -> bool {
        (self.0..=self.1).contains(&v)
    }

    fn all(self) -> bool {
        self.0 == f64::MIN && self.1 == f64::MAX
    }
}

#[derive(Debug)]
pub enum Cond {
    All(Vec<Cond>),
    Any(Vec<Cond>),
    Not(Box<Cond>),
    /// One that has a file of its own.
    Named(String),
    Who(usize, Being),
    Survives,
    Chance(Num),
    ChanceLooting(f32, Num),
    Bonus(Option<u16>, Vec<f32>),
    ByPlayer,
    /// Of an enchantment: whether it was at work already.
    Active(bool),
    Damage(Harmed),
    Tool(Thing),
    Place([i32; 3], Place),
    Block(Vec<u16>, Vec<(String, Json)>),
    Weather(Option<bool>, Option<bool>),
    Time(Option<i64>, Num, Num),
    Is(Num, Num, Num),
    Scores(usize, Vec<(String, Num, Num)>),
    Never,
}

/// A number, or what makes one.
#[derive(Debug)]
pub enum Num {
    Const(f64),
    Uniform(Box<Num>, Box<Num>),
    Binomial(Box<Num>, Box<Num>),
    /// Whose score, in which objective, times what.
    Score(Whose, String, f64),
    Kept(String, Path),
    /// Looting and the like: so much at first, and more with every level.
    Level(f64, f64),
    Sum(Vec<Num>),
}

#[derive(Debug)]
pub enum Whose {
    Name(String),
    Role(usize),
}

#[derive(Debug, Default)]
pub struct Harmed {
    tags: Vec<(Vec<u16>, bool)>,
    direct: Option<Being>,
    source: Option<Being>,
    is_direct: Option<bool>,
}

#[derive(Debug, Default)]
pub struct Being(Vec<Trait>);

#[derive(Debug)]
enum Trait {
    Kind(Vec<u16>),
    Flag(Flag, bool),
    Far([Range; 5]),
    Moves([Range; 7]),
    Place(Place),
    On(Place),
    Below(Place),
    Effects(Vec<(u8, Json)>),
    Data(Nbt),
    Team(String),
    Tags([Vec<String>; 3]),
    Gear(Vec<(Gear, Thing)>),
    Slots(Vec<(String, Thing)>),
    Vehicle(Being),
    Passenger(Being),
    Target(Being),
    Every(i32),
    Parts(Vec<(String, Nbt)>),
    Level(Range),
    Food(Range, Range),
    Mode(Vec<String>),
    Stats(Vec<(String, Range)>),
    Recipes(Vec<(String, bool)>),
    Deeds(Vec<(String, Option<String>, bool)>),
    LooksAt(Being),
    Keys(Vec<(u8, bool)>),
    Size(Range),
    Sheared(bool),
    Captain(bool),
    OpenWater(bool),
    Never,
}

#[derive(Clone, Copy, Debug)]
enum Flag {
    Ground,
    Fire,
    Sneak,
    Sprint,
    Swim,
    Fly,
    Baby,
    Water,
    Glide,
}

#[derive(Debug, Default)]
pub struct Place {
    spot: Option<[Range; 3]>,
    biomes: Option<Vec<u16>>,
    structures: Option<Vec<String>>,
    world: Option<Option<Dimension>>,
    smokey: Option<bool>,
    light: Option<Range>,
    block: Option<(Vec<u16>, Vec<(String, Json)>, Option<Nbt>)>,
    fluid: Option<Vec<u16>>,
    sky: Option<bool>,
}

/// What an item has to be like.
#[derive(Debug, Default)]
pub struct Thing {
    kinds: Option<Vec<u16>>,
    count: Option<Range>,
    /// Exactly these components.
    exact: Vec<(String, Nbt)>,
    loose: Vec<(String, Json)>,
}

// ---- the files ----

#[derive(Default)]
struct Shelf {
    conditions: FxHashMap<String, Cond>,
}

static SHELF: OnceLock<Shelf> = OnceLock::new();
/// The objectives that conditions ask about, and the scores in them, for everybody at once.
static ASKED: RwLock<Vec<String>> = RwLock::new(Vec::new());
static SCORES: RwLock<Option<FxHashMap<(String, String), i32>>> = RwLock::new(None);
/// What `/data` keeps in the storage.
pub static KEPT: RwLock<std::collections::BTreeMap<String, Nbt>> = RwLock::new(std::collections::BTreeMap::new());

pub fn load(root: &std::path::Path) -> Result<(), vs_data::DataError> {
    let mut s = Shelf::default();
    for (name, path) in vs_data::files::all(root, "predicate").map_err(|e| vs_data::DataError::Io("predicate".into(), e))? {
        match vs_data::files::read(&path).ok().and_then(|b| serde_json::from_slice::<Json>(&b).ok()) {
            Some(j) => _ = s.conditions.insert(crate::packs::full(&name), cond(&j)),
            None => crate::warning!("the condition {name} cannot be read"),
        }
    }
    _ = SHELF.set(s);
    Ok(())
}

/// A condition from a file of its own.
pub fn named(name: &str) -> Option<&'static Cond> {
    SHELF.get()?.conditions.get(&crate::packs::full(name))
}

pub fn names() -> impl Iterator<Item = &'static str> {
    SHELF.get().into_iter().flat_map(|s| s.conditions.keys()).map(String::as_str)
}

fn locked<T>(l: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(|e| e.into_inner())
}

fn ask_about(objective: &str) {
    let mut l = ASKED.write().unwrap_or_else(|e| e.into_inner());
    if !l.iter().any(|o| o == objective) {
        l.push(objective.to_owned());
    }
}

/// Whether anybody asks about this objective. Mostly there are none at all.
pub fn asked(objective: &str) -> bool {
    locked(&ASKED).iter().any(|o| o == objective)
}

pub fn anything_asked() -> bool {
    !locked(&ASKED).is_empty()
}

/// One score has changed.
pub fn score_is(objective: &str, who: &str, n: Option<i32>) {
    let mut s = SCORES.write().unwrap_or_else(|e| e.into_inner());
    let s = s.get_or_insert_default();
    let key = (objective.to_owned(), who.to_owned());
    match n {
        Some(n) => _ = s.insert(key, n),
        None => _ = s.remove(&key),
    }
}

/// The scores of somebody are gone, or one of them.
pub fn forget(who: &str, objective: Option<&str>) {
    if anything_asked()
        && let Some(s) = SCORES.write().unwrap_or_else(|e| e.into_inner()).as_mut()
    {
        s.retain(|(o, w), _| w != who || objective.is_some_and(|x| x != o));
    }
}

/// An objective is gone with all its scores.
pub fn gone(objective: &str) {
    if asked(objective)
        && let Some(s) = SCORES.write().unwrap_or_else(|e| e.into_inner()).as_mut()
    {
        s.retain(|(o, _), _| o != objective);
    }
}

/// All of them, as when the world was loaded.
pub fn scores_are(all: FxHashMap<(String, String), i32>) {
    *SCORES.write().unwrap_or_else(|e| e.into_inner()) = Some(all);
}

fn score(objective: &str, who: &str) -> Option<i32> {
    locked(&SCORES).as_ref()?.get(&(objective.to_owned(), who.to_owned())).copied()
}

/// Chance for whoever has none of their own at hand.
pub fn dice() -> f32 {
    use std::cell::Cell;
    thread_local!(static STATE: Cell<u64> = Cell::new(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1));
    STATE.with(|s| {
        let mut x = s.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.set(x);
        (x >> 40) as f32 / (1u32 << 24) as f32
    })
}

// ---- reading ----

fn bare(v: &Json) -> &str {
    v.as_str().unwrap_or_default().trim_start_matches("minecraft:")
}

fn list(v: &Json) -> Vec<&Json> {
    match v {
        Json::Null => Vec::new(),
        Json::Array(a) => a.iter().collect(),
        v => vec![v],
    }
}

fn fields(j: &Json) -> impl Iterator<Item = (&str, &Json)> {
    j.as_object().into_iter().flatten().map(|(k, v)| (k.trim_start_matches("minecraft:"), v))
}

fn some(v: &Json) -> Option<&Json> {
    (!v.is_null()).then_some(v)
}

/// The numbers of what a name, a list or a tag stands for.
fn ids(v: &Json, registry: &str) -> Vec<u16> {
    let one = |v: &Json| match v.as_str().unwrap_or_default().strip_prefix('#') {
        Some(t) => data().tagged(registry, t.trim_start_matches("minecraft:")),
        None => match registry {
            "item" => data().item_id(bare(v)),
            "block" => data().block_id(bare(v)),
            "entity_type" => data().entity_id(bare(v)),
            "worldgen/biome" => data().biomes.iter().position(|b| b.trim_start_matches("minecraft:") == bare(v)).map(|i| i as u16),
            r => data().entry(r, bare(v)),
        }
        .into_iter()
        .collect(),
    };
    list(v).into_iter().flat_map(one).collect()
}

fn role(j: &Json) -> usize {
    match bare(j) {
        "attacker" | "killer" | "attacking_player" | "killer_player" => 1,
        "direct_attacker" | "direct_killer" => 2,
        _ => 0,
    }
}

fn odd<T>(what: &str, j: &Json, none: T) -> T {
    crate::note!("a data pack asks about something this server does not know: {what} {j}");
    none
}

pub fn cond(j: &Json) -> Cond {
    let all = |v: &Json| list(v).into_iter().map(cond).collect();
    match j {
        Json::Array(_) => return Cond::All(all(j)),
        Json::String(s) => return Cond::Named(s.clone()),
        _ => {}
    }
    // Before the format of 26.4 this was called `condition`.
    let kind = if j["type"].is_null() { &j["condition"] } else { &j["type"] };
    match bare(kind) {
        "all_of" => Cond::All(all(&j["terms"])),
        "any_of" => Cond::Any(all(&j["terms"])),
        "inverted" => Cond::Not(Box::new(cond(&j["term"]))),
        "reference" => Cond::Named(j["name"].as_str().unwrap_or_default().to_owned()),
        "entity_properties" => Cond::Who(role(&j["entity"]), being(&j["predicate"])),
        "survives_explosion" => Cond::Survives,
        "random_chance" => Cond::Chance(num(&j["chance"])),
        "random_chance_with_enchanted_bonus" => Cond::ChanceLooting(j["unenchanted_chance"].as_f64().unwrap_or(0.0) as f32, num(&j["enchanted_chance"])),
        "table_bonus" => Cond::Bonus(data().entry("enchantment", bare(&j["enchantment"])), list(&j["chances"]).iter().map(|c| c.as_f64().unwrap_or(0.0) as f32).collect()),
        "killed_by_player" => Cond::ByPlayer,
        "enchantment_active_check" => Cond::Active(j["active"] == true),
        "damage_source_properties" => Cond::Damage(harmed(&j["predicate"])),
        "match_tool" => Cond::Tool(thing(&j["predicate"])),
        "location_check" => Cond::Place(["offsetX", "offsetY", "offsetZ"].map(|k| j[k].as_i64().unwrap_or(0) as i32), place(&j["predicate"])),
        "match_block" => Cond::Block(ids(&j["blocks"], "block"), states(&j["state"])),
        "block_state_property" => Cond::Block(ids(&j["block"], "block"), states(&j["properties"])),
        "weather_check" => Cond::Weather(j["raining"].as_bool(), j["thundering"].as_bool()),
        "time_check" => Cond::Time(j["period"].as_i64(), bound(&j["value"], true), bound(&j["value"], false)),
        "int_value_check" | "float_value_check" | "value_check" => {
            let test = if j["test"].is_null() { &j["range"] } else { &j["test"] };
            Cond::Is(num(&j["value"]), bound(test, true), bound(test, false))
        }
        "entity_scores" => Cond::Scores(
            role(&j["entity"]),
            j["scores"].as_object().into_iter().flatten().map(|(k, v)| {
                ask_about(k);
                (k.clone(), bound(v, true), bound(v, false))
            }).collect(),
        ),
        what => odd(what, j, Cond::Never),
    }
}

/// One end of a range whose ends may be made in any way.
fn bound(j: &Json, low: bool) -> Num {
    let end = if j.is_object() && j["type"].is_null() { &j[if low { "min" } else { "max" }] } else { j };
    if end.is_null() { Num::Const(if low { f64::MIN } else { f64::MAX }) } else { num(end) }
}

pub fn num(j: &Json) -> Num {
    if let Some(n) = j.as_f64() {
        return Num::Const(n);
    }
    let part = |k: &str| Box::new(num(&j[k]));
    let to = |k: &str, or: f64| j[k].as_f64().unwrap_or(or);
    match bare(&j["type"]) {
        "constant" => num(&j["value"]),
        "uniform" => Num::Uniform(part("min"), part("max")),
        "binomial" => Num::Binomial(part("n"), part("p")),
        "sum" => Num::Sum(list(if j["terms"].is_null() { &j["summands"] } else { &j["terms"] }).into_iter().map(num).collect()),
        "score" => {
            let t = &j["target"];
            let whose = match (t["name"].as_str(), bare(&t["type"])) {
                (Some(n), _) => Whose::Name(n.to_owned()),
                (_, "context") => Whose::Role(role(&t["target"])),
                _ => Whose::Role(role(t)),
            };
            let o = j["score"].as_str().unwrap_or_default();
            ask_about(o);
            Num::Score(whose, o.to_owned(), to("scale", 1.0))
        }
        "storage" => match Path::read(j["path"].as_str().unwrap_or_default()) {
            Ok((p, _)) => Num::Kept(crate::packs::full(j["storage"].as_str().unwrap_or_default()), p),
            Err(_) => odd("path", j, Num::Const(0.0)),
        },
        "linear" => Num::Level(to("base", 0.0), to("per_level_above_first", 0.0)),
        // Without a kind of its own the number is the same on every level.
        "enchantment_level" => num(&j["amount"]),
        what => odd(what, j, Num::Const(0.0)),
    }
}

fn states(j: &Json) -> Vec<(String, Json)> {
    j.as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.clone())).collect()
}

fn harmed(j: &Json) -> Harmed {
    let tags = list(&j["tags"]).into_iter().map(|t| {
        let tag = t["id"].as_str().unwrap_or_default().trim_start_matches('#').trim_start_matches("minecraft:");
        (data().tagged("damage_type", tag), t["expected"].as_bool().unwrap_or(true))
    });
    Harmed { tags: tags.collect(), direct: some(&j["direct_entity"]).map(being), source: some(&j["source_entity"]).map(being), is_direct: j["is_direct"].as_bool() }
}

/// Data written as such, or as a text.
pub fn loose(j: &Json) -> Nbt {
    match j {
        Json::String(s) => crate::snbt::parse(s).map_or_else(|_| Nbt::from(s.as_str()), |n| n.0),
        j => tight(j),
    }
}

/// Numbers become the smallest kind that holds them, as when Mojang's reads data out of a file.
fn tight(j: &Json) -> Nbt {
    match j {
        Json::Object(o) => Compound(o.iter().map(|(k, v)| (k.clone(), tight(v))).collect()).into(),
        Json::Array(a) => a.iter().map(tight).collect::<Vec<_>>().into(),
        j => match j.as_i64() {
            Some(n) => i8::try_from(n).map(Nbt::Byte).or(i16::try_from(n).map(Nbt::Short)).or(i32::try_from(n).map(Nbt::Int)).unwrap_or(Nbt::Long(n)),
            None => crate::told::json(j),
        },
    }
}

pub fn being(j: &Json) -> Being {
    let ranges = |v: &Json, names: &[&str]| -> Vec<Range> { names.iter().map(|n| Range::read(&v[*n])).collect() };
    let mut out = Vec::new();
    for (k, v) in fields(j) {
        match k {
            "entity_type" | "type" => out.push(Trait::Kind(ids(v, "entity_type"))),
            "flags" => out.extend(fields(v).filter_map(|(k, v)| {
                let f = match k {
                    "is_on_ground" => Flag::Ground,
                    "is_on_fire" => Flag::Fire,
                    "is_sneaking" => Flag::Sneak,
                    "is_sprinting" => Flag::Sprint,
                    "is_swimming" => Flag::Swim,
                    "is_flying" => Flag::Fly,
                    "is_baby" => Flag::Baby,
                    "is_in_water" => Flag::Water,
                    "is_fall_flying" => Flag::Glide,
                    _ => return None,
                };
                Some(Trait::Flag(f, v.as_bool()?))
            })),
            "distance" => out.push(Trait::Far(ranges(v, &["x", "y", "z", "horizontal", "absolute"]).try_into().expect("five"))),
            "movement" => out.push(Trait::Moves(ranges(v, &["x", "y", "z", "speed", "horizontal_speed", "vertical_speed", "fall_distance"]).try_into().expect("seven"))),
            "location" => out.push(Trait::Place(place(v))),
            "stepping_on" => out.push(Trait::On(place(v))),
            "movement_affected_by" => out.push(Trait::Below(place(v))),
            "effects" => out.push(Trait::Effects(fields(v).filter_map(|(k, v)| Some((vs_data::ids::EFFECT_NAMES.iter().position(|n| *n == k)? as u8, v.clone()))).collect())),
            "nbt" => out.push(Trait::Data(loose(v))),
            "team" => out.push(Trait::Team(v.as_str().unwrap_or_default().to_owned())),
            "entity_tags" => out.push(Trait::Tags(["any_of", "all_of", "none_of"].map(|k| list(&v[k]).iter().filter_map(|t| Some(t.as_str()?.to_owned())).collect()))),
            "equipment" => out.push(Trait::Gear(fields(v).filter_map(|(g, v)| Some((gear(g)?, thing(v)))).collect())),
            "slots" => out.push(Trait::Slots(fields(v).map(|(s, v)| (s.to_owned(), thing(v))).collect())),
            "vehicle" => out.push(Trait::Vehicle(being(v))),
            "passenger" => out.push(Trait::Passenger(being(v))),
            "targeted_entity" => out.push(Trait::Target(being(v))),
            "periodic_tick" => out.push(Trait::Every(v.as_i64().unwrap_or(1).max(1) as i32)),
            "components" => out.push(Trait::Parts(fields(v).map(|(k, v)| (k.to_owned(), crate::told::json(v))).collect())),
            "type_specific/player" => player(v, &mut out),
            "type_specific/cube_mob" => out.push(Trait::Size(Range::read(&v["size"]))),
            "type_specific/sheep" => out.extend(v["sheared"].as_bool().map(Trait::Sheared)),
            "type_specific/raider" => out.extend(v["is_captain"].as_bool().map(Trait::Captain)),
            "type_specific/fishing_hook" => out.extend(v["in_open_water"].as_bool().map(Trait::OpenWater)),
            _ => out.push(odd(k, v, Trait::Never)),
        }
    }
    // What costs much comes last.
    out.sort_by_key(|t| match t {
        Trait::Kind(_) | Trait::Tags(_) | Trait::Flag(..) => 0,
        Trait::Data(_) => 3,
        Trait::LooksAt(_) | Trait::Vehicle(_) | Trait::Passenger(_) => 2,
        _ => 1,
    });
    Being(out)
}

fn player(v: &Json, out: &mut Vec<Trait>) {
    out.push(Trait::Kind(vec![vs_data::ids::entity::PLAYER]));
    for (k, v) in fields(v) {
        out.push(match k {
            "level" => Trait::Level(Range::read(v)),
            "food" => Trait::Food(Range::read(&v["level"]), Range::read(&v["saturation"])),
            "gamemode" => Trait::Mode(list(v).iter().filter_map(|m| Some(m.as_str()?.to_owned())).collect()),
            "stats" => Trait::Stats(list(v).iter().map(|s| {
                let dots = |j: &Json| crate::packs::full(j.as_str().unwrap_or_default()).replace(':', ".");
                (format!("{}:{}", dots(&s["type"]), dots(&s["stat"])), Range::read(&s["value"]))
            }).collect()),
            "recipes" => Trait::Recipes(fields(v).map(|(k, v)| (k.to_owned(), v == true)).collect()),
            "advancements" => Trait::Deeds(fields(v).flat_map(|(k, v)| match v {
                Json::Object(o) => o.iter().map(|(s, v)| (k.to_owned(), Some(s.clone()), *v == true)).collect(),
                v => vec![(k.to_owned(), None, *v == true)],
            }).collect()),
            "looking_at" => Trait::LooksAt(being(v)),
            "input" => {
                let all = ["forward", "backward", "left", "right", "jump", "sneak", "sprint"];
                Trait::Keys(all.iter().enumerate().filter_map(|(i, k)| Some((1 << i, v[*k].as_bool()?))).collect())
            }
            _ => odd(k, v, Trait::Never),
        });
    }
}

fn gear(name: &str) -> Option<Gear> {
    Some(match name {
        "mainhand" => Gear::Hand,
        "offhand" => Gear::OffHand,
        "head" => Gear::Head,
        "chest" => Gear::Chest,
        "legs" => Gear::Legs,
        "feet" => Gear::Feet,
        "body" => Gear::Body,
        "saddle" => Gear::Saddle,
        _ => return None,
    })
}

fn place(j: &Json) -> Place {
    let b = &j["block"];
    Place {
        spot: some(&j["position"]).map(|p| ["x", "y", "z"].map(|k| Range::read(&p[k]))),
        biomes: some(&j["biomes"]).map(|v| ids(v, "worldgen/biome")),
        structures: some(&j["structures"]).map(|v| list(v).into_iter().map(|s| bare(s).to_owned()).collect()),
        world: some(&j["dimension"]).map(|d| Dimension::named(bare(d))),
        smokey: j["smokey"].as_bool(),
        light: some(&j["light"]).map(|l| Range::read(&l["light"])),
        block: some(b).map(|b| (some(&b["blocks"]).map(|v| ids(v, "block")).unwrap_or_default(), states(&b["state"]), some(&b["nbt"]).map(loose))),
        fluid: some(&j["fluid"]).map(|f| ids(&f["fluids"], "fluid")),
        sky: j["can_see_sky"].as_bool(),
    }
}

pub fn thing(j: &Json) -> Thing {
    Thing {
        kinds: some(&j["items"]).map(|v| ids(v, "item")),
        count: some(&j["count"]).map(Range::read),
        exact: fields(&j["components"]).map(|(k, v)| (k.to_owned(), crate::told::settled(k, crate::told::json(v)))).collect(),
        loose: fields(&j["predicates"]).map(|(k, v)| (k.to_owned(), v.clone())).collect(),
    }
}

// ---- checking ----

impl Num {
    pub fn value(&self, s: &Scene, r: Luck) -> f64 {
        match self {
            Num::Const(n) => *n,
            Num::Uniform(a, b) => {
                let (a, b) = (a.value(s, r), b.value(s, r));
                if a >= b { a } else { a + (b - a) * r() as f64 }
            }
            Num::Binomial(n, p) => {
                let (n, p) = (n.value(s, r) as i32, p.value(s, r) as f32);
                (0..n).filter(|_| r() < p).count() as f64
            }
            Num::Score(whose, o, scale) => {
                let n = match whose {
                    Whose::Name(n) => score(o, n),
                    Whose::Role(i) => s.who[*i].and_then(|e| score(o, &crate::score::holder_name(e))),
                };
                n.unwrap_or(0) as f64 * scale
            }
            Num::Kept(k, p) => {
                let all = locked(&KEPT);
                all.get(k).and_then(|c| p.get(c).first().and_then(|n| n.as_float().or(n.as_int().map(|i| i as f64)))).unwrap_or(0.0)
            }
            Num::Level(base, more) => match looting(s) {
                0 => 0.0,
                n => base + more * (n - 1) as f64,
            },
            Num::Sum(l) => l.iter().map(|n| n.value(s, r)).sum(),
        }
    }
}

fn looting(s: &Scene) -> i32 {
    if let Some(l) = s.level {
        return l;
    }
    let known = s.known[1].map_or(0, |w| w.looting);
    s.who[1].filter(|e| e.living.is_some()).map_or(known, |e| e.gear(Gear::Hand).enchantment_named("looting"))
}

impl Cond {
    pub fn fits(&self, s: &Scene, r: Luck) -> bool {
        match self {
            Cond::All(l) => l.iter().all(|c| c.fits(s, r)),
            Cond::Any(l) => l.iter().any(|c| c.fits(s, r)),
            Cond::Not(c) => !c.fits(s, r),
            Cond::Named(n) => named(n).is_some_and(|c| c.fits(s, r)),
            // Without conditions it still has to be there.
            Cond::Who(i, b) => b.at(s, *i),
            Cond::Survives => s.blast.is_none_or(|b| r() <= 1.0 / b),
            Cond::Chance(n) => {
                let n = n.value(s, r) as f32;
                r() < n
            }
            Cond::ChanceLooting(none, some) => {
                let n = if looting(s) > 0 { some.value(s, r) as f32 } else { *none };
                r() < n
            }
            Cond::Bonus(e, l) => {
                let n = s.tool.map_or(0, |t| t.enchantment(*e)) as usize;
                l.get(n.min(l.len().saturating_sub(1))).is_some_and(|c| r() < *c)
            }
            Cond::ByPlayer => s.by_player,
            Cond::Active(v) => s.active == Some(*v),
            Cond::Damage(h) => {
                let Some(d) = s.damage else { return false };
                h.tags.iter().all(|(t, want)| t.contains(&(d as u16)) == *want)
                    && h.direct.as_ref().is_none_or(|b| b.at(s, 2))
                    && h.source.as_ref().is_none_or(|b| b.at(s, 1))
                    && h.is_direct.is_none_or(|want| (s.who[1].map(|e| e.id) == s.who[2].map(|e| e.id)) == want)
            }
            Cond::Tool(t) => s.tool.is_some_and(|i| t.is(i)),
            Cond::Place(by, p) => p.is(s.w, [s.at[0] + by[0] as f64, s.at[1] + by[1] as f64, s.at[2] + by[2] as f64]),
            Cond::Block(b, p) => {
                let st = s.state.unwrap_or_else(|| s.w.get(block_at(s.at)));
                b.contains(&st.block()) && has_states(st, p)
            }
            Cond::Weather(rain, thunder) => rain.is_none_or(|v| (s.w.env.rain > 0.2) == v) && thunder.is_none_or(|v| (s.w.env.rain * s.w.env.thunder > 0.9) == v),
            Cond::Time(period, a, b) => {
                let t = period.map_or(s.w.env.day_time, |p| s.w.env.day_time.rem_euclid(p.max(1))) as f64;
                (a.value(s, r)..=b.value(s, r)).contains(&t)
            }
            Cond::Is(n, a, b) => {
                let n = n.value(s, r);
                n >= a.value(s, r) && n <= b.value(s, r)
            }
            Cond::Scores(i, l) => s.who[*i].is_some_and(|e| {
                let name = crate::score::holder_name(e);
                l.iter().all(|(o, a, b)| score(o, &name).is_some_and(|n| n as f64 >= a.value(s, r) && n as f64 <= b.value(s, r)))
            }),
            Cond::Never => false,
        }
    }
}

fn has_states(s: State, want: &[(String, Json)]) -> bool {
    let info = s.block_info();
    want.iter().all(|(k, v)| {
        let Some((p, n)) = info.properties(s).find(|(p, _)| vs_data::ids::Prop::NAMES[*p as usize] == k) else { return false };
        let now = info.value_name(p, n);
        match v {
            Json::Object(_) => {
                let of = |k: &str| v[k].as_str().and_then(|s| s.parse::<i32>().ok()).or(v[k].as_i64().map(|n| n as i32));
                now.parse::<i32>().is_ok_and(|n| of("min").is_none_or(|a| n >= a) && of("max").is_none_or(|b| n <= b))
            }
            Json::String(s) => now == *s,
            v => now == v.to_string(),
        }
    })
}

impl Place {
    fn is(&self, w: &World, at: V3) -> bool {
        let p: BlockPos = block_at(at);
        if self.spot.as_ref().is_some_and(|s| (0..3).any(|i| !s[i].has(at[i]))) || self.world.is_some_and(|d| d != Some(w.env.dimension)) {
            return false;
        }
        let there = w.loaded(p);
        if self.biomes.as_ref().is_some_and(|b| !there || !b.contains(&(w.biome(p) as u16))) || self.structures.as_ref().is_some_and(|l| !there || !l.iter().any(|n| w.in_structure_named(n, p))) {
            return false;
        }
        if self.smokey.is_some_and(|v| !there || crate::blocks::hive::smoky(w, p) != v) || self.light.is_some_and(|l| !there || !l.has(w.raw_brightness(p, w.env.sky_darken()) as f64)) {
            return false;
        }
        if let Some((blocks, states, data)) = &self.block {
            let s = w.get(p);
            if !there || !blocks.is_empty() && !blocks.contains(&s.block()) || !has_states(s, states) {
                return false;
            }
            if let Some(d) = data
                && !w.block_entity_ref(p).is_some_and(|e| holds(&crate::save::chunk::save_block_entity(e, p).into(), d))
            {
                return false;
            }
        }
        if let Some(f) = &self.fluid
            && (!there || !f.contains(&fluid_of(w.get(p))))
        {
            return false;
        }
        self.sky.is_none_or(|v| there && w.sees_sky(p) == v)
    }
}

/// The number of the fluid in a block, as Mojang counts them.
fn fluid_of(s: State) -> u16 {
    let i = s.info();
    let name = match (i.fluid, i.source) {
        (0, _) => "empty",
        (1, true) => "water",
        (1, false) => "flowing_water",
        (_, true) => "lava",
        (_, false) => "flowing_lava",
    };
    data().entry("fluid", name).unwrap_or(0)
}

/// Everything known about an entity, players included.
pub fn all_of(w: &World, e: &Entity) -> Nbt {
    let mut c = crate::paper::in_full(w, e).unwrap_or_else(|| crate::save::entity::save_common(e));
    c.remove("living");
    if let Some(l) = &e.living {
        c.set("AbsorptionAmount", l.absorption);
        c.set("HurtTime", l.hurt_time as i16);
        c.set("DeathTime", l.death_time as i16);
        let one = |x: &crate::entity::living::Effect| {
            let name = data().entries("mob_effect").get(x.kind as usize).map_or("", String::as_str);
            let mut c = Compound::new().with("id", crate::packs::full(name.trim_start_matches("minecraft:")).as_str()).with("duration", x.time).with("show_icon", x.visible);
            // What is as usual is left out.
            if x.level != 0 {
                c.set("amplifier", x.level as i8);
            }
            if x.ambient {
                c.set("ambient", true);
            }
            if !x.visible {
                c.set("show_particles", false);
            }
            Nbt::from(c)
        };
        if !l.effects.is_empty() {
            c.set("active_effects", l.effects.iter().map(one).collect::<Vec<_>>());
        }
        if let Some(p) = l.sleeping {
            c.set("sleeping_pos", Nbt::IntArray(vec![p.x, p.y, p.z]));
        }
    }
    if let Some(p) = e.player() {
        crate::save::entity::of_player(p, &mut c);
        crate::paper::gear(e, &mut c);
        c.set("SleepTimer", p.sleep as i16);
        c.set("Dimension", w.env.dimension.name());
        let fly = Compound::new().with("flying", p.flying).with("mayfly", p.mode.may_fly() || p.let_fly).with("instabuild", p.mode == crate::player::Mode::Creative);
        c.set("abilities", fly.with("invulnerable", matches!(p.mode, crate::player::Mode::Creative | crate::player::Mode::Spectator)).with("flySpeed", p.speeds[0]).with("walkSpeed", p.speeds[1]));
        if !e.gear(Gear::Hand).is_empty() {
            c.set("SelectedItem", crate::told::nbt(e.gear(Gear::Hand)));
        }
    }
    c.remove(crate::save::OWN);
    // A name that is nothing but words is only those words.
    if let Some(Nbt::Compound(n)) = c.get("CustomName")
        && n.0.len() == 1
        && let Some(t) = n.str("text").map(str::to_owned)
    {
        c.set("CustomName", t.as_str());
    }
    loose_things(w, e, &mut c);
    c.into()
}

/// What Mojang's files say about things that are no creatures.
fn loose_things(w: &World, e: &Entity, c: &mut Compound) {
    use crate::entity::Body;
    use crate::save::Save as _;
    let uuid = |i: Option<i32>| i.and_then(|i| w.whoever(i)).map(|o| o.uuid.save());
    match &e.body {
        Body::Item(i) => {
            for (k, n) in [("Health", i.health), ("Age", i.age), ("PickupDelay", i.delay)] {
                c.set(k, n as i16);
            }
            i.thrower.into_iter().for_each(|u| c.set("Thrower", u.save()));
            i.owner.into_iter().for_each(|u| c.set("Owner", u.save()));
            if !i.stack.is_empty() {
                c.set("Item", crate::told::nbt(&i.stack));
            }
        }
        Body::Xp(o) => {
            for (k, n) in [("Health", o.health), ("Age", o.age), ("Value", o.value)] {
                c.set(k, n as i16);
            }
            c.set("Count", o.count);
        }
        Body::Tnt(t) => {
            c.set("fuse", t.fuse as i16);
            c.set("block_state", crate::block_entity::state_short(t.state));
            if t.power != 4.0 {
                c.set("explosion_power", t.power);
            }
            uuid(t.owner).into_iter().for_each(|u| c.set("owner", u));
        }
        Body::Falling(f) => {
            c.set("BlockState", crate::block_entity::state_short(f.state));
            c.set("Time", f.time);
            c.set("DropItem", f.drops);
            c.set("HurtEntities", f.hurts.is_some());
            c.set("FallHurtAmount", f.hurts.map_or(0.0, |h| h.0));
            c.set("FallHurtMax", f.hurts.map_or(40, |h| h.1));
            c.set("CancelDrop", f.breaks);
        }
        Body::Shot(s) => {
            if !s.item.is_empty() {
                c.set(crate::entity::shot::item_key(e.kind), crate::told::nbt(&s.item));
            }
            uuid(s.owner).into_iter().for_each(|u| c.set("Owner", u));
            s.as_arrow(e.kind, c);
        }
        _ => {}
    }
}

impl Being {
    /// `from` is where distances count from.
    pub fn is(&self, w: &World, e: &Entity, from: V3) -> bool {
        self.0.iter().all(|t| t.is(w, e, from))
    }

    /// The same for one of a scene, who may not be at hand any more.
    fn at(&self, s: &Scene, i: usize) -> bool {
        match (s.who[i], s.known[i]) {
            (Some(e), _) => self.is(s.w, e, s.at),
            (None, Some(k)) => self.0.iter().all(|t| match t {
                Trait::Kind(l) => l.contains(&k.kind),
                Trait::Flag(Flag::Fire, v) => k.on_fire == *v,
                Trait::Flag(Flag::Baby, v) => k.baby == *v,
                Trait::Size(r) => r.has(k.size as f64),
                Trait::Sheared(v) => k.sheared == *v,
                Trait::Captain(v) => k.captain == *v,
                _ => false,
            }),
            _ => false,
        }
    }
}

/// What a player looks at, up to a hundred blocks away.
pub fn looked_at<'a>(w: &'a World, e: &Entity) -> Option<&'a Entity> {
    let from = e.eyes();
    let by = crate::geo::scale(crate::entity::look_vector(e.yaw, e.pitch), 100.0);
    let to = crate::geo::add(from, by);
    let area: [f64; 6] = std::array::from_fn(|i| if i < 3 { from[i].min(to[i]) - 1.0 } else { from[i - 3].max(to[i - 3]) + 1.0 });
    let hit = |o: &Entity| crate::geo::clip(std::iter::once(o.aabb()), from, to).map(|h| h.0);
    let ids = w.entities.find(&area, |o| o.id != e.id && !o.is_spectator());
    let near = ids.into_iter().filter_map(|i| w.entities.get(i)).filter_map(|o| Some((hit(o)?, o))).min_by(|a, b| a.0.total_cmp(&b.0))?.1;
    crate::combat::sees(w, e, near).then_some(near)
}

impl Trait {
    fn is(&self, w: &World, e: &Entity, from: V3) -> bool {
        let p = e.player();
        match self {
            Trait::Kind(l) => l.contains(&e.kind),
            Trait::Flag(f, want) => {
                let is = match f {
                    Flag::Ground => e.on_ground,
                    Flag::Fire => e.fire > 0,
                    Flag::Sneak => e.flags.sneaking,
                    Flag::Sprint => e.flags.sprinting,
                    Flag::Swim => e.flags.swimming,
                    Flag::Fly => e.flags.gliding || p.is_some_and(|p| p.flying),
                    Flag::Baby => e.is_baby(),
                    Flag::Water => e.in_water(),
                    Flag::Glide => e.flags.gliding,
                };
                is == *want
            }
            Trait::Far([x, y, z, flat, all]) => {
                let d: V3 = std::array::from_fn(|i| (e.pos[i] - from[i]).abs());
                x.has(d[0]) && y.has(d[1]) && z.has(d[2]) && flat.has(d[0].hypot(d[2])) && all.has(dist2(e.pos, from).sqrt())
            }
            Trait::Moves(r) => {
                // By the second, and players by what they told of.
                let v = p.map_or(e.vel, |p| p.known_move).map(|v| v * 20.0);
                let all = [v[0], v[1], v[2], (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt(), v[0].hypot(v[2]), v[1].abs(), e.fall];
                r.iter().zip(all).all(|(r, v)| r.all() || r.has(v))
            }
            Trait::Place(l) => l.is(w, e.pos),
            // A hair below the feet.
            Trait::On(l) => e.on_ground && l.is(w, [e.pos[0], e.pos[1] - 1.0e-5, e.pos[2]]),
            Trait::Below(l) => l.is(w, [e.pos[0], e.pos[1] - 0.5, e.pos[2]]),
            Trait::Effects(l) => l.iter().all(|(k, v)| {
                e.effect(*k).is_some_and(|x| {
                    let is = |k: &str, n: bool| v[k].as_bool().is_none_or(|w| w == n);
                    Range::read(&v["amplifier"]).has(x.level as f64) && Range::read(&v["duration"]).has(x.time as f64) && is("ambient", x.ambient) && is("visible", x.visible)
                })
            }),
            Trait::Data(n) => holds(&all_of(w, e), n),
            Trait::Team(t) => w.team_of(e).is_some_and(|o| o.name == *t),
            Trait::Tags([any, all, none]) => {
                let has = |t: &String| e.tags.contains(t);
                (any.is_empty() || any.iter().any(has)) && all.iter().all(has) && !none.iter().any(has)
            }
            Trait::Gear(l) => e.living.is_some() && l.iter().all(|(g, t)| t.is(e.gear(*g))),
            Trait::Slots(l) => l.iter().all(|(s, t)| crate::command::in_slots(e, s).iter().any(|i| t.is(i))),
            Trait::Vehicle(b) => e.vehicle.and_then(|v| w.entities.get(v)).is_some_and(|v| b.is(w, v, from)),
            Trait::Passenger(b) => e.riders.iter().filter_map(|r| w.entities.get(*r)).any(|r| b.is(w, r, from)),
            Trait::Target(b) => crate::entity::mob::of(e).and_then(|m| w.entities.get(m.target?)).is_some_and(|t| b.is(w, t, from)),
            Trait::Every(n) => e.ticks % n == 0,
            Trait::Parts(l) => {
                let look = e.sketch().look;
                let all = all_of(w, e);
                l.iter().all(|(k, v)| {
                    let n = Nbt::as_str(v).map(|v| v.trim_start_matches("minecraft:"));
                    match k.as_str() {
                        "custom_name" => e.name.as_ref().is_some_and(|n| alike(n, v)),
                        "custom_data" => all.as_compound().and_then(|c| c.get("data")).is_some_and(|d| alike(d, v)),
                        _ if n.is_some_and(|n| n == look) => true,
                        k => {
                            let key = k.rsplit('/').next().unwrap_or(k);
                            all.as_compound().and_then(|c| c.get(key)).is_some_and(|d| alike(d, v))
                        }
                    }
                })
            }
            Trait::Level(r) => p.is_some_and(|p| r.has(p.xp_level as f64)),
            Trait::Food(a, b) => p.is_some_and(|p| a.has(p.food.level as f64) && b.has(p.food.saturation as f64)),
            Trait::Mode(l) => p.is_some_and(|p| l.is_empty() || l.contains(&format!("{:?}", p.mode).to_lowercase())),
            Trait::Stats(l) => p.is_some_and(|p| l.iter().all(|(n, r)| crate::stats::Stat::named(n).is_some_and(|s| r.has(p.counts.value(s) as f64)))),
            Trait::Recipes(l) => p.is_some_and(|p| l.iter().all(|(n, want)| crate::book::knows_making(&p.book, n) == *want)),
            Trait::Deeds(l) => p.is_some_and(|p| l.iter().all(|(n, step, want)| crate::advance::find(n).is_some_and(|a| p.feats.stands(a, step.as_deref()) == Some(*want)))),
            Trait::LooksAt(b) => looked_at(w, e).is_some_and(|o| b.is(w, o, e.pos)),
            Trait::Keys(l) => p.is_some_and(|p| l.iter().all(|(k, want)| (p.keys & k != 0) == *want)),
            Trait::Size(r) => crate::entity::mob::of(e).is_some_and(|m| r.has(m.size as f64)),
            Trait::Sheared(v) => e.sketch().sheared == *v,
            Trait::Captain(v) => e.sketch().captain == *v,
            Trait::OpenWater(v) => crate::entity::shot::in_open_water(e) == Some(*v),
            Trait::Never => false,
        }
    }
}

/// Equal as far as anybody can tell: numbers of any size, and plain texts written in either way.
pub fn alike(a: &Nbt, b: &Nbt) -> bool {
    let n = |n: &Nbt| n.as_float().or(n.as_int().map(|i| i as f64));
    let text = |n: &Nbt| match n {
        Nbt::String(s) => Some(s.trim_start_matches("minecraft:").to_owned()),
        Nbt::Compound(c) if c.0.len() == 1 => c.str("text").map(str::to_owned),
        _ => None,
    };
    if let (Some(a), Some(b)) = (n(a), n(b)) {
        return (a - b).abs() < 1e-6;
    }
    if let (Some(a), Some(b)) = (text(a), text(b)) {
        return a == b;
    }
    match (a, b) {
        (Nbt::Compound(a), Nbt::Compound(b)) => {
            let get = |c: &Compound, k: &str| c.entries().find(|e| e.0.trim_start_matches("minecraft:") == k.trim_start_matches("minecraft:")).map(|e| e.1.clone());
            a.0.len() == b.0.len() && a.entries().all(|(k, v)| get(b, k).is_some_and(|w| alike(v, &w)))
        }
        (Nbt::List(a), Nbt::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| alike(a, b)),
        _ => a == b,
    }
}

/// A component of an item in the words of Mojang's files, whether it has it of its own or like all of its kind.
pub fn part(s: &Stack, name: &str) -> Option<Nbt> {
    let full = crate::packs::full(name);
    let all = crate::told::nbt(s);
    if let Some(c) = all.compound("components") {
        if let Some(v) = c.get(&full).or_else(|| c.get(name)) {
            return Some(v.clone());
        }
        if c.get(&format!("!{full}")).is_some() {
            return None;
        }
    }
    let v = &s.info().components[&full];
    (!v.is_null()).then(|| crate::told::settled(name, crate::told::json(v)))
}

impl Thing {
    pub fn is(&self, s: &Stack) -> bool {
        // An empty place is air.
        let kind = if s.is_empty() { 0 } else { s.item };
        self.kinds.as_ref().is_none_or(|k| k.contains(&kind))
            && self.count.is_none_or(|r| r.has(if s.is_empty() { 0 } else { s.count } as f64))
            && self.exact.iter().all(|(k, v)| part(s, k).is_some_and(|p| alike(&p, v)))
            && self.loose.iter().all(|(k, v)| partly(s, k, v))
    }
}

/// `predicates` of an item: what a component has to be like.
pub fn partly(s: &Stack, name: &str, v: &Json) -> bool {
    match name {
        "damage" => {
            let (d, most) = (s.damage(), s.max_damage());
            most > 0 && Range::read(&v["damage"]).has(d as f64) && Range::read(&v["durability"]).has((most - d) as f64)
        }
        "enchantments" | "stored_enchantments" => {
            let Some(on) = part(s, name) else { return list(v).is_empty() };
            let on: Vec<(Option<u16>, i64)> = on.as_compound().into_iter().flat_map(|c| c.compound("levels").unwrap_or(c).entries().collect::<Vec<_>>()).filter_map(|(k, n)| Some((data().entry("enchantment", k.trim_start_matches("minecraft:")), n.as_int()?))).collect();
            list(v).iter().all(|w| {
                let r = Range::read(&w["levels"]);
                let want = some(&w["enchantments"]).map(|e| ids(e, "enchantment"));
                on.iter().any(|(e, n)| r.has(*n as f64) && want.as_ref().is_none_or(|l| e.is_some_and(|e| l.contains(&e))))
            })
        }
        "potion_contents" => part(s, name).is_some_and(|p| {
            let has = p.as_str().map(str::to_owned).or(p.as_compound().and_then(|c| c.str("potion")).map(str::to_owned)).unwrap_or_default();
            let want = some(&v["potions"]).unwrap_or(v);
            list(want).iter().any(|w| bare(w) == has.trim_start_matches("minecraft:"))
        }),
        _ => part(s, name).is_some_and(|p| {
            let want = loose(v);
            matches!(&want, Nbt::Compound(c) if c.0.is_empty()) || holds(&p, &want) || alike(&p, &want)
        }),
    }
}

/// An item as commands describe it: `*[custom_data~{a:1b},count>=…]`, `#logs`, `stick[damage=3|damage=4]`.
pub struct Wanted {
    kinds: Option<Vec<u16>>,
    /// All of these, and of each any one.
    tests: Vec<Vec<(bool, String, Option<(bool, Nbt)>)>>,
}

impl Wanted {
    /// Reads one, and gives back what comes after it.
    pub fn read(text: &str) -> Result<(Self, &str), String> {
        let end = text.find([' ', '[']).unwrap_or(text.len());
        let name = &text[..end];
        let kinds = if name == "*" { None } else { Some(ids(&Json::String(name.to_owned()), "item")) };
        if kinds.as_ref().is_some_and(Vec::is_empty) {
            return Err(format!("Unknown item: {name}"));
        }
        let mut rest = &text[end..];
        let mut tests = Vec::new();
        if let Some(r) = rest.strip_prefix('[') {
            rest = r.trim_start();
            while !rest.starts_with(']') {
                let mut any = Vec::new();
                loop {
                    let not = rest.starts_with('!');
                    rest = rest.trim_start_matches('!').trim_start();
                    let end = rest.find(['=', '~', '|', ',', ']', ' ']).ok_or("Missing ]")?;
                    let name = rest[..end].trim_start_matches("minecraft:").to_owned();
                    rest = rest[end..].trim_start();
                    let how = rest.chars().next().filter(|c| matches!(c, '=' | '~'));
                    let mut want = None;
                    if let Some(c) = how {
                        let (v, r) = crate::snbt::parse(rest[1..].trim_start())?;
                        (want, rest) = (Some((c == '~', if c == '~' { v } else { crate::told::settled(&name, v) })), r.trim_start());
                    }
                    any.push((not, name, want));
                    match rest.strip_prefix('|') {
                        Some(r) => rest = r.trim_start(),
                        None => break,
                    }
                }
                tests.push(any);
                rest = rest.strip_prefix(',').map_or(rest, str::trim_start);
                if rest.is_empty() {
                    return Err("Missing ]".into());
                }
            }
            rest = &rest[1..];
        }
        Ok((Self { kinds, tests }, rest.trim_start()))
    }

    pub fn is(&self, s: &Stack) -> bool {
        if s.is_empty() || self.kinds.as_ref().is_some_and(|k| !k.contains(&s.item)) {
            return false;
        }
        self.tests.iter().all(|any| {
            any.iter().any(|(not, name, want)| {
                let yes = match (name.as_str(), want) {
                    ("count", Some((_, v))) => match v {
                        Nbt::Compound(c) => {
                            let of = |k: &str, or: i64| c.int(k).unwrap_or(or);
                            (of("min", i64::MIN)..=of("max", i64::MAX)).contains(&(s.count as i64))
                        }
                        v => v.as_int() == Some(s.count as i64),
                    },
                    (n, None) => part(s, n).is_some(),
                    (n, Some((false, v))) => part(s, n).is_some_and(|p| alike(&p, v)),
                    ("custom_data", Some((true, v))) => part(s, name).is_some_and(|p| holds(&p, &if let Nbt::String(s) = v { loose(&Json::String(s.clone())) } else { v.clone() })),
                    (n, Some((true, v))) => partly(s, n, &crate::told::as_json(v)),
                };
                yes != *not
            })
        })
    }
}

/// For those that hold on to one.
pub type Shared = Arc<Cond>;

#[test]
fn conditions() {
    crate::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1")).unwrap();
    let j = |t: &str| serde_json::from_str::<Json>(t).unwrap();
    let mut s = Stack::new(data().item_id("stick").unwrap(), 5);
    let is = |s: &Stack, t: &str| thing(&j(t)).is(s);
    assert!(is(&s, r##"{"items":"minecraft:stick","count":{"min":2}}"##) && !is(&s, r#"{"items":["stone"]}"#) && !is(&s, r#"{"count":4}"#));
    assert!(is(&s, r#"{"components":{"minecraft:max_stack_size":64}}"#) && !is(&s, r#"{"components":{"minecraft:max_stack_size":16}}"#));
    assert!(is(&Stack::EMPTY, r#"{"items":"minecraft:air"}"#) && !is(&s, r#"{"items":"minecraft:air"}"#));
    s = crate::snbt::item("stick", "custom_data={a:1b,b:{c:2}},custom_name=\"Hi\"]").unwrap().0;
    assert!(is(&s, r#"{"predicates":{"minecraft:custom_data":"{b:{c:2}}"}}"#) && !is(&s, r#"{"predicates":{"minecraft:custom_data":"{b:{c:3}}"}}"#));
    assert!(is(&s, r#"{"components":{"minecraft:custom_name":"Hi"}}"#));
    let w = |s: &Stack, t: &str| Wanted::read(t).unwrap().0.is(s);
    assert!(w(&s, "*[custom_data~{a:1b}]") && !w(&s, "*[custom_data={a:1b}]") && w(&s, "stick[!damage,custom_data~{a:2b}|custom_name] rest"));
    assert!(!w(&s, "stone") && w(&s, "*[count={max:3}]") && Wanted::read("*[a").is_err());
    let sword = crate::snbt::item("diamond_sword", "enchantments={looting:3}]").unwrap().0;
    assert!(is(&sword, r#"{"predicates":{"minecraft:enchantments":[{"enchantments":"minecraft:looting","levels":{"min":2}}]}}"#));
    assert!(!is(&sword, r#"{"predicates":{"minecraft:enchantments":[{"enchantments":"minecraft:silk_touch","levels":{"min":1}}]}}"#));
}
