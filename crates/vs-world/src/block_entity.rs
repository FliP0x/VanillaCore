//! Extra data that some blocks carry.

use crate::blocks::{beacon::Beacon, brush::Brushed, heart::Heart, hive::Hive, spawner::Spawner, trial::{Trial, Vault}};
use crate::item::{Stack, Value};
use crate::pos::Dir;
use vs_data::State;
use vs_data::ids::{Kind, block_entity as kind, component};
use vs_net::Reader;
use vs_net::nbt::{Compound, Nbt};

#[derive(Clone, Debug)]
pub struct BlockEntity {
    pub state: State,
    pub data: Data,
    /// Ties the entity to its place in the world's ticking order. Zero if it does not tick.
    pub ticker: u32,
}

#[derive(Clone, Debug)]
pub enum Data {
    /// The signal a comparator gives.
    Comparator(i32),
    /// A block on its way, pushed or pulled by a piston.
    Moving(Moving),
    /// A block that holds items.
    Items(Box<Items>),
    Sign(Box<Sign>),
    /// Kept for clients and save files only, such as the pattern of a banner.
    Other(Box<Compound>),
    Beacon(Box<Beacon>),
    Hive(Box<Hive>),
    Gateway(Box<crate::blocks::gateway::Gateway>),
    Heart(Box<Heart>),
    /// A sculk sensor or shrieker.
    Listener(Box<crate::sculk::Listener>),
    Spreader(Box<crate::feature::sculk::Spreader>),
    Spawner(Box<Spawner>),
    Trial(Box<Trial>),
    Vault(Box<Vault>),
    Brushed(Box<Brushed>),
    /// Measures the sky once a second.
    Daylight,
    Conduit(Box<crate::blocks::conduit::Conduit>),
    /// Potent sulfur: seconds until it starts or stops to erupt.
    Geyser(i32),
    /// An ender chest: who looks inside.
    Lid(Vec<i32>),
    /// Nothing to remember.
    Plain,
}

#[derive(Clone, Debug, Default)]
pub struct Items {
    pub slots: Vec<Stack>,
    /// Players looking inside.
    pub viewers: Vec<i32>,
    pub name: Option<Nbt>,
    pub work: Work,
    /// A loot table and its seed, rolled when someone looks inside for the first time.
    pub loot: Option<(String, i64)>,
    pub shop: Option<Box<crate::shops::Shop>>,
    /// Not for crafting from a distance.
    pub kept: bool,
}

/// What a container does with its items.
#[derive(Clone, Debug, Default)]
pub enum Work {
    #[default]
    None,
    Oven(OvenWork),
    Hopper { wait: i32, ticked: i64 },
    Brew(BrewWork),
    Campfire { done: [i32; 4], total: [i32; 4] },
    /// Disabled slots, one bit each, and ticks left of showing the crafting animation.
    Crafter { off: u16, flash: i32 },
    Book { page: i32 },
    /// When the music began, how long it lasts (0 while nothing plays), and the slot of the chest above it came from.
    Disc { since: i64, length: i64, slot: Option<i32> },
    /// Items a decorated pot shows behind, left, right and in front. Zero for none.
    Pot { sides: [u16; 4] },
}

const SIDES: [&str; 4] = ["back", "left", "right", "front"];

/// The sides of a pot as part of its item.
pub fn pot_component(sides: &[u16; 4]) -> Value {
    let mut w = vs_net::Writer::new();
    for s in sides {
        w.bool(*s != 0);
        if *s != 0 {
            w.varint(*s as i32).varint(1).varint(0).varint(0);
        }
    }
    Value::Raw(w.0.into())
}

pub fn pot_sides(it: &Stack) -> [u16; 4] {
    let mut out = [0; 4];
    if let Some(Value::Raw(b)) = it.get(component::POT_DECORATIONS) {
        let mut r = Reader::new(b);
        for s in &mut out {
            match r.bool() {
                Ok(true) => {}
                Ok(false) => continue,
                Err(_) => break,
            }
            let (Ok(id), Ok(_)) = (r.varint(), r.varint()) else { break };
            *s = if (1..vs_data::data().items.len() as i32).contains(&id) { id as u16 } else { 0 };
            // Anything special about the sherd is not kept, and nothing can be read after it.
            let (Ok(0), Ok(0)) = (r.varint(), r.varint()) else { break };
        }
    }
    out
}

/// `sherds`, as saved and as clients want it.
pub fn save_sides(c: &mut Compound, sides: &[u16; 4]) {
    if *sides == [0; 4] {
        return;
    }
    let mut s = Compound::new();
    for (k, i) in SIDES.iter().zip(sides).filter(|(_, i)| **i != 0) {
        s.set(k, Stack::new(*i, 1).nbt());
    }
    c.set("sherds", s);
}

pub fn read_sides(c: &Compound) -> [u16; 4] {
    let Some(s) = c.compound("sherds") else { return [0; 4] };
    SIDES.map(|k| s.compound(k).map_or(0, |i| Stack::read_nbt(i).item))
}

#[derive(Clone, Debug, Default)]
pub struct OvenWork {
    pub lit: i32,
    pub lit_total: i32,
    pub cook: i32,
    pub cook_total: i32,
    pub speed: f32,
    /// Items cooked by experience per item, not yet collected.
    pub earned: Vec<(f32, i32)>,
}

#[derive(Clone, Debug, Default)]
pub struct BrewWork {
    pub left: i32,
    pub total: i32,
    pub fuel: i32,
    pub fuel_total: i32,
    pub ingredient: u16,
    pub bottles: u8,
}

#[derive(Clone, Debug, Default)]
pub struct Sign {
    /// Front and back.
    pub sides: [SignText; 2],
    pub waxed: bool,
    pub editor: Option<i32>,
}

#[derive(Clone, Debug)]
pub struct SignText {
    pub lines: [Nbt; 4],
    pub color: String,
    pub glowing: bool,
}

impl Default for SignText {
    fn default() -> Self {
        Self { lines: std::array::from_fn(|_| Nbt::from("")), color: "black".into(), glowing: false }
    }
}

impl SignText {
    pub fn nbt(&self) -> Compound {
        Compound::new()
            .with("messages", self.lines.to_vec())
            .with("color", self.color.as_str())
            .with("has_glowing_text", self.glowing)
    }

    pub fn read(c: &Compound) -> Self {
        let mut out = Self::default();
        for (i, l) in c.list("messages").iter().take(4).enumerate() {
            out.lines[i] = l.clone();
        }
        out.color = c.str("color").unwrap_or("black").to_owned();
        out.glowing = c.int("has_glowing_text").unwrap_or(0) != 0;
        out
    }
}

#[derive(Clone, Debug)]
pub struct Moving {
    pub state: State,
    pub dir: Dir,
    pub extending: bool,
    /// Whether this is the piston itself rather than a block it moves.
    pub source: bool,
    pub progress: f32,
    pub old_progress: f32,
    pub last_ticked: i64,
}

impl Data {
    pub fn items(&self) -> Option<&Items> {
        match self {
            Data::Items(i) => Some(i),
            _ => None,
        }
    }

    pub fn items_mut(&mut self) -> Option<&mut Items> {
        match self {
            Data::Items(i) => Some(i),
            _ => None,
        }
    }
}

impl BlockEntity {
    /// What clients need to draw the block, or `None` if the state says it all.
    pub fn shown(&self) -> Compound {
        match &self.data {
            Data::Sign(s) => Compound::new()
                .with("front_text", s.sides[0].nbt())
                .with("back_text", s.sides[1].nbt())
                .with("is_waxed", s.waxed),
            // Its command is for operators only.
            Data::Other(_) if self.state.kind() == Kind::CommandBlock => Compound::new(),
            Data::Other(c) => (**c).clone(),
            Data::Items(i) if matches!(self.state.kind(), Kind::CampfireBlock | Kind::ShelfBlock) => {
                Compound::new().with("Items", saved_items(&i.slots))
            }
            Data::Items(i) if self.state.kind() == Kind::DecoratedPotBlock => {
                let mut c = Compound::new();
                if !i.slots[0].is_empty() {
                    c.set("item", i.slots[0].nbt());
                }
                if let Work::Pot { sides } = &i.work {
                    save_sides(&mut c, sides);
                }
                c
            }
            Data::Moving(m) => m.nbt(),
            Data::Beacon(b) => b.nbt(),
            Data::Spawner(s) => s.nbt(),
            Data::Trial(t) => t.shown(self.state),
            Data::Vault(v) => v.shown(),
            Data::Brushed(b) => b.nbt(),
            Data::Gateway(g) => g.nbt(),
            Data::Conduit(c) => c.nbt(),
            _ => Compound::new(),
        }
    }
}

impl Moving {
    pub fn nbt(&self) -> Compound {
        Compound::new()
            .with("blockState", state_nbt(self.state))
            .with("facing", self.dir.id() as i32)
            .with("progress", self.old_progress)
            .with("extending", self.extending)
            .with("source", self.source)
    }
}

/// The same as Mojang's files have it since 26.4: a block as it usually is goes by its name alone.
pub fn state_short(s: State) -> Nbt {
    if vs_data::default_state(s.block()) == s { format!("minecraft:{}", s.block_info().name).as_str().into() } else { state_nbt(s).into() }
}

pub fn state_nbt(s: State) -> Compound {
    let info = s.block_info();
    let mut c = Compound::new().with("id", format!("minecraft:{}", info.name).as_str());
    let mut props = Compound::new();
    let mut any = false;
    for (p, v) in info.properties(s) {
        any = true;
        props.set(vs_data::ids::Prop::NAMES[p as usize], info.value_name(p, v).as_str());
    }
    if any {
        c.set("properties", props);
    }
    c
}

pub fn read_state(c: &Compound) -> Option<State> {
    // Older files have other names for the same.
    let b = vs_data::data().block_id(c.str("id").or(c.str("Name"))?)?;
    let props = c.compound("properties").or(c.compound("Properties"));
    let info = &vs_data::data().blocks[b as usize];
    Some(match props {
        Some(p) => info.state_with(p.entries().filter_map(|(k, v)| Some((k, v.as_str()?)))),
        None => info.default,
    })
}

/// Item stacks with their slot numbers, as saved.
pub fn saved_items(slots: &[Stack]) -> Vec<Nbt> {
    let full = slots.iter().enumerate().filter(|(_, s)| !s.is_empty());
    full.map(|(i, s)| {
        let mut c = s.nbt();
        c.set("Slot", i as i8);
        c.into()
    })
    .collect()
}

pub fn read_items(list: &[Nbt], slots: &mut [Stack]) {
    for c in list.iter().filter_map(Nbt::as_compound) {
        let i = c.int("Slot").unwrap_or(0) as u8 as usize;
        if let Some(s) = slots.get_mut(i) {
            *s = Stack::read_nbt(c);
        }
    }
}

/// Whether clients hear of changes, `getUpdatePacket`. They learn about others only with the whole chunk.
pub fn shows_changes(k: u8) -> bool {
    use kind::*;
    matches!(
        k,
        BANNER | BEACON | BRUSHABLE_BLOCK | CAMPFIRE | CONDUIT | COPPER_GOLEM_STATUE | CREAKING_HEART | DECORATED_POT | JIGSAW | SHELF | SIGN | HANGING_SIGN | SKULL
            | MOB_SPAWNER | STRUCTURE_BLOCK | TEST_BLOCK | TEST_INSTANCE_BLOCK | END_GATEWAY | TRIAL_SPAWNER | VAULT
    )
}

/// Type number of the block entity, as clients know it.
pub fn type_of(s: State) -> Option<u8> {
    use Kind::*;
    Some(match s.kind() {
        FurnaceBlock => kind::FURNACE,
        ChestBlock | CopperChestBlock | WeatheringCopperChestBlock => kind::CHEST,
        TrappedChestBlock => kind::TRAPPED_CHEST,
        EnderChestBlock => kind::ENDER_CHEST,
        JukeboxBlock => kind::JUKEBOX,
        DispenserBlock => kind::DISPENSER,
        DropperBlock => kind::DROPPER,
        StandingSignBlock | WallSignBlock => kind::SIGN,
        CeilingHangingSignBlock | WallHangingSignBlock => kind::HANGING_SIGN,
        SpawnerBlock => kind::MOB_SPAWNER,
        CreakingHeartBlock => kind::CREAKING_HEART,
        MovingPistonBlock => kind::PISTON,
        BrewingStandBlock => kind::BREWING_STAND,
        EnchantingTableBlock => kind::ENCHANTING_TABLE,
        EndPortalBlock => kind::END_PORTAL,
        BeaconBlock => kind::BEACON,
        SkullBlock | WallSkullBlock | WitherSkullBlock | WitherWallSkullBlock | PlayerHeadBlock | PlayerWallHeadBlock | PiglinWallSkullBlock => {
            kind::SKULL
        }
        DaylightDetectorBlock => kind::DAYLIGHT_DETECTOR,
        HopperBlock => kind::HOPPER,
        ComparatorBlock => kind::COMPARATOR,
        BannerBlock | WallBannerBlock => kind::BANNER,
        StructureBlock => kind::STRUCTURE_BLOCK,
        EndGatewayBlock => kind::END_GATEWAY,
        CommandBlock => kind::COMMAND_BLOCK,
        ShulkerBoxBlock => kind::SHULKER_BOX,
        ConduitBlock => kind::CONDUIT,
        BarrelBlock => kind::BARREL,
        SmokerBlock => kind::SMOKER,
        BlastFurnaceBlock => kind::BLAST_FURNACE,
        LecternBlock => kind::LECTERN,
        BellBlock => kind::BELL,
        JigsawBlock => kind::JIGSAW,
        CampfireBlock => kind::CAMPFIRE,
        BeehiveBlock => kind::BEEHIVE,
        SculkSensorBlock => kind::SCULK_SENSOR,
        CalibratedSculkSensorBlock => kind::CALIBRATED_SCULK_SENSOR,
        SculkCatalystBlock => kind::SCULK_CATALYST,
        SculkShriekerBlock => kind::SCULK_SHRIEKER,
        ChiseledBookShelfBlock => kind::CHISELED_BOOKSHELF,
        BrushableBlock => kind::BRUSHABLE_BLOCK,
        DecoratedPotBlock => kind::DECORATED_POT,
        CrafterBlock => kind::CRAFTER,
        TrialSpawnerBlock => kind::TRIAL_SPAWNER,
        VaultBlock => kind::VAULT,
        CopperGolemStatueBlock | WeatheringCopperGolemStatueBlock => kind::COPPER_GOLEM_STATUE,
        ShelfBlock => kind::SHELF,
        PotentSulfurBlock => kind::POTENT_SULFUR,
        _ => return None,
    })
}

/// What a banner or head takes over from its item.
pub fn take_components(c: &mut Compound, it: &Stack) {
    if let Some(n) = it.custom_name() {
        c.set("CustomName", n);
    }
    let Some(Value::Raw(raw)) = it.get(component::BANNER_PATTERNS) else { return };
    let mut r = Reader::new(raw);
    let known = vs_data::data().entries("banner_pattern");
    let mut out = Vec::new();
    for _ in 0..r.count(64).unwrap_or(0) {
        let (Ok(pattern), Ok(dye)) = (r.varint(), r.varint()) else { return };
        let (Some(pattern), Some(dye)) = (known.get(pattern as usize - 1), crate::menu::COLOURS.get(dye as usize)) else { return };
        let one = Compound::new().with("pattern", format!("minecraft:{pattern}").as_str()).with("color", *dye);
        out.push(Nbt::from(one));
    }
    c.set("patterns", out);
}

crate::saved!(OvenWork { lit, lit_total, cook, cook_total, speed, earned });
crate::saved!(BrewWork { left, total, fuel, fuel_total, ingredient, bottles });
