//! Dispensers and droppers.

use crate::rare::{self, Rare};
use vs_plugin::kit::{Event, On};
use super::container::{Holder, insert};
use super::{click, grow};
use crate::blocks::place::Place;
use crate::entity::living::Gear;
use crate::entity::{Entity, mob, shot, vehicle};
use crate::geo::V3;
use crate::interact;
use crate::item::Stack;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::Source;
use crate::world::World;
use std::sync::LazyLock;
use vs_data::ids::{BlockTag as T, ItemTag, Kind, Prop, block, entity, game_event as ev, item, sound};
use vs_data::{State, data, default_state};
use vs_math::random::RandomSource;

/// The point in front of a dispenser where things come out.
pub fn muzzle(p: BlockPos, d: Dir, far: f64) -> V3 {
    let (x, y, z) = d.offset();
    let c = p.center();
    [c[0] + far * x as f64, c[1] + far * y as f64, c[2] + far * z as f64]
}

/// Throws an item out.
pub fn shoot_out(w: &mut World, s: Stack, spread: i32, d: Dir, at: V3) {
    let y = at[1] - if d.is_horizontal() { 0.15625 } else { 0.125 };
    let power = w.rng.next_double() * 0.1 + 0.2;
    let (x, _, z) = d.offset();
    let wide = 0.0172275 * spread as f64;
    let speed = [w.rng.triangle(x as f64 * power, wide), w.rng.triangle(0.2, wide), w.rng.triangle(z as f64 * power, wide)];
    w.throw_item([at[0], y, at[2]], speed, s);
}

fn plain(w: &mut World, p: BlockPos, d: Dir, it: &mut Stack) {
    let one = it.split(1);
    shoot_out(w, one, 6, d, muzzle(p, d, 0.7));
}

fn effects(w: &mut World, p: BlockPos, d: Dir, sound: i32) {
    w.level_event(None, sound, p, 0);
    w.level_event(None, 2000, p, d.id() as i32);
}

fn pick_slot(w: &mut World, h: Holder) -> Option<usize> {
    let mut picked = None;
    let mut odds = 1;
    for i in 0..w.holder_size(h) {
        if !w.holder_slot(h, i).is_empty() {
            if w.random(odds) == 0 {
                picked = Some(i);
            }
            odds += 1;
        }
    }
    picked
}

pub fn tick(w: &mut World, s: State, p: BlockPos) {
    let h = Holder::Block(p);
    let Some(i) = pick_slot(w, h) else {
        w.level_event(None, 1001, p, 0);
        w.notice(ev::BLOCK_ACTIVATE, p);
        return;
    };
    let d = Dir::from_id(s.val(Prop::Facing));
    if w.fenced(p, p.rel(d)) {
        w.level_event(None, 1001, p, 0);
        return;
    }
    let mut it = w.holder_slot(h, i).clone();
    if w.heeds(On::Dispense) {
        let ev = Event { block: crate::plugins::block(w, p, s), item: crate::plugins::an_item(&it.with_count(1)), ..crate::plugins::event(On::Dispense) };
        if crate::plugins::ask(None, w, ev).is_err() {
            return;
        }
    }
    if s.kind() == Kind::DropperBlock {
        let q = p.rel(d);
        match w.any_holder_at(q, q.center()) {
            Some(to) => {
                if insert(w, Some(p), to, it.with_count(1), Some(d.opposite())).is_empty() {
                    it.shrink(1);
                }
            }
            None => {
                plain(w, p, d, &mut it);
                w.level_event(None, 2000, p, d.id() as i32);
                w.level_event(None, 1000, p, 0);
            }
        }
    } else {
        // The item stays in its slot while it acts, as containers it touches may look.
        dispense(w, p, d, &mut it);
    }
    w.set_holder_slot(h, i, it);
    w.holder_changed(h);
}

/// Uses one up and puts what is left of it into the dispenser.
fn leave(w: &mut World, p: BlockPos, d: Dir, it: &mut Stack, rest: Stack) {
    it.shrink(1);
    if it.is_empty() {
        *it = rest;
        return;
    }
    let h = Holder::Block(p);
    let mut rest = rest;
    for i in 0..w.holder_size(h) {
        if rest.is_empty() {
            return;
        }
        let now = w.holder_slot(h, i).clone();
        if now.is_empty() {
            w.set_holder_slot(h, i, rest);
            return;
        }
        // The slot in use still holds its old stack, which is another item.
        if now.same(&rest)
            && let Some(x) = w.holder_slot_mut(h, i)
        {
            let limit = x.max_stack();
            x.absorb(&mut rest, limit);
        }
    }
    if !rest.is_empty() {
        shoot_out(w, rest, 6, d, muzzle(p, d, 0.7));
        effects(w, p, d, 1000);
    }
}

/// `DispenseBehavior`: one thing a dispenser may try with an item.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Drop,
    FeedCube,
    Equip,
    EquipChest,
    TakeFluid,
    PourOut,
    ChargeAnchor,
    MakeMud,
    FillBottle,
    PlaceCart,
    PlaceBoat,
    PlaceStand,
    PlaceBlock,
    SpawnMob,
    SpawnTnt,
    SpawnGolem,
    SpawnWither,
    Grow,
    Brush,
    Shear,
    Ignite,
    Wax,
    Shoot,
}

/// How a try went.
enum Try {
    Done,
    /// The next way is tried.
    No,
    /// Nothing else is tried either.
    Never,
}

impl From<bool> for Try {
    fn from(ok: bool) -> Self {
        if ok { Try::Done } else { Try::No }
    }
}

/// What dispensers do with each item, by the name in its `dispense_behavior`.
fn ways(name: &str) -> &'static [Way] {
    use Way::*;
    match name.trim_start_matches("minecraft:") {
        "armor_stand" => &[PlaceStand],
        "boat" => &[PlaceBoat, Drop],
        "bone_meal" => &[Grow],
        "brush" => &[Brush],
        "carved_pumpkin" => &[SpawnGolem, FeedCube, Equip],
        "chest" => &[EquipChest, Drop],
        "default" => &[FeedCube, Drop],
        "default_projectile" | "thrown_potion" | "fire_charge" | "firework_rocket" | "wind_charge" => &[Shoot],
        "empty_bucket" => &[TakeFluid, Drop],
        "equipment" => &[Equip, Drop],
        "filled_bucket" => &[PourOut, Drop],
        "flint_and_steel" => &[Ignite],
        "glass_bottle" => &[FillBottle, Drop],
        "glowstone" => &[ChargeAnchor, FeedCube, Drop],
        "honeycomb" => &[Wax, Drop],
        "minecart" => &[PlaceCart, Drop],
        "potion" => &[MakeMud, Drop],
        "shears" => &[Shear],
        "shulker_box" => &[PlaceBlock],
        "spawn_egg" => &[SpawnMob],
        "tnt" => &[FeedCube, SpawnTnt],
        "wither_skeleton_skull" => &[SpawnWither, Equip],
        _ => &[],
    }
}

static WAYS: LazyLock<Vec<&'static [Way]>> =
    LazyLock::new(|| data().items.iter().map(|i| ways(i.components["minecraft:dispense_behavior"].as_str().unwrap_or(""))).collect());

/// `DispenseBehavior.dispense`.
fn dispense(w: &mut World, p: BlockPos, d: Dir, it: &mut Stack) {
    let what = it.item;
    for way in WAYS[what as usize] {
        let ok = match attempt(w, p, d, it, *way) {
            Try::No => continue,
            Try::Done => true,
            Try::Never => false,
        };
        w.level_event(None, 2000, p, d.id() as i32);
        match way {
            Way::Shoot if ok => shot_sound(w, muzzle(p, d, 0.5), what, Source::Blocks, true),
            Way::Ignite if ok => interact::flint_sound(w, p.rel(d), Source::Blocks),
            _ => w.level_event(None, if ok { 1000 } else { 1001 }, p, 0),
        }
        return;
    }
    w.level_event(None, 1001, p, 0);
    w.level_event(None, 2000, p, d.id() as i32);
}

/// The sound of something shot by a machine. With `all`, those without one of their own get the common one.
pub fn shot_sound(w: &mut World, at: V3, what: u16, by: Source, all: bool) {
    let (snd, volume, pitch) = match what {
        item::FIRE_CHARGE => (sound::ENTITY_BLAZE_SHOOT, 2.0, 0.8 + (w.rng.next_float() + w.rng.next_float()) * 0.2),
        item::FIREWORK_ROCKET => (sound::ENTITY_FIREWORK_ROCKET_SHOOT, 1.0, 1.2),
        item::WIND_CHARGE => (sound::ENTITY_WIND_CHARGE_THROW, 0.5, 0.33333334 + w.rng.next_float() * (0.5 - 0.33333334)),
        _ if all => (sound::BLOCK_DISPENSER_LAUNCH, 1.0, 1.2),
        _ => return,
    };
    w.sound_at(None, at, snd, by, volume, pitch);
}

fn attempt(w: &mut World, p: BlockPos, d: Dir, it: &mut Stack, way: Way) -> Try {
    let q = p.rel(d);
    let (x, y, z) = d.offset();
    let front = w.get(q);
    match way {
        Way::Drop => {
            plain(w, p, d, it);
            Try::Done
        }
        Way::Shoot => {
            shoot(w, p, d, it);
            it.shrink(1);
            Try::Done
        }
        Way::FeedCube => (it.tag(ItemTag::SulfurCubeSwallowable) && feed_cube(w, q, it)).into(),
        Way::Equip => equip(w, p, q, it).into(),
        Way::PlaceStand => {
            if mob::place_armor_stand(w, q, d.yaw(), it).is_some() {
                it.shrink(1);
            }
            Try::Done
        }
        Way::EquipChest => {
            let found = near(w, q, |e| {
                matches!(e.kind, entity::DONKEY | entity::MULE | entity::LLAMA | entity::TRADER_LLAMA)
                    && e.has_bit(mob::bit::TAME)
                    && !e.has_bit(mob::bit::CHEST)
            });
            let Some(id) = found else { return Try::No };
            w.with_entity(id, |_, e| mob::carry_chest(e));
            let pitch = (w.rng.next_float() - w.rng.next_float()) * 0.2 + 1.0;
            let snd = mob::chest_sound(w.entities.get(id).map_or(entity::DONKEY, |e| e.kind));
            w.sound(None, q, snd, 1.0, pitch);
            it.shrink(1);
            Try::Done
        }
        Way::TakeFluid => {
            let Some((full, noise)) = interact::take_fluid(w, q) else { return Try::No };
            w.sound(None, q, noise, 1.0, 1.0);
            w.notice(ev::FLUID_PICKUP, q);
            leave(w, p, d, it, full);
            Try::Done
        }
        Way::PourOut => {
            if !interact::pour(w, q, it, None, false) {
                return Try::No;
            }
            leave(w, p, d, it, Stack::new(item::BUCKET, 1));
            Try::Done
        }
        Way::Ignite => {
            use crate::entity::ai::sulfur;
            let f = super::fire::fire_for(w, q);
            let cube = near(w, q, |e| sulfur::stuff(e).is_some_and(|s| s.explodes) && !sulfur::primed(e));
            if cube.is_some_and(|c| w.with_entity(c, |w, e| sulfur::prime(e, w, false)) == Some(true)) {
            } else if front.is_air() && (w.can_survive(f, q) || super::portal::may_light(w, q, d)) {
                w.set_all(q, f);
                w.notice(ev::BLOCK_PLACE, q);
            } else if interact::light(front) {
                w.set_all(q, front.with_bool(Prop::Lit, true));
                w.notice(ev::BLOCK_CHANGE, q);
            } else if front.kind() == Kind::TntBlock && w.prime(q, None) {
                w.remove(q, false);
            } else {
                return Try::No;
            }
            worn(it, 1);
            Try::Done
        }
        Way::Grow => {
            if !grow::bone_meal(w, q) && !grow::water_plants(w, q, None) {
                return Try::No;
            }
            it.shrink(1);
            w.level_event(None, 1505, q, 15);
            Try::Done
        }
        Way::SpawnTnt => {
            if !w.env.rules.tnt_explodes {
                return Try::No;
            }
            let id = w.light_tnt(q, None);
            let at = w.entities.get(id).map_or(q.center(), |e| e.pos);
            w.sound_at(None, at, sound::ENTITY_TNT_PRIMED, Source::Blocks, 1.0, 1.0);
            w.notice(ev::ENTITY_PLACE, q);
            it.shrink(1);
            Try::Done
        }
        Way::SpawnWither => {
            if !front.is_air() || !mob::wither_waits(w, q) {
                return Try::No;
            }
            let turn = if d.is_horizontal() { crate::blocks::place::segment(d.yaw()) } else { 0 };
            w.set_all(q, default_state(block::WITHER_SKELETON_SKULL).with(Prop::Rotation, turn));
            w.notice(ev::BLOCK_PLACE, q);
            mob::check_wither(w, q);
            it.shrink(1);
            Try::Done
        }
        Way::SpawnGolem => {
            if !front.is_air() || !mob::golem_waits(w, q) {
                return Try::No;
            }
            w.set_all(q, default_state(block::CARVED_PUMPKIN));
            w.notice(ev::BLOCK_PLACE, q);
            it.shrink(1);
            Try::Done
        }
        Way::PlaceBlock => {
            let face = if w.get(q.rel(Dir::Down)).is_air() { d } else { Dir::Up };
            let c = Place {
                pos: q,
                face,
                click: q.center(),
                yaw: if d.is_horizontal() { d.yaw() } else { 0.0 },
                pitch: 0.0,
                sneaking: false,
                replacing: false,
                inside: false,
                item: it.item,
            };
            if !w.get(q).replaceable() || interact::place_at(w, &c, it, None).is_none() {
                return Try::No;
            }
            it.shrink(1);
            Try::Done
        }
        Way::FillBottle => {
            let full = if front.kind() == Kind::BeehiveBlock && front.val(Prop::HoneyLevel) >= 5 {
                super::hive::drained(w, front, q);
                Stack::new(item::HONEY_BOTTLE, 1)
            } else if front.is_water() {
                Stack::new(item::POTION, 1).with_potion(interact::WATER)
            } else {
                return Try::No;
            };
            w.notice(ev::FLUID_PICKUP, p);
            leave(w, p, d, it, full);
            Try::Done
        }
        Way::ChargeAnchor => {
            if !front.is(block::RESPAWN_ANCHOR) {
                return Try::No;
            }
            if front.val(Prop::Charges) == 4 {
                return Try::Never;
            }
            click::charge_anchor(w, front, q);
            it.shrink(1);
            Try::Done
        }
        Way::Shear => {
            if !shear(w, q, front, it) {
                return Try::No;
            }
            worn(it, 1);
            Try::Done
        }
        Way::Brush => {
            let Some(id) = near(w, q, |e| e.kind == entity::ARMADILLO && !e.is_baby()) else { return Try::No };
            w.with_entity(id, |w, e| {
                mob::brushed(e, w, it);
            });
            worn(it, 16);
            Try::Done
        }
        Way::Wax => {
            let Some(b) = data().block_id(&format!("waxed_{}", front.block_info().name)) else { return Try::No };
            let new = default_state(b).copy_from(front);
            it.shrink(1);
            w.set_all(q, new);
            w.sound(None, q, sound::ITEM_HONEYCOMB_WAX_ON, 1.0, 1.0);
            w.level_event(None, 3003, q, 0);
            w.notice(ev::BLOCK_CHANGE, q);
            Try::Done
        }
        Way::MakeMud => {
            if it.potion() != Some(interact::WATER) || !front.tag(T::ConvertibleToMud) {
                return Try::No;
            }
            interact::make_mud(w, q, p);
            leave(w, p, d, it, Stack::new(item::GLASS_BOTTLE, 1));
            Try::Done
        }
        Way::PlaceCart => {
            let rail = |s: State| s.tag(T::Rails);
            let slope = |s: State| super::rails::is_slope(s.val(Prop::Shape));
            let below = w.get(q.rel(Dir::Down));
            let lift = if rail(front) {
                if slope(front) { 0.6 } else { 0.1 }
            } else if front.is_air() && rail(below) {
                if d != Dir::Down && slope(below) { -0.4 } else { -0.9 }
            } else {
                return Try::No;
            };
            let c = p.center();
            let at = [c[0] + x as f64 * 1.125, c[1].floor() + y as f64 + lift, c[2] + z as f64 * 1.125];
            if vehicle::place_cart(w, at, it).is_none() {
                return Try::No;
            }
            it.shrink(1);
            Try::Done
        }
        Way::PlaceBoat => {
            let lift = if front.is_water() {
                1.0
            } else if front.is_air() && w.get(q.rel(Dir::Down)).is_water() {
                0.0
            } else {
                return Try::No;
            };
            let wide = it.info().entity.map_or(1.375, |k| data().entities[k as usize].width);
            let far = 0.5625 + wide as f64 / 2.0;
            let c = p.center();
            let at = [c[0] + x as f64 * far, c[1] + (y as f32 * 1.125) as f64 + lift, c[2] + z as f64 * far];
            if vehicle::place_boat(w, None, at, d.yaw(), it).is_none() {
                return Try::No;
            }
            it.shrink(1);
            Try::Done
        }
        Way::SpawnMob => {
            if !it.info().entity.is_some_and(|k| crate::rare::because("dispense_egg", || mob::spawn_from_egg(w, k, q, d != Dir::Up, it))) {
                return Try::No;
            }
            it.shrink(1);
            w.notice(ev::ENTITY_PLACE, p);
            Try::Done
        }
    }
}

pub fn is_projectile(i: u16) -> bool {
    WAYS[i as usize].contains(&Way::Shoot)
}

fn shoot(w: &mut World, p: BlockPos, d: Dir, it: &Stack) {
    let (x, y, z) = d.offset();
    let way = [x as f64, y as f64, z as f64];
    match it.item {
        item::FIRE_CHARGE | item::WIND_CHARGE => {
            // Both start further out and spread at random by themselves.
            let at = muzzle(p, d, 1.0);
            let mut wide = |c: f64| w.rng.triangle(c, 0.11485000000000001);
            let v = [wide(way[0]), wide(way[1]), wide(way[2])];
            let kind = if it.item == item::FIRE_CHARGE { entity::SMALL_FIREBALL } else { entity::WIND_CHARGE };
            let id = shot::fireball(w, kind, at, v, None, 1.0);
            if it.item == item::WIND_CHARGE
                && let Some(e) = w.entities.get_mut(id)
            {
                e.vel = v;
                if let Some(s) = shot::of_mut(e) {
                    s.push = 0.0;
                }
            }
        }
        item::FIREWORK_ROCKET => {
            let at = muzzle(p, d, 0.5000099999997474);
            let id = shot::firework(w, at, it, None, false, true);
            if let Some(e) = w.entities.get_mut(id) {
                shot::aim(e, way, 0.5, 1.0);
            }
        }
        _ => {
            let c = muzzle(p, d, 0.7);
            let mut e = shot::make(w, [c[0], c[1] + 0.1, c[2]], it, None);
            let bottle = matches!(it.item, item::EXPERIENCE_BOTTLE | item::SPLASH_POTION | item::LINGERING_POTION);
            let (power, spread) = if bottle { (1.1 * 1.25, 6.0 * 0.5) } else { (1.1, 6.0) };
            shot::aim(&mut e, way, power, spread);
            if let Some(s) = shot::of_mut(&mut e) {
                s.pickup = shot::Pickup::Anyone;
            }
            w.add_entity(e);
        }
    }
}

/// Drops a projectile from above.
pub fn fall(w: &mut World, at: V3, it: &Stack) {
    let down = [0.0, -1.0, 0.0];
    let (id, power, spread) = match it.item {
        item::FIRE_CHARGE | item::WIND_CHARGE => {
            let mut wide = |c: f64| w.rng.triangle(c, 0.11485000000000001);
            let v = [wide(0.0), wide(-1.0), wide(0.0)];
            let kind = if it.item == item::FIRE_CHARGE { entity::SMALL_FIREBALL } else { entity::WIND_CHARGE };
            let id = shot::fireball(w, kind, at, v, None, 1.0);
            if it.item == item::WIND_CHARGE
                && let Some(s) = w.entities.get_mut(id).and_then(shot::of_mut)
            {
                s.push = 0.0;
            }
            (id, 1.0, 6.6666665)
        }
        item::FIREWORK_ROCKET => (shot::firework(w, at, it, None, false, true), 0.5, 1.0),
        _ => {
            let mut e = shot::make(w, at, it, None);
            if let Some(s) = shot::of_mut(&mut e) {
                s.pickup = shot::Pickup::Anyone;
            }
            let bottle = matches!(it.item, item::EXPERIENCE_BOTTLE | item::SPLASH_POTION | item::LINGERING_POTION);
            let (power, spread) = if bottle { (1.1 * 1.25, 6.0 * 0.5) } else { (1.1, 6.0) };
            (w.add_entity(e), power, spread)
        }
    };
    if let Some(e) = w.entities.get_mut(id) {
        shot::aim(e, down, power, spread);
    }
}

/// The first entity in front that qualifies.
fn near(w: &World, q: BlockPos, mut test: impl FnMut(&Entity) -> bool) -> Option<i32> {
    let c = q.corner();
    let b = [c[0], c[1], c[2], c[0] + 1.0, c[1] + 1.0, c[2] + 1.0];
    w.entities.find(&b, |e| e.alive() && !e.is_dead() && test(e)).first().copied()
}

fn worn(it: &mut Stack, by: i32) {
    if it.max_damage() == 0 {
        return;
    }
    let d = it.damage() + by;
    if d >= it.max_damage() {
        it.shrink(1);
    } else {
        it.set_damage(d);
    }
}

/// Puts armour on whoever stands in front.
/// Gives a block to a sulfur cube.
fn feed_cube(w: &mut World, q: BlockPos, it: &mut Stack) -> bool {
    use crate::entity::ai::sulfur;
    let found = near(w, q, |e| e.kind == entity::SULFUR_CUBE && !e.is_baby() && !e.gear(Gear::Body).is(it.item));
    let fed = found.is_some_and(|c| w.with_entity(c, |w, e| sulfur::swallow(e, w, it)) == Some(true));
    if fed {
        it.shrink(1);
    }
    fed
}

fn equip(w: &mut World, from: BlockPos, q: BlockPos, it: &mut Stack) -> bool {
    let Some(id) = near(w, q, |e| mob::dressed_by_machine(e, it).is_some()) else { return false };
    let Some(g) = crate::menu::gear_of(it) else { return false };
    if rare::on(Rare::Dress) {
        let Some(ev) = w.entities.get(id).map(rare::about) else { return false };
        let ev = rare::with_item(Event { block: rare::at(w, from).block, ..ev }, &it.with_count(1));
        if w.rare(None, Rare::Dress, ev).is_none() {
            return false;
        }
    }
    let one = it.split(1);
    w.with_entity(id, |_, e| {
        if let Some(x) = e.gear_mut(g) {
            *x = one;
        }
        if let Some(m) = mob::of_mut(e) {
            m.drops[g as usize] = 2.0;
            m.mark(mob::bit::STAYS, true);
        }
    });
    true
}

fn shear(w: &mut World, q: BlockPos, front: State, tool: &Stack) -> bool {
    if front.kind() == Kind::BeehiveBlock && front.val(Prop::HoneyLevel) >= 5 {
        w.sound(None, q, sound::BLOCK_BEEHIVE_SHEAR, 1.0, 1.0);
        for i in click::table(w, "harvest/beehive", front, q, Some(tool)) {
            w.pop_item(q, i);
        }
        super::hive::drained(w, front, q);
        w.notice(ev::SHEAR, q);
        return true;
    }
    use crate::entity::ai::sulfur;
    let cube = |e: &Entity| sulfur::full(e) && !sulfur::primed(e);
    let Some(id) = near(w, q, |e| mob::shearable(e).is_some() || cube(e) || crate::entity::lead::is_tied(e, w)) else { return false };
    w.with_entity(id, |w, e| {
        if crate::entity::lead::snip(e, w, None) {
            return;
        }
        if cube(e) {
            sulfur::emptied(e, w);
            w.notice(ev::SHEAR, q);
            return;
        }
        if let Some((table, noise)) = mob::shearable(e) {
            w.sound_at(None, e.pos, noise, Source::Blocks, 1.0, 1.0);
            mob::shear_off(e, w, table, tool);
            w.notice(ev::SHEAR, q);
        }
    });
    true
}

