//! Block states, registries and packet ids, read from the reports that Mojang's server generates.
//! Nothing from Mojang is shipped with Voxspire.

pub mod game;
pub mod ids;

pub use game::{
    AIR, ATTRIBUTES, BlockInfo, DamageInfo, EntityInfo, GameData, GoalInfo, Instrument, ItemInfo, MobInfo, Modifier, Push, State, Support, data, default_state, sound_id,
    value_name,
};

use serde::Deserialize;
use std::{collections::HashMap, fs, io, path::Path};

#[derive(Debug)]
pub enum DataError {
    Io(String, io::Error),
    Json(String, serde_json::Error),
    Invalid(String),
}

impl std::fmt::Display for DataError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(p, e) => write!(f, "{p}: {e}"),
            Self::Json(p, e) => write!(f, "{p}: {e}"),
            Self::Invalid(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for DataError {}

fn read<T: serde::de::DeserializeOwned>(dir: &Path, name: &str) -> Result<T, DataError> {
    let path = dir.join(name);
    let shown = path.display().to_string();
    let bytes = fs::read(&path).map_err(|e| DataError::Io(shown.clone(), e))?;
    serde_json::from_slice(&bytes).map_err(|e| DataError::Json(shown, e))
}

/// Reads any JSON file.
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, DataError> {
    read(path.parent().unwrap_or(Path::new(".")), &path.file_name().unwrap_or_default().to_string_lossy())
}

/// The worlds of one server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dimension {
    #[default]
    Overworld,
    Nether,
    End,
}

impl Dimension {
    pub const ALL: [Dimension; 3] = [Dimension::Overworld, Dimension::Nether, Dimension::End];

    /// Its name, without `minecraft:`.
    pub fn name(self) -> &'static str {
        ["overworld", "the_nether", "the_end"][self as usize]
    }

    pub fn named(name: &str) -> Option<Self> {
        let name = name.trim_start_matches("minecraft:");
        Self::ALL.into_iter().find(|d| d.name() == name)
    }

    /// The lowest height for blocks.
    pub fn min_y(self) -> i32 {
        if self == Dimension::Overworld { -64 } else { 0 }
    }

    /// Whether there is any light from above.
    pub fn has_sky(self) -> bool {
        self != Dimension::Nether
    }

    /// Where the sea, or the lava of the Nether, begins.
    pub fn sea_level(self) -> i32 {
        [63, 32, 0][self as usize]
    }

    /// How high the land is that comes from noise, from `min_y`.
    pub fn land_height(self) -> i32 {
        if self == Dimension::Overworld { 384 } else { 128 }
    }

    /// The first height above all blocks.
    pub fn max_y(self) -> i32 {
        if self == Dimension::Overworld { 320 } else { 256 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StateId(pub u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockId(pub u16);

#[derive(Debug)]
pub struct ReportState {
    pub block: BlockId,
    pub properties: Vec<(String, String)>,
}

#[derive(Debug)]
pub struct Block {
    pub name: String,
    pub default: StateId,
    pub states: Vec<StateId>,
}

#[derive(Debug)]
pub struct Blocks {
    blocks: Vec<Block>,
    states: Vec<ReportState>,
    by_name: HashMap<String, BlockId>,
}

#[derive(Deserialize)]
struct RawBlock {
    states: Vec<RawState>,
}

#[derive(Deserialize)]
struct RawState {
    id: u16,
    #[serde(default)]
    default: bool,
    #[serde(default)]
    properties: std::collections::BTreeMap<String, String>,
}

impl Blocks {
    pub fn load(reports: &Path) -> Result<Self, DataError> {
        let raw: HashMap<String, RawBlock> = read(reports, "blocks.json")?;
        let total: usize = raw.values().map(|b| b.states.len()).sum();
        let mut states: Vec<Option<ReportState>> = (0..total).map(|_| None).collect();
        let mut raw: Vec<_> = raw.into_iter().collect();
        // State ids are handed out in registry order, so this restores that order.
        raw.sort_by_key(|(_, b)| b.states.iter().map(|s| s.id).min());

        let mut blocks = Vec::with_capacity(raw.len());
        let mut by_name = HashMap::with_capacity(raw.len());
        for (name, block) in raw {
            let id = BlockId(blocks.len() as u16);
            let mut default = None;
            let mut ids = Vec::with_capacity(block.states.len());
            for s in block.states {
                if s.default {
                    default = Some(StateId(s.id));
                }
                ids.push(StateId(s.id));
                let slot = states.get_mut(s.id as usize).ok_or_else(|| {
                    DataError::Invalid(format!("{name}: state id {} leaves a gap", s.id))
                })?;
                if slot.is_some() {
                    return Err(DataError::Invalid(format!("state id {} used twice", s.id)));
                }
                *slot = Some(ReportState {
                    block: id,
                    properties: s.properties.into_iter().collect(),
                });
            }
            let default = default
                .ok_or_else(|| DataError::Invalid(format!("{name} has no default state")))?;
            by_name.insert(name.clone(), id);
            blocks.push(Block { name, default, states: ids });
        }
        // Every slot is filled: there are as many unique in-range ids as slots.
        let states = states.into_iter().flatten().collect();
        Ok(Self { blocks, states, by_name })
    }

    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    pub fn state_count(&self) -> usize {
        self.states.len()
    }

    pub fn by_name(&self, name: &str) -> Option<&Block> {
        self.by_name.get(name).map(|id| self.block(*id))
    }

    pub fn block(&self, id: BlockId) -> &Block {
        &self.blocks[id.0 as usize]
    }

    pub fn state(&self, id: StateId) -> &ReportState {
        &self.states[id.0 as usize]
    }

    pub fn property(&self, id: StateId, name: &str) -> Option<&str> {
        let p = &self.state(id).properties;
        p.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    /// The state that differs from `id` only in one property.
    pub fn with(&self, id: StateId, name: &str, value: &str) -> Option<StateId> {
        let from = &self.state(id).properties;
        from.iter().find(|(k, _)| k == name)?;
        self.block(self.state(id).block).states.iter().copied().find(|s| {
            self.state(*s)
                .properties
                .iter()
                .zip(from)
                .all(|((k, v), (_, old))| if k == name { v == value } else { v == old })
        })
    }
}

#[derive(Deserialize)]
struct RawId {
    protocol_id: i32,
}

#[derive(Deserialize)]
struct RawRegistry {
    entries: HashMap<String, RawId>,
}

/// Name to network id, for every built-in registry.
#[derive(Debug)]
pub struct Registries(HashMap<String, HashMap<String, i32>>);

impl Registries {
    pub fn load(reports: &Path) -> Result<Self, DataError> {
        let raw: HashMap<String, RawRegistry> = read(reports, "registries.json")?;
        Ok(Self(
            raw.into_iter()
                .map(|(k, v)| {
                    let entries = v.entries.into_iter().map(|(n, i)| (n, i.protocol_id));
                    (k, entries.collect())
                })
                .collect(),
        ))
    }

    pub fn id(&self, registry: &str, name: &str) -> Option<i32> {
        self.0.get(registry)?.get(name).copied()
    }

    pub fn len_of(&self, registry: &str) -> usize {
        self.0.get(registry).map_or(0, HashMap::len)
    }
}

/// Packet ids by connection phase, direction and name.
#[derive(Debug)]
pub struct Packets(HashMap<String, HashMap<String, HashMap<String, i32>>>);

impl Packets {
    pub fn load(reports: &Path) -> Result<Self, DataError> {
        type Raw = HashMap<String, HashMap<String, HashMap<String, RawId>>>;
        let raw: Raw = read(reports, "packets.json")?;
        let ids = |m: HashMap<String, RawId>| m.into_iter().map(|(n, i)| (n, i.protocol_id)).collect();
        Ok(Self(
            raw.into_iter()
                .map(|(phase, dirs)| (phase, dirs.into_iter().map(|(d, m)| (d, ids(m))).collect()))
                .collect(),
        ))
    }

    pub fn id(&self, phase: &str, direction: &str, name: &str) -> Option<i32> {
        self.0.get(phase)?.get(direction)?.get(name).copied()
    }
}
