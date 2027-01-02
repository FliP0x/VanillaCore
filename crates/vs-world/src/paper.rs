//! What plugins may look at, and what those made for Paper may change at once.

use crate::entity::living::Gear;
use crate::entity::mob::bit;
use crate::entity::{Body, Entity};
use crate::game::Game;
use crate::geo::Aabb;
use crate::item::Stack;
use crate::player::Mode;
use crate::pos::{BlockPos, ChunkPos, Dir, PosExt};
use crate::save::Save as _;
use crate::update::flag;
use crate::world::{Rule, World};
use vs_data::ids::{ATTRIBUTE_NAMES, Prop};
use vs_data::{Dimension, State, data};
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Writer};
use vs_plugin::kit::{Area, Blocks, Found, Item, Spot};

/// Where a mob's things are, in the order that plugins count them.
const WORN: [Gear; 8] = [Gear::Hand, Gear::OffHand, Gear::Feet, Gear::Legs, Gear::Chest, Gear::Head, Gear::Body, Gear::Saddle];
/// More blocks are not looked at in one go.
const MOST_BLOCKS: i64 = 16 * 16 * 400;

/// A raid, with raiders by the names plugins know them by.
pub fn raid(w: &World, mut c: Compound) -> Compound {
    let one = |n: &Nbt| match n {
        Nbt::Int(i) => Some(crate::claims::uuid(w.entities.get(*i)?.uuid)),
        _ => None,
    };
    let l: Vec<Nbt> = c.list("raiders").iter().filter_map(one).collect();
    c.set("raiders", l);
    c
}

pub fn pack(c: Compound) -> Vec<u8> {
    let mut w = Writer::new();
    Nbt::from(c).write(&mut w);
    w.0
}

/// An effect in Mojang's words.
pub fn effect(x: &crate::entity::living::Effect) -> Compound {
    let id = format!("minecraft:{}", data().entries("mob_effect")[x.kind as usize].trim_start_matches("minecraft:"));
    Compound::new().with("id", id).with("duration", x.time).with("amplifier", x.level).with("ambient", x.ambient).with("show_particles", x.visible)
}

pub fn unpack(d: &[u8]) -> Compound {
    match Nbt::read(&mut Reader::new(d)) {
        Ok(Some(Nbt::Compound(c))) => c,
        _ => Compound::new(),
    }
}

pub fn item(s: &Stack) -> Option<Item> {
    (!s.is_empty()).then(|| {
        let mut w = Writer::new();
        Nbt::from(crate::told::nbt(s)).write_file(&mut w);
        Item { name: s.info().name.clone(), count: s.count, data: w.0 }
    })
}

pub fn pack_items(all: &[Stack]) -> Vec<u8> {
    use vs_plugin::kit::wire::Wire;
    all.iter().map(item).collect::<Vec<_>>().packed()
}

pub fn unpack_items(d: &[u8]) -> Vec<Stack> {
    use vs_plugin::kit::wire::Wire;
    let all = Vec::<Option<Item>>::unpacked(d).unwrap_or_default();
    all.into_iter().flatten().filter_map(|i| crate::plugins::stack(&i.data)).collect()
}

/// The same with the empty ones in their places.
pub fn unpack_slots(d: &[u8]) -> Vec<Stack> {
    use vs_plugin::kit::wire::Wire;
    let all = Vec::<Option<Item>>::unpacked(d).unwrap_or_default();
    all.into_iter().map(|i| i.and_then(|i| crate::plugins::stack(&i.data)).unwrap_or(Stack::EMPTY)).collect()
}

/// An id with its four dashes. Anything else is a name.
pub fn uuid(s: &str) -> Option<u128> {
    let bare: String = s.split('-').collect();
    (s.len() == 36 && s.matches('-').count() == 4).then(|| u128::from_str_radix(&bare, 16).ok())?
}

pub fn uuid_text(u: u128) -> String {
    let h = format!("{u:032x}");
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// `oak_stairs[facing=east,half=bottom]`
pub fn state_name(s: State) -> String {
    let i = s.block_info();
    let p: Vec<String> = i.properties(s).map(|(p, v)| format!("{}={}", Prop::NAMES[p as usize], i.value_name(p, v))).collect();
    if p.is_empty() { i.name.clone() } else { format!("{}[{}]", i.name, p.join(",")) }
}

pub fn state_named(n: &str) -> Option<State> {
    let (name, rest) = n.split_once('[').unwrap_or((n, ""));
    let id = data().block_id(name)?;
    let info = &data().blocks[id as usize];
    rest.trim_end_matches(']').split(',').filter(|p| !p.is_empty()).try_fold(vs_data::default_state(id), |s, p| {
        let (k, v) = p.split_once('=')?;
        let (k, v) = info.parse(k.trim(), v.trim())?;
        Some(s.with(k, v))
    })
}

/// Everything about blocks, items and all other lists, for plugins that have to know it before the world is there.
pub fn tables(server: Compound) -> Vec<u8> {
    let d = data();
    let mut blocks = Vec::new();
    for b in &d.blocks {
        let s = b.default;
        let bits = [s.solid(), s.occludes(), s.burns(), b.falls, !s.collision().is_empty(), s.has_block_entity(), s.replaceable(), b.ignite > 0];
        let bits = bits.iter().enumerate().fold(0, |a, (i, on)| a | (*on as i32) << i);
        let mut c = Compound::new().with("name", state_name(s)).with("bits", bits).with("hard", s.info().hardness).with("blast", b.resistance).with("slip", b.friction).with("first", b.first as i32);
        c.set("item", d.items[b.item as usize].name.as_str());
        let props: Vec<Nbt> = b
            .choices()
            .map(|(p, values)| {
                let all: Vec<String> = values.iter().map(|v| b.value_name(p, *v)).collect();
                Nbt::from(format!("{}={}", Prop::NAMES[p as usize], all.join(",")))
            })
            .collect();
        c.set("props", props);
        blocks.push(Nbt::from(c));
    }
    let mut items = Vec::new();
    for i in &d.items {
        let mut c = Compound::new().with("name", i.name.as_str()).with("stack", i.max_stack).with("damage", i.max_damage);
        i.block.into_iter().for_each(|b| c.set("block", d.blocks[b as usize].name.as_str()));
        i.remainder.into_iter().for_each(|r| c.set("left", d.items[r as usize].name.as_str()));
        i.slot.iter().for_each(|s| c.set("slot", s.as_str()));
        let one = Stack::new(d.item_id(&i.name).unwrap_or(0), 1);
        let fuel = crate::blocks::container::burn_time(&one);
        if fuel > 0 {
            c.set("fuel", fuel);
        }
        crate::blocks::container::compostable(&one).into_iter().for_each(|n| c.set("compost", n));
        if let Some(r) = i.components["minecraft:rarity"].as_str().filter(|r| *r != "common") {
            c.set("rarity", r);
        }
        if let Some(n) = i.components["minecraft:item_name"]["translate"].as_str() {
            c.set("called", n);
        }
        if i.food.is_some() && !i.components["minecraft:consumable"].is_null() {
            c.set("food", true);
        }
        items.push(Nbt::from(c));
    }
    // Four things about each state: its light and how much it swallows, what holds for it, what a piston does, its colour on a map.
    let mut states = Vec::with_capacity(d.states.len() * 4);
    for i in 0..d.states.len() {
        let s = State(i as u16);
        let n = s.info();
        let bits = [s.solid(), s.occludes(), s.burns(), s.conductor(), s.suffocates(), s.random_ticks(), s.needs_tool(), !s.collision().is_empty()];
        let bits = bits.iter().enumerate().fold(0u8, |a, (i, on)| a | (*on as u8) << i);
        let push = if n.hardness < 0.0 && n.push == vs_data::Push::PushPull { vs_data::Push::Immovable } else { n.push };
        states.extend([n.light | n.dampening << 4, bits, push as u8, crate::maps::colour(s)]);
    }
    let mut lists = Compound::new();
    for of in LISTS {
        lists.set(of, d.entries(of).iter().map(|n| Nbt::from(n.as_str())).collect::<Vec<_>>());
    }
    let mut effects = Vec::new();
    for e in &d.entities {
        effects.push(Nbt::from(e.name.as_str()));
    }
    lists.set("entity_type", effects);
    let rules = |w: &mut crate::world::Rules, n: &str| match w.named(n) {
        Some(Rule::Flag(v)) => Nbt::Byte(*v as i8),
        Some(Rule::Number(v)) => Nbt::Int(*v),
        _ => Nbt::Int(1),
    };
    let mut r = Compound::new();
    let mut own = crate::world::Rules::default();
    crate::syntax::FLAGS.iter().chain(crate::syntax::NUMBERS.iter().map(|n| &n.0)).for_each(|n| r.set(n, rules(&mut own, n)));
    let mut tags = Compound::new();
    for (of, all) in d.all_tags() {
        let name = |i: &u16| -> Option<Nbt> {
            let n = match of.trim_start_matches("minecraft:") {
                "block" => d.blocks.get(*i as usize).map(|b| b.name.as_str()),
                "item" => d.items.get(*i as usize).map(|b| b.name.as_str()),
                "entity_type" => d.entities.get(*i as usize).map(|b| b.name.as_str()),
                o => d.entries(o).get(*i as usize).map(|n| n.as_str()),
            };
            n.map(|n| Nbt::from(n.trim_start_matches("minecraft:")))
        };
        let mut c = Compound::new();
        all.iter().for_each(|(t, l)| c.set(t.trim_start_matches("minecraft:"), l.iter().filter_map(name).collect::<Vec<_>>()));
        tags.set(of.trim_start_matches("minecraft:"), c);
    }
    pack(Compound::new().with("blocks", blocks).with("items", items).with("lists", lists).with("rules", r).with("tags", tags).with("server", server).with("words", crate::log::words()).with("states", Nbt::ByteArray(states.into_iter().map(|b| b as _).collect())))
}

const LISTS: &[&str] = &[
    "attribute", "mob_effect", "potion", "enchantment", "sound_event", "particle_type", "villager_profession", "villager_type", "banner_pattern", "trim_material", "trim_pattern", "damage_type", "worldgen/biome", "game_event",
    "cat_variant", "wolf_variant", "frog_variant", "pig_variant", "cow_variant", "chicken_variant", "painting_variant", "instrument", "jukebox_song", "block_entity_type", "custom_stat", "menu", "data_component_type", "fluid", "worldgen/structure", "world_clock", "map_decoration_type", "worldgen/structure_type", "dialog", "wolf_sound_variant", "pig_sound_variant", "cat_sound_variant", "cow_sound_variant", "chicken_sound_variant", "zombie_nautilus_variant",
];

// ---- what moves ----

fn ids(all: impl Iterator<Item = u128>) -> Nbt {
    all.map(|u| u.save()).collect::<Vec<_>>().into()
}

/// Questions whose answers never change, so they can be asked from anywhere.
pub const FACTS: &[&str] = &["with things", "item", "entity", "recipes", "dig", "shape", "rare", "craft", "listed", "climate", "trial"];

/// Mojang's JSON as binary tags.
fn tags_of(j: &serde_json::Value) -> Nbt {
    use serde_json::Value as J;
    match j {
        J::Null => Nbt::Byte(0),
        J::Bool(b) => Nbt::Byte(*b as i8),
        J::Number(n) => n.as_i64().map_or_else(|| Nbt::Double(n.as_f64().unwrap_or(0.0)), |i| i32::try_from(i).map_or(Nbt::Long(i), Nbt::Int)),
        J::String(s) => Nbt::from(s.as_str()),
        J::Array(a) => a.iter().map(tags_of).collect::<Vec<_>>().into(),
        J::Object(o) => {
            let mut c = Compound::new();
            o.iter().for_each(|(k, v)| c.set(k, tags_of(v)));
            c.into()
        }
    }
}

/// Whether what is seen of players has their things in it too, for those who always need them.
static WITH_THINGS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What the lists that data packs fill say about each thing in them.
static LEARNT: std::sync::OnceLock<rustc_hash::FxHashMap<String, Compound>> = std::sync::OnceLock::new();

/// Reads the packets with which players are told these lists.
pub fn learn(packets: &[Vec<u8>]) {
    let mut all = rustc_hash::FxHashMap::default();
    for p in packets {
        let mut r = vs_net::Reader::new(p);
        let mut read = || -> Result<(), Box<dyn std::error::Error>> {
            // Among them are also the tags, which are written otherwise.
            if r.varint()? != vs_data::ids::configuration_out::REGISTRY_DATA {
                return Ok(());
            }
            let list = r.str(1 << 15)?;
            for _ in 0..r.varint()? {
                let name = r.str(1 << 15)?;
                if r.bool()?
                    && let Some(Nbt::Compound(c)) = Nbt::read(&mut r)?
                {
                    all.insert(format!("{} {}", list.trim_start_matches("minecraft:"), name.trim_start_matches("minecraft:")), c);
                }
            }
            Ok(())
        };
        if let Err(e) = read() {
            eprintln!("a list of a data pack could not be read: {e}");
        }
    }
    _ = LEARNT.set(all);
}

pub fn facts(what: &str, c: &Compound) -> Compound {
    let d = data();
    let name = c.str("name").unwrap_or_default().trim_start_matches("minecraft:");
    let sound = |s: Option<u16>| s.map(|s| d.entries("sound_event")[s as usize].as_str());
    let mut out = Compound::new();
    match what {
        "listed" => return LEARNT.get().and_then(|l| l.get(&format!("{} {name}", c.str("list").unwrap_or_default()))).cloned().unwrap_or(out),
        "climate" => {
            let b = d.biomes.iter().position(|b| b.trim_start_matches("minecraft:") == name).unwrap_or(0) as u8;
            let (warm, wet) = crate::climate::warmth(b);
            out = out.with("temperature", warm).with("downfall", wet);
        }
        "rare" => {
            let l: Vec<&str> = c.list("names").iter().filter_map(Nbt::as_str).collect();
            crate::rare::want(|n| l.contains(&n));
        }
        "craft" => {
            let grid: Vec<Stack> = c.list("grid").iter().filter_map(Nbt::as_compound).map(|c| if c.0.is_empty() { Stack::EMPTY } else { Stack::read_nbt(c) }).collect();
            let width = if grid.len() == 4 { 2 } else { 3 };
            if (grid.len() == 4 || grid.len() == 9)
                && let Some((name, s)) = crate::recipe::named(&grid, width)
            {
                name.into_iter().for_each(|n| out.set("key", &*n));
                out.set("item", crate::told::nbt(&s));
            }
        }
        "with things" => WITH_THINGS.store(true, std::sync::atomic::Ordering::Relaxed),
        "item" => {
            if let Some(Nbt::Compound(parts)) = d.item_id(name).map(|i| tags_of(&d.items[i as usize].components)) {
                out.set("components", parts);
            }
        }
        "entity" => {
            let Some(i) = d.entity_id(name) else { return out };
            let e = &d.entities[i as usize];
            out = out.with("category", e.category.as_str()).with("immune", e.fire_immune).with("volume", e.volume).with("size", vec![Nbt::Float(e.width), Nbt::Float(e.height), Nbt::Float(e.eye)]);
            for (k, s) in [("ambient", e.ambient_sound), ("hurt", e.hurt_sound), ("death", e.death_sound)] {
                sound(s).into_iter().for_each(|s| out.set(k, s));
            }
            let mut a = Compound::new();
            ATTRIBUTE_NAMES.iter().enumerate().filter(|(i, _)| e.has_attribute(*i as u8)).for_each(|(i, n)| a.set(n, e.attributes[i]));
            out.set("attributes", a);
            if let Some(m) = &e.mob {
                out = out.with("head_speed", m.head_speed as i32).with("head_pitch", m.head_pitch as i32).with("xp", m.experience).with("peaceful", m.peaceful).with("despawns", m.despawns).with("cluster", m.cluster);
                out.set("food", m.food.iter().map(|f| Nbt::from(d.items[*f as usize].name.as_str())).collect::<Vec<_>>());
            }
        }
        // One text for all of them: a name, a tab, and the recipe as it is written, on a line each.
        "recipes" => {
            let mut text = Vec::new();
            for (n, j) in crate::recipe::written() {
                text.extend(n.bytes());
                text.push(b'\t');
                let mut quoted = false;
                let mut last = 0;
                text.extend(j.iter().copied().filter(|b| {
                    quoted ^= *b == b'"' && last != b'\\';
                    last = *b;
                    quoted || !b.is_ascii_whitespace()
                }));
                text.push(b'\n');
            }
            out.set("text", Nbt::ByteArray(text.into_iter().map(|b| b as _).collect()));
        }
        "trial" => out = crate::blocks::trial::plan(c.str("name").unwrap_or_default()),
        // Which faces of a block carry something, a bit for each, and where one bumps into it.
        "shape" => {
            let Some(s) = c.str("state").and_then(crate::feature::template::state_of) else { return out };
            use vs_data::Support::*;
            let faces = [Full, Center, Rigid].iter().enumerate().flat_map(|(i, k)| (0..6).map(move |d| (i as i32 * 6 + d, *k)));
            out.set("sturdy", faces.filter(|(n, k)| s.sturdy((n % 6) as u8, *k)).fold(0, |a, (n, _)| a | 1 << n));
            out.set("boxes", s.collision().iter().map(|b| Nbt::from(format!("{b:?}"))).collect::<Vec<_>>());
        }
        // How fast a tool goes through a block, and whether the block then drops something.
        "dig" => {
            let (Some(s), tool) = (c.str("state").and_then(crate::feature::template::state_of), c.compound("tool").map(Stack::read_nbt).unwrap_or(Stack::EMPTY)) else { return out };
            let bare = tool.is_empty();
            out = out.with("speed", if bare { 1.0 } else { tool.info().mining_speed(s.block()) }).with("right", !s.needs_tool() || !bare && tool.info().correct_for_drops(s.block()));
        }
        _ => {}
    }
    out
}

/// What only one part of a world is needed for, so that it can be answered while others are ticking too.
pub const QUESTIONS: &[&str] = &["drops", "speed", "recipes known", "sent", "block", "mob"];

/// Answers one of `QUESTIONS`. `acts` is whoever is not in the world right now. Nothing is said about what is elsewhere.
pub fn answer(w: &mut World, acts: Option<&mut Entity>, what: &str, c: &Compound) -> Result<Compound, String> {
    let mut out = Compound::new();
    let who = c.get("who").and_then(crate::claims::read_uuid);
    let acts = acts.filter(|e| Some(e.uuid) == who);
    let id = who.and_then(|u| w.entities.by_uuid(u));
    if what == "mob" {
        return Ok(match (acts, id) {
            (Some(e), _) => crate::orders::mob(e, w, c),
            (None, Some(id)) => w.with_entity(id, |w, e| crate::orders::mob(e, w, c)).unwrap_or(out),
            _ => out,
        });
    }
    let acts = acts.map(|e| &*e);
    if what == "sent" {
        let e = acts.or_else(|| w.entities.get(id?));
        out.set("list", Nbt::IntArray(e.and_then(Entity::player).map_or(Vec::new(), |p| p.sent.iter().flat_map(|c| [c.x, c.z]).collect())));
        return Ok(out);
    }
    if matches!(what, "drops" | "block") {
        let n = |k: &str| c.int(k).unwrap_or(0) as i32;
        let p = BlockPos::new(n("x"), n("y"), n("z"));
        if c.str("world").and_then(Dimension::named) != Some(w.env.dimension) || !w.chunks.contains_key(&p.chunk()) {
            return Ok(out);
        }
        if what == "block" {
            out.set("done", crate::orders::block(w, p, c.str("do").unwrap_or_default()));
            return Ok(out);
        }
        let tool = c.compound("tool").map(Stack::read_nbt).unwrap_or(Stack::EMPTY);
        let s = w.get(p);
        let right = c.get("tool").is_none() || !s.needs_tool() || !tool.is_empty() && tool.info().correct_for_drops(s.block());
        if right && !s.is_air() {
            let (kept, dynamic) = if s.has_block_entity() { (crate::blocks::container::kept(w, p), crate::dig::decorated_drops(w, p)) } else { Default::default() };
            let this = acts.or_else(|| w.entities.get(id?)).map(|e| e.describe(w));
            // This is only a question, so nothing of it is noted for undoing.
            let hand = w.hand.take();
            let l = w.block_loot(&crate::loot::Case { state: s, pos: p, tool: Some(&tool), this, kept, dynamic, ..Default::default() });
            w.hand = hand;
            out.set("items", l.iter().map(|s| Nbt::from(crate::told::nbt(s))).collect::<Vec<_>>());
        }
        return Ok(out);
    }
    let Some(e) = acts.or_else(|| w.entities.get(id?)) else { return Ok(out) };
    if what == "speed" {
        let s = c.str("state").and_then(crate::feature::template::state_of).ok_or("there is no such block")?;
        out.set("speed", crate::dig::progress(e, s));
    } else {
        out.set("list", e.player().into_iter().flat_map(|p| p.book.names()).map(Nbt::from).collect::<Vec<_>>());
    }
    Ok(out)
}

/// What is rarely asked for, and needs or changes the world.
pub fn more(g: &mut Game, what: &str, c: &Compound) -> Result<Compound, String> {
    if QUESTIONS.contains(&what) {
        let who = c.get("who").and_then(crate::claims::read_uuid).and_then(|u| g.islands().find_map(|w| w.entities.by_uuid(u)));
        let place = c.str("world").and_then(Dimension::named).map(|d| (d, BlockPos::new(c.int("x").unwrap_or(0) as i32, 0, c.int("z").unwrap_or(0) as i32).chunk()));
        let w = match (place, who) {
            (Some((d, p)), _) => g.home_of(d, p),
            (_, Some(id)) => Some(g.home(id)),
            _ => return Err("nobody is there".into()),
        };
        return w.map_or(Ok(Compound::new()), |w| answer(w, None, what, c));
    }
    let at = || {
        let d = c.str("world").and_then(Dimension::named).ok_or("there is no such world")?;
        let n = |k: &str| c.int(k).unwrap_or(0) as i32;
        Ok::<_, String>((d, BlockPos::new(n("x"), n("y"), n("z"))))
    };
    let tool = c.compound("tool").map(Stack::read_nbt).unwrap_or(Stack::EMPTY);
    let by = |g: &Game| c.get("who").and_then(crate::claims::read_uuid).and_then(|u| g.islands().find_map(|w| w.entities.by_uuid(u)));
    let mut out = Compound::new();
    match what {
        "enchant" => {
            let mut s = c.compound("item").map(Stack::read_nbt).unwrap_or(Stack::EMPTY);
            let names: Vec<u16> = c.list("from").iter().filter_map(Nbt::as_str).filter_map(|n| data().entry("enchantment", n.trim_start_matches("minecraft:"))).collect();
            let mut r = vs_math::random::LegacyRandom::new(c.int("seed").unwrap_or(0));
            let all = crate::enchant::select(&mut r, &s, c.int("levels").unwrap_or(1) as i32, &names);
            if s.is(vs_data::ids::item::BOOK) {
                s = Stack::new(vs_data::ids::item::ENCHANTED_BOOK, s.count);
            }
            crate::enchant::put(&mut s, all);
            out.set("item", crate::told::nbt(&s));
        }
        "map" => return Ok(crate::maps::plugin(&g.world, c)),
        // How many mobs a world has and how often they come, how far it is seen, and what the void does.
        "bend" => {
            let d = c.str("world").and_then(Dimension::named).ok_or("there is no such world")?;
            let mut b = g.world.env.bend(d);
            b.told(c);
            std::sync::Arc::make_mut(&mut g.world.env.bends).retain(|x| x.0 != d);
            std::sync::Arc::make_mut(&mut g.world.env.bends).push((d, b));
            let new = g.world.env.bends.clone();
            g.islands_mut().for_each(|w| w.env.bends = new.clone());
        }
        "raids" => {
            let (d, _) = at()?;
            let ids = |w: &World, c: Compound| Nbt::from(raid(w, c));
            out.set("list", g.islands().filter(|w| w.env.dimension == d).flat_map(|w| w.raids.told().into_iter().map(move |c| ids(w, c))).collect::<Vec<_>>());
        }
        // The structures that have to do with a chunk.
        "structures" => {
            let (d, p) = at()?;
            let Some(all) = g.structures_of(d) else { return Ok(out) };
            let corners = |a: &crate::structure::Area| {
                let (a, b) = a.corners();
                Nbt::IntArray(vec![a.x, a.y, a.z, b.x, b.y, b.z])
            };
            let one = |s: &std::sync::Arc<crate::structure::Start>| {
                let c = Compound::new().with("name", &*all.all[s.kind].name).with("area", corners(&s.area)).with("pieces", s.pieces.iter().map(|p| corners(&p.area)).collect::<Vec<_>>());
                Nbt::from(c)
            };
            out.set("list", all.around(p.chunk()).iter().map(one).collect::<Vec<_>>());
        }
        "locate" => {
            let (d, p) = at()?;
            let Some(all) = g.structures_of(d) else { return Ok(out) };
            let names: Vec<&str> = c.list("names").iter().filter_map(Nbt::as_str).map(|n| n.trim_start_matches("minecraft:")).collect();
            let radius = c.int("radius").unwrap_or(100) as i32;
            if c.int("biome") != Some(1) {
                let kinds: Vec<usize> = names.iter().flat_map(|n| all.named(n)).collect();
                if let Some((p, kind)) = all.locate(&kinds, p, radius.clamp(0, 100), c.int("fresh") == Some(1)) {
                    out = out.with("at", Nbt::IntArray(vec![p.x, p.y, p.z])).with("name", &*all.all[kind].name);
                }
                return Ok(out);
            }
            let wanted: Vec<u8> = data().biomes.iter().enumerate().filter(|(_, b)| names.contains(&b.trim_start_matches("minecraft:"))).map(|(i, _)| i as u8).collect();
            let (wide, high) = (c.int("wide").unwrap_or(32).max(1) as i32, c.int("high").unwrap_or(64).max(1) as i32);
            let (low, top) = g.home_of(d, p.chunk()).map_or((-64, 320), |w| (w.low(), w.high()));
            // `BlockPos.spiralAround`, and at each place heights ever further away.
            let ways = [(1, 0), (0, 1), (-1, 0), (0, -1)];
            let (mut x, mut z, mut leg, mut left) = (0, 0, 0, 1);
            let reach = radius.clamp(0, 12800) / wide;
            'all: loop {
                let mut off = 0;
                let at = [p.x + x * wide, p.z + z * wide];
                while p.y - off > low || p.y + off < top {
                    for y in [p.y + off, p.y - off].into_iter().take(if off == 0 { 1 } else { 2 }).filter(|y| *y > low && *y < top) {
                        let b = all.terrain.biome(at[0] >> 2, y >> 2, at[1] >> 2);
                        if wanted.contains(&b) {
                            out = out.with("at", Nbt::IntArray(vec![at[0], y, at[1]])).with("name", data().biomes[b as usize].as_str());
                            break 'all;
                        }
                    }
                    off += high;
                }
                if leg >= 4 * reach {
                    break;
                }
                (x, z) = (x + ways[leg as usize % 4].0, z + ways[leg as usize % 4].1);
                left -= 1;
                if left == 0 {
                    leg += 1;
                    left = leg / 2 + 1;
                }
            }
        }
        "break" => {
            let (d, p) = at()?;
            let by = by(g);
            let Some(w) = g.home_of(d, p.chunk()) else { return Ok(out) };
            let s = w.get(p);
            let right = c.get("tool").is_none() || !s.needs_tool() || !tool.is_empty() && tool.info().correct_for_drops(s.block());
            let (kept, pot) = if s.has_block_entity() { (crate::blocks::container::kept(w, p), crate::dig::decorated_drops(w, p)) } else { Default::default() };
            let who = by.and_then(|id| w.entities.get(id)).map(|e| e.describe(w));
            if s.is_air() {
                return Ok(out);
            }
            w.level_event(None, 2001, p, s.0 as i32);
            let gone = w.remove(p, false);
            if right && gone {
                let loot = w.block_loot(&crate::loot::Case { state: s, pos: p, tool: Some(&tool), this: who, kept, dynamic: pot, ..Default::default() });
                loot.into_iter().for_each(|i| w.pop_item(p, i));
                if c.int("xp") == Some(1) {
                    w.block_experience(s, p, Some(&tool));
                }
            }
            out.set("done", gone && right);
        }
        "biome" => {
            let (d, p) = at()?;
            let name = c.str("biome").unwrap_or_default().trim_start_matches("minecraft:");
            let new = data().biomes.iter().position(|b| b.trim_start_matches("minecraft:") == name).ok_or("there is no such biome")? as u8;
            let Some(w) = g.home_of(d, p.chunk()) else { return Ok(out) };
            let low = w.low();
            if p.y < low || p.y >= w.high() {
                return Ok(out);
            }
            if let Some(chunk) = w.chunks.get_mut(&p.chunk()) {
                let s = &mut chunk.sections[(p.y - low) as usize / 16];
                let old = std::mem::replace(&mut s.biomes, crate::section::Biomes::Single(new));
                let here = [p.y, p.z, p.x].iter().fold(0, |i, v| i << 4 | (v & 15) as usize);
                s.biomes = crate::section::Biomes::new(|i| if i == here { new } else { old.at(i) });
                chunk.unsaved = true;
                out.set("done", true);
            }
        }
        "open world" => {
            let kind = c.str("kind").and_then(Dimension::named).unwrap_or_default();
            let make = crate::worlds::Make {
                seed: c.int("seed").unwrap_or(0),
                flat: c.str("flat").map(str::to_owned),
                structures: c.int("structures") != Some(0),
                style: c.str("style").unwrap_or_default().to_owned(),
            };
            let on = |c: &Compound, k: &str| c.int(k) == Some(1);
            let wants = c.compound("ground").map(|c| crate::ground::Wants { make: on(c, "make"), hills: on(c, "hills"), decorate: on(c, "decorate"), populate: on(c, "populate") });
            let d = g.open_world(c.str("name").unwrap_or_default(), kind, make, wants)?;
            out.set("seed", g.env_of(d).seed);
            if let Some(s) = g.store() {
                let f = s.root().join("dimensions").join(d.path());
                out.set("folder", std::path::absolute(&f).unwrap_or(f).to_string_lossy().as_ref());
            }
        }
        "close world" => {
            let d = c.str("name").and_then(Dimension::named).ok_or("there is no such world")?;
            g.close_world(d, c.int("save") != Some(0))?;
        }
        // Clients are sent a chunk once more.
        "refresh" => {
            let (d, p) = at()?;
            let Some(w) = g.home_of(d, p.chunk()) else { return Ok(out) };
            for id in w.entities.players.clone() {
                if let Some(p2) = w.entities.get_mut(id).and_then(|e| e.player_mut())
                    && p2.sent.remove(&p.chunk())
                {
                    p2.waiting.insert(p.chunk());
                }
            }
            out.set("done", true);
        }
        // Many small changes to blocks of one world, in the order they were made: what is to be done, where, with which
        // of the blocks named before, and from which side.
        "many" => {
            let d = c.str("world").and_then(Dimension::named).ok_or("there is no such world")?;
            let names: Vec<(String, Option<State>)> = c.list("blocks").iter().filter_map(|n| n.as_str()).map(|n| (n.to_owned(), crate::feature::template::state_of(n.trim_start_matches("minecraft:")))).collect();
            let Some(Nbt::ByteArray(steps)) = c.get("steps") else { return Err("nothing is to be done".into()) };
            for s in steps.as_chunks::<18>().0 {
                let s = s.map(|b| b as u8);
                let n = |i: usize| i32::from_le_bytes([s[i], s[i + 1], s[i + 2], s[i + 3]]);
                let p = BlockPos::new(n(1), n(5), n(9));
                let Some((name, Some(state))) = names.get(n(13) as usize) else { continue };
                if g.home_of(d, p.chunk()).is_none() && p.x.abs().max(p.z.abs()) < 30_000_000 {
                    g.fetch(d, p.chunk());
                }
                let Some(w) = g.home_of(d, p.chunk()) else { continue };
                match s[0] {
                    0 => _ = set_block(w, p, name, false),
                    1 => w.update_around(p, state.block()),
                    2 => w.update_one(p, state.block()),
                    _ => w.shape_update(p, Dir::ALL[s[17] as usize % 6], *state, flag::ALL, 512),
                }
            }
        }
        // Blocks hear that something next to them has changed, or one of them that something may have.
        "near" => {
            let (d, p) = at()?;
            let source = c.str("block").and_then(|b| data().block_id(b.trim_start_matches("minecraft:"))).ok_or("there is no such block")?;
            let Some(w) = g.home_of(d, p.chunk()) else { return Ok(out) };
            if c.int("one") == Some(1) { w.update_one(p, source) } else { w.update_around(p, source) }
            out.set("done", true);
        }
        "tick" => {
            let (d, p) = at()?;
            let what = c.str("what").unwrap_or_default().trim_start_matches("minecraft:");
            let wait = c.int("wait").unwrap_or(1).max(1) as i32;
            let Some(w) = g.home_of(d, p.chunk()) else { return Ok(out) };
            if c.int("fluid") == Some(1) {
                crate::blocks::fluid::schedule(w, w.get(p), p);
            } else {
                w.schedule(p, data().block_id(what).ok_or("there is no such block")?, wait);
            }
            out.set("done", true);
        }
        "explode" => {
            let d = c.str("world").and_then(Dimension::named).ok_or("there is no such world")?;
            let [x, y, z] = c.list("at") else { return Err("an explosion needs a place".into()) };
            let at = [x, y, z].map(|v| v.as_float().unwrap_or(0.0));
            let who = by(g);
            // It may reach into places that are ticked by others.
            g.unite();
            let w = g.part_of(d);
            let on = |k: &str| c.int(k) == Some(1);
            let known = who.and_then(|i| w.entities.get(i)).map(|e| (e.uuid, e.kind));
            let source = known.and(who);
            w.explode(&crate::entity::tnt::Blast { at, power: c.float("power").unwrap_or(0.0) as f32, source, side: known.map(|k| k.0), cause: known.map(|k| k.1), owner: source, fire: on("fire"), breaks: on("breaks"), decay: w.env.rules.block_decay, ..Default::default() });
            out.set("done", true);
        }
        // Commands may not seat anybody on a player, but plugins do.
        "mount" => {
            let id = by(g).ok_or("nobody is there")?;
            let on = c.get("on").and_then(crate::claims::read_uuid).and_then(|u| g.islands().find_map(|w| w.entities.by_uuid(u))).ok_or("there is no vehicle")?;
            g.unite();
            let w = g.home(id);
            let mut below = Some(on);
            while let Some(b) = below {
                if b == id {
                    return Ok(out);
                }
                below = w.entities.get(b).and_then(|e| e.vehicle);
            }
            let Some(mut v) = w.entities.take(on) else { return Ok(out) };
            let sits = w.with_entity(id, |w, e| {
                e.boarding = 0;
                w.mount(e, &mut v)
            });
            w.entities.put(v);
            out.set("done", sits == Some(true));
        }
        "cooldown" => {
            let id = by(g).ok_or("nobody is there")?;
            let kind = c.str("item").and_then(|n| data().item_id(n.trim_start_matches("minecraft:"))).ok_or("there is no such item")?;
            if let Some(t) = c.int("ticks") {
                g.home(id).with_entity(id, |w, e| crate::interact::cool_down(e, w, kind, t as i32));
            }
            let e = g.home(id).entities.get(id).ok_or("nobody is there")?;
            let left = e.player().and_then(|p| p.cooldowns.iter().find(|x| x.0 == kind)).map_or(0, |x| (x.1 - e.ticks).max(0));
            out.set("ticks", left);
        }
        "add recipe" => crate::recipe::add(c)?,
        "remove recipe" => crate::recipe::remove(c.str("key").unwrap_or_default()),
        "tell recipes" => g.tell_recipes(),
        "reset recipes" => crate::recipe::reset(c.int("empty") == Some(1)),
        _ => return Err(format!("nothing is known about {what}")),
    }
    Ok(out)
}

pub fn see_being(w: &World, e: &Entity) -> Compound {
    // Some things are not kept, but can be seen all the same.
    let mut c = crate::save::entity::save(w, e).unwrap_or_else(|| crate::save::entity::save_common(e));
    c.remove("Passengers");
    crate::entity::vehicle::describe(e, &mut c);
    c.set("eid", e.id);
    c.set("kind", data().entities[e.kind as usize].name.as_str());
    c.set("world", w.env.dimension.name());
    c.set("age", e.ticks);
    c.set("size", vec![Nbt::Float(e.width), Nbt::Float(e.height), Nbt::Float(e.eye)]);
    c.set("pose", format!("{:?}", e.pose));
    let f = &e.flags;
    c.set("apart", f.apart);
    c.set("why", e.why);
    let water = e.water.eyes;
    let bits = [f.sneaking, f.sprinting, f.swimming, f.invisible, f.glowing, f.gliding, e.on_ground, e.is_dead(), e.is_baby(), water, e.in_lava(), e.in_water()];
    c.set("bits", bits.iter().enumerate().fold(0, |a, (i, on)| a | (*on as i32) << i));
    let uuid = |i: i32| w.whoever(i).map(|o| o.uuid);
    e.vehicle.and_then(uuid).into_iter().for_each(|u| c.set("on", u.save()));
    if !e.riders.is_empty() {
        c.set("riders", ids(e.riders.iter().filter_map(|r| uuid(*r))));
    }
    if let Some(k) = &e.kept {
        c.set("kept", (**k).clone());
    }
    if let Some(l) = &e.living {
        c.set("absorption", l.absorption);
        c.set("killer", l.killer.and_then(uuid).unwrap_or_default().save());
        c.set("nodamage", l.cooldown);
        c.set("lasthurt", l.last_hurt);
        c.set("arrows", l.arrows);
        c.set("climbs", e.climbing(w));
        if let Some(u) = &l.using {
            c.set("using", Compound::new().with("item", crate::told::nbt(&u.stack)).with("off", u.off_hand).with("left", u.left).with("total", u.total));
        }
        let mut a = Compound::new();
        for (i, n) in ATTRIBUTE_NAMES.iter().enumerate().filter(|(i, _)| e.info().has_attribute(*i as u8)) {
            a.set(n, vec![Nbt::Double(l.base(i as u8)), Nbt::Double(e.attr(i as u8))]);
        }
        c.set("attrs", a);
        c.set("effects", l.effects.iter().map(|x| Nbt::from(effect(x))).collect::<Vec<_>>());
        c.set("asleep", l.sleeping.is_some());
    }
    let owner = match &e.body {
        Body::Shot(s) => s.owner,
        Body::Tnt(t) => t.owner,
        Body::Bolt(b) => crate::entity::bolt::caller(b),
        _ => None,
    };
    owner.and_then(uuid).into_iter().for_each(|u| c.set("owner", u.save()));
    crate::snbt::describe(e, &mut c);
    if e.player().is_none() && WITH_THINGS.load(std::sync::atomic::Ordering::Relaxed) {
        gear(e, &mut c);
    }
    crate::entity::shot::describe(e, &mut c);
    crate::entity::bolt::describe(e, &mut c);
    crate::entity::whim::describe(e, w.env.game_time, &mut c);
    if let Some(m) = crate::entity::mob::of(e) {
        m.target.and_then(uuid).into_iter().for_each(|u| c.set("target", u.save()));
        c.set("Unaware", m.is(bit::UNAWARE));
    }
    match &e.body {
        Body::Item(i) => {
            c.set("Item", crate::told::nbt(&i.stack));
            c.set("PickupDelay", i.delay);
            c.set("Age", i.age);
        }
        Body::Xp(o) => {
            c.set("Value", o.value);
            c.set("Count", o.count);
            c.set("Age", o.age);
        }
        Body::Tnt(t) => {
            c.set("fuse", t.fuse);
            c.set("explosion_power", t.power);
            c.set("state", state_name(t.state));
        }
        Body::Falling(f) => {
            c.set("state", state_name(f.state));
        }
        _ => {}
    }
    if let Some(p) = e.player() {
        c.set("name", p.profile.name.as_str());
        c.set("op", p.operator);
        c.set("mode", p.mode.name());
        if let Some(m) = p.mode_before {
            c.set("mode_before", m.name());
        }
        c.set("ready", crate::combat::readiness(e));
        if let Some((d, at)) = p.died_at {
            c.set("died", Compound::new().with("world", d.name()).with("at", vec![at.x, at.y, at.z]));
        }
        c.set("flying", p.flying);
        c.set("mayfly", p.mode.may_fly() || p.let_fly);
        c.set("speeds", vec![Nbt::Float(p.speeds[0]), Nbt::Float(p.speeds[1])]);
        c.set("keys", p.keys as i32);
        c.set("paces", Nbt::IntArray(p.paces.to_vec()));
        c.set("seed", p.enchant_seed);
        c.set("won", p.seen_credits);
        c.set("xp_wait", p.xp_delay);
        p.camera.and_then(uuid).into_iter().for_each(|u| c.set("camera", u.save()));
        c.set("score", p.score);
        c.set("warned", Nbt::IntArray(vec![p.warnings.level, p.warnings.wait, p.warnings.since]));
        p.fishing.and_then(uuid).into_iter().for_each(|u| c.set("hook", u.save()));
        c.set("level", p.xp_level);
        c.set("exp", p.xp_progress);
        c.set("total", p.xp_total);
        c.set("food", p.food.level);
        c.set("saturation", p.food.saturation);
        c.set("exhaustion", p.food.exhaustion);
        c.set("slot", p.inv.selected as i32);
        c.set("ping", p.latency);
        if WITH_THINGS.load(std::sync::atomic::Ordering::Relaxed) {
            c.set("bag", crate::block_entity::saved_items(&p.inv.slots));
            c.set("box", crate::block_entity::saved_items(&p.ender));
        }
        c.set("language", p.settings.language.as_str());
        c.set("view", p.settings.view_distance);
        c.set("left", p.settings.left_handed);
        c.set("skin", p.settings.skin_parts as i32);
        let one = |(n, v, s): &(String, String, Option<String>)| {
            let mut o = Compound::new().with("name", n.as_str()).with("value", v.as_str());
            s.iter().for_each(|s| o.set("signature", s.as_str()));
            Nbt::from(o)
        };
        c.set("properties", p.profile.properties.iter().map(one).collect::<Vec<_>>());
        if let Some(h) = p.respawn {
            c.set("home", Compound::new().with("world", h.world.name()).with("at", vec![h.at.x, h.at.y, h.at.z]).with("yaw", h.yaw));
        }
        if let Some(m) = &p.menu {
            c.set("menu", m.shown_name());
            c.set("behind", m.behind(w).into_iter().map(Nbt::from).collect::<Vec<_>>());
            c.set("trade", m.chosen_trade());
            m.title.iter().for_each(|t| c.set("title", t.clone()));
            c.set("window", m.id as i32);
            data().entries("menu").get(m.kind as usize).into_iter().for_each(|n| c.set("kind_of_menu", &**n));
        }
    }
    c
}

/// Changes somebody or something. Names are those of Mojang's files, and those that `see_being` adds.
pub fn change_being(e: &mut Entity, w: &mut World, c: &Compound) {
    let health = e.living.as_ref().map(|l| l.health).filter(|h| *h > 0.0);
    if e.player().is_none() {
        let old = crate::save::entity::save(w, e);
        if let Some(mut all) = old {
            crate::entity::display::describe(e, &mut all);
            crate::snbt::merge(&mut all, c);
            if c.get("Tags").is_some() {
                e.tags.clear();
            }
            crate::snbt::apply(e, c);
            crate::entity::display::read(e, &all);
        }
    } else {
        if c.get("Tags").is_some() {
            e.tags.clear();
        }
        crate::snbt::apply(e, c);
    }
    if let Some(Nbt::Byte(0)) = c.get("CustomName") {
        e.name = None;
    }
    if let [x, y, z] = c.list("Motion") {
        e.vel = [x, y, z].map(|v| v.as_float().filter(|v| v.abs() <= 100.0).unwrap_or(0.0));
        (e.needs_sync, e.sync_vel) = (true, true);
    }
    if let Some(at) = crate::save::entity::place(c)
        && e.player().is_none()
    {
        (e.pos, e.sync_pos, e.fall) = (at, true, 0.0);
        if let [yaw, pitch] = c.list("Rotation") {
            (e.yaw, e.pitch) = (yaw.as_float().unwrap_or(0.0) as f32, pitch.as_float().unwrap_or(0.0) as f32);
            e.head = e.yaw;
        }
    }
    match c.get("kept") {
        Some(Nbt::Compound(k)) if k.0.is_empty() => e.kept = None,
        Some(Nbt::Compound(k)) => e.kept = Some(Box::new(k.clone())),
        _ => {}
    }
    let int = |k: &str| c.int(k).map(|n| n as i32);
    let num = |k: &str| c.float(k).filter(|n| n.is_finite()).map(|n| n as f32);
    crate::entity::shot::told(e, c);
    crate::entity::bolt::told(e, c);
    crate::entity::vehicle::told(e, Some(w), c);
    crate::entity::whim::told(e, w.env.game_time, c);
    if let Body::Tnt(t) = &mut e.body {
        int("fuse").into_iter().for_each(|v| t.fuse = v);
        num("explosion_power").into_iter().for_each(|v| t.power = v.clamp(0.0, 128.0));
    }
    if let Body::Xp(o) = &mut e.body {
        int("Value").into_iter().for_each(|v| o.value = v);
        int("Count").into_iter().for_each(|v| o.count = v.max(1));
    }
    let who = c.get("owner").and_then(crate::claims::read_uuid).and_then(|u| w.entities.by_uuid(u));
    match &mut e.body {
        Body::Shot(s) if who.is_some() => s.owner = who,
        Body::Tnt(t) if who.is_some() => t.owner = who,
        Body::Cloud(b) if who.is_some() => b.owner = who,
        _ => {}
    }
    if c.get("owner").is_some() {
        crate::entity::bolt::called_by(e, who);
    }
    if let Some(v) = int("invisible") {
        e.flags.invisible = v != 0;
    }
    if let Some(v) = int("apart") {
        e.flags.apart = v != 0;
    }
    if let Some(v) = int("gliding") {
        e.flags.gliding = v != 0;
    }
    if let Some(h) = num("Health") {
        let most = e.attr(vs_data::ids::attribute::MAX_HEALTH) as f32;
        if h <= 0.0 {
            // Only what lives can die.
            if let (Some(l), Some(old)) = (&mut e.living, health) {
                l.health = old;
            }
            e.hurt(w, crate::entity::Harm::plain(vs_data::ids::damage::GENERIC_KILL), f32::MAX);
        } else if let Some(l) = &mut e.living {
            l.health = h.min(most);
        }
    }
    if crate::entity::mob::of(e).is_some() {
        if let Some(on) = int("Unaware") {
            e.m().mark(bit::UNAWARE, on != 0);
        }
        if let Some(u) = c.get("target") {
            let who = crate::claims::read_uuid(u).and_then(|u| w.entities.by_uuid(u)).filter(|i| *i != e.id);
            crate::entity::ai::set_target(e, w, who);
        }
    }
    if let Some(l) = &mut e.living {
        num("lasthurt").into_iter().for_each(|v| l.last_hurt = v);
        num("absorption").into_iter().for_each(|v| l.absorption = v.max(0.0));
        int("nodamage").into_iter().for_each(|v| l.cooldown = v);
        if let Some(a) = c.compound("attrs") {
            for (k, v) in a.entries() {
                if let (Some(i), Some(v)) = (ATTRIBUTE_NAMES.iter().position(|n| *n == k), v.as_float()) {
                    l.set_base(&[(i as u8, v)]);
                }
            }
            l.stale = true;
        }
    }
    if c.get("attrs").is_some() {
        e.work_out_attributes();
    }
    for f in c.list("effects").iter().filter_map(Nbt::as_compound) {
        let Some(kind) = f.str("id").and_then(|n| data().entry("mob_effect", n.trim_start_matches("minecraft:"))) else { continue };
        let on = |k: &str, or: bool| f.int(k).map_or(or, |v| v != 0);
        crate::rare::because("plugin", || e.lose_effect(w, kind as u8));
        match f.int("duration") {
            Some(t) if t != 0 => {
                let new = crate::entity::living::Effect { kind: kind as u8, time: t as i32, level: f.int("amplifier").unwrap_or(0) as i32, ambient: on("ambient", false), visible: on("show_particles", true) };
                crate::rare::because("plugin", || e.add_effect_with(w, new));
            }
            _ => {}
        }
    }
    if let Some(p) = e.player_mut() {
        let mut told = false;
        for (k, i) in [("walk", 0), ("fly", 1)] {
            if let Some(v) = num(k) {
                (p.speeds[i], told) = (v, true);
            }
        }
        if let Some(v) = int("mayfly") {
            (p.let_fly, told) = (v != 0, true);
            p.flying &= p.let_fly || p.mode.may_fly();
        }
        if let Some(v) = int("flying") {
            (p.flying, told) = (v != 0 && (p.let_fly || p.mode.may_fly()), true);
        }
        int("level").into_iter().for_each(|v| p.xp_level = v.max(0));
        num("exp").into_iter().for_each(|v| p.xp_progress = v.clamp(0.0, 1.0));
        int("total").into_iter().for_each(|v| p.xp_total = v.max(0));
        int("food").into_iter().for_each(|v| p.food.level = v.clamp(0, 20));
        int("seed").into_iter().for_each(|v| p.enchant_seed = v);
        int("won").into_iter().for_each(|v| p.seen_credits = v != 0);
        int("xp_wait").into_iter().for_each(|v| p.xp_delay = v.max(0));
        int("score").into_iter().for_each(|v| p.score = v);
        if let Some(Nbt::IntArray(v)) = c.get("paces")
            && let [a, b, c] = v[..]
        {
            p.paces = [a, b, c].map(|n| n.max(1));
        }
        if let Some(Nbt::IntArray(v)) = c.get("warned")
            && let [level, wait, since] = v[..]
        {
            (p.warnings.level, p.warnings.wait, p.warnings.since) = (level.clamp(0, 4), wait.max(0), since.max(0));
        }
        num("saturation").into_iter().for_each(|v| p.food.saturation = v.max(0.0));
        num("exhaustion").into_iter().for_each(|v| p.food.exhaustion = v.max(0.0));
        if ["level", "exp", "total"].iter().any(|k| c.get(k).is_some()) {
            p.shown_xp = -1;
        }
        if let Some(n) = int("slot").filter(|n| (0..9).contains(n)) {
            p.inv.selected = n as usize;
            let mut o = Writer::packet(vs_data::ids::play_out::SET_HELD_SLOT);
            o.varint(n);
            p.send(&o);
        }
        if told {
            p.abilities();
        }
    }
    if let Some(m) = c.str("mode").and_then(|m| (0..4).filter_map(Mode::from_id).find(|k| k.name() == m))
        && e.player().is_some_and(|p| p.mode != m)
        && crate::player::may_mode(e, w, m.name())
    {
        e.set_mode(m);
        let info = crate::game::player_info(e.player().into_iter());
        w.shouts.push(crate::world::Shout { to: crate::world::To::All, packet: info });
    }
    if let Some(p) = e.player_mut() {
        for (k, on) in [("hide", true), ("unhide", false)] {
            if let Some(who) = c.get(k).and_then(crate::claims::read_uuid) {
                if on { p.hidden.insert(who) } else { p.hidden.remove(&who) };
            }
        }
    }
    if int("away") == Some(1) {
        w.dismount(e);
    }
    if int("gone") == Some(1) && e.player().is_none() {
        e.removed = true;
    }
}

// ---- blocks ----

/// Where a chest keeps its things. A double one has two halves, the left one first.
fn halves(w: &World, p: BlockPos) -> Vec<BlockPos> {
    let s = w.get(p);
    let part = |s: State| Some((s.block_info().value_name(Prop::Type, s.get(Prop::Type)?), s.get(Prop::Facing)?));
    let Some((kind, facing)) = part(s).filter(|k| k.0 != "single" && s.has_block_entity()) else { return vec![p] };
    let Some(way) = Dir::ALL.into_iter().find(|d| format!("{d:?}").to_lowercase() == s.block_info().value_name(Prop::Facing, facing)) else { return vec![p] };
    let other = Dir::ALL.into_iter().filter(|d| d.is_horizontal() && *d != way && *d != way.opposite()).map(|d| p.rel(d)).find(|o| {
        let t = w.get(*o);
        t.is(s.block()) && part(t).is_some_and(|(k, f)| f == facing && k != "single" && k != kind)
    });
    match other {
        // Mojang takes the right half first.
        Some(o) if kind == "right" => vec![p, o],
        Some(o) => vec![o, p],
        None => vec![p],
    }
}

pub fn see_block(w: &World, p: BlockPos) -> Option<Compound> {
    let ch = w.chunk(p)?;
    let s = w.get(p);
    let mut c = match ch.entities.get(&crate::chunk::Chunk::key(p)) {
        Some(b) => {
            let mut c = crate::save::chunk::save_block_entity(b, p);
            c.remove(crate::save::OWN);
            crate::blocks::words::describe(&b.data, &mut c);
            c
        }
        None => Compound::new(),
    };
    // The rest is asked for by slot.
    if !matches!(s.kind(), vs_data::ids::Kind::JukeboxBlock | vs_data::ids::Kind::CampfireBlock) {
        c.remove("Items");
    }
    c.set("state", state_name(s));
    c.set("biome", data().entries("worldgen/biome").get(w.biome(p) as usize).map_or("plains", |n| n.as_str()));
    let (x, z) = (p.x as usize & 15, p.z as usize & 15);
    c.set("sky", ch.light(crate::light::Layer::Sky, x, p.y, z) as i32);
    c.set("light", ch.light(crate::light::Layer::Block, x, p.y, z) as i32);
    c.set("power", w.has_signal(p));
    let boxes: Vec<Nbt> = s.collision().iter().map(|b| Nbt::from(format!("{b:?}"))).collect();
    c.set("boxes", boxes);
    Some(c)
}

pub fn block_items(w: &World, p: BlockPos) -> Option<Vec<Option<Item>>> {
    let mut all = Vec::new();
    for h in halves(w, p) {
        all.extend(w.block_data(h)?.items()?.slots.iter().map(item));
    }
    Some(all)
}

/// The place of a slot of a chest, which may be in its other half.
fn slot_at(w: &World, p: BlockPos, mut n: usize) -> Option<(BlockPos, usize)> {
    for h in halves(w, p) {
        let size = w.block_data(h)?.items()?.slots.len();
        if n < size {
            return Some((h, n));
        }
        n -= size;
    }
    None
}

pub fn set_block_item(w: &mut World, p: BlockPos, n: usize, s: Stack) -> bool {
    let Some((h, n)) = slot_at(w, p, n) else { return false };
    let Some(i) = w.block_entity(h).and_then(|b| b.data.items_mut()) else { return false };
    i.slots[n] = s;
    w.block_entity_changed(h);
    true
}

pub fn set_block(w: &mut World, p: BlockPos, name: &str, physics: bool) -> bool {
    let Some(s) = state_named(name) else { return false };
    let old = w.get(p);
    if old == s {
        return true;
    }
    // What was in it is gone, as in Paper.
    let flags = if physics { flag::ALL } else { flag::CLIENTS | flag::NO_SHAPES } | flag::NO_DROPS | flag::KEEP_CONTENTS;
    if old.block() != s.block() && old.has_block_entity() {
        w.remove_block_entity(p);
    }
    let done = w.set(p, s, flags);
    if done && physics {
        w.update_around(p, s.block());
    }
    done
}

pub fn change_block(w: &mut World, p: BlockPos, c: &Compound) -> bool {
    let s = w.get(p);
    if !s.has_block_entity() {
        return false;
    }
    let items: Option<Vec<Stack>> = w.block_data(p).and_then(|d| Some(d.items()?.slots.to_vec()));
    let mut all = w.block_entity(p).map(|b| crate::save::chunk::save_block_entity(b, p)).unwrap_or_default();
    crate::snbt::merge(&mut all, c);
    let mut new = crate::save::chunk::load_block_entity(s, &all);
    crate::blocks::words::told(&mut new, c);
    w.set_block_entity(p, s, new);
    if let (Some(old), Some(i)) = (items.filter(|_| c.int("own_items").is_none()), w.block_entity(p).and_then(|b| b.data.items_mut())) {
        i.slots.iter_mut().zip(old).for_each(|(a, b)| *a = b);
    }
    w.block_entity_changed(p);
    w.show_block_entity(p);
    if c.int("own_items").is_some() {
        crate::blocks::container::content_changed(w, p);
    }
    true
}

pub fn blocks(w: &World, a: &Area) -> Option<Blocks> {
    let size = [a.to_x as i64 - a.x as i64 + 1, a.to_z as i64 - a.z as i64 + 1, a.to_y as i64 - a.y as i64 + 1];
    if size.iter().any(|s| *s < 1) || size.iter().product::<i64>() > MOST_BLOCKS {
        return None;
    }
    let mut names: Vec<State> = Vec::new();
    let mut cells = Vec::with_capacity(size.iter().product::<i64>() as usize * 2);
    let mut last = (State::default(), 0u16);
    for y in a.y..=a.to_y {
        for z in a.z..=a.to_z {
            for x in a.x..=a.to_x {
                let p = BlockPos::new(x, y, z);
                w.chunk(p)?;
                let s = w.get(p);
                if names.is_empty() || s != last.0 {
                    let i = names.iter().position(|n| *n == s).unwrap_or_else(|| {
                        names.push(s);
                        names.len() - 1
                    });
                    last = (s, i as u16);
                }
                cells.extend(last.1.to_le_bytes());
            }
        }
    }
    Some(Blocks { names: names.into_iter().map(state_name).collect(), cells })
}

pub fn beings(w: &World, a: &Area, out: &mut Vec<Found>) {
    let mut one = |e: &Entity| {
        let at = Spot { world: w.env.dimension.name().into(), x: e.pos[0], y: e.pos[1], z: e.pos[2], yaw: e.yaw as f64, pitch: e.pitch as f64 };
        out.push(Found { being: crate::plugins::being(e), at });
        true
    };
    if a.to_x < a.x {
        w.entities.iter().filter(|e| !e.removed).for_each(|e| _ = one(e));
    } else {
        let b: Aabb = [a.x as f64, a.y as f64, a.z as f64, a.to_x as f64 + 1.0, a.to_y as f64 + 1.0, a.to_z as f64 + 1.0];
        w.entities.visit(&b, |e| one(e));
    }
}

// ---- worlds ----

pub fn see_world(w: &World) -> Compound {
    let e = &w.env;
    let mut c = Compound::new().with("time", e.game_time).with("day", e.day_time).with("rain", e.raining).with("thunder", e.thundering).with("hard", e.difficulty).with("seed", e.seed);
    c.set("spawn", vec![e.spawn.x, e.spawn.y, e.spawn.z]);
    c.set("dark", e.sky_darken());
    c.set("low", w.low());
    c.set("high", w.high());
    c.set("sea", e.dimension.sea_level());
    let b = e.border();
    let [x, z] = b.center();
    c.set("border", [x, z, b.size(), b.damage, b.safe, b.warn_blocks as f64, b.warn_time as f64].map(Nbt::Double).to_vec());
    let mut rules = Compound::new();
    let mut r = e.rules;
    for n in crate::syntax::FLAGS.iter().chain(crate::syntax::NUMBERS.iter().map(|n| &n.0)) {
        match r.named(n) {
            Some(Rule::Flag(v)) => rules.set(n, *v),
            Some(Rule::Number(v)) => rules.set(n, *v),
            None => {}
        }
    }
    c.set("rules", rules);
    c.set("chunks", w.chunks.keys().flat_map(|c| [c.x, c.z]).collect::<Vec<i32>>());
    c
}

/// The highest block that is not air, one below the first free height.
pub fn highest(w: &World, x: i32, z: i32) -> i32 {
    w.height(crate::chunk::Height::WorldSurface, BlockPos::new(x, 0, z)) - 1
}

// ---- what is worn ----

/// What somebody wears and holds, as Mojang writes it down.
pub fn gear(e: &Entity, c: &mut Compound) {
    let mut all = Compound::new();
    for (g, k) in WORN.iter().zip(["mainhand", "offhand", "feet", "legs", "chest", "head", "body", "saddle"]).filter(|(g, _)| !e.gear(**g).is_empty()) {
        all.set(k, crate::told::nbt(e.gear(*g)));
    }
    if !all.0.is_empty() {
        c.set("equipment", all);
    }
}

/// Everything about a mob in Mojang's words, for commands that look at it.
pub fn in_full(w: &World, e: &Entity) -> Option<Compound> {
    let mut c = crate::save::entity::save(w, e)?;
    crate::snbt::describe(e, &mut c);
    gear(e, &mut c);
    for k in ["NoGravity", "Silent", "Glowing", "Invisible", "CustomNameVisible", "NoAI", "TicksFrozen"] {
        if c.int(k) == Some(0) {
            c.remove(k);
        }
    }
    Some(c)
}

pub fn worn(e: &Entity) -> Vec<Option<Item>> {
    WORN.iter().map(|g| item(e.gear(*g))).collect()
}

pub fn wear(e: &mut Entity, n: usize, s: Stack) -> bool {
    match WORN.get(n).and_then(|g| e.gear_mut(*g)) {
        Some(g) => {
            *g = s;
            true
        }
        None => false,
    }
}

// ---- something new ----

/// Makes a creature or thing, and says which it is.
pub fn spawn(g: &mut Game, kind: &str, d: Dimension, at: [f64; 3], more: &Compound) -> Option<u128> {
    g.unite();
    let c = crate::pos::block_at(at).chunk();
    if g.home_of(d, c).is_none() {
        g.fetch(d, c);
    }
    spawn_in(if g.home_of(d, c).is_some() { g.home_of(d, c)? } else { g.part_of(d) }, kind, at, more)
}

/// The same, where only this part of the world can be reached.
pub fn spawn_in(w: &mut World, kind: &str, at: [f64; 3], more: &Compound) -> Option<u128> {
    let k = data().entity_id(kind.trim_start_matches("minecraft:"))?;
    let why = more.str("why").map_or("custom", crate::rare::origin);
    match crate::rare::because(why, || crate::entity::born::bring(w, k, at, more)) {
        Ok(id) => w.entities.get(id).filter(|e| e.kind == k && !e.removed).map(|e| e.uuid),
        Err(why) => {
            crate::note!("a plugin could not make a {kind}: {why}");
            None
        }
    }
}

pub fn chunk_of(x: i32, z: i32) -> ChunkPos {
    ChunkPos { x, z }
}

#[cfg(test)]
mod lists {
    #[test]
    fn nothing_is_missing() {
        crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
        let d = super::data();
        let empty: Vec<_> = super::LISTS.iter().filter(|n| d.entries(n).is_empty()).collect();
        assert!(empty.is_empty(), "{empty:?}");
    }
}
