//! The world border: each dimension has its own.

use crate::geo::{Aabb, V3};
use crate::pos::{BlockPos, ChunkPos, PosExt};
use vs_data::ids::play_out;
use vs_net::Writer;

pub const WIDEST: f64 = 5.999997e7f32 as f64;
/// `getAbsoluteMaxWorldSize`.
const EDGE: f64 = 29_999_984.0;
const BIT: f64 = 1.0e-5f32 as f64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    x: f64,
    z: f64,
    /// Damage for each block that somebody is further outside than `safe`.
    pub damage: f64,
    pub safe: f64,
    pub warn_blocks: i32,
    pub warn_time: i32,
    size: f64,
    /// Where it is moving to, for how many more ticks, and from where it set out how many ticks ago in all.
    to: f64,
    left: i64,
    from: f64,
    over: i64,
    /// West, north, east, south.
    sides: [f64; 4],
}

crate::saved!(Border { x, z, damage, safe, warn_blocks, warn_time, size, to, left });

impl Default for Border {
    fn default() -> Self {
        let mut b = Self { x: 0.0, z: 0.0, damage: 0.2, safe: 5.0, warn_blocks: 5, warn_time: 300, size: WIDEST, to: WIDEST, left: 0, from: WIDEST, over: 0, sides: [0.0; 4] };
        b.settle();
        b
    }
}

impl Border {
    fn settle(&mut self) {
        let h = self.size / 2.0;
        self.sides = [self.x - h, self.z - h, self.x + h, self.z + h].map(|v| v.clamp(-EDGE, EDGE));
    }

    /// Goes on from what the file says.
    pub fn resume(&mut self) {
        (self.from, self.over) = (self.size, self.left);
        self.settle();
    }

    /// Moves on. Returns whether it has arrived just now, with from where and for how long it went.
    pub fn tick(&mut self) -> Option<(f64, f64, i64)> {
        if self.left <= 0 {
            return None;
        }
        self.left -= 1;
        let part = (self.over - self.left) as f64 / self.over as f64;
        self.size = if part < 1.0 { self.from + part * (self.to - self.from) } else { self.to };
        self.settle();
        (self.left == 0).then_some((self.from, self.to, self.over))
    }

    pub fn center(&self) -> [f64; 2] {
        [self.x, self.z]
    }

    pub fn set_center(&mut self, x: f64, z: f64) {
        (self.x, self.z) = (x, z);
        self.settle();
    }

    pub fn size(&self) -> f64 {
        self.size
    }

    pub fn left(&self) -> i64 {
        self.left
    }

    pub fn resize(&mut self, to: f64, ticks: i64) {
        (self.from, self.to, self.left, self.over) = (self.size, to, ticks, ticks);
        if ticks <= 0 {
            self.size = to;
        }
        self.settle();
    }

    #[inline]
    fn holds(&self, x: f64, z: f64, margin: f64) -> bool {
        let [w, n, e, s] = self.sides;
        x >= w - margin && x < e + margin && z >= n - margin && z < s + margin
    }

    #[inline]
    pub fn has(&self, p: BlockPos) -> bool {
        self.holds(p.x as f64, p.z as f64, 0.0)
    }

    pub fn has_chunk(&self, c: ChunkPos) -> bool {
        let p = BlockPos::new(c.x * 16, 0, c.z * 16);
        self.has(p) && self.has(p.add(15, 0, 15))
    }

    pub fn has_point(&self, p: V3) -> bool {
        self.holds(p[0], p[2], 0.0)
    }

    pub fn has_box(&self, b: &Aabb) -> bool {
        self.holds(b[0], b[2], 0.0) && self.holds(b[3] - BIT, b[5] - BIT, 0.0)
    }

    /// How far it is to the nearest side. Outside, this is negative.
    pub fn distance(&self, x: f64, z: f64) -> f64 {
        let [w, n, e, s] = self.sides;
        (x - w).min(e - x).min(z - n).min(s - z)
    }

    pub fn clamp_block(&self, p: BlockPos) -> BlockPos {
        crate::pos::block_at(self.clamp(p.corner()))
    }

    pub fn clamp(&self, p: V3) -> V3 {
        let [w, n, e, s] = self.sides;
        // Java's `clamp` would complain about a border without any width, which there is none of.
        [p[0].max(w).min(e - BIT), p[1], p[2].max(n).min(s - BIT)]
    }

    /// `isInsideCloseToBorder`: whether the border is a wall for somebody at `x` and `z` who moves within the box.
    /// Whoever is outside already can walk through it.
    #[inline]
    pub fn is_wall(&self, [x, z]: [f64; 2], b: &Aabb) -> bool {
        let wide = (b[3] - b[0]).max(b[5] - b[2]).max(1.0);
        self.distance(x, z) < wide * 2.0 && self.holds(x, z, wide)
    }

    /// Everything outside, to whole blocks.
    pub fn walls(&self) -> [Aabb; 4] {
        const FAR: f64 = f64::INFINITY;
        let [w, n, e, s] = self.sides;
        let (w, n, e, s) = (w.floor(), n.floor(), e.ceil(), s.ceil());
        [[-FAR, -FAR, -FAR, w, FAR, FAR], [e, -FAR, -FAR, FAR, FAR, FAR], [-FAR, -FAR, -FAR, FAR, FAR, n], [-FAR, -FAR, s, FAR, FAR, FAR]]
    }

    // ---- what clients hear ----

    pub fn all(&self) -> Writer {
        let mut w = Writer::packet(play_out::INITIALIZE_BORDER);
        w.f64(self.x).f64(self.z).f64(self.size).f64(self.to).varlong(self.left).varint(EDGE as i32).varint(self.warn_blocks).varint(self.warn_time);
        w
    }

    pub fn told_center(&self) -> Writer {
        let mut w = Writer::packet(play_out::SET_BORDER_CENTER);
        w.f64(self.x).f64(self.z);
        w
    }

    pub fn told_size(&self) -> Writer {
        if self.left > 0 {
            let mut w = Writer::packet(play_out::SET_BORDER_LERP_SIZE);
            w.f64(self.size).f64(self.to).varlong(self.left);
            return w;
        }
        let mut w = Writer::packet(play_out::SET_BORDER_SIZE);
        w.f64(self.to);
        w
    }

    pub fn told_warning(&self, time: bool) -> Writer {
        let mut w = Writer::packet(if time { play_out::SET_BORDER_WARNING_DELAY } else { play_out::SET_BORDER_WARNING_DISTANCE });
        w.varint(if time { self.warn_time } else { self.warn_blocks });
        w
    }
}

#[test]
fn shrinks_and_holds() {
    let mut b = Border::default();
    assert!(b.has(BlockPos::new(29_999_983, 0, 0)) && !b.has(BlockPos::new(29_999_984, 0, 0)));
    b.set_center(10.0, -4.0);
    b.resize(20.0, 0);
    assert!(b.has(BlockPos::new(0, 0, 5)) && !b.has(BlockPos::new(20, 0, 5)) && !b.has(BlockPos::new(0, 0, 6)));
    assert_eq!((b.distance(1.0, 0.0), b.distance(-3.0, 0.0)), (1.0, -3.0));
    assert!(b.has_box(&[19.0, 0.0, 0.0, 20.0, 1.0, 1.0]) && !b.has_box(&[19.5, 0.0, 0.0, 20.5, 1.0, 1.0]));
    b.resize(10.0, 4);
    b.tick();
    assert_eq!((b.size(), b.left()), (17.5, 3));
    // A restart in between changes nothing.
    b.resume();
    (0..3).for_each(|_| _ = b.tick());
    assert_eq!((b.size(), b.left(), b.distance(10.0, -4.0)), (10.0, 0, 5.0));
    let near = [4.0, 0.0, -4.0, 5.0, 1.0, -3.0];
    assert!(b.is_wall([5.5, -4.0], &near) && !b.is_wall([10.0, -4.0], &near) && !b.is_wall([0.0, -4.0], &near) && !b.is_wall([f64::NAN; 2], &near));
}
