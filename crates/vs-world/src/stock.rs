//! Crafting with what lies in the chests around, on the player's own land.
//!
//! The client only names a recipe and how often. What is taken is worked out here, on copies, and either everything
//! happens in one step or nothing does.

use crate::blocks::container::Holder;
use crate::entity::Entity;
use crate::item::Stack;
use crate::pos::{BlockPos, PosExt};
use crate::recipe::{self, Plan};
use crate::world::World;
use rustc_hash::{FxHashMap, FxHashSet};
use vs_data::ids::Kind;

/// How often a recipe can be made at once.
pub const MOST: i32 = 2304;

/// How much of one kind of item a recipe takes, and from where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub item: u16,
    pub own: i32,
    pub chests: i32,
    /// From how many chests.
    pub places: i32,
    /// What stays in the chests.
    pub stays: i32,
}

#[derive(Debug, Default)]
pub struct Bill {
    pub parts: Vec<Part>,
    /// How often the recipe could be made with everything there is.
    pub most: i32,
    /// What stands in the way.
    pub why: Option<String>,
}

/// One chest, or a pair of them.
struct Shelf {
    holder: Holder,
    slots: Vec<Stack>,
}

/// Chests that take part: on the player's own land, near enough, opened before, neither shops nor kept out.
fn shelves(w: &World, e: &Entity) -> Vec<Shelf> {
    let (set, d) = (&w.env.set, w.env.dimension);
    if !set.craft_chests || w.land.off {
        return Vec::new();
    }
    let (r, at) = (set.craft_reach, e.block());
    let (low, high) = (BlockPos::new(at.x - r, at.y, at.z - r).chunk(), BlockPos::new(at.x + r, at.y, at.z + r).chunk());
    let mut found: Vec<(i64, BlockPos)> = Vec::new();
    for c in (low.x..=high.x).flat_map(|x| (low.z..=high.z).map(move |z| crate::pos::ChunkPos::new(x, z))) {
        let Some(chunk) = w.chunks.get(&c).filter(|_| w.land.at((d, c)).is_some_and(|l| l.owner == e.uuid)) else { continue };
        for (k, b) in &chunk.entities {
            let good = matches!(b.state.kind(), Kind::ChestBlock | Kind::TrappedChestBlock | Kind::CopperChestBlock | Kind::WeatheringCopperChestBlock | Kind::BarrelBlock | Kind::ShulkerBoxBlock);
            let p = chunk.unkey(*k);
            let far = [(p.x - at.x).abs(), (p.y - at.y).abs(), (p.z - at.z).abs()];
            if good && far.iter().all(|f| *f <= r) {
                found.push((far.iter().map(|f| (*f as i64).pow(2)).sum(), p));
            }
        }
    }
    // The nearest first, and always in the same order.
    found.sort_unstable_by_key(|(f, p)| (*f, p.x, p.y, p.z));
    let mut seen = FxHashSet::default();
    let mut out = Vec::new();
    for (_, p) in found {
        let Some(h) = w.holder_at(p, false) else { continue };
        let blocks = parts_of(h);
        if !seen.insert(p) || blocks.iter().any(|b| *b != p && !seen.insert(*b)) {
            continue;
        }
        let open = |b: &BlockPos| w.block_data(*b).and_then(|d| d.items()).is_some_and(|i| i.loot.is_none() && i.shop.is_none() && !i.kept);
        if blocks.is_empty() || !blocks.iter().all(open) {
            continue;
        }
        let slots = (0..w.holder_size(h)).map(|i| w.holder_slot(h, i).clone()).collect();
        out.push(Shelf { holder: h, slots });
    }
    out
}

pub fn parts_of(h: Holder) -> Vec<BlockPos> {
    match h {
        Holder::Block(a) => vec![a],
        Holder::Pair(a, b) => vec![a, b],
        _ => Vec::new(),
    }
}

/// Which items to use, in total. If there is not enough: how much is missing of what.
fn choose(plan: &Plan, times: i32, own: &FxHashMap<u16, i32>, all: &FxHashMap<u16, i32>) -> Result<Vec<(u16, i32)>, (i32, u16)> {
    let mut left = all.clone();
    let mut used: Vec<(u16, i32)> = Vec::new();
    for (choice, n) in &plan.needs {
        let mut need = n * times;
        // What the player carries goes first, and of the rest what there is most of.
        let mut by: Vec<u16> = choice.iter().copied().filter(|i| left.get(i).is_some_and(|n| *n > 0)).collect();
        let taken = |used: &[(u16, i32)], i: u16| used.iter().find(|u| u.0 == i).map_or(0, |u| u.1);
        for i in by.iter().filter(|i| own.contains_key(i)) {
            let k = (own[i] - taken(&used, *i)).min(need).max(0);
            if k > 0 {
                take(&mut used, &mut left, *i, k);
                need -= k;
            }
        }
        by.sort_by_key(|i| (-left[i], *i));
        for i in by {
            let k = left[&i].min(need);
            if k > 0 {
                take(&mut used, &mut left, i, k);
                need -= k;
            }
        }
        if need > 0 {
            return Err((need, choice.first().copied().unwrap_or(0)));
        }
    }
    Ok(used)
}

fn take(used: &mut Vec<(u16, i32)>, left: &mut FxHashMap<u16, i32>, i: u16, n: i32) {
    *left.entry(i).or_default() -= n;
    match used.iter_mut().find(|u| u.0 == i) {
        Some(u) => u.1 += n,
        None => used.push((i, n)),
    }
}

fn count<'a>(l: impl Iterator<Item = &'a Stack>) -> FxHashMap<u16, i32> {
    let mut m = FxHashMap::default();
    l.filter(|s| crate::book::usable(s) && s.count > 0).for_each(|s| *m.entry(s.item).or_default() += s.count);
    m
}

/// Takes plain items out of slots. Returns how many are still missing.
fn draw(slots: &mut [Stack], item: u16, mut n: i32) -> i32 {
    for s in slots.iter_mut().filter(|s| s.item == item && crate::book::usable(s)) {
        n -= s.split(n).count;
        if n <= 0 {
            break;
        }
    }
    n.max(0)
}

/// Works out what a recipe costs, and makes it if `really`.
pub fn craft(e: &mut Entity, w: &mut World, name: &str, times: i32, really: bool) -> Bill {
    let Some(plan) = recipe::plan(name) else { return Bill { why: Some("This cannot be made here".into()), ..Bill::default() } };
    let times = times.clamp(1, MOST);
    let mut shelves = shelves(w, e);
    let p = e.p();
    let at_table = p.menu.as_ref().is_some_and(|m| m.kind == vs_data::ids::menu::CRAFTING);
    // The hotbar and the bag, but not what is worn.
    let own = count(p.inv.slots[..36].iter());
    let mut all = count(shelves.iter().flat_map(|s| &s.slots));
    let stored = all.clone();
    own.iter().for_each(|(i, n)| *all.entry(*i).or_default() += n);
    let (mut low, mut high) = (0, MOST);
    while low < high {
        let mid = (low + high + 1) / 2;
        if choose(plan, mid, &own, &all).is_ok() { low = mid } else { high = mid - 1 }
    }
    let mut bill = Bill { most: low, ..Bill::default() };
    let used = match choose(plan, times, &own, &all) {
        Ok(l) => l,
        Err((n, i)) => {
            let several = plan.needs.iter().any(|(c, _)| c.first() == Some(&i) && c.len() > 1);
            bill.why = Some(format!("Still missing: {}{}", crate::shops::named(&Stack::new(i, 1).with_count(n)), if several { ", or similar" } else { "" }));
            return bill;
        }
    };
    // On copies first.
    let mut bag = p.inv.clone();
    let mut touched = vec![false; shelves.len()];
    for (item, n) in &used {
        let mine = own.get(item).copied().unwrap_or(0).min(*n);
        let mut need = n - mine;
        draw(&mut bag.slots[..36], *item, mine);
        let mut places = 0;
        for (s, t) in shelves.iter_mut().zip(&mut touched) {
            if need <= 0 {
                break;
            }
            let left = draw(&mut s.slots, *item, need);
            if left < need {
                (places, *t) = (places + 1, true);
            }
            need = left;
        }
        if need > 0 {
            bill.why = Some("The chests have changed".into());
            return bill;
        }
        let from = n - mine;
        bill.parts.push(Part { item: *item, own: mine, chests: from, places, stays: stored.get(item).copied().unwrap_or(0) - from });
    }
    // Buckets and bottles come back.
    let mut made = vec![plan.result.with_count(plan.result.count * times)];
    made.extend(used.iter().map(|(i, n)| recipe::remainder(*i).with_count(*n)).filter(|s| !s.is_empty()));
    let mut fits = true;
    for s in &made {
        let mut rest = s.clone();
        while !rest.is_empty() {
            let mut one = rest.split(rest.max_stack());
            bag.add(&mut one, false);
            if !one.is_empty() {
                fits = false;
                break;
            }
        }
    }
    bill.why = if plan.large && !at_table {
        Some("Open a crafting table first")
    } else if w.env.rules.limited_crafting && !crate::book::knows_making(&p.book, name) {
        Some("You do not know this recipe yet")
    } else if !fits {
        Some("Your inventory is too full")
    } else {
        None
    }
    .map(str::to_owned);
    if !really || bill.why.is_some() || p.mode == crate::player::Mode::Spectator {
        return bill;
    }
    p.inv.slots = bag.slots;
    for (s, _) in shelves.into_iter().zip(touched).filter(|(_, t)| *t) {
        for (i, new) in s.slots.into_iter().enumerate() {
            if *w.holder_slot(s.holder, i) != new {
                w.set_holder_slot(s.holder, i, new);
            }
        }
        w.holder_changed(s.holder);
    }
    let parts: Vec<u16> = used.iter().map(|u| u.0).collect();
    w.feat(e.id, crate::advance::Feat::Crafted(plan.result.info().name.clone(), parts));
    crate::book::teach_making(e, w, name);
    bill
}

/// Whether the chest that is open takes part in crafting, and changes that. None if it never does.
pub fn keep(e: &mut Entity, w: &mut World, change: bool) -> Option<bool> {
    let p = e.player()?.menu.as_ref()?.at?;
    if !w.env.set.craft_chests || w.land.off || w.land.at((w.env.dimension, p.chunk())).is_none_or(|l| l.owner != e.uuid) {
        return None;
    }
    let blocks = parts_of(w.holder_at(p, false)?);
    let kept = blocks.iter().any(|b| w.block_data(*b).and_then(|d| d.items()).is_some_and(|i| i.kept));
    if !matches!(w.get(p).kind(), Kind::ChestBlock | Kind::TrappedChestBlock | Kind::CopperChestBlock | Kind::WeatheringCopperChestBlock | Kind::BarrelBlock | Kind::ShulkerBoxBlock) {
        return None;
    }
    if !change {
        return Some(!kept);
    }
    for b in blocks {
        if let Some(i) = w.block_entity(b).and_then(|d| d.data.items_mut()) {
            i.kept = !kept;
        }
        w.block_entity_changed(b);
    }
    Some(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vs_data::ids::item;

    #[test]
    fn own_things_go_first() {
        crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
        let chest = recipe::plan("chest").unwrap();
        assert!(chest.large && chest.needs[0].1 == 8);
        let own = FxHashMap::from_iter([(item::OAK_PLANKS, 5)]);
        let all = FxHashMap::from_iter([(item::OAK_PLANKS, 6), (item::BIRCH_PLANKS, 100)]);
        let used = choose(chest, 1, &own, &all).unwrap();
        assert_eq!(used, [(item::OAK_PLANKS, 5), (item::BIRCH_PLANKS, 3)]);
        assert!(choose(chest, 13, &own, &all).is_ok() && choose(chest, 14, &own, &all) == Err((6, item::OAK_PLANKS)));
        // Two ingredients that both accept the same thing never count it twice.
        assert!(!recipe::plan("oak_planks").unwrap().large);
        assert!(recipe::plan("iron_ingot_from_smelting_iron_ore").is_none());
    }
}
