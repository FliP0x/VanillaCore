//! What clients are told about each kind of mob has the numbers and types that Mojang's classes use.

use serde_json::Value;
use vs_net::Writer;
use vs_world::World;
use vs_world::entity::mob;
use vs_world::world::Env;

#[test]
fn synchronized_values() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../reference/26.4.1");
    vs_world::load(std::path::Path::new(root)).unwrap();
    let text = std::fs::read_to_string(format!("{root}/gamedata/mobs.json")).unwrap();
    let mobs: Value = serde_json::from_str(&text).unwrap();
    let mut w = World::new(Env::new(1), 1);
    let mut wrong = Vec::new();
    for (name, m) in mobs.as_object().unwrap() {
        let Some(kind) = vs_data::data().entity_id(name.trim_start_matches("minecraft:")).or_else(|| vs_data::data().entity_id(name)) else { continue };
        let bytes = |s: &str| -> Vec<u8> { (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect() };
        let want: Vec<Vec<u8>> = m["data"].as_array().into_iter().flatten().filter_map(|v| v["bytes"].as_str()).map(bytes).collect();
        if want.is_empty() || vs_data::data().entities[kind as usize].mob.is_none() {
            continue;
        }
        let e = mob::make(&mut w, kind, [0.0; 3], 0.0);
        let mut out = Vec::new();
        e.values(&mut out);
        for (i, v) in out {
            let mut o = Writer::new();
            v.write(&mut o);
            match want.iter().find(|b| b[0] == i) {
                None => wrong.push(format!("{name} {i}: not there")),
                Some(b) if b[1] != o.0[0] => wrong.push(format!("{name} {i}: type {} instead of {}", o.0[0], b[1])),
                Some(b) if b[1..] != o.0[..] => println!("{name} {i}: starts as {:02x?} instead of {:02x?}", &o.0[1..], &b[2..]),
                _ => {}
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
