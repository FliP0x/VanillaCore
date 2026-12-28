//! Entities that were put into a chunk while it was made, and come alive when it joins the world.

use super::mob::{self, Why, bit};
use super::{Entity, vehicle};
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

fn colour(c: &Compound, k: &str) -> Option<u8> {
    match c.get(k)? {
        Nbt::String(s) => COLOURS.iter().position(|n| *n == s.as_str()).map(|i| i as u8),
        n => n.as_int().map(|i| i as u8),
    }
}

fn entry(registry: &str, name: &str) -> Option<i32> {
    data().entry(registry, name.trim_start_matches("minecraft:")).map(|i| i as i32)
}

impl World {
    pub fn awaken(&mut self, list: &[Nbt]) {
        list.iter().filter_map(Nbt::as_compound).for_each(|c| self.awaken_one(c));
    }

    fn awaken_one(&mut self, c: &Compound) {
        let Some(kind) = c.str("id").and_then(|n| data().entity_id(n.trim_start_matches("minecraft:"))) else { return };
        let number = |k: &str, i: usize| c.list(k).get(i).and_then(Nbt::as_float).unwrap_or(0.0);
        let at = std::array::from_fn(|i| number("Pos", i));
        let yaw = number("Rotation", 0) as f32;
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
            let one = |r: &str, k: &str| entry(r, d.str(k).unwrap_or_default()).unwrap_or(0) as u8;
            m.trade = Some(Box::new(Trader::new(one("villager_type", "type"), one("villager_profession", "profession"))));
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
