//! Advancements, which players know as achievements. What happens in the world is reported as a `Feat`; every player
//! has a list of the criteria that are still open for each kind of feat, so finished ones cost nothing any more.
//! Those that only teach recipes are in `book`.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use crate::entity::living::Gear;
use crate::entity::{Entity, Harm};
use crate::item::Stack;
use crate::loot::{self, Case, Test};
use crate::pred::{self, Cond, Scene, Thing};
use crate::pos::{BlockPos, PosExt, block_at};
use crate::world::{Shout, To, World};
use serde_json::Value as Json;
use std::path::Path;
use std::sync::OnceLock;
use vs_data::ids::{item, play_out};
use vs_data::{DataError, Dimension, State, data};
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Writer};

type V3 = [f64; 3];

macro_rules! kinds {
    ($($k:ident $name:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Kind { $($k,)* }
        const KINDS: &[(&str, Kind)] = &[$(($name, Kind::$k),)*];
        impl Feat {
            fn kind(&self) -> Kind {
                match self { $(Feat::$k { .. } => Kind::$k,)* }
            }
        }
    };
}

/// Something a player did or went through.
#[derive(Clone, Debug)]
pub enum Feat {
    Killed(Snap, Blow),
    KilledBy,
    Hurt(Blow, f32),
    WasHurt(Blow, bool),
    ShotDown { victims: Vec<Snap>, weapon: u16 },
    Be,
    Ate(Stack),
    Has { new: Vec<u16>, all: Vec<u16> },
    Crafted(String, Vec<u16>),
    CrafterMade(String),
    Bred(Option<Snap>, [Snap; 2]),
    Tamed(Snap),
    Placed(BlockPos),
    /// The block as it was then, and what was in hand.
    UsedOn(BlockPos, State, Stack),
    Opened(String),
    Met(Snap, Stack),
    Gave(Snap, u16),
    Got(Snap),
    Filled(u16),
    Went(Dimension),
    Fished(Vec<u16>),
    Uses(u16),
    Summoned(Snap),
    /// Effects changed because of somebody.
    Affected(Option<Snap>),
    Traded,
    Beacon(i32),
    Unheard,
    Target(Snap, i32),
    Fell(V3),
    Blown(V3, Option<Snap>),
    Floats(V3),
    LavaRide(V3),
    NetherTrip(V3),
    WonRaid,
    Slid(u16),
    FedCatalyst,
    Lightning { bolt: Snap, around: Vec<Snap> },
    Channeled(Vec<Snap>),
    FiredCrossbow,
    Slept,
    Speared(i32),
    Saved(u16),
    Entered(u16),
    Dropped(BlockPos, Stack),
    Sheared(Snap, u16),
    Rode,
    TookNest { block: u16, tool: Stack, bees: i32 },
    Brewed,
    Wore(u16),
    Cured,
    Enchanted,
    /// Every tick.
    Tick,
    /// Only commands can bring this about.
    Never,
}

kinds! {
    Killed "player_killed_entity",
    KilledBy "entity_killed_player",
    Hurt "player_hurt_entity",
    WasHurt "entity_hurt_player",
    ShotDown "killed_by_arrow",
    Be "location",
    Ate "consume_item",
    Has "inventory_changed",
    Crafted "recipe_crafted",
    CrafterMade "crafter_recipe_crafted",
    Bred "bred_animals",
    Tamed "tame_animal",
    Placed "placed_block",
    UsedOn "item_used_on_block",
    Opened "player_generates_container_loot",
    Met "player_interacted_with_entity",
    Gave "thrown_item_picked_up_by_entity",
    Got "thrown_item_picked_up_by_player",
    Filled "filled_bucket",
    Went "changed_dimension",
    Fished "fishing_rod_hooked",
    Uses "using_item",
    Summoned "summoned_entity",
    Affected "effects_changed",
    Traded "villager_trade",
    Beacon "construct_beacon",
    Unheard "avoid_vibration",
    Target "target_hit",
    Fell "fall_from_height",
    Blown "fall_after_explosion",
    Floats "levitation",
    LavaRide "ride_entity_in_lava",
    NetherTrip "nether_travel",
    WonRaid "hero_of_the_village",
    Slid "slide_down_block",
    FedCatalyst "kill_mob_near_sculk_catalyst",
    Lightning "lightning_strike",
    Channeled "channeled_lightning",
    FiredCrossbow "shot_crossbow",
    Slept "slept_in_bed",
    Speared "spear_mobs",
    Saved "used_totem",
    Entered "enter_block",
    Dropped "allay_drop_item_on_block",
    Sheared "player_sheared_equipment",
    Rode "started_riding",
    TookNest "bee_nest_destroyed",
    Brewed "brewed_potion",
    Wore "item_durability_changed",
    Cured "cured_zombie_villager",
    Enchanted "enchanted_item",
    Tick "tick",
    Never "impossible",
}

/// What criteria ask about an entity, taken down at the moment it matters.
#[derive(Clone, Copy, Debug, Default)]
pub struct Snap {
    pub id: i32,
    pub kind: u16,
    look: &'static str,
    baby: bool,
    pos: V3,
    /// Wears the banner of illagers.
    banner: bool,
    /// Wears wolf armour without a scratch.
    whole: bool,
    holds: u16,
    /// Lightning: how many blocks it set on fire.
    pub fires: i32,
}

impl Snap {
    pub fn of(e: &Entity) -> Self {
        let who = e.sketch();
        let body = e.gear(Gear::Body);
        Self {
            id: e.id,
            kind: e.kind,
            look: who.look,
            baby: who.baby,
            pos: e.pos,
            banner: crate::raid::is_banner(e.gear(Gear::Head)),
            whole: body.is(item::WOLF_ARMOR) && body.damage() == 0,
            holds: e.gear(Gear::Hand).item,
            fires: 0,
        }
    }

    pub fn thing(kind: u16, pos: V3) -> Self {
        Self { kind, pos, ..Self::default() }
    }
}

/// What hurt somebody: the kind of damage and what dealt it.
#[derive(Clone, Copy, Debug)]
pub struct Blow {
    kind: u8,
    direct: Option<Snap>,
}

impl Blow {
    pub fn of(w: &World, by: &Harm) -> Self {
        let direct = match by.direct {
            Some(d) if by.by == Some(d) => w.entities.get(d).map(Snap::of).or_else(|| {
                let f = by.foe(w)?;
                Some(Snap { kind: f.who.kind, holds: w.wields.filter(|h| h.0 == d).map_or(0, |h| h.1), ..Snap::default() })
            }),
            // What flies is out of the world while it hits.
            Some(d) => w.entities.get(d).map(Snap::of).or_else(|| w.flies.filter(|f| f.0 == d).map(|f| Snap::thing(f.1, by.at.unwrap_or_default()))),
            None => None,
        };
        Self { kind: by.kind, direct }
    }
}

/// One condition on an entity.
#[derive(Debug)]
enum Is {
    Kind(Vec<u16>),
    Look(String),
    Baby(bool),
    Banner,
    Whole,
    Holds(Vec<u16>),
    World(Dimension),
    /// At least so far away on the ground, or at most in the air.
    Far(f64),
    Near(f64),
    Fires(i32),
    Unknown,
}

type Who = Option<Vec<Is>>;

/// Conditions on the player.
#[derive(Debug)]
enum Me {
    Not(Box<Me>),
    Any(Vec<Me>),
    All(Vec<Me>),
    Biome(u8),
    Inside(String),
    Height(f64, f64),
    World(Dimension),
    Wears(Gear, Vec<u16>),
    StandsOn(Vec<u16>),
    Rides(Vec<u16>, Option<Vec<u16>>),
    LooksAt(Vec<u16>),
    Unknown,
}

/// The conditions of one criterion. Each kind of feat uses some of these.
#[derive(Debug, Default)]
struct Want {
    me: Option<Me>,
    who: Who,
    victims: Vec<Vec<Is>>,
    direct: Who,
    /// Tags the kind of damage must have or not.
    tags: Vec<(Vec<u16>, bool)>,
    items: Vec<Vec<u16>>,
    silk: bool,
    place: Option<Test>,
    names: Vec<String>,
    blocks: Vec<u16>,
    effects: Vec<u8>,
    blocked: bool,
    /// The least count, level, damage or number of kinds, and the most.
    least: f64,
    most: f64,
    /// Least distances: up or down, and along the ground.
    rise: f64,
    reach: f64,
    start: f64,
    /// What data packs ask beyond that.
    own: Option<Box<Own>>,
}

/// Conditions of data packs, which may ask for anything.
#[derive(Debug, Default)]
struct Own {
    me: Option<Cond>,
    who: Option<Cond>,
    victims: Vec<Cond>,
    items: Vec<Thing>,
}

#[derive(Debug)]
struct Criterion {
    name: String,
    of: u16,
    kind: Kind,
    want: Want,
}

#[derive(Debug)]
struct Advancement {
    name: String,
    parent: Option<u16>,
    kids: Vec<u16>,
    frame: String,
    announce: bool,
    hidden: bool,
    /// Never seen by players.
    bare: bool,
    /// What it brings besides experience.
    calls: Option<String>,
    loot: Vec<String>,
    recipes: Vec<String>,
    /// Ready to send.
    packet: Vec<u8>,
    title: Nbt,
    experience: i32,
    /// Its criteria, and which of them are needed: one of each group.
    criteria: std::ops::Range<u16>,
    needs: Vec<Vec<u16>>,
}

#[derive(Debug, Default)]
struct Tree {
    all: Vec<Advancement>,
    criteria: Vec<Criterion>,
    names: rustc_hash::FxHashMap<String, u16>,
}

static TREE: OnceLock<Tree> = OnceLock::new();

fn tree() -> &'static Tree {
    TREE.get().expect("advancements are loaded at startup")
}

impl Progress {
    /// Whether an advancement is done, or one step of it. Nothing if there is no such step.
    pub fn stands(&self, a: u16, step: Option<&str>) -> Option<bool> {
        let t = tree();
        match step {
            None => Some(self.done.get(a as usize).copied().unwrap_or(false)),
            Some(s) => t.all[a as usize].criteria.clone().find(|c| t.criteria[*c as usize].name == s).map(|c| self.times.get(c as usize).is_some_and(|t| *t != 0)),
        }
    }
}

/// Names for completing commands.
pub fn names() -> impl Iterator<Item = &'static str> {
    tree().all.iter().map(|a| a.name.as_str())
}

pub fn find(name: &str) -> Option<u16> {
    let name = name.trim_start_matches("minecraft:");
    tree().names.get(name).copied()
}

// ---- reading ----

pub fn load(root: &Path) -> Result<(), DataError> {
    if TREE.get().is_some() {
        return Ok(());
    }
    let file = root.join("gamedata/advancements.bin");
    let raw = vs_data::files::read(&file).map_err(|e| DataError::Io(file.display().to_string(), e))?;
    let mut t = Tree::default();
    t.read(&mut Reader::new(&raw)).map_err(|e| DataError::Io(file.display().to_string(), std::io::Error::other(e.to_string())))?;
    let base = root.join("datagen/generated/data/minecraft/advancement");
    for i in 0..t.all.len() {
        let path = base.join(format!("{}.json", t.all[i].name));
        let raw = vs_data::files::read(&path).map_err(|e| DataError::Io(path.display().to_string(), e))?;
        let j: Json = serde_json::from_slice(&raw).map_err(|e| DataError::Json(path.display().to_string(), e))?;
        t.learn(i, &j, false);
    }
    t.add_packs(root).map_err(|e| DataError::Io("advancement".into(), e))?;
    t.names = t.all.iter().enumerate().map(|(i, a)| (a.name.clone(), i as u16)).collect();
    _ = TREE.set(t);
    Ok(())
}

impl Tree {
    fn read(&mut self, r: &mut Reader) -> vs_net::Result<()> {
        while r.u8()? == 1 {
            let name = r.str(1000)?.to_owned();
            let parent = r.str(1000)?.to_owned();
            let frame = r.str(100)?.to_owned();
            let (announce, hidden) = (r.bool()?, r.bool()?);
            let n = r.count(1 << 20)?;
            let packet = r.bytes(n)?.to_vec();
            let n = r.count(1 << 20)?;
            let title = Nbt::read(&mut Reader::new(r.bytes(n)?))?.unwrap_or_else(|| Nbt::from(name.as_str()));
            let parent = self.all.iter().position(|a| a.name == parent).map(|p| p as u16);
            if let Some(p) = parent {
                let me = self.all.len() as u16;
                self.all[p as usize].kids.push(me);
            }
            self.all.push(Advancement { name, parent, kids: Vec::new(), frame, announce, hidden, packet, title, bare: false, calls: None, loot: Vec::new(), recipes: Vec::new(), experience: 0, criteria: 0..0, needs: Vec::new() });
        }
        Ok(())
    }

    /// Those of data packs.
    fn add_packs(&mut self, root: &Path) -> std::io::Result<()> {
        let mut new = Vec::new();
        for (name, path) in vs_data::files::all(root, "advancement")? {
            // Mojang's other ones only teach recipes.
            if !name.contains(':') {
                continue;
            }
            match serde_json::from_slice::<Json>(&vs_data::files::read(&path)?) {
                Ok(j) => new.push((name, j)),
                Err(e) => crate::warning!("the advancement {name} cannot be read: {e}"),
            }
        }
        if new.is_empty() {
            return Ok(());
        }
        let from = self.all.len();
        for (name, j) in &new {
            let d = &j["display"];
            let on = |k: &str, or: bool| d[k].as_bool().unwrap_or(or);
            self.all.push(Advancement {
                name: name.clone(),
                parent: None,
                kids: Vec::new(),
                frame: d["frame"].as_str().unwrap_or("task").to_owned(),
                announce: !d.is_null() && on("announce_to_chat", true),
                hidden: on("hidden", false),
                bare: d.is_null(),
                calls: j["rewards"]["function"].as_str().map(str::to_owned),
                loot: list(&j["rewards"]["loot"]).into_iter().map(|l| bare(l).to_owned()).collect(),
                recipes: list(&j["rewards"]["recipes"]).into_iter().map(|l| bare(l).to_owned()).collect(),
                packet: Vec::new(),
                title: if d.is_null() { name.as_str().into() } else { crate::told::json(&d["title"]) },
                experience: 0,
                criteria: 0..0,
                needs: Vec::new(),
            });
        }
        for (i, (_, j)) in new.iter().enumerate() {
            if let Some(p) = j["parent"].as_str().map(|p| p.trim_start_matches("minecraft:")).and_then(|p| self.all.iter().position(|a| a.name == p)) {
                self.all[from + i].parent = Some(p as u16);
                self.all[p].kids.push((from + i) as u16);
            }
        }
        for (i, (_, j)) in new.iter().enumerate() {
            self.learn(from + i, j, true);
        }
        let mut places = rustc_hash::FxHashMap::default();
        for i in from..self.all.len() {
            // Below one of Mojang's there is no room of its own; it goes beside its parent.
            if self.all[i].parent.is_none() && !self.all[i].bare {
                crate::twigs::lay(&|n| self.all[n as usize].kids.iter().map(|k| (*k, !self.all[*k as usize].bare)).collect(), i as u16, &mut places);
            }
        }
        for (i, (name, j)) in new.iter().enumerate() {
            let mut w = Writer::new();
            w.str(name);
            let a = &self.all[from + i];
            w.bool(a.parent.is_some());
            a.parent.iter().for_each(|p| _ = w.str(&crate::packs::full(&self.all[*p as usize].name)));
            let d = &j["display"];
            w.bool(!a.bare);
            if !a.bare {
                crate::told::json(&d["title"]).write(&mut w);
                crate::told::json(&d["description"]).write(&mut w);
                let icon = crate::told::json(&d["icon"]);
                let icon = icon.as_compound().map(Stack::read_nbt).filter(|s| !s.is_empty()).unwrap_or_else(|| Stack::new(item::BARRIER, 1));
                crate::item::write_template(&icon, &mut w);
                w.varint(["task", "challenge", "goal"].iter().position(|f| *f == a.frame).unwrap_or(0) as i32);
                let back = d["background"].as_str();
                w.i32(back.is_some() as i32 | (d["show_toast"].as_bool().unwrap_or(true) as i32) << 1 | (a.hidden as i32) << 2);
                back.into_iter().for_each(|b| _ = w.str(&crate::packs::full(b)));
            }
            let names = |g: &Vec<u16>| g.iter().map(|c| self.criteria[*c as usize].name.clone()).collect::<Vec<_>>();
            w.varint(a.needs.len() as i32);
            for g in a.needs.iter().map(names) {
                w.varint(g.len() as i32);
                g.iter().for_each(|n| _ = w.str(n));
            }
            let (x, y) = places.get(&((from + i) as u16)).copied().unwrap_or_default();
            w.bool(false).f32(x).f32(y);
            self.all[from + i].packet = w.0;
        }
        Ok(())
    }

    fn learn(&mut self, i: usize, j: &Json, pack: bool) {
        let from = self.criteria.len() as u16;
        for (name, c) in j["criteria"].as_object().into_iter().flatten() {
            let trigger = bare(&c["trigger"]);
            let kind = match KINDS.iter().find(|k| k.0 == trigger) {
                Some((_, k)) => k,
                None if pack => {
                    crate::note!("the advancement {} waits for something this server does not tell of: {trigger}", self.all[i].name);
                    &Kind::Never
                }
                None => continue,
            };
            self.criteria.push(Criterion { name: name.clone(), of: i as u16, kind: *kind, want: want(*kind, &c["conditions"], pack) });
        }
        let to = self.criteria.len() as u16;
        let find = |n: &Json| (from..to).find(|c| Some(self.criteria[*c as usize].name.as_str()) == n.as_str());
        let needs = match j["requirements"].as_array() {
            Some(l) => l.iter().map(|g| list(g).into_iter().filter_map(find).collect()).collect(),
            None => (from..to).map(|c| vec![c]).collect(),
        };
        let a = &mut self.all[i];
        a.criteria = from..to;
        a.needs = needs;
        a.experience = j["rewards"]["experience"].as_i64().unwrap_or(0) as i32;
    }
}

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

fn dimension(j: &Json) -> Option<Dimension> {
    Dimension::named(bare(j))
}

fn who(j: &Json) -> Who {
    let p = &j["predicate"];
    (!p.is_null()).then(|| marks(p))
}

fn marks(p: &Json) -> Vec<Is> {
    let mut out = Vec::new();
    for (k, v) in fields(p) {
        match k {
            "entity_type" => out.push(Is::Kind(loot::ids(v, "entity_type"))),
            "components" => out.extend(fields(v).map(|(_, v)| Is::Look(bare(v).to_owned()))),
            "flags" => out.push(v["is_baby"].as_bool().map_or(Is::Unknown, Is::Baby)),
            "distance" => {
                out.extend(v["horizontal"]["min"].as_f64().map(Is::Far));
                out.extend(v["absolute"]["max"].as_f64().map(Is::Near));
            }
            "equipment" => out.extend(fields(v).map(|(g, v)| match g {
                "head" => Is::Banner,
                "body" => Is::Whole,
                "mainhand" => Is::Holds(loot::ids(&v["items"], "item")),
                _ => Is::Unknown,
            })),
            "location" => out.push(dimension(&v["dimension"]).map_or(Is::Unknown, Is::World)),
            "type_specific/lightning" => out.push(v["blocks_set_on_fire"].as_i64().map_or(Is::Unknown, |n| Is::Fires(n as i32))),
            _ => out.push(Is::Unknown),
        }
    }
    out
}

fn me(j: &Json) -> Me {
    match bare(&j["type"]) {
        "inverted" => return Me::Not(Box::new(me(&j["term"]))),
        "any_of" => return Me::Any(list(&j["terms"]).into_iter().map(me).collect()),
        "all_of" => return Me::All(list(&j["terms"]).into_iter().map(me).collect()),
        "entity_properties" => {}
        _ => return Me::Unknown,
    }
    let mut out = Vec::new();
    for (k, v) in fields(&j["predicate"]) {
        match k {
            "location" => {
                for (k, v) in fields(v) {
                    out.push(match k {
                        "biomes" => data().biomes.iter().position(|b| b.trim_start_matches("minecraft:") == bare(v)).map_or(Me::Unknown, |b| Me::Biome(b as u8)),
                        "structures" => Me::Inside(bare(v).to_owned()),
                        "position" => Me::Height(v["y"]["min"].as_f64().unwrap_or(f64::MIN), v["y"]["max"].as_f64().unwrap_or(f64::MAX)),
                        "dimension" => dimension(v).map_or(Me::Unknown, Me::World),
                        _ => Me::Unknown,
                    });
                }
            }
            "equipment" => out.extend(fields(v).map(|(g, v)| {
                let g = match g {
                    "head" => Gear::Head,
                    "chest" => Gear::Chest,
                    "legs" => Gear::Legs,
                    "feet" => Gear::Feet,
                    _ => return Me::Unknown,
                };
                Me::Wears(g, loot::ids(&v["items"], "item"))
            })),
            "stepping_on" => out.push(Me::StandsOn(loot::ids(&v["block"]["blocks"], "block"))),
            "vehicle" => {
                let find = |v: &Json| fields(v).find(|f| f.0 == "entity_type").map(|f| loot::ids(f.1, "entity_type"));
                let rider = fields(v).find(|f| f.0 == "passenger").and_then(|f| find(f.1));
                out.push(find(v).map_or(Me::Unknown, |k| Me::Rides(k, rider)));
            }
            "type_specific/player" => out.push(fields(&v["looking_at"]).find(|f| f.0 == "entity_type").map_or(Me::Unknown, |f| Me::LooksAt(loot::ids(f.1, "entity_type")))),
            _ => out.push(Me::Unknown),
        }
    }
    Me::All(out)
}

fn want(kind: Kind, j: &Json, pack: bool) -> Want {
    let mut w = Want { most: f64::MAX, start: f64::MIN, ..Want::default() };
    let bounds = |v: &Json| match v.as_f64() {
        Some(n) => (n, n),
        None => (v["min"].as_f64().unwrap_or(0.0), v["max"].as_f64().unwrap_or(f64::MAX)),
    };
    for (k, v) in fields(j) {
        if pack {
            let own = w.own.get_or_insert_default();
            // It may be the plain description of an entity, too.
            let one = |v: &Json| if v.is_array() || v.is_string() || !v["type"].is_null() || !v["condition"].is_null() { pred::cond(v) } else { Cond::Who(0, pred::being(v)) };
            match k {
                "player" => own.me = Some(one(v)),
                "entity" | "child" | "source" | "projectile" | "lightning" | "cause" => own.who = Some(one(v)),
                "bystander" | "parent" | "partner" => own.victims.push(one(v)),
                "victims" => own.victims.extend(list(v).into_iter().map(one)),
                "item" | "items" | "fired_from_weapon" | "ingredients" => own.items.extend(list(v).into_iter().map(pred::thing)),
                _ => own_less(kind, k, v, &mut w, bounds),
            }
            continue;
        }
        own_less(kind, k, v, &mut w, bounds);
    }
    if kind == Kind::Speared {
        w.most = f64::MAX;
    }
    w
}

fn own_less(kind: Kind, k: &str, v: &Json, w: &mut Want, bounds: impl Fn(&Json) -> (f64, f64)) {
    match (kind, k) {
            (_, "player") => w.me = Some(me(v)),
            (_, "entity" | "child" | "source" | "projectile" | "lightning" | "cause") => w.who = who(v),
            (Kind::Lightning, "bystander") => w.victims.extend(who(v)),
            (_, "victims" | "parent" | "partner") => w.victims.extend(list(v).into_iter().filter_map(who)),
            (Kind::Killed, "killing_blow") => w.blow(v),
            (_, "damage") => {
                w.blow(&v["type"]);
                w.blocked = v["blocked"].as_bool().unwrap_or(false);
                w.least = v["dealt"]["min"].as_f64().unwrap_or(0.0);
            }
            (_, "item" | "items" | "fired_from_weapon" | "ingredients") => {
                for v in list(v) {
                    match &v["items"] {
                        Json::Null => w.silk = !v["predicates"]["minecraft:enchantments"].is_null() || !v["predicates"]["enchantments"].is_null(),
                        i => w.items.push(loot::ids(i, "item")),
                    }
                }
            }
            (_, "location") => w.place = loot::test(v),
            (_, "recipes" | "loot_tables" | "to") => w.names = list(v).into_iter().map(|n| bare(n).to_owned()).collect(),
            (_, "blocks") => w.blocks = loot::ids(v, "block"),
            (_, "effects") => w.effects = fields(v).filter_map(|(k, _)| data_effect(k)).collect(),
            (_, "unique_entity_types" | "signal_strength" | "level" | "count" | "num_bees_inside") => (w.least, w.most) = bounds(v),
            (_, "distance") => {
                w.rise = v["y"]["min"].as_f64().unwrap_or(0.0);
                w.reach = v["horizontal"]["min"].as_f64().unwrap_or(0.0);
            }
            (_, "start_position") => w.start = v["position"]["y"]["min"].as_f64().unwrap_or(f64::MIN),
            _ => w.me = Some(Me::Unknown),
        }
}

fn data_effect(name: &str) -> Option<u8> {
    vs_data::ids::EFFECT_NAMES.iter().position(|n| *n == name).map(|i| i as u8)
}

impl Want {
    fn blow(&mut self, v: &Json) {
        for t in list(&v["tags"]) {
            let tag = t["id"].as_str().unwrap_or_default().trim_start_matches('#').trim_start_matches("minecraft:");
            self.tags.push((data().tagged("damage_type", tag), t["expected"].as_bool().unwrap_or(true)));
        }
        if !v["direct_entity"].is_null() {
            self.direct = Some(marks(&v["direct_entity"]));
        }
    }
}

// ---- checking ----

fn flat(a: V3, b: V3) -> f64 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

fn is(e: &Entity, w: &World, s: &Snap, all: &[Is]) -> bool {
    all.iter().all(|i| match i {
        Is::Kind(k) => k.contains(&s.kind),
        Is::Look(l) => s.look == l,
        Is::Baby(b) => s.baby == *b,
        Is::Banner => s.banner,
        Is::Whole => s.whole,
        Is::Holds(k) => k.contains(&s.holds),
        Is::World(d) => w.env.dimension == *d,
        Is::Far(n) => flat(e.pos, s.pos) >= *n,
        Is::Near(n) => crate::geo::dist2(e.pos, s.pos) <= n * n,
        Is::Fires(n) => s.fires == *n,
        Is::Unknown => false,
    })
}

fn am(e: &Entity, w: &World, m: &Me) -> bool {
    match m {
        Me::Not(m) => !am(e, w, m),
        Me::Any(l) => l.iter().any(|m| am(e, w, m)),
        Me::All(l) => l.iter().all(|m| am(e, w, m)),
        Me::Biome(b) => w.biome(e.block()) == *b,
        Me::Inside(name) => w.in_structure_named(name, e.block()),
        Me::Height(a, b) => (*a..=*b).contains(&e.pos[1]),
        Me::World(d) => w.env.dimension == *d,
        Me::Wears(g, l) => l.contains(&e.gear(*g).item),
        // `getOnPos`, a hair below the feet.
        Me::StandsOn(l) => e.on_ground && l.contains(&w.get(block_at([e.pos[0], e.pos[1] - 1.0e-5, e.pos[2]])).block()),
        Me::Rides(l, with) => e.vehicle.and_then(|v| w.entities.get(v)).is_some_and(|v| {
            let kind = |k: &Vec<u16>| v.riders.iter().any(|r| *r != e.id && w.entities.get(*r).is_some_and(|r| k.contains(&r.kind)));
            l.contains(&v.kind) && with.as_ref().is_none_or(kind)
        }),
        Me::LooksAt(l) => looked_at(e, w).is_some_and(|k| l.contains(&k)),
        Me::Unknown => false,
    }
}

/// What somebody with a spyglass sees up to 100 blocks away.
fn looked_at(e: &Entity, w: &World) -> Option<u16> {
    let from = e.eyes();
    let by = crate::geo::scale(crate::entity::look_vector(e.yaw, e.pitch), 100.0);
    let to = crate::geo::add(from, by);
    let area: [f64; 6] = std::array::from_fn(|i| if i < 3 { from[i].min(to[i]) - 1.0 } else { from[i - 3].max(to[i - 3]) + 1.0 });
    let hit = |o: &Entity| crate::geo::clip(std::iter::once(o.aabb()), from, to).map(|h| h.0);
    let ids = w.entities.find(&area, |o| o.id != e.id && !o.is_spectator());
    let near = ids.into_iter().filter_map(|i| w.entities.get(i)).filter_map(|o| Some((hit(o)?, o))).min_by(|a, b| a.0.total_cmp(&b.0))?.1;
    crate::combat::sees(w, e, near).then_some(near.kind)
}

/// Whether each of these is somebody else among them.
fn each(e: &Entity, w: &World, wanted: &[Vec<Is>], there: &[Snap], alone: bool) -> bool {
    let mut left: Vec<&Snap> = there.iter().collect();
    wanted.iter().all(|m| match left.iter().position(|s| is(e, w, s, m)) {
        Some(i) => {
            if alone {
                left.remove(i);
            }
            true
        }
        None => false,
    })
}

fn blow_fits(e: &Entity, w: &World, c: &Want, b: &Blow) -> bool {
    c.tags.iter().all(|(t, want)| t.contains(&(b.kind as u16)) == *want) && c.direct.as_ref().is_none_or(|d| b.direct.is_some_and(|s| is(e, w, &s, d)))
}

/// Whoever a feat was about, and others that were part of it.
fn concerned(f: &Feat) -> (Option<&Snap>, &[Snap]) {
    match f {
        Feat::Killed(s, _) | Feat::Tamed(s) | Feat::Got(s) | Feat::Summoned(s) | Feat::Met(s, _) | Feat::Gave(s, _) | Feat::Sheared(s, _) | Feat::Target(s, _) => (Some(s), &[]),
        Feat::Bred(s, two) => (s.as_ref(), two),
        Feat::Affected(s) | Feat::Blown(_, s) => (s.as_ref(), &[]),
        Feat::Lightning { bolt, around } => (Some(bolt), around),
        Feat::ShotDown { victims, .. } => (None, victims),
        Feat::Channeled(l) => (None, l),
        Feat::Hurt(b, _) | Feat::WasHurt(b, _) => (b.direct.as_ref(), &[]),
        _ => (None, &[]),
    }
}

/// What data packs ask. The player is not in the world meanwhile.
fn fits_own(e: &Entity, w: &World, o: &Own, f: &Feat) -> bool {
    let mut luck = pred::dice;
    let (who, others) = concerned(f);
    let mut about = |c: &Cond, s: &Snap| {
        let known = loot::Who { kind: s.kind, baby: s.baby, look: s.look, captain: s.banner, ..Default::default() };
        let near = w.entities.get(s.id).filter(|n| s.id != 0 && n.kind == s.kind);
        c.fits(&Scene { who: [near, Some(e), Some(e)], known: [Some(known), None, None], ..Scene::at(w, e.pos) }, &mut luck)
    };
    if o.who.as_ref().is_some_and(|c| !who.is_some_and(|s| about(c, s))) || !o.victims.iter().all(|c| others.iter().any(|s| about(c, s))) {
        return false;
    }
    let held = || [e.gear(Gear::Hand), e.gear(Gear::OffHand)];
    let items = match f {
        _ if o.items.is_empty() => true,
        Feat::Has { new, .. } => {
            let all = crate::command::in_slots(e, "container.*").into_iter().chain(crate::command::in_slots(e, "armor.*")).chain(crate::command::in_slots(e, "weapon.offhand"));
            let all: Vec<&Stack> = all.collect();
            match &o.items[..] {
                [one] => all.iter().any(|s| new.contains(&s.item) && one.is(s)),
                many => many.iter().all(|t| all.iter().any(|s| t.is(s))),
            }
        }
        Feat::Ate(s) | Feat::Met(_, s) | Feat::UsedOn(_, _, s) | Feat::Dropped(_, s) | Feat::TookNest { tool: s, .. } => o.items[0].is(s),
        Feat::Filled(i) | Feat::Saved(i) | Feat::Wore(i) | Feat::Gave(_, i) | Feat::Sheared(_, i) => held().iter().any(|s| s.item == *i && o.items[0].is(s)) || o.items[0].is(&Stack::new(*i, 1)),
        Feat::Fished(l) | Feat::Crafted(_, l) => o.items.iter().all(|t| l.iter().any(|i| t.is(&Stack::new(*i, 1)))),
        Feat::ShotDown { weapon, .. } => o.items[0].is(&Stack::new(*weapon, 1)),
        _ => held().iter().any(|s| o.items[0].is(s)),
    };
    items && o.me.as_ref().is_none_or(|c| c.fits(&Scene::of(w, e), &mut luck))
}

fn fits(e: &Entity, w: &mut World, c: &Want, f: &Feat) -> bool {
    if c.own.as_ref().is_some_and(|o| !fits_own(e, w, o, f)) {
        return false;
    }
    let snap = |w: &World, s: &Snap| c.who.as_ref().is_none_or(|m| is(e, w, s, m));
    let maybe = |w: &World, s: &Option<Snap>| c.who.as_ref().is_none_or(|m| s.is_some_and(|s| is(e, w, &s, m)));
    let item = |i: u16| c.items.is_empty() || c.items[0].contains(&i);
    let count = |n: f64| (c.least..=c.most).contains(&n);
    let named = |n: &str| c.names.is_empty() || c.names.iter().any(|o| o == n);
    let far = |from: V3| from[1] >= c.start && (from[1] - e.pos[1]).abs() >= c.rise && flat(from, e.pos) >= c.reach;
    let good = match f {
        Feat::Killed(s, b) => snap(w, s) && blow_fits(e, w, c, b),
        Feat::Hurt(b, n) => *n as f64 >= c.least && blow_fits(e, w, c, b),
        Feat::WasHurt(b, blocked) => (!c.blocked || *blocked) && blow_fits(e, w, c, b),
        Feat::ShotDown { victims, weapon } => {
            let mut kinds: Vec<u16> = victims.iter().map(|v| v.kind).collect();
            kinds.sort_unstable();
            kinds.dedup();
            item(*weapon) && each(e, w, &c.victims, victims, true) && count(kinds.len() as f64)
        }
        Feat::Ate(s) => item(s.item),
        Feat::Filled(i) | Feat::Uses(i) | Feat::Saved(i) | Feat::Wore(i) => item(*i),
        Feat::Has { new, all } => match &c.items[..] {
            [] => true,
            [one] => new.iter().any(|i| one.contains(i)),
            many => many.iter().all(|m| all.iter().any(|i| m.contains(i))),
        },
        Feat::Crafted(name, parts) => {
            let mut left = parts.clone();
            named(name)
                && c.items.iter().all(|i| match left.iter().position(|p| i.contains(p)) {
                    Some(n) => {
                        left.remove(n);
                        true
                    }
                    None => false,
                })
        }
        Feat::CrafterMade(name) | Feat::Opened(name) => named(name),
        Feat::Bred(s, two) => maybe(w, s) && each(e, w, &c.victims, two, true),
        Feat::Affected(s) => maybe(w, s),
        Feat::Tamed(s) | Feat::Got(s) | Feat::Summoned(s) => snap(w, s),
        Feat::Placed(p) => {
            let case = Case { state: w.get(*p), pos: *p, ..Case::default() };
            c.place.as_ref().is_none_or(|t| w.holds(t, &case))
        }
        Feat::UsedOn(p, state, tool) => {
            let case = Case { state: *state, pos: *p, tool: Some(tool), ..Case::default() };
            c.place.as_ref().is_none_or(|t| w.holds(t, &case))
        }
        Feat::Dropped(p, tool) => {
            let case = Case { state: w.get(*p), pos: *p, tool: Some(tool), ..Case::default() };
            c.place.as_ref().is_none_or(|t| w.holds(t, &case))
        }
        Feat::Met(s, i) => item(i.item) && snap(w, s),
        Feat::Gave(s, i) | Feat::Sheared(s, i) => item(*i) && snap(w, s),
        Feat::Went(d) => named(d.name()),
        Feat::Fished(l) => c.items.is_empty() || l.iter().any(|i| item(*i)),
        Feat::Beacon(n) | Feat::Speared(n) => count(*n as f64),
        Feat::Target(s, n) => count(*n as f64) && snap(w, s),
        Feat::Fell(at) | Feat::Floats(at) | Feat::LavaRide(at) | Feat::NetherTrip(at) => far(*at),
        Feat::Blown(at, s) => far(*at) && maybe(w, s),
        Feat::Slid(b) | Feat::Entered(b) => c.blocks.is_empty() || c.blocks.contains(b),
        Feat::Lightning { bolt, around } => snap(w, bolt) && each(e, w, &c.victims, around, false),
        Feat::Channeled(l) => each(e, w, &c.victims, l, false),
        Feat::TookNest { block, tool, bees } => {
            (c.blocks.is_empty() || c.blocks.contains(block)) && (!c.silk || tool.enchantment(Some(crate::entity::living::ENCHANTS.silk_touch)) > 0) && count(*bees as f64)
        }
        Feat::Be
        | Feat::KilledBy
        | Feat::Traded
        | Feat::Unheard
        | Feat::WonRaid
        | Feat::FedCatalyst
        | Feat::FiredCrossbow
        | Feat::Slept
        | Feat::Rode
        | Feat::Brewed
        | Feat::Cured
        | Feat::Tick
        | Feat::Enchanted => true,
        Feat::Never => false,
    };
    // What is asked about the player costs the most.
    good && c.effects.iter().all(|k| e.effect(*k).is_some()) && c.me.as_ref().is_none_or(|m| am(e, w, m))
}

// ---- progress ----

/// How far one player got.
#[derive(Clone, Debug)]
pub struct Progress {
    /// When each criterion was fulfilled, in milliseconds since 1970, or zero.
    times: Vec<i64>,
    done: Vec<bool>,
    /// Unfulfilled criteria for each kind of feat. Made when first needed.
    open: Vec<Vec<u16>>,
    shown: Vec<bool>,
    /// What the client does not know yet.
    changed: Vec<u16>,
    look_again: bool,
    fresh: bool,
    tab: Option<u16>,
    // What a few feats need to know from before.
    falls_from: Option<V3>,
    fell: f64,
    floats_from: Option<V3>,
    lava_from: Option<V3>,
    pub blast: Option<(V3, Option<Snap>)>,
}

impl Default for Progress {
    fn default() -> Self {
        let t = TREE.get();
        let (all, criteria) = t.map_or((0, 0), |t| (t.all.len(), t.criteria.len()));
        Self {
            times: vec![0; criteria],
            done: vec![false; all],
            open: Vec::new(),
            shown: vec![false; all],
            changed: Vec::new(),
            look_again: false,
            fresh: true,
            tab: None,
            falls_from: None,
            fell: 0.0,
            floats_from: None,
            lava_from: None,
            blast: None,
        }
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_millis() as i64)
}

impl Progress {
    pub fn save(&self) -> Compound {
        let mut c = Compound::new();
        for a in &tree().all {
            let mut own = Compound::new();
            for i in a.criteria.clone().filter(|i| self.times[*i as usize] != 0) {
                own.set(&tree().criteria[i as usize].name, self.times[i as usize]);
            }
            if !own.0.is_empty() {
                c.set(&a.name, own);
            }
        }
        c
    }

    pub fn load(&mut self, c: &Compound) {
        for (n, a) in tree().all.iter().enumerate() {
            let Some(own) = c.compound(&a.name) else { continue };
            for i in a.criteria.clone() {
                self.times[i as usize] = own.int(&tree().criteria[i as usize].name).unwrap_or(0);
            }
            self.done[n] = self.complete(a);
        }
        self.open.clear();
    }

    fn complete(&self, a: &Advancement) -> bool {
        !a.needs.is_empty() && a.needs.iter().all(|g| g.iter().any(|c| self.times[*c as usize] != 0))
    }

    fn sort_open(&mut self) {
        self.open = vec![Vec::new(); KINDS.len()];
        for (i, c) in tree().criteria.iter().enumerate() {
            if self.times[i] == 0 && !self.done[c.of as usize] {
                self.open[c.kind as usize].push(i as u16);
            }
        }
    }

    /// Everything is sent anew, as after joining.
    pub fn forget_shown(&mut self) {
        self.shown.fill(false);
        self.changed.clear();
        (self.fresh, self.tab) = (true, None);
    }

    /// Which advancements the player may see: what is done, and up to two steps ahead of it.
    fn look(&self) -> Vec<bool> {
        fn go(p: &Progress, i: u16, above: [Option<bool>; 2], out: &mut Vec<bool>) -> bool {
            let a = &tree().all[i as usize];
            let done = p.done[i as usize];
            // Shown for sure, hidden for sure, or as those above.
            let rule = if a.bare { Some(false) } else if done { Some(true) } else if a.hidden { Some(false) } else { None };
            let mut any = done;
            for k in &a.kids {
                any |= go(p, *k, [rule, above[0]], out);
            }
            out[i as usize] = any || rule.or(above[0]).or(above[1]).unwrap_or(false);
            any
        }
        let mut out = vec![false; self.shown.len()];
        for i in 0..tree().all.len() {
            if tree().all[i].parent.is_none() {
                go(self, i as u16, [None; 2], &mut out);
            }
        }
        out
    }

    /// What is new for the client.
    fn news(&mut self) -> Option<Writer> {
        if !self.fresh && !self.look_again && self.changed.is_empty() {
            return None;
        }
        let t = tree();
        let (mut added, mut gone) = (Vec::new(), Vec::new());
        if std::mem::take(&mut self.look_again) || self.fresh {
            let now = self.look();
            for (i, on) in now.iter().enumerate() {
                match (self.shown[i], on) {
                    (false, true) => {
                        added.push(i);
                        self.changed.push(i as u16);
                    }
                    (true, false) => gone.push(i),
                    _ => {}
                }
            }
            self.shown = now;
        }
        let mut changed = std::mem::take(&mut self.changed);
        changed.sort_unstable();
        changed.dedup();
        changed.retain(|c| self.shown[*c as usize]);
        let first = std::mem::take(&mut self.fresh);
        if !first && added.is_empty() && gone.is_empty() && changed.is_empty() {
            return None;
        }
        let mut w = Writer::packet(play_out::UPDATE_ADVANCEMENTS);
        w.bool(first).varint(added.len() as i32);
        added.iter().for_each(|i| _ = w.bytes(&t.all[*i].packet));
        w.varint(gone.len() as i32);
        gone.iter().for_each(|i| _ = w.str(&crate::packs::full(&t.all[*i].name)));
        w.varint(changed.len() as i32);
        for a in changed.iter().map(|i| &t.all[*i as usize]) {
            w.str(&crate::packs::full(&a.name)).varint(a.criteria.len() as i32);
            for i in a.criteria.clone() {
                let time = self.times[i as usize];
                w.str(&t.criteria[i as usize].name).bool(time != 0);
                if time != 0 {
                    w.i64(time);
                }
            }
        }
        // Whether pop-ups are shown.
        w.bool(true);
        Some(w)
    }
}

/// An empty tree, for when advancements are switched off.
pub fn nothing() -> Writer {
    let mut w = Writer::packet(play_out::UPDATE_ADVANCEMENTS);
    w.bool(true).varint(0).varint(0).varint(0).bool(false);
    w
}

/// Fulfils one criterion.
fn award(e: &mut Entity, w: &mut World, i: u16) -> bool {
    let t = tree();
    let of = t.criteria[i as usize].of;
    let a = &t.all[of as usize];
    let p = &mut e.p().feats;
    if p.times[i as usize] != 0 {
        return false;
    }
    if !w.rare_ok(Some(&mut *e), Rare::Criterion, |_, _| Event { list: vec![a.name.clone(), t.criteria[i as usize].name.clone()], ..rare::some() }) {
        return false;
    }
    let p = &mut e.p().feats;
    p.times[i as usize] = now();
    p.changed.push(of);
    let done = !p.done[of as usize] && p.complete(a);
    if !p.open.is_empty() {
        for c in if done { a.criteria.clone() } else { i..i + 1 } {
            p.open[t.criteria[c as usize].kind as usize].retain(|o| *o != c);
        }
    }
    if !done {
        return true;
    }
    p.done[of as usize] = true;
    p.look_again = true;
    crate::plugins::note(e, w, vs_plugin::kit::On::Advancement, &a.name, 0.0);
    if a.experience > 0 {
        e.add_experience(w, a.experience);
    }
    for l in &a.loot {
        let c = Case { pos: e.block(), me: Some(e), ..Case::default() };
        for s in w.loot(l, &c).into_iter().filter(|s| !s.is_empty()) {
            e.give(w, s);
        }
    }
    a.recipes.iter().for_each(|r| crate::book::teach_making(e, w, r));
    if a.calls.is_some() {
        a.calls.iter().for_each(|f| w.calls.push((e.id, f.clone())));
        crate::command::CALLED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    if a.announce && w.env.rules.show_advancements {
        let key = format!("chat.type.advancement.{}", a.frame);
        let with = vec![w.title_of(e), a.title.clone()];
        let text: Nbt = Compound::new().with("translate", key.as_str()).with("with", with).into();
        crate::say!("{}", crate::log::plain(&text));
        w.posts.push((crate::discord::About::Achievements, crate::log::plain(&text)));
        let mut m = Writer::packet(play_out::SYSTEM_CHAT);
        text.write(&mut m);
        m.bool(false);
        w.shouts.push(Shout { to: To::All, packet: m });
    }
    true
}

fn revoke(e: &mut Entity, i: u16) -> bool {
    let of = tree().criteria[i as usize].of as usize;
    let p = &mut e.p().feats;
    if std::mem::take(&mut p.times[i as usize]) == 0 {
        return false;
    }
    p.changed.push(of as u16);
    p.look_again |= p.done[of];
    p.done[of] = p.complete(&tree().all[of]);
    p.open.clear();
    true
}

/// An advancement with those a command names along with it.
pub fn family(a: u16, above: bool, below: bool) -> Vec<u16> {
    let t = tree();
    let mut out: Vec<u16> = if above { std::iter::successors(t.all[a as usize].parent, |p| t.all[*p as usize].parent).collect() } else { Vec::new() };
    let mut todo = vec![a];
    while let Some(i) = todo.pop() {
        out.push(i);
        if below {
            todo.extend(&t.all[i as usize].kids);
        }
    }
    out
}

/// For commands: fulfils or takes back all of an advancement. Returns whether that changed anything.
pub fn change(e: &mut Entity, w: &mut World, a: u16, give: bool) -> bool {
    let mut any = false;
    for c in tree().all[a as usize].criteria.clone() {
        // One of several ways may have been enough.
        any |= if give { !e.p().feats.done[a as usize] && award(e, w, c) } else { revoke(e, c) };
    }
    any
}

pub fn done(e: &mut Entity, a: u16) -> bool {
    e.p().feats.done[a as usize]
}

/// Looks for criteria that something fulfils.
pub fn did(e: &mut Entity, w: &mut World, f: &Feat) {
    if !w.env.achievements {
        return;
    }
    let p = &mut e.p().feats;
    if p.open.is_empty() {
        p.sort_open();
    }
    let open = std::mem::take(&mut p.open[f.kind() as usize]);
    if open.is_empty() {
        return;
    }
    let hits: Vec<u16> = open.iter().copied().filter(|c| fits(e, w, &tree().criteria[*c as usize].want, f)).collect();
    e.p().feats.open[f.kind() as usize] = open;
    for h in hits {
        award(e, w, h);
    }
}

/// Whether an advancement looks at more of what players carry than its kind.
pub fn by_looks() -> bool {
    static BY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let has = Feat::Has { new: Vec::new(), all: Vec::new() }.kind();
    *BY.get_or_init(|| tree().criteria.iter().any(|c| c.kind == has && c.want.own.as_ref().is_some_and(|o| !o.items.is_empty())))
}

impl World {
    /// Reports what a player did. It counts at the end of the tick, when the player is certainly at hand.
    pub fn feat(&mut self, who: i32, f: Feat) {
        if self.env.achievements {
            self.feats.push((who, f));
        }
    }

    pub(crate) fn settle_feats(&mut self) {
        // Whoever acts is not among the others while it happens, so the players near by are looked for only now.
        for (area, f) in std::mem::take(&mut self.feats_near) {
            for who in self.entities.find(&area, |o| o.player().is_some()) {
                self.feats.push((who, f.clone()));
            }
        }
        // Some, like experience, may lead to more.
        while !self.feats.is_empty() {
            for (who, f) in std::mem::take(&mut self.feats) {
                if self.entities.get(who).is_some() {
                    self.with_entity(who, |w, e| {
                        if e.player().is_some() {
                            did(e, w, &f);
                        }
                    });
                } else if self.is_abroad(|i, _| i == who).is_some() {
                    self.errand(move |w| {
                        if w.entities.get(who).is_some() {
                            w.feat(who, f);
                        }
                    });
                }
            }
        }
    }

    pub(crate) fn in_structure_named(&self, name: &str, p: BlockPos) -> bool {
        let Some(all) = &self.structures else { return false };
        let kinds = all.named(name);
        self.chunks.get(&p.chunk()).is_some_and(|c| c.near.iter().any(|s| kinds.contains(&s.kind) && s.has_piece_at(p)))
    }
}

/// Every tick of a player.
pub fn tick(e: &mut Entity, w: &mut World) {
    if !w.env.achievements {
        return;
    }
    let (at, fall, alive) = (e.pos, e.fall, !e.is_dead());
    // Landing, floating and riding over lava are noticed by comparing with the tick before.
    let p = &mut e.p().feats;
    let landed = p.falls_from.filter(|_| fall <= 0.0 || fall < p.fell);
    p.fell = fall;
    if landed.is_some() {
        p.falls_from = None;
    }
    let mut blown = None;
    if fall > 0.0 && p.falls_from.is_none() {
        p.falls_from = Some(at);
        blown = p.blast.take().filter(|b| b.0[1] <= at[1]);
    }
    if let Some(from) = landed.filter(|_| alive) {
        did(e, w, &Feat::Fell(from));
    }
    if let Some((from, by)) = blown {
        did(e, w, &Feat::Blown(from, by));
    }
    if e.effect(vs_data::ids::effect::LEVITATION).is_some() {
        let from = *e.p().feats.floats_from.get_or_insert(at);
        did(e, w, &Feat::Floats(from));
    } else {
        e.p().feats.floats_from = None;
    }
    if e.vehicle.and_then(|v| w.entities.get(v)).is_some_and(Entity::in_lava) {
        let from = *e.p().feats.lava_from.get_or_insert(at);
        did(e, w, &Feat::LavaRide(from));
    } else {
        e.p().feats.lava_from = None;
    }
    did(e, w, &Feat::Tick);
    if e.ticks % 20 == 0 {
        did(e, w, &Feat::Be);
    }
}

/// Tells the client what is new.
pub fn tell(e: &mut Entity, w: &World) {
    if w.env.achievements {
        let p = e.p();
        if let Some(n) = p.feats.news() {
            p.send(&n);
        }
    }
}

/// The client opened the screen, or a tab of it.
pub fn seen(e: &mut Entity, r: &mut Reader) -> vs_net::Result<()> {
    if r.varint()? != 0 {
        return Ok(());
    }
    let tab = find(r.str(200)?).filter(|t| tree().all[*t as usize].parent.is_none());
    let p = e.p();
    if tab != p.feats.tab {
        p.feats.tab = tab;
        let mut w = Writer::packet(play_out::SELECT_ADVANCEMENTS_TAB);
        w.bool(tab.is_some());
        if let Some(t) = tab {
            w.str(&crate::packs::full(&tree().all[t as usize].name));
        }
        p.send(&w);
    }
    Ok(())
}

/// How many advancements and criteria there are, and those with conditions nobody can check. For tests.
pub fn review() -> (usize, usize, Vec<String>) {
    let t = tree();
    fn me_known(m: &Me) -> bool {
        match m {
            Me::Unknown => false,
            Me::Not(m) => me_known(m),
            Me::Any(l) | Me::All(l) => l.iter().all(me_known),
            Me::Wears(_, l) | Me::StandsOn(l) | Me::LooksAt(l) | Me::Rides(l, _) => !l.is_empty(),
            _ => true,
        }
    }
    let marks_known = |l: &Vec<Is>| {
        l.iter().all(|i| match i {
            Is::Unknown => false,
            Is::Kind(l) | Is::Holds(l) => !l.is_empty(),
            _ => true,
        })
    };
    let known = |c: &&Criterion| {
        let w = &c.want;
        w.me.as_ref().is_none_or(me_known)
            && w.who.iter().chain(&w.victims).chain(&w.direct).all(marks_known)
            && w.items.iter().all(|i| !i.is_empty())
            && w.tags.iter().all(|t| !t.0.is_empty())
            && w.place.as_ref().is_none_or(loot::known)
    };
    let odd = t.criteria.iter().filter(|c| !known(c)).map(|c| format!("{} {}: {:?}", t.all[c.of as usize].name, c.name, c.want)).collect();
    (t.all.len(), t.criteria.len(), odd)
}
