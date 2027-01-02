//! What blocks hold, in the words of Mojang's files, for commands and plugins. Our own files keep it by our names.

use crate::block_entity::{Data, Work};
use crate::item::Stack;
use vs_data::data;
use vs_net::nbt::{Compound, Nbt};

pub fn describe(d: &Data, c: &mut Compound) {
    match d {
        Data::Items(i) => match &i.work {
            Work::Oven(o) => {
                for (k, v) in [("lit_time_remaining", o.lit), ("lit_total_time", o.lit_total), ("cooking_time_spent", o.cook), ("cooking_total_time", o.cook_total)] {
                    c.set(k, v as i16);
                }
            }
            Work::Brew(b) => {
                c.set("BrewTime", b.left as i16);
                c.set("Fuel", b.fuel as i8);
            }
            _ => {}
        },
        Data::Heart(h) => h.creaking.into_iter().for_each(|u| c.set("creaking", crate::save::Save::save(&u))),
        Data::Hive(h) => {
            c.set("bees", h.bees.iter().map(|b| Nbt::from(b.whole())).collect::<Vec<_>>());
            h.most.into_iter().for_each(|n| c.set("Bukkit.MaxEntities", n as i32));
            if let Some(p) = h.flower {
                c.set("flower_pos", Nbt::IntArray(vec![p.x, p.y, p.z]));
            }
        }
        Data::Beacon(b) => b.far.into_iter().for_each(|n| c.set("Paper.Range", n)),
        _ => {}
    }
}

/// Takes over what somebody says about it. What is not mentioned stays.
pub fn told(d: &mut Data, c: &Compound) {
    let int = |k: &str| c.int(k).map(|n| n as i32);
    let put = |k: &str, to: &mut i32| int(k).into_iter().for_each(|n| *to = n);
    let effect = |k: &str, to: &mut Option<u8>| {
        if let Some(n) = c.str(k) {
            *to = data().entry("mob_effect", n.trim_start_matches("minecraft:")).map(|n| n as u8);
        }
    };
    match d {
        Data::Items(i) => match &mut i.work {
            Work::Oven(o) => {
                put("lit_time_remaining", &mut o.lit);
                put("lit_total_time", &mut o.lit_total);
                put("cooking_time_spent", &mut o.cook);
                put("cooking_total_time", &mut o.cook_total);
                o.lit_total = o.lit_total.max(o.lit);
            }
            Work::Brew(b) => {
                put("BrewTime", &mut b.left);
                put("Fuel", &mut b.fuel);
                b.total = b.total.max(b.left);
                b.fuel_total = b.fuel_total.max(b.fuel);
            }
            _ => {}
        },
        Data::Spawner(s) => {
            for (k, to) in [
                ("Delay", &mut s.delay), ("MinSpawnDelay", &mut s.min), ("MaxSpawnDelay", &mut s.max), ("SpawnCount", &mut s.count),
                ("MaxNearbyEntities", &mut s.most), ("RequiredPlayerRange", &mut s.near), ("SpawnRange", &mut s.range),
            ] {
                put(k, to);
            }
        }
        Data::Beacon(b) => {
            effect("primary_effect", &mut b.primary);
            effect("secondary_effect", &mut b.secondary);
            if let Some(n) = c.float("Paper.Range") {
                b.far = Some(n).filter(|n| *n >= 0.0);
            }
        }
        Data::Hive(h) => {
            if let Some(n) = int("Bukkit.MaxEntities") {
                h.most = Some(n.max(0) as usize);
            }
            if let Some(Nbt::IntArray(p)) = c.get("flower_pos")
                && let [x, y, z] = p[..]
            {
                h.flower = Some(crate::pos::BlockPos::new(x, y, z));
            }
        }
        Data::Brushed(b) => {
            if let Some(i) = c.compound("item") {
                b.item = Stack::read_nbt(i);
            }
        }
        _ => {}
    }
}
