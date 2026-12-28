//! Suspicious sand and gravel.

use crate::block_entity::Data;
use crate::item::Stack;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::ids::{Prop, entity};
use vs_data::{AIR, State, data, default_state};
use vs_net::nbt::Compound;

#[derive(Clone, Debug, Default)]
pub struct Brushed {
    count: i32,
    resets: i64,
    ready: i64,
    face: Option<Dir>,
    pub item: Stack,
    /// A loot table and its seed, for what is hidden inside.
    pub loot: Option<(String, i64)>,
}

impl Brushed {
    fn stage(&self) -> u8 {
        match self.count {
            0 => 0,
            1..3 => 1,
            3..6 => 2,
            _ => 3,
        }
    }

    pub fn nbt(&self) -> Compound {
        let mut c = Compound::new();
        if let Some(d) = self.face {
            c.set("hit_direction", d.id() as i32);
        }
        if !self.item.is_empty() {
            c.set("item", self.item.nbt());
        }
        c
    }
}

fn of(w: &mut World, p: BlockPos) -> Option<&mut Brushed> {
    match &mut w.block_entity(p)?.data {
        Data::Brushed(b) => Some(b),
        _ => None,
    }
}

/// The list of what may be hidden here, before anybody touched it.
pub fn hides(w: &mut World, p: BlockPos) -> Option<String> {
    of(w, p)?.loot.as_ref().map(|l| l.0.clone())
}

/// One stroke of the brush. Returns whether that was the last one.
pub fn stroke(w: &mut World, s: State, p: BlockPos, face: Dir) -> bool {
    let now = w.env.game_time;
    if let Some((table, seed)) = of(w, p).and_then(|b| b.loot.take()) {
        let item = w.hidden_loot(&table, seed, &crate::loot::Case { state: s, pos: p, ..Default::default() });
        if let Some(b) = of(w, p) {
            b.item = item;
        }
    }
    let Some(b) = of(w, p) else { return false };
    let face = *b.face.get_or_insert(face);
    b.resets = now + 40;
    if now < b.ready {
        return false;
    }
    b.ready = now + 10;
    let before = b.stage();
    b.count += 1;
    let after = b.stage();
    if b.count >= 10 {
        let mut item = std::mem::take(&mut b.item);
        if !item.is_empty() {
            let part = item.split(w.random(21) + 10);
            let q = p.rel(face);
            let height = data().entities[entity::ITEM as usize].height;
            let at = [q.x as f64 + 0.5, q.y as f64 + 0.5 + (height / 2.0) as f64, q.z as f64 + 0.5];
            w.drop_item(at, [0.0; 3], part, 0);
        }
        w.level_event(None, 3008, p, s.0 as i32);
        w.set_all(p, s.block_info().other("turnsInto").map_or(AIR, default_state));
        return true;
    }
    w.schedule(p, s.block(), 2);
    if before != after {
        w.set_all(p, s.with(Prop::Dusted, after));
    }
    false
}

/// `checkReset`: sand trickles back when nobody brushes.
pub fn settle(w: &mut World, s: State, p: BlockPos) {
    let now = w.env.game_time;
    let Some(b) = of(w, p) else { return };
    let before = b.stage();
    let mut after = before;
    if b.count != 0 && now >= b.resets {
        b.count = (b.count - 2).max(0);
        after = b.stage();
        b.resets = now + 4;
    }
    let done = b.count == 0;
    if done {
        (b.face, b.resets, b.ready) = (None, 0, 0);
    }
    if after != before {
        w.set_all(p, s.with(Prop::Dusted, after));
    }
    if !done {
        w.schedule(p, s.block(), 2);
    }
}

crate::saved!(Brushed { count, resets, ready, face, item });
