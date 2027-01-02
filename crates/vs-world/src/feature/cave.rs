//! Things in caves: geodes, dungeons, dripstone, roots, lichen.

use super::land::{between, floor, lerp};
use super::provider::{any, block_set, state};
use super::spread::Creeper;
use super::{Count, Files, Placed, Provider, Test, int, list, num, shuffle};
use crate::block_entity::Data;
use crate::blocks::{connect, container};
use crate::chunk::Height;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::world::World;
use serde_json::Value as Json;
use vs_data::ids::{BlockTag as T, Prop, block, entity};
use vs_data::{AIR, DataError, State, Support, default_state};
use vs_gen::noise::Volume;
use vs_gen::provider::Float;
use vs_math::random::RandomSource;
use vs_math::{java, mth};

const PI: f32 = std::f32::consts::PI;

fn wet_or_air(s: State) -> bool {
    s.is_air() || s.is(block::WATER)
}

fn open(s: State) -> bool {
    wet_or_air(s) || s.is(block::LAVA)
}

/// Looks up and down from a place for the ends of the free space around it: floor and ceiling.
pub fn column(w: &World, p: BlockPos, reach: i32, inside: impl Fn(State) -> bool, edge: impl Fn(State) -> bool) -> Option<(Option<i32>, Option<i32>)> {
    if !inside(w.get(p)) {
        return None;
    }
    let look = |d: Dir| {
        let mut q = p;
        for _ in 1..reach {
            if !inside(w.get(q)) {
                break;
            }
            q = q.rel(d);
        }
        edge(w.get(q)).then_some(q.y)
    };
    Some((look(Dir::Down), look(Dir::Up)))
}

fn put_unless(w: &mut World, p: BlockPos, s: State, keep: impl Fn(State) -> bool) {
    if !keep(w.get(p)) {
        w.set(p, s, flag::CLIENTS);
    }
}

// ---- geodes ----

pub struct Geode {
    filling: Provider,
    inner: Provider,
    /// Now and then in place of the inner layer: where crystals grow.
    other: Provider,
    middle: Provider,
    outer: Provider,
    crystals: Vec<State>,
    keeps: Vec<bool>,
    invalid: Vec<bool>,
    /// Filling, inner, middle, outer.
    layers: [f64; 4],
    crack_chance: f64,
    crack_size: f64,
    crack_offset: i32,
    crystal_chance: f64,
    other_chance: f64,
    only_other: bool,
    wall: Count,
    points: Count,
    offset: Count,
    low: i32,
    high: i32,
    rough: f64,
    most_invalid: i32,
}

impl Geode {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        let (b, c, l) = (&j["blocks"], &j["crack"], &j["layers"]);
        let double = |j: &Json, k: &str, or: f64| j[k].as_f64().unwrap_or(or);
        let count = |k: &str, a: i32, b: i32| if j[k].is_null() { Count::Between(a, b) } else { Count::read(&j[k]) };
        Ok(Self {
            filling: f.provider(&b["filling_provider"])?,
            inner: f.provider(&b["inner_layer_provider"])?,
            other: f.provider(&b["alternate_inner_layer_provider"])?,
            middle: f.provider(&b["middle_layer_provider"])?,
            outer: f.provider(&b["outer_layer_provider"])?,
            crystals: list(&b["inner_placements"]).map(state).collect(),
            keeps: block_set(&b["cannot_replace"]),
            invalid: block_set(&b["invalid_blocks"]),
            layers: [double(l, "filling", 1.7), double(l, "inner_layer", 2.2), double(l, "middle_layer", 3.2), double(l, "outer_layer", 4.2)],
            crack_chance: double(c, "generate_crack_chance", 1.0),
            crack_size: double(c, "base_crack_size", 2.0),
            crack_offset: int(c, "crack_point_offset", 2),
            crystal_chance: double(j, "use_potential_placements_chance", 0.35),
            other_chance: double(j, "use_alternate_layer0_chance", 0.0),
            only_other: j["placements_require_layer0_alternate"] != false,
            wall: count("outer_wall_distance", 4, 5),
            points: count("distribution_points", 3, 4),
            offset: count("point_offset", 1, 2),
            low: int(j, "min_gen_offset", -16),
            high: int(j, "max_gen_offset", 16),
            rough: double(j, "noise_multiplier", 0.05),
            most_invalid: int(j, "invalid_blocks_threshold", 0),
        })
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let n = self.points.pick(r);
        let more = n as f64 / self.wall.range().1 as f64;
        let size = |v: f64| 1.0 / v.sqrt();
        let air = size(self.layers[0]);
        let [inner, middle, outer] = [1, 2, 3].map(|i| size(self.layers[i] + more));
        let crack = size(self.crack_size + r.next_double() / 2.0 + if n > 3 { more } else { 0.0 });
        let cracked = (r.next_float() as f64) < self.crack_chance;
        let mut points = Vec::new();
        let mut bad = 0;
        for _ in 0..n {
            let [x, y, z] = [0; 3].map(|_: i32| self.wall.pick(r));
            let q = p.add(x, y, z);
            let s = w.get(q);
            if s.is_air() || self.invalid[s.block() as usize] {
                bad += 1;
                if bad > self.most_invalid {
                    return false;
                }
            }
            points.push((q, self.offset.pick(r)));
        }
        let mut cracks = Vec::new();
        if cracked {
            let far = n * 2 + 1;
            let (x, z) = [(far, 0), (0, far), (far, far), (0, 0)][r.next_int_bounded(4) as usize];
            cracks = [7, 5, 1].map(|y| p.add(x, y, z)).to_vec();
        }

        // The noise of the whole cube at once.
        let Some(noise) = w.making.as_ref().and_then(|m| m.geodes.clone()) else { return false };
        let wide = (self.high - self.low + 1) as usize;
        let cube = Volume::new([wide; 3], [p.x + self.low, p.y + self.low, p.z + self.low]);
        let mut rough = vec![0f32; cube.len()];
        noise.add(&mut rough, &cube, 1.0, 1.0, 1.0);

        let near = |a: BlockPos, b: BlockPos, more: i32| {
            let d = [a.x - b.x, a.y - b.y, a.z - b.z].map(|v| v as f64);
            1.0 / (d[0] * d[0] + d[1] * d[1] + d[2] * d[2] + more as f64).sqrt()
        };
        let keep = |s: State| self.keeps[s.block() as usize];
        let mut spots = Vec::new();
        for q in between(p.add(self.low, self.low, self.low), p.add(self.high, self.high, self.high)) {
            let i = cube.index((q.x - cube.min[0]) as usize, (q.y - cube.min[1]) as usize, (q.z - cube.min[2]) as usize);
            let bump = rough[i] as f64 * self.rough;
            let shell = points.iter().fold(0.0, |sum, (c, more)| sum + (near(q, *c, *more) + bump));
            if shell < outer {
                continue;
            }
            if shell >= air {
                let s = self.filling.pick(w, r, q);
                put_unless(w, q, s, keep);
                continue;
            }
            if cracked && cracks.iter().fold(0.0, |sum, c| sum + (near(q, *c, self.crack_offset) + bump)) >= crack {
                put_unless(w, q, AIR, keep);
                for d in Dir::ALL {
                    let at = q.rel(d);
                    let s = w.get(at);
                    if s.has_fluid() {
                        w.schedule_fluid(at, s.info().fluid, 0);
                    }
                }
            } else if shell >= inner {
                let other = (r.next_float() as f64) < self.other_chance;
                let s = if other { &self.other } else { &self.inner }.pick(w, r, q);
                put_unless(w, q, s, keep);
                if (!self.only_other || other) && (r.next_float() as f64) < self.crystal_chance {
                    spots.push(q);
                }
            } else {
                let s = if shell >= middle { &self.middle } else { &self.outer }.pick(w, r, q);
                put_unless(w, q, s, keep);
            }
        }
        for q in spots {
            let crystal = any(&self.crystals, r);
            for d in Dir::ALL {
                let at = q.rel(d);
                let old = w.get(at);
                if old.is_air() || old.is(block::WATER) && old.is_full_water() {
                    let s = crystal.with(Prop::Facing, d.id()).with_bool(Prop::Waterlogged, old.is_source());
                    put_unless(w, at, s, keep);
                    break;
                }
            }
        }
        true
    }
}

// ---- dungeons ----

/// Turns a chest away from the wall behind it.
pub fn turn_chest(w: &World, p: BlockPos, s: State) -> State {
    let solid = |d: Dir| w.get(p.rel(d)).solid_render();
    let mut wall = None;
    for d in Dir::HORIZONTAL {
        if w.get(p.rel(d)).is(block::CHEST) {
            return s;
        }
        if solid(d) {
            if wall.is_some() {
                wall = None;
                break;
            }
            wall = Some(d);
        }
    }
    if let Some(d) = wall {
        return s.with(Prop::Facing, d.opposite().id());
    }
    let mut d = Dir::from_id(s.val(Prop::Facing));
    for turn in [Dir::opposite, Dir::clockwise, Dir::opposite] {
        if solid(d) {
            d = turn(d);
        }
    }
    s.with(Prop::Facing, d.id())
}

pub fn dungeon(w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
    let xr = r.next_int_bounded(2) + 2;
    let zr = r.next_int_bounded(2) + 2;
    let (ex, ez) = (xr + 1, zr + 1);
    let mut holes = 0;
    for x in -ex..=ex {
        for y in -1..=4 {
            for z in -ez..=ez {
                let q = p.add(x, y, z);
                if (y == -1 || y == 4) && !w.get(q).solid() {
                    return false;
                }
                let wall = x.abs() == ex || z.abs() == ez;
                if wall && y == 0 && w.get(q).is_air() && w.get(q.rel(Dir::Up)).is_air() {
                    holes += 1;
                }
            }
        }
    }
    if !(1..=5).contains(&holes) {
        return false;
    }
    let keep = |s: State| s.tag(T::FeaturesCannotReplace);
    let air = default_state(block::CAVE_AIR);
    for x in -ex..=ex {
        for y in (-1..=3).rev() {
            for z in -ez..=ez {
                let q = p.add(x, y, z);
                let s = w.get(q);
                if x.abs() == ex || y == -1 || z.abs() == ez {
                    if q.y >= w.low() && !w.get(q.rel(Dir::Down)).solid() {
                        w.set(q, air, flag::CLIENTS);
                    } else if s.solid() && !s.is(block::CHEST) {
                        let mossy = y == -1 && r.next_int_bounded(4) != 0;
                        put_unless(w, q, default_state(if mossy { block::MOSSY_COBBLESTONE } else { block::COBBLESTONE }), keep);
                    }
                } else if !s.is(block::CHEST) && !s.is(block::SPAWNER) {
                    put_unless(w, q, air, keep);
                }
            }
        }
    }
    for _ in 0..2 {
        for _ in 0..3 {
            let x = r.next_int_bounded(xr * 2 + 1) - xr;
            let q = p.add(x, 0, r.next_int_bounded(zr * 2 + 1) - zr);
            if w.get(q).is_air() && Dir::HORIZONTAL.iter().filter(|d| w.get(q.rel(**d)).solid()).count() == 1 {
                let chest = turn_chest(w, q, default_state(block::CHEST));
                put_unless(w, q, chest, keep);
                container::set_loot(w, r, q, "chests/simple_dungeon");
                break;
            }
        }
    }
    put_unless(w, p, default_state(block::SPAWNER), keep);
    if let Some(e) = w.block_entity(p)
        && let Data::Spawner(s) = &mut e.data
    {
        s.kind = Some(any(&[entity::SKELETON, entity::ZOMBIE, entity::ZOMBIE, entity::SPIDER], r));
    }
    true
}

// ---- lichen ----

pub struct Growth {
    what: Creeper,
    reach: i32,
    faces: Vec<Dir>,
    spreads: f32,
    ground: Vec<bool>,
}

impl Growth {
    pub fn read(j: &Json) -> Self {
        let on = |k: &str| j[k] == true;
        let mut faces = Vec::new();
        faces.extend(on("can_place_on_ceiling").then_some(Dir::Up));
        faces.extend(on("can_place_on_floor").then_some(Dir::Down));
        if on("can_place_on_wall") {
            faces.extend(Dir::HORIZONTAL);
        }
        Self {
            what: Creeper { block: state(&j["block"]).block(), near: false },
            reach: int(j, "search_range", 10),
            faces,
            spreads: num(j, "chance_of_spreading", 0.5),
            ground: block_set(&j["can_be_placed_on"]),
        }
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        if !wet_or_air(w.get(p)) {
            return false;
        }
        let mut ways = self.faces.clone();
        shuffle(&mut ways, r);
        if self.put(w, r, p, &ways) {
            return true;
        }
        for d in ways {
            let mut faces: Vec<Dir> = self.faces.iter().copied().filter(|f| *f != d.opposite()).collect();
            shuffle(&mut faces, r);
            // Mojang looks at the same neighbour again and again, so once is enough.
            let q = p.rel(d);
            let s = w.get(q);
            if self.reach > 0 && (wet_or_air(s) || s.is(self.what.block)) && self.put(w, r, q, &faces) {
                return true;
            }
        }
        false
    }

    fn put(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos, faces: &[Dir]) -> bool {
        let old = w.get(p);
        let Some(d) = faces.iter().find(|d| self.ground[w.get(p.rel(**d)).block() as usize]) else { return false };
        if !connect::face_fits(w, self.what.block, old, p, *d) {
            return false;
        }
        let new = self.what.on(old, *d);
        w.set_all(p, new);
        w.mark(p);
        if r.next_float() < self.spreads {
            self.what.creep(w, r, new, p, *d, true);
        }
        true
    }
}

// ---- dripstone ----

/// The block of a kind of spikes, the spikes, and what may turn into the block.
struct Stone {
    base: State,
    spike: State,
    through: Vec<bool>,
}

impl Stone {
    fn read(j: &Json) -> Self {
        Self { base: state(&j["base_block"]), spike: state(&j["pointed_block"]), through: block_set(&j["replaceable_blocks"]) }
    }

    fn holds(&self, s: State) -> bool {
        s.is(self.base.block()) || self.through[s.block() as usize]
    }

    fn turn(&self, w: &mut World, p: BlockPos) -> bool {
        let fits = self.through[w.get(p).block() as usize];
        if fits {
            w.set(p, default_state(self.base.block()), flag::CLIENTS);
        }
        fits
    }

    /// `attached` marks the block at the root as such.
    fn grow(&self, w: &mut World, mut p: BlockPos, tip: Dir, tall: i32, merged: bool, attached: bool) {
        if !self.holds(w.get(p.rel(tip.opposite()))) {
            return;
        }
        let info = self.spike.block_info();
        for left in (1..=tall).rev() {
            let part = match left {
                1 if merged => "tip_merge",
                1 => "tip",
                2 => "frustum",
                _ if left == tall => "base",
                _ => "middle",
            };
            let way = if tip == Dir::Up { "up" } else { "down" };
            let mut s = info.state_with([("vertical_direction", way), ("thickness", part)].into_iter());
            if attached && left == tall && s.get(Prop::Attached).is_some() {
                s = s.with_bool(Prop::Attached, true);
            }
            let wet = w.get(p).is_water();
            w.set(p, s.with_bool(Prop::Waterlogged, wet), flag::CLIENTS);
            p = p.rel(tip);
        }
    }
}

/// A single spike with some stone around its root.
pub struct Drip {
    stone: Stone,
    taller: f32,
    spread: [f32; 3],
}

impl Drip {
    pub fn read(j: &Json) -> Self {
        Self {
            stone: Stone::read(j),
            taller: num(j, "chance_of_taller_generation", 0.2),
            spread: [num(j, "chance_of_directional_spread", 0.7), num(j, "chance_of_spread_radius2", 0.5), num(j, "chance_of_spread_radius3", 0.5)],
        }
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let holds = |d: Dir| self.stone.holds(w.get(p.rel(d)));
        let tip = match (holds(Dir::Up), holds(Dir::Down)) {
            (true, true) => {
                if r.next_bool() {
                    Dir::Down
                } else {
                    Dir::Up
                }
            }
            (true, false) => Dir::Down,
            (false, true) => Dir::Up,
            _ => return false,
        };
        let root = p.rel(tip.opposite());
        self.stone.turn(w, root);
        for d in Dir::HORIZONTAL {
            let mut q = root.rel(d);
            for (i, chance) in self.spread.iter().enumerate() {
                if r.next_float() > *chance {
                    break;
                }
                if i > 0 {
                    q = q.rel(any(&Dir::ALL, r));
                }
                self.stone.turn(w, q);
            }
        }
        let tall = if r.next_float() < self.taller && wet_or_air(w.get(p.rel(tip))) { 2 } else { 1 };
        self.stone.grow(w, p, tip, tall, false, false);
        true
    }
}

/// Many spikes on the floor and the ceiling of a cave.
pub struct Drips {
    stone: Stone,
    reach: i32,
    height: Count,
    radius: Count,
    differ: i32,
    deviation: i32,
    thickness: Count,
    density: Float,
    wetness: Float,
    edge_chance: f32,
    edge: i32,
    center: i32,
    /// On the floor, on the ceiling.
    sides: [bool; 2],
    attached: bool,
    wet: bool,
}

impl Drips {
    pub fn read(j: &Json) -> Self {
        let count = |k: &str| Count::read(&j[k]);
        Self {
            stone: Stone::read(j),
            reach: int(j, "floor_to_ceiling_search_range", 1),
            height: count("height"),
            radius: count("radius"),
            differ: int(j, "max_stalagmite_stalactite_height_diff", 0),
            deviation: int(j, "height_deviation", 1),
            thickness: count("speleothem_block_layer_thickness"),
            density: Float::read(&j["density"]),
            wetness: Float::read(&j["wetness"]),
            edge_chance: num(j, "chance_of_speleothem_at_max_distance_from_center", 0.0),
            edge: int(j, "max_distance_from_edge_affecting_chance_of_speleothem", 1),
            center: int(j, "max_distance_from_center_affecting_height_bias", 1),
            sides: ["ceiling_only", "floor_only"].map(|k| j["placement_options"]["placement_mode"] != k),
            attached: j["placement_options"]["base_block_transformer"] == "set_attached",
            wet: j["placement_options"]["allow_water_placement"] != false,
        }
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        if !wet_or_air(w.get(p)) {
            return false;
        }
        let height = self.height.pick(r);
        let wetness = self.wetness.get(r);
        let density = self.density.get(r);
        let (xr, zr) = (self.radius.pick(r), self.radius.pick(r));
        for x in -xr..=xr {
            for z in -zr..=zr {
                let edge = (xr - x.abs()).min(zr - z.abs());
                let part = edge as f32 / self.edge as f32;
                let chance = if part > 1.0 { 1.0 } else { self.edge_chance + part * (1.0 - self.edge_chance) };
                self.pillar(w, r, p.add(x, 0, z), x.abs() + z.abs(), wetness, chance as f64, height, density);
            }
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn pillar(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos, far: i32, wetness: f32, chance: f64, height: i32, density: f32) {
        let free = |s: State| if self.wet { wet_or_air(s) } else { s.is_air() };
        let Some((mut floor, mut ceiling)) = column(w, p, self.reach, free, |s| !wet_or_air(s)) else { return };
        // Spikes on one side only are never higher than the cave.
        let mut height = height;
        if self.sides != [true; 2] {
            height = ceiling.zip(floor).map_or(height, |(c, f)| height.min(c - f - 1));
            floor = floor.filter(|_| self.sides[0]);
            ceiling = ceiling.filter(|_| self.sides[1]);
        }
        if floor.is_none() && ceiling.is_none() {
            return;
        }
        let at = |y: i32| BlockPos::new(p.x, y, p.z);
        let pool = r.next_float() < wetness;
        if let Some(y) = floor
            && pool
            && self.holds_pool(w, at(y))
        {
            floor = Some(y - 1);
            w.set(at(y), default_state(block::WATER), flag::CLIENTS);
        }
        let lava = |w: &World, y: i32| w.get(at(y)).is(block::LAVA);
        let wants = r.next_double() < chance;
        let mut hanging = 0;
        if let Some(y) = ceiling
            && wants
            && !lava(w, y)
        {
            self.coat(w, r, at(y), Dir::Up);
            let most = floor.map_or(height, |f| height.min(y - f));
            hanging = self.length(r, far, density, most);
        }
        let wants = r.next_double() < chance;
        let mut standing = 0;
        if let Some(y) = floor
            && wants
            && !lava(w, y)
        {
            self.coat(w, r, at(y), Dir::Down);
            standing = match ceiling {
                Some(_) => (hanging + r.next_int_between_inclusive(-self.differ, self.differ)).max(0),
                None => self.length(r, far, density, height),
            };
        }
        if let (Some(c), Some(f)) = (ceiling, floor)
            && c - hanging <= f + standing
        {
            let low = (c - hanging).max(f + 1);
            let high = (f + standing).min(c - 1);
            let meet = r.next_int_between_inclusive(low, high + 1);
            (hanging, standing) = (c - meet, meet - 1 - f);
        }
        // Only as far as there is still room.
        let room = |w: &World, y: i32, d: Dir, most: i32| (0..most).take_while(|i| free(w.get(at(y).rel_n(d, *i)))).count() as i32;
        hanging = ceiling.map_or(hanging, |y| room(w, y - 1, Dir::Down, hanging));
        standing = floor.map_or(standing, |y| room(w, y + 1, Dir::Up, standing));
        let whole = ceiling.zip(floor).map(|(c, f)| c - f - 1);
        let merged = r.next_bool() && hanging > 0 && standing > 0 && whole == Some(hanging + standing);
        if let Some(y) = ceiling {
            self.stone.grow(w, at(y - 1), Dir::Down, hanging, merged, self.attached);
        }
        if let Some(y) = floor {
            self.stone.grow(w, at(y + 1), Dir::Up, standing, merged, self.attached);
        }
    }

    fn length(&self, r: &mut impl RandomSource, far: i32, density: f32, most: i32) -> i32 {
        if r.next_float() > density {
            return 0;
        }
        let part = far as f64 / self.center as f64;
        let half = most as f64 / 2.0;
        let mean = if part > 1.0 { 0.0 } else { lerp(part, half, 0.0) } as f32;
        (mean + r.next_gaussian() as f32 * self.deviation as f32).clamp(0.0, most as f32) as i32
    }

    fn coat(&self, w: &mut World, r: &mut impl RandomSource, mut p: BlockPos, d: Dir) {
        for _ in 0..self.thickness.pick(r) {
            if !self.stone.turn(w, p) {
                return;
            }
            p = p.rel(d);
        }
    }

    fn holds_pool(&self, w: &World, p: BlockPos) -> bool {
        let s = w.get(p);
        let beside = |d: Dir| {
            let s = w.get(p.rel(d));
            s.tag(T::BaseStoneOverworld) || s.is_water()
        };
        !s.is(block::WATER)
            && !s.is(self.stone.base.block())
            && !s.is(self.stone.spike.block())
            && !w.get(p.rel(Dir::Up)).is_water()
            && Dir::HORIZONTAL.into_iter().all(beside)
            && beside(Dir::Down)
    }
}

/// Large columns of dripstone or ice, bent by a wind.
pub struct Dripstone {
    what: State,
    through: Vec<bool>,
    reach: i32,
    radius: (i32, i32),
    scale: Float,
    ratio: f32,
    /// Of the hanging and the standing one.
    blunt: [Float; 2],
    wind: Float,
    wind_radius: i32,
    wind_blunt: f32,
}

/// One end of a column.
struct Cone {
    root: BlockPos,
    up: bool,
    radius: i32,
    blunt: f64,
    scale: f64,
}

struct Wind {
    y: i32,
    speed: [f64; 2],
    most: i32,
}

impl Wind {
    fn blow(&self, p: BlockPos) -> BlockPos {
        let by = (self.y - p.y) as f64;
        let [x, z] = self.speed.map(|v| floor(v * by).clamp(-self.most, self.most));
        p.add(x, 0, z)
    }
}

impl Cone {
    fn height(&self, at: f32) -> i32 {
        let d = (at as f64).max(self.blunt);
        let r = d / self.radius as f64 * 0.384;
        let a = 0.75 * java::pow(r, 1.3333333333333333);
        let b = java::pow(r, 0.6666666666666666);
        let c = 0.3333333333333333 * java::log(r);
        ((self.scale * (a - b - c)).max(0.0) / 0.384 * self.radius as f64) as i32
    }

    /// Moves into the rock and gets thinner until the rock holds it.
    fn anchor(&mut self, w: &World, wind: &Wind) -> bool {
        while self.radius > 1 {
            let mut p = self.root;
            for _ in 0..self.height(0.0).min(10) {
                if w.get(p).is(block::LAVA) {
                    return false;
                }
                if embedded(w, wind.blow(p), self.radius) {
                    self.root = p;
                    return true;
                }
                p = p.rel(if self.up { Dir::Down } else { Dir::Up });
            }
            self.radius /= 2;
        }
        false
    }

    fn place(&self, w: &mut World, r: &mut impl RandomSource, wind: &Wind, what: State) {
        for x in -self.radius..=self.radius {
            for z in -self.radius..=self.radius {
                let d = ((x * x + z * z) as f32).sqrt();
                if d > self.radius as f32 {
                    continue;
                }
                let mut tall = self.height(d);
                if tall <= 0 {
                    continue;
                }
                if (r.next_float() as f64) < 0.2 {
                    tall = (tall as f32 * (r.next_float() * (1.0 - 0.8) + 0.8)) as i32;
                }
                let mut p = self.root.add(x, 0, z);
                let top = if self.up { w.bare_height(false, p) } else { i32::MAX };
                let mut out = false;
                for _ in 0..tall {
                    if p.y >= top {
                        break;
                    }
                    let q = wind.blow(p);
                    let s = w.get(q);
                    if open(s) {
                        out = true;
                        w.set(q, what, flag::CLIENTS);
                    } else if out && s.tag(T::BaseStoneOverworld) {
                        break;
                    }
                    p = p.rel(if self.up { Dir::Up } else { Dir::Down });
                }
            }
        }
    }
}

fn embedded(w: &World, p: BlockPos, radius: i32) -> bool {
    if open(w.get(p)) {
        return false;
    }
    let step = 6.0 / radius as f32;
    let mut angle = 0.0f32;
    while angle < PI * 2.0 {
        let x = (mth::cos(angle as f64) * radius as f32) as i32;
        let z = (mth::sin(angle as f64) * radius as f32) as i32;
        if open(w.get(p.add(x, 0, z))) {
            return false;
        }
        angle += step;
    }
    true
}

impl Dripstone {
    pub fn read(j: &Json) -> Self {
        let float = |k: &str| Float::read(&j[k]);
        Self {
            what: default_state(state(&j["base_block"]).block()),
            through: block_set(&j["replaceable_blocks"]),
            reach: int(j, "floor_to_ceiling_search_range", 30),
            radius: Count::read(&j["column_radius"]).range(),
            scale: float("height_scale"),
            ratio: num(j, "max_column_radius_to_cave_height_ratio", 0.0),
            blunt: [float("stalactite_bluntness"), float("stalagmite_bluntness")],
            wind: float("wind_speed"),
            wind_radius: int(j, "min_radius_for_wind", 0),
            wind_blunt: num(j, "min_bluntness_for_wind", 0.0),
        }
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let edge = |s: State| s.is(self.what.block()) || self.through[s.block() as usize] || s.is(block::LAVA);
        let Some((Some(floor), Some(ceiling))) = column(w, p, self.reach, wet_or_air, edge) else { return false };
        let height = ceiling - floor - 1;
        if height < 4 {
            return false;
        }
        let (min, max) = self.radius;
        let most = ((height as f32 * self.ratio) as i32).clamp(min, max);
        let radius = r.next_int_between_inclusive(min, most);
        let mut cone = |y: i32, up: bool| {
            let blunt = self.blunt[up as usize].get(r) as f64;
            Cone { root: BlockPos::new(p.x, y, p.z), up, radius, blunt, scale: self.scale.get(r) as f64 }
        };
        let mut both = [cone(ceiling - 1, false), cone(floor + 1, true)];
        let windy = both.iter().all(|c| c.radius >= self.wind_radius && c.blunt >= self.wind_blunt as f64);
        let mut wind = Wind { y: p.y, speed: [0.0; 2], most: 0 };
        if windy {
            let speed = self.wind.get(r);
            let way = (r.next_float() * PI) as f64;
            wind.speed = [mth::cos(way) * speed, mth::sin(way) * speed].map(|v| v as f64);
            wind.most = 16 - radius;
        }
        let good = both.each_mut().map(|c| c.anchor(w, &wind));
        for (c, _) in both.iter().zip(good).filter(|c| c.1) {
            c.place(w, r, &wind, self.what);
        }
        true
    }
}

// ---- crevasses ----

/// A crack in the ice, partly full of water.
pub struct Crevasse {
    wide: i32,
    long: i32,
    fewest: usize,
    /// How far the ground is looked for: from one step to the next, and around a step.
    reach: [i32; 2],
    twist: f32,
    taper: f32,
    turn: f32,
    depth: Count,
    fill: Count,
    top: Provider,
    fluid: Provider,
    through: Test,
    wall: Test,
}

/// A place where the crack goes down.
struct Shaft {
    top: BlockPos,
    was: State,
    low: i32,
}

type Shafts = std::collections::BTreeMap<(i32, i32), Shaft>;

impl Crevasse {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        let n = |k: &str| int(j, k, 1);
        let part = |k: &str| num(j, k, 0.0);
        Ok(Self {
            wide: n("max_width"),
            long: n("max_length"),
            fewest: n("min_footprint") as usize,
            reach: [n("cursor_surface_search_range"), n("column_surface_search_range")],
            twist: part("twistiness"),
            taper: part("tapering"),
            turn: part("turn_factor"),
            depth: Count::read(&j["carve_depth"]),
            fill: Count::read(&j["fill_depth"]),
            top: f.provider(&j["surface_block"])?,
            fluid: f.provider(&j["fill_block"])?,
            through: Test::read(&j["carvable_blocks"]),
            wall: Test::read(&j["acceptable_barrier"]),
        })
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let depth = self.depth.pick(r);
        if p.y <= w.low() + depth {
            return false;
        }
        let yaw = r.next_float() * (PI * 2.0);
        let fill = self.fill.pick(r);
        let mut all = Shafts::new();
        for side in [0.0, PI] {
            self.branch(w, r, p, depth, yaw + side, &mut all);
        }
        let all = connected(&all, p);
        if all.len() < self.fewest {
            return false;
        }
        let level = all.values().map(|s| s.top.y - 1).min().unwrap_or(p.y).min(p.y - fill);
        for s in all.values() {
            self.dig(w, r, &all, s, level);
        }
        true
    }

    /// The first ground under open air around a height.
    fn ground(&self, w: &World, p: BlockPos, reach: i32) -> Option<BlockPos> {
        let top = p.y + reach / 2;
        let at = |y: i32| BlockPos::new(p.x, y, p.z);
        let mut free = w.get(at(top + 1)).is_air();
        for y in ((top - reach).max(w.low())..=top).rev() {
            if free && self.through.holds(w, at(y)) {
                return Some(at(y));
            }
            free = w.get(at(y)).is_air();
        }
        None
    }

    fn branch(&self, w: &World, r: &mut impl RandomSource, p: BlockPos, depth: i32, mut yaw: f32, all: &mut Shafts) {
        let (mut x, mut y, mut z) = (p.x as f64, p.y, p.z as f64);
        let mut bend = 0.0f32;
        let steps = self.long / 2;
        for step in 0..steps {
            x += java::cos(yaw as f64);
            z += java::sin(yaw as f64);
            let way = r.next_gaussian() as f32;
            bend = bend * 0.5 + way * r.next_float() * self.twist;
            yaw += bend * self.turn;
            let (bx, bz) = (floor(x), floor(z));
            let Some(here) = self.ground(w, BlockPos::new(bx, y, bz), self.reach[0]) else { continue };
            let size = 1.0 - step as f32 / steps as f32 * self.taper;
            let radius = (self.wide as f32 * 0.5 * size).max(0.5);
            let deepest = ((depth as f32 * size) as i32).max(1);
            let n = radius.ceil() as i32;
            for (dx, dz) in (-n..=n).flat_map(|x| (-n..=n).map(move |z| (x, z))) {
                let at = (bx + dx, bz + dz);
                if (dx * dx + dz * dz) as f64 > (radius * radius) as f64 || all.contains_key(&at) {
                    continue;
                }
                let Some(top) = self.ground(w, BlockPos::new(at.0, here.y, at.1), self.reach[1]) else { continue };
                let below = (1..deepest).take_while(|i| self.through.holds(w, top.add(0, -i, 0))).count() as i32;
                all.insert(at, Shaft { top, was: w.get(top), low: top.y - below });
            }
            y = here.y;
        }
    }

    fn dig(&self, w: &mut World, r: &mut impl RandomSource, all: &Shafts, s: &Shaft, level: i32) {
        let mut any = false;
        for y in (s.low..=s.top.y).rev() {
            let p = BlockPos::new(s.top.x, y, s.top.z);
            let fluid = self.fluid.maybe(w, r, p).filter(|_| y <= level);
            if fluid.is_none() && Dir::HORIZONTAL.iter().any(|d| w.get(p.rel(*d)).has_fluid()) {
                break;
            }
            let new = fluid.unwrap_or(AIR);
            let open = |w: &World, q: BlockPos| !self.wall.holds(w, q) && !w.get(q).is(new.block());
            for d in Dir::HORIZONTAL {
                let q = p.rel(d);
                if open(w, q) && !all.get(&(q.x, q.z)).is_some_and(|o| (o.low..=o.top.y).contains(&y)) {
                    w.set(q, s.was, flag::CLIENTS);
                }
            }
            w.set(p, new, flag::CLIENTS);
            if fluid.is_some() && y == s.low && open(w, p.rel(Dir::Down)) {
                w.set(p.rel(Dir::Down), s.was, flag::CLIENTS);
            }
            any = true;
        }
        if any && let Some(top) = self.top.maybe(w, r, s.top) {
            w.set(s.top, top, flag::CLIENTS);
        }
    }
}

/// What hangs together with the start without steps higher than one block.
fn connected(all: &Shafts, start: BlockPos) -> Shafts {
    let beside = |p: BlockPos| Dir::HORIZONTAL.into_iter().filter_map(move |d| all.get(&(p.rel(d).x, p.rel(d).z)));
    let flat = |s: &Shaft| beside(s.top).all(|o| (s.top.y - o.top.y).abs() <= 1);
    let mut out = Shafts::new();
    let mut open: Vec<&Shaft> = all.get(&(start.x, start.z)).into_iter().collect();
    while let Some(s) = open.pop() {
        if !out.contains_key(&(s.top.x, s.top.z)) && flat(s) {
            out.insert((s.top.x, s.top.z), Shaft { ..*s });
            open.extend(beside(s.top));
        }
    }
    out
}

// ---- roots of azaleas ----

pub struct Roots {
    tree: Placed,
    room: i32,
    level: i32,
    differ: i32,
    radius: i32,
    through: Vec<bool>,
    dirt: Provider,
    tries: i32,
    tall: i32,
    hang_radius: i32,
    hang_span: i32,
    hanging: Provider,
    hang_tries: i32,
    wet: i32,
    spot: Test,
}

impl Roots {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        let n = |k: &str| int(j, k, 0);
        Ok(Self {
            tree: f.placed(&j["feature"])?,
            room: n("required_vertical_space_for_tree"),
            level: n("level_test_distance"),
            differ: n("max_level_deviation"),
            radius: n("root_radius"),
            through: block_set(&j["root_replaceable"]),
            dirt: f.provider(&j["root_state_provider"])?,
            tries: n("root_placement_attempts"),
            tall: n("root_column_max_height"),
            hang_radius: n("hanging_root_radius"),
            hang_span: n("hanging_roots_vertical_span"),
            hanging: f.provider(&j["hanging_root_state_provider"])?,
            hang_tries: n("hanging_root_placement_attempts"),
            wet: n("allowed_vertical_water_for_tree"),
            spot: Test::read(&j["allowed_tree_position"]),
        })
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        if !w.get(p).is_air() {
            return false;
        }
        if self.tree(w, r, p) {
            let off = |r: &mut _, n: i32| RandomSource::next_int_bounded(r, n) - RandomSource::next_int_bounded(r, n);
            for _ in 0..self.hang_tries {
                let x = off(r, self.hang_radius);
                let y = off(r, self.hang_span);
                let q = p.add(x, y, off(r, self.hang_radius));
                if !w.get(q).is_air() {
                    continue;
                }
                let s = self.hanging.pick(w, r, q);
                let up = q.rel(Dir::Up);
                if w.can_survive(s, q) && w.firm(w.get(up), up, Dir::Down, Support::Full) {
                    w.set(q, s, flag::CLIENTS);
                }
            }
        }
        true
    }

    /// Goes up to the surface, grows a tree there, and turns the way into rooted dirt.
    fn tree(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        for i in 1..=self.tall {
            let q = p.add(0, i, 0);
            if w.height(Height::WorldSurface, q) < q.y {
                return false;
            }
            if !self.spot.holds(w, q) || !self.fits(w, q) {
                continue;
            }
            let ground = w.get(q.rel(Dir::Down));
            if ground.is_lava() || !ground.solid() {
                return false;
            }
            if self.tree.place(w, r, q) {
                for y in p.y..p.y + i - 1 {
                    for _ in 0..self.tries {
                        let x = r.next_int_bounded(self.radius) - r.next_int_bounded(self.radius);
                        let z = r.next_int_bounded(self.radius) - r.next_int_bounded(self.radius);
                        let q = BlockPos::new(p.x + x, y, p.z + z);
                        if self.through[w.get(q).block() as usize] {
                            let s = self.dirt.pick(w, r, q);
                            w.set(q, s, flag::CLIENTS);
                        }
                    }
                }
                return true;
            }
        }
        false
    }

    fn fits(&self, w: &World, p: BlockPos) -> bool {
        let room = (1..=self.room).all(|i| {
            let s = w.get(p.add(0, i, 0));
            s.is_air() || i < self.wet && s.is_water()
        });
        room && (self.level <= 0
            || Dir::HORIZONTAL.iter().all(|d| {
                let q = p.rel_n(*d, self.level);
                !w.get(q.add(0, -self.differ, 0)).is_air() && w.get(q.add(0, self.differ, 0)).is_air()
            }))
    }
}
