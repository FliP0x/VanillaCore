//! Portals: ways to other dimensions, and gateways within the End.
//!
//! Islands only report who wants to leave. The journey itself happens between ticks, as soon as the chunks on the
//! other side are there. Mojang's server stands still while it makes them; here the traveller waits alone.

use crate::rare::{self, Rare};
use vs_plugin::kit::{Event, On, Spot};
use crate::advance::Feat;
use crate::blocks::full_collision;
use crate::chunk::{Chunk, Height};
use crate::entity::{Body, Entity, Pose};
use crate::game::{Game, game_event};
use crate::geo::{Aabb, V3, add, dist2, scale, sub};
use crate::nursery::Nursery;
use crate::player::Home;
use crate::pos::{BlockPos, ChunkPos, Dir, PosExt};
use crate::structure::Structures;
use crate::update::flag;
use crate::world::World;
use rustc_hash::FxHashMap;
use std::sync::Arc;
use vs_data::ids::{BlockTag, Kind, Prop, block, entity, play_out, sound, val};
use vs_data::{Dimension, State, default_state};
use vs_math::random::LegacyRandom;
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

/// How long chunks at the end of a portal stay awake.
const AWAKE: i64 = 300;
/// How long chunks are kept for somebody who is about to leave.
const EXPECTED: i64 = 200;
/// Travellers whose chunks do not arrive in this time stay where they are.
const PATIENCE: i64 = 1200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Nether,
    End,
    Gateway,
}

/// `PortalProcessor`: an entity inside a portal.
#[derive(Clone, Copy, Debug)]
pub struct Passage {
    way: Way,
    entry: BlockPos,
    time: i32,
    inside: bool,
}

/// What an island reports.
pub struct Trip {
    id: i32,
    way: Way,
    entry: BlockPos,
    /// Otherwise somebody is only about to go, and the other side can be made ready.
    now: bool,
    /// The traveller itself, if something else becomes of it here.
    copy: Option<Compound>,
}

pub struct Journey {
    trip: Trip,
    from: Dimension,
    since: i64,
}

/// Where a journey ends.
enum Goal {
    /// At a Nether portal, or at one that has to be built around here.
    Portal(BlockPos),
    Build(BlockPos),
    Platform,
    /// At the world's spawn point.
    Spawn,
    /// Where the player comes back after death.
    Home,
    Gateway(BlockPos),
    Nowhere,
}

/// Chunks that are missing: the middle and how far around it.
type Missing = (Dimension, ChunkPos, i32);

/// Somebody who picked a place on the map and goes there as soon as it is loaded.
pub(crate) struct Leap {
    pub who: i32,
    pub to: Dimension,
    pub x: i32,
    pub z: i32,
    /// Heights they would like best.
    pub low: i32,
    pub high: i32,
}

/// What belongs to one dimension.
pub struct Realm {
    pub nursery: Nursery,
    pub structures: Option<Arc<Structures>>,
    /// Portal blocks in chunks that are not loaded.
    portals: FxHashMap<ChunkPos, Vec<BlockPos>>,
    /// Chunks something came to, and until when they stay awake.
    tickets: Vec<(ChunkPos, i32, i64)>,
    /// The same with how far around them.
    pub awake: Arc<Vec<(ChunkPos, i32)>>,
    /// Chunks somebody will need soon.
    expected: Vec<(ChunkPos, i32, i64)>,
}

impl Realm {
    pub fn new(nursery: Nursery, structures: Option<Arc<Structures>>, portals: &[i32]) -> Self {
        let mut all: FxHashMap<ChunkPos, Vec<BlockPos>> = FxHashMap::default();
        for p in portals.chunks_exact(3) {
            let p = BlockPos::new(p[0], p[1], p[2]);
            all.entry(p.chunk()).or_default().push(p);
        }
        Self { nursery, structures, portals: all, tickets: Vec::new(), awake: Arc::default(), expected: Vec::new() }
    }

    /// Remembers the portals of a chunk that comes or goes.
    pub fn learn(&mut self, c: &Chunk) {
        let list = portals_in(c);
        if list.is_empty() {
            self.portals.remove(&c.pos);
        } else {
            self.portals.insert(c.pos, list);
        }
    }

    pub fn views(&self) -> impl Iterator<Item = (ChunkPos, i32)> {
        self.tickets.iter().map(|t| (t.0, t.1 + 1 + (t.1 > 1) as i32)).chain(self.expected.iter().map(|e| (e.0, e.1)))
    }

    /// Chunks that stay loaded for good, because a command said so.
    pub fn kept(&self) -> impl Iterator<Item = ChunkPos> {
        self.tickets.iter().filter(|t| t.2 == i64::MAX).map(|t| t.0)
    }

    fn expect(&mut self, c: ChunkPos, r: i32, until: i64) -> bool {
        if let Some(e) = self.expected.iter_mut().find(|e| (e.0, e.1) == (c, r)) {
            e.2 = e.2.max(until);
            return false;
        }
        self.expected.push((c, r, until));
        true
    }
}

/// The place in the other dimension that belongs to one in the Overworld or the Nether.
fn opposite(to: Dimension, at: V3) -> BlockPos {
    const EDGE: f64 = 29_999_983.0;
    let f = if to == Dimension::Nether { 0.125 } else { 8.0 };
    let near = |v: f64| (v * f).clamp(-EDGE, EDGE).floor() as i32;
    BlockPos::new(near(at[0]), at[1].floor() as i32, near(at[2]))
}

fn portals_in(c: &Chunk) -> Vec<BlockPos> {
    c.points.iter().filter(|p| p.kind == crate::points::PORTAL).map(|p| p.at).collect()
}

impl Entity {
    /// `canUsePortal`.
    fn may_leave(&self) -> bool {
        if self.removed || self.is_dead() || self.vehicle.is_some() {
            return false;
        }
        match self.kind {
            entity::ENDER_DRAGON | entity::WITHER | entity::FISHING_BOBBER => false,
            entity::CREAKING => !matches!(&self.body, Body::Mob(m) if m.home.is_some()),
            _ => self.living.as_ref().is_none_or(|l| l.sleeping.is_none()),
        }
    }

    /// `setAsInsidePortal`: the entity touches a portal.
    pub fn enter_portal(&mut self, w: &mut World, way: Way, p: BlockPos) {
        if !self.may_leave() || self.away {
            return;
        }
        if !w.rare_ok(Some(&mut *self), Rare::Portal, |w, e| Event { block: rare::at(w, p).block, screen: format!("{way:?}"), ..e.map_or_else(rare::some, rare::about) }) {
            return;
        }
        if self.portal_wait > 0 {
            self.portal_wait = self.portal_delay(w);
            return;
        }
        match &mut self.passage {
            Some(s) if s.way == way => {
                if !s.inside {
                    (s.entry, s.inside) = (p, true);
                }
            }
            s => *s = Some(Passage { way, entry: p, time: 0, inside: true }),
        }
    }

    /// `getDimensionChangingDelay`.
    pub(crate) fn portal_delay(&self, w: &World) -> i32 {
        let guided = || self.riders.first().and_then(|r| w.entities.get(*r)).is_some_and(|r| r.player().is_some());
        match &self.body {
            Body::Player(_) | Body::Vehicle(_) => 10,
            Body::Shot(_) => 2,
            _ if guided() => 10,
            _ => 300,
        }
    }

    /// `handlePortal`. Returns whether the entity leaves now.
    pub fn handle_portal(&mut self, w: &mut World) -> bool {
        self.portal_wait = (self.portal_wait - 1).max(0);
        let Some(mut s) = self.passage else { return false };
        if !s.inside {
            s.time = (s.time - 4).max(0);
            self.passage = (s.time > 0).then_some(s);
            return false;
        }
        s.inside = false;
        if !self.may_leave() {
            self.passage = Some(s);
            return false;
        }
        let needs = match (&self.body, s.way) {
            (Body::Player(p), Way::Nether) if p.mode.invulnerable() => w.env.rules.portal_delay_creative.max(0),
            (Body::Player(_), Way::Nether) => w.env.rules.portal_delay.max(0),
            _ => 0,
        };
        s.time += 1;
        self.passage = Some(s);
        let now = s.time > needs;
        if now {
            self.portal_wait = self.portal_delay(w);
            let to_nether = s.way == Way::Nether && w.env.dimension.kind() != Dimension::Nether;
            if to_nether && !w.env.rules.enter_nether {
                return false;
            }
            // Players have `On::Teleport`.
            if self.player().is_none() && !w.rare_ok(Some(&mut *self), Rare::MobPortal, |_, e| Event { screen: format!("{:?}", s.way).to_lowercase(), ..e.map_or_else(rare::some, rare::about) }) {
                return false;
            }
        }
        if now || s.time == 1 {
            w.trips.push(Trip { id: self.id, way: s.way, entry: s.entry, now, copy: None });
            self.away |= now;
        }
        now
    }

    /// Sends a falling block to the End or back while what it does here goes on. Sand and gravel are doubled that
    /// way, which Mojang keeps on purpose.
    pub fn leave_a_copy(&mut self, w: &mut World) {
        let copy = crate::save::entity::save(w, self);
        if let Some(t) = w.trips.last_mut().filter(|t| t.id == self.id && t.way == Way::End) {
            t.copy = copy;
            self.away = false;
        }
    }
}

/// A rectangle of portal blocks: the lowest corner, the direction it extends to, width and height.
#[derive(Clone, Copy, Debug)]
struct Opening {
    corner: BlockPos,
    along: Dir,
    width: i32,
    height: i32,
}

/// `BlockUtil.getLargestRectangleAround`, for the portal block at `at`.
fn opening(w: &World, at: BlockPos) -> Opening {
    const MOST: i32 = 21;
    let s = w.get(at);
    let along = if s.val(Prop::Axis) == val::X { Dir::East } else { Dir::South };
    let reach = |p: BlockPos, d: Dir, most: i32| (1..=most).take_while(|i| w.get(p.rel_n(d, *i)) == s).count() as i32;
    // How far each column reaches down and up from the row of `at`.
    let mut columns = vec![(reach(at, Dir::Down, MOST), reach(at, Dir::Up, MOST))];
    let (left, right) = (reach(at, along.opposite(), MOST), reach(at, along, MOST));
    for i in 1..=left {
        let (down, up) = columns[0];
        let p = at.rel_n(along, -i);
        columns.insert(0, (reach(p, Dir::Down, down), reach(p, Dir::Up, up)));
    }
    for i in 1..=right {
        let (down, up) = columns[columns.len() - 1];
        let p = at.rel_n(along, i);
        columns.push((reach(p, Dir::Down, down), reach(p, Dir::Up, up)));
    }
    let middle = columns[left as usize].0;
    let (mut best, mut size) = ((0, 0, 0, 0), 0);
    for row in (0..=middle).rev() {
        let heights: Vec<i32> = columns.iter().map(|(down, up)| if (middle - down..=middle + up).contains(&row) { middle + up + 1 - row } else { 0 }).collect();
        let (start, end, height) = widest(&heights);
        if (end - start) * height > size {
            size = (end - start) * height;
            best = (start, row, end - start, height);
        }
    }
    Opening { corner: at.rel_n(along, best.0 - left).add(0, best.1 - middle, 0), along, width: best.2, height: best.3 }
}

/// `getMaxRectangleLocation`: the largest rectangle under a skyline, as start, end and height.
fn widest(columns: &[i32]) -> (i32, i32, i32) {
    let mut best = (0, 0, 0);
    let mut open = vec![0usize];
    for i in 1..=columns.len() {
        let height = columns.get(i).copied().unwrap_or(0);
        while let Some(top) = open.last().map(|t| columns[*t]) {
            if height >= top {
                open.push(i);
                break;
            }
            open.pop();
            let start = open.last().map_or(0, |t| t + 1) as i32;
            if top * (i as i32 - start) > best.2 * (best.1 - best.0) {
                best = (start, i as i32, top);
            }
        }
        if open.is_empty() {
            open.push(i);
        }
    }
    best
}

/// `PortalShape.getRelativePosition`: how far along, how far up, and how far off the middle of the portal.
fn relative(e: &Entity, o: &Opening) -> V3 {
    let a = if o.along == Dir::East { 0 } else { 2 };
    let corner = o.corner.corner();
    let (wide, high) = (o.width as f64 - e.width as f64, o.height as f64 - e.height as f64);
    let right = if wide > 0.0 { ((e.pos[a] - corner[a] - e.width as f64 / 2.0) / wide).clamp(0.0, 1.0) } else { 0.5 };
    let up = if high > 0.0 { ((e.pos[1] - corner[1]) / high).clamp(0.0, 1.0) } else { 0.0 };
    [right, up, e.pos[2 - a] - (corner[2 - a] + 0.5)]
}

/// `PortalForcer.createPortal`. Returns the lowest corner of the opening.
fn build(w: &mut World, origin: BlockPos, axis: u8) -> BlockPos {
    let right = if axis == val::X { Dir::East } else { Dir::South };
    let deep = right.clockwise();
    let top = w.high().min(w.low() + w.env.dimension.land_height()) - 1;
    let free = |w: &World, p: BlockPos| {
        let s = w.get(p);
        s.replaceable() && !s.has_fluid()
    };
    let fits = |w: &World, p: BlockPos, aside: i32| {
        (-1..3).all(|x| {
            (-1..4).all(|y| {
                let q = p.rel_n(right, x).rel_n(deep, aside).add(0, y, 0);
                if y < 0 { w.get(q).solid() } else { free(w, q) }
            })
        })
    };
    let near = |p: BlockPos| {
        let d = [p.x - origin.x, p.y - origin.y, p.z - origin.z].map(|d| d as i64);
        d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
    };
    let (mut full, mut partial): (Option<(i64, BlockPos)>, Option<(i64, BlockPos)>) = (None, None);
    for (x, z) in spiral(16) {
        let column = origin.add(x, 0, z);
        if !w.env.border().has(column) || !w.env.border().has(column.rel(right)) {
            continue;
        }
        let mut y = top.min(w.height(Height::MotionBlocking, column));
        while y >= w.low() {
            let at = |y| BlockPos::new(column.x, y, column.z);
            if free(w, at(y)) {
                let first = y;
                while y > w.low() && free(w, at(y - 1)) {
                    y -= 1;
                }
                let gap = first - y;
                if y + 4 <= top && (gap <= 0 || gap >= 3) {
                    let p = at(y);
                    let d = near(p);
                    let closer = |b: &Option<(i64, BlockPos)>| b.is_none_or(|b| b.0 > d);
                    // Looking is what takes time, so it is left out where nothing can come of it.
                    if (closer(&full) || full.is_none() && closer(&partial)) && fits(w, p, 0) {
                        if closer(&full) && fits(w, p, -1) && fits(w, p, 1) {
                            full = Some((d, p));
                        }
                        if full.is_none() && closer(&partial) {
                            partial = Some((d, p));
                        }
                    }
                }
            }
            y -= 1;
        }
    }
    let at = match full.or(partial) {
        Some((_, p)) => p,
        None => {
            let y = origin.y.clamp((w.low() + 1).max(70), top - 9);
            let p = w.env.border().clamp_block(BlockPos::new(origin.x, y, origin.z).rel_n(right, -1));
            for aside in -1..2 {
                for x in 0..2 {
                    for y in -1..3 {
                        let b = if y < 0 { block::OBSIDIAN } else { block::AIR };
                        w.set_all(p.rel_n(right, x).rel_n(deep, aside).add(0, y, 0), default_state(b));
                    }
                }
            }
            p
        }
    };
    for x in -1..3 {
        for y in -1..4 {
            if x == -1 || x == 2 || y == -1 || y == 3 {
                w.set_all(at.rel_n(right, x).add(0, y, 0), default_state(block::OBSIDIAN));
            }
        }
    }
    let s = default_state(block::NETHER_PORTAL).with(Prop::Axis, axis);
    for x in 0..2 {
        for y in 0..3 {
            w.set(at.rel_n(right, x).add(0, y, 0), s, flag::CLIENTS | flag::NO_SHAPES);
        }
    }
    at
}

/// `BlockPos.spiralAround`, first to the east and then to the south: offsets from the middle.
fn spiral(radius: i32) -> Vec<(i32, i32)> {
    let mut out = vec![(0, 0)];
    let turns = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let (mut x, mut z) = (0, 0);
    // Legs of 1, 1, 2, 2, 3, 3 and so on, and the last one completes the square.
    for leg in 0..radius * 4 + 1 {
        let (dx, dz) = turns[leg as usize % 4];
        let n = if leg == radius * 4 { radius * 2 } else { leg / 2 + 1 };
        for _ in 0..n {
            (x, z) = (x + dx, z + dz);
            out.push((x, z));
        }
    }
    out
}

impl World {
    /// `findCollisionFreePosition`: the nearest place where an entity fits, up to a block higher.
    fn free_place(&self, at: V3, (wide, high): (f64, f64)) -> V3 {
        if wide > 4.0 || high > 4.0 {
            return at;
        }
        const BIT: f64 = 1.0e-6;
        let middle = [at[0], at[1] + high / 2.0, at[2]];
        let half = [wide / 2.0, high / 2.0, wide / 2.0];
        let room: Aabb = [
            middle[0] - half[0] - BIT, middle[1] - BIT, middle[2] - half[2] - BIT,
            middle[0] + half[0] + BIT, middle[1] + 1.0 + BIT, middle[2] + half[2] + BIT,
        ];
        let search: Aabb = std::array::from_fn(|i| if i < 3 { room[i] - half[i] * 2.0 } else { room[i] + half[i - 3] * 2.0 });
        // Where the middle must not be: every block grown by half the entity.
        let mut walls = Vec::new();
        for p in crate::entity::physics::blocks_in(&search) {
            self.solid_parts(self.get(p), p, crate::entity::physics::Mover3::NOBODY, &mut walls);
        }
        for b in &mut walls {
            for i in 0..3 {
                b[i] -= half[i];
                b[i + 3] += half[i];
            }
        }
        // The walls cut the room into cells that are either free or not.
        let cuts: [Vec<f64>; 3] = std::array::from_fn(|i| {
            let mut c = vec![room[i], room[i + 3]];
            c.extend(walls.iter().flat_map(|b| [b[i], b[i + 3]]).filter(|v| *v > room[i] && *v < room[i + 3]));
            c.sort_unstable_by(f64::total_cmp);
            c.dedup_by(|a, b| *a - *b < 1.0e-7);
            c
        });
        let mut best: Option<(f64, V3)> = None;
        for x in cuts[0].windows(2) {
            for y in cuts[1].windows(2) {
                for z in cuts[2].windows(2) {
                    let cell = [x, y, z];
                    let mid = cell.map(|c| (c[0] + c[1]) / 2.0);
                    if walls.iter().any(|b| (0..3).all(|i| b[i] < mid[i] && mid[i] < b[i + 3])) {
                        continue;
                    }
                    let p: V3 = std::array::from_fn(|i| middle[i].clamp(cell[i][0], cell[i][1]));
                    let d = dist2(p, middle);
                    if best.is_none_or(|b| b.0 > d) {
                        best = Some((d, p));
                    }
                }
            }
        }
        best.map_or(at, |(_, p)| [p[0], p[1] - high / 2.0, p[2]])
    }

    /// `findTallestBlock`.
    fn tallest(&self, around: BlockPos, far: i32, bedrock: bool) -> BlockPos {
        let mut best: Option<BlockPos> = None;
        for x in -far..=far {
            for z in -far..=far {
                if x == 0 && z == 0 && !bedrock {
                    continue;
                }
                let low = best.map_or(self.low(), |b| b.y);
                let column = around.add(x, 0, z);
                let found = (low + 1..self.high()).rev().map(|y| BlockPos::new(column.x, y, column.z)).find(|p| {
                    let s = self.get(*p);
                    full_collision(s) && (bedrock || !s.is(block::BEDROCK))
                });
                best = found.or(best);
            }
        }
        best.unwrap_or(around)
    }
}

/// `findValidSpawnInChunk`.
fn landing(c: &Chunk) -> Option<BlockPos> {
    let top = (0..c.sections.len()).rev().find(|s| !c.sections[*s].is_empty()).map_or(30, |s| crate::pos::MIN_Y + s as i32 * 16 + 15);
    let mut best: Option<(f64, BlockPos)> = None;
    // Mojang goes through x first, then y, then z.
    for z in 0..16 {
        for y in 30..=top {
            for x in 0..16 {
                if !c.get(x, y, z).is(block::END_STONE) || full_collision(c.get(x, y + 1, z)) || full_collision(c.get(x, y + 2, z)) {
                    continue;
                }
                let p = BlockPos::new(c.pos.x * 16 + x as i32, y, c.pos.z * 16 + z as i32);
                let d = dist2(p.center(), [0.0; 3]);
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, p));
                }
            }
        }
    }
    best.map(|b| b.1)
}

/// Turns a movement along with whoever makes it.
fn turned(v: V3, by: f32) -> V3 {
    let a = -by * (std::f32::consts::PI / 180.0);
    let (sin, cos) = (vs_math::mth::sin(a as f64) as f64, vs_math::mth::cos(a as f64) as f64);
    [v[0] * cos + v[2] * sin, v[1], v[2] * cos - v[0] * sin]
}

/// Bits of `Relative`: both angles and the movement stay as the client has them.
const KEEP_ALL: i32 = 0x1F8;
/// The same without the direction.
const KEEP_SPEED: i32 = 0x1F0;

/// The end of a journey: where to, and how much everybody turns.
struct Arrival {
    to: Dimension,
    at: V3,
    turn: f32,
    ticket: BlockPos,
    /// What a client keeps of its movement and direction: `KEEP_ALL`, `KEEP_SPEED` or nothing.
    keep: i32,
}

impl Game {
    /// All portal blocks a dimension knows of, also those in chunks that are not loaded, for the disk.
    pub(crate) fn known_portals(&self) -> Compound {
        let mut out = Compound::new();
        for d in Dimension::all() {
            let mut all: Vec<BlockPos> = Vec::new();
            for w in self.islands().filter(|w| w.env.dimension == d) {
                all.extend(w.chunks.values().flat_map(|c| portals_in(c)));
            }
            for (c, list) in &self.realms[d.i()].portals {
                if !self.islands().any(|w| w.env.dimension == d && w.chunks.contains_key(c)) {
                    all.extend(list);
                }
            }
            all.sort_unstable_by_key(|p| (p.x, p.z, p.y));
            out.set(d.name(), all.iter().flat_map(|p| [p.x, p.y, p.z]).collect::<Vec<i32>>());
        }
        out
    }

    /// `findClosestPortalPosition`.
    fn nearest_portal(&mut self, d: Dimension, at: BlockPos) -> Option<BlockPos> {
        let radius = if d.kind() == Dimension::Nether { 16 } else { 128 };
        let edge = self.border_of(d);
        let mut best: Option<(i64, i32, BlockPos)> = None;
        let mut look = |list: &mut dyn Iterator<Item = BlockPos>| {
            for p in list {
                let v = [p.x - at.x, p.y - at.y, p.z - at.z].map(|v| v as i64);
                if v[0].abs() > radius || v[2].abs() > radius || !edge.has(p) {
                    continue;
                }
                let far = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
                if best.is_none_or(|b| (far, p.y) < (b.0, b.1)) {
                    best = Some((far, p.y, p));
                }
            }
        };
        let r = radius as i32;
        let (a, b) = (at.add(-r, 0, -r).chunk(), at.add(r, 0, r).chunk());
        for x in a.x..=b.x {
            for z in a.z..=b.z {
                let c = ChunkPos::new(x, z);
                match self.islands().filter(|w| w.env.dimension == d).find_map(|w| w.chunks.get(&c)) {
                    Some(c) => look(&mut c.points.iter().filter(|p| p.kind == crate::points::PORTAL).map(|p| p.at)),
                    None => {
                        if let Some(l) = self.realms[d.i()].portals.get(&c) {
                            look(&mut l.iter().copied());
                        }
                    }
                }
            }
        }
        best.map(|b| b.2)
    }

    /// Where a Nether portal leads now: to a portal, or to a place where a new one would be built nearby.
    pub(crate) fn portal_exit(&mut self, d: Dimension, p: BlockPos) -> Option<(Dimension, BlockPos, bool)> {
        let to = match d.kind() {
            Dimension::Overworld => Dimension::Nether,
            Dimension::Nether => Dimension::Overworld,
            _ => return None,
        };
        let there = match self.islands().filter(|w| w.env.dimension == d).find_map(|w| w.chunks.get(&p.chunk())) {
            Some(c) => c.points.iter().any(|q| q.kind == crate::points::PORTAL && q.at == p),
            None => self.realms[d.i()].portals.get(&p.chunk()).is_some_and(|l| l.contains(&p)),
        };
        let near = there.then(|| opposite(to, [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5]))?;
        Some(self.nearest_portal(to, near).map_or((to, near, false), |p| (to, p, true)))
    }

    /// Whether everything around a chunk is there.
    fn there(&mut self, d: Dimension, c: ChunkPos, r: i32) -> Result<(), Missing> {
        // Chunks this close to each other are always on the same island.
        let Some(w) = self.home_of(d, c) else { return Err((d, c, r)) };
        let all = (-r..=r).all(|x| (-r..=r).all(|z| w.chunks.contains_key(&ChunkPos::new(c.x + x, c.z + z))));
        if all { Ok(()) } else { Err((d, c, r)) }
    }

    /// Where a journey goes, once that can be told.
    fn goal(&mut self, from: Dimension, t: &Trip, at: V3, player: bool) -> Result<(Dimension, Goal), Missing> {
        match t.way {
            Way::Nether => {
                let to = if from.kind() == Dimension::Nether { Dimension::Overworld } else { Dimension::Nether };
                let near = self.border_of(to).clamp_block(opposite(to, at));
                if let Some(p) = self.nearest_portal(to, near) {
                    self.there(to, p.chunk(), 1 + (to == Dimension::Overworld) as i32)?;
                    return Ok((to, Goal::Portal(p)));
                }
                // The search and the new portal reach 18 blocks far.
                self.there(to, near.chunk(), 2)?;
                Ok((to, Goal::Build(near)))
            }
            Way::End if from.kind() != Dimension::End => {
                self.there(Dimension::End, ChunkPos::new(6, 0), 1)?;
                Ok((Dimension::End, Goal::Platform))
            }
            Way::End if player => {
                let home = self.entity(t.id).and_then(|e| e.player()).and_then(|p| p.respawn);
                if !self.home_is_near(home) {
                    let (d, at) = home.map_or((Dimension::Overworld, self.spawn_point()), |h| (h.world, h.at));
                    return Err((d, at.chunk(), 1));
                }
                Ok((Dimension::Overworld, Goal::Home))
            }
            Way::End => {
                let at = self.spawn_point();
                self.there(Dimension::Overworld, at.chunk(), 1)?;
                Ok((Dimension::Overworld, Goal::Spawn))
            }
            Way::Gateway => self.gateway_goal(from, t.entry).map(|g| (from, g)),
        }
    }

    /// `getPortalPosition`, which makes the other end of a gateway when somebody uses it for the first time.
    fn gateway_goal(&mut self, d: Dimension, entry: BlockPos) -> Result<Goal, Missing> {
        let Some(w) = self.home_of(d, entry.chunk()) else { return Ok(Goal::Nowhere) };
        let Some(crate::block_entity::Data::Gateway(g)) = w.block_data(entry) else { return Ok(Goal::Nowhere) };
        let (exit, exact) = (g.exit, g.exact);
        let exit = match exit {
            Some(p) => p,
            None if d.kind() != Dimension::End => return Ok(Goal::Nowhere),
            None => {
                let far = (entry.x as f64).hypot(entry.z as f64).max(1.0e-5);
                let way = [entry.x as f64 / far, 0.0, entry.z as f64 / far];
                let mut at = scale(way, 1024.0);
                let chunk = |at: V3| ChunkPos::new((at[0] / 16.0).floor() as i32, (at[2] / 16.0).floor() as i32);
                let bare = |g: &mut Game, at: V3| -> Result<bool, Missing> {
                    let c = chunk(at);
                    let w = g.home_of(d, c).ok_or((d, c, 1))?;
                    Ok(w.chunks[&c].sections.iter().all(|s| s.is_empty()))
                };
                let mut left = 16;
                while !bare(self, at)? && left > 0 {
                    left -= 1;
                    at = add(at, scale(way, -16.0));
                }
                let mut left = 16;
                while bare(self, at)? && left > 0 {
                    left -= 1;
                    at = add(at, scale(way, 16.0));
                }
                self.there(d, chunk(at), 2)?;
                let w = self.home_of(d, chunk(at)).expect("looked at above");
                let place = match landing(&w.chunks[&chunk(at)]) {
                    Some(p) => p,
                    None => {
                        let p = BlockPos::new((at[0] + 0.5).floor() as i32, 75, (at[2] + 0.5).floor() as i32);
                        crate::feature::end::island(w, &mut LegacyRandom::new((p.x as i64 & 0x3FF_FFFF) << 38 | (p.z as i64 & 0x3FF_FFFF) << 12 | p.y as i64 & 0xFFF), p);
                        p
                    }
                };
                let exit = w.tallest(place, 16, true).add(0, 10, 0);
                crate::feature::end::gateway(w, exit, Some(entry), false);
                if let Some(e) = self.home_of(d, entry.chunk()).and_then(|w| w.block_entity(entry))
                    && let crate::block_entity::Data::Gateway(g) = &mut e.data
                {
                    g.exit = Some(exit);
                }
                if let Some(c) = self.home_of(d, entry.chunk()).and_then(|w| w.chunks.get_mut(&entry.chunk())) {
                    c.unsaved = true;
                }
                exit
            }
        };
        self.there(d, exit.chunk(), 1)?;
        if exact {
            return Ok(Goal::Gateway(exit));
        }
        let w = self.home_of(d, exit.chunk()).expect("looked at above");
        Ok(Goal::Gateway(w.tallest(exit.add(0, 2, 0), 5, false).add(0, 1, 0)))
    }

    /// Brings travellers on their way.
    pub(crate) fn travel(&mut self) {
        let now = self.world.env.game_time;
        if self.islands().any(|w| w.fight.as_ref().is_some_and(|f| !f.bar.players.is_empty())) {
            self.keep_awake(Dimension::End, ChunkPos::new(0, 0), crate::fight::ARENA, 40);
        }
        self.mind_pearls(now);
        let waiting = self.islands().flat_map(|w| w.entities.players.iter().filter(|i| w.entities.get(**i).and_then(|e| e.player()).is_some_and(|p| p.wants_respawn))).copied().collect::<Vec<_>>();
        waiting.into_iter().for_each(|id| self.revive(id));
        self.leap();
        for d in Dimension::all() {
            let r = &mut self.realms[d.i()];
            r.expected.retain(|e| e.2 > now);
            if r.tickets.iter().any(|t| t.2 <= now) {
                r.tickets.retain(|t| t.2 > now);
                self.wake(d);
            }
        }
        let mut news: Vec<Journey> = Vec::new();
        for w in self.islands_mut() {
            let from = w.env.dimension;
            news.extend(std::mem::take(&mut w.trips).into_iter().map(|trip| Journey { trip, from, since: now }));
        }
        let mut list = std::mem::take(&mut self.journeys);
        list.append(&mut news);
        for j in list {
            let who = self.entity(j.trip.id);
            let place = match &j.trip.copy {
                Some(c) => crate::save::entity::place(c),
                None => who.filter(|e| !e.removed && !e.is_dead()).map(|e| e.pos),
            };
            let Some(at) = place else {
                self.stay(&j);
                continue;
            };
            let player = j.trip.copy.is_none() && who.is_some_and(|e| e.player().is_some());
            match self.goal(j.from, &j.trip, at, player) {
                Err((d, c, r)) => {
                    // At first only what is missing is asked for, then it is kept for as long as it takes.
                    if self.realms[d.i()].expect(c, r, now + if j.trip.now { 20 } else { EXPECTED }) {
                        self.world.want = true;
                    }
                    if j.trip.now {
                        if now - j.since < PATIENCE {
                            self.journeys.push(j);
                        } else {
                            self.stay(&j);
                        }
                    }
                }
                Ok(_) if !j.trip.now => {
                    if let Some((d, c, r)) = self.other_side(j.from, &j.trip, at) {
                        self.realms[d.i()].expect(c, r, now + EXPECTED);
                    }
                }
                Ok((to, goal)) => self.arrive(j, to, goal),
            }
        }
    }

    /// What has to stay loaded for somebody who is about to leave.
    fn other_side(&mut self, from: Dimension, t: &Trip, at: V3) -> Option<Missing> {
        match t.way {
            Way::Nether => {
                let (to, f) = if from.kind() == Dimension::Nether { (Dimension::Overworld, 8.0) } else { (Dimension::Nether, 0.125) };
                let near = BlockPos::new((at[0] * f).floor() as i32, at[1].floor() as i32, (at[2] * f).floor() as i32);
                Some((to, self.nearest_portal(to, near).unwrap_or(near).chunk(), 2))
            }
            _ => None,
        }
    }

    /// Somebody does not get away after all.
    fn stay(&mut self, j: &Journey) {
        if let Some(c) = &j.trip.copy {
            self.part_of(j.from).load_entities(&[c.clone().into()]);
        } else if let Some(e) = self.home(j.trip.id).entities.get_mut(j.trip.id) {
            e.away = false;
        }
    }

    /// Puts back what is still on its way when the server stops.
    pub(crate) fn end_journeys(&mut self) {
        for j in std::mem::take(&mut self.journeys) {
            self.stay(&j);
        }
    }

    /// Ender pearls keep the chunk they are in awake for as long as their thrower is on the server, and bring them over
    /// from anywhere.
    fn mind_pearls(&mut self, now: i64) {
        let landed: Vec<_> = self.islands_mut().filter(|w| !w.landed.is_empty()).flat_map(|w| {
            let d = w.env.dimension;
            std::mem::take(&mut w.landed).into_iter().map(move |l| (d, l))
        }).collect();
        for (d, (id, at, cool)) in landed {
            self.unite();
            let Some(e) = self.entity(id).filter(|e| crate::entity::shot::can_follow(e)) else { continue };
            let (pos, yaw) = (e.pos, e.yaw);
            let w = self.home(id);
            if w.env.dimension == d {
                w.with_entity(id, |w, o| crate::entity::shot::pearl(o, w, at, cool));
                continue;
            }
            crate::entity::shot::stowaway(self.part_of(d), pos, yaw);
            self.send_to_world(id, d, at);
            self.home(id).with_entity(id, |w, o| {
                if cool {
                    o.portal_wait = o.portal_delay(w);
                }
                crate::entity::shot::after_pearl(o, w, at);
            });
        }
        if self.islands().all(|w| w.entities.pearls.is_empty()) {
            return;
        }
        let vanish = self.world.env.rules.pearls_vanish;
        let mut keep = Vec::new();
        let mut gone = Vec::new();
        for w in self.islands() {
            for e in w.entities.pearls.iter().filter_map(|p| w.entities.get(*p)) {
                let Body::Shot(s) = &e.body else { continue };
                let Some(o) = s.owner.and_then(|o| self.entity(o)) else { continue };
                let Some(p) = o.player() else { continue };
                if vanish && o.is_dead() && !p.credits {
                    gone.push(e.id);
                } else if s.awake.is_none_or(|(c, t)| c != e.chunk() || t <= now) {
                    keep.push((e.id, w.env.dimension, e.chunk()));
                }
            }
        }
        for id in gone {
            self.home(id).remove_entity(id);
        }
        for (id, d, c) in keep {
            if let Some(Body::Shot(s)) = self.home(id).entities.get_mut(id).map(|e| &mut e.body) {
                s.awake = Some((c, now + 38));
            }
            self.keep_awake(d, c, 0, 40);
        }
    }

    /// The pearls somebody has in the air, wherever that is, to be saved.
    pub(crate) fn pearls_of(&self, owner: i32) -> Vec<Nbt> {
        let mut all = Vec::new();
        for w in self.islands() {
            for e in w.entities.pearls.iter().filter_map(|p| w.entities.get(*p)) {
                if matches!(&e.body, Body::Shot(s) if s.owner == Some(owner)) && let Some(c) = crate::save::entity::save(w, e) {
                    all.push(c.with("ender_pearl_dimension", w.env.dimension.full().as_str()).into());
                }
            }
        }
        all
    }

    /// Pearls leave together with their thrower.
    pub(crate) fn take_pearls(&mut self, owner: i32) {
        for w in self.islands_mut() {
            for id in w.entities.pearls.clone() {
                if w.entities.get(id).is_some_and(|e| matches!(&e.body, Body::Shot(s) if s.owner == Some(owner))) {
                    w.remove_entity(id);
                }
            }
        }
    }

    /// And they come back with them.
    pub(crate) fn return_pearls(&mut self, owner: i32, known: &Compound) {
        for c in known.list("ender_pearls").iter().filter_map(Nbt::as_compound) {
            let Some(d) = c.str("ender_pearl_dimension").and_then(|n| Dimension::named(n.trim_start_matches("minecraft:"))) else { continue };
            let Some(at) = crate::save::entity::place(c) else { continue };
            let chunk = crate::pos::block_at(at).chunk();
            let w = match self.home_of(d, chunk).is_some() {
                true => self.home_of(d, chunk).expect("just seen"),
                false => self.part_of(d),
            };
            if let Some(Body::Shot(s)) = w.load_moved(c, at).and_then(|id| w.entities.get_mut(id)).map(|e| &mut e.body) {
                s.owner = Some(owner);
            }
        }
    }

    /// Tells the islands of a dimension which chunks stay awake.
    fn wake(&mut self, d: Dimension) {
        let r = &mut self.realms[d.i()];
        r.awake = Arc::new(r.tickets.iter().map(|t| (t.0, t.1)).collect());
        let awake = r.awake.clone();
        for w in self.islands_mut().filter(|w| w.env.dimension == d) {
            w.tickets = awake.clone();
            (w.centers, w.want) = (None, true);
        }
    }

    /// `placePortalTicket`.
    fn keep_awake(&mut self, d: Dimension, c: ChunkPos, far: i32, time: i64) {
        let until = self.world.env.game_time + time;
        let r = &mut self.realms[d.i()];
        if let Some(t) = r.tickets.iter_mut().find(|t| (t.0, t.1) == (c, far)) {
            t.2 = t.2.max(until);
            return;
        }
        r.tickets.push((c, far, until));
        self.wake(d);
    }

    /// Keeps chunks loaded for good, or no longer. Returns how many that changed.
    pub(crate) fn keep_loaded(&mut self, d: Dimension, which: Option<&[ChunkPos]>, on: bool) -> usize {
        let r = &mut self.realms[d.i()];
        let had = r.tickets.len();
        if let (Some(l), true) = (which, on) {
            let old: Vec<ChunkPos> = r.kept().collect();
            r.tickets.extend(l.iter().filter(|c| !old.contains(c)).map(|c| (*c, 0, i64::MAX)));
        } else {
            r.tickets.retain(|t| t.2 != i64::MAX || which.is_some_and(|l| !l.contains(&t.0)));
        }
        let n = r.tickets.len().abs_diff(had);
        if n > 0 {
            self.later.unsaved = true;
            self.wake(d);
        }
        n
    }

    /// Loads a chunk right now, and keeps it for a while, as more is likely to be asked of it.
    pub(crate) fn fetch(&mut self, d: Dimension, c: ChunkPos) {
        self.keep_awake(d, c, 0, 100);
        self.need_in(d, c);
    }

    /// Keeps a chunk awake for a plugin, or no longer.
    pub(crate) fn hold(&mut self, d: Dimension, c: ChunkPos, on: bool) {
        if on {
            return self.keep_awake(d, c, 0, i64::MAX / 2);
        }
        let r = &mut self.realms[d.i()];
        let before = r.tickets.len();
        r.tickets.retain(|t| (t.0, t.1) != (c, 0) || t.2 < i64::MAX / 4);
        if r.tickets.len() != before {
            self.wake(d);
        }
    }

    fn arrive(&mut self, j: Journey, to: Dimension, goal: Goal) {
        let id = j.trip.id;
        // What travels as a copy only comes into the world on the other side.
        if let Some(c) = &j.trip.copy {
            let at = match goal {
                Goal::Platform => self.platform(true),
                Goal::Spawn => self.above_spawn(),
                _ => return,
            };
            let yaw = crate::save::entity::yaw(c);
            let a = Arrival { to, at, turn: if to == Dimension::End { 90.0 - yaw } else { 0.0 }, ticket: crate::pos::block_at(at), keep: KEEP_SPEED };
            self.unpack(c, &a);
            self.keep_awake(to, a.ticket.chunk(), 1, AWAKE);
            return;
        }
        let Some(e) = self.home(id).entities.get_mut(id) else { return };
        e.away = false;
        let (yaw, player, pearl) = (e.yaw, e.player().is_some(), e.kind == entity::ENDER_PEARL);
        // Those who have not seen the end of the game have to do that on foot.
        let barred = |w: &World, id: i32| w.entities.get(id).and_then(|e| e.player()).is_some_and(|p| !p.seen_credits);
        let bare = |at: V3, turn: f32| Arrival { to, at, turn, ticket: crate::pos::block_at(at), keep: KEEP_ALL };
        let a = match goal {
            Goal::Nowhere => return,
            Goal::Home => return self.go_home(id),
            Goal::Spawn => {
                let w = self.home(id);
                let e = w.entities.get(id).expect("looked at above");
                let owner = match &e.body {
                    Body::Shot(s) if pearl => s.owner,
                    _ => None,
                };
                if e.riders.iter().copied().chain(owner).any(|r| barred(w, r)) {
                    return;
                }
                bare(self.above_spawn(), 0.0)
            }
            Goal::Platform => {
                let builds = !self.entity(id).is_some_and(Entity::is_spectator);
                let mut at = self.platform(builds);
                if player {
                    at[1] -= 1.0;
                }
                Arrival { keep: KEEP_SPEED, ..bare(at, 90.0 - yaw) }
            }
            Goal::Gateway(p) => Arrival { keep: if pearl { 0 } else { KEEP_ALL }, ..bare([p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5], 0.0) },
            Goal::Portal(p) => self.beside_portal(&j, to, p),
            Goal::Build(near) => {
                if self.entity(id).is_some_and(Entity::is_spectator) {
                    return;
                }
                let s = self.home(id).get(j.trip.entry);
                let axis = if s.is(block::NETHER_PORTAL) { s.val(Prop::Axis) } else { val::X };
                let Some(w) = self.home_of(to, near.chunk()) else { return };
                let p = build(w, near, axis);
                self.beside_portal(&j, to, p)
            }
        };
        let Some((d, at)) = self.plugin_way(id, a.to, a.at, "portal") else {
            // Otherwise it would try again at once.
            self.home(id).with_entity(id, |_, e| e.portal_wait = 100);
            return;
        };
        if (d, at) != (a.to, a.at) {
            return self.send_there(id, d, at);
        }
        let (mut a, mut vel) = (a, None);
        if !player && rare::on(Rare::LeavePortal) {
            let Some(e) = self.entity(id) else { return };
            let after = if a.keep == 0 { [0.0; 3] } else { turned(e.vel, a.turn) };
            let to = Spot { world: to.name().into(), ..rare::vector(a.at) };
            let ev = Event { to: Some(to), list: after.iter().map(f64::to_string).collect(), ..rare::about(e) };
            let Some(ev) = self.rare_ok(None, Rare::LeavePortal, |_| ev) else { return };
            if let Some(s) = ev.to.filter(|s| s.world == a.to.name()) {
                a.at = [s.x, s.y, s.z];
            }
            let new: Vec<f64> = ev.list.iter().filter_map(|n| n.parse().ok()).filter(|n: &f64| n.is_finite()).collect();
            vel = <[f64; 3]>::try_from(new).ok().filter(|v| *v != after);
        }
        let ticket = a.ticket.chunk();
        let new = self.carry(id, &a);
        if let (Some(new), Some(v)) = (new, vel) {
            self.home(new).with_entity(new, |_, e| (e.vel, e.needs_sync) = (v, true));
        }
        self.keep_awake(to, ticket, 1, AWAKE);
    }

    /// Makes the platform in the End, and says where one arrives there.
    fn platform(&mut self, build: bool) -> V3 {
        if build && let Some(w) = self.home_of(Dimension::End, ChunkPos::new(6, 0)) {
            crate::feature::end::platform(w, BlockPos::new(100, 49, 0));
        }
        [100.5, 50.0, 0.5]
    }

    /// `adjustSpawnLocation`.
    fn above_spawn(&mut self) -> V3 {
        let p = self.spawn_point();
        let y = self.home_of(Dimension::Overworld, p.chunk()).map_or(p.y, |w| w.ground_height(p));
        [p.x as f64 + 0.5, y as f64, p.z as f64 + 0.5]
    }

    /// `getDimensionTransitionFromExit`: the same place within the other portal.
    fn beside_portal(&mut self, j: &Journey, to: Dimension, exit: BlockPos) -> Arrival {
        let w = self.home(j.trip.id);
        let e = w.entities.get(j.trip.id).expect("the traveller is there");
        let whole = w.get(j.trip.entry).is(block::NETHER_PORTAL);
        let (along, part) = if whole {
            let o = opening(w, j.trip.entry);
            (o.along, relative(e, &o))
        } else {
            (Dir::East, [0.5, 0.0, 0.0])
        };
        let (wide, high) = (e.width as f64, e.height as f64);
        let w = self.home_of(to, exit.chunk()).expect("looked at before");
        let o = opening(w, exit);
        let right = wide / 2.0 + (o.width as f64 - wide) * part[0];
        let up = (o.height as f64 - high) * part[1];
        let forward = 0.5 + part[2];
        let by = if o.along == Dir::East { [right, up, forward] } else { [forward, up, right] };
        let at = w.free_place(add(o.corner.corner(), by), (wide, high));
        Arrival { to, at, turn: if along == o.along { 0.0 } else { 90.0 }, ticket: exit, keep: KEEP_ALL }
    }

    /// `Entity.teleport`: moves an entity with everybody on it. Returns its new id.
    fn carry(&mut self, id: i32, a: &Arrival) -> Option<i32> {
        let w = self.home(id);
        let from = w.env.dimension;
        // Those who come along with a vehicle no longer sit on it here.
        w.with_entity(id, |w, e| w.dismount(e));
        let e = self.entity(id)?;
        let (pos, riders, player) = (e.pos, e.riders.clone(), e.player().is_some());
        if from == a.to {
            self.unite();
            return self.move_within(id, a);
        }
        for r in &riders {
            self.home(id).with_entity(*r, |_, r| r.vehicle = None);
        }
        if let Some(e) = self.home(id).entities.get_mut(id) {
            e.riders.clear();
        }
        let mut there = Vec::new();
        for r in riders {
            let Some(at) = self.entity(r).map(|r| add(a.at, sub(r.pos, pos))) else { continue };
            there.extend(self.carry(r, &Arrival { at, ..*a }));
        }
        let new = if player {
            self.carry_player(id, a);
            id
        } else {
            let w = self.home(id);
            let c = crate::save::entity::save(w, w.entities.get(id)?)?;
            w.with_entity(id, |w, e| crate::entity::lead::torn(e, w));
            w.remove_entity(id);
            self.unpack(&c, a)?
        };
        let w = self.home(new);
        for r in there {
            let mut v = w.entities.take(new)?;
            w.with_entity(r, |w, r| {
                r.boarding = 0;
                w.mount(r, &mut v)
            });
            w.entities.put(v);
        }
        Some(new)
    }

    /// Brings a saved entity into the world anew.
    fn unpack(&mut self, c: &Compound, a: &Arrival) -> Option<i32> {
        let w = self.home_of(a.to, crate::pos::block_at(a.at).chunk())?;
        let id = w.load_moved(c, a.at)?;
        w.with_entity(id, |_, e| {
            e.vel = if a.keep == 0 { [0.0; 3] } else { turned(e.vel, a.turn) };
            e.yaw += a.turn;
            e.head = e.yaw;
            e.old = e.pos;
            e.needs_sync = true;
        });
        Some(id)
    }

    /// Within a dimension everybody stays who they are.
    fn move_within(&mut self, id: i32, a: &Arrival) -> Option<i32> {
        let w = self.home(id);
        w.loose = true;
        let mut list = vec![id];
        let mut i = 0;
        let pos = w.entities.get(id)?.pos;
        while i < list.len() {
            list.extend(w.entities.get(list[i]).into_iter().flat_map(|e| e.riders.iter().copied()));
            i += 1;
        }
        for r in &list {
            w.with_entity(*r, |_, e| {
                let at = add(a.at, sub(e.pos, pos));
                let vel = if a.keep == 0 { [0.0; 3] } else { turned(e.vel, a.turn) };
                if e.player().is_some() && e.vehicle.is_none() {
                    e.leap(at, a.turn, a.keep);
                } else {
                    (e.pos, e.old, e.vel) = (at, at, vel);
                    e.yaw += a.turn;
                    e.moves.clear();
                    (e.needs_sync, e.sync_pos) = (true, true);
                }
            });
        }
        // Whoever steers a vehicle has to be told where it went.
        let e = w.entities.get(id)?;
        let mut p = Writer::packet(play_out::TELEPORT_ENTITY);
        p.varint(id);
        e.pos.iter().chain(&e.vel).for_each(|c| _ = p.f64(*c));
        p.f32(e.yaw).f32(e.pitch).i32(0).bool(e.on_ground);
        for r in &list[1..] {
            if let Some(r) = w.entities.player(*r) {
                r.send(&p);
            }
        }
        Some(id)
    }

    /// Takes a player out of the world, with nothing left behind.
    fn lift_player(&mut self, id: i32) -> Option<Entity> {
        let w = self.home(id);
        w.with_entity(id, |w, e| {
            crate::menu::close(e, w, false);
            e.away = false;
            e.passage = None;
        });
        let mut e = *w.remove_entity(id)?;
        e.removed = false;
        w.leave_fight(id);
        w.deliver();
        // A client that stays in the same world keeps all it is not told to forget, and refuses to see it anew.
        let mut lost = Vec::new();
        for i in w.entities.ids() {
            let Some(o) = w.entities.get_mut(i) else { continue };
            let Some(at) = o.seen_by.iter().position(|p| *p == id) else { continue };
            o.seen_by.remove(at);
            lost.push(i);
            if o.kind == entity::WITHER {
                e.p().send(&crate::entity::ai::wither::bar(o, 1));
            }
        }
        if !lost.is_empty() {
            let mut gone = Writer::packet(play_out::REMOVE_ENTITIES);
            gone.varint(lost.len() as i32);
            lost.iter().for_each(|i| _ = gone.varint(*i));
            e.p().send(&gone);
        }
        w.entities.forget_order(id);
        Some(e)
    }

    /// `ServerPlayer.teleport` to another dimension.
    fn carry_player(&mut self, id: i32, a: &Arrival) {
        let from = self.home(id).env.dimension;
        let Some(mut e) = self.lift_player(id) else { return };
        let mut info = Writer::packet(play_out::RESPAWN);
        self.spawn_info(&mut info, a.to, e.p());
        info.u8(3);
        let was = e.pos;
        let p = e.p();
        p.send(&info);
        let trip = p.nether_from.filter(|_| (from, a.to) == (Dimension::Nether, Dimension::Overworld));
        match (from, a.to) {
            (Dimension::Overworld, Dimension::Nether) => p.nether_from = Some(was),
            (_, Dimension::Nether) => {}
            _ => p.nether_from = None,
        }
        crate::say!("{} went from {} to {} (now at {:.0} {:.0} {:.0})", e.p().profile.name, crate::log::place(from), crate::log::place(a.to), a.at[0], a.at[1], a.at[2]);
        self.settle_player(e, a.to, a.at, a.turn, a.keep);
        _ = self.plugin_event(On::Travelled, Some(id), from.name());
        let w = self.home(id);
        w.feat(id, Feat::Went(a.to));
        if let Some(at) = trip {
            w.feat(id, Feat::NetherTrip(at));
        }
        let mut w = Writer::packet(play_out::LEVEL_EVENT);
        w.i32(1032).pos(0, 0, 0).i32(0).bool(false);
        if let Some(p) = self.home(id).entities.player(id) {
            p.send(&w);
        }
    }

    /// The client forgets the difficulty and what it may do with every new world, and with every death.
    fn tell_rank(&self, d: Dimension, e: &mut Entity) {
        let mut w = Writer::packet(play_out::CHANGE_DIFFICULTY);
        w.varint(self.env_of(d).difficulty).bool(false);
        let mut rank = Writer::packet(play_out::ENTITY_EVENT);
        rank.i32(e.id).u8(if e.p().operator { 28 } else { 24 });
        e.p().send(&w);
        e.p().send(&rank);
    }

    /// What both ways of coming to another world have in common.
    fn settle_player(&mut self, mut e: Entity, to: Dimension, at: V3, turn: f32, keep: i32) {
        let id = e.id;
        self.tell_rank(to, &mut e);
        e.p().forget_world();
        e.leap(at, turn, keep);
        if let Some(l) = &mut e.living {
            l.using = None;
        }
        e.p().abilities();
        self.level_info(to, e.p());
        let effects: Vec<Writer> = e.living.iter().flat_map(|l| l.effects.iter().map(|x| crate::entity::living::effect_packet(id, x, false))).collect();
        let p = e.p();
        let mut held = Writer::packet(play_out::SET_HELD_SLOT);
        held.varint(p.inv.selected as i32);
        p.send(&held);
        effects.iter().for_each(|w| p.send(w));
        p.forget_shown();
        let c = crate::pos::block_at(at).chunk();
        let home = self.home_of(to, c).is_some();
        let w = if home { self.home_of(to, c).expect("just seen") } else { self.part_of(to) };
        w.want = true;
        w.add_entity(e);
        w.with_entity(id, |w, e| crate::menu::resend(e, w));
    }

    /// `findRespawnPositionAndUseSpawnBlock`: where a player comes back, and whether a bed or anchor is missing.
    fn respawn_place(&mut self, e: &mut Entity, uses: bool) -> (Dimension, V3, f32, bool) {
        let home = e.p().respawn.filter(|h| self.is_open(h.world));
        if let Some(Home { world, at, .. }) = home {
            for (x, z) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
                self.need_in(world, ChunkPos::new(at.chunk().x + x, at.chunk().z + z));
            }
        }
        let place = home.and_then(|h| crate::interact::respawn_place(e, self.part_of(h.world), h, uses).map(|p| (h.world, p.0, p.1)));
        match place {
            Some((d, at, yaw)) => (d, at, yaw, false),
            None => (Dimension::Overworld, self.spawn_place(), 0.0, home.is_some()),
        }
    }

    /// A player leaves the End through the portal in its middle.
    fn go_home(&mut self, id: i32) {
        let from = self.home(id).env.dimension;
        let Some(mut e) = self.lift_player(id) else { return };
        let (to, at, yaw, missing) = self.respawn_place(&mut e, false);
        if missing {
            e.p().send(&game_event(0, 0.0));
        }
        if to != from {
            let mut info = Writer::packet(play_out::RESPAWN);
            self.spawn_info(&mut info, to, e.p());
            info.u8(3);
            e.p().send(&info);
        }
        crate::say!("{} went from {} to {} (now at {:.0} {:.0} {:.0})", e.p().profile.name, crate::log::place(from), crate::log::place(to), at[0], at[1], at[2]);
        e.p().nether_from = None;
        let turn = yaw - e.yaw;
        e.pitch = 0.0;
        self.settle_player(e, to, at, turn, 0);
        self.home(id).feat(id, Feat::Went(to));
        if to != from {
            _ = self.plugin_event(On::Travelled, Some(id), from.name());
        }
    }

    /// Whether the land where a player comes back is there. If not, it is on its way.
    /// Vanilla stops the whole world to wait for the disk.
    fn home_is_near(&mut self, home: Option<Home>) -> bool {
        if let Some(h) = home {
            if !self.fetch_soon(h.world, h.at.chunk(), 1) {
                return false;
            }
            let there = self.home_of(h.world, h.at.chunk()).is_some_and(|w| matches!(w.get(h.at).kind(), Kind::BedBlock | Kind::RespawnAnchorBlock));
            if h.forced || there {
                return true;
            }
        }
        // Rules may spread players over any distance, but not everything can be loaded for that.
        let wide = (self.world.env.rules.respawn_radius.clamp(0, 48) + 15) / 16;
        self.fetch_soon(Dimension::Overworld, self.spawn_point().chunk(), wide)
    }

    /// Asks for a square of chunks, and says whether all of them are there.
    pub(crate) fn fetch_soon(&mut self, d: Dimension, c: ChunkPos, far: i32) -> bool {
        let mut all: Vec<ChunkPos> = (-far..=far).flat_map(|x| (-far..=far).map(move |z| ChunkPos::new(c.x + x, c.z + z))).collect();
        all.retain(|c| self.home_of(d, *c).is_none());
        if all.is_empty() {
            return true;
        }
        let until = self.world.env.game_time + EXPECTED;
        if self.realms[d.i()].expect(c, far, until) {
            self.world.want = true;
        }
        // Somebody is looking at a black screen, so this goes before what others will see in the distance.
        for c in all {
            if !self.writing.contains_key(&(d, c)) {
                self.realms[d.i()].nursery.hurry(c);
            }
        }
        false
    }

    /// Brings back a player who asked for it, after death or after the credits, as soon as there is land to stand on.
    pub(crate) fn revive(&mut self, id: i32) {
        let Some(home) = self.home(id).entities.player(id).filter(|p| p.wants_respawn).map(|p| p.respawn) else { return };
        if !self.home_is_near(home) {
            return;
        }
        if let Some(p) = self.home(id).entities.player(id) {
            p.wants_respawn = false;
        }
        self.unite();
        self.home(id).with_entity(id, |w, e| {
            if !e.p().credits {
                e.part(w);
            }
        });
        let from = self.home(id).env.dimension;
        let Some(mut e) = self.lift_player(id) else { return };
        let keep = std::mem::take(&mut e.p().credits);
        let (to, at, yaw, missing) = self.respawn_place(&mut e, !keep);
        if missing {
            e.p().respawn = None;
            e.p().send(&game_event(0, 0.0));
        }
        let mut info = Writer::packet(play_out::RESPAWN);
        self.spawn_info(&mut info, to, e.p());
        info.u8(keep as u8);
        e.p().send(&info);
        if to != Dimension::Nether {
            e.p().nether_from = None;
        }
        if keep {
            let turn = yaw - e.yaw;
            e.pitch = 0.0;
            return self.settle_player(e, to, at, turn, 0);
        }
        let kept = self.world.env.rules.keep_inventory || e.is_spectator();
        let level = e.p().keeps.take().map_or(kept, |k| k.1);
        e.resume_after_respawn(level);
        if to != from {
            e.p().forget_world();
        }
        let anchor = e.p().respawn.filter(|h| self.part_of(h.world).get(h.at).kind() == Kind::RespawnAnchorBlock);
        self.tell_rank(to, &mut e);
        let p = e.p();
        self.level_info(to, p);
        p.abilities();
        if let Some(h) = anchor {
            let mut w = Writer::packet(play_out::SOUND);
            w.varint(sound::BLOCK_RESPAWN_ANCHOR_DEPLETE as i32 + 1).varint(crate::update::Source::Blocks as i32);
            h.at.corner().iter().for_each(|c| _ = w.i32((c * 8.0) as i32));
            w.f32(1.0).f32(1.0).i64(id as i64);
            p.send(&w);
        }
        e.teleport(at, yaw, 0.0);
        self.part_of(to).add_entity(e);
        _ = self.plugin_event(On::Respawned, Some(id), "");
    }

    /// Lands those whose place has been loaded, without stopping the world for it.
    fn leap(&mut self) {
        const FAR: i32 = 29_999_900;
        for mut l in std::mem::take(&mut self.leaps) {
            if self.entity(l.who).is_none_or(|e| e.is_dead()) {
                continue;
            }
            (l.x, l.z) = (l.x.clamp(-FAR, FAR), l.z.clamp(-FAR, FAR));
            let c = BlockPos::new(l.x, 0, l.z).chunk();
            if !self.fetch_soon(l.to, c, 1) {
                self.leaps.push(l);
                continue;
            }
            self.unite();
            let at = self.part_of(l.to).footing(l.x, l.z, l.low, l.high);
            let Some(p) = self.home(l.who).entities.player(l.who) else { continue };
            let name = p.profile.name.clone();
            match at {
                Some(at) => {
                    crate::say!("{name} teleported to {:.0} {:.0} {:.0} in {} from the map", at[0], at[1], at[2], crate::log::place(l.to));
                    self.send_to_world(l.who, l.to, at);
                }
                None => p.tell(Compound::new().with("text", "There is no safe ground to stand on there").with("color", "red").into()),
            }
        }
    }

    /// Moves somebody anywhere, for commands, if plugins let them.
    pub(crate) fn send_to_world(&mut self, id: i32, to: Dimension, at: V3) {
        if let Some((to, at)) = self.plugin_way(id, to, at, "teleport") {
            self.send_there(id, to, at);
        }
    }

    fn send_there(&mut self, id: i32, to: Dimension, at: V3) {
        let Some(from) = self.entity(id).is_some().then(|| self.home(id).env.dimension) else { return };
        if from == to {
            let ridden = self.home(id).with_entity(id, |w, e| {
                w.dismount(e);
                if e.riders.is_empty() {
                    let (yaw, pitch) = (e.yaw, e.pitch);
                    e.teleport(at, yaw, pitch);
                }
                !e.riders.is_empty()
            });
            if ridden == Some(true) {
                self.move_within(id, &Arrival { to, at, turn: 0.0, ticket: crate::pos::block_at(at), keep: 0 });
            }
            return;
        }
        let c = crate::pos::block_at(at).chunk();
        self.need_in(to, c);
        self.home(id).with_entity(id, |w, e| w.dismount(e));
        self.carry(id, &Arrival { to, at, turn: 0.0, ticket: crate::pos::block_at(at), keep: 0 });
    }
}

impl World {
    /// Somebody's place, or one next to it if it is no longer good to stand in.
    pub(crate) fn room_near(&self, at: V3) -> Option<V3> {
        let p = crate::pos::block_at([at[0], at[1] + 0.01, at[2]]);
        let free = |p: BlockPos| {
            let s = self.get(p);
            !full_collision(s) && !s.is(block::LAVA) && !s.is(block::FIRE) && !s.is(block::SOUL_FIRE) && !s.is(block::NETHER_PORTAL) && !s.is(block::END_PORTAL)
        };
        let carried = (0..4).any(|n| !self.get(p.add(0, -n, 0)).is_air() && !self.get(p.add(0, -n, 0)).is(block::LAVA));
        if free(p) && free(p.add(0, 1, 0)) && carried {
            return Some(at);
        }
        self.footing(p.x, p.z, p.y - 4, p.y + 4)
    }

    /// The highest place to stand near a column: between two heights if there is one, otherwise at any height.
    fn footing(&self, x: i32, z: i32, low: i32, high: i32) -> Option<V3> {
        // Not on the roof of the Nether.
        let top = if self.env.dimension.kind() == Dimension::Nether { 125 } else { self.high() - 1 };
        let bottom = self.low() + 1;
        let harmful = |s: State| s.is(block::LAVA) || s.is(block::FIRE) || s.is(block::SOUL_FIRE) || s.is(block::CACTUS) || s.is(block::MAGMA_BLOCK) || s.is(block::POWDER_SNOW) || s.is(block::SWEET_BERRY_BUSH);
        let free = |p: BlockPos| {
            let s = self.get(p);
            !s.solid() && !harmful(s) && !s.is(block::NETHER_PORTAL) && !s.is(block::END_PORTAL)
        };
        let find = |low: i32, high: i32| {
            spiral(8).into_iter().find_map(|(dx, dz)| {
                (low..=high).rev().map(|y| BlockPos::new(x + dx, y, z + dz)).find(|p| {
                    let floor = self.get(p.add(0, -1, 0));
                    // The surface of water carries, too, but nobody should end up below it.
                    let carries = full_collision(floor) || floor.is(block::WATER) || floor.tag(BlockTag::Leaves);
                    carries && !harmful(floor) && free(*p) && free(p.add(0, 1, 0)) && !self.get(*p).has_fluid() && !self.get(p.add(0, 1, 0)).has_fluid()
                })
            })
        };
        let p = find(low.max(bottom), high.min(top)).or_else(|| find((low - 32).max(bottom), (high + 32).min(top))).or_else(|| find(bottom, top))?;
        Some([p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5])
    }

    /// `EndPortalBlock.entityInside`, for a player who has never seen the end of the game.
    pub fn roll_credits(&mut self, e: &mut Entity) {
        self.dismount(e);
        let p = e.p();
        p.send(&game_event(4, 0.0));
        (p.seen_credits, p.credits) = (true, true);
        e.away = true;
        e.pose = Pose::Standing;
        self.stop_tracking(e);
    }

    /// Lets zombified piglins out of a Nether portal now and then.
    pub fn portal_spawn(&mut self, mut p: BlockPos) {
        let env = &self.env;
        if !env.rules.spawn_mobs || env.difficulty == 0 || env.dimension.kind() != Dimension::Overworld || self.random(2000) >= self.env.difficulty || !crate::spawn::player_near(self, p) {
            return;
        }
        while self.get(p).is(block::NETHER_PORTAL) {
            p = p.rel(Dir::Down);
        }
        if crate::spawn::carries(self.get(p), entity::ZOMBIFIED_PIGLIN) {
            let at = [p.x as f64 + 0.5, p.y as f64 + 1.0, p.z as f64 + 0.5];
            let id = crate::entity::mob::spawn(self, entity::ZOMBIFIED_PIGLIN, at, crate::entity::mob::Why::Other);
            let mut next = Some(id);
            while let Some(e) = next.and_then(|i| self.entities.get_mut(i)) {
                e.portal_wait = 300;
                next = e.vehicle;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spiral_covers_the_square_once() {
        let s = spiral(16);
        assert_eq!(s.len(), 33 * 33);
        assert_eq!(s[..6], [(0, 0), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)]);
        let all: std::collections::HashSet<_> = s.iter().collect();
        assert_eq!(all.len(), s.len());
        assert!(s.iter().all(|(x, z)| x.abs() <= 16 && z.abs() <= 16));
    }

    #[test]
    fn largest_rectangle() {
        assert_eq!(widest(&[3, 3]), (0, 2, 3));
        assert_eq!(widest(&[1, 3, 3, 1]), (1, 3, 3));
        assert_eq!(widest(&[2, 2, 5]), (0, 3, 2));
    }

    #[test]
    fn turning_moves_east_to_south() {
        let v = turned([1.0, 0.0, 0.0], 90.0);
        assert!(v[0].abs() < 1e-3 && (v[2] - 1.0).abs() < 1e-3, "{v:?}");
    }
}
