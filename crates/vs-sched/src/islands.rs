//! Groups loaded chunks into islands that cannot affect each other within a tick.

use std::collections::{HashSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

impl ChunkPos {
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }
}

/// Splits loaded chunks into connected groups. Chunks touching at a corner count as connected.
///
/// The result depends only on which chunks are loaded: every group is sorted, and the groups
/// are ordered by their first chunk.
pub fn find_islands(loaded: impl IntoIterator<Item = ChunkPos>) -> Vec<Vec<ChunkPos>> {
    let mut left: HashSet<ChunkPos> = loaded.into_iter().collect();
    let mut order: Vec<ChunkPos> = left.iter().copied().collect();
    order.sort_unstable();

    let mut islands = Vec::new();
    let mut queue = VecDeque::new();
    for start in order {
        if !left.remove(&start) {
            continue;
        }
        let mut island = Vec::new();
        queue.push_back(start);
        while let Some(c) = queue.pop_front() {
            island.push(c);
            for dx in -1..=1 {
                for dz in -1..=1 {
                    let n = ChunkPos::new(c.x.wrapping_add(dx), c.z.wrapping_add(dz));
                    if left.remove(&n) {
                        queue.push_back(n);
                    }
                }
            }
        }
        island.sort_unstable();
        islands.push(island);
    }
    islands
}

/// Creation order of a scheduled tick. It replaces Vanilla's per-dimension counter.
///
/// Within an island it sorts exactly like Vanilla's counter. After two islands merge, earlier
/// game ticks still sort first; ties between former islands need a second key such as position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CreationOrder(u64);

impl CreationOrder {
    const LOCAL_BITS: u32 = 24;

    pub fn new(game_tick: u64, local: u32) -> Self {
        assert!(local < 1 << Self::LOCAL_BITS, "too many scheduled ticks in one tick");
        assert!(game_tick < 1 << (64 - Self::LOCAL_BITS));
        Self(game_tick << Self::LOCAL_BITS | local as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_and_joins() {
        let c = ChunkPos::new;
        let far = find_islands([c(5, 5), c(0, 0), c(1, 1), c(0, 1)]);
        assert_eq!(far, vec![vec![c(0, 0), c(0, 1), c(1, 1)], vec![c(5, 5)]]);
        let bridge = [c(5, 5), c(0, 0), c(1, 1), c(2, 2), c(3, 3), c(4, 4)];
        assert_eq!(find_islands(bridge).len(), 1);
        assert!(find_islands([]).is_empty());
    }

    #[test]
    fn creation_order_follows_time_then_sequence() {
        let o = CreationOrder::new;
        assert!(o(1, 900) < o(2, 0) && o(2, 0) < o(2, 1));
    }
}
