//! Places mobs look for: work blocks, beds, bells, hives. Every chunk keeps a short list of its own, so a search
//! reads a few entries per chunk instead of blocks.

use crate::chunk::Chunk;
use crate::geo::V3;
use crate::pos::{BlockPos, ChunkPos, MIN_Y, PosExt};
use crate::world::World;
use std::sync::OnceLock;
use vs_data::{State, data};

pub const HOME: u8 = 13;
pub const BELL: u8 = 14;
pub const HIVE: u8 = 15;
pub const NEST: u8 = 16;
pub const PORTAL: u8 = 17;
/// Work blocks have the numbers 0 to 12: profession minus one, without the nitwit.
pub const JOBS: u32 = (1 << HOME) - 1;
pub const NOTHING: u8 = 0xff;

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub at: BlockPos,
    pub kind: u8,
    pub taken: u8,
}

impl Point {
    fn most(&self) -> u8 {
        match self.kind {
            0..=HOME => 1,
            BELL => 32,
            _ => 0,
        }
    }

    pub fn free(&self) -> bool {
        self.taken < self.most()
    }
}

static KINDS: OnceLock<Vec<u8>> = OnceLock::new();

/// The kind of place a block is, or `NOTHING`.
#[inline]
pub fn kind(s: State) -> u8 {
    KINDS.get_or_init(table)[s.0 as usize]
}

fn table() -> Vec<u8> {
    use vs_data::ids::Prop;
    (0..data().states.len())
        .map(|i| {
            let s = State(i as u16);
            let name = s.block_info().name.trim_start_matches("minecraft:");
            match name {
                "blast_furnace" => 0,
                "smoker" => 1,
                "cartography_table" => 2,
                "brewing_stand" => 3,
                "composter" => 4,
                "barrel" => 5,
                "fletching_table" => 6,
                "cauldron" | "water_cauldron" | "lava_cauldron" | "powder_snow_cauldron" => 7,
                "lectern" => 8,
                "stonecutter" => 9,
                "loom" => 10,
                "smithing_table" => 11,
                "grindstone" => 12,
                "bell" => BELL,
                "beehive" => HIVE,
                "bee_nest" => NEST,
                "nether_portal" => PORTAL,
                _ if name.ends_with("_bed") && s.with(Prop::Part, 0) == s => HOME,
                _ => NOTHING,
            }
        })
        .collect()
}

impl Chunk {
    /// Called for every block that changes.
    #[inline]
    pub fn point_changed(&mut self, at: BlockPos, old: State, new: State) {
        let (a, b) = (kind(old), kind(new));
        if a != b {
            self.points.retain(|p| p.at != at);
            if b != NOTHING {
                self.points.push(Point { at, kind: b, taken: 0 });
            }
        }
    }

    /// Lists the places of a chunk whose blocks were filled in directly.
    pub fn find_points(&mut self) {
        self.points.clear();
        for (n, s) in self.sections.iter().enumerate() {
            if s.is_empty() || !s.may_contain(|s| kind(s) != NOTHING) {
                continue;
            }
            for i in 0..4096usize {
                let k = kind(s.get(i));
                if k != NOTHING {
                    let at = BlockPos::new(self.pos.x * 16 + (i & 15) as i32, MIN_Y + n as i32 * 16 + (i >> 8) as i32, self.pos.z * 16 + (i >> 4 & 15) as i32);
                    self.points.push(Point { at, kind: k, taken: 0 });
                }
            }
        }
    }
}

impl World {
    /// Places of some kinds within a distance, nearest first.
    pub fn points(&self, from: BlockPos, far: i32, kinds: u32) -> Vec<(i64, Point)> {
        let mut out = Vec::new();
        for x in from.x - far >> 4..=from.x + far >> 4 {
            for z in from.z - far >> 4..=from.z + far >> 4 {
                let Some(c) = self.chunks.get(&ChunkPos { x, z }) else { continue };
                for p in c.points.iter().filter(|p| kinds >> p.kind & 1 != 0) {
                    let d = [p.at.x - from.x, p.at.y - from.y, p.at.z - from.z].map(|d| d as i64);
                    let d = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                    if d <= far as i64 * far as i64 {
                        out.push((d, *p));
                    }
                }
            }
        }
        out.sort_by_key(|p| p.0);
        out
    }

    pub fn point(&self, at: BlockPos) -> Option<Point> {
        self.chunk(at)?.points.iter().find(|p| p.at == at).copied()
    }

    fn point_mut(&mut self, at: BlockPos) -> Option<&mut Point> {
        self.chunks.get_mut(&at.chunk())?.points.iter_mut().find(|p| p.at == at)
    }

    /// Takes one of the seats of a place.
    pub fn take_point(&mut self, at: BlockPos) -> bool {
        self.point_mut(at).is_some_and(|p| {
            let ok = p.free();
            p.taken += ok as u8;
            ok
        })
    }

    pub fn release_point(&mut self, at: BlockPos) {
        if let Some(p) = self.point_mut(at) {
            p.taken = p.taken.saturating_sub(1);
        }
    }
}

/// `closerToCenterThan`.
pub fn near(at: BlockPos, pos: V3, far: f64) -> bool {
    crate::geo::dist2(at.center(), pos) < far * far
}
