//! Drawing pieces of structures. Pieces count from their own corner and know the way they face; what is drawn
//! outside of the chunk being made is left out before any work is done for it.

use super::{Area, Site};
use crate::blocks::container;
use crate::entity::mob::Why;
use crate::feature::cave::turn_chest;
use crate::feature::template::{Mirror, Template, Way, mirrored, turned};
use crate::block_entity::Data;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU16, Ordering};
use vs_data::ids::{Prop, block};
use vs_data::{AIR, State, data, default_state};
use vs_math::random::{RandomSource, WorldgenRandom};
use vs_net::nbt::Compound;

/// A block state by its name in commands. It is looked up only once.
macro_rules! st {
    ($name:literal) => {{
        static S: std::sync::LazyLock<vs_data::State> =
            std::sync::LazyLock::new(|| crate::feature::template::state_of($name).unwrap_or_else(|| panic!("no block {}", $name)));
        *S
    }};
}
pub(super) use st;

/// Blocks as they look in pieces that face south, west and east. 0 stands for one not asked for yet.
static TURNED: LazyLock<Vec<[AtomicU16; 3]>> = LazyLock::new(|| (0..data().states.len()).map(|_| Default::default()).collect());

/// A block of a piece that is drawn facing north, for one that faces another way.
pub fn facing(s: State, way: Dir) -> State {
    let (i, mirror, turns) = match way {
        Dir::South => (0, Mirror::LeftRight, 0),
        Dir::West => (1, Mirror::LeftRight, 1),
        Dir::East => (2, Mirror::None, 1),
        _ => return s,
    };
    let slot = &TURNED[s.0 as usize][i];
    match slot.load(Ordering::Relaxed) {
        0 => {
            let new = turned(mirrored(s, mirror), turns);
            slot.store(new.0 + 1, Ordering::Relaxed);
            new
        }
        n => State(n - 1),
    }
}

/// `BoundingBox.orientBox`.
pub fn ahead([x, y, z]: [i32; 3], [dx, dy, dz]: [i32; 3], [wide, high, deep]: [i32; 3], d: Dir) -> Area {
    let (y0, y1) = (y + dy, y + dy + high - 1);
    match d {
        Dir::North => Area { low: [x + dx, y0, z - deep + 1 + dz], high: [x + wide - 1 + dx, y1, z + dz] },
        Dir::West => Area { low: [x - deep + 1 + dz, y0, z + dx], high: [x + dz, y1, z + wide - 1 + dx] },
        Dir::East => Area { low: [x + dz, y0, z + dx], high: [x + deep - 1 + dz, y1, z + wide - 1 + dx] },
        _ => Area { low: [x + dx, y0, z + dz], high: [x + wide - 1 + dx, y1, z + deep - 1 + dz] },
    }
}

/// `StructurePiece.makeBoundingBox`.
pub fn standing([x, y, z]: [i32; 3], [wide, high, deep]: [i32; 3], d: Dir) -> Area {
    let (a, b) = if d.axis() == 2 { (wide, deep) } else { (deep, wide) };
    Area { low: [x, y, z], high: [x + a - 1, y + high - 1, z + b - 1] }
}

pub fn random_way(r: &mut impl RandomSource) -> Dir {
    Dir::HORIZONTAL[r.next_int_bounded(4) as usize]
}

/// Picks a block; the flag tells whether it is on the outside of its box.
pub type Pick = fn(&mut WorldgenRandom, bool) -> State;

/// What structures may push out of the way.
pub fn gives_way(s: State) -> bool {
    s.is_air() || liquid(s) || matches!(s.block(), block::GLOW_LICHEN | block::SEAGRASS | block::TALL_SEAGRASS)
}

pub fn liquid(s: State) -> bool {
    s.is_liquid_block() || s.is(block::BUBBLE_COLUMN)
}

fn settles_later(s: State) -> bool {
    use block::*;
    matches!(
        s.block(),
        NETHER_BRICK_FENCE | TORCH | WALL_TORCH | OAK_FENCE | SPRUCE_FENCE | DARK_OAK_FENCE | PALE_OAK_FENCE | ACACIA_FENCE | BIRCH_FENCE | JUNGLE_FENCE
            | LADDER | IRON_BARS
    )
}

/// Where a place of a piece is in the world.
pub fn spot(own: &Area, way: Option<Dir>, x: i32, y: i32, z: i32) -> BlockPos {
    let (a, b) = (&own.low, &own.high);
    match way {
        None => BlockPos::new(x, y, z),
        Some(Dir::North) => BlockPos::new(a[0] + x, a[1] + y, b[2] - z),
        Some(Dir::West) => BlockPos::new(b[0] - z, a[1] + y, a[2] + x),
        Some(Dir::East) => BlockPos::new(a[0] + z, a[1] + y, a[2] + x),
        _ => BlockPos::new(a[0] + x, a[1] + y, a[2] + z),
    }
}

pub struct Brush<'a, 'w> {
    pub s: &'a mut Site<'w>,
    pub own: Area,
    way: Option<Dir>,
    /// What is within the chunk, counted like the piece does.
    pub(super) low: [i32; 3],
    pub(super) high: [i32; 3],
    /// Blocks that must stay.
    pub spare: Option<fn(State) -> bool>,
}

/// A box from the lower to the upper corner.
pub type Span = [i32; 6];

impl<'a, 'w> Brush<'a, 'w> {
    /// Without a direction, places are those of the world.
    pub fn new(s: &'a mut Site<'w>, own: Area, way: Option<Dir>) -> Self {
        let mut b = Self { own, way, low: [0; 3], high: [0; 3], spare: None, s };
        let (a, y) = (b.s.area, if way.is_some() { own.low[1] } else { 0 });
        let ((x0, x1), (z0, z1)) = match way {
            None => ((a.low[0], a.high[0]), (a.low[2], a.high[2])),
            Some(Dir::North) => ((a.low[0] - own.low[0], a.high[0] - own.low[0]), (own.high[2] - a.high[2], own.high[2] - a.low[2])),
            Some(Dir::West) => ((a.low[2] - own.low[2], a.high[2] - own.low[2]), (own.high[0] - a.high[0], own.high[0] - a.low[0])),
            Some(Dir::East) => ((a.low[2] - own.low[2], a.high[2] - own.low[2]), (a.low[0] - own.low[0], a.high[0] - own.low[0])),
            _ => ((a.low[0] - own.low[0], a.high[0] - own.low[0]), (a.low[2] - own.low[2], a.high[2] - own.low[2])),
        };
        (b.low, b.high) = ([x0, a.low[1] - y, z0], [x1, a.high[1] - y, z1]);
        b
    }

    pub fn at(&self, x: i32, y: i32, z: i32) -> BlockPos {
        spot(&self.own, self.way, x, y, z)
    }

    pub fn inside(&self, x: i32, y: i32, z: i32) -> bool {
        let p = [x, y, z];
        (0..3).all(|i| self.low[i] <= p[i] && p[i] <= self.high[i])
    }

    /// Air for places outside of the chunk.
    pub fn get(&self, x: i32, y: i32, z: i32) -> State {
        if self.inside(x, y, z) { self.s.w.get(self.at(x, y, z)) } else { AIR }
    }

    fn turn(&self, s: State) -> State {
        self.way.map_or(s, |d| facing(s, d))
    }

    /// Places a block that is turned already and inside of the chunk.
    pub(super) fn set(&mut self, s: State, p: BlockPos) {
        if self.spare.is_some_and(|f| f(self.s.w.get(p))) {
            return;
        }
        self.s.w.set(p, s, flag::CLIENTS);
        if s.has_fluid() {
            self.s.w.schedule_fluid(p, s.info().fluid, 0);
        }
        if settles_later(s) {
            self.s.w.mark(p);
        }
    }

    pub fn put(&mut self, s: State, x: i32, y: i32, z: i32) {
        if self.inside(x, y, z) {
            self.set(self.turn(s), self.at(x, y, z));
        }
    }

    /// Places a block now and then.
    pub fn maybe(&mut self, chance: f32, s: State, x: i32, y: i32, z: i32) {
        if self.s.r.next_float() < chance {
            self.put(s, x, y, z);
        }
    }

    pub(super) fn cells(&mut self, [x0, y0, z0, x1, y1, z1]: Span, mut f: impl FnMut(&mut Self, i32, i32, i32)) {
        let (l, h) = (self.low, self.high);
        for y in y0.max(l[1])..=y1.min(h[1]) {
            for x in x0.max(l[0])..=x1.min(h[0]) {
                for z in z0.max(l[2])..=z1.min(h[2]) {
                    f(self, x, y, z);
                }
            }
        }
    }

    pub fn fill(&mut self, s: State, to: Span) {
        let s = self.turn(s);
        self.cells(to, |b, x, y, z| b.set(s, b.at(x, y, z)));
    }

    pub fn clear(&mut self, to: Span) {
        self.fill(AIR, to);
    }

    /// Replaces everything but air.
    pub fn over(&mut self, s: State, to: Span) {
        let s = self.turn(s);
        self.cells(to, |b, x, y, z| {
            let p = b.at(x, y, z);
            if !b.s.w.get(p).is_air() {
                b.set(s, p);
            }
        });
    }

    /// A box of one block filled with another.
    pub fn shell(&mut self, edge: State, inner: State, to: Span) {
        let (edge, inner) = (self.turn(edge), self.turn(inner));
        self.cells(to, |b, x, y, z| {
            let e = on_edge(&to, x, y, z);
            b.set(if e { edge } else { inner }, b.at(x, y, z));
        });
    }

    /// A box of random blocks.
    pub fn mix(&mut self, pick: Pick, to: Span) {
        let [x0, y0, z0, x1, y1, z1] = to;
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    let s = pick(self.s.r, on_edge(&to, x, y, z));
                    self.put(s, x, y, z);
                }
            }
        }
    }

    /// The same, but air stays.
    pub fn mix_over(&mut self, pick: Pick, to: Span) {
        self.cells(to, |b, x, y, z| {
            let p = b.at(x, y, z);
            if !b.s.w.get(p).is_air() {
                let s = pick(b.s.r, on_edge(&to, x, y, z));
                b.set(b.turn(s), p);
            }
        });
    }

    /// Fills a box in part. `under`: only below ground.
    pub fn sprinkle(&mut self, chance: f32, edge: State, inner: State, to: Span, under: bool) {
        let [x0, y0, z0, x1, y1, z1] = to;
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if self.s.r.next_float() <= chance && (!under || self.covered(x, y, z)) {
                        self.put(if on_edge(&to, x, y, z) { edge } else { inner }, x, y, z);
                    }
                }
            }
        }
    }

    /// `generateUpperHalfSphere`.
    pub fn dome(&mut self, s: State, to: Span) {
        let [x0, y0, z0, x1, y1, z1] = to;
        let (wide, high, deep) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32, (z1 - z0 + 1) as f32);
        let (cx, cz) = (x0 as f32 + wide / 2.0, z0 as f32 + deep / 2.0);
        self.cells(to, |b, x, y, z| {
            let (dx, dy, dz) = ((x as f32 - cx) / (wide * 0.5), (y - y0) as f32 / high, (z as f32 - cz) / (deep * 0.5));
            if dx * dx + dy * dy + dz * dz <= 1.05 {
                b.set(s, b.at(x, y, z));
            }
        });
    }

    /// Whether the place above is within the chunk and below ground.
    pub fn covered(&self, x: i32, y: i32, z: i32) -> bool {
        let p = self.at(x, y + 1, z);
        self.inside(x, y + 1, z) && p.y < self.s.w.bare_height(true, p)
    }

    /// Fills down to the ground.
    pub fn column(&mut self, s: State, x: i32, y: i32, z: i32) {
        if !self.inside(x, y, z) {
            return;
        }
        let mut p = self.at(x, y, z);
        while gives_way(self.s.w.get(p)) && p.y > self.s.w.low() + 1 {
            self.s.w.set(p, s, flag::CLIENTS);
            p.y -= 1;
        }
    }

    pub fn chest(&mut self, table: &str, x: i32, y: i32, z: i32) {
        if self.inside(x, y, z) {
            chest(self.s, self.at(x, y, z), table);
        }
    }

    pub fn dispenser(&mut self, table: &str, s: State, x: i32, y: i32, z: i32) {
        if self.inside(x, y, z) && !self.get(x, y, z).is(block::DISPENSER) {
            self.put(s, x, y, z);
            let p = self.at(x, y, z);
            container::set_loot(self.s.w, self.s.r, p, table);
        }
    }

    pub fn spawner(&mut self, kind: u16, x: i32, y: i32, z: i32) {
        let p = self.at(x, y, z);
        self.s.w.set(p, default_state(block::SPAWNER), flag::CLIENTS);
        if let Some(e) = self.s.w.block_entity(p)
            && let Data::Spawner(s) = &mut e.data
        {
            s.kind = Some(kind);
        }
    }
}

fn on_edge([x0, y0, z0, x1, y1, z1]: &Span, x: i32, y: i32, z: i32) -> bool {
    y == *y0 || y == *y1 || x == *x0 || x == *x1 || z == *z0 || z == *z1
}

/// `StructurePiece.createChest`, at a place inside of the chunk.
pub fn chest(s: &mut Site, p: BlockPos, table: &str) {
    if !s.w.get(p).is(block::CHEST) {
        let new = turn_chest(s.w, p, default_state(block::CHEST));
        s.w.set(p, new, flag::CLIENTS);
        container::set_loot(s.w, s.r, p, table);
    }
}

/// Puts a mob into the world being made.
pub fn dweller(s: &mut Site, kind: u16, at: [f64; 3]) {
    let mut c = Compound::new();
    c.set("id", format!("minecraft:{}", data().entities[kind as usize].name).as_str());
    c.set("PersistenceRequired", true);
    c.set(WHY, Why::Structure as i8);
    s.w.born(c, at, 0.0);
}

/// Mobs with this mark still have to be dressed and so on.
pub const WHY: &str = "vc:why";

/// Places a template as a piece: `TemplateStructurePiece.postProcess`. `note` hears about its markers.
pub fn stamp(s: &mut Site, t: &Template, at: BlockPos, mut way: Way, mut note: impl FnMut(&mut Site, &str, BlockPos)) {
    way.bounds = way.bounds.or(Some(s.area.corners()));
    way.start = Some(s.start);
    way.seeded = true;
    if !t.place(s.w, s.r, at, &way, flag::CLIENTS) {
        return;
    }
    let area = Area::of(way.bounds.unwrap_or_default());
    for (p, name) in &t.notes {
        let v = crate::feature::template::moved(*p, way.mirror, way.turns, way.pivot);
        let q = at.add(v.x, v.y, v.z);
        if area.has(q) {
            note(s, name, q);
        }
    }
    for (p, state) in t.leftovers() {
        let v = crate::feature::template::moved(p, way.mirror, way.turns, way.pivot);
        let q = at.add(v.x, v.y, v.z);
        if area.has(q) {
            s.w.set(q, state, flag::ALL);
        }
    }
}

/// Whether water already stands here.
pub fn in_water(s: &Site, p: BlockPos) -> bool {
    s.w.get(p).is_water_source() || s.w.get(p).is(block::WATER) || s.w.get(p).on(Prop::Waterlogged)
}
