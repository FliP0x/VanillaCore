//! Strongholds.

use super::paint::{Brush, Pick, ahead, random_way, st, standing};
use super::{Area, Part, Piece, Plan, Site, below_sea, large_seed};
use crate::pos::{BlockPos, Dir};
use vs_data::ids::{Prop, block, entity};
use vs_data::{State, default_state};
use vs_math::random::{LegacyRandom, RandomSource, WorldgenRandom};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Door {
    Open,
    Wood,
    Grate,
    Iron,
}

#[derive(Clone, Copy)]
enum Room {
    Straight { left_child: bool, right_child: bool },
    Prison,
    Left,
    Right,
    Crossing { look: i32 },
    Stairs,
    Spiral,
    Five { left_low: bool, left_high: bool, right_low: bool, right_high: bool },
    Chest,
    Library { is_tall: bool },
    Portal,
    Filler { steps: i32 },
}

/// Kinds of rooms: how likely they are, how many there may be, and how far from the start they begin.
const KINDS: [(i32, i32, i32); 11] =
    [(40, 0, 0), (5, 5, 0), (20, 0, 0), (20, 0, 0), (10, 6, 0), (5, 5, 0), (5, 5, 0), (5, 4, 0), (5, 4, 0), (10, 2, 5), (20, 1, 6)];
const FIVE: usize = 7;

struct Hall {
    room: Room,
    way: Dir,
    door: Door,
}

struct Plot<'a> {
    r: &'a mut LegacyRandom,
    areas: Vec<Area>,
    halls: Vec<(Hall, i32)>,
    /// Kinds that may still be used and how often they were.
    left: Vec<(usize, i32)>,
    last: Option<usize>,
    imposed: Option<usize>,
    open: Vec<usize>,
}

fn random_door(r: &mut LegacyRandom) -> Door {
    match r.next_int_bounded(5) {
        2 => Door::Wood,
        3 => Door::Grate,
        4 => Door::Iron,
        _ => Door::Open,
    }
}

impl Plot<'_> {
    /// Makes room for a piece, if there is any.
    fn fit(&self, at: [i32; 3], off: [i32; 2], size: [i32; 3], d: Dir) -> Option<Area> {
        let a = ahead(at, [off[0], off[1], 0], size, d);
        (a.low[1] > 10 && !self.areas.iter().any(|b| b.meets(&a))).then_some(a)
    }

    fn make(&mut self, kind: usize, at: [i32; 3], d: Dir) -> Option<(Area, Room, Door)> {
        let (off, size) = match kind {
            0 | 8 => ([-1, -1], [5, 5, 7]),
            1 => ([-1, -1], [9, 5, 11]),
            2 | 3 => ([-1, -1], [5, 5, 5]),
            4 => ([-4, -1], [11, 7, 11]),
            5 => ([-1, -7], [5, 11, 8]),
            6 => ([-1, -7], [5, 11, 5]),
            FIVE => ([-4, -3], [10, 9, 11]),
            9 => ([-4, -1], [14, 11, 15]),
            _ => ([-4, -1], [11, 8, 16]),
        };
        let low = || if kind == 9 { self.fit(at, off, [14, 6, 15], d) } else { None };
        let area = self.fit(at, off, size, d).or_else(low)?;
        let r = &mut *self.r;
        let door = if kind == 10 { Door::Open } else { random_door(r) };
        let room = match kind {
            0 => Room::Straight { left_child: r.next_int_bounded(2) == 0, right_child: r.next_int_bounded(2) == 0 },
            1 => Room::Prison,
            2 => Room::Left,
            3 => Room::Right,
            4 => Room::Crossing { look: r.next_int_bounded(5) },
            5 => Room::Stairs,
            6 => Room::Spiral,
            FIVE => Room::Five { left_low: r.next_bool(), left_high: r.next_bool(), right_low: r.next_bool(), right_high: r.next_int_bounded(3) > 0 },
            8 => Room::Chest,
            9 => Room::Library { is_tall: area.span(1) > 6 },
            _ => Room::Portal,
        };
        Some((area, room, door))
    }

    /// `generatePieceFromSmallDoor`. `depth` is that of the new piece.
    fn choose(&mut self, at: [i32; 3], d: Dir, depth: i32) -> Option<(Area, Room, Door)> {
        // Once everything rare is there, it ends.
        if !self.left.iter().any(|(k, n)| KINDS[*k].1 > 0 && *n < KINDS[*k].1) {
            return None;
        }
        if let Some(kind) = self.imposed.take()
            && let Some(new) = self.make(kind, at, d)
        {
            return Some(new);
        }
        let total: i32 = self.left.iter().map(|(k, _)| KINDS[*k].0).sum();
        for _ in 0..5 {
            let mut n = self.r.next_int_bounded(total);
            for i in 0..self.left.len() {
                let (kind, used) = self.left[i];
                let (weight, most, from) = KINDS[kind];
                n -= weight;
                if n >= 0 {
                    continue;
                }
                if most > 0 && used >= most || depth < from || self.last == Some(kind) {
                    break;
                }
                if let Some(new) = self.make(kind, at, d) {
                    self.left[i].1 += 1;
                    self.last = Some(kind);
                    if most > 0 && used + 1 >= most {
                        self.left.remove(i);
                    }
                    return Some(new);
                }
            }
        }
        // A short way to whatever is there already.
        let part = |long: i32| ahead(at, [-1, -1, 0], [5, 5, long], d);
        let full = part(4);
        let hit = self.areas.iter().find(|a| a.meets(&full))?;
        if hit.low[1] != full.low[1] {
            return None;
        }
        let long = [2, 1].into_iter().find(|n| !hit.meets(&part(*n)))? + 1;
        let area = part(long);
        (area.low[1] > 1).then_some((area, Room::Filler { steps: long }, Door::Open))
    }

    fn add(&mut self, at: [i32; 3], d: Dir, depth: i32) {
        let first = self.areas[0].low;
        if depth > 50 || (at[0] - first[0]).abs() > 112 || (at[2] - first[2]).abs() > 112 {
            return;
        }
        if let Some((area, room, door)) = self.choose(at, d, depth + 1) {
            self.open.push(self.areas.len());
            self.areas.push(area);
            self.halls.push((Hall { room, way: d, door }, depth + 1));
        }
    }

    fn forward(&mut self, i: usize, x: i32, y: i32) {
        let (a, d, depth) = (self.areas[i], self.halls[i].0.way, self.halls[i].1);
        let y = a.low[1] + y;
        let at = match d {
            Dir::South => [a.low[0] + x, y, a.high[2] + 1],
            Dir::West => [a.low[0] - 1, y, a.low[2] + x],
            Dir::East => [a.high[0] + 1, y, a.low[2] + x],
            _ => [a.low[0] + x, y, a.low[2] - 1],
        };
        self.add(at, d, depth);
    }

    fn side(&mut self, i: usize, right: bool, y: i32, z: i32) {
        let (a, d, depth) = (self.areas[i], self.halls[i].0.way, self.halls[i].1);
        let y = a.low[1] + y;
        let (at, d) = match (d.axis() == 2, right) {
            (true, false) => ([a.low[0] - 1, y, a.low[2] + z], Dir::West),
            (true, true) => ([a.high[0] + 1, y, a.low[2] + z], Dir::East),
            (false, false) => ([a.low[0] + z, y, a.low[2] - 1], Dir::North),
            (false, true) => ([a.low[0] + z, y, a.high[2] + 1], Dir::South),
        };
        self.add(at, d, depth);
    }

    /// Adds what comes after a piece.
    fn go_on(&mut self, i: usize) {
        let Hall { room, way, .. } = self.halls[i].0;
        match room {
            Room::Straight { left_child, right_child } => {
                self.forward(i, 1, 1);
                if left_child {
                    self.side(i, false, 1, 2);
                }
                if right_child {
                    self.side(i, true, 1, 2);
                }
            }
            Room::Prison | Room::Stairs | Room::Spiral | Room::Chest => self.forward(i, 1, 1),
            Room::Left | Room::Right => {
                let same = matches!(way, Dir::North | Dir::East);
                self.side(i, same == matches!(room, Room::Right), 1, 1);
            }
            Room::Crossing { .. } => {
                self.forward(i, 4, 1);
                self.side(i, false, 1, 4);
                self.side(i, true, 1, 4);
            }
            Room::Five { left_low, left_high, right_low, right_high } => {
                let (a, b) = if matches!(way, Dir::West | Dir::North) { (5, 3) } else { (3, 5) };
                self.forward(i, 5, 1);
                for (on, right, y, z) in [(left_low, false, a, 1), (left_high, false, b, 7), (right_low, true, a, 1), (right_high, true, b, 7)] {
                    if on {
                        self.side(i, right, y, z);
                    }
                }
            }
            Room::Library { .. } | Room::Portal | Room::Filler { .. } => {}
        }
    }
}

pub fn lay_out(p: &mut Plan) -> Option<Vec<Piece>> {
    let (x, z) = (p.chunk.x * 16, p.chunk.z * 16);
    if !p.fits(BlockPos::new(x, 0, z)) {
        return None;
    }
    // Until there is one with a portal.
    for n in 0.. {
        let mut r = LegacyRandom::new(large_seed(p.all.seed.wrapping_add(n), p.chunk));
        let way = random_way(&mut r);
        let mut plot = Plot {
            areas: vec![standing([x + 2, 64, z + 2], [5, 11, 5], way)],
            halls: vec![(Hall { room: Room::Spiral, way, door: Door::Open }, 0)],
            left: (0..KINDS.len()).map(|k| (k, 0)).collect(),
            last: None,
            imposed: Some(FIVE),
            open: Vec::new(),
            r: &mut r,
        };
        plot.go_on(0);
        while !plot.open.is_empty() {
            let i = plot.r.next_int_bounded(plot.open.len() as i32) as usize;
            let i = plot.open.remove(i);
            plot.go_on(i);
        }
        let Plot { areas, halls, .. } = plot;
        if halls.iter().any(|(h, _)| matches!(h.room, Room::Portal)) {
            let all = areas.iter().fold(areas[0], |a, b| a.with(b));
            let dy = below_sea(&all, &mut r);
            return Some(areas.into_iter().zip(halls).map(|(a, (h, _))| Piece::new(a.moved([0, dy, 0]), h)).collect());
        }
    }
    None
}

/// Bricks of all sorts outside, air inside.
fn stone(r: &mut WorldgenRandom, edge: bool) -> State {
    default_state(match edge.then(|| r.next_float()) {
        None => block::CAVE_AIR,
        Some(n) if n < 0.2 => block::CRACKED_STONE_BRICKS,
        Some(n) if n < 0.5 => block::MOSSY_STONE_BRICKS,
        Some(n) if n < 0.55 => block::INFESTED_STONE_BRICKS,
        Some(_) => block::STONE_BRICKS,
    })
}

const STONE: Pick = stone;

fn door(b: &mut Brush, kind: Door, x: i32, y: i32, z: i32) {
    match kind {
        Door::Open => {
        b.fill(st!("cave_air"), [x, y, z, x + 3 - 1, y + 3 - 1, z]);
        }
        Door::Wood => {
        b.put(st!("stone_bricks"), x, y, z);
        b.put(st!("stone_bricks"), x, y + 1, z);
        b.put(st!("stone_bricks"), x, y + 2, z);
        b.put(st!("stone_bricks"), x + 1, y + 2, z);
        b.put(st!("stone_bricks"), x + 2, y + 2, z);
        b.put(st!("stone_bricks"), x + 2, y + 1, z);
        b.put(st!("stone_bricks"), x + 2, y, z);
        b.put(st!("oak_door"), x + 1, y, z);
        b.put(st!("oak_door[half=upper]"), x + 1, y + 1, z);
        }
        Door::Grate => {
        b.put(st!("cave_air"), x + 1, y, z);
        b.put(st!("cave_air"), x + 1, y + 1, z);
        b.put(st!("iron_bars[west=true]"), x, y, z);
        b.put(st!("iron_bars[west=true]"), x, y + 1, z);
        b.put(st!("iron_bars[east=true,west=true]"), x, y + 2, z);
        b.put(st!("iron_bars[east=true,west=true]"), x + 1, y + 2, z);
        b.put(st!("iron_bars[east=true,west=true]"), x + 2, y + 2, z);
        b.put(st!("iron_bars[east=true]"), x + 2, y + 1, z);
        b.put(st!("iron_bars[east=true]"), x + 2, y, z);
        }
        Door::Iron => {
        b.put(st!("stone_bricks"), x, y, z);
        b.put(st!("stone_bricks"), x, y + 1, z);
        b.put(st!("stone_bricks"), x, y + 2, z);
        b.put(st!("stone_bricks"), x + 1, y + 2, z);
        b.put(st!("stone_bricks"), x + 2, y + 2, z);
        b.put(st!("stone_bricks"), x + 2, y + 1, z);
        b.put(st!("stone_bricks"), x + 2, y, z);
        b.put(st!("iron_door"), x + 1, y, z);
        b.put(st!("iron_door[half=upper]"), x + 1, y + 1, z);
        b.put(st!("stone_button[facing=north]"), x + 2, y + 1, z + 1);
        b.put(st!("stone_button[facing=south]"), x + 2, y + 1, z - 1);
        }
    }
}

impl Part for Hall {
    fn place(&self, s: &mut Site, own: &Area) {
        let b = &mut Brush::new(s, *own, Some(self.way));
        match self.room {
            Room::Chest => self.chest_corridor(b),
            Room::Five { left_low, left_high, right_low, right_high } => self.five_crossing(b, left_low, left_high, right_low, right_high),
            Room::Left => self.left_turn(b),
            Room::Right => self.right_turn(b),
            Room::Library { is_tall } => self.library(b, is_tall),
            Room::Portal => self.portal_room(b),
            Room::Prison => self.prison_hall(b),
            Room::Crossing { look } => self.room_crossing(b, look),
            Room::Spiral => self.stairs_down(b),
            Room::Straight { left_child, right_child } => self.straight(b, left_child, right_child),
            Room::Stairs => self.straight_stairs_down(b),
            Room::Filler { steps } => self.filler_corridor(b, steps),
        }
    }
}

impl Hall {
    fn chest_corridor(&self, b: &mut Brush) {
        b.mix_over(STONE, [0, 0, 0, 4, 4, 6]);
        door(b, self.door, 1, 1, 0);
        door(b, Door::Open, 1, 1, 6);
        b.fill(st!("stone_bricks"), [3, 1, 2, 3, 1, 4]);
        b.put(st!("stone_brick_slab"), 3, 1, 1);
        b.put(st!("stone_brick_slab"), 3, 1, 5);
        b.put(st!("stone_brick_slab"), 3, 2, 2);
        b.put(st!("stone_brick_slab"), 3, 2, 4);
        for z in 2..=4 {
            b.put(st!("stone_brick_slab"), 2, 1, z);
        }
        b.chest("chests/stronghold_corridor", 3, 2, 3);
    }

    fn five_crossing(&self, b: &mut Brush, left_low: bool, left_high: bool, right_low: bool, right_high: bool) {
        b.mix_over(STONE, [0, 0, 0, 9, 8, 10]);
        door(b, self.door, 4, 3, 0);
        if left_low {
            b.fill(st!("cave_air"), [0, 3, 1, 0, 5, 3]);
        }
        if right_low {
            b.fill(st!("cave_air"), [9, 3, 1, 9, 5, 3]);
        }
        if left_high {
            b.fill(st!("cave_air"), [0, 5, 7, 0, 7, 9]);
        }
        if right_high {
            b.fill(st!("cave_air"), [9, 5, 7, 9, 7, 9]);
        }
        b.fill(st!("cave_air"), [5, 1, 10, 7, 3, 10]);
        b.mix(STONE, [1, 2, 1, 8, 2, 6]);
        b.mix(STONE, [4, 1, 5, 4, 4, 9]);
        b.mix(STONE, [8, 1, 5, 8, 4, 9]);
        b.mix(STONE, [1, 4, 7, 3, 4, 9]);
        b.mix(STONE, [1, 3, 5, 3, 3, 6]);
        b.fill(st!("smooth_stone_slab"), [1, 3, 4, 3, 3, 4]);
        b.fill(st!("smooth_stone_slab"), [1, 4, 6, 3, 4, 6]);
        b.mix(STONE, [5, 1, 7, 7, 1, 8]);
        b.fill(st!("smooth_stone_slab"), [5, 1, 9, 7, 1, 9]);
        b.fill(st!("smooth_stone_slab"), [5, 2, 7, 7, 2, 7]);
        b.fill(st!("smooth_stone_slab"), [4, 5, 7, 4, 5, 9]);
        b.fill(st!("smooth_stone_slab"), [8, 5, 7, 8, 5, 9]);
        b.fill(st!("smooth_stone_slab[type=double]"), [5, 5, 7, 7, 5, 9]);
        b.put(st!("wall_torch[facing=south]"), 6, 5, 6);
    }

    fn left_turn(&self, b: &mut Brush) {
        b.mix_over(STONE, [0, 0, 0, 4, 4, 4]);
        door(b, self.door, 1, 1, 0);
        if matches!(self.way, Dir::South | Dir::West) {
            b.fill(st!("cave_air"), [4, 1, 1, 4, 3, 3]);
        } else {
            b.fill(st!("cave_air"), [0, 1, 1, 0, 3, 3]);
        }
    }

    fn right_turn(&self, b: &mut Brush) {
        b.mix_over(STONE, [0, 0, 0, 4, 4, 4]);
        door(b, self.door, 1, 1, 0);
        if matches!(self.way, Dir::South | Dir::West) {
            b.fill(st!("cave_air"), [0, 1, 1, 0, 3, 3]);
        } else {
            b.fill(st!("cave_air"), [4, 1, 1, 4, 3, 3]);
        }
    }

    fn library(&self, b: &mut Brush, is_tall: bool) {
        let current_height = if is_tall { 11 } else { 6 };
        b.mix_over(STONE, [0, 0, 0, 13, current_height - 1, 14]);
        door(b, self.door, 4, 1, 0);
        b.sprinkle(0.07, st!("cobweb"), st!("cobweb"), [2, 1, 1, 11, 4, 13], false);
        for d in 1..=13 {
            if (d - 1) % 4 == 0 {
                b.fill(st!("oak_planks"), [1, 1, d, 1, 4, d]);
                b.fill(st!("oak_planks"), [12, 1, d, 12, 4, d]);
                b.put(st!("wall_torch[facing=east]"), 2, 3, d);
                b.put(st!("wall_torch[facing=west]"), 11, 3, d);
                if is_tall {
                    b.fill(st!("oak_planks"), [1, 6, d, 1, 9, d]);
                    b.fill(st!("oak_planks"), [12, 6, d, 12, 9, d]);
                }
            } else {
                b.fill(st!("bookshelf"), [1, 1, d, 1, 4, d]);
                b.fill(st!("bookshelf"), [12, 1, d, 12, 4, d]);
                if is_tall {
                    b.fill(st!("bookshelf"), [1, 6, d, 1, 9, d]);
                    b.fill(st!("bookshelf"), [12, 6, d, 12, 9, d]);
                }
            }
        }
        for d in (3..12).step_by(2) {
            b.fill(st!("bookshelf"), [3, 1, d, 4, 3, d]);
            b.fill(st!("bookshelf"), [6, 1, d, 7, 3, d]);
            b.fill(st!("bookshelf"), [9, 1, d, 10, 3, d]);
        }
        if is_tall {
            b.fill(st!("oak_planks"), [1, 5, 1, 3, 5, 13]);
            b.fill(st!("oak_planks"), [10, 5, 1, 12, 5, 13]);
            b.fill(st!("oak_planks"), [4, 5, 1, 9, 5, 2]);
            b.fill(st!("oak_planks"), [4, 5, 12, 9, 5, 13]);
            b.put(st!("oak_planks"), 9, 5, 11);
            b.put(st!("oak_planks"), 8, 5, 11);
            b.put(st!("oak_planks"), 9, 5, 10);
            let we_fence = st!("oak_fence[west=true,east=true]");
            let ns_fence = st!("oak_fence[north=true,south=true]");
            b.fill(ns_fence, [3, 6, 3, 3, 6, 11]);
            b.fill(ns_fence, [10, 6, 3, 10, 6, 9]);
            b.fill(we_fence, [4, 6, 2, 9, 6, 2]);
            b.fill(we_fence, [4, 6, 12, 7, 6, 12]);
            b.put(st!("oak_fence[north=true,east=true]"), 3, 6, 2);
            b.put(st!("oak_fence[south=true,east=true]"), 3, 6, 12);
            b.put(st!("oak_fence[north=true,west=true]"), 10, 6, 2);
            for i in 0..=2 {
                b.put(st!("oak_fence[south=true,west=true]"), 8 + i, 6, 12 - i);
                if i != 2 {
                    b.put(st!("oak_fence[north=true,east=true]"), 8 + i, 6, 11 - i);
                }
            }
            let ladder = st!("ladder[facing=south]");
            b.put(ladder, 10, 1, 13);
            b.put(ladder, 10, 2, 13);
            b.put(ladder, 10, 3, 13);
            b.put(ladder, 10, 4, 13);
            b.put(ladder, 10, 5, 13);
            b.put(ladder, 10, 6, 13);
            b.put(ladder, 10, 7, 13);
            let e_fence = st!("oak_fence[east=true]");
            b.put(e_fence, 6, 9, 7);
            let w_fence = st!("oak_fence[west=true]");
            b.put(w_fence, 7, 9, 7);
            b.put(e_fence, 6, 8, 7);
            b.put(w_fence, 7, 8, 7);
            let nswe_fence = ns_fence.with_bool(Prop::West, true).with_bool(Prop::East, true);
            b.put(nswe_fence, 6, 7, 7);
            b.put(nswe_fence, 7, 7, 7);
            b.put(e_fence, 5, 7, 7);
            b.put(w_fence, 8, 7, 7);
            b.put(e_fence.with_bool(Prop::North, true), 6, 7, 6);
            b.put(e_fence.with_bool(Prop::South, true), 6, 7, 8);
            b.put(w_fence.with_bool(Prop::North, true), 7, 7, 6);
            b.put(w_fence.with_bool(Prop::South, true), 7, 7, 8);
            let torch = st!("torch");
            b.put(torch, 5, 8, 7);
            b.put(torch, 8, 8, 7);
            b.put(torch, 6, 8, 6);
            b.put(torch, 6, 8, 8);
            b.put(torch, 7, 8, 6);
            b.put(torch, 7, 8, 8);
        }
        b.chest("chests/stronghold_library", 3, 3, 5);
        if is_tall {
            b.put(st!("cave_air"), 12, 9, 1);
            b.chest("chests/stronghold_library", 12, 8, 1);
        }
    }

    fn portal_room(&self, b: &mut Brush) {
        b.mix(STONE, [0, 0, 0, 10, 7, 15]);
        door(b, Door::Grate, 4, 1, 0);
        b.mix(STONE, [1, 6, 1, 1, 6, 14]);
        b.mix(STONE, [9, 6, 1, 9, 6, 14]);
        b.mix(STONE, [2, 6, 1, 8, 6, 2]);
        b.mix(STONE, [2, 6, 14, 8, 6, 14]);
        b.mix(STONE, [1, 1, 1, 2, 1, 4]);
        b.mix(STONE, [8, 1, 1, 9, 1, 4]);
        b.fill(st!("lava"), [1, 1, 1, 1, 1, 3]);
        b.fill(st!("lava"), [9, 1, 1, 9, 1, 3]);
        b.mix(STONE, [3, 1, 8, 7, 1, 12]);
        b.fill(st!("lava"), [4, 1, 9, 6, 1, 11]);
        let ns_bars = st!("iron_bars[north=true,south=true]");
        let we_bars = st!("iron_bars[west=true,east=true]");
        for z in (3..14).step_by(2) {
            b.fill(ns_bars, [0, 3, z, 0, 4, z]);
            b.fill(ns_bars, [10, 3, z, 10, 4, z]);
        }
        for x in (2..9).step_by(2) {
            b.fill(we_bars, [x, 3, 15, x, 4, 15]);
        }
        let block_state = st!("stone_brick_stairs[facing=north]");
        b.mix(STONE, [4, 1, 5, 6, 1, 7]);
        b.mix(STONE, [4, 2, 6, 6, 2, 7]);
        b.mix(STONE, [4, 3, 7, 6, 3, 7]);
        for x in 4..=6 {
            b.put(block_state, x, 1, 4);
            b.put(block_state, x, 2, 5);
            b.put(block_state, x, 3, 6);
        }
        let north_frame = st!("end_portal_frame[facing=north]");
        let south_frame = st!("end_portal_frame[facing=south]");
        let east_frame = st!("end_portal_frame[facing=east]");
        let west_frame = st!("end_portal_frame[facing=west]");
        let mut all_eyes = true;
        let mut eyes = [false; 12];
        for eye in &mut eyes {
            *eye = b.s.r.next_float() > 0.9;
            all_eyes &= *eye;
        }
        b.put(north_frame.with_bool(Prop::Eye, eyes[0]), 4, 3, 8);
        b.put(north_frame.with_bool(Prop::Eye, eyes[1]), 5, 3, 8);
        b.put(north_frame.with_bool(Prop::Eye, eyes[2]), 6, 3, 8);
        b.put(south_frame.with_bool(Prop::Eye, eyes[3]), 4, 3, 12);
        b.put(south_frame.with_bool(Prop::Eye, eyes[4]), 5, 3, 12);
        b.put(south_frame.with_bool(Prop::Eye, eyes[5]), 6, 3, 12);
        b.put(east_frame.with_bool(Prop::Eye, eyes[6]), 3, 3, 9);
        b.put(east_frame.with_bool(Prop::Eye, eyes[7]), 3, 3, 10);
        b.put(east_frame.with_bool(Prop::Eye, eyes[8]), 3, 3, 11);
        b.put(west_frame.with_bool(Prop::Eye, eyes[9]), 7, 3, 9);
        b.put(west_frame.with_bool(Prop::Eye, eyes[10]), 7, 3, 10);
        b.put(west_frame.with_bool(Prop::Eye, eyes[11]), 7, 3, 11);
        if all_eyes {
            let portal = st!("end_portal");
            b.put(portal, 4, 3, 9);
            b.put(portal, 5, 3, 9);
            b.put(portal, 6, 3, 9);
            b.put(portal, 4, 3, 10);
            b.put(portal, 5, 3, 10);
            b.put(portal, 6, 3, 10);
            b.put(portal, 4, 3, 11);
            b.put(portal, 5, 3, 11);
            b.put(portal, 6, 3, 11);
        }
        if b.inside(5, 3, 6) {
            b.spawner(entity::SILVERFISH, 5, 3, 6);
        }
    }

    fn prison_hall(&self, b: &mut Brush) {
        b.mix_over(STONE, [0, 0, 0, 8, 4, 10]);
        door(b, self.door, 1, 1, 0);
        b.fill(st!("cave_air"), [1, 1, 10, 3, 3, 10]);
        b.mix(STONE, [4, 1, 1, 4, 3, 1]);
        b.mix(STONE, [4, 1, 3, 4, 3, 3]);
        b.mix(STONE, [4, 1, 7, 4, 3, 7]);
        b.mix(STONE, [4, 1, 9, 4, 3, 9]);
        for y in 1..=3 {
            b.put(st!("iron_bars[north=true,south=true]"), 4, y, 4);
            b.put(st!("iron_bars[north=true,south=true,east=true]"), 4, y, 5);
            b.put(st!("iron_bars[north=true,south=true]"), 4, y, 6);
            b.put(st!("iron_bars[west=true,east=true]"), 5, y, 5);
            b.put(st!("iron_bars[west=true,east=true]"), 6, y, 5);
            b.put(st!("iron_bars[west=true,east=true]"), 7, y, 5);
        }
        b.put(st!("iron_bars[north=true,south=true]"), 4, 3, 2);
        b.put(st!("iron_bars[north=true,south=true]"), 4, 3, 8);
        let door_bottom = st!("iron_door[facing=west]");
        let door_top = st!("iron_door[facing=west,half=upper]");
        b.put(door_bottom, 4, 1, 2);
        b.put(door_top, 4, 2, 2);
        b.put(door_bottom, 4, 1, 8);
        b.put(door_top, 4, 2, 8);
    }

    fn room_crossing(&self, b: &mut Brush, look: i32) {
        b.mix_over(STONE, [0, 0, 0, 10, 6, 10]);
        door(b, self.door, 4, 1, 0);
        b.fill(st!("cave_air"), [4, 1, 10, 6, 3, 10]);
        b.fill(st!("cave_air"), [0, 1, 4, 0, 3, 6]);
        b.fill(st!("cave_air"), [10, 1, 4, 10, 3, 6]);
        match look {
            0 => {
            b.put(st!("stone_bricks"), 5, 1, 5);
            b.put(st!("stone_bricks"), 5, 2, 5);
            b.put(st!("stone_bricks"), 5, 3, 5);
            b.put(st!("wall_torch[facing=west]"), 4, 3, 5);
            b.put(st!("wall_torch[facing=east]"), 6, 3, 5);
            b.put(st!("wall_torch[facing=south]"), 5, 3, 4);
            b.put(st!("wall_torch[facing=north]"), 5, 3, 6);
            b.put(st!("smooth_stone_slab"), 4, 1, 4);
            b.put(st!("smooth_stone_slab"), 4, 1, 5);
            b.put(st!("smooth_stone_slab"), 4, 1, 6);
            b.put(st!("smooth_stone_slab"), 6, 1, 4);
            b.put(st!("smooth_stone_slab"), 6, 1, 5);
            b.put(st!("smooth_stone_slab"), 6, 1, 6);
            b.put(st!("smooth_stone_slab"), 5, 1, 4);
            b.put(st!("smooth_stone_slab"), 5, 1, 6);
            }
            1 => {
            for i in 0..5 {
                b.put(st!("stone_bricks"), 3, 1, 3 + i);
                b.put(st!("stone_bricks"), 7, 1, 3 + i);
                b.put(st!("stone_bricks"), 3 + i, 1, 3);
                b.put(st!("stone_bricks"), 3 + i, 1, 7);
            }
            b.put(st!("stone_bricks"), 5, 1, 5);
            b.put(st!("stone_bricks"), 5, 2, 5);
            b.put(st!("stone_bricks"), 5, 3, 5);
            b.put(st!("water"), 5, 4, 5);
            }
            2 => {
            for z in 1..=9 {
                b.put(st!("cobblestone"), 1, 3, z);
                b.put(st!("cobblestone"), 9, 3, z);
            }
            for x in 1..=9 {
                b.put(st!("cobblestone"), x, 3, 1);
                b.put(st!("cobblestone"), x, 3, 9);
            }
            b.put(st!("cobblestone"), 5, 1, 4);
            b.put(st!("cobblestone"), 5, 1, 6);
            b.put(st!("cobblestone"), 5, 3, 4);
            b.put(st!("cobblestone"), 5, 3, 6);
            b.put(st!("cobblestone"), 4, 1, 5);
            b.put(st!("cobblestone"), 6, 1, 5);
            b.put(st!("cobblestone"), 4, 3, 5);
            b.put(st!("cobblestone"), 6, 3, 5);
            for y in 1..=3 {
                b.put(st!("cobblestone"), 4, y, 4);
                b.put(st!("cobblestone"), 6, y, 4);
                b.put(st!("cobblestone"), 4, y, 6);
                b.put(st!("cobblestone"), 6, y, 6);
            }
            b.put(st!("wall_torch"), 5, 3, 5);
            for z in 2..=8 {
                b.put(st!("oak_planks"), 2, 3, z);
                b.put(st!("oak_planks"), 3, 3, z);
                if z <= 3 || z >= 7 {
                    b.put(st!("oak_planks"), 4, 3, z);
                    b.put(st!("oak_planks"), 5, 3, z);
                    b.put(st!("oak_planks"), 6, 3, z);
                }
                b.put(st!("oak_planks"), 7, 3, z);
                b.put(st!("oak_planks"), 8, 3, z);
            }
            let ladder = st!("ladder[facing=west]");
            b.put(ladder, 9, 1, 3);
            b.put(ladder, 9, 2, 3);
            b.put(ladder, 9, 3, 3);
            b.chest("chests/stronghold_crossing", 3, 4, 8);
            }
            _ => {}
        }
    }

    fn stairs_down(&self, b: &mut Brush) {
        b.mix_over(STONE, [0, 0, 0, 4, 10, 4]);
        door(b, self.door, 1, 7, 0);
        door(b, Door::Open, 1, 1, 4);
        b.put(st!("stone_bricks"), 2, 6, 1);
        b.put(st!("stone_bricks"), 1, 5, 1);
        b.put(st!("smooth_stone_slab"), 1, 6, 1);
        b.put(st!("stone_bricks"), 1, 5, 2);
        b.put(st!("stone_bricks"), 1, 4, 3);
        b.put(st!("smooth_stone_slab"), 1, 5, 3);
        b.put(st!("stone_bricks"), 2, 4, 3);
        b.put(st!("stone_bricks"), 3, 3, 3);
        b.put(st!("smooth_stone_slab"), 3, 4, 3);
        b.put(st!("stone_bricks"), 3, 3, 2);
        b.put(st!("stone_bricks"), 3, 2, 1);
        b.put(st!("smooth_stone_slab"), 3, 3, 1);
        b.put(st!("stone_bricks"), 2, 2, 1);
        b.put(st!("stone_bricks"), 1, 1, 1);
        b.put(st!("smooth_stone_slab"), 1, 2, 1);
        b.put(st!("stone_bricks"), 1, 1, 2);
        b.put(st!("smooth_stone_slab"), 1, 1, 3);
    }

    fn straight(&self, b: &mut Brush, left_child: bool, right_child: bool) {
        b.mix_over(STONE, [0, 0, 0, 4, 4, 6]);
        door(b, self.door, 1, 1, 0);
        door(b, Door::Open, 1, 1, 6);
        let east_torch = st!("wall_torch[facing=east]");
        let west_torch = st!("wall_torch[facing=west]");
        b.maybe(0.1, east_torch, 1, 2, 1);
        b.maybe(0.1, west_torch, 3, 2, 1);
        b.maybe(0.1, east_torch, 1, 2, 5);
        b.maybe(0.1, west_torch, 3, 2, 5);
        if left_child {
            b.fill(st!("cave_air"), [0, 1, 2, 0, 3, 4]);
        }
        if right_child {
            b.fill(st!("cave_air"), [4, 1, 2, 4, 3, 4]);
        }
    }

    fn straight_stairs_down(&self, b: &mut Brush) {
        b.mix_over(STONE, [0, 0, 0, 4, 10, 7]);
        door(b, self.door, 1, 7, 0);
        door(b, Door::Open, 1, 1, 7);
        let stairs = st!("cobblestone_stairs[facing=south]");
        for i in 0..6 {
            b.put(stairs, 1, 6 - i, 1 + i);
            b.put(stairs, 2, 6 - i, 1 + i);
            b.put(stairs, 3, 6 - i, 1 + i);
            if i < 5 {
                b.put(st!("stone_bricks"), 1, 5 - i, 1 + i);
                b.put(st!("stone_bricks"), 2, 5 - i, 1 + i);
                b.put(st!("stone_bricks"), 3, 5 - i, 1 + i);
            }
        }
    }

    fn filler_corridor(&self, b: &mut Brush, steps: i32) {
        for i in 0..steps {
            b.put(st!("stone_bricks"), 0, 0, i);
            b.put(st!("stone_bricks"), 1, 0, i);
            b.put(st!("stone_bricks"), 2, 0, i);
            b.put(st!("stone_bricks"), 3, 0, i);
            b.put(st!("stone_bricks"), 4, 0, i);
            for y in 1..=3 {
                b.put(st!("stone_bricks"), 0, y, i);
                b.put(st!("cave_air"), 1, y, i);
                b.put(st!("cave_air"), 2, y, i);
                b.put(st!("cave_air"), 3, y, i);
                b.put(st!("stone_bricks"), 4, y, i);
            }
            b.put(st!("stone_bricks"), 0, 4, i);
            b.put(st!("stone_bricks"), 1, 4, i);
            b.put(st!("stone_bricks"), 2, 4, i);
            b.put(st!("stone_bricks"), 3, 4, i);
            b.put(st!("stone_bricks"), 4, 4, i);
        }
    }
}
