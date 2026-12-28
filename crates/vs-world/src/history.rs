//! `/history` and `/undo`: asking what happened somewhere, and putting it back.

use crate::entity::physics::{Aim, Mover3};
use crate::game::Game;
use crate::item::Stack;
use crate::journal::{Entry, Hand, How, Keeper, Search, What, now};
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::repay::{self, From, Outcome, Spot};
use crate::update::{FluidBlock, flag};
use crate::world::World;
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::{Arc, mpsc};
use vs_data::{Dimension, State};
use vs_net::nbt::Compound;

/// A block with what it holds.
type Piece = (BlockPos, State, Option<Compound>);

enum Goal {
    /// The last changes of some blocks.
    Spot,
    Around,
    Undo,
}

struct Ask {
    by: Option<i32>,
    goal: Goal,
    search: Search,
    spots: Vec<BlockPos>,
    /// Only what this one did.
    who: Option<String>,
    answer: mpsc::Receiver<std::io::Result<Vec<Entry>>>,
    /// What went into and out of containers anywhere since.
    trail: Option<mpsc::Receiver<Vec<Entry>>>,
}

/// What `/undo confirm` will do.
struct Plan {
    world: Dimension,
    since: u32,
    who: Arc<str>,
    blocks: Vec<Piece>,
    /// Changes in containers, the latest first.
    slots: Vec<(BlockPos, u16, Stack, Stack)>,
    /// What the blocks gave when they were broken, and what fell out of them.
    goods: FxHashMap<BlockPos, [Vec<Stack>; 2]>,
    /// Where somebody had put another block since.
    placed: FxHashSet<BlockPos>,
    culprits: Vec<String>,
    /// Containers they have put things into since, and how much.
    stashes: Vec<(Dimension, BlockPos, Vec<Stack>)>,
}

/// What `/undo revert` brings back.
struct Undone {
    world: Dimension,
    since: u32,
    who: Arc<str>,
    pieces: Vec<Piece>,
    /// The same places right after the undo.
    now: Vec<Piece>,
    took: Vec<(From, Vec<Stack>)>,
    /// What was laid on the ground: entity and count.
    laid: Vec<(i32, i32)>,
}

#[derive(Default)]
pub struct History {
    pub keeper: Option<Keeper>,
    asks: Vec<Ask>,
    /// By who gave the command. The console is 0.
    plans: FxHashMap<i32, Plan>,
    undone: FxHashMap<i32, Undone>,
}

/// `90s`, `30m`, `2h` or `3d` in seconds.
fn length(s: &str) -> Result<u32, String> {
    let bad = || format!("Not a time: {s}. Write it like 30m, 2h or 3d");
    let (n, unit) = s.split_at_checked(s.len().saturating_sub(1)).ok_or_else(bad)?;
    let by = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => return Err(bad()),
    };
    n.parse::<u32>().ok().and_then(|n| n.checked_mul(by)).ok_or_else(bad)
}

fn ago(time: u32) -> String {
    match now().saturating_sub(time) {
        s @ 0..60 => format!("{s} s"),
        s @ 60..3600 => format!("{} min", s / 60),
        s @ 3600..172_800 => format!("{} h {} min", s / 3600, s / 60 % 60),
        s => format!("{} days", s / 86400),
    }
}

fn block(s: State) -> String {
    s.block_info().name.replace('_', " ")
}

fn goods(s: &Stack, n: i32) -> String {
    format!("{n} {}", s.info().name.replace('_', " "))
}

/// Things that fill a place without anybody having put them there.
fn empty(s: State) -> bool {
    s.is_air() || s == s.fluid_block()
}

/// Leaves out what has been undone since.
fn standing(all: &[Entry]) -> Vec<&Entry> {
    let mut marks: FxHashMap<BlockPos, Vec<(usize, &Entry, u32, bool)>> = FxHashMap::default();
    for (i, e) in all.iter().enumerate() {
        if let What::Undone { since, on } = e.what {
            marks.entry(e.at).or_default().push((i, e, since, on));
        }
    }
    let stands = |i: usize, e: &Entry| {
        let last = marks.get(&e.at).and_then(|l| l.iter().rev().find(|(n, m, since, _)| *n > i && *since <= e.time && (m.who.is_empty() || m.who.eq_ignore_ascii_case(&e.who))));
        !matches!(e.what, What::Undone { .. }) && last.is_none_or(|l| !l.3)
    };
    all.iter().enumerate().filter(|(i, e)| stands(*i, e)).map(|(_, e)| e).collect()
}

/// What happened, without who and when.
fn deed(e: &Entry) -> String {
    match &e.what {
        What::Block { old, new, .. } => match e.how {
            How::Blast => format!("blew up {}", block(*old)),
            How::Fire if empty(*old) => "burned here".into(),
            How::Fire => format!("burned {}", block(*old)),
            How::Hand if empty(*new) => format!("removed {}", block(*old)),
            How::Hand if empty(*old) => format!("placed {}", block(*new)),
            How::Hand => format!("turned {} into {}", block(*old), block(*new)),
        },
        What::Slot { old, new, .. } if old.same(new) => {
            if old.count > new.count { format!("took {}", goods(old, old.count - new.count)) } else { format!("put in {}", goods(new, new.count - old.count)) }
        }
        What::Slot { old, new, .. } => {
            let parts = [(!old.is_empty()).then(|| format!("took {}", goods(old, old.count))), (!new.is_empty()).then(|| format!("put in {}", goods(new, new.count)))];
            parts.into_iter().flatten().collect::<Vec<_>>().join(" and ")
        }
        What::Undone { .. } | What::Goods { .. } => String::new(),
    }
}

/// Where the other half of a door, bed or tall plant is.
fn other_half(p: BlockPos, s: State) -> Option<BlockPos> {
    use vs_data::ids::{Kind::*, Prop};
    match s.kind() {
        DoorBlock | WeatheringCopperDoorBlock | DoublePlantBlock | TallFlowerBlock | SmallDripleafBlock | TallSeagrassBlock => {
            Some(p.rel(if s.val(Prop::Half) == vs_data::ids::val::UPPER { Dir::Down } else { Dir::Up }))
        }
        BedBlock | StrawBedBlock => {
            let d = Dir::from_id(s.val(Prop::Facing));
            Some(p.rel(if s.val(Prop::Part) == vs_data::ids::val::HEAD { d.opposite() } else { d }))
        }
        _ => None,
    }
}

/// The item that a block somebody has put down was, unless it is the second half of one.
fn token(w: &World, p: BlockPos) -> Stack {
    let s = w.get(p);
    if other_half(p, s).is_some_and(|q| (q.y, q.x, q.z) < (p.y, p.x, p.z) && w.get(q).is(s.block())) {
        return Stack::EMPTY;
    }
    let mut it = Stack::new(s.block_info().item, 1);
    if !it.is_empty() {
        crate::blocks::container::kept(w, p).into_iter().for_each(|(c, v)| it.set(c, v));
    }
    it
}

/// What `who` has put into containers and not taken out again.
fn stashes(trail: &[Entry], who: &[String]) -> Vec<(Dimension, BlockPos, Vec<Stack>)> {
    let mut by: FxHashMap<(Dimension, BlockPos), [Vec<Stack>; 2]> = FxHashMap::default();
    for e in standing(trail).into_iter().filter(|e| who.iter().any(|w| w.eq_ignore_ascii_case(&e.who))) {
        if let What::Slot { old, new, .. } = &e.what {
            let b = by.entry((e.world, e.at)).or_default();
            b[0].push(new.clone());
            b[1].push(old.clone());
        }
    }
    let mut l: Vec<_> = by.into_iter().map(|((d, p), [new, old])| (d, p, repay::more(&new, &old))).filter(|s| !s.2.is_empty()).collect();
    l.sort_unstable_by_key(|s| (s.0 as u8, s.1.x, s.1.y, s.1.z));
    l
}

/// How often each culprit appears, the busiest first.
fn culprits<'a>(all: impl Iterator<Item = &'a Entry>) -> Vec<(&'a str, Vec<&'a Entry>)> {
    let mut by: Vec<(&str, Vec<&Entry>)> = Vec::new();
    for e in all {
        match by.iter_mut().find(|b| b.0 == &*e.who) {
            Some(b) => b.1.push(e),
            None => by.push((&e.who, vec![e])),
        }
    }
    by.sort_by_key(|b| std::cmp::Reverse(b.1.len()));
    by
}

fn plan(all: &[Entry], who: Option<&str>, search: &Search) -> (Plan, usize, Vec<(String, usize)>) {
    let list = standing(all);
    let mine = |e: &Entry| who.is_none_or(|w| w.eq_ignore_ascii_case(&e.who));
    let mut places: FxHashMap<BlockPos, Vec<&Entry>> = FxHashMap::default();
    for e in list.iter().filter(|e| matches!(e.what, What::Block { .. })) {
        places.entry(e.at).or_default().push(e);
    }
    let mut p = Plan { world: search.world, since: search.since, who: who.unwrap_or_default().into(), blocks: Vec::new(), slots: Vec::new(), goods: FxHashMap::default(), placed: FxHashSet::default(), culprits: Vec::new(), stashes: Vec::new() };
    let mut skipped = 0;
    // What the first block gave. After something else was put there, it is about that one.
    let mut gave: FxHashMap<BlockPos, (bool, bool, [Vec<Stack>; 2])> = FxHashMap::default();
    for e in list.iter().filter(|e| mine(e)) {
        let g = gave.entry(e.at).or_default();
        match &e.what {
            What::Block { old, new, .. } => {
                g.1 |= g.0 && empty(*old) && !empty(*new);
                g.0 = true;
            }
            What::Goods { stack, inside } if !g.1 => g.2[*inside as usize].push(stack.clone()),
            _ => {}
        }
    }
    for (at, l) in &places {
        let Some(first) = l.iter().find(|e| mine(e)) else { continue };
        // Somebody else has built here since, and that stays.
        if !l.last().is_some_and(|e| mine(e)) {
            skipped += 1;
            continue;
        }
        if let What::Block { old, data, .. } = &first.what {
            p.blocks.push((*at, *old, data.as_deref().cloned()));
        }
        if matches!(&l[l.len() - 1].what, What::Block { old, new, .. } if empty(*old) && !empty(*new)) {
            p.placed.insert(*at);
        }
    }
    p.blocks.sort_unstable_by_key(|b| (b.0.y, b.0.x, b.0.z));
    for e in list.iter().rev().filter(|e| mine(e)) {
        if let What::Slot { slot, old, new } = &e.what {
            p.slots.push((e.at, *slot, old.clone(), new.clone()));
        }
    }
    p.goods = p.blocks.iter().filter_map(|b| Some((b.0, gave.remove(&b.0)?.2))).collect();
    let list: Vec<&Entry> = list.into_iter().filter(|e| !matches!(e.what, What::Goods { .. })).collect();
    p.culprits = culprits(list.iter().copied().filter(|e| mine(e))).into_iter().map(|c| c.0.to_owned()).collect();
    let by = culprits(list.into_iter().filter(|e| mine(e))).into_iter().map(|(n, l)| (n.to_owned(), l.len())).collect();
    (p, skipped, by)
}

/// Puts blocks down with what they held, and gives back what was there.
fn put_back(w: &mut World, pieces: &[Piece]) -> Vec<Piece> {
    let was: Vec<Piece> = pieces.iter().map(|(p, ..)| (*p, w.get(*p), w.contents(*p))).collect();
    for (p, s, data) in pieces {
        // Nothing may fall off or spill before everything stands.
        w.set(*p, *s, flag::CLIENTS | flag::NO_SHAPES | flag::KEEP_CONTENTS | flag::NO_ON_PLACE);
        if let Some(d) = data {
            w.set_block_entity(*p, *s, crate::save::chunk::load_block_entity(*s, d));
            w.show(*p);
        }
    }
    for (p, s, _) in pieces {
        w.update_around(*p, s.block());
        if s.has_analog() {
            w.update_comparators(*p, s.block());
        }
    }
    was
}

/// Turns one change in a container back. Others may have moved things since, so it is about the goods, not the slot.
fn turn_back(slots: &mut [Stack], i: usize, old: &Stack, new: &Stack) {
    if slots.get(i).is_some_and(|s| s.same(new) && s.count == new.count) {
        slots[i] = old.clone();
        return;
    }
    let mut take = new.count;
    for s in slots.iter_mut().filter(|s| !new.is_empty() && s.same(new)) {
        let n = take.min(s.count);
        *s = s.with_count(s.count - n);
        take -= n;
    }
    let mut give = old.clone();
    let most = give.max_stack();
    for s in slots.iter_mut() {
        if give.is_empty() {
            return;
        }
        let room = if s.is_empty() { most } else if s.same(&give) { most - s.count } else { 0 };
        let n = room.min(give.count);
        if n > 0 {
            *s = give.with_count(n + if s.is_empty() { 0 } else { s.count });
            give = give.with_count(give.count - n);
        }
    }
}

impl World {
    /// The items in a container, to compare afterwards.
    pub(crate) fn before_hands(&self, h: Option<crate::blocks::container::Holder>) -> Option<(crate::blocks::container::Holder, Vec<Stack>)> {
        use crate::blocks::container::Holder;
        let h = h.filter(|h| self.hand.is_some() && matches!(h, Holder::Block(_) | Holder::Pair(..)))?;
        Some((h, (0..self.holder_size(h)).map(|i| self.holder_slot(h, i).clone()).collect()))
    }

    /// Notes what somebody took from it or put in.
    pub(crate) fn after_hands(&mut self, was: Option<(crate::blocks::container::Holder, Vec<Stack>)>) {
        use crate::blocks::container::Holder;
        let Some((h, was)) = was else { return };
        for (i, old) in was.into_iter().enumerate() {
            let new = self.holder_slot(h, i);
            if old == *new || old.is_empty() && new.is_empty() {
                continue;
            }
            let new = new.clone();
            let (at, i) = match h {
                Holder::Pair(a, _) if i < 27 => (a, i),
                Holder::Pair(_, b) => (b, i - 27),
                Holder::Block(p) => (p, i),
                _ => return,
            };
            self.write_down(at, What::Slot { slot: i as u16, old, new });
        }
    }
}

impl Game {
    /// Passes on what happened in this tick, and answers those who asked.
    pub(crate) fn tend_history(&mut self) {
        let mut all = Vec::new();
        self.islands_mut().for_each(|w| all.append(&mut w.journal));
        if let Some(k) = self.history.keeper.as_ref().filter(|_| !all.is_empty()) {
            k.write(all);
        }
        let mut i = 0;
        while i < self.history.asks.len() {
            // The trail is asked for last, so the answer is there as well.
            let trail = match self.history.asks[i].trail.as_ref().map(|t| t.try_recv()) {
                Some(Err(mpsc::TryRecvError::Empty)) => {
                    i += 1;
                    continue;
                }
                Some(Ok(l)) => l,
                _ => Vec::new(),
            };
            let r = match self.history.asks[i].answer.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => {
                    i += 1;
                    continue;
                }
                Err(e) => Err(std::io::Error::other(e)),
            };
            let a = self.history.asks.remove(i);
            let (good, text) = match r {
                Ok(l) => (true, self.answer_history(&a, l, &trail)),
                Err(e) => (false, format!("The history cannot be read: {e}")),
            };
            self.tell_one(a.by, good, &text);
        }
    }

    pub(crate) fn tell_one(&mut self, by: Option<i32>, good: bool, text: &str) {
        match by {
            None => crate::log::line(crate::log::To::Console, text.to_owned()),
            Some(id) => {
                if let Some(p) = self.home(id).entities.player(id) {
                    p.tell(Compound::new().with("text", text).with("color", if good { "white" } else { "red" }).into());
                }
            }
        }
    }

    fn answer_history(&mut self, a: &Ask, mut all: Vec<Entry>, trail: &[Entry]) -> String {
        if !matches!(a.goal, Goal::Undo) {
            all.retain(|e| !matches!(e.what, What::Goods { .. }));
        }
        match a.goal {
            Goal::Spot => {
                let mut lines: Vec<String> = Vec::new();
                let mut n = 0;
                for e in all.iter().rev().filter(|e| a.spots.contains(&e.at)) {
                    let line = match e.what {
                        What::Undone { on, .. } => format!("{} ago: {}", ago(e.time), if on { "undone" } else { "done again" }),
                        _ => format!("{} ago: {} {}", ago(e.time), e.who, deed(e)),
                    };
                    if lines.last() != Some(&line) {
                        n += 1;
                        if n > 10 {
                            lines.push("and more before".into());
                            break;
                        }
                        lines.push(line);
                    }
                }
                let p = a.spots[0];
                if lines.is_empty() { format!("Nobody has changed anything at {} {} {} lately", p.x, p.y, p.z) } else { format!("At {} {} {}:\n{}", p.x, p.y, p.z, lines.join("\n")) }
            }
            Goal::Around => {
                let list = standing(&all);
                let mine = list.into_iter().filter(|e| a.who.as_ref().is_none_or(|w| w.eq_ignore_ascii_case(&e.who)));
                let lines: Vec<String> = culprits(mine).into_iter().take(12).map(|(who, l)| {
                    let count = |f: &dyn Fn(&Entry) -> bool| l.iter().filter(|e| f(e)).count();
                    let gone = count(&|e| matches!(e.what, What::Block { old, .. } if !empty(old)));
                    let placed = count(&|e| matches!(e.what, What::Block { old, .. } if empty(old)));
                    let slots = count(&|e| matches!(e.what, What::Slot { .. }));
                    let parts: Vec<String> = [(gone, "blocks removed or changed"), (placed, "placed"), (slots, "changes in containers")].iter().filter(|p| p.0 > 0).map(|p| format!("{} {}", p.0, p.1)).collect();
                    let last = l[l.len() - 1];
                    format!("{who}: {}; last {} ago at {} {} {}", parts.join(", "), ago(last.time), last.at.x, last.at.y, last.at.z)
                }).collect();
                if lines.is_empty() { "Nothing has been changed there in that time".into() } else { lines.join("\n") }
            }
            Goal::Undo => {
                let (mut p, skipped, by) = plan(&all, a.who.as_deref(), &a.search);
                if p.blocks.is_empty() && p.slots.is_empty() {
                    return "There is nothing to undo there in that time".into();
                }
                p.stashes = stashes(trail, &p.culprits);
                let by: Vec<String> = by.iter().take(8).map(|(n, c)| format!("{n} ({c})")).collect();
                let o = self.reckon_undo(&p, false);
                let blocks = o.spots.iter().filter(|s| s.block).count();
                let mut t = format!("Would put back {blocks} blocks and {} changes in containers, made by {}.", p.slots.len(), by.join(", "));
                if skipped > 0 {
                    t += &format!(" {skipped} blocks stay, because somebody else has built there since.");
                }
                t += &paid(&o, "Would take back");
                if !o.missing.is_empty() {
                    t += &format!("\nCannot be found any more: {}.", repay::list(&o.missing));
                    if o.away > 0 {
                        t += &format!(" {} blocks would stay away because of that.", o.away);
                    }
                    t += "\nType /undo confirm to do it without those, or /undo confirm all to make them anew. If somebody still has them, there are then twice as many";
                } else {
                    t += "\nType /undo confirm to do it";
                }
                self.history.plans.insert(a.by.unwrap_or(0), p);
                t
            }
        }
    }

    fn ask_history(&mut self, by: Option<i32>, goal: Goal, search: Search, spots: Vec<BlockPos>, who: Option<String>) -> Result<String, String> {
        if !self.config.settings.history {
            return Err("The history is switched off. /settings history true turns it on".into());
        }
        let k = self.history.keeper.as_ref().ok_or("This world is not saved, so it has no history")?;
        // What has happened in this very tick belongs to it.
        let mut all = Vec::new();
        std::iter::once(&mut self.world).chain(&mut self.others).for_each(|w| all.append(&mut w.journal));
        k.write(all);
        let answer = k.find(search);
        let trail = matches!(goal, Goal::Undo).then(|| k.trail(search.since));
        self.history.asks.push(Ask { by, goal, search, spots, who, answer, trail });
        Ok(String::new())
    }

    /// The commands `history` and `undo`.
    pub(crate) fn history_command(&mut self, by: Option<i32>, undo: bool, words: &[&str]) -> Result<String, String> {
        let spawn = self.world.env.spawn;
        let (world, at) = by.and_then(|b| self.islands().find_map(|w| Some((w.env.dimension, block_at(w.entities.get(b)?.pos))))).unwrap_or((Dimension::Overworld, spawn));
        match (undo, words) {
            (true, ["confirm"]) => self.undo(by.unwrap_or(0), false),
            (true, ["confirm", "all"]) => self.undo(by.unwrap_or(0), true),
            (true, ["revert"]) => self.undo_undo(by.unwrap_or(0)),
            (false, []) => {
                let id = by.ok_or("Here, a radius and a time are needed, such as history 20 2h")?;
                let w = self.home(id);
                let e = w.entities.get(id).ok_or("You are not there")?;
                let (from, look) = ([e.pos[0], e.pos[1] + e.eye as f64, e.pos[2]], e.look());
                let to = std::array::from_fn(|i| from[i] + look[i] * 8.0);
                let hit = w.trace(from, to, Aim::Outline, Mover3::NOBODY).ok_or("Look at a block, or give a radius and a time such as /history 20 2h")?;
                use crate::blocks::container::Holder;
                let mut spots = match w.holder_at(hit.block, false) {
                    Some(Holder::Pair(a, b)) => vec![a, b],
                    _ => vec![hit.block],
                };
                // The place somebody took a block from is next to what they look at.
                let next = hit.block.rel(hit.face);
                if spots.len() == 1 && w.get(next).is_air() {
                    spots.push(next);
                }
                let side = |f: fn(i32, i32) -> i32| spots.iter().copied().reduce(|a, b| BlockPos::new(f(a.x, b.x), f(a.y, b.y), f(a.z, b.z))).unwrap_or(hit.block);
                let search = Search { world, low: side(i32::min), high: side(i32::max), since: 0 };
                self.ask_history(by, Goal::Spot, search, spots, None)
            }
            (_, [r, time, who @ ..]) if who.len() < 2 => {
                let r = r.parse::<i32>().ok().filter(|r| (1..=128).contains(r)).ok_or("The radius goes from 1 to 128")?;
                let since = now().saturating_sub(length(time)?);
                let search = Search { world, low: at.add(-r, -r, -r), high: at.add(r, r, r), since };
                self.ask_history(by, if undo { Goal::Undo } else { Goal::Around }, search, Vec::new(), who.first().map(|w| (*w).to_owned()))
            }
            _ => Err(format!("Write /{} <radius> <time> [who], such as /{0} 20 2h", if undo { "undo" } else { "history" })),
        }
    }

    fn mark_undone(&mut self, world: Dimension, since: u32, who: &Arc<str>, on: bool, places: impl Iterator<Item = BlockPos>) {
        let time = now();
        let l = places.map(|at| Entry { time, world, at, who: who.clone(), how: How::Hand, what: What::Undone { since, on } }).collect();
        if let Some(k) = &self.history.keeper {
            k.write(l);
        }
    }

    /// Finds out what an undo would put back now, and who would pay for it.
    fn reckon_undo(&mut self, p: &Plan, all: bool) -> Outcome {
        /// Looking into more chests than this would take too long.
        const STASHES: usize = 64;
        let places: FxHashSet<BlockPos> = p.blocks.iter().map(|b| b.0).chain(p.slots.iter().map(|s| s.0)).collect();
        let stashes = &p.stashes[..p.stashes.len().min(STASHES)];
        let chunks: FxHashSet<_> = places.iter().map(|q| (p.world, q.chunk())).chain(stashes.iter().map(|s| (s.0, s.1.chunk()))).collect();
        for (d, c) in chunks {
            self.need_in(d, c);
        }
        self.unite();
        let w = self.part_of(p.world);
        let inside = |w: &World, q: BlockPos| w.block_data(q).and_then(|d| d.items()).map(|i| i.slots.clone());
        let mut spots: Vec<Spot> = Vec::new();
        for (at, s, data) in &p.blocks {
            let [drops, spilled] = p.goods.get(at).cloned().unwrap_or_default();
            let base = data.as_ref().map(|d| crate::save::chunk::load_block_entity(*s, d)).and_then(|d| {
                let i = d.items()?;
                let mut l = i.slots.clone();
                // Nobody had looked inside before. What fell out then is what was in it.
                if i.loot.is_some() {
                    l.iter_mut().zip(&spilled).for_each(|(a, b)| *a = b.clone());
                }
                Some(l)
            });
            let token = if p.placed.contains(at) { token(w, *at) } else { Stack::EMPTY };
            // A shulker box goes with everything in it.
            let before = if token.get(vs_data::ids::component::CONTAINER).is_some() { Vec::new() } else { inside(w, *at).unwrap_or_default() };
            let base = base.unwrap_or_default();
            spots.push(Spot { at: *at, block: true, joined: other_half(*at, *s), before, after: base.clone(), base, drops, spilled, token });
        }
        let mut known: FxHashMap<BlockPos, usize> = spots.iter().enumerate().map(|(i, s)| (s.at, i)).collect();
        for (at, i, old, new) in &p.slots {
            let n = match known.get(at) {
                Some(n) => *n,
                None => {
                    let Some(l) = inside(w, *at) else { continue };
                    spots.push(Spot { at: *at, block: false, joined: None, before: l.clone(), base: Vec::new(), after: l, drops: Vec::new(), spilled: Vec::new(), token: Stack::EMPTY });
                    known.insert(*at, spots.len() - 1);
                    spots.len() - 1
                }
            };
            turn_back(&mut spots[n].after, *i as usize, old, new);
        }
        let sources = self.sources(p.world, &places, &p.culprits, stashes);
        repay::reckon(&spots, &sources, all)
    }

    fn undo(&mut self, by: i32, all: bool) -> Result<String, String> {
        let p = self.history.plans.remove(&by).ok_or("There is nothing to confirm. First say what, such as /undo 20 2h")?;
        let o = self.reckon_undo(&p, all);
        let places: FxHashSet<BlockPos> = o.spots.iter().map(|s| s.at).collect();
        let blocks: Vec<Piece> = p.blocks.iter().filter(|b| places.contains(&b.0)).cloned().collect();
        let w = self.part_of(p.world);
        w.hand = None;
        let snap = |w: &World| o.spots.iter().map(|s| (s.at, w.get(s.at), w.contents(s.at))).collect::<Vec<Piece>>();
        let was = snap(w);
        put_back(w, &blocks);
        for s in &o.spots {
            if let Some(i) = w.block_entity(s.at).and_then(|e| e.data.items_mut()) {
                (i.slots, i.loot) = (s.after.clone(), None);
                w.block_entity_changed(s.at);
                w.show_block_entity(s.at);
            }
        }
        let laid = o.over.iter().flat_map(|(at, g)| w.lay_down([at.x as f64 + 0.5, at.y as f64 + 1.0, at.z as f64 + 0.5], g.clone())).collect();
        let now = snap(w);
        self.collect(p.world, &o.sources);
        for c in places.iter().map(|p| p.chunk()).collect::<FxHashSet<_>>() {
            self.save_chunk((p.world, c));
        }
        let done = p.slots.iter().filter(|s| places.contains(&s.0)).count();
        self.mark_undone(p.world, p.since, &p.who, true, places.into_iter());
        let mut t = format!("Put back {} blocks and {done} changes in containers.{}", blocks.len(), paid(&o, "Took back"));
        if !o.missing.is_empty() {
            t += &format!("\n{}: {}.", if all { "Made anew" } else { "Not found, so left out" }, repay::list(&o.missing));
        }
        let took = o.sources.into_iter().filter(|s| !s.took.is_empty()).map(|s| (s.from, s.took)).collect();
        self.history.undone.insert(by, Undone { world: p.world, since: p.since, who: p.who, pieces: was, now, took, laid });
        Ok(t + "\nIf that was a mistake, type /undo revert")
    }

    fn undo_undo(&mut self, by: i32) -> Result<String, String> {
        let u = self.history.undone.remove(&by).ok_or("You have not undone anything since the server started")?;
        for c in u.pieces.iter().map(|p| p.0.chunk()).collect::<FxHashSet<_>>() {
            self.need_in(u.world, c);
        }
        self.unite();
        // Goods that somebody has taken since would exist twice.
        let w = self.part_of(u.world);
        let goods = |s: State, d: &Option<Compound>| d.as_ref().and_then(|d| Some(crate::save::chunk::load_block_entity(s, d).items()?.slots.clone())).unwrap_or_default();
        let moved = u.now.iter().find(|(p, s, d)| !w.get(*p).is(s.block()) || goods(*s, d) != goods(w.get(*p), &w.contents(*p)));
        let there = |(id, n): &(i32, i32)| w.entities.get(*id).is_some_and(|e| !e.removed && matches!(&e.body, crate::entity::Body::Item(i) if i.stack.count == *n));
        let trouble = match moved {
            Some((p, ..)) => Some(format!("something has changed at {} {} {} since", p.x, p.y, p.z)),
            None if !u.laid.iter().all(there) => Some("somebody has picked up what was left over".into()),
            None => None,
        };
        if let Some(t) = trouble {
            self.history.undone.insert(by, u);
            return Err(format!("This cannot be taken back without doubling things: {t}"));
        }
        for (id, _) in &u.laid {
            w.with_entity(*id, |_, e| e.removed = true);
        }
        put_back(w, &u.pieces);
        let at = u.pieces.first().map(|p| p.0).unwrap_or_default();
        self.hand_back(u.world, at, u.took);
        self.mark_undone(u.world, u.since, &u.who, false, u.pieces.iter().map(|p| p.0));
        Ok(format!("{} places are again as they were before your undo", u.pieces.len()))
    }
}

/// Who gave back what.
fn paid(o: &Outcome, how: &str) -> String {
    let mut by: Vec<(&str, Vec<Stack>)> = Vec::new();
    for s in o.sources.iter().filter(|s| !s.took.is_empty()) {
        match by.iter_mut().find(|b| b.0 == s.name) {
            Some(b) => b.1.extend(s.took.iter().cloned()),
            None => by.push((&s.name, s.took.clone())),
        }
    }
    let l: Vec<String> = by.iter().take(6).map(|(n, l)| format!("\n{how} from {n}: {}.", repay::list(l))).collect();
    l.concat() + if by.len() > 6 { "\nAnd more from other places." } else { "" }
}

/// Lets a command that changes blocks count as the work of whoever gave it.
pub(crate) fn hand_of(g: &Game, by: Option<i32>) -> Option<Hand> {
    let who = by.and_then(|b| g.entity(b)?.player()).map_or("Console".into(), |p| p.handle.clone());
    g.world.env.history.then_some(Hand { who, how: How::Hand })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(time: u32, who: &str, what: What) -> Entry {
        Entry { time, world: Dimension::Overworld, at: BlockPos::new(1, 2, 3), who: who.into(), how: How::Hand, what }
    }

    #[test]
    fn others_keep_what_they_built_since() {
        crate::load(std::path::Path::new("../../reference/26.3")).unwrap();
        let b = |old, new| What::Block { old: State(old), new: State(new), data: None };
        let s = Search { world: Dimension::Overworld, low: BlockPos::new(0, 0, 0), high: BlockPos::new(9, 9, 9), since: 0 };
        let mut all = vec![entry(1, "A", b(1, 0)), entry(2, "A", b(0, 9)), entry(3, "B", b(9, 0))];
        let at = |p: &Plan| p.blocks.iter().map(|b| b.1.0).collect::<Vec<_>>();
        let (p, skipped, _) = plan(&all, Some("a"), &s);
        assert_eq!((at(&p), skipped), (vec![], 1));
        assert_eq!(at(&plan(&all, None, &s).0), [1]);
        assert_eq!(at(&plan(&all, Some("B"), &s).0), [9]);
        // Undone once, it is not undone again, unless that was taken back.
        all.push(entry(3, "B", What::Undone { since: 0, on: true }));
        assert_eq!(at(&plan(&all, Some("B"), &s).0), Vec::<u16>::new());
        assert_eq!(at(&plan(&all, Some("A"), &s).0), [1]);
        all.push(entry(4, "B", What::Undone { since: 0, on: false }));
        assert_eq!(at(&plan(&all, Some("B"), &s).0), [9]);
    }

    #[test]
    fn times() {
        assert_eq!((length("90s"), length("2h"), length("3d")), (Ok(90), Ok(7200), Ok(259_200)));
        assert!(length("2").is_err() && length("").is_err() && length("xh").is_err() && length("9999999d").is_err() && length("5é").is_err());
    }
}
