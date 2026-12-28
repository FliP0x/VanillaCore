//! Block light and sky light.
//!
//! Follows Vanilla's rules, so the resulting levels are the same, but not its data structures. A change
//! reaches at most 15 blocks, so every run works on a fixed window of 3x3 chunks. Whether two shapes
//! block light between them is a table lookup.

use crate::chunk::Chunk;
use crate::pos::{Dir, MIN_Y, SECTIONS};
use std::sync::OnceLock;
use vs_data::{AIR, State, data};

/// Light reaches one section below and above the blocks.
pub const LIGHT_SECTIONS: usize = SECTIONS + 2;
const HEIGHT: i32 = LIGHT_SECTIONS as i32 * 16;
/// World height of the lowest light layer.
pub const LIGHT_MIN_Y: i32 = MIN_Y - 16;

/// Levels of one section, two per byte in network order.
#[derive(Clone, Debug, PartialEq)]
pub enum Levels {
    Uniform(u8),
    Data(Box<[u8; 2048]>),
}

impl Levels {
    #[inline]
    pub fn get(&self, i: usize) -> u8 {
        match self {
            Levels::Uniform(v) => *v,
            Levels::Data(d) => d[i >> 1 & 2047] >> ((i & 1) * 4) & 15,
        }
    }

    #[inline]
    pub fn set(&mut self, i: usize, v: u8) {
        if let Levels::Uniform(old) = *self {
            if old == v {
                return;
            }
            *self = Levels::Data(Box::new([old * 17; 2048]));
        }
        if let Levels::Data(d) = self {
            let b = &mut d[i >> 1 & 2047];
            let shift = (i & 1) * 4;
            *b = *b & !(15 << shift) | v << shift;
        }
    }

    /// Goes back to the short form if all levels are equal.
    pub fn compact(&mut self) {
        if let Levels::Data(d) = self
            && d[0] & 15 == d[0] >> 4
            && d.iter().all(|b| *b == d[0])
        {
            *self = Levels::Uniform(d[0] & 15);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Sky,
    Block,
}

/// Which shapes cover which part of a block face.
struct Faces {
    /// Face number by occlusion shape and direction. 0 covers nothing.
    of: Vec<[u8; 6]>,
    /// Whether two touching faces together cover everything.
    blocked: Vec<bool>,
    count: usize,
}

fn faces() -> &'static Faces {
    static FACES: OnceLock<Faces> = OnceLock::new();
    FACES.get_or_init(|| {
        let d = data();
        let mut masks: Vec<[u16; 16]> = vec![[0; 16]];
        let mut of = vec![[0u8; 6]; d.shapes.len()];
        let mut done = vec![false; d.shapes.len()];
        for s in (0..d.states.len()).map(|i| State(i as u16)).filter(|s| s.occludes() && s.light_shape()) {
            let id = s.info().occlusion as usize;
            if std::mem::replace(&mut done[id], true) {
                continue;
            }
            for dir in Dir::ALL {
                let axis = dir.axis() as usize;
                let (u, v) = [(1, 2), (0, 2), (0, 1)][axis];
                let mut mask = [0u16; 16];
                for b in &d.shapes[id] {
                    let touches = if dir.positive() { b[axis + 3] > 1.0 - 1e-7 } else { b[axis] < 1e-7 };
                    let px = |c: f64| (c * 16.0).round() as usize;
                    if touches {
                        for row in &mut mask[px(b[u])..px(b[u + 3])] {
                            (px(b[v])..px(b[v + 3])).for_each(|i| *row |= 1 << i);
                        }
                    }
                }
                let at = masks.iter().position(|m| *m == mask).unwrap_or_else(|| {
                    masks.push(mask);
                    masks.len() - 1
                });
                of[id][dir as usize] = at as u8;
            }
        }
        let count = masks.len();
        assert!(count <= 256, "more face shapes than fit a byte");
        let covers = |a: &[u16; 16], b: &[u16; 16]| a.iter().zip(b).all(|(a, b)| a | b == u16::MAX);
        let blocked = (0..count * count).map(|i| covers(&masks[i / count], &masks[i % count])).collect();
        Faces { of, blocked, count }
    })
}

impl Faces {
    #[inline]
    fn face(&self, s: State, d: Dir) -> usize {
        if s.light_shape() && s.occludes() { self.of[s.info().occlusion as usize][d as usize] as usize } else { 0 }
    }

    /// Whether light is stopped between `from` and its neighbor `to` in direction `d`.
    #[inline]
    fn blocks(&self, from: State, to: State, d: Dir) -> bool {
        let (a, b) = (self.face(from, d), self.face(to, d.opposite()));
        a | b != 0 && self.blocked[a * self.count + b]
    }

    /// Whether full sky light fails to pass straight down from `top` to `bottom`.
    #[inline]
    fn sky_stops(&self, top: State, bottom: State) -> bool {
        bottom.info().dampening != 0 || self.blocks(top, bottom, Dir::Down)
    }
}

/// Whether nothing gets through the block above, or between the two, to the surface below.
pub fn stops_down(top: State, bottom: State) -> bool {
    top.info().dampening >= 15 || faces().blocks(top, bottom, Dir::Down)
}

pub fn changes_light(a: State, b: State) -> bool {
    let (x, y) = (a.info(), b.info());
    x.dampening != y.dampening || x.light != y.light || a.light_shape() || b.light_shape()
}

/// The lowest height with unobstructed sky light in a column, or `NO_FLOOR` if it goes through the world.
pub const NO_FLOOR: i16 = MIN_Y as i16 - 1;

fn find_source(c: &Chunk, x: usize, z: usize, from: i32) -> i16 {
    let f = faces();
    let mut top = c.get(x, from, z);
    let mut y = from - 1;
    while y >= NO_FLOOR as i32 {
        if y >= MIN_Y && y & 15 == 15 && top.is_air() && c.section_at(y).is_empty() {
            y -= 16;
            continue;
        }
        let bottom = c.get(x, y, z);
        if f.sky_stops(top, bottom) {
            return (y + 1) as i16;
        }
        top = bottom;
        y -= 1;
    }
    NO_FLOOR
}

/// Position in the window with the level and directions still to visit, in one word:
/// x 6 bits, z 6 bits, y 9 bits, level 4 bits, directions 6 bits.
#[derive(Clone, Copy)]
struct Entry(u32);

#[derive(Clone, Copy, PartialEq)]
struct Node {
    x: i32,
    y: i32,
    z: i32,
}

const ALL_DIRS: u32 = 63;

impl Entry {
    #[inline]
    fn new(n: Node, level: u8, dirs: u32) -> Self {
        Self(n.x as u32 | (n.z as u32) << 6 | (n.y as u32) << 12 | (level as u32) << 21 | dirs << 25)
    }

    #[inline]
    fn node(self) -> Node {
        Node { x: (self.0 & 63) as i32, z: (self.0 >> 6 & 63) as i32, y: (self.0 >> 12 & 511) as i32 }
    }

    #[inline]
    fn level(self) -> u8 {
        (self.0 >> 21 & 15) as u8
    }
}

/// Reusable queues, so that updates do not allocate.
#[derive(Default)]
pub struct LightQueues {
    add: Vec<Entry>,
    remove: Vec<Entry>,
}

/// 3x3 chunks around a center. Missing ones stop light.
pub struct Window<'a> {
    pub chunks: [Option<&'a mut Chunk>; 9],
    pub queues: &'a mut LightQueues,
}

impl Window<'_> {
    fn has_sky(&self) -> bool {
        self.chunks.iter().flatten().next().is_none_or(|c| c.dimension.has_sky())
    }

    #[inline]
    fn chunk(&mut self, n: Node) -> Option<&mut Chunk> {
        self.chunks[((n.z >> 4) * 3 + (n.x >> 4)) as usize].as_deref_mut()
    }

    #[inline]
    fn state(&mut self, n: Node) -> State {
        self.chunk(n).map_or(AIR, |c| c.get(n.x as usize & 15, n.y + LIGHT_MIN_Y, n.z as usize & 15))
    }

    #[inline]
    fn level(&mut self, layer: Layer, n: Node) -> Option<u8> {
        let c = self.chunk(n)?;
        Some(c.levels(layer)[n.y as usize >> 4].get(cell(n)))
    }

    #[inline]
    fn put(&mut self, layer: Layer, n: Node, v: u8) {
        if let Some(c) = self.chunk(n) {
            let s = n.y as usize >> 4;
            c.levels_mut(layer)[s].set(cell(n), v);
            c.light_changed[layer as usize] |= 1 << s;
        }
    }

    /// Updates light after blocks changed. Positions are relative to the window: 16 to 31 is the center
    /// chunk, and `y` counts from `LIGHT_MIN_Y`.
    pub fn blocks_changed(&mut self, changed: &[(i32, i32, i32)]) {
        for &(x, y, z) in changed {
            let n = Node { x, y: y - LIGHT_MIN_Y, z };
            let s = self.state(n);
            let (old, new) = (self.level(Layer::Block, n).unwrap_or(0), s.info().light);
            if new < old {
                self.put(Layer::Block, n, 0);
                self.queues.remove.push(Entry::new(n, old, ALL_DIRS));
            } else {
                // Level 1 removes nothing, but asks all neighbors to send their light again.
                self.queues.remove.push(Entry::new(n, 1, ALL_DIRS));
            }
            if new > 0 {
                self.put(Layer::Block, n, new);
                self.queues.add.push(Entry::new(n, new, ALL_DIRS));
            }
        }
        self.run(Layer::Block);
        if !self.has_sky() {
            return;
        }
        for &(x, y, z) in changed {
            self.sky_changed(Node { x, y: y - LIGHT_MIN_Y, z });
        }
        self.run(Layer::Sky);
    }

    fn sky_changed(&mut self, n: Node) {
        let y = n.y + LIGHT_MIN_Y;
        let (lx, lz) = (n.x as usize & 15, n.z as usize & 15);
        let Some(c) = self.chunk(n) else { return };
        let column = lz << 4 | lx;
        let old = c.sky_floor[column];
        let mut floor = old;
        if y + 1 >= old as i32 {
            let f = faces();
            let (above, here, below) = (c.get(lx, y + 1, lz), c.get(lx, y, lz), c.get(lx, y - 1, lz));
            if f.sky_stops(above, here) {
                floor = floor.max((y + 1) as i16);
            } else if f.sky_stops(here, below) {
                floor = if old as i32 <= y + 1 { y as i16 } else { old };
            } else if old as i32 == y + 1 || old as i32 == y {
                floor = find_source(c, lx, lz, y - 1);
            }
            c.sky_floor[column] = floor;
        }
        let row = |y: i16| (y as i32 - LIGHT_MIN_Y).max(0);
        // The columns below the lowest block belong to the light section under the world.
        let row = |y: i16| if y == NO_FLOOR { 0 } else { row(y) };
        for y in (row(old)..row(floor)).rev() {
            let m = Node { y, ..n };
            self.put(Layer::Sky, m, 0);
            self.queues.remove.push(Entry::new(m, 15, ALL_DIRS));
        }
        for y in row(floor)..row(old) {
            let m = Node { y, ..n };
            // Whatever was here came from the side and is never brighter than the sky.
            self.put(Layer::Sky, m, 15);
            self.queues.add.push(Entry::new(m, 15, ALL_DIRS));
        }
        if n.y >= row(floor) {
            self.queues.remove.push(Entry::new(n, 15, ALL_DIRS));
            self.queues.add.push(Entry::new(n, 15, ALL_DIRS));
        } else {
            let level = self.level(Layer::Sky, n).unwrap_or(0);
            self.put(Layer::Sky, n, 0);
            self.queues.remove.push(Entry::new(n, level.max(1), ALL_DIRS));
        }
    }

    /// Exchanges light between the center chunk and its loaded neighbors.
    pub fn join_edges(&mut self) {
        for layer in [Layer::Sky, Layer::Block] {
            if layer == Layer::Sky && !self.has_sky() {
                continue;
            }
            for d in Dir::HORIZONTAL {
                let (dx, _, dz) = d.offset();
                for s in 0..LIGHT_SECTIONS {
                    let side = [self.chunks[4].as_ref(), self.chunks[(4 + dz * 3 + dx) as usize].as_ref()]
                        .map(|c| c.map(|c| &c.levels(layer)[s]));
                    let [Some(ours), Some(theirs)] = side else { continue };
                    if let (Levels::Uniform(a), Levels::Uniform(b)) = (ours, theirs)
                        && a.abs_diff(*b) <= 1
                    {
                        continue;
                    }
                    for i in 0..256 {
                        let (along, up) = (i & 15, i >> 4);
                        let edge = |c: i32| if c > 0 { 15 } else { 0 };
                        let (x, z) = if dx != 0 { (edge(dx), along) } else { (along, edge(dz)) };
                        let a = Node { x: 16 + x, y: s as i32 * 16 + up, z: 16 + z };
                        let b = Node { x: a.x + dx, y: a.y, z: a.z + dz };
                        let (la, lb) = (self.level(layer, a).unwrap_or(0), self.level(layer, b).unwrap_or(0));
                        if la > lb + 1 {
                            self.queues.add.push(Entry::new(a, la, 1 << d as u32));
                        } else if lb > la + 1 {
                            self.queues.add.push(Entry::new(b, lb, 1 << d.opposite() as u32));
                        }
                    }
                }
            }
            self.run(layer);
        }
    }

    /// Removes light that lost its source, then spreads what is left.
    fn run(&mut self, layer: Layer) {
        let f = faces();
        let mut at = 0;
        while at < self.queues.remove.len() {
            let e = self.queues.remove[at];
            at += 1;
            let n = e.node();
            for d in Dir::ALL {
                if e.0 >> (25 + d as u32) & 1 == 0 {
                    continue;
                }
                let Some(to) = step(n, d) else { continue };
                let Some(level) = self.level(layer, to) else { continue };
                if level == 0 {
                    continue;
                }
                let back = d.opposite() as u32;
                if level < e.level() {
                    self.put(layer, to, 0);
                    self.queues.remove.push(Entry::new(to, level, ALL_DIRS & !(1 << back)));
                    if layer == Layer::Block {
                        let own = self.state(to).info().light;
                        if own > 0 {
                            self.put(layer, to, own);
                            self.queues.add.push(Entry::new(to, own, ALL_DIRS));
                        }
                    }
                } else {
                    self.queues.add.push(Entry::new(to, level, 1 << back));
                }
            }
        }
        self.queues.remove.clear();
        at = 0;
        while at < self.queues.add.len() {
            let e = self.queues.add[at];
            at += 1;
            let (n, level) = (e.node(), e.level());
            if level <= 1 || self.level(layer, n) != Some(level) {
                continue;
            }
            let from = self.state(n);
            for d in Dir::ALL {
                if e.0 >> (25 + d as u32) & 1 == 0 {
                    continue;
                }
                let Some(to) = step(n, d) else { continue };
                let Some(have) = self.level(layer, to) else { continue };
                if level <= have + 1 {
                    continue;
                }
                let state = self.state(to);
                let new = level.saturating_sub(state.info().dampening.max(1));
                if new > have && !f.blocks(from, state, d) {
                    self.put(layer, to, new);
                    self.queues.add.push(Entry::new(to, new, ALL_DIRS & !(1 << d.opposite() as u32)));
                }
            }
        }
        self.queues.add.clear();
    }
}

#[inline]
fn cell(n: Node) -> usize {
    crate::section::index(n.x as usize & 15, n.y as usize & 15, n.z as usize & 15)
}

#[inline]
fn step(n: Node, d: Dir) -> Option<Node> {
    let (x, y, z) = d.offset();
    let to = Node { x: n.x + x, y: n.y + y, z: n.z + z };
    ((0..48).contains(&to.x) && (0..48).contains(&to.z) && (0..HEIGHT).contains(&to.y)).then_some(to)
}

/// Lights a chunk on its own. Can run on any thread before the chunk joins the world.
pub fn light_alone(c: &mut Chunk, queues: &mut LightQueues) {
    if c.dimension.has_sky() {
        sky_alone(c, queues);
    } else {
        c.sky_light.fill(Levels::Uniform(0));
    }
    c.block_light.fill(Levels::Uniform(0));
    let mut sources = Vec::new();
    for s in 0..SECTIONS {
        if c.sections[s].may_contain(|st| st.info().light > 0) {
            for i in 0..4096 {
                let light = c.sections[s].get(i).info().light;
                if light > 0 {
                    let n = Node { x: 16 + (i & 15) as i32, y: (s as i32 + 1) * 16 + (i >> 8) as i32, z: 16 + (i >> 4 & 15) as i32 };
                    sources.push((n, light));
                }
            }
        }
    }
    let mut w = Window { chunks: [const { None }; 9], queues };
    w.chunks[4] = Some(c);
    for (n, light) in sources {
        w.put(Layer::Block, n, light);
        w.queues.add.push(Entry::new(n, light, ALL_DIRS));
    }
    w.run(Layer::Block);
    if let Some(c) = w.chunks[4].take() {
        c.sky_light.iter_mut().chain(&mut c.block_light).for_each(Levels::compact);
    }
}

fn sky_alone(c: &mut Chunk, queues: &mut LightQueues) {
    for z in 0..16 {
        for x in 0..16 {
            c.sky_floor[z << 4 | x] = find_source(c, x, z, crate::pos::MAX_Y);
        }
    }
    let highest = c.sky_floor.iter().copied().max().unwrap_or(NO_FLOOR) as i32;
    for s in 0..LIGHT_SECTIONS {
        let bottom = LIGHT_MIN_Y + s as i32 * 16;
        c.sky_light[s] = Levels::Uniform(if bottom >= highest { 15 } else { 0 });
    }
    let mut w = Window { chunks: [const { None }; 9], queues };
    let floors = c.sky_floor.clone();
    w.chunks[4] = Some(c);
    let floor = |x: i32, z: i32| -> i32 {
        if !(0..16).contains(&x) || !(0..16).contains(&z) {
            return 0;
        }
        let y = floors[(z << 4 | x) as usize];
        if y == NO_FLOOR { 0 } else { y as i32 - LIGHT_MIN_Y }
    };
    let top = (highest - LIGHT_MIN_Y + 15) >> 4 << 4;
    for z in 0..16 {
        for x in 0..16 {
            let own = floor(x, z);
            let side = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().map(|(a, b)| floor(x + a, z + b)).max().unwrap_or(0);
            for y in own..top.max(own) {
                w.put(Layer::Sky, Node { x: 16 + x, y, z: 16 + z }, 15);
            }
            // Only cells next to a darker column, and the lowest one, have anywhere to spread to.
            for y in own..side.max(own + 1).min(HEIGHT) {
                w.queues.add.push(Entry::new(Node { x: 16 + x, y, z: 16 + z }, 15, ALL_DIRS));
            }
        }
    }
    w.run(Layer::Sky);
}
