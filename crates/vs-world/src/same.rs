//! Shows that the number of threads never changes what happens.

use crate::chunk::Chunk;
use crate::entity::{Body, Entity, item, mob};
use crate::item::Stack;
use crate::player::{Mode, Player, Profile, Settings};
use crate::pos::{BlockPos, ChunkPos};
use crate::world::{Env, World};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use vs_data::ids::{Prop, block, entity, item as items};
use vs_data::{Dimension, default_state};
use vs_math::random::{LegacyRandom, RandomSource};
use vs_sched::pool::Pool;

/// A field with crops, fire, water and trees, many items and mobs, and three players, on a night with rain.
fn field(helpers: usize, seed: i64) -> World {
    let mut env = Env { dimension: Dimension::Overworld, day_time: 18000, seed, spawn: BlockPos::new(5000, 64, 0), raining: true, thundering: true, rain: 1.0, thunder: 1.0, ..Env::default() };
    env.rules.random_tick_speed = 40;
    let mut w = World::new(env, seed);
    w.helpers = (helpers > 0).then(|| Arc::new(Pool::new(helpers, 1)));
    let mut dice = LegacyRandom::new(seed ^ 99);
    const R: i32 = 11;
    for x in -R..=R {
        for z in -R..=R {
            let c = ChunkPos::new(x, z);
            let mut c = Box::new(Chunk::flat(c, 0));
            c.active = true;
            w.add_chunk(c);
        }
    }
    let kinds = [block::WHEAT, block::SHORT_GRASS, block::OAK_SAPLING, block::WATER, block::FIRE, block::STONE, block::VINE, block::SUGAR_CANE, block::SNOW, block::CAULDRON, block::OAK_LEAVES, block::DIRT];
    for _ in 0..12_000 {
        let p = BlockPos::new(dice.next_int_bounded(R * 32) - R * 16, -60 - dice.next_int_bounded(2), dice.next_int_bounded(R * 32) - R * 16);
        let kind = kinds[dice.next_int_bounded(kinds.len() as i32) as usize];
        if kind == block::WHEAT {
            w.put(BlockPos::new(p.x, p.y - 1, p.z), default_state(block::FARMLAND).with(Prop::Moisture, 7));
        }
        w.put(p, default_state(kind));
    }
    w.update_light();
    for (i, at) in [[0.5, -60.0, 0.5], [70.5, -60.0, 20.5], [-90.5, -60.0, -60.5]].into_iter().enumerate() {
        let profile = Profile { uuid: i as u128 + 1, name: format!("P{i}"), properties: Vec::new(), operator: false };
        let mut e = Entity::new(&mut w, entity::PLAYER, at, Body::Player(Box::new(Player::new(profile, Settings::default()))));
        e.set_mode(Mode::Creative);
        e.p().sent = w.chunks.keys().copied().collect();
        e.p().view = Some((e.chunk(), 10));
        w.add_entity(e);
    }
    for i in 0..500 {
        let at = [dice.next_int_bounded(120) as f64 - 60.0, -58.0, dice.next_int_bounded(120) as f64 - 60.0];
        if i % 5 == 0 {
            mob::spawn(&mut w, [entity::COW, entity::VILLAGER, entity::ZOMBIE, entity::SKELETON][i / 5 % 4], at, mob::Why::Other);
        } else {
            let kind = [items::STONE, items::DIAMOND, items::BREAD][i % 3];
            let e = Entity::new(&mut w, entity::ITEM, at, Body::Item(item::Item::new(Stack::new(kind, 1 + i as i32 % 64), 10)));
            w.add_entity(e);
        }
    }
    w
}

/// Everything that can be told apart, as one number for each kind of thing.
fn fingerprint(w: &World, packets: u64) -> [u64; 4] {
    let mut h = rustc_hash::FxHasher::default();
    let mut all: Vec<_> = w.chunks.iter().collect();
    all.sort_by_key(|(p, _)| (p.x, p.z));
    for (_, c) in all {
        for y in -64..-40 {
            (0..256).for_each(|i| c.get(i & 15, y, i >> 4).0.hash(&mut h));
        }
        (c.inhabited, c.block_ticks.iter().count()).hash(&mut h);
    }
    let blocks = h.finish();
    let mut h = rustc_hash::FxHasher::default();
    for id in w.entities.ids() {
        let e = w.entities.get(id).unwrap();
        (id, e.kind, e.pos.map(f64::to_bits), e.vel.map(f64::to_bits), e.yaw.to_bits(), e.fire, e.ticks).hash(&mut h);
    }
    [blocks, h.finish(), w.rng.clone().next_long() as u64, packets]
}

fn load() {
    crate::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1")).unwrap();
}

/// Runs the same thing without skipping anything, then with different numbers of threads.
fn compare(ticks: usize, start: impl Fn(usize) -> World) -> World {
    load();
    let run = |helpers: usize, thorough: bool| {
        let mut w = start(helpers);
        w.thorough = thorough;
        let mut packets = 0u64;
        let mut seen = Vec::new();
        for t in 1..=ticks {
            w.env.game_time += 1;
            // Somebody digs, builds and pushes things around.
            let mut dice = LegacyRandom::new(t as i64);
            for _ in 0..6 {
                let p = BlockPos::new(dice.next_int_bounded(90) - 45, -61 + dice.next_int_bounded(2), dice.next_int_bounded(90) - 45);
                w.set_all(p, default_state([block::AIR, block::STONE, block::WATER, block::FIRE][dice.next_int_bounded(4) as usize]));
                let ids = w.entities.ids();
                if let Some(e) = w.entities.get_mut(ids[dice.next_int_bounded(ids.len() as i32) as usize]).filter(|e| e.player().is_none()) {
                    e.push([0.1, 0.2, -0.1]);
                }
            }
            w.tick();
            let mut h = rustc_hash::FxHasher::default();
            packets.hash(&mut h);
            for id in w.entities.players.clone() {
                let out = std::mem::take(&mut w.entities.player(id).unwrap().out);
                out.iter().for_each(|o| format!("{o:?}").hash(&mut h));
            }
            packets = h.finish();
            if t % 10 == 0 {
                seen.push(fingerprint(&w, packets));
            }
        }
        (w, seen)
    };
    let (w, alone) = run(0, true);
    for helpers in [0, 1, 3, 11] {
        for (i, (a, b)) in alone.iter().zip(&run(helpers, false).1).enumerate() {
            assert_eq!(a, b, "{helpers} helpers, after {} ticks: blocks, entities, dice, packets", i * 10 + 10);
        }
    }
    w
}

#[test]
fn threads_change_nothing() {
    load();
    let before = field(0, 4711).entities.ids().len();
    let w = compare(160, |helpers| field(helpers, 4711));
    let after = w.entities.ids().len();
    assert!(after > before + 20, "too few mobs came: {before} to {after}");
}

/// What grows into another chunk may have its turn there in the same tick.
#[test]
fn growth_crosses_borders() {
    let w = compare(40, |helpers| {
        let mut w = field(helpers, 5);
        w.env.rules.random_tick_speed = 48;
        w.env.rules.spawn_mobs = false;
        (w.env.day_time, w.env.raining, w.env.thundering, w.env.rain, w.env.thunder) = (6000, false, false, 0.0, 0.0);
        // Every other chunk is bare, so nothing can happen there before something comes over from next door.
        for (x, z) in (-176..192).flat_map(|x| (-176..192).map(move |z| (x, z))) {
            (-60..-58).for_each(|y| _ = w.put(BlockPos::new(x, y, z), default_state(block::AIR)));
            let bare = ((x >> 4) + (z >> 4)) & 1 == 0;
            w.put(BlockPos::new(x, -61, z), default_state(if bare { block::DIRT } else { block::GRASS_BLOCK }));
        }
        w.update_light();
        w
    });
    let bare = (-160..160).flat_map(|x| (-160..160).map(move |z| (x, z))).filter(|(x, z)| ((x >> 4) + (z >> 4)) & 1 == 0);
    let grass = bare.filter(|(x, z)| w.get(BlockPos::new(*x, -61, *z)).is(block::GRASS_BLOCK)).count();
    assert!(grass > 100, "only {grass} blocks of grass came over");
}

/// Items that lie still are not worked out any more, until something happens to them.
#[test]
fn still_items_wake_up() {
    let w = compare(200, |helpers| {
        let mut w = field(helpers, 77);
        w.env.rules.spawn_mobs = false;
        (w.env.rain, w.env.thunder, w.env.raining, w.env.thundering) = (0.0, 0.0, false, false);
        let mut dice = LegacyRandom::new(3);
        for i in 0..1500 {
            let at = [dice.next_float() as f64 * 90.0 - 45.0, -59.0, dice.next_float() as f64 * 90.0 - 45.0];
            let mut e = Entity::new(&mut w, entity::ITEM, at, Body::Item(item::Item::new(Stack::new(items::STONE + i % 40, 1), 10)));
            e.vel = [dice.next_float() as f64 * 0.2, 0.1, 0.0];
            // Some are about to disappear.
            if let (Body::Item(i), 0) = (&mut e.body, i % 50) {
                i.age = 5850;
            }
            w.add_entity(e);
        }
        w
    });
    let still = w.entities.iter().filter(|e| matches!(e.body, Body::Item(_)) && e.on_ground).count();
    assert!(still > 500, "only {still} items lie on the ground");
}
