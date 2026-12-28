use std::path::PathBuf;
use vs_data::*;

fn reports() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/26.3/datagen/generated/reports")
}

#[test]
fn blocks_match_the_26_3_report() {
    let b = Blocks::load(&reports()).unwrap();
    assert_eq!((b.len(), b.state_count()), (1286, 35723));
    assert_eq!(b.by_name("minecraft:air").unwrap().default, StateId(0));
    let button = b.state(StateId(12514));
    assert_eq!(b.block(button.block).name, "minecraft:acacia_button");
    assert_eq!(b.with(StateId(12514), "powered", "false"), Some(StateId(12515)));
    assert_eq!(b.property(StateId(12515), "powered"), Some("false"));
    assert_eq!(b.with(StateId(12514), "nonsense", "x"), None);
}

#[test]
fn registries_and_packets_load() {
    let r = Registries::load(&reports()).unwrap();
    assert_eq!(r.len_of("minecraft:item"), 1658);
    assert_eq!(r.len_of("minecraft:entity_type"), 161);
    assert_eq!(r.id("minecraft:block", "minecraft:air"), Some(0));
    let p = Packets::load(&reports()).unwrap();
    assert_eq!(p.id("configuration", "clientbound", "minecraft:disconnect"), Some(2));
    assert!(p.id("play", "serverbound", "minecraft:nope").is_none());
}
