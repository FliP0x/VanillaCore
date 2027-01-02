//! What blocks do when a player clicks them.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use super::{container, fire, place, redstone};
use crate::block_entity::{Data, Sign};
use crate::entity::Entity;
use crate::entity::living::Gear;
use crate::entity::physics::Hit;
use crate::interact::{Did, WATER, fill, hint, light, may_build};
use crate::item::Stack;
use crate::loot::Case;
use crate::menu;
use crate::player::Home;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::recipe::{self, Oven};
use crate::update::{Source, flag};
use crate::stats::Stat;
use crate::world::World;
use rustc_hash::FxHashMap;
use std::sync::OnceLock;
use vs_data::ids::{ItemKind, ItemTag, Kind, Prop, block, component, custom_stat, game_event as ev, item, particle, play_out, sound, val};
use vs_data::{AIR, Dimension, State, data, default_state};
use vs_math::random::RandomSource;
use vs_net::Writer;

fn count(s: &mut Stack, creative: bool) {
    if !creative {
        s.shrink(1);
    }
}

/// Which block a flower makes of an empty pot.
fn potted(b: u16) -> Option<u16> {
    static T: OnceLock<FxHashMap<u16, u16>> = OnceLock::new();
    let t = T.get_or_init(|| {
        let pots = data().blocks.iter().enumerate().filter(|b| b.1.kind == Kind::FlowerPotBlock);
        pots.filter_map(|(i, b)| Some((b.other("potted")?, i as u16))).filter(|p| p.0 != AIR.block()).collect()
    });
    t.get(&b).copied()
}

/// `useItemOn` of blocks: a click with something, or nothing, in one hand.
pub fn with_item(e: &mut Entity, w: &mut World, s: State, h: &Hit, off: bool) -> Did {
    use Kind::*;
    let p = h.block;
    let me = e.id;
    let creative = e.creative();
    let held = e.p().inv.hand(off).clone();
    let gear = if off { Gear::OffHand } else { Gear::Hand };
    match s.kind() {
        BeehiveBlock if s.val(Prop::HoneyLevel) >= 5 => {
            if held.is(item::SHEARS) {
                let Some(all) = shorn(e, w, "harvest/beehive", s, p, &held, off) else { return Did::Empty };
                for i in all {
                    w.pop_item(p, i);
                }
                w.sound_at(None, e.pos, sound::BLOCK_BEEHIVE_SHEAR, Source::Blocks, 1.0, 1.0);
                w.notice(ev::SHEAR, p);
                e.wear_down(w, gear, 1);
            } else if held.is(item::GLASS_BOTTLE) {
                w.sound_at(Some(me), e.pos, sound::ITEM_BOTTLE_FILL, Source::Blocks, 1.0, 1.0);
                e.p().inv.hand_mut(off).shrink(1);
                let honey = Stack::new(item::HONEY_BOTTLE, 1);
                if e.p().inv.hand(off).is_empty() { *e.p().inv.hand_mut(off) = honey } else { e.give(w, honey) }
                w.notice(ev::FLUID_PICKUP, p);
            } else {
                return Did::Empty;
            }
            e.count(Stat::used(held.item), 1);
            super::hive::harvested(w, s, p, (me, e.pos));
            Did::Done
        }
        CakeBlock if held.tag(ItemTag::Candles) && s.val(Prop::Bites) == 0 => {
            let Some(b) = data().block_id(&format!("{}_cake", held.info().name)) else { return Did::Empty };
            count(e.p().inv.hand_mut(off), creative);
            w.sound(None, p, sound::BLOCK_CAKE_ADD_CANDLE, 1.0, 1.0);
            w.set_all(p, default_state(b));
            w.notice(ev::BLOCK_CHANGE, p);
            e.count(Stat::used(held.item), 1);
            Did::Done
        }
        CampfireBlock => {
            if !held.is_empty() && recipe::can_smelt(Oven::Campfire, &held) {
                if !place_food(e, w, p, off) {
                    return Did::Quiet;
                }
                e.tick_off(custom_stat::INTERACT_WITH_CAMPFIRE);
                return Did::Told;
            }
            if held.tag(ItemTag::DousesCampfires) && s.on(Prop::Lit) {
                w.level_event(None, 1009, p, 0);
                container::spill_campfire(w, p);
                w.notice(ev::BLOCK_CHANGE, p);
                w.set_all(p, s.with_bool(Prop::Lit, false));
                e.wear_down(w, gear, 1);
                return Did::Done;
            }
            Did::Empty
        }
        CandleBlock if held.is_empty() && may_build(e) && s.on(Prop::Lit) => {
            put_out(w, s, p, Some(me));
            Did::Done
        }
        CandleCakeBlock => {
            if held.is(item::FLINT_AND_STEEL) || held.is(item::FIRE_CHARGE) {
                Did::Pass
            } else if h.at[1] - p.y as f64 > 0.5 && held.is_empty() && s.on(Prop::Lit) {
                put_out(w, s, p, Some(me));
                Did::Done
            } else {
                Did::Empty
            }
        }
        ChiseledBookShelfBlock => {
            if !held.tag(ItemTag::BookshelfBooks) {
                return Did::Empty;
            }
            let Some(i) = slot(h, s, 3, 2) else { return Did::Pass };
            if s.on(SHELF_SLOTS[i]) {
                return Did::Empty;
            }
            let book = held.with_count(1);
            count(e.p().inv.hand_mut(off), creative);
            e.count(Stat::used(held.item), 1);
            let snd = if book.is(item::ENCHANTED_BOOK) {
                sound::BLOCK_CHISELED_BOOKSHELF_INSERT_ENCHANTED
            } else {
                sound::BLOCK_CHISELED_BOOKSHELF_INSERT
            };
            shelf_put(w, p, i, book);
            w.sound(None, p, snd, 1.0, 1.0);
            Did::Done
        }
        ComposterBlock => {
            let l = s.val(Prop::Level);
            if l >= 8 || held.is_empty() || container::compostable(&held).is_none() {
                return Did::Empty;
            }
            if l < 7 {
                let grew = container::compost(Some(&mut *e), w, s, p, &held, false);
                w.level_event(None, 1500, p, grew as i32);
                count(e.p().inv.hand_mut(off), creative);
                e.count(Stat::used(held.item), 1);
            }
            Did::Done
        }
        CopperGolemStatueBlock | WeatheringCopperGolemStatueBlock => {
            let bare = s.kind() == WeatheringCopperGolemStatueBlock;
            if held.tag(ItemTag::Axes) {
                if bare && s.is(block::COPPER_GOLEM_STATUE) {
                    crate::entity::mob::wake_statue(w, p);
                    e.wear_down(w, if off { Gear::OffHand } else { Gear::Hand }, 1);
                    return Did::Done;
                }
                return Did::Pass;
            }
            if bare && held.is(item::HONEYCOMB) {
                return Did::Pass;
            }
            w.sound(None, p, sound::ENTITY_COPPER_GOLEM_BECOME_STATUE, 1.0, 1.0);
            w.set_all(p, cycle(s, Prop::CopperGolemPose));
            w.notice(ev::BLOCK_CHANGE, p);
            Did::Done
        }
        LightBlock => {
            if e.creative() && e.player().is_some_and(|p| p.operator) {
                w.set(p, s.with(Prop::Level, (s.val(Prop::Level) + 1) % 16), flag::CLIENTS);
                return Did::Told;
            }
            Did::Quiet
        }
        DecoratedPotBlock => fill_pot(e, w, p, off, &held),
        FlowerPotBlock => {
            let Some(b) = (!held.is_empty()).then(|| held.info().block).flatten().and_then(potted) else { return Did::Empty };
            if s.block() != block::FLOWER_POT {
                return Did::Quiet;
            }
            if !w.rare_ok(Some(&mut *e), Rare::Pot, |w, _| rare::with_item(Event { number: 1.0, ..rare::at(w, p) }, &held)) {
                crate::menu::resend(e, w);
                return Did::Fail;
            }
            w.set_all(p, default_state(b));
            w.notice(ev::BLOCK_CHANGE, p);
            count(e.p().inv.hand_mut(off), creative);
            e.tick_off(custom_stat::POT_FLOWER);
            Did::Done
        }
        JukeboxBlock => {
            if s.on(Prop::HasRecord) || container::disc(&held).is_none() {
                return Did::Empty;
            }
            let disc = held.with_count(1);
            count(e.p().inv.hand_mut(off), creative);
            w.set_holder_slot(container::Holder::Block(p), 0, disc);
            e.tick_off(custom_stat::PLAY_RECORD);
            Did::Done
        }
        LecternBlock => {
            if s.on(Prop::HasBook) {
                Did::Empty
            } else if held.tag(ItemTag::LecternBooks) {
                let mut book = held.with_count(1);
                if rare::on(Rare::BookPut) {
                    match w.rare(Some(&mut *e), Rare::BookPut, rare::with_item(rare::at(w, p), &book)) {
                        Some(ev) => book = rare::item_of(&ev),
                        None => return Did::Fail,
                    }
                }
                count(e.p().inv.hand_mut(off), creative);
                if let Some(Data::Items(i)) = w.block_entity(p).map(|b| &mut b.data) {
                    i.slots[0] = book;
                    i.work = crate::block_entity::Work::Book { page: 0 };
                }
                menu::set_book(w, p, true);
                w.sound(None, p, sound::ITEM_BOOK_PUT, 1.0, 1.0);
                Did::Done
            } else if held.is_empty() && !off {
                Did::Pass
            } else {
                Did::Empty
            }
        }
        NoteBlock if held.tag(ItemTag::NoteblockTopInstruments) && h.face == Dir::Up => Did::Pass,
        PumpkinBlock if held.is(item::SHEARS) => {
            let d = if h.face.is_horizontal() { h.face } else { Dir::from_yaw(e.yaw).opposite() };
            let (dx, _, dz) = d.offset();
            let (dx, dz) = (dx as f64, dz as f64);
            let Some(all) = shorn(e, w, "carve/pumpkin", s, p, &held, off) else { return Did::Pass };
            for i in all {
                let at = [p.x as f64 + 0.5 + dx * 0.65, p.y as f64 + 0.1, p.z as f64 + 0.5 + dz * 0.65];
                let v = [0.05 * dx + w.rng.next_double() * 0.02, 0.05, 0.05 * dz + w.rng.next_double() * 0.02];
                w.drop_item(at, v, i, 0);
            }
            w.sound(None, p, sound::BLOCK_PUMPKIN_CARVE, 1.0, 1.0);
            w.set(p, default_state(block::CARVED_PUMPKIN).with(Prop::Facing, d.id()), flag::ALL | 8);
            w.notice(ev::SHEAR, p);
            e.wear_down(w, gear, 1);
            e.count(Stat::used(item::SHEARS), 1);
            Did::Done
        }
        RedStoneOreBlock => {
            crate::dig::light_ore(w, s, p);
            let places = !held.is_empty() && held.info().block.is_some() && {
                let c = place::Place::new(w, p, h.face, h.at, h.inside, (e.yaw, e.pitch), e.flags.sneaking, held.item);
                c.can_place(w)
            };
            if places { Did::Pass } else { Did::Done }
        }
        RespawnAnchorBlock => {
            let more = s.val(Prop::Charges) < 4;
            if held.is(item::GLOWSTONE) && more {
                charge_anchor(w, s, p);
                count(e.p().inv.hand_mut(off), creative);
                Did::Done
            } else if !off && more && e.p().inv.hand(true).is(item::GLOWSTONE) {
                Did::Pass
            } else {
                Did::Empty
            }
        }
        ShelfBlock if off => Did::Pass,
        ShelfBlock => use_shelf(e, w, s, h),
        StandingSignBlock | WallSignBlock => use_sign(e, w, s, p, off, &held),
        CeilingHangingSignBlock | WallHangingSignBlock => {
            // Another hanging sign can be hung below or beside this one.
            let chain = held.info().kind == ItemKind::HangingSignItem
                && match s.kind() {
                    CeilingHangingSignBlock => h.face == Dir::Down,
                    _ => h.face.axis() != Dir::from_id(s.val(Prop::Facing)).axis() && h.face.is_horizontal() || h.face == Dir::Down,
                };
            if !held.is_empty() && chain { Did::Pass } else { use_sign(e, w, s, p, off, &held) }
        }
        SweetBerryBushBlock if s.val(Prop::Age) < 3 && held.is(item::BONE_MEAL) => Did::Pass,
        VaultBlock => super::trial::insert_key(e, w, s, p, off),
        TntBlock if held.is(item::FLINT_AND_STEEL) || held.is(item::FIRE_CHARGE) => {
            if !rare::because("player", || w.prime(p, Some(me))) {
                hint(e, "block.minecraft.tnt.disabled");
                return Did::Pass;
            }
            w.set(p, AIR, flag::ALL | 8);
            if held.is(item::FLINT_AND_STEEL) {
                e.wear_down(w, gear, 1);
                crate::interact::flint_sound(w, p, crate::update::Source::Players);
            } else {
                count(e.p().inv.hand_mut(off), creative);
                crate::interact::charge_sound(w, p);
            }
            e.count(Stat::used(held.item), 1);
            Did::Done
        }
        CauldronBlock | LayeredCauldronBlock | LavaCauldronBlock => cauldron(e, w, s, p, off, &held),
        _ => Did::Empty,
    }
}

/// On which side of a door the other half of a double door would be.
fn leaf_side(s: State) -> Dir {
    let f = Dir::from_id(s.val(Prop::Facing));
    if s.val(Prop::Hinge) == val::LEFT { f.clockwise() } else { f.clockwise().opposite() }
}

/// `useWithoutItem`: a click that is not about the item in hand.
pub fn bare(e: &mut Entity, w: &mut World, s: State, h: &Hit) -> Did {
    use Kind::*;
    let p = h.block;
    let me = Some(e.id);
    match s.kind() {
        BedBlock | StrawBedBlock => use_bed(e, w, s, p),
        BellBlock => {
            if !ring_if_hit(w, s, h) {
                return Did::Pass;
            }
            e.tick_off(custom_stat::BELL_RING);
            Did::Done
        }
        ButtonBlock => {
            if s.on(Prop::Powered) {
                return Did::Quiet;
            }
            redstone::press_button(w, s, p, me);
            Did::Done
        }
        FenceBlock => if crate::entity::lead::tie_to(w, p, e) { Did::Told } else { Did::Pass },
        CakeBlock => eat_cake(e, w, s, p),
        CandleCakeBlock => {
            let d = eat_cake(e, w, default_state(block::CAKE), p);
            if d == Did::Done {
                w.drop_block(s, p);
            }
            d
        }
        CaveVinesBlock | CaveVinesPlantBlock => {
            if !s.on(Prop::Berries) {
                return Did::Pass;
            }
            let Some(all) = harvest(e, w, "harvest/cave_vine", s, p) else { return Did::Fail };
            for i in all {
                w.pop_item(p, i);
            }
            let pitch = crate::dig::between(w, 0.8, 1.2);
            w.sound(None, p, sound::BLOCK_CAVE_VINES_PICK_BERRIES, 1.0, pitch);
            w.set(p, s.with_bool(Prop::Berries, false), flag::CLIENTS);
            w.notice(ev::BLOCK_CHANGE, p);
            Did::Done
        }
        ChiseledBookShelfBlock => {
            let Some(i) = slot(h, s, 3, 2) else { return Did::Pass };
            if !s.on(SHELF_SLOTS[i]) {
                return Did::Quiet;
            }
            let book = shelf_put(w, p, i, Stack::EMPTY);
            let snd = if book.is(item::ENCHANTED_BOOK) {
                sound::BLOCK_CHISELED_BOOKSHELF_PICKUP_ENCHANTED
            } else {
                sound::BLOCK_CHISELED_BOOKSHELF_PICKUP
            };
            w.sound(None, p, snd, 1.0, 1.0);
            e.give(w, book);
            Did::Done
        }
        ComparatorBlock => {
            if !may_build(e) {
                return Did::Pass;
            }
            let s = cycle(s, Prop::Mode);
            let pitch = if s.val(Prop::Mode) == val::SUBTRACT { 0.55 } else { 0.5 };
            w.sound(me, p, sound::BLOCK_COMPARATOR_CLICK, 0.3, pitch);
            w.set(p, s, flag::CLIENTS);
            if w.get(p).is(s.block()) {
                redstone::comparator_tick(w, s, p);
            }
            Did::Done
        }
        ComposterBlock if s.val(Prop::Level) == 8 => {
            container::harvest_composter(w, p);
            Did::Done
        }
        DaylightDetectorBlock => {
            if !may_build(e) {
                return Did::Pass;
            }
            let s = cycle(s, Prop::Inverted);
            w.set(p, s, flag::CLIENTS);
            w.notice(ev::BLOCK_CHANGE, p);
            redstone::daylight(w, s, p);
            Did::Done
        }
        DecoratedPotBlock => {
            w.sound(None, p, sound::BLOCK_DECORATED_POT_INSERT_FAIL, 1.0, 1.0);
            w.event(p, s.block(), 1, 1);
            w.notice(ev::BLOCK_CHANGE, p);
            Did::Done
        }
        DoorBlock | WeatheringCopperDoorBlock => {
            if !s.block_info().sounds.by_hand {
                return Did::Pass;
            }
            let other = Some(p.rel(leaf_side(s))).filter(|q| {
                let t = w.get(*q);
                // The other one mirrors this one, and both are open or both are closed.
                let pair = t.is(s.block()) && [Prop::Facing, Prop::Half, Prop::Open].iter().all(|k| t.val(*k) == s.val(*k)) && t.val(Prop::Hinge) != s.val(Prop::Hinge);
                pair && w.env.set.double_doors && !e.flags.sneaking && (!w.protected(*q, e.uuid) || w.may_open(*q, e.uuid))
            });
            for (p, by) in [(Some(p), me), (other, None)] {
                let Some(p) = p else { continue };
                let s = cycle(w.get(p), Prop::Open);
                w.set(p, s, flag::CLIENTS | 8);
                redstone::announce_open(w, s, p, s.on(Prop::Open), by);
            }
            Did::Done
        }
        TrapDoorBlock | WeatheringCopperTrapDoorBlock => {
            if !s.block_info().sounds.by_hand {
                return Did::Pass;
            }
            let s = cycle(s, Prop::Open);
            w.set(p, s, flag::CLIENTS);
            if s.is_water() {
                w.schedule_water(p);
            }
            redstone::announce_open(w, s, p, s.on(Prop::Open), me);
            Did::Done
        }
        FenceGateBlock => {
            let mut s = s;
            if !s.on(Prop::Open) {
                let d = Dir::from_yaw(e.yaw);
                if s.val(Prop::Facing) == d.opposite().id() {
                    s = s.with(Prop::Facing, d.id());
                }
            }
            let s = cycle(s, Prop::Open);
            w.set(p, s, flag::CLIENTS | 8);
            let t = &s.block_info().sounds;
            let pitch = w.rng.next_float() * 0.1 + 0.9;
            w.sound(me, p, if s.on(Prop::Open) { t.open } else { t.close }, 1.0, pitch);
            w.notice(if s.on(Prop::Open) { ev::BLOCK_OPEN } else { ev::BLOCK_CLOSE }, p);
            Did::Done
        }
        DragonEggBlock => {
            crate::interact::egg_escapes(w, s, p);
            Did::Done
        }
        FlowerPotBlock => {
            if s.block() == block::FLOWER_POT {
                return Did::Quiet;
            }
            if let Some(b) = s.block_info().other("potted") {
                let plant = Stack::new(data().blocks[b as usize].item, 1);
                if !w.rare_ok(Some(&mut *e), Rare::Pot, |w, _| rare::with_item(rare::at(w, p), &plant)) {
                    return Did::Fail;
                }
                e.give(w, plant);
            }
            w.set_all(p, default_state(block::FLOWER_POT));
            w.notice(ev::BLOCK_CHANGE, p);
            Did::Done
        }
        JukeboxBlock => {
            if !s.on(Prop::HasRecord) {
                return Did::Pass;
            }
            container::eject_disc(w, p);
            Did::Done
        }
        LecternBlock if !s.on(Prop::HasBook) => Did::Quiet,
        LeverBlock => {
            redstone::pull_lever(w, s, p, None);
            Did::Done
        }
        NoteBlock => {
            let s = cycle(s, Prop::Note);
            w.set_all(p, s);
            redstone::play_note(w, s, p);
            e.tick_off(custom_stat::TUNE_NOTEBLOCK);
            Did::Done
        }
        RedstoneWireBlock => {
            if !may_build(e) {
                return Did::Pass;
            }
            if super::wire::click(w, s, p) { Did::Done } else { Did::Pass }
        }
        RepeaterBlock => {
            if !may_build(e) {
                return Did::Pass;
            }
            w.set_all(p, cycle(s, Prop::Delay));
            Did::Done
        }
        RespawnAnchorBlock => {
            if s.val(Prop::Charges) == 0 {
                return Did::Pass;
            }
            if w.env.dimension.kind() == Dimension::Nether {
                let home = Home { world: Dimension::Nether, at: p, yaw: 0.0, forced: false };
                let player = e.p();
                if player.respawn.is_none_or(|r| (r.world, r.at) != (home.world, p)) {
                    let Some(home) = may_live(e, w, home, "respawn_anchor") else { return Did::Done };
                    let player = e.p();
                    player.tell(menu::text("block.minecraft.set_spawn"));
                    player.respawn = Some(home);
                    w.sound(None, p, sound::BLOCK_RESPAWN_ANCHOR_SET_SPAWN, 1.0, 1.0);
                }
                return Did::Told;
            }
            w.remove(p, false);
            let flows = |q: BlockPos| {
                let s = w.get(q);
                s.is_water() && (s.is_source() || s.info().fluid_amount >= 2 && !w.get(q.rel(Dir::Down)).is_water())
            };
            let wet = Dir::HORIZONTAL.into_iter().any(|d| flows(p.rel(d))) || w.get(p.rel(Dir::Up)).is_water();
            w.explode_respawn_point(p, wet);
            Did::Told
        }
        StandingSignBlock | WallSignBlock | CeilingHangingSignBlock | WallHangingSignBlock => {
            let side = facing_side(w, s, p, e);
            let me = e.id;
            let Some(Data::Sign(t)) = w.block_data(p) else { return Did::Pass };
            if t.waxed {
                let hanging = matches!(s.kind(), CeilingHangingSignBlock | WallHangingSignBlock);
                let snd = if hanging { sound::BLOCK_HANGING_SIGN_WAXED_INTERACT_FAIL } else { sound::BLOCK_SIGN_WAXED_INTERACT_FAIL };
                w.sound(None, p, snd, 1.0, 1.0);
                return Did::Told;
            }
            if someone_edits(w, t, me, p) || !may_build(e) {
                return Did::Pass;
            }
            edit_sign(e, w, p, side, "interact");
            Did::Told
        }
        SweetBerryBushBlock if s.val(Prop::Age) > 1 => {
            let Some(all) = harvest(e, w, "harvest/sweet_berry_bush", s, p) else { return Did::Fail };
            for i in all {
                w.pop_item(p, i);
            }
            let pitch = 0.8 + w.rng.next_float() * 0.4;
            w.sound(None, p, sound::BLOCK_SWEET_BERRY_BUSH_PICK_BERRIES, 1.0, pitch);
            w.set(p, s.with(Prop::Age, 1), flag::CLIENTS);
            w.notice(ev::BLOCK_CHANGE, p);
            Did::Done
        }
        _ => if menu::open_block(e, w, p) { Did::Done } else { Did::Pass },
    }
}

/// What somebody picks, unless a plugin keeps them from it.
fn harvest(e: &mut Entity, w: &mut World, name: &str, s: State, p: BlockPos) -> Option<Vec<Stack>> {
    let all = table(w, name, s, p, None);
    if !rare::on(Rare::Harvest) {
        return Some(all);
    }
    let ev = Event { data: rare::pack(&all), ..rare::at(w, p) };
    w.rare(Some(e), Rare::Harvest, ev).map(|ev| crate::paper::unpack_items(&ev.data))
}

/// What shears get out of a block, unless a plugin keeps it.
fn shorn(e: &mut Entity, w: &mut World, name: &str, s: State, p: BlockPos, held: &Stack, off: bool) -> Option<Vec<Stack>> {
    let all = table(w, name, s, p, Some(held));
    if !rare::on(Rare::ShearBlock) {
        return Some(all);
    }
    let ev = Event { data: rare::pack(&all), screen: crate::plugins::hand(off), ..rare::with_item(rare::at(w, p), held) };
    w.rare(Some(e), Rare::ShearBlock, ev).map(|ev| crate::paper::unpack_items(&ev.data))
}

const SHELF_SLOTS: [Prop; 6] =
    [Prop::Slot0Occupied, Prop::Slot1Occupied, Prop::Slot2Occupied, Prop::Slot3Occupied, Prop::Slot4Occupied, Prop::Slot5Occupied];

/// The next value of a property, starting over after the last.
pub fn cycle(s: State, p: Prop) -> State {
    s.cycle(p)
}

pub fn table(w: &mut World, name: &str, s: State, p: BlockPos, tool: Option<&Stack>) -> Vec<Stack> {
    w.loot(name, &Case { state: s, pos: p, tool, ..Case::default() })
}

/// Puts out a candle.
pub fn put_out(w: &mut World, s: State, p: BlockPos, by: Option<i32>) {
    w.set(p, s.with_bool(Prop::Lit, false), flag::ALL | 8);
    w.sound(None, p, sound::BLOCK_CANDLE_EXTINGUISH, 1.0, 1.0);
    w.notice_from(ev::BLOCK_CHANGE, p.center(), by);
}

fn eat_cake(e: &mut Entity, w: &mut World, s: State, p: BlockPos) -> Did {
    if !crate::interact::hungry(e, false) {
        return Did::Pass;
    }
    e.tick_off(custom_stat::EAT_CAKE_SLICE);
    // The second number is a factor: saturation is food times this times two.
    e.p().food.eat(2, 2.0 * 0.1 * 2.0);
    w.notice(ev::EAT, p);
    if s.val(Prop::Bites) < 6 {
        w.set_all(p, s.with(Prop::Bites, s.val(Prop::Bites) + 1));
    } else {
        w.remove(p, false);
        w.notice(ev::BLOCK_DESTROY, p);
    }
    Did::Done
}

/// `SelectableSlotContainer.getHitSlot`.
fn slot(h: &Hit, s: State, columns: i32, rows: i32) -> Option<usize> {
    let f = Dir::from_id(s.val(Prop::Facing));
    if f != h.face {
        return None;
    }
    let c = h.block.rel(f).corner();
    let (x, y, z) = (h.at[0] - c[0], h.at[1] - c[1], h.at[2] - c[2]);
    let x = match f {
        Dir::North => 1.0 - x,
        Dir::South => x,
        Dir::West => z,
        Dir::East => 1.0 - z,
        _ => return None,
    } as f32;
    let part = |v: f32, n: i32| ((v * 16.0 / (16.0 / n as f32)).floor() as i32).clamp(0, n - 1);
    Some((part(x, columns) + part(1.0 - y as f32, rows) * columns) as usize)
}

/// Changes one place of a chiseled bookshelf and shows it in the block's state.
fn shelf_put(w: &mut World, p: BlockPos, i: usize, book: Stack) -> Stack {
    let mut old = Stack::EMPTY;
    if let Some(slots) = w.block_entity(p).and_then(|b| b.data.items_mut()) {
        old = std::mem::replace(&mut slots.slots[i], book);
    }
    container::shelf_changed(w, p, i);
    old
}

fn place_food(e: &mut Entity, w: &mut World, p: BlockPos, off: bool) -> bool {
    let creative = e.creative();
    let held = e.p().inv.hand(off).with_count(1);
    if !container::campfire_put(w, p, held) {
        return false;
    }
    count(e.p().inv.hand_mut(off), creative);
    true
}

fn fill_pot(e: &mut Entity, w: &mut World, p: BlockPos, off: bool, held: &Stack) -> Did {
    let creative = e.creative();
    let b = w.get(p).block();
    let Some(items) = w.block_entity(p).and_then(|b| b.data.items_mut()) else { return Did::Pass };
    let pot = &mut items.slots[0];
    if held.is_empty() || !pot.is_empty() && (!pot.same(held) || pot.count >= pot.max_stack()) {
        return Did::Empty;
    }
    if pot.is_empty() { *pot = held.with_count(1) } else { pot.count += 1 }
    let part = pot.count as f32 / pot.max_stack() as f32;
    e.count(Stat::used(held.item), 1);
    count(e.p().inv.hand_mut(off), creative);
    w.event(p, b, 1, 0);
    w.sound(None, p, sound::BLOCK_DECORATED_POT_INSERT, 1.0, 0.7 + 0.5 * part);
    let c = p.corner();
    w.particles(particle::DUST_PLUME, [c[0] + 0.5, c[1] + 1.2, c[2] + 0.5], 7, [0.0; 3], 0.0);
    w.block_entity_changed(p);
    w.notice(ev::BLOCK_CHANGE, p);
    Did::Done
}

pub fn charge_anchor(w: &mut World, s: State, p: BlockPos) {
    w.set_all(p, s.with(Prop::Charges, s.val(Prop::Charges) + 1));
    w.notice(ev::BLOCK_CHANGE, p);
    w.sound(None, p, sound::BLOCK_RESPAWN_ANCHOR_CHARGE, 1.0, 1.0);
}

fn use_shelf(e: &mut Entity, w: &mut World, s: State, h: &Hit) -> Did {
    let p = h.block;
    let Some(i) = slot(h, s, 3, 1) else { return Did::Pass };
    let creative = e.creative();
    if !s.on(Prop::Powered) {
        let held = e.p().inv.hand(false).clone();
        let Some(items) = w.block_entity(p).and_then(|b| b.data.items_mut()) else { return Did::Pass };
        let old = std::mem::replace(&mut items.slots[i], held.clone());
        let took = !old.is_empty();
        *e.p().inv.hand_mut(false) = if creative && !took { held.clone() } else { old };
        w.block_entity_changed(p);
        w.show_block_entity(p);
        w.notice_alone(ev::ITEM_INTERACT_FINISH, p);
        let snd = match (took, held.is_empty()) {
            (true, true) => sound::BLOCK_SHELF_TAKE_ITEM,
            (true, false) => sound::BLOCK_SHELF_SINGLE_SWAP,
            (false, true) => return Did::Pass,
            _ => sound::BLOCK_SHELF_PLACE_ITEM,
        };
        w.sound(None, p, snd, 1.0, 1.0);
        return Did::Told;
    }
    let row = connected_shelves(w, s, p);
    let mut any = false;
    for (n, q) in row.iter().enumerate() {
        for i in 0..3 {
            let at = 9 - (row.len() - n) * 3 + i;
            let mine = e.p().inv.slots[at].take();
            let Some(items) = w.block_entity(*q).and_then(|b| b.data.items_mut()) else {
                e.p().inv.slots[at] = mine;
                continue;
            };
            any |= !mine.is_empty() || !items.slots[i].is_empty();
            e.p().inv.slots[at] = std::mem::replace(&mut items.slots[i], mine);
        }
        w.block_entity_changed(*q);
        w.show_block_entity(*q);
        w.notice_alone(ev::ENTITY_INTERACT, *q);
    }
    if !any {
        return Did::Quiet;
    }
    w.sound(None, p, sound::BLOCK_SHELF_MULTI_SWAP, 1.0, 1.0);
    Did::Told
}

/// The powered shelves that form one row with this one, from left to right.
fn connected_shelves(w: &World, s: State, p: BlockPos) -> Vec<BlockPos> {
    let f = Dir::from_id(s.val(Prop::Facing));
    let left = f.clockwise();
    let same = |q: BlockPos| {
        let o = w.get(q);
        o.kind() == Kind::ShelfBlock && o.on(Prop::Powered) && o.val(Prop::Facing) == s.val(Prop::Facing)
    };
    let mut out = vec![p];
    for (d, end) in [(left, val::LEFT), (left.opposite(), val::RIGHT)] {
        let mut q = p;
        for _ in 0..2 {
            q = q.rel(d);
            if !same(q) {
                break;
            }
            let part = w.get(q).val(Prop::SideChain);
            if part == end || part == val::CENTER {
                if d == left { out.insert(0, q) } else { out.push(q) }
            }
            if part != val::CENTER {
                break;
            }
        }
    }
    out
}

// ---- bells ----

pub fn ring_if_hit(w: &mut World, s: State, h: &Hit) -> bool {
    let y = h.at[1] - h.block.y as f64;
    if !h.face.is_horizontal() || y > 0.8124f32 as f64 {
        return false;
    }
    let along = Dir::from_id(s.val(Prop::Facing)).axis() == h.face.axis();
    let good = match s.val(Prop::Attachment) {
        val::FLOOR => along,
        val::CEILING => true,
        _ => !along,
    };
    if good {
        redstone::ring(w, s, h.block, h.face);
    }
    good
}

// ---- signs ----

/// Which side of a sign a player stands at: 0 for the front.
fn facing_side(w: &World, s: State, p: BlockPos, e: &Entity) -> usize {
    let mut c = [0.5, 0.5];
    if s.kind() == Kind::WallSignBlock {
        let (dx, _, dz) = Dir::from_id(s.val(Prop::Facing)).offset();
        let mut parts = Vec::new();
        w.outline_parts(s, p, &mut parts);
        if let Some(b) = parts.first() {
            c = [(b[0] + b[3]) / 2.0 - p.x as f64, (b[2] + b[5]) / 2.0 - p.z as f64];
        } else {
            c = [0.5 - dx as f64 * 0.4375, 0.5 - dz as f64 * 0.4375];
        }
    }
    let (x, z) = (e.pos[0] - (p.x as f64 + c[0]), e.pos[2] - (p.z as f64 + c[1]));
    let turn = match s.get(Prop::Rotation) {
        Some(r) => r as f32 * 22.5,
        None => Dir::from_id(s.val(Prop::Facing)).yaw(),
    };
    let to = (vs_math::mth::atan2(z, x) * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32 - 90.0;
    (crate::player::wrap_degrees(to - turn).abs() > 90.0) as usize
}

fn someone_edits(w: &World, t: &Sign, me: i32, p: BlockPos) -> bool {
    // An editor who left or walked away no longer counts.
    t.editor.is_some_and(|o| o != me && w.entities.get(o).is_some_and(|o| o.reaches(p, 4.0)))
}

pub fn edit_sign(e: &mut Entity, w: &mut World, p: BlockPos, side: usize, why: &str) {
    if !w.rare_ok(Some(&mut *e), Rare::OpenSign, |w, _| Event { screen: if side == 0 { "front" } else { "back" }.into(), list: vec![why.into()], ..rare::at(w, p) }) {
        return;
    }
    let me = e.id;
    if let Some(Data::Sign(t)) = w.block_entity(p).map(|b| &mut b.data) {
        t.editor = Some(me);
    }
    crate::dig::resend(e, w, p);
    let mut o = Writer::packet(play_out::OPEN_SIGN_EDITOR);
    // On the wire the front is 1.
    o.pos(p.x, p.y, p.z).varint(1 - side as i32);
    e.p().send(&o);
}

fn use_sign(e: &mut Entity, w: &mut World, s: State, p: BlockPos, off: bool, held: &Stack) -> Did {
    let me = e.id;
    let dye = menu::dye_of(held);
    let tool = dye.is_some() || held.is(item::GLOW_INK_SAC) || held.is(item::INK_SAC) || held.is(item::HONEYCOMB);
    let side = facing_side(w, s, p, e);
    let Some(Data::Sign(t)) = w.block_data(p) else { return Did::Pass };
    let text = &t.sides[side];
    let blank = text.lines.iter().all(|l| l.as_str() == Some(""));
    let busy = someone_edits(w, t, me, p);
    if !tool || !may_build(e) || t.waxed || busy || blank && !held.is(item::HONEYCOMB) {
        return Did::Empty;
    }
    let creative = e.creative();
    let Some(Data::Sign(t)) = w.block_entity(p).map(|b| &mut b.data) else { return Did::Pass };
    let text = &mut t.sides[side];
    let (changed, snd) = if let Some(d) = dye {
        let c = menu::COLOURS[d as usize];
        (std::mem::replace(&mut text.color, c.to_owned()) != c, sound::ITEM_DYE_USE)
    } else if held.is(item::HONEYCOMB) {
        (!std::mem::replace(&mut t.waxed, true), sound::ITEM_HONEYCOMB_WAX_ON)
    } else {
        let on = held.is(item::GLOW_INK_SAC);
        (std::mem::replace(&mut text.glowing, on) != on, if on { sound::ITEM_GLOW_INK_SAC_USE } else { sound::ITEM_INK_SAC_USE })
    };
    if !changed {
        return Did::Empty;
    }
    if held.is(item::HONEYCOMB) {
        w.level_event(None, 3003, p, 0);
    }
    w.sound(None, p, snd, 1.0, 1.0);
    w.notice(ev::BLOCK_CHANGE, p);
    w.show_block_entity(p);
    count(e.p().inv.hand_mut(off), creative);
    e.count(Stat::used(held.item), 1);
    Did::Done
}

// ---- beds ----

fn use_bed(e: &mut Entity, w: &mut World, mut s: State, mut p: BlockPos) -> Did {
    let f = Dir::from_id(s.val(Prop::Facing));
    let head = s.val(Prop::Part) == val::HEAD;
    let q = p.rel(if head { f.opposite() } else { f });
    let o = w.get(q);
    if !o.is(s.block()) || o.val(Prop::Part) == s.val(Prop::Part) {
        return Did::Quiet;
    }
    if !head {
        (p, s) = (q, o);
    }
    if w.env.dimension.kind() != Dimension::Overworld {
        // Beds are not made for other dimensions.
        if s.kind() == Kind::StrawBedBlock {
            w.destroy(p, false);
            return Did::Told;
        }
        w.remove(p, false);
        let foot = p.rel(f.opposite());
        if w.get(foot).is(s.block()) {
            w.remove(foot, false);
        }
        w.explode_respawn_point(p, false);
        return Did::Told;
    }
    if s.on(Prop::Occupied) {
        if !crate::entity::mob::kick_out_of_bed(w, p) {
            hint(e, "block.minecraft.bed.occupied");
        }
        return Did::Told;
    }
    if e.living.as_ref().is_none_or(|l| l.sleeping.is_some()) || e.is_dead() {
        return Did::Told;
    }
    let near = |b: BlockPos| {
        let c = b.corner();
        (e.pos[0] - c[0] - 0.5).abs() <= 3.0 && (e.pos[1] - c[1]).abs() <= 2.0 && (e.pos[2] - c[2] - 0.5).abs() <= 3.0
    };
    if !near(p) && !near(p.rel(f.opposite())) {
        hint(e, "block.minecraft.bed.too_far_away");
        return Did::Told;
    }
    let up = p.rel(Dir::Up);
    if w.get(up).suffocates() || w.get(up.rel(f.opposite())).suffocates() {
        hint(e, "block.minecraft.bed.obstructed");
        return Did::Told;
    }
    let yaw = e.yaw;
    let player = e.p();
    if s.kind() == Kind::BedBlock {
        let mut home = Home { world: Dimension::Overworld, at: p, yaw, forced: false };
        if player.respawn.is_none_or(|r| (r.world, r.at) != (home.world, p)) {
            let Some(new) = may_live(e, w, home, "bed") else { return Did::Told };
            home = new;
            e.p().tell(menu::text("block.minecraft.set_spawn"));
        }
        e.p().respawn = Some(home);
    }
    if !w.env.is_dark() && !w.env.thundering {
        hint(e, "block.minecraft.bed.no_sleep");
        return Did::Told;
    }
    if !e.creative() {
        let c = p.corner();
        let area = [c[0] - 7.5, c[1] - 5.0, c[2] - 7.5, c[0] + 8.5, c[1] + 5.0, c[2] + 8.5];
        if w.entities.any(&area, |o| crate::entity::mob::keeps_awake(o, e.id)) {
            hint(e, "block.minecraft.bed.not_safe");
            return Did::Told;
        }
    }
    if !crate::plugins::allow_at(e, w, vs_plugin::kit::On::Sleep, p) {
        return Did::Told;
    }
    crate::interact::fall_asleep(e, w, p);
    Did::Told
}

// ---- cauldrons ----

/// What somebody with this in the hand makes of a cauldron, and how plugins call it.
fn cauldron_after(s: State, held: &Stack, water: bool, full: bool, covered: bool) -> Option<(State, &'static str)> {
    let top = |b| default_state(b).with(Prop::Level, 3);
    let left = s.get(Prop::Level).unwrap_or(1) - 1;
    let lower = if left == 0 { default_state(block::CAULDRON) } else { s.with(Prop::Level, left) };
    Some(match held.item {
        item::WATER_BUCKET => (top(block::WATER_CAULDRON), "bucket_empty"),
        item::LAVA_BUCKET if !covered => (default_state(block::LAVA_CAULDRON), "bucket_empty"),
        item::POWDER_SNOW_BUCKET if !covered => (top(block::POWDER_SNOW_CAULDRON), "bucket_empty"),
        item::BUCKET if full => (default_state(block::CAULDRON), "bucket_fill"),
        item::GLASS_BOTTLE if water => (lower, "bottle_fill"),
        item::POTION if held.potion() == Some(WATER) && s.is(block::CAULDRON) => (default_state(block::WATER_CAULDRON), "bottle_empty"),
        item::POTION if held.potion() == Some(WATER) && water && !full => (s.with(Prop::Level, s.val(Prop::Level) + 1), "bottle_empty"),
        _ if water && held.tag(ItemTag::CauldronCanRemoveDye) && held.get(component::DYED_COLOR).is_some() => (lower, "armor_wash"),
        _ if water && held.info().kind == ItemKind::BannerItem && menu::without_last_pattern(held).is_some() => (lower, "banner_wash"),
        i if water && i != item::SHULKER_BOX && held.info().block.is_some_and(|b| default_state(b).kind() == Kind::ShulkerBoxBlock) => (lower, "shulker_wash"),
        _ => return None,
    })
}

/// Lowers what is in a cauldron by one level.
fn cauldron(e: &mut Entity, w: &mut World, s: State, p: BlockPos, off: bool, held: &Stack) -> Did {
    if held.is_empty() {
        return Did::Empty;
    }
    let b = s.block();
    let water = b == block::WATER_CAULDRON;
    let full = b == block::LAVA_CAULDRON || s.get(Prop::Level) == Some(3);
    let bucket = |i| Stack::new(i, 1);
    let top = |b| default_state(b).with(Prop::Level, 3);
    let covered = w.get(p.rel(Dir::Up)).is_water();
    if rare::on(Rare::Cauldron)
        && let Some((to, why)) = cauldron_after(s, held, water, full, covered)
        && !w.rare_ok(Some(&mut *e), Rare::Cauldron, |w, _| Event { list: vec![why.into()], ..rare::becomes(w, p, to) })
    {
        crate::menu::resend(e, w);
        return Did::Fail;
    }
    let mut swap = |w: &mut World, to: State, give: Stack, snd: u16| {
        fill(e, w, off, give, true);
        w.set_all(p, to);
        w.sound(None, p, snd, 1.0, 1.0);
        let empties = matches!(held.item, item::BUCKET | item::GLASS_BOTTLE);
        let fills = matches!(held.item, item::WATER_BUCKET | item::LAVA_BUCKET | item::POWDER_SNOW_BUCKET);
        e.tick_off(if fills { custom_stat::FILL_CAULDRON } else { custom_stat::USE_CAULDRON });
        e.count(Stat::used(held.item), 1);
        w.notice_alone(if empties { ev::FLUID_PICKUP } else { ev::FLUID_PLACE }, p);
        Did::Done
    };
    match held.item {
        item::WATER_BUCKET => swap(w, top(block::WATER_CAULDRON), bucket(item::BUCKET), sound::ITEM_BUCKET_EMPTY),
        item::LAVA_BUCKET | item::POWDER_SNOW_BUCKET if covered => Did::Quiet,
        item::LAVA_BUCKET => swap(w, default_state(block::LAVA_CAULDRON), bucket(item::BUCKET), sound::ITEM_BUCKET_EMPTY_LAVA),
        item::POWDER_SNOW_BUCKET => {
            swap(w, top(block::POWDER_SNOW_CAULDRON), bucket(item::BUCKET), sound::ITEM_BUCKET_EMPTY_POWDER_SNOW)
        }
        item::BUCKET if full => {
            let (to, snd) = match b {
                block::WATER_CAULDRON => (item::WATER_BUCKET, sound::ITEM_BUCKET_FILL),
                block::LAVA_CAULDRON => (item::LAVA_BUCKET, sound::ITEM_BUCKET_FILL_LAVA),
                _ => (item::POWDER_SNOW_BUCKET, sound::ITEM_BUCKET_FILL_POWDER_SNOW),
            };
            swap(w, default_state(block::CAULDRON), bucket(to), snd)
        }
        item::GLASS_BOTTLE if water => {
            fill(e, w, off, bucket(item::POTION).with_potion(WATER), true);
            e.tick_off(custom_stat::USE_CAULDRON);
            e.count(Stat::used(item::GLASS_BOTTLE), 1);
            super::contact::lower_cauldron(w, s, p);
            w.sound(None, p, sound::ITEM_BOTTLE_FILL, 1.0, 1.0);
            w.notice_alone(ev::FLUID_PICKUP, p);
            Did::Done
        }
        item::POTION if held.potion() == Some(WATER) && (b == block::CAULDRON || water && !full) => {
            let to = if water { s.with(Prop::Level, s.val(Prop::Level) + 1) } else { default_state(block::WATER_CAULDRON) };
            swap(w, to, bucket(item::GLASS_BOTTLE), sound::ITEM_BOTTLE_EMPTY)
        }
        _ if water && held.tag(ItemTag::CauldronCanRemoveDye) && held.get(component::DYED_COLOR).is_some() => {
            e.p().inv.hand_mut(off).unset(component::DYED_COLOR);
            e.tick_off(custom_stat::CLEAN_ARMOR);
            super::contact::lower_cauldron(w, s, p);
            Did::Done
        }
        _ if water && held.info().kind == ItemKind::BannerItem => {
            let Some(clean) = menu::without_last_pattern(held) else { return Did::Empty };
            fill(e, w, off, clean, false);
            e.tick_off(custom_stat::CLEAN_BANNER);
            super::contact::lower_cauldron(w, s, p);
            Did::Done
        }
        i if water && i != item::SHULKER_BOX && held.info().block.is_some_and(|b| default_state(b).kind() == Kind::ShulkerBoxBlock) => {
            fill(e, w, off, held.turned_into(item::SHULKER_BOX), false);
            e.tick_off(custom_stat::CLEAN_SHULKER_BOX);
            super::contact::lower_cauldron(w, s, p);
            Did::Done
        }
        _ => Did::Empty,
    }
}

/// Whether something can be lit with a flint, and does so.
pub fn try_light(w: &mut World, p: BlockPos, face: Dir, look: f32) -> Option<(BlockPos, State)> {
    let s = w.get(p);
    if light(s) {
        return Some((p, s.with_bool(Prop::Lit, true)));
    }
    let q = p.rel(face);
    let f = fire::fire_for(w, q);
    let ok = w.get(q).is_air() && w.inside(q.y) && (w.can_survive(f, q) || super::portal::may_light(w, q, Dir::from_yaw(look)));
    ok.then_some((q, f))
}

/// Where somebody may come back to life from now on, if plugins agree. `why` is a bed, an anchor or a command.
pub fn may_live(e: &mut Entity, w: &mut World, home: Home, why: &str) -> Option<Home> {
    if !rare::on(Rare::Home) {
        return Some(home);
    }
    let at = home.at.corner();
    let to = vs_plugin::kit::Spot { world: home.world.name().into(), yaw: home.yaw as f64, ..rare::vector(at) };
    let ev = w.rare(Some(e), Rare::Home, Event { screen: why.into(), to: Some(to), number: home.forced as i32 as f64, ..rare::some() })?;
    let to = ev.to.filter(|t| [t.x, t.y, t.z] != at || t.world != home.world.name());
    let new = to.and_then(|t| Some(Home { world: Dimension::named(&t.world)?, at: crate::pos::block_at([t.x, t.y, t.z]), yaw: t.yaw as f32, ..home }));
    Some(Home { forced: ev.number != 0.0, ..new.unwrap_or(home) })
}
