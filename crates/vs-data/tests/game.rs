use std::path::Path;
use vs_data::ids::{BlockTag, Kind, Prop, block, item, val};
use vs_data::{AIR, Blocks, StateId, Support, default_state, game};

#[test]
fn tables_match_the_reports() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.3");
    let d = game::load(&root).unwrap();
    let blocks = Blocks::load(&root.join("datagen/generated/reports")).unwrap();
    for id in 0..d.states.len() as u16 {
        let s = vs_data::State(id);
        let b = s.block_info();
        let from = blocks.state(StateId(id));
        assert_eq!(format!("minecraft:{}", b.name), blocks.block(from.block).name);
        // Every single-property change must land on the state the report lists.
        for (p, v) in b.properties(s) {
            let name = Prop::NAMES[p as usize];
            let want = blocks.property(StateId(id), name).unwrap();
            assert_eq!(s.get(p), Some(v));
            assert_eq!(s.with(p, v), s);
            if v >= 32 || matches!(p, Prop::Facing | Prop::Axis | Prop::Level) {
                assert_eq!(game::value_name(p, v), want);
            }
        }
    }
    let stairs = default_state(block::OAK_STAIRS).with(Prop::Facing, val::EAST).with_bool(Prop::Waterlogged, true);
    let same = blocks.with(blocks.by_name("minecraft:oak_stairs").unwrap().default, "facing", "east").unwrap();
    assert_eq!(stairs.0, blocks.with(same, "waterlogged", "true").unwrap().0);
    assert!(stairs.has_fluid() && stairs.kind() == Kind::StairBlock && stairs.tag(BlockTag::Stairs));

    let stone = default_state(block::STONE);
    assert!(AIR.is_air() && stone.conductor() && stone.sturdy(1, Support::Full) && stone.info().hardness == 1.5);
    let pick = &d.items[item::IRON_PICKAXE as usize];
    assert_eq!((pick.mining_speed(block::STONE), pick.correct_for_drops(block::STONE)), (6.0, true));
    assert_eq!((pick.mining_speed(block::OAK_LOG), pick.max_damage, pick.attack_damage), (1.0, 250, 3.0));
    assert_eq!(d.items[item::TORCH as usize].wall_block, Some(block::WALL_TORCH));
}
