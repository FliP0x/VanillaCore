//! Temples of the jungle and the desert.

use super::paint::{Brush, random_way, st, standing};
use super::small::{lift, settle};
use super::{Area, Part, Piece, Plan, Site, Start};
use crate::block_entity::Data;
use crate::pos::{BlockPos, Dir, MAX_Y, PosExt};
use crate::update::flag;
use crate::world::World;
use vs_data::ids::block;
use vs_data::{State, default_state};
use vs_gen::temperature::SEA_LEVEL;
use vs_math::random::{LegacyRandom, RandomSource, WorldgenRandom};

fn site(p: &mut Plan, wide: i32, deep: i32) -> Option<[i32; 3]> {
    let (x, z) = (p.chunk.x * 16, p.chunk.z * 16);
    p.on_top(false)?;
    // Not where a corner would be in the sea.
    (*p.corners(x, wide, z, deep).iter().min()? >= SEA_LEVEL).then_some([x, 64, z])
}

struct Jungle(Dir);

pub fn jungle(p: &mut Plan) -> Option<Vec<Piece>> {
    let at = site(p, 12, 15)?;
    let way = random_way(&mut p.r);
    Some(vec![Piece::new(standing(at, [12, 10, 15], way), Jungle(way))])
}

/// Cobblestone, mostly mossy.
fn moss(r: &mut WorldgenRandom, _: bool) -> State {
    default_state(if r.next_float() < 0.4 { block::COBBLESTONE } else { block::MOSSY_COBBLESTONE })
}

const MOSS: super::paint::Pick = moss;

impl Part for Jungle {
    fn place(&self, s: &mut Site, area: &Area) {
        let own = settle(s, area);
        let b = &mut Brush::new(s, own, Some(self.0));
        b.mix(MOSS, [0, -4, 0, 11, 0, 14]);
        b.mix(MOSS, [2, 1, 2, 9, 2, 2]);
        b.mix(MOSS, [2, 1, 12, 9, 2, 12]);
        b.mix(MOSS, [2, 1, 3, 2, 2, 11]);
        b.mix(MOSS, [9, 1, 3, 9, 2, 11]);
        b.mix(MOSS, [1, 3, 1, 10, 6, 1]);
        b.mix(MOSS, [1, 3, 13, 10, 6, 13]);
        b.mix(MOSS, [1, 3, 2, 1, 6, 12]);
        b.mix(MOSS, [10, 3, 2, 10, 6, 12]);
        b.mix(MOSS, [2, 3, 2, 9, 3, 12]);
        b.mix(MOSS, [2, 6, 2, 9, 6, 12]);
        b.mix(MOSS, [3, 7, 3, 8, 7, 11]);
        b.mix(MOSS, [4, 8, 4, 7, 8, 10]);
        b.clear([3, 1, 3, 8, 2, 11]);
        b.clear([4, 3, 6, 7, 3, 9]);
        b.clear([2, 4, 2, 9, 5, 12]);
        b.clear([4, 6, 5, 7, 6, 9]);
        b.clear([5, 7, 6, 6, 7, 8]);
        b.clear([5, 1, 2, 6, 2, 2]);
        b.clear([5, 2, 12, 6, 2, 12]);
        b.clear([5, 5, 1, 6, 5, 1]);
        b.clear([5, 5, 13, 6, 5, 13]);
        b.put(st!("air"), 1, 5, 5);
        b.put(st!("air"), 10, 5, 5);
        b.put(st!("air"), 1, 5, 9);
        b.put(st!("air"), 10, 5, 9);
        for z in (0..=14).step_by(14) {
            b.mix(MOSS, [2, 4, z, 2, 5, z]);
            b.mix(MOSS, [4, 4, z, 4, 5, z]);
            b.mix(MOSS, [7, 4, z, 7, 5, z]);
            b.mix(MOSS, [9, 4, z, 9, 5, z]);
        }
        b.mix(MOSS, [5, 6, 0, 6, 6, 0]);
        for x in (0..=11).step_by(11) {
            for z in (2..=12).step_by(2) {
                b.mix(MOSS, [x, 4, z, x, 5, z]);
            }
            b.mix(MOSS, [x, 6, 5, x, 6, 5]);
            b.mix(MOSS, [x, 6, 9, x, 6, 9]);
        }
        b.mix(MOSS, [2, 7, 2, 2, 9, 2]);
        b.mix(MOSS, [9, 7, 2, 9, 9, 2]);
        b.mix(MOSS, [2, 7, 12, 2, 9, 12]);
        b.mix(MOSS, [9, 7, 12, 9, 9, 12]);
        b.mix(MOSS, [4, 9, 4, 4, 9, 4]);
        b.mix(MOSS, [7, 9, 4, 7, 9, 4]);
        b.mix(MOSS, [4, 9, 10, 4, 9, 10]);
        b.mix(MOSS, [7, 9, 10, 7, 9, 10]);
        b.mix(MOSS, [5, 9, 7, 6, 9, 7]);
        let east_stairs = st!("cobblestone_stairs[facing=east]");
        let west_stairs = st!("cobblestone_stairs[facing=west]");
        let south_stairs = st!("cobblestone_stairs[facing=south]");
        let north_stairs = st!("cobblestone_stairs[facing=north]");
        b.put(north_stairs, 5, 9, 6);
        b.put(north_stairs, 6, 9, 6);
        b.put(south_stairs, 5, 9, 8);
        b.put(south_stairs, 6, 9, 8);
        b.put(north_stairs, 4, 0, 0);
        b.put(north_stairs, 5, 0, 0);
        b.put(north_stairs, 6, 0, 0);
        b.put(north_stairs, 7, 0, 0);
        b.put(north_stairs, 4, 1, 8);
        b.put(north_stairs, 4, 2, 9);
        b.put(north_stairs, 4, 3, 10);
        b.put(north_stairs, 7, 1, 8);
        b.put(north_stairs, 7, 2, 9);
        b.put(north_stairs, 7, 3, 10);
        b.mix(MOSS, [4, 1, 9, 4, 1, 9]);
        b.mix(MOSS, [7, 1, 9, 7, 1, 9]);
        b.mix(MOSS, [4, 1, 10, 7, 2, 10]);
        b.mix(MOSS, [5, 4, 5, 6, 4, 5]);
        b.put(east_stairs, 4, 4, 5);
        b.put(west_stairs, 7, 4, 5);
        for i in 0..4 {
            b.put(south_stairs, 5, 0 - i, 6 + i);
            b.put(south_stairs, 6, 0 - i, 6 + i);
            b.clear([5, 0 - i, 7 + i, 6, 0 - i, 9 + i]);
        }
        b.clear([1, -3, 12, 10, -1, 13]);
        b.clear([1, -3, 1, 3, -1, 13]);
        b.clear([1, -3, 1, 9, -1, 5]);
        for z in (1..=13).step_by(2) {
            b.mix(MOSS, [1, -3, z, 1, -2, z]);
        }
        for z in (2..=12).step_by(2) {
            b.mix(MOSS, [1, -1, z, 3, -1, z]);
        }
        b.mix(MOSS, [2, -2, 1, 5, -2, 1]);
        b.mix(MOSS, [7, -2, 1, 9, -2, 1]);
        b.mix(MOSS, [6, -3, 1, 6, -3, 1]);
        b.mix(MOSS, [6, -1, 1, 6, -1, 1]);
        b.put(st!("tripwire_hook[facing=east,attached=true]"), 1, -3, 8);
        b.put(st!("tripwire_hook[facing=west,attached=true]"), 4, -3, 8);
        b.put(st!("tripwire[east=true,west=true,attached=true]"), 2, -3, 8);
        b.put(st!("tripwire[east=true,west=true,attached=true]"), 3, -3, 8);
        let redstone_wire_n_s = st!("redstone_wire[north=side,south=side]");
        b.put(redstone_wire_n_s, 5, -3, 7);
        b.put(redstone_wire_n_s, 5, -3, 6);
        b.put(redstone_wire_n_s, 5, -3, 5);
        b.put(redstone_wire_n_s, 5, -3, 4);
        b.put(redstone_wire_n_s, 5, -3, 3);
        b.put(redstone_wire_n_s, 5, -3, 2);
        b.put(st!("redstone_wire[north=side,west=side]"), 5, -3, 1);
        b.put(st!("redstone_wire[east=side,west=side]"), 4, -3, 1);
        b.put(st!("mossy_cobblestone"), 3, -3, 1);
        b.dispenser("chests/jungle_temple_dispenser", st!("dispenser[facing=north]"), 3, -2, 1);
        b.put(st!("vine[south=true]"), 3, -2, 2);
        b.put(st!("tripwire_hook[facing=north,attached=true]"), 7, -3, 1);
        b.put(st!("tripwire_hook[facing=south,attached=true]"), 7, -3, 5);
        b.put(st!("tripwire[north=true,south=true,attached=true]"), 7, -3, 2);
        b.put(st!("tripwire[north=true,south=true,attached=true]"), 7, -3, 3);
        b.put(st!("tripwire[north=true,south=true,attached=true]"), 7, -3, 4);
        b.put(st!("redstone_wire[east=side,west=side]"), 8, -3, 6);
        b.put(st!("redstone_wire[west=side,south=side]"), 9, -3, 6);
        b.put(st!("redstone_wire[north=side,south=up]"), 9, -3, 5);
        b.put(st!("mossy_cobblestone"), 9, -3, 4);
        b.put(redstone_wire_n_s, 9, -2, 4);
        b.dispenser("chests/jungle_temple_dispenser", st!("dispenser[facing=west]"), 9, -2, 3);
        b.put(st!("vine[east=true]"), 8, -1, 3);
        b.put(st!("vine[east=true]"), 8, -2, 3);
        b.chest("chests/jungle_temple", 8, -3, 3);
        b.put(st!("mossy_cobblestone"), 9, -3, 2);
        b.put(st!("mossy_cobblestone"), 8, -3, 1);
        b.put(st!("mossy_cobblestone"), 4, -3, 5);
        b.put(st!("mossy_cobblestone"), 5, -2, 5);
        b.put(st!("mossy_cobblestone"), 5, -1, 5);
        b.put(st!("mossy_cobblestone"), 6, -3, 5);
        b.put(st!("mossy_cobblestone"), 7, -2, 5);
        b.put(st!("mossy_cobblestone"), 7, -1, 5);
        b.put(st!("mossy_cobblestone"), 8, -3, 5);
        b.mix(MOSS, [9, -1, 1, 9, -1, 5]);
        b.clear([8, -3, 8, 10, -1, 10]);
        b.put(st!("chiseled_stone_bricks"), 8, -2, 11);
        b.put(st!("chiseled_stone_bricks"), 9, -2, 11);
        b.put(st!("chiseled_stone_bricks"), 10, -2, 11);
        let lever = st!("lever[facing=north,face=wall]");
        b.put(lever, 8, -2, 12);
        b.put(lever, 9, -2, 12);
        b.put(lever, 10, -2, 12);
        b.mix(MOSS, [8, -3, 8, 8, -3, 10]);
        b.mix(MOSS, [10, -3, 8, 10, -3, 10]);
        b.put(st!("mossy_cobblestone"), 10, -2, 9);
        b.put(redstone_wire_n_s, 8, -2, 9);
        b.put(redstone_wire_n_s, 8, -2, 10);
        b.put(st!("redstone_wire[north=side,south=side,east=side,west=side]"), 10, -1, 9);
        b.put(st!("sticky_piston[facing=up]"), 9, -2, 8);
        b.put(st!("sticky_piston[facing=west]"), 10, -2, 8);
        b.put(st!("sticky_piston[facing=west]"), 10, -1, 8);
        b.put(st!("repeater[facing=north]"), 10, -2, 10);
        b.chest("chests/jungle_temple", 9, -3, 10);
    }
}

struct Desert(Dir);

pub fn desert(p: &mut Plan) -> Option<Vec<Piece>> {
    let at = site(p, 21, 21)?;
    let way = random_way(&mut p.r);
    Some(vec![Piece::new(standing(at, [21, 15, 21], way), Desert(way))])
}

impl Part for Desert {
    fn place(&self, s: &mut Site, area: &Area) {
        let sunk = s.r.next_int_bounded(3);
        let mut own = *area;
        if s.memory.lift(s.piece).is_none() {
            let mut low = MAX_Y;
            for z in own.low[2]..=own.high[2] {
                for x in own.low[0]..=own.high[0] {
                    low = low.min(s.w.ground_height(BlockPos::new(x, 0, z)));
                }
            }
            own = lift(s, area, low - sunk - own.low[1]);
        }
        let b = &mut Brush::new(s, own, Some(self.0));
        b.fill(st!("sandstone"), [0, -4, 0, 20, 0, 20]);
        for pos in 1..=9 {
            b.fill(st!("sandstone"), [pos, pos, pos, 20 - pos, pos, 20 - pos]);
            b.fill(st!("air"), [pos + 1, pos, pos + 1, 19 - pos, pos, 19 - pos]);
        }
        for x in 0..21 {
            for z in 0..21 {
                b.column(st!("sandstone"), x, -5, z);
            }
        }
        let north_stairs = st!("sandstone_stairs[facing=north]");
        let south_stairs = st!("sandstone_stairs[facing=south]");
        let east_stairs = st!("sandstone_stairs[facing=east]");
        let west_stairs = st!("sandstone_stairs[facing=west]");
        b.shell(st!("sandstone"), st!("air"), [0, 0, 0, 4, 9, 4]);
        b.fill(st!("sandstone"), [1, 10, 1, 3, 10, 3]);
        b.put(north_stairs, 2, 10, 0);
        b.put(south_stairs, 2, 10, 4);
        b.put(east_stairs, 0, 10, 2);
        b.put(west_stairs, 4, 10, 2);
        b.shell(st!("sandstone"), st!("air"), [16, 0, 0, 20, 9, 4]);
        b.fill(st!("sandstone"), [17, 10, 1, 19, 10, 3]);
        b.put(north_stairs, 18, 10, 0);
        b.put(south_stairs, 18, 10, 4);
        b.put(east_stairs, 16, 10, 2);
        b.put(west_stairs, 20, 10, 2);
        b.shell(st!("sandstone"), st!("air"), [8, 0, 0, 12, 4, 4]);
        b.fill(st!("air"), [9, 1, 0, 11, 3, 4]);
        b.put(st!("cut_sandstone"), 9, 1, 1);
        b.put(st!("cut_sandstone"), 9, 2, 1);
        b.put(st!("cut_sandstone"), 9, 3, 1);
        b.put(st!("cut_sandstone"), 10, 3, 1);
        b.put(st!("cut_sandstone"), 11, 3, 1);
        b.put(st!("cut_sandstone"), 11, 2, 1);
        b.put(st!("cut_sandstone"), 11, 1, 1);
        b.shell(st!("sandstone"), st!("air"), [4, 1, 1, 8, 3, 3]);
        b.fill(st!("air"), [4, 1, 2, 8, 2, 2]);
        b.shell(st!("sandstone"), st!("air"), [12, 1, 1, 16, 3, 3]);
        b.fill(st!("air"), [12, 1, 2, 16, 2, 2]);
        b.fill(st!("sandstone"), [5, 4, 5, 15, 4, 15]);
        b.fill(st!("air"), [9, 4, 9, 11, 4, 11]);
        b.fill(st!("cut_sandstone"), [8, 1, 8, 8, 3, 8]);
        b.fill(st!("cut_sandstone"), [12, 1, 8, 12, 3, 8]);
        b.fill(st!("cut_sandstone"), [8, 1, 12, 8, 3, 12]);
        b.fill(st!("cut_sandstone"), [12, 1, 12, 12, 3, 12]);
        b.fill(st!("sandstone"), [1, 1, 5, 4, 4, 11]);
        b.fill(st!("sandstone"), [16, 1, 5, 19, 4, 11]);
        b.fill(st!("sandstone"), [6, 7, 9, 6, 7, 11]);
        b.fill(st!("sandstone"), [14, 7, 9, 14, 7, 11]);
        b.fill(st!("cut_sandstone"), [5, 5, 9, 5, 7, 11]);
        b.fill(st!("cut_sandstone"), [15, 5, 9, 15, 7, 11]);
        b.put(st!("air"), 5, 5, 10);
        b.put(st!("air"), 5, 6, 10);
        b.put(st!("air"), 6, 6, 10);
        b.put(st!("air"), 15, 5, 10);
        b.put(st!("air"), 15, 6, 10);
        b.put(st!("air"), 14, 6, 10);
        b.fill(st!("air"), [2, 4, 4, 2, 6, 4]);
        b.fill(st!("air"), [18, 4, 4, 18, 6, 4]);
        b.put(north_stairs, 2, 4, 5);
        b.put(north_stairs, 2, 3, 4);
        b.put(north_stairs, 18, 4, 5);
        b.put(north_stairs, 18, 3, 4);
        b.fill(st!("sandstone"), [1, 1, 3, 2, 2, 3]);
        b.fill(st!("sandstone"), [18, 1, 3, 19, 2, 3]);
        b.put(st!("sandstone"), 1, 1, 2);
        b.put(st!("sandstone"), 19, 1, 2);
        b.put(st!("sandstone_slab"), 1, 2, 2);
        b.put(st!("sandstone_slab"), 19, 2, 2);
        b.put(west_stairs, 2, 1, 2);
        b.put(east_stairs, 18, 1, 2);
        b.fill(st!("sandstone"), [4, 3, 5, 4, 3, 17]);
        b.fill(st!("sandstone"), [16, 3, 5, 16, 3, 17]);
        b.fill(st!("air"), [3, 1, 5, 4, 2, 16]);
        b.fill(st!("air"), [15, 1, 5, 16, 2, 16]);
        for z in (5..=17).step_by(2) {
            b.put(st!("cut_sandstone"), 4, 1, z);
            b.put(st!("chiseled_sandstone"), 4, 2, z);
            b.put(st!("cut_sandstone"), 16, 1, z);
            b.put(st!("chiseled_sandstone"), 16, 2, z);
        }
        b.put(st!("orange_terracotta"), 10, 0, 7);
        b.put(st!("orange_terracotta"), 10, 0, 8);
        b.put(st!("orange_terracotta"), 9, 0, 9);
        b.put(st!("orange_terracotta"), 11, 0, 9);
        b.put(st!("orange_terracotta"), 8, 0, 10);
        b.put(st!("orange_terracotta"), 12, 0, 10);
        b.put(st!("orange_terracotta"), 7, 0, 10);
        b.put(st!("orange_terracotta"), 13, 0, 10);
        b.put(st!("orange_terracotta"), 9, 0, 11);
        b.put(st!("orange_terracotta"), 11, 0, 11);
        b.put(st!("orange_terracotta"), 10, 0, 12);
        b.put(st!("orange_terracotta"), 10, 0, 13);
        b.put(st!("blue_terracotta"), 10, 0, 10);
        for x in (0..=20).step_by(20) {
            b.put(st!("cut_sandstone"), x, 2, 1);
            b.put(st!("orange_terracotta"), x, 2, 2);
            b.put(st!("cut_sandstone"), x, 2, 3);
            b.put(st!("cut_sandstone"), x, 3, 1);
            b.put(st!("orange_terracotta"), x, 3, 2);
            b.put(st!("cut_sandstone"), x, 3, 3);
            b.put(st!("orange_terracotta"), x, 4, 1);
            b.put(st!("chiseled_sandstone"), x, 4, 2);
            b.put(st!("orange_terracotta"), x, 4, 3);
            b.put(st!("cut_sandstone"), x, 5, 1);
            b.put(st!("orange_terracotta"), x, 5, 2);
            b.put(st!("cut_sandstone"), x, 5, 3);
            b.put(st!("orange_terracotta"), x, 6, 1);
            b.put(st!("chiseled_sandstone"), x, 6, 2);
            b.put(st!("orange_terracotta"), x, 6, 3);
            b.put(st!("orange_terracotta"), x, 7, 1);
            b.put(st!("orange_terracotta"), x, 7, 2);
            b.put(st!("orange_terracotta"), x, 7, 3);
            b.put(st!("cut_sandstone"), x, 8, 1);
            b.put(st!("cut_sandstone"), x, 8, 2);
            b.put(st!("cut_sandstone"), x, 8, 3);
        }
        for x in (2..=18).step_by(16) {
            b.put(st!("cut_sandstone"), x - 1, 2, 0);
            b.put(st!("orange_terracotta"), x, 2, 0);
            b.put(st!("cut_sandstone"), x + 1, 2, 0);
            b.put(st!("cut_sandstone"), x - 1, 3, 0);
            b.put(st!("orange_terracotta"), x, 3, 0);
            b.put(st!("cut_sandstone"), x + 1, 3, 0);
            b.put(st!("orange_terracotta"), x - 1, 4, 0);
            b.put(st!("chiseled_sandstone"), x, 4, 0);
            b.put(st!("orange_terracotta"), x + 1, 4, 0);
            b.put(st!("cut_sandstone"), x - 1, 5, 0);
            b.put(st!("orange_terracotta"), x, 5, 0);
            b.put(st!("cut_sandstone"), x + 1, 5, 0);
            b.put(st!("orange_terracotta"), x - 1, 6, 0);
            b.put(st!("chiseled_sandstone"), x, 6, 0);
            b.put(st!("orange_terracotta"), x + 1, 6, 0);
            b.put(st!("orange_terracotta"), x - 1, 7, 0);
            b.put(st!("orange_terracotta"), x, 7, 0);
            b.put(st!("orange_terracotta"), x + 1, 7, 0);
            b.put(st!("cut_sandstone"), x - 1, 8, 0);
            b.put(st!("cut_sandstone"), x, 8, 0);
            b.put(st!("cut_sandstone"), x + 1, 8, 0);
        }
        b.fill(st!("cut_sandstone"), [8, 4, 0, 12, 6, 0]);
        b.put(st!("air"), 8, 6, 0);
        b.put(st!("air"), 12, 6, 0);
        b.put(st!("orange_terracotta"), 9, 5, 0);
        b.put(st!("chiseled_sandstone"), 10, 5, 0);
        b.put(st!("orange_terracotta"), 11, 5, 0);
        b.fill(st!("cut_sandstone"), [8, -14, 8, 12, -11, 12]);
        b.fill(st!("chiseled_sandstone"), [8, -10, 8, 12, -10, 12]);
        b.fill(st!("cut_sandstone"), [8, -9, 8, 12, -9, 12]);
        b.fill(st!("sandstone"), [8, -8, 8, 12, -1, 12]);
        b.fill(st!("air"), [9, -11, 9, 11, -1, 11]);
        b.put(st!("stone_pressure_plate"), 10, -11, 10);
        b.shell(st!("tnt"), st!("air"), [9, -13, 9, 11, -13, 11]);
        b.put(st!("air"), 8, -11, 10);
        b.put(st!("air"), 8, -10, 10);
        b.put(st!("chiseled_sandstone"), 7, -10, 10);
        b.put(st!("cut_sandstone"), 7, -11, 10);
        b.put(st!("air"), 12, -11, 10);
        b.put(st!("air"), 12, -10, 10);
        b.put(st!("chiseled_sandstone"), 13, -10, 10);
        b.put(st!("cut_sandstone"), 13, -11, 10);
        b.put(st!("air"), 10, -11, 8);
        b.put(st!("air"), 10, -10, 8);
        b.put(st!("chiseled_sandstone"), 10, -10, 7);
        b.put(st!("cut_sandstone"), 10, -11, 7);
        b.put(st!("air"), 10, -11, 12);
        b.put(st!("air"), 10, -10, 12);
        b.put(st!("chiseled_sandstone"), 10, -10, 13);
        b.put(st!("cut_sandstone"), 10, -11, 13);
        for d in Dir::HORIZONTAL {
            let (x, _, z) = d.offset();
            b.chest("chests/desert_pyramid", 10 + x * 2, -11, 10 + z * 2);
        }
        cellar_stairs(b);
        cellar(b);
    }

    fn after(&self, s: &mut Site, start: &Start) {
        if let Some(by) = s.memory.lift(0) {
            let own = start.pieces[0].area.moved([0, by, 0]);
            hide(s.w, &own, self.0, &s.area);
        }
    }
}

/// The random numbers of the region, which are not those of the structure.
fn region<'a>(b: &'a mut Brush) -> &'a mut vs_gen::seeds::Dice {
    &mut b.s.w.making.as_mut().expect("structures are placed while chunks are made").rng
}

fn cellar_stairs(b: &mut Brush) {
    let sand_stone_stairs = st!("sandstone_stairs[facing=west]");
    b.put(sand_stone_stairs, 13, -1, 17);
    b.put(sand_stone_stairs, 14, -2, 17);
    b.put(sand_stone_stairs, 15, -3, 17);
    let sand = st!("sand");
    let sand_stone = st!("sandstone");
    let variant = region(b).next_bool();
    b.put(sand, 12, 0, 17);
    b.put(sand, 13, 0, 17);
    b.put(sand, 14, 0, 17);
    b.put(sand, 15, 0, 17);
    b.put(sand, 16, 0, 17);
    b.put(sand, 14, -1, 17);
    b.put(if variant { sand } else { sand_stone }, 15, -1, 17);
    b.put(if !variant { sand } else { sand_stone }, 16, -1, 17);
    b.put(sand, 15, -2, 17);
    b.put(sand_stone, 16, -2, 17);
    b.put(sand, 16, -3, 17);
}

/// Most of the way down is filled up with sand.
fn roof(b: &mut Brush) {
    for x in 14..=18 {
        for z in 11..=15 {
            let s = if region(b).next_float() < 0.33 { block::SANDSTONE } else { block::SAND };
            b.put(default_state(s), x, 0, z);
        }
    }
}

fn cellar(b: &mut Brush) {
    let cut_sand_stone = st!("cut_sandstone");
    let hieroglyphs_sand_stone = st!("chiseled_sandstone");
    b.over(cut_sand_stone, [13, -3, 10, 13, -3, 15]);
    b.over(cut_sand_stone, [19, -3, 10, 19, -3, 15]);
    b.over(cut_sand_stone, [13, -3, 10, 19, -3, 11]);
    b.over(cut_sand_stone, [13, -3, 16, 19, -3, 16]);
    b.over(hieroglyphs_sand_stone, [13, -2, 10, 13, -2, 15]);
    b.over(hieroglyphs_sand_stone, [19, -2, 10, 19, -2, 15]);
    b.over(hieroglyphs_sand_stone, [13, -2, 10, 19, -2, 11]);
    b.over(hieroglyphs_sand_stone, [13, -2, 16, 19, -2, 16]);
    b.over(cut_sand_stone, [13, -1, 10, 13, -1, 15]);
    b.over(cut_sand_stone, [19, -1, 10, 19, -1, 15]);
    b.over(cut_sand_stone, [13, -1, 10, 19, -1, 11]);
    b.over(cut_sand_stone, [13, -1, 16, 19, -1, 16]);
    roof(b);
    let orange_teracotta = st!("orange_terracotta");
    let blue_teracotta = st!("blue_terracotta");
    b.put(blue_teracotta, 16, -4, 13);
    b.put(orange_teracotta, 17, -4, 12);
    b.put(orange_teracotta, 17, -4, 14);
    b.put(orange_teracotta, 15, -4, 12);
    b.put(orange_teracotta, 15, -4, 14);
    b.put(orange_teracotta, 18, -4, 13);
    b.put(orange_teracotta, 14, -4, 13);
    b.put(orange_teracotta, 16, -4, 15);
    b.put(orange_teracotta, 16, -4, 11);
    b.put(orange_teracotta, 19, -4, 13);
    b.put(cut_sand_stone, 20, -3, 13);
    b.put(hieroglyphs_sand_stone, 20, -2, 13);
    b.put(orange_teracotta, 13, -4, 13);
    b.put(cut_sand_stone, 12, -3, 13);
    b.put(hieroglyphs_sand_stone, 12, -2, 13);
    b.put(orange_teracotta, 16, -4, 16);
    b.put(orange_teracotta, 16, -4, 10);
    b.put(cut_sand_stone, 16, -3, 9);
    b.put(hieroglyphs_sand_stone, 16, -2, 9);
}

/// Hides things in the sand below the temple.
fn hide(w: &mut World, own: &Area, way: Dir, area: &Area) {
    let at = |x: i32, y: i32, z: i32| super::paint::spot(own, Some(way), x, y, z);
    let random = |p: BlockPos| LegacyRandom::new(w.env.seed).fork_positional().at(p.x, p.y, p.z);
    let r = &mut random(at(14, 0, 11));
    let x = r.next_int_between_inclusive(14, 18);
    let mut chosen = vec![at(x, 0, r.next_int_between_inclusive(11, 15))];
    let mut sand = Vec::with_capacity(83);
    for x in 14..=18 {
        for z in 11..=15 {
            sand.extend((-3..=-1).map(|y| at(x, y, z)));
        }
    }
    for y in [-3, -2] {
        sand.extend([at(19, y, 13), at(13, y, 13), at(16, y, 16), at(16, y, 10)]);
    }
    sand.sort_by_key(|p| (p.y, p.z, p.x));
    let r = &mut random(own.center());
    crate::feature::shuffle(&mut sand, r);
    let n = 5 + r.next_int_bounded(3) as usize;
    chosen.extend(sand.drain(..n));
    for p in chosen.into_iter().filter(|p| area.has(*p)) {
        w.set(p, default_state(block::SUSPICIOUS_SAND), flag::CLIENTS);
        if let Some(e) = w.block_entity(p)
            && let Data::Brushed(b) = &mut e.data
        {
            b.loot = Some(("archaeology/desert_pyramid".into(), p.pack()));
        }
    }
    for p in sand.into_iter().filter(|p| area.has(*p)) {
        w.set(p, default_state(block::SAND), flag::CLIENTS);
    }
}
