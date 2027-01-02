//! Breaking blocks by hand.

use crate::rare;
use crate::blocks::container;
use crate::entity::living::{ENCHANTS, Gear};
use crate::entity::{Body, Entity};
use crate::item::{Stack, Value};
use crate::player::Mode;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::stats::Stat;
use crate::world::World;
use vs_data::ids::{BlockTag as T, ItemTag, Kind, Prop, attribute as attr, block, component, effect, item, play_out, val};
use vs_data::{AIR, State, default_state};
use vs_math::random::RandomSource;
use vs_plugin::kit::{Event, On};
use vs_net::{Reader, Result, Writer};

/// `getDestroySpeed` divided by hardness: the part of the block that breaks per tick.
pub fn progress(e: &Entity, s: State) -> f32 {
    let hard = s.info().hardness;
    if hard == -1.0 {
        return 0.0;
    }
    let tool = e.gear(Gear::Hand);
    let bare = tool.is_empty();
    let correct = !s.needs_tool() || !bare && tool.info().correct_for_drops(s.block());
    speed(e, s) / hard / if correct { 30.0 } else { 100.0 }
}

fn speed(e: &Entity, s: State) -> f32 {
    let tool = e.gear(Gear::Hand);
    let mut v = if tool.is_empty() { 1.0 } else { tool.info().mining_speed(s.block()) };
    if v > 1.0 {
        v += e.attr(attr::MINING_EFFICIENCY) as f32;
    }
    let level = |k| e.effect(k).map(|x| x.level);
    if let Some(l) = level(effect::HASTE).max(level(effect::CONDUIT_POWER)) {
        v *= 1.0 + (l + 1) as f32 * 0.2;
    }
    if let Some(l) = level(effect::MINING_FATIGUE) {
        v *= [0.3, 0.09, 0.0027, 8.1e-4][l.clamp(0, 3) as usize];
    }
    v *= e.attr(attr::BLOCK_BREAK_SPEED) as f32;
    if e.water.eyes {
        v *= e.attr(attr::SUBMERGED_MINING_SPEED) as f32;
    }
    if e.on_ground { v } else { v / 5.0 }
}

fn show(e: &Entity, w: &mut World, p: BlockPos, stage: i32) {
    let mut o = Writer::packet(play_out::BLOCK_DESTRUCTION);
    o.varint(e.id).pos(p.x, p.y, p.z).u8(stage as i8 as u8);
    w.shout(Some(e.id), p.corner(), 32.0, o);
}

/// Goes on with blocks that are being broken.
pub fn tick(e: &mut Entity, w: &mut World) {
    let d = &mut e.p().dig;
    d.ticks += 1;
    let now = d.ticks;
    let late = d.late;
    if let Some((p, since)) = late {
        let s = w.get(p);
        if s.is_air() {
            e.p().dig.late = None;
        } else if advance(e, w, s, p, now - since) >= 1.0 {
            e.p().dig.late = None;
            if destroy(e, w, p) {
                crate::gather::rest(e, w, p, s);
            }
        }
    } else if e.p().dig.active {
        let (p, since) = (e.p().dig.at, e.p().dig.since);
        let s = w.get(p);
        if s.is_air() {
            show(e, w, p, -1);
            let d = &mut e.p().dig;
            (d.shown, d.active) = (-1, false);
        } else {
            if (0.0..=1.0).contains(&advance(e, w, s, p, now - since)) {
                let kind = if (now - since) % 4 == 0 { 2020 } else { 2019 };
                w.level_event(None, kind, p, e.p().dig.side as i32);
            }
        }
    }
}

fn advance(e: &mut Entity, w: &mut World, s: State, p: BlockPos, spent: i32) -> f32 {
    let done = progress(e, s) * (spent as f32 + 1.0);
    let stage = (done * 10.0) as i32;
    if stage != e.p().dig.shown {
        show(e, w, p, stage);
        e.p().dig.shown = stage;
    }
    done
}

/// Shows the client a block as it really is.
pub fn resend(e: &mut Entity, w: &World, p: BlockPos) {
    let mut o = Writer::packet(play_out::BLOCK_UPDATE);
    o.pos(p.x, p.y, p.z).varint(w.get(p).0 as i32);
    e.p().send(&o);
    if let Some(b) = w.block_entity_packet(p) {
        e.p().send(&b);
    }
}

pub fn action(e: &mut Entity, w: &mut World, r: &mut Reader) -> Result<()> {
    let what = r.varint()?;
    let (x, y, z) = r.pos()?;
    let p = BlockPos::new(x, y, z);
    let side = r.u8()? % 6;
    let number = r.varint()?;
    if e.is_dead() {
        return Ok(());
    }
    match what {
        0..=3 => {
            if what < 2 {
                e.p().dig.side = side;
            }
            broke(e, w, what, p);
            let a = &mut e.p().ack;
            *a = (*a).max(number);
        }
        4 | 5 => {
            if !e.is_spectator() {
                let n = if what == 4 { e.p().inv.held().count } else { 1 };
                if n > 0 && w.heeds(On::Drop) {
                    let item = crate::plugins::an_item(&e.p().inv.held().with_count(n));
                    if !crate::plugins::allow(e, w, Event { item, ..crate::plugins::event(On::Drop) }) {
                        return Ok(());
                    }
                }
                let held = e.p().inv.hand_mut(false);
                let s = held.split(n);
                e.drop_stack(w, s, false, true);
            }
        }
        9 => crate::spear::jab(e, w),
        6 => crate::interact::release(e, w),
        7 => crate::interact::stop_using(e),
        8 => {
            if !e.is_spectator() {
                if w.heeds(On::Swap) && !crate::plugins::allow(e, w, crate::plugins::event(On::Swap)) {
                    return Ok(());
                }
                let inv = &mut e.p().inv;
                let i = inv.selected;
                inv.slots.swap(i, crate::inventory::OFF_HAND);
                crate::interact::stop_using(e);
            }
        }
        _ => {}
    }
    Ok(())
}

/// `handleBlockBreakAction`: 0 starts, 1 changes the side, 2 gives up, 3 finishes.
fn broke(e: &mut Entity, w: &mut World, what: i32, p: BlockPos) {
    if what == 1 || !e.reaches(p, 1.0) && !(what == 2 && e.p().dig.active) {
        return;
    }
    let s = w.get(p);
    match what {
        0 => {
            if !w.inside(p.y) || !may_break(e, w, p) {
                return resend(e, w, p);
            }
            let side = Dir::from_id(e.p().dig.side).name();
            if !crate::plugins::allow_on(e, w, On::Dig, p, side, false) {
                return resend(e, w, p);
            }
            if e.creative() {
                destroy_or_resend(e, w, p);
                return;
            }
            let mut done = 1.0;
            let now = e.p().dig.ticks;
            e.p().dig.since = now;
            if !s.is_air() {
                attack(e, w, s, p);
                done = progress(e, s);
            }
            if !s.is_air() && done >= 1.0 {
                destroy_or_resend(e, w, p);
                return;
            }
            if e.p().dig.active {
                let old = e.p().dig.at;
                resend(e, w, old);
            }
            let stage = (done * 10.0) as i32;
            let d = &mut e.p().dig;
            (d.active, d.at, d.shown) = (true, p, stage);
            show(e, w, p, stage);
        }
        3 => {
            if p == e.p().dig.at {
                if !s.is_air() {
                    let d = &e.p().dig;
                    let (since, now) = (d.since, d.ticks);
                    if progress(e, s) * (now - since + 1) as f32 >= 0.7 {
                        e.p().dig.active = false;
                        show(e, w, p, -1);
                        destroy_or_resend(e, w, p);
                        return;
                    }
                    let d = &mut e.p().dig;
                    if d.late.is_none() {
                        d.active = false;
                        d.late = Some((p, since));
                    }
                }
            }
        }
        _ => {
            if e.p().dig.active && w.heeds(On::LetGo) {
                let ev = Event { block: crate::plugins::block(w, p, s), ..crate::plugins::event(On::LetGo) };
                crate::plugins::tell(Some(&mut *e), w, ev);
            }
            let old = std::mem::replace(&mut e.p().dig.at, p);
            e.p().dig.active = false;
            if old != p {
                show(e, w, old, -1);
            }
            show(e, w, p, -1);
        }
    }
}

fn may_break(e: &mut Entity, w: &World, p: BlockPos) -> bool {
    let claimed = w.protected(p, e.uuid);
    if claimed {
        e.refuse();
    }
    !claimed && e.p().mode.may_build() && w.env.border().has(p)
}

/// `BlockState.attack`.
fn attack(e: &mut Entity, w: &mut World, s: State, p: BlockPos) {
    match s.kind() {
        Kind::NoteBlock => {
            crate::blocks::redstone::play_note(w, s, p);
            e.tick_off(vs_data::ids::custom_stat::PLAY_NOTEBLOCK);
        }
        Kind::RedStoneOreBlock => light_ore(w, s, p),
        Kind::DragonEggBlock => crate::interact::egg_escapes(w, s, p),
        _ => {}
    }
}

pub fn light_ore(w: &mut World, s: State, p: BlockPos) {
    if !s.on(Prop::Lit) {
        w.set_all(p, s.with_bool(Prop::Lit, true));
    }
}

fn destroy_or_resend(e: &mut Entity, w: &mut World, p: BlockPos) {
    let s = w.get(p);
    if destroy(e, w, p) {
        crate::gather::rest(e, w, p, s);
    } else {
        resend(e, w, p);
    }
}

pub fn destroy(e: &mut Entity, w: &mut World, p: BlockPos) -> bool {
    let s = w.get(p);
    let done = destroy_block(e, w, p);
    if done {
        if w.heeds(On::Broke) {
            let ev = Event { block: crate::plugins::block(w, p, s), ..crate::plugins::event(On::Broke) };
            crate::plugins::tell(Some(e), w, ev);
        }
    }
    done
}

/// `ServerPlayerGameMode.destroyBlock`.
fn destroy_block(e: &mut Entity, w: &mut World, p: BlockPos) -> bool {
    let s = w.get(p);
    let creative = e.creative();
    let tool = e.gear(Gear::Hand).clone();
    if s.is_air() || creative && !tool.is_empty() && tool.info().components["minecraft:tool"]["can_destroy_blocks_in_creative"] == false {
        return false;
    }
    if matches!(s.kind(), Kind::CommandBlock | Kind::StructureBlock | Kind::JigsawBlock) && !(e.p().operator && creative) {
        return false;
    }
    if !may_break(e, w, p) || e.p().mode == Mode::Spectator || !crate::plugins::allow_at(e, w, On::Break, p) {
        return false;
    }
    let kept = container::kept(w, p);
    let bees = crate::blocks::hive::count(w, p);
    let pot = decorated_drops(w, p);
    let adjusted = before(e, w, s, p, &tool, creative);
    let gone = w.remove(p, false);
    e.p().tally.mined += gone as i64;
    if creative {
        return true;
    }
    let correct = !s.needs_tool() || !tool.is_empty() && tool.info().correct_for_drops(s.block());
    let hard = s.info().hardness != 0.0;
    if !tool.is_empty() && !tool.info().components["minecraft:tool"].is_null() {
        e.count(Stat::used(tool.item), 1);
    }
    if hard && !tool.is_empty() && tool.info().tool_damage > 0 {
        let n = tool.info().tool_damage;
        e.wear_down(w, Gear::Hand, n);
    }
    if !gone || !correct {
        return true;
    }
    e.count(Stat::mined(s.block()), 1);
    e.tire(w, 0.005, "BLOCK_MINED");
    if s.kind() != Kind::DoublePlantBlock && s.kind() != Kind::TallFlowerBlock {
        let who = e.describe(w);
        rare::digging(e, || w.drop_block_full(adjusted, p, Some(who), Some(&tool), kept, pot));
    }
    match s.kind() {
        Kind::IceBlock | Kind::FrostedIceBlock if tool.enchantment(Some(ENCHANTS.silk_touch)) == 0 => {
            let below = w.get(p.rel(Dir::Down));
            if w.env.is_hot() {
                w.remove(p, false);
            } else if below.tag(T::IceMeltsWhenDestroyedAbove) || below.is_liquid_block() {
                w.set_all(p, default_state(block::WATER));
            }
        }
        Kind::BeehiveBlock => {
            if tool.enchantment(Some(ENCHANTS.silk_touch)) == 0 {
                crate::blocks::hive::anger(w, p, Some((e.id, e.pos)));
            }
            w.feat(e.id, crate::advance::Feat::TookNest { block: s.block(), tool, bees });
        }
        Kind::TurtleEggBlock => {
            if s.val(Prop::Eggs) > 1 {
                w.set(p, s.with(Prop::Eggs, s.val(Prop::Eggs) - 1), flag::CLIENTS);
                w.level_event(None, 2001, p, s.0 as i32);
            }
        }
        _ => {}
    }
    true
}

/// The sherds and bricks of a pot that breaks.
pub fn decorated_drops(w: &World, p: BlockPos) -> Vec<Stack> {
    match w.block_data(p) {
        Some(crate::block_entity::Data::Items(i)) => match &i.work {
            // Left, back, front, right.
            crate::block_entity::Work::Pot { sides } => [1, 0, 3, 2].iter().map(|n| sides[*n]).filter(|i| *i != 0).map(|i| Stack::new(i, 1)).collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// `playerWillDestroy`. Returns the state whose drops count.
fn before(e: &mut Entity, w: &mut World, s: State, p: BlockPos, tool: &Stack, creative: bool) -> State {
    use Kind::*;
    let me = Some(e.id);
    let mut out = s;
    if s.tag(vs_data::ids::BlockTag::GuardedByPiglins) {
        w.upset.push(crate::entity::ai::nether::Upset::Theft(e.id, false));
    }
    match s.kind() {
        BedBlock | StrawBedBlock if creative && s.val(Prop::Part) == val::FOOT => {
            let q = p.rel(Dir::from_id(s.val(Prop::Facing)));
            let head = w.get(q);
            if head.is(s.block()) && head.val(Prop::Part) == val::HEAD {
                w.set(q, AIR, flag::ALL | flag::NO_DROPS);
                w.level_event(me, 2001, q, head.0 as i32);
            }
        }
        DoorBlock | WeatheringCopperDoorBlock if creative || s.needs_tool() && !tool.info().correct_for_drops(s.block()) => {
            quiet_bottom(e, w, s, p);
        }
        DoublePlantBlock | TallFlowerBlock | SmallDripleafBlock | TallSeagrassBlock => {
            if creative {
                quiet_bottom(e, w, s, p);
            } else {
                let who = e.describe(w);
                rare::digging(e, || w.drop_block_with(s, p, Some(who), Some(tool)));
            }
        }
        ShulkerBoxBlock if creative => {
            let kept = container::kept(w, p);
            if kept.iter().any(|k| k.0 == component::CONTAINER) {
                let mut it = Stack::new(s.block_info().item, 1);
                kept.into_iter().for_each(|(c, v)| it.set(c, v));
                w.remember_goods(p, false, std::slice::from_ref(&it));
                w.spawn_item(p.center(), it);
            }
        }
        BeehiveBlock if !creative && tool.enchantment(Some(ENCHANTS.silk_touch)) == 0 => {
            crate::blocks::hive::empty(w, s, p, Some((e.id, e.pos)), crate::blocks::hive::Why::Emergency);
        }
        BeehiveBlock if creative && w.env.rules.block_drops && (s.val(Prop::HoneyLevel) > 0 || !crate::blocks::hive::is_empty(w, p)) => {
            let mut it = Stack::new(s.block_info().item, 1);
            container::kept(w, p).into_iter().for_each(|(c, v)| it.set(c, v));
            let mut c = Writer::new();
            c.varint(1).str("honey_level").str(&s.val(Prop::HoneyLevel).to_string());
            it.set(component::BLOCK_STATE, Value::Raw(c.0.into()));
            w.spawn_item(p.corner(), it);
        }
        TntBlock if !creative && s.on(Prop::Unstable) => _ = w.prime(p, me),
        TripWireBlock if tool.is(item::SHEARS) => {
            w.set(p, s.with_bool(Prop::Disarmed, true), flag::KEEP_CONTENTS | 4);
            w.notice(vs_data::ids::game_event::SHEAR, p);
        }
        DecoratedPotBlock if tool.tag(ItemTag::BreaksDecoratedPots) && tool.enchantment(Some(ENCHANTS.silk_touch)) == 0 => {
            out = s.with_bool(Prop::Cracked, true);
            w.set(p, out, flag::KEEP_CONTENTS | 4);
        }
        FireBlock | SoulFireBlock => w.level_event(None, 1009, p, 0),
        _ => {}
    }
    if !matches!(s.kind(), FireBlock | SoulFireBlock) {
        w.level_event(me, 2001, p, s.0 as i32);
    }
    let c = w.actor.unwrap_or_default();
    w.tell(vs_data::ids::game_event::BLOCK_DESTROY, p.center(), c.on(s));
    out
}

/// Removes the lower half first, so that it drops nothing.
fn quiet_bottom(e: &Entity, w: &mut World, s: State, p: BlockPos) {
    if s.get(Prop::Half) != Some(val::UPPER) {
        return;
    }
    let q = p.rel(Dir::Down);
    let low = w.get(q);
    if low.is(s.block()) && low.val(Prop::Half) == val::LOWER {
        let left = if low.is_water() { default_state(block::WATER) } else { AIR };
        w.set(q, left, flag::ALL | flag::NO_DROPS);
        w.level_event(Some(e.id), 2001, q, low.0 as i32);
    }
}

/// Whether anyone stands so near that breaking sounds matter, used by tests.
pub fn is_digging(e: &Entity) -> bool {
    matches!(&e.body, Body::Player(p) if p.dig.active)
}

/// A number between `a` and `b`.
pub fn between(w: &mut World, a: f32, b: f32) -> f32 {
    a + w.rng.next_float() * (b - a)
}
