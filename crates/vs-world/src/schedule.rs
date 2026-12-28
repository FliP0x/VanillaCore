//! Scheduled ticks, stored with the chunk they belong to.

use rustc_hash::FxHashSet;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use vs_math::hash::BlockPos;

/// Lower runs first within one game tick.
pub mod priority {
    pub const EXTREMELY_HIGH: i8 = -3;
    pub const VERY_HIGH: i8 = -2;
    pub const HIGH: i8 = -1;
    pub const NORMAL: i8 = 0;
}

/// A tick of block or fluid `what`. Field order is the order of execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tick {
    pub time: i64,
    pub priority: i8,
    pub order: i64,
    /// Position inside the chunk.
    pub key: u32,
    pub what: u16,
}

#[derive(Clone, Debug, Default)]
pub struct TickQueue {
    heap: BinaryHeap<Reverse<Tick>>,
    present: FxHashSet<(u32, u16)>,
}

impl TickQueue {
    /// Adds a tick unless the same block already waits for one.
    pub fn add(&mut self, t: Tick) -> bool {
        let new = self.present.insert((t.key, t.what));
        if new {
            self.heap.push(Reverse(t));
        }
        new
    }

    pub fn has(&self, key: u32, what: u16) -> bool {
        self.present.contains(&(key, what))
    }

    pub fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }

    fn take_due(&mut self, now: i64) -> Option<Tick> {
        if self.heap.peek()?.0.time > now {
            return None;
        }
        let t = self.heap.pop()?.0;
        self.present.remove(&(t.key, t.what));
        Some(t)
    }

    /// Moves all ticks in time, for chunks that come from a file.
    pub fn shift(&mut self, by: i64) {
        self.heap = std::mem::take(&mut self.heap).into_iter().map(|Reverse(t)| Reverse(Tick { time: t.time + by, ..t })).collect();
    }

    pub fn iter(&self) -> impl Iterator<Item = &Tick> {
        self.heap.iter().map(|t| &t.0)
    }
}

/// Ticks picked for the current game tick, in order of execution.
#[derive(Debug, Default)]
pub struct Running {
    list: Vec<(i8, i64, BlockPos, u16)>,
    next: usize,
    /// Built only when a block asks whether it is about to tick.
    set: Option<FxHashSet<(BlockPos, u16)>>,
}

impl Running {
    /// Collects due ticks from one chunk. Returns how many.
    pub fn collect(&mut self, q: &mut TickQueue, now: i64, pos: impl Fn(u32) -> BlockPos) -> bool {
        let start = self.list.len();
        let mut late = false;
        while let Some(t) = q.take_due(now) {
            late |= t.time < now;
            self.list.push((t.priority, t.order, pos(t.key), t.what));
        }
        if late {
            // Mojang merges chunks by priority but keeps the older tick first inside a chunk. Raising the
            // later entries to the highest key seen so far makes one sort give the same order.
            let mut top = (i8::MIN, i64::MIN);
            for e in &mut self.list[start..] {
                top = top.max((e.0, e.1));
                (e.0, e.1) = top;
            }
        }
        self.list.len() > start
    }

    pub fn sort(&mut self) {
        self.list.sort_by_key(|e| (e.0, e.1));
    }

    pub fn pop(&mut self) -> Option<(BlockPos, u16)> {
        let Some(&(_, _, p, what)) = self.list.get(self.next) else {
            self.list.clear();
            self.next = 0;
            self.set = None;
            return None;
        };
        self.next += 1;
        if let Some(s) = &mut self.set {
            s.remove(&(p, what));
        }
        Some((p, what))
    }

    pub fn has(&mut self, p: BlockPos, what: u16) -> bool {
        if self.next >= self.list.len() {
            return false;
        }
        let rest = &self.list[self.next..];
        self.set.get_or_insert_with(|| rest.iter().map(|e| (e.2, e.3)).collect()).contains(&(p, what))
    }

    /// Takes back everything after the first `max` ticks.
    pub fn cut(&mut self, max: usize) -> Vec<(i8, i64, BlockPos, u16)> {
        if self.list.len() > max { self.list.split_off(max) } else { Vec::new() }
    }
}
