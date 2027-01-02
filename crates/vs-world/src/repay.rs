//! Undoing without doubling anything: what is put back has to come from somewhere.
//!
//! Every broken block and every emptied chest left goods behind. Before they are put back, the same goods are
//! taken from where the undone work itself disappears, from the ground, from whoever did it, and from the chests
//! they have put things into since. What cannot be found is left out.

use crate::entity::Body;
use crate::game::Game;
use crate::item::{Stack, Value};
use crate::geo::V3;
use crate::pos::{BlockPos, PosExt};
use crate::world::World;
use rustc_hash::{FxHashMap, FxHashSet};
use vs_data::Dimension;
use vs_data::ids::component;
use vs_net::nbt::Compound;

const MAIN: usize = 36;
const ENDER: usize = 27;

/// Who or what had the goods.
#[derive(Clone, Copy, Debug)]
pub enum From {
    Ground(i32, V3),
    Online(i32, u128),
    Offline(u128),
    Stash(Dimension, BlockPos),
}

#[derive(Clone, Debug)]
pub struct Source {
    pub from: From,
    pub name: String,
    pub slots: Vec<Stack>,
    /// Of a chest: how much of what may be taken.
    pub allowed: Option<Vec<Stack>>,
    pub took: Vec<Stack>,
}

/// A block or container that is put back.
#[derive(Clone, Debug)]
pub struct Spot {
    pub at: BlockPos,
    /// Whether the block itself comes back, not only what is in it.
    pub block: bool,
    /// Parts of one thing, such as a door, come back together.
    pub joined: Option<BlockPos>,
    /// What lies in it now, what lay in it when it was broken, and what will.
    pub before: Vec<Stack>,
    pub base: Vec<Stack>,
    pub after: Vec<Stack>,
    /// What the block gave when it was broken, and what fell out of it.
    pub drops: Vec<Stack>,
    pub spilled: Vec<Stack>,
    /// What somebody had put there instead, which disappears.
    pub token: Stack,
}

pub struct Outcome {
    pub spots: Vec<Spot>,
    pub sources: Vec<Source>,
    /// Things that somebody had put into containers and that are left over.
    pub over: Vec<(BlockPos, Stack)>,
    pub missing: Vec<Stack>,
    /// Blocks that stay away.
    pub away: usize,
}

/// The same, or the same tool more or less worn.
fn alike(a: &Stack, b: &Stack) -> bool {
    if a.same(b) {
        return true;
    }
    if a.is_empty() || b.is_empty() || a.item != b.item || a.info().max_damage == 0 {
        return false;
    }
    let bare = |s: &Stack| {
        let mut s = s.with_count(1);
        s.set_damage(0);
        s
    };
    bare(a).same(&bare(b))
}

fn add(sum: &mut Vec<Stack>, s: &Stack) {
    if s.is_empty() {
        return;
    }
    match sum.iter_mut().find(|t| t.same(s)) {
        Some(t) => t.count += s.count,
        None => sum.push(s.clone()),
    }
}

fn total(l: &[Stack]) -> Vec<Stack> {
    let mut sum = Vec::new();
    l.iter().for_each(|s| add(&mut sum, s));
    sum
}

/// What `a` has more than `b`.
pub fn more(a: &[Stack], b: &[Stack]) -> Vec<Stack> {
    let b = total(b);
    total(a).into_iter().map(|s| { let n = b.iter().find(|t| t.same(&s)).map_or(0, |t| t.count); s.with_count(s.count - n) }).filter(|s| !s.is_empty()).collect()
}

/// What both have.
fn both(a: &[Stack], b: &[Stack]) -> Vec<Stack> {
    let b = total(b);
    total(a).into_iter().map(|s| { let n = b.iter().find(|t| t.same(&s)).map_or(0, |t| t.count); s.with_count(s.count.min(n)) }).filter(|s| !s.is_empty()).collect()
}

/// Takes up to `n` things like `want`, also out of shulker boxes and bundles.
fn take(slots: &mut [Stack], want: &Stack, n: &mut i32, out: &mut Vec<Stack>) {
    for s in slots {
        if *n <= 0 {
            return;
        }
        if alike(s, want) {
            let part = s.split(*n);
            *n -= part.count;
            add(out, &part);
            continue;
        }
        if s.count != 1 {
            continue;
        }
        for id in [component::CONTAINER, component::BUNDLE_CONTENTS] {
            let Some(Value::Items(l)) = s.get(id) else { continue };
            let mut l = l.clone();
            let had = *n;
            take(&mut l, want, n, out);
            if *n == had {
                continue;
            }
            if id == component::BUNDLE_CONTENTS {
                l.retain(|s| !s.is_empty());
            }
            if l.iter().all(Stack::is_empty) { s.unset(id) } else { s.set(id, Value::Items(l)) }
        }
    }
}

/// Finds `want`. Returns how many are missing.
fn find(want: &Stack, credits: &mut [(BlockPos, Stack, bool)], sources: &mut [Source]) -> i32 {
    let mut n = want.count;
    for (_, s, _) in credits.iter_mut() {
        take(std::slice::from_mut(s), want, &mut n, &mut Vec::new());
    }
    for s in sources {
        if n <= 0 {
            break;
        }
        let may = s.allowed.as_ref().map_or(n, |l| l.iter().filter(|a| alike(a, want)).map(|a| a.count).sum());
        let mut part = n.min(may);
        let asked = part;
        take(&mut s.slots, want, &mut part, &mut s.took);
        let mut used = asked - part;
        n -= used;
        for a in s.allowed.iter_mut().flatten().filter(|a| alike(a, want)) {
            used -= a.split(used).count;
        }
    }
    n.max(0)
}

/// Works out what comes back and who pays for it. With `all`, what is missing comes back anyway.
pub fn reckon(spots: &[Spot], sources: &[Source], all: bool) -> Outcome {
    let mut away: FxHashSet<BlockPos> = FxHashSet::default();
    let mut missing: Vec<Stack> = Vec::new();
    loop {
        let mut spots: Vec<Spot> = spots.iter().filter(|s| !away.contains(&s.at)).cloned().collect();
        let mut sources = sources.to_vec();
        let mut credits = Vec::new();
        for s in &spots {
            credits.push((s.at, s.token.clone(), false));
            let gone = if s.block { let mut l = total(&s.before); more(&s.base, &s.after).iter().for_each(|g| add(&mut l, g)); l } else { more(&s.before, &s.after) };
            credits.extend(gone.into_iter().map(|g| (s.at, g, true)));
        }
        let known: FxHashSet<BlockPos> = spots.iter().map(|s| s.at).collect();
        let mut lost = Vec::new();
        // First everybody uses what stands in their own place, then they look elsewhere.
        let mut own: FxHashMap<BlockPos, Vec<Stack>> = FxHashMap::default();
        credits.iter_mut().for_each(|c: &mut (BlockPos, Stack, bool)| own.entry(c.0).or_default().push(c.1.take()));
        let mut wants = Vec::new();
        for s in spots.iter().filter(|s| s.block) {
            let here = own.get_mut(&s.at).map_or(&mut [][..], |l| &mut l[..]);
            let left = |d: &Stack| { let mut n = d.count; take(here, d, &mut n, &mut Vec::new()); d.with_count(n) };
            wants.push((s, s.drops.iter().map(left).collect::<Vec<_>>()));
        }
        // The rest is there for all.
        own.values_mut().for_each(|l| l.reverse());
        for c in &mut credits {
            c.1 = own.get_mut(&c.0).and_then(Vec::pop).unwrap_or(Stack::EMPTY);
        }
        // There may be thousands of blocks, but only a few kinds of them.
        let mut kinds = Vec::new();
        credits.iter().filter(|c| !c.2).for_each(|c| add(&mut kinds, &c.1));
        credits.retain(|c| c.2 && !c.1.is_empty());
        credits.extend(kinds.into_iter().map(|k| (BlockPos::default(), k, false)));
        for (s, wants) in wants {
            let mut whole = true;
            for d in wants.iter().filter(|d| !d.is_empty()) {
                let n = find(d, &mut credits, &mut sources);
                if n > 0 {
                    add(&mut missing, &d.with_count(n));
                    whole = false;
                }
            }
            if !whole {
                lost.push(s.at);
                lost.extend(s.joined.filter(|j| known.contains(j)));
            }
        }
        if !all && !lost.is_empty() {
            // Without them, what others get may change.
            away.extend(lost);
            continue;
        }
        for s in &mut spots {
            let needs = if s.block { let mut l = both(&s.base, &s.spilled); more(&s.after, &s.base).iter().for_each(|g| add(&mut l, g)); l } else { more(&s.after, &s.before) };
            for want in needs {
                let n = find(&want, &mut credits, &mut sources);
                if n <= 0 {
                    continue;
                }
                add(&mut missing, &want.with_count(n));
                if !all {
                    let mut n = n;
                    for t in s.after.iter_mut().filter(|t| t.same(&want)) {
                        n -= t.split(n).count;
                    }
                }
            }
        }
        let over = credits.into_iter().filter(|c| c.2 && !c.1.is_empty()).map(|c| (c.0, c.1)).collect();
        return Outcome { away: away.len(), spots, sources, over, missing };
    }
}

/// Puts goods into slots. What does not fit is returned.
fn stow(slots: &mut [Stack], s: &Stack) -> Stack {
    let mut s = s.clone();
    for pass in 0..2 {
        for t in slots.iter_mut().filter(|t| t.is_empty() == (pass == 1)) {
            t.absorb(&mut s, i32::MAX);
        }
    }
    s
}

/// The id of a player by name, as on every server without accounts at Mojang.
pub fn id_of(name: &str) -> u128 {
    use md5::Digest;
    let hash: [u8; 16] = md5::Md5::digest(format!("OfflinePlayer:{name}")).into();
    u128::from_be_bytes(hash) & !(0xF << 76) & !(0x3 << 62) | 0x3 << 76 | 0x2 << 62
}

/// Everything in the file of somebody who is not here.
fn packed(c: &Compound) -> Vec<Stack> {
    let mut l = vec![Stack::EMPTY; MAIN + ENDER];
    crate::block_entity::read_items(c.list("Inventory"), &mut l[..MAIN]);
    crate::block_entity::read_items(c.list("EnderItems"), &mut l[MAIN..]);
    let worn = c.compound(crate::save::OWN).map_or(&[][..], |o| o.list("worn"));
    l.extend(worn.iter().map(|n| n.as_compound().filter(|c| !c.0.is_empty()).map_or(Stack::EMPTY, Stack::read_nbt)));
    l
}

fn pack(c: &mut Compound, l: &[Stack]) {
    c.set("Inventory", crate::block_entity::saved_items(&l[..MAIN]));
    c.set("EnderItems", crate::block_entity::saved_items(&l[MAIN..MAIN + ENDER]));
    if let Some(own) = c.compound(crate::save::OWN).cloned() {
        let worn: Vec<vs_net::nbt::Nbt> = l[MAIN + ENDER..].iter().map(|s| if s.is_empty() { Compound::new().into() } else { s.nbt().into() }).collect();
        c.set(crate::save::OWN, own.with("worn", worn));
    }
}

/// What a player has with them.
fn pockets(p: &mut crate::player::Player) -> Vec<&mut Stack> {
    let mut l: Vec<&mut Stack> = p.inv.slots.iter_mut().chain(p.ender.iter_mut()).collect();
    l.push(p.own_menu.carried_mut());
    l.extend(p.menu.as_mut().map(|m| m.carried_mut()));
    l
}

impl World {
    /// Notes what a broken block gave (`inside` false) or what fell out of it.
    pub(crate) fn remember_goods(&mut self, p: BlockPos, inside: bool, l: &[Stack]) {
        if self.hand.is_none() || self.making.is_some() || !inside && !self.env.rules.block_drops {
            return;
        }
        for s in l.iter().filter(|s| !s.is_empty()) {
            self.write_down(p, crate::journal::What::Goods { stack: s.clone(), inside });
        }
    }
}

impl Game {
    /// Everything that may have the goods: what lies around, who took them, and where they put them.
    /// The chunks have to be there.
    pub(crate) fn sources(&mut self, world: Dimension, places: &FxHashSet<BlockPos>, who: &[String], stashes: &[(Dimension, BlockPos, Vec<Stack>)]) -> Vec<Source> {
        let mut out = Vec::new();
        let side = |f: fn(i32, i32) -> i32, by: i32| places.iter().copied().reduce(|a, b| BlockPos::new(f(a.x, b.x), f(a.y, b.y), f(a.z, b.z))).map(|p| p.add(by, by, by).corner());
        if let (Some(a), Some(b)) = (side(i32::min, -16), side(i32::max, 17)) {
            let w = self.part_of(world);
            for id in w.entities.find(&[a[0], a[1], a[2], b[0], b[1], b[2]], |e| !e.removed && matches!(e.body, Body::Item(_))) {
                let Some(e) = w.entities.get(id) else { continue };
                if let Body::Item(i) = &e.body {
                    out.push(Source { from: From::Ground(id, e.pos), name: "the ground".into(), slots: vec![i.stack.clone()], allowed: None, took: Vec::new() });
                }
            }
        }
        for name in who {
            let (from, slots) = match self.find_player(name) {
                Some(id) => {
                    let Some(p) = self.home(id).entities.player(id) else { continue };
                    (From::Online(id, p.profile.uuid), pockets(p).into_iter().map(|s| s.clone()).collect())
                }
                None => {
                    let id = id_of(name);
                    let Some(c) = self.file_of(id) else { continue };
                    (From::Offline(id), packed(&c))
                }
            };
            out.push(Source { from, name: name.clone(), slots, allowed: None, took: Vec::new() });
        }
        for (d, at, allowed) in stashes.iter().filter(|s| s.0 != world || !places.contains(&s.1)) {
            let Some(i) = self.part_of(*d).block_entity(*at).and_then(|e| e.data.items_mut()) else { continue };
            let name = format!("the container at {} {} {}", at.x, at.y, at.z);
            out.push(Source { from: From::Stash(*d, *at), name, slots: i.slots.clone(), allowed: Some(allowed.clone()), took: Vec::new() });
        }
        out
    }

    /// Takes away what was found.
    pub(crate) fn collect(&mut self, world: Dimension, sources: &[Source]) {
        for s in sources.iter().filter(|s| !s.took.is_empty()) {
            match s.from {
                From::Ground(id, _) => {
                    self.part_of(world).with_entity(id, |_, e| {
                        if let Body::Item(i) = &mut e.body {
                            i.stack = s.slots[0].clone();
                            e.removed |= i.stack.is_empty();
                        }
                    });
                }
                From::Online(id, _) => {
                    self.home(id).with_entity(id, |w, e| {
                        pockets(e.p()).into_iter().zip(&s.slots).for_each(|(a, b)| *a = b.clone());
                        crate::menu::resend(e, w);
                    });
                    self.save_player(id);
                }
                From::Offline(id) => {
                    if let Some(mut c) = self.file_of(id) {
                        pack(&mut c, &s.slots);
                        self.keep_file(id, c);
                    }
                }
                From::Stash(d, at) => {
                    let w = self.part_of(d);
                    if let Some(i) = w.block_entity(at).and_then(|e| e.data.items_mut()) {
                        i.slots = s.slots.clone();
                    }
                    w.block_entity_changed(at);
                    self.save_chunk((d, at.chunk()));
                }
            }
        }
    }

    /// Gives back what was taken. `at` is for what finds no room.
    pub(crate) fn hand_back(&mut self, world: Dimension, at: BlockPos, took: Vec<(From, Vec<Stack>)>) {
        for (from, goods) in took {
            let (mut d, mut place) = (world, at.center());
            let mut rest = Vec::new();
            match from {
                From::Ground(_, p) => (place, rest) = (p, goods),
                From::Online(_, uuid) | From::Offline(uuid) => {
                    let here = self.everybody().into_iter().find(|i| self.entity(*i).is_some_and(|e| e.uuid == uuid));
                    if let Some(id) = here {
                        let w = self.home(id);
                        d = w.env.dimension;
                        w.with_entity(id, |w, e| {
                            place = e.pos;
                            rest = goods.iter().map(|g| stow(&mut e.p().inv.slots[..MAIN], g)).collect();
                            crate::menu::resend(e, w);
                        });
                    } else if let Some(mut c) = self.file_of(uuid) {
                        let mut l = packed(&c);
                        rest = goods.iter().map(|g| stow(&mut l[..MAIN], g)).collect();
                        pack(&mut c, &l);
                        self.keep_file(uuid, c);
                    } else {
                        rest = goods;
                    }
                }
                From::Stash(e, p) => {
                    self.need_in(e, p.chunk());
                    self.unite();
                    (d, place) = (e, p.rel(crate::pos::Dir::Up).center());
                    let w = self.part_of(e);
                    match w.block_entity(p).and_then(|e| e.data.items_mut()) {
                        Some(i) => rest = goods.iter().map(|g| stow(&mut i.slots, g)).collect(),
                        None => rest = goods,
                    }
                    w.block_entity_changed(p);
                }
            }
            for g in rest {
                self.part_of(d).lay_down(place, g);
            }
        }
    }
}

impl World {
    /// Lets goods lie somewhere, in stacks no larger than usual. Returns what lies there now.
    pub(crate) fn lay_down(&mut self, at: V3, mut g: Stack) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        while !g.is_empty() {
            let part = g.split(g.max_stack());
            let n = part.count;
            out.extend(self.drop_item(at, [0.0; 3], part, 10).map(|id| (id, n)));
        }
        out
    }
}

/// `12 diamond, 3 oak planks`.
pub fn list(l: &[Stack]) -> String {
    let mut by: Vec<(&str, i32)> = Vec::new();
    for s in l {
        match by.iter_mut().find(|b| b.0 == s.info().name) {
            Some(b) => b.1 += s.count,
            None => by.push((&s.info().name, s.count)),
        }
    }
    by.sort_by_key(|b| std::cmp::Reverse(b.1));
    let more = by.len().saturating_sub(8);
    let t = by.iter().take(8).map(|(n, c)| format!("{c} {}", n.replace('_', " "))).collect::<Vec<_>>().join(", ");
    if more > 0 { format!("{t} and {more} more kinds") } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(item: u16, n: i32) -> Stack {
        Stack::new(item, n)
    }

    fn chest(before: Vec<Stack>, after: Vec<Stack>) -> Spot {
        Spot { at: BlockPos::new(0, 0, 0), block: false, joined: None, before, base: vec![], after, drops: vec![], spilled: vec![], token: Stack::EMPTY }
    }

    fn thief(l: Vec<Stack>) -> Source {
        Source { from: From::Offline(1), name: "T".into(), slots: l, allowed: None, took: vec![] }
    }

    fn sum(l: &[Stack]) -> i32 {
        l.iter().map(|s| s.count).sum()
    }

    #[test]
    fn nothing_is_doubled() {
        crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
        // Twenty were stolen, twelve are left.
        let o = reckon(&[chest(vec![Stack::EMPTY], vec![s(5, 20)])], &[thief(vec![s(5, 5), s(6, 9), s(5, 7)])], false);
        assert_eq!((o.spots[0].after[0].count, sum(&o.sources[0].slots), sum(&o.missing)), (12, 9, 8));
        // The operator wants all of it.
        let o = reckon(&[chest(vec![Stack::EMPTY], vec![s(5, 20)])], &[thief(vec![s(5, 5)])], true);
        assert_eq!((o.spots[0].after[0].count, sum(&o.sources[0].slots), sum(&o.missing)), (20, 0, 15));
        // Moved from one chest to another, both undone: nobody pays.
        let mut b = chest(vec![s(5, 20)], vec![Stack::EMPTY]);
        b.at = BlockPos::new(1, 0, 0);
        let o = reckon(&[chest(vec![Stack::EMPTY], vec![s(5, 20)]), b], &[thief(vec![s(5, 3)])], false);
        assert_eq!((o.spots[0].after[0].count, sum(&o.sources[0].slots), o.missing.len(), o.over.len()), (20, 3, 0, 0));
    }

    #[test]
    fn blocks_need_what_they_gave() {
        crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
        let wall = |x, token: Stack| Spot { at: BlockPos::new(x, 0, 0), block: true, joined: None, before: vec![], base: vec![], after: vec![], drops: vec![s(5, 1)], spilled: vec![], token };
        let o = reckon(&[wall(0, Stack::EMPTY), wall(1, Stack::EMPTY), wall(2, s(5, 1))], &[thief(vec![s(5, 1)])], false);
        assert_eq!((o.spots.len(), o.away, sum(&o.missing), sum(&o.sources[0].slots)), (2, 1, 1, 0));
        // Glass gave nothing.
        let mut g = wall(0, Stack::EMPTY);
        g.drops.clear();
        assert_eq!(reckon(&[g], &[], false).spots.len(), 1);
    }

    #[test]
    fn large_ones_are_quick() {
        crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
        let spots: Vec<Spot> = (0..20_000).map(|x| Spot { at: BlockPos::new(x, 0, 0), block: true, joined: None, before: vec![], base: vec![], after: vec![], drops: vec![s(5, 1)], spilled: vec![], token: s(7, 1) }).collect();
        let ground: Vec<Source> = (0..300).map(|_| thief(vec![s(5, 64)])).collect();
        let t = std::time::Instant::now();
        let o = reckon(&spots, &ground, false);
        assert_eq!((o.spots.len(), o.away), (19_200, 800));
        let took = t.elapsed();
        println!("{took:?}");
        assert!(took.as_secs_f32() < 0.5, "{took:?}");
    }

    #[test]
    fn chests_and_boxes() {
        crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
        // Only what they put in since may be taken from their chest.
        let mut c = thief(vec![s(5, 64)]);
        c.allowed = Some(vec![s(5, 10)]);
        let o = reckon(&[chest(vec![Stack::EMPTY], vec![s(5, 20)])], &[c], false);
        assert_eq!((o.spots[0].after[0].count, o.sources[0].slots[0].count), (10, 54));
        // Hidden in a box.
        let mut b = s(7, 1);
        b.set(component::CONTAINER, Value::Items(vec![Stack::EMPTY, s(5, 30)]));
        let o = reckon(&[chest(vec![Stack::EMPTY], vec![s(5, 20)])], &[thief(vec![b])], false);
        assert!(matches!(o.sources[0].slots[0].get(component::CONTAINER), Some(Value::Items(l)) if l[1].count == 10));
        assert!(o.missing.is_empty());
    }
}
