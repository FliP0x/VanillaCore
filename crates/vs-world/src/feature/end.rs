//! What stands in the End.

use super::shuffle;
use crate::blocks::connect;
use crate::block_entity::Data;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::world::World;
use vs_data::ids::{BlockTag as T, Prop, block};
use vs_data::{AIR, State, default_state};
use vs_math::random::{LegacyRandom, RandomSource};
use vs_net::nbt::Compound;

const SET: u32 = flag::NEIGHBORS | flag::CLIENTS;

/// One of the ten pillars around the exit.
#[derive(Clone, Copy, Debug)]
pub struct Spike {
    pub x: i32,
    pub z: i32,
    pub radius: i32,
    pub height: i32,
    /// Whether iron bars protect the crystal.
    pub guarded: bool,
}

/// `getSpikesForLevel`. The same for all time in one world.
pub fn all_spikes(seed: i64) -> [Spike; 10] {
    let key = LegacyRandom::new(seed).next_long() & 65535;
    let mut sizes: [i32; 10] = std::array::from_fn(|i| i as i32);
    shuffle(&mut sizes, &mut LegacyRandom::new(key));
    std::array::from_fn(|i| {
        let turn = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 10.0 * i as f64);
        let n = sizes[i];
        Spike {
            x: (42.0 * vs_math::java::cos(turn)).floor() as i32,
            z: (42.0 * vs_math::java::sin(turn)).floor() as i32,
            radius: 2 + n / 3,
            height: 76 + n * 3,
            guarded: n == 1 || n == 2,
        }
    })
}

pub fn spikes(w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
    for s in all_spikes(w.env.seed) {
        if BlockPos::new(s.x, 0, s.z).chunk() == p.chunk() {
            let turn = r.next_float() * 360.0;
            spike(w, &s, turn, None);
        }
    }
    true
}

/// Builds one pillar with its crystal.
pub fn spike(w: &mut World, s: &Spike, turn: f32, beam: Option<BlockPos>) {
    let n = s.radius;
    for z in -n..=n {
        for y in w.low()..=s.height + 10 {
            for x in -n..=n {
                let q = BlockPos::new(s.x + x, y, s.z + z);
                if x * x + z * z <= n * n + 1 && y < s.height {
                    w.set(q, default_state(block::OBSIDIAN), SET);
                } else if y > 65 {
                    w.set(q, AIR, SET);
                }
            }
        }
    }
    let top = BlockPos::new(s.x, s.height, s.z);
    if s.guarded {
        for x in -2i32..=2 {
            for z in -2i32..=2 {
                for y in 0..=3 {
                    if x.abs() != 2 && z.abs() != 2 && y != 3 {
                        continue;
                    }
                    let (ex, ez) = (x.abs() == 2 || y == 3, z.abs() == 2 || y == 3);
                    let bars = default_state(block::IRON_BARS)
                        .with_bool(Prop::North, ex && z != -2)
                        .with_bool(Prop::South, ex && z != 2)
                        .with_bool(Prop::West, ez && x != -2)
                        .with_bool(Prop::East, ez && x != 2);
                    w.set(top.add(x, y, z), bars, SET);
                }
            }
        }
    }
    w.crystal([s.x as f64 + 0.5, s.height as f64 + 1.0, s.z as f64 + 0.5], turn, beam);
    w.set(top, default_state(block::BEDROCK), SET);
    w.set(top.rel(Dir::Up), default_state(block::FIRE), SET);
}

impl World {
    /// Puts an End crystal on a pillar.
    fn crystal(&mut self, at: [f64; 3], turn: f32, beam: Option<BlockPos>) {
        if self.making.is_none() {
            let id = crate::entity::vehicle::place_crystal(self, at, true);
            self.with_entity(id, |_, e| {
                (e.yaw, e.flags.invulnerable) = (turn, beam.is_some());
                crate::entity::vehicle::beam(e, beam);
            });
            return;
        }
        self.born(Compound::new().with("id", "minecraft:end_crystal").with("ShowBottom", true), at, turn);
    }
}

/// The way out in the middle, with `p` in the centre of its rim. It is open once the dragon is dead.
pub fn podium(w: &mut World, p: BlockPos, open: bool) {
    let mut put = |q: BlockPos, b: u16, clear: bool| {
        if clear && w.get(q).is(b) {
            return;
        }
        if clear {
            w.destroy(q, true);
        }
        w.set(q, default_state(b), SET);
    };
    for (x, y, z) in (-4i32..=4).flat_map(|z| (-1i32..=3).flat_map(move |y| (-4i32..=4).map(move |x| (x, y, z)))) {
        let far = x * x + y * y + z * z;
        if far > 12 {
            continue;
        }
        let (what, clear) = match (y, far <= 6) {
            (-1, true) | (0, false) => (block::BEDROCK, false),
            (-1, false) => (block::END_STONE, open),
            (0, true) if open => (block::END_PORTAL, true),
            (0, true) => (block::AIR, false),
            _ => (block::AIR, open),
        };
        put(p.add(x, y, z), what, clear);
    }
    for y in 0..4 {
        put(p.add(0, y, 0), block::BEDROCK, false);
    }
    for d in Dir::HORIZONTAL {
        w.set(p.add(0, 2, 0).rel(d), default_state(block::WALL_TORCH).with(Prop::Facing, d.id()), SET);
    }
}

/// Where players arrive.
pub fn platform(w: &mut World, p: BlockPos) -> bool {
    for z in -2..=2 {
        for x in -2..=2 {
            for y in -1..3 {
                let q = p.add(x, y, z);
                let b = if y == -1 { block::OBSIDIAN } else { block::AIR };
                if !w.get(q).is(b) {
                    if w.making.is_none() {
                        w.destroy(q, true);
                    }
                    w.set(q, default_state(b), SET);
                }
            }
        }
    }
    true
}

pub fn gateway(w: &mut World, p: BlockPos, exit: Option<BlockPos>, exact: bool) -> bool {
    for (x, y, z) in (-1..=1).flat_map(|z| (-2..=2).flat_map(move |y: i32| (-1..=1).map(move |x| (x, y, z)))) {
        let b = match (x == 0, y, z == 0) {
            (true, 0, true) => block::END_GATEWAY,
            (true, -2 | 2, true) => block::BEDROCK,
            (true, -1 | 1, _) | (_, -1 | 1, true) => block::BEDROCK,
            _ => block::AIR,
        };
        w.set(p.add(x, y, z), default_state(b), SET);
    }
    if let (Some(exit), Some(e)) = (exit, w.block_entity(p))
        && let Data::Gateway(g) = &mut e.data
    {
        (g.exit, g.exact) = (Some(exit), exact);
    }
    true
}

pub fn island(w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
    let mut size = r.next_int_bounded(3) as f32 + 4.0;
    let mut y = 0;
    while size > 0.5 {
        for x in (-size).floor() as i32..=size.ceil() as i32 {
            for z in (-size).floor() as i32..=size.ceil() as i32 {
                if (x * x + z * z) as f32 <= (size + 1.0) * (size + 1.0) {
                    w.set(p.add(x, y, z), default_state(block::END_STONE), SET);
                }
            }
        }
        size -= r.next_int_bounded(2) as f32 + 0.5;
        y -= 1;
    }
    true
}

pub fn chorus(w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
    if !w.get(p).is_air() || !w.get(p.rel(Dir::Down)).tag(T::SupportsChorusPlant) {
        return false;
    }
    join(w, p);
    stem(w, r, p, p, 0);
    true
}

/// A plant block that reaches out to its neighbours.
fn join(w: &mut World, p: BlockPos) {
    let s = connect::chorus(w, default_state(block::CHORUS_PLANT), p);
    w.set(p, s, flag::CLIENTS);
}

fn stem(w: &mut World, r: &mut impl RandomSource, p: BlockPos, start: BlockPos, depth: i32) {
    let alone = |w: &World, q: BlockPos, but: Option<Dir>| Dir::HORIZONTAL.iter().all(|d| Some(*d) == but || w.get(q.rel(*d)).is_air());
    let tall = r.next_int_bounded(4) + 1 + (depth == 0) as i32;
    for i in 1..=tall {
        let q = p.add(0, i, 0);
        if !alone(w, q, None) {
            return;
        }
        join(w, q);
        join(w, q.rel(Dir::Down));
    }
    let mut branched = false;
    if depth < 4 {
        for _ in 0..r.next_int_bounded(4) + (depth == 0) as i32 {
            let d = Dir::HORIZONTAL[r.next_int_bounded(4) as usize];
            let from = p.add(0, tall, 0);
            let q = from.rel(d);
            let near = (q.x - start.x).abs() < 8 && (q.z - start.z).abs() < 8;
            if near && w.get(q).is_air() && w.get(q.rel(Dir::Down)).is_air() && alone(w, q, Some(d.opposite())) {
                branched = true;
                join(w, q);
                join(w, from);
                stem(w, r, q, start, depth + 1);
            }
        }
    }
    if !branched {
        let flower: State = default_state(block::CHORUS_FLOWER);
        w.set(p.add(0, tall, 0), flower.with(Prop::Age, 5), flag::CLIENTS);
    }
}
