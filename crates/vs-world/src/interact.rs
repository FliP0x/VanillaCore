//! Using items, blocks and entities.

use crate::rare::{self, Rare};
use crate::advance::{Feat, Snap};
use crate::block_entity::Data;
use crate::blocks::{click, connect, fluid, place, redstone};
use crate::entity::living::{ENCHANTS, Effect, Gear, Using};
use crate::entity::physics::{Aim, Hit, Mover3};
use crate::entity::{Entity, Harm, Pose, mob, shot, vehicle};
use crate::geo::{add, dist2_to, scale};
use crate::inventory::OFF_HAND;
use crate::item::{Stack, Value};
use crate::loot::Case;
use crate::menu;
use crate::player::wrap_degrees;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::stats::Stat;
use crate::update::{Source, flag};
use crate::world::World;
use rustc_hash::FxHashMap;
use std::path::Path;
use std::sync::OnceLock;
use vs_data::ids::{
    custom_stat, game_event as ev,
    BlockTag, EFFECT_NAMES, ItemKind, Kind, POTION_NAMES, Prop, block, component, damage, effect, item, particle, play_out, sound, val,
};
use vs_data::{AIR, DataError, State, data, default_state};
use vs_math::random::RandomSource;
use vs_plugin::kit::{Event, On};
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Result, Writer};

/// How a click ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    /// Worked; the client swings the arm by itself.
    Done,
    /// Worked; the client has to be told to swing.
    Told,
    /// Worked without a swing.
    Quiet,
    Pass,
    Fail,
    /// The block may still react to a click without the item.
    Empty,
}

impl Did {
    pub fn worked(self) -> bool {
        matches!(self, Did::Done | Did::Told | Did::Quiet)
    }
}

/// `potion` registry number of plain water.
pub const WATER: u16 = 0;

// ---- small helpers ----

/// A translated line above the hotbar.
pub fn hint(e: &mut Entity, key: &str) {
    e.p().hint(menu::text(key));
}

pub fn may_build(e: &Entity) -> bool {
    e.player().is_some_and(|p| p.mode.may_build())
}

pub fn hungry(e: &Entity, always: bool) -> bool {
    e.player().is_none_or(|p| always || p.mode.invulnerable() || p.food.level < 20)
}

fn gear(off: bool) -> Gear {
    if off { Gear::OffHand } else { Gear::Hand }
}

fn use_up(e: &mut Entity, off: bool) {
    if !e.creative() {
        e.p().inv.hand_mut(off).shrink(1);
    }
}

/// `ItemUtils.createFilledResult`: one held item turns into another.
pub fn fill(e: &mut Entity, w: &mut World, off: bool, new: Stack, limit: bool) {
    if limit && e.creative() {
        let inv = &mut e.p().inv;
        if !inv.slots.iter().any(|s| s.same(&new)) {
            inv.add(&mut new.clone(), true);
        }
        return;
    }
    use_up(e, off);
    if e.p().inv.hand(off).is_empty() { *e.p().inv.hand_mut(off) = new } else { e.give(w, new) }
}

/// Whether fire can be set to this block itself.
pub fn light(s: State) -> bool {
    let kind = matches!(s.kind(), Kind::CampfireBlock | Kind::CandleBlock | Kind::CandleCakeBlock);
    kind && !s.on(Prop::Lit) && !s.on(Prop::Waterlogged)
}

/// What the player looks at.
fn looked_at(e: &Entity, w: &World, aim: Aim) -> Option<Hit> {
    let far = e.attr(vs_data::ids::attribute::BLOCK_INTERACTION_RANGE);
    let from = e.eyes();
    w.trace(from, add(from, scale(e.look(), far)), aim, Mover3::of(e))
}

// ---- tools that change blocks ----

struct Change {
    /// Must have air above.
    open: bool,
    to: State,
    /// Keeps the properties of the old block.
    copy: bool,
    not_below: bool,
    loot: Option<String>,
    fit: bool,
    wear: i32,
    sound: u16,
    event: i32,
}

/// For axe, hoe and shovel: what they make of which block.
static TOOLS: OnceLock<[FxHashMap<u16, Change>; 3]> = OnceLock::new();
const TOOL_NAMES: [&str; 3] = ["axe", "hoe", "shovel"];

pub fn load(root: &Path) -> std::result::Result<(), DataError> {
    let mut all: [FxHashMap<u16, Change>; 3] = Default::default();
    for (t, name) in all.iter_mut().zip(TOOL_NAMES) {
        let f = root.join(format!("datagen/generated/data/minecraft/block_transformer/{name}.json"));
        let text = vs_data::files::read(&f).map_err(|e| DataError::Io(f.display().to_string(), e))?;
        let json: serde_json::Value = serde_json::from_slice(&text).map_err(|e| DataError::Json(f.display().to_string(), e))?;
        for j in json.as_array().into_iter().flatten() {
            for r in j["block_state_provider"]["rules"].as_array().into_iter().flatten() {
                let then = &r["then"];
                let copy = !then["source"].is_null();
                let state = if copy { &then["source"] } else { then };
                let id = state["id"].as_str().unwrap_or_default().trim_start_matches("minecraft:");
                let Some(b) = data().block_id(id) else { continue };
                let props = state["properties"].as_object();
                let to = data().blocks[b as usize].state_with(props.into_iter().flatten().filter_map(|(k, v)| Some((k.as_str(), v.as_str()?))));
                let mut blocks = Vec::new();
                let mut open = false;
                let test = &r["if_true"];
                let one = std::slice::from_ref(test);
                for t in test["predicates"].as_array().map_or(one, |v| v) {
                    if !t["offset"].is_null() {
                        open = true;
                    } else if let Some(n) = t["tag"].as_str() {
                        blocks.extend(data().tagged("block", n.trim_start_matches("minecraft:")));
                    } else {
                        let list = t["blocks"].as_array().map_or(std::slice::from_ref(&t["blocks"]), |v| v);
                        let names = list.iter().filter_map(|n| n.as_str());
                        blocks.extend(names.filter_map(|n| data().block_id(n.trim_start_matches("minecraft:"))));
                    }
                }
                for from in blocks {
                    t.entry(from).or_insert_with(|| Change {
                        open,
                        to,
                        copy,
                        not_below: j["disallowed_faces"].as_array().is_some_and(|f| !f.is_empty()),
                        loot: j["loot"].as_str().map(|l| l.trim_start_matches("minecraft:").to_owned()),
                        fit: j["update_from_neighbors"] != false,
                        wear: j["item_damage_per_use"].as_i64().unwrap_or(0) as i32,
                        sound: j["sound"].as_str().and_then(vs_data::sound_id).unwrap_or(0),
                        event: match j["particle"].as_str() {
                            Some("wax_off") => 3004,
                            Some("scrape") => 3005,
                            Some("wax_on") => 3003,
                            _ => 0,
                        },
                    });
                }
            }
        }
    }
    _ = TOOLS.set(all);
    Ok(())
}

fn transform(e: &mut Entity, w: &mut World, h: &Hit, off: bool, it: &Stack) -> Did {
    let Some(name) = it.info().components["minecraft:block_transformer"].as_str() else { return Did::Pass };
    let Some(i) = TOOL_NAMES.iter().position(|n| name.ends_with(n)) else { return Did::Pass };
    if !off && e.p().inv.hand(true).is(item::SHIELD) && !e.flags.sneaking {
        return Did::Pass;
    }
    let p = h.block;
    let s = w.get(p);
    let Some(c) = TOOLS.get().and_then(|t| t[i].get(&s.block())) else { return Did::Pass };
    if c.not_below && h.face == Dir::Down || c.open && !w.get(p.rel(Dir::Up)).is_air() {
        return Did::Pass;
    }
    let mut to = if c.copy { c.to.copy_from(s) } else { c.to };
    if c.fit {
        to = w.fit(to, p);
    }
    if let Some(l) = &c.loot {
        for i in w.loot(l, &Case { state: s, pos: p, tool: Some(it), ..Case::default() }) {
            pop_from_face(w, p, h.face, i);
        }
    }
    e.wear_down(w, gear(off), c.wear);
    w.set(p, to, flag::ALL | 8);
    w.notice_by(ev::BLOCK_CHANGE, p, e);
    w.sound(Some(e.id), p, c.sound, 1.0, 1.0);
    if c.event != 0 {
        w.level_event(Some(e.id), c.event, p, 0);
        if s.get(Prop::Type).is_some_and(|t| t != val::SINGLE) && s.block_info().extends("ChestBlock") {
            let q = connect::other_half(s, p);
            w.level_event(Some(e.id), c.event, q, 0);
            w.notice_by(ev::BLOCK_CHANGE, q, e);
        }
    }
    Did::Done
}

/// `Block.popResourceFromFace`.
pub fn pop_from_face(w: &mut World, p: BlockPos, f: Dir, s: Stack) {
    let (x, y, z) = f.offset();
    let half = 0.125;
    let mut spot = |d: i32, up: f64| if d == 0 { w.rng.next_double() * 0.5 - 0.25 } else { d as f64 * (0.5 + half) } - up;
    let c = p.center();
    let at = [c[0] + spot(x, 0.0), c[1] + spot(y, half), c[2] + spot(z, 0.0)];
    let vx = if x == 0 { w.rng.next_double() * 0.2 - 0.1 } else { x as f64 * 0.1 };
    let vy = if y == 0 { w.rng.next_double() * 0.1 } else { y as f64 * 0.1 + 0.1 };
    let vz = if z == 0 { w.rng.next_double() * 0.2 - 0.1 } else { z as f64 * 0.1 };
    if w.env.rules.block_drops && !s.is_empty() {
        w.drop_item(at, [vx, vy, vz], s, 10);
    }
}

// ---- clicking a block ----

pub fn use_on(e: &mut Entity, w: &mut World, r: &mut Reader) -> Result<()> {
    let off = r.varint()? != 0;
    let (x, y, z) = r.pos()?;
    let p = BlockPos::new(x, y, z);
    let face = Dir::from_id(r.varint()? as u8 % 6);
    let at = [r.f32()?, r.f32()?, r.f32()?];
    let inside = r.bool()?;
    r.bool()?;
    let number = r.varint()?;
    let a = &mut e.p().ack;
    *a = (*a).max(number);
    if e.is_dead() || !e.reaches(p, 1.0) {
        return Ok(());
    }
    let c = p.corner();
    let h = Hit { at: [c[0] + at[0] as f64, c[1] + at[1] as f64, c[2] + at[2] as f64], block: p, face, inside, edge: false };
    if at.iter().any(|v| !((*v as f64 - 0.5).abs() < 1.0000001)) {
        return Ok(());
    }
    if p.y >= w.high() || p.y < w.low() {
        let high = p.y >= w.high();
        beyond(e, high, if high { w.high() - 1 } else { w.low() });
    } else if !w.env.border().has(p) {
        // Nothing can be done out there.
    } else if !crate::plugins::allow_on(e, w, On::Use, p, face.name(), off) {
        // It has been told why.
    } else if off && w.env.game_time < e.p().calm {
        // Belongs to the click that the other hand has done.
    } else if !off && !e.p().is_teleporting() && w.is_customer(p, e) {
        menu::open_shop(e, w, p);
        e.swing(w, off, true);
    } else if !off && w.env.set.waystones && !e.flags.sneaking && !e.is_spectator() && w.get(p).is(block::LODESTONE) && waves(e.p().inv.hand(false)) {
        e.p().said.push(crate::player::Said::Stone(p));
        e.p().calm = w.env.game_time + 4;
        e.swing(w, off, true);
    } else if w.protected(p, e.uuid) && w.may_open(p, e.uuid) {
        // Friends open things but build nothing, whatever they hold.
        let s = w.get(p);
        if !off && !e.p().is_teleporting() && !(e.flags.sneaking && !e.p().inv.hand(false).is_empty()) && click::bare(e, w, s, &h).worked() {
            e.swing(w, off, true);
        }
    } else if w.protected(p, e.uuid) && !(w.get(p).is(block::CRAFTING_TABLE) && e.p().inv.hand(off).is_empty()) {
        e.refuse();
    } else if !off && !e.p().is_teleporting() && crate::gather::harvest(e, w, p) {
        e.swing(w, off, true);
    } else if !off && !e.p().is_teleporting() && crate::float::sit(e, w, p, face) {
        e.swing(w, off, true);
    } else if !e.p().is_teleporting() {
        match click_block(e, w, &h, off) {
            Did::Told => e.swing(w, off, true),
            Did::Pass | Did::Fail if wants_to_place(e, off) => {
                if face == Dir::Up && p.y >= w.high() - 1 {
                    beyond(e, true, w.high() - 1);
                } else if face == Dir::Down && p.y <= w.low() {
                    beyond(e, false, w.low());
                }
            }
            _ => {}
        }
    }
    crate::dig::resend(e, w, p);
    crate::dig::resend(e, w, p.rel(face));
    Ok(())
}

/// Tells that nothing can be built any higher or lower.
fn beyond(e: &mut Entity, high: bool, limit: i32) {
    let key = if high { "build.tooHigh" } else { "build.tooLow" };
    e.p().hint(Compound::new().with("translate", key).with("color", "red").with("with", vec![Nbt::from(limit)]).into());
}

/// `wasBlockPlacementAttempt`.
fn wants_to_place(e: &Entity, off: bool) -> bool {
    let Some(it) = e.player().map(|p| p.inv.hand(off)) else { return false };
    let puts = it.info().block.is_some() || matches!(it.info().kind, ItemKind::BucketItem | ItemKind::MobBucketItem) && !it.is(item::BUCKET);
    !it.is_empty() && (puts || it.is(item::FLINT_AND_STEEL) || it.is(item::FIRE_CHARGE)) && !cooling(e, it)
}

/// Whether a click with this on a waystone is meant for the waystone.
fn waves(s: &Stack) -> bool {
    s.is_empty() || s.info().block.is_none() && !s.is(item::COMPASS)
}

/// `ServerPlayerGameMode.useItemOn`.
fn click_block(e: &mut Entity, w: &mut World, h: &Hit, off: bool) -> Did {
    let (before, tool) = (w.get(h.block), if w.env.achievements && !e.is_spectator() { e.p().inv.hand(off).clone() } else { Stack::EMPTY });
    let d = click(e, w, h, off);
    if d.worked() && !tool.is_empty() {
        let after = w.get(h.block);
        crate::advance::did(e, w, &Feat::UsedOn(h.block, before, tool.clone()));
        if after != before {
            crate::advance::did(e, w, &Feat::UsedOn(h.block, after, tool));
        }
    }
    d
}

fn click(e: &mut Entity, w: &mut World, h: &Hit, off: bool) -> Did {
    let s = w.get(h.block);
    if e.is_spectator() {
        return if menu::open_block(e, w, h.block) { Did::Quiet } else { Did::Pass };
    }
    let busy = !e.p().inv.hand(false).is_empty() || !e.p().inv.hand(true).is_empty();
    if !(e.flags.sneaking && busy) {
        let d = click::with_item(e, w, s, h, off);
        if d.worked() {
            return d;
        }
        if d == Did::Empty && !off {
            let d = click::bare(e, w, s, h);
            if d.worked() {
                return d;
            }
        }
    }
    let it = e.p().inv.hand(off).clone();
    if it.is_empty() || cooling(e, &it) {
        return Did::Pass;
    }
    let d = item_on(e, w, h, off, &it);
    if d.worked() {
        e.count(Stat::used(it.item), 1);
    }
    if e.creative() && e.p().inv.hand(off).item == it.item {
        e.p().inv.hand_mut(off).count = it.count;
    }
    d
}

/// `FlintAndSteelItem.playSound`.
pub fn flint_sound(w: &mut World, p: BlockPos, by: crate::update::Source) {
    let pitch = w.rng.next_float() * 0.4 + 0.8;
    w.sound_at(None, p.center(), sound::ITEM_FLINTANDSTEEL_USE, by, 1.0, pitch);
}

/// `FireChargeItem.playSound`.
pub fn charge_sound(w: &mut World, p: BlockPos) {
    let pitch = (w.rng.next_float() - w.rng.next_float()) * 0.2 + 1.0;
    w.sound(None, p, sound::ITEM_FIRECHARGE_USE, 1.0, pitch);
}

fn cooling(e: &Entity, it: &Stack) -> bool {
    e.player().is_some_and(|p| p.cooldowns.iter().any(|c| c.0 == it.item && c.1 > e.ticks))
}

pub fn cool_down(e: &mut Entity, w: &mut World, kind: u16, mut ticks: i32) {
    if rare::on(Rare::Cooldown) {
        let ev = rare::with_item(Event { number: ticks as f64, ..rare::some() }, &Stack::new(kind, 1));
        match w.rare(Some(e), Rare::Cooldown, ev) {
            Some(ev) => ticks = ev.number as i32,
            None => return,
        }
    }
    let until = e.ticks + ticks;
    let p = e.p();
    p.cooldowns.retain(|c| c.0 != kind);
    p.cooldowns.push((kind, until));
    let mut o = Writer::packet(play_out::COOLDOWN);
    o.str(&format!("minecraft:{}", data().items[kind as usize].name)).varint(ticks);
    p.send(&o);
}

/// `Item.useOn`.
fn item_on(e: &mut Entity, w: &mut World, h: &Hit, off: bool, it: &Stack) -> Did {
    use ItemKind::*;
    let (p, me) = (h.block, Some(e.id));
    let s = w.get(p);
    let next = p.rel(h.face);
    let done = |b: bool| if b { Did::Done } else { Did::Fail };
    if !may_build(e) {
        return Did::Pass;
    }
    match it.info().kind {
        PlaceOnFluidBlockItem => Did::Pass,
        SolidBucketItem => {
            let d = put_block(e, w, h, off, it);
            if d.worked() && !e.creative() {
                *e.p().inv.hand_mut(off) = Stack::new(item::BUCKET, 1);
            }
            d
        }
        ArmorStandItem => {
            if h.face == Dir::Down {
                return Did::Fail;
            }
            let c = place::Place::new(w, p, h.face, h.at, h.inside, (e.yaw, e.pitch), e.flags.sneaking, it.item);
            let yaw = ((wrap_degrees(e.yaw - 180.0) + 22.5) / 45.0).floor() * 45.0;
            let ok = mob::place_armor_stand(w, c.pos, yaw, it).is_some_and(|id| rare::put(e, w, id, p, h.face, off));
            if ok {
                let at = c.pos.corner();
                w.notice_at(ev::ENTITY_PLACE, [at[0] + 0.5, at[1], at[2] + 0.5], e, None);
                use_up(e, off);
            }
            done(ok)
        }
        BoneMealItem => {
            let top = if !w.rare_ok(Some(&mut *e), Rare::Fertilize, |w, _| rare::at(w, p)) {
                return Did::Fail;
            } else if crate::blocks::grow::bone_meal(w, p) {
                p
            } else if w.firm(s, p, h.face, vs_data::Support::Full) && crate::blocks::grow::water_plants(w, next, Some(h.face)) {
                next
            } else {
                return Did::Pass;
            };
            use_up(e, off);
            w.level_event(None, 1505, top, 15);
            if top == p { Did::Told } else { Did::Done }
        }
        CompassItem => {
            if !s.is(block::LODESTONE) {
                return Did::Pass;
            }
            w.sound_at(None, p.center(), sound::ITEM_LODESTONE_COMPASS_LOCK, Source::Players, 1.0, 1.0);
            let mut c = it.with_count(1);
            let mut o = Writer::new();
            o.bool(true).str(&w.env.dimension.full()).pos(p.x, p.y, p.z).bool(true);
            c.set(component::LODESTONE_TRACKER, Value::Raw(o.0.into()));
            if !e.creative() && it.count == 1 {
                *e.p().inv.hand_mut(off) = c;
            } else {
                use_up(e, off);
                e.give(w, c);
            }
            Did::Done
        }
        CushionItem => {
            let ok = vehicle::place_cushion(w, e, h, it);
            if ok {
                use_up(e, off);
            }
            done(ok)
        }
        // Only for operators who build freely.
        GameMasterBlockItem if !(e.creative() && e.player().is_some_and(|p| p.operator)) => Did::Fail,
        EndCrystalItem => {
            let up = p.rel(Dir::Up);
            let c = up.corner();
            let area = [c[0], c[1], c[2], c[0] + 1.0, c[1] + 2.0, c[2] + 1.0];
            if !s.is(block::OBSIDIAN) && !s.is(block::BEDROCK) || !w.get(up).is_air() || w.entities.any(&area, |o| !o.is_spectator()) {
                return Did::Fail;
            }
            let id = vehicle::place_crystal(w, [c[0] + 0.5, c[1], c[2] + 0.5], false);
            if !rare::put(e, w, id, p, h.face, off) {
                return Did::Fail;
            }
            w.notice_by(ev::ENTITY_PLACE, up, e);
            crate::fight::crystal_placed(w);
            use_up(e, off);
            Did::Done
        }
        FireChargeItem | FlintAndSteelItem => {
            let Some((at, fire)) = click::try_light(w, p, h.face, e.yaw) else { return Did::Fail };
            if it.info().kind == FlintAndSteelItem {
                flint_sound(w, at, crate::update::Source::Players);
                w.set(at, fire, flag::ALL | 8);
                e.wear_down(w, gear(off), 1);
            } else {
                charge_sound(w, at);
                w.set_all(at, fire);
                use_up(e, off);
            }
            w.notice_by(if at == p { ev::BLOCK_CHANGE } else { ev::BLOCK_PLACE }, at, e);
            if w.env.dimension.kind() != vs_data::Dimension::End && w.get(at).tag(BlockTag::Fire) && w.get(at.rel(Dir::Down)).is(block::OBSIDIAN) {
                crate::note!("{} lit a fire on obsidian at {} {} {}, but there is no complete portal frame around it", e.p().profile.name, at.x, at.y, at.z);
            }
            Did::Done
        }
        FireworkRocketItem => {
            if e.flags.gliding {
                return Did::Pass;
            }
            let (x, y, z) = h.face.offset();
            let at = add(h.at, [x as f64 * 0.15, y as f64 * 0.15, z as f64 * 0.15]);
            shot::firework(w, at, it, me, false, false);
            use_up(e, off);
            Did::Done
        }
        HangingEntityItem | ItemFrameItem => match vehicle::hang(w, Some(e), next, h.face, it) {
            Some(true) => {
                use_up(e, off);
                Did::Done
            }
            Some(false) => Did::Quiet,
            None => Did::Fail,
        },
        HoneycombItem => {
            let Some(b) = data().block_id(&format!("waxed_{}", s.block_info().name)) else { return Did::Pass };
            use_up(e, off);
            w.set(p, default_state(b).copy_from(s), flag::ALL | 8);
            w.notice_by(ev::BLOCK_CHANGE, p, e);
            w.level_event(me, 3003, p, 0);
            w.sound(me, p, sound::ITEM_HONEYCOMB_WAX_ON, 1.0, 1.0);
            Did::Done
        }
        MapItem if s.tag(BlockTag::Banners) => match crate::maps::toggle_banner(w, it, p) {
            Some(false) => Did::Fail,
            _ => Did::Done,
        },
        LeadItem if s.tag(BlockTag::Fences) => if crate::entity::lead::tie_to(w, p, e) {
            Did::Told
        } else {
            Did::Pass
        },
        MinecartItem => {
            if !s.tag(BlockTag::Rails) {
                return Did::Fail;
            }
            let up = if s.val(Prop::Shape) >= 2 && s.val(Prop::Shape) <= 5 { 0.5 } else { 0.0 };
            let c = p.corner();
            let id = vehicle::place_cart(w, [c[0] + 0.5, c[1] + 0.0625 + up, c[2] + 0.5], it);
            if id.is_some_and(|id| !rare::put(e, w, id, p, h.face, off)) {
                return Did::Fail;
            }
            w.notice_by(ev::ENTITY_PLACE, p, e);
            use_up(e, off);
            Did::Done
        }
        PotionItem => {
            if h.face == Dir::Down || !s.tag(BlockTag::ConvertibleToMud) || it.potion() != Some(WATER) {
                return Did::Pass;
            }
            w.sound(None, p, sound::ENTITY_GENERIC_SPLASH, 1.0, 1.0);
            fill(e, w, off, Stack::new(item::GLASS_BOTTLE, 1), true);
            make_mud(w, p, p);
            Did::Done
        }
        ShearsItem => {
            let grows = s.get(Prop::Age).is_some() && s.block_info().extends("GrowingPlantHeadBlock") && s.val(Prop::Age) < 25;
            if !grows {
                return Did::Pass;
            }
            w.sound(me, p, sound::BLOCK_GROWING_PLANT_CROP, 1.0, 1.0);
            w.set_all(p, s.with(Prop::Age, 25));
            w.notice_by(ev::BLOCK_CHANGE, p, e);
            e.wear_down(w, gear(off), 1);
            Did::Done
        }
        SpawnEggItem => {
            let Some(kind) = it.info().entity else { return Did::Fail };
            let mut parts = Vec::new();
            w.solid_parts(s, p, Mover3::NOBODY, &mut parts);
            let at = if parts.is_empty() { p } else { next };
            let up = at != p && h.face == Dir::Up;
            if s.kind() == Kind::SpawnerBlock {
                crate::blocks::spawner::set(w, p, kind);
            } else if s.kind() == Kind::TrialSpawnerBlock {
                crate::blocks::trial::set(w, p, kind);
            } else if !mob::spawn_from_egg(w, kind, at, up, it) {
                return Did::Fail;
            }
            if matches!(s.kind(), Kind::SpawnerBlock | Kind::TrialSpawnerBlock) {
                w.notice_by(ev::BLOCK_CHANGE, p, e);
            } else {
                w.notice_by(ev::ENTITY_PLACE, at, e);
            }
            use_up(e, off);
            Did::Done
        }
        EnderEyeItem => {
            if s.kind() != Kind::EndPortalFrameBlock || s.on(Prop::Eye) {
                return Did::Pass;
            }
            w.set(p, s.with_bool(Prop::Eye, true), flag::CLIENTS);
            w.update_comparators(p, s.block());
            use_up(e, off);
            w.level_event(None, 1503, p, 0);
            if let Some(c) = full_frame(w, p) {
                for (x, z) in (0..3).flat_map(|x| (0..3).map(move |z| (x, z))) {
                    let q = c.add(x, 0, z);
                    w.destroy(q, true);
                    w.set(q, vs_data::default_state(block::END_PORTAL), flag::CLIENTS);
                }
                w.global_event(1038, c.add(1, 0, 1));
            }
            Did::Done
        }
        BrushItem => {
            start(e, off);
            Did::Quiet
        }
        _ if it.info().block.is_some() => {
            let d = put_block(e, w, h, off, it);
            if d.worked() || it.info().components["minecraft:consumable"].is_null() {
                return d;
            }
            // Food that is also a seed, such as carrots, is eaten instead.
            match use_in_air(e, w, off, it) {
                Did::Quiet => Did::Quiet,
                d => d,
            }
        }
        _ => transform(e, w, h, off, it),
    }
}

/// Turns dirt into mud with a bottle of water.
pub fn make_mud(w: &mut World, p: BlockPos, drops: BlockPos) {
    for _ in 0..5 {
        let c = drops.corner();
        let at = [c[0] + w.rng.next_double(), c[1] + 1.0, c[2] + w.rng.next_double()];
        w.particles(particle::SPLASH, at, 1, [0.0; 3], 1.0);
    }
    w.sound(None, drops, sound::ITEM_BOTTLE_EMPTY, 1.0, 1.0);
    w.notice_alone(ev::FLUID_PLACE, drops);
    w.set_all(p, default_state(block::MUD));
}

// ---- placing blocks ----

/// `BlockItem.place`.
fn put_block(e: &mut Entity, w: &mut World, h: &Hit, off: bool, it: &Stack) -> Did {
    let c = place::Place::new(w, h.block, h.face, h.at, h.inside, (e.yaw, e.pitch), e.flags.sneaking, it.item);
    let Some((p, s)) = place_at(w, &c, it, Some(e)) else { return Did::Fail };
    let t = s.block_info();
    let snd = if it.is(item::POWDER_SNOW_BUCKET) { sound::ITEM_BUCKET_EMPTY_POWDER_SNOW as _ } else { t.place_sound };
    w.sound(Some(e.id), p, snd, (t.volume + 1.0) / 2.0, t.pitch * 0.8);
    crate::advance::did(e, w, &Feat::Placed(p));
    use_up(e, off);
    if w.heeds(On::Placed) {
        let ev = Event { block: crate::plugins::block(w, p, s), ..crate::plugins::event(On::Placed) };
        crate::plugins::tell(Some(e), w, ev);
    }
    Did::Done
}

/// Puts a block where a click aims. `by` is a player, or nobody for dispensers.
pub fn place_at(w: &mut World, c: &place::Place, it: &Stack, by: Option<&mut Entity>) -> Option<(BlockPos, State)> {
    if !c.can_place(w) {
        return None;
    }
    let kind = it.info().kind;
    let c = if kind == ItemKind::ScaffoldingBlockItem { &place::scaffold_target(w, c)? } else { c };
    if !w.inside(c.pos.y) {
        return None;
    }
    if let Some(e) = &by {
        let b = data().blocks[it.info().block? as usize].kind;
        let special = matches!(b, Kind::CommandBlock | Kind::StructureBlock | Kind::JigsawBlock);
        if w.protected(c.pos, e.uuid) || special && !(e.creative() && e.player().is_some_and(|p| p.operator)) {
            return None;
        }
    }
    let mut s = place::item_state(w, c)?;
    let p = c.pos;
    let mut by = by;
    if let Some(e) = by.as_deref_mut()
        && w.heeds(On::Place)
        && !crate::plugins::allow(e, w, Event { block: crate::plugins::block(w, p, s), item: crate::plugins::an_item(it), text: c.face.name().into(), screen: crate::paper::state_name(s), ..crate::plugins::event(On::Place) })
    {
        return None;
    }
    if kind == ItemKind::DoubleHighBlockItem {
        let up = p.rel(Dir::Up);
        let to = if w.get(up).is_water() { default_state(block::WATER) } else { AIR };
        w.set(up, to, flag::ALL | 8 | flag::NO_SHAPES);
    }
    if !w.set(p, s, flag::ALL | 8) {
        return None;
    }
    let now = w.get(p);
    if now.is(s.block()) {
        s = item_values(w, p, now, it);
        fill_block_entity(w, p, it);
        let c = by.as_deref().map(|e| crate::sculk::Cause::of(e, w)).unwrap_or_default();
        placed_by(w, s, p, it, by);
        w.tell(ev::BLOCK_PLACE, p.center(), c.on(s));
    }
    Some((p, w.get(p)))
}

/// Block properties stored in the item, such as the honey in a hive.
fn item_values(w: &mut World, p: BlockPos, s: State, it: &Stack) -> State {
    let Some(Value::Raw(b)) = it.get(component::BLOCK_STATE) else { return s };
    let mut r = Reader::new(b);
    let mut out = s;
    for _ in 0..r.count(64).unwrap_or(0) {
        let (Ok(k), Ok(v)) = (r.str(256).map(str::to_owned), r.str(256).map(str::to_owned)) else { break };
        if let Some((prop, v)) = s.block_info().parse(&k, &v) {
            out = out.with(prop, v);
        }
    }
    if out != s {
        w.set(p, out, flag::CLIENTS);
    }
    out
}

/// Gives a new block entity what its item carried.
pub fn fill_block_entity(w: &mut World, p: BlockPos, it: &Stack) {
    if it.components().is_empty() {
        return;
    }
    let name = it.custom_name();
    let Some(b) = w.block_entity(p) else { return };
    match &mut b.data {
        Data::Items(i) => {
            i.name = name;
            if let crate::block_entity::Work::Pot { sides } = &mut i.work {
                *sides = crate::block_entity::pot_sides(it);
            }
            if let Some(Value::Items(l)) = it.get(component::CONTAINER) {
                i.slots.iter_mut().zip(l).for_each(|(a, b)| *a = b.clone());
            }
        }
        Data::Other(c) => crate::block_entity::take_components(c, it),
        Data::Hive(h) => {
            if let Some(Value::Raw(b)) = it.get(component::BEES) {
                **h = crate::blocks::hive::Hive::from_component(b);
            }
        }
        _ => {}
    }
    w.show_block_entity(p);
}

/// `Block.setPlacedBy`.
fn placed_by(w: &mut World, s: State, p: BlockPos, _it: &Stack, by: Option<&mut Entity>) {
    use Kind::*;
    let up = p.rel(Dir::Up);
    let wet = |w: &World, s: State, p: BlockPos| if s.get(Prop::Waterlogged).is_some() { s.with_bool(Prop::Waterlogged, w.get(p).is_water()) } else { s };
    match s.kind() {
        DoorBlock | WeatheringCopperDoorBlock => {
            w.set_all(up, s.with(Prop::Half, val::UPPER));
        }
        BedBlock | StrawBedBlock => {
            let q = p.rel(Dir::from_id(s.val(Prop::Facing)));
            w.set_all(q, s.with(Prop::Part, val::HEAD));
            w.update_around(p, AIR.block());
            w.shapes_around(p, s, flag::ALL, 512);
        }
        DoublePlantBlock | TallFlowerBlock | PitcherCropBlock => {
            let t = wet(w, s.with(Prop::Half, val::UPPER), up);
            w.set_all(up, t);
        }
        SmallDripleafBlock => {
            let t = wet(w, s.with(Prop::Half, val::UPPER), up);
            w.set_all(up, t);
        }
        MossyCarpetBlock => {
            if let Some(t) = connect::carpet_topper(w, p, |w| w.rng.next_bool()) {
                w.set_all(up, t);
            }
        }
        RepeaterBlock | ComparatorBlock => redstone::diode_placed_by(w, s, p),
        TripWireHookBlock => redstone::hook_check(w, p, s, false, false, None),
        PistonBaseBlock => crate::blocks::piston::check(w, s, p),
        CrafterBlock => {
            if s.on(Prop::Triggered) {
                w.schedule(p, s.block(), 4);
            }
        }
        StandingSignBlock | WallSignBlock | CeilingHangingSignBlock | WallHangingSignBlock => {
            if let Some(e) = by {
                click::edit_sign(e, w, p, 0, "place");
            }
        }
        DriedGhastBlock => {
            let n = if s.on(Prop::Waterlogged) { sound::BLOCK_DRIED_GHAST_PLACE_IN_WATER } else { sound::BLOCK_DRIED_GHAST_PLACE };
            w.sound(None, p, n, 1.0, 1.0);
        }
        WitherSkullBlock | WitherWallSkullBlock => mob::check_wither(w, p),
        CarvedPumpkinBlock => mob::check_golem(w, p),
        _ => {}
    }
}

// ---- using an item in the air ----

pub fn use_item(e: &mut Entity, w: &mut World, r: &mut Reader) -> Result<()> {
    let off = r.varint()? != 0;
    let number = r.varint()?;
    let (yaw, pitch) = (r.f32()?, r.f32()?);
    let a = &mut e.p().ack;
    *a = (*a).max(number);
    let it = e.p().inv.hand(off).clone();
    if it.is_empty() || e.is_dead() || e.is_spectator() || cooling(e, &it) || w.env.game_time < e.p().calm {
        return Ok(());
    }
    if w.heeds(On::UseItem) && !crate::plugins::allow(e, w, Event { item: crate::plugins::an_item(&it), screen: crate::plugins::hand(off), ..crate::plugins::event(On::UseItem) }) {
        return Ok(());
    }
    if yaw.is_finite() && pitch.is_finite() {
        (e.yaw, e.pitch) = (wrap_degrees(yaw), wrap_degrees(pitch).clamp(-90.0, 90.0));
    }
    let d = use_in_air(e, w, off, &it);
    if e.creative() && e.p().inv.hand(off).item == it.item {
        e.p().inv.hand_mut(off).count = it.count;
    }
    if d.worked() && e.living.as_ref().is_some_and(|l| l.using.is_none()) {
        menu::resend(e, w);
    }
    if d == Did::Told {
        e.swing(w, off, true);
    }
    Ok(())
}

fn throw_noise(e: &Entity, w: &mut World, s: u16, from: Source) {
    let pitch = 0.4 / (w.rng.next_float() * 0.4 + 0.8);
    w.sound_at(None, e.pos, s, from, 0.5, pitch);
}

/// `Item.use`.
fn use_in_air(e: &mut Entity, w: &mut World, off: bool, it: &Stack) -> Did {
    use ItemKind::*;
    let me = Some(e.id);
    let near = it.info();
    let thrown = matches!(near.kind, EggItem | SnowballItem | IceBallItem | EnderpearlItem | ExperienceBottleItem | WindChargeItem | SpawnEggItem);
    if thrown && w.protected_around(e.block(), e.uuid) {
        e.refuse();
        menu::resend(e, w);
        return Did::Fail;
    }
    let flies = thrown && near.kind != SpawnEggItem || matches!(near.kind, SplashPotionItem | LingeringPotionItem | EnderEyeItem) || near.kind == CrossbowItem && !shot::loaded(it).is_empty();
    if flies && !shot::allowed(e, w, it) {
        return Did::Fail;
    }
    let seconds = near.components["minecraft:use_cooldown"]["seconds"].as_f64();
    let casts = e.player().is_some_and(|p| p.fishing.is_none_or(|f| w.entities.get(f).is_none()));
    let d = match near.kind {
        EggItem | SnowballItem | IceBallItem | EnderpearlItem | ExperienceBottleItem | SplashPotionItem | LingeringPotionItem => {
            let (snd, from, up, power) = match near.kind {
                EggItem => (sound::ENTITY_EGG_THROW, Source::Players, 0.0, 1.5),
                SnowballItem => (sound::ENTITY_SNOWBALL_THROW, Source::Neutral, 0.0, 1.5),
                IceBallItem => (sound::ENTITY_ICE_BALL_THROW, Source::Players, 0.0, 1.5),
                EnderpearlItem => (sound::ENTITY_ENDER_PEARL_THROW, Source::Neutral, 0.0, 1.5),
                ExperienceBottleItem => (sound::ENTITY_EXPERIENCE_BOTTLE_THROW, Source::Neutral, -20.0, 0.7),
                SplashPotionItem => (sound::ENTITY_SPLASH_POTION_THROW, Source::Players, -20.0, 0.5),
                _ => (sound::ENTITY_LINGERING_POTION_THROW, Source::Neutral, -20.0, 0.5),
            };
            throw_noise(e, w, snd, from);
            shot::throw(e, w, it, up, power, 1.0);
            use_up(e, off);
            Did::Done
        }
        EnderEyeItem => {
            if !crate::entity::eye::throw(e, w) {
                return Did::Quiet;
            }
            use_up(e, off);
            Did::Told
        }
        FoodOnAStickItem => {
            let (kind, n) = if it.is(item::CARROT_ON_A_STICK) { (vs_data::ids::entity::PIG, 7) } else { (vs_data::ids::entity::STRIDER, 1) };
            let me = e.id;
            let ride = e.vehicle.filter(|v| w.entities.get(*v).is_some_and(|v| v.kind == kind && v.riders.first() == Some(&me) && !v.gear(Gear::Saddle).is_empty()));
            if !ride.and_then(|v| w.with_entity(v, |_, v| crate::entity::ai::boost(v))).unwrap_or(false) {
                // Driving an animal on wears it down instead of counting.
                e.count(Stat::used(it.item), 1);
                return Did::Pass;
            }
            let g = if off { Gear::OffHand } else { Gear::Hand };
            e.wear_down(w, g, n);
            if let Some(s) = e.gear_mut(g).filter(|s| s.is_empty()) {
                *s = it.turned_into(item::FISHING_ROD);
                s.set_damage(0);
            }
            Did::Told
        }
        WindChargeItem => {
            shot::wind_charge(e, w);
            throw_noise(e, w, sound::ENTITY_WIND_CHARGE_THROW, Source::Neutral);
            use_up(e, off);
            Did::Done
        }
        FireworkRocketItem => {
            if !e.flags.gliding {
                return Did::Pass;
            }
            if !w.rare_ok(Some(&mut *e), Rare::Boost, |_, _| rare::with_item(Event { screen: crate::plugins::hand(off), ..rare::some() }, it)) {
                return Did::Fail;
            }
            if crate::entity::lead::cut(e, w, None) {
                w.sound_at(None, e.pos, vs_data::ids::sound::ITEM_LEAD_BREAK, crate::update::Source::Neutral, 1.0, 1.0);
            }
            shot::firework(w, e.pos, it, me, true, false);
            use_up(e, off);
            Did::Done
        }
        BowItem => {
            if !e.creative() && shot::ready(e, w, it, false).is_none() {
                return Did::Fail;
            }
            start(e, off);
            Did::Quiet
        }
        CrossbowItem => {
            let loaded = shot::loaded(it);
            if !loaded.is_empty() {
                let power = if loaded.iter().any(|s| s.is(item::FIREWORK_ROCKET)) { 1.6 } else { 3.15 };
                e.p().inv.hand_mut(off).unset(component::CHARGED_PROJECTILES);
                shot::volley(e, w, off, loaded, power, true, true);
                w.feat(e.id, Feat::FiredCrossbow);
                e.count(Stat::used(it.item), 1);
                return Did::Quiet;
            }
            if shot::ready(e, w, it, true).is_none() {
                return Did::Fail;
            }
            start(e, off);
            Did::Quiet
        }
        TridentItem => {
            let broken = it.damage() >= it.max_damage() - 1;
            if broken || it.enchantment(Some(ENCHANTS.riptide)) > 0 && !(e.in_water() || e.in_rain(w)) {
                return Did::Fail;
            }
            start(e, off);
            Did::Quiet
        }
        FishingRodItem => {
            shot::fish(e, w, off, it);
            Did::Done
        }
        EmptyMapItem => {
            use_up(e, off);
            w.sound_at(None, e.pos, sound::UI_CARTOGRAPHY_TABLE_TAKE_RESULT, Source::Players, 1.0, 1.0);
            let mut map = crate::maps::start(w, e.block());
            if rare::on(Rare::Map) {
                let ev = rare::with_item(Event { data: rare::pack(&[map.clone()]), ..rare::some() }, &Stack::new(vs_data::ids::item::MAP, 1));
                map = w.rare(Some(&mut *e), Rare::Map, ev).and_then(|ev| crate::paper::unpack_items(&ev.data).pop()).unwrap_or(map);
            }
            if e.p().inv.hand(off).is_empty() { *e.p().inv.hand_mut(off) = map } else { e.give(w, map) }
            Did::Done
        }
        BundleItem => {
            start(e, off);
            Did::Done
        }
        SpyglassItem => {
            w.sound_at(me, e.pos, sound::ITEM_SPYGLASS_USE, Source::Players, 1.0, 1.0);
            start(e, off);
            Did::Quiet
        }
        InstrumentItem => {
            let snd = shot::horn_sound(it);
            start(e, off);
            w.sound_at(me, e.pos, snd, Source::Records, 16.0, 1.0);
            w.notice_at(ev::INSTRUMENT_PLAY, e.pos, e, None);
            cool_down(e, w, it.item, 140);
            Did::Quiet
        }
        BoatItem => use_boat(e, w, off, it),
        BottleItem => {
            if shot::bottle_breath(e, w) {
                w.sound_at(None, e.pos, sound::ITEM_BOTTLE_FILL_DRAGONBREATH, Source::Neutral, 1.0, 1.0);
                w.notice_at(ev::FLUID_PICKUP, e.pos, e, None);
                fill(e, w, off, Stack::new(item::DRAGON_BREATH, 1), true);
                e.count(Stat::used(it.item), 1);
                return Did::Done;
            }
            let Some(h) = looked_at(e, w, Aim::OutlineOrSource) else { return Did::Pass };
            if !w.get(h.block).is_water() {
                return Did::Pass;
            }
            w.sound_at(me, e.pos, sound::ITEM_BOTTLE_FILL, Source::Neutral, 1.0, 1.0);
            w.notice_by(ev::FLUID_PICKUP, h.block, e);
            fill(e, w, off, Stack::new(item::POTION, 1).with_potion(WATER), true);
            Did::Done
        }
        BucketItem | MobBucketItem => use_bucket(e, w, off, it),
        PlaceOnFluidBlockItem => {
            let Some(h) = looked_at(e, w, Aim::OutlineOrSource) else { return Did::Fail };
            put_block(e, w, &Hit { block: h.block.rel(Dir::Up), ..h }, off, it)
        }
        SpawnEggItem => {
            let Some(h) = looked_at(e, w, Aim::OutlineOrSource) else { return Did::Pass };
            if !w.get(h.block).is_liquid_block() {
                return Did::Pass;
            }
            let ok = near.entity.is_some_and(|k| mob::spawn_from_egg(w, k, h.block, false, it));
            if ok {
                use_up(e, off);
                w.notice_by(ev::ENTITY_PLACE, h.block, e);
            }
            if ok { Did::Done } else { Did::Fail }
        }
        WritableBookItem | WrittenBookItem => {
            let mut o = Writer::packet(play_out::OPEN_BOOK);
            o.varint(off as i32);
            e.p().send(&o);
            Did::Done
        }
        _ => use_component(e, w, off, it),
    };
    let done = match near.kind {
        EggItem | SnowballItem | IceBallItem | EnderpearlItem | ExperienceBottleItem | SplashPotionItem | LingeringPotionItem | WindChargeItem | FireworkRocketItem
        | EmptyMapItem | BoatItem | BottleItem | BucketItem | MobBucketItem | SpawnEggItem | WritableBookItem | WrittenBookItem | SpyglassItem | InstrumentItem
        | PlaceOnFluidBlockItem => d.worked(),
        EnderEyeItem => d == Did::Told,
        FishingRodItem => casts,
        BowItem | CrossbowItem | TridentItem | BundleItem | FoodOnAStickItem => false,
        // Clothes are put on; everything else ends later.
        _ => d == Did::Done,
    };
    if done {
        e.count(Stat::used(it.item), 1);
    }
    if let (Some(s), true) = (seconds, d == Did::Done) {
        cool_down(e, w, it.item, (s * 20.0) as i32);
    }
    d
}

/// Items whose use follows from their components: food, armour, shields, spears.
fn use_component(e: &mut Entity, w: &mut World, off: bool, it: &Stack) -> Did {
    let c = &it.info().components;
    if !c["minecraft:consumable"].is_null() {
        if it.info().food.as_ref().is_some_and(|f| !hungry(e, f.always)) {
            return Did::Fail;
        }
        start(e, off);
        return Did::Quiet;
    }
    if !c["minecraft:equippable"].is_null() && c["minecraft:equippable"]["swappable"] != false {
        let Some(g) = menu::gear_of(it).filter(|g| Gear::ARMOR.contains(g)) else { return Did::Pass };
        let worn = e.gear(g).clone();
        if crate::charms::binds(&worn) && !e.creative() || worn.same(it) {
            return Did::Fail;
        }
        if let Some(slot) = e.gear_mut(g) {
            *slot = it.with_count(1);
        }
        if it.count <= 1 {
            if !worn.is_empty() {
                *e.p().inv.hand_mut(off) = worn;
            } else if !e.creative() {
                *e.p().inv.hand_mut(off) = Stack::EMPTY;
            }
        } else {
            use_up(e, off);
            e.give(w, worn);
        }
        return Did::Done;
    }
    if !c["minecraft:blocks_attacks"].is_null() || !c["minecraft:kinetic_weapon"].is_null() {
        start(e, off);
        crate::spear::ready(e, w, it);
        return Did::Quiet;
    }
    Did::Pass
}

fn use_boat(e: &mut Entity, w: &mut World, off: bool, it: &Stack) -> Did {
    let Some(h) = looked_at(e, w, Aim::OutlineOrSource).or_else(|| looked_at(e, w, Aim::SolidOrFluid)) else { return Did::Pass };
    let area = crate::geo::grow(crate::geo::expand(e.aabb(), scale(e.look(), 5.0)), 1.0);
    let (eyes, me) = (e.eyes(), e.id);
    if w.entities.any(&area, |o| o.id != me && !o.is_spectator() && !o.removed && crate::geo::inside(&o.aabb(), eyes)) {
        return Did::Pass;
    }
    if !vehicle::place_boat(w, Some(e), h.at, e.yaw, it).is_some_and(|id| rare::put(e, w, id, h.block, h.face, off)) {
        return Did::Fail;
    }
    w.notice_at(ev::ENTITY_PLACE, h.at, e, None);
    use_up(e, off);
    Did::Done
}

fn use_bucket(e: &mut Entity, w: &mut World, off: bool, it: &Stack) -> Did {
    let me = Some(e.id);
    let empty = it.is(item::BUCKET);
    let Some(h) = looked_at(e, w, if empty { Aim::OutlineOrSource } else { Aim::Outline }) else { return Did::Pass };
    let (p, next) = (h.block, h.block.rel(h.face));
    if !w.env.border().has(p) {
        return Did::Fail;
    }
    if w.protected(p, e.uuid) {
        e.refuse();
        return Did::Fail;
    }
    if !may_build(e) || !crate::plugins::allow_on(e, w, On::Use, p, h.face.name(), off) {
        return Did::Fail;
    }
    if empty {
        if let Some(i) = fluid_in(w.get(p))
            && !w.rare_ok(Some(&mut *e), Rare::FillBucket, |w, _| rare::with_item(Event { screen: h.face.name().into(), ..rare::at(w, p) }, &Stack::new(i, 1)))
        {
            crate::menu::resend(e, w);
            return Did::Fail;
        }
        let Some((got, snd)) = take_fluid(w, p) else { return Did::Fail };
        w.notice_by(ev::FLUID_PICKUP, p, e);
        e.sound(w, snd, 1.0, 1.0);
        w.feat(e.id, Feat::Filled(got.item));
        fill(e, w, off, got, true);
        return Did::Done;
    }
    let water = !it.is(item::LAVA_BUCKET) && !it.is(item::MILK_BUCKET);
    let holds = fluid::holds_liquid(w.get(p));
    let at = if holds && water { p } else { next };
    let sneak = e.flags.sneaking;
    if w.protected(at, e.uuid) || w.protected(next, e.uuid) {
        e.refuse();
        return Did::Fail;
    }
    if !pour(w, at, it, me, sneak) && !(at == p && pour(w, next, it, me, false)) {
        return Did::Fail;
    }
    crate::advance::did(e, w, &Feat::Placed(at));
    if !e.creative() {
        fill(e, w, off, Stack::new(item::BUCKET, 1), true);
    }
    Did::Done
}

/// What a bucket would be full of.
fn fluid_in(s: State) -> Option<u16> {
    match s.kind() {
        Kind::LiquidBlock if s.val(Prop::Level) != 0 => None,
        Kind::LiquidBlock if s.is_lava() => Some(item::LAVA_BUCKET),
        Kind::PowderSnowBlock => Some(item::POWDER_SNOW_BUCKET),
        Kind::LiquidBlock | Kind::BubbleColumnBlock => Some(item::WATER_BUCKET),
        _ => s.on(Prop::Waterlogged).then_some(item::WATER_BUCKET),
    }
}

/// `BucketPickup.pickupBlock`: takes a block's fluid away as a full bucket.
pub fn take_fluid(w: &mut World, p: BlockPos) -> Option<(Stack, u16)> {
    let s = w.get(p);
    let full = |i, snd| Some((Stack::new(i, 1), snd));
    match s.kind() {
        Kind::LiquidBlock if s.val(Prop::Level) == 0 => {
            w.set(p, AIR, flag::ALL | 8);
            if s.is_lava() { full(item::LAVA_BUCKET, sound::ITEM_BUCKET_FILL_LAVA) } else { full(item::WATER_BUCKET, sound::ITEM_BUCKET_FILL) }
        }
        Kind::BubbleColumnBlock => {
            w.set(p, AIR, flag::ALL | 8);
            full(item::WATER_BUCKET, sound::ITEM_BUCKET_FILL)
        }
        Kind::PowderSnowBlock => {
            w.set(p, AIR, flag::ALL | 8);
            w.level_event(None, 2001, p, s.0 as i32);
            full(item::POWDER_SNOW_BUCKET, sound::ITEM_BUCKET_FILL_POWDER_SNOW)
        }
        _ if s.on(Prop::Waterlogged) => {
            w.set_all(p, s.with_bool(Prop::Waterlogged, false));
            if !w.can_survive(s, p) {
                w.destroy(p, true);
            }
            full(item::WATER_BUCKET, sound::ITEM_BUCKET_FILL)
        }
        _ => None,
    }
}

/// `BucketItem.emptyContents` with what comes out besides the fluid.
pub fn pour(w: &mut World, p: BlockPos, it: &Stack, by: Option<i32>, sneaking: bool) -> bool {
    if !w.inside(p.y) {
        return false;
    }
    let s = w.get(p);
    if it.is(item::POWDER_SNOW_BUCKET) {
        if !s.is_air() {
            return false;
        }
        w.set_all(p, default_state(block::POWDER_SNOW));
        w.notice_from(ev::FLUID_PLACE, p.center(), by);
        w.sound(by, p, sound::ITEM_BUCKET_EMPTY_POWDER_SNOW, 1.0, 1.0);
        return true;
    }
    let lava = it.is(item::LAVA_BUCKET);
    let liquid = default_state(if lava { block::LAVA } else { block::WATER });
    let over = fluid::may_replace(s);
    let into = !lava && fluid::accepts_water(s);
    if !s.is_air() && (!over && !into || sneaking) {
        return false;
    }
    let kind = it.info().entity;
    let release = |w: &mut World| {
        if let Some(k) = kind {
            mob::from_bucket(w, k, p, it);
            w.notice_from(ev::ENTITY_PLACE, p.center(), by);
        }
    };
    if kind == Some(vs_data::ids::entity::SULFUR_CUBE) {
        w.sound_at(by, p.center(), sound::ITEM_BUCKET_EMPTY_SULFUR_CUBE, Source::Neutral, 1.0, 1.0);
        release(w);
        return true;
    }
    if !lava && w.env.is_hot() {
        let pitch = 2.6 + (w.rng.next_float() - w.rng.next_float()) * 0.8;
        w.sound_at(by, p.center(), sound::BLOCK_FIRE_EXTINGUISH, Source::Blocks, 0.5, pitch);
        w.particles_fully(particle::LARGE_SMOKE, |_| {}, [p.x as f64, p.y as f64, p.z as f64], 8, [1.0; 3], [0.0; 3], 1);
        release(w);
        return true;
    }
    // Water poured into kelp or something that is wet already is simply gone.
    if !lava && fluid::holds_liquid(s) {
        fluid::fill(w, s, p, true);
    } else {
        if over && !s.is_liquid_block() {
            w.destroy(p, true);
        }
        if !w.set(p, liquid, flag::ALL | 8) && !s.is_source() {
            return false;
        }
    }
    let (snd, from) = match (lava, kind) {
        (true, _) => (sound::ITEM_BUCKET_EMPTY_LAVA, Source::Blocks),
        (_, Some(vs_data::ids::entity::AXOLOTL)) => (sound::ITEM_BUCKET_EMPTY_AXOLOTL, Source::Neutral),
        (_, Some(vs_data::ids::entity::TADPOLE)) => (sound::ITEM_BUCKET_EMPTY_TADPOLE, Source::Neutral),
        (_, Some(_)) => (sound::ITEM_BUCKET_EMPTY_FISH, Source::Neutral),
        _ => (sound::ITEM_BUCKET_EMPTY, Source::Blocks),
    };
    w.sound_at(by, p.center(), snd, from, 1.0, 1.0);
    if kind.is_none() {
        w.notice_from(ev::FLUID_PLACE, p.center(), by);
    }
    release(w);
    true
}

// ---- items in use ----

fn duration(it: &Stack) -> i32 {
    let c = &it.info().components;
    match it.info().kind {
        ItemKind::BowItem | ItemKind::CrossbowItem | ItemKind::TridentItem => 72000,
        ItemKind::SpyglassItem => 1200,
        ItemKind::InstrumentItem => 140,
        ItemKind::BrushItem | ItemKind::BundleItem => 200,
        _ if !c["minecraft:consumable"].is_null() => (c["minecraft:consumable"]["consume_seconds"].as_f64().unwrap_or(1.6) as f32 * 20.0) as i32,
        _ if !c["minecraft:blocks_attacks"].is_null() || !c["minecraft:kinetic_weapon"].is_null() => 72000,
        _ => 0,
    }
}

/// `startUsingItem`.
pub fn start(e: &mut Entity, off: bool) {
    let it = e.gear(gear(off)).clone();
    let Some(l) = &mut e.living else { return };
    if it.is_empty() || l.using.is_some() {
        return;
    }
    let n = duration(&it);
    l.using = Some(Using { off_hand: off, left: n, total: n, stack: it });
}

pub fn stop_using(e: &mut Entity) {
    if let Some(l) = &mut e.living {
        l.using = None;
    }
}

/// `completeUsingItem`.
pub fn use_to_the_end(e: &mut Entity, w: &mut World) {
    if let Some(off) = e.living.as_ref().and_then(|l| l.using.as_ref()).map(|u| u.off_hand) {
        finish(e, w, off);
        stop_using(e);
    }
}

/// `updatingUsingItem`.
pub fn tick_using(e: &mut Entity, w: &mut World) {
    let Some(u) = e.living.as_ref().and_then(|l| l.using.clone()) else { return };
    let now = e.gear(gear(u.off_hand)).clone();
    if now.item != u.stack.item || now.is_empty() {
        return stop_using(e);
    }
    let held = u.total - u.left;
    if e.player().is_some() {
        crate::advance::did(e, w, &Feat::Uses(now.item));
    }
    match now.info().kind {
        ItemKind::CrossbowItem => shot::load_crossbow(e, w, u.off_hand, held),
        ItemKind::BrushItem => brush(e, w, u.off_hand, held + 1),
        ItemKind::BundleItem if held == 0 || held > 10 && u.left % 2 == 0 => crate::bundle::shake(e, w, u.off_hand),
        _ if !now.info().components["minecraft:kinetic_weapon"].is_null() => crate::spear::charge(e, w, &now, u.off_hand, held),
        _ => {}
    }
    let c = &now.info().components["minecraft:consumable"];
    if !c.is_null() {
        let from = (u.total as f32 * 0.21875) as i32;
        if held > from && u.left % 4 == 0 {
            munch(e, w, &now);
        }
    }
    let Some(u) = e.living.as_mut().and_then(|l| l.using.as_mut()) else { return };
    u.left -= 1;
    u.stack = now;
    if u.left == 0 && u.stack.info().kind != ItemKind::CrossbowItem {
        let off = u.off_hand;
        finish(e, w, off);
        stop_using(e);
    }
}

fn munch(e: &mut Entity, w: &mut World, it: &Stack) {
    let c = &it.info().components["minecraft:consumable"];
    let r = &mut e.rng;
    let loud = if r.next_bool() { 0.5 } else { 1.0 };
    let pitch = 1.0 + 0.2 * (r.next_float() - r.next_float());
    let deep = 0.9 + r.next_float() * 0.1;
    let snd = c["sound"].as_str().and_then(vs_data::sound_id).unwrap_or(sound::ENTITY_GENERIC_EAT);
    let drink = c["animation"] == "drink";
    e.sound(w, snd, if drink { 0.5 } else { loud }, if drink { deep } else { pitch });
}

/// `Consumable.onConsume`: the last bite.
fn finish(e: &mut Entity, w: &mut World, off: bool) {
    let it = e.gear(gear(off)).clone();
    let c = &it.info().components["minecraft:consumable"];
    if c.is_null() {
        return;
    }
    if e.player().is_some() && w.heeds(On::Eat) && !crate::plugins::allow(e, w, Event { item: crate::plugins::an_item(&it), screen: crate::plugins::hand(off), ..crate::plugins::event(On::Eat) }) {
        return;
    }
    munch(e, w, &it);
    if it.info().food.is_some() {
        let snd = c["sound"].as_str().and_then(vs_data::sound_id).unwrap_or(sound::ENTITY_GENERIC_EAT);
        let pitch = 1.0 + 0.4 * (e.rng.next_float() - e.rng.next_float());
        e.sound(w, snd, 1.0, pitch);
    }
    if e.player().is_some() {
        e.count(Stat::used(it.item), 1);
        w.feat(e.id, Feat::Ate(it.clone()));
    }
    let drink = c["animation"] == "drink";
    w.notice_at(if drink { ev::DRINK } else { ev::EAT }, e.pos, e, None);
    if let (Some(f), true) = (&it.info().food, e.player().is_some()) {
        e.p().food.eat(f.nutrition, f.saturation);
        // The one who eats hears it from their own game.
        let pitch = 0.9 + w.rng.next_float() * 0.1;
        w.sound_at(Some(e.id), e.pos, sound::ENTITY_PLAYER_BURP, Source::Players, 0.5, pitch);
    }
    let why = if it.is(item::MILK_BUCKET) { "milk" } else if c["animation"] == "drink" { "potion_drink" } else { "food" };
    for x in contents(&it) {
        crate::rare::because(why, || apply(e, w, x, 1.0, None));
    }
    for x in c["on_consume_effects"].as_array().into_iter().flatten() {
        crate::rare::because(why, || consumed(e, w, x));
    }
    let seconds = it.info().components["minecraft:use_cooldown"]["seconds"].as_f64();
    if let (Some(s), true) = (seconds, e.player().is_some()) {
        cool_down(e, w, it.item, (s * 20.0) as i32);
    }
    if e.creative() {
        return;
    }
    let rest = it.info().components["minecraft:use_remainder"]["id"].as_str();
    let rest = rest.and_then(|n| data().item_id(n.trim_start_matches("minecraft:"))).map_or(Stack::EMPTY, |i| Stack::new(i, 1));
    let rest = if it.is(item::POTION) { Stack::new(item::GLASS_BOTTLE, 1) } else { rest };
    let Some(s) = e.gear_mut(gear(off)) else { return };
    s.shrink(1);
    if s.is_empty() {
        *s = rest;
    } else if !rest.is_empty() && e.player().is_some() {
        e.give(w, rest);
    }
}

fn effect_id(name: &str) -> Option<u8> {
    let n = name.trim_start_matches("minecraft:");
    EFFECT_NAMES.iter().position(|e| *e == n).map(|i| i as u8)
}

fn consumed(e: &mut Entity, w: &mut World, x: &serde_json::Value) {
    match x["type"].as_str().unwrap_or_default().trim_start_matches("minecraft:") {
        "apply_effects" => {
            let chance = x["probability"].as_f64().unwrap_or(1.0) as f32;
            if e.rng.next_float() >= chance {
                return;
            }
            for f in x["effects"].as_array().into_iter().flatten() {
                let Some(kind) = f["id"].as_str().and_then(effect_id) else { continue };
                let n = |k: &str, or: i64| f[k].as_i64().unwrap_or(or) as i32;
                e.add_effect(w, kind, n("duration", 1), n("amplifier", 0));
            }
        }
        "remove_effects" => {
            if let Some(k) = x["effects"].as_str().and_then(effect_id) {
                e.lose_effect(w, k);
            }
        }
        "clear_all_effects" => e.clear_effects(w),
        "teleport_randomly" => {
            let wide = x["diameter"].as_f64().unwrap_or(16.0);
            mob::jump_away(e, w, wide);
        }
        "play_sound" => {
            if let Some(s) = x["sound"].as_str().and_then(vs_data::sound_id) {
                w.sound_at(None, e.pos, s, e.sound_source(), 1.0, 1.0);
            }
        }
        _ => {}
    }
}

/// The effects of a brewed potion: kind, ticks and strength.
pub fn potion_effects(p: u16) -> Vec<Effect> {
    use effect as f;
    let name = POTION_NAMES.get(p as usize).copied().unwrap_or("water");
    let (long, strong) = (name.starts_with("long_"), name.starts_with("strong_"));
    let base = name.trim_start_matches("long_").trim_start_matches("strong_");
    let pick = |a: i32, b: i32, c: i32| if long { b } else if strong { c } else { a };
    let up = strong as i32;
    let list: Vec<(u8, i32, i32)> = match base {
        "night_vision" => vec![(f::NIGHT_VISION, pick(3600, 9600, 0), 0)],
        "invisibility" => vec![(f::INVISIBILITY, pick(3600, 9600, 0), 0)],
        "leaping" => vec![(f::JUMP_BOOST, pick(3600, 9600, 1800), up)],
        "fire_resistance" => vec![(f::FIRE_RESISTANCE, pick(3600, 9600, 0), 0)],
        "swiftness" => vec![(f::SPEED, pick(3600, 9600, 1800), up)],
        "slowness" => vec![(f::SLOWNESS, pick(1800, 4800, 400), up * 3)],
        "turtle_master" => {
            let t = pick(400, 800, 400);
            vec![(f::SLOWNESS, t, if strong { 5 } else { 3 }), (f::RESISTANCE, t, if strong { 3 } else { 2 })]
        }
        "water_breathing" => vec![(f::WATER_BREATHING, pick(3600, 9600, 0), 0)],
        "healing" => vec![(f::INSTANT_HEALTH, 1, up)],
        "harming" => vec![(f::INSTANT_DAMAGE, 1, up)],
        "poison" => vec![(f::POISON, pick(900, 1800, 432), up)],
        "regeneration" => vec![(f::REGENERATION, pick(900, 1800, 450), up)],
        "strength" => vec![(f::STRENGTH, pick(3600, 9600, 1800), up)],
        "weakness" => vec![(f::WEAKNESS, pick(1800, 4800, 0), 0)],
        "luck" => vec![(f::LUCK, 6000, 0)],
        "slow_falling" => vec![(f::SLOW_FALLING, pick(1800, 4800, 0), 0)],
        "wind_charged" => vec![(f::WIND_CHARGED, 3600, 0)],
        "weaving" => vec![(f::WEAVING, 3600, 0)],
        "oozing" => vec![(f::OOZING, 3600, 0)],
        "infested" => vec![(f::INFESTED, 3600, 0)],
        "freezing" => vec![(f::FREEZING, pick(900, 1800, 0), 0)],
        _ => Vec::new(),
    };
    list.into_iter().map(|(kind, time, level)| Effect { kind, time, level, ambient: false, visible: true }).collect()
}

/// Every effect an item holds: potions, tipped arrows and suspicious stew.
pub fn contents(it: &Stack) -> Vec<Effect> {
    let mut out = it.potion().map_or_else(Vec::new, potion_effects);
    if let Some(Value::Raw(b)) = it.get(component::SUSPICIOUS_STEW_EFFECTS) {
        let mut r = Reader::new(b);
        for _ in 0..r.count(64).unwrap_or(0) {
            let (Ok(k), Ok(t)) = (r.varint(), r.varint()) else { break };
            out.push(Effect { kind: k as u8, time: t, level: 0, ambient: false, visible: true });
        }
    }
    if it.is(item::OMINOUS_BOTTLE) {
        let level = match it.get(component::OMINOUS_BOTTLE_AMPLIFIER) {
            Some(Value::Raw(b)) => Reader::new(b).varint().unwrap_or(0),
            _ => 0,
        };
        out.push(Effect { kind: effect::BAD_OMEN, time: 120000, level, ambient: false, visible: false });
    }
    out
}

/// Gives an effect at once or for its time. `part` weakens instant ones.
pub fn apply(e: &mut Entity, w: &mut World, x: Effect, part: f64, by: Option<Harm>) {
    let undead = e.tag(vs_data::ids::EntityTag::InvertedHealingAndHarm);
    if !matches!(x.kind, effect::INSTANT_HEALTH | effect::INSTANT_DAMAGE) {
        e.add_effect_with(w, x);
    } else if (x.kind == effect::INSTANT_HEALTH) != undead {
        e.recover(w, (part * (4 << x.level) as f64 + 0.5) as i32 as f32, "potion");
    } else {
        let n = (part * (6 << x.level) as f64 + 0.5) as i32;
        e.hurt(w, by.unwrap_or_else(|| Harm::plain(damage::MAGIC)), n as f32);
    }
}

/// `releaseUsingItem`: letting go of the button.
pub fn release(e: &mut Entity, w: &mut World) {
    let Some(u) = e.living.as_ref().and_then(|l| l.using.clone()) else { return };
    let off = u.off_hand;
    let held = u.total - u.left;
    let now = e.gear(gear(off)).clone();
    w.rarely(Some(&mut *e), Rare::LetGo, |_, _| rare::with_item(Event { number: held as f64, ..rare::some() }, &u.stack));
    if now.item == u.stack.item && !now.is_empty() {
        match now.info().kind {
            ItemKind::BowItem => shot::release_bow(e, w, off, held),
            ItemKind::TridentItem => shot::release_trident(e, w, off, held),
            ItemKind::CrossbowItem => shot::load_crossbow(e, w, off, held),
            _ => {}
        }
    }
    stop_using(e);
}

/// Brushing suspicious sand and gravel.
fn brush(e: &mut Entity, w: &mut World, off: bool, n: i32) {
    let Some(h) = looked_at(e, w, Aim::Outline) else { return stop_using(e) };
    if n % 10 != 5 {
        return;
    }
    let s = w.get(h.block);
    let snd = match s.block() {
        block::SUSPICIOUS_SAND => sound::ITEM_BRUSH_BRUSHING_SAND,
        block::SUSPICIOUS_GRAVEL => sound::ITEM_BRUSH_BRUSHING_GRAVEL,
        _ => sound::ITEM_BRUSH_BRUSHING_GENERIC,
    };
    w.sound(Some(e.id), h.block, snd, 1.0, 1.0);
    if let Some(t) = crate::blocks::brush::hides(w, h.block) {
        w.feat(e.id, Feat::Opened(t));
    }
    if s.kind() == Kind::BrushableBlock && crate::blocks::brush::stroke(w, s, h.block, h.face) {
        e.wear_down(w, gear(off), 1);
    }
}

// ---- beds and entities ----

pub fn fall_asleep(e: &mut Entity, w: &mut World, bed: BlockPos) {
    if e.vehicle.is_some() {
        w.dismount(e);
    }
    let s = w.get(bed);
    if s.tag(BlockTag::Beds) {
        w.set_all(bed, s.with_bool(Prop::Occupied, true));
    }
    let c = bed.corner();
    e.set_pose(Pose::Sleeping);
    e.pos = [c[0] + 0.5, c[1] + 0.6875, c[2] + 0.5];
    e.vel = [0.0; 3];
    e.needs_sync = true;
    if let Some(l) = &mut e.living {
        l.sleeping = Some(bed);
        l.using = None;
    }
    if e.player().is_some() {
        e.p().sleep = 0;
        e.p().counts.reset(custom_stat::TIME_SINCE_REST);
        e.tick_off(if s.kind() == Kind::StrawBedBlock { custom_stat::SLEEP_IN_STRAW_BED } else { custom_stat::SLEEP_IN_BED });
        w.feat(e.id, Feat::Slept);
    }
}

pub fn use_entity(e: &mut Entity, w: &mut World, r: &mut Reader) -> Result<()> {
    let id = r.varint()?;
    let off = r.varint()? != 0;
    let at = r.lp_vec3()?;
    e.flags.sneaking = r.bool()?;
    if w.entities.get(id).is_none() && id != e.id {
        w.rarely(Some(&mut *e), Rare::Strange, |_, _| Event { number: id as f64, list: vec![crate::plugins::hand(off)], to: Some(rare::vector(at)), ..rare::some() });
    }
    let Some(t) = w.entities.get(id) else { return Ok(()) };
    let far = e.attr(vs_data::ids::attribute::ENTITY_INTERACTION_RANGE) + 3.0;
    if e.is_dead() || e.is_spectator() || dist2_to(&t.aabb(), e.eyes()) > far * far {
        return Ok(());
    }
    if !w.env.border().has(t.block()) {
        return Ok(());
    }
    if t.player().is_some() && e.flags.sneaking && !off && w.env.set.trading {
        e.p().said.push(crate::player::Said::Trade(id));
        return Ok(());
    }
    // Carts may be ridden and opened by anyone.
    let cart = matches!(&t.body, crate::entity::Body::Vehicle(_)) && data().entities[t.kind as usize].name.contains("minecart");
    if t.is_property() && !cart && w.protected(t.block(), e.uuid) {
        e.refuse();
        return Ok(());
    }
    let before = e.p().inv.hand(off).clone();
    if cooling(e, &before) {
        return Ok(());
    }
    if w.heeds(On::UseEntity) {
        let target = w.entities.get(id).map(crate::plugins::being);
        if !crate::plugins::allow(e, w, Event { target, item: crate::plugins::an_item(&before), screen: crate::plugins::hand(off), ..crate::plugins::event(On::UseEntity) }) {
            return Ok(());
        }
    }
    let mut heard = false;
    let d = w.with_entity(id, |w, t| {
        let d = match &t.body {
            crate::entity::Body::Vehicle(_) => vehicle::used(t, e, w, off, at),
            crate::entity::Body::Mob(_) => mob::used(t, e, w, off, at),
            crate::entity::Body::Touch(_) => {
                crate::entity::display::used(t, e, w);
                Did::Quiet
            }
            _ => Did::Pass,
        };
        // Vehicles, frames and the like are used without a noise of their own.
        heard = matches!(&t.body, crate::entity::Body::Mob(_)) && t.kind != vs_data::ids::entity::ARMOR_STAND;
        let d = if d.worked() || before.is_empty() || t.living.is_none() {
            d
        } else {
            heard = true;
            mob::item_on(t, e, w, off, &before)
        };
        if d.worked() {
            w.feat(e.id, Feat::Met(Snap::of(t), before.clone()));
        }
        d
    });
    if e.creative() && e.p().inv.hand(off).item == before.item && e.p().inv.hand(off).count < before.count {
        e.p().inv.hand_mut(off).count = before.count;
    }
    match d {
        Some(Did::Done | Did::Told) => {
            e.swing(w, off, true);
            if let (true, Some(at)) = (heard, w.entities.get(id).map(|t| t.pos)) {
                w.notice_at(ev::ENTITY_INTERACT, at, e, None);
            }
        }
        _ => {}
    }
    Ok(())
}

/// Opens the screen of a cart or trader the player just used, now that it is back in the world.
pub fn finish_ride(w: &mut World, id: i32) {
    let Some(what) = w.entities.player(id).and_then(|p| p.wants_cart.take()) else { return };
    let Some(t) = w.entities.get(what) else { return };
    let (cart, mount) = (matches!(t.body, crate::entity::Body::Vehicle(_)), crate::entity::mob::has_screen(t));
    w.with_entity(id, |w, e| match () {
        () if cart => crate::menu::open_cart(e, w, what),
        () if mount => crate::menu::open_mount(e, w, what),
        () => crate::entity::trade::open(e, w, what),
    });
}

/// `findRespawnAndUseSpawnBlock`: where a player with a bed or anchor comes back.
/// `uses` takes a charge out of an anchor.
pub fn respawn_place(e: &Entity, w: &mut World, h: crate::player::Home, uses: bool) -> Option<([f64; 3], f32)> {
    let (p, forced) = (h.at, h.forced);
    let s = w.get(p);
    let facing = |at: [f64; 3]| {
        let d = [p.x as f64 + 0.5 - at[0], p.z as f64 + 0.5 - at[2]];
        (vs_math::mth::atan2(d[1], d[0]) * (180.0f32 / std::f32::consts::PI) as f64 - 90.0) as f32
    };
    if s.kind() == Kind::RespawnAnchorBlock && w.env.dimension.kind() == vs_data::Dimension::Nether && (forced || s.val(Prop::Charges) > 0) {
        let at = crate::player::stand_around(e, w, p)?;
        if uses && !forced {
            w.set_all(p, s.with(Prop::Charges, s.val(Prop::Charges) - 1));
        }
        return Some((at, facing(at)));
    }
    // Straw beds never hold anybody's place.
    if s.kind() == Kind::BedBlock && w.env.dimension.kind() == vs_data::Dimension::Overworld {
        let at = crate::player::stand_near(e, w, p, Dir::from_id(s.val(Prop::Facing)))?;
        return Some((at, facing(at)));
    }
    let clear = |w: &World, q: BlockPos| !w.get(q).solid() && !w.get(q).has_fluid();
    (forced && clear(w, p) && clear(w, p.rel(Dir::Up))).then_some(([p.x as f64 + 0.5, p.y as f64 + 0.1, p.z as f64 + 0.5], h.yaw))
}

// ---- picking blocks, signs and books ----

fn pick(e: &mut Entity, w: &mut World, s: Stack, k: Rare, ev: Event) {
    if s.is_empty() {
        return;
    }
    if rare::on(k) {
        let inv = &mut e.p().inv;
        let (from, to) = (inv.find(&s).map_or(-1, |i| i as i32), inv.best_hotbar_slot());
        let ev = rare::with_item(Event { number: from as f64, screen: from.clamp(-1, 8).max(if from > 8 || from < 0 { to as i32 } else { from }).to_string(), ..ev }, &s);
        if w.rare(Some(&mut *e), k, ev).is_none() {
            return;
        }
    }
    let creative = e.creative();
    let inv = &mut e.p().inv;
    if let Some(i) = inv.find(&s) {
        if i < 9 {
            inv.selected = i;
        } else {
            let to = inv.best_hotbar_slot();
            inv.selected = to;
            inv.slots.swap(to, i);
        }
    } else if creative {
        let to = inv.best_hotbar_slot();
        inv.selected = to;
        if let Some(free) = (!inv.slots[to].is_empty()).then(|| inv.free_slot()).flatten() {
            inv.slots.swap(to, free);
        }
        inv.slots[to] = s;
    } else {
        return;
    }
    let mut o = Writer::packet(play_out::SET_HELD_SLOT);
    o.varint(e.p().inv.selected as i32);
    e.p().send(&o);
}

pub fn pick_block(e: &mut Entity, w: &mut World, p: BlockPos) {
    if !e.reaches(p, 1.0) || !w.loaded(p) {
        return;
    }
    let s = w.get(p);
    let mut it = s.block_info().item;
    if s.kind() == Kind::FlowerPotBlock && s.block() != block::FLOWER_POT {
        it = s.block_info().other("potted").map_or(it, |b| data().blocks[b as usize].item);
    }
    let ev = rare::at(w, p);
    pick(e, w, Stack::new(it, 1), Rare::PickBlock, ev);
}

pub fn pick_entity(e: &mut Entity, w: &mut World, id: i32) {
    let Some(t) = w.entities.get(id) else { return };
    let far = e.attr(vs_data::ids::attribute::ENTITY_INTERACTION_RANGE) + 3.0;
    if dist2_to(&t.aabb(), e.eyes()) <= far * far {
        let (s, ev) = (vehicle::item_of(t), rare::about(t));
        pick(e, w, s, Rare::PickEntity, ev);
    }
}

pub fn sign_written(e: &mut Entity, w: &mut World, r: &mut Reader) -> Result<()> {
    let (x, y, z) = r.pos()?;
    let p = BlockPos::new(x, y, z);
    let mut lines = Vec::with_capacity(4);
    for _ in 0..4 {
        // Formatting codes are not allowed here.
        let (mut clean, mut skip) = (String::new(), false);
        for c in r.str(384)?.chars() {
            if skip {
                skip = false;
            } else if c == '§' {
                skip = true;
            } else {
                clean.push(c);
            }
        }
        lines.push(clean);
    }
    let side = (r.varint()? != 1) as usize;
    let me = e.id;
    if let Some(Data::Sign(t)) = w.block_entity(p).map(|b| &mut b.data) {
        if t.waxed || t.editor != Some(me) {
            return Ok(());
        }
        t.editor = None;
        if w.heeds(On::Sign) {
            let ev = Event { block: crate::plugins::block(w, p, w.get(p)), text: lines.join("\n"), screen: if side == 0 { "front" } else { "back" }.into(), ..crate::plugins::event(On::Sign) };
            match crate::plugins::ask(Some(e), w, ev) {
                Ok(ev) => lines = ev.text.split('\n').chain(std::iter::repeat("")).take(4).map(str::to_owned).collect(),
                Err(_) => return Ok(()),
            }
        }
        let Some(Data::Sign(t)) = w.block_entity(p).map(|b| &mut b.data) else { return Ok(()) };
        for (a, b) in t.sides[side].lines.iter_mut().zip(&lines) {
            // What a plugin wrote may have colours.
            *a = b.strip_prefix('\u{1}').and_then(crate::game::message).unwrap_or_else(|| b.as_str().into());
        }
        w.show_block_entity(p);
    }
    Ok(())
}

pub fn book_written(e: &mut Entity, w: &mut World, r: &mut Reader) -> Result<()> {
    let slot = r.varint()?;
    let mut pages = Vec::new();
    for _ in 0..r.count(100)? {
        pages.push(r.str(1024)?.to_owned());
    }
    let title = if r.bool()? { Some(r.str(32)?.to_owned()) } else { None };
    if !(0..9).contains(&slot) && slot != OFF_HAND as i32 {
        return Ok(());
    }
    if !e.p().inv.slots[slot as usize].is(item::WRITABLE_BOOK) {
        return Ok(());
    }
    let mut title = title;
    if w.heeds(On::Book) {
        let ev = Event { item: crate::plugins::an_item(&e.p().inv.slots[slot as usize]), text: title.clone().unwrap_or_default(), list: pages.clone(), number: slot as f64, screen: if title.is_some() { "signed".into() } else { String::new() }, ..crate::plugins::event(On::Book) };
        match crate::plugins::ask(Some(&mut *e), w, ev) {
            Ok(ev) => {
                pages = ev.list;
                pages.truncate(100);
                title = title.map(|_| ev.text.chars().take(32).collect());
            }
            Err(_) => {
                crate::menu::resend(e, w);
                return Ok(());
            }
        }
    }
    let author = e.p().profile.name.clone();
    let s = &mut e.p().inv.slots[slot as usize];
    let mut o = Writer::new();
    let Some(title) = title else {
        o.varint(pages.len() as i32);
        pages.iter().for_each(|p| _ = o.str(p).bool(false));
        s.set(component::WRITABLE_BOOK_CONTENT, Value::Raw(o.0.into()));
        return Ok(());
    };
    o.str(&title).bool(false).str(&author).varint(0).varint(pages.len() as i32);
    for p in &pages {
        vs_net::nbt::Nbt::from(p.as_str()).write(&mut o);
        o.bool(false);
    }
    o.bool(true);
    let mut book = Stack::new(item::WRITTEN_BOOK, 1);
    book.set(component::WRITTEN_BOOK_CONTENT, Value::Raw(o.0.into()));
    *s = book;
    Ok(())
}

/// Whether an eye here was the last one missing in a frame around an End portal. Returns where the portal starts.
///
/// Mojang turns the pattern every way but not the direction the frames look, so a few odd frames work as well.
fn full_frame(w: &World, p: BlockPos) -> Option<BlockPos> {
    use vs_data::ids::val;
    const ROUND: [Dir; 4] = [Dir::North, Dir::South, Dir::West, Dir::East];
    let good = |q: BlockPos, face: u8| {
        let s = w.get(q);
        s.kind() == Kind::EndPortalFrameBlock && s.on(Prop::Eye) && s.val(Prop::Facing) == face
    };
    for (x, z) in (0..5).flat_map(|z| (0..5).map(move |x| (x, z))) {
        let corner = p.add(x, 0, z);
        for (below, up) in [true, false].into_iter().flat_map(|b| ROUND.map(|u| (b, u))) {
            let (down, right) = (up.opposite(), if below { up.clockwise() } else { up.clockwise().opposite() });
            let at = |a: i32, b: i32| corner.rel_n(right, a).rel_n(down, b);
            let ok = (1..4).all(|i| good(at(i, 0), val::NORTH) && good(at(i, 4), val::SOUTH) && good(at(0, i), val::WEST) && good(at(4, i), val::EAST));
            if ok {
                return Some(corner.add(-3, 0, -3));
            }
        }
    }
    None
}

/// `DragonEggBlock.teleport`.
pub fn egg_escapes(w: &mut World, s: State, p: BlockPos) {
    for _ in 0..1000 {
        let r = &mut w.rng;
        let mut d = |n| r.next_int_bounded(n) - r.next_int_bounded(n);
        let (x, y, z) = (d(16), d(8), d(16));
        let q = BlockPos::new(p.x + x, p.y + y, p.z + z);
        if w.get(q).is_air() && !w.get(q.rel(Dir::Down)).is_air() && w.env.border().has(q) && w.inside(q.y) {
            let packed = (x + 16) << 16 | (y + 8) << 8 | (z + 16);
            w.level_event(None, 2015, p, packed);
            w.set(q, s, flag::CLIENTS);
            w.remove(p, false);
            return;
        }
    }
}

