//! Random ticks and bone meal: everything that grows, melts, rusts or spreads by itself.

use crate::rare::{self, Rare};
use crate::update::FluidBlock;
use super::connect::{self, side_prop};
use super::{dripstone, fluid, ice, plants};
use crate::feature::{self, cube, with_world_random};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::world::World;
use std::sync::LazyLock;
use vs_data::ids::{BiomeTag, BlockTag as T, Kind, Prop, block, entity, game_event as ev, sound, val};
use vs_data::{State, data, default_state};
use vs_math::random::RandomSource;

const CLIENTS: u32 = flag::CLIENTS;
/// Growth nobody but clients needs to know about.
const QUIET: u32 = 260;

/// The next stage of rust, by block. Zero for blocks that do not rust.
static RUSTS_TO: LazyLock<Vec<u16>> = LazyLock::new(|| {
    let next = |name: &str| {
        let (stage, rest) = ["exposed_", "weathered_", "oxidized_"]
            .iter()
            .enumerate()
            .find_map(|(i, p)| Some((i + 1, name.strip_prefix(p)?)))
            .unwrap_or((0, name));
        let rest = if rest == "copper_block" { "copper" } else { rest };
        data().block_id(&format!("{}{rest}", ["exposed_", "weathered_", "oxidized_"].get(stage)?))
    };
    data().blocks.iter().map(|b| if rusty(b.kind) { next(&b.name).unwrap_or(0) } else { 0 }).collect()
});

/// The stage before, if the block has rusted.
pub fn less_rusty(s: State) -> Option<u16> {
    RUSTS_TO.iter().position(|n| *n == s.block()).filter(|_| s.block() != 0).map(|b| b as u16)
}

pub fn rusty(k: Kind) -> bool {
    use Kind::*;
    matches!(
        k,
        WeatheringCopperBarsBlock
            | WeatheringCopperBulbBlock
            | WeatheringCopperChainBlock
            | WeatheringCopperChestBlock
            | WeatheringCopperDoorBlock
            | WeatheringCopperFullBlock
            | WeatheringCopperGolemStatueBlock
            | WeatheringCopperGrateBlock
            | WeatheringCopperSlabBlock
            | WeatheringCopperStairBlock
            | WeatheringCopperTrapDoorBlock
            | WeatheringLanternBlock
            | WeatheringLightningRodBlock
    )
}

fn air(w: &World, p: BlockPos) -> bool {
    w.get(p).is_air()
}

fn in_height(w: &World, p: BlockPos) -> bool {
    w.inside(p.y)
}

fn up(p: BlockPos) -> BlockPos {
    p.rel(Dir::Up)
}

fn down(p: BlockPos) -> BlockPos {
    p.rel(Dir::Down)
}

fn side(r: &mut impl RandomSource) -> Dir {
    Dir::HORIZONTAL[r.next_int_bounded(4) as usize]
}

/// Whether light from above is stopped at the top of the block.
fn covered(w: &World, s: State, p: BlockPos) -> bool {
    crate::light::stops_down(w.get(up(p)), s)
}

/// `BlockState.randomTick`.
pub fn random_tick(w: &mut World, s: State, p: BlockPos) {
    use Kind::*;
    match s.kind() {
        CropBlock | CarrotBlock | PotatoBlock => crop(w, s, p),
        BeetrootBlock | TorchflowerCropBlock if w.random(3) != 0 => crop(w, s, p),
        StemBlock => stem(w, s, p),
        PitcherCropBlock if s.val(Prop::Half) == val::LOWER && s.val(Prop::Age) < 4 => {
            let speed = crop_speed(w, s.block(), p);
            if w.random((25.0 / speed) as i32 + 1) == 0 {
                grow_pitcher(w, s, p);
            }
        }
        GrassBlock | MyceliumBlock => grass(w, s, p),
        NyliumBlock if covered(w, s, p) => _ = w.set_all(p, default_state(block::NETHERRACK)),
        LeavesBlock | TintedParticleLeavesBlock | UntintedParticleLeavesBlock | MangroveLeavesBlock
            if s.val(Prop::Distance) == 7 && !s.on(Prop::Persistent) =>
        {
            if w.wary == crate::plugins::Wary::No || w.agrees(p, s.fluid_block()) {
                w.drop_block(s, p);
                w.remove(p, false);
            }
        }
        SaplingBlock if w.raw_brightness(up(p), w.env.sky_darken()) >= 9 && w.random(7) == 0 => sapling(w, s, p),
        MangrovePropaguleBlock => {
            if s.on(Prop::Hanging) {
                if s.val(Prop::Age) < 4 {
                    w.set(p, s.cycle(Prop::Age), CLIENTS);
                }
            } else if w.random(7) == 0 {
                sapling(w, s, p);
            }
        }
        NetherPortalBlock => w.portal_spawn(p),
        SugarCaneBlock if air(w, up(p)) => {
            if (1..3).all(|n| w.get(p.rel_n(Dir::Down, n)).is(s.block())) {
                return;
            }
            let age = s.val(Prop::Age);
            if age == 15 {
                w.set_all(up(p), default_state(s.block()));
            }
            w.set(p, s.with(Prop::Age, (age + 1) & 15), QUIET);
        }
        CactusBlock => cactus(w, s, p),
        VineBlock => vines(w, s, p),
        BambooSaplingBlock if w.random(3) == 0 && air(w, up(p)) && w.raw_brightness(up(p), 0) >= 9 => sprout(w, p),
        BambooStalkBlock if s.val(Prop::Stage) == 0 => {
            if w.random(3) == 0 && air(w, up(p)) && w.raw_brightness(up(p), 0) >= 9 {
                let tall = stalk(w, p, Dir::Down) + 1;
                if tall < 16 {
                    bamboo(w, s, p, tall);
                }
            }
        }
        KelpBlock | TwistingVinesBlock | WeepingVinesBlock | CaveVinesBlock => {
            let v = plants::vine_of(s.block());
            let chance = if v.water { 0.14 } else { 0.1 };
            if s.val(Prop::Age) < 25 && w.rng.next_double() < chance {
                let next = p.rel(v.grows);
                if vine_enters(w, v.water, next) {
                    let new = s.cycle(Prop::Age);
                    let new = if v.head == block::CAVE_VINES { new.with_bool(Prop::Berries, w.rng.next_float() < 0.11) } else { new };
                    w.set_all(next, new);
                }
            }
        }
        CocoaBlock if w.random(5) == 0 && s.val(Prop::Age) < 2 => _ = w.set(p, s.cycle(Prop::Age), CLIENTS),
        NetherWartBlock if s.val(Prop::Age) < 3 && w.random(10) == 0 => _ = w.set(p, s.cycle(Prop::Age), CLIENTS),
        SweetBerryBushBlock if s.val(Prop::Age) < 3 && w.random(5) == 0 && w.raw_brightness(up(p), 0) >= 9 => {
            w.set(p, s.cycle(Prop::Age), CLIENTS);
            w.notice(ev::BLOCK_CHANGE, p);
        }
        MushroomBlock => mushroom(w, s, p),
        ChorusFlowerBlock => chorus(w, s, p),
        FarmlandBlock => farmland(w, s, p),
        IceBlock | FrostedIceBlock | BrittleIceBlock if w.block_light(p) > 11 - s.info().dampening as i32 => ice::melt(w, s, p),
        SnowLayerBlock if w.block_light(p) > 11 => {
            w.drop_block(s, p);
            w.remove(p, false);
            w.notice(ev::BLOCK_DESTROY, p);
        }
        RedStoneOreBlock if s.on(Prop::Lit) => _ = w.set_all(p, s.with_bool(Prop::Lit, false)),
        BuddingAmethystBlock => amethyst(w, p),
        PointedDripstoneBlock => {
            let r = w.rng.next_float();
            drip(w, s, p, r);
            spike(w, s, p, 7);
        }
        SulfurSpikeBlock => spike(w, s, p, 2),
        IcicleBlock => icicle(w, s, p),
        TurtleEggBlock => turtle_egg(w, s, p),
        EyeblossomBlock => eyeblossom(w, s, p, true),
        FlowerPotBlock => {
            let open = s.is(block::POTTED_OPEN_EYEBLOSSOM);
            if (open || s.is(block::POTTED_CLOSED_EYEBLOSSOM)) && open != w.env.eyeblossoms_open() {
                w.set_all(p, default_state(if open { block::POTTED_CLOSED_EYEBLOSSOM } else { block::POTTED_OPEN_EYEBLOSSOM }));
                blossom_sound(w, p, !open, true);
            }
        }
        DriedGhastBlock if (s.on(Prop::Waterlogged) || s.val(Prop::Hydration) > 0) && !w.is_scheduled(p, s.block()) => {
            w.schedule(p, s.block(), 5000);
        }
        LiquidBlock if s.is_lava() => fluid::lava_random_tick(w, p),
        WeatheringCopperChestBlock => {
            if s.val(Prop::Type) != val::RIGHT && super::container::viewers(w, p) == 0 {
                rust(w, s, p);
            }
        }
        WeatheringCopperDoorBlock => {
            if s.val(Prop::Half) == val::LOWER {
                rust(w, s, p);
            }
        }
        k if rusty(k) => rust(w, s, p),
        _ => {}
    }
}

// ---- crops ----

/// How fast a crop grows, from the ground around it and the crops next to it.
pub fn crop_speed(w: &World, b: u16, p: BlockPos) -> f32 {
    let mut speed = 1.0;
    let ground = down(p);
    for x in -1..=1 {
        for z in -1..=1 {
            let s = w.get(ground.add(x, 0, z));
            if s.tag(T::GrowsCrops) {
                let here = if s.get(Prop::Moisture).is_some_and(|m| m > 0) { 3.0 } else { 1.0 };
                speed += if x != 0 || z != 0 { here / 4.0 } else { here };
            }
        }
    }
    let same = |x: i32, z: i32| w.get(p.add(x, 0, z)).is(b);
    let along = same(-1, 0) || same(1, 0);
    let across = same(0, -1) || same(0, 1);
    if along && across || same(-1, -1) || same(1, -1) || same(1, 1) || same(-1, 1) { speed / 2.0 } else { speed }
}

fn crop(w: &mut World, s: State, p: BlockPos) {
    if w.raw_brightness(p, 0) < 9 {
        return;
    }
    let age = s.val(Prop::Age);
    if age < s.max(Prop::Age) {
        let speed = crop_speed(w, s.block(), p);
        if w.random((25.0 / speed) as i32 + 1) == 0 {
            let new = crop_at(s, age + 1);
            w.set(p, new, CLIENTS);
        }
    }
}

/// The crop at an age. A grown torchflower is another block.
fn crop_at(s: State, age: u8) -> State {
    if s.kind() == Kind::TorchflowerCropBlock && age >= 2 { default_state(block::TORCHFLOWER) } else { s.with(Prop::Age, age) }
}

fn crop_age(s: State) -> (u8, u8) {
    (s.val(Prop::Age), if s.kind() == Kind::TorchflowerCropBlock { 2 } else { s.max(Prop::Age) })
}

fn stem(w: &mut World, s: State, p: BlockPos) {
    if w.raw_brightness(p, 0) < 9 {
        return;
    }
    let speed = crop_speed(w, s.block(), p);
    if w.random((25.0 / speed) as i32 + 1) != 0 {
        return;
    }
    if s.val(Prop::Age) < 7 {
        w.set(p, s.cycle(Prop::Age), CLIENTS);
        return;
    }
    let d = side(&mut w.rng);
    let q = p.rel(d);
    let melon = s.is(block::MELON_STEM);
    let ground = w.get(down(q));
    if air(w, q) && ground.tag(if melon { T::SupportsMelonStemFruit } else { T::SupportsPumpkinStemFruit }) {
        w.set_all(q, default_state(if melon { block::MELON } else { block::PUMPKIN }));
        let held = if melon { block::ATTACHED_MELON_STEM } else { block::ATTACHED_PUMPKIN_STEM };
        w.set_all(p, default_state(held).with(Prop::Facing, d.id()));
    }
}

fn pitcher_fits(w: &World, s: State, p: BlockPos, age: u8) -> bool {
    let above = w.get(up(p));
    s.val(Prop::Age) < 4 && w.raw_brightness(p, 0) >= 8 && in_height(w, up(p)) && (age < 3 || above.is_air() || above.is(block::PITCHER_CROP))
}

fn grow_pitcher(w: &mut World, s: State, p: BlockPos) {
    let age = (s.val(Prop::Age) + 1).min(4);
    if pitcher_fits(w, s, p, age) {
        let new = s.with(Prop::Age, age);
        w.set(p, new, CLIENTS);
        if age >= 3 {
            w.set_all(up(p), new.with(Prop::Half, val::UPPER));
        }
    }
}

fn farmland(w: &mut World, s: State, p: BlockPos) {
    let wet = s.val(Prop::Moisture);
    let water = (0..=1).any(|y| (-4..=4).any(|x| (-4..=4).any(|z| w.get(p.add(x, y, z)).is_water())));
    if water || w.rains_at(up(p)) {
        if wet < 7 && w.rare_ok(None, Rare::Moisture, |w, _| rare::becomes(w, p, s.with(Prop::Moisture, 7))) {
            w.set(p, s.with(Prop::Moisture, 7), CLIENTS);
        }
    } else if wet > 0 {
        if w.rare_ok(None, Rare::Moisture, |w, _| rare::becomes(w, p, s.with(Prop::Moisture, wet - 1))) {
            w.set(p, s.with(Prop::Moisture, wet - 1), CLIENTS);
        }
    } else if !w.get(up(p)).tag(T::MaintainsFarmland) {
        w.to_dirt(s, p);
    }
}

// ---- grass, trees and mushrooms ----

fn grass_lives(w: &World, s: State, p: BlockPos) -> bool {
    let above = w.get(up(p));
    if above.is(block::SNOW) && above.val(Prop::Layers) == 1 {
        return true;
    }
    above.info().fluid_amount != 8 && !covered(w, s, p)
}

fn grass(w: &mut World, s: State, p: BlockPos) {
    let dirt = default_state(block::DIRT);
    if !grass_lives(w, s, p) {
        w.set_all(p, dirt);
        return;
    }
    if w.raw_brightness(up(p), w.env.sky_darken()) < 9 {
        return;
    }
    let new = default_state(s.block());
    for _ in 0..4 {
        let (x, y, z) = (w.random(3) - 1, w.random(5) - 3, w.random(3) - 1);
        let q = p.add(x, y, z);
        if w.get(q).is(block::DIRT) && grass_lives(w, new, q) && !w.get(up(q)).is_water() {
            let snowy = w.get(up(q)).tag(T::Snow);
            w.set_all(q, new.with_bool(Prop::Snowy, snowy));
        }
    }
}

fn sapling(w: &mut World, s: State, p: BlockPos) {
    if s.val(Prop::Stage) == 0 {
        w.set(p, s.with(Prop::Stage, 1), QUIET);
    } else {
        feature::grow_tree(w, s, p);
    }
}

/// At most four more of the block in a flat box.
fn uncrowded(w: &World, p: BlockPos, b: u16) -> bool {
    cube(p, 4, 1).filter(|q| w.get(*q).is(b)).nth(4).is_none()
}

fn mushroom(w: &mut World, s: State, mut p: BlockPos) {
    if w.random(25) != 0 || !uncrowded(w, p, s.block()) {
        return;
    }
    let next = |w: &mut World, p: BlockPos| {
        let x = w.random(3) - 1;
        let y = w.random(2) - w.random(2);
        p.add(x, y, w.random(3) - 1)
    };
    let fits = |w: &World, q: BlockPos| {
        air(w, q) && (w.get(q.rel(Dir::Down)).tag(T::OverridesMushroomLightRequirement) || w.raw_brightness(q, 0) < 13 && w.can_survive(s, q))
    };
    let mut q = next(w, p);
    for _ in 0..4 {
        if fits(w, q) {
            p = q;
        }
        q = next(w, p);
    }
    if fits(w, q) {
        w.set(q, s, CLIENTS);
    }
}

// ---- tall plants ----

fn cactus(w: &mut World, s: State, p: BlockPos) {
    if !air(w, up(p)) {
        return;
    }
    let age = s.val(Prop::Age);
    let mut tall = 1;
    while w.get(p.rel_n(Dir::Down, tall)).is(s.block()) {
        tall += 1;
        if tall == 3 && age == 15 {
            return;
        }
    }
    if age == 8 && w.can_survive(default_state(s.block()), up(p)) {
        if w.rng.next_double() <= if tall >= 3 { 0.25 } else { 0.1 } {
            w.set_all(up(p), default_state(block::CACTUS_FLOWER));
        }
    } else if age == 15 && tall < 3 {
        w.set_all(up(p), default_state(s.block()));
        let low = s.with(Prop::Age, 0);
        w.set(p, low, QUIET);
        w.update_known(up(p), low, s.block(), false);
    }
    if age < 15 {
        w.set(p, s.with(Prop::Age, age + 1), QUIET);
    }
}

fn sprout(w: &mut World, p: BlockPos) {
    w.set_all(up(p), default_state(block::BAMBOO).with(Prop::Leaves, val::SMALL));
}

/// How many stalks follow in a direction, up to 16.
fn stalk(w: &World, p: BlockPos, d: Dir) -> i32 {
    (0..16).take_while(|n| w.get(p.rel_n(d, n + 1)).is(block::BAMBOO)).count() as i32
}

fn bamboo(w: &mut World, s: State, p: BlockPos, tall: i32) {
    let (b1, b2) = (w.get(down(p)), w.get(p.rel_n(Dir::Down, 2)));
    let stalk = |s: State| s.is(block::BAMBOO);
    let mut leaves = val::NONE;
    if tall >= 1 {
        if !stalk(b1) || b1.val(Prop::Leaves) == val::NONE {
            leaves = val::SMALL;
        } else {
            leaves = val::LARGE;
            if stalk(b2) {
                w.set_all(down(p), b1.with(Prop::Leaves, val::SMALL));
                w.set_all(p.rel_n(Dir::Down, 2), b2.with(Prop::Leaves, val::NONE));
            }
        }
    }
    let age = (s.val(Prop::Age) == 1 || stalk(b2)) as u8;
    let stage = (tall >= 11 && w.rng.next_float() < 0.25 || tall == 15) as u8;
    let new = default_state(block::BAMBOO).with(Prop::Age, age).with(Prop::Leaves, leaves).with(Prop::Stage, stage);
    w.set_all(up(p), new);
}

fn vine_enters(w: &World, water: bool, p: BlockPos) -> bool {
    let s = w.get(p);
    if water { s.is(block::WATER) } else { s.is_air() }
}

fn chorus(w: &mut World, s: State, p: BlockPos) {
    let age = s.val(Prop::Age);
    let above = up(p);
    if age >= 5 || !air(w, above) || above.y >= w.high() {
        return;
    }
    let ground = |w: &World, q: BlockPos| w.get(q).tag(T::SupportsChorusFlower);
    let plant = |w: &World, q: BlockPos| w.get(q).is(block::CHORUS_PLANT);
    let below = down(p);
    let (mut rises, mut rooted) = (false, false);
    if ground(w, below) || air(w, below) {
        rises = true;
    } else if plant(w, below) {
        let mut tall = 1;
        for _ in 0..4 {
            let q = p.rel_n(Dir::Down, tall + 1);
            if !plant(w, q) {
                rooted = ground(w, q);
                break;
            }
            tall += 1;
        }
        rises = tall < 2 || tall <= w.random(if rooted { 5 } else { 4 });
    }
    let lonely = |w: &World, q: BlockPos, but: Option<Dir>| Dir::HORIZONTAL.iter().all(|d| Some(*d) == but || air(w, q.rel(*d)));
    let flower = |w: &mut World, q: BlockPos, age: u8| {
        w.set(q, s.with(Prop::Age, age), CLIENTS);
        w.level_event(None, if age == 5 { 1034 } else { 1033 }, q, 0);
    };
    let to_plant = |w: &mut World| {
        let new = connect::chorus(w, default_state(block::CHORUS_PLANT), p);
        w.set(p, new, CLIENTS);
    };
    if rises && lonely(w, above, None) && air(w, up(above)) {
        to_plant(w);
        w.set(above, s.with(Prop::Age, age), CLIENTS);
        w.level_event(None, 1033, above, 0);
    } else if age < 4 {
        let tries = w.random(4) + rooted as i32;
        let mut any = false;
        for _ in 0..tries {
            let d = side(&mut w.rng);
            let q = p.rel(d);
            if air(w, q) && air(w, down(q)) && lonely(w, q, Some(d.opposite())) {
                w.set(q, s.with(Prop::Age, age + 1), CLIENTS);
                w.level_event(None, 1033, q, 0);
                any = true;
            }
        }
        if any { to_plant(w) } else { flower(w, p, 5) }
    } else {
        flower(w, p, 5);
    }
}

fn vines(w: &mut World, s: State, p: BlockPos) {
    if !w.env.rules.spread_vines || w.random(4) != 0 {
        return;
    }
    let d = Dir::ALL[w.random(6) as usize];
    let holds = |w: &World, q: BlockPos, d: Dir| connect::face_holds(w, w.get(q), q, d);
    let one = |d: Dir| default_state(block::VINE).with_bool(side_prop(d), true);
    if d.is_horizontal() && !s.on(side_prop(d)) {
        if !uncrowded(w, p, block::VINE) {
            return;
        }
        let q = p.rel(d);
        if !air(w, q) {
            if holds(w, q, d) {
                w.set(p, s.with_bool(side_prop(d), true), CLIENTS);
            }
            return;
        }
        let (cw, ccw) = (d.clockwise(), d.counter_clockwise());
        let (has_cw, has_ccw) = (s.on(side_prop(cw)), s.on(side_prop(ccw)));
        let (qcw, qccw, back) = (q.rel(cw), q.rel(ccw), d.opposite());
        if has_cw && holds(w, qcw, cw) {
            w.set(q, one(cw), CLIENTS);
        } else if has_ccw && holds(w, qccw, ccw) {
            w.set(q, one(ccw), CLIENTS);
        } else if has_cw && air(w, qcw) && holds(w, p.rel(cw), back) {
            w.set(qcw, one(back), CLIENTS);
        } else if has_ccw && air(w, qccw) && holds(w, p.rel(ccw), back) {
            w.set(qccw, one(back), CLIENTS);
        } else if (w.rng.next_float() as f64) < 0.05 && holds(w, up(q), Dir::Up) {
            w.set(q, one(Dir::Up), CLIENTS);
        }
        return;
    }
    let sides = |s: State| Dir::HORIZONTAL.iter().any(|d| s.on(side_prop(*d)));
    if d == Dir::Up && p.y < w.high() - 1 {
        if connect::vine_holds(w, p, d) {
            w.set(p, s.with_bool(Prop::Up, true), CLIENTS);
            return;
        }
        if air(w, up(p)) {
            if !uncrowded(w, p, block::VINE) {
                return;
            }
            let mut new = s;
            for d in Dir::HORIZONTAL {
                if w.rng.next_bool() || !holds(w, up(p).rel(d), d) {
                    new = new.with_bool(side_prop(d), false);
                }
            }
            if sides(new) {
                w.set(up(p), new, CLIENTS);
            }
            return;
        }
    }
    if p.y > w.low() {
        let below = w.get(down(p));
        if below.is_air() || below.is(block::VINE) {
            let before = if below.is_air() { default_state(block::VINE) } else { below };
            let mut new = before;
            for d in Dir::HORIZONTAL {
                if w.rng.next_bool() && s.on(side_prop(d)) {
                    new = new.with_bool(side_prop(d), true);
                }
            }
            if new != before && sides(new) {
                w.set(down(p), new, CLIENTS);
            }
        }
    }
}

// ---- stone, copper and ice ----

fn rust(w: &mut World, s: State, p: BlockPos) {
    let next = RUSTS_TO[s.block() as usize];
    if next == 0 || w.rng.next_float() >= 0.056_888_89 {
        return;
    }
    let (mine, _) = connect::copper_stage(s.block());
    let (mut same, mut older) = (0, 0);
    for x in -4i32..=4 {
        for y in -(4 - x.abs())..=4 - x.abs() {
            let far = 4 - x.abs() - y.abs();
            for z in -far..=far {
                let n = w.get(p.add(x, y, z));
                if (x, y, z) == (0, 0, 0) || !rusty(n.kind()) {
                    continue;
                }
                let (stage, _) = connect::copper_stage(n.block());
                if stage < mine {
                    return;
                }
                if stage > mine { older += 1 } else { same += 1 }
            }
        }
    }
    let part = (older + 1) as f32 / (older + same + 1) as f32;
    let chance = part * part * if mine == 0 { 0.75 } else { 1.0 };
    if w.rng.next_float() < chance {
        w.set_all(p, default_state(next).copy_from(s));
    }
}

fn amethyst(w: &mut World, p: BlockPos) {
    if w.random(5) != 0 {
        return;
    }
    let d = Dir::ALL[w.random(6) as usize];
    let q = p.rel(d);
    let s = w.get(q);
    let next = if s.is_air() || s.is(block::WATER) && s.is_full_water() {
        block::SMALL_AMETHYST_BUD
    } else if s.get(Prop::Facing) != Some(d.id()) {
        return;
    } else {
        match s.block() {
            block::SMALL_AMETHYST_BUD => block::MEDIUM_AMETHYST_BUD,
            block::MEDIUM_AMETHYST_BUD => block::LARGE_AMETHYST_BUD,
            block::LARGE_AMETHYST_BUD => block::AMETHYST_CLUSTER,
            _ => return,
        }
    };
    w.set_all(q, default_state(next).with(Prop::Facing, d.id()).with_bool(Prop::Waterlogged, s.is_water()));
}

/// The highest block of a hanging spike.
fn spike_root(w: &World, s: State, p: BlockPos) -> bool {
    dripstone::points(s, Dir::Down) && !w.get(up(p)).is(s.block())
}

fn tip(s: State, d: Dir, b: u16) -> bool {
    s.is(b) && dripstone::points(s, d) && s.val(Prop::Thickness) == val::TIP
}

/// The lower end of the spike that starts at `p`, looking at most `reach - 1` blocks further.
fn spike_tip(w: &World, s: State, p: BlockPos, reach: i32) -> Option<BlockPos> {
    if s.val(Prop::Thickness) == val::TIP {
        return Some(p);
    }
    let d = dripstone::tip(s);
    for n in 1..reach {
        let q = p.rel_n(d, n);
        let t = w.get(q);
        if t.tag(T::Speleothems) && t.val(Prop::Thickness) == val::TIP {
            return Some(q);
        }
        if !t.is(s.block()) || dripstone::tip(t) != d {
            return None;
        }
    }
    None
}

fn spike(w: &mut World, s: State, p: BlockPos, longest: i32) {
    if w.rng.next_float() >= 0.011_377_778 || !spike_root(w, s, p) {
        return;
    }
    let b = s.block();
    let (dripstone, icicle) = (b == block::POINTED_DRIPSTONE, b == block::ICICLE);
    let grows_on = if dripstone { block::DRIPSTONE_BLOCK } else { s.block_info().other("blockToGrowOn").unwrap_or(0) };
    if !w.get(up(p)).is(grows_on) || dripstone && !w.get(p.rel_n(Dir::Up, 2)).is_water_source() || icicle && thaws(w, p) {
        return;
    }
    let Some(end) = spike_tip(w, s, p, longest) else { return };
    let t = w.get(end);
    if !tip(t, Dir::Down, b) || t.on(Prop::Waterlogged) || !tip_grows(w, t, end) {
        return;
    }
    // Icicles only grow downwards, though Mojang draws a number for the direction anyway.
    if w.random(if icicle { 1 } else { 2 }) == 1 || icicle {
        extend(w, b, end, Dir::Down);
        return;
    }
    let mut q = end;
    for _ in 0..10 {
        q = down(q);
        let n = w.get(q);
        if n.has_fluid() {
            return;
        }
        if tip(n, Dir::Up, b) && tip_grows(w, n, q) {
            return extend(w, b, q, Dir::Up);
        }
        if dripstone::fits(w, q, b, Dir::Up) && !w.get(down(q)).is_water() {
            return extend(w, b, down(q), Dir::Up);
        }
        if dripstone && !drips_through(n) {
            return;
        }
    }
}

/// Whether it is too warm for an icicle.
fn thaws(w: &World, p: BlockPos) -> bool {
    w.env.is_hot() || w.block_light(p) > 4 || (1..3).any(|n| w.get(p.rel_n(Dir::Down, n)).tag(T::MeltsIcicleAbove))
}

fn icicle(w: &mut World, s: State, p: BlockPos) {
    if dripstone::starts(w, s, p) || !thaws(w, p) {
        return spike(w, s, p, 4);
    }
    let ends = matches!(s.val(Prop::Thickness), val::TIP | val::TIP_MERGE);
    if dripstone::tip(s) == Dir::Down && (!ends || air(w, down(p))) {
        dripstone::fall(w, p);
    } else {
        w.destroy(p, true);
    }
}

fn tip_grows(w: &World, t: State, p: BlockPos) -> bool {
    let d = dripstone::tip(t);
    let n = w.get(p.rel(d));
    !n.has_fluid() && (n.is_air() || tip(n, d.opposite(), t.block()))
}

fn extend(w: &mut World, b: u16, from: BlockPos, d: Dir) {
    let q = from.rel(d);
    let n = w.get(q);
    let put = |w: &mut World, q: BlockPos, d: Dir, thick: u8| {
        let wet = w.get(q).is_water_source();
        w.set_all(q, default_state(b).with(Prop::VerticalDirection, d.id()).with(Prop::Thickness, thick).with_bool(Prop::Waterlogged, wet));
    };
    if b != block::ICICLE && tip(n, d.opposite(), b) {
        let (hanging, standing) = if dripstone::tip(n) == Dir::Up { (up(q), q) } else { (q, down(q)) };
        put(w, hanging, Dir::Down, val::TIP_MERGE);
        put(w, standing, Dir::Up, val::TIP_MERGE);
    } else if n.is_air() || n.is(block::WATER) {
        put(w, q, d, val::TIP);
    }
}

/// Drops fall through the block's middle.
fn drips_through(s: State) -> bool {
    s.is_air()
        || !s.solid_render()
            && !s.has_fluid()
            && !s.collision().iter().any(|b| b[0] < 0.625 && b[3] > 0.375 && b[2] < 0.625 && b[5] > 0.375)
}

/// Water or lava above dripstone fills cauldrons and dries mud.
fn drip(w: &mut World, s: State, p: BlockPos, r: f32) {
    const WATER: f32 = 0.175_781_25;
    const LAVA: f32 = 0.058_593_75;
    if r > WATER || !spike_root(w, s, p) {
        return;
    }
    // The root block of the spike is one step up, the fluid above that.
    let source = p.rel_n(Dir::Up, 2);
    let above = w.get(source);
    let mud = above.is(block::MUD) && !w.env.is_hot();
    let lava = above.is_lava();
    let flows = mud || above.is_water_source() || lava && above.is_source();
    if !flows || r >= if lava { LAVA } else { WATER } {
        return;
    }
    let Some(end) = spike_tip(w, s, p, 11) else { return };
    if mud {
        let clay = default_state(block::CLAY);
        w.set_all(source, clay);
        w.push_entities_up(source, above, clay);
        w.level_event(None, 1504, end, 0);
        return;
    }
    for n in 1..11 {
        let q = end.rel_n(Dir::Down, n);
        let c = w.get(q);
        let takes = match c.kind() {
            Kind::CauldronBlock => true,
            Kind::LayeredCauldronBlock => !lava && c.is(block::WATER_CAULDRON) && c.val(Prop::Level) < 3,
            _ => false,
        };
        if takes {
            w.level_event(None, 1504, end, 0);
            w.schedule(q, c.block(), 50 + n);
            return;
        }
        if !drips_through(c) {
            return;
        }
    }
}

/// The scheduled tick of a cauldron under a dripping spike.
pub fn drop_lands(w: &mut World, s: State, p: BlockPos) {
    // Upwards to the tip, then to the fluid.
    let Some(end) = (1..11).map(|n| p.rel_n(Dir::Up, n)).find_map(|q| {
        let t = w.get(q);
        if t.tag(T::Speleothems) { Some(tip(t, Dir::Down, t.block()).then_some(q)) } else { (!drips_through(t)).then_some(None) }
    }) else {
        return;
    };
    let Some(end) = end else { return };
    let b = w.get(end).block();
    let Some(root) = (1..11).map(|n| end.rel_n(Dir::Up, n)).find(|q| !w.get(*q).is(b)) else { return };
    let source = w.get(up(root));
    let water = source.is(block::MUD) && !w.env.is_hot() || source.is_water_source();
    if water {
        match s.kind() {
            Kind::CauldronBlock => _ = w.set_all(p, default_state(block::WATER_CAULDRON)),
            Kind::LayeredCauldronBlock if s.val(Prop::Level) < 3 && s.is(block::WATER_CAULDRON) => _ = w.set_all(p, s.cycle(Prop::Level)),
            _ => return,
        }
        w.level_event(None, 1047, p, 0);
        w.notice(ev::BLOCK_CHANGE, p);
    } else if source.is_lava() && source.is_source() && s.kind() == Kind::CauldronBlock {
        w.set_all(p, default_state(block::LAVA_CAULDRON));
        w.level_event(None, 1046, p, 0);
        w.notice(ev::BLOCK_CHANGE, p);
    }
}

// ---- flowers and eggs ----

fn blossom_sound(w: &mut World, p: BlockPos, open: bool, long: bool) {
    let s = match (open, long) {
        (true, true) => sound::BLOCK_EYEBLOSSOM_OPEN_LONG,
        (true, false) => sound::BLOCK_EYEBLOSSOM_OPEN,
        (false, true) => sound::BLOCK_EYEBLOSSOM_CLOSE_LONG,
        (false, false) => sound::BLOCK_EYEBLOSSOM_CLOSE,
    };
    w.sound(None, p, s, 1.0, 1.0);
}

pub fn eyeblossom(w: &mut World, s: State, p: BlockPos, long: bool) {
    let open = s.is(block::OPEN_EYEBLOSSOM);
    if w.env.eyeblossoms_open() == open {
        return;
    }
    w.set_all(p, default_state(if open { block::CLOSED_EYEBLOSSOM } else { block::OPEN_EYEBLOSSOM }));
    w.notice(ev::BLOCK_CHANGE, p);
    let near: Vec<BlockPos> = cube(p, 3, 2).filter(|q| w.get(*q) == s).collect();
    for q in near {
        let (x, y, z) = ((q.x - p.x) as f64, (q.y - p.y) as f64, (q.z - p.z) as f64);
        let far = (x * x + y * y + z * z).sqrt();
        let delay = w.rng.next_int_between_inclusive((far * 5.0) as i32, (far * 10.0) as i32);
        w.schedule(q, s.block(), delay);
    }
    blossom_sound(w, p, !open, long);
}

fn turtle_egg(w: &mut World, s: State, p: BlockPos) {
    let t = w.env.time_of_day();
    let chance = if (21062..21905).contains(&t) { 1.0 } else { 0.002 };
    if w.rng.next_float() >= chance || !w.get(down(p)).tag(T::Sand) {
        return;
    }
    let pitch = 0.9 + w.rng.next_float() * 0.2;
    let hatch = s.val(Prop::Hatch);
    if hatch < 2 {
        w.sound(None, p, sound::ENTITY_TURTLE_EGG_CRACK, 0.7, pitch);
        w.set(p, s.with(Prop::Hatch, hatch + 1), CLIENTS);
        w.notice(ev::BLOCK_CHANGE, p);
        return;
    }
    w.sound(None, p, sound::ENTITY_TURTLE_EGG_HATCH, 0.7, pitch);
    w.remove(p, false);
    w.notice(ev::BLOCK_DESTROY, p);
    for i in 0..s.val(Prop::Eggs) {
        w.level_event(None, 2001, p, s.0 as i32);
        let c = p.corner();
        let id = crate::entity::mob::spawn(w, entity::TURTLE, [c[0] + 0.3 + i as f64 * 0.2, c[1], c[2] + 0.3], crate::entity::mob::Why::Bred);
        if let Some(e) = w.entities.get_mut(id) {
            let m = e.m();
            m.age = -24000;
            m.home = Some(p);
            e.resize();
        }
    }
}

/// A sniffer egg was placed or cracked further.
pub fn egg_laid(w: &mut World, s: State, p: BlockPos) {
    let warm = w.get(down(p)).tag(T::SnifferEggHatchBoost);
    if warm {
        w.level_event(None, 3009, p, 0);
    }
    w.notice(ev::BLOCK_PLACE, p);
    let wait = if warm { 4000 } else { 8000 } + w.random(300);
    w.schedule(p, s.block(), wait);
}

pub fn egg_cracks(w: &mut World, s: State, p: BlockPos) {
    let pitch = 0.9 + w.rng.next_float() * 0.2;
    let hatch = s.val(Prop::Hatch);
    if hatch < 2 {
        w.sound(None, p, sound::BLOCK_SNIFFER_EGG_CRACK, 0.7, pitch);
        w.set(p, s.with(Prop::Hatch, hatch + 1), CLIENTS);
        return;
    }
    w.sound(None, p, sound::BLOCK_SNIFFER_EGG_HATCH, 0.7, pitch);
    w.destroy(p, false);
    let yaw = w.rng.next_float() * 360.0;
    young(w, entity::SNIFFER, p.center(), yaw);
}

fn young(w: &mut World, kind: u16, at: crate::geo::V3, yaw: f32) -> i32 {
    let mut e = crate::entity::mob::make(w, kind, at, yaw);
    e.m().age = -24000;
    e.head = yaw;
    e.resize();
    e.why = if kind == entity::HAPPY_GHAST { "rehydration" } else { "egg" };
    w.add_entity(e)
}

pub fn spawn_hatches(w: &mut World, s: State, p: BlockPos) {
    let good = w.can_survive(s, p);
    w.destroy(p, false);
    if !good {
        return;
    }
    w.sound(None, p, sound::BLOCK_FROGSPAWN_HATCH, 1.0, 1.0);
    for _ in 0..2 + w.random(4) {
        let mut side = |c: i32| c as f64 + w.rng.next_double().clamp(0.2f32 as f64, 0.7999999970197678);
        let at = [side(p.x), p.y as f64 - 0.5, side(p.z)];
        let yaw = 1.0 + w.random(360) as f32;
        let mut e = crate::entity::mob::make(w, entity::TADPOLE, at, yaw);
        e.m().mark(crate::entity::mob::bit::STAYS, true);
        e.why = "egg";
        w.add_entity(e);
    }
}

/// A dried ghast soaks up water, or dries out again.
pub fn ghast_drinks(w: &mut World, s: State, p: BlockPos) {
    let n = s.val(Prop::Hydration);
    if !s.on(Prop::Waterlogged) {
        if n > 0 {
            w.set(p, s.with(Prop::Hydration, n - 1), CLIENTS);
            w.notice(ev::BLOCK_CHANGE, p);
        }
    } else if n < 3 {
        w.sound(None, p, sound::BLOCK_DRIED_GHAST_TRANSITION, 1.0, 1.0);
        w.set(p, s.with(Prop::Hydration, n + 1), CLIENTS);
        w.notice(ev::BLOCK_CHANGE, p);
    } else {
        w.remove(p, false);
        let c = p.corner();
        let at = [c[0] + 0.5, c[1], c[2] + 0.5];
        young(w, entity::HAPPY_GHAST, at, Dir::from_id(s.val(Prop::Facing)).yaw());
        w.sound_at(None, at, sound::ENTITY_GHASTLING_SPAWN, crate::update::Source::Blocks, 1.0, 1.0);
    }
}

// ---- bone meal ----

/// `growCrop`: whether the bone meal is used up. It can be without anything growing.
pub fn bone_meal(w: &mut World, p: BlockPos) -> bool {
    let s = w.get(p);
    if !helps(w, s, p) {
        return false;
    }
    let chance = match s.kind() {
        Kind::SaplingBlock | Kind::AzaleaBlock => 0.45,
        Kind::MangrovePropaguleBlock if !s.on(Prop::Hanging) => 0.45,
        Kind::MushroomBlock | Kind::NetherFungusBlock => 0.4,
        _ => 1.0,
    };
    if chance == 1.0 || (w.rng.next_float() as f64) < chance {
        fertilize(w, s, p);
    }
    true
}

/// `isValidBonemealTarget`.
fn helps(w: &mut World, s: State, p: BlockPos) -> bool {
    use Kind::*;
    let above = up(p);
    let room = in_height(w, above) && air(w, above);
    match s.kind() {
        AzaleaBlock => above.y + feature::low(s.block()) + 1 < w.high() && !w.get(above).has_fluid(),
        SaplingBlock => feature::may_grow(w, s, p),
        MangrovePropaguleBlock => {
            if s.on(Prop::Hanging) {
                return s.val(Prop::Age) < 4;
            }
            true
        }
        BambooSaplingBlock | GrassBlock | NyliumBlock => room,
        BambooStalkBlock => {
            let (a, b) = (stalk(w, p, Dir::Up), stalk(w, p, Dir::Down));
            let next = p.rel_n(Dir::Up, a + 1);
            a + b + 1 < 16 && w.get(down(next)).val(Prop::Stage) != 1 && in_height(w, next) && air(w, next)
        }
        BigDripleafBlock => leaf_fits(w, above),
        BigDripleafStemBlock => leaf_head(w, p).is_some_and(|h| leaf_fits(w, up(h))),
        BonemealableFeaturePlacerBlock => air(w, above),
        BushBlock | FireflyBushBlock => spreads(w, s, p, &Dir::HORIZONTAL).is_some(),
        TallDryGrassBlock => spreads(w, default_state(block::SHORT_DRY_GRASS), p, &Dir::HORIZONTAL).is_some(),
        CaveVinesBlock | CaveVinesPlantBlock => !s.on(Prop::Berries),
        CocoaBlock => s.val(Prop::Age) < 2,
        CropBlock | CarrotBlock | PotatoBlock | BeetrootBlock | TorchflowerCropBlock => {
            let (age, most) = crop_age(s);
            age < most
        }
        FlowerBedBlock | ShortDryGrassBlock | TallFlowerBlock => true,
        SmallDripleafBlock => plants::other_half(w, s, p),
        GlowLichenBlock => Dir::ALL.iter().any(|f| Dir::ALL.iter().any(|d| LICHEN.target(w, s, p, *f, *d).is_some())),
        KelpBlock | TwistingVinesBlock | WeepingVinesBlock | KelpPlantBlock | TwistingVinesPlantBlock | WeepingVinesPlantBlock => {
            let v = plants::vine_of(s.block());
            vine_end(w, s, p).is_some_and(|q| in_height(w, q.rel(v.grows)) && vine_enters(w, v.water, q.rel(v.grows)))
        }
        HangingMossBlock => {
            let q = moss_tip(w, s, p);
            in_height(w, q) && air(w, q)
        }
        MangroveLeavesBlock => air(w, down(p)),
        MossyCarpetBlock => s.on(Prop::Bottom) && connect::carpet_topper(w, p, |_| true).is_some(),
        MushroomBlock => p.y + 4 + if s.is(block::RED_MUSHROOM) { 2 } else { 3 } < w.high(),
        NetherFungusBlock => {
            let base = if s.is(block::CRIMSON_FUNGUS) { block::CRIMSON_NYLIUM } else { block::WARPED_NYLIUM };
            w.get(down(p)).is(base) && in_height(w, above)
        }
        NetherrackBlock => w.get(above).sky_passes() && cube(p, 1, 1).any(|q| w.get(q).tag(T::Nylium)),
        PitcherCropBlock => pitcher_low(w, s, p).is_some_and(|(s, p)| pitcher_fits(w, s, p, s.val(Prop::Age) + 1)),
        RootedDirtBlock => in_height(w, down(p)) && air(w, down(p)),
        SeaPickleBlock => s.on(Prop::Waterlogged) && w.get(down(p)).tag(T::CoralBlocks),
        SeagrassBlock => w.get(above).is(block::WATER),
        ShelfMushroomBlock => s.val(Prop::Age) < 1,
        StemBlock => s.val(Prop::Age) != 7,
        SweetBerryBushBlock => s.val(Prop::Age) < 3,
        TallGrassBlock => room && w.can_survive(tall_grass(s), p),
        _ => false,
    }
}

/// `performBonemeal`.
fn fertilize(w: &mut World, s: State, p: BlockPos) {
    use Kind::*;
    let above = up(p);
    match s.kind() {
        AzaleaBlock => _ = feature::grow_tree(w, s, p),
        SaplingBlock => sapling(w, s, p),
        MangrovePropaguleBlock => {
            if s.on(Prop::Hanging) {
                w.set(p, s.cycle(Prop::Age), CLIENTS);
            } else {
                sapling(w, s, p);
            }
        }
        BambooSaplingBlock => sprout(w, p),
        BambooStalkBlock => {
            let (mut a, b) = (stalk(w, p, Dir::Up), stalk(w, p, Dir::Down));
            let mut tall = a + b + 1;
            for _ in 0..1 + w.random(2) {
                let top = p.rel_n(Dir::Up, a);
                let t = w.get(top);
                if tall >= 16 || t.val(Prop::Stage) == 1 || !air(w, up(top)) || !in_height(w, up(top)) {
                    return;
                }
                bamboo(w, t, top, tall);
                a += 1;
                tall += 1;
            }
        }
        BigDripleafBlock => {
            if leaf_fits(w, above) {
                raise_leaf(w, p, Dir::from_id(s.val(Prop::Facing)));
            }
        }
        BigDripleafStemBlock => {
            if let Some(h) = leaf_head(w, p) {
                raise_leaf(w, h, Dir::from_id(s.val(Prop::Facing)));
            }
        }
        SmallDripleafBlock if plants::other_half(w, s, p) => {
            let low = if s.val(Prop::Half) == val::LOWER { p } else { down(p) };
            let d = w.get(low).val(Prop::Facing);
            let top = crate::update::FluidBlock::fluid_block(w.get(up(low)));
            w.set(up(low), top, CLIENTS | flag::NO_SHAPES);
            let wanted = w.rng.next_int_between_inclusive(2, 5);
            let tall = (0..wanted).take_while(|n| leaf_fits(w, low.rel_n(Dir::Up, *n))).count() as i32;
            for n in 0..tall - 1 {
                put_leaf(w, low.rel_n(Dir::Up, n), block::BIG_DRIPLEAF_STEM, d);
            }
            put_leaf(w, low.rel_n(Dir::Up, tall - 1), block::BIG_DRIPLEAF, d);
        }
        BonemealableFeaturePlacerBlock => {
            let name = if s.is(block::MOSS_BLOCK) { "moss_patch_bonemeal" } else { "pale_moss_patch_bonemeal" };
            if let Some(f) = feature::named(name) {
                with_world_random(w, |w, r| f.place(w, r, above));
            }
        }
        BushBlock | FireflyBushBlock => spread(w, default_state(s.block()), p),
        TallDryGrassBlock => spread(w, default_state(block::SHORT_DRY_GRASS), p),
        ShortDryGrassBlock => _ = w.set_all(p, default_state(block::TALL_DRY_GRASS)),
        CaveVinesBlock | CaveVinesPlantBlock => _ = w.set(p, s.with_bool(Prop::Berries, true), CLIENTS),
        CocoaBlock | ShelfMushroomBlock | SweetBerryBushBlock => _ = w.set(p, s.cycle(Prop::Age), CLIENTS),
        CropBlock | CarrotBlock | PotatoBlock | BeetrootBlock | TorchflowerCropBlock => {
            let more = match s.kind() {
                TorchflowerCropBlock => 1,
                BeetrootBlock => w.rng.next_int_between_inclusive(2, 5) / 3,
                _ => w.rng.next_int_between_inclusive(2, 5),
            };
            let (age, most) = crop_age(s);
            w.set(p, crop_at(s, (age + more as u8).min(most)), CLIENTS);
        }
        FlowerBedBlock => {
            let prop = if s.get(Prop::FlowerAmount).is_some() { Prop::FlowerAmount } else { Prop::SegmentAmount };
            if s.val(prop) < 4 {
                w.set(p, s.cycle(prop), CLIENTS);
            } else {
                pop_self(w, s, p);
            }
        }
        TallFlowerBlock => pop_self(w, s, p),
        GlowLichenBlock => {
            let mut faces = Dir::ALL;
            feature::shuffle(&mut faces, &mut w.rng);
            for f in faces.into_iter().filter(|f| s.on(side_prop(*f))) {
                if feature::with_world_random(w, |w, r| LICHEN.creep(w, r, s, p, f, false)) {
                    return;
                }
            }
        }
        KelpBlock | TwistingVinesBlock | WeepingVinesBlock | KelpPlantBlock | TwistingVinesPlantBlock | WeepingVinesPlantBlock => {
            let Some(end) = vine_end(w, s, p) else { return };
            let v = plants::vine_of(s.block());
            let head = w.get(end);
            let mut n = 0;
            if v.water {
                n = 1;
            } else {
                let mut chance = 1.0;
                while w.rng.next_double() < chance {
                    chance *= 0.826;
                    n += 1;
                }
            }
            let mut q = end.rel(v.grows);
            let mut age = (head.val(Prop::Age) + 1).min(25);
            for _ in 0..n {
                if !vine_enters(w, v.water, q) || !in_height(w, q) {
                    break;
                }
                w.set_all(q, head.with(Prop::Age, age));
                q = q.rel(v.grows);
                age = (age + 1).min(25);
            }
        }
        GrassBlock => meadow(w, p),
        HangingMossBlock => {
            let q = moss_tip(w, s, p);
            if air(w, q) {
                w.set_all(q, s.with_bool(Prop::Tip, true));
            }
        }
        MangroveLeavesBlock => {
            w.set(down(p), default_state(block::MANGROVE_PROPAGULE).with_bool(Prop::Hanging, true).with(Prop::Age, 0), CLIENTS);
        }
        MossyCarpetBlock => {
            if let Some(top) = connect::carpet_topper(w, p, |_| true) {
                w.set_all(above, top);
            }
        }
        MushroomBlock => _ = feature::grow_mushroom(w, s, p),
        NetherFungusBlock => {
            let name = if s.is(block::CRIMSON_FUNGUS) { "crimson_fungus_planted" } else { "warped_fungus_planted" };
            if let Some(f) = feature::named(name) {
                with_world_random(w, |w, r| f.place(w, r, p));
            }
        }
        NetherrackBlock => {
            let red = cube(p, 1, 1).any(|q| w.get(q).is(block::CRIMSON_NYLIUM));
            let blue = cube(p, 1, 1).any(|q| w.get(q).is(block::WARPED_NYLIUM));
            let warped = if red && blue { w.rng.next_bool() } else { blue };
            w.set_all(p, default_state(if warped { block::WARPED_NYLIUM } else { block::CRIMSON_NYLIUM }));
        }
        NyliumBlock => {
            if let Some(f) = feature::named("nylium_bonemeal") {
                with_world_random(w, |w, r| f.place(w, r, above));
            }
        }
        PitcherCropBlock => {
            if let Some((s, p)) = pitcher_low(w, s, p) {
                grow_pitcher(w, s, p);
            }
        }
        RootedDirtBlock => _ = w.set_all(down(p), default_state(block::HANGING_ROOTS)),
        SeaPickleBlock => pickles(w, s, p),
        SeagrassBlock => feature::place_double(w, default_state(block::TALL_SEAGRASS), p, CLIENTS),
        StemBlock => {
            let age = (s.val(Prop::Age) + w.rng.next_int_between_inclusive(2, 5) as u8).min(7);
            let new = s.with(Prop::Age, age);
            w.set(p, new, CLIENTS);
            if age == 7 {
                stem(w, new, p);
            }
        }
        TallGrassBlock => feature::place_double(w, tall_grass(s), p, CLIENTS),
        _ => {}
    }
}

fn tall_grass(s: State) -> State {
    default_state(if s.is(block::FERN) { block::LARGE_FERN } else { block::TALL_GRASS })
}

fn pop_self(w: &mut World, s: State, p: BlockPos) {
    w.pop_item(p, crate::item::Stack::new(s.block_info().item, 1));
}

fn spreads(w: &World, s: State, p: BlockPos, ways: &[Dir]) -> Option<BlockPos> {
    ways.iter().map(|d| p.rel(*d)).find(|q| air(w, *q) && w.can_survive(s, *q))
}

fn spread(w: &mut World, s: State, p: BlockPos) {
    let mut ways = Dir::HORIZONTAL;
    feature::shuffle(&mut ways, &mut w.rng);
    if let Some(q) = spreads(w, s, p, &ways) {
        w.set_all(q, s);
    }
}

fn leaf_fits(w: &World, p: BlockPos) -> bool {
    let s = w.get(p);
    in_height(w, p) && (s.is_air() || s.is(block::WATER) || s.is(block::SMALL_DRIPLEAF))
}

fn leaf_head(w: &World, p: BlockPos) -> Option<BlockPos> {
    let mut q = up(p);
    while w.get(q).is(block::BIG_DRIPLEAF_STEM) {
        q = up(q);
    }
    w.get(q).is(block::BIG_DRIPLEAF).then_some(q)
}

fn put_leaf(w: &mut World, p: BlockPos, b: u16, facing: u8) {
    let wet = w.get(p).is_water_source();
    w.set_all(p, default_state(b).with_bool(Prop::Waterlogged, wet).with(Prop::Facing, facing));
}

fn raise_leaf(w: &mut World, p: BlockPos, d: Dir) {
    put_leaf(w, p, block::BIG_DRIPLEAF_STEM, d.id());
    put_leaf(w, up(p), block::BIG_DRIPLEAF, d.id());
}

fn vine_end(w: &World, s: State, p: BlockPos) -> Option<BlockPos> {
    let v = plants::vine_of(s.block());
    let mut q = p;
    while w.get(q).is(v.body) {
        q = q.rel(v.grows);
    }
    w.get(q).is(v.head).then_some(q)
}

fn moss_tip(w: &World, s: State, p: BlockPos) -> BlockPos {
    let mut q = down(p);
    while w.get(q).is(s.block()) {
        q = down(q);
    }
    q
}

fn pitcher_low(w: &World, s: State, p: BlockPos) -> Option<(State, BlockPos)> {
    if s.val(Prop::Half) == val::LOWER {
        return Some((s, p));
    }
    let low = w.get(down(p));
    (low.is(block::PITCHER_CROP) && low.val(Prop::Half) == val::LOWER).then_some((low, down(p)))
}

const LICHEN: feature::spread::Creeper = feature::spread::Creeper { block: block::GLOW_LICHEN, near: false };

/// Grass and flowers around the block.
fn meadow(w: &mut World, p: BlockPos) {
    let start = up(p);
    'tries: for n in 0..128 {
        let mut q = start;
        for _ in 0..n / 16 {
            let x = w.random(3) - 1;
            let y = w.rng.next_int_between_inclusive(-1, 1) * w.random(3) / 2;
            let z = w.random(3) - 1;
            q = q.add(x, y, z);
            if !w.get(down(q)).is(block::GRASS_BLOCK) || super::full_collision(w.get(q)) {
                continue 'tries;
            }
        }
        let s = w.get(q);
        if s.is(block::SHORT_GRASS) && w.rng.next_float() < 0.1 && helps(w, s, q) {
            fertilize(w, s, q);
        }
        if !air(w, q) || !in_height(w, q) || s != w.get(q) {
            continue;
        }
        let f = if w.rng.next_float() < 0.125 {
            let list = feature::flowers_of(w.biome(q));
            if list.is_empty() {
                continue;
            }
            let i = w.random(list.len() as i32) as usize;
            &list[i]
        } else {
            let Some(f) = feature::named("grass") else { continue };
            f
        };
        with_world_random(w, |w, r| f.place(w, r, q));
    }
}

fn pickles(w: &mut World, s: State, p: BlockPos) {
    let (mut long, mut back) = (1, 0);
    for x in 0..5 {
        for z in 0..long {
            for y in p.y - 1..p.y + 1 {
                let q = BlockPos::new(p.x - 2 + x, y, p.z - back + z);
                if q != p && w.random(6) == 0 && w.get(q).is(block::WATER) && w.get(down(q)).tag(T::CoralBlocks) {
                    let n = w.random(4) as u8 + 1;
                    w.set_all(q, default_state(block::SEA_PICKLE).with(Prop::Pickles, n));
                }
            }
        }
        let grow = if x < 2 { 1 } else { -1 };
        long += 2 * grow;
        back += grow;
    }
    w.set(p, s.with(Prop::Pickles, 4), CLIENTS);
}

/// `growWaterPlant`: seagrass and, in warm oceans, corals.
pub fn water_plants(w: &mut World, p: BlockPos, face: Option<Dir>) -> bool {
    static CORALS: LazyLock<[Vec<u16>; 2]> = LazyLock::new(|| [data().tagged("block", "wall_corals"), data().tagged("block", "underwater_bonemeals")]);
    let s = w.get(p);
    if !s.is(block::WATER) || !s.is_full_water() {
        return false;
    }
    'tries: for n in 0..128 {
        let mut q = p;
        for _ in 0..n / 16 {
            let x = w.random(3) - 1;
            let y = (w.random(3) - 1) * w.random(3) / 2;
            q = q.add(x, y, w.random(3) - 1);
            if super::full_collision(w.get(q)) {
                continue 'tries;
            }
        }
        let mut new = default_state(block::SEAGRASS);
        if data().biome_tag(BiomeTag::ProducesCoralsFromBonemeal, w.biome(q)) {
            let one = |w: &mut World, list: &[u16]| default_state(list[w.random(list.len() as i32) as usize]);
            match face {
                Some(f) if n == 0 && f.is_horizontal() => new = one(w, &CORALS[0]).with(Prop::Facing, f.id()),
                _ if w.random(4) == 0 => new = one(w, &CORALS[1]),
                _ => {}
            }
        }
        if new.tag(T::WallCorals) {
            for _ in 0..4 {
                if w.can_survive(new, q) {
                    break;
                }
                let d = side(&mut w.rng);
                new = new.with(Prop::Facing, d.id());
            }
        }
        if !w.can_survive(new, q) {
            continue;
        }
        let old = w.get(q);
        if old.is(block::WATER) && old.is_full_water() {
            w.set_all(q, new);
        } else if old.is(block::SEAGRASS) && helps(w, old, q) && w.random(10) == 0 {
            fertilize(w, old, q);
        }
    }
    true
}

pub fn is_crop(s: State) -> bool {
    matches!(s.kind(), Kind::CropBlock | Kind::CarrotBlock | Kind::PotatoBlock | Kind::BeetrootBlock | Kind::TorchflowerCropBlock)
}

/// `CropBlock.isMaxAge`.
pub fn ripe(s: State) -> bool {
    matches!(s.kind(), Kind::CropBlock | Kind::CarrotBlock | Kind::PotatoBlock | Kind::BeetrootBlock | Kind::TorchflowerCropBlock) && {
        let (age, most) = crop_age(s);
        age >= most
    }
}
