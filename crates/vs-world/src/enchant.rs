//! Which enchantments items can get, and what they cost.

use crate::item::{Stack, Value};
use serde_json::Value as Json;
use std::path::Path;
use std::sync::OnceLock;
use vs_data::ids::{component, item};
use vs_data::{DataError, data};
use vs_math::random::{LegacyRandom, RandomSource};

#[derive(Debug, Default)]
pub struct Enchantment {
    pub weight: i32,
    pub most: i32,
    pub anvil_cost: i32,
    min: (i32, i32),
    max: (i32, i32),
    /// Items that accept it at all, and those that get it from an enchanting table.
    supported: Vec<bool>,
    primary: Vec<bool>,
    excludes: Vec<u16>,
    pub curse: bool,
}

static ALL: OnceLock<Vec<Enchantment>> = OnceLock::new();
static TABLE: OnceLock<Vec<u16>> = OnceLock::new();
static MOBS: OnceLock<Vec<u16>> = OnceLock::new();

/// What the gear of new mobs may have.
pub fn for_mobs() -> &'static [u16] {
    MOBS.get().map_or(&[], Vec::as_slice)
}

pub fn get(id: u16) -> Option<&'static Enchantment> {
    ALL.get()?.get(id as usize)
}

pub fn load(root: &Path) -> Result<(), DataError> {
    let base = root.join("datagen/generated/data");
    let names = data().entries("enchantment");
    let curses = data().tagged("enchantment", "curse");
    let ids = |registry: &str, j: &Json| -> Vec<u16> {
        let one = |s: &str| match s.strip_prefix('#') {
            Some(t) => data().tagged(registry, t.trim_start_matches("minecraft:")),
            None if registry == "item" => data().item_id(s).into_iter().collect(),
            None => data().entry(registry, s.trim_start_matches("minecraft:")).into_iter().collect(),
        };
        match j {
            Json::String(s) => one(s),
            Json::Array(a) => a.iter().filter_map(Json::as_str).flat_map(one).collect(),
            _ => Vec::new(),
        }
    };
    let (mut all, mut own) = (Vec::new(), Vec::new());
    for (id, n) in names.iter().enumerate() {
        let (space, n) = n.split_once(':').unwrap_or(("minecraft", n));
        let path = base.join(space).join("enchantment").join(format!("{n}.json"));
        let text = vs_data::files::read(&path).map_err(|e| DataError::Io(path.display().to_string(), e))?;
        let j: Json = serde_json::from_slice(&text).map_err(|e| DataError::Json(path.display().to_string(), e))?;
        let int = |j: &Json| j.as_i64().unwrap_or(0) as i32;
        let cost = |k: &str| (int(&j[k]["base"]), int(&j[k]["per_level_above_first"]));
        let items = |k: &str| {
            let mut set = vec![false; data().items.len()];
            ids("item", &j[k]).into_iter().for_each(|i| set[i as usize] = true);
            set
        };
        let supported = items("supported_items");
        own.push((space != "minecraft").then(|| j.clone()));
        all.push(Enchantment {
            weight: int(&j["weight"]),
            most: int(&j["max_level"]),
            anvil_cost: int(&j["anvil_cost"]),
            min: cost("min_cost"),
            max: cost("max_cost"),
            primary: if j["primary_items"].is_null() { supported.clone() } else { items("primary_items") },
            supported,
            excludes: ids("enchantment", &j["exclusive_set"]),
            curse: curses.contains(&(id as u16)),
        });
    }
    let _ = ALL.set(all);
    crate::charms::load(own);
    let _ = TABLE.set(data().tagged("enchantment", "in_enchanting_table"));
    let _ = MOBS.set(data().tagged("enchantment", "on_mob_spawn_equipment"));
    Ok(())
}

pub fn fits(id: u16, s: &Stack) -> bool {
    get(id).is_some_and(|e| e.supported[s.item as usize])
}

pub fn compatible(a: u16, b: u16) -> bool {
    let bars = |a: u16, b: u16| get(a).is_some_and(|e| e.excludes.contains(&b));
    a != b && !bars(a, b) && !bars(b, a)
}

fn component_of(s: &Stack) -> u8 {
    if s.is(item::ENCHANTED_BOOK) { component::STORED_ENCHANTMENTS } else { component::ENCHANTMENTS }
}

/// Enchantments on an item or stored in a book.
pub fn on(s: &Stack) -> &[(u16, i32)] {
    match s.get(component_of(s)) {
        Some(Value::Levels(l)) => l,
        _ => &[],
    }
}

pub fn put(s: &mut Stack, list: Vec<(u16, i32)>) {
    let c = component_of(s);
    if list.is_empty() { s.unset(c) } else { s.set(c, Value::Levels(list)) }
}

pub fn repair_cost(s: &Stack) -> i32 {
    match s.get(component::REPAIR_COST) {
        Some(Value::Int(i)) => *i,
        _ => 0,
    }
}

pub fn set_repair_cost(s: &mut Stack, n: i32) {
    if n == 0 { s.unset(component::REPAIR_COST) } else { s.set(component::REPAIR_COST, Value::Int(n)) }
}

pub fn dearer(cost: i32) -> i32 {
    cost.saturating_mul(2).saturating_add(1)
}

fn enchantability(s: &Stack) -> i32 {
    s.info().components["minecraft:enchantable"]["value"].as_i64().unwrap_or(0) as i32
}

pub fn enchantable(s: &Stack) -> bool {
    !s.is_empty() && enchantability(s) > 0 && on(s).is_empty()
}

/// Levels one of the three offers of an enchanting table asks for.
pub fn table_cost(r: &mut LegacyRandom, slot: i32, shelves: i32, s: &Stack) -> i32 {
    if enchantability(s) <= 0 {
        return 0;
    }
    let shelves = shelves.min(15);
    let n = r.next_int_bounded(8) + 1 + (shelves >> 1) + r.next_int_bounded(shelves + 1);
    match slot {
        0 => (n / 3).max(1),
        1 => n * 2 / 3 + 1,
        _ => n.max(shelves * 2),
    }
}

/// `EnchantmentMenu.getEnchantmentList`.
pub fn table_offer(seed: i32, slot: i32, s: &Stack, cost: i32) -> (Vec<(u16, i32)>, LegacyRandom) {
    let mut r = LegacyRandom::new((seed + slot) as i64);
    let mut list = select(&mut r, s, cost, TABLE.get().map_or(&[], |t| t));
    if s.is(item::BOOK) && list.len() > 1 {
        let i = r.next_int_bounded(list.len() as i32) as usize;
        list.remove(i);
    }
    (list, r)
}

/// `EnchantmentHelper.selectEnchantment`.
pub fn select(r: &mut impl RandomSource, s: &Stack, cost: i32, from: &[u16]) -> Vec<(u16, i32)> {
    let mut out: Vec<(u16, i32)> = Vec::new();
    let value = enchantability(s);
    if value <= 0 {
        return out;
    }
    let cost = cost + 1 + r.next_int_bounded(value / 4 + 1) + r.next_int_bounded(value / 4 + 1);
    let f = (r.next_float() + r.next_float() - 1.0) * 0.15;
    let mut cost = ((cost as f32 + cost as f32 * f + 0.5).floor() as i32).max(1);
    let book = s.is(item::BOOK);
    let at = |c: (i32, i32), level: i32| c.0 + c.1 * (level - 1);
    let mut open: Vec<(u16, i32)> = from
        .iter()
        .filter_map(|id| {
            let e = get(*id)?;
            if !book && !e.primary[s.item as usize] {
                return None;
            }
            let level = (1..=e.most).rev().find(|l| (at(e.min, *l)..=at(e.max, *l)).contains(&cost))?;
            Some((*id, level))
        })
        .collect();
    if let Some(e) = weighted(r, &open) {
        out.push(e);
    }
    while r.next_int_bounded(50) <= cost {
        if let Some(last) = out.last() {
            open.retain(|e| compatible(last.0, e.0));
        }
        let Some(e) = weighted(r, &open) else { break };
        out.push(e);
        cost /= 2;
    }
    out
}

fn weighted(r: &mut impl RandomSource, all: &[(u16, i32)]) -> Option<(u16, i32)> {
    let weight = |e: &(u16, i32)| get(e.0).map_or(0, |e| e.weight);
    let total: i32 = all.iter().map(weight).sum();
    if total == 0 {
        return None;
    }
    let mut n = r.next_int_bounded(total);
    all.iter().copied().find(|e| {
        n -= weight(e);
        n < 0
    })
}

/// Whether an item can be repaired in an anvil with a certain material.
pub fn repairs(s: &Stack, with: &Stack) -> bool {
    let list = &s.info().components["minecraft:repairable"]["items"];
    let one = |n: &str| match n.strip_prefix('#') {
        Some(t) => data().tagged("item", t.trim_start_matches("minecraft:")).contains(&with.item),
        None => data().item_id(n) == Some(with.item),
    };
    match list {
        Json::String(n) => one(n),
        Json::Array(a) => a.iter().filter_map(Json::as_str).any(one),
        _ => false,
    }
}

/// What a grindstone makes of two items.
pub fn ground(a: &Stack, b: &Stack) -> Stack {
    let mut out = match (a.is_empty(), b.is_empty()) {
        (true, true) => return Stack::EMPTY,
        _ if a.count > 1 || b.count > 1 => return Stack::EMPTY,
        (false, false) => {
            if a.item != b.item {
                return Stack::EMPTY;
            }
            let max = a.max_damage();
            if max == 0 {
                if a.max_stack() < 2 || a != b {
                    return Stack::EMPTY;
                }
                a.with_count(2)
            } else {
                let left = (max - a.damage()) + (max - b.damage()) + max * 5 / 100;
                let mut s = a.clone();
                s.set_damage((max - left).max(0));
                s
            }
        }
        (one, _) => {
            let s = if one { b } else { a };
            if on(s).is_empty() {
                return Stack::EMPTY;
            }
            s.clone()
        }
    };
    let mut curses: Vec<(u16, i32)> = Vec::new();
    for e in on(a).iter().chain(on(b)).filter(|e| get(e.0).is_some_and(|e| e.curse)) {
        if !curses.iter().any(|c| c.0 == e.0) {
            curses.push(*e);
        }
    }
    let cost = curses.iter().fold(0, |c, _| dearer(c));
    if out.is(item::ENCHANTED_BOOK) && curses.is_empty() {
        put(&mut out, Vec::new());
        out = out.turned_into(item::BOOK);
    } else {
        put(&mut out, curses);
    }
    set_repair_cost(&mut out, cost);
    out
}

/// Experience a grindstone gives back at most for the enchantments of one item.
pub fn worth(s: &Stack) -> i32 {
    on(s).iter().filter_map(|(id, l)| get(*id).filter(|e| !e.curse).map(|e| e.min.0 + e.min.1 * (l - 1))).sum()
}
