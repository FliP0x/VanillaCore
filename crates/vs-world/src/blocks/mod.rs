//! What each kind of block does.
//!
//! Every reaction is one `match` on the block's kind, which the compiler turns into a jump table.

pub mod beacon;
pub mod brush;
pub mod click;
pub mod conduit;
pub mod connect;
pub mod contact;
pub mod container;
pub mod dispense;
pub mod dripstone;
pub mod falling;
pub mod fire;
pub mod fluid;
pub mod gateway;
pub mod grow;
pub mod heart;
pub mod hive;
pub mod piston;
pub mod place;
pub mod plants;
pub mod portal;
pub mod rails;
pub mod redstone;
pub mod shape;
pub mod signal;
pub mod spawner;
pub mod sulfur;
pub mod trial;
pub mod survive;
pub mod wire;

use crate::block_entity::{Data, Work};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::sculk;
use crate::update::flag;
use crate::world::World;
pub use shape::shape;
use std::sync::LazyLock;
use vs_data::ids::{BlockTag as T, Kind, Prop, val};
use vs_data::{State, data, default_state};

/// Parts of a collision shape's six faces, in cells of 1/16 block, plus answers derived from them.
struct Faces {
    masks: [[u16; 16]; 6],
    full: u8,
    walls: u8,
}

/// One entry per collision shape. Comparing shapes this way is a few machine instructions.
static FACES: LazyLock<Vec<Faces>> = LazyLock::new(|| data().shapes.iter().map(|s| faces(s)).collect());

fn faces(boxes: &[[f64; 6]]) -> Faces {
    let mut masks = [[0u16; 16]; 6];
    for d in Dir::ALL {
        let axis = d.axis() as usize;
        let (u, v) = [(1, 2), (0, 2), (0, 1)][axis];
        for b in boxes {
            let touches = if d.positive() { b[axis + 3] > 1.0 - 1e-6 } else { b[axis] < 1e-6 };
            if !touches {
                continue;
            }
            let covered = |i: usize, a: usize| b[a] * 16.0 <= i as f64 + 1e-6 && b[a + 3] * 16.0 >= i as f64 + 1.0 - 1e-6;
            for (i, row) in masks[d as usize].iter_mut().enumerate().filter(|(i, _)| covered(*i, v)) {
                let _ = i;
                (0..16).filter(|j| covered(*j, u)).for_each(|j| *row |= 1 << j);
            }
        }
    }
    let full = Dir::ALL.iter().filter(|d| masks[**d as usize].iter().all(|r| *r == 0xFFFF)).fold(0, |m, d| m | 1 << *d as u8);
    let walls = hides_wall(boxes, [0.0; 2]);
    Faces { masks, full, walls }
}

/// Which parts of a wall the blocks's underside hides: the post, then the sides north, east, south, west.
fn hides_wall(boxes: &[[f64; 6]], by: [f64; 2]) -> u8 {
    const PARTS: [[f64; 4]; 5] = [[7.0, 7.0, 9.0, 9.0], [7.0, 0.0, 9.0, 9.0], [7.0, 7.0, 16.0, 9.0], [7.0, 7.0, 9.0, 16.0], [0.0, 7.0, 9.0, 9.0]];
    // A part is hidden when the boxes that touch the floor leave none of its cells free. Edges of the
    // boxes split a part into cells.
    PARTS.iter().enumerate().fold(0, |m, (i, part)| {
        let [x0, z0, x1, z1] = part.map(|v| v / 16.0);
        let floor: Vec<_> = boxes
            .iter()
            .filter(|b| b[1] < 1e-6)
            .map(|b| [b[0] + by[0], b[2] + by[1], b[3] + by[0], b[5] + by[1]])
            .collect();
        let cuts = |from: f64, to: f64, axis: usize| {
            let mut c: Vec<f64> = floor.iter().flat_map(|b| [b[axis], b[axis + 2]]).filter(|v| *v > from && *v < to).chain([from, to]).collect();
            c.sort_by(f64::total_cmp);
            c.dedup();
            c.windows(2).map(|w| (w[0] + w[1]) / 2.0).collect::<Vec<_>>()
        };
        let zs = cuts(z0, z1, 1);
        let hidden = cuts(x0, x1, 0)
            .iter()
            .all(|x| zs.iter().all(|z| floor.iter().any(|b| b[0] < *x && *x < b[2] && b[1] < *z && *z < b[3])));
        m | (hidden as u8) << i
    })
}

/// How far the shape stands from where the exported data (made at 0, 0) has it, for the few solid
/// blocks whose place inside their cube depends on the position.
#[inline]
pub fn shift(s: State, p: BlockPos) -> Option<[f64; 2]> {
    let max = match s.kind() {
        Kind::BambooStalkBlock => 0.25,
        Kind::PointedDripstoneBlock | Kind::SulfurSpikeBlock => 0.125,
        _ => return None,
    };
    let mut seed = p.x.wrapping_mul(3129871) as i64 ^ (p.z as i64).wrapping_mul(116129781);
    seed = seed.wrapping_mul(seed).wrapping_mul(42317861).wrapping_add(seed.wrapping_mul(11)) >> 16;
    let at = |bits: i64| (((bits & 15) as f32 / 15.0) as f64 - 0.5) * 0.5;
    Some([seed, seed >> 8].map(|b| at(b).clamp(-max, max) + max))
}

/// `Block.isFaceFull` for the collision shape.
#[inline]
pub fn face_full(s: State, d: Dir) -> bool {
    FACES[s.info().collision as usize].full >> d as u8 & 1 != 0
}

/// `StructureTemplate.updateShapeAtEdge`: lets the blocks at the edge of something new and those around it fit
/// each other. `full` tells for a box, by x, y and z, what belongs to it.
pub fn meet_around(w: &mut World, low: BlockPos, size: [i32; 3], full: &[bool], flags: u32) {
    let mut meet = |p: BlockPos, d: Dir| {
        let q = p.rel(d);
        let (s, n) = (w.get(p), w.get(q));
        let new = shape(w, s, p, d, n);
        if new != s {
            w.set(p, new, flags);
        }
        let other = shape(w, n, q, d.opposite(), new);
        if other != n {
            w.set(q, other, flags);
        }
    };
    for (a, b, c) in [(0, 1, 2), (2, 0, 1), (1, 2, 0)] {
        let (minus, plus) = (Dir::of_axis(c as u8, false), Dir::of_axis(c as u8, true));
        for i in 0..size[a] {
            for j in 0..size[b] {
                let at = |k: i32| {
                    let mut v = [0; 3];
                    (v[a], v[b], v[c]) = (i, j, k);
                    v
                };
                let place = |k: i32| {
                    let v = at(k);
                    low.add(v[0], v[1], v[2])
                };
                let mut before = false;
                for k in 0..=size[c] {
                    let v = at(k);
                    let now = k < size[c] && full[((v[0] * size[1] + v[1]) * size[2] + v[2]) as usize];
                    if now && !before {
                        meet(place(k), minus);
                    }
                    if before && !now {
                        meet(place(k - 1), plus);
                    }
                    before = now;
                }
            }
        }
    }
}

/// Whether the block hides everything behind this face of it.
#[inline]
pub fn face_hides(s: State, d: Dir) -> bool {
    s.occludes() && FACES[s.info().occlusion as usize].full >> d as u8 & 1 != 0
}

/// Bit 0: covers a wall post below. Bits 1 to 4: covers the wall sides north, east, south, west.
#[inline]
pub fn wall_cover(above: State, p: BlockPos) -> u8 {
    if let Some(by) = shift(above, p) {
        return hides_wall(above.collision(), by);
    }
    FACES[above.info().collision as usize].walls
}

/// Whether the faces of two neighbouring shapes together leave no gap.
#[inline]
pub fn face_cover(a: u16, b: u16, d: Dir) -> bool {
    let (a, b) = (&FACES[a as usize].masks[d as usize], &FACES[b as usize].masks[d.opposite() as usize]);
    a.iter().zip(b).all(|(a, b)| a | b == 0xFFFF)
}

/// Whether the collision shape is a full cube.
#[inline]
pub fn full_collision(s: State) -> bool {
    s.collision().first() == Some(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
        && !matches!(s.kind(), Kind::BambooStalkBlock | Kind::PointedDripstoneBlock | Kind::SulfurSpikeBlock)
}

/// Whether the outline fills the whole place.
pub fn full_outline(s: State) -> bool {
    s.outline().first() == Some(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
}

/// Whether one can stand anywhere on top.
pub fn top_full(s: State) -> bool {
    s.collision().iter().any(|b| [b[0], b[2]] == [0.0; 2] && b[3..] == [1.0; 3])
}

/// Whether the new block takes over the data of the old one.
pub fn keeps_contents(old: State, new: State) -> bool {
    let statue = |s: State| matches!(s.kind(), Kind::CopperGolemStatueBlock | Kind::WeatheringCopperGolemStatueBlock);
    old.tag(T::CopperChests) && matches!(new.kind(), Kind::CopperChestBlock | Kind::WeatheringCopperChestBlock)
        || statue(old) && statue(new)
}

pub fn new_block_entity(s: State) -> Option<Data> {
    (s.kind() != Kind::MovingPistonBlock).then(|| container::new_data(s))
}

pub fn entity_ticks(d: &Data) -> bool {
    match d {
        Data::Listener(_) | Data::Spreader(_) | Data::Moving(_) | Data::Beacon(_) | Data::Hive(_) | Data::Heart(_) | Data::Spawner(_) | Data::Trial(_) | Data::Vault(_) | Data::Daylight | Data::Gateway(_) | Data::Conduit(_) | Data::Geyser(_) => true,
        Data::Items(i) => !matches!(i.work, Work::None | Work::Book { .. }),
        _ => false,
    }
}

pub fn tick_entity(w: &mut World, p: BlockPos) {
    let work = match w.block_data(p) {
        Some(Data::Moving(_)) => return piston::tick_entity(w, p),
        Some(Data::Beacon(_)) => return beacon::tick(w, p),
        Some(Data::Hive(_)) => return hive::tick(w, p),
        Some(Data::Gateway(_)) => return gateway::tick(w, p),
        Some(Data::Heart(_)) => return heart::tick(w, p),
        Some(Data::Conduit(_)) => return conduit::tick(w, p),
        Some(Data::Geyser(_)) => return sulfur::tick(w, p),
        Some(Data::Listener(_)) => return sculk::tick(w, p),
        Some(Data::Spreader(_)) => return sculk::catalyst_tick(w, p),
        Some(Data::Spawner(_)) => return spawner::tick(w, p),
        Some(Data::Trial(_)) => return trial::tick(w, p),
        Some(Data::Vault(_)) => return trial::tick_vault(w, p),
        Some(Data::Daylight) => {
            if w.env.game_time % 20 == 0 {
                redstone::daylight(w, w.get(p), p);
            }
            return;
        }
        Some(Data::Items(i)) => &i.work,
        _ => return,
    };
    match work {
        Work::Hopper { .. } => container::hopper_tick(w, p),
        Work::Oven(_) => container::oven_tick(w, p),
        Work::Brew(_) => container::brew_tick(w, p),
        Work::Campfire { .. } => container::campfire_tick(w, p),
        Work::Crafter { .. } => container::crafter_tick(w, p),
        Work::Pot { .. } => {}
        Work::Disc { .. } => container::jukebox_tick(w, p),
        Work::None | Work::Book { .. } => {}
    }
}

/// `BlockEntity.preRemoveSideEffects`.
pub fn before_removal(w: &mut World, p: BlockPos, old: State) {
    match w.block_data(p) {
        Some(Data::Moving(_)) => piston::finish(w, p),
        Some(Data::Listener(_)) if old.on(Prop::Shrieking) => sculk::answer(w, old, p),
        Some(_) => container::spill(w, p, old),
        None => {}
    }
}

/// `BlockState.onPlace`.
pub fn placed(w: &mut World, s: State, p: BlockPos, old: State, moved: bool) {
    use Kind::*;
    let new = !old.is(s.block());
    match s.kind() {
        RedstoneWireBlock => wire::placed(w, s, p, old),
        RedstoneTorchBlock | RedstoneWallTorchBlock => redstone::torch_notify(w, s, p),
        RepeaterBlock | ComparatorBlock => redstone::update_front(w, p, s),
        ObserverBlock => redstone::observer_placed(w, s, p, old),
        PistonBaseBlock => piston::placed(w, s, p, old),
        RailBlock | PoweredRailBlock | DetectorRailBlock if new => _ = rails::placed(w, s, p, moved),
        TripWireBlock if new => redstone::wire_source(w, p, s),
        CopperBulbBlock | WeatheringCopperBulbBlock if new => redstone::bulb_check(w, s, p),
        HopperBlock if new => hopper_check(w, s, p),
        LightningRodBlock | WeatheringLightningRodBlock if new && s.on(Prop::Powered) && !w.is_scheduled(p, s.block()) => {
            w.schedule(p, s.block(), 8);
        }
        TargetBlock if new && s.val(Prop::Power) > 0 && !w.is_scheduled(p, s.block()) => {
            w.set(p, s.with(Prop::Power, 0), flag::CLIENTS | flag::NO_SHAPES);
        }
        TntBlock if new && w.has_signal(p) && w.prime(p, None) => _ = w.remove(p, false),
        LiquidBlock => fluid::check(w, s, p),
        CoralPlantBlock | CoralFanBlock | CoralWallFanBlock => plants::coral_dries(w, s, p),
        FireBlock | SoulFireBlock => fire::placed(w, s, p, old),
        SpongeBlock if new => soak(w, p),
        WetSpongeBlock if new && w.env.is_hot() => {
            w.set_all(p, default_state(vs_data::ids::block::SPONGE));
            w.level_event(None, 2009, p, 0);
            let pitch = (1.0 + vs_math::random::RandomSource::next_float(&mut w.rng) * 0.2) * 0.7;
            w.sound(None, p, vs_data::ids::sound::BLOCK_WET_SPONGE_DRIES, 1.0, pitch);
        }
        ScaffoldingBlock => w.schedule(p, s.block(), 1),
        SculkSensorBlock | CalibratedSculkSensorBlock if new => sculk::sensor_placed(w, s, p),
        BrushableBlock => w.schedule(p, s.block(), 2),
        PotentSulfurBlock => sulfur::placed(w, s, p),
        SnifferEggBlock => grow::egg_laid(w, s, p),
        FrogspawnBlock => {
            let wait = 3600 + w.random(8400);
            w.schedule(p, s.block(), wait);
        }
        _ if s.block_info().falls => w.schedule(p, s.block(), falling::delay(s)),
        _ => {}
    }
}

/// `BlockState.affectNeighborsAfterRemoval`.
pub fn removed(w: &mut World, s: State, p: BlockPos, moved: bool) {
    use Kind::*;
    match s.kind() {
        RedstoneWireBlock => wire::removed(w, s, p, moved),
        RedstoneTorchBlock | RedstoneWallTorchBlock if !moved => redstone::torch_notify(w, s, p),
        RepeaterBlock | ComparatorBlock if !moved => redstone::update_front(w, p, s),
        ObserverBlock if s.on(Prop::Powered) && w.is_scheduled(p, s.block()) => redstone::update_front(w, p, s),
        LeverBlock | ButtonBlock if !moved && s.on(Prop::Powered) => redstone::update_attached(w, s, p),
        PressurePlateBlock | WeightedPressurePlateBlock if !moved && s.val(if s.kind() == PressurePlateBlock { Prop::Powered } else { Prop::Power }) > 0 => {
            w.update_around(p, s.block());
            w.update_around(p.rel(Dir::Down), s.block());
        }
        RailBlock | PoweredRailBlock | DetectorRailBlock => rails::removed(w, s, p, moved),
        TripWireBlock if !moved => redstone::wire_source(w, p, s.with_bool(Prop::Powered, true)),
        TripWireHookBlock if !moved => redstone::hook_removed(w, s, p),
        LightningRodBlock | WeatheringLightningRodBlock if s.on(Prop::Powered) => redstone::rod_update(w, s, p),
        LecternBlock if s.on(Prop::Powered) => w.update_around(p.rel(Dir::Down), s.block()),
        PistonHeadBlock => piston::head_removed(w, s, p),
        SculkSensorBlock | CalibratedSculkSensorBlock => sculk::sensor_removed(w, s, p),
        ChestBlock | TrappedChestBlock | CopperChestBlock | WeatheringCopperChestBlock | HopperBlock | DispenserBlock | DropperBlock
        | CrafterBlock | CreakingHeartBlock | BarrelBlock | ShulkerBoxBlock | FurnaceBlock | SmokerBlock | BlastFurnaceBlock
        | BrewingStandBlock | DecoratedPotBlock | JukeboxBlock | ChiseledBookShelfBlock | ShelfBlock | CampfireBlock => {
            w.update_comparators(p, s.block());
        }
        _ => {}
    }
}

/// `BlockState.handleNeighborChanged`.
pub fn neighbor(w: &mut World, s: State, p: BlockPos, source: u16, moved: bool) {
    use Kind::*;
    match s.kind() {
        FrostedIceBlock if source == s.block() && Dir::ALL.into_iter().filter(|d| w.get(p.rel(*d)).is(source)).count() < 2 => grow::melt(w, p),
        RedstoneWireBlock => wire::neighbor(w, s, p),
        RedstoneTorchBlock | RedstoneWallTorchBlock => redstone::torch_neighbor(w, s, p),
        RepeaterBlock | ComparatorBlock => redstone::diode_neighbor(w, s, p),
        PistonBaseBlock => piston::check(w, s, p),
        PistonHeadBlock => piston::head_neighbor(w, s, p, source),
        RailBlock | PoweredRailBlock | DetectorRailBlock => rails::neighbor(w, s, p, source, moved),
        RedstoneLampBlock => redstone::lamp_neighbor(w, s, p),
        CopperBulbBlock | WeatheringCopperBulbBlock => redstone::bulb_check(w, s, p),
        NoteBlock => redstone::note_neighbor(w, s, p),
        DoorBlock | WeatheringCopperDoorBlock => redstone::door_neighbor(w, s, p, source),
        TrapDoorBlock | WeatheringCopperTrapDoorBlock => redstone::trapdoor_neighbor(w, s, p),
        FenceGateBlock => redstone::gate_neighbor(w, s, p),
        HopperBlock => hopper_check(w, s, p),
        DispenserBlock | DropperBlock => trigger(w, s, p, true),
        CrafterBlock => trigger(w, s, p, false),
        TntBlock => {
            if w.has_signal(p) && w.prime(p, None) {
                w.remove(p, false);
            }
        }
        SkullBlock | WallSkullBlock | PlayerHeadBlock | PlayerWallHeadBlock | WitherSkullBlock | WitherWallSkullBlock
        | PiglinWallSkullBlock => {
            let on = w.has_signal(p);
            if on != s.on(Prop::Powered) {
                w.set(p, s.with_bool(Prop::Powered, on), flag::CLIENTS);
            }
        }
        BellBlock => {
            let on = w.has_signal(p);
            if on != s.on(Prop::Powered) {
                if on {
                    redstone::ring(w, s, p, Dir::from_id(s.val(Prop::Facing)));
                }
                w.set_all(p, s.with_bool(Prop::Powered, on));
            }
        }
        BigDripleafBlock if w.has_signal(p) && s.val(Prop::Tilt) != val::NONE => {
            w.set_all(p, s.with(Prop::Tilt, val::NONE));
        }
        LiquidBlock => fluid::check(w, s, p),
        SpongeBlock => soak(w, p),
        _ => {}
    }
}

/// `BlockState.tick`, called for scheduled ticks.
pub fn tick(w: &mut World, s: State, p: BlockPos) {
    use Kind::*;
    match s.kind() {
        RepeaterBlock => redstone::repeater_tick(w, s, p),
        ComparatorBlock => redstone::comparator_tick(w, s, p),
        ObserverBlock => redstone::observer_tick(w, s, p),
        RedstoneTorchBlock | RedstoneWallTorchBlock => redstone::torch_tick(w, s, p),
        ButtonBlock if s.on(Prop::Powered) => redstone::check_button(w, s, p),
        RedstoneLampBlock if s.on(Prop::Lit) && !w.has_signal(p) => _ = w.set(p, s.with_bool(Prop::Lit, false), flag::CLIENTS),
        TripWireHookBlock => redstone::hook_check(w, p, s, false, true, None),
        TargetBlock if s.val(Prop::Power) != 0 => _ = w.set_all(p, s.with(Prop::Power, 0)),
        LightningRodBlock | WeatheringLightningRodBlock => {
            w.set_all(p, s.with_bool(Prop::Powered, false));
            redstone::rod_update(w, s, p);
        }
        LecternBlock => {
            w.set_all(p, s.with_bool(Prop::Powered, false));
            w.update_around(p.rel(Dir::Down), s.block());
        }
        DetectorRailBlock if s.on(Prop::Powered) => rails::detect(w, s, p),
        FireBlock => fire::tick(w, s, p),
        BubbleColumnBlock => fluid::update_column(w, p),
        LiquidBlock if s.is_source() && s.is_water() => fluid::update_column(w, p),
        CoralBlock if !plants::near_water(w, p) => {
            if let Some(dead) = s.block_info().other("deadBlock") {
                w.set(p, default_state(dead), flag::CLIENTS);
            }
        }
        CoralPlantBlock | CoralFanBlock | CoralWallFanBlock if !plants::coral_wet(w, s, p) => {
            if let Some(dead) = s.block_info().other("deadBlock") {
                let dead = default_state(dead).with_bool(Prop::Waterlogged, false);
                let facing = s.get(Prop::Facing);
                w.set(p, facing.map_or(dead, |f| dead.with(Prop::Facing, f)), flag::CLIENTS);
            }
        }
        CreakingHeartBlock => {
            let new = connect::creaking_heart(w, s, p);
            if new != s {
                w.set_all(p, new);
            }
        }
        ScaffoldingBlock => {
            let new = plants::scaffold(w, s, p);
            if new.val(Prop::Distance) == 7 {
                if s.val(Prop::Distance) == 7 { w.fall(p, new) } else { _ = w.destroy(p, true) }
            } else if new != s {
                w.set_all(p, new);
            }
        }
        CactusBlock | SugarCaneBlock | ChorusFlowerBlock | ChorusPlantBlock | BambooStalkBlock | BigDripleafStemBlock | HangingMossBlock
        | KelpBlock | KelpPlantBlock | WeepingVinesBlock | WeepingVinesPlantBlock | TwistingVinesBlock | TwistingVinesPlantBlock
        | CaveVinesBlock | CaveVinesPlantBlock => {
            if !w.can_survive(s, p) {
                w.destroy(p, true);
            }
        }
        PressurePlateBlock | WeightedPressurePlateBlock if contact::plate_signal(s) > 0 => contact::press_plate(w, s, p, None),
        TripWireBlock if s.on(Prop::Powered) => contact::press_wire(w, p, None),
        BigDripleafBlock => contact::tilt_tick(w, s, p),
        ComposterBlock if s.val(Prop::Level) == 7 => {
            w.set_all(p, s.with(Prop::Level, 8));
            w.sound(None, p, vs_data::ids::sound::BLOCK_COMPOSTER_READY, 1.0, 1.0);
        }
        DispenserBlock | DropperBlock => dispense::tick(w, s, p),
        CrafterBlock => container::craft(w, s, p),
        CauldronBlock | LayeredCauldronBlock | LavaCauldronBlock => grow::drop_lands(w, s, p),
        EyeblossomBlock => grow::eyeblossom(w, s, p, false),
        SnifferEggBlock => grow::egg_cracks(w, s, p),
        FrogspawnBlock => grow::spawn_hatches(w, s, p),
        DriedGhastBlock => grow::ghast_drinks(w, s, p),
        FrostedIceBlock => melt(w, s, p),
        SculkSensorBlock | CalibratedSculkSensorBlock => sculk::sensor_tick(w, s, p),
        SculkShriekerBlock => sculk::shrieker_tick(w, s, p),
        SculkCatalystBlock if s.on(Prop::Bloom) => _ = w.set_all(p, s.with_bool(Prop::Bloom, false)),
        BrushableBlock => {
            brush::settle(w, s, p);
            if falling::is_free(w.get(p.rel(Dir::Down))) {
                w.fall(p, s);
            }
        }
        FarmlandBlock if !w.can_survive(s, p) => w.to_dirt(s, p),
        PathBlock => w.to_dirt(s, p),
        _ => {
            let info = s.block_info();
            if info.leaves {
                let new = plants::leaf_distance(w, s, p);
                w.set_all(p, new);
            } else if info.falls && falling::is_free(w.get(p.rel(Dir::Down))) {
                w.fall(p, s);
            }
        }
    }
}

/// `BlockState.triggerEvent`. Returns whether clients should hear about it.
pub fn event(w: &mut World, s: State, p: BlockPos, a: u8, b: u8) -> bool {
    match s.kind() {
        Kind::PistonBaseBlock => piston::event(w, s, p, a, b),
        Kind::NoteBlock => redstone::note_event(w, s, p),
        Kind::BellBlock => {
            if a == 1 {
                crate::raid::bell(w, p);
            }
            true
        }
        Kind::ChestBlock => true,
        _ => s.has_block_entity(),
    }
}

/// `getAnalogOutputSignal`: what a comparator behind the block measures.
pub fn analog(w: &World, s: State, p: BlockPos, d: Dir) -> i32 {
    use Kind::*;
    match s.kind() {
        CakeBlock => (7 - s.val(Prop::Bites) as i32) * 2,
        CandleCakeBlock => 14,
        ComposterBlock => s.val(Prop::Level) as i32,
        LayeredCauldronBlock => s.val(Prop::Level) as i32,
        LavaCauldronBlock => 3,
        BeehiveBlock => s.val(Prop::HoneyLevel) as i32,
        CreakingHeartBlock => heart::signal(w, p),
        SculkSensorBlock | CalibratedSculkSensorBlock => sculk::pitch(w, s, p),
        EndPortalFrameBlock => s.on(Prop::Eye) as i32 * 15,
        RespawnAnchorBlock => (s.val(Prop::Charges) as i32 * 15) / 4,
        CopperBulbBlock | WeatheringCopperBulbBlock => s.on(Prop::Lit) as i32 * 15,
        ChestBlock | TrappedChestBlock | CopperChestBlock | WeatheringCopperChestBlock | HopperBlock | DispenserBlock | DropperBlock
        | BarrelBlock | ShulkerBoxBlock | FurnaceBlock | SmokerBlock | BlastFurnaceBlock | BrewingStandBlock | DecoratedPotBlock => {
            w.holder_at(p, false).map_or(0, |h| container::fullness(w, h))
        }
        DetectorRailBlock if s.on(Prop::Powered) => {
            let b = crate::geo::shifted([0.2, 0.0, 0.2, 0.8, 0.8, 0.8], p.corner());
            let carts = w.entities.find(&b, |e| crate::entity::vehicle::is_cart(e.kind));
            carts.into_iter().find_map(|c| crate::entity::vehicle::cart_signal(w, c)).unwrap_or(0)
        }
        CopperGolemStatueBlock | WeatheringCopperGolemStatueBlock => s.val(Prop::CopperGolemPose) as i32 + 1,
        _ => {
            let Some(i) = w.block_data(p).and_then(Data::items) else { return 0 };
            match (&i.work, s.kind()) {
                (Work::Crafter { off, .. }, _) => (0..9).filter(|n| off >> n & 1 != 0 || !i.slots[*n].is_empty()).count() as i32,
                (Work::Disc { .. }, _) => container::disc(&i.slots[0]).map_or(0, |d| d.2),
                (Work::Book { page }, ChiseledBookShelfBlock) => page + 1,
                (Work::Book { page }, _) if s.on(Prop::HasBook) => {
                    let n = crate::menu::pages(&i.slots[0]);
                    let far = if n > 1 { *page as f32 / (n as f32 - 1.0) } else { 1.0 };
                    (far * 14.0).floor() as i32 + 1
                }
                (_, ShelfBlock) if d == redstone::facing(s).opposite() => (0..3).map(|n| (!i.slots[n].is_empty() as i32) << n).sum(),
                _ => 0,
            }
        }
    }
}

fn hopper_check(w: &mut World, s: State, p: BlockPos) {
    let on = !w.has_signal(p);
    if on != s.on(Prop::Enabled) {
        w.set(p, s.with_bool(Prop::Enabled, on), flag::CLIENTS);
    }
}

/// Dispensers also react to power above them, like pistons.
fn trigger(w: &mut World, s: State, p: BlockPos, above: bool) {
    let on = w.has_signal(p) || above && w.has_signal(p.rel(Dir::Up));
    if on == s.on(Prop::Triggered) {
        return;
    }
    let mut new = s.with_bool(Prop::Triggered, on);
    if on {
        w.schedule(p, s.block(), 4);
    } else if !above {
        new = new.with_bool(Prop::Crafting, false);
    }
    w.set(p, new, flag::CLIENTS);
}

/// `SpongeBlock.tryAbsorbWater`.
pub fn soak(w: &mut World, start: BlockPos) {
    let mut queue = std::collections::VecDeque::from([(start, 0)]);
    let mut seen = rustc_hash::FxHashSet::from_iter([start]);
    let mut n = 0;
    while let Some((p, far)) = queue.pop_front() {
        if p != start {
            let s = w.get(p);
            if !s.is_water() {
                continue;
            }
            if crate::interact::take_fluid(w, p).is_none() {
                if !s.is_liquid_block() {
                    if !matches!(s.kind(), Kind::KelpBlock | Kind::KelpPlantBlock | Kind::SeagrassBlock | Kind::TallSeagrassBlock) {
                        continue;
                    }
                    w.drop_block(s, p);
                }
                w.set_all(p, vs_data::AIR);
            }
        }
        n += 1;
        if n >= 65 {
            break;
        }
        if far < 6 {
            for d in Dir::ALL {
                if seen.insert(p.rel(d)) {
                    queue.push_back((p.rel(d), far + 1));
                }
            }
        }
    }
    if n > 1 {
        w.set(start, default_state(vs_data::ids::block::WET_SPONGE), flag::CLIENTS);
        w.sound(None, start, vs_data::ids::sound::BLOCK_SPONGE_ABSORB, 1.0, 1.0);
    }
}

/// Ice made by frost walker boots.
fn melt(w: &mut World, s: State, p: BlockPos) {
    let same = |w: &World, q: BlockPos| w.get(q).is(s.block());
    let near = |w: &World, most: usize| Dir::ALL.into_iter().filter(|d| same(w, p.rel(*d))).count() < most;
    fn older(w: &mut World, s: State, p: BlockPos) -> bool {
        let age = s.val(Prop::Age);
        if age < 3 {
            w.set(p, s.with(Prop::Age, age + 1), flag::CLIENTS);
            return false;
        }
        grow::melt(w, p);
        true
    }
    let bright = if w.env.dimension == vs_data::Dimension::End { w.block_light(p) } else { w.raw_brightness(p, w.env.sky_darken()) };
    if (w.random(3) == 0 || near(w, 4))
        && bright > 11 - s.val(Prop::Age) as i32 - s.info().dampening as i32
        && older(w, s, p)
    {
        for d in Dir::ALL {
            let q = p.rel(d);
            if same(w, q) && !older(w, w.get(q), q) {
                let n = w.random(21) + 20;
                w.schedule(q, s.block(), n);
            }
        }
        return;
    }
    let n = w.random(21) + 20;
    w.schedule(p, s.block(), n);
}
