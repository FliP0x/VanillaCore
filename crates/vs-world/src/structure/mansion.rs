//! Woodland mansions.

use super::paint::{dweller, st, stamp};
use super::{Area, Part, Piece, Plan, Site, Start};
use crate::blocks::container;
use crate::feature::template::{Change, Mirror, Template, Way, turned_pos};
use crate::pos::{BlockPos, Dir, MIN_Y, PosExt};
use crate::update::flag;
use std::sync::Arc;
use vs_data::ids::{Prop, block, entity};
use vs_data::{AIR, data, default_state};
use vs_math::random::{LegacyRandom, RandomSource};

const FREE: i32 = 0;
const HALLWAY: i32 = 1;
const ROOM: i32 = 2;
const FIRST: i32 = 3;
const OUTSIDE: i32 = 5;

const SMALL: i32 = 1 << 16;
const LONG: i32 = 1 << 17;
const LARGE: i32 = 1 << 18;
const KIND: i32 = 15 << 16;
const MAIN: i32 = 1 << 20;
const DOOR: i32 = 1 << 21;
const STAIRS: i32 = 1 << 22;
const TO_HALLWAY: i32 = 1 << 23;

const SIZE: i32 = 11;
/// The cell with the entrance.
const DOOR_X: i32 = 7;
const DOOR_Y: i32 = 4;

#[derive(Clone, Copy)]
struct Grid([[i32; SIZE as usize]; SIZE as usize]);

impl Grid {
    fn get(&self, x: i32, y: i32) -> i32 {
        if (0..SIZE).contains(&x) && (0..SIZE).contains(&y) { self.0[y as usize][x as usize] } else { OUTSIDE }
    }

    fn set(&mut self, x: i32, y: i32, v: i32) {
        if (0..SIZE).contains(&x) && (0..SIZE).contains(&y) {
            self.0[y as usize][x as usize] = v;
        }
    }

    fn fill(&mut self, [x0, y0, x1, y1]: [i32; 4], v: i32) {
        (y0..=y1).for_each(|y| (x0..=x1).for_each(|x| self.set(x, y, v)));
    }

    fn claim(&mut self, x: i32, y: i32, v: i32) {
        if self.get(x, y) == FREE {
            self.set(x, y, v);
        }
    }

    fn house(&self, x: i32, y: i32) -> bool {
        (1..=4).contains(&self.get(x, y))
    }

    fn by_hallway(&self, x: i32, y: i32) -> bool {
        Dir::HORIZONTAL.iter().any(|d| self.get(x + dx(*d), y + dy(*d)) == HALLWAY)
    }

    fn hallway(&mut self, r: &mut LegacyRandom, x: i32, y: i32, d: Dir, left: i32) {
        if left <= 0 {
            return;
        }
        let (fx, fy) = (dx(d), dy(d));
        self.set(x, y, HALLWAY);
        self.claim(x + fx, y + fy, HALLWAY);
        for _ in 0..8 {
            let to = Dir::from_quarter(r.next_int_bounded(4));
            if to == d.opposite() || to == Dir::East && r.next_bool() {
                continue;
            }
            let (nx, ny) = (x + fx + dx(to), y + fy + dy(to));
            if self.get(nx, ny) == FREE && self.get(nx + dx(to), ny + dy(to)) == FREE {
                self.hallway(r, nx, ny, to, left - 1);
                break;
            }
        }
        for s in [d.clockwise(), d.counter_clockwise()] {
            self.claim(x + dx(s), y + dy(s), ROOM);
            self.claim(x + fx + dx(s), y + fy + dy(s), ROOM);
            self.claim(x + dx(s) * 2, y + dy(s) * 2, ROOM);
        }
        self.claim(x + fx * 2, y + fy * 2, ROOM);
    }

    /// Fills corners until nothing is left to fill.
    fn round_off(&mut self) {
        let mut more = true;
        while more {
            more = false;
            for y in 0..SIZE {
                for x in 0..SIZE {
                    if self.get(x, y) != FREE {
                        continue;
                    }
                    let count = |list: [(i32, i32); 4]| list.iter().filter(|(a, b)| self.house(x + a, y + b)).count();
                    let beside = count([(1, 0), (-1, 0), (0, 1), (0, -1)]);
                    if beside >= 3 || beside == 2 && count([(1, 1), (-1, 1), (1, -1), (-1, -1)]) <= 1 {
                        self.set(x, y, ROOM);
                        more = true;
                    }
                }
            }
        }
    }

    /// Splits what is not a hallway into rooms.
    fn rooms(&self, r: &mut LegacyRandom, into: &mut Grid) {
        let mut cells: Vec<(i32, i32)> = (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y))).filter(|(x, y)| self.get(*x, *y) == ROOM).collect();
        crate::feature::shuffle(&mut cells, r);
        let mut id = 10;
        for (x, y) in cells {
            if into.get(x, y) != FREE {
                continue;
            }
            let ok = |x: i32, y: i32| into.get(x, y) == FREE && self.get(x, y) == ROOM;
            let square = [(1, 1), (-1, 1), (-1, -1)].into_iter().find(|(a, b)| ok(x + a, y) && ok(x, y + b) && ok(x + a, y + b));
            let pair = || [(1, 0), (0, 1), (-1, 0), (0, -1)].into_iter().find(|(a, b)| ok(x + a, y + b));
            let (kind, (a, b)) = match square {
                Some(s) => (LARGE, s),
                None => pair().map_or((SMALL, (0, 0)), |p| (LONG, p)),
            };
            let (x0, x1, y0, y1) = (x.min(x + a), x.max(x + a), y.min(y + b), y.max(y + b));
            let mut cx = if r.next_bool() { x0 } else { x1 };
            let mut cy = if r.next_bool() { y0 } else { y1 };
            let mut door = DOOR;
            // Any corner next to a hallway will do.
            for (sx, sy) in [(true, true), (false, true), (true, true)] {
                if self.by_hallway(cx, cy) {
                    break;
                }
                if sx {
                    cx = if cx == x0 { x1 } else { x0 };
                }
                if sy {
                    cy = if cy == y0 { y1 } else { y0 };
                }
            }
            if !self.by_hallway(cx, cy) {
                (door, cx, cy) = (0, x0, y0);
            }
            for j in y0..=y1 {
                for i in x0..=x1 {
                    into.set(i, j, kind | id | if (i, j) == (cx, cy) { MAIN | door } else { 0 });
                }
            }
            id += 1;
        }
    }
}

fn dx(d: Dir) -> i32 {
    d.offset().0
}

fn dy(d: Dir) -> i32 {
    d.offset().2
}

struct House {
    base: Grid,
    third: Grid,
    rooms: [Grid; 3],
}

impl House {
    fn new(r: &mut LegacyRandom) -> Self {
        let empty = Grid([[0; SIZE as usize]; SIZE as usize]);
        let (x, y) = (DOOR_X, DOOR_Y);
        let mut g = empty;
        g.fill([x, y, x + 1, y + 1], FIRST);
        g.fill([x - 1, y, x - 1, y + 1], ROOM);
        g.fill([x + 2, y - 2, x + 3, y + 3], OUTSIDE);
        g.fill([x + 1, y - 2, x + 1, y - 1], HALLWAY);
        g.fill([x + 1, y + 2, x + 1, y + 3], HALLWAY);
        g.set(x - 1, y - 1, HALLWAY);
        g.set(x - 1, y + 2, HALLWAY);
        g.fill([0, 0, 11, 1], OUTSIDE);
        g.fill([0, 9, 11, 11], OUTSIDE);
        g.hallway(r, x, y - 2, Dir::West, 6);
        g.hallway(r, x, y + 3, Dir::West, 6);
        g.hallway(r, x - 2, y - 1, Dir::West, 3);
        g.hallway(r, x - 2, y + 2, Dir::West, 3);
        g.round_off();
        let mut h = House { base: g, third: empty, rooms: [empty; 3] };
        for f in 0..2 {
            g.rooms(r, &mut h.rooms[f]);
        }
        for f in 0..2 {
            h.rooms[f].fill([x + 1, y, x + 1, y + 1], TO_HALLWAY);
        }
        h.top_floor(r);
        h.third.rooms(r, &mut h.rooms[2]);
        h
    }

    fn top_floor(&mut self, r: &mut LegacyRandom) {
        let all = [0, 0, SIZE, SIZE];
        let floor = &mut self.rooms[1];
        let long: Vec<(i32, i32)> = (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y))).filter(|(x, y)| floor.get(*x, *y) & (KIND | DOOR) == LONG | DOOR).collect();
        if long.is_empty() {
            return self.third.fill(all, OUTSIDE);
        }
        let (x, y) = long[r.next_int_bounded(long.len() as i32) as usize];
        let old = floor.get(x, y);
        floor.set(x, y, old | STAIRS);
        let d = self.other_half(1, x, y, old & 0xFFFF).unwrap_or(Dir::North);
        let (ex, ey) = (x + dx(d), y + dy(d));
        for j in 0..SIZE {
            for i in 0..SIZE {
                if !self.base.house(i, j) {
                    self.third.set(i, j, OUTSIDE);
                } else if (i, j) == (x, y) {
                    self.third.set(i, j, FIRST);
                } else if (i, j) == (ex, ey) {
                    self.third.set(i, j, FIRST);
                    self.rooms[2].set(i, j, TO_HALLWAY);
                }
            }
        }
        let ways: Vec<Dir> = Dir::HORIZONTAL.into_iter().filter(|d| self.third.get(ex + dx(*d), ey + dy(*d)) == FREE).collect();
        if ways.is_empty() {
            self.third.fill(all, OUTSIDE);
            self.rooms[1].set(x, y, old);
        } else {
            let d = ways[r.next_int_bounded(ways.len() as i32) as usize];
            self.third.hallway(r, ex + dx(d), ey + dy(d), d, 4);
            self.third.round_off();
        }
    }

    fn is_room(&self, floor: usize, x: i32, y: i32, id: i32) -> bool {
        self.rooms[floor].get(x, y) & 0xFFFF == id
    }

    fn other_half(&self, floor: usize, x: i32, y: i32, id: i32) -> Option<Dir> {
        Dir::HORIZONTAL.into_iter().find(|d| self.is_room(floor, x + dx(*d), y + dy(*d), id))
    }
}

struct Wing {
    what: Arc<Template>,
    at: BlockPos,
    turns: u8,
    mirror: Mirror,
    skip: Arc<Change>,
}

/// Builds with parts whose places are given as seen by the mansion.
struct Builder<'a, 'b> {
    p: &'a mut Plan<'b>,
    out: Vec<Piece>,
    turns: u8,
    skip: Arc<Change>,
    failed: bool,
}

/// Where the next part of the outer wall goes.
#[derive(Clone, Copy)]
struct Walk {
    at: BlockPos,
    turns: u8,
    wall: &'static str,
}

fn go(p: BlockPos, turns: u8, d: Dir, n: i32) -> BlockPos {
    p.rel_n(Dir::from_quarter(d.quarter() + turns as i32), n)
}

impl Builder<'_, '_> {
    fn part(&mut self, name: &str, at: BlockPos, turns: u8, mirror: Mirror) {
        let Ok(what) = self.p.all.files.template(&format!("woodland_mansion/{name}")) else {
            self.failed = true;
            return;
        };
        let turns = turns & 3;
        let area = Area::of(what.bounds_of(at, &Way { turns, mirror, ..Way::default() }));
        self.out.push(Piece::new(area, Wing { what, at, turns, mirror, skip: self.skip.clone() }));
    }

    /// Adds a part, moved to the south and the east and turned as the mansion sees it.
    fn put(&mut self, name: &str, from: BlockPos, east: i32, south: i32, turns: u8) {
        self.put_mirrored(name, from, east, south, turns, Mirror::None);
    }

    fn put_mirrored(&mut self, name: &str, from: BlockPos, east: i32, south: i32, turns: u8, mirror: Mirror) {
        let at = go(go(from, self.turns, Dir::East, east), self.turns, Dir::South, south);
        self.part(name, at, self.turns + turns, mirror);
    }

    fn wall(&mut self, w: &mut Walk) {
        self.part(w.wall, go(w.at, w.turns, Dir::East, 7), w.turns, Mirror::None);
        w.at = go(w.at, w.turns, Dir::South, 8);
    }

    fn around(&mut self, w: &mut Walk, g: &Grid, from: (i32, i32), to: (i32, i32)) {
        let ((mut x, mut y), mut d) = (from, Dir::South);
        loop {
            let (nx, ny) = (x + dx(d), y + dy(d));
            let left = d.counter_clockwise();
            if !g.house(nx, ny) {
                w.at = go(w.at, w.turns, Dir::South, -1);
                self.part("wall_corner", w.at, w.turns, Mirror::None);
                w.at = go(go(w.at, w.turns, Dir::South, -7), w.turns, Dir::West, -6);
                w.turns = (w.turns + 1) & 3;
                d = d.clockwise();
                if (x, y, d) != (to.0, to.1, Dir::South) {
                    self.wall(w);
                }
            } else if g.house(nx + dx(left), ny + dy(left)) {
                w.at = go(go(w.at, w.turns, Dir::South, 6), w.turns, Dir::East, 8);
                w.turns = (w.turns + 3) & 3;
                (x, y, d) = (nx, ny, left);
            } else {
                (x, y) = (nx, ny);
                if (x, y, d) != (to.0, to.1, Dir::South) {
                    self.wall(w);
                }
            }
            if (x, y, d) == (to.0, to.1, Dir::South) {
                return;
            }
        }
    }

    fn cell(&self, from: BlockPos, x: i32, y: i32) -> BlockPos {
        go(go(from, self.turns, Dir::South, 8 + (y - DOOR_Y - 1) * 8), self.turns, Dir::East, (x - DOOR_X - 1) * 8)
    }

    fn roof(&mut self, from: BlockPos, g: &Grid, above: Option<&Grid>) {
        let cells = || (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y))).filter(|(x, y)| g.house(*x, *y));
        let covered = |x: i32, y: i32| above.is_some_and(|a| a.house(x, y));
        for (x, y) in cells().filter(|(x, y)| !covered(*x, *y)) {
            let at = self.cell(from, x, y);
            self.part("roof", at.add(0, 3, 0), self.turns, Mirror::None);
            if !g.house(x + 1, y) {
                self.put("roof_front", at, 6, 0, 0);
            }
            if !g.house(x - 1, y) {
                self.put("roof_front", at, 0, 7, 2);
            }
            if !g.house(x, y - 1) {
                self.put("roof_front", at, -1, 0, 3);
            }
            if !g.house(x, y + 1) {
                self.put("roof_front", at, 6, 6, 1);
            }
        }
        for (x, y) in cells().filter(|(x, y)| covered(*x, *y)) {
            let at = self.cell(from, x, y);
            let [east, west, north, south] = [(1, 0), (-1, 0), (0, -1), (0, 1)].map(|(a, b)| !g.house(x + a, y + b));
            let list = [
                (east, "small_wall", 7, 0, 0),
                (west, "small_wall", -1, 6, 2),
                (north, "small_wall", 0, -1, 3),
                (south, "small_wall", 6, 7, 1),
                (east && north, "small_wall_corner", 7, -2, 0),
                (east && south, "small_wall_corner", 8, 7, 1),
                (west && north, "small_wall_corner", -2, -1, 3),
                (west && south, "small_wall_corner", -1, 8, 2),
            ];
            for (_, name, e, s, turns) in list.into_iter().filter(|l| l.0) {
                self.put(name, at, e, s, turns);
            }
        }
        for (x, y) in cells().filter(|(x, y)| !covered(*x, *y)) {
            let at = self.cell(from, x, y);
            if !g.house(x + 1, y) {
                if !g.house(x, y + 1) {
                    self.put("roof_corner", at, 6, 6, 0);
                } else if g.house(x + 1, y + 1) {
                    self.put("roof_inner_corner", at, 6, 5, 0);
                }
                if !g.house(x, y - 1) {
                    self.put("roof_corner", at, 6, 0, 3);
                } else if g.house(x + 1, y - 1) {
                    self.put("roof_inner_corner", at, 9, -2, 1);
                }
            }
            if !g.house(x - 1, y) {
                if !g.house(x, y + 1) {
                    self.put("roof_corner", at, 0, 6, 1);
                } else if g.house(x - 1, y + 1) {
                    self.put("roof_inner_corner", at, -3, 8, 3);
                }
                if !g.house(x, y - 1) {
                    self.put("roof_corner", at, 0, 0, 2);
                } else if g.house(x - 1, y - 1) {
                    self.put("roof_inner_corner", at, 0, 1, 2);
                }
            }
        }
    }

    fn pick(&mut self, n: i32) -> i32 {
        self.p.r.next_int_bounded(n) + 1
    }

    fn small(&mut self, floor: usize, at: BlockPos, door: Option<Dir>) {
        let mut name = format!("1x1_{}{}", ["a", "b", "b"][floor], self.pick(5));
        let turns = match door {
            Some(Dir::East) => 0,
            Some(Dir::North) => 3,
            Some(Dir::West) => 2,
            Some(Dir::South) => 1,
            _ => {
                name = format!("1x1_as{}", self.pick(4));
                0
            }
        };
        let (x, z) = [(0, 0), (6, 0), (6, 6), (0, 6)][turns as usize];
        let off = turned_pos(BlockPos::new(1 + x, 0, z), self.turns);
        self.part(&name, at.add(off.x, 0, off.z), self.turns + turns, Mirror::None);
    }

    fn long(&mut self, floor: usize, at: BlockPos, room: Dir, door: Dir, stairs: bool) {
        use Dir::*;
        use Mirror::{FrontBack, LeftRight};
        // From the side, from the front, or hidden; east, south, turns.
        let (how, east, south, turns, mirror) = match (door, room) {
            (East, South) => (0, 1, 0, 0, Mirror::None),
            (East, North) => (0, 1, 6, 0, LeftRight),
            (West, North) => (0, 7, 6, 2, Mirror::None),
            (West, South) => (0, 7, 0, 0, FrontBack),
            (South, East) => (0, 1, 0, 1, LeftRight),
            (South, West) => (0, 7, 0, 1, Mirror::None),
            (North, West) => (0, 7, 6, 1, FrontBack),
            (North, East) => (0, 1, 6, 3, Mirror::None),
            (South, North) => (1, 1, -8, 0, Mirror::None),
            (North, South) => (1, 7, 14, 2, Mirror::None),
            (West, East) => (1, 15, 0, 1, Mirror::None),
            (East, West) => (1, -7, 6, 3, Mirror::None),
            (Up, East) => (2, 15, 0, 1, Mirror::None),
            (Up, South) => (2, 1, 0, 0, Mirror::None),
            _ => return,
        };
        let name = match (floor, how) {
            (0, 0) => format!("1x2_a{}", self.pick(9)),
            (0, 1) => format!("1x2_b{}", self.pick(5)),
            (0, _) => format!("1x2_s{}", self.pick(2)),
            (_, 0 | 1) if stairs => ["1x2_c_stairs", "1x2_d_stairs"][how].into(),
            (_, 0) => format!("1x2_c{}", self.pick(4)),
            (_, 1) => format!("1x2_d{}", self.pick(5)),
            _ => format!("1x2_se{}", self.pick(1)),
        };
        self.put_mirrored(&name, at, east, south, turns, mirror);
    }

    fn large(&mut self, floor: usize, at: BlockPos, room: Dir, door: Dir) {
        use Dir::*;
        use Mirror::{FrontBack, LeftRight};
        let (east, south, turns, mirror) = match (door, room) {
            (East, South) => (-7, 0, 0, Mirror::None),
            (East, North) => (-7, 6, 0, LeftRight),
            (North, East) => (1, 14, 3, Mirror::None),
            (North, West) => (7, 14, 3, LeftRight),
            (South, West) => (7, -8, 1, Mirror::None),
            (South, East) => (1, -8, 1, LeftRight),
            (West, North) => (15, 6, 2, Mirror::None),
            (West, South) => (15, 0, 0, FrontBack),
            _ => (0, 0, 0, Mirror::None),
        };
        let name = if floor == 0 { format!("2x2_a{}", self.pick(4)) } else { format!("2x2_b{}", self.pick(5)) };
        self.put_mirrored(&name, at, east, south, turns, mirror);
    }

    fn inside(&mut self, h: &House, origin: BlockPos) {
        for floor in 0..3usize {
            let from = origin.add(0, 8 * floor as i32 + if floor == 2 { 3 } else { 0 }, 0);
            let rooms = &h.rooms[floor];
            let g = if floor == 2 { &h.third } else { &h.base };
            let low = floor == 0;
            let hall = |x: i32, y: i32| g.get(x, y) == HALLWAY || rooms.get(x, y) & TO_HALLWAY != 0;
            let cells = || (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y)));
            for (x, y) in cells().filter(|(x, y)| g.get(*x, *y) == HALLWAY) {
                let at = self.cell(from, x, y);
                self.put("corridor_floor", at, 0, 0, 0);
                if hall(x, y - 1) {
                    self.put("carpet_north", at.add(0, 1, 0), 1, 0, 0);
                }
                if hall(x + 1, y) {
                    self.put("carpet_east", at.add(0, 1, 0), 5, 1, 0);
                }
                if hall(x, y + 1) {
                    self.put(if low { "carpet_south_1" } else { "carpet_south_2" }, at, -1, 5, 0);
                }
                if hall(x - 1, y) {
                    self.put(if low { "carpet_west_1" } else { "carpet_west_2" }, at, -1, -1, 0);
                }
            }
            let (wall, gate) = if low { ("indoors_wall_1", "indoors_door_1") } else { ("indoors_wall_2", "indoors_door_2") };
            for (x, y) in cells() {
                let up_here = floor == 2 && g.get(x, y) == FIRST;
                if g.get(x, y) != ROOM && !up_here {
                    continue;
                }
                let v = rooms.get(x, y);
                let id = v & 0xFFFF;
                let up_here = up_here && v & TO_HALLWAY != 0;
                let ways: Vec<Dir> = Dir::HORIZONTAL.into_iter().filter(|d| v & DOOR != 0 && g.get(x + dx(*d), y + dy(*d)) == HALLWAY).collect();
                let door = if !ways.is_empty() {
                    Some(ways[self.p.r.next_int_bounded(ways.len() as i32) as usize])
                } else {
                    (v & MAIN != 0).then_some(Dir::Up)
                };
                let at = go(self.cell(from, x, y), self.turns, Dir::East, -1);
                let part = |d: Dir| if door == Some(d) { gate } else { wall };
                if g.house(x - 1, y) && !h.is_room(floor, x - 1, y, id) {
                    self.put(part(Dir::West), at, 0, 0, 0);
                }
                if g.get(x + 1, y) == HALLWAY && !up_here {
                    self.put(part(Dir::East), at, 8, 0, 0);
                }
                if g.house(x, y + 1) && !h.is_room(floor, x, y + 1, id) {
                    self.put(part(Dir::South), at, 7, 7, 1);
                }
                if g.get(x, y - 1) == HALLWAY && !up_here {
                    self.put(part(Dir::North), at, 7, -1, 1);
                }
                match (v & KIND, door) {
                    (SMALL, _) => self.small(floor, at, door),
                    (LONG, Some(door)) => {
                        if let Some(d) = h.other_half(floor, x, y, id) {
                            self.long(floor, at, d, door, v & STAIRS != 0);
                        }
                    }
                    (LARGE, Some(Dir::Up)) => self.put("2x2_s1", at, 1, 0, 0),
                    (LARGE, Some(door)) => {
                        let mut d = door.clockwise();
                        if !h.is_room(floor, x + dx(d), y + dy(d), id) {
                            d = d.opposite();
                        }
                        self.large(floor, at, d, door);
                    }
                    _ => {}
                }
            }
        }
    }
}

pub fn lay_out(p: &mut Plan) -> Option<Vec<Piece>> {
    let (x, z) = (p.chunk.x * 16 + 7, p.chunk.z * 16 + 7);
    if !p.may_fit(x, z) {
        return None;
    }
    let turns = p.r.next_int_bounded(4) as u8;
    let (dx, dz) = [(5, 5), (-5, 5), (-5, -5), (5, -5)][turns as usize];
    let y = *p.corners(x, dx, z, dz).iter().min()?;
    let origin = BlockPos::new(x, y, z);
    if y < 60 || !p.fits(origin) {
        return None;
    }
    let h = House::new(&mut p.r);
    let mut skip = vec![false; data().blocks.len()];
    skip[block::STRUCTURE_BLOCK as usize] = true;
    let mut b = Builder { p, out: Vec::new(), turns, skip: Arc::new(Change::Skip(skip)), failed: false };
    b.put("entrance", origin, -9, 0, 0);
    let mut first = Walk { at: go(origin, turns, Dir::South, 16), turns, wall: "wall_flat" };
    let mut second = Walk { at: first.at.add(0, 8, 0), wall: "wall_window", ..first };
    let (from, to) = ((DOOR_X + 1, DOOR_Y + 1), (DOOR_X + 1, DOOR_Y));
    b.around(&mut first, &h.base, from, to);
    b.around(&mut second, &h.base, from, to);
    let corner = (0..SIZE).flat_map(|y| (0..SIZE).rev().map(move |x| (x, y))).find(|(x, y)| h.third.house(*x, *y));
    if let Some((x, y)) = corner {
        let at = b.cell(first.at.add(0, 19, 0), x, y);
        let mut third = Walk { at, turns: first.turns, wall: "wall_window" };
        b.wall(&mut third);
        b.around(&mut third, &h.third, (x, y), (x, y));
    }
    b.roof(origin.add(0, 16, 0), &h.base, Some(&h.third));
    b.roof(origin.add(0, 27, 0), &h.third, None);
    b.inside(&h, origin);
    (!b.failed).then_some(b.out)
}

impl Part for Wing {
    fn place(&self, s: &mut Site, _: &Area) {
        let way = Way { turns: self.turns, mirror: self.mirror, changes: vec![&self.skip], ..Way::default() };
        stamp(s, &self.what, self.at, way, |s, name, p| {
            let mobs = match name {
                "Mage" => vec![entity::EVOKER],
                "Warrior" => vec![entity::VINDICATOR],
                "Group of Allays" => {
                    let n = s.w.making.as_mut().map_or(0, |m| m.rng.next_int_bounded(3));
                    vec![entity::ALLAY; n as usize + 1]
                }
                _ => {
                    let d = match name {
                        "ChestWest" => Dir::West,
                        "ChestEast" => Dir::East,
                        "ChestSouth" => Dir::South,
                        "ChestNorth" => Dir::North,
                        _ => return,
                    };
                    if !s.w.get(p).is(block::CHEST) {
                        let d = Dir::from_quarter(d.quarter() + self.turns as i32);
                        s.w.set(p, st!("chest").with(Prop::Facing, d.id()), flag::CLIENTS);
                        container::set_loot(s.w, s.r, p, "chests/woodland_mansion");
                    }
                    return;
                }
            };
            for kind in mobs {
                dweller(s, kind, p.foot());
                s.w.set(p, AIR, flag::CLIENTS);
            }
        });
    }

    /// Fills up the space between the mansion and the ground.
    fn after(&self, s: &mut Site, start: &Start) {
        let low = start.area.low[1];
        for x in s.area.low[0]..=s.area.high[0] {
            for z in s.area.low[2]..=s.area.high[2] {
                let p = BlockPos::new(x, low, z);
                if s.w.get(p).is_air() || !start.pieces.iter().any(|q| q.area.has(p)) {
                    continue;
                }
                for y in (MIN_Y + 1..low).rev() {
                    let q = BlockPos::new(x, y, z);
                    let old = s.w.get(q);
                    if !old.is_air() && !super::paint::liquid(old) {
                        break;
                    }
                    s.w.set(q, default_state(block::COBBLESTONE), flag::CLIENTS);
                }
            }
        }
    }
}
