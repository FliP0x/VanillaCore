//! Ocean monuments.

use super::paint::{Brush, Span, dweller, random_way, spot, st, standing};
use super::{Area, Part, Piece, Plan, Site};
use crate::making::has_biome;
use crate::pos::{Dir, PosExt};
use vs_data::ids::{block, entity};
use vs_data::{State, default_state};
use vs_gen::temperature::SEA_LEVEL;
use vs_math::random::{LegacyRandom, RandomSource};

const DOWN: usize = Dir::Down as usize;
const UP: usize = Dir::Up as usize;
const NORTH: usize = Dir::North as usize;
const SOUTH: usize = Dir::South as usize;
const WEST: usize = Dir::West as usize;
const EAST: usize = Dir::East as usize;

/// A room in the plan, which is 5 x 3 x 5 cells large.
#[derive(Clone, Default)]
struct Cell {
    index: i32,
    /// The rooms next to it, and whether there is a way to them.
    next: [Option<usize>; 6],
    open: [bool; 6],
    taken: bool,
    scan: i32,
}

impl Cell {
    fn openings(&self) -> usize {
        self.open.iter().filter(|o| **o).count()
    }
}

struct Graph(Vec<Cell>);

const SOURCE: usize = 0;

impl Graph {
    fn beside(&self, c: &Cell, d: usize) -> &Cell {
        &self.0[c.next[d].expect("rooms are only made of cells that exist")]
    }

    fn join(&mut self, a: usize, d: Dir, b: usize) {
        self.0[a].next[d as usize] = Some(b);
        self.0[b].next[d.opposite() as usize] = Some(a);
    }

    /// Whether the entrance can be reached.
    fn leads_out(&mut self, i: usize, scan: i32) -> bool {
        if i == SOURCE {
            return true;
        }
        self.0[i].scan = scan;
        (0..6).any(|d| match self.0[i].next[d] {
            Some(n) if self.0[i].open[d] && self.0[n].scan != scan => self.leads_out(n, scan),
            _ => false,
        })
    }

    fn free(&self, i: usize, d: usize) -> Option<usize> {
        self.0[i].next[d].filter(|n| self.0[i].open[d] && !self.0[*n].taken)
    }

    /// Lays out the rooms. Returns the graph, the core and the order in which rooms are made.
    fn new(r: &mut LegacyRandom) -> (Self, usize, Vec<usize>) {
        // Where a cell of the plan is in the list. The entrance comes first.
        let mut place = [None; 75];
        let mut g = Graph(Vec::new());
        let at = |x: i32, y: i32, z: i32| (y * 25 + z * 5 + x) as usize;
        let mut cells = vec![at(2, 0, 0)];
        for y in 0..3 {
            let (xs, zs) = if y < 2 { (0..5, 0..4) } else { (1..4, 0..2) };
            for z in zs {
                cells.extend(xs.clone().map(|x| at(x, y, z)).filter(|i| *i != at(2, 0, 0)));
            }
        }
        for i in cells {
            place[i] = Some(g.0.len());
            g.0.push(Cell { index: i as i32, ..Cell::default() });
        }
        for i in 0..75 {
            let (x, y, z) = (i % 5, i / 25, i / 5 % 5);
            for d in Dir::ALL {
                let (dx, dy, dz) = d.offset();
                let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                if !(0..5).contains(&nx) || !(0..3).contains(&ny) || !(0..5).contains(&nz) {
                    continue;
                }
                if let (Some(a), Some(b)) = (place[i as usize], place[at(nx, ny, nz)]) {
                    g.join(a, if nz == z { d } else { d.opposite() }, b);
                }
            }
        }
        let cell = |x, y, z| place[at(x, y, z)].expect("these are part of the plan");
        // Roof and wings.
        for (i, (from, d)) in [(cell(2, 2, 0), Dir::Up), (cell(0, 1, 0), Dir::South), (cell(4, 1, 0), Dir::South)].into_iter().enumerate() {
            let n = g.0.len();
            g.0.push(Cell { index: 1003 - i as i32, taken: true, ..Cell::default() });
            g.join(from, d, n);
        }
        let core = cell(r.next_int_bounded(4), 0, 2);
        let mut all = vec![core];
        for d in [EAST, NORTH, UP] {
            let more: Vec<usize> = all.iter().filter_map(|i| g.0[*i].next[d]).collect();
            all.extend(more);
        }
        all.into_iter().for_each(|i| g.0[i].taken = true);
        // The wings never get their way in.
        for c in g.0.iter_mut().filter(|c| c.index < 75 || c.index == 1003) {
            c.open = c.next.map(|n| n.is_some());
        }
        let mut order: Vec<usize> = place.iter().flatten().copied().collect();
        crate::feature::shuffle(&mut order, r);
        let mut scan = 1;
        for i in order.iter().copied() {
            let mut closed = 0;
            for _ in 0..5 {
                if closed == 2 {
                    break;
                }
                let d = r.next_int_bounded(6) as usize;
                if !g.0[i].open[d] {
                    continue;
                }
                let Some(n) = g.0[i].next[d] else { continue };
                (g.0[i].open[d], g.0[n].open[d ^ 1]) = (false, false);
                let mut out = |i: usize| {
                    scan += 1;
                    g.leads_out(i, scan - 1)
                };
                if out(i) && out(n) {
                    closed += 1;
                } else {
                    (g.0[i].open[d], g.0[n].open[d ^ 1]) = (true, true);
                }
            }
        }
        (g, core, order)
    }
}

#[derive(Clone, Copy)]
enum What {
    Entry,
    Core,
    DoubleX,
    DoubleXY,
    DoubleY,
    DoubleYZ,
    DoubleZ,
    Top,
    Simple(i32),
    Wing(i32),
    Penthouse,
}

struct Monument {
    way: Dir,
    graph: Graph,
    /// Rooms with their place and their cell.
    rooms: Vec<(What, Area, usize)>,
}

pub fn lay_out(p: &mut Plan) -> Option<Vec<Piece>> {
    p.on_top(true)?;
    // Nothing but sea around it.
    let (x, z) = (p.chunk.x * 16 + 9, p.chunk.z * 16 + 9);
    let low = [x - 29, SEA_LEVEL - 29, z - 29].map(|v| v >> 2);
    let high = [x + 29, SEA_LEVEL + 29, z + 29].map(|v| v >> 2);
    let around = p.all.terrain.biomes_in(low, std::array::from_fn(|i| (high[i] - low[i] + 1) as usize));
    if around.iter().any(|b| !has_biome(&p.all.monument_waters, *b)) {
        return None;
    }
    let way = random_way(&mut p.r);
    let own = standing([p.chunk.x * 16 - 29, 39, p.chunk.z * 16 - 29], [58, 23, 58], way);
    let (mut g, core, order) = Graph::new(&mut p.r);
    let mut rooms = Vec::new();
    let mut add = |g: &Graph, what: What, i: usize, [wide, high, deep]: [i32; 3]| {
        let n = g.0[i].index;
        let (x, y, z) = (n % 5, n / 25, n / 5 % 5);
        let area = standing([0; 3], [wide * 8, high * 4, deep * 8], way);
        let by = match way {
            Dir::North => [x * 8, y * 4, -(z + deep) * 8 + 1],
            Dir::South => [x * 8, y * 4, z * 8],
            Dir::West => [-(z + deep) * 8 + 1, y * 4, x * 8],
            _ => [z * 8, y * 4, x * 8],
        };
        let from = spot(&own, Some(way), 9, 0, 22);
        rooms.push((what, area.moved(by).moved([from.x, from.y, from.z]), i));
    };
    g.0[SOURCE].taken = true;
    add(&g, What::Entry, SOURCE, [1, 1, 1]);
    add(&g, What::Core, core, [2, 2, 2]);
    for i in order {
        if g.0[i].taken {
            continue;
        }
        let both = |a: usize| g.free(i, a).zip(g.free(i, UP)).and_then(|(n, up)| Some([n, up, g.free(n, UP)?]));
        let (what, size, more) = if let Some(all) = both(EAST) {
            (What::DoubleXY, [2, 2, 1], all.to_vec())
        } else if let Some(all) = both(NORTH) {
            (What::DoubleYZ, [1, 2, 2], all.to_vec())
        } else if let Some(n) = g.free(i, NORTH) {
            (What::DoubleZ, [1, 1, 2], vec![n])
        } else if let Some(n) = g.free(i, EAST) {
            (What::DoubleX, [2, 1, 1], vec![n])
        } else if let Some(n) = g.free(i, UP) {
            (What::DoubleY, [1, 2, 1], vec![n])
        } else if [WEST, EAST, NORTH, SOUTH, UP].iter().all(|d| !g.0[i].open[*d]) {
            (What::Top, [1, 1, 1], Vec::new())
        } else {
            (What::Simple(p.r.next_int_bounded(3)), [1, 1, 1], Vec::new())
        };
        more.into_iter().chain([i]).for_each(|n| g.0[n].taken = true);
        add(&g, what, i, size);
    }
    let part = |a: [i32; 3], b: [i32; 3]| {
        let c = |p: [i32; 3]| spot(&own, Some(way), p[0], p[1], p[2]);
        let (a, b) = (c(a), c(b));
        Area::new([a.x, a.y, a.z], [b.x, b.y, b.z])
    };
    let n = p.r.next_int();
    rooms.push((What::Wing(n & 1), part([1, 1, 1], [23, 8, 21]), 0));
    rooms.push((What::Wing(n.wrapping_add(1) & 1), part([34, 1, 1], [56, 8, 21]), 0));
    rooms.push((What::Penthouse, part([22, 13, 22], [35, 17, 35]), 0));
    Some(vec![Piece::new(own, Monument { way, graph: g, rooms })])
}


impl Brush<'_, '_> {
    /// Fills with water, or with air above the sea. Ice stays.
    fn flood(&mut self, to: Span) {
        let water = default_state(block::WATER);
        self.cells(to, |b, x, y, z| {
            let p = b.at(x, y, z);
            let old = b.s.w.get(p);
            if matches!(old.block(), block::ICE | block::PACKED_ICE | block::BLUE_ICE | block::WATER) {
                return;
            }
            b.set(if p.y >= SEA_LEVEL { vs_data::AIR } else { water }, p);
        });
    }

    fn under_water(&mut self, s: State, to: Span) {
        let water = default_state(block::WATER);
        self.cells(to, |b, x, y, z| {
            let p = b.at(x, y, z);
            if b.s.w.get(p) == water {
                b.set(s, p);
            }
        });
    }

    /// Whether any of these columns is within the chunk.
    fn near(&self, [x0, z0, x1, z1]: [i32; 4]) -> bool {
        x1 >= self.low[0] && x0 <= self.high[0] && z1 >= self.low[2] && z0 <= self.high[2]
    }

    fn elder(&mut self, x: i32, y: i32, z: i32) {
        if self.inside(x, y, z) {
            let p = self.at(x, y, z);
            dweller(self.s, entity::ELDER_GUARDIAN, p.foot());
        }
    }

    fn floor(&mut self, x: i32, z: i32, down: bool) {
        let b = self;
        if down {
            b.fill(st!("prismarine"), [x, 0, z, x + 2, 0, z + 7]);
            b.fill(st!("prismarine"), [x + 5, 0, z, x + 7, 0, z + 7]);
            b.fill(st!("prismarine"), [x + 3, 0, z, x + 4, 0, z + 2]);
            b.fill(st!("prismarine"), [x + 3, 0, z + 5, x + 4, 0, z + 7]);
            b.fill(st!("prismarine_bricks"), [x + 3, 0, z + 2, x + 4, 0, z + 2]);
            b.fill(st!("prismarine_bricks"), [x + 3, 0, z + 5, x + 4, 0, z + 5]);
            b.fill(st!("prismarine_bricks"), [x + 2, 0, z + 3, x + 2, 0, z + 4]);
            b.fill(st!("prismarine_bricks"), [x + 5, 0, z + 3, x + 5, 0, z + 4]);
        } else {
            b.fill(st!("prismarine"), [x, 0, z, x + 7, 0, z + 7]);
        }
    }
}

impl Part for Monument {
    fn place(&self, s: &mut Site, own: &Area) {
        let b = &mut Brush::new(s, *own, Some(self.way));
        b.flood([0, 0, 0, 58, 64 - own.low[1], 58]);
        wing(b, false, 0);
        wing(b, true, 33);
        entrance_archs(b);
        entrance_wall(b);
        roof_piece(b);
        lower_wall(b);
        middle_wall(b);
        upper_wall(b);
        outside(b);
        let around = s.area;
        for (what, area, i) in self.rooms.iter().filter(|r| r.1.meets(&around)) {
            let b = &mut Brush::new(s, *area, Some(self.way));
            let (g, room) = (&self.graph, &self.graph.0[*i]);
            match *what {
                What::Entry => entry_room(b, room),
                What::Core => core_room(b),
                What::DoubleX => double_x_room(b, g, room),
                What::DoubleXY => double_x_y_room(b, g, room),
                What::DoubleY => double_y_room(b, g, room),
                What::DoubleYZ => double_y_z_room(b, g, room),
                What::DoubleZ => double_z_room(b, g, room),
                What::Top => simple_top_room(b, room),
                What::Simple(look) => simple_room(b, room, look),
                What::Wing(look) => wing_room(b, look),
                What::Penthouse => penthouse(b),
            }
        }
    }
}

/// Feet, and water all around.
fn outside(b: &mut Brush) {
    for i in 0..7 {
        let mut j = 0;
        while j < 7 {
            if j == 0 && i == 3 {
                j = 6;
            }
            for w in 0..4 {
                for d in 0..4 {
                    b.put(st!("prismarine_bricks"), i * 9 + w, 0, j * 9 + d);
                    b.column(st!("prismarine_bricks"), i * 9 + w, -1, j * 9 + d);
                }
            }
            j += if i != 0 && i != 6 { 6 } else { 1 };
        }
    }
    for i in 0..5 {
        b.flood([-1 - i, i * 2, -1 - i, -1 - i, 23, 58 + i]);
        b.flood([58 + i, i * 2, -1 - i, 58 + i, 23, 58 + i]);
        b.flood([-i, i * 2, -1 - i, 57 + i, 23, -1 - i]);
        b.flood([-i, i * 2, 58 + i, 57 + i, 23, 58 + i]);
    }
}

fn wing(b: &mut Brush, is_flipped: bool, xoff: i32) {

    if b.near([xoff, 0, xoff + 23, 20]) {
        b.fill(st!("prismarine"), [xoff, 0, 0, xoff + 24, 0, 20]);
        b.flood([xoff, 1, 0, xoff + 24, 10, 20]);
        for i in 0..4 {
            b.fill(st!("prismarine_bricks"), [xoff + i, i + 1, i, xoff + i, i + 1, 20]);
            b.fill(st!("prismarine_bricks"), [xoff + i + 7, i + 5, i + 7, xoff + i + 7, i + 5, 20]);
            b.fill(st!("prismarine_bricks"), [xoff + 17 - i, i + 5, i + 7, xoff + 17 - i, i + 5, 20]);
            b.fill(st!("prismarine_bricks"), [xoff + 24 - i, i + 1, i, xoff + 24 - i, i + 1, 20]);
            b.fill(st!("prismarine_bricks"), [xoff + i + 1, i + 1, i, xoff + 23 - i, i + 1, i]);
            b.fill(st!("prismarine_bricks"), [xoff + i + 8, i + 5, i + 7, xoff + 16 - i, i + 5, i + 7]);
        }
        b.fill(st!("prismarine"), [xoff + 4, 4, 4, xoff + 6, 4, 20]);
        b.fill(st!("prismarine"), [xoff + 7, 4, 4, xoff + 17, 4, 6]);
        b.fill(st!("prismarine"), [xoff + 18, 4, 4, xoff + 20, 4, 20]);
        b.fill(st!("prismarine"), [xoff + 11, 8, 11, xoff + 13, 8, 20]);
        b.put(st!("prismarine_bricks"), xoff + 12, 9, 12);
        b.put(st!("prismarine_bricks"), xoff + 12, 9, 15);
        b.put(st!("prismarine_bricks"), xoff + 12, 9, 18);
        let left_pos = xoff + (if is_flipped { 19 } else { 5 });
        let right_pos = xoff + (if is_flipped { 5 } else { 19 });
        for z in (5..=20).rev().step_by(3) {
            b.put(st!("prismarine_bricks"), left_pos, 5, z);
        }
        for z in (7..=19).rev().step_by(3) {
            b.put(st!("prismarine_bricks"), right_pos, 5, z);
        }
        for i in 0..4 {
            let pos = if is_flipped { xoff + 24 - (17 - i * 3) } else { xoff + 17 - i * 3 };
            b.put(st!("prismarine_bricks"), pos, 5, 5);
        }
        b.put(st!("prismarine_bricks"), right_pos, 5, 5);
        b.fill(st!("prismarine"), [xoff + 11, 1, 12, xoff + 13, 7, 12]);
        b.fill(st!("prismarine"), [xoff + 12, 1, 11, xoff + 12, 7, 13]);
    }
}

fn entrance_archs(b: &mut Brush) {
    if b.near([22, 5, 35, 17]) {
        b.flood([25, 0, 0, 32, 8, 20]);
        for i in 0..4 {
            b.fill(st!("prismarine_bricks"), [24, 2, 5 + i * 4, 24, 4, 5 + i * 4]);
            b.fill(st!("prismarine_bricks"), [22, 4, 5 + i * 4, 23, 4, 5 + i * 4]);
            b.put(st!("prismarine_bricks"), 25, 5, 5 + i * 4);
            b.put(st!("prismarine_bricks"), 26, 6, 5 + i * 4);
            b.put(st!("sea_lantern"), 26, 5, 5 + i * 4);
            b.fill(st!("prismarine_bricks"), [33, 2, 5 + i * 4, 33, 4, 5 + i * 4]);
            b.fill(st!("prismarine_bricks"), [34, 4, 5 + i * 4, 35, 4, 5 + i * 4]);
            b.put(st!("prismarine_bricks"), 32, 5, 5 + i * 4);
            b.put(st!("prismarine_bricks"), 31, 6, 5 + i * 4);
            b.put(st!("sea_lantern"), 31, 5, 5 + i * 4);
            b.fill(st!("prismarine"), [27, 6, 5 + i * 4, 30, 6, 5 + i * 4]);
        }
    }
}

fn entrance_wall(b: &mut Brush) {
    if b.near([15, 20, 42, 21]) {
        b.fill(st!("prismarine"), [15, 0, 21, 42, 0, 21]);
        b.flood([26, 1, 21, 31, 3, 21]);
        b.fill(st!("prismarine"), [21, 12, 21, 36, 12, 21]);
        b.fill(st!("prismarine"), [17, 11, 21, 40, 11, 21]);
        b.fill(st!("prismarine"), [16, 10, 21, 41, 10, 21]);
        b.fill(st!("prismarine"), [15, 7, 21, 42, 9, 21]);
        b.fill(st!("prismarine"), [16, 6, 21, 41, 6, 21]);
        b.fill(st!("prismarine"), [17, 5, 21, 40, 5, 21]);
        b.fill(st!("prismarine"), [21, 4, 21, 36, 4, 21]);
        b.fill(st!("prismarine"), [22, 3, 21, 26, 3, 21]);
        b.fill(st!("prismarine"), [31, 3, 21, 35, 3, 21]);
        b.fill(st!("prismarine"), [23, 2, 21, 25, 2, 21]);
        b.fill(st!("prismarine"), [32, 2, 21, 34, 2, 21]);
        b.fill(st!("prismarine_bricks"), [28, 4, 20, 29, 4, 21]);
        b.put(st!("prismarine_bricks"), 27, 3, 21);
        b.put(st!("prismarine_bricks"), 30, 3, 21);
        b.put(st!("prismarine_bricks"), 26, 2, 21);
        b.put(st!("prismarine_bricks"), 31, 2, 21);
        b.put(st!("prismarine_bricks"), 25, 1, 21);
        b.put(st!("prismarine_bricks"), 32, 1, 21);
        for i in 0..7 {
            b.put(st!("dark_prismarine"), 28 - i, 6 + i, 21);
            b.put(st!("dark_prismarine"), 29 + i, 6 + i, 21);
        }
        for i in 0..4 {
            b.put(st!("dark_prismarine"), 28 - i, 9 + i, 21);
            b.put(st!("dark_prismarine"), 29 + i, 9 + i, 21);
        }
        b.put(st!("dark_prismarine"), 28, 12, 21);
        b.put(st!("dark_prismarine"), 29, 12, 21);
        for i in 0..3 {
            b.put(st!("dark_prismarine"), 22 - i * 2, 8, 21);
            b.put(st!("dark_prismarine"), 22 - i * 2, 9, 21);
            b.put(st!("dark_prismarine"), 35 + i * 2, 8, 21);
            b.put(st!("dark_prismarine"), 35 + i * 2, 9, 21);
        }
        b.flood([15, 13, 21, 42, 15, 21]);
        b.flood([15, 1, 21, 15, 6, 21]);
        b.flood([16, 1, 21, 16, 5, 21]);
        b.flood([17, 1, 21, 20, 4, 21]);
        b.flood([21, 1, 21, 21, 3, 21]);
        b.flood([22, 1, 21, 22, 2, 21]);
        b.flood([23, 1, 21, 24, 1, 21]);
        b.flood([42, 1, 21, 42, 6, 21]);
        b.flood([41, 1, 21, 41, 5, 21]);
        b.flood([37, 1, 21, 40, 4, 21]);
        b.flood([36, 1, 21, 36, 3, 21]);
        b.flood([33, 1, 21, 34, 1, 21]);
        b.flood([35, 1, 21, 35, 2, 21]);
    }
}

fn roof_piece(b: &mut Brush) {
    if b.near([21, 21, 36, 36]) {
        b.fill(st!("prismarine"), [21, 0, 22, 36, 0, 36]);
        b.flood([21, 1, 22, 36, 23, 36]);
        for i in 0..4 {
            b.fill(st!("prismarine_bricks"), [21 + i, 13 + i, 21 + i, 36 - i, 13 + i, 21 + i]);
            b.fill(st!("prismarine_bricks"), [21 + i, 13 + i, 36 - i, 36 - i, 13 + i, 36 - i]);
            b.fill(st!("prismarine_bricks"), [21 + i, 13 + i, 22 + i, 21 + i, 13 + i, 35 - i]);
            b.fill(st!("prismarine_bricks"), [36 - i, 13 + i, 22 + i, 36 - i, 13 + i, 35 - i]);
        }
        b.fill(st!("prismarine"), [25, 16, 25, 32, 16, 32]);
        b.fill(st!("prismarine_bricks"), [25, 17, 25, 25, 19, 25]);
        b.fill(st!("prismarine_bricks"), [32, 17, 25, 32, 19, 25]);
        b.fill(st!("prismarine_bricks"), [25, 17, 32, 25, 19, 32]);
        b.fill(st!("prismarine_bricks"), [32, 17, 32, 32, 19, 32]);
        b.put(st!("prismarine_bricks"), 26, 20, 26);
        b.put(st!("prismarine_bricks"), 27, 21, 27);
        b.put(st!("sea_lantern"), 27, 20, 27);
        b.put(st!("prismarine_bricks"), 26, 20, 31);
        b.put(st!("prismarine_bricks"), 27, 21, 30);
        b.put(st!("sea_lantern"), 27, 20, 30);
        b.put(st!("prismarine_bricks"), 31, 20, 31);
        b.put(st!("prismarine_bricks"), 30, 21, 30);
        b.put(st!("sea_lantern"), 30, 20, 30);
        b.put(st!("prismarine_bricks"), 31, 20, 26);
        b.put(st!("prismarine_bricks"), 30, 21, 27);
        b.put(st!("sea_lantern"), 30, 20, 27);
        b.fill(st!("prismarine"), [28, 21, 27, 29, 21, 27]);
        b.fill(st!("prismarine"), [27, 21, 28, 27, 21, 29]);
        b.fill(st!("prismarine"), [28, 21, 30, 29, 21, 30]);
        b.fill(st!("prismarine"), [30, 21, 28, 30, 21, 29]);
    }
}

fn lower_wall(b: &mut Brush) {
    if b.near([0, 21, 6, 58]) {
        b.fill(st!("prismarine"), [0, 0, 21, 6, 0, 57]);
        b.flood([0, 1, 21, 6, 7, 57]);
        b.fill(st!("prismarine"), [4, 4, 21, 6, 4, 53]);
        for i in 0..4 {
            b.fill(st!("prismarine_bricks"), [i, i + 1, 21, i, i + 1, 57 - i]);
        }
        for z in (23..53).step_by(3) {
            b.put(st!("prismarine_bricks"), 5, 5, z);
        }
        b.put(st!("prismarine_bricks"), 5, 5, 52);
        for i in 0..4 {
            b.fill(st!("prismarine_bricks"), [i, i + 1, 21, i, i + 1, 57 - i]);
        }
        b.fill(st!("prismarine"), [4, 1, 52, 6, 3, 52]);
        b.fill(st!("prismarine"), [5, 1, 51, 5, 3, 53]);
    }
    if b.near([51, 21, 58, 58]) {
        b.fill(st!("prismarine"), [51, 0, 21, 57, 0, 57]);
        b.flood([51, 1, 21, 57, 7, 57]);
        b.fill(st!("prismarine"), [51, 4, 21, 53, 4, 53]);
        for i in 0..4 {
            b.fill(st!("prismarine_bricks"), [57 - i, i + 1, 21, 57 - i, i + 1, 57 - i]);
        }
        for z in (23..53).step_by(3) {
            b.put(st!("prismarine_bricks"), 52, 5, z);
        }
        b.put(st!("prismarine_bricks"), 52, 5, 52);
        b.fill(st!("prismarine"), [51, 1, 52, 53, 3, 52]);
        b.fill(st!("prismarine"), [52, 1, 51, 52, 3, 53]);
    }
    if b.near([0, 51, 57, 57]) {
        b.fill(st!("prismarine"), [7, 0, 51, 50, 0, 57]);
        b.flood([7, 1, 51, 50, 10, 57]);
        for i in 0..4 {
            b.fill(st!("prismarine_bricks"), [i + 1, i + 1, 57 - i, 56 - i, i + 1, 57 - i]);
        }
    }
}

fn middle_wall(b: &mut Brush) {
    if b.near([7, 21, 13, 50]) {
        b.fill(st!("prismarine"), [7, 0, 21, 13, 0, 50]);
        b.flood([7, 1, 21, 13, 10, 50]);
        b.fill(st!("prismarine"), [11, 8, 21, 13, 8, 53]);
        for i in 0..4 {
            b.fill(st!("prismarine_bricks"), [i + 7, i + 5, 21, i + 7, i + 5, 54]);
        }
        for z in (21..=45).step_by(3) {
            b.put(st!("prismarine_bricks"), 12, 9, z);
        }
    }
    if b.near([44, 21, 50, 54]) {
        b.fill(st!("prismarine"), [44, 0, 21, 50, 0, 50]);
        b.flood([44, 1, 21, 50, 10, 50]);
        b.fill(st!("prismarine"), [44, 8, 21, 46, 8, 53]);
        for i in 0..4 {
            b.fill(st!("prismarine_bricks"), [50 - i, i + 5, 21, 50 - i, i + 5, 54]);
        }
        for z in (21..=45).step_by(3) {
            b.put(st!("prismarine_bricks"), 45, 9, z);
        }
    }
    if b.near([8, 44, 49, 54]) {
        b.fill(st!("prismarine"), [14, 0, 44, 43, 0, 50]);
        b.flood([14, 1, 44, 43, 10, 50]);
        for x in (12..=45).step_by(3) {
            b.put(st!("prismarine_bricks"), x, 9, 45);
            b.put(st!("prismarine_bricks"), x, 9, 52);
            if x == 12 || x == 18 || x == 24 || x == 33 || x == 39 || x == 45 {
                b.put(st!("prismarine_bricks"), x, 9, 47);
                b.put(st!("prismarine_bricks"), x, 9, 50);
                b.put(st!("prismarine_bricks"), x, 10, 45);
                b.put(st!("prismarine_bricks"), x, 10, 46);
                b.put(st!("prismarine_bricks"), x, 10, 51);
                b.put(st!("prismarine_bricks"), x, 10, 52);
                b.put(st!("prismarine_bricks"), x, 11, 47);
                b.put(st!("prismarine_bricks"), x, 11, 50);
                b.put(st!("prismarine_bricks"), x, 12, 48);
                b.put(st!("prismarine_bricks"), x, 12, 49);
            }
        }
        for i in 0..3 {
            b.fill(st!("prismarine"), [8 + i, 5 + i, 54, 49 - i, 5 + i, 54]);
        }
        b.fill(st!("prismarine_bricks"), [11, 8, 54, 46, 8, 54]);
        b.fill(st!("prismarine"), [14, 8, 44, 43, 8, 53]);
    }
}

fn upper_wall(b: &mut Brush) {
    if b.near([14, 21, 20, 43]) {
        b.fill(st!("prismarine"), [14, 0, 21, 20, 0, 43]);
        b.flood([14, 1, 22, 20, 14, 43]);
        b.fill(st!("prismarine"), [18, 12, 22, 20, 12, 39]);
        b.fill(st!("prismarine_bricks"), [18, 12, 21, 20, 12, 21]);
        for i in 0..4 {
            b.fill(st!("prismarine_bricks"), [i + 14, i + 9, 21, i + 14, i + 9, 43 - i]);
        }
        for z in (23..=39).step_by(3) {
            b.put(st!("prismarine_bricks"), 19, 13, z);
        }
    }
    if b.near([37, 21, 43, 43]) {
        b.fill(st!("prismarine"), [37, 0, 21, 43, 0, 43]);
        b.flood([37, 1, 22, 43, 14, 43]);
        b.fill(st!("prismarine"), [37, 12, 22, 39, 12, 39]);
        b.fill(st!("prismarine_bricks"), [37, 12, 21, 39, 12, 21]);
        for i in 0..4 {
            b.fill(st!("prismarine_bricks"), [43 - i, i + 9, 21, 43 - i, i + 9, 43 - i]);
        }
        for z in (23..=39).step_by(3) {
            b.put(st!("prismarine_bricks"), 38, 13, z);
        }
    }
    if b.near([15, 37, 42, 43]) {
        b.fill(st!("prismarine"), [21, 0, 37, 36, 0, 43]);
        b.flood([21, 1, 37, 36, 14, 43]);
        b.fill(st!("prismarine"), [21, 12, 37, 36, 12, 39]);
        for i in 0..4 {
            b.fill(st!("prismarine_bricks"), [15 + i, i + 9, 43 - i, 42 - i, i + 9, 43 - i]);
        }
        for x in (21..=36).step_by(3) {
            b.put(st!("prismarine_bricks"), x, 13, 38);
        }
    }
}

fn core_room(b: &mut Brush) {
    b.under_water(st!("prismarine"), [1, 8, 0, 14, 8, 14]);
    let block = st!("prismarine_bricks");
    b.fill(block, [0, 7, 0, 0, 7, 15]);
    b.fill(block, [15, 7, 0, 15, 7, 15]);
    b.fill(block, [1, 7, 0, 15, 7, 0]);
    b.fill(block, [1, 7, 15, 14, 7, 15]);
    for yx in 1..=6 {
        let block = if yx == 2 || yx == 6 { st!("prismarine") } else { st!("prismarine_bricks") };
        for x in (0..=15).step_by(15) {
            b.fill(block, [x, yx, 0, x, yx, 1]);
            b.fill(block, [x, yx, 6, x, yx, 9]);
            b.fill(block, [x, yx, 14, x, yx, 15]);
        }
        b.fill(block, [1, yx, 0, 1, yx, 0]);
        b.fill(block, [6, yx, 0, 9, yx, 0]);
        b.fill(block, [14, yx, 0, 14, yx, 0]);
        b.fill(block, [1, yx, 15, 14, yx, 15]);
    }
    b.fill(st!("dark_prismarine"), [6, 3, 6, 9, 6, 9]);
    b.fill(st!("gold_block"), [7, 4, 7, 8, 5, 8]);
    for yx in (3..=6).step_by(3) {
        for x in (6..=9).step_by(3) {
            b.put(st!("sea_lantern"), x, yx, 6);
            b.put(st!("sea_lantern"), x, yx, 9);
        }
    }
    b.fill(st!("prismarine_bricks"), [5, 1, 6, 5, 2, 6]);
    b.fill(st!("prismarine_bricks"), [5, 1, 9, 5, 2, 9]);
    b.fill(st!("prismarine_bricks"), [10, 1, 6, 10, 2, 6]);
    b.fill(st!("prismarine_bricks"), [10, 1, 9, 10, 2, 9]);
    b.fill(st!("prismarine_bricks"), [6, 1, 5, 6, 2, 5]);
    b.fill(st!("prismarine_bricks"), [9, 1, 5, 9, 2, 5]);
    b.fill(st!("prismarine_bricks"), [6, 1, 10, 6, 2, 10]);
    b.fill(st!("prismarine_bricks"), [9, 1, 10, 9, 2, 10]);
    b.fill(st!("prismarine_bricks"), [5, 2, 5, 5, 6, 5]);
    b.fill(st!("prismarine_bricks"), [5, 2, 10, 5, 6, 10]);
    b.fill(st!("prismarine_bricks"), [10, 2, 5, 10, 6, 5]);
    b.fill(st!("prismarine_bricks"), [10, 2, 10, 10, 6, 10]);
    b.fill(st!("prismarine_bricks"), [5, 7, 1, 5, 7, 6]);
    b.fill(st!("prismarine_bricks"), [10, 7, 1, 10, 7, 6]);
    b.fill(st!("prismarine_bricks"), [5, 7, 9, 5, 7, 14]);
    b.fill(st!("prismarine_bricks"), [10, 7, 9, 10, 7, 14]);
    b.fill(st!("prismarine_bricks"), [1, 7, 5, 6, 7, 5]);
    b.fill(st!("prismarine_bricks"), [1, 7, 10, 6, 7, 10]);
    b.fill(st!("prismarine_bricks"), [9, 7, 5, 14, 7, 5]);
    b.fill(st!("prismarine_bricks"), [9, 7, 10, 14, 7, 10]);
    b.fill(st!("prismarine_bricks"), [2, 1, 2, 2, 1, 3]);
    b.fill(st!("prismarine_bricks"), [3, 1, 2, 3, 1, 2]);
    b.fill(st!("prismarine_bricks"), [13, 1, 2, 13, 1, 3]);
    b.fill(st!("prismarine_bricks"), [12, 1, 2, 12, 1, 2]);
    b.fill(st!("prismarine_bricks"), [2, 1, 12, 2, 1, 13]);
    b.fill(st!("prismarine_bricks"), [3, 1, 13, 3, 1, 13]);
    b.fill(st!("prismarine_bricks"), [13, 1, 12, 13, 1, 13]);
    b.fill(st!("prismarine_bricks"), [12, 1, 13, 12, 1, 13]);
}

fn double_x_room(b: &mut Brush, g: &Graph, room: &Cell) {
    let east = g.beside(room, EAST);
    let west = room;
    if room.index / 25 > 0 {
        b.floor(8, 0, east.open[DOWN]);
        b.floor(0, 0, west.open[DOWN]);
    }
    if west.next[UP].is_none() {
        b.under_water(st!("prismarine"), [1, 4, 1, 7, 4, 6]);
    }
    if east.next[UP].is_none() {
        b.under_water(st!("prismarine"), [8, 4, 1, 14, 4, 6]);
    }
    b.fill(st!("prismarine_bricks"), [0, 3, 0, 0, 3, 7]);
    b.fill(st!("prismarine_bricks"), [15, 3, 0, 15, 3, 7]);
    b.fill(st!("prismarine_bricks"), [1, 3, 0, 15, 3, 0]);
    b.fill(st!("prismarine_bricks"), [1, 3, 7, 14, 3, 7]);
    b.fill(st!("prismarine"), [0, 2, 0, 0, 2, 7]);
    b.fill(st!("prismarine"), [15, 2, 0, 15, 2, 7]);
    b.fill(st!("prismarine"), [1, 2, 0, 15, 2, 0]);
    b.fill(st!("prismarine"), [1, 2, 7, 14, 2, 7]);
    b.fill(st!("prismarine_bricks"), [0, 1, 0, 0, 1, 7]);
    b.fill(st!("prismarine_bricks"), [15, 1, 0, 15, 1, 7]);
    b.fill(st!("prismarine_bricks"), [1, 1, 0, 15, 1, 0]);
    b.fill(st!("prismarine_bricks"), [1, 1, 7, 14, 1, 7]);
    b.fill(st!("prismarine_bricks"), [5, 1, 0, 10, 1, 4]);
    b.fill(st!("prismarine"), [6, 2, 0, 9, 2, 3]);
    b.fill(st!("prismarine_bricks"), [5, 3, 0, 10, 3, 4]);
    b.put(st!("sea_lantern"), 6, 2, 3);
    b.put(st!("sea_lantern"), 9, 2, 3);
    if west.open[SOUTH] {
        b.flood([3, 1, 0, 4, 2, 0]);
    }
    if west.open[NORTH] {
        b.flood([3, 1, 7, 4, 2, 7]);
    }
    if west.open[WEST] {
        b.flood([0, 1, 3, 0, 2, 4]);
    }
    if east.open[SOUTH] {
        b.flood([11, 1, 0, 12, 2, 0]);
    }
    if east.open[NORTH] {
        b.flood([11, 1, 7, 12, 2, 7]);
    }
    if east.open[EAST] {
        b.flood([15, 1, 3, 15, 2, 4]);
    }
}

fn double_x_y_room(b: &mut Brush, g: &Graph, room: &Cell) {
    let east = g.beside(room, EAST);
    let west = room;
    let west_up = g.beside(west, UP);
    let east_up = g.beside(east, UP);
    if room.index / 25 > 0 {
        b.floor(8, 0, east.open[DOWN]);
        b.floor(0, 0, west.open[DOWN]);
    }
    if west_up.next[UP].is_none() {
        b.under_water(st!("prismarine"), [1, 8, 1, 7, 8, 6]);
    }
    if east_up.next[UP].is_none() {
        b.under_water(st!("prismarine"), [8, 8, 1, 14, 8, 6]);
    }
    for y in 1..=7 {
        let block = if y == 2 || y == 6 { st!("prismarine") } else { st!("prismarine_bricks") };
        b.fill(block, [0, y, 0, 0, y, 7]);
        b.fill(block, [15, y, 0, 15, y, 7]);
        b.fill(block, [1, y, 0, 15, y, 0]);
        b.fill(block, [1, y, 7, 14, y, 7]);
    }
    b.fill(st!("prismarine_bricks"), [2, 1, 3, 2, 7, 4]);
    b.fill(st!("prismarine_bricks"), [3, 1, 2, 4, 7, 2]);
    b.fill(st!("prismarine_bricks"), [3, 1, 5, 4, 7, 5]);
    b.fill(st!("prismarine_bricks"), [13, 1, 3, 13, 7, 4]);
    b.fill(st!("prismarine_bricks"), [11, 1, 2, 12, 7, 2]);
    b.fill(st!("prismarine_bricks"), [11, 1, 5, 12, 7, 5]);
    b.fill(st!("prismarine_bricks"), [5, 1, 3, 5, 3, 4]);
    b.fill(st!("prismarine_bricks"), [10, 1, 3, 10, 3, 4]);
    b.fill(st!("prismarine_bricks"), [5, 7, 2, 10, 7, 5]);
    b.fill(st!("prismarine_bricks"), [5, 5, 2, 5, 7, 2]);
    b.fill(st!("prismarine_bricks"), [10, 5, 2, 10, 7, 2]);
    b.fill(st!("prismarine_bricks"), [5, 5, 5, 5, 7, 5]);
    b.fill(st!("prismarine_bricks"), [10, 5, 5, 10, 7, 5]);
    b.put(st!("prismarine_bricks"), 6, 6, 2);
    b.put(st!("prismarine_bricks"), 9, 6, 2);
    b.put(st!("prismarine_bricks"), 6, 6, 5);
    b.put(st!("prismarine_bricks"), 9, 6, 5);
    b.fill(st!("prismarine_bricks"), [5, 4, 3, 6, 4, 4]);
    b.fill(st!("prismarine_bricks"), [9, 4, 3, 10, 4, 4]);
    b.put(st!("sea_lantern"), 5, 4, 2);
    b.put(st!("sea_lantern"), 5, 4, 5);
    b.put(st!("sea_lantern"), 10, 4, 2);
    b.put(st!("sea_lantern"), 10, 4, 5);
    if west.open[SOUTH] {
        b.flood([3, 1, 0, 4, 2, 0]);
    }
    if west.open[NORTH] {
        b.flood([3, 1, 7, 4, 2, 7]);
    }
    if west.open[WEST] {
        b.flood([0, 1, 3, 0, 2, 4]);
    }
    if east.open[SOUTH] {
        b.flood([11, 1, 0, 12, 2, 0]);
    }
    if east.open[NORTH] {
        b.flood([11, 1, 7, 12, 2, 7]);
    }
    if east.open[EAST] {
        b.flood([15, 1, 3, 15, 2, 4]);
    }
    if west_up.open[SOUTH] {
        b.flood([3, 5, 0, 4, 6, 0]);
    }
    if west_up.open[NORTH] {
        b.flood([3, 5, 7, 4, 6, 7]);
    }
    if west_up.open[WEST] {
        b.flood([0, 5, 3, 0, 6, 4]);
    }
    if east_up.open[SOUTH] {
        b.flood([11, 5, 0, 12, 6, 0]);
    }
    if east_up.open[NORTH] {
        b.flood([11, 5, 7, 12, 6, 7]);
    }
    if east_up.open[EAST] {
        b.flood([15, 5, 3, 15, 6, 4]);
    }
}

fn double_y_room(b: &mut Brush, g: &Graph, room: &Cell) {
    if room.index / 25 > 0 {
        b.floor(0, 0, room.open[DOWN]);
    }
    let above = g.beside(room, UP);
    if above.next[UP].is_none() {
        b.under_water(st!("prismarine"), [1, 8, 1, 6, 8, 6]);
    }
    b.fill(st!("prismarine_bricks"), [0, 4, 0, 0, 4, 7]);
    b.fill(st!("prismarine_bricks"), [7, 4, 0, 7, 4, 7]);
    b.fill(st!("prismarine_bricks"), [1, 4, 0, 6, 4, 0]);
    b.fill(st!("prismarine_bricks"), [1, 4, 7, 6, 4, 7]);
    b.fill(st!("prismarine_bricks"), [2, 4, 1, 2, 4, 2]);
    b.fill(st!("prismarine_bricks"), [1, 4, 2, 1, 4, 2]);
    b.fill(st!("prismarine_bricks"), [5, 4, 1, 5, 4, 2]);
    b.fill(st!("prismarine_bricks"), [6, 4, 2, 6, 4, 2]);
    b.fill(st!("prismarine_bricks"), [2, 4, 5, 2, 4, 6]);
    b.fill(st!("prismarine_bricks"), [1, 4, 5, 1, 4, 5]);
    b.fill(st!("prismarine_bricks"), [5, 4, 5, 5, 4, 6]);
    b.fill(st!("prismarine_bricks"), [6, 4, 5, 6, 4, 5]);
    let mut definition = room;
    for y in (1..=5).step_by(4) {
        if definition.open[SOUTH] {
            b.fill(st!("prismarine_bricks"), [2, y, 0, 2, y + 2, 0]);
            b.fill(st!("prismarine_bricks"), [5, y, 0, 5, y + 2, 0]);
            b.fill(st!("prismarine_bricks"), [3, y + 2, 0, 4, y + 2, 0]);
        } else {
            b.fill(st!("prismarine_bricks"), [0, y, 0, 7, y + 2, 0]);
            b.fill(st!("prismarine"), [0, y + 1, 0, 7, y + 1, 0]);
        }
        if definition.open[NORTH] {
            b.fill(st!("prismarine_bricks"), [2, y, 7, 2, y + 2, 7]);
            b.fill(st!("prismarine_bricks"), [5, y, 7, 5, y + 2, 7]);
            b.fill(st!("prismarine_bricks"), [3, y + 2, 7, 4, y + 2, 7]);
        } else {
            b.fill(st!("prismarine_bricks"), [0, y, 7, 7, y + 2, 7]);
            b.fill(st!("prismarine"), [0, y + 1, 7, 7, y + 1, 7]);
        }
        if definition.open[WEST] {
            b.fill(st!("prismarine_bricks"), [0, y, 2, 0, y + 2, 2]);
            b.fill(st!("prismarine_bricks"), [0, y, 5, 0, y + 2, 5]);
            b.fill(st!("prismarine_bricks"), [0, y + 2, 3, 0, y + 2, 4]);
        } else {
            b.fill(st!("prismarine_bricks"), [0, y, 0, 0, y + 2, 7]);
            b.fill(st!("prismarine"), [0, y + 1, 0, 0, y + 1, 7]);
        }
        if definition.open[EAST] {
            b.fill(st!("prismarine_bricks"), [7, y, 2, 7, y + 2, 2]);
            b.fill(st!("prismarine_bricks"), [7, y, 5, 7, y + 2, 5]);
            b.fill(st!("prismarine_bricks"), [7, y + 2, 3, 7, y + 2, 4]);
        } else {
            b.fill(st!("prismarine_bricks"), [7, y, 0, 7, y + 2, 7]);
            b.fill(st!("prismarine"), [7, y + 1, 0, 7, y + 1, 7]);
        }
        definition = above;
    }
}

fn double_y_z_room(b: &mut Brush, g: &Graph, room: &Cell) {
    let north = g.beside(room, NORTH);
    let south = room;
    let north_up = g.beside(north, UP);
    let south_up = g.beside(south, UP);
    if room.index / 25 > 0 {
        b.floor(0, 8, north.open[DOWN]);
        b.floor(0, 0, south.open[DOWN]);
    }
    if south_up.next[UP].is_none() {
        b.under_water(st!("prismarine"), [1, 8, 1, 6, 8, 7]);
    }
    if north_up.next[UP].is_none() {
        b.under_water(st!("prismarine"), [1, 8, 8, 6, 8, 14]);
    }
    for y in 1..=7 {
        let block = if y == 2 || y == 6 { st!("prismarine") } else { st!("prismarine_bricks") };
        b.fill(block, [0, y, 0, 0, y, 15]);
        b.fill(block, [7, y, 0, 7, y, 15]);
        b.fill(block, [1, y, 0, 6, y, 0]);
        b.fill(block, [1, y, 15, 6, y, 15]);
    }
    for y in 1..=7 {
        let block = if y == 2 || y == 6 { st!("sea_lantern") } else { st!("dark_prismarine") };
        b.fill(block, [3, y, 7, 4, y, 8]);
    }
    if south.open[SOUTH] {
        b.flood([3, 1, 0, 4, 2, 0]);
    }
    if south.open[EAST] {
        b.flood([7, 1, 3, 7, 2, 4]);
    }
    if south.open[WEST] {
        b.flood([0, 1, 3, 0, 2, 4]);
    }
    if north.open[NORTH] {
        b.flood([3, 1, 15, 4, 2, 15]);
    }
    if north.open[WEST] {
        b.flood([0, 1, 11, 0, 2, 12]);
    }
    if north.open[EAST] {
        b.flood([7, 1, 11, 7, 2, 12]);
    }
    if south_up.open[SOUTH] {
        b.flood([3, 5, 0, 4, 6, 0]);
    }
    if south_up.open[EAST] {
        b.flood([7, 5, 3, 7, 6, 4]);
        b.fill(st!("prismarine_bricks"), [5, 4, 2, 6, 4, 5]);
        b.fill(st!("prismarine_bricks"), [6, 1, 2, 6, 3, 2]);
        b.fill(st!("prismarine_bricks"), [6, 1, 5, 6, 3, 5]);
    }
    if south_up.open[WEST] {
        b.flood([0, 5, 3, 0, 6, 4]);
        b.fill(st!("prismarine_bricks"), [1, 4, 2, 2, 4, 5]);
        b.fill(st!("prismarine_bricks"), [1, 1, 2, 1, 3, 2]);
        b.fill(st!("prismarine_bricks"), [1, 1, 5, 1, 3, 5]);
    }
    if north_up.open[NORTH] {
        b.flood([3, 5, 15, 4, 6, 15]);
    }
    if north_up.open[WEST] {
        b.flood([0, 5, 11, 0, 6, 12]);
        b.fill(st!("prismarine_bricks"), [1, 4, 10, 2, 4, 13]);
        b.fill(st!("prismarine_bricks"), [1, 1, 10, 1, 3, 10]);
        b.fill(st!("prismarine_bricks"), [1, 1, 13, 1, 3, 13]);
    }
    if north_up.open[EAST] {
        b.flood([7, 5, 11, 7, 6, 12]);
        b.fill(st!("prismarine_bricks"), [5, 4, 10, 6, 4, 13]);
        b.fill(st!("prismarine_bricks"), [6, 1, 10, 6, 3, 10]);
        b.fill(st!("prismarine_bricks"), [6, 1, 13, 6, 3, 13]);
    }
}

fn double_z_room(b: &mut Brush, g: &Graph, room: &Cell) {
    let north = g.beside(room, NORTH);
    let south = room;
    if room.index / 25 > 0 {
        b.floor(0, 8, north.open[DOWN]);
        b.floor(0, 0, south.open[DOWN]);
    }
    if south.next[UP].is_none() {
        b.under_water(st!("prismarine"), [1, 4, 1, 6, 4, 7]);
    }
    if north.next[UP].is_none() {
        b.under_water(st!("prismarine"), [1, 4, 8, 6, 4, 14]);
    }
    b.fill(st!("prismarine_bricks"), [0, 3, 0, 0, 3, 15]);
    b.fill(st!("prismarine_bricks"), [7, 3, 0, 7, 3, 15]);
    b.fill(st!("prismarine_bricks"), [1, 3, 0, 7, 3, 0]);
    b.fill(st!("prismarine_bricks"), [1, 3, 15, 6, 3, 15]);
    b.fill(st!("prismarine"), [0, 2, 0, 0, 2, 15]);
    b.fill(st!("prismarine"), [7, 2, 0, 7, 2, 15]);
    b.fill(st!("prismarine"), [1, 2, 0, 7, 2, 0]);
    b.fill(st!("prismarine"), [1, 2, 15, 6, 2, 15]);
    b.fill(st!("prismarine_bricks"), [0, 1, 0, 0, 1, 15]);
    b.fill(st!("prismarine_bricks"), [7, 1, 0, 7, 1, 15]);
    b.fill(st!("prismarine_bricks"), [1, 1, 0, 7, 1, 0]);
    b.fill(st!("prismarine_bricks"), [1, 1, 15, 6, 1, 15]);
    b.fill(st!("prismarine_bricks"), [1, 1, 1, 1, 1, 2]);
    b.fill(st!("prismarine_bricks"), [6, 1, 1, 6, 1, 2]);
    b.fill(st!("prismarine_bricks"), [1, 3, 1, 1, 3, 2]);
    b.fill(st!("prismarine_bricks"), [6, 3, 1, 6, 3, 2]);
    b.fill(st!("prismarine_bricks"), [1, 1, 13, 1, 1, 14]);
    b.fill(st!("prismarine_bricks"), [6, 1, 13, 6, 1, 14]);
    b.fill(st!("prismarine_bricks"), [1, 3, 13, 1, 3, 14]);
    b.fill(st!("prismarine_bricks"), [6, 3, 13, 6, 3, 14]);
    b.fill(st!("prismarine_bricks"), [2, 1, 6, 2, 3, 6]);
    b.fill(st!("prismarine_bricks"), [5, 1, 6, 5, 3, 6]);
    b.fill(st!("prismarine_bricks"), [2, 1, 9, 2, 3, 9]);
    b.fill(st!("prismarine_bricks"), [5, 1, 9, 5, 3, 9]);
    b.fill(st!("prismarine_bricks"), [3, 2, 6, 4, 2, 6]);
    b.fill(st!("prismarine_bricks"), [3, 2, 9, 4, 2, 9]);
    b.fill(st!("prismarine_bricks"), [2, 2, 7, 2, 2, 8]);
    b.fill(st!("prismarine_bricks"), [5, 2, 7, 5, 2, 8]);
    b.put(st!("sea_lantern"), 2, 2, 5);
    b.put(st!("sea_lantern"), 5, 2, 5);
    b.put(st!("sea_lantern"), 2, 2, 10);
    b.put(st!("sea_lantern"), 5, 2, 10);
    b.put(st!("prismarine_bricks"), 2, 3, 5);
    b.put(st!("prismarine_bricks"), 5, 3, 5);
    b.put(st!("prismarine_bricks"), 2, 3, 10);
    b.put(st!("prismarine_bricks"), 5, 3, 10);
    if south.open[SOUTH] {
        b.flood([3, 1, 0, 4, 2, 0]);
    }
    if south.open[EAST] {
        b.flood([7, 1, 3, 7, 2, 4]);
    }
    if south.open[WEST] {
        b.flood([0, 1, 3, 0, 2, 4]);
    }
    if north.open[NORTH] {
        b.flood([3, 1, 15, 4, 2, 15]);
    }
    if north.open[WEST] {
        b.flood([0, 1, 11, 0, 2, 12]);
    }
    if north.open[EAST] {
        b.flood([7, 1, 11, 7, 2, 12]);
    }
}

fn entry_room(b: &mut Brush, room: &Cell) {
    b.fill(st!("prismarine_bricks"), [0, 3, 0, 2, 3, 7]);
    b.fill(st!("prismarine_bricks"), [5, 3, 0, 7, 3, 7]);
    b.fill(st!("prismarine_bricks"), [0, 2, 0, 1, 2, 7]);
    b.fill(st!("prismarine_bricks"), [6, 2, 0, 7, 2, 7]);
    b.fill(st!("prismarine_bricks"), [0, 1, 0, 0, 1, 7]);
    b.fill(st!("prismarine_bricks"), [7, 1, 0, 7, 1, 7]);
    b.fill(st!("prismarine_bricks"), [0, 1, 7, 7, 3, 7]);
    b.fill(st!("prismarine_bricks"), [1, 1, 0, 2, 3, 0]);
    b.fill(st!("prismarine_bricks"), [5, 1, 0, 6, 3, 0]);
    if room.open[NORTH] {
        b.flood([3, 1, 7, 4, 2, 7]);
    }
    if room.open[WEST] {
        b.flood([0, 1, 3, 1, 2, 4]);
    }
    if room.open[EAST] {
        b.flood([6, 1, 3, 7, 2, 4]);
    }
}

fn penthouse(b: &mut Brush) {
    b.fill(st!("prismarine_bricks"), [2, -1, 2, 11, -1, 11]);
    b.fill(st!("prismarine"), [0, -1, 0, 1, -1, 11]);
    b.fill(st!("prismarine"), [12, -1, 0, 13, -1, 11]);
    b.fill(st!("prismarine"), [2, -1, 0, 11, -1, 1]);
    b.fill(st!("prismarine"), [2, -1, 12, 11, -1, 13]);
    b.fill(st!("prismarine_bricks"), [0, 0, 0, 0, 0, 13]);
    b.fill(st!("prismarine_bricks"), [13, 0, 0, 13, 0, 13]);
    b.fill(st!("prismarine_bricks"), [1, 0, 0, 12, 0, 0]);
    b.fill(st!("prismarine_bricks"), [1, 0, 13, 12, 0, 13]);
    for i in (2..=11).step_by(3) {
        b.put(st!("sea_lantern"), 0, 0, i);
        b.put(st!("sea_lantern"), 13, 0, i);
        b.put(st!("sea_lantern"), i, 0, 0);
    }
    b.fill(st!("prismarine_bricks"), [2, 0, 3, 4, 0, 9]);
    b.fill(st!("prismarine_bricks"), [9, 0, 3, 11, 0, 9]);
    b.fill(st!("prismarine_bricks"), [4, 0, 9, 9, 0, 11]);
    b.put(st!("prismarine_bricks"), 5, 0, 8);
    b.put(st!("prismarine_bricks"), 8, 0, 8);
    b.put(st!("prismarine_bricks"), 10, 0, 10);
    b.put(st!("prismarine_bricks"), 3, 0, 10);
    b.fill(st!("dark_prismarine"), [3, 0, 3, 3, 0, 7]);
    b.fill(st!("dark_prismarine"), [10, 0, 3, 10, 0, 7]);
    b.fill(st!("dark_prismarine"), [6, 0, 10, 7, 0, 10]);
    let mut x = 3;
    for _ in 0..2 {
        for z in (2..=8).step_by(3) {
            b.fill(st!("prismarine_bricks"), [x, 0, z, x, 2, z]);
        }
        x = 10;
    }
    b.fill(st!("prismarine_bricks"), [5, 0, 10, 5, 2, 10]);
    b.fill(st!("prismarine_bricks"), [8, 0, 10, 8, 2, 10]);
    b.fill(st!("dark_prismarine"), [6, -1, 7, 7, -1, 8]);
    b.flood([6, -1, 3, 7, -1, 4]);
    b.elder(6, 1, 6);
}

fn simple_room(b: &mut Brush, room: &Cell, look: i32) {
    if room.index / 25 > 0 {
        b.floor(0, 0, room.open[DOWN]);
    }
    if room.next[UP].is_none() {
        b.under_water(st!("prismarine"), [1, 4, 1, 6, 4, 6]);
    }
    let center_pillar = look != 0 && b.s.r.next_bool() && !room.open[DOWN] && !room.open[UP] && room.openings() > 1;
    if look == 0 {
        b.fill(st!("prismarine_bricks"), [0, 1, 0, 2, 1, 2]);
        b.fill(st!("prismarine_bricks"), [0, 3, 0, 2, 3, 2]);
        b.fill(st!("prismarine"), [0, 2, 0, 0, 2, 2]);
        b.fill(st!("prismarine"), [1, 2, 0, 2, 2, 0]);
        b.put(st!("sea_lantern"), 1, 2, 1);
        b.fill(st!("prismarine_bricks"), [5, 1, 0, 7, 1, 2]);
        b.fill(st!("prismarine_bricks"), [5, 3, 0, 7, 3, 2]);
        b.fill(st!("prismarine"), [7, 2, 0, 7, 2, 2]);
        b.fill(st!("prismarine"), [5, 2, 0, 6, 2, 0]);
        b.put(st!("sea_lantern"), 6, 2, 1);
        b.fill(st!("prismarine_bricks"), [0, 1, 5, 2, 1, 7]);
        b.fill(st!("prismarine_bricks"), [0, 3, 5, 2, 3, 7]);
        b.fill(st!("prismarine"), [0, 2, 5, 0, 2, 7]);
        b.fill(st!("prismarine"), [1, 2, 7, 2, 2, 7]);
        b.put(st!("sea_lantern"), 1, 2, 6);
        b.fill(st!("prismarine_bricks"), [5, 1, 5, 7, 1, 7]);
        b.fill(st!("prismarine_bricks"), [5, 3, 5, 7, 3, 7]);
        b.fill(st!("prismarine"), [7, 2, 5, 7, 2, 7]);
        b.fill(st!("prismarine"), [5, 2, 7, 6, 2, 7]);
        b.put(st!("sea_lantern"), 6, 2, 6);
        if room.open[SOUTH] {
            b.fill(st!("prismarine_bricks"), [3, 3, 0, 4, 3, 0]);
        } else {
            b.fill(st!("prismarine_bricks"), [3, 3, 0, 4, 3, 1]);
            b.fill(st!("prismarine"), [3, 2, 0, 4, 2, 0]);
            b.fill(st!("prismarine_bricks"), [3, 1, 0, 4, 1, 1]);
        }
        if room.open[NORTH] {
            b.fill(st!("prismarine_bricks"), [3, 3, 7, 4, 3, 7]);
        } else {
            b.fill(st!("prismarine_bricks"), [3, 3, 6, 4, 3, 7]);
            b.fill(st!("prismarine"), [3, 2, 7, 4, 2, 7]);
            b.fill(st!("prismarine_bricks"), [3, 1, 6, 4, 1, 7]);
        }
        if room.open[WEST] {
            b.fill(st!("prismarine_bricks"), [0, 3, 3, 0, 3, 4]);
        } else {
            b.fill(st!("prismarine_bricks"), [0, 3, 3, 1, 3, 4]);
            b.fill(st!("prismarine"), [0, 2, 3, 0, 2, 4]);
            b.fill(st!("prismarine_bricks"), [0, 1, 3, 1, 1, 4]);
        }
        if room.open[EAST] {
            b.fill(st!("prismarine_bricks"), [7, 3, 3, 7, 3, 4]);
        } else {
            b.fill(st!("prismarine_bricks"), [6, 3, 3, 7, 3, 4]);
            b.fill(st!("prismarine"), [7, 2, 3, 7, 2, 4]);
            b.fill(st!("prismarine_bricks"), [6, 1, 3, 7, 1, 4]);
        }
    } else if look == 1 {
        b.fill(st!("prismarine_bricks"), [2, 1, 2, 2, 3, 2]);
        b.fill(st!("prismarine_bricks"), [2, 1, 5, 2, 3, 5]);
        b.fill(st!("prismarine_bricks"), [5, 1, 5, 5, 3, 5]);
        b.fill(st!("prismarine_bricks"), [5, 1, 2, 5, 3, 2]);
        b.put(st!("sea_lantern"), 2, 2, 2);
        b.put(st!("sea_lantern"), 2, 2, 5);
        b.put(st!("sea_lantern"), 5, 2, 5);
        b.put(st!("sea_lantern"), 5, 2, 2);
        b.fill(st!("prismarine_bricks"), [0, 1, 0, 1, 3, 0]);
        b.fill(st!("prismarine_bricks"), [0, 1, 1, 0, 3, 1]);
        b.fill(st!("prismarine_bricks"), [0, 1, 7, 1, 3, 7]);
        b.fill(st!("prismarine_bricks"), [0, 1, 6, 0, 3, 6]);
        b.fill(st!("prismarine_bricks"), [6, 1, 7, 7, 3, 7]);
        b.fill(st!("prismarine_bricks"), [7, 1, 6, 7, 3, 6]);
        b.fill(st!("prismarine_bricks"), [6, 1, 0, 7, 3, 0]);
        b.fill(st!("prismarine_bricks"), [7, 1, 1, 7, 3, 1]);
        b.put(st!("prismarine"), 1, 2, 0);
        b.put(st!("prismarine"), 0, 2, 1);
        b.put(st!("prismarine"), 1, 2, 7);
        b.put(st!("prismarine"), 0, 2, 6);
        b.put(st!("prismarine"), 6, 2, 7);
        b.put(st!("prismarine"), 7, 2, 6);
        b.put(st!("prismarine"), 6, 2, 0);
        b.put(st!("prismarine"), 7, 2, 1);
        if !room.open[SOUTH] {
            b.fill(st!("prismarine_bricks"), [1, 3, 0, 6, 3, 0]);
            b.fill(st!("prismarine"), [1, 2, 0, 6, 2, 0]);
            b.fill(st!("prismarine_bricks"), [1, 1, 0, 6, 1, 0]);
        }
        if !room.open[NORTH] {
            b.fill(st!("prismarine_bricks"), [1, 3, 7, 6, 3, 7]);
            b.fill(st!("prismarine"), [1, 2, 7, 6, 2, 7]);
            b.fill(st!("prismarine_bricks"), [1, 1, 7, 6, 1, 7]);
        }
        if !room.open[WEST] {
            b.fill(st!("prismarine_bricks"), [0, 3, 1, 0, 3, 6]);
            b.fill(st!("prismarine"), [0, 2, 1, 0, 2, 6]);
            b.fill(st!("prismarine_bricks"), [0, 1, 1, 0, 1, 6]);
        }
        if !room.open[EAST] {
            b.fill(st!("prismarine_bricks"), [7, 3, 1, 7, 3, 6]);
            b.fill(st!("prismarine"), [7, 2, 1, 7, 2, 6]);
            b.fill(st!("prismarine_bricks"), [7, 1, 1, 7, 1, 6]);
        }
    } else if look == 2 {
        b.fill(st!("prismarine_bricks"), [0, 1, 0, 0, 1, 7]);
        b.fill(st!("prismarine_bricks"), [7, 1, 0, 7, 1, 7]);
        b.fill(st!("prismarine_bricks"), [1, 1, 0, 6, 1, 0]);
        b.fill(st!("prismarine_bricks"), [1, 1, 7, 6, 1, 7]);
        b.fill(st!("dark_prismarine"), [0, 2, 0, 0, 2, 7]);
        b.fill(st!("dark_prismarine"), [7, 2, 0, 7, 2, 7]);
        b.fill(st!("dark_prismarine"), [1, 2, 0, 6, 2, 0]);
        b.fill(st!("dark_prismarine"), [1, 2, 7, 6, 2, 7]);
        b.fill(st!("prismarine_bricks"), [0, 3, 0, 0, 3, 7]);
        b.fill(st!("prismarine_bricks"), [7, 3, 0, 7, 3, 7]);
        b.fill(st!("prismarine_bricks"), [1, 3, 0, 6, 3, 0]);
        b.fill(st!("prismarine_bricks"), [1, 3, 7, 6, 3, 7]);
        b.fill(st!("dark_prismarine"), [0, 1, 3, 0, 2, 4]);
        b.fill(st!("dark_prismarine"), [7, 1, 3, 7, 2, 4]);
        b.fill(st!("dark_prismarine"), [3, 1, 0, 4, 2, 0]);
        b.fill(st!("dark_prismarine"), [3, 1, 7, 4, 2, 7]);
        if room.open[SOUTH] {
            b.flood([3, 1, 0, 4, 2, 0]);
        }
        if room.open[NORTH] {
            b.flood([3, 1, 7, 4, 2, 7]);
        }
        if room.open[WEST] {
            b.flood([0, 1, 3, 0, 2, 4]);
        }
        if room.open[EAST] {
            b.flood([7, 1, 3, 7, 2, 4]);
        }
    }
    if center_pillar {
        b.fill(st!("prismarine_bricks"), [3, 1, 3, 4, 1, 4]);
        b.fill(st!("prismarine"), [3, 2, 3, 4, 2, 4]);
        b.fill(st!("prismarine_bricks"), [3, 3, 3, 4, 3, 4]);
    }
}

fn simple_top_room(b: &mut Brush, room: &Cell) {
    if room.index / 25 > 0 {
        b.floor(0, 0, room.open[DOWN]);
    }
    if room.next[UP].is_none() {
        b.under_water(st!("prismarine"), [1, 4, 1, 6, 4, 6]);
    }
    for x in 1..=6 {
        for z in 1..=6 {
            if b.s.r.next_int_bounded(3) != 0 {
                let y0 = 2 + ((b.s.r.next_int_bounded(4) != 0) as i32);
                let wet_sponge = st!("wet_sponge");
                b.fill(wet_sponge, [x, y0, z, x, 3, z]);
            }
        }
    }
    b.fill(st!("prismarine_bricks"), [0, 1, 0, 0, 1, 7]);
    b.fill(st!("prismarine_bricks"), [7, 1, 0, 7, 1, 7]);
    b.fill(st!("prismarine_bricks"), [1, 1, 0, 6, 1, 0]);
    b.fill(st!("prismarine_bricks"), [1, 1, 7, 6, 1, 7]);
    b.fill(st!("dark_prismarine"), [0, 2, 0, 0, 2, 7]);
    b.fill(st!("dark_prismarine"), [7, 2, 0, 7, 2, 7]);
    b.fill(st!("dark_prismarine"), [1, 2, 0, 6, 2, 0]);
    b.fill(st!("dark_prismarine"), [1, 2, 7, 6, 2, 7]);
    b.fill(st!("prismarine_bricks"), [0, 3, 0, 0, 3, 7]);
    b.fill(st!("prismarine_bricks"), [7, 3, 0, 7, 3, 7]);
    b.fill(st!("prismarine_bricks"), [1, 3, 0, 6, 3, 0]);
    b.fill(st!("prismarine_bricks"), [1, 3, 7, 6, 3, 7]);
    b.fill(st!("dark_prismarine"), [0, 1, 3, 0, 2, 4]);
    b.fill(st!("dark_prismarine"), [7, 1, 3, 7, 2, 4]);
    b.fill(st!("dark_prismarine"), [3, 1, 0, 4, 2, 0]);
    b.fill(st!("dark_prismarine"), [3, 1, 7, 4, 2, 7]);
    if room.open[SOUTH] {
        b.flood([3, 1, 0, 4, 2, 0]);
    }
}

fn wing_room(b: &mut Brush, look: i32) {
    if look == 0 {
        for i in 0..4 {
            b.fill(st!("prismarine_bricks"), [10 - i, 3 - i, 20 - i, 12 + i, 3 - i, 20]);
        }
        b.fill(st!("prismarine_bricks"), [7, 0, 6, 15, 0, 16]);
        b.fill(st!("prismarine_bricks"), [6, 0, 6, 6, 3, 20]);
        b.fill(st!("prismarine_bricks"), [16, 0, 6, 16, 3, 20]);
        b.fill(st!("prismarine_bricks"), [7, 1, 7, 7, 1, 20]);
        b.fill(st!("prismarine_bricks"), [15, 1, 7, 15, 1, 20]);
        b.fill(st!("prismarine_bricks"), [7, 1, 6, 9, 3, 6]);
        b.fill(st!("prismarine_bricks"), [13, 1, 6, 15, 3, 6]);
        b.fill(st!("prismarine_bricks"), [8, 1, 7, 9, 1, 7]);
        b.fill(st!("prismarine_bricks"), [13, 1, 7, 14, 1, 7]);
        b.fill(st!("prismarine_bricks"), [9, 0, 5, 13, 0, 5]);
        b.fill(st!("dark_prismarine"), [10, 0, 7, 12, 0, 7]);
        b.fill(st!("dark_prismarine"), [8, 0, 10, 8, 0, 12]);
        b.fill(st!("dark_prismarine"), [14, 0, 10, 14, 0, 12]);
        for z in (7..=18).rev().step_by(3) {
            b.put(st!("sea_lantern"), 6, 3, z);
            b.put(st!("sea_lantern"), 16, 3, z);
        }
        b.put(st!("sea_lantern"), 10, 0, 10);
        b.put(st!("sea_lantern"), 12, 0, 10);
        b.put(st!("sea_lantern"), 10, 0, 12);
        b.put(st!("sea_lantern"), 12, 0, 12);
        b.put(st!("sea_lantern"), 8, 3, 6);
        b.put(st!("sea_lantern"), 14, 3, 6);
        b.put(st!("prismarine_bricks"), 4, 2, 4);
        b.put(st!("sea_lantern"), 4, 1, 4);
        b.put(st!("prismarine_bricks"), 4, 0, 4);
        b.put(st!("prismarine_bricks"), 18, 2, 4);
        b.put(st!("sea_lantern"), 18, 1, 4);
        b.put(st!("prismarine_bricks"), 18, 0, 4);
        b.put(st!("prismarine_bricks"), 4, 2, 18);
        b.put(st!("sea_lantern"), 4, 1, 18);
        b.put(st!("prismarine_bricks"), 4, 0, 18);
        b.put(st!("prismarine_bricks"), 18, 2, 18);
        b.put(st!("sea_lantern"), 18, 1, 18);
        b.put(st!("prismarine_bricks"), 18, 0, 18);
        b.put(st!("prismarine_bricks"), 9, 7, 20);
        b.put(st!("prismarine_bricks"), 13, 7, 20);
        b.fill(st!("prismarine_bricks"), [6, 0, 21, 7, 4, 21]);
        b.fill(st!("prismarine_bricks"), [15, 0, 21, 16, 4, 21]);
        b.elder(11, 2, 16);
    } else if look == 1 {
        b.fill(st!("prismarine_bricks"), [9, 3, 18, 13, 3, 20]);
        b.fill(st!("prismarine_bricks"), [9, 0, 18, 9, 2, 18]);
        b.fill(st!("prismarine_bricks"), [13, 0, 18, 13, 2, 18]);
        let mut x = 9;
        for _ in 0..2 {
            b.put(st!("prismarine_bricks"), x, 6, 20);
            b.put(st!("sea_lantern"), x, 5, 20);
            b.put(st!("prismarine_bricks"), x, 4, 20);
            x = 13;
        }
        b.fill(st!("prismarine_bricks"), [7, 3, 7, 15, 3, 14]);
        let mut x2 = 10;
        for _ in 0..2 {
            b.fill(st!("prismarine_bricks"), [x2, 0, 10, x2, 6, 10]);
            b.fill(st!("prismarine_bricks"), [x2, 0, 12, x2, 6, 12]);
            b.put(st!("sea_lantern"), x2, 0, 10);
            b.put(st!("sea_lantern"), x2, 0, 12);
            b.put(st!("sea_lantern"), x2, 4, 10);
            b.put(st!("sea_lantern"), x2, 4, 12);
            x2 = 12;
        }
        let mut x2 = 8;
        for _ in 0..2 {
            b.fill(st!("prismarine_bricks"), [x2, 0, 7, x2, 2, 7]);
            b.fill(st!("prismarine_bricks"), [x2, 0, 14, x2, 2, 14]);
            x2 = 14;
        }
        b.fill(st!("dark_prismarine"), [8, 3, 8, 8, 3, 13]);
        b.fill(st!("dark_prismarine"), [14, 3, 8, 14, 3, 13]);
        b.elder(11, 5, 13);
    }
}
