//! Per-state tables used while ticking. Everything is a flat array indexed by id.

use crate::ids::{BiomeTag, BlockTag, DamageTag, EntityTag, ItemKind, ItemTag, Kind, Prop, VALUE_NAMES};
use crate::{Blocks, DataError, read};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

/// A block state, by its global id. Air is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct State(pub u16);

pub const AIR: State = State(0);

mod flag {
    pub const AIR: u16 = 1 << 0;
    pub const REPLACEABLE: u16 = 1 << 1;
    pub const NEEDS_TOOL: u16 = 1 << 2;
    pub const CONDUCTOR: u16 = 1 << 3;
    pub const RANDOM_TICKS: u16 = 1 << 4;
    pub const SKY_PASSES: u16 = 1 << 5;
    pub const OCCLUDES: u16 = 1 << 6;
    pub const LIGHT_SHAPE: u16 = 1 << 8;
    pub const SUFFOCATES: u16 = 1 << 9;
    pub const BLOCK_ENTITY: u16 = 1 << 10;
    pub const SIGNAL: u16 = 1 << 11;
    pub const ANALOG: u16 = 1 << 12;
    pub const BURNS: u16 = 1 << 13;
    pub const SOLID: u16 = 1 << 14;
}

/// Everything the tick loop asks about one state, in one cache line.
#[derive(Clone, Copy, Debug)]
pub struct StateInfo {
    pub hardness: f32,
    sturdy: u32,
    pub block: u16,
    pub collision: u16,
    pub outline: u16,
    pub occlusion: u16,
    flags: u16,
    pub light: u8,
    pub dampening: u8,
    pub fluid: u8,
    pub fluid_amount: u8,
    /// Whether the fluid does not flow away.
    pub source: bool,
    pub push: Push,
    /// Index into `GameData::instruments`.
    pub instrument: u8,
}

/// What a piston does to a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Push {
    PushPull,
    Push,
    Popped,
    Immovable,
    IgnoreEntity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Support {
    Full,
    Center,
    Rigid,
}

#[derive(Debug)]
struct PropInfo {
    prop: Prop,
    stride: u16,
    values: Vec<u8>,
}

#[derive(Debug)]
pub struct BlockInfo {
    /// Without the `minecraft:` prefix.
    pub name: String,
    pub kind: Kind,
    pub first: u16,
    pub default: State,
    pub item: u16,
    pub resistance: f32,
    pub friction: f32,
    pub speed: f32,
    pub jump: f32,
    pub place_sound: i32,
    pub volume: f32,
    pub pitch: f32,
    pub break_sound: i32,
    pub step_sound: i32,
    pub hit_sound: i32,
    pub fall_sound: i32,
    /// How easily fire spreads to the block, and how easily it burns away.
    pub ignite: i32,
    pub burn: i32,
    /// How long a button stays pressed.
    pub press_ticks: i32,
    pub sounds: SetSounds,
    pub leaves: bool,
    /// Sand and the like.
    pub falls: bool,
    /// Plants that need suitable ground.
    pub vegetation: bool,
    /// The table that decides what breaking gives, below `blocks/`. Empty for nothing.
    pub loot: String,
    /// Experience from breaking, lowest and highest.
    pub experience: (i32, i32),
    refs: HashMap<String, u16>,
    classes: Vec<String>,
    props: Vec<PropInfo>,
}

/// What doors, buttons and the like of one material do.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SetSounds {
    pub by_hand: bool,
    pub by_wind: bool,
    pub by_arrow: bool,
    /// Pressure plates react to every entity, not only to mobs.
    pub everything: bool,
    pub door_open: i32,
    pub door_close: i32,
    pub trapdoor_open: i32,
    pub trapdoor_close: i32,
    pub plate_on: i32,
    pub plate_off: i32,
    pub button_on: i32,
    pub button_off: i32,
    /// Fence gates.
    pub open: i32,
    pub close: i32,
}

#[derive(Debug, Deserialize)]
pub struct Instrument {
    pub name: String,
    pub above: bool,
    pub tunable: bool,
    pub sound: i32,
    #[serde(skip)]
    pub value: u8,
}

impl BlockInfo {
    /// Another block this one turns into or belongs to, by the name of Mojang's field.
    pub fn other(&self, field: &str) -> Option<u16> {
        self.refs.get(field).copied()
    }

    /// Whether the block's class is, or extends, Mojang's class of this name. For setup, not for ticking.
    pub fn extends(&self, class: &str) -> bool {
        self.classes.iter().any(|c| c == class)
    }

    /// The state with the given property names and values set. Unknown ones are ignored.
    pub fn state_with<'a>(&self, props: impl Iterator<Item = (&'a str, &'a str)>) -> State {
        props.fold(self.default, |s, (name, value)| match self.parse(name, value) {
            Some((p, v)) => s.with(p, v),
            None => s,
        })
    }

    /// Its properties and what each can be, in the order in which the states are numbered.
    pub fn choices(&self) -> impl Iterator<Item = (Prop, &[u8])> {
        self.props.iter().map(|p| (p.prop, &p.values[..]))
    }

    pub fn allows(&self, p: Prop, v: u8) -> bool {
        self.props.iter().any(|i| i.prop == p && i.values.contains(&v))
    }

    /// The saved spelling of a value of one of its properties.
    pub fn value_name(&self, p: Prop, v: u8) -> String {
        // The sides of redstone wire go up, those of a fence are there or not.
        let up = v == 1 && self.props.iter().any(|i| i.prop == p && i.values.len() == 3) && matches!(p, Prop::North | Prop::East | Prop::South | Prop::West);
        if up { "up".into() } else { value_name(p, v) }
    }

    /// A property and its value by their saved names, if the block has them.
    pub fn parse(&self, name: &str, value: &str) -> Option<(Prop, u8)> {
        let info = self.props.iter().find(|p| Prop::NAMES[p.prop as usize] == name)?;
        let v = value_code(value).ok()?;
        info.values.contains(&v).then_some((info.prop, v))
    }

    /// Property names and values of a state, as saved in chunks.
    pub fn properties(&self, s: State) -> impl Iterator<Item = (Prop, u8)> {
        let offset = s.0 - self.first;
        self.props.iter().map(move |p| (p.prop, p.values[(offset / p.stride) as usize % p.values.len()]))
    }
}

#[derive(Debug)]
pub struct ToolRule {
    blocks: Vec<bool>,
    speed: Option<f32>,
    correct: Option<bool>,
}

#[derive(Debug)]
pub struct Food {
    pub nutrition: i32,
    pub saturation: f32,
    pub always: bool,
}

#[derive(Debug)]
pub struct ItemInfo {
    /// Without the `minecraft:` prefix.
    pub name: String,
    pub kind: ItemKind,
    pub max_stack: i32,
    pub max_damage: i32,
    /// The block this item places.
    pub block: Option<u16>,
    /// For torches, signs and similar: the block used on walls.
    pub wall_block: Option<u16>,
    pub entity: Option<u16>,
    /// What is left after crafting with it.
    pub remainder: Option<u16>,
    pub food: Option<Food>,
    pub tool: Vec<ToolRule>,
    pub tool_damage: i32,
    pub weapon_damage: i32,
    pub attack_damage: f64,
    pub attack_speed: f64,
    pub armor: f64,
    pub toughness: f64,
    pub modifiers: Vec<Modifier>,
    /// Equipment slot name, such as `head`.
    pub slot: Option<String>,
    /// For how many seconds a blow with it keeps others from blocking.
    pub breaks_shield: f32,
    /// Default components, as in Mojang's report.
    pub components: Value,
}

impl ItemInfo {
    pub fn mining_speed(&self, block: u16) -> f32 {
        let rule = self.tool.iter().find(|r| r.speed.is_some() && r.blocks[block as usize]);
        rule.and_then(|r| r.speed).unwrap_or(1.0)
    }

    pub fn correct_for_drops(&self, block: u16) -> bool {
        let rule = self.tool.iter().find(|r| r.correct.is_some() && r.blocks[block as usize]);
        rule.and_then(|r| r.correct).unwrap_or(false)
    }
}

#[derive(Debug, Deserialize)]
pub struct EntityInfo {
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub eye: f32,
    pub category: String,
    /// Tracking range in chunks.
    pub range: i32,
    /// Ticks between position updates. Zero for never.
    pub interval: i32,
    pub fire_immune: bool,
    /// Whether clients also get to know the speed.
    pub track_deltas: bool,
    pub serialize: bool,
    /// Where riders sit, for an entity looking south.
    #[serde(default)]
    pub seats: Vec<[f64; 3]>,
    /// How far above the feet the entity itself touches its seat.
    #[serde(default)]
    pub ride: f64,
    #[serde(default, rename = "attributes")]
    named: HashMap<String, f64>,
    /// Base values by `ids::attribute`. Zero for attributes the entity lacks.
    #[serde(skip, default = "no_attributes")]
    pub attributes: [f64; ATTRIBUTES],
    #[serde(skip)]
    attribute_bits: u64,
    #[serde(skip)]
    pub ambient_sound: Option<u16>,
    #[serde(skip)]
    pub hurt_sound: Option<u16>,
    #[serde(skip)]
    pub death_sound: Option<u16>,
    #[serde(skip)]
    pub volume: f32,
    #[serde(skip)]
    pub mob: Option<Box<MobInfo>>,
    /// Values clients expect to be told, each encoded with number and type.
    #[serde(skip)]
    pub defaults: Vec<Vec<u8>>,
}

/// Number of attributes.
pub const ATTRIBUTES: usize = crate::ids::ATTRIBUTE_NAMES.len();

fn no_attributes() -> [f64; ATTRIBUTES] {
    [0.0; ATTRIBUTES]
}

/// What sets one kind of mob apart from others.
#[derive(Debug, Default)]
pub struct MobInfo {
    /// Width, height and eye height of young ones.
    pub baby: Option<[f32; 3]>,
    pub ambient_interval: i32,
    pub experience: i32,
    pub head_pitch: f32,
    pub head_yaw: f32,
    pub head_speed: f32,
    pub cluster: i32,
    pub max_fall: i32,
    pub despawns: bool,
    pub peaceful: bool,
    pub food: Vec<u16>,
    /// Path costs that differ from the usual ones, by Mojang's name of the path type.
    pub malus: HashMap<String, f32>,
    pub goals: Vec<GoalInfo>,
    pub targets: Vec<GoalInfo>,
    pub navigation: String,
    pub move_control: String,
}

/// One of the things a mob may decide to do.
#[derive(Debug)]
pub struct GoalInfo {
    pub priority: i32,
    pub name: String,
    /// The settings the goal was made with, by Mojang's field names.
    pub with: Value,
}

impl GoalInfo {
    pub fn num(&self, name: &str) -> f64 {
        self.with[name].as_f64().unwrap_or(0.0)
    }

    pub fn on(&self, name: &str) -> bool {
        self.with[name].as_bool().unwrap_or(false)
    }

    pub fn text(&self, name: &str) -> &str {
        self.with[name].as_str().unwrap_or_default()
    }
}

#[derive(Debug, Deserialize)]
pub struct DamageInfo {
    pub message_id: String,
    pub exhaustion: f32,
    scaling: String,
    #[serde(default)]
    pub death_message_type: String,
}

impl DamageInfo {
    /// Whether the amount depends on the difficulty.
    pub fn scales(&self, by_mob: bool) -> bool {
        self.scaling == "always" || self.scaling == "when_caused_by_living_non_player" && by_mob
    }
}

/// A change an item makes to an attribute while worn or held.
#[derive(Clone, Debug)]
pub struct Modifier {
    pub attribute: u8,
    pub amount: f64,
    /// 0 adds, 1 multiplies the base, 2 multiplies the total.
    pub operation: u8,
    pub slot: String,
}

impl EntityInfo {
    #[inline]
    pub fn is_living(&self) -> bool {
        self.attribute_bits != 0
    }

    pub fn has_attribute(&self, id: u8) -> bool {
        self.attribute_bits >> id & 1 != 0
    }

    fn fill(&mut self, m: &Value, items: &HashMap<String, u16>) {
        for (i, n) in crate::ids::ATTRIBUTE_NAMES.iter().enumerate() {
            if let Some(v) = self.named.get(&format!("minecraft:{n}")) {
                self.attributes[i] = *v;
                self.attribute_bits |= 1 << i;
            }
        }
        let sound = |k: &str| m[k].as_str().and_then(sound_id);
        (self.ambient_sound, self.hurt_sound, self.death_sound) = (sound("ambient_sound"), sound("hurt_sound"), sound("death_sound"));
        let num = |k: &str| m[k].as_f64();
        self.volume = num("volume").unwrap_or(1.0) as f32;
        let hex = |s: &str| (0..s.len() / 2).filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()).collect();
        self.defaults = m["data"].as_array().into_iter().flatten().map(|d| hex(d["bytes"].as_str().unwrap_or_default())).collect();
        if m["goals"].is_null() {
            return;
        }
        let goals = |k: &str| {
            let list = m[k].as_array().into_iter().flatten();
            let mut l: Vec<GoalInfo> = list
                .map(|g| GoalInfo {
                    priority: g["priority"].as_i64().unwrap_or(0) as i32,
                    name: g["goal"].as_str().unwrap_or_default().to_owned(),
                    with: g["with"].clone(),
                })
                .collect();
            l.sort_by_key(|g| g.priority);
            l
        };
        let int = |k: &str| num(k).unwrap_or(0.0) as i32;
        self.mob = Some(Box::new(MobInfo {
            baby: num("baby_width").map(|w| [w as f32, int_f(m, "baby_height"), int_f(m, "baby_eye")]),
            ambient_interval: int("ambient_interval"),
            experience: int("xp"),
            head_pitch: int("getMaxHeadXRot") as f32,
            head_yaw: int("getMaxHeadYRot") as f32,
            head_speed: int("getHeadRotSpeed") as f32,
            cluster: int("getMaxSpawnClusterSize"),
            max_fall: int("getMaxFallDistance"),
            despawns: m["removeWhenFarAway"] == true,
            peaceful: m["peaceful"] == true,
            food: m["food"].as_str().unwrap_or_default().split(',').filter_map(|n| items.get(n).copied()).collect(),
            malus: m["malus"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.as_f64().unwrap_or(0.0) as f32)).collect(),
            goals: goals("goals"),
            targets: goals("targets"),
            navigation: m["navigation"].as_str().unwrap_or_default().to_owned(),
            move_control: m["moveControl"].as_str().unwrap_or_default().to_owned(),
        }));
    }
}

fn int_f(m: &Value, k: &str) -> f32 {
    m[k].as_f64().unwrap_or(0.0) as f32
}

/// The number of a sound by its name.
pub fn sound_id(name: &str) -> Option<u16> {
    static BY_NAME: OnceLock<HashMap<&'static str, u16>> = OnceLock::new();
    let all = BY_NAME.get_or_init(|| crate::ids::SOUND_NAMES.iter().enumerate().map(|(i, n)| (*n, i as u16)).collect());
    all.get(name.strip_prefix("minecraft:").unwrap_or(name)).copied()
}

/// Axis-aligned box: minimum corner, then maximum corner.
pub type Box6 = [f64; 6];

#[derive(Debug)]
pub struct GameData {
    /// The kinds of tags that data packs have changed.
    pub changed: Vec<String>,
    pub states: Vec<StateInfo>,
    pub blocks: Vec<BlockInfo>,
    pub items: Vec<ItemInfo>,
    pub entities: Vec<EntityInfo>,
    pub damages: Vec<DamageInfo>,
    /// Sounds of animals with voices of their own, by registry and number, for the grown up and the young.
    voices: HashMap<String, Vec<[HashMap<String, u16>; 2]>>,
    pub shapes: Vec<Vec<Box6>>,
    pub instruments: Vec<Instrument>,
    pub biomes: Vec<String>,
    pub dimension_types: Vec<String>,
    pub clocks: Vec<String>,
    /// Names in id order, for registries that data packs fill, such as `enchantment`.
    dynamic: HashMap<String, Vec<String>>,
    block_tags: Tags,
    item_tags: Tags,
    entity_tags: Tags,
    biome_tags: Tags,
    damage_tags: Tags,
    tags: HashMap<String, HashMap<String, Vec<u16>>>,
    block_names: HashMap<String, u16>,
    item_names: HashMap<String, u16>,
    entity_names: HashMap<String, u16>,
}

/// One bit per id and tag.
#[derive(Debug)]
struct Tags {
    words: usize,
    bits: Vec<u64>,
}

impl Tags {
    fn new(names: &[&str], ids: &HashMap<String, Vec<u16>>, len: usize) -> Self {
        let words = len.div_ceil(64);
        let mut bits = vec![0; words * names.len()];
        for (i, name) in names.iter().enumerate() {
            for id in &ids[*name] {
                bits[i * words + *id as usize / 64] |= 1 << (id % 64);
            }
        }
        Self { words, bits }
    }

    fn has(&self, tag: usize, id: u16) -> bool {
        self.bits[tag * self.words + id as usize / 64] >> (id % 64) & 1 != 0
    }
}

#[derive(Deserialize)]
struct RawBlock {
    name: String,
    classes: Vec<String>,
    resistance: f32,
    friction: f32,
    speed: f32,
    jump: f32,
    place_sound: i32,
    volume: f32,
    pitch: f32,
    break_sound: i32,
    step_sound: i32,
    hit_sound: i32,
    fall_sound: i32,
    #[serde(rename = "igniteOdds")]
    ignite: i32,
    #[serde(rename = "burnOdds")]
    burn: i32,
    #[serde(default, rename = "ticksToStayPressed")]
    press_ticks: i32,
    #[serde(default)]
    sounds: SetSounds,
    #[serde(default)]
    loot: String,
    #[serde(default, rename = "xpRange")]
    experience: (i32, i32),
    refs: HashMap<String, u16>,
}

#[derive(Deserialize)]
struct RawItem {
    name: String,
    classes: Vec<String>,
    max_stack: i32,
    remainder: Option<u16>,
    block: Option<String>,
    #[serde(rename = "wallBlock")]
    wall_block: Option<String>,
    #[serde(rename = "entityType")]
    entity: Option<String>,
    #[serde(rename = "type")]
    spawned: Option<String>,
}

type RawState = (u16, u16, u16, u8, u8, f32, u16, u8, u8, u8, u32, u8);

#[derive(Deserialize)]
struct Raw {
    shapes: Vec<Vec<f64>>,
    states: Vec<RawState>,
    blocks: Vec<RawBlock>,
    instruments: Vec<Instrument>,
    items: Vec<RawItem>,
    entities: Vec<EntityInfo>,
    dynamic: HashMap<String, Vec<String>>,
    tags: HashMap<String, HashMap<String, Vec<u16>>>,
}

static DATA: OnceLock<GameData> = OnceLock::new();

/// Loads the tables once per process. `root` is the folder with `gamedata` and `datagen`.
pub fn load(root: &Path) -> Result<&'static GameData, DataError> {
    if DATA.get().is_none() {
        // If two threads race here, both build the same data and one copy is dropped.
        let _ = DATA.set(GameData::load(root)?);
    }
    Ok(data())
}

/// The loaded tables. Panics if `load` was not called first.
#[inline]
pub fn data() -> &'static GameData {
    DATA.get().expect("game data is loaded at startup")
}

fn bare(name: &str) -> String {
    name.strip_prefix("minecraft:").unwrap_or(name).to_owned()
}

fn variant<T: Copy>(names: &[&str], all: &[T], name: &str) -> Result<T, DataError> {
    let i = names.iter().position(|n| *n == name);
    i.map(|i| all[i]).ok_or_else(|| DataError::Invalid(format!("unknown name {name}; regenerate ids.rs")))
}

fn value_code(v: &str) -> Result<u8, DataError> {
    if let Ok(n) = v.parse() {
        return Ok(n);
    }
    let found = VALUE_NAMES.iter().find(|(n, _)| *n == v);
    found.map(|(_, c)| *c).ok_or_else(|| DataError::Invalid(format!("unknown property value {v}")))
}

/// The saved spelling of a property value.
pub fn value_name(p: Prop, v: u8) -> String {
    if matches!(
        p,
        Prop::Facing | Prop::VerticalDirection | Prop::Axis
    ) || v >= 32
    {
        let of_axis = |n: &str| matches!(n, "x" | "y" | "z");
        let names = VALUE_NAMES.iter().filter(|(n, c)| *c == v && of_axis(n) == (p == Prop::Axis));
        if let Some((n, _)) = names.into_iter().next() {
            return (*n).to_owned();
        }
    }
    // Everything else is a number, or yes and no.
    let number = matches!(p, Prop::Age | Prop::Bites | Prop::Candles | Prop::Charges | Prop::Delay | Prop::Distance | Prop::Dusted | Prop::Eggs | Prop::FlowerAmount | Prop::Hatch | Prop::HoneyLevel | Prop::Hydration | Prop::Layers | Prop::Level | Prop::Moisture | Prop::Note | Prop::Pickles | Prop::Power | Prop::Rotation | Prop::SegmentAmount | Prop::Stage);
    match v {
        0 | 1 if !number => (v == 1).to_string(),
        _ => v.to_string(),
    }
}

impl GameData {
    fn load(root: &Path) -> Result<Self, DataError> {
        let reports = root.join("datagen/generated/reports");
        let mut raw: Raw = read(&root.join("gamedata"), "gamedata.json")?;
        let source = Blocks::load(&reports)?;
        if source.len() != raw.blocks.len() || source.state_count() != raw.states.len() {
            return Err(DataError::Invalid("game data and block report disagree".into()));
        }

        for i in &mut raw.instruments {
            i.value = value_code(&i.name)?;
        }
        let names = |it: &mut dyn Iterator<Item = &String>| -> HashMap<String, u16> {
            it.enumerate().map(|(i, n)| (bare(n), i as u16)).collect()
        };
        let block_names = names(&mut raw.blocks.iter().map(|b| &b.name));
        let item_names = names(&mut raw.items.iter().map(|b| &b.name));
        let entity_names = names(&mut raw.entities.iter().map(|b| &b.name));

        let mut blocks = Vec::with_capacity(raw.blocks.len());
        for b in raw.blocks {
            let from = source.by_name(&b.name).ok_or_else(|| DataError::Invalid(format!("no states for {}", b.name)))?;
            let first = from.states.iter().map(|s| s.0).min().unwrap_or(0);
            let of = |i: usize| &source.state(crate::StateId(first + i as u16)).properties;
            let mut props = Vec::new();
            for (at, (key, start)) in of(0).iter().enumerate() {
                let value = |i: usize| &of(i)[at].1;
                let count = from.states.len();
                let stride = (1..count).find(|i| value(*i) != start).unwrap_or(count);
                let mut values = Vec::new();
                for i in (0..count).step_by(stride) {
                    let v = value_code(value(i))?;
                    if values.contains(&v) {
                        break;
                    }
                    values.push(v);
                }
                // State ids are a mixed-radix number. Check it, since every lookup relies on it.
                for i in 0..count {
                    if values[i / stride % values.len()] != value_code(value(i))? {
                        return Err(DataError::Invalid(format!("{}: irregular {key}", b.name)));
                    }
                }
                props.push(PropInfo { prop: variant(&Prop::NAMES, &Prop::ALL, key)?, stride: stride as u16, values });
            }
            blocks.push(BlockInfo {
                name: bare(&b.name),
                kind: variant(&Kind::NAMES, &Kind::ALL, &b.classes[0])?,
                first,
                default: State(from.default.0),
                item: 0,
                resistance: b.resistance,
                friction: b.friction,
                speed: b.speed,
                jump: b.jump,
                place_sound: b.place_sound,
                volume: b.volume,
                pitch: b.pitch,
                break_sound: b.break_sound,
                step_sound: b.step_sound,
                hit_sound: b.hit_sound,
                fall_sound: b.fall_sound,
                ignite: b.ignite,
                burn: b.burn,
                press_ticks: b.press_ticks,
                sounds: b.sounds,
                falls: b.classes.iter().any(|c| c == "FallingBlock"),
                leaves: b.classes.iter().any(|c| c == "LeavesBlock"),
                vegetation: b.classes.iter().any(|c| c == "VegetationBlock"),
                loot: b.loot.strip_prefix("blocks/").unwrap_or_default().to_owned(),
                experience: b.experience,
                refs: b.refs,
                classes: b.classes,
                props,
            });
        }

        let mut states = Vec::with_capacity(raw.states.len());
        for (i, s) in raw.states.into_iter().enumerate() {
            let id = crate::StateId(i as u16);
            // Other blocks only hold still fluids.
            let liquid = ["minecraft:water", "minecraft:lava"].contains(&source.block(source.state(id).block).name.as_str());
            let flows = liquid && source.property(id, "level") != Some("0");
            states.push(StateInfo {
                block: block_names[&bare(&source.block(source.state(crate::StateId(i as u16)).block).name)],
                collision: s.0,
                outline: s.1,
                occlusion: s.2,
                light: s.3,
                dampening: s.4,
                hardness: s.5,
                flags: s.6,
                fluid: s.7,
                fluid_amount: s.8,
                source: s.7 != 0 && !flows,
                push: [Push::PushPull, Push::Push, Push::Popped, Push::Immovable, Push::IgnoreEntity][s.9 as usize],
                sturdy: s.10,
                instrument: s.11,
            });
        }

        // Data packs may have changed what is in tags. Then all of that kind are read again, as they are within each other.
        let kinds: Vec<String> = raw.tags.keys().cloned().collect();
        let changed: Vec<String> = crate::files::tags_changed(kinds.iter().map(String::as_str)).into_iter().map(str::to_owned).collect();
        for kind in &changed {
            let number = |n: &str| match kind.as_str() {
                "block" => block_names.get(n).copied(),
                "item" => item_names.get(n).copied(),
                "entity_type" => entity_names.get(n).copied(),
                k => raw.dynamic.get(&format!("minecraft:{k}"))?.iter().position(|e| bare(e) == n).map(|i| i as u16),
            };
            let folder = format!("tags/{kind}");
            let files = crate::files::all(root, &folder).map_err(|e| DataError::Io(folder, e))?;
            let mut texts: HashMap<String, Vec<String>> = HashMap::new();
            for (name, path) in files {
                let raw = crate::files::read(&path).map_err(|e| DataError::Io(name.clone(), e))?;
                let j: Value = serde_json::from_slice(&raw).map_err(|e| DataError::Json(name.clone(), e))?;
                texts.insert(name, j["values"].as_array().into_iter().flatten().filter_map(|v| Some(v.as_str().or(v["id"].as_str())?.to_owned())).collect());
            }
            fn gather(texts: &HashMap<String, Vec<String>>, tag: &str, number: &dyn Fn(&str) -> Option<u16>, seen: &mut Vec<String>, out: &mut Vec<u16>) {
                if seen.iter().any(|s| s == tag) {
                    return;
                }
                seen.push(tag.to_owned());
                for v in texts.get(tag).into_iter().flatten() {
                    match v.strip_prefix('#') {
                        Some(t) => gather(texts, &bare(t), number, seen, out),
                        None => out.extend(number(&bare(v)).filter(|n| !out.contains(n))),
                    }
                }
            }
            let mut all: HashMap<String, Vec<u16>> = HashMap::new();
            for name in texts.keys() {
                let mut out = Vec::new();
                gather(&texts, name, &number, &mut Vec::new(), &mut out);
                all.insert(name.clone(), out);
            }
            // Those that only the game itself fills, if there are any, stay.
            raw.tags.entry(kind.clone()).or_default().extend(all);
        }
        let block_ids = &raw.tags["block"];
        let mut items = Vec::with_capacity(raw.items.len());
        for (id, it) in raw.items.into_iter().enumerate() {
            let name = bare(&it.name);
            let mut report: Value = read(&reports, &format!("minecraft/components/item/{name}.json"))?;
            let c = report["components"].take();
            let num = |v: &Value| v.as_f64().unwrap_or(0.0);
            let modifier = |kind: &str| -> f64 {
                let all = c["minecraft:attribute_modifiers"].as_array();
                let hits = all.into_iter().flatten().filter(|m| m["type"] == format!("minecraft:{kind}"));
                hits.map(|m| num(&m["amount"])).sum()
            };
            let tool = &c["minecraft:tool"];
            let mut rules = Vec::new();
            for r in tool["rules"].as_array().into_iter().flatten() {
                let mut on = vec![false; blocks.len()];
                let list = match &r["blocks"] {
                    Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                    v => vec![v.as_str().unwrap_or_default()],
                };
                for n in list {
                    match n.strip_prefix('#') {
                        Some(tag) => block_ids[&bare(tag)].iter().for_each(|b| on[*b as usize] = true),
                        None => on[block_names[&bare(n)] as usize] = true,
                    }
                }
                rules.push(ToolRule {
                    blocks: on,
                    speed: r["speed"].as_f64().map(|v| v as f32),
                    correct: r["correct_for_drops"].as_bool(),
                });
            }
            let block = it.block.map(|b| block_names[&bare(&b)]);
            if let Some(b) = block {
                blocks[b as usize].item = id as u16;
            }
            let wall_block = it.wall_block.map(|b| block_names[&bare(&b)]);
            if let Some(b) = wall_block {
                blocks[b as usize].item = id as u16;
            }
            let food = &c["minecraft:food"];
            let entity = it.entity.or(it.spawned).map(|e| entity_names[&bare(&e)]);
            let spawns = c["minecraft:entity_data"]["id"].as_str().map(|e| entity_names[&bare(e)]);
            items.push(ItemInfo {
                kind: variant(&ItemKind::NAMES, &ItemKind::ALL, &it.classes[0])?,
                max_stack: it.max_stack,
                max_damage: c["minecraft:max_damage"].as_i64().unwrap_or(0) as i32,
                block,
                wall_block,
                entity: entity.or(spawns),
                remainder: it.remainder,
                food: food.is_object().then(|| Food {
                    nutrition: num(&food["nutrition"]) as i32,
                    saturation: num(&food["saturation"]) as f32,
                    always: food["can_always_eat"] == true,
                }),
                tool: rules,
                tool_damage: if tool.is_object() { tool["damage_per_block"].as_i64().unwrap_or(1) as i32 } else { 0 },
                weapon_damage: match &c["minecraft:weapon"] {
                    Value::Object(w) => w.get("item_damage_per_attack").map_or(1, |v| num(v) as i32),
                    _ => 0,
                },
                attack_damage: modifier("attack_damage"),
                attack_speed: modifier("attack_speed"),
                armor: modifier("armor"),
                toughness: modifier("armor_toughness"),
                modifiers: c["minecraft:attribute_modifiers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|m| {
                        let id = bare(m["type"].as_str()?);
                        Some(Modifier {
                            attribute: crate::ids::ATTRIBUTE_NAMES.iter().position(|n| *n == id)? as u8,
                            amount: num(&m["amount"]),
                            operation: match m["operation"].as_str()? {
                                "add_multiplied_base" => 1,
                                "add_multiplied_total" => 2,
                                _ => 0,
                            },
                            slot: m["slot"].as_str().unwrap_or("any").to_owned(),
                        })
                    })
                    .collect(),
                slot: c["minecraft:equippable"]["slot"].as_str().map(str::to_owned),
                breaks_shield: num(&c["minecraft:weapon"]["disable_blocking_for_seconds"]) as f32,
                components: c,
                name,
            });
        }

        let mut entities = raw.entities;
        let mobs: Value = read(&root.join("gamedata"), "mobs.json")?;
        for e in &mut entities {
            e.fill(&mobs[&e.name], &item_names);
            e.name = bare(&e.name);
        }
        let folder = root.join("datagen/generated/data/minecraft/damage_type");
        let damages = raw.dynamic["minecraft:damage_type"].iter().map(|n| read(&folder, &format!("{}.json", bare(n)))).collect::<Result<_, _>>()?;
        // Lists the generated file leaves out. The game numbers them by name.
        let names = |of: &str| -> Result<Vec<String>, DataError> {
            let folder = root.join("datagen/generated/data/minecraft").join(of);
            let files = crate::files::list(&folder).map_err(|e| DataError::Io(folder.display().to_string(), e))?;
            let mut all: Vec<String> = files.iter().filter_map(|f| Some(f.0.file_name()?.to_str()?.strip_suffix(".json")?.to_owned())).collect();
            all.sort();
            Ok(all)
        };
        let mut more = vec![("zombie_nautilus_variant".to_owned(), names("zombie_nautilus_variant")?)];
        let mut voices = HashMap::new();
        for of in ["wolf", "cat", "pig", "cow", "chicken"].map(|n| format!("{n}_sound_variant")) {
            let folder = root.join("datagen/generated/data/minecraft").join(&of);
            let mut all = Vec::new();
            more.push((of.clone(), names(&of)?));
            for n in names(&of)? {
                let v: Value = read(&folder, &format!("{n}.json"))?;
                let set = |v: &Value| -> HashMap<String, u16> {
                    v.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.strip_suffix("_sound")?.to_owned(), sound_id(v.as_str()?)?))).collect()
                };
                // Calves sound like cows.
                all.push([&v["adult_sounds"], &v["baby_sounds"]].map(|part| set(if part.is_null() { &v } else { part })));
            }
            voices.insert(of, all);
        }
        let list = |n: &str| raw.dynamic[n].iter().map(|s| bare(s)).collect::<Vec<_>>();
        let biomes = list("minecraft:worldgen/biome");
        let mut dynamic: HashMap<String, Vec<String>> = raw.dynamic.iter().map(|(k, v)| (bare(k), v.iter().map(|n| bare(n)).collect())).collect();
        dynamic.extend(more);
        let fixed: HashMap<String, crate::RawRegistry> = read(&root.join("datagen/generated/reports"), "registries.json")?;
        for (k, r) in fixed {
            let mut names: Vec<_> = r.entries.into_iter().map(|(n, e)| (e.protocol_id, bare(&n))).collect();
            names.sort_unstable();
            dynamic.entry(bare(&k)).or_insert_with(|| names.into_iter().map(|n| n.1).collect());
        }
        // These are only in files. Clients are told of them in the order of the alphabet.
        for kind in [
            "instrument", "worldgen/structure", "dialog", "wolf_sound_variant", "pig_sound_variant", "cat_sound_variant", "cow_sound_variant", "chicken_sound_variant", "zombie_nautilus_variant", "sulfur_cube_archetype",
        ] {
            let all = crate::files::list(&root.join("datagen/generated/data/minecraft").join(kind)).into_iter().flatten();
            let mut names: Vec<_> = all.filter_map(|f| Some(f.0.file_stem()?.to_string_lossy().into_owned())).collect();
            names.sort_unstable();
            dynamic.entry(kind.into()).or_insert(names);
        }
        // What packs add comes behind Mojang's own.
        for kind in ["dialog", "enchantment"] {
            let mut new: Vec<String> = crate::files::all(root, kind).into_iter().flatten().map(|f| f.0).filter(|n| n.contains(':')).collect();
            new.sort_unstable();
            dynamic.entry(kind.into()).or_default().extend(new);
        }
        let t = &raw.tags;
        let mut tags = raw.tags.clone();
        let folder = root.join("datagen/generated/data/minecraft/tags/instrument");
        for name in ["goat_horns", "regular_goat_horns", "screaming_goat_horns"] {
            let j: Value = read(&folder, &format!("{name}.json"))?;
            let number = |v: &Value| dynamic.get("instrument")?.iter().position(|n| *n == bare(v.as_str().unwrap_or_default())).map(|i| i as u16);
            let list = j["values"].as_array().into_iter().flatten().filter_map(number).collect();
            tags.entry("instrument".into()).or_default().insert(name.into(), list);
        }
        Ok(Self {
            tags,
            changed,
            block_tags: Tags::new(&BlockTag::NAMES, &t["block"], blocks.len()),
            item_tags: Tags::new(&ItemTag::NAMES, &t["item"], items.len()),
            entity_tags: Tags::new(&EntityTag::NAMES, &t["entity_type"], entities.len()),
            biome_tags: Tags::new(&BiomeTag::NAMES, &t["worldgen/biome"], biomes.len()),
            damage_tags: Tags::new(&DamageTag::NAMES, &t["damage_type"], raw.dynamic["minecraft:damage_type"].len()),
            shapes: raw.shapes.iter().map(|s| s.chunks_exact(6).map(|b| b.try_into().expect("six numbers")).collect()).collect(),
            dimension_types: list("minecraft:dimension_type"),
            clocks: list("minecraft:world_clock"),
            dynamic,
            instruments: raw.instruments,
            biomes,
            states,
            blocks,
            items,
            entities,
            damages,
            voices,
            block_names,
            item_names,
            entity_names,
        })
    }

    /// A sound of an animal with a voice of its own.
    pub fn voice(&self, registry: &str, number: usize, young: bool, what: &str) -> Option<u16> {
        self.voices.get(registry)?.get(number)?[young as usize].get(what).copied()
    }

    /// The id of an entry in a registry.
    pub fn entry(&self, registry: &str, name: &str) -> Option<u16> {
        self.dynamic.get(registry)?.iter().position(|n| n == name).map(|i| i as u16)
    }

    pub fn entries(&self, registry: &str) -> &[String] {
        self.dynamic.get(registry).map_or(&[], |v| v)
    }

    /// All tags, by what they are about.
    pub fn all_tags(&self) -> impl Iterator<Item = (&str, &HashMap<String, Vec<u16>>)> {
        self.tags.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Everything in a tag. For setup, not for ticking.
    /// Whether there is such a list, even if nothing is in it.
    pub fn has_tag(&self, registry: &str, tag: &str) -> bool {
        let t = tag.trim_start_matches("minecraft:");
        self.tags.get(registry).is_some_and(|l| l.contains_key(t) || l.contains_key(&format!("minecraft:{t}")))
    }

    pub fn tagged(&self, registry: &str, tag: &str) -> Vec<u16> {
        let list = self.tags.get(registry).and_then(|t| t.get(tag).or_else(|| t.get(&format!("minecraft:{tag}"))));
        list.cloned().unwrap_or_default()
    }

    pub fn block_id(&self, name: &str) -> Option<u16> {
        self.block_names.get(name.strip_prefix("minecraft:").unwrap_or(name)).copied()
    }

    pub fn item_id(&self, name: &str) -> Option<u16> {
        self.item_names.get(name.strip_prefix("minecraft:").unwrap_or(name)).copied()
    }

    pub fn entity_id(&self, name: &str) -> Option<u16> {
        self.entity_names.get(name.strip_prefix("minecraft:").unwrap_or(name)).copied()
    }

    pub fn item_tag(&self, tag: ItemTag, item: u16) -> bool {
        self.item_tags.has(tag as usize, item)
    }

    pub fn entity_tag(&self, tag: EntityTag, entity: u16) -> bool {
        self.entity_tags.has(tag as usize, entity)
    }

    pub fn biome_tag(&self, tag: BiomeTag, biome: u8) -> bool {
        self.biome_tags.has(tag as usize, biome as u16)
    }

    pub fn damage_tag(&self, tag: DamageTag, damage: u8) -> bool {
        self.damage_tags.has(tag as usize, damage as u16)
    }
}

/// The default state of a block.
#[inline]
pub fn default_state(block: u16) -> State {
    data().blocks[block as usize].default
}

impl State {
    #[inline]
    pub fn info(self) -> &'static StateInfo {
        &data().states[self.0 as usize]
    }

    #[inline]
    pub fn block(self) -> u16 {
        self.info().block
    }

    #[inline]
    pub fn block_info(self) -> &'static BlockInfo {
        &data().blocks[self.block() as usize]
    }

    #[inline]
    pub fn kind(self) -> Kind {
        self.block_info().kind
    }

    #[inline]
    pub fn is(self, block: u16) -> bool {
        self.block() == block
    }

    #[inline]
    pub fn tag(self, tag: BlockTag) -> bool {
        data().block_tags.has(tag as usize, self.block())
    }

    /// The value of a property, or `None` if the block does not have it.
    #[inline]
    pub fn get(self, p: Prop) -> Option<u8> {
        let b = self.block_info();
        let i = b.props.iter().find(|i| i.prop == p)?;
        Some(i.values[((self.0 - b.first) / i.stride) as usize % i.values.len()])
    }

    /// The value of a property the block is known to have. Absent properties read as 0.
    #[inline]
    pub fn val(self, p: Prop) -> u8 {
        self.get(p).unwrap_or(0)
    }

    /// Whether a boolean property is present and true.
    #[inline]
    pub fn on(self, p: Prop) -> bool {
        self.val(p) == 1
    }

    /// The same state with one property changed. Unchanged if the block lacks the property or value.
    #[inline]
    #[must_use]
    pub fn with(self, p: Prop, v: u8) -> State {
        let b = self.block_info();
        let Some(i) = b.props.iter().find(|i| i.prop == p) else { return self };
        let Some(new) = i.values.iter().position(|x| *x == v) else { return self };
        let old = ((self.0 - b.first) / i.stride) as usize % i.values.len();
        State((self.0 as i32 + (new as i32 - old as i32) * i.stride as i32) as u16)
    }

    #[inline]
    #[must_use]
    pub fn with_bool(self, p: Prop, v: bool) -> State {
        self.with(p, v as u8)
    }

    /// The state with the next value of a property, starting over after the last.
    #[must_use]
    pub fn cycle(self, p: Prop) -> State {
        let b = self.block_info();
        let Some(i) = b.props.iter().find(|i| i.prop == p) else { return self };
        let old = ((self.0 - b.first) / i.stride) as usize % i.values.len();
        self.with(p, i.values[(old + 1) % i.values.len()])
    }

    /// This block with every property it shares with `from` copied over.
    #[must_use]
    pub fn copy_from(self, from: State) -> State {
        from.block_info().properties(from).fold(self, |s, (p, v)| s.with(p, v))
    }

    /// The largest value of a property.
    pub fn max(self, p: Prop) -> u8 {
        let b = self.block_info();
        b.props.iter().find(|i| i.prop == p).and_then(|i| i.values.iter().max().copied()).unwrap_or(0)
    }

    #[inline]
    fn flag(self, f: u16) -> bool {
        self.info().flags & f != 0
    }

    #[inline]
    pub fn is_air(self) -> bool {
        self.flag(flag::AIR)
    }

    #[inline]
    pub fn replaceable(self) -> bool {
        self.flag(flag::REPLACEABLE)
    }

    #[inline]
    pub fn needs_tool(self) -> bool {
        self.flag(flag::NEEDS_TOOL)
    }

    /// Whether redstone power passes through, as through a full solid block.
    #[inline]
    pub fn conductor(self) -> bool {
        self.flag(flag::CONDUCTOR)
    }

    #[inline]
    pub fn random_ticks(self) -> bool {
        self.flag(flag::RANDOM_TICKS)
    }

    #[inline]
    pub fn sky_passes(self) -> bool {
        self.flag(flag::SKY_PASSES)
    }

    #[inline]
    pub fn occludes(self) -> bool {
        self.flag(flag::OCCLUDES)
    }

    /// Whether light has to look at the shape, as with slabs and stairs.
    #[inline]
    pub fn light_shape(self) -> bool {
        self.flag(flag::LIGHT_SHAPE)
    }

    #[inline]
    pub fn suffocates(self) -> bool {
        self.flag(flag::SUFFOCATES)
    }

    #[inline]
    pub fn has_block_entity(self) -> bool {
        self.flag(flag::BLOCK_ENTITY)
    }

    #[inline]
    pub fn signal_source(self) -> bool {
        self.flag(flag::SIGNAL)
    }

    #[inline]
    pub fn has_analog(self) -> bool {
        self.flag(flag::ANALOG)
    }

    #[inline]
    pub fn burns(self) -> bool {
        self.flag(flag::BURNS)
    }

    #[inline]
    pub fn solid(self) -> bool {
        self.flag(flag::SOLID)
    }

    /// Whether the face can carry something. `dir` uses the network order.
    #[inline]
    pub fn sturdy(self, dir: u8, support: Support) -> bool {
        self.info().sturdy >> (support as u32 * 6 + dir as u32) & 1 != 0
    }

    #[inline]
    pub fn collision(self) -> &'static [Box6] {
        &data().shapes[self.info().collision as usize]
    }

    #[inline]
    pub fn outline(self) -> &'static [Box6] {
        &data().shapes[self.info().outline as usize]
    }

    #[inline]
    pub fn has_fluid(self) -> bool {
        self.info().fluid != 0
    }

    /// Still or flowing water, also inside another block.
    #[inline]
    pub fn is_water(self) -> bool {
        self.info().fluid == crate::ids::fluid::WATER
    }

    #[inline]
    pub fn is_water_source(self) -> bool {
        self.is_water() && self.info().source
    }

    /// Water at full height, which includes falling water.
    #[inline]
    pub fn is_full_water(self) -> bool {
        self.is_water() && self.info().fluid_amount == 8
    }

    #[inline]
    pub fn is_lava(self) -> bool {
        self.info().fluid == crate::ids::fluid::LAVA
    }

    #[inline]
    pub fn is_source(self) -> bool {
        self.info().source
    }

    #[inline]
    pub fn is_liquid_block(self) -> bool {
        self.kind() == Kind::LiquidBlock
    }

    /// A full cube that hides everything behind it.
    #[inline]
    pub fn solid_render(self) -> bool {
        self.occludes() && self.covers(self.info().occlusion, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
    }

    fn covers(self, shape: u16, all: Box6) -> bool {
        data().shapes[shape as usize].first() == Some(&all)
    }
}
