//! Bundles: up to one stack's worth of mixed items in one.

use crate::entity::Entity;
use crate::item::{Stack, Value};
use crate::world::World;
use vs_data::ids::{ItemKind, ItemTag, component, sound};
use vs_math::random::RandomSource;

/// Weights are counted in 64ths, the finest that any item has.
const FULL: i32 = 64;

pub fn is_bundle(s: &Stack) -> bool {
    !s.is_empty() && s.info().kind == ItemKind::BundleItem
}

pub fn items(s: &Stack) -> &[Stack] {
    match s.get(component::BUNDLE_CONTENTS) {
        Some(Value::Items(l)) => l,
        _ => &[],
    }
}

pub fn fill(s: &mut Stack, l: Vec<Stack>) {
    if l.is_empty() { s.unset(component::BUNDLE_CONTENTS) } else { s.set(component::BUNDLE_CONTENTS, Value::Items(l)) }
}

/// `canFitInsideContainerItems`.
pub fn fits(s: &Stack) -> bool {
    !s.is_empty() && !s.tag(ItemTag::ShulkerBoxes)
}

/// What a single one weighs.
fn weight(s: &Stack) -> i32 {
    if is_bundle(s) {
        return FULL / 16 + load(items(s));
    }
    // Hives with bees fill a bundle alone. The list of bees starts with its length.
    let bees = matches!(s.get(component::BEES), Some(Value::Raw(b)) if b.first().is_some_and(|n| *n != 0));
    if bees { FULL } else { FULL / s.max_stack().max(1) }
}

fn load(l: &[Stack]) -> i32 {
    l.iter().map(|s| weight(s) * s.count).sum()
}

/// How many of these still fit in.
pub fn room(l: &[Stack], s: &Stack) -> i32 {
    ((FULL - load(l)) / weight(s)).max(0)
}

/// Puts in as many as fit, on top. Returns how many that were.
pub fn insert(l: &mut Vec<Stack>, s: &mut Stack) -> i32 {
    let n = if fits(s) { s.count.min(room(l, s)) } else { 0 };
    if n == 0 {
        return 0;
    }
    let mut new = s.split(n);
    if new.max_stack() > 1
        && let Some(i) = l.iter().position(|o| o.same(&new))
    {
        new.count += l.remove(i).count;
    }
    l.insert(0, new);
    n
}

/// Drops the topmost stack while a player holds the button.
pub fn shake(e: &mut Entity, w: &mut World, off: bool) {
    let mut l = items(e.p().inv.hand(off)).to_vec();
    if l.is_empty() {
        return;
    }
    if !crate::plugins::may_drop(e, w, &l[0]) {
        return;
    }
    let s = l.remove(0);
    fill(e.p().inv.hand_mut(off), l);
    let bundle = e.p().inv.hand(off).item;
    e.count(crate::stats::Stat::used(bundle), 1);
    let mut pitch = || 0.8 + w.rng.next_float() * 0.4;
    let (a, b) = (pitch(), pitch());
    e.sound(w, sound::ITEM_BUNDLE_REMOVE_ONE, 0.8, a);
    e.drop_stack(w, s, false, true);
    w.sound_at(None, e.pos, sound::ITEM_BUNDLE_DROP_CONTENTS, crate::update::Source::Players, 0.8, b);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundles_hold_one_stack() {
        crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
        let named = |n: &str, c: i32| Stack::new(vs_data::data().item_id(n).unwrap(), c);
        let mut l = Vec::new();
        assert_eq!(insert(&mut l, &mut named("stone", 40)), 40);
        assert_eq!(insert(&mut l, &mut named("ender_pearl", 16)), 6);
        assert_eq!(insert(&mut l, &mut named("dirt", 1)), 0);
        l.clear();
        assert_eq!(insert(&mut l, &mut named("diamond_sword", 1)), 1);
        assert_eq!(insert(&mut l, &mut named("stone", 1)), 0);
        l.clear();
        assert_eq!(insert(&mut l, &mut named("shulker_box", 1)), 0);
        let mut b = named("bundle", 1);
        fill(&mut b, vec![named("stone", 60)]);
        assert_eq!(insert(&mut l, &mut b), 1);
        assert_eq!(insert(&mut l, &mut named("dirt", 1)), 0);
        // Saved and read again, a bundle in a bundle stays the same.
        let mut outer = named("bundle", 1);
        fill(&mut outer, l);
        assert_eq!(Stack::read_nbt(&outer.nbt()), outer);
    }
}
