//! Less clicking: whole trees and veins while a key is held, and ripe crops that are harvested and planted again.

use crate::dig;
use crate::entity::Entity;
use crate::entity::living::Gear;
use crate::item::Stack;
use crate::loot::Case;
use crate::pos::BlockPos;
use crate::world::World;
use rustc_hash::FxHashSet;
use std::collections::VecDeque;
use vs_data::State;
use vs_data::ids::{BlockTag as T, ItemTag, Prop, block, item};

/// Logs of one tree.
const TREE: usize = 256;

fn around(p: BlockPos) -> impl Iterator<Item = BlockPos> {
    (0..27).filter(|i| *i != 13).map(move |i| BlockPos::new(p.x + i % 3 - 1, p.y + i / 9 - 1, p.z + i / 3 % 3 - 1))
}

/// The name of an ore, the same for all kinds of stone around it.
fn ore(s: State) -> Option<&'static str> {
    let n = s.block_info().name.as_str();
    let n = n.strip_prefix("deepslate_").unwrap_or(n);
    (n.ends_with("_ore") || n == "ancient_debris").then_some(n)
}

/// Whether something grew here by itself: leaves that nobody has placed, or what grows on huge fungi.
fn grown(s: State) -> bool {
    s.get(Prop::Persistent) == Some(0) && s.tag(T::Leaves) || s.tag(T::WartBlocks) || s.is(block::SHROOMLIGHT)
}

/// Everything connected to `p` that fits, the nearest first.
fn connected(w: &World, p: BlockPos, most: usize, fits: impl Fn(BlockPos, State) -> bool, mut other: impl FnMut(State)) -> Vec<BlockPos> {
    let mut seen: FxHashSet<BlockPos> = FxHashSet::from_iter([p]);
    let mut todo = VecDeque::from([p]);
    let mut out = Vec::new();
    while let Some(q) = todo.pop_front() {
        for n in around(q) {
            if !w.inside(n.y) || !w.loaded(n) {
                continue;
            }
            let t = w.get(n);
            if fits(n, t) {
                if seen.insert(n) {
                    out.push(n);
                    todo.push_back(n);
                    if out.len() >= most {
                        return out;
                    }
                }
            } else {
                other(t);
            }
        }
    }
    out
}

/// What follows when somebody breaks `s` at `p` with the tool in their hand: the rest of the tree or vein.
fn plan(e: &Entity, w: &World, p: BlockPos, s: State) -> Vec<BlockPos> {
    if e.creative() || e.is_dead() {
        return Vec::new();
    }
    let tool = e.gear(Gear::Hand).clone();
    if tool.is_empty() || tool.info().tool_damage <= 0 {
        return Vec::new();
    }
    let set = &w.env.set;
    if set.felling && s.tag(T::Logs) && tool.tag(ItemTag::Axes) {
        let mut natural = false;
        // Only upwards and to the sides, and not into the next house.
        let l = connected(w, p, TREE, |q, t| t.block() == s.block() && q.y >= p.y && (q.x - p.x).abs().max((q.z - p.z).abs()) <= 8, |t| natural |= grown(t));
        if natural { l } else { Vec::new() }
    } else if let Some(name) = ore(s).filter(|_| set.veins && tool.info().correct_for_drops(s.block())) {
        connected(w, p, (set.vein_limit - 1).max(0) as usize, |_, t| ore(t) == Some(name), |_| {})
    } else {
        Vec::new()
    }
}

/// Shows beforehand what breaking the block at `p` would take with it, that block first. Nothing if it is just one.
pub fn preview(e: &Entity, w: &World, p: BlockPos) -> Vec<BlockPos> {
    if !w.loaded(p) || !e.reaches(p, 1.0) || w.protected(p, e.uuid) {
        return Vec::new();
    }
    let mut l = plan(e, w, p, w.get(p));
    let tool = e.gear(Gear::Hand);
    if tool.max_damage() > 0 && tool.enchantment(Some(crate::entity::living::ENCHANTS.unbreaking)) == 0 {
        // The tool stops before it breaks. The first block wears it down as well.
        l.truncate(((tool.max_damage() - tool.damage() - 1) / tool.info().tool_damage - 1).max(0) as usize);
    }
    if let Some(n) = l.iter().position(|q| w.protected(*q, e.uuid)) {
        l.truncate(n);
    }
    if !l.is_empty() {
        l.insert(0, p);
    }
    l
}

/// Somebody has just broken `s` at `p` while holding the key: the rest of the tree or vein follows.
pub fn rest(e: &mut Entity, w: &mut World, p: BlockPos, s: State) {
    if !e.p().eager {
        return;
    }
    let tool = e.gear(Gear::Hand).clone();
    for q in plan(e, w, p, s) {
        // The tool is not broken for this.
        let held = e.gear(Gear::Hand);
        if !held.is(tool.item) || held.max_damage() - held.damage() <= 1 || w.protected(q, e.uuid) {
            break;
        }
        dig::destroy(e, w, q);
    }
}

/// What a crop is planted with, if it is ripe.
fn ripe(s: State) -> Option<(u16, State)> {
    let (seed, last) = match s.block() {
        block::WHEAT => (item::WHEAT_SEEDS, 7),
        block::CARROTS => (item::CARROT, 7),
        block::POTATOES => (item::POTATO, 7),
        block::BEETROOTS => (item::BEETROOT_SEEDS, 3),
        block::NETHER_WART => (item::NETHER_WART, 3),
        block::COCOA => (item::COCOA_BEANS, 2),
        _ => return None,
    };
    let young = s.with(Prop::Age, 0);
    let age = s.val(Prop::Age) as i32 - young.val(Prop::Age) as i32;
    (age >= last).then_some((seed, young))
}

/// A click on a ripe crop harvests it and plants it again with one of its own seeds.
pub fn harvest(e: &mut Entity, w: &mut World, p: BlockPos) -> bool {
    let s = w.get(p);
    let Some((seed, young)) = ripe(s) else { return false };
    if !w.env.set.harvest || e.flags.sneaking || !e.p().mode.may_build() {
        return false;
    }
    let tool = e.gear(Gear::Hand).clone();
    let who = e.describe(w);
    let mut loot = w.block_loot(&Case { state: s, pos: p, tool: Some(&tool), this: Some(who), ..Case::default() });
    if let Some(l) = loot.iter_mut().find(|l| l.is(seed)) {
        l.shrink(1);
    }
    w.level_event(None, 2001, p, s.0 as i32);
    w.set_all(p, young);
    loot.into_iter().filter(|l| !l.is_empty()).for_each(|l: Stack| w.pop_item(p, l));
    e.tire(w, 0.005, "BLOCK_MINED");
    e.p().tally.mined += 1;
    // The client goes on with what is in either hand, which was not meant.
    e.p().calm = w.env.game_time + 4;
    true
}
