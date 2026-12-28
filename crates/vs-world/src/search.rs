//! Looking for things in the containers on one's own land.

use crate::game::Game;
use crate::item::Stack;
use crate::pos::BlockPos;
use crate::save::store::{Kind, Store};
use rustc_hash::FxHashMap;
use std::sync::{Arc, mpsc};
use vs_data::{Dimension, data};
use vs_net::nbt::{Compound, Nbt};
use vs_sched::pool::Priority;

/// A container and what is in it, by the numbers of the items.
pub struct Found {
    pub world: Dimension,
    pub at: BlockPos,
    /// Such as `chest`.
    pub kind: String,
    pub items: Vec<(u16, i32)>,
}

/// Counts a saved item, together with what is inside of it.
fn count(c: &Compound, times: i32, depth: u8, into: &mut FxHashMap<u16, i32>) {
    let Some(id) = c.str("id").and_then(|n| data().item_id(n.trim_start_matches("minecraft:"))) else { return };
    let n = (c.int("count").unwrap_or(1) as i32).clamp(0, 9999).saturating_mul(times);
    let sum = into.entry(id).or_default();
    *sum = sum.saturating_add(n);
    if depth == 0 {
        return;
    }
    let Some(parts) = c.compound("components") else { return };
    for k in ["minecraft:container", "minecraft:bundle_contents"] {
        for i in parts.list(k).iter().filter_map(Nbt::as_compound) {
            count(i.compound("item").unwrap_or(i), n, depth - 1, into);
        }
    }
}

fn found(world: Dimension, at: BlockPos, kind: &str, items: impl Iterator<Item = Compound>) -> Option<Found> {
    let mut all = FxHashMap::default();
    items.for_each(|i| count(&i, 1, 3, &mut all));
    let mut items: Vec<_> = all.into_iter().filter(|i| i.1 > 0).collect();
    items.sort_unstable();
    (!items.is_empty()).then(|| Found { world, at, kind: kind.trim_start_matches("minecraft:").to_owned(), items })
}

/// What a chunk on the disk has.
fn on_disk(store: &Store, d: Dimension, c: crate::pos::ChunkPos) -> Vec<Found> {
    let Ok(Some(n)) = store.read(d, Kind::Blocks, c) else { return Vec::new() };
    let one = |b: &Nbt| {
        let b = b.as_compound()?;
        let at = BlockPos::new(b.int("x")? as i32, b.int("y")? as i32, b.int("z")? as i32);
        found(d, at, b.str("id")?, b.list("Items").iter().filter_map(|i| i.as_compound().cloned()))
    };
    n.list("block_entities").iter().filter_map(one).collect()
}

impl Game {
    /// Everything on the land of `who`. What is loaded comes at once, the rest through the channel.
    pub(crate) fn search_land(&mut self, who: u128) -> (Vec<Found>, Option<mpsc::Receiver<Vec<Found>>>) {
        let mut out = Vec::new();
        let mut far = Vec::new();
        for (d, c) in self.land.chunks_of(who) {
            let Some(chunk) = self.islands().find(|w| w.env.dimension == d).and_then(|_| self.islands().filter(|w| w.env.dimension == d).find_map(|w| w.chunks.get(&c))) else {
                far.push((d, c));
                continue;
            };
            for (k, e) in &chunk.entities {
                let Some(i) = e.data.items() else { continue };
                let kind = crate::block_entity::type_of(e.state).map_or("", |t| data().entries("block_entity_type")[t as usize].as_str());
                out.extend(found(d, chunk.unkey(*k), kind, i.slots.iter().filter(|s| !s.is_empty()).map(Stack::nbt)));
            }
        }
        let Some(store) = self.store().filter(|_| !far.is_empty()) else { return (out, None) };
        let (to, rest) = mpsc::channel();
        let store: Arc<Store> = store;
        self.pool.submit(Priority::Background, move || _ = to.send(far.into_iter().flat_map(|(d, c)| on_disk(&store, d, c)).collect()));
        (out, Some(rest))
    }
}
