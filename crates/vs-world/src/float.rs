//! Things that float: a sample of what a shop sells, and what a player leaves behind.
//!
//! Both are item displays, which nothing in the world moves, burns or picks up by accident.

use crate::entity::physics::Mover3;
use crate::entity::track::Val;
use crate::entity::{Body, Entity};
use crate::geo::{V3, dist2, grow};
use crate::item::Stack;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::ids::{Kind, Prop, entity, item, sound, val};
use vs_net::Writer;
use vs_net::nbt::Compound;

/// Ticks for a quarter of a turn, and for showing one of several goods.
const QUARTER: i32 = 40;
const CHANGE: i32 = 60;

#[derive(Clone, Debug, Default)]
pub struct Show {
    icon: Stack,
    turn: i32,
    /// The chest it belongs to.
    pub shop: Option<BlockPos>,
    pub grave: Option<Box<Grave>>,
    /// The stairs or the slab on which somebody sits.
    pub seat: Option<BlockPos>,
}

/// Everything somebody carried, in its old places.
#[derive(Clone, Debug, Default)]
pub struct Grave {
    pub who: u128,
    pub items: Vec<Stack>,
    pub xp: i32,
    /// The tick after which it falls apart. Zero for never.
    pub until: i64,
}

crate::saved!(Grave { who, items, xp, until });
crate::saved!(Show { icon, turn, shop, grave, seat });

impl Show {
    pub fn values(&self, out: &mut Vec<(u8, Val)>) {
        // Clients start to turn whenever the first of these changes.
        out.push((8, Val::Int(self.turn & 1)));
        out.push((9, Val::Int(QUARTER)));
        let half = self.turn.rem_euclid(8) as f32 * std::f32::consts::FRAC_PI_4;
        let mut q = Writer::new();
        q.f32(0.0).f32(half.sin()).f32(0.0).f32(half.cos());
        out.push((13, Val::Raw(40, q.0)));
        out.push((23, Val::Item(self.icon.clone())));
        // As it would lie on the ground.
        out.push((24, Val::Byte(7)));
    }
}

/// Lets a sample of the goods float above a shop, unless it does already.
pub fn over_shop(w: &mut World, p: BlockPos) {
    let Some((parts, _)) = w.shop_at(p) else { return };
    let mut at = p.center();
    if let [a, b] = parts[..] {
        at = [(a.x + b.x) as f64 / 2.0 + 0.5, at[1], (a.z + b.z) as f64 / 2.0 + 0.5];
    }
    at[1] = p.y as f64 + 1.35;
    let near = [at[0] - 1.0, at[1] - 1.0, at[2] - 1.0, at[0] + 1.0, at[1] + 1.0, at[2] + 1.0];
    if w.entities.any(&near, |e| matches!(&e.body, Body::Show(s) if s.shop.is_some_and(|q| parts.contains(&q)))) {
        return;
    }
    let e = Entity::new(w, entity::ITEM_DISPLAY, at, Body::Show(Box::new(Show { shop: Some(p), ..Show::default() })));
    w.add_entity(e);
}

/// Keeps what a player carried where they died. Returns the new entity.
pub fn bury(w: &mut World, at: V3, name: &str, g: Grave) -> i32 {
    let icon = Stack::new(item::SKELETON_SKULL, 1);
    let mut e = Entity::new(w, entity::ITEM_DISPLAY, [at[0], at[1] + 0.6, at[2]], Body::Show(Box::new(Show { icon, grave: Some(Box::new(g)), ..Show::default() })));
    e.name = Some(Compound::new().with("text", format!("Grave of {name}")).with("color", "gray").into());
    e.flags.name_shown = true;
    w.add_entity(e)
}

impl Entity {
    /// The block of a seat, if this is one.
    fn sat_on(&self) -> Option<BlockPos> {
        match &self.body {
            Body::Show(s) => s.seat,
            _ => None,
        }
    }
}

/// Who gets up stands where they sat, or a little further out.
pub fn stand_up(w: &World, rider: &Entity, v: &Entity) -> Option<V3> {
    v.sat_on()?;
    let spots = [[0.0, 0.0], [0.11, 0.0], [-0.11, 0.0], [0.0, 0.11], [0.0, -0.11]];
    spots.map(|[x, z]| [v.pos[0] + x, v.pos[1], v.pos[2] + z]).into_iter().find(|at| w.is_free(&grow(rider.aabb_at(*at), -1e-7), Mover3::NOBODY, rider.id))
}

/// Where somebody sits on this block, if that is possible.
fn seat_on(w: &World, p: BlockPos) -> Option<V3> {
    let s = w.get(p);
    let up = p.rel(Dir::Up);
    let forward = match s.kind() {
        Kind::StairBlock | Kind::WeatheringCopperStairBlock if s.val(Prop::Half) == val::BOTTOM => {
            // Stairs face the way up, and people sit with their back to it.
            let (x, _, z) = Dir::from_id(s.val(Prop::Facing)).opposite().offset();
            [x as f64 * 0.2, z as f64 * 0.2]
        }
        Kind::SlabBlock | Kind::WeatheringCopperSlabBlock if s.val(Prop::Type) == val::BOTTOM => [0.0; 2],
        _ => return None,
    };
    let free = w.get(up).collision().is_empty() && !w.get(up).has_fluid() && !s.has_fluid();
    free.then(|| [p.x as f64 + 0.5 + forward[0], p.y as f64 + 0.5, p.z as f64 + 0.5 + forward[1]])
}

/// A click with the empty hand on stairs or a slab. Returns whether the player sits now.
pub fn sit(e: &mut Entity, w: &mut World, p: BlockPos, face: Dir) -> bool {
    const REACH: f64 = 2.5;
    if !w.env.set.sitting || face == Dir::Down || e.flags.sneaking || e.is_spectator() || e.vehicle.is_some() || !e.on_ground || !e.p().inv.hand(false).is_empty() || !e.p().inv.hand(true).is_empty() {
        return false;
    }
    let Some(at) = seat_on(w, p).filter(|at| dist2(*at, e.pos) < REACH * REACH) else { return false };
    let taken = w.entities.any(&grow([at[0], at[1], at[2], at[0], at[1], at[2]], 0.6), |o| matches!(&o.body, Body::Show(s) if s.seat == Some(p)));
    if taken {
        return false;
    }
    let mut v = Entity::new(w, entity::ITEM_DISPLAY, at, Body::Show(Box::new(Show { seat: Some(p), ..Show::default() })));
    v.yaw = e.yaw;
    let id = w.add_entity(v);
    // Getting up and sitting down somewhere else needs no pause.
    e.boarding = 0;
    let Some(mut v) = w.entities.take(id) else { return false };
    let sits = w.mount(e, &mut v);
    w.entities.put(v);
    sits
}

pub fn tick(e: &mut Entity, w: &mut World) {
    if let Some(p) = e.sat_on() {
        if e.riders.is_empty() || seat_on(w, p).is_none() {
            w.eject(e);
            e.removed = true;
        }
        return;
    }
    let (now, at) = (e.ticks, e.pos);
    let Body::Show(s) = &mut e.body else { return };
    if now % QUARTER == 0 {
        s.turn = (s.turn + 1) % 8;
    }
    if let Some(p) = s.shop {
        // The chest may be in a chunk that is not there yet.
        if now % 20 != 0 || !w.loaded(p) {
            return;
        }
        let goods: Vec<&Stack> = w.shop_at(p).filter(|_| w.shop_runs(p)).map_or(Vec::new(), |(_, s)| s.offers.iter().map(|o| &o.goods).collect());
        if goods.is_empty() {
            // Switched off, given up, or the chest is gone.
            e.removed = true;
            return;
        }
        let i = goods[(now / CHANGE) as usize % goods.len()].with_count(1);
        if s.icon != i {
            s.icon = i;
        }
        return;
    }
    let Some(g) = &s.grave else {
        // Somebody else's display.
        return;
    };
    if now % 5 != 0 {
        return;
    }
    let owner = w.entities.players.iter().copied().find(|p| w.entities.get(*p).is_some_and(|o| o.uuid == g.who && !o.is_dead() && !o.is_spectator() && dist2([o.pos[0], o.pos[1] + 0.6, o.pos[2]], at) < 2.6));
    let over = g.until > 0 && w.env.game_time >= g.until;
    if owner.is_none() && !over {
        return;
    }
    let Some(g) = s.grave.take() else { return };
    e.removed = true;
    match owner {
        Some(id) => _ = w.with_entity(id, |w, o| hand_back(o, w, *g)),
        None => {
            g.items.into_iter().filter(|s| !s.is_empty()).for_each(|s| w.spawn_item(at, s));
            w.spawn_experience(at, g.xp);
        }
    }
}

/// Everything goes to where it was. What is taken by now goes anywhere else.
fn hand_back(o: &mut Entity, w: &mut World, g: Grave) {
    let mut rest = Vec::new();
    for (i, s) in g.items.into_iter().enumerate().filter(|(_, s)| !s.is_empty()) {
        match o.p().inv.slots.get_mut(i) {
            Some(slot) if slot.is_empty() => *slot = s,
            _ => rest.push(s),
        }
    }
    rest.into_iter().for_each(|s| o.give(w, s));
    o.add_experience(w, g.xp);
    let at = o.pos;
    w.sound_at(None, at, sound::ENTITY_ITEM_PICKUP, crate::update::Source::Players, 0.6, 0.8);
    o.p().hint(Compound::new().with("text", "You have your things back").with("color", "green").into());
}
