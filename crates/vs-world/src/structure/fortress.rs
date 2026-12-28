//! Fortresses in the Nether.

use super::paint::{Brush, ahead, random_way, st, standing};
use super::{Area, Part, Piece, Plan, Site};
use crate::pos::{BlockPos, Dir};
use vs_data::ids::entity;
use vs_math::random::{LegacyRandom, RandomSource};

#[derive(Clone, Copy)]
enum Room {
    Bridge,
    Crossing,
    Room,
    StairsRoom,
    Throne,
    Entrance,
    Corridor,
    SmallCrossing,
    RightTurn { chest: bool },
    LeftTurn { chest: bool },
    Steps,
    Balcony,
    WartRoom,
    /// A bridge that breaks off.
    End { seed: i32 },
}

/// Kinds of rooms: how likely they are, how many there may be, whether two may follow each other, and where they are:
/// how far to the left and below the door, and how large. First those of bridges, then those inside.
type Sort = (i32, i32, bool, [i32; 2], [i32; 3]);
const KINDS: [Sort; 13] = [
    (30, 0, true, [-1, -3], [5, 10, 19]),
    (10, 4, false, [-8, -3], [19, 10, 19]),
    (10, 4, false, [-2, 0], [7, 9, 7]),
    (10, 3, false, [-2, 0], [7, 11, 7]),
    (5, 2, false, [-2, 0], [7, 8, 9]),
    (5, 1, false, [-5, -3], [13, 14, 13]),
    (25, 0, true, [-1, 0], [5, 7, 5]),
    (15, 5, false, [-1, 0], [5, 7, 5]),
    (5, 10, false, [-1, 0], [5, 7, 5]),
    (5, 10, false, [-1, 0], [5, 7, 5]),
    (10, 3, true, [-1, -7], [5, 14, 10]),
    (7, 2, false, [-3, 0], [9, 7, 9]),
    (5, 2, false, [-5, -3], [13, 14, 13]),
];
const BRIDGES: usize = 6;

struct Hall {
    room: Room,
    way: Dir,
}

struct Plot<'a> {
    r: &'a mut LegacyRandom,
    areas: Vec<Area>,
    halls: Vec<(Hall, i32)>,
    /// Kinds that may still be used and how often they were, for bridges and for the inside.
    left: [Vec<(usize, i32)>; 2],
    last: Option<usize>,
    open: Vec<usize>,
}

impl Plot<'_> {
    /// Makes room for a piece, if there is any.
    fn fit(&self, at: [i32; 3], off: [i32; 2], size: [i32; 3], d: Dir) -> Option<Area> {
        let a = ahead(at, [off[0], off[1], 0], size, d);
        (a.low[1] > 10 && !self.areas.iter().any(|b| b.meets(&a))).then_some(a)
    }

    fn make(&mut self, kind: usize, at: [i32; 3], d: Dir) -> Option<(Area, Room)> {
        let (.., off, size) = KINDS[kind];
        let area = self.fit(at, off, size, d)?;
        let room = match kind {
            0 => Room::Bridge,
            1 => Room::Crossing,
            2 => Room::Room,
            3 => Room::StairsRoom,
            4 => Room::Throne,
            5 => Room::Entrance,
            6 => Room::Corridor,
            7 => Room::SmallCrossing,
            8 => Room::RightTurn { chest: self.r.next_int_bounded(3) == 0 },
            9 => Room::LeftTurn { chest: self.r.next_int_bounded(3) == 0 },
            10 => Room::Steps,
            11 => Room::Balcony,
            _ => Room::WartRoom,
        };
        Some((area, room))
    }

    fn end(&mut self, at: [i32; 3], d: Dir) -> Option<(Area, Room)> {
        let area = self.fit(at, [-1, -3], [5, 10, 8], d)?;
        Some((area, Room::End { seed: self.r.next_int() }))
    }

    /// `generatePiece`. `depth` is that of the new piece.
    fn choose(&mut self, at: [i32; 3], d: Dir, depth: i32, inside: usize) -> Option<(Area, Room)> {
        // Once everything rare is there, it ends.
        let more = self.left[inside].iter().any(|(k, n)| KINDS[*k].1 > 0 && *n < KINDS[*k].1);
        let total: i32 = self.left[inside].iter().map(|(k, _)| KINDS[*k].0).sum();
        let tries = if more && depth <= 30 { 5 } else { 0 };
        for _ in 0..tries {
            let mut n = self.r.next_int_bounded(total);
            for i in 0..self.left[inside].len() {
                let (kind, used) = self.left[inside][i];
                let (weight, most, again, ..) = KINDS[kind];
                n -= weight;
                if n >= 0 {
                    continue;
                }
                if self.last == Some(kind) && !again {
                    break;
                }
                if let Some(new) = self.make(kind, at, d) {
                    self.left[inside][i].1 += 1;
                    self.last = Some(kind);
                    if most > 0 && used + 1 >= most {
                        self.left[inside].remove(i);
                    }
                    return Some(new);
                }
            }
        }
        self.end(at, d)
    }

    fn add(&mut self, at: [i32; 3], d: Dir, depth: i32, inside: bool) {
        let first = self.areas[0].low;
        if (at[0] - first[0]).abs() > 112 || (at[2] - first[2]).abs() > 112 {
            // Mojang's server makes an end here and forgets to add it. Only the random number counts.
            self.end(at, d);
            return;
        }
        if let Some((area, room)) = self.choose(at, d, depth + 1, inside as usize) {
            self.open.push(self.areas.len());
            self.areas.push(area);
            self.halls.push((Hall { room, way: d }, depth + 1));
        }
    }

    fn forward(&mut self, i: usize, x: i32, y: i32, inside: bool) {
        let (a, d, depth) = (self.areas[i], self.halls[i].0.way, self.halls[i].1);
        let y = a.low[1] + y;
        let at = match d {
            Dir::South => [a.low[0] + x, y, a.high[2] + 1],
            Dir::West => [a.low[0] - 1, y, a.low[2] + x],
            Dir::East => [a.high[0] + 1, y, a.low[2] + x],
            _ => [a.low[0] + x, y, a.low[2] - 1],
        };
        self.add(at, d, depth, inside);
    }

    fn side(&mut self, i: usize, right: bool, y: i32, z: i32, inside: bool) {
        let (a, d, depth) = (self.areas[i], self.halls[i].0.way, self.halls[i].1);
        let y = a.low[1] + y;
        let (at, d) = match (d.axis() == 2, right) {
            (true, false) => ([a.low[0] - 1, y, a.low[2] + z], Dir::West),
            (true, true) => ([a.high[0] + 1, y, a.low[2] + z], Dir::East),
            (false, false) => ([a.low[0] + z, y, a.low[2] - 1], Dir::North),
            (false, true) => ([a.low[0] + z, y, a.high[2] + 1], Dir::South),
        };
        self.add(at, d, depth, inside);
    }

    /// Adds what comes after a piece.
    fn go_on(&mut self, i: usize) {
        let Hall { room, way } = self.halls[i].0;
        match room {
            Room::Bridge => self.forward(i, 1, 3, false),
            Room::Crossing => {
                self.forward(i, 8, 3, false);
                self.side(i, false, 3, 8, false);
                self.side(i, true, 3, 8, false);
            }
            Room::Room => {
                self.forward(i, 2, 0, false);
                self.side(i, false, 0, 2, false);
                self.side(i, true, 0, 2, false);
            }
            Room::StairsRoom => self.side(i, true, 6, 2, false),
            Room::Entrance => self.forward(i, 5, 3, true),
            Room::Corridor | Room::Steps => self.forward(i, 1, 0, true),
            Room::SmallCrossing => {
                self.forward(i, 1, 0, true);
                self.side(i, false, 0, 1, true);
                self.side(i, true, 0, 1, true);
            }
            Room::RightTurn { .. } => self.side(i, true, 0, 1, true),
            Room::LeftTurn { .. } => self.side(i, false, 0, 1, true),
            Room::Balcony => {
                let z = if matches!(way, Dir::West | Dir::North) { 5 } else { 1 };
                for right in [false, true] {
                    let inside = self.r.next_int_bounded(8) > 0;
                    self.side(i, right, 0, z, inside);
                }
            }
            Room::WartRoom => {
                self.forward(i, 5, 3, true);
                self.forward(i, 5, 11, true);
            }
            Room::Throne | Room::End { .. } => {}
        }
    }
}

pub fn lay_out(p: &mut Plan) -> Option<Vec<Piece>> {
    let (x, z) = (p.chunk.x * 16, p.chunk.z * 16);
    if !p.fits(BlockPos::new(x, 64, z)) {
        return None;
    }
    let way = random_way(&mut p.r);
    let mut plot = Plot {
        areas: vec![standing([x + 2, 64, z + 2], [19, 10, 19], way)],
        halls: vec![(Hall { room: Room::Crossing, way }, 0)],
        left: [(0..BRIDGES).map(|k| (k, 0)).collect(), (BRIDGES..KINDS.len()).map(|k| (k, 0)).collect()],
        last: None,
        open: Vec::new(),
        r: &mut p.r,
    };
    plot.go_on(0);
    while !plot.open.is_empty() {
        let i = plot.r.next_int_bounded(plot.open.len() as i32) as usize;
        let i = plot.open.remove(i);
        plot.go_on(i);
    }
    let Plot { areas, halls, r, .. } = plot;
    let all = areas.iter().fold(areas[0], |a, b| a.with(b));
    let room = 70 - 48 + 1 - all.span(1);
    let dy = 48 + if room > 1 { r.next_int_bounded(room) } else { 0 } - all.low[1];
    Some(areas.into_iter().zip(halls).map(|(a, (h, _))| Piece::new(a.moved([0, dy, 0]), h)).collect())
}

impl Part for Hall {
    fn place(&self, s: &mut Site, own: &Area) {
        let b = &mut Brush::new(s, *own, Some(self.way));
        match self.room {
            Room::Bridge => self.bridge(b),
            Room::Crossing => self.crossing(b),
            Room::Room => self.room(b),
            Room::StairsRoom => self.stairs_room(b),
            Room::Throne => self.throne(b),
            Room::Entrance => self.entrance(b),
            Room::Corridor => self.corridor(b),
            Room::SmallCrossing => self.small_crossing(b),
            Room::RightTurn { chest } => self.right_turn(b, chest),
            Room::LeftTurn { chest } => self.left_turn(b, chest),
            Room::Steps => self.steps(b),
            Room::Balcony => self.balcony(b),
            Room::WartRoom => self.wart_room(b),
            Room::End { seed } => self.end(b, seed),
        }
    }
}

impl Hall {
    fn end(&self, b: &mut Brush, seed: i32) {
        let bricks = st!("nether_bricks");
        let r = &mut LegacyRandom::new(seed as i64);
        for x in 0..=4 {
            for y in 3..=4 {
                b.fill(bricks, [x, y, 0, x, y, r.next_int_bounded(8)]);
            }
        }
        for x in [0, 4] {
            b.fill(bricks, [x, 5, 0, x, 5, r.next_int_bounded(8)]);
        }
        for x in 0..=4 {
            b.fill(bricks, [x, 2, 0, x, 2, r.next_int_bounded(5)]);
        }
        for x in 0..=4 {
            for y in 0..=1 {
                b.fill(bricks, [x, y, 0, x, y, r.next_int_bounded(3)]);
            }
        }
    }

    fn crossing(&self, b: &mut Brush) {
        b.fill(st!("nether_bricks"), [7, 3, 0, 11, 4, 18]);
        b.fill(st!("nether_bricks"), [0, 3, 7, 18, 4, 11]);
        b.fill(st!("air"), [8, 5, 0, 10, 7, 18]);
        b.fill(st!("air"), [0, 5, 8, 18, 7, 10]);
        b.fill(st!("nether_bricks"), [7, 5, 0, 7, 5, 7]);
        b.fill(st!("nether_bricks"), [7, 5, 11, 7, 5, 18]);
        b.fill(st!("nether_bricks"), [11, 5, 0, 11, 5, 7]);
        b.fill(st!("nether_bricks"), [11, 5, 11, 11, 5, 18]);
        b.fill(st!("nether_bricks"), [0, 5, 7, 7, 5, 7]);
        b.fill(st!("nether_bricks"), [11, 5, 7, 18, 5, 7]);
        b.fill(st!("nether_bricks"), [0, 5, 11, 7, 5, 11]);
        b.fill(st!("nether_bricks"), [11, 5, 11, 18, 5, 11]);
        b.fill(st!("nether_bricks"), [7, 2, 0, 11, 2, 5]);
        b.fill(st!("nether_bricks"), [7, 2, 13, 11, 2, 18]);
        b.fill(st!("nether_bricks"), [7, 0, 0, 11, 1, 3]);
        b.fill(st!("nether_bricks"), [7, 0, 15, 11, 1, 18]);
        for x in 7..=11 {
            for z in 0..=2 {
                b.column(st!("nether_bricks"), x, -1, z);
                b.column(st!("nether_bricks"), x, -1, 18 - z);
            }
        }
        b.fill(st!("nether_bricks"), [0, 2, 7, 5, 2, 11]);
        b.fill(st!("nether_bricks"), [13, 2, 7, 18, 2, 11]);
        b.fill(st!("nether_bricks"), [0, 0, 7, 3, 1, 11]);
        b.fill(st!("nether_bricks"), [15, 0, 7, 18, 1, 11]);
        for x in 0..=2 {
            for z in 7..=11 {
                b.column(st!("nether_bricks"), x, -1, z);
                b.column(st!("nether_bricks"), 18 - x, -1, z);
            }
        }
    }

    fn bridge(&self, b: &mut Brush) {
        b.fill(st!("nether_bricks"), [0, 3, 0, 4, 4, 18]);
        b.fill(st!("air"), [1, 5, 0, 3, 7, 18]);
        b.fill(st!("nether_bricks"), [0, 5, 0, 0, 5, 18]);
        b.fill(st!("nether_bricks"), [4, 5, 0, 4, 5, 18]);
        b.fill(st!("nether_bricks"), [0, 2, 0, 4, 2, 5]);
        b.fill(st!("nether_bricks"), [0, 2, 13, 4, 2, 18]);
        b.fill(st!("nether_bricks"), [0, 0, 0, 4, 1, 3]);
        b.fill(st!("nether_bricks"), [0, 0, 15, 4, 1, 18]);
        for x in 0..=4 {
            for z in 0..=2 {
                b.column(st!("nether_bricks"), x, -1, z);
                b.column(st!("nether_bricks"), x, -1, 18 - z);
            }
        }
        b.fill(st!("nether_brick_fence[east=true,north=true,south=true]"), [0, 1, 1, 0, 4, 1]);
        b.fill(st!("nether_brick_fence[east=true,north=true,south=true]"), [0, 3, 4, 0, 4, 4]);
        b.fill(st!("nether_brick_fence[east=true,north=true,south=true]"), [0, 3, 14, 0, 4, 14]);
        b.fill(st!("nether_brick_fence[east=true,north=true,south=true]"), [0, 1, 17, 0, 4, 17]);
        b.fill(st!("nether_brick_fence[north=true,south=true,west=true]"), [4, 1, 1, 4, 4, 1]);
        b.fill(st!("nether_brick_fence[north=true,south=true,west=true]"), [4, 3, 4, 4, 4, 4]);
        b.fill(st!("nether_brick_fence[north=true,south=true,west=true]"), [4, 3, 14, 4, 4, 14]);
        b.fill(st!("nether_brick_fence[north=true,south=true,west=true]"), [4, 1, 17, 4, 4, 17]);
    }

    fn steps(&self, b: &mut Brush) {
        for step in 0..=9 {
            let floor = (7 - step).max(1);
            let roof = (floor + 5).max(14 - step).min(13);
            let z = step;
            b.fill(st!("nether_bricks"), [0, 0, z, 4, floor, z]);
            b.fill(st!("air"), [1, floor + 1, z, 3, roof - 1, z]);
            if step <= 6 {
                b.put(st!("nether_brick_stairs[facing=south]"), 1, floor + 1, z);
                b.put(st!("nether_brick_stairs[facing=south]"), 2, floor + 1, z);
                b.put(st!("nether_brick_stairs[facing=south]"), 3, floor + 1, z);
            }
            b.fill(st!("nether_bricks"), [0, roof, z, 4, roof, z]);
            b.fill(st!("nether_bricks"), [0, floor + 1, z, 0, roof - 1, z]);
            b.fill(st!("nether_bricks"), [4, floor + 1, z, 4, roof - 1, z]);
            if step & 1 == 0 {
                b.fill(st!("nether_brick_fence[north=true,south=true]"), [0, floor + 2, z, 0, floor + 3, z]);
                b.fill(st!("nether_brick_fence[north=true,south=true]"), [4, floor + 2, z, 4, floor + 3, z]);
            }
            for x in 0..=4 {
                b.column(st!("nether_bricks"), x, -1, z);
            }
        }
    }

    fn balcony(&self, b: &mut Brush) {
        b.fill(st!("nether_bricks"), [0, 0, 0, 8, 1, 8]);
        b.fill(st!("air"), [0, 2, 0, 8, 5, 8]);
        b.fill(st!("nether_bricks"), [0, 6, 0, 8, 6, 5]);
        b.fill(st!("nether_bricks"), [0, 2, 0, 2, 5, 0]);
        b.fill(st!("nether_bricks"), [6, 2, 0, 8, 5, 0]);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [1, 3, 0, 1, 4, 0]);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [7, 3, 0, 7, 4, 0]);
        b.fill(st!("nether_bricks"), [0, 2, 4, 8, 2, 8]);
        b.fill(st!("air"), [1, 1, 4, 2, 2, 4]);
        b.fill(st!("air"), [6, 1, 4, 7, 2, 4]);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [1, 3, 8, 7, 3, 8]);
        b.put(st!("nether_brick_fence[east=true,south=true]"), 0, 3, 8);
        b.put(st!("nether_brick_fence[south=true,west=true]"), 8, 3, 8);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [0, 3, 6, 0, 3, 7]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [8, 3, 6, 8, 3, 7]);
        b.fill(st!("nether_bricks"), [0, 3, 4, 0, 5, 5]);
        b.fill(st!("nether_bricks"), [8, 3, 4, 8, 5, 5]);
        b.fill(st!("nether_bricks"), [1, 3, 5, 2, 5, 5]);
        b.fill(st!("nether_bricks"), [6, 3, 5, 7, 5, 5]);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [1, 4, 5, 1, 5, 5]);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [7, 4, 5, 7, 5, 5]);
        for z in 0..=5 {
            for x in 0..=8 {
                b.column(st!("nether_bricks"), x, -1, z);
            }
        }
    }

    fn entrance(&self, b: &mut Brush) {
        b.fill(st!("nether_bricks"), [0, 3, 0, 12, 4, 12]);
        b.fill(st!("air"), [0, 5, 0, 12, 13, 12]);
        b.fill(st!("nether_bricks"), [0, 5, 0, 1, 12, 12]);
        b.fill(st!("nether_bricks"), [11, 5, 0, 12, 12, 12]);
        b.fill(st!("nether_bricks"), [2, 5, 11, 4, 12, 12]);
        b.fill(st!("nether_bricks"), [8, 5, 11, 10, 12, 12]);
        b.fill(st!("nether_bricks"), [5, 9, 11, 7, 12, 12]);
        b.fill(st!("nether_bricks"), [2, 5, 0, 4, 12, 1]);
        b.fill(st!("nether_bricks"), [8, 5, 0, 10, 12, 1]);
        b.fill(st!("nether_bricks"), [5, 9, 0, 7, 12, 1]);
        b.fill(st!("nether_bricks"), [2, 11, 2, 10, 12, 10]);
        b.fill(st!("nether_brick_fence"), [5, 8, 0, 7, 8, 0]);
        for i in (1..=11).step_by(2) {
            b.fill(st!("nether_brick_fence[east=true,west=true]"), [i, 10, 0, i, 11, 0]);
            b.fill(st!("nether_brick_fence[east=true,west=true]"), [i, 10, 12, i, 11, 12]);
            b.fill(st!("nether_brick_fence[north=true,south=true]"), [0, 10, i, 0, 11, i]);
            b.fill(st!("nether_brick_fence[north=true,south=true]"), [12, 10, i, 12, 11, i]);
            b.put(st!("nether_bricks"), i, 13, 0);
            b.put(st!("nether_bricks"), i, 13, 12);
            b.put(st!("nether_bricks"), 0, 13, i);
            b.put(st!("nether_bricks"), 12, 13, i);
            if i != 11 {
                b.put(st!("nether_brick_fence[east=true,west=true]"), i + 1, 13, 0);
                b.put(st!("nether_brick_fence[east=true,west=true]"), i + 1, 13, 12);
                b.put(st!("nether_brick_fence[north=true,south=true]"), 0, 13, i + 1);
                b.put(st!("nether_brick_fence[north=true,south=true]"), 12, 13, i + 1);
            }
        }
        b.put(st!("nether_brick_fence[east=true,north=true]"), 0, 13, 0);
        b.put(st!("nether_brick_fence[east=true,south=true]"), 0, 13, 12);
        b.put(st!("nether_brick_fence[south=true,west=true]"), 12, 13, 12);
        b.put(st!("nether_brick_fence[north=true,west=true]"), 12, 13, 0);
        for z in (3..=9).step_by(2) {
            b.fill(st!("nether_brick_fence[north=true,south=true,west=true]"), [1, 7, z, 1, 8, z]);
            b.fill(st!("nether_brick_fence[east=true,north=true,south=true]"), [11, 7, z, 11, 8, z]);
        }
        b.fill(st!("nether_bricks"), [4, 2, 0, 8, 2, 12]);
        b.fill(st!("nether_bricks"), [0, 2, 4, 12, 2, 8]);
        b.fill(st!("nether_bricks"), [4, 0, 0, 8, 1, 3]);
        b.fill(st!("nether_bricks"), [4, 0, 9, 8, 1, 12]);
        b.fill(st!("nether_bricks"), [0, 0, 4, 3, 1, 8]);
        b.fill(st!("nether_bricks"), [9, 0, 4, 12, 1, 8]);
        for x in 4..=8 {
            for z in 0..=2 {
                b.column(st!("nether_bricks"), x, -1, z);
                b.column(st!("nether_bricks"), x, -1, 12 - z);
            }
        }
        for x in 0..=2 {
            for z in 4..=8 {
                b.column(st!("nether_bricks"), x, -1, z);
                b.column(st!("nether_bricks"), 12 - x, -1, z);
            }
        }
        b.fill(st!("nether_bricks"), [5, 5, 5, 7, 5, 7]);
        b.fill(st!("air"), [6, 1, 6, 6, 4, 6]);
        b.put(st!("nether_bricks"), 6, 0, 6);
        b.put(st!("lava"), 6, 5, 6);
    }

    fn small_crossing(&self, b: &mut Brush) {
        b.fill(st!("nether_bricks"), [0, 0, 0, 4, 1, 4]);
        b.fill(st!("air"), [0, 2, 0, 4, 5, 4]);
        b.fill(st!("nether_bricks"), [0, 2, 0, 0, 5, 0]);
        b.fill(st!("nether_bricks"), [4, 2, 0, 4, 5, 0]);
        b.fill(st!("nether_bricks"), [0, 2, 4, 0, 5, 4]);
        b.fill(st!("nether_bricks"), [4, 2, 4, 4, 5, 4]);
        b.fill(st!("nether_bricks"), [0, 6, 0, 4, 6, 4]);
        for x in 0..=4 {
            for z in 0..=4 {
                b.column(st!("nether_bricks"), x, -1, z);
            }
        }
    }

    fn left_turn(&self, b: &mut Brush, chest: bool) {
        b.fill(st!("nether_bricks"), [0, 0, 0, 4, 1, 4]);
        b.fill(st!("air"), [0, 2, 0, 4, 5, 4]);
        b.fill(st!("nether_bricks"), [4, 2, 0, 4, 5, 4]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [4, 3, 1, 4, 4, 1]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [4, 3, 3, 4, 4, 3]);
        b.fill(st!("nether_bricks"), [0, 2, 0, 0, 5, 0]);
        b.fill(st!("nether_bricks"), [0, 2, 4, 3, 5, 4]);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [1, 3, 4, 1, 4, 4]);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [3, 3, 4, 3, 4, 4]);
        if chest && b.inside(3, 2, 3) && b.s.memory.first(b.s.piece, 0) {
            b.chest("chests/nether_bridge", 3, 2, 3);
        }
        b.fill(st!("nether_bricks"), [0, 6, 0, 4, 6, 4]);
        for x in 0..=4 {
            for z in 0..=4 {
                b.column(st!("nether_bricks"), x, -1, z);
            }
        }
    }

    fn corridor(&self, b: &mut Brush) {
        b.fill(st!("nether_bricks"), [0, 0, 0, 4, 1, 4]);
        b.fill(st!("air"), [0, 2, 0, 4, 5, 4]);
        b.fill(st!("nether_bricks"), [0, 2, 0, 0, 5, 4]);
        b.fill(st!("nether_bricks"), [4, 2, 0, 4, 5, 4]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [0, 3, 1, 0, 4, 1]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [0, 3, 3, 0, 4, 3]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [4, 3, 1, 4, 4, 1]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [4, 3, 3, 4, 4, 3]);
        b.fill(st!("nether_bricks"), [0, 6, 0, 4, 6, 4]);
        for x in 0..=4 {
            for z in 0..=4 {
                b.column(st!("nether_bricks"), x, -1, z);
            }
        }
    }

    fn right_turn(&self, b: &mut Brush, chest: bool) {
        b.fill(st!("nether_bricks"), [0, 0, 0, 4, 1, 4]);
        b.fill(st!("air"), [0, 2, 0, 4, 5, 4]);
        b.fill(st!("nether_bricks"), [0, 2, 0, 0, 5, 4]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [0, 3, 1, 0, 4, 1]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [0, 3, 3, 0, 4, 3]);
        b.fill(st!("nether_bricks"), [4, 2, 0, 4, 5, 0]);
        b.fill(st!("nether_bricks"), [1, 2, 4, 4, 5, 4]);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [1, 3, 4, 1, 4, 4]);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [3, 3, 4, 3, 4, 4]);
        if chest && b.inside(1, 2, 3) && b.s.memory.first(b.s.piece, 0) {
            b.chest("chests/nether_bridge", 1, 2, 3);
        }
        b.fill(st!("nether_bricks"), [0, 6, 0, 4, 6, 4]);
        for x in 0..=4 {
            for z in 0..=4 {
                b.column(st!("nether_bricks"), x, -1, z);
            }
        }
    }

    fn wart_room(&self, b: &mut Brush) {
        b.fill(st!("nether_bricks"), [0, 3, 0, 12, 4, 12]);
        b.fill(st!("air"), [0, 5, 0, 12, 13, 12]);
        b.fill(st!("nether_bricks"), [0, 5, 0, 1, 12, 12]);
        b.fill(st!("nether_bricks"), [11, 5, 0, 12, 12, 12]);
        b.fill(st!("nether_bricks"), [2, 5, 11, 4, 12, 12]);
        b.fill(st!("nether_bricks"), [8, 5, 11, 10, 12, 12]);
        b.fill(st!("nether_bricks"), [5, 9, 11, 7, 12, 12]);
        b.fill(st!("nether_bricks"), [2, 5, 0, 4, 12, 1]);
        b.fill(st!("nether_bricks"), [8, 5, 0, 10, 12, 1]);
        b.fill(st!("nether_bricks"), [5, 9, 0, 7, 12, 1]);
        b.fill(st!("nether_bricks"), [2, 11, 2, 10, 12, 10]);
        for i in (1..=11).step_by(2) {
            b.fill(st!("nether_brick_fence[east=true,west=true]"), [i, 10, 0, i, 11, 0]);
            b.fill(st!("nether_brick_fence[east=true,west=true]"), [i, 10, 12, i, 11, 12]);
            b.fill(st!("nether_brick_fence[north=true,south=true]"), [0, 10, i, 0, 11, i]);
            b.fill(st!("nether_brick_fence[north=true,south=true]"), [12, 10, i, 12, 11, i]);
            b.put(st!("nether_bricks"), i, 13, 0);
            b.put(st!("nether_bricks"), i, 13, 12);
            b.put(st!("nether_bricks"), 0, 13, i);
            b.put(st!("nether_bricks"), 12, 13, i);
            if i != 11 {
                b.put(st!("nether_brick_fence[east=true,west=true]"), i + 1, 13, 0);
                b.put(st!("nether_brick_fence[east=true,west=true]"), i + 1, 13, 12);
                b.put(st!("nether_brick_fence[north=true,south=true]"), 0, 13, i + 1);
                b.put(st!("nether_brick_fence[north=true,south=true]"), 12, 13, i + 1);
            }
        }
        b.put(st!("nether_brick_fence[east=true,north=true]"), 0, 13, 0);
        b.put(st!("nether_brick_fence[east=true,south=true]"), 0, 13, 12);
        b.put(st!("nether_brick_fence[south=true,west=true]"), 12, 13, 12);
        b.put(st!("nether_brick_fence[north=true,west=true]"), 12, 13, 0);
        for z in (3..=9).step_by(2) {
            b.fill(st!("nether_brick_fence[north=true,south=true,west=true]"), [1, 7, z, 1, 8, z]);
            b.fill(st!("nether_brick_fence[east=true,north=true,south=true]"), [11, 7, z, 11, 8, z]);
        }
        for i in 0..=6 {
            let z = i + 4;
            for x in 5..=7 {
                b.put(st!("nether_brick_stairs[facing=north]"), x, 5 + i, z);
            }
            if (5..=8).contains(&z) {
                b.fill(st!("nether_bricks"), [5, 5, z, 7, i + 4, z]);
            } else if (9..=10).contains(&z) {
                b.fill(st!("nether_bricks"), [5, 8, z, 7, i + 4, z]);
            }
            if i >= 1 {
                b.fill(st!("air"), [5, 6 + i, z, 7, 9 + i, z]);
            }
        }
        for x in 5..=7 {
            b.put(st!("nether_brick_stairs[facing=north]"), x, 12, 11);
        }
        b.fill(st!("nether_brick_fence[east=true,north=true,south=true]"), [5, 6, 7, 5, 7, 7]);
        b.fill(st!("nether_brick_fence[north=true,south=true,west=true]"), [7, 6, 7, 7, 7, 7]);
        b.fill(st!("air"), [5, 13, 12, 7, 13, 12]);
        b.fill(st!("nether_bricks"), [2, 5, 2, 3, 5, 3]);
        b.fill(st!("nether_bricks"), [2, 5, 9, 3, 5, 10]);
        b.fill(st!("nether_bricks"), [2, 5, 4, 2, 5, 8]);
        b.fill(st!("nether_bricks"), [9, 5, 2, 10, 5, 3]);
        b.fill(st!("nether_bricks"), [9, 5, 9, 10, 5, 10]);
        b.fill(st!("nether_bricks"), [10, 5, 4, 10, 5, 8]);
        b.put(st!("nether_brick_stairs[facing=west]"), 4, 5, 2);
        b.put(st!("nether_brick_stairs[facing=west]"), 4, 5, 3);
        b.put(st!("nether_brick_stairs[facing=west]"), 4, 5, 9);
        b.put(st!("nether_brick_stairs[facing=west]"), 4, 5, 10);
        b.put(st!("nether_brick_stairs[facing=east]"), 8, 5, 2);
        b.put(st!("nether_brick_stairs[facing=east]"), 8, 5, 3);
        b.put(st!("nether_brick_stairs[facing=east]"), 8, 5, 9);
        b.put(st!("nether_brick_stairs[facing=east]"), 8, 5, 10);
        b.fill(st!("soul_sand"), [3, 4, 4, 4, 4, 8]);
        b.fill(st!("soul_sand"), [8, 4, 4, 9, 4, 8]);
        b.fill(st!("nether_wart"), [3, 5, 4, 4, 5, 8]);
        b.fill(st!("nether_wart"), [8, 5, 4, 9, 5, 8]);
        b.fill(st!("nether_bricks"), [4, 2, 0, 8, 2, 12]);
        b.fill(st!("nether_bricks"), [0, 2, 4, 12, 2, 8]);
        b.fill(st!("nether_bricks"), [4, 0, 0, 8, 1, 3]);
        b.fill(st!("nether_bricks"), [4, 0, 9, 8, 1, 12]);
        b.fill(st!("nether_bricks"), [0, 0, 4, 3, 1, 8]);
        b.fill(st!("nether_bricks"), [9, 0, 4, 12, 1, 8]);
        for x in 4..=8 {
            for z in 0..=2 {
                b.column(st!("nether_bricks"), x, -1, z);
                b.column(st!("nether_bricks"), x, -1, 12 - z);
            }
        }
        for x in 0..=2 {
            for z in 4..=8 {
                b.column(st!("nether_bricks"), x, -1, z);
                b.column(st!("nether_bricks"), 12 - x, -1, z);
            }
        }
    }

    fn throne(&self, b: &mut Brush) {
        b.fill(st!("air"), [0, 2, 0, 6, 7, 7]);
        b.fill(st!("nether_bricks"), [1, 0, 0, 5, 1, 7]);
        b.fill(st!("nether_bricks"), [1, 2, 1, 5, 2, 7]);
        b.fill(st!("nether_bricks"), [1, 3, 2, 5, 3, 7]);
        b.fill(st!("nether_bricks"), [1, 4, 3, 5, 4, 7]);
        b.fill(st!("nether_bricks"), [1, 2, 0, 1, 4, 2]);
        b.fill(st!("nether_bricks"), [5, 2, 0, 5, 4, 2]);
        b.fill(st!("nether_bricks"), [1, 5, 2, 1, 5, 3]);
        b.fill(st!("nether_bricks"), [5, 5, 2, 5, 5, 3]);
        b.fill(st!("nether_bricks"), [0, 5, 3, 0, 5, 8]);
        b.fill(st!("nether_bricks"), [6, 5, 3, 6, 5, 8]);
        b.fill(st!("nether_bricks"), [1, 5, 8, 5, 5, 8]);
        b.put(st!("nether_brick_fence[west=true]"), 1, 6, 3);
        b.put(st!("nether_brick_fence[east=true]"), 5, 6, 3);
        b.put(st!("nether_brick_fence[east=true,north=true]"), 0, 6, 3);
        b.put(st!("nether_brick_fence[north=true,west=true]"), 6, 6, 3);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [0, 6, 4, 0, 6, 7]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [6, 6, 4, 6, 6, 7]);
        b.put(st!("nether_brick_fence[east=true,south=true]"), 0, 6, 8);
        b.put(st!("nether_brick_fence[south=true,west=true]"), 6, 6, 8);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [1, 6, 8, 5, 6, 8]);
        b.put(st!("nether_brick_fence[east=true]"), 1, 7, 8);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [2, 7, 8, 4, 7, 8]);
        b.put(st!("nether_brick_fence[west=true]"), 5, 7, 8);
        b.put(st!("nether_brick_fence[east=true]"), 2, 8, 8);
        b.put(st!("nether_brick_fence[east=true,west=true]"), 3, 8, 8);
        b.put(st!("nether_brick_fence[west=true]"), 4, 8, 8);
        if b.inside(3, 5, 5) && b.s.memory.first(b.s.piece, 0) {
            b.spawner(entity::BLAZE, 3, 5, 5);
        }
        for x in 0..=6 {
            for z in 0..=6 {
                b.column(st!("nether_bricks"), x, -1, z);
            }
        }
    }

    fn room(&self, b: &mut Brush) {
        b.fill(st!("nether_bricks"), [0, 0, 0, 6, 1, 6]);
        b.fill(st!("air"), [0, 2, 0, 6, 7, 6]);
        b.fill(st!("nether_bricks"), [0, 2, 0, 1, 6, 0]);
        b.fill(st!("nether_bricks"), [0, 2, 6, 1, 6, 6]);
        b.fill(st!("nether_bricks"), [5, 2, 0, 6, 6, 0]);
        b.fill(st!("nether_bricks"), [5, 2, 6, 6, 6, 6]);
        b.fill(st!("nether_bricks"), [0, 2, 0, 0, 6, 1]);
        b.fill(st!("nether_bricks"), [0, 2, 5, 0, 6, 6]);
        b.fill(st!("nether_bricks"), [6, 2, 0, 6, 6, 1]);
        b.fill(st!("nether_bricks"), [6, 2, 5, 6, 6, 6]);
        b.fill(st!("nether_bricks"), [2, 6, 0, 4, 6, 0]);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [2, 5, 0, 4, 5, 0]);
        b.fill(st!("nether_bricks"), [2, 6, 6, 4, 6, 6]);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [2, 5, 6, 4, 5, 6]);
        b.fill(st!("nether_bricks"), [0, 6, 2, 0, 6, 4]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [0, 5, 2, 0, 5, 4]);
        b.fill(st!("nether_bricks"), [6, 6, 2, 6, 6, 4]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [6, 5, 2, 6, 5, 4]);
        for x in 0..=6 {
            for z in 0..=6 {
                b.column(st!("nether_bricks"), x, -1, z);
            }
        }
    }

    fn stairs_room(&self, b: &mut Brush) {
        b.fill(st!("nether_bricks"), [0, 0, 0, 6, 1, 6]);
        b.fill(st!("air"), [0, 2, 0, 6, 10, 6]);
        b.fill(st!("nether_bricks"), [0, 2, 0, 1, 8, 0]);
        b.fill(st!("nether_bricks"), [5, 2, 0, 6, 8, 0]);
        b.fill(st!("nether_bricks"), [0, 2, 1, 0, 8, 6]);
        b.fill(st!("nether_bricks"), [6, 2, 1, 6, 8, 6]);
        b.fill(st!("nether_bricks"), [1, 2, 6, 5, 8, 6]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [0, 3, 2, 0, 5, 4]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [6, 3, 2, 6, 5, 2]);
        b.fill(st!("nether_brick_fence[north=true,south=true]"), [6, 3, 4, 6, 5, 4]);
        b.put(st!("nether_bricks"), 5, 2, 5);
        b.fill(st!("nether_bricks"), [4, 2, 5, 4, 3, 5]);
        b.fill(st!("nether_bricks"), [3, 2, 5, 3, 4, 5]);
        b.fill(st!("nether_bricks"), [2, 2, 5, 2, 5, 5]);
        b.fill(st!("nether_bricks"), [1, 2, 5, 1, 6, 5]);
        b.fill(st!("nether_bricks"), [1, 7, 1, 5, 7, 4]);
        b.fill(st!("air"), [6, 8, 2, 6, 8, 4]);
        b.fill(st!("nether_bricks"), [2, 6, 0, 4, 8, 0]);
        b.fill(st!("nether_brick_fence[east=true,west=true]"), [2, 5, 0, 4, 5, 0]);
        for x in 0..=6 {
            for z in 0..=6 {
                b.column(st!("nether_bricks"), x, -1, z);
            }
        }
    }
}
