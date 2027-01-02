pub use vs_math::hash::BlockPos;
pub use vs_sched::islands::ChunkPos;

/// Lowest block layer of the overworld.
pub const MIN_Y: i32 = -64;
/// One above the highest block layer.
pub const MAX_Y: i32 = 320;
pub const SECTIONS: usize = ((MAX_Y - MIN_Y) / 16) as usize;

/// The six directions, numbered as on the network and in `vs_data::ids::val`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Dir {
    #[default]
    Down,
    Up,
    North,
    South,
    West,
    East,
}

use Dir::*;

impl Dir {
    /// Declaration order, used by most of Mojang's loops.
    pub const ALL: [Dir; 6] = [Down, Up, North, South, West, East];
    /// `Direction.Plane.HORIZONTAL`.
    pub const HORIZONTAL: [Dir; 4] = [North, East, South, West];
    /// `BlockBehaviour.UPDATE_SHAPE_ORDER`.
    pub const SHAPE_ORDER: [Dir; 6] = [West, East, North, South, Down, Up];
    /// `NeighborUpdater.UPDATE_ORDER`.
    pub const UPDATE_ORDER: [Dir; 6] = [West, East, Down, Up, North, South];

    pub fn name(self) -> &'static str {
        ["down", "up", "north", "south", "west", "east"][self as usize]
    }

    #[inline]
    pub const fn from_id(id: u8) -> Dir {
        Self::ALL[(id % 6) as usize]
    }

    #[inline]
    pub const fn id(self) -> u8 {
        self as u8
    }

    #[inline]
    pub const fn opposite(self) -> Dir {
        Self::from_id(self as u8 ^ 1)
    }

    #[inline]
    pub const fn offset(self) -> (i32, i32, i32) {
        match self {
            Down => (0, -1, 0),
            Up => (0, 1, 0),
            North => (0, 0, -1),
            South => (0, 0, 1),
            West => (-1, 0, 0),
            East => (1, 0, 0),
        }
    }

    #[inline]
    pub const fn is_horizontal(self) -> bool {
        self as u8 >= 2
    }

    /// 0 for x, 1 for y, 2 for z.
    #[inline]
    pub const fn axis(self) -> u8 {
        match self {
            Down | Up => 1,
            North | South => 2,
            West | East => 0,
        }
    }

    /// Whether it points towards larger coordinates.
    #[inline]
    pub const fn positive(self) -> bool {
        self as u8 & 1 == 1
    }

    pub const fn of_axis(axis: u8, positive: bool) -> Dir {
        match (axis, positive) {
            (0, false) => West,
            (0, true) => East,
            (1, false) => Down,
            (1, true) => Up,
            (_, false) => North,
            (_, true) => South,
        }
    }

    /// Quarter turn clockwise, seen from above. Vertical directions stay.
    pub const fn clockwise(self) -> Dir {
        match self {
            North => East,
            East => South,
            South => West,
            West => North,
            d => d,
        }
    }

    pub const fn counter_clockwise(self) -> Dir {
        self.clockwise().opposite_horizontal()
    }

    const fn opposite_horizontal(self) -> Dir {
        if self.is_horizontal() { self.opposite() } else { self }
    }

    /// Data value of a horizontal direction: south 0, west 1, north 2, east 3.
    pub const fn quarter(self) -> i32 {
        match self {
            South => 0,
            West => 1,
            North => 2,
            East => 3,
            _ => -1,
        }
    }

    pub const fn from_quarter(q: i32) -> Dir {
        [South, West, North, East][(q & 3) as usize]
    }

    /// `Direction.fromYRot`.
    pub fn from_yaw(yaw: f32) -> Dir {
        Self::from_quarter((yaw as f64 / 90.0 + 0.5).floor() as i32)
    }

    pub const fn yaw(self) -> f32 {
        (self.quarter() & 3) as f32 * 90.0
    }
}

/// Moving around the block grid.
pub trait PosExt: Copy {
    fn rel(self, d: Dir) -> Self;
    fn rel_n(self, d: Dir, n: i32) -> Self;
    fn add(self, x: i32, y: i32, z: i32) -> Self;
    fn chunk(self) -> ChunkPos;
    fn center(self) -> [f64; 3];
    fn corner(self) -> [f64; 3];
    /// The middle of the bottom.
    fn foot(self) -> [f64; 3];
    /// The packed form used on the network and in save files.
    fn pack(self) -> i64;
}

impl PosExt for BlockPos {
    #[inline]
    fn rel(self, d: Dir) -> Self {
        self.rel_n(d, 1)
    }

    #[inline]
    fn rel_n(self, d: Dir, n: i32) -> Self {
        let (x, y, z) = d.offset();
        self.add(x * n, y * n, z * n)
    }

    #[inline]
    fn add(self, x: i32, y: i32, z: i32) -> Self {
        BlockPos::new(self.x + x, self.y + y, self.z + z)
    }

    #[inline]
    fn chunk(self) -> ChunkPos {
        ChunkPos::new(self.x >> 4, self.z >> 4)
    }

    fn center(self) -> [f64; 3] {
        [self.x as f64 + 0.5, self.y as f64 + 0.5, self.z as f64 + 0.5]
    }

    fn corner(self) -> [f64; 3] {
        [self.x as f64, self.y as f64, self.z as f64]
    }

    fn foot(self) -> [f64; 3] {
        [self.x as f64 + 0.5, self.y as f64, self.z as f64 + 0.5]
    }

    fn pack(self) -> i64 {
        (self.x as i64 & 0x3FF_FFFF) << 38 | (self.z as i64 & 0x3FF_FFFF) << 12 | (self.y as i64 & 0xFFF)
    }
}

pub fn block_at(v: [f64; 3]) -> BlockPos {
    BlockPos::new(v[0].floor() as i32, v[1].floor() as i32, v[2].floor() as i32)
}
