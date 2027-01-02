//! Fills chests and compares them with those of Mojang's server.

use std::collections::BTreeMap;
use std::path::Path;
use vs_data::{data, default_state, ids::block};
use vs_world::block_entity::Data;
use vs_world::chunk::Chunk;
use vs_world::enchant;
use vs_world::pos::{BlockPos, ChunkPos};
use vs_world::world::{Env, World};

#[test]
fn chests() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1");
    let Ok(text) = std::fs::read_to_string(root.join("oracle/loot.txt")) else {
        eprintln!("no recording; skipped");
        return;
    };
    vs_world::load(&root).unwrap();
    let mut w = World::new(Env::new(1), 1);
    w.add_chunk(Box::new(Chunk::flat(ChunkPos::new(0, 0), 0)));
    let p = BlockPos::new(5, -60, 5);
    let mut wrong: BTreeMap<String, (usize, String, String)> = BTreeMap::new();
    let mut good = 0;
    for l in text.lines() {
        let mut words = l.splitn(3, ' ');
        let (table, seed) = (words.next().unwrap(), words.next().unwrap().parse().unwrap());
        w.set_all(p, vs_data::AIR);
        w.set_all(p, default_state(block::CHEST));
        if let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) {
            i.loot = Some((table.to_owned(), seed));
        }
        w.unpack(p, 0.0, None);
        let mut have = String::new();
        let Some(Data::Items(items)) = w.block_data(p) else { panic!("no chest") };
        for (i, s) in items.slots.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
            have += &format!(" {i}:{}*{}/{}", data().entries("item")[s.item as usize], s.count, s.damage());
            let mut all: Vec<String> = enchant::on(s).iter().map(|(e, n)| format!("{}={n}", data().entries("enchantment")[*e as usize])).collect();
            all.sort();
            all.iter().for_each(|e| have += &format!("+{e}"));
        }
        if have.trim() == words.next().unwrap_or_default().trim() {
            good += 1;
        } else {
            wrong.entry(table.to_owned()).or_insert((0, l.to_owned(), have)).0 += 1;
        }
    }
    for (t, (n, want, have)) in &wrong {
        println!("{t}: {n} wrong\n   {want}\n   {have}");
    }
    println!("{good} good chests");
    assert!(wrong.is_empty());
}
