//! Chunks as Vanilla saves them.

use super::{OWN, Save};
use crate::block_entity::{BlockEntity, Data, Items, Sign, SignText, Work, read_items, read_state, saved_items, state_nbt, type_of};
use crate::blocks::container::new_data;
use crate::chunk::{Chunk, Height, Stage};
use crate::pos::{BlockPos, ChunkPos, MIN_Y};
use crate::schedule::{Tick, TickQueue};
use crate::section::{Biomes, Section};
use vs_data::{AIR, Dimension, data, default_state};
use vs_net::nbt::{Compound, Nbt};

/// Minecraft 26.4.1.
pub const VERSION: i32 = 5141;
/// From here on, chunks store a biome for every block. Before, there was one for every cell of four.
const FINE_BIOMES: i64 = 5116;

/// Packs numbers without letting one cross from one word to the next.
fn pack(v: impl ExactSizeIterator<Item = u64>, bits: usize) -> Vec<i64> {
    let per = 64 / bits;
    let mut out = vec![0i64; v.len().div_ceil(per)];
    for (i, n) in v.enumerate() {
        out[i / per] |= (n << (i % per * bits)) as i64;
    }
    out
}

fn unpack(d: &[i64], bits: usize, i: usize) -> usize {
    let per = 64 / bits;
    d.get(i / per).map_or(0, |w| (*w as u64 >> (i % per * bits) & ((1 << bits) - 1)) as usize)
}

fn bits_for(n: usize, least: usize) -> usize {
    ((usize::BITS - (n - 1).leading_zeros()) as usize).max(least)
}

/// Numbers every value in order of appearance.
fn number<T: Copy + PartialEq>(all: &[T]) -> (Vec<T>, Vec<u16>) {
    let mut palette: Vec<T> = Vec::new();
    let mut last = 0;
    let mut codes = Vec::with_capacity(all.len());
    for v in all {
        if palette.get(last) != Some(v) {
            last = palette.iter().position(|p| p == v).unwrap_or_else(|| {
                palette.push(*v);
                palette.len() - 1
            });
        }
        codes.push(last as u16);
    }
    (palette, codes)
}

fn container<T: Copy + PartialEq>(all: &[T], least: usize, name: impl Fn(T) -> Nbt) -> Compound {
    let (palette, codes) = number(all);
    let mut c = Compound::new().with("palette", palette.iter().map(|v| name(*v)).collect::<Vec<_>>());
    if palette.len() > 1 {
        c.set("data", pack(codes.iter().map(|c| *c as u64), bits_for(palette.len(), least)));
    }
    c
}

fn save_section(s: &Section, y: i32) -> Compound {
    let mut c = Compound::new().with("Y", y as i8);
    c.set("block_states", container(&s.states()[..], 4, |s| state_nbt(s).into()));
    let name = |b: u8| Nbt::from(crate::packs::full(&data().biomes[b as usize]).as_str());
    let biomes = match &s.biomes {
        Biomes::Single(b) => Compound::new().with("palette", vec![name(*b)]),
        b => container(&std::array::from_fn::<u8, 4096, _>(|i| b.at(i)), 1, name),
    };
    c.set("biomes", biomes);
    c
}

/// Reads the biomes of a section, as many as there are in `N`.
fn load_biomes<const N: usize>(c: &Compound) -> Option<[u8; N]> {
    let c = c.compound("biomes")?;
    let id = |n: &Nbt| {
        let name = n.as_str().unwrap_or_default().trim_start_matches("minecraft:");
        data().biomes.iter().position(|b| b == name).map_or(0, |i| i as u8)
    };
    let palette: Vec<u8> = c.list("palette").iter().map(id).collect();
    let first = *palette.first()?;
    let Some(d) = c.longs("data").filter(|_| palette.len() > 1) else { return Some([first; N]) };
    let bits = bits_for(palette.len(), 1);
    Some(std::array::from_fn(|i| palette.get(unpack(d, bits, i)).copied().unwrap_or(first)))
}

/// The biomes of a chunk in cells of four blocks, by height from the bottom of the world, then z, then x.
pub type Cells = Vec<u8>;

fn is_old(n: &Compound) -> bool {
    n.int("DataVersion").unwrap_or(0) < FINE_BIOMES
}

/// The biomes of a saved chunk as cells. `None` for one that has none yet.
pub fn cells(n: &Compound) -> Option<Cells> {
    let status = n.str("Status").or(n.str("status"))?.trim_start_matches("minecraft:");
    if ["empty", "structure_starts", "structure_references", "noise_biomes"].contains(&status) {
        return None;
    }
    let mut out = vec![0; crate::pos::SECTIONS * 64];
    for s in n.list("sections").iter().filter_map(Nbt::as_compound) {
        let y = s.int("Y").unwrap_or(-99) as i32 - (MIN_Y >> 4);
        let Some(to) = usize::try_from(y).ok().and_then(|y| out.get_mut(y * 64..y * 64 + 64)) else { continue };
        if is_old(n) {
            load_biomes::<64>(s).into_iter().for_each(|b| to.copy_from_slice(&b));
        } else if let Some(b) = load_biomes::<4096>(s) {
            to.iter_mut().enumerate().for_each(|(i, to)| *to = b[(i >> 4) << 10 | (i >> 2 & 3) << 6 | (i & 3) << 2]);
        }
    }
    Some(out)
}

/// Whether the chunk comes from a version with a biome for every cell of four blocks. It then needs `refine`.
pub fn needs_refining(n: &Compound) -> bool {
    is_old(n)
}

/// Gives every block its biome, from the cells of this chunk and the eight around it, row by row along x. It is the one
/// that the older versions worked out while playing.
pub fn refine(c: &mut Chunk, zoom: i64, nine: &[std::sync::Arc<Cells>]) {
    let (low, high) = (c.dimension.min_y() >> 2, (c.dimension.max_y() >> 2) - 1);
    let pos = c.pos;
    for (i, s) in c.sections.iter_mut().enumerate() {
        let cell = |[x, y, z]: [i32; 3]| {
            let y = (y.clamp(low, high) - (MIN_Y >> 2)) as usize;
            nine[(((z >> 2) - pos.z + 1) * 3 + (x >> 2) - pos.x + 1) as usize][y << 4 | (z as usize & 3) << 2 | x as usize & 3]
        };
        s.biomes = (&vs_gen::terrain::refine(zoom, [pos.x, (MIN_Y >> 4) + i as i32, pos.z], cell)).into();
    }
}

fn load_section(c: &Compound, old: bool) -> Section {
    let fine = if old { None } else { load_biomes::<4096>(c) };
    let biomes = fine.map_or(Biomes::Single(0), |b| Biomes::new(|i| b[i]));
    let Some(blocks) = c.compound("block_states") else { return Section::from_states(&[AIR; 4096], biomes) };
    let palette: Vec<_> = blocks.list("palette").iter().map(|n| n.as_compound().and_then(read_state).unwrap_or(AIR)).collect();
    let mut states = Box::new([palette.first().copied().unwrap_or(AIR); 4096]);
    if let Some(d) = blocks.longs("data")
        && palette.len() > 1
    {
        let bits = bits_for(palette.len(), 4);
        states.iter_mut().enumerate().for_each(|(i, s)| *s = palette.get(unpack(d, bits, i)).copied().unwrap_or(AIR));
    }
    Section::from_states(&states, biomes)
}

fn save_ticks(c: &Chunk, q: &TickQueue, now: i64, name: impl Fn(u16) -> String) -> Vec<Nbt> {
    let mut all: Vec<&Tick> = q.iter().collect();
    all.sort();
    all.iter()
        .map(|t| {
            let p = c.unkey(t.key);
            Compound::new()
                .with("i", name(t.what).as_str())
                .with("x", p.x)
                .with("y", p.y)
                .with("z", p.z)
                .with("t", (t.time - now) as i32)
                .with("p", t.priority as i32)
                .into()
        })
        .collect()
}

fn load_ticks(q: &mut TickQueue, list: &[Nbt], now: i64, id: impl Fn(&str) -> Option<u16>) {
    // The first ticks of a loaded chunk come before anything scheduled later on.
    for (i, c) in list.iter().filter_map(Nbt::as_compound).enumerate() {
        let num = |k: &str| c.int(k).unwrap_or(0) as i32;
        let Some(what) = c.str("i").and_then(&id) else { continue };
        let p = BlockPos::new(num("x"), num("y"), num("z"));
        if !(MIN_Y..crate::pos::MAX_Y).contains(&p.y) {
            continue;
        }
        q.add(Tick { time: now + num("t") as i64, priority: num("p") as i8, order: i as i64 - list.len() as i64, key: Chunk::key(p), what });
    }
}

const FLUIDS: [&str; 3] = ["empty", "water", "lava"];

/// Everything about a chunk except its entities. `now` is the game time.
pub fn save(c: &Chunk, now: i64) -> Compound {
    let mut heights = Compound::new();
    for (h, n) in Height::ALL.into_iter().zip(["WORLD_SURFACE", "OCEAN_FLOOR", "MOTION_BLOCKING", "MOTION_BLOCKING_NO_LEAVES"]) {
        heights.set(n, pack(c.heights[h as usize].iter().map(|v| (*v as i32 - c.dimension.min_y()) as u64), 9));
    }
    let mut keys: Vec<_> = c.entities.keys().copied().collect();
    // The ones that tick keep their order.
    keys.sort_by_key(|k| (c.entities[k].ticker, *k));
    let entities: Vec<Nbt> = keys.iter().map(|k| save_block_entity(&c.entities[k], c.unkey(*k)).into()).collect();
    if let Some(b) = &c.bare {
        for (n, h) in ["OCEAN_FLOOR_WG", "WORLD_SURFACE_WG"].into_iter().zip(b.iter()) {
            heights.set(n, pack(h.iter().map(|v| (*v as i32 - c.dimension.min_y()) as u64), 9));
        }
    }
    let mut marks: Vec<Vec<Nbt>> = vec![Vec::new(); c.own_sections().count()];
    let below = (c.dimension.min_y() - MIN_Y) as usize >> 4;
    for k in &c.marks {
        marks[(k >> 12) as usize - below].push(Nbt::Short((k & 15 | (k >> 8 & 15) << 4 | (k >> 4 & 15) << 8) as i16));
    }
    let marks: Vec<Nbt> = marks.into_iter().map(Nbt::List).collect();
    Compound::new()
        .with("DataVersion", VERSION)
        .with("xPos", c.pos.x)
        .with("yPos", c.dimension.min_y() >> 4)
        .with("zPos", c.pos.z)
        .with("LastUpdate", now)
        .with("InhabitedTime", c.inhabited)
        .with("status", match c.stage {
            Stage::Terrain => "minecraft:terrain",
            Stage::Decorated => "minecraft:features",
            Stage::Full => "minecraft:full",
        })
        .with("PostProcessing", marks)
        .with("sections", c.own_sections().map(|(y, s)| save_section(s, y).into()).collect::<Vec<Nbt>>())
        .with("block_entities", entities)
        .with("block_ticks", save_ticks(c, &c.block_ticks, now, |b| format!("minecraft:{}", data().blocks[b as usize].name.trim_start_matches("minecraft:"))))
        .with("fluid_ticks", save_ticks(c, &c.fluid_ticks, now, |f| format!("minecraft:{}", FLUIDS.get(f as usize).unwrap_or(&"empty"))))
        .with("Heightmaps", heights)
        .with("entities", c.born.clone())
}

/// Light is not stored; it follows from the blocks. Gives nothing for chunks without ground. Those of older versions
/// come without biomes, see `needs_refining`.
pub fn load(n: &Compound, dimension: Dimension, pos: ChunkPos, now: i64) -> Option<Chunk> {
    let mut c = Chunk::empty_in(dimension, pos, 0);
    let inside = dimension.min_y()..dimension.max_y();
    c.stage = match n.str("status").or(n.str("Status")).unwrap_or_default().trim_start_matches("minecraft:") {
        "terrain" | "noise" | "surface" | "carvers" => Stage::Terrain,
        "features" | "initialize_light" | "light" | "spawn" => Stage::Decorated,
        "full" => Stage::Full,
        _ => return None,
    };
    for s in n.list("sections").iter().filter_map(Nbt::as_compound) {
        let y = s.int("Y").unwrap_or(-99) as i32 - (MIN_Y >> 4);
        if let Some(to) = usize::try_from(y).ok().and_then(|y| c.sections.get_mut(y)) {
            *to = load_section(s, is_old(n));
        }
    }
    c.rebuild_heights();
    if c.stage < Stage::Full {
        c.keep_bare();
        let saved = |k: &str| n.compound("Heightmaps").and_then(|h| h.longs(k));
        if let (Some(b), Some(floor), Some(top)) = (&mut c.bare, saved("OCEAN_FLOOR_WG"), saved("WORLD_SURFACE_WG")) {
            for (to, from) in b.iter_mut().zip([floor, top]) {
                to.iter_mut().enumerate().for_each(|(i, v)| *v = (unpack(from, 9, i) as i32 + dimension.min_y()) as i16);
            }
        }
    }
    for (y, l) in n.list("PostProcessing").iter().enumerate().take(c.sections.len()) {
        let y = y + ((dimension.min_y() - MIN_Y) as usize >> 4);
        let Nbt::List(l) = l else { continue };
        for v in l.iter().filter_map(Nbt::as_int) {
            let v = v as u32;
            c.marks.push((y as u32) << 12 | (v >> 4 & 15) << 8 | (v >> 8 & 15) << 4 | v & 15);
        }
    }
    c.find_points();
    c.born = n.list("entities").to_vec();
    c.inhabited = n.int("InhabitedTime").unwrap_or(0);
    c.unsaved = false;
    let block = |s: &str| data().block_id(s);
    let fluid = |s: &str| FLUIDS.iter().position(|f| *f == s.trim_start_matches("minecraft:").trim_start_matches("flowing_")).map(|i| i as u16);
    load_ticks(&mut c.block_ticks, n.list("block_ticks"), now, block);
    load_ticks(&mut c.fluid_ticks, n.list("fluid_ticks"), now, fluid);
    let mut order = 0;
    for e in n.list("block_entities").iter().filter_map(Nbt::as_compound) {
        let at = |k: &str| e.int(k).unwrap_or(0) as i32;
        let p = BlockPos::new(at("x"), at("y"), at("z"));
        if crate::pos::PosExt::chunk(p) != pos || !inside.contains(&p.y) {
            continue;
        }
        let s = c.get(p.x as usize & 15, p.y, p.z as usize & 15);
        let data = load_block_entity(s, e);
        order += 1;
        // Only an order for now. The world hands out the real numbers.
        c.entities.insert(Chunk::key(p), BlockEntity { state: s, ticker: if crate::blocks::entity_ticks(&data) { order } else { 0 }, data });
    }
    Some(c)
}

// ---- block entities ----

pub fn save_block_entity(e: &BlockEntity, p: BlockPos) -> Compound {
    let id = type_of(e.state).map_or("unknown", |t| data().entries("block_entity_type")[t as usize].as_str());
    let mut c = Compound::new().with("id", format!("minecraft:{id}").as_str()).with("x", p.x).with("y", p.y).with("z", p.z);
    match &e.data {
        Data::Comparator(v) => c.set("OutputSignal", *v),
        Data::Moving(m) => {
            m.nbt().0.into_iter().for_each(|(k, v)| c.set(&k, v));
            c.set(OWN, Compound::new().with("progress", m.progress).with("ticked", m.last_ticked));
        }
        Data::Items(i) => save_items(&mut c, i),
        Data::Sign(s) => {
            c.set("front_text", s.sides[0].nbt());
            c.set("back_text", s.sides[1].nbt());
            c.set("is_waxed", s.waxed);
        }
        Data::Other(o) => o.0.iter().for_each(|(k, v)| c.set(k, v.clone())),
        Data::Beacon(b) => {
            b.nbt().0.into_iter().for_each(|(k, v)| c.set(&k, v));
            c.set(OWN, b.save());
        }
        Data::Hive(h) => c.set(OWN, h.save()),
        Data::Gateway(g) => g.nbt().0.into_iter().for_each(|(k, v)| c.set(&k, v)),
        Data::Heart(h) => c.set(OWN, h.save()),
        Data::Conduit(d) => c.set(OWN, d.save()),
        Data::Geyser(n) => c.set("countdown", *n),
        Data::Listener(l) => c.set(OWN, l.save()),
        Data::Spreader(s) => c.set(OWN, s.save()),
        Data::Spawner(s) => {
            s.nbt().0.into_iter().for_each(|(k, v)| c.set(&k, v));
            c.set(OWN, s.save());
        }
        Data::Trial(t) => t.save(&mut c),
        Data::Vault(v) => v.save(&mut c),
        Data::Brushed(b) => {
            b.nbt().0.into_iter().for_each(|(k, v)| c.set(&k, v));
            c.set(OWN, b.save());
            b.loot.iter().for_each(|l| save_loot(&mut c, l));
        }
        Data::Daylight | Data::Lid(_) | Data::Plain => {}
    }
    c
}

/// What a shop in a chest sells.
const SHOP: &str = "vanillacore:shop";
const KEPT: &str = "vanillacore:kept";

fn save_loot(c: &mut Compound, (table, seed): &(String, i64)) {
    c.set("LootTable", crate::packs::full(table).as_str());
    c.set("LootTableSeed", *seed);
}

fn save_items(c: &mut Compound, i: &Items) {
    match &i.loot {
        Some(l) => save_loot(c, l),
        None => c.set("Items", saved_items(&i.slots)),
    }
    if let Some(n) = &i.name {
        c.set("CustomName", n.clone());
    }
    if let Some(s) = &i.shop {
        c.set(SHOP, s.save());
    }
    if i.kept {
        c.set(KEPT, true);
    }
    match &i.work {
        Work::None => {}
        Work::Oven(o) => c.set(OWN, o.save()),
        Work::Brew(b) => c.set(OWN, b.save()),
        Work::Hopper { wait, ticked } => {
            c.set("TransferCooldown", *wait);
            c.set(OWN, Compound::new().with("ticked", *ticked));
        }
        Work::Campfire { done, total } => {
            c.set("CookingTimes", done.to_vec());
            c.set("CookingTotalTimes", total.to_vec());
        }
        Work::Crafter { off, flash } => {
            c.set("disabled_slots", (0..9).filter(|i| off >> i & 1 != 0).collect::<Vec<i32>>());
            c.set("crafting_ticks_remaining", *flash);
        }
        Work::Book { page } => c.set("Page", *page),
        Work::Pot { sides } => crate::block_entity::save_sides(c, sides),
        Work::Disc { since, length, slot } => {
            c.set(OWN, Compound::new().with("since", *since).with("length", *length));
            if let Some(n) = slot {
                c.set("playlist_position", *n);
            }
        }
    }
}

pub(crate) fn load_block_entity(s: vs_data::State, c: &Compound) -> Data {
    let own = Nbt::from(c.compound(OWN).cloned().unwrap_or_default());
    let own_int = |k: &str| own.as_compound().and_then(|c| c.int(k)).unwrap_or(0);
    let mut d = if s.kind() == vs_data::ids::Kind::MovingPistonBlock {
        Data::Moving(crate::block_entity::Moving {
            state: c.compound("blockState").and_then(read_state).unwrap_or(default_state(0)),
            dir: crate::pos::Dir::from_id(c.int("facing").unwrap_or(0).clamp(0, 5) as u8),
            extending: c.int("extending") == Some(1),
            source: c.int("source") == Some(1),
            progress: own.as_compound().and_then(|c| c.float("progress")).unwrap_or(0.0) as f32,
            old_progress: c.float("progress").unwrap_or(0.0) as f32,
            last_ticked: own_int("ticked"),
        })
    } else {
        new_data(s)
    };
    match &mut d {
        Data::Comparator(v) => *v = c.int("OutputSignal").unwrap_or(0) as i32,
        Data::Items(i) => {
            read_items(c.list("Items"), &mut i.slots);
            i.name = c.get("CustomName").cloned();
            if let Some(n) = c.get(SHOP) {
                i.shop.load(n);
                // Written by a version that took every chest for a shop.
                i.shop.take_if(|s| s.offers.is_empty());
            }
            i.kept = c.int(KEPT).unwrap_or(0) != 0;
            i.loot = c.str("LootTable").map(|t| (t.trim_start_matches("minecraft:").to_owned(), c.int("LootTableSeed").unwrap_or(0)));
            let num = |k: &str| c.int(k).unwrap_or(0) as i32;
            let ints = |k: &str, to: &mut [i32; 4]| {
                if let Some(Nbt::IntArray(v)) = c.get(k) {
                    to.iter_mut().zip(v).for_each(|(a, b)| *a = *b);
                }
            };
            match &mut i.work {
                Work::None => {}
                Work::Pot { sides } => *sides = crate::block_entity::read_sides(c),
                Work::Oven(o) => o.load(&own),
                Work::Brew(b) => {
                    b.load(&own);
                    // Its number may be one of another version.
                    b.ingredient = i.slots.get(3).map_or(0, |s| s.item);
                }
                Work::Hopper { wait, ticked } => (*wait, *ticked) = (c.int("TransferCooldown").unwrap_or(-1) as i32, own_int("ticked")),
                Work::Campfire { done, total } => {
                    ints("CookingTimes", done);
                    ints("CookingTotalTimes", total);
                }
                Work::Crafter { off, flash } => {
                    if let Some(Nbt::IntArray(v)) = c.get("disabled_slots") {
                        *off = v.iter().filter(|i| (0..9).contains(*i)).fold(0, |a, i| a | 1 << i);
                    }
                    *flash = num("crafting_ticks_remaining");
                }
                Work::Book { page } => *page = num("Page"),
                Work::Disc { since, length, slot } => {
                    (*since, *length) = (own_int("since"), own_int("length"));
                    *slot = c.int("playlist_position").map(|n| n as i32);
                }
            }
        }
        Data::Sign(s) => {
            let side = |k: &str| c.compound(k).map(SignText::read).unwrap_or_default();
            **s = Sign { sides: [side("front_text"), side("back_text")], waxed: c.int("is_waxed") == Some(1), editor: None };
        }
        Data::Other(o) => {
            **o = c.clone();
            ["id", "x", "y", "z"].iter().for_each(|k| _ = o.remove(k));
        }
        Data::Beacon(b) => b.load(&own),
        Data::Hive(h) => h.load(&own),
        Data::Gateway(g) => **g = crate::blocks::gateway::Gateway::read(c),
        Data::Heart(h) => h.load(&own),
        Data::Conduit(d) => d.load(&own),
        Data::Geyser(n) => *n = c.int("countdown").unwrap_or(-1) as i32,
        Data::Listener(l) => l.load(&own),
        Data::Spreader(s) => s.load(&own),
        Data::Spawner(s) => {
            s.load(&own);
            // By name, as numbers change with the version.
            let named = c.compound("SpawnData").and_then(|d| d.compound("entity")?.str("id"));
            s.kind = named.and_then(|n| data().entity_id(n.trim_start_matches("minecraft:")));
        }
        Data::Trial(t) => t.load(c),
        Data::Vault(v) => v.load(c),
        Data::Brushed(b) => {
            b.load(&own);
            b.loot = c.str("LootTable").map(|t| (t.trim_start_matches("minecraft:").to_owned(), c.int("LootTableSeed").unwrap_or(0)));
        }
        Data::Moving(_) | Data::Daylight | Data::Lid(_) | Data::Plain => {}
    }
    // Written by hand or by Mojang's game.
    if c.get(OWN).is_none() {
        crate::blocks::words::told(&mut d, c);
    }
    d
}
