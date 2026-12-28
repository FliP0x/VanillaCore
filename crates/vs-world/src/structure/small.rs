//! Structures of one building: huts, igloos, wrecks, ruins, broken portals and buried chests.

use super::paint::{self, Brush, dweller, in_water, random_way, st, stamp, standing};
use super::{Area, Part, Piece, Plan, Site};
use crate::climate;
use crate::feature::template::{Change, Match, Mirror, Swap, Template, Way, moved, turned};
use crate::feature::{Count, list, name, num};
use crate::blocks::container;
use crate::pos::{BlockPos, Dir, MIN_Y, PosExt};
use crate::update::flag;
use serde_json::Value as Json;
use std::sync::{Arc, LazyLock};
use vs_data::ids::{BlockTag as T, Prop, block, entity};
use vs_data::game::Support;
use vs_data::{AIR, State, data, default_state};
use vs_gen::temperature::SEA_LEVEL;
use vs_math::random::{LegacyRandom, RandomSource};

// ---- witch huts ----

/// Lets a building stand on the average height of the ground, as far as the first chunk with a part of it can tell.
/// Returns how far it moved up and where it is now.
pub fn settle(s: &mut Site, own: &Area) -> Area {
    if s.memory.lift(s.piece).is_some() {
        return *own;
    }
    let (mut sum, mut n) = (0, 0);
    for z in own.low[2].max(s.area.low[2])..=own.high[2].min(s.area.high[2]) {
        for x in own.low[0].max(s.area.low[0])..=own.high[0].min(s.area.high[0]) {
            sum += s.w.ground_height(BlockPos::new(x, 64, z));
            n += 1;
        }
    }
    lift(s, own, sum / n.max(1) - own.low[1])
}

pub fn lift(s: &mut Site, own: &Area, by: i32) -> Area {
    s.memory.set_lift(s.piece, by);
    own.moved([0, by, 0])
}

struct Hut(Dir);

pub fn hut(p: &mut Plan) -> Option<Vec<Piece>> {
    p.on_top(false)?;
    let way = random_way(&mut p.r);
    let at = [p.chunk.x * 16, 64, p.chunk.z * 16];
    Some(vec![Piece::new(standing(at, [7, 7, 9], way), Hut(way))])
}

impl Part for Hut {
    fn place(&self, s: &mut Site, area: &Area) {
        let own = settle(s, area);
        let b = &mut Brush::new(s, own, Some(self.0));
        for to in [[1, 1, 1, 5, 1, 7], [1, 4, 2, 5, 4, 7], [2, 1, 0, 4, 1, 0], [2, 2, 2, 3, 3, 2], [1, 2, 3, 1, 3, 6], [5, 2, 3, 5, 3, 6], [2, 2, 7, 4, 3, 7]] {
            b.fill(st!("spruce_planks"), to);
        }
        for to in [[1, 0, 2, 1, 3, 2], [5, 0, 2, 5, 3, 2], [1, 0, 7, 1, 3, 7], [5, 0, 7, 5, 3, 7]] {
            b.fill(st!("oak_log"), to);
        }
        b.put(st!("oak_fence"), 2, 3, 2);
        b.put(st!("oak_fence"), 3, 3, 7);
        b.put(AIR, 1, 3, 4);
        b.put(AIR, 5, 3, 4);
        b.put(AIR, 5, 3, 5);
        b.put(st!("potted_red_mushroom"), 1, 3, 5);
        b.put(st!("crafting_table"), 3, 2, 6);
        b.put(st!("cauldron"), 4, 2, 6);
        b.put(st!("oak_fence"), 1, 2, 1);
        b.put(st!("oak_fence"), 5, 2, 1);
        b.fill(st!("spruce_stairs[facing=north]"), [0, 4, 1, 6, 4, 1]);
        b.fill(st!("spruce_stairs[facing=east]"), [0, 4, 2, 0, 4, 7]);
        b.fill(st!("spruce_stairs[facing=west]"), [6, 4, 2, 6, 4, 7]);
        b.fill(st!("spruce_stairs[facing=south]"), [0, 4, 8, 6, 4, 8]);
        b.put(st!("spruce_stairs[facing=north,shape=outer_right]"), 0, 4, 1);
        b.put(st!("spruce_stairs[facing=north,shape=outer_left]"), 6, 4, 1);
        b.put(st!("spruce_stairs[facing=south,shape=outer_left]"), 0, 4, 8);
        b.put(st!("spruce_stairs[facing=south,shape=outer_right]"), 6, 4, 8);
        for (x, z) in [(1, 2), (5, 2), (1, 7), (5, 7)] {
            b.column(st!("oak_log"), x, -1, z);
        }
        let p = b.at(2, 2, 5);
        if b.s.area.has(p) {
            dweller(b.s, entity::WITCH, p.foot());
            dweller(b.s, entity::CAT, p.foot());
        }
    }
}

// ---- buried treasure ----

struct Treasure;

pub fn treasure(p: &mut Plan) -> Option<Vec<Piece>> {
    p.on_top(true)?;
    let at = [p.chunk.x * 16 + 9, 90, p.chunk.z * 16 + 9];
    Some(vec![Piece::new(Area::new(at, at), Treasure)])
}

impl Part for Treasure {
    fn place(&self, s: &mut Site, area: &Area) {
        let mut p = area.corners().0;
        p.y = s.w.bare_height(true, p);
        while p.y > MIN_Y {
            let (here, below) = (s.w.get(p), s.w.get(p.rel(Dir::Down)));
            if matches!(below.block(), block::SANDSTONE | block::STONE | block::ANDESITE | block::GRANITE | block::DIORITE) {
                let open = |s: State| s.is_air() || s.is_liquid_block();
                let cover = if open(here) { default_state(block::SAND) } else { here };
                for d in Dir::ALL {
                    let q = p.rel(d);
                    if open(s.w.get(q)) {
                        let firm = open(s.w.get(q.rel(Dir::Down))) && d != Dir::Up;
                        s.w.set(q, if firm { below } else { cover }, flag::ALL);
                    }
                }
                paint::chest(s, p, "chests/buried_treasure");
                return;
            }
            p.y -= 1;
        }
    }
}

// ---- igloos ----

struct Igloo {
    what: Arc<Template>,
    turns: u8,
    pivot: (i32, i32),
    off: [i32; 3],
    at: BlockPos,
    top: bool,
}

pub fn igloo(p: &mut Plan) -> Option<Vec<Piece>> {
    p.on_top(false)?;
    let at = BlockPos::new(p.chunk.x * 16, 90, p.chunk.z * 16);
    let turns = p.r.next_int_bounded(4) as u8;
    let mut out = Vec::new();
    let mut add = |name: &str, pivot: (i32, i32), off: [i32; 3], deep: i32| {
        let what = p.all.files.template(name).ok()?;
        let at = at.add(off[0], off[1] - deep, off[2]);
        let area = Area::of(what.bounds_of(at, &Way { turns, pivot, ..Way::default() }));
        out.push(Piece::new(area, Igloo { what, turns, pivot, off, at, top: name == "igloo/top" }));
        Some(())
    };
    if p.r.next_double() < 0.5 {
        let deep = p.r.next_int_bounded(8) + 4;
        add("igloo/bottom", (3, 7), [0, -3, -2], deep * 3)?;
        for i in 0..deep - 1 {
            add("igloo/middle", (1, 1), [2, -3, 4], i * 3)?;
        }
    }
    add("igloo/top", (3, 5), [0, 0, 0], 0)?;
    Some(out)
}

impl Part for Igloo {
    fn place(&self, s: &mut Site, _: &Area) {
        let spot = |x: i32, z: i32| {
            let v = moved(BlockPos::new(x, 0, z), Mirror::None, self.turns, self.pivot);
            self.at.add(v.x, 0, v.z)
        };
        let door = spot(3 - self.off[0], -self.off[2]);
        let up = height(s, door, false) - 91;
        let no_marks = Change::Skip(one(block::STRUCTURE_BLOCK));
        let way = Way { turns: self.turns, pivot: self.pivot, dry: true, beings: true, changes: vec![&no_marks], ..Way::default() };
        stamp(s, &self.what, self.at.add(0, up, 0), way, |s, name, p| {
            if name == "chest" {
                s.w.set(p, AIR, flag::ALL);
                container::set_loot(s.w, s.r, p.rel(Dir::Down), "chests/igloo_chest");
            }
        });
        if self.top {
            let hatch = spot(3, 5).add(0, up, 0);
            let below = s.w.get(hatch.rel(Dir::Down));
            if !below.is_air() && !below.is(block::LADDER) {
                s.w.set(hatch, default_state(block::SNOW_BLOCK), flag::ALL);
            }
        }
    }
}

/// The height of the bare ground, even of chunks that are not at hand.
fn height(s: &Site, p: BlockPos, floor: bool) -> i32 {
    if s.w.chunks.contains_key(&p.chunk()) { s.w.bare_height(floor, p) } else { s.all.terrain.base_height(p.x, p.z, floor) }
}

fn one(b: u16) -> Vec<bool> {
    several(&[b])
}

fn several(list: &[u16]) -> Vec<bool> {
    let mut out = vec![false; data().blocks.len()];
    list.iter().for_each(|b| out[*b as usize] = true);
    out
}

// ---- shipwrecks ----

const FLOATING: [&str; 20] = [
    "with_mast", "upsidedown_full", "upsidedown_fronthalf", "upsidedown_backhalf", "sideways_full", "sideways_fronthalf", "sideways_backhalf",
    "rightsideup_full", "rightsideup_fronthalf", "rightsideup_backhalf", "with_mast_degraded", "upsidedown_full_degraded",
    "upsidedown_fronthalf_degraded", "upsidedown_backhalf_degraded", "sideways_full_degraded", "sideways_fronthalf_degraded",
    "sideways_backhalf_degraded", "rightsideup_full_degraded", "rightsideup_fronthalf_degraded", "rightsideup_backhalf_degraded",
];
const BEACHED: [&str; 11] = [
    "with_mast", "sideways_full", "sideways_fronthalf", "sideways_backhalf", "rightsideup_full", "rightsideup_fronthalf", "rightsideup_backhalf",
    "with_mast_degraded", "rightsideup_full_degraded", "rightsideup_fronthalf_degraded", "rightsideup_backhalf_degraded",
];

struct Wreck {
    what: Arc<Template>,
    turns: u8,
    at: BlockPos,
    beached: bool,
    /// Too large to look at the ground later.
    large: bool,
    skip: Change,
}

const MAST: (i32, i32) = (4, 15);

pub fn wreck(p: &mut Plan, beached: bool) -> Option<Vec<Piece>> {
    p.on_top(!beached)?;
    let turns = p.r.next_int_bounded(4) as u8;
    let list: &[&str] = if beached { &BEACHED } else { &FLOATING };
    let what = p.all.files.template(&format!("shipwreck/{}", list[p.r.next_int_bounded(list.len() as i32) as usize])).ok()?;
    let mut at = BlockPos::new(p.chunk.x * 16, 90, p.chunk.z * 16);
    let area = Area::of(what.bounds_of(at, &Way { turns, pivot: MAST, ..Way::default() }));
    let large = what.size[0] > 32 || what.size[1] > 32;
    if large {
        let corners = p.corners(area.low[0], area.span(0), area.low[2], area.span(2));
        at.y = if beached {
            corners.iter().copied().min().unwrap_or(0) - what.size[1] / 2 - p.r.next_int_bounded(3)
        } else {
            corners.iter().sum::<i32>() / 4
        };
    }
    let skip = Change::Skip(several(&[block::STRUCTURE_BLOCK, block::AIR]));
    Some(vec![Piece::new(area, Wreck { what, turns, at, beached, large, skip })])
}

impl Part for Wreck {
    fn place(&self, s: &mut Site, _: &Area) {
        let by = if self.large {
            0
        } else if let Some(by) = s.memory.lift(s.piece) {
            by
        } else {
            let (x, z) = (self.what.size[0], self.what.size[2]);
            let (mut sum, mut low) = (0, i32::MAX);
            for dz in 0..z {
                for dx in 0..x {
                    let h = height(s, self.at.add(dx, 0, dz), !self.beached);
                    sum += h;
                    low = low.min(h);
                }
            }
            let y = if self.beached { low - self.what.size[1] / 2 - s.r.next_int_bounded(3) } else { sum / (x * z).max(1) };
            s.memory.set_lift(s.piece, y - self.at.y);
            y - self.at.y
        };
        let way = Way { turns: self.turns, pivot: MAST, changes: vec![&self.skip], ..Way::default() };
        stamp(s, &self.what, self.at.add(0, by, 0), way, |s, name, p| {
            let table = match name {
                "map_chest" => "chests/shipwreck_map",
                "treasure_chest" => "chests/shipwreck_treasure",
                "supply_chest" => "chests/shipwreck_supply",
                _ => return,
            };
            container::set_loot(s.w, s.r, p.rel(Dir::Down), table);
        });
    }
}

// ---- ocean ruins ----

pub struct Ruins {
    warm: bool,
    large: f32,
    cluster: f32,
}

struct Ruin {
    what: Arc<Template>,
    turns: u8,
    at: BlockPos,
    large: bool,
    changes: Arc<[Change; 3]>,
}

impl Ruins {
    pub fn read(j: &Json) -> Self {
        Self { warm: j["biome_temp"] == "warm", large: num(j, "large_probability", 0.3), cluster: num(j, "cluster_probability", 0.9) }
    }

    pub fn lay_out(&self, p: &mut Plan) -> Option<Vec<Piece>> {
        p.on_top(true)?;
        let at = BlockPos::new(p.chunk.x * 16, 90, p.chunk.z * 16);
        let turns = p.r.next_int_bounded(4) as u8;
        let large = p.r.next_float() <= self.large;
        let mut out = Vec::new();
        self.add(p, &mut out, at, turns, large, if large { 0.9 } else { 0.8 })?;
        if !large || p.r.next_float() > self.cluster {
            return Some(out);
        }
        let turn = |x: i32, z: i32, turns: u8| moved(BlockPos::new(x, 0, z), Mirror::None, turns, (0, 0));
        let flat = |a: BlockPos, b: BlockPos| Area::new([a.x, a.y, a.z], [b.x, b.y, b.z]);
        let far = turn(15, 15, turns);
        let main = flat(at, at.add(far.x, 0, far.z));
        let low = main.corners().0;
        let r = &mut p.r;
        let mut pick = |x: i32, x0: i32, x1: i32, z: i32, z0: i32, z1: i32| {
            let dx = x + r.next_int_between_inclusive(x0, x1);
            low.add(dx, 0, z + r.next_int_between_inclusive(z0, z1))
        };
        let mut places = vec![
            pick(-16, 1, 8, 16, 1, 7),
            pick(-16, 1, 8, 0, 1, 7),
            pick(-16, 1, 8, -16, 4, 8),
            pick(0, 1, 7, 16, 1, 7),
            pick(0, 1, 7, -16, 4, 6),
            pick(16, 1, 7, 16, 3, 8),
            pick(16, 1, 7, 0, 1, 7),
            pick(16, 1, 7, -16, 4, 8),
        ];
        for _ in 0..p.r.next_int_between_inclusive(4, 8) {
            if places.is_empty() {
                continue;
            }
            let at = places.remove(p.r.next_int_bounded(places.len() as i32) as usize);
            let turns = p.r.next_int_bounded(4) as u8;
            let far = turn(5, 6, turns);
            if !flat(at, at.add(far.x, 0, far.z)).meets(&main) {
                self.add(p, &mut out, at, turns, false, 0.8)?;
            }
        }
        Some(out)
    }

    fn add(&self, p: &mut Plan, out: &mut Vec<Piece>, at: BlockPos, turns: u8, large: bool, keep: f32) -> Option<()> {
        let mut put = |name: String, keep: f32| {
            let what = p.all.files.template(&format!("underwater_ruin/{name}")).ok()?;
            let area = Area::of(what.bounds_of(at, &Way { turns, ..Way::default() }));
            let (from, to, table) = if self.warm {
                (block::SAND, block::SUSPICIOUS_SAND, "archaeology/ocean_ruin_warm")
            } else {
                (block::GRAVEL, block::SUSPICIOUS_GRAVEL, "archaeology/ocean_ruin_cold")
            };
            let hide = Change::Swap(vec![Swap::hide(one(from), default_state(to), table)]);
            let changes = [Change::Rot(None, keep), Change::Skip(several(&[block::STRUCTURE_BLOCK, block::AIR])), Change::Few(Box::new(hide), Count::Always(5))];
            out.push(Piece::new(area, Ruin { what, turns, at, large, changes: Arc::new(changes) }));
            Some(())
        };
        if self.warm {
            return if large {
                put(format!("big_warm_{}", p.r.next_int_bounded(4) + 4), keep)
            } else {
                put(format!("warm_{}", p.r.next_int_bounded(8) + 1), keep)
            };
        }
        let (size, i) = if large { ("big_", [1, 2, 3, 8][p.r.next_int_bounded(4) as usize]) } else { ("", p.r.next_int_bounded(8) + 1) };
        put(format!("{size}brick_{i}"), keep)?;
        put(format!("{size}cracked_{i}"), 0.7)?;
        put(format!("{size}mossy_{i}"), 0.5)
    }
}

impl Part for Ruin {
    fn place(&self, s: &mut Site, _: &Area) {
        let mut at = self.at;
        at.y = height(s, at, true);
        let far = moved(BlockPos::new(self.what.size[0] - 1, 0, self.what.size[2] - 1), Mirror::None, self.turns, (0, 0));
        // Ruins reach down into holes.
        let (mut low, mut holes) = (512, 0);
        for x in at.x + far.x.min(0)..=at.x + far.x.max(0) {
            for z in at.z + far.z.min(0)..=at.z + far.z.max(0) {
                let mut y = at.y - 1;
                loop {
                    let b = s.w.get(BlockPos::new(x, y, z));
                    if !((b.is_air() || b.is_water() || b.tag(T::Ice)) && y > MIN_Y + 1) {
                        break;
                    }
                    y -= 1;
                }
                low = low.min(y);
                holes += (y < at.y - 3) as i32;
            }
        }
        if at.y - 1 - low > 2 && holes > far.x.abs() - 2 {
            at.y = low + 1;
        }
        let way = Way { turns: self.turns, changes: self.changes.iter().collect(), ..Way::default() };
        stamp(s, &self.what, at, way, |s, name, p| match name {
            "chest" => {
                let wet = in_water(s, p);
                s.w.set(p, default_state(block::CHEST).with_bool(Prop::Waterlogged, wet), flag::CLIENTS);
                container::set_loot(s.w, s.r, p, if self.large { "chests/underwater_ruin_big" } else { "chests/underwater_ruin_small" });
            }
            "drowned" => {
                dweller(s, entity::DROWNED, p.foot());
                s.w.set(p, if p.y > SEA_LEVEL { AIR } else { default_state(block::WATER) }, flag::CLIENTS);
            }
            _ => {}
        });
    }
}

// ---- ruined portals ----

#[derive(Clone, Copy, PartialEq)]
enum Lie {
    Land,
    Half,
    Sea,
    Mountain,
    Deep,
    Nether,
}

struct Setup {
    lie: Lie,
    air: f32,
    moss: f32,
    overgrown: bool,
    vines: bool,
    cold: bool,
    black: bool,
    weight: f32,
}

pub struct Portals(Vec<Setup>);

struct Portal {
    what: Arc<Template>,
    at: BlockPos,
    turns: u8,
    mirror: Mirror,
    lie: Lie,
    cold: bool,
    overgrown: bool,
    vines: bool,
    changes: Vec<Change>,
}

impl Portals {
    pub fn read(j: &Json) -> Self {
        Self(
            list(&j["setups"])
                .map(|s| Setup {
                    lie: match name(&s["placement"]) {
                        "partly_buried" => Lie::Half,
                        "on_ocean_floor" => Lie::Sea,
                        "in_mountain" => Lie::Mountain,
                        "underground" => Lie::Deep,
                        "in_nether" => Lie::Nether,
                        _ => Lie::Land,
                    },
                    air: num(s, "air_pocket_probability", 0.0),
                    moss: num(s, "mossiness", 0.0),
                    overgrown: s["overgrown"] == true,
                    vines: s["vines"] == true,
                    cold: s["can_be_cold"] == true,
                    black: s["replace_with_blackstone"] == true,
                    weight: num(s, "weight", 1.0),
                })
                .collect(),
        )
    }

    pub fn lay_out(&self, p: &mut Plan) -> Option<Vec<Piece>> {
        let mut setup = self.0.first()?;
        if self.0.len() > 1 {
            let total: f32 = self.0.iter().map(|s| s.weight).sum();
            let mut n = p.r.next_float();
            setup = self.0.iter().find(|s| {
                n -= s.weight / total;
                n < 0.0
            })?;
        }
        let air = setup.air == 1.0 || setup.air != 0.0 && p.r.next_float() < setup.air;
        let kind = if p.r.next_float() < 0.05 {
            format!("ruined_portal/giant_portal_{}", p.r.next_int_bounded(3) + 1)
        } else {
            format!("ruined_portal/portal_{}", p.r.next_int_bounded(10) + 1)
        };
        let what = p.all.files.template(&kind).ok()?;
        let turns = p.r.next_int_bounded(4) as u8;
        let mirror = if p.r.next_float() < 0.5 { Mirror::None } else { Mirror::FrontBack };
        let mut at = BlockPos::new(p.chunk.x * 16, 0, p.chunk.z * 16);
        let pivot = (what.size[0] / 2, what.size[2] / 2);
        let area = Area::of(what.bounds_of(at, &Way { turns, mirror, pivot, ..Way::default() }));
        let middle = area.center();
        let sea = setup.lie == Lie::Sea;
        // Most places are in the wrong biome, whatever the height will be.
        if !p.may_fit(at.x, at.z) {
            return None;
        }
        let top = p.height(middle.x, middle.z, sea) - 1;
        let within = |r: &mut vs_math::random::LegacyRandom, low: i32, high: i32| if low < high { r.next_int_between_inclusive(low, high) } else { high };
        let low = p.world().min_y();
        let y = match setup.lie {
            Lie::Mountain => within(&mut p.r, 70, top - area.span(1)),
            Lie::Nether if air => p.r.next_int_between_inclusive(32, 100),
            Lie::Nether if p.r.next_float() < 0.5 => p.r.next_int_between_inclusive(27, 29),
            Lie::Nether => p.r.next_int_between_inclusive(29, 100),
            Lie::Deep => within(&mut p.r, low + 15, top - area.span(1)),
            Lie::Half => top - area.span(1) + p.r.next_int_between_inclusive(2, 8),
            Lie::Land | Lie::Sea => top,
        };
        // Down until three corners have ground below them.
        let firm = |s: State| if sea { !s.is_air() && !s.is_liquid_block() } else { !s.is_air() };
        let corners = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| {
            let column = p.all.terrain.base_column([area.low[0], area.high[0]][i], [area.low[2], area.high[2]][j]);
            move |y: i32| column.get((y - MIN_Y) as usize).is_some_and(|s| firm(*s))
        });
        at.y = (low + 16..=y).rev().find(|y| corners.iter().filter(|c| c(*y)).count() >= 3).unwrap_or(y.min(low + 15));
        if !p.fits(at) {
            return None;
        }
        let cold = setup.cold && climate::cold_in(p.all.terrain.biome(at.x >> 2, at.y >> 2, at.z >> 2), at);
        let swap = |from: u16, chance: f32, to: u16| {
            let m = Match::Blocks(one(from));
            Swap::plain(if chance < 1.0 { Match::Chance(Box::new(m), chance) } else { m }, default_state(to))
        };
        let mut rules = vec![swap(block::GOLD_BLOCK, 0.3, block::AIR)];
        rules.push(match (sea, cold) {
            (true, _) => swap(block::LAVA, 1.0, block::MAGMA_BLOCK),
            (_, true) => swap(block::LAVA, 1.0, block::NETHERRACK),
            _ => swap(block::LAVA, 0.2, block::MAGMA_BLOCK),
        });
        if !cold {
            rules.push(swap(block::NETHERRACK, 0.07, block::MAGMA_BLOCK));
        }
        let skip = if air { one(block::STRUCTURE_BLOCK) } else { several(&[block::STRUCTURE_BLOCK, block::AIR]) };
        let keep = (0..data().blocks.len()).map(|b| default_state(b as u16).tag(T::FeaturesCannotReplace)).collect();
        let mut changes = vec![Change::Skip(skip), Change::Swap(rules), Change::Age(setup.moss), Change::Spare(keep), Change::Sink];
        if setup.black {
            changes.push(Change::Blacken);
        }
        let area = area.moved([0, at.y, 0]);
        let part = Portal { what, at, turns, mirror, lie: setup.lie, cold, overgrown: setup.overgrown, vines: setup.vines, changes };
        Some(vec![Piece::new(area, part)])
    }
}

impl Portal {
    fn may_change(&self, s: State) -> bool {
        !s.is(block::AIR) && !s.is(block::OBSIDIAN) && !s.tag(T::FeaturesCannotReplace) && (self.lie == Lie::Nether || !s.is(block::LAVA))
    }

    fn scorch(&self, s: &mut Site, p: BlockPos) {
        if self.may_change(s.w.get(p)) {
            let hot = !self.cold && s.r.next_float() < 0.07;
            s.w.set(p, default_state(if hot { block::MAGMA_BLOCK } else { block::NETHERRACK }), flag::ALL);
        }
    }

    fn drip(&self, s: &mut Site, mut p: BlockPos) {
        self.scorch(s, p);
        for _ in 0..8 {
            if s.r.next_float() >= 0.5 {
                break;
            }
            p.y -= 1;
            self.scorch(s, p);
        }
    }

    fn leaf(&self, s: &mut Site, p: BlockPos) {
        let up = p.rel(Dir::Up);
        if s.r.next_float() < 0.5 && s.w.get(p).is(block::NETHERRACK) && s.w.get(up).is_air() {
            s.w.set(up, st!("jungle_leaves[persistent=true]"), flag::ALL);
        }
    }

    fn vine(&self, s: &mut Site, p: BlockPos) {
        let b = s.w.get(p);
        if b.is_air() || b.is(block::VINE) {
            return;
        }
        let d = random_way(s.r);
        let q = p.rel(d);
        if s.w.get(q).is_air() && (b.sturdy(d.id(), Support::Full) || b.tag(T::Leaves)) {
            let side = [Prop::Down, Prop::Up, Prop::North, Prop::South, Prop::West, Prop::East][d.opposite() as usize];
            s.w.set(q, default_state(block::VINE).with_bool(side, true), flag::ALL);
        }
    }

    /// Netherrack around the portal, less and less with the distance.
    fn spread(&self, s: &mut Site, own: &Area) {
        const CHANCE: [f32; 14] = [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.9, 0.9, 0.8, 0.7, 0.6, 0.4, 0.2];
        let c = own.center();
        let shrink = s.r.next_int_bounded((8 - (own.span(0) + own.span(2)) / 2 / 2).max(1));
        for x in c.x - 14..=c.x + 14 {
            for z in c.z - 14..=c.z + 14 {
                let far = (x - c.x).abs() + (z - c.z).abs() + shrink;
                let Some(chance) = CHANCE.get(far as usize) else { continue };
                if s.r.next_double() >= *chance as f64 {
                    continue;
                }
                let ground = s.w.bare_height(self.lie == Lie::Sea, BlockPos::new(x, 0, z)) - 1;
                let y = if matches!(self.lie, Lie::Land | Lie::Sea) { ground } else { ground.min(own.low[1]) };
                let p = BlockPos::new(x, y, z);
                if (y - own.low[1]).abs() <= 3 && self.may_change(s.w.get(p)) {
                    self.scorch(s, p);
                    if self.overgrown {
                        self.leaf(s, p);
                    }
                    self.drip(s, p.rel(Dir::Down));
                }
            }
        }
    }
}

impl Part for Portal {
    fn place(&self, s: &mut Site, own: &Area) {
        // All at once, from the chunk with the middle.
        if !s.area.has(own.center()) {
            return;
        }
        let way = Way {
            turns: self.turns,
            mirror: self.mirror,
            pivot: (self.what.size[0] / 2, self.what.size[2] / 2),
            bounds: Some(s.area.with(own).corners()),
            changes: self.changes.iter().collect(),
            ..Way::default()
        };
        stamp(s, &self.what, self.at, way, |_, _, _| {});
        self.spread(s, own);
        for x in own.low[0] + 1..own.high[0] {
            for z in own.low[2] + 1..own.high[2] {
                let p = BlockPos::new(x, own.low[1], z);
                if s.w.get(p).is(block::NETHERRACK) {
                    self.drip(s, p.rel(Dir::Down));
                }
            }
        }
        if !self.vines && !self.overgrown {
            return;
        }
        for z in own.low[2]..=own.high[2] {
            for y in own.low[1]..=own.high[1] {
                for x in own.low[0]..=own.high[0] {
                    let p = BlockPos::new(x, y, z);
                    if self.vines {
                        self.vine(s, p);
                    }
                    if self.overgrown {
                        self.leaf(s, p);
                    }
                }
            }
        }
    }
}

// ---- bones in the Nether ----

struct Fossil {
    what: Arc<Template>,
    at: BlockPos,
    turns: u8,
}

pub fn nether_fossil(p: &mut Plan) -> Option<Vec<Piece>> {
    const SEA: i32 = 32;
    let x = p.chunk.x * 16 + p.r.next_int_bounded(16);
    let z = p.chunk.z * 16 + p.r.next_int_bounded(16);
    let mut y = p.r.next_int_between_inclusive(SEA, 125);
    if !p.may_fit(x, z) {
        return None;
    }
    let column = p.all.terrain.base_column(x, z);
    let at = |y: i32| column[(y - MIN_Y) as usize];
    while y > SEA {
        let here = at(y);
        y -= 1;
        if here.is_air() && (at(y).is(block::SOUL_SAND) || at(y).sturdy(Dir::Up.id(), Support::Full)) {
            break;
        }
    }
    let at = BlockPos::new(x, y, z);
    if y <= SEA || !p.fits(at) {
        return None;
    }
    let turns = p.r.next_int_bounded(4) as u8;
    let what = p.all.files.template(&format!("nether_fossils/fossil_{}", p.r.next_int_bounded(14) + 1)).ok()?;
    let area = Area::of(what.bounds(at, turns));
    Some(vec![Piece::new(area, Fossil { what, at, turns })])
}

impl Part for Fossil {
    fn place(&self, s: &mut Site, own: &Area) {
        static BONES: LazyLock<Change> = LazyLock::new(|| Change::Skip(several(&[block::STRUCTURE_BLOCK, block::AIR])));
        let all = s.area.with(own);
        let way = Way { turns: self.turns, bounds: Some(all.corners()), changes: vec![&BONES], ..Way::default() };
        stamp(s, &self.what, self.at, way, |_, _, _| {});
        let c = own.center();
        let r = &mut LegacyRandom::new(s.w.env.seed).fork_positional().at(c.x, c.y, c.z);
        if r.next_float() < 0.5 {
            let x = own.low[0] + r.next_int_bounded(own.span(0));
            let z = own.low[2] + r.next_int_bounded(own.span(2));
            let p = BlockPos::new(x, own.low[1], z);
            if s.w.get(p).is_air() {
                let ghast = turned(default_state(block::DRIED_GHAST), r.next_int_bounded(4) as u8);
                s.w.set(p, ghast, flag::CLIENTS);
            }
        }
    }
}
