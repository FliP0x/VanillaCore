//! Dispensers and droppers.

use super::container::{Holder, insert};
use super::{click, grow};
use crate::blocks::place::Place;
use crate::entity::living::Gear;
use crate::entity::{Entity, mob, shot, vehicle};
use crate::geo::V3;
use crate::interact;
use crate::item::{Stack, is_shears};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::ids::{BlockTag as T, ItemKind, Kind, Prop, block, component, entity, game_event as ev, item, sound};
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
                effects(w, p, d, 1000);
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

fn dispense(w: &mut World, p: BlockPos, d: Dir, it: &mut Stack) {
    let q = p.rel(d);
    let (x, y, z) = d.offset();
    let kind = it.info().kind;
    let mut ok = true;
    let front = w.get(q);
    /// Throws the item out after all, with the noise of that and then the one of its own.
    macro_rules! give_up {
        () => {{
            plain(w, p, d, it);
            effects(w, p, d, 1000);
        }};
    }
    match it.item {
        _ if is_projectile(it.item) => {
            shoot(w, p, d, it);
            let noise = match it.item {
                item::FIREWORK_ROCKET => 1004,
                item::FIRE_CHARGE => 1018,
                item::WIND_CHARGE => 1051,
                _ => 1002,
            };
            it.shrink(1);
            return effects(w, p, d, noise);
        }
        item::ARMOR_STAND => {
            if mob::place_armor_stand(w, q, d.yaw(), it) {
                it.shrink(1);
            }
        }
        item::CHEST => {
            let found = near(w, q, |e| {
                matches!(e.kind, entity::DONKEY | entity::MULE | entity::LLAMA | entity::TRADER_LLAMA)
                    && e.has_bit(mob::bit::TAME)
                    && !e.has_bit(mob::bit::CHEST)
            });
            match found {
                Some(id) => {
                    w.with_entity(id, |_, e| e.m().mark(mob::bit::CHEST, true));
                    it.shrink(1);
                }
                None => plain(w, p, d, it),
            }
        }
        item::BUCKET => match interact::take_fluid(w, q) {
            Some((full, _)) => {
                w.notice(ev::FLUID_PICKUP, q);
                leave(w, p, d, it, full);
            }
            None => plain(w, p, d, it),
        },
        _ if matches!(kind, ItemKind::BucketItem | ItemKind::MobBucketItem | ItemKind::SolidBucketItem) => {
            if interact::pour(w, q, it, None, false) {
                leave(w, p, d, it, Stack::new(item::BUCKET, 1));
            } else {
                give_up!();
            }
        }
        item::FLINT_AND_STEEL => {
            let f = super::fire::fire_for(w, q);
            let cube = near(w, q, |e| crate::entity::ai::sulfur::stuff(e).is_some_and(|s| s.explodes) && !crate::entity::ai::sulfur::primed(e));
            if let Some(c) = cube {
                w.with_entity(c, |w, e| crate::entity::ai::sulfur::prime(e, w, false));
            } else if front.is_air() && (w.can_survive(f, q) || super::portal::may_light(w, q, d)) {
                w.set_all(q, f);
                w.notice(ev::BLOCK_PLACE, q);
            } else if interact::light(front) {
                w.set_all(q, front.with_bool(Prop::Lit, true));
                w.notice(ev::BLOCK_CHANGE, q);
            } else if front.kind() == Kind::TntBlock {
                ok = w.prime(q, None);
                if ok {
                    w.remove(q, false);
                }
            }
            if ok {
                worn(it, 1);
            }
        }
        item::BONE_MEAL => {
            if grow::bone_meal(w, q) || grow::water_plants(w, q, None) {
                it.shrink(1);
                w.level_event(None, 1505, q, 15);
            } else {
                ok = false;
            }
        }
        item::TNT => {
            if w.env.rules.tnt_explodes && feed_cube(w, q, it) {
            } else if w.env.rules.tnt_explodes {
                let id = w.light_tnt(q, None);
                let at = w.entities.get(id).map_or(q.center(), |e| e.pos);
                w.sound_at(None, at, sound::ENTITY_TNT_PRIMED, crate::update::Source::Blocks, 1.0, 1.0);
                w.notice(ev::ENTITY_PLACE, q);
                it.shrink(1);
            } else {
                ok = false;
            }
        }
        item::WITHER_SKELETON_SKULL | item::CARVED_PUMPKIN => {
            let skull = it.item == item::WITHER_SKELETON_SKULL;
            if front.is_air() && if skull { mob::wither_waits(w, q) } else { mob::golem_waits(w, q) } {
                if skull {
                    let turn = if d.is_horizontal() { crate::blocks::place::segment(d.yaw()) } else { 0 };
                    w.set_all(q, default_state(block::WITHER_SKELETON_SKULL).with(Prop::Rotation, turn));
                    w.notice(ev::BLOCK_PLACE, q);
                    mob::check_wither(w, q);
                } else {
                    w.set_all(q, default_state(block::CARVED_PUMPKIN));
                    w.notice(ev::BLOCK_PLACE, q);
                }
                it.shrink(1);
            } else {
                ok = equip(w, q, it);
            }
        }
        _ if it.tag(vs_data::ids::ItemTag::SulfurCubeSwallowable) && it.item != item::CARVED_PUMPKIN && it.item != item::GLOWSTONE => {
            if !feed_cube(w, q, it) {
                plain(w, p, d, it);
            }
        }
        _ if it.info().block.is_some_and(|b| data().blocks[b as usize].kind == Kind::ShulkerBoxBlock) => {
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
            ok = w.get(q).replaceable() && interact::place_at(w, &c, it, None).is_some();
            if ok {
                it.shrink(1);
            }
        }
        item::GLASS_BOTTLE => {
            if front.kind() == Kind::BeehiveBlock && front.val(Prop::HoneyLevel) >= 5 {
                super::hive::drained(w, front, q);
                w.notice(ev::FLUID_PICKUP, p);
                leave(w, p, d, it, Stack::new(item::HONEY_BOTTLE, 1));
            } else if front.is_water() {
                w.notice(ev::FLUID_PICKUP, p);
                leave(w, p, d, it, Stack::new(item::POTION, 1).with_potion(interact::WATER));
            } else {
                ok = false;
                plain(w, p, d, it);
            }
        }
        item::GLOWSTONE => {
            if front.is(block::RESPAWN_ANCHOR) {
                ok = front.val(Prop::Charges) != 4;
                if ok {
                    click::charge_anchor(w, front, q);
                    it.shrink(1);
                }
            } else {
                plain(w, p, d, it);
            }
        }
        _ if is_shears(it) => {
            ok = shear(w, q, front, it);
            if ok {
                worn(it, 1);
            }
        }
        item::BRUSH => {
            let found = near(w, q, |e| e.kind == entity::ARMADILLO && !e.is_baby());
            ok = found.is_some();
            if let Some(id) = found {
                w.with_entity(id, |w, e| {
                    mob::brushed(e, w, it);
                });
                worn(it, 16);
            }
        }
        item::HONEYCOMB => match data().block_id(&format!("waxed_{}", front.block_info().name)) {
            Some(b) => {
                w.set_all(q, default_state(b).copy_from(front));
                w.level_event(None, 3003, q, 0);
                w.sound(None, q, sound::ITEM_HONEYCOMB_WAX_ON, 1.0, 1.0);
                it.shrink(1);
            }
            None => plain(w, p, d, it),
        },
        item::POTION => {
            if it.potion() == Some(interact::WATER) && front.tag(T::ConvertibleToMud) {
                interact::make_mud(w, q, p);
                leave(w, p, d, it, Stack::new(item::GLASS_BOTTLE, 1));
            } else {
                give_up!();
            }
        }
        _ if kind == ItemKind::MinecartItem => {
            let rail = |s: State| s.tag(T::Rails);
            let slope = |s: State| super::rails::is_slope(s.val(Prop::Shape));
            let below = w.get(q.rel(Dir::Down));
            let lift = if rail(front) {
                if slope(front) { 0.6 } else { 0.1 }
            } else if front.is_air() && rail(below) {
                if d != Dir::Down && slope(below) { -0.4 } else { -0.9 }
            } else {
                give_up!();
                return effects(w, p, d, 1000);
            };
            let c = p.center();
            let at = [c[0] + x as f64 * 1.125, c[1].floor() + y as f64 + lift, c[2] + z as f64 * 1.125];
            if vehicle::place_cart(w, at, it).is_some() {
                it.shrink(1);
            }
        }
        _ if kind == ItemKind::BoatItem => {
            let lift = if front.is_water() {
                1.0
            } else if front.is_air() && w.get(q.rel(Dir::Down)).is_water() {
                0.0
            } else {
                give_up!();
                return effects(w, p, d, 1000);
            };
            let wide = it.info().entity.map_or(1.375, |k| data().entities[k as usize].width);
            let far = 0.5625 + wide as f64 / 2.0;
            let c = p.center();
            let at = [c[0] + x as f64 * far, c[1] + (y as f32 * 1.125) as f64 + lift, c[2] + z as f64 * far];
            if vehicle::place_boat(w, None, at, d.yaw(), it) {
                it.shrink(1);
            }
        }
        _ if kind == ItemKind::SpawnEggItem => {
            if let Some(k) = it.info().entity
                && mob::spawn_from_egg(w, k, q, d != Dir::Up, it)
            {
                w.notice(ev::ENTITY_PLACE, p);
                it.shrink(1);
            }
        }
        _ if it.info().slot.is_some() || it.get(component::EQUIPPABLE).is_some() => {
            if !equip(w, q, it) {
                plain(w, p, d, it);
            }
        }
        _ => plain(w, p, d, it),
    }
    effects(w, p, d, if ok { 1000 } else { 1001 });
}

pub fn is_projectile(i: u16) -> bool {
    use item::*;
    matches!(
        i,
        ARROW | TIPPED_ARROW | SPECTRAL_ARROW | EGG | BLUE_EGG | BROWN_EGG | SNOWBALL | EXPERIENCE_BOTTLE | SPLASH_POTION | LINGERING_POTION
            | FIREWORK_ROCKET | FIRE_CHARGE | WIND_CHARGE
    )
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

fn equip(w: &mut World, q: BlockPos, it: &mut Stack) -> bool {
    let Some(g) = crate::menu::gear_of(it) else { return false };
    let found = near(w, q, |e| {
        let fits = match e.player() {
            Some(_) => !e.is_spectator(),
            None => e.kind == entity::ARMOR_STAND || mob::of(e).is_some_and(|m| m.is(mob::bit::LOOTS)),
        };
        e.info().is_living() && fits && e.gear(g).is_empty() && !matches!(g, Gear::Body | Gear::Saddle)
    });
    let Some(id) = found else { return false };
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
    let Some(id) = near(w, q, |e| mob::shearable(e).is_some() || mob::of(e).is_some_and(|m| m.leash.is_some())) else { return false };
    w.with_entity(id, |w, e| {
        if mob::snip(e, w, None) {
            return;
        }
        if let Some((table, _)) = mob::shearable(e) {
            mob::shear_off(e, w, table, tool);
            w.notice(ev::SHEAR, q);
        }
    });
    true
}

