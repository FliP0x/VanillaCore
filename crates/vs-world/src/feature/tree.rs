//! Trees: a trunk, foliage at the points the trunk names, and decorations.

use super::provider::{block_set, direction};
use super::{Count, Files, GROW, Provider, list, name, small};
use crate::blocks;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::world::World;
use serde_json::Value as Json;
use vs_data::ids::{BlockTag as T, Prop, block, val};
use vs_data::{AIR, DataError, State, Support, default_state};
use vs_math::hash::JavaHashSet;
use vs_math::mth;
use vs_math::random::RandomSource;

enum Trunk {
    Straight,
    Forking,
    Giant,
    MegaJungle,
    DarkOak,
    Fancy,
    Bending { leaves_from: i32, bend: Count },
    Upwards { steps: Count, chance: f32, long: Count, through: Vec<bool> },
    Cherry { branches: Count, long: Count, start: (i32, i32), end: Count },
    Poplar { above: Count, branches: Count },
}

enum Crown {
    Blob(i32),
    Bush(i32),
    Fancy(i32),
    Spruce(Count),
    Pine(Count),
    Acacia,
    DarkOak,
    MegaJungle(i32),
    MegaPine(Count),
    Spread(Count, i32),
    /// Height, then the chances of: a hole below, a missing corner, a hanging leaf and a second one.
    Cherry(Count, [f32; 4]),
    Poplar(Count, f32),
}

struct Roots {
    lift: Count,
    what: Provider,
    above: Option<(Provider, f32)>,
    through: Vec<bool>,
    muddy_in: Vec<bool>,
    muddy: Provider,
    wide: i32,
    long: usize,
    skew: f32,
}

enum Extra {
    TrunkVine,
    LeaveVine(f32),
    Cocoa(f32),
    Beehive(f32),
    Podzol(Provider),
    OnLeaves { chance: f32, wide: i32, high: i32, what: Provider, room: i32, ways: Vec<Dir> },
    OnLogs { chance: f32, what: Provider, ways: Vec<Dir> },
    Ground { tries: i32, wide: i32, high: i32, what: Provider },
    CreakingHeart(f32),
    PaleMoss { leaves: f32, trunk: f32, ground: f32 },
    Shelf(f32),
}

pub struct Tree {
    log: Provider,
    leaf: Provider,
    below: Provider,
    height: [i32; 3],
    trunk: Trunk,
    crown: Crown,
    radius: Count,
    offset: Count,
    /// Free space needed: up to which height the first width counts, the width there and above, for
    /// tall trees also the number of top layers and their width.
    size: Size,
    vines_ok: bool,
    roots: Option<Roots>,
    extras: Vec<Extra>,
}

struct Size {
    limit: i32,
    upper: Option<i32>,
    widths: [i32; 3],
    clipped: Option<i32>,
}

impl Size {
    fn at(&self, tall: i32, y: i32) -> i32 {
        match self.upper {
            _ if y < self.limit => self.widths[0],
            Some(u) if y >= tall - u => self.widths[2],
            _ => self.widths[1],
        }
    }
}

/// Where foliage goes.
#[derive(Clone, Copy)]
struct Tuft {
    at: BlockPos,
    wider: i32,
    double: bool,
}

/// The tree while it grows.
struct Growing<'a, R> {
    t: &'a Tree,
    w: &'a mut World,
    r: &'a mut R,
    roots: JavaHashSet<BlockPos>,
    logs: JavaHashSet<BlockPos>,
    leaves: JavaHashSet<BlockPos>,
    extras: JavaHashSet<BlockPos>,
}

impl Tree {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        let int = |j: &Json, k: &str, or: i32| j[k].as_i64().map_or(or, |v| v as i32);
        let num = |j: &Json, k: &str| j[k].as_f64().unwrap_or(0.0) as f32;
        let count = |j: &Json, k: &str| Count::read(&j[k]);
        let (t, c, m) = (&j["trunk_placer"], &j["foliage_placer"], &j["minimum_size"]);
        let trunk = match name(&t["type"]) {
            "forking_trunk_placer" => Trunk::Forking,
            "giant_trunk_placer" => Trunk::Giant,
            "mega_jungle_trunk_placer" => Trunk::MegaJungle,
            "dark_oak_trunk_placer" => Trunk::DarkOak,
            "fancy_trunk_placer" => Trunk::Fancy,
            "bending_trunk_placer" => Trunk::Bending { leaves_from: int(t, "min_height_for_leaves", 1), bend: count(t, "bend_length") },
            "upwards_branching_trunk_placer" => Trunk::Upwards {
                steps: count(t, "extra_branch_steps"),
                chance: num(t, "place_branch_per_log_probability"),
                long: count(t, "extra_branch_length"),
                through: block_set(&t["can_grow_through"]),
            },
            "cherry_trunk_placer" => Trunk::Cherry {
                branches: count(t, "branch_count"),
                long: count(t, "branch_horizontal_length"),
                start: count(t, "branch_start_offset_from_top").range(),
                end: count(t, "branch_end_offset_from_top"),
            },
            "poplar_trunk_placer" => Trunk::Poplar { above: count(t, "trunk_height_above_branches"), branches: count(t, "branch_amount") },
            _ => Trunk::Straight,
        };
        let height = int(c, "height", 0);
        let crown = match name(&c["type"]) {
            "bush_foliage_placer" => Crown::Bush(height),
            "fancy_foliage_placer" => Crown::Fancy(height),
            "spruce_foliage_placer" => Crown::Spruce(count(c, "trunk_height")),
            "pine_foliage_placer" => Crown::Pine(count(c, "height")),
            "acacia_foliage_placer" => Crown::Acacia,
            "dark_oak_foliage_placer" => Crown::DarkOak,
            "jungle_foliage_placer" => Crown::MegaJungle(height),
            "mega_pine_foliage_placer" => Crown::MegaPine(count(c, "crown_height")),
            "random_spread_foliage_placer" => Crown::Spread(count(c, "foliage_height"), int(c, "leaf_placement_attempts", 0)),
            "cherry_foliage_placer" => Crown::Cherry(
                count(c, "height"),
                ["wide_bottom_layer_hole_chance", "corner_hole_chance", "hanging_leaves_chance", "hanging_leaves_extension_chance"].map(|k| num(c, k)),
            ),
            "poplar_foliage_placer" => Crown::Poplar(count(c, "height"), num(c, "side_hole_chance")),
            _ => Crown::Blob(height),
        };
        let three = name(&m["type"]) == "three_layers_feature_size";
        let size = Size {
            limit: int(m, "limit", 1),
            upper: three.then(|| int(m, "upper_limit", 1)),
            widths: [int(m, "lower_size", 0), if three { int(m, "middle_size", 1) } else { int(m, "upper_size", 1) }, int(m, "upper_size", 1)],
            clipped: m["min_clipped_height"].as_i64().map(|v| v as i32),
        };
        let ro = &j["root_placer"];
        let roots = if ro.is_null() {
            None
        } else {
            let (m, a) = (&ro["mangrove_root_placement"], &ro["above_root_placement"]);
            Some(Roots {
                lift: count(ro, "trunk_offset_y"),
                what: f.provider(&ro["root_provider"])?,
                above: if a.is_null() { None } else { Some((f.provider(&a["above_root_provider"])?, num(a, "above_root_placement_chance"))) },
                through: block_set(&m["can_grow_through"]),
                muddy_in: block_set(&m["muddy_roots_in"]),
                muddy: f.provider(&m["muddy_roots_provider"])?,
                wide: int(m, "max_root_width", 0),
                long: int(m, "max_root_length", 0) as usize,
                skew: num(m, "random_skew_chance"),
            })
        };
        let extras = list(&j["decorators"]).map(|d| extra(f, d)).collect::<Result<_, _>>()?;
        Ok(Tree {
            log: f.provider(&j["trunk_provider"])?,
            leaf: f.provider(&j["foliage_provider"])?,
            below: f.provider(&j["below_trunk_provider"])?,
            height: ["base_height", "height_rand_a", "height_rand_b"].map(|k| int(t, k, 0)),
            trunk,
            crown,
            radius: count(c, "radius"),
            offset: count(c, "offset"),
            size,
            vines_ok: j["ignore_vines"] == true,
            roots,
            extras,
        })
    }

    pub fn low(&self) -> i32 {
        self.height[0]
    }

    pub fn grow(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        let new = JavaHashSet::new;
        let mut g = Growing { t: self, w, r, roots: new(), logs: new(), leaves: new(), extras: new() };
        if !g.build(p) || g.logs.is_empty() && g.leaves.is_empty() {
            return false;
        }
        if !self.extras.is_empty() {
            g.decorate(&self.extras);
        }
        g.settle();
        true
    }
}

/// A stump with its trunk lying next to it.
pub struct Fallen {
    /// Only its log matters.
    tree: Tree,
    long: Count,
    on_stump: Vec<Extra>,
    on_trunk: Vec<Extra>,
}

impl Fallen {
    pub fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        let extras = |k: &str| list(&j[k]).map(|d| extra(f, d)).collect::<Result<_, _>>();
        Ok(Self {
            tree: Tree {
                log: f.provider(&j["trunk_provider"])?,
                leaf: Provider::One(AIR),
                below: Provider::One(AIR),
                height: [0; 3],
                trunk: Trunk::Straight,
                crown: Crown::Blob(0),
                radius: Count::Always(0),
                offset: Count::Always(0),
                size: Size { limit: 0, upper: None, widths: [0; 3], clipped: None },
                vines_ok: true,
                roots: None,
                extras: Vec::new(),
            },
            long: Count::read(&j["log_length"]),
            on_stump: extras("stump_decorators")?,
            on_trunk: extras("log_decorators")?,
        })
    }

    pub fn place(&self, w: &mut World, r: &mut impl RandomSource, p: BlockPos) -> bool {
        self.lay(w, r, vec![p], None, &self.on_stump);
        let d = side(r);
        let long = self.long.pick(r) - 2;
        let mut from = p.rel_n(d, 2 + r.next_int_bounded(2)).rel(Dir::Up);
        for _ in 0..6 {
            if free_for_tree(w, from) && on_ground(w, from) {
                break;
            }
            from = from.rel(Dir::Down);
        }
        let mut gap = 0;
        for i in 0..long {
            let q = from.rel_n(d, i);
            if !free_for_tree(w, q) {
                return true;
            }
            gap = if on_ground(w, q) { 0 } else { gap + 1 };
            if gap > 2 {
                return true;
            }
        }
        self.lay(w, r, (0..long).map(|i| from.rel_n(d, i)).collect(), Some(d.axis()), &self.on_trunk);
        true
    }

    fn lay(&self, w: &mut World, r: &mut impl RandomSource, spots: Vec<BlockPos>, axis: Option<u8>, extras: &[Extra]) {
        let mut logs = JavaHashSet::new();
        for p in spots {
            let s = self.tree.log.pick(w, r, p);
            w.set_all(p, axis.map_or(s, |a| laid(s, a)));
            w.mark_above(p);
            logs.insert(p);
        }
        if !extras.is_empty() {
            let new = JavaHashSet::new;
            Growing { t: &self.tree, w, r, roots: new(), logs, leaves: new(), extras: new() }.decorate(extras);
        }
    }
}

fn free_for_tree(w: &World, p: BlockPos) -> bool {
    let s = w.get(p);
    s.is_air() || s.tag(T::ReplaceableByTrees)
}

fn on_ground(w: &World, p: BlockPos) -> bool {
    let q = p.rel(Dir::Down);
    w.firm(w.get(q), q, Dir::Up, Support::Full)
}

fn extra(f: &Files, d: &Json) -> Result<Extra, DataError> {
    let int = |k: &str, or: i32| d[k].as_i64().map_or(or, |v| v as i32);
    let num = |k: &str| d[k].as_f64().unwrap_or(0.0) as f32;
    let ways = || list(&d["directions"]).map(direction).collect();
    Ok(match name(&d["type"]) {
        "trunk_vine" => Extra::TrunkVine,
        "leave_vine" => Extra::LeaveVine(num("probability")),
        "cocoa" => Extra::Cocoa(num("probability")),
        "beehive" => Extra::Beehive(num("probability")),
        "alter_ground" => Extra::Podzol(f.provider(&d["provider"])?),
        "attached_to_leaves" => Extra::OnLeaves {
            chance: num("probability"),
            wide: int("exclusion_radius_xz", 0),
            high: int("exclusion_radius_y", 0),
            what: f.provider(&d["block_provider"])?,
            room: int("required_empty_blocks", 1),
            ways: ways(),
        },
        "attached_to_logs" => Extra::OnLogs { chance: num("probability"), what: f.provider(&d["block_provider"])?, ways: ways() },
        "place_on_ground" => Extra::Ground {
            tries: int("tries", 128),
            wide: int("radius", 2),
            high: int("height", 1),
            what: f.provider(&d["block_state_provider"])?,
        },
        "creaking_heart" => Extra::CreakingHeart(num("probability")),
        "pale_moss" => Extra::PaleMoss { leaves: num("leaves_probability"), trunk: num("trunk_probability"), ground: num("ground_probability") },
        _ => Extra::Shelf(num("probability")),
    })
}

/// `Plane.HORIZONTAL.getRandomDirection`.
fn side(r: &mut impl RandomSource) -> Dir {
    Dir::HORIZONTAL[r.next_int_bounded(4) as usize]
}

/// `Util.shuffle`.
pub fn shuffle<T>(list: &mut [T], r: &mut impl RandomSource) {
    for i in (2..=list.len()).rev() {
        list.swap(i - 1, r.next_int_bounded(i as i32) as usize);
    }
}

fn sorted(set: &JavaHashSet<BlockPos>) -> Vec<BlockPos> {
    let mut v: Vec<BlockPos> = set.iter().copied().collect();
    v.sort_by_key(|p| p.y);
    v
}

fn manhattan(a: BlockPos, b: BlockPos) -> i32 {
    (a.x - b.x).abs() + (a.y - b.y).abs() + (a.z - b.z).abs()
}

fn laid(s: State, axis: u8) -> State {
    if s.get(Prop::Axis).is_some() { s.with(Prop::Axis, axis) } else { s }
}

const UPRIGHT: u8 = val::Y;

impl<R: RandomSource> Growing<'_, R> {
    fn build(&mut self, p: BlockPos) -> bool {
        let t = self.t;
        let [base, a, b] = t.height;
        let tall = base + self.r.next_int_bounded(a + 1) + self.r.next_int_bounded(b + 1);
        let r = &mut *self.r;
        let crown = match &t.crown {
            Crown::Blob(h) | Crown::Bush(h) | Crown::Fancy(h) | Crown::MegaJungle(h) => *h,
            Crown::Spruce(c) => (tall - c.pick(r)).max(4),
            Crown::Pine(c) | Crown::MegaPine(c) | Crown::Spread(c, _) | Crown::Cherry(c, _) | Crown::Poplar(c, _) => c.pick(r),
            Crown::Acacia => 0,
            Crown::DarkOak => 4,
        };
        let mut radius = t.radius.pick(r);
        if let Crown::Pine(_) = t.crown {
            radius += r.next_int_bounded((tall - crown + 1).max(1));
        }
        let from = t.roots.as_ref().map_or(p, |ro| p.rel_n(Dir::Up, ro.lift.pick(r)));
        if p.y.min(from.y) < self.w.low() + 1 || p.y.max(from.y) + tall + 1 > self.w.high() {
            return false;
        }
        let free = self.free_height(tall, from);
        if free < tall && t.size.clipped.is_none_or(|c| free < c) {
            return false;
        }
        if let Some(ro) = &t.roots
            && !self.root(ro, p, from)
        {
            return false;
        }
        for f in self.trunk(free, from) {
            let offset = t.offset.pick(self.r);
            self.foliage(f, crown, radius, offset);
        }
        true
    }

    fn fits(&self, p: BlockPos) -> bool {
        let s = self.w.get(p);
        s.is_air() || s.tag(T::ReplaceableByTrees) || matches!(&self.t.trunk, Trunk::Upwards { through, .. } if through[s.block() as usize])
    }

    fn free(&self, p: BlockPos) -> bool {
        self.fits(p) || self.w.get(p).tag(T::Logs)
    }

    fn free_height(&self, tall: i32, p: BlockPos) -> i32 {
        for y in 0..=tall + 1 {
            let n = self.t.size.at(tall, y);
            for x in -n..=n {
                for z in -n..=n {
                    let q = p.add(x, y, z);
                    if !self.free(q) || !self.t.vines_ok && self.w.get(q).is(block::VINE) {
                        return y - 2;
                    }
                }
            }
        }
        tall
    }

    // ---- trunk ----

    fn soil(&mut self, p: BlockPos) {
        if let Some(s) = self.t.below.maybe(self.w, self.r, p) {
            self.logs.insert(p);
            self.w.set(p, s, GROW);
        }
    }

    fn log(&mut self, p: BlockPos, axis: Option<u8>) -> bool {
        if !self.fits(p) {
            return false;
        }
        let s = self.t.log.pick(self.w, self.r, p);
        self.logs.insert(p);
        self.w.set(p, axis.map_or(s, |a| laid(s, a)), GROW);
        true
    }

    fn trunk(&mut self, tall: i32, p: BlockPos) -> Vec<Tuft> {
        let tuft = |at, wider, double| Tuft { at, wider, double };
        let up = |n: i32| p.rel_n(Dir::Up, n);
        let ground = p.rel(Dir::Down);
        let square = |q: BlockPos| [q, q.add(1, 0, 0), q.add(0, 0, 1), q.add(1, 0, 1)];
        let mut out = Vec::new();
        match &self.t.trunk {
            Trunk::Straight => {
                self.soil(ground);
                (0..tall).for_each(|y| _ = self.log(up(y), None));
                out.push(tuft(up(tall), 0, false));
            }
            Trunk::Giant | Trunk::MegaJungle => {
                square(ground).into_iter().for_each(|q| self.soil(q));
                for y in 0..tall {
                    let q = up(y);
                    let four = [q, q.add(1, 0, 0), q.add(1, 0, 1), q.add(0, 0, 1)];
                    for q in &four[..if y < tall - 1 { 4 } else { 1 }] {
                        if self.free(*q) {
                            self.log(*q, None);
                        }
                    }
                }
                out.push(tuft(up(tall), 0, true));
                if let Trunk::MegaJungle = self.t.trunk {
                    let mut y = tall - 2 - self.r.next_int_bounded(4);
                    while y > tall / 2 {
                        let angle = self.r.next_float() * std::f32::consts::TAU;
                        let at = |b: i32| ((1.5 + mth::cos(angle as f64) * b as f32) as i32, (1.5 + mth::sin(angle as f64) * b as f32) as i32);
                        for b in 0..5 {
                            let (x, z) = at(b);
                            self.log(p.add(x, y - 3 + b / 2, z), None);
                        }
                        let (x, z) = at(4);
                        out.push(tuft(p.add(x, y, z), -2, false));
                        y -= 2 + self.r.next_int_bounded(4);
                    }
                }
            }
            Trunk::DarkOak => {
                square(ground).into_iter().for_each(|q| self.soil(q));
                let lean = side(self.r);
                let from = tall - self.r.next_int_bounded(4);
                let mut steps = 2 - self.r.next_int_bounded(3);
                let mut q = p;
                for y in 0..tall {
                    if y >= from && steps > 0 {
                        q = q.rel(lean);
                        steps -= 1;
                    }
                    let at = BlockPos::new(q.x, p.y + y, q.z);
                    let s = self.w.get(at);
                    if s.is_air() || s.tag(T::Leaves) {
                        square(at).into_iter().for_each(|q| _ = self.log(q, None));
                    }
                }
                let top = p.y + tall - 1;
                out.push(tuft(BlockPos::new(q.x, top, q.z), 0, true));
                for x in -1..=2 {
                    for z in -1..=2 {
                        if (0..=1).contains(&x) && (0..=1).contains(&z) || self.r.next_int_bounded(3) > 0 {
                            continue;
                        }
                        for y in 0..self.r.next_int_bounded(3) + 2 {
                            self.log(BlockPos::new(p.x + x, top - y - 1, p.z + z), None);
                        }
                        out.push(tuft(BlockPos::new(p.x + x, top, p.z + z), 0, false));
                    }
                }
            }
            Trunk::Forking => {
                self.soil(ground);
                let lean = side(self.r);
                let from = tall - self.r.next_int_bounded(4) - 1;
                let mut steps = 3 - self.r.next_int_bounded(3);
                let (mut q, mut top) = (p, None);
                for y in 0..tall {
                    if y >= from && steps > 0 {
                        q = q.rel(lean);
                        steps -= 1;
                    }
                    if self.log(BlockPos::new(q.x, p.y + y, q.z), None) {
                        top = Some(p.y + y + 1);
                    }
                }
                out.extend(top.map(|y| tuft(BlockPos::new(q.x, y, q.z), 1, false)));
                let branch = side(self.r);
                if branch != lean {
                    let start = from - self.r.next_int_bounded(2) - 1;
                    let steps = 1 + self.r.next_int_bounded(3);
                    (q, top) = (p, None);
                    for y in (start..tall).take(steps as usize).filter(|y| *y >= 1) {
                        q = q.rel(branch);
                        if self.log(BlockPos::new(q.x, p.y + y, q.z), None) {
                            top = Some(p.y + y + 1);
                        }
                    }
                    out.extend(top.map(|y| tuft(BlockPos::new(q.x, y, q.z), 0, false)));
                }
            }
            Trunk::Fancy => self.fancy(tall, p, &mut out),
            Trunk::Bending { leaves_from, bend } => {
                let d = side(self.r);
                let last = tall - 1;
                let mut q = p;
                self.soil(ground);
                for i in 0..=last {
                    if i + 1 >= last + self.r.next_int_bounded(2) {
                        q = q.rel(d);
                    }
                    self.log(q, None);
                    if i >= *leaves_from {
                        out.push(tuft(q, 0, false));
                    }
                    q = q.rel(Dir::Up);
                }
                for _ in 0..=bend.pick(self.r) {
                    self.log(q, None);
                    out.push(tuft(q, 0, false));
                    q = q.rel(d);
                }
            }
            Trunk::Upwards { steps, chance, long, .. } => {
                for y in 0..tall {
                    if self.log(up(y), None) && y < tall - 1 && self.r.next_float() < *chance {
                        let d = side(self.r);
                        let length = long.pick(self.r);
                        let from = (length - long.pick(self.r) - 1).max(0);
                        let mut steps = steps.pick(self.r);
                        let base = p.y + y;
                        let (mut q, mut high) = (up(y), base + from);
                        let mut i = from;
                        while i < tall && steps > 0 {
                            if i >= 1 {
                                q = BlockPos::new(q.x, base + i, q.z).rel(d);
                                high = base + i + self.log(q, None) as i32;
                                out.push(tuft(q, 0, false));
                            }
                            i += 1;
                            steps -= 1;
                        }
                        if high - base > 1 {
                            let top = BlockPos::new(q.x, high, q.z);
                            out.push(tuft(top, 0, false));
                            out.push(tuft(top.rel_n(Dir::Down, 2), 0, false));
                        }
                    }
                    if y == tall - 1 {
                        out.push(tuft(up(tall), 0, false));
                    }
                }
            }
            Trunk::Cherry { branches, long, start, end } => {
                self.soil(ground);
                let first = (tall - 1 + self.r.next_int_between_inclusive(start.0, start.1)).max(0);
                let mut second = (tall - 1 + self.r.next_int_between_inclusive(start.0, start.1 - 1)).max(0);
                if second >= first {
                    second += 1;
                }
                let n = branches.pick(self.r);
                let high = if n == 3 { tall } else if n == 2 { first.max(second) + 1 } else { first + 1 };
                (0..high).for_each(|y| _ = self.log(up(y), None));
                if n == 3 {
                    out.push(tuft(up(high), 0, false));
                }
                let d = side(self.r);
                out.push(tuft(self.cherry_branch(tall, p, d, first, first < high - 1, long, end), 0, false));
                if n >= 2 {
                    out.push(tuft(self.cherry_branch(tall, p, d.opposite(), second, second < high - 1, long, end), 0, false));
                }
            }
            Trunk::Poplar { above, branches } => {
                self.soil(ground);
                let to = tall - above.pick(self.r);
                for y in 0..tall {
                    self.log(up(y), None);
                    let mut ways = Dir::ALL;
                    shuffle(&mut ways, self.r);
                    if to - 1 == y {
                        let n = branches.pick(self.r) as usize;
                        for d in ways.into_iter().filter(|d| d.is_horizontal()).take(n) {
                            self.log(up(y).rel(d), Some(d.axis()));
                        }
                    }
                }
                out.push(tuft(up(to), 0, false));
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn cherry_branch(&mut self, tall: i32, p: BlockPos, d: Dir, start: i32, trunk_goes_on: bool, long: &Count, end: &Count) -> BlockPos {
        let mut q = p.rel_n(Dir::Up, start);
        let high = tall - 1 + end.pick(self.r);
        let away = trunk_goes_on || high < start;
        let far = long.pick(self.r) + away as i32;
        let goal = p.rel_n(d, far).rel_n(Dir::Up, high);
        for _ in 0..1 + away as i32 {
            q = q.rel(d);
            self.log(q, Some(d.axis()));
        }
        let v = if goal.y > q.y { Dir::Up } else { Dir::Down };
        loop {
            let left = manhattan(q, goal);
            if left == 0 {
                return goal.rel(Dir::Up);
            }
            let climb = self.r.next_float() < (goal.y - q.y).abs() as f32 / left as f32;
            q = q.rel(if climb { v } else { d });
            self.log(q, (!climb).then(|| d.axis()));
        }
    }

    fn fancy(&mut self, tall: i32, p: BlockPos, out: &mut Vec<Tuft>) {
        let h = tall + 2;
        let trunk = (h as f64 * 0.618).floor() as i32;
        self.soil(p.rel(Dir::Down));
        let each = ((1.382 + (h as f64 / 13.0).powi(2)).floor() as i32).min(1);
        let top = p.y + trunk;
        let mut spots = vec![(p.rel_n(Dir::Up, h - 5), top)];
        for y in (0..=h - 5).rev() {
            let shape = round_shape(h, y);
            if shape < 0.0 {
                continue;
            }
            for _ in 0..each {
                let radius = shape as f64 * (self.r.next_float() as f64 + 0.328);
                let angle = (self.r.next_float() * 2.0) as f64 * std::f64::consts::PI;
                let x = radius * vs_math::java::sin(angle) + 0.5;
                let z = radius * vs_math::java::cos(angle) + 0.5;
                let from = p.add(x.floor() as i32, y - 1, z.floor() as i32);
                if !self.limb_fits(from, from.rel_n(Dir::Up, 5)) {
                    continue;
                }
                let (dx, dz) = ((p.x - from.x) as f64, (p.z - from.z) as f64);
                let branch = from.y as f64 - (dx * dx + dz * dz).sqrt() * 0.381;
                let branch = if branch > top as f64 { top } else { branch as i32 };
                if self.limb_fits(BlockPos::new(p.x, branch, p.z), from) {
                    spots.push((from, branch));
                }
            }
        }
        self.limb(p, p.rel_n(Dir::Up, trunk));
        let high_enough = |base: i32| (base - p.y) as f64 >= h as f64 * 0.2;
        for (at, base) in &spots {
            let from = BlockPos::new(p.x, *base, p.z);
            if from != *at && high_enough(*base) {
                self.limb(from, *at);
            }
        }
        out.extend(spots.iter().filter(|s| high_enough(s.1)).map(|s| Tuft { at: s.0, wider: 0, double: false }));
    }

    fn limb_fits(&self, a: BlockPos, b: BlockPos) -> bool {
        a == b || limb(a, b).all(|q| self.free(q))
    }

    fn limb(&mut self, a: BlockPos, b: BlockPos) {
        for q in limb(a, b) {
            let (x, z) = ((q.x - a.x).abs(), (q.z - a.z).abs());
            let axis = if x.max(z) == 0 { UPRIGHT } else if x >= z { val::X } else { val::Z };
            self.log(q, Some(axis));
        }
    }

    // ---- roots ----

    fn root_fits(&self, ro: &Roots, p: BlockPos) -> bool {
        let s = self.w.get(p);
        s.is_air() || s.tag(T::ReplaceableByTrees) || ro.through[s.block() as usize]
    }

    fn root(&mut self, ro: &Roots, p: BlockPos, from: BlockPos) -> bool {
        if (p.y..from.y).any(|y| !self.root_fits(ro, BlockPos::new(p.x, y, p.z))) {
            return false;
        }
        let mut all = vec![from.rel(Dir::Down)];
        for d in Dir::HORIZONTAL {
            let mut some = Vec::new();
            if !self.reach(ro, from.rel(d), d, from, &mut some, 0) {
                return false;
            }
            all.append(&mut some);
            all.push(from.rel(d));
        }
        for q in all {
            if ro.muddy_in[self.w.get(q).block() as usize] {
                let s = ro.muddy.pick(self.w, self.r, q);
                self.set_root(q, s);
            } else if self.root_fits(ro, q) {
                let s = ro.what.pick(self.w, self.r, q);
                self.set_root(q, s);
                if let Some((what, chance)) = &ro.above {
                    let up = q.rel(Dir::Up);
                    if self.r.next_float() < *chance && self.w.get(up).is_air() {
                        let s = what.pick(self.w, self.r, up);
                        self.set_root(up, s);
                    }
                }
            }
        }
        true
    }

    fn set_root(&mut self, p: BlockPos, s: State) {
        let s = if s.get(Prop::Waterlogged).is_some() { s.with_bool(Prop::Waterlogged, self.w.get(p).is_water()) } else { s };
        self.roots.insert(p);
        self.w.set(p, s, GROW);
    }

    fn reach(&mut self, ro: &Roots, p: BlockPos, d: Dir, from: BlockPos, out: &mut Vec<BlockPos>, layer: usize) -> bool {
        if layer == ro.long || out.len() > ro.long {
            return false;
        }
        let (down, next) = (p.rel(Dir::Down), p.rel(d));
        let wide = manhattan(p, from);
        let (a, b) = if wide > ro.wide - 3 && wide <= ro.wide {
            (down, (self.r.next_float() < ro.skew).then(|| next.rel(Dir::Down)))
        } else if wide > ro.wide || self.r.next_float() < ro.skew {
            (down, None)
        } else {
            (if self.r.next_bool() { next } else { down }, None)
        };
        for q in [Some(a), b].into_iter().flatten() {
            if self.root_fits(ro, q) {
                out.push(q);
                if !self.reach(ro, q, d, from, out, layer + 1) {
                    return false;
                }
            }
        }
        true
    }

    // ---- foliage ----

    fn leaf(&mut self, p: BlockPos) -> bool {
        let old = self.w.get(p);
        if old.get(Prop::Persistent).is_some_and(|v| v != 0) || !(old.is_air() || old.tag(T::ReplaceableByTrees)) {
            return false;
        }
        let s = self.t.leaf.pick(self.w, self.r, p);
        let s = if s.get(Prop::Waterlogged).is_some() { s.with_bool(Prop::Waterlogged, old.is_water_source()) } else { s };
        self.leaves.insert(p);
        self.w.set(p, s, GROW);
        true
    }

    /// One layer of leaves. `skip` gets the distances from the trunk.
    fn layer(&mut self, f: Tuft, n: i32, y: i32, skip: impl Fn(&mut R, i32, i32) -> bool) {
        let more = f.double as i32;
        for x in -n..=n + more {
            for z in -n..=n + more {
                let from = |v: i32| if f.double { v.abs().min((v - 1).abs()) } else { v.abs() };
                if !skip(self.r, from(x), from(z)) {
                    self.leaf(f.at.add(x, y, z));
                }
            }
        }
    }

    fn foliage(&mut self, f: Tuft, high: i32, radius: i32, offset: i32) {
        let n = radius + f.wider;
        let raised = Tuft { at: f.at.rel_n(Dir::Up, offset), ..f };
        let corner = |n: i32| move |x: i32, z: i32| x == n && z == n;
        let round = |n: i32| move |_: &mut R, x: i32, z: i32| x + z >= 7 || x * x + z * z > n * n;
        match &self.t.crown {
            Crown::Blob(_) => {
                for y in (offset - high..=offset).rev() {
                    let n = (n - 1 - y / 2).max(0);
                    self.layer(f, n, y, |r, x, z| corner(n)(x, z) && (r.next_int_bounded(2) == 0 || y == 0));
                }
            }
            Crown::Bush(_) => {
                for y in (offset - high..=offset).rev() {
                    let n = n - 1 - y;
                    self.layer(f, n, y, |r, x, z| corner(n)(x, z) && r.next_int_bounded(2) == 0);
                }
            }
            Crown::Fancy(_) => {
                for y in (offset - high..=offset).rev() {
                    let n = radius + (y != offset && y != offset - high) as i32;
                    self.layer(f, n, y, |_, x, z| {
                        let (x, z) = (x as f32 + 0.5, z as f32 + 0.5);
                        x * x + z * z > (n * n) as f32
                    });
                }
            }
            Crown::Spruce(_) => {
                let mut now = self.r.next_int_bounded(2);
                let (mut most, mut least) = (1, 0);
                for y in (-high..=offset).rev() {
                    self.layer(f, now, y, |_, x, z| corner(now)(x, z) && now > 0);
                    if now >= most {
                        now = least;
                        least = 1;
                        most = (most + 1).min(n);
                    } else {
                        now += 1;
                    }
                }
            }
            Crown::Pine(_) => {
                let mut now = 0;
                for y in (offset - high..=offset).rev() {
                    self.layer(f, now, y, |_, x, z| corner(now)(x, z) && now > 0);
                    if now >= 1 && y == offset - high + 1 {
                        now -= 1;
                    } else if now < n {
                        now += 1;
                    }
                }
            }
            Crown::Acacia => {
                let edge = |n: i32| move |_: &mut R, x: i32, z: i32| corner(n)(x, z) && n > 0;
                let middle = |_: &mut R, x: i32, z: i32| (x > 1 || z > 1) && x != 0 && z != 0;
                self.layer(raised, n, -1 - high, edge(n));
                if high == 0 {
                    self.layer(raised, radius - 1, 0, middle);
                } else {
                    self.layer(raised, radius - 1, -high, edge(radius - 1));
                }
                self.layer(raised, n - 1, 0, middle);
            }
            Crown::DarkOak => self.dark_oak(raised, radius),
            Crown::MegaJungle(_) => {
                let high = if f.double { high } else { 1 + self.r.next_int_bounded(2) };
                for y in (offset - high..=offset).rev() {
                    let n = n + 1 - y;
                    self.layer(f, n, y, round(n));
                }
            }
            Crown::MegaPine(_) => {
                let mut before = 0;
                for y in offset - high..=offset {
                    let (down, at) = (-y, f.at.y + y);
                    let smooth = n + (down as f32 / high as f32 * 3.5).floor() as i32;
                    let n = smooth + (down > 0 && smooth == before && at & 1 == 0) as i32;
                    self.layer(Tuft { at: BlockPos::new(f.at.x, at, f.at.z), ..f }, n, 0, round(n));
                    before = smooth;
                }
            }
            Crown::Spread(_, tries) => {
                for _ in 0..*tries {
                    let mut near = |n: i32| self.r.next_int_bounded(n) - self.r.next_int_bounded(n);
                    let (x, y, z) = (near(radius), near(high), near(radius));
                    self.leaf(f.at.add(x, y, z));
                }
            }
            Crown::Cherry(_, [bottom, hole, hang, more]) => {
                let n = n - 1;
                let skip = |n: i32, y: i32| {
                    move |r: &mut R, x: i32, z: i32| {
                        if y == -1 && (x == n || z == n) && r.next_float() < *bottom {
                            return true;
                        }
                        let corner = x == n && z == n;
                        if n > 2 { corner || x + z > n * 2 - 2 && r.next_float() < *hole } else { corner && r.next_float() < *hole }
                    }
                };
                self.layer(raised, n - 2, high - 3, skip(n - 2, high - 3));
                self.layer(raised, n - 1, high - 4, skip(n - 1, high - 4));
                for y in (0..=high - 5).rev() {
                    self.layer(raised, n, y, skip(n, y));
                }
                for (n, y) in [(n, -1), (n - 1, -2)] {
                    self.layer(raised, n, y, skip(n, y));
                    self.hang(raised, n, y, *hang, *more);
                }
            }
            Crown::Poplar(_, holes) => self.poplar(raised, high, n - 1, *holes),
        }
    }

    fn dark_oak(&mut self, f: Tuft, n: i32) {
        // The rule for the corners of the widest layer looks at the side of the trunk too.
        let layer = |g: &mut Self, n: i32, y: i32| {
            for x in -n..=n + f.double as i32 {
                for z in -n..=n + f.double as i32 {
                    if y == 0 && f.double && (x == -n || x >= n) && (z == -n || z >= n) {
                        continue;
                    }
                    let from = |v: i32| if f.double { v.abs().min((v - 1).abs()) } else { v.abs() };
                    let (a, b) = (from(x), from(z));
                    let skip = if y == -1 && !f.double { a == n && b == n } else { y == 1 && a + b > n * 2 - 2 };
                    if !skip {
                        g.leaf(f.at.add(x, y, z));
                    }
                }
            }
        };
        if f.double {
            layer(self, n + 2, -1);
            layer(self, n + 3, 0);
            layer(self, n + 2, 1);
            if self.r.next_bool() {
                layer(self, n, 2);
            }
        } else {
            layer(self, n + 2, -1);
            layer(self, n + 1, 0);
        }
    }

    /// Leaves hanging from the edge of a layer.
    fn hang(&mut self, f: Tuft, n: i32, y: i32, chance: f32, more: f32) {
        let extra = f.double as i32;
        let trunk = f.at.rel(Dir::Down);
        let try_leaf = |g: &mut Self, p: BlockPos, chance: f32| manhattan(p, trunk) < 7 && g.r.next_float() <= chance && g.leaf(p);
        for along in Dir::HORIZONTAL {
            let out = along.clockwise();
            let far = if out.positive() { n + extra } else { n };
            let mut p = f.at.add(0, y - 1, 0).rel_n(out, far).rel_n(along, -n);
            for _ in -n..n + extra {
                if self.leaves.contains(&p.rel(Dir::Up)) && try_leaf(self, p, chance) {
                    try_leaf(self, p.rel(Dir::Down), more);
                }
                p = p.rel(along);
            }
        }
    }

    fn poplar(&mut self, f: Tuft, high: i32, n: i32, holes: f32) {
        let flip = self.r.next_bool();
        let narrow = |y: i32| y == high - 1 || y == high - 2;
        let cut = |x: i32, z: i32, n: i32, y: i32| {
            let small = if flip { x > 0 && z > 0 || z < 0 && x < 0 } else { x > 0 && z < 0 || z > 0 && x < 0 };
            if small { n - 1 } else { n + narrow(y) as i32 }
        };
        let extra = f.double as i32;
        let layer = |g: &mut Self, n: i32, y: i32| {
            for x in -n..=n + extra {
                for z in -n..=n + extra {
                    let (a, b) = (x.abs(), z.abs());
                    if narrow(y) && (a == n || b == n) {
                        continue;
                    }
                    let less = (g.r.next_float() <= holes) as i32;
                    if a + b <= n * 2 - (cut(x, z, n, y) + less) {
                        g.leaf(f.at.add(x, y, z));
                    }
                }
            }
        };
        layer(self, n - 2, high - 1);
        layer(self, n - 1, high - 2);
        layer(self, n - 1, high - 3);
        for y in (1..=high - 4).rev() {
            layer(self, n, y);
        }
        let y = high - 4;
        for x in -n..=n + extra {
            for z in -n..=n + extra {
                let (a, b) = (x.abs(), z.abs());
                if a + b > n * 2 - (cut(x, z, n, y) + 2) || !(b == 0 && n - a >= 4 || a == 0 && n - b >= 4) {
                    continue;
                }
                let q = f.at.add(x, y, z);
                if self.w.get(q) == self.t.leaf.pick(self.w, self.r, q) {
                    let s = self.t.log.pick(self.w, self.r, q);
                    self.leaves.insert(q);
                    self.w.set(q, laid(s, if b == 0 { val::X } else { val::Z }), GROW);
                }
            }
        }
        layer(self, n - 1, 0);
        layer(self, (n - 2).clamp(1, 2), -1);
    }

    // ---- decorations ----

    fn air(&self, p: BlockPos) -> bool {
        self.w.get(p).is_air()
    }

    fn put(&mut self, p: BlockPos, s: State) {
        self.extras.insert(p);
        self.w.set(p, s, GROW);
    }

    fn decorate(&mut self, extras: &[Extra]) {
        let (roots, logs, leaves) = (sorted(&self.roots), sorted(&self.logs), sorted(&self.leaves));
        let foot: Vec<BlockPos> = if roots.is_empty() {
            logs.clone()
        } else if logs.first().is_some_and(|l| l.y == roots[0].y) {
            logs.iter().chain(&roots).copied().collect()
        } else {
            roots.clone()
        };
        // West, east, north, south: the order in which vines are tried.
        const SIDES: [Dir; 4] = [Dir::West, Dir::East, Dir::North, Dir::South];
        for e in extras {
            match e {
                Extra::TrunkVine => {
                    for p in &logs {
                        for d in SIDES {
                            if self.r.next_int_bounded(3) > 0 && self.air(p.rel(d)) {
                                self.put(p.rel(d), small::vine(d.opposite()));
                            }
                        }
                    }
                }
                Extra::LeaveVine(chance) => {
                    for p in &leaves {
                        for d in SIDES {
                            let mut q = p.rel(d);
                            if self.r.next_float() < *chance && self.air(q) {
                                self.put(q, small::vine(d.opposite()));
                                for _ in 0..4 {
                                    q = q.rel(Dir::Down);
                                    if !self.air(q) {
                                        break;
                                    }
                                    self.put(q, small::vine(d.opposite()));
                                }
                            }
                        }
                    }
                }
                Extra::Cocoa(chance) => {
                    if self.r.next_float() >= *chance {
                        continue;
                    }
                    for p in logs.iter().filter(|p| p.y - logs[0].y <= 2) {
                        for d in Dir::HORIZONTAL {
                            let q = p.rel(d.opposite());
                            if self.r.next_float() <= 0.25 && self.air(q) {
                                let age = self.r.next_int_bounded(3) as u8;
                                self.put(q, default_state(block::COCOA).with(Prop::Age, age).with(Prop::Facing, d.id()));
                            }
                        }
                    }
                }
                Extra::Beehive(chance) => self.hive(*chance, &logs, &leaves),
                Extra::Podzol(what) => {
                    for p in foot.iter().filter(|p| p.y == foot[0].y) {
                        for (x, z) in [(-1, -1), (2, -1), (-1, 2), (2, 2)] {
                            self.circle(what, p.add(x, 0, z));
                        }
                        for _ in 0..5 {
                            let n = self.r.next_int_bounded(64);
                            let (x, z) = (n % 8, n / 8);
                            if x == 0 || x == 7 || z == 0 || z == 7 {
                                self.circle(what, p.add(x - 3, 0, z - 3));
                            }
                        }
                    }
                }
                Extra::OnLeaves { chance, wide, high, what, room, ways } => {
                    let mut taken = rustc_hash::FxHashSet::default();
                    let mut list = leaves.clone();
                    shuffle(&mut list, self.r);
                    for p in list {
                        let d = ways[self.r.next_int_bounded(ways.len() as i32) as usize];
                        let q = p.rel(d);
                        if taken.contains(&q) || self.r.next_float() >= *chance || !(1..=*room).all(|i| self.air(p.rel_n(d, i))) {
                            continue;
                        }
                        taken.extend(super::cube(q, *wide, *high));
                        let s = what.pick(self.w, self.r, q);
                        self.put(q, s);
                    }
                }
                Extra::OnLogs { chance, what, ways } => {
                    let mut list = logs.clone();
                    shuffle(&mut list, self.r);
                    for p in list {
                        let q = p.rel(ways[self.r.next_int_bounded(ways.len() as i32) as usize]);
                        if self.r.next_float() <= *chance && self.air(q) {
                            let s = what.pick(self.w, self.r, q);
                            self.put(q, s);
                        }
                    }
                }
                Extra::Ground { tries, wide, high, what } => {
                    let Some(first) = foot.first() else { continue };
                    let mut b = [first.x, first.x, first.z, first.z];
                    for p in foot.iter().filter(|p| p.y == first.y) {
                        b = [b[0].min(p.x), b[1].max(p.x), b[2].min(p.z), b[3].max(p.z)];
                    }
                    for _ in 0..*tries {
                        let x = self.r.next_int_between_inclusive(b[0] - wide, b[1] + wide);
                        let y = self.r.next_int_between_inclusive(first.y - high, first.y + high);
                        let z = self.r.next_int_between_inclusive(b[2] - wide, b[3] + wide);
                        let p = BlockPos::new(x, y, z);
                        let up = p.rel(Dir::Up);
                        let s = self.w.get(up);
                        if (s.is_air() || s.is(block::VINE)) && self.w.get(p).solid_render() && self.w.ground_height(p) <= up.y {
                            let s = what.pick(self.w, self.r, up);
                            self.put(up, s);
                        }
                    }
                }
                Extra::CreakingHeart(chance) => {
                    if logs.is_empty() || self.r.next_float() >= *chance {
                        continue;
                    }
                    let mut list = logs.clone();
                    shuffle(&mut list, self.r);
                    if let Some(p) = list.iter().find(|p| Dir::ALL.iter().all(|d| self.w.get(p.rel(*d)).tag(T::Logs))) {
                        let s = default_state(block::CREAKING_HEART).with(Prop::CreakingHeartState, val::DORMANT).with_bool(Prop::Natural, true);
                        self.put(*p, s);
                    }
                }
                Extra::PaleMoss { leaves: on_leaves, trunk, ground } => {
                    let mut list = logs.clone();
                    shuffle(&mut list, self.r);
                    let Some(low) = list.iter().min_by_key(|p| p.y) else { continue };
                    if self.r.next_float() < *ground
                        && let Some(f) = super::named("pale_moss_patch")
                    {
                        f.place(self.w, self.r, low.rel(Dir::Up));
                    }
                    for (list, chance) in [(&logs, trunk), (&leaves, on_leaves)] {
                        for p in list {
                            let mut q = p.rel(Dir::Down);
                            if self.r.next_float() >= *chance || !self.air(q) {
                                continue;
                            }
                            let moss = default_state(block::PALE_HANGING_MOSS);
                            while self.air(q.rel(Dir::Down)) && self.r.next_float() as f64 >= 0.5 {
                                self.put(q, moss.with_bool(Prop::Tip, false));
                                q = q.rel(Dir::Down);
                            }
                            self.put(q, moss.with_bool(Prop::Tip, true));
                        }
                    }
                }
                Extra::Shelf(chance) => self.shelves(*chance, &logs),
            }
        }
    }

    fn circle(&mut self, what: &Provider, p: BlockPos) {
        for x in -2..=2i32 {
            for z in -2..=2i32 {
                if x.abs() == 2 && z.abs() == 2 {
                    continue;
                }
                for y in (-3..=2).rev() {
                    let q = p.add(x, y, z);
                    if let Some(s) = what.maybe(self.w, self.r, q) {
                        self.put(q, s);
                        break;
                    }
                    if y < 0 && !self.air(q) {
                        break;
                    }
                }
            }
        }
    }

    fn hive(&mut self, chance: f32, logs: &[BlockPos], leaves: &[BlockPos]) {
        if logs.is_empty() || self.r.next_float() >= chance {
            return;
        }
        let y = match leaves.first() {
            Some(l) => (l.y - 1).max(logs[0].y + 1),
            None => (logs[0].y + 1 + self.r.next_int_bounded(3)).min(logs[logs.len() - 1].y),
        };
        // Everywhere but behind the trunk: nests face south.
        let mut spots: Vec<BlockPos> =
            logs.iter().filter(|p| p.y == y).flat_map(|p| [Dir::East, Dir::South, Dir::West].map(|d| p.rel(d))).collect();
        shuffle(&mut spots, self.r);
        let Some(p) = spots.into_iter().find(|p| self.air(*p) && self.air(p.rel(Dir::South))) else { return };
        self.put(p, default_state(block::BEE_NEST).with(Prop::Facing, Dir::South.id()));
        for _ in 0..2 + self.r.next_int_bounded(2) {
            let been = self.r.next_int_bounded(599);
            blocks::hive::add(self.w, p, been);
        }
    }

    fn shelves(&mut self, chance: f32, logs: &[BlockPos]) {
        if self.r.next_float() >= chance || logs.is_empty() {
            return;
        }
        let shelf = |g: &Self, p: BlockPos| g.w.get(p).is(block::SHELF_MUSHROOM);
        let dry = |g: &Self, p: BlockPos| {
            g.w.get(p).replaceable() && ![p, p.add(1, 0, 0), p.add(-1, 0, 0), p.add(0, 0, -1), p.add(0, 0, 1)].iter().any(|q| g.w.get(*q).is(block::WATER))
        };
        let (first, last) = (logs[0], logs[logs.len() - 1]);
        let lying = first.y == last.y;
        let ways = if !lying {
            let d = side(self.r);
            [d, d.clockwise()]
        } else if first.x != last.x {
            [Dir::North, Dir::South]
        } else {
            [Dir::East, Dir::West]
        };
        for p in logs.iter().filter(|p| lying || (1..=4).contains(&(p.y - first.y))) {
            for d in ways {
                if self.r.next_float() > 0.25 {
                    continue;
                }
                let q = p.rel(d);
                let beside = |g: &Self, p: BlockPos| Dir::HORIZONTAL.iter().any(|d| shelf(g, p.rel(*d)));
                let crowded = if lying { beside(self, q) || beside(self, *p) } else { shelf(self, q.rel(Dir::Down)) };
                if !dry(self, q) || crowded {
                    continue;
                }
                let age = self.r.next_int_bounded(2) as u8;
                self.put(q, default_state(block::SHELF_MUSHROOM).with(Prop::Age, age).with(Prop::Facing, d.id()));
                if !lying {
                    break;
                }
            }
        }
    }

    // ---- the end ----

    /// Works out how far leaves are from logs and lets the outside of the tree meet its surroundings.
    fn settle(&mut self) {
        let all = || self.roots.iter().chain(self.logs.iter()).chain(self.leaves.iter()).chain(self.extras.iter());
        let first = *all().next().expect("a tree has blocks");
        let (low, high) = all().fold((first, first), |(a, b), p| {
            (BlockPos::new(a.x.min(p.x), a.y.min(p.y), a.z.min(p.z)), BlockPos::new(b.x.max(p.x), b.y.max(p.y), b.z.max(p.z)))
        });
        let size = [high.x - low.x + 1, high.y - low.y + 1, high.z - low.z + 1];
        let index = |p: BlockPos| {
            let v = [p.x - low.x, p.y - low.y, p.z - low.z];
            (0..3).all(|i| (0..size[i]).contains(&v[i])).then(|| ((v[0] * size[1] + v[1]) * size[2] + v[2]) as usize)
        };
        let mut full = vec![false; (size[0] * size[1] * size[2]) as usize];
        for p in self.roots.iter().chain(self.extras.iter()) {
            full[index(*p).expect("inside its own bounds")] = true;
        }
        // Leaves can be waiting at more than one distance, and then the last one counts. The order of
        // the sets decides about that, so it is Java's.
        let mut waiting: [JavaHashSet<BlockPos>; 7] = std::array::from_fn(|_| JavaHashSet::new());
        for p in self.logs.iter() {
            waiting[0].insert(*p);
        }
        let mut near = 0;
        while near < 7 {
            let Some(p) = waiting[near].pop_first() else {
                near += 1;
                continue;
            };
            let Some(i) = index(p) else { continue };
            if near != 0 {
                let s = self.w.get(p).with(Prop::Distance, near as u8);
                self.w.set(p, s, GROW);
            }
            full[i] = true;
            for d in Dir::ALL {
                let q = p.rel(d);
                if index(q).is_none_or(|i| full[i]) {
                    continue;
                }
                let s = self.w.get(q);
                let known = if s.tag(T::PreventsNearbyLeafDecay) { Some(0) } else { s.get(Prop::Distance).filter(|_| s.block_info().leaves).map(|v| v as usize) };
                if let Some(known) = known {
                    let new = known.min(near + 1);
                    if new < 7 {
                        waiting[new].insert(q);
                        near = near.min(new);
                    }
                }
            }
        }
        blocks::meet_around(self.w, low, size, &full, flag::CLIENTS | flag::NO_SHAPES);
    }
}

fn limb(a: BlockPos, b: BlockPos) -> impl Iterator<Item = BlockPos> {
    let v = [b.x - a.x, b.y - a.y, b.z - a.z];
    let steps = v.iter().map(|v| v.abs()).max().unwrap_or(0);
    let each = v.map(|v| v as f32 / steps as f32);
    (0..=steps).map(move |i| {
        // A limb without length divides by zero; Java turns the result into 0.
        let at = each.map(|e| (0.5 + i as f32 * e).floor() as i32);
        a.add(at[0], at[1], at[2])
    })
}

fn round_shape(h: i32, y: i32) -> f32 {
    if (y as f32) < h as f32 * 0.3 {
        return -1.0;
    }
    let radius = h as f32 / 2.0;
    let off = radius - y as f32;
    if off == 0.0 {
        radius * 0.5
    } else if off.abs() >= radius {
        0.0
    } else {
        (radius * radius - off * off).sqrt() * 0.5
    }
}

