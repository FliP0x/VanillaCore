//! Loot tables: what blocks, mobs and chests give.

use crate::enchant;
use crate::feature::shuffle;
use crate::item::{Stack, Value};
use crate::pos::{BlockPos, PosExt};
use crate::world::World;
use rustc_hash::FxHashMap;
use serde_json::Value as Json;
use std::path::Path;
use std::sync::OnceLock;
use vs_data::ids::{Prop, component, item};
use vs_data::{DataError, State, data};

use vs_math::random::{LegacyRandom, RandomSource, XoroshiroRandom};

/// Ids of the entity types that a tag or a single name stands for.
type Ids = Vec<u16>;

#[derive(Debug)]
pub(crate) enum Test {
    All(Vec<Test>),
    Any(Vec<Test>),
    Not(Box<Test>),
    Block(Vec<u16>, Vec<(Prop, u8)>),
    BlockAt([i32; 3], Vec<u16>, Vec<(Prop, u8)>),
    Survives,
    Chance(f32),
    /// Without the enchantment; first level; every level after that.
    ChanceLooting(f32, f32, f32),
    Bonus(Option<u16>, Vec<f32>),
    ToolIs(Ids),
    ToolHas(Option<u16>),
    /// Music discs.
    ToolPlays,
    Biome(u8),
    /// A campfire burns below.
    Smokey,
    /// The entity must exist and fulfil all of these.
    Who(Role, Vec<Trait>),
    ByPlayer,
    Damage(Vec<(String, bool)>, Vec<(Role, Vec<Trait>)>),
    /// Something this server cannot check yet.
    Unknown,
}

#[derive(Clone, Copy, Debug)]
pub enum Role {
    This,
    Attacker,
    Direct,
}

#[derive(Debug)]
pub(crate) enum Trait {
    Is(Ids),
    OnFire(bool),
    Baby(bool),
    Rides(Ids),
    Size(i32, i32),
    /// Component value such as a wool colour or variant.
    Look(String),
    Sheared(bool),
    Captain(bool),
    OpenWater(bool),
    SmeltsLoot,
    Unknown,
}

#[derive(Clone, Debug)]
enum Num {
    Const(f32),
    Uniform(f32, f32),
    Binomial(i32, f32),
}

#[derive(Debug)]
enum Formula {
    Ore,
    Uniform(i32),
    Binomial(i32, f32),
}

#[derive(Debug)]
enum Change {
    Count(Num, bool),
    Decay,
    Bonus(Option<u16>, Formula),
    Limit(i32, i32),
    CopyState(Vec<String>),
    CopyComponents,
    Looting(Num, i32),
    Smelt,
    Damage(Num),
    /// One enchantment out of these, or of all.
    EnchantAny(Vec<u16>, bool),
    /// As at an enchanting table with so many levels.
    Enchant(Num, Vec<u16>),
    Enchantments(Vec<(u16, Num)>),
    /// Material and pattern.
    Trim(u16, u16),
    Potion(u16),
    Stew(Vec<(u16, Num)>),
    Horn(Vec<u16>),
    Omen(Num),
    /// Maps that lead somewhere.
    Quest(crate::maps::Quest),
    /// Throws away what did not become a map.
    OnlyMaps,
    Unknown,
}

type Changes = Vec<(Option<Test>, Change)>;

#[derive(Debug)]
struct Entry {
    test: Option<Test>,
    changes: Changes,
    weight: i32,
    quality: i32,
    kind: What,
}

#[derive(Debug)]
enum What {
    Item(u16),
    First(Vec<Entry>),
    Table(String),
    /// All the items of a tag, each as an entry of its own.
    Tag(Vec<u16>),
    Dynamic,
    Nothing,
}

#[derive(Debug)]
struct Pool {
    test: Option<Test>,
    changes: Changes,
    rolls: Num,
    entries: Vec<Entry>,
}

#[derive(Debug)]
pub struct Table {
    /// Name of the random sequence.
    sequence: String,
    changes: Changes,
    pools: Vec<Pool>,
}

/// What a table may want to know about an entity.
#[derive(Clone, Copy, Debug, Default)]
pub struct Who {
    pub kind: u16,
    pub on_fire: bool,
    pub baby: bool,
    pub vehicle: Option<u16>,
    pub size: i32,
    pub look: &'static str,
    pub sheared: bool,
    pub captain: bool,
    pub looting: i32,
    pub smelts: bool,
}

/// The circumstances under which loot is made.
#[derive(Default)]
pub struct Case<'a> {
    pub state: State,
    pub pos: BlockPos,
    pub tool: Option<&'a Stack>,
    pub explosion: Option<f32>,
    pub this: Option<Who>,
    pub attacker: Option<Who>,
    pub direct: Option<Who>,
    pub by_player: bool,
    pub damage: Option<u8>,
    pub luck: f32,
    /// A fishing hook with enough water around it.
    pub open_water: bool,
    /// Components of the block entity that its item keeps.
    pub kept: Vec<(u8, Value)>,
    pub dynamic: Vec<Stack>,
}

static TABLES: OnceLock<FxHashMap<String, Table>> = OnceLock::new();
static BLOCKS: OnceLock<Vec<Option<&'static Table>>> = OnceLock::new();

/// All tables, for completing commands.
pub fn names() -> impl Iterator<Item = &'static str> {
    tables().keys().map(String::as_str)
}

fn tables() -> &'static FxHashMap<String, Table> {
    TABLES.get().expect("loot tables are loaded at startup")
}

/// Reads all tables below `root`, the folder with `datagen`. Needs the game data.
pub fn load(root: &Path) -> Result<(), DataError> {
    if TABLES.get().is_some() {
        return Ok(());
    }
    let base = root.join("datagen/generated/data/minecraft/loot_table");
    let mut all = FxHashMap::default();
    let mut folders = vec![base.clone()];
    while let Some(dir) = folders.pop() {
        let io = |e| DataError::Io(dir.display().to_string(), e);
        for f in std::fs::read_dir(&dir).map_err(io)? {
            let path = f.map_err(io)?.path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.strip_prefix(&base).unwrap_or(&path).with_extension("").to_string_lossy().replace('\\', "/");
            let text = std::fs::read(&path).map_err(io)?;
            let json: Json = serde_json::from_slice(&text).map_err(|e| DataError::Json(name.clone(), e))?;
            all.insert(name, table(&json));
        }
    }
    let _ = TABLES.set(all);
    let of = |b: &vs_data::BlockInfo| tables().get(&format!("blocks/{}", b.loot));
    let _ = BLOCKS.set(data().blocks.iter().map(of).collect());
    Ok(())
}

fn bare(v: &Json) -> &str {
    let s = v.as_str().unwrap_or_default();
    s.strip_prefix("minecraft:").unwrap_or(s)
}

/// Json fields that may hold one thing or a list of them.
fn list(v: &Json) -> Vec<&Json> {
    match v {
        Json::Null => Vec::new(),
        Json::Array(a) => a.iter().collect(),
        v => vec![v],
    }
}

fn float(v: &Json, or: f32) -> f32 {
    v.as_f64().map_or(or, |f| f as f32)
}

fn table(j: &Json) -> Table {
    Table {
        sequence: j["random_sequence"].as_str().unwrap_or_default().to_owned(),
        changes: changes(&j["modifier"]),
        pools: list(&j["pools"]).into_iter().map(pool).collect(),
    }
}

fn pool(j: &Json) -> Pool {
    Pool {
        test: test(&j["condition"]),
        changes: changes(&j["modifier"]),
        rolls: num(&j["rolls"]),
        entries: list(&j["entries"]).into_iter().map(entry).collect(),
    }
}

fn entry(j: &Json) -> Entry {
    let kind = match bare(&j["type"]) {
        "item" => data().item_id(bare(&j["name"])).map_or(What::Nothing, What::Item),
        "alternatives" => What::First(list(&j["children"]).into_iter().map(entry).collect()),
        "loot_table" => What::Table(bare(&j["value"]).to_owned()),
        "tag" => What::Tag(ids(&j["items"], "item")),
        "dynamic" => What::Dynamic,
        _ => What::Nothing,
    };
    Entry {
        test: test(&j["condition"]),
        changes: changes(&j["modifier"]),
        weight: j["weight"].as_i64().unwrap_or(1) as i32,
        quality: j["quality"].as_i64().unwrap_or(0) as i32,
        kind,
    }
}

/// Ids named by a single name, a list or a tag.
pub(crate) fn ids(v: &Json, registry: &str) -> Ids {
    let d = data();
    let one = |v: &Json| -> Vec<u16> {
        let s = v.as_str().unwrap_or_default();
        match s.strip_prefix('#') {
            Some(tag) => d.tagged(registry, tag.strip_prefix("minecraft:").unwrap_or(tag)),
            None => match registry {
                "item" => d.item_id(bare(v)),
                "block" => d.block_id(bare(v)),
                _ => d.entity_id(bare(v)),
            }
            .into_iter()
            .collect(),
        }
    };
    list(v).into_iter().flat_map(one).collect()
}

fn block_test(j: &Json) -> (Vec<u16>, Vec<(Prop, u8)>) {
    let blocks = ids(&j["blocks"], "block");
    let info = blocks.first().map(|b| &data().blocks[*b as usize]);
    let props = j["state"].as_object().into_iter().flatten().filter_map(|(k, v)| info?.parse(k, v.as_str()?)).collect();
    (blocks, props)
}

fn tests(v: &Json) -> Vec<Test> {
    list(v).into_iter().filter_map(test).collect()
}

pub(crate) fn test(j: &Json) -> Option<Test> {
    Some(match j {
        Json::Null => return None,
        Json::String(_) => match bare(j) {
            "tool/can_shear" => Test::ToolIs(vec![vs_data::ids::item::SHEARS]),
            "tool/can_silk_touch" => Test::ToolHas(data().entry("enchantment", "silk_touch")),
            _ => Test::Unknown,
        },
        Json::Array(_) => Test::All(tests(j)),
        _ => match bare(&j["type"]) {
            "all_of" => Test::All(tests(&j["terms"])),
            "any_of" => Test::Any(tests(&j["terms"])),
            "inverted" => Test::Not(Box::new(test(&j["term"]).unwrap_or(Test::Unknown))),
            "match_block" => {
                let (b, p) = block_test(j);
                Test::Block(b, p)
            }
            "location_check" => {
                let (b, p) = block_test(&j["predicate"]["block"]);
                let by = ["offsetX", "offsetY", "offsetZ"].map(|k| j[k].as_i64().unwrap_or(0) as i32);
                let mut all = Vec::new();
                if !b.is_empty() {
                    all.push(Test::BlockAt(by, b, p));
                }
                let p = &j["predicate"];
                if let Some(b) = p["biomes"].as_str() {
                    all.push(data().biomes.iter().position(|n| n.trim_start_matches("minecraft:") == bare(&p["biomes"])).map_or(Test::Unknown, |i| Test::Biome(i as u8)));
                    debug_assert!(!b.is_empty());
                }
                if p["smokey"] == true {
                    all.push(Test::Smokey);
                }
                match all.len() {
                    0 => Test::Unknown,
                    1 => all.remove(0),
                    _ => Test::All(all),
                }
            }
            "survives_explosion" => Test::Survives,
            "random_chance" => Test::Chance(float(&j["chance"], 0.0)),
            "random_chance_with_enchanted_bonus" => {
                let e = &j["enchanted_chance"];
                Test::ChanceLooting(float(&j["unenchanted_chance"], 0.0), float(&e["base"], float(e, 0.0)), float(&e["per_level_above_first"], 0.0))
            }
            "table_bonus" => {
                let chances = list(&j["chances"]).into_iter().map(|c| float(c, 0.0)).collect();
                Test::Bonus(data().entry("enchantment", bare(&j["enchantment"])), chances)
            }
            "match_tool" => match ids(&j["predicate"]["items"], "item") {
                items if items.is_empty() => {
                    let p = &j["predicate"]["predicates"];
                    if p["minecraft:jukebox_playable"].is_null() && p["jukebox_playable"].is_null() { Test::Unknown } else { Test::ToolPlays }
                }
                items => Test::ToolIs(items),
            },
            "killed_by_player" => Test::ByPlayer,
            "entity_properties" => {
                let role = match bare(&j["entity"]) {
                    "this" => Role::This,
                    "attacker" => Role::Attacker,
                    _ => Role::Direct,
                };
                Test::Who(role, traits(&j["predicate"]))
            }
            "damage_source_properties" => {
                let p = &j["predicate"];
                let tags = list(&p["tags"]);
                let tags = tags.into_iter().map(|t| (bare_tag(&t["id"]), t["expected"].as_bool().unwrap_or(true))).collect();
                let roles = [(Role::Attacker, "source_entity"), (Role::Direct, "direct_entity")];
                let who = roles.into_iter().filter(|(_, k)| !p[*k].is_null()).map(|(r, k)| (r, traits(&p[k]))).collect();
                Test::Damage(tags, who)
            }
            _ => Test::Unknown,
        },
    })
}

/// Whether every part of a condition is something this server can check.
pub(crate) fn known(t: &Test) -> bool {
    match t {
        Test::Unknown => false,
        Test::All(l) | Test::Any(l) => l.iter().all(known),
        Test::Not(t) => known(t),
        Test::Block(b, _) | Test::BlockAt(_, b, _) => !b.is_empty(),
        _ => true,
    }
}

fn bare_tag(v: &Json) -> String {
    let s = v.as_str().unwrap_or_default().trim_start_matches('#');
    s.strip_prefix("minecraft:").unwrap_or(s).to_owned()
}

fn traits(j: &Json) -> Vec<Trait> {
    let mut out = Vec::new();
    for (k, v) in j.as_object().into_iter().flatten() {
        match k.strip_prefix("minecraft:").unwrap_or(k) {
            "entity_type" => out.push(Trait::Is(ids(v, "entity_type"))),
            "flags" => {
                out.extend(v["is_on_fire"].as_bool().map(Trait::OnFire));
                out.extend(v["is_baby"].as_bool().map(Trait::Baby));
            }
            "vehicle" => out.push(Trait::Rides(ids(&v["minecraft:entity_type"], "entity_type"))),
            "type_specific/cube_mob" => {
                let s = &v["size"];
                let at = |k: &str, or: i32| s[k].as_i64().or(s.as_i64()).map_or(or, |v| v as i32);
                out.push(Trait::Size(at("min", 0), at("max", i32::MAX)));
            }
            "type_specific/sheep" => out.extend(v["sheared"].as_bool().map(Trait::Sheared)),
            "type_specific/fishing_hook" => out.extend(v["in_open_water"].as_bool().map(Trait::OpenWater)),
            "type_specific/raider" => out.extend(v["is_captain"].as_bool().map(Trait::Captain)),
            "components" => out.extend(v.as_object().into_iter().flatten().map(|(_, v)| Trait::Look(bare(v).to_owned()))),
            "equipment" => out.push(Trait::SmeltsLoot),
            _ => out.push(Trait::Unknown),
        }
    }
    out
}

fn num(j: &Json) -> Num {
    match j {
        Json::Object(_) => match bare(&j["type"]) {
            "uniform" => Num::Uniform(float(&j["min"], 0.0), float(&j["max"], 0.0)),
            "binomial" => Num::Binomial(j["n"].as_i64().unwrap_or(0) as i32, float(&j["p"], 0.0)),
            _ => Num::Const(float(&j["value"], 1.0)),
        },
        _ => Num::Const(float(j, 1.0)),
    }
}

fn changes(j: &Json) -> Changes {
    let one = |j: &Json| {
        let enchantment = || data().entry("enchantment", bare(&j["enchantment"]));
        let p = &j["parameters"];
        let options = |of: &str| -> Vec<u16> {
            let one = |v: &Json| match v.as_str().unwrap_or_default().strip_prefix('#') {
                Some(t) => data().tagged(of, t.trim_start_matches("minecraft:")),
                None => data().entry(of, bare(v)).into_iter().collect(),
            };
            match &j["options"] {
                Json::Null => (0..data().entries(of).len() as u16).collect(),
                v => list(v).into_iter().flat_map(one).collect(),
            }
        };
        let int = |v: &Json, or: i32| v.as_i64().map_or(or, |v| v as i32);
        let change = match bare(&j["type"]) {
            "set_count" => Change::Count(num(&j["count"]), j["add"].as_bool().unwrap_or(false)),
            "explosion_decay" => Change::Decay,
            "apply_bonus" => Change::Bonus(
                enchantment(),
                match bare(&j["formula"]) {
                    "ore_drops" => Formula::Ore,
                    "uniform_bonus_count" => Formula::Uniform(int(&p["bonusMultiplier"], 1)),
                    _ => Formula::Binomial(int(&p["extra"], 0), float(&p["probability"], 0.0)),
                },
            ),
            "limit_count" => Change::Limit(int(&j["limit"]["min"], i32::MIN), int(&j["limit"]["max"], i32::MAX)),
            "copy_state" => Change::CopyState(list(&j["properties"]).into_iter().map(|p| bare(p).to_owned()).collect()),
            "copy_components" => Change::CopyComponents,
            "enchanted_count_increase" => Change::Looting(num(&j["count"]), int(&j["limit"], 0)),
            "furnace_smelt" => Change::Smelt,
            "set_damage" => Change::Damage(num(&j["damage"])),
            "enchant_randomly" => Change::EnchantAny(options("enchantment"), j["only_compatible"] != false),
            "enchant_with_levels" => Change::Enchant(num(&j["levels"]), options("enchantment")),
            "set_enchantments" => {
                let all = j["enchantments"].as_object().into_iter().flatten();
                Change::Enchantments(all.filter_map(|(k, v)| Some((data().entry("enchantment", k.trim_start_matches("minecraft:"))?, num(v)))).collect())
            }
            "set_components" => {
                let of = |key: &str| data().entry(key, bare(&j["components"]["minecraft:trim"][key.trim_start_matches("trim_")]));
                match (of("trim_material"), of("trim_pattern")) {
                    (Some(m), Some(p)) => Change::Trim(m, p),
                    _ => Change::Unknown,
                }
            }
            "set_potion" => data().entry("potion", bare(&j["id"])).map_or(Change::Unknown, Change::Potion),
            "set_stew_effect" => {
                let all = list(&j["effects"]).into_iter();
                Change::Stew(all.filter_map(|e| Some((data().entry("mob_effect", bare(&e["type"]))?, num(&e["duration"])))).collect())
            }
            "set_instrument" => Change::Horn(options("instrument")),
            "set_ominous_bottle_amplifier" => Change::Omen(num(&j["amplifier"])),
            "exploration_map" => Change::Quest(crate::maps::Quest::read(j)),
            "filtered" if j["item_filter"]["predicates"]["minecraft:map_id"].is_object() => Change::OnlyMaps,
            _ => Change::Unknown,
        };
        (test(&j["condition"]), change)
    };
    list(j).into_iter().map(one).collect()
}

/// Puts enchantments on an item. Books turn into enchanted ones.
fn imbue(s: &mut Stack, list: &[(u16, i32)]) {
    if s.is(item::BOOK) {
        *s = s.turned_into(item::ENCHANTED_BOOK);
    }
    let mut all = enchant::on(s).to_vec();
    for (e, n) in list {
        match all.iter_mut().find(|a| a.0 == *e) {
            Some(a) => a.1 = a.1.max(*n),
            None => all.push((*e, *n)),
        }
    }
    enchant::put(s, all);
}

struct Roll<'a, R> {
    w: &'a World,
    c: &'a Case<'a>,
    rng: R,
    out: Vec<Stack>,
}

impl Num {
    fn int(&self, r: &mut impl RandomSource) -> i32 {
        match self {
            Num::Const(v) => *v as i32,
            Num::Uniform(a, b) => {
                let (a, b) = (*a as i32, *b as i32);
                if a >= b { a } else { r.next_int_between_inclusive(a, b) }
            }
            Num::Binomial(n, p) => (0..*n).filter(|_| r.next_float() < *p).count() as i32,
        }
    }

    fn float(&self, r: &mut impl RandomSource) -> f32 {
        match self {
            Num::Uniform(a, b) => if a >= b { *a } else { r.next_float() * (b - a) + a },
            Num::Const(v) => *v,
            n => n.int(r) as f32,
        }
    }
}

fn state_is(s: State, blocks: &[u16], props: &[(Prop, u8)]) -> bool {
    blocks.contains(&s.block()) && props.iter().all(|(p, v)| s.val(*p) == *v)
}

impl<R: RandomSource> Roll<'_, R> {
    fn who(&self, r: Role) -> Option<&Who> {
        match r {
            Role::This => self.c.this.as_ref(),
            Role::Attacker => self.c.attacker.as_ref(),
            Role::Direct => self.c.direct.as_ref(),
        }
    }

    fn fits(&self, r: Role, traits: &[Trait]) -> bool {
        // A predicate without conditions still wants the entity to exist.
        let Some(w) = self.who(r) else { return false };
        traits.iter().all(|t| match t {
            Trait::Is(ids) => ids.contains(&w.kind),
            Trait::OnFire(v) => w.on_fire == *v,
            Trait::Baby(v) => w.baby == *v,
            Trait::Rides(ids) => w.vehicle.is_some_and(|v| ids.contains(&v)),
            Trait::Size(a, b) => (*a..=*b).contains(&w.size),
            Trait::Look(l) => w.look == l,
            Trait::Sheared(v) => w.sheared == *v,
            Trait::Captain(v) => w.captain == *v,
            Trait::OpenWater(v) => self.c.open_water == *v,
            Trait::SmeltsLoot => w.smelts,
            Trait::Unknown => false,
        })
    }

    fn passes(&mut self, t: &Option<Test>) -> bool {
        t.as_ref().is_none_or(|t| self.check(t))
    }

    fn check(&mut self, t: &Test) -> bool {
        let tool_level = |e: &Option<u16>| self.c.tool.map_or(0, |t| t.enchantment(*e));
        match t {
            Test::All(l) => l.iter().all(|t| self.check(t)),
            Test::Any(l) => l.iter().any(|t| self.check(t)),
            Test::Not(t) => !self.check(t),
            Test::Block(b, p) => state_is(self.c.state, b, p),
            Test::BlockAt([0, 0, 0], b, p) => state_is(self.c.state, b, p),
            Test::BlockAt([x, y, z], b, p) => state_is(self.w.get(self.c.pos.add(*x, *y, *z)), b, p),
            Test::Survives => self.c.explosion.is_none_or(|r| self.rng.next_float() <= 1.0 / r),
            Test::Chance(c) => self.rng.next_float() < *c,
            Test::ChanceLooting(none, base, more) => {
                let level = self.c.attacker.as_ref().map_or(0, |a| a.looting);
                let chance = if level > 0 { base + more * (level - 1) as f32 } else { *none };
                self.rng.next_float() < chance
            }
            Test::Bonus(e, chances) => {
                let chance = chances[(tool_level(e) as usize).min(chances.len() - 1)];
                self.rng.next_float() < chance
            }
            Test::ToolIs(items) => self.c.tool.is_some_and(|t| !t.is_empty() && items.contains(&t.item)),
            Test::ToolHas(e) => tool_level(e) > 0,
            Test::ToolPlays => self.c.tool.is_some_and(|t| !t.info().components["minecraft:jukebox_playable"].is_null()),
            Test::Biome(b) => self.w.biome(self.c.pos) == *b,
            Test::Smokey => crate::blocks::hive::smoky(self.w, self.c.pos),
            Test::Who(r, traits) => self.fits(*r, traits),
            Test::ByPlayer => self.c.by_player,
            Test::Damage(tags, who) => {
                let Some(d) = self.c.damage else { return false };
                tags.iter().all(|(t, want)| data().tagged("damage_type", t).contains(&(d as u16)) == *want)
                    && who.iter().all(|(r, t)| self.fits(*r, t))
            }
            Test::Unknown => false,
        }
    }

    fn change(&mut self, s: &mut Stack, list: &Changes) {
        for (t, c) in list {
            if !self.passes(t) {
                continue;
            }
            // Counts may pass through zero, so the item has to stay known until the end.
            match c {
                Change::Count(n, add) => s.count = if *add { s.count } else { 0 } + n.int(&mut self.rng),
                Change::Decay => {
                    if let Some(r) = self.c.explosion {
                        s.count = (0..s.count).filter(|_| self.rng.next_float() <= 1.0 / r).count() as i32;
                    }
                }
                Change::Bonus(e, f) => {
                    let Some(tool) = self.c.tool else { continue };
                    let level = tool.enchantment(*e);
                    match f {
                        Formula::Ore if level > 0 => s.count *= (self.rng.next_int_bounded(level + 2) - 1).max(0) + 1,
                        Formula::Ore => {}
                        Formula::Uniform(m) => s.count += self.rng.next_int_bounded(m * level + 1),
                        Formula::Binomial(extra, p) => {
                            s.count += (0..level + extra).filter(|_| self.rng.next_float() < *p).count() as i32;
                        }
                    }
                }
                Change::Limit(a, b) => s.count = s.count.clamp(*a, *b),
                Change::Looting(n, limit) => {
                    let level = self.c.attacker.as_ref().map_or(0, |a| a.looting);
                    if level > 0 {
                        s.count += (level as f32 * n.float(&mut self.rng) + 0.5).floor() as i32;
                        if *limit > 0 {
                            s.count = s.count.min(*limit);
                        }
                    }
                }
                Change::CopyState(props) => {
                    // `block_state`: a map from property names to values.
                    let info = self.c.state.block_info();
                    let found: Vec<_> = info
                        .properties(self.c.state)
                        .map(|(p, v)| (Prop::NAMES[p as usize], vs_data::value_name(p, v)))
                        .filter(|(n, _)| props.iter().any(|p| p == n))
                        .collect();
                    let mut w = vs_net::Writer::new();
                    w.varint(found.len() as i32);
                    found.iter().for_each(|(n, v)| _ = w.str(n).str(v));
                    s.set(component::BLOCK_STATE, Value::Raw(w.0.into()));
                }
                Change::CopyComponents => self.c.kept.iter().for_each(|(id, v)| s.set(*id, v.clone())),
                Change::Smelt => {
                    if s.count > 0 && let Some(r) = crate::recipe::smelted(s.item) {
                        *s = Stack::new(r.item, (s.count * r.count).min(r.max_stack()));
                    }
                }
                Change::Damage(n) if s.max_damage() > 0 => {
                    let part = 1.0 - n.float(&mut self.rng).clamp(0.0, 1.0);
                    s.set_damage((part * s.max_damage() as f32).floor() as i32);
                }
                Change::EnchantAny(from, fitting) => {
                    let book = s.is(item::BOOK);
                    let open: Vec<u16> = from.iter().copied().filter(|e| book || !fitting || enchant::fits(*e, s)).collect();
                    if open.is_empty() {
                        continue;
                    }
                    let e = open[self.rng.next_int_bounded(open.len() as i32) as usize];
                    let most = enchant::get(e).map_or(1, |e| e.most);
                    let level = if most > 1 { self.rng.next_int_between_inclusive(1, most) } else { 1 };
                    imbue(s, &[(e, level)]);
                }
                Change::Enchant(levels, from) => {
                    let cost = levels.int(&mut self.rng);
                    let list = enchant::select(&mut self.rng, s, cost, from);
                    imbue(s, &list);
                }
                Change::Enchantments(list) => {
                    let list: Vec<_> = list.iter().map(|(e, n)| (*e, n.int(&mut self.rng))).collect();
                    imbue(s, &list);
                }
                Change::Trim(m, p) => s.set(component::TRIM, crate::item::trim(*m, *p)),
                Change::Potion(p) => *s = std::mem::replace(s, Stack::EMPTY).with_potion(*p),
                Change::Stew(list) if s.is(item::SUSPICIOUS_STEW) && !list.is_empty() => {
                    let (e, n) = &list[self.rng.next_int_bounded(list.len() as i32) as usize];
                    let instant = data().entries("mob_effect")[*e as usize].starts_with("instant") || data().entries("mob_effect")[*e as usize] == "saturation";
                    let time = n.int(&mut self.rng) * if instant { 1 } else { 20 };
                    let mut w = vs_net::Writer::new();
                    w.varint(1).varint(*e as i32).varint(time);
                    s.set(component::SUSPICIOUS_STEW_EFFECTS, Value::Raw(w.0.into()));
                }
                Change::Horn(list) if !list.is_empty() => {
                    let n = list[self.rng.next_int_bounded(list.len() as i32) as usize];
                    let mut w = vs_net::Writer::new();
                    w.varint(n as i32 + 1);
                    s.set(component::INSTRUMENT, Value::Raw(w.0.into()));
                }
                Change::Omen(n) => {
                    let mut w = vs_net::Writer::new();
                    w.varint(n.int(&mut self.rng).clamp(0, 4));
                    s.set(component::OMINOUS_BOTTLE_AMPLIFIER, Value::Raw(w.0.into()));
                }
                Change::Quest(q) => q.apply(self.w, s, self.c.pos),
                Change::OnlyMaps => {
                    if crate::maps::number(s).is_none() {
                        s.count = 0;
                    }
                }
                Change::Damage(_) | Change::Stew(_) | Change::Horn(_) | Change::Unknown => {}
            }
        }
    }

    /// Collects the entries that take part in a roll. Returns whether the entry applied at all.
    fn expand<'t>(&mut self, e: &'t Entry, into: &mut Vec<(&'t Entry, Option<u16>, i32)>) -> bool {
        if !self.passes(&e.test) {
            return false;
        }
        if let What::First(children) = &e.kind {
            return children.iter().any(|c| self.expand(c, into));
        }
        let weight = ((e.weight as f32 + e.quality as f32 * self.c.luck).floor() as i32).max(0);
        if weight > 0 {
            match &e.kind {
                What::Tag(items) => into.extend(items.iter().map(|i| (e, Some(*i), weight))),
                _ => into.push((e, None, weight)),
            }
        }
        true
    }

    fn run(&mut self, t: &Table, outer: &[&Changes]) {
        for p in &t.pools {
            if !self.passes(&p.test) {
                continue;
            }
            for _ in 0..p.rolls.int(&mut self.rng) {
                let mut valid = Vec::new();
                for e in &p.entries {
                    self.expand(e, &mut valid);
                }
                let total: i32 = valid.iter().map(|v| v.2).sum();
                let picked = match valid.len() {
                    0 => continue,
                    1 => 0,
                    _ => {
                        let mut i = self.rng.next_int_bounded(total);
                        valid.iter().position(|v| { i -= v.2; i < 0 }).unwrap_or(0)
                    }
                };
                let (e, tagged, _) = valid[picked];
                let chain: Vec<&Changes> = [&e.changes, &p.changes, &t.changes].into_iter().chain(outer.iter().copied()).collect();
                let made = match (&e.kind, tagged) {
                    (_, Some(i)) => vec![Stack::new(i, 1)],
                    (What::Item(i), _) => vec![Stack::new(*i, 1)],
                    (What::Dynamic, _) => self.c.dynamic.clone(),
                    (What::Table(name), _) => {
                        if let Some(t) = tables().get(name) {
                            self.run(t, &chain);
                        }
                        continue;
                    }
                    _ => continue,
                };
                for mut s in made {
                    chain.iter().for_each(|c| self.change(&mut s, c));
                    self.finish(s);
                }
            }
        }
    }

    /// Splits what is too much for one stack.
    fn finish(&mut self, mut s: Stack) {
        let max = s.max_stack();
        if s.is_empty() {
            // Dropping nothing still draws a position.
            self.out.push(Stack::EMPTY);
        }
        while s.count > 0 {
            let part = s.split(max);
            self.out.push(part);
        }
    }
}

impl World {
    /// Rolls a loot table by name, such as `entities/zombie`.
    pub fn loot(&mut self, name: &str, c: &Case) -> Vec<Stack> {
        tables().get(name).map_or_else(Vec::new, |t| self.roll(t, c))
    }

    /// Loot that depends on nothing but a number.
    fn seeded_loot(&mut self, name: &str, seed: i64, c: &Case) -> (Vec<Stack>, LegacyRandom) {
        let mut r = Roll { w: self, c, rng: LegacyRandom::new(seed), out: Vec::new() };
        if let Some(t) = tables().get(name) {
            r.run(t, &[]);
        }
        (r.out, r.rng)
    }

    /// Loot that always comes out the same.
    pub fn loot_from(&mut self, name: &str, seed: i64, c: &Case) -> Vec<Stack> {
        self.seeded_loot(name, seed, c).0
    }

    /// Loot drawn from the world's own stream rather than that of the table.
    pub fn loot_by_chance(&mut self, name: &str, c: &Case) -> Vec<Stack> {
        let Some(t) = tables().get(name) else { return Vec::new() };
        let mut r = Roll { w: self, c, rng: self.rng.clone(), out: Vec::new() };
        r.run(t, &[]);
        let (rng, out) = (r.rng, r.out);
        self.rng = rng;
        out
    }

    /// `LootTable.fill`: puts the loot into a container that nobody has looked into before. Returns which.
    pub fn unpack(&mut self, p: BlockPos, luck: f32) -> Option<String> {
        let i = self.block_entity(p)?.data.items_mut()?;
        let (name, seed) = i.loot.take()?;
        let mut slots = std::mem::take(&mut i.slots);
        self.fill(&mut slots, &name, seed, p, luck);
        if let Some(i) = self.block_entity(p).and_then(|e| e.data.items_mut()) {
            i.slots = slots;
        }
        self.block_entity_changed(p);
        Some(name)
    }

    pub fn fill(&mut self, slots: &mut [Stack], name: &str, seed: i64, p: BlockPos, luck: f32) {
        let mut free: Vec<usize> = (0..slots.len()).filter(|n| slots[*n].is_empty()).collect();
        // Seed 0 stands for no seed at all.
        let seed = if seed == 0 { self.rng.next_long() } else { seed };
        let (made, mut r) = self.seeded_loot(name, seed, &Case { pos: p, luck, ..Case::default() });
        shuffle(&mut free, &mut r);
        let (mut split, mut done): (Vec<Stack>, Vec<Stack>) = made.into_iter().filter(|s| !s.is_empty()).partition(|s| s.count > 1);
        while free.len() > done.len() + split.len() && !split.is_empty() {
            let pick = |r: &mut LegacyRandom, a: i32, b: i32| if a >= b { a } else { r.next_int_between_inclusive(a, b) };
            let mut s = split.remove(pick(&mut r, 0, split.len() as i32 - 1) as usize);
            let half = s.count / 2;
            let part = s.split(pick(&mut r, 1, half));
            for s in [s, part] {
                if s.count > 1 && r.next_bool() { split.push(s) } else { done.push(s) }
            }
        }
        done.append(&mut split);
        shuffle(&mut done, &mut r);
        for s in done {
            let Some(n) = free.pop() else { break };
            slots[n] = s;
        }
    }

    /// What is hidden in suspicious sand.
    pub fn hidden_loot(&mut self, name: &str, seed: i64, c: &Case) -> Stack {
        self.seeded_loot(name, seed, c).0.into_iter().next().unwrap_or(Stack::EMPTY)
    }

    pub fn block_loot(&mut self, c: &Case) -> Vec<Stack> {
        let blocks = BLOCKS.get().expect("loot tables are loaded at startup");
        let out = blocks[c.state.block() as usize].map_or_else(Vec::new, |t| self.roll(t, c));
        self.remember_goods(c.pos, false, &out);
        out
    }

    /// Checks a condition on its own.
    pub(crate) fn holds(&mut self, t: &Test, c: &Case) -> bool {
        Roll { rng: self.rng.clone(), w: self, c, out: Vec::new() }.check(t)
    }

    fn roll(&mut self, t: &'static Table, c: &Case) -> Vec<Stack> {
        // Every table draws from its own stream, so what one block gives never changes another's luck.
        let rng = self.sequences.remove(&t.sequence).unwrap_or_else(|| XoroshiroRandom::sequence(self.env.seed, &t.sequence));
        let mut r = Roll { w: self, c, rng, out: Vec::new() };
        r.run(t, &[]);
        let (rng, out) = (r.rng, r.out);
        self.sequences.insert(&t.sequence, rng);
        out
    }
}
