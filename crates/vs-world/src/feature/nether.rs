//! What grows and stands in the Nether.

use super::provider::{block_set, state};
use super::{Count, Files, Placed, Provider, Test, int, num};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::world::World;
use serde_json::Value as Json;
use vs_data::ids::block;
use vs_data::{DataError, State};
use vs_math::random::RandomSource;

/// Places of a box, those closest to the middle first. Mojang's order.
pub fn by_distance([rx, ry, rz]: [i32; 3], most: i32) -> impl Iterator<Item = [i32; 3]> {
    (0..=most.min(rx + ry + rz)).flat_map(move |far| {
        let wide = rx.min(far);
        (-wide..=wide).flat_map(move |x| {
            let high = ry.min(far - x.abs());
            (-high..=high).flat_map(move |y| {
                let z = far - x.abs() - y.abs();
                let n = if z > rz { 0 } else if z == 0 { 1 } else { 2 };
                [z, -z].into_iter().take(n).map(move |z| [x, y, z])
            })
        })
    })
}

/// Hangs from a block and spreads to places with exactly one neighbour, like glowstone.
pub struct Spread {
    what: Provider,
    joins: Vec<bool>,
    room: Test,
    tries: Count,
    wide: Count,
    high: Count,
}

impl Spread {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        Ok(Self {
            what: f.provider(&j["block"])?,
            joins: block_set(&j["accepted_neighbors"]),
            room: Test::read(&j["can_replace"]),
            tries: Count::read(&j["attempts"]),
            wide: Count::read(&j["xz_offset"]),
            high: Count::read(&j["y_offset"]),
        })
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let s = self.what.pick(w, r, p);
        w.set(p, s, flag::CLIENTS);
        for _ in 0..self.tries.pick(r) {
            let (x, y) = (self.wide.pick(r), self.high.pick(r));
            let q = p.add(x, y, self.wide.pick(r));
            if self.room.holds(w, q) && Dir::ALL.iter().filter(|d| self.joins[w.get(q.rel(**d)).block() as usize]).take(2).count() == 1 {
                let s = self.what.pick(w, r, q);
                w.set(q, s, flag::CLIENTS);
            }
        }
        true
    }
}

/// A pool of lava with a rim of magma.
pub struct Delta {
    inside: State,
    rim: State,
    size: Count,
    rim_size: Count,
}

impl Delta {
    pub fn read(j: &Json) -> Self {
        Self { inside: state(&j["contents"]), rim: state(&j["rim"]), size: Count::read(&j["size"]), rim_size: Count::read(&j["rim_size"]) }
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let has_rim = r.next_double() < 0.9;
        let mut rim = || if has_rim { self.rim_size.pick(r) } else { 0 };
        let (rx, rz) = (rim(), rim());
        let (x, z) = (self.size.pick(r), self.size.pick(r));
        let mut any = false;
        for [dx, _, dz] in by_distance([x, 0, z], x.max(z)) {
            let q = p.add(dx, 0, dz);
            if !self.clear(w, q) {
                continue;
            }
            if rx != 0 && rz != 0 {
                any = true;
                w.set(q, self.rim, flag::NEIGHBORS | flag::CLIENTS);
            }
            let q = q.add(rx, 0, rz);
            if self.clear(w, q) {
                any = true;
                w.set(q, self.inside, flag::NEIGHBORS | flag::CLIENTS);
            }
        }
        any
    }

    fn clear(&self, w: &World, p: BlockPos) -> bool {
        let s = w.get(p);
        let stays = [
            self.inside.block(),
            block::BEDROCK,
            block::NETHER_BRICKS,
            block::NETHER_BRICK_FENCE,
            block::NETHER_BRICK_STAIRS,
            block::NETHER_WART,
            block::CHEST,
            block::SPAWNER,
        ];
        !stays.contains(&s.block()) && Dir::ALL.iter().all(|d| w.get(p.rel(*d)).is_air() == (*d == Dir::Up))
    }
}

/// Turns a lump of one rock into another.
pub fn blobs(w: &mut World, r: &mut impl RandomSource, p: BlockPos, from: u16, to: State, radius: &Count) -> bool {
    let mut c = BlockPos::new(p.x, p.y.clamp(w.low() + 1, w.high() - 1), p.z);
    while !w.get(c).is(from) {
        c = c.rel(Dir::Down);
        if c.y <= w.low() + 1 {
            return false;
        }
    }
    if c.y <= w.low() + 1 {
        return false;
    }
    let size = [0; 3].map(|_| radius.pick(r));
    let mut any = false;
    for [x, y, z] in by_distance(size, size.into_iter().max().unwrap_or(0)) {
        let q = c.add(x, y, z);
        if w.get(q).is(from) {
            w.set(q, to, flag::NEIGHBORS | flag::CLIENTS);
            any = true;
        }
    }
    any
}

pub struct Pillar {
    what: Provider,
    room: Test,
    way: Dir,
    goes_on: f32,
    cap: Option<Placed>,
}

impl Pillar {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        let cap = &j["cap_feature"];
        Ok(Self {
            what: f.provider(&j["block"])?,
            room: Test::read(&j["can_replace"]),
            way: super::provider::direction(&j["direction"]),
            goes_on: num(j, "chance_to_continue", 1.0),
            cap: if cap.is_null() { None } else { Some(f.placed(cap)?) },
        })
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, mut p: BlockPos) -> bool {
        while self.room.holds(w, p) && r.next_float() < self.goes_on && w.inside(p.y) {
            let s = self.what.pick(w, r, p);
            w.set(p, s, flag::CLIENTS);
            p = p.rel(self.way);
        }
        if let Some(c) = &self.cap {
            c.place(w, r, p.rel(self.way.opposite()));
        }
        true
    }
}

/// A square with holes, laid over the ground below.
pub struct Patchy {
    what: Provider,
    through: Test,
    size: Count,
    most: i32,
}

impl Patchy {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        Ok(Self { what: f.provider(&j["block"])?, through: Test::read(&j["project_through"]), size: Count::read(&j["size"]), most: int(j, "max_projection_height", 0) })
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let n = self.size.pick(r);
        let bound = n * n + 1;
        for x in -n..=n {
            for z in -n..=n {
                if r.next_int_bounded(bound) >= bound - x.abs() * z.abs() {
                    continue;
                }
                let mut q = p.add(x, 0, z);
                let mut left = self.most;
                while self.through.holds(w, q.rel(Dir::Down)) {
                    q = q.rel(Dir::Down);
                    left -= 1;
                    if left <= 0 {
                        break;
                    }
                }
                if let Some(s) = self.what.maybe(w, r, q) {
                    w.set(q, s, flag::CLIENTS);
                }
            }
        }
        true
    }
}

/// Columns of basalt, lower at the edge of the group.
pub struct Columns {
    what: Provider,
    through: Test,
    room: Test,
    not_on: Vec<bool>,
    reach: Count,
    count: Count,
    wide: Count,
    height: Count,
}

impl Columns {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        Ok(Self {
            what: f.provider(&j["block"])?,
            through: Test::read(&j["continue_through"]),
            room: Test::read(&j["can_replace"]),
            not_on: block_set(&j["cannot_place_on"]),
            reach: Count::read(&j["cluster_reach"]),
            count: Count::read(&j["column_count"]),
            wide: Count::read(&j["column_reach"]),
            height: Count::read(&j["height"]),
        })
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        if !self.stands(w, p) {
            return false;
        }
        let tall = self.height.pick(r);
        let reach = tall.min(self.reach.pick(r));
        let mut any = false;
        for _ in 0..self.count.pick(r) {
            let x = r.next_int_bounded(2 * reach + 1) - reach;
            r.next_int_bounded(1);
            let z = r.next_int_bounded(2 * reach + 1) - reach;
            let left = tall - x.abs() - z.abs();
            if left >= 0 {
                let wide = self.wide.pick(r);
                any |= self.column(w, r, p.add(x, 0, z), left, wide);
            }
        }
        any
    }

    fn column(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos, tall: i32, reach: i32) -> bool {
        let mut any = false;
        for z in -reach..=reach {
            for x in -reach..=reach {
                let (q, far) = (p.add(x, 0, z), x.abs() + z.abs());
                let start = if self.room.holds(w, q) { self.surface(w, q, far) } else { self.air(w, q, far) };
                let Some(mut q) = start else { continue };
                for _ in 0..=tall - far / 2 {
                    if self.room.holds(w, q) {
                        let s = self.what.pick(w, r, q);
                        w.set(q, s, flag::NEIGHBORS | flag::CLIENTS);
                        any = true;
                    } else if !self.through.holds(w, q) {
                        break;
                    }
                    q = q.rel(Dir::Up);
                }
            }
        }
        any
    }

    fn stands(&self, w: &World, p: BlockPos) -> bool {
        let below = w.get(p.rel(Dir::Down));
        self.room.holds(w, p) && !below.is_air() && !self.not_on[below.block() as usize]
    }

    fn surface(&self, w: &World, p: BlockPos, most: i32) -> Option<BlockPos> {
        (0..most).map(|i| p.add(0, -i, 0)).take_while(|q| q.y > w.low() + 1).find(|q| self.stands(w, *q))
    }

    fn air(&self, w: &World, p: BlockPos, most: i32) -> Option<BlockPos> {
        for q in (0..most).map(|i| p.add(0, i, 0)).take_while(|q| q.y < w.high()) {
            let s = w.get(q);
            if self.not_on[s.block() as usize] {
                return None;
            }
            if s.is_air() {
                return Some(q);
            }
        }
        None
    }
}
