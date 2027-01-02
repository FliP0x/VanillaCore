//! Entities that were put into a chunk while it was made, and come alive when it joins the world.

use super::mob::{self, Why, bit};
use super::{Body, Entity, vehicle};
use crate::geo::V3;
use super::trade::Trader;
use crate::item::Stack;
use crate::menu::COLOURS;
use crate::entity::living::Gear;
use crate::structure::WHY;
use crate::world::World;
use vs_data::data;
use vs_data::ids::entity;
use vs_net::nbt::{Compound, Nbt};

pub(crate) fn colour(c: &Compound, k: &str) -> Option<u8> {
    match c.get(k)? {
        Nbt::String(s) => COLOURS.iter().position(|n| *n == s.as_str()).map(|i| i as u8),
        n => n.as_int().map(|i| i as u8),
    }
}

pub(crate) fn entry(registry: &str, name: &str) -> Option<i32> {
    data().entry(registry, name.trim_start_matches("minecraft:")).map(|i| i as i32)
}

pub(crate) fn trader(d: &Compound) -> Trader {
    let one = |r: &str, k: &str| entry(r, d.str(k).unwrap_or_default()).unwrap_or(0) as u8;
    let mut t = Trader::new(one("villager_type", "type"), one("villager_profession", "profession"));
    t.level = d.int("level").unwrap_or(1).clamp(1, 5) as i32;
    t
}

/// On what a plugin puts into a chunk that is being made. It says more about it than Mojang's own ground does.
pub(crate) const ASKED: &str = "voxspire:asked";

impl World {
    pub fn awaken(&mut self, list: &[Nbt]) {
        list.iter().filter_map(Nbt::as_compound).for_each(|c| self.awaken_one(c));
    }

    fn awaken_one(&mut self, c: &Compound) {
        let Some(kind) = c.str("id").and_then(|n| data().entity_id(n.trim_start_matches("minecraft:"))) else { return };
        let number = |k: &str, i: usize| c.list(k).get(i).and_then(Nbt::as_float).unwrap_or(0.0);
        let at = std::array::from_fn(|i| number("Pos", i));
        let yaw = number("Rotation", 0) as f32;
        if c.get(ASKED).is_some() && data().entities[kind as usize].mob.is_some() {
            _ = summon(self, kind, at, c, None);
            return;
        }
        match kind {
            entity::CUSHION => return vehicle::lay_cushion(self, at, yaw, colour(c, "color").unwrap_or(0)),
            entity::CHEST_MINECART => {
                let table = c.str("LootTable").unwrap_or_default().trim_start_matches("minecraft:");
                return vehicle::loaded_cart(self, at, table, c.int("LootTableSeed").unwrap_or(0));
            }
            entity::END_CRYSTAL => {
                vehicle::place_crystal(self, at, true);
                return;
            }
            entity::ITEM_FRAME => {
                let item = c.compound("Item").and_then(|i| i.str("id")).and_then(|n| data().item_id(n.trim_start_matches("minecraft:")));
                return vehicle::framed(self, at, crate::pos::Dir::from_id(c.int("Facing").unwrap_or(3) as u8), item.map_or(Stack::EMPTY, |i| Stack::new(i, 1)));
            }
            _ if data().entities[kind as usize].mob.is_none() => return,
            _ => {}
        }
        let mut e = self.entity_from(c, kind, at, yaw);
        if c.get(WHY).is_some() {
            mob::settle(&mut e, self, Why::Structure);
        }
        mob::enter(e, self);
    }

    /// Makes a mob from what a file says about it, not yet in the world.
    pub fn entity_from(&mut self, c: &Compound, kind: u16, at: V3, yaw: f32) -> Entity {
        let mut e = if kind == entity::ARMOR_STAND { mob::stand(self, at, yaw) } else { mob::make(self, kind, at, yaw) };
        if let Some(n) = c.int("Size") {
            mob::set_size(&mut e, n as i32 + 1);
        }
        let on = |k: &str| c.int(k) == Some(1);
        let m = e.m();
        m.mark(bit::STAYS, on("PersistenceRequired"));
        m.mark(bit::LEFT_HANDED, on("LeftHanded"));
        m.mark(bit::SHEARED, on("Sheared"));
        m.age = if on("IsBaby") { -24000 } else { c.int("Age").unwrap_or(0) as i32 };
        if let Some(n) = colour(c, "Color").or_else(|| colour(c, "CollarColor")) {
            m.colour = n;
        }
        if let Some(v) = c.str("variant").and_then(|v| entry(&format!("{}_variant", data().entities[kind as usize].name), v)) {
            m.look = v;
        }
        if let Some(d) = c.compound("VillagerData") {
            m.trade = Some(Box::new(trader(d)));
        }
        if kind == entity::ARMOR_STAND {
            for (i, k) in ["Head", "Body", "LeftArm", "RightArm", "LeftLeg", "RightLeg"].iter().enumerate() {
                let p = c.compound("Pose").map(|p| p.list(k)).unwrap_or_default();
                p.iter().zip(&mut m.posed[i]).for_each(|(n, v)| *v = n.as_float().unwrap_or(0.0) as f32);
            }
        }
        super::ai::nether::told(&mut e, c);
        for (k, g) in [("head", Gear::Head), ("chest", Gear::Chest), ("legs", Gear::Legs), ("feet", Gear::Feet)] {
            let id = c.compound("equipment").and_then(|q| q.compound(k)).and_then(|i| i.str("id")).and_then(|n| data().item_id(n.trim_start_matches("minecraft:")));
            if let (Some(i), Some(s)) = (id, e.gear_mut(g)) {
                *s = Stack::new(i, 1);
            }
        }
        if let (Some(l), Some(h)) = (&mut e.living, c.float("Health")) {
            l.health = h as f32;
        }
        e.resize();
        e
    }
}

/// Summons a mob, a display or an interaction with everything that rides it. `None` for other kinds.
pub fn summon(w: &mut World, kind: u16, at: V3, c: &Compound, below: Option<i32>) -> Option<i32> {
    let id = if data().entities[kind as usize].mob.is_some() {
        let mut e = mob::make(w, kind, at, 0.0);
        if c.0.is_empty() || c.int("settle") == Some(1) {
            mob::settle(&mut e, w, Why::Other);
        } else if matches!(kind, entity::SLIME | entity::MAGMA_CUBE | entity::SULFUR_CUBE) {
            mob::set_size(&mut e, c.int("Size").unwrap_or(0) as i32 + 1);
        } else if matches!(kind, entity::VILLAGER | entity::WANDERING_TRADER | entity::ZOMBIE_VILLAGER) {
            e.m().trade = Some(Box::new(super::trade::Trader::new(super::trade::PLAINS, super::trade::NONE)));
        } else {
            super::ai::wild::unprepared(&mut e);
        }
        number(&mut e, w, c);
        crate::snbt::apply(&mut e, c);
        mob::enter(e, w)
    } else {
        let mut e = Entity::new(w, kind, at, super::display::body(kind)?);
        number(&mut e, w, c);
        crate::snbt::apply(&mut e, c);
        super::display::read(&mut e, c);
        w.add_entity(e)
    };
    if let Some(b) = below {
        // Whether it would fit on its own does not matter here.
        w.entities.get_mut(id)?.vehicle = Some(b);
        w.entities.get_mut(b)?.riders.push(id);
    }
    seat_all(w, id, c);
    Some(id)
}

/// Summons anything that can be summoned, and says which one it is. Nothing is said about whether a plugin let it stay.
pub fn bring(w: &mut World, kind: u16, at: V3, more: &Compound) -> Result<i32, String> {
    if let Some(id) = summon(w, kind, at, more, None) {
        return Ok(id);
    }
    let name = data().entities[kind as usize].name.as_str();
    let it = data().item_id(name).map_or(Stack::EMPTY, |i| Stack::new(i, 1));
    let p = crate::pos::block_at(at);
    let newest = |w: &World, kind: u16| w.entities.ids().into_iter().filter(|i| w.entities.get(*i).is_some_and(|e| e.kind == kind)).max().unwrap_or(0);
    Ok(match name {
        "item" => {
            let it = more.compound("Item").map(Stack::read_nbt).unwrap_or(Stack::EMPTY);
            let id = w.drop_item(at, [0.0, 0.2, 0.0], it, 0).ok_or("An item needs {Item:{id:…}}")?;
            if let Some(e) = w.entities.get_mut(id) {
                crate::snbt::apply(e, more);
            }
            id
        }
        "lightning_bolt" => super::bolt::lightning(w, at, false),
        "armor_stand" => {
            let mut e = mob::make(w, kind, at, 0.0);
            number(&mut e, w, more);
            crate::snbt::apply(&mut e, more);
            w.add_entity(e)
        }
        "tnt" => {
            let id = w.light_tnt(p, None);
            if let Some(e) = w.entities.get_mut(id) {
                if let Body::Tnt(t) = &mut e.body {
                    more.int("fuse").into_iter().for_each(|n| t.fuse = n as i32);
                    more.float("explosion_power").into_iter().for_each(|n| t.power = (n as f32).clamp(0.0, 128.0));
                    more.get("block_state").and_then(super::whim::state).into_iter().for_each(|s| t.state = s);
                }
                e.pos = at;
                crate::snbt::apply(e, more);
            }
            id
        }
        "arrow" | "spectral_arrow" | "trident" | "snowball" | "egg" | "ender_pearl" | "splash_potion" | "lingering_potion" | "experience_bottle" | "ice_ball" => {
            let mut e = super::shot::make(w, at, &it, None);
            crate::snbt::apply(&mut e, more);
            super::shot::told(&mut e, more);
            w.add_entity(e)
        }
        "fireball" | "small_fireball" | "dragon_fireball" | "wither_skull" | "wind_charge" | "breeze_wind_charge" | "shulker_bullet" | "llama_spit" => {
            let mut e = super::shot::bare(w, kind, at);
            crate::snbt::apply(&mut e, more);
            super::shot::told(&mut e, more);
            w.add_entity(e)
        }
        "area_effect_cloud" => {
            let mut e = super::shot::still(w, at);
            crate::snbt::apply(&mut e, more);
            super::shot::told(&mut e, more);
            w.add_entity(e)
        }
        "eye_of_ender" => {
            let mut e = Entity::new(w, kind, at, Body::Eye(super::eye::idle()));
            crate::snbt::apply(&mut e, more);
            super::eye::told(&mut e, more);
            w.add_entity(e)
        }
        "firework_rocket" => {
            let own = more.compound("FireworksItem").map(Stack::read_nbt).filter(|i| !i.is_empty());
            let id = super::shot::firework(w, at, &own.unwrap_or(it), None, false, more.int("ShotAtAngle") == Some(1));
            if let Some(e) = w.entities.get_mut(id) {
                crate::snbt::apply(e, more);
                super::shot::told(e, more);
            }
            id
        }
        "evoker_fangs" => {
            super::fangs::rise(w, at[0], at[2], at[1], at[1] + 1.0, 0.0, more.int("Warmup").unwrap_or(0) as i32, -1);
            newest(w, kind)
        }
        "cushion" => {
            vehicle::lay_cushion(w, at, 0.0, 0);
            newest(w, kind)
        }
        "leash_knot" => {
            vehicle::knot(w, p);
            newest(w, kind)
        }
        "end_crystal" => {
            vehicle::place_crystal(w, at, true);
            newest(w, kind)
        }
        "experience_orb" => {
            let mut e = super::xp::orb(w, at, 0);
            crate::snbt::apply(&mut e, more);
            w.add_entity(e)
        }
        "item_frame" | "glow_item_frame" | "painting" => {
            vehicle::hang_there(w, kind, p, more);
            newest(w, kind)
        }
        "falling_block" => {
            let s = more.get("BlockState").and_then(super::whim::state).unwrap_or(vs_data::default_state(vs_data::ids::block::SAND));
            let mut e = super::falling::loose(w, at, s, more);
            crate::snbt::apply(&mut e, more);
            w.add_entity(e)
        }
        n if n.ends_with("minecart") || n.ends_with("boat") || n.ends_with("raft") => {
            vehicle::summon(w, at, kind, more);
            newest(w, kind)
        }
        _ => return Err(format!("{name} cannot be summoned yet")),
    })
}

/// The number that names it, if it was given one and nobody else has it.
pub fn number(e: &mut Entity, w: &World, c: &Compound) {
    if let Some(n) = c.get("UUID") {
        let mut u = 0u128;
        crate::save::Save::load(&mut u, n);
        if u != 0 && w.entities.by_uuid(u).is_none() {
            e.uuid = u;
        }
    }
}

/// Summons those who are to sit on `id`.
pub fn seat_all(w: &mut World, id: i32, c: &Compound) {
    for r in c.list("Passengers").iter().filter_map(Nbt::as_compound) {
        if let Some(k) = r.str("id").and_then(|n| data().entity_id(n.trim_start_matches("minecraft:"))) {
            let Some(at) = w.entities.get(id).map(|e| e.pos) else { return };
            summon(w, k, at, r, Some(id));
        }
    }
}
