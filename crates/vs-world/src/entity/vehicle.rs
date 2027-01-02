//! Minecarts, boats, and things that hang on blocks or stand still: frames, paintings, crystals, cushions, knots.

use crate::rare::{self, Rare};
use vs_plugin::kit::{Event, On};
use super::physics::{Mover, Mover3};
use super::tnt::Blast;
use super::track::Val;
use super::{Body, Entity, Harm};
use crate::blocks::container::{self, Holder, fullness, suck};
use crate::blocks::rails::{is_rail, is_slope};
use crate::geo::{Aabb, V3, add, dist2, flat2, inflate, overlap, scale, shifted, sub};
use crate::interact::Did;
use crate::item::Stack;
use crate::player::wrap_degrees;
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::update::Source;
use crate::world::World;
use std::path::Path;
use std::sync::OnceLock;
use vs_data::ids::{BlockTag, DamageTag, EntityTag, ItemTag, Kind, Prop, block, damage, entity, game_event as ev, item, play_out, sound, val};
use vs_data::{DataError, State, data};
use vs_math::mth;
use vs_math::random::RandomSource;
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Result, Writer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Afloat {
    #[default]
    Land,
    Water,
    Under,
    UnderFlowing,
    Air,
}

#[derive(Debug, Default)]
pub struct Vehicle {
    pub items: Option<Vec<Stack>>,
    /// Shaking after a hit.
    hurt: i32,
    hurt_dir: i32,
    damage: f32,
    flipped: bool,
    /// TNT carts: ticks left, below zero when not lit.
    fuse: i32,
    lit_by: Option<i32>,
    fuel: i32,
    push: [f64; 2],
    /// Hopper carts switched off by a rail.
    off: bool,
    boat: Boat,
    hung: Option<Hung>,
    /// End crystals: where the beam goes, and whether they stand on a slab of bedrock.
    beam: Option<BlockPos>,
    bottom: bool,
    /// Another block than usual in a cart, and how high it sits.
    shown: Option<State>,
    raised: Option<i32>,
}

#[derive(Debug, Default)]
struct Boat {
    now: Afloat,
    before: Afloat,
    level: f64,
    slip: f32,
    spin: f32,
    last_dy: f64,
    drowned: i32,
    paddles: [bool; 2],
    stroke: [f32; 2],
    bubble: i32,
    bubbles_down: bool,
    over_bubbles: bool,
}

/// Something fixed to a block.
#[derive(Debug, Default)]
struct Hung {
    at: BlockPos,
    face: Dir,
    half: V3,
    item: Stack,
    turn: i32,
    painting: usize,
    colour: u8,
    age: i32,
    /// Nobody can take it off, change it or make it fall.
    fixed: bool,
    /// How likely the thing in it falls out with the frame. Always, if nobody says otherwise.
    drops: Option<f32>,
}

/// Width and height of paintings, and whether they come up at random.
static PAINTINGS: OnceLock<Vec<([i32; 2], bool)>> = OnceLock::new();

pub fn load(root: &Path) -> std::result::Result<(), DataError> {
    let placeable = data().tagged("painting_variant", "placeable");
    let mut all = Vec::new();
    for (i, n) in data().entries("painting_variant").iter().enumerate() {
        let p = root.join("datagen/generated/data/minecraft/painting_variant").join(format!("{}.json", n.trim_start_matches("minecraft:")));
        let j: serde_json::Value = vs_data::read_json(&p)?;
        let n = |k: &str| j[k].as_i64().unwrap_or(1) as i32;
        all.push(([n("width"), n("height")], placeable.contains(&(i as u16))));
    }
    _ = PAINTINGS.set(all);
    Ok(())
}

pub fn is_cart(k: u16) -> bool {
    use entity::*;
    matches!(k, MINECART | CHEST_MINECART | HOPPER_MINECART | FURNACE_MINECART | TNT_MINECART | SPAWNER_MINECART | COMMAND_BLOCK_MINECART)
}

fn is_hanging(k: u16) -> bool {
    matches!(k, entity::ITEM_FRAME | entity::GLOW_ITEM_FRAME | entity::PAINTING)
}

impl Vehicle {
    pub fn values(&self, out: &mut Vec<(u8, Val)>, kind: u16) {
        if let Some(h) = &self.hung {
            match kind {
                entity::PAINTING => {
                    out.push((8, Val::Dir(h.face)));
                    out.push((9, Val::Raw(34, vec_varint(h.painting as i32 + 1))));
                }
                entity::ITEM_FRAME | entity::GLOW_ITEM_FRAME => {
                    out.push((8, Val::Dir(h.face)));
                    out.push((9, Val::Item(h.item.clone())));
                    out.push((10, Val::Int(h.turn)));
                }
                entity::CUSHION => out.push((8, Val::Raw(43, vec_varint(h.colour as i32)))),
                _ => {}
            }
            return;
        }
        if kind == entity::END_CRYSTAL {
            out.push((8, Val::MaybePos(self.beam)));
            out.push((9, Val::Bool(self.bottom)));
            return;
        }
        out.push((8, Val::Int(self.hurt)));
        out.push((9, Val::Int(if self.hurt_dir == 0 { 1 } else { self.hurt_dir })));
        out.push((10, Val::Float(self.damage)));
        if is_cart(kind) {
            if let Some(s) = self.shown {
                out.push((11, Val::Raw(15, vec_varint(s.0 as i32))));
            }
            if let Some(n) = self.raised {
                out.push((12, Val::Int(n)));
            }
            if kind == entity::FURNACE_MINECART {
                out.push((13, Val::Bool(self.fuel > 0)));
            }
        } else {
            out.push((11, Val::Bool(self.boat.paddles[0])));
            out.push((12, Val::Bool(self.boat.paddles[1])));
            out.push((13, Val::Int(self.boat.bubble)));
        }
    }

    /// What a comparator reads through a block with this frame on the far side.
    pub fn frame_signal(&self, d: Dir) -> Option<i32> {
        let h = self.hung.as_ref()?;
        (h.face == d).then_some(if h.item.is_empty() { 0 } else { h.turn % 8 + 1 })
    }

    /// Half the size of things whose box is not square.
    #[inline]
    pub fn half(&self) -> Option<V3> {
        self.hung.as_ref().filter(|h| h.half[0] > 0.0).map(|h| h.half)
    }

    pub fn is_frame(&self) -> bool {
        self.hung.is_some()
    }

    /// The number clients get with the packet that adds the entity.
    pub fn extra(&self) -> i32 {
        self.hung.as_ref().map_or(0, |h| h.face as i32)
    }
}

fn vec_varint(v: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.varint(v);
    w.0
}

fn body(e: &mut Entity) -> &mut Vehicle {
    match &mut e.body {
        Body::Vehicle(v) => v,
        _ => unreachable!("only vehicles get here"),
    }
}

pub(super) fn is_hung(e: &Entity) -> bool {
    state(e).hung.is_some()
}

pub(super) fn is_flipped(e: &Entity) -> bool {
    state(e).flipped
}

fn state(e: &Entity) -> &Vehicle {
    match &e.body {
        Body::Vehicle(v) => v,
        _ => unreachable!("only vehicles get here"),
    }
}

// ---- in the words of Mojang's files ----

/// What is told about a vehicle, a frame or a painting.
pub fn describe(e: &Entity, c: &mut Compound) {
    let Body::Vehicle(v) = &e.body else { return };
    if let Some(h) = &v.hung {
        c.set("block_pos", vec![h.at.x, h.at.y, h.at.z]);
        c.set("Facing", h.face.id() as i8);
        c.set("Fixed", h.fixed);
        if e.kind == entity::PAINTING {
            c.set("variant", &*data().entries("painting_variant")[h.painting]);
        } else {
            c.set("ItemRotation", h.turn as i8);
            c.set("ItemDropChance", h.drops.unwrap_or(1.0));
            if !h.item.is_empty() {
                c.set("Item", crate::told::nbt(&h.item));
            }
        }
        return;
    }
    if e.kind == entity::END_CRYSTAL {
        c.set("ShowBottom", v.bottom);
        if let Some(p) = v.beam {
            c.set("beam_target", vec![p.x, p.y, p.z]);
        }
        return;
    }
    if let Some(s) = v.shown {
        c.set("DisplayState", crate::block_entity::state_nbt(s));
    }
    if let Some(n) = v.raised {
        c.set("DisplayOffset", n);
    }
    match e.kind {
        entity::TNT_MINECART => c.set("fuse", v.fuse),
        entity::HOPPER_MINECART => c.set("Enabled", !v.off),
        entity::FURNACE_MINECART => {
            c.set("Fuel", v.fuel);
            c.set("PushX", v.push[0]);
            c.set("PushZ", v.push[1]);
        }
        _ => {}
    }
}

/// Changes what is said. `w` is there for things in a world; those that only come into it have none.
pub fn told(e: &mut Entity, w: Option<&mut World>, c: &Compound) {
    let kind = e.kind;
    let Body::Vehicle(v) = &mut e.body else { return };
    let int = |k: &str| c.int(k).map(|n| n as i32);
    if let (Some(b), true) = (int("Invisible"), v.hung.is_some()) {
        e.flags.invisible = b != 0;
    }
    if let Some(h) = &mut v.hung {
        let old = (h.at, h.item.clone());
        int("Fixed").into_iter().for_each(|b| h.fixed = b != 0);
        c.float("ItemDropChance").into_iter().for_each(|n| h.drops = Some(n as f32).filter(|n| *n < 1.0));
        int("ItemRotation").into_iter().for_each(|n| h.turn = n.rem_euclid(8));
        if let Some(i) = c.compound("Item") {
            h.item = if i.0.is_empty() { Stack::EMPTY } else { Stack::read_nbt(i) };
        }
        if let Some(n) = c.str("variant").and_then(|n| data().entry("painting_variant", n.trim_start_matches("minecraft:"))) {
            h.painting = n as usize;
        }
        if let Some(Nbt::IntArray(p)) = c.get("block_pos")
            && let [x, y, z] = p[..]
        {
            h.at = BlockPos::new(x, y, z);
        }
        int("Facing").filter(|n| (0..6).contains(n)).into_iter().for_each(|n| h.face = Dir::from_id(n as u8));
        if c.get("Facing").is_some() || c.get("block_pos").is_some() || c.get("variant").is_some() || c.get("Item").is_some() {
            let (at, half) = hung_place(h.at, h.face, kind, h.painting, crate::maps::number(&h.item).is_some());
            h.half = half;
            let face = h.face;
            let now = h.at;
            (e.pos, e.sync_pos) = (at, true);
            (e.yaw, e.pitch) = turned(face);
            if let Some(w) = w {
                crate::maps::out_of_frame(w, &old.1, old.0);
                w.update_comparators(old.0, block::AIR);
                w.update_comparators(now, block::AIR);
            }
        }
        return;
    }
    int("ShowBottom").into_iter().for_each(|b| v.bottom = b != 0);
    if let Some(Nbt::IntArray(p)) = c.get("beam_target") {
        v.beam = if let [x, y, z] = p[..] { Some(BlockPos::new(x, y, z)) } else { None };
    }
    if !is_cart(kind) {
        return;
    }
    if let Some(s) = c.get("DisplayState") {
        v.shown = s.as_compound().and_then(crate::block_entity::read_state).or_else(|| s.as_str().and_then(crate::feature::template::state_of));
    }
    int("DisplayOffset").into_iter().for_each(|n| v.raised = Some(n));
    int("Enabled").into_iter().for_each(|b| v.off = b == 0);
    int("Fuel").into_iter().for_each(|n| v.fuel = n);
    if kind == entity::TNT_MINECART {
        int("fuse").into_iter().for_each(|n| v.fuse = n);
    }
    c.float("PushX").into_iter().for_each(|n| v.push[0] = n);
    c.float("PushZ").into_iter().for_each(|n| v.push[1] = n);
}

fn turned(face: Dir) -> (f32, f32) {
    match face {
        Dir::Up => (0.0, -90.0),
        Dir::Down => (0.0, 90.0),
        f => (f.yaw(), 0.0),
    }
}

/// Hangs a frame or painting because a plugin or a command says so: at the first wall there is, or in the middle of the air.
pub fn hang_there(w: &mut World, kind: u16, p: BlockPos, c: &Compound) -> i32 {
    let mut ways = vec![Dir::East, Dir::North, Dir::West, Dir::South];
    if kind != entity::PAINTING {
        ways.extend([Dir::Up, Dir::Down]);
    }
    let bare = |face: Dir| Hung { at: p, face, half: [0.0; 3], item: Stack::EMPTY, turn: 0, painting: 0, colour: 0, age: 0, fixed: false, drops: None };
    let mut h = ways.into_iter().map(|d| bare(d.opposite())).find(|h| hangs(w, 0, kind, h)).unwrap_or_else(|| bare(Dir::South));
    let (at, half) = hung_place(p, h.face, kind, 0, false);
    h.half = half;
    let face = h.face;
    let mut e = make(w, kind, at);
    (e.yaw, e.pitch) = turned(face);
    body(&mut e).hung = Some(h);
    super::born::number(&mut e, w, c);
    crate::snbt::apply(&mut e, c);
    told(&mut e, None, c);
    w.add_entity(e)
}

// ---- making them ----

fn named(kind: u16) -> &'static str {
    data().entities[kind as usize].name.trim_start_matches("minecraft:")
}

fn make(w: &mut World, kind: u16, at: V3) -> Entity {
    let n = named(kind);
    let size = match kind {
        entity::CHEST_MINECART => 27,
        entity::HOPPER_MINECART => 5,
        _ if n.contains("chest_") => 27,
        _ => 0,
    };
    let v = Vehicle { items: (size > 0).then(|| vec![Stack::EMPTY; size]), fuse: -1, hurt_dir: 1, ..Vehicle::default() };
    Entity::new(w, kind, at, Body::Vehicle(Box::new(v)))
}

/// Vehicles share their names with their items.
fn kind_for(it: &Stack) -> Option<u16> {
    data().entity_id(&it.info().name)
}

pub fn place_cart(w: &mut World, at: V3, it: &Stack) -> Option<i32> {
    let mut e = make(w, kind_for(it)?, at);
    e.name = it.custom_name();
    let id = w.add_entity(e);
    made(w, id);
    Some(id)
}

/// A boat out of nothing, whether it fits or not.
pub fn summon(w: &mut World, at: V3, kind: u16, c: &vs_net::nbt::Compound) -> i32 {
    let mut e = make(w, kind, at);
    super::born::number(&mut e, w, c);
    crate::snbt::apply(&mut e, c);
    told(&mut e, None, c);
    let id = w.add_entity(e);
    super::born::seat_all(w, id, c);
    id
}

/// Puts a boat on land or water. Fails where it does not fit.
/// Boats need room: walls, players and mobs are in the way. `by` is the player who places it; dispensers do not look.
pub fn place_boat(w: &mut World, by: Option<&Entity>, at: V3, yaw: f32, it: &Stack) -> Option<i32> {
    let kind = kind_for(it)?;
    let mut e = make(w, kind, at);
    e.yaw = yaw;
    e.name = it.custom_name();
    let b = e.aabb();
    let near = crate::geo::grow(b, 1e-7);
    if let Some(by) = by {
        let stands_here = by.pushable(w) && crate::geo::overlap(&near, &by.aabb());
        if stands_here || !w.is_free(&b, Mover3::NOBODY, 0) || w.entities.any(&near, |o| o.id != by.id && !o.removed && o.pushable(w)) {
            return None;
        }
    }
    let id = w.add_entity(e);
    made(w, id);
    Some(id)
}

/// Plugins hear of a new boat or minecart. If they do not want it, it goes.
fn made(w: &mut World, id: i32) {
    if rare::on(Rare::Vehicle)
        && let Some(ev) = w.entities.get(id).map(rare::about)
        && w.rare(None, Rare::Vehicle, ev).is_none()
    {
        w.remove_later(id);
    }
}

pub fn place_crystal(w: &mut World, at: V3, bottom: bool) -> i32 {
    let mut e = make(w, entity::END_CRYSTAL, at);
    body(&mut e).bottom = bottom;
    w.add_entity(e)
}

/// Points the beam of an End crystal somewhere.
pub fn beam(e: &mut Entity, to: Option<BlockPos>) {
    body(e).beam = to;
}

fn hung_place(at: BlockPos, face: Dir, kind: u16, painting: usize, map: bool) -> (V3, V3) {
    let (x, y, z) = face.offset();
    let mut c = add(at.center(), scale([x as f64, y as f64, z as f64], -0.46875));
    let (mut wide, mut high) = if map { (1.0, 1.0) } else { (0.75, 0.75) };
    if kind == entity::PAINTING {
        let [a, b] = PAINTINGS.get().map_or([1, 1], |p| p[painting].0);
        (wide, high) = (a as f64, b as f64);
        let off = |n: i32| if n % 2 == 0 { 0.5 } else { 0.0 };
        let (lx, _, lz) = face.clockwise().opposite().offset();
        c = add(c, [lx as f64 * off(a), off(b), lz as f64 * off(a)]);
    }
    let size = match face {
        Dir::West | Dir::East => [0.0625, high, wide],
        Dir::Down | Dir::Up => [wide, 0.0625, wide],
        _ => [wide, high, 0.0625],
    };
    (c, scale(size, 0.5))
}

fn around(c: V3, half: V3) -> Aabb {
    [c[0] - half[0], c[1] - half[1], c[2] - half[2], c[0] + half[0], c[1] + half[1], c[2] + half[2]]
}

fn hangs(w: &World, id: i32, kind: u16, h: &Hung) -> bool {
    let (c, half) = hung_place(h.at, h.face, kind, h.painting, crate::maps::number(&h.item).is_some());
    let b = around(c, half);
    if !w.is_free(&b, Mover3::NOBODY, i32::MIN) {
        return false;
    }
    let holds = |p: BlockPos| {
        let s = w.get(p);
        s.solid() || h.face.is_horizontal() && crate::blocks::signal::is_diode(s)
    };
    let frame = kind != entity::PAINTING;
    if frame && !holds(h.at.rel(h.face.opposite())) {
        return false;
    }
    if !frame {
        let (x, _, z) = h.face.offset();
        let back = crate::geo::grow(shifted(b, [x as f64 * -0.5, 0.0, z as f64 * -0.5]), -1.0e-7);
        if !super::physics::blocks_in(&back).all(holds) {
            return false;
        }
    }
    !w.entities.any(&b, |o| {
        o.id != id && is_hanging(o.kind) && matches!(&o.body, Body::Vehicle(v) if v.hung.as_ref().is_some_and(|x| x.face == h.face || !frame && o.kind == kind))
    })
}

/// Hangs a frame or painting. `None` if this is no place for one, false if it has no room.
pub fn hang(w: &mut World, by: Option<&mut Entity>, p: BlockPos, face: Dir, it: &Stack) -> Option<bool> {
    let kind = kind_for(it)?;
    if kind == entity::PAINTING && !face.is_horizontal() {
        return None;
    }
    let mut h = Hung { at: p, face, half: [0.0; 3], item: Stack::EMPTY, turn: 0, painting: 0, colour: 0, age: 0, fixed: false, drops: None };
    if kind == entity::PAINTING {
        let all = PAINTINGS.get()?;
        let mut fits = Vec::new();
        for (i, (size, _)) in all.iter().enumerate().filter(|(_, p)| p.1) {
            h.painting = i;
            if hangs(w, 0, kind, &h) {
                fits.push((i, size[0] * size[1]));
            }
        }
        let most = fits.iter().map(|f| f.1).max();
        fits.retain(|f| Some(f.1) == most);
        if fits.is_empty() {
            return Some(false);
        }
        h.painting = fits[w.rng.next_int_bounded(fits.len() as i32) as usize].0;
    } else if !hangs(w, 0, kind, &h) {
        return Some(false);
    }
    let (c, half) = hung_place(p, face, kind, h.painting, false);
    h.half = half;
    let mut e = make(w, kind, c);
    (e.yaw, e.pitch) = match face {
        Dir::Up => (0.0, -90.0),
        Dir::Down => (0.0, 90.0),
        f => (f.yaw(), 0.0),
    };
    e.name = it.custom_name();
    body(&mut e).hung = Some(h);
    if !w.rare_ok(by, Rare::Hang, |w, _| rare::with_item(Event { screen: face.name().into(), block: rare::at(w, p.rel(face.opposite())).block, ..rare::about(&e) }, it)) {
        return Some(false);
    }
    let snd = match kind {
        entity::PAINTING => sound::ENTITY_PAINTING_PLACE,
        entity::GLOW_ITEM_FRAME => sound::ENTITY_GLOW_ITEM_FRAME_PLACE,
        _ => sound::ENTITY_ITEM_FRAME_PLACE,
    };
    e.sound(w, snd, 1.0, 1.0);
    w.notice_here(ev::ENTITY_PLACE, e.pos);
    w.add_entity(e);
    w.update_comparators(p, block::AIR);
    Some(true)
}

/// `CushionItem.useOn`: puts a cushion on top of what was clicked.
pub fn place_cushion(w: &mut World, by: &Entity, h: &super::physics::Hit, it: &Stack) -> bool {
    let (mut face, mut at) = (h.face, h.at);
    let clicked = w.get(h.block);
    if clicked.tag(BlockTag::CushionUsesCollisionShape) {
        // One looks into these, but things stand on their rim or bottom.
        let from = by.eyes();
        let ray = sub(h.at, from);
        let to = add(h.at, scale(ray, 0.001 / crate::geo::len2(ray).sqrt().max(1e-9)));
        let mut parts = Vec::new();
        w.solid_parts(clicked, h.block, Mover3::NOBODY, &mut parts);
        if let Some((t, axis, positive)) = crate::geo::clip(parts.into_iter(), from, to) {
            face = [[Dir::West, Dir::East], [Dir::Down, Dir::Up], [Dir::North, Dir::South]][axis][positive as usize];
            at = add(from, scale(sub(to, from), t));
        }
    }
    if face != Dir::Up {
        return false;
    }
    let p = crate::blocks::place::Place::new(w, h.block, face, at, h.inside, (by.yaw, by.pitch), by.flags.sneaking, it.item).pos;
    let mut e = make(w, entity::CUSHION, [p.x as f64 + 0.5, at[1], p.z as f64 + 0.5]);
    e.yaw = Dir::from_yaw(by.yaw).yaw();
    e.name = it.custom_name();
    let b = e.aabb();
    if !cushion_stays(w, &b) || buried(w, &b) || w.entities.any(&b, |o| o.kind == entity::CUSHION) {
        return false;
    }
    let Some(colour) = (0..16).find(|c| coloured_cushion(*c).item == it.item) else { return false };
    body(&mut e).hung = Some(Hung { at: block_at(e.pos), face: Dir::Up, half: [0.0; 3], item: Stack::EMPTY, turn: 0, painting: 0, colour, age: 0, fixed: false, drops: None });
    w.sound_at(None, e.pos, sound::ENTITY_CUSHION_PLACE, Source::Blocks, 0.75, 0.8);
    w.notice_at(ev::ENTITY_PLACE, e.pos, by, None);
    w.add_entity(e);
    true
}

/// Whether walls fill all of the thin space a cushion rests in.
fn buried(w: &World, b: &Aabb) -> bool {
    let space = crate::geo::grow([b[0], b[1], b[2], b[3], b[1] + 0.015625, b[5]], -1e-7);
    let walls: Vec<Aabb> = w.walls(&space, Mover3::NOBODY).into_iter().filter(|x| overlap(x, &space)).collect();
    // Between two neighbouring edges nothing changes, so one point of each part is enough.
    let edges = |a: usize| {
        let mut all: Vec<f64> = walls.iter().flat_map(|x| [x[a], x[a + 3]]).filter(|c| *c > space[a] && *c < space[a + 3]).collect();
        all.extend([space[a], space[a + 3]]);
        all.sort_by(f64::total_cmp);
        all.windows(2).filter(|c| c[1] - c[0] > 1e-7).map(|c| (c[0] + c[1]) / 2.0).collect::<Vec<_>>()
    };
    let (x, y, z) = (edges(0), edges(1), edges(2));
    let full = |p: V3| walls.iter().any(|b| (0..3).all(|a| b[a] <= p[a] && p[a] <= b[a + 3]));
    x.iter().all(|x| y.iter().all(|y| z.iter().all(|z| full([*x, *y, *z]))))
}

/// A cushion that belongs to a building.
pub fn lay_cushion(w: &mut World, at: V3, yaw: f32, colour: u8) {
    let mut e = make(w, entity::CUSHION, at);
    e.yaw = yaw;
    body(&mut e).hung = Some(Hung { at: block_at(at), face: Dir::Up, half: [0.0; 3], item: Stack::EMPTY, turn: 0, painting: 0, colour, age: 0, fixed: false, drops: None });
    w.add_entity(e);
}

/// A frame that belongs to a building.
pub fn framed(w: &mut World, at: V3, face: Dir, item: Stack) {
    let mut e = make(w, entity::ITEM_FRAME, at);
    e.yaw = face.yaw();
    let p = block_at(at);
    let (_, half) = hung_place(p, face, e.kind, 0, false);
    body(&mut e).hung = Some(Hung { at: p, face, half, item, turn: 0, painting: 0, colour: 0, age: 0, fixed: false, drops: None });
    w.add_entity(e);
}

/// A minecart with a chest nobody has looked into. What it holds depends on nothing but the seed.
pub fn loaded_cart(w: &mut World, at: V3, table: &str, seed: i64) {
    let mut e = make(w, entity::CHEST_MINECART, at);
    let mut items = std::mem::take(&mut body(&mut e).items).unwrap_or_else(|| vec![Stack::EMPTY; 27]);
    w.fill(&mut items, table, seed, block_at(at), 0.0, None);
    body(&mut e).items = Some(items);
    w.add_entity(e);
}

fn cushion_stays(w: &World, b: &Aabb) -> bool {
    let under = [b[0], b[1] - 0.015625, b[2], b[3] - 1e-9, b[1], b[5] - 1e-9];
    let mut parts = Vec::new();
    let rests = super::physics::blocks_in(&[under[0], under[1] - 0.125, under[2], under[3], under[4], under[5]]).any(|p| {
        parts.clear();
        w.outline_parts(w.get(p), p, &mut parts);
        // The outermost edges count, so that a cushion may lie over the hole of a cauldron.
        let whole = parts.iter().copied().reduce(|a, b| [0, 1, 2, 3, 4, 5].map(|i| if i < 3 { a[i].min(b[i]) } else { a[i].max(b[i]) }));
        whole.is_some_and(|x| overlap(&x, &under))
    });
    rests && !super::physics::blocks_in(&crate::geo::grow(*b, -1.0e-7)).all(|p| w.get(p).suffocates())
}

/// The fence a knot is on.
pub fn knot_at(e: &Entity) -> Option<BlockPos> {
    match &e.body {
        Body::Vehicle(v) if e.kind == entity::LEASH_KNOT => v.hung.as_ref().map(|h| h.at),
        _ => None,
    }
}

pub fn find_knot(w: &World, p: BlockPos) -> Option<i32> {
    w.entities.find(&around(p.center(), [1.0; 3]), |o| !o.removed && knot_at(o) == Some(p)).first().copied()
}

/// Makes the knot that ties leads to a fence.
pub fn knot(w: &mut World, p: BlockPos) -> i32 {
    let c = p.center();
    let mut e = make(w, entity::LEASH_KNOT, [c[0], c[1] - 0.125, c[2]]);
    body(&mut e).hung = Some(Hung { at: p, face: Dir::Down, half: [0.0; 3], item: Stack::EMPTY, turn: 0, painting: 0, colour: 0, age: 0, fixed: false, drops: None });
    w.add_entity(e)
}

/// What picking an entity in creative mode gives.
pub fn item_of(e: &Entity) -> Stack {
    let one = |i: u16| Stack::new(i, 1);
    match &e.body {
        Body::Vehicle(v) => {
            if let Some(h) = v.hung.as_ref().filter(|h| !h.item.is_empty()) {
                return h.item.clone();
            }
            match e.kind {
                entity::CUSHION => coloured_cushion(v.hung.as_ref().map_or(0, |h| h.colour)),
                entity::LEASH_KNOT => one(item::LEAD),
                k => data().item_id(named(k)).map_or(Stack::EMPTY, one),
            }
        }
        Body::Mob(_) if e.kind == entity::ARMOR_STAND => one(item::ARMOR_STAND),
        Body::Mob(_) => data().item_id(&format!("{}_spawn_egg", named(e.kind))).map_or(Stack::EMPTY, one),
        _ => Stack::EMPTY,
    }
}

fn coloured_cushion(c: u8) -> Stack {
    let name = format!("{}_cushion", crate::menu::COLOURS[c as usize & 15]);
    data().item_id(&name).map_or(Stack::EMPTY, |i| Stack::new(i, 1))
}

// ---- riding ----

/// `PlayerRideable` and friends: how many may ride.
fn capacity(e: &Entity) -> usize {
    match &e.body {
        Body::Vehicle(_) if is_cart(e.kind) => (e.kind == entity::MINECART) as usize,
        Body::Vehicle(v) if v.hung.is_none() && e.kind != entity::END_CRYSTAL => if v.items.is_some() { 1 } else { 2 },
        Body::Vehicle(_) => (e.kind == entity::CUSHION) as usize,
        _ => e.info().seats.len().max(1),
    }
}

impl World {
    /// What a player sits on, at the very bottom, if they are the only player there. It comes and goes with them.
    pub(crate) fn own_mount(&self, id: i32) -> Option<&Entity> {
        let me = self.entities.get(id)?;
        let mut root = self.entities.get(me.vehicle?)?;
        while let Some(v) = root.vehicle {
            root = self.entities.get(v)?;
        }
        // The stairs under a seat stay where they are.
        (!matches!(root.body, Body::Show(_)) && self.players_on(root) == 1).then_some(root)
    }

    pub(crate) fn players_on(&self, v: &Entity) -> usize {
        v.riders.iter().filter_map(|r| self.entities.get(*r)).map(|r| r.player().is_some() as usize + self.players_on(r)).sum()
    }

    /// Takes an entity out of the world together with all that sits on it.
    pub(crate) fn remove_tree(&mut self, id: i32) {
        let riders = self.entities.get(id).map(|e| e.riders.clone()).unwrap_or_default();
        riders.into_iter().for_each(|r| self.remove_tree(r));
        self.remove_entity(id);
    }

    /// `rider` gets on. Both are out of the arena.
    /// `getRootVehicle`: what is at the bottom of all that sit on each other.
    pub fn bottom(&self, e: &Entity) -> i32 {
        let (mut id, mut on) = (e.id, e.vehicle);
        while let Some(v) = on {
            id = v;
            on = self.entities.get(v).and_then(|v| v.vehicle);
        }
        id
    }

    /// Whether `v` sits on `on`, however many others are between them.
    fn sits_on(&self, v: &Entity, on: i32) -> bool {
        let mut up = v.vehicle;
        while let Some(id) = up {
            if id == on {
                return true;
            }
            up = self.entities.get(id).and_then(|e| e.vehicle);
        }
        false
    }

    pub fn mount(&mut self, rider: &mut Entity, v: &mut Entity) -> bool {
        let sinking = matches!(&v.body, Body::Vehicle(x) if x.hung.is_none()) && !is_cart(v.kind) && v.water.eyes;
        if rider.vehicle == Some(v.id) || self.sits_on(v, rider.id) || v.riders.len() >= capacity(v) || sinking || matches!(rider.kind, entity::WITHER | entity::ENDER_DRAGON | entity::WARDEN) {
            return false;
        }
        if rider.player().is_some() && rider.boarding > 0 && v.living.is_none() {
            return false;
        }
        if rider.vehicle.is_some() {
            self.dismount(rider);
        }
        let what = crate::plugins::being(v);
        if self.heeds(On::Ride) && !self.lending(v, |w| crate::plugins::agreed(rider, w, On::Ride, crate::plugins::being(rider), Some(what), "on")) {
            return false;
        }
        rider.vehicle = Some(v.id);
        super::lead::release(rider, self, true);
        rider.flags.gliding = false;
        rider.set_pose(super::Pose::Standing);
        // Players sit in front.
        let first = rider.player().is_some() && v.riders.first().is_some_and(|r| self.entities.get(*r).is_none_or(|r| r.player().is_none()));
        v.riders.insert(if first { 0 } else { v.riders.len() }, rider.id);
        rider.pos = seat(v, rider);
        rider.vel = [0.0; 3];
        rider.fall = 0.0;
        if let Some(p) = rider.player_mut() {
            p.known_move = [0.0; 3];
            // They are told where that is, and keep looking where they look.
            rider.leap(rider.pos, 0.0, 8 | 16);
        }
        if v.kind == entity::HAPPY_GHAST {
            super::ai::glad::boarded(v, self);
        }
        self.notice_at(vs_data::ids::game_event::ENTITY_MOUNT, v.pos, rider, None);
        if self.env.achievements {
            for r in &v.riders {
                if *r == rider.id && rider.player().is_some() || self.entities.get(*r).is_some_and(|r| r.player().is_some()) {
                    self.feat(*r, crate::advance::Feat::Rode);
                }
            }
        }
        true
    }

    /// Lets go of what `rider` sits on, and puts it on safe ground beside it.
    pub fn dismount(&mut self, rider: &mut Entity) {
        let Some(id) = rider.vehicle else { return };
        if let Some(mut v) = self.entities.take(id) {
            self.get_off(rider, &mut v);
            self.entities.put(v);
        } else {
            rider.vehicle = None;
        }
    }

    pub(super) fn get_off(&mut self, rider: &mut Entity, v: &mut Entity) {
        rider.vehicle = None;
        rider.boarding = 60;
        // It has happened already, so this cannot be refused.
        if self.heeds(On::Ride) {
            let what = crate::plugins::being(v);
            self.lending(v, |w| crate::plugins::agreed(rider, w, On::Ride, crate::plugins::being(rider), Some(what), "off"));
        }
        self.notice_at(vs_data::ids::game_event::ENTITY_DISMOUNT, v.pos, rider, None);
        v.riders.retain(|r| *r != rider.id);
        if v.kind == entity::HAPPY_GHAST && !v.removed {
            super::ai::glad::left(v, self);
        }
        if v.kind == entity::CUSHION && !v.removed {
            v.sound(self, sound::ENTITY_CUSHION_GET_UP, 1.0, 1.0);
        }
        let Some(to) = super::dismount::spot(self, rider, v) else { return };
        let (yaw, pitch) = (rider.yaw, rider.pitch);
        if rider.player().is_some() {
            rider.teleport(to, yaw, pitch);
        } else {
            rider.pos = to;
            rider.needs_sync = true;
        }
    }

    /// Throws all riders off. `v` is out of the arena.
    pub fn eject(&mut self, v: &mut Entity) {
        for r in v.riders.clone().into_iter().rev() {
            self.with_entity(r, |w, r| w.get_off(r, v));
        }
        v.riders.clear();
    }
}

/// Everything Mojang builds on `AbstractHorse`.
pub fn is_horse(kind: u16) -> bool {
    use entity::*;
    matches!(kind, HORSE | DONKEY | MULE | SKELETON_HORSE | ZOMBIE_HORSE | CAMEL | CAMEL_HUSK | LLAMA | TRADER_LLAMA)
}

/// Where a rider of `v` sits.
pub fn seat(v: &Entity, rider: &Entity) -> V3 {
    let info = v.info();
    let i = v.riders.iter().position(|r| *r == rider.id).unwrap_or(v.riders.len());
    let mut s = info.seats.get(i).or(info.seats.last()).copied().unwrap_or([0.0, v.height as f64, 0.0]);
    let boat = matches!(&v.body, Body::Vehicle(x) if x.hung.is_none()) && !is_cart(v.kind) && v.kind != entity::END_CRYSTAL;
    if boat {
        s[1] = if info.name.contains("raft") { (v.height * 0.888_888_9) as f64 } else { (v.height / 3.0) as f64 };
        s[2] = if v.riders.len() > 1 { if i == 0 { 0.2 } else { -0.6 } } else if state(v).items.is_some() { 0.15 } else { 0.0 };
        if v.riders.len() > 1 && matches!(&rider.body, Body::Mob(m) if m.is_animal()) {
            s[2] += 0.2;
        }
    } else if v.is_marker() {
        s = [0.0; 3];
    } else if v.is_baby() || v.kind == entity::ARMOR_STAND && v.has_bit(super::mob::bit::SMALL) {
        s = scale(s, 0.5);
    }
    let a = (-v.yaw * (std::f32::consts::PI / 180.0)) as f64;
    let (sin, cos) = (mth::sin(a) as f64, mth::cos(a) as f64);
    let ride = rider.info().ride;
    [v.pos[0] + s[0] * cos + s[2] * sin, v.pos[1] + s[1] - ride, v.pos[2] + s[2] * cos - s[0] * sin]
}

// ---- hits and clicks ----

/// A player hits a vehicle. Whether that settles the attack.
pub fn punched(t: &mut Entity, e: &mut Entity, w: &mut World) -> bool {
    if state(t).hung.is_some() {
        if !crate::interact::may_build(e) || w.protected(t.block(), e.uuid) {
            return true;
        }
        if t.kind == entity::LEASH_KNOT || t.kind == entity::CUSHION || is_hanging(t.kind) {
            hurt_by(t, w, Harm::from(damage::PLAYER_ATTACK, e), 0.0, Some(e.creative()));
            return true;
        }
    }
    let creative = e.creative();
    let n = e.attr(vs_data::ids::attribute::ATTACK_DAMAGE) as f32;
    hurt_by(t, w, Harm::from(damage::PLAYER_ATTACK, e), n, Some(creative));
    e.p().charge = 0;
    true
}

pub fn hurt(e: &mut Entity, w: &mut World, by: Harm, n: f32) -> bool {
    let creative = by.foe(w).filter(|f| f.player).map(|f| f.creative);
    hurt_by(e, w, by, n, creative)
}

/// `creative` tells about the player behind it, if there is one.
fn hurt_by(e: &mut Entity, w: &mut World, by: Harm, n: f32, creative: Option<bool>) -> bool {
    if e.removed {
        return true;
    }
    let mob = by.by_mob(w);
    let blast = data().damage_tag(DamageTag::IsExplosion, by.kind);
    if e.kind == entity::END_CRYSTAL {
        if by.foe(w).is_some_and(|f| f.who.kind == entity::ENDER_DRAGON) {
            return false;
        }
        e.removed = true;
        if !blast {
            let blast = Blast { at: e.pos, power: 6.0, source: Some(e.id), side: Some(e.uuid), cause: Some(e.kind), owner: by.by, foe: by.foe, breaks: true, decay: w.env.rules.block_decay, ..Blast::default() };
            w.lending(e, |w| w.explode(&blast));
        }
        crate::fight::crystal_gone(w, e, &by);
        return true;
    }
    if state(e).hung.is_some() {
        if creative != Some(true) && state(e).hung.as_ref().is_some_and(|h| h.fixed) {
            return false;
        }
        if mob && !w.griefing(e.block()) {
            return false;
        }
        let holds = state(e).hung.as_ref().is_some_and(|h| !h.item.is_empty());
        let takes = holds && !blast && e.kind != entity::CUSHION;
        if takes && rare::on(Rare::Frame) && creative.is_some() {
            let held = state(e).hung.as_ref().map_or(Stack::EMPTY, |h| h.item.clone());
            let ev = rare::with_item(Event { by: rare::who(w, by.by), screen: "remove".into(), ..rare::about(e) }, &held);
            if w.rare(Some(e), Rare::Frame, ev).is_none() {
                return false;
            }
        } else if !takes && e.kind != entity::CUSHION && !may_fall(e, w, if blast { "explosion" } else { "entity" }, by.by) {
            return false;
        }
        if takes {
            drop_hung(e, w, creative == Some(true), false, by.by);
            e.sound(w, if e.kind == entity::GLOW_ITEM_FRAME { sound::ENTITY_GLOW_ITEM_FRAME_REMOVE_ITEM } else { sound::ENTITY_ITEM_FRAME_REMOVE_ITEM }, 1.0, 1.0);
        } else {
            e.removed = true;
            w.notice_from(ev::ENTITY_DIE, e.pos, by.by);
            drop_hung(e, w, creative == Some(true), true, by.by);
        }
        return true;
    }
    if e.kind == entity::TNT_MINECART
        && let Some(a) = by.direct.and_then(|i| w.entities.get(i))
        && matches!(&a.body, Body::Shot(s) if s.is_arrow())
        && a.fire > 0
    {
        let v = crate::geo::len2(a.vel);
        burst(e, w, by.by, v);
        return true;
    }
    let mut n = n;
    if rare::on(Rare::HurtVehicle) {
        let ev = Event { by: rare::who(w, by.by), number: n as f64, screen: data().entries("damage_type")[by.kind as usize].to_string(), ..rare::about(e) };
        let Some(ev) = w.rare(Some(e), Rare::HurtVehicle, ev) else { return true };
        n = ev.number as f32;
    }
    let v = body(e);
    v.hurt_dir = -v.hurt_dir;
    v.hurt = 10;
    v.damage += n * 10.0;
    let gone = v.damage > 40.0;
    w.notice_from(ev::ENTITY_DAMAGE, e.pos, by.by);
    e.sync_vel = true;
    if (creative == Some(true) || gone) && !w.rare_ok(Some(&mut *e), Rare::BreakVehicle, |w, e| Event { by: rare::who(w, by.by), ..e.map_or_else(rare::some, rare::about) }) {
        // As much as it can take, so the next blow asks again.
        body(e).damage = 40.0;
        return true;
    }
    let lights = is_cart(e.kind) && data().damage_tag(DamageTag::IsFire, by.kind) || blast;
    if creative == Some(true) {
        w.eject(e);
        spill(e, w);
        e.removed = true;
    } else if gone || e.kind == entity::TNT_MINECART && lights {
        destroy(e, w, by, lights);
    }
    true
}

/// Whether plugins let a picture or frame come off.
fn may_fall(e: &mut Entity, w: &mut World, why: &str, by: Option<i32>) -> bool {
    e.kind == entity::LEASH_KNOT || w.rare_ok(Some(e), Rare::Unhang, |w, e| Event { screen: why.into(), by: rare::who(w, by), ..e.map_or_else(rare::some, rare::about) })
}

fn spill(e: &mut Entity, w: &mut World) {
    if !w.env.rules.entity_drops {
        return;
    }
    let at = e.pos;
    for s in body(e).items.iter_mut().flatten().map(Stack::take).collect::<Vec<_>>() {
        w.scatter_at(at, s);
    }
}

fn destroy(e: &mut Entity, w: &mut World, by: Harm, lights: bool) {
    if e.kind == entity::TNT_MINECART && (lights || flat2(e.vel) >= 0.01f32 as f64) {
        if body(e).fuse < 0 {
            prime(e, w, by.by);
            let n = e.rng.next_int_bounded(20) + e.rng.next_int_bounded(20);
            body(e).fuse = n;
        }
        return;
    }
    e.removed = true;
    super::lead::release(e, w, true);
    if w.env.rules.entity_drops {
        let mut it = match e.kind {
            entity::SPAWNER_MINECART | entity::COMMAND_BLOCK_MINECART => Stack::new(item::MINECART, 1),
            k => data().item_id(named(k)).map_or(Stack::EMPTY, |i| Stack::new(i, 1)),
        };
        it.set_name(e.name.as_ref());
        w.let_fall(e, e.pos, it);
    }
    if state(e).items.is_some()
        && by.direct == by.by
        && let Some(f) = by.foe(w).filter(|f| f.player)
    {
        w.upset.push(super::ai::nether::Upset::Theft(f.id, true));
    }
    spill(e, w);
}

/// `Cushion.thunderHit`. The item survives the rest of the lightning.
pub fn burnt_by_lightning(e: &mut Entity, w: &mut World) {
    if e.removed {
        return;
    }
    e.removed = true;
    e.sound(w, sound::ENTITY_CUSHION_BREAK, 1.0, 1.0);
    if !w.env.rules.entity_drops {
        return;
    }
    let mut it = item_of(e);
    it.set_name(e.name.as_ref());
    let r = w.entities.dice();
    let speed = [r.next_double() * 0.2 - 0.1, 0.2, r.next_double() * 0.2 - 0.1];
    let mut n = Entity::new(w, entity::ITEM, e.pos, Body::Item(super::item::Item::new(it, 10)));
    (n.vel, n.safe_until) = (speed, 20);
    w.add_entity(n);
}

fn drop_hung(e: &mut Entity, w: &mut World, creative: bool, whole: bool, by: Option<i32>) {
    let (kind, at) = (e.kind, e.pos);
    if matches!(kind, entity::ITEM_FRAME | entity::GLOW_ITEM_FRAME) {
        w.notice_from(ev::BLOCK_CHANGE, at, by);
    }
    if whole {
        let snd = match kind {
            entity::PAINTING => sound::ENTITY_PAINTING_BREAK,
            entity::GLOW_ITEM_FRAME => sound::ENTITY_GLOW_ITEM_FRAME_BREAK,
            entity::CUSHION => sound::ENTITY_CUSHION_BREAK,
            entity::LEASH_KNOT => sound::ITEM_LEAD_UNTIED,
            _ => sound::ENTITY_ITEM_FRAME_BREAK,
        };
        e.sound(w, snd, 1.0, 1.0);
    }
    let name = e.name.clone();
    let mut frame = item_with_nothing(e);
    let Some(h) = &mut body(e).hung else { return };
    let (held, p, odds) = (h.item.take(), h.at, h.drops);
    // Things from a frame on a ceiling start a bit lower.
    let at = if matches!(kind, entity::ITEM_FRAME | entity::GLOW_ITEM_FRAME) && h.face == Dir::Down { [at[0], at[1] + -0.25f32 as f64, at[2]] } else { at };
    crate::maps::out_of_frame(w, &held, p);
    if held.item != 0 {
        w.update_comparators(p, block::AIR);
    }
    if creative || !w.env.rules.entity_drops {
        return;
    }
    if whole && kind != entity::LEASH_KNOT {
        frame.set_name(name.as_ref());
        w.let_fall(e, at, frame);
    }
    if odds.is_none_or(|n| e.rng.next_float() < n) {
        w.let_fall(e, at, held);
    }
}

fn item_with_nothing(e: &Entity) -> Stack {
    match e.kind {
        entity::CUSHION | entity::LEASH_KNOT => item_of(e),
        k => data().item_id(named(k)).map_or(Stack::EMPTY, |i| Stack::new(i, 1)),
    }
}

/// A player right-clicks a vehicle.
pub fn used(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool, _at: V3) -> Did {
    let sneaking = e.flags.sneaking;
    if t.kind == entity::LEASH_KNOT {
        return super::lead::knot_used(t, e, w, off);
    }
    if t.kind == entity::CUSHION {
        if sneaking || !t.riders.is_empty() || !w.mount(e, t) {
            return Did::Pass;
        }
        t.sound(w, sound::ENTITY_CUSHION_SIT, 1.0, 1.0);
        return Did::Told;
    }
    if is_hanging(t.kind) {
        return use_frame(t, e, w, off);
    }
    if t.kind == entity::END_CRYSTAL {
        return Did::Pass;
    }
    if is_cart(t.kind) {
        return match t.kind {
            entity::MINECART if !sneaking && t.riders.is_empty() => if w.mount(e, t) { Did::Told } else { Did::Quiet },
            entity::CHEST_MINECART | entity::HOPPER_MINECART => open(t, e, w),
            entity::FURNACE_MINECART => {
                let from = e.pos;
                let creative = e.creative();
                let held = e.p().inv.hand_mut(off);
                let v = body(t);
                if held.tag(ItemTag::FurnaceMinecartFuel) && v.fuel + 3600 <= 32000 {
                    v.fuel += 3600;
                    if !creative {
                        held.shrink(1);
                    }
                    let d = sub(t.pos, from);
                    body(t).push = [d[0], d[2]];
                }
                Did::Done
            }
            _ => Did::Pass,
        };
    }
    if super::lead::tied_to(t, e, w) {
        return Did::Told;
    }
    if e.p().inv.hand(off).is(item::SHEARS) && super::lead::snip(t, w, Some(e)) {
        e.wear_down(w, if off { super::living::Gear::OffHand } else { super::living::Gear::Hand }, 1);
        return Did::Done;
    }
    let did = super::lead::led(t, e, w, off);
    if did.worked() {
        return did;
    }
    if state(t).items.is_some() && (sneaking || !t.riders.is_empty()) {
        return open(t, e, w);
    }
    if !sneaking && state(t).boat.drowned < 60 && w.mount(e, t) { Did::Done } else { Did::Pass }
}

fn open(t: &Entity, e: &mut Entity, w: &mut World) -> Did {
    // The menu looks its owner up in the world, where it is again after this packet.
    e.p().wants_cart = Some(t.id);
    let _ = w;
    Did::Done
}

fn use_frame(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool) -> Did {
    if t.kind == entity::PAINTING || !crate::interact::may_build(e) {
        return Did::Pass;
    }
    let glow = t.kind == entity::GLOW_ITEM_FRAME;
    let creative = e.creative();
    if state(t).hung.as_ref().is_some_and(|h| h.fixed) {
        return Did::Pass;
    }
    if rare::on(Rare::Frame) {
        let empty = state(t).hung.as_ref().is_some_and(|h| h.item.is_empty());
        let held = if empty { e.p().inv.hand(off).with_count(1) } else { state(t).hung.as_ref().map_or(Stack::EMPTY, |h| h.item.clone()) };
        if !held.is_empty() && w.rare(Some(e), Rare::Frame, rare::with_item(Event { screen: if empty { "place" } else { "rotate" }.into(), ..rare::about(t) }, &held)).is_none() {
            crate::menu::resend(e, w);
            return Did::Fail;
        }
    }
    let held = e.p().inv.hand_mut(off);
    let Some(h) = &mut body(t).hung else { return Did::Pass };
    let p = h.at;
    let snd = if h.item.is_empty() {
        if held.is_empty() {
            return Did::Pass;
        }
        if crate::maps::crowded(w, held) {
            return Did::Fail;
        }
        h.item = held.with_count(1);
        if !creative {
            held.shrink(1);
        }
        if glow { sound::ENTITY_GLOW_ITEM_FRAME_ADD_ITEM } else { sound::ENTITY_ITEM_FRAME_ADD_ITEM }
    } else {
        h.turn = (h.turn + 1) % 8;
        if glow { sound::ENTITY_GLOW_ITEM_FRAME_ROTATE_ITEM } else { sound::ENTITY_ITEM_FRAME_ROTATE_ITEM }
    };
    let (face, map) = (h.face, crate::maps::number(&h.item).is_some());
    let half = hung_place(p, face, if glow { entity::GLOW_ITEM_FRAME } else { entity::ITEM_FRAME }, 0, map).1;
    h.half = half;
    t.sound(w, snd, 1.0, 1.0);
    w.notice_here(ev::BLOCK_CHANGE, t.pos);
    w.update_comparators(p, block::AIR);
    Did::Done
}

// ---- ticking ----

pub fn tick(e: &mut Entity, w: &mut World) {
    if e.kind == entity::END_CRYSTAL {
        e.touch_blocks_again(w);
        crate::fight::crystal_burns(w, e.block());
        return;
    }
    if state(e).hung.is_some() {
        tick_hung(e, w);
        return;
    }
    let v = body(e);
    v.hurt = (v.hurt - 1).max(0);
    v.damage = (v.damage - 1.0).max(0.0);
    let from = e.pos;
    if is_cart(e.kind) { tick_cart(e, w) } else { tick_boat(e, w) }
    if e.pos != from {
        w.rarely(Some(e), Rare::MoveVehicle, |w, e| Event { to: Some(rare::spot(w, from)), ..e.map_or_else(rare::some, rare::about) });
    }
}

fn tick_hung(e: &mut Entity, w: &mut World) {
    if e.pos[1] < (w.low() - 64) as f64 {
        e.removed = true;
        return;
    }
    let kind = e.kind;
    let Some(h) = &mut body(e).hung else { return };
    h.age += 1;
    if h.age % 10 == 0 && crate::maps::number(&h.item).is_some() {
        let (it, at, face) = (h.item.clone(), h.at, h.face);
        crate::maps::in_frame(w, &it, at, face, &e.seen_by);
    }
    let Some(h) = &mut body(e).hung else { return };
    if h.age % 101 != 0 || h.fixed {
        return;
    }
    let (p, b) = (h.at, e.aabb());
    let stays = match kind {
        entity::LEASH_KNOT => w.get(p).tag(BlockTag::Fences),
        entity::CUSHION => cushion_stays(w, &b) && !super::physics::blocks_in(&b).any(|p| w.get(p).tag(BlockTag::Fire)),
        _ => state(e).hung.as_ref().is_some_and(|h| hangs(w, e.id, kind, h)),
    };
    if !stays && (kind == entity::CUSHION || may_fall(e, w, "physics", None)) {
        e.removed = true;
        drop_hung(e, w, false, true, None);
    }
}

fn exits(shape: u8) -> [[i32; 3]; 2] {
    const N: [i32; 3] = [0, 0, -1];
    const S: [i32; 3] = [0, 0, 1];
    const W: [i32; 3] = [-1, 0, 0];
    const E: [i32; 3] = [1, 0, 0];
    let low = |d: [i32; 3]| [d[0], -1, d[2]];
    match shape {
        val::EAST_WEST => [W, E],
        val::ASCENDING_EAST => [low(W), E],
        val::ASCENDING_WEST => [W, low(E)],
        val::ASCENDING_NORTH => [N, low(S)],
        val::ASCENDING_SOUTH => [low(N), S],
        val::SOUTH_EAST => [S, E],
        val::SOUTH_WEST => [S, W],
        val::NORTH_WEST => [N, W],
        val::NORTH_EAST => [N, E],
        _ => [N, S],
    }
}

/// The rail a cart is on, or the block it is in.
fn rail_below(w: &World, at: V3) -> (BlockPos, State) {
    let p = block_at(at);
    let below = p.rel(Dir::Down);
    let s = w.get(below);
    if s.tag(BlockTag::Rails) { (below, s) } else { (p, w.get(p)) }
}

/// How far along the rail a place is.
fn progress(p: BlockPos, x0: V3, d: V3, x: f64, z: f64) -> f64 {
    if d[0] == 0.0 {
        z - p.z as f64
    } else if d[2] == 0.0 {
        x - p.x as f64
    } else {
        ((x - x0[0]) * d[0] + (z - x0[2]) * d[2]) * 2.0
    }
}

/// `getPos`: the point on the rail nearest to a place.
fn on_rail(w: &World, at: V3) -> Option<V3> {
    let (p, s) = rail_below(w, at);
    if !is_rail(s) {
        return None;
    }
    let c = [p.x as f64 + 0.5, p.y as f64 + 0.0625, p.z as f64 + 0.5];
    let [a, b] = exits(s.val(Prop::Shape)).map(|e| add(c, scale(e.map(|v| v as f64), 0.5)));
    let mut d = sub(b, a);
    d[1] *= 2.0;
    let t = progress(p, a, d, at[0], at[2]);
    let mut q = add(a, scale(d, t));
    if d[1] < 0.0 {
        q[1] += 1.0;
    } else if d[1] > 0.0 {
        q[1] += 0.5;
    }
    Some(q)
}

fn top_speed(e: &Entity) -> f64 {
    let wet = e.in_water();
    let base = e.whim.as_ref().and_then(|w| w.speed).unwrap_or(0.4) * if wet { 0.5 } else { 1.0 };
    if e.kind == entity::FURNACE_MINECART { base * if wet { 0.75 } else { 0.5 } } else { base }
}

fn tick_cart(e: &mut Entity, w: &mut World) {
    if e.pos[1] < (w.low() - 64) as f64 {
        e.removed = true;
        return;
    }
    if !e.flags.no_gravity {
        e.vel[1] -= if e.in_water() { 0.005 } else { 0.04 };
    }
    let (p, s) = rail_below(w, e.pos);
    if is_rail(s) {
        along(e, w, p, s);
        if s.is(block::ACTIVATOR_RAIL) {
            activate(e, w, s.on(Prop::Powered));
        }
    } else {
        let max = top_speed(e);
        e.vel = [e.vel[0].clamp(-max, max), e.vel[1], e.vel[2].clamp(-max, max)];
        let by = |v: V3, k: Option<V3>, or: f64| k.map_or(scale(v, or), |k| [v[0] * k[0], v[1] * k[1], v[2] * k[2]]);
        let (flying, derailed) = e.whim.as_ref().map_or((None, None), |w| (w.flying, w.derailed));
        if e.on_ground {
            e.vel = by(e.vel, derailed, 0.5);
        }
        e.travel(w, Mover::Own, e.vel);
        if !e.on_ground {
            e.vel = by(e.vel, flying, 0.95f32 as f64);
        }
    }
    if e.removed {
        return;
    }
    e.moves.clear();
    let at = e.pos;
    e.touch_between(w, at, at);
    turn_cart(e);
    bump_others(e, w);
    e.update_fluids(w);
    if e.in_lava() {
        e.ignite(300);
        e.hurt(w, Harm::plain(damage::LAVA), 4.0);
        e.fall *= 0.5;
    }
    e.first_tick = false;
    match e.kind {
        entity::TNT_MINECART => tick_tnt(e, w),
        entity::FURNACE_MINECART => {
            let v = body(e);
            v.fuel = (v.fuel - 1).max(0);
            if v.fuel == 0 {
                v.push = [0.0; 2];
            }
        }
        _ => {}
    }
}

fn turn_cart(e: &mut Entity) {
    e.pitch = 0.0;
    let before = e.yaw;
    let d = sub(e.old, e.pos);
    if flat2(d) > 0.001 {
        e.yaw = (mth::atan2(d[2], d[0]) * 180.0 / std::f64::consts::PI) as f32;
        if state(e).flipped {
            e.yaw += 180.0;
        }
    }
    let turned = wrap_degrees(e.yaw - before);
    if !(-170.0..170.0).contains(&turned) {
        e.yaw += 180.0;
        let v = body(e);
        v.flipped = !v.flipped;
    }
    e.yaw %= 360.0;
}

/// `moveAlongTrack`.
fn along(e: &mut Entity, w: &mut World, p: BlockPos, s: State) {
    e.fall = 0.0;
    let before = on_rail(w, e.pos);
    let shape = s.val(Prop::Shape);
    let powered = s.is(block::POWERED_RAIL) && s.on(Prop::Powered);
    let mut halt = s.is(block::POWERED_RAIL) && !powered;
    let slide = 0.0078125 * if e.in_water() { 0.2 } else { 1.0 };
    match shape {
        val::ASCENDING_EAST => e.vel[0] -= slide,
        val::ASCENDING_WEST => e.vel[0] += slide,
        val::ASCENDING_NORTH => e.vel[2] += slide,
        val::ASCENDING_SOUTH => e.vel[2] -= slide,
        _ => {}
    }
    let y = p.y as f64 + is_slope(shape) as i32 as f64;
    let ends = exits(shape);
    let mut d = [(ends[1][0] - ends[0][0]) as f64, (ends[1][2] - ends[0][2]) as f64];
    let length = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if e.vel[0] * d[0] + e.vel[2] * d[1] < 0.0 {
        d = [-d[0], -d[1]];
    }
    let pow = flat2(e.vel).sqrt().min(2.0);
    e.vel = [pow * d[0] / length, e.vel[1], pow * d[1] / length];
    let rider = e.riders.first().and_then(|r| w.entities.get(*r));
    if let Some(r) = rider.filter(|r| r.player().is_some())
        && let Some(l) = &r.living
    {
        let wish = super::physics::input_vector(l.input, 1.0, r.yaw);
        if crate::geo::len2(wish) > 0.0 && flat2(e.vel) < 0.01 {
            e.vel = add(e.vel, [wish[0] * 0.001, 0.0, wish[2] * 0.001]);
            halt = false;
        }
    }
    if halt {
        e.vel = if flat2(e.vel).sqrt() < 0.03 { [0.0; 3] } else { [e.vel[0] * 0.5, 0.0, e.vel[2] * 0.5] };
    }
    let c = [p.x as f64 + 0.5, 0.0, p.z as f64 + 0.5];
    let [a, b] = ends.map(|x| [c[0] + x[0] as f64 * 0.5, 0.0, c[2] + x[2] as f64 * 0.5]);
    let line = sub(b, a);
    let t = progress(p, a, line, e.pos[0], e.pos[2]);
    e.pos = [a[0] + line[0] * t, y, a[2] + line[2] * t];
    let part = if e.riders.is_empty() { 1.0 } else { 0.75 };
    let max = top_speed(e);
    e.travel(w, Mover::Own, [(part * e.vel[0]).clamp(-max, max), 0.0, (part * e.vel[2]).clamp(-max, max)]);
    let now = [e.pos[0].floor() as i32 - p.x, e.pos[2].floor() as i32 - p.z];
    if let Some(x) = ends.iter().find(|x| x[1] != 0 && now == [x[0], x[2]]) {
        e.pos[1] += x[1] as f64;
    }
    slow_down(e, w);
    if let (Some(old), Some(new)) = (before, on_rail(w, e.pos)) {
        let gain = (old[1] - new[1]) * 0.05;
        let speed = flat2(e.vel).sqrt();
        if speed > 0.0 {
            let f = (speed + gain) / speed;
            e.vel = [e.vel[0] * f, e.vel[1], e.vel[2] * f];
        }
        e.pos[1] = new[1];
    }
    let now = [e.pos[0].floor() as i32 - p.x, e.pos[2].floor() as i32 - p.z];
    if now != [0, 0] {
        let speed = flat2(e.vel).sqrt();
        e.vel = [speed * now[0] as f64, e.vel[1], speed * now[1] as f64];
    }
    if powered {
        let speed = flat2(e.vel).sqrt();
        if speed > 0.01 {
            e.vel = add(e.vel, [e.vel[0] / speed * 0.06, 0.0, e.vel[2] / speed * 0.06]);
            return;
        }
        let wall = |d: Dir| w.get(p.rel(d)).conductor();
        let start = |a, b| if wall(a) { Some(0.02) } else if wall(b) { Some(-0.02) } else { None };
        match shape {
            val::EAST_WEST => e.vel[0] = start(Dir::West, Dir::East).unwrap_or(e.vel[0]),
            val::NORTH_SOUTH => e.vel[2] = start(Dir::North, Dir::South).unwrap_or(e.vel[2]),
            _ => {}
        }
    }
}

/// `applyNaturalSlowdown`.
fn slow_down(e: &mut Entity, w: &World) {
    let wet = e.in_water();
    let keep = match e.kind {
        entity::CHEST_MINECART | entity::HOPPER_MINECART => {
            let empty = 15 - filled(state(e).items.as_deref().unwrap_or_default());
            let k = 0.98f32 + empty as f32 * 0.001;
            let _ = w;
            e.vel = [e.vel[0] * k as f64, 0.0, e.vel[2] * k as f64];
            if wet {
                e.vel = scale(e.vel, 0.95f32 as f64);
            }
            return;
        }
        entity::FURNACE_MINECART => {
            let push = state(e).push;
            let v = e.vel;
            if push[0] * push[0] + push[1] * push[1] > 1.0e-7 {
                let mut new = push;
                let (pl, vl) = ((push[0] * push[0] + push[1] * push[1]).sqrt(), flat2(v));
                // The push follows the track once the cart moves.
                if pl * pl > 1.0e-4 && vl > 0.001 {
                    let f = (push[0] * v[0] + push[1] * v[2]) / vl;
                    let along = [v[0] * f, v[2] * f];
                    let l = (along[0] * along[0] + along[1] * along[1]).sqrt();
                    new = if l > 0.0 { [along[0] / l * pl, along[1] / l * pl] } else { push };
                }
                body(e).push = new;
                e.vel = [v[0] * 0.8 + new[0], 0.0, v[2] * 0.8 + new[1]];
                if wet {
                    e.vel = scale(e.vel, 0.1);
                }
            } else {
                e.vel = [v[0] * 0.98, 0.0, v[2] * 0.98];
            }
            0.96
        }
        _ => if e.riders.is_empty() && !e.whim.as_ref().is_some_and(|w| w.rolls) { 0.96 } else { 0.997 },
    };
    e.vel = [e.vel[0] * keep, 0.0, e.vel[2] * keep];
    if wet {
        e.vel = scale(e.vel, 0.95f32 as f64);
    }
}

fn filled(items: &[Stack]) -> i32 {
    let part: f32 = items.iter().filter(|s| !s.is_empty()).map(|s| s.count as f32 / s.max_stack() as f32).sum::<f32>() / items.len().max(1) as f32;
    let any = items.iter().any(|s| !s.is_empty());
    (part * 14.0).floor() as i32 + any as i32
}

fn activate(e: &mut Entity, w: &mut World, on: bool) {
    match e.kind {
        entity::MINECART if on => {
            w.eject(e);
            let v = body(e);
            if v.hurt == 0 {
                v.hurt_dir = -v.hurt_dir;
                v.hurt = 10;
                v.damage = 50.0;
                e.sync_vel = true;
            }
        }
        entity::HOPPER_MINECART => body(e).off = on,
        entity::TNT_MINECART if on && state(e).fuse < 0 => prime(e, w, None),
        _ => {}
    }
}

fn prime(e: &mut Entity, w: &mut World, by: Option<i32>) {
    if !w.env.rules.tnt_explodes {
        return;
    }
    let v = body(e);
    v.fuse = 80;
    v.lit_by = v.lit_by.or(by);
    e.event(w, 70);
    w.sound_at(None, e.pos, sound::ENTITY_TNT_PRIMED, Source::Blocks, 1.0, 1.0);
}

fn tick_tnt(e: &mut Entity, w: &mut World) {
    let (fuse, by) = (state(e).fuse, state(e).lit_by);
    let speed = flat2(e.vel);
    if fuse > 0 {
        body(e).fuse -= 1;
    } else if fuse == 0 {
        burst(e, w, by, speed);
    }
    if e.hit_wall && speed >= 0.01f32 as f64 && !e.removed {
        burst(e, w, by, speed);
    }
}

fn burst(e: &mut Entity, w: &mut World, by: Option<i32>, speed2: f64) {
    if !w.env.rules.tnt_explodes {
        e.removed |= state(e).fuse > -1;
        return;
    }
    let power = 4.0 + e.rng.next_double() * 1.5 * speed2.sqrt().min(5.0);
    e.removed = true;
    let blast = Blast { at: e.pos, power: power as f32, source: Some(e.id), side: Some(e.uuid), cause: Some(e.kind), owner: by, breaks: true, fire: e.sets_fire(false), decay: w.env.rules.tnt_decay, ..Blast::default() };
    w.lending(e, |w| w.explode(&blast));
}

/// A TNT cart that falls far explodes.
pub fn landed(e: &mut Entity, w: &mut World, far: f64) {
    if e.kind == entity::TNT_MINECART && far >= 3.0 {
        let by = state(e).lit_by;
        burst(e, w, by, (far / 10.0).powi(2));
    }
}

fn may_bump(e: &mut Entity, w: &mut World, id: i32) -> bool {
    w.rare_ok(Some(e), Rare::Bump, |w, e| Event { by: rare::who(w, Some(id)), ..e.map_or_else(rare::some, rare::about) })
}

fn bump_others(e: &mut Entity, w: &mut World) {
    let area = inflate(e.aabb(), [0.2f32 as f64, 0.0, 0.2f32 as f64]);
    let me = e.id;
    let picks = e.kind == entity::MINECART && flat2(e.vel) >= 0.01;
    let near = w.entities.find(&area, |o| o.id != me && o.pushable(w) && (picks || is_cart(o.kind)) && w.may_shove(e, o));
    for id in near {
        let Some(o) = w.entities.get(id) else { continue };
        if e.riders.contains(&id) || o.vehicle == Some(me) || !may_bump(e, w, id) {
            continue;
        }
        let Some(o) = w.entities.get(id) else { continue };
        let stays_out = o.player().is_some() || o.kind == entity::IRON_GOLEM || is_cart(o.kind);
        if picks && !stays_out && e.riders.is_empty() && o.vehicle.is_none() && o.boarding == 0 {
            w.with_entity(id, |w, o| w.mount(o, e));
        } else {
            let together = e.rides_with(w, id);
            if let Some(o) = w.entities.get_mut(id) {
                o.meets(e, together, true);
            }
        }
    }
}

/// `AbstractMinecart.push`: `cart` and `o` push each other apart. Either may be the one that started it.
pub fn bump(o: &mut Entity, cart: &mut Entity) {
    let (cart, o) = if is_cart(cart.kind) { (cart, o) } else { (o, cart) };
    if o.no_physics || cart.no_physics || cart.riders.contains(&o.id) || o.riders.contains(&cart.id) {
        return;
    }
    let mut d = [o.pos[0] - cart.pos[0], o.pos[2] - cart.pos[2]];
    let far = d[0] * d[0] + d[1] * d[1];
    if far < 1.0e-4f32 as f64 {
        return;
    }
    let far = far.sqrt();
    let f = (1.0 / far).min(1.0) / far * 0.1f32 as f64 * 0.5;
    d = [d[0] * f, d[1] * f];
    if !is_cart(o.kind) {
        cart.push([-d[0], 0.0, -d[1]]);
        o.push([d[0] / 4.0, 0.0, d[1] / 4.0]);
        return;
    }
    let (a, b) = (cart.vel, o.vel);
    // Carts standing side by side on parallel rails do not mind each other.
    let gap = [o.pos[0] - cart.pos[0], o.pos[2] - cart.pos[2]];
    let l = (gap[0] * gap[0] + gap[1] * gap[1]).sqrt().max(1e-9);
    let yaw = (cart.yaw * (std::f32::consts::PI / 180.0)) as f64;
    let ahead = (gap[0] / l * mth::cos(yaw) as f64 + gap[1] / l * mth::sin(yaw) as f64).abs();
    if ahead < 0.8f32 as f64 {
        return;
    }
    let (fa, fb) = (cart.kind == entity::FURNACE_MINECART, o.kind == entity::FURNACE_MINECART);
    if fb && !fa {
        cart.vel = [a[0] * 0.2, a[1], a[2] * 0.2];
        cart.push([b[0] - d[0], 0.0, b[2] - d[1]]);
        o.vel = [b[0] * 0.95, b[1], b[2] * 0.95];
    } else if fa && !fb {
        o.vel = [b[0] * 0.2, b[1], b[2] * 0.2];
        o.push([a[0] + d[0], 0.0, a[2] + d[1]]);
        cart.vel = [a[0] * 0.95, a[1], a[2] * 0.95];
    } else {
        let m = [(b[0] + a[0]) / 2.0, (b[2] + a[2]) / 2.0];
        cart.vel = [a[0] * 0.2, a[1], a[2] * 0.2];
        cart.push([m[0] - d[0], 0.0, m[1] - d[1]]);
        o.vel = [b[0] * 0.2, b[1], b[2] * 0.2];
        o.push([m[0] + d[0], 0.0, m[1] + d[1]]);
    }
}

/// What needs the cart to be back in the world: hopper carts take in items.
pub fn after_tick(w: &mut World, id: i32) {
    let Some(e) = w.entities.get(id) else { return };
    if e.kind != entity::HOPPER_MINECART || e.removed || state(e).off {
        return;
    }
    let at = [e.pos[0], e.pos[1] + 0.5, e.pos[2]];
    let mouth = container::cart_mouth(e);
    if suck(w, Holder::Cart(id), None, at) {
        return;
    }
    for i in w.entities.find(&mouth, |o| matches!(o.body, Body::Item(_)) && !o.removed) {
        if w.with_entity(i, |w, o| container::swallow(w, Holder::Cart(id), o)) == Some(true) {
            return;
        }
    }
}

/// How full a cart on a detector rail is.
pub fn cart_signal(w: &World, id: i32) -> Option<i32> {
    let e = w.entities.get(id)?;
    let Body::Vehicle(v) = &e.body else { return None };
    v.items.as_ref().map(|_| fullness(w, Holder::Cart(id)))
}

// ---- boats ----

fn cells(b: &Aabb, y0: i32, y1: i32) -> impl Iterator<Item = BlockPos> + use<> {
    let (x0, x1) = (b[0].floor() as i32, b[3].ceil() as i32);
    let (z0, z1) = (b[2].floor() as i32, b[5].ceil() as i32);
    (x0..x1).flat_map(move |x| (y0..y1).flat_map(move |y| (z0..z1).map(move |z| BlockPos::new(x, y, z))))
}

fn status(e: &mut Entity, w: &World) -> Afloat {
    let b = e.aabb();
    let top = b[4] + 0.001;
    let mut under = false;
    for p in cells(&b, b[4].floor() as i32, top.ceil() as i32) {
        let s = w.get(p);
        if s.is_water() && top < p.y as f64 + w.fluid_height(s, p) {
            if !s.is_source() {
                body(e).boat.level = b[4];
                return Afloat::UnderFlowing;
            }
            under = true;
        }
    }
    if under {
        body(e).boat.level = b[4];
        return Afloat::Under;
    }
    let (mut wet, mut level) = (false, -f64::MAX);
    for p in cells(&b, b[1].floor() as i32, (b[1] + 0.001).ceil() as i32) {
        let s = w.get(p);
        if s.is_water() {
            let h = (p.y as f32 + w.fluid_height(s, p) as f32) as f64;
            level = level.max(h);
            wet |= b[1] < h;
        }
    }
    body(e).boat.level = level;
    if wet {
        return Afloat::Water;
    }
    let slip = ground_slip(&b, w);
    if slip > 0.0 {
        body(e).boat.slip = slip;
        Afloat::Land
    } else {
        Afloat::Air
    }
}

fn ground_slip(b: &Aabb, w: &World) -> f32 {
    let b = [b[0], b[1] - 0.001, b[2], b[3], b[1], b[5]];
    let lo: [i32; 3] = std::array::from_fn(|i| b[i].floor() as i32 - 1);
    let hi: [i32; 3] = std::array::from_fn(|i| b[i + 3].ceil() as i32 + 1);
    let (mut sum, mut n) = (0.0, 0);
    let mut parts = Vec::new();
    for x in lo[0]..hi[0] {
        for z in lo[2]..hi[2] {
            let edges = (x == lo[0] || x == hi[0] - 1) as i32 + (z == lo[2] || z == hi[2] - 1) as i32;
            if edges == 2 {
                continue;
            }
            for y in lo[1]..hi[1] {
                if edges > 0 && (y == lo[1] || y == hi[1] - 1) {
                    continue;
                }
                let p = BlockPos::new(x, y, z);
                let s = w.get(p);
                if s.is_air() || s.kind() == Kind::LilyPadBlock {
                    continue;
                }
                parts.clear();
                w.solid_parts(s, p, Mover3::NOBODY, &mut parts);
                if parts.iter().any(|x| overlap(x, &b)) {
                    sum += super::physics::friction(s);
                    n += 1;
                }
            }
        }
    }
    if n == 0 { 0.0 } else { sum / n as f32 }
}

fn surface_above(b: &Aabb, w: &World, last_dy: f64) -> f64 {
    let (y0, y1) = (b[4].floor() as i32, (b[4] - last_dy).ceil() as i32);
    for y in y0..y1 {
        let mut high = 0.0f64;
        for p in cells(b, y, y + 1) {
            let s = w.get(p);
            if s.is_water() {
                high = high.max(w.fluid_height(s, p));
            }
        }
        if high < 1.0 {
            return y as f64 + high;
        }
    }
    (y1 + 1) as f64
}

fn tick_boat(e: &mut Entity, w: &mut World) {
    let now = status(e, w);
    let b = &mut body(e).boat;
    b.before = b.now;
    b.now = now;
    b.drowned = if matches!(now, Afloat::Under | Afloat::UnderFlowing) { b.drowned + 1 } else { 0 };
    if b.drowned >= 60 {
        w.eject(e);
    }
    e.base_tick(w);
    super::lead::tick(e, w);
    let driver = e.riders.first().and_then(|r| w.entities.get(*r)).is_some_and(|r| r.player().is_some());
    if driver {
        // The player's client moves the boat.
        e.vel = [0.0; 3];
        body(e).boat.spin = 0.0;
    } else {
        body(e).boat.paddles = [false; 2];
        float(e, w);
        e.travel(w, Mover::Own, e.vel);
    }
    e.touch_blocks(w);
    e.touch_way(w);
    bubbles(e, w);
    paddle_sounds(e, w);
    let me = e.id;
    let area = inflate(e.aabb(), [0.2f32 as f64, -0.01f32 as f64, 0.2f32 as f64]);
    for id in w.entities.find(&area, |o| o.id != me && o.pushable(w) && w.may_shove(e, o)) {
        let Some(o) = w.entities.get(id) else { continue };
        if o.riders.contains(&me) || e.riders.contains(&id) || !may_bump(e, w, id) {
            continue;
        }
        let Some(o) = w.entities.get(id) else { continue };
        let boards = !driver
            && e.riders.len() < capacity(e)
            && o.vehicle.is_none()
            && o.boarding == 0
            && o.width < e.width
            && o.living.is_some()
            && o.player().is_none()
            && !o.tag(EntityTag::CannotBePushedOntoBoats);
        if boards {
            w.with_entity(id, |w, o| w.mount(o, e));
        } else {
            let together = e.rides_with(w, id);
            if let Some(o) = w.entities.get_mut(id) {
                e.meets(o, together, true);
            }
        }
    }
}

/// `floatBoat`.
fn float(e: &mut Entity, w: &World) {
    let high = e.height as f64;
    let b = &state(e).boat;
    let (now, before, level) = (b.now, b.before, b.level);
    let mut fall = if e.flags.no_gravity { 0.0 } else { -0.04 };
    if before == Afloat::Air && !matches!(now, Afloat::Air | Afloat::Land) {
        let y = surface_above(&e.aabb(), w, b.last_dy) - high + 0.101;
        body(e).boat.level = e.pos[1] + high;
        if w.is_free(&shifted(e.aabb(), [0.0, y - e.pos[1], 0.0]), Mover3::of(e), e.id) {
            e.pos[1] = y;
            e.vel[1] = 0.0;
            body(e).boat.last_dy = 0.0;
        }
        body(e).boat.now = Afloat::Water;
        return;
    }
    let mut lift = 0.0;
    let keep = match now {
        Afloat::Water => {
            lift = (level - e.pos[1]) / high;
            0.9
        }
        Afloat::UnderFlowing => {
            fall = -7.0e-4;
            0.9
        }
        Afloat::Under => {
            lift = 0.01f32 as f64;
            0.45
        }
        Afloat::Air => 0.9,
        Afloat::Land => b.slip,
    };
    body(e).boat.spin *= keep;
    let k = keep as f64;
    e.vel = [e.vel[0] * k, e.vel[1] + fall, e.vel[2] * k];
    if lift > 0.0 {
        e.vel[1] = (e.vel[1] + lift * (0.04 / 0.65)) * 0.75;
    }
}

/// `checkFallDamage` of boats: they never take any.
pub fn boat_fell(e: &mut Entity) {
    let dy = e.vel[1];
    body(e).boat.last_dy = dy;
    if e.vehicle.is_none() && e.on_ground {
        e.fall = 0.0;
    }
}

/// A boat passes over a bubble column.
pub fn over_bubbles(e: &mut Entity, down: bool) {
    if let Body::Vehicle(v) = &mut e.body {
        v.boat.over_bubbles = true;
        v.boat.bubbles_down = down;
        if v.boat.bubble == 0 {
            v.boat.bubble = 60;
        }
    }
}

fn bubbles(e: &mut Entity, w: &mut World) {
    let b = &mut body(e).boat;
    if !b.over_bubbles {
        b.bubble = 0;
    }
    b.over_bubbles = false;
    if b.bubble == 0 {
        return;
    }
    b.bubble -= 1;
    if b.bubble > 0 {
        return;
    }
    if b.bubbles_down {
        w.eject(e);
        e.event(w, 71);
        e.vel[1] = (e.vel[1] - 0.03).max(-0.3);
    } else {
        e.event(w, 72);
        e.vel[1] = (e.vel[1] + 0.06).min(0.7);
    }
}

fn paddle_sounds(e: &mut Entity, w: &mut World) {
    use std::f32::consts::PI;
    let l = e.look();
    for i in 0..2 {
        let b = &mut body(e).boat;
        if !b.paddles[i] {
            b.stroke[i] = 0.0;
            continue;
        }
        let at = b.stroke[i];
        b.stroke[i] += PI / 8.0;
        let snd = match b.now {
            Afloat::Air => continue,
            Afloat::Land => sound::ENTITY_BOAT_PADDLE_LAND,
            _ => sound::ENTITY_BOAT_PADDLE_WATER,
        };
        if at % (PI * 2.0) <= PI / 4.0 && (at + PI / 8.0) % (PI * 2.0) >= PI / 4.0 {
            let side = if i == 1 { [-l[2], 0.0, l[0]] } else { [l[2], 0.0, -l[0]] };
            let pitch = 0.8 + 0.4 * e.rng.next_float();
            w.sound_at(None, add(e.pos, side), snd, Source::Neutral, 1.0, pitch);
        }
    }
}

pub fn paddled(e: &mut Entity, w: &mut World, left: bool, right: bool) {
    let me = e.id;
    if let Some(v) = e.vehicle.and_then(|v| w.entities.get_mut(v))
        && v.riders.first() == Some(&me)
        && let Body::Vehicle(b) = &mut v.body
    {
        b.boat.paddles = [left, right];
    }
}

/// `handleMoveVehicle`: the client steers what it sits on.
pub fn moved(e: &mut Entity, w: &mut World, r: &mut Reader) -> Result<()> {
    let to = [r.f64()?, r.f64()?, r.f64()?];
    let (yaw, pitch, ground) = (r.f32()?, r.f32()?, r.bool()?);
    let me = e.id;
    if to.iter().any(|c| !c.is_finite()) || !yaw.is_finite() || !pitch.is_finite() {
        e.p().gone = true;
        return Ok(());
    }
    let Some(id) = e.vehicle else { return Ok(()) };
    let back = w.with_entity(id, |w, v| {
        if v.riders.first() != Some(&me) || is_cart(v.kind) {
            return None;
        }
        let from = v.pos;
        let by = sub(to, from);
        if dist2(to, from) - crate::geo::len2(v.vel) > 100.0 {
            return Some(place_packet(v));
        }
        let was_free = w.is_free(&crate::geo::grow(v.aabb(), -0.0625), Mover3::of(v), v.id);
        if v.living.is_some() && v.climbing(w) {
            v.fall = 0.0;
        }
        v.travel(w, Mover::Own, by);
        let left = sub(to, v.pos);
        let wrong = left[0] * left[0] + left[2] * left[2] + if left[1].abs() < 0.5 { 0.0 } else { left[1] * left[1] } > 0.0625;
        if wrong && was_free {
            v.pos = from;
            return Some(place_packet(v));
        }
        v.pos = to;
        (v.yaw, v.pitch) = (yaw, pitch);
        v.set_ground(w, ground, Some(by));
        let now = v.pos;
        v.moves.push((from, now, Some(by)));
        if w.loaded(v.block()) {
            v.fell(w, by[1]);
        }
        None
    });
    if let Some(v) = w.entities.get(id) {
        let (to, kind) = (seat(v, e), v.kind);
        e.carried(kind, to);
        e.p().known_move = sub(e.pos, e.old);
    }
    if let Some(Some(p)) = back {
        e.p().send(&p);
    }
    Ok(())
}

fn place_packet(v: &Entity) -> Writer {
    let mut p = Writer::packet(play_out::MOVE_VEHICLE);
    p.f64(v.pos[0]).f64(v.pos[1]).f64(v.pos[2]).f32(v.yaw).f32(v.pitch);
    p
}

/// Whether a player's client moves it.
#[inline]
pub fn steered(v: &Entity, w: &World) -> bool {
    !v.riders.is_empty() && driver(v, w).and_then(|d| w.entities.get(d)).is_some_and(|d| d.player().is_some())
}

/// `getControllingPassenger`: who decides where `v` goes.
pub fn driver(v: &Entity, w: &World) -> Option<i32> {
    use entity::*;
    let first = *v.riders.first()?;
    let r = w.entities.get(first)?;
    let worn = |slot: usize| v.living.as_ref().is_some_and(|l| !l.gear[slot].is_empty());
    let holds = |i: u16| r.player().is_some_and(|p| p.inv.hand(false).is(i) || p.inv.hand(true).is(i));
    const BODY: usize = 6;
    const SADDLE: usize = 7;
    let steers = match v.kind {
        PIG => worn(SADDLE) && holds(item::CARROT_ON_A_STICK),
        STRIDER => worn(SADDLE) && holds(item::WARPED_FUNGUS_ON_A_STICK),
        HORSE | DONKEY | MULE | SKELETON_HORSE | ZOMBIE_HORSE | CAMEL | CAMEL_HUSK | NAUTILUS | ZOMBIE_NAUTILUS => worn(SADDLE),
        HAPPY_GHAST => worn(BODY) && super::ai::glad::waits(v) == 0,
        _ => v.is_boat(),
    };
    let ok = if r.player().is_some() { steers } else { super::mob::of(r).is_some() && !v.is_boat() && !r.tag(EntityTag::NonControllingRider) };
    ok.then_some(first)
}

crate::saved!(Vehicle { items, hurt, hurt_dir, damage, flipped, fuse, fuel, push, off, hung, beam, bottom, shown, raised });
crate::saved!(Hung { at, face, half, item, turn, painting, colour, age, fixed, drops });
