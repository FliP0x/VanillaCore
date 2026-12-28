//! Abandoned mineshafts.

use super::paint::{Brush, gives_way, liquid, st};
use super::{Area, Part, Piece, Plan, Site};
use crate::pos::{BlockPos, Dir, MAX_Y, MIN_Y, PosExt};
use crate::update::flag;
use vs_data::game::Support;
use vs_data::ids::{Kind, block, entity};
use vs_data::{State, default_state};
use vs_gen::temperature::SEA_LEVEL;
use vs_math::random::{LegacyRandom, RandomSource};
use vs_net::nbt::Compound;

enum Shape {
    /// With the places where corridors begin.
    Room(Vec<Area>),
    Corridor { rails: bool, spiders: bool, sections: i32 },
    Crossing,
    Stairs,
}

struct Shaft {
    shape: Shape,
    way: Option<Dir>,
    mesa: bool,
}

struct Plot<'a> {
    r: &'a mut LegacyRandom,
    /// Boxes of all pieces, in one block of memory: every new piece is compared with all of them.
    areas: Vec<Area>,
    shapes: Vec<(Shape, Option<Dir>)>,
}

impl Plot<'_> {
    fn free(&self, a: &Area) -> bool {
        // No early end, so that the compiler can compare several at once.
        !self.areas.iter().fold(false, |hit, b| hit | a.meets(b))
    }

    /// `generateAndAddPiece`. Returns the number of the new piece.
    fn add(&mut self, at: [i32; 3], d: Dir, depth: i32) -> Option<usize> {
        let first = self.areas[0].low;
        if depth > 8 || (at[0] - first[0]).abs() > 80 || (at[2] - first[2]).abs() > 80 {
            return None;
        }
        // Boxes of pieces that begin at a point and go forward from it.
        let ahead = |side: i32, wide: i32, down: i32, up: i32, long: i32| {
            let (y0, y1) = (at[1] - down, at[1] + up);
            let (s0, s1) = (-side, wide - 1 - side);
            match d {
                Dir::South => Area { low: [at[0] + s0, y0, at[2]], high: [at[0] + s1, y1, at[2] + long - 1] },
                Dir::West => Area { low: [at[0] - long + 1, y0, at[2] + s0], high: [at[0], y1, at[2] + s1] },
                Dir::East => Area { low: [at[0], y0, at[2] + s0], high: [at[0] + long - 1, y1, at[2] + s1] },
                _ => Area { low: [at[0] + s0, y0, at[2] - long + 1], high: [at[0] + s1, y1, at[2]] },
            }
        };
        let what = self.r.next_int_bounded(100);
        let (area, shape) = if what >= 80 {
            let up = if self.r.next_int_bounded(4) == 0 { 6 } else { 2 };
            (Some(ahead(1, 5, 0, up, 5)).filter(|a| self.free(a))?, Shape::Crossing)
        } else if what >= 70 {
            (Some(ahead(0, 3, 5, 2, 9)).filter(|a| self.free(a))?, Shape::Stairs)
        } else {
            let most = self.r.next_int_bounded(3) + 2;
            let (sections, area) = (1..=most).rev().map(|n| (n, ahead(0, 3, 0, 2, n * 5))).find(|(_, a)| self.free(a))?;
            let rails = self.r.next_int_bounded(3) == 0;
            let spiders = !rails && self.r.next_int_bounded(23) == 0;
            (area, Shape::Corridor { rails, spiders, sections })
        };
        let i = self.areas.len();
        let (corridor, crossing) = (matches!(shape, Shape::Corridor { .. }), matches!(shape, Shape::Crossing));
        self.areas.push(area);
        self.shapes.push((shape, Some(d)));
        let depth = depth + 1;
        if corridor {
            self.after_corridor(area, d, depth);
        } else if crossing {
            self.after_crossing(area, d, depth);
        } else {
            let [x, y, z] = area.low;
            let to = match d {
                Dir::South => [x, y, area.high[2] + 1],
                Dir::West => [x - 1, y, z],
                Dir::East => [area.high[0] + 1, y, z],
                _ => [x, y, z - 1],
            };
            self.add(to, d, depth);
        }
        Some(i)
    }

    fn after_corridor(&mut self, a: Area, d: Dir, depth: i32) {
        let ([x0, y0, z0], [x1, _, z1]) = (a.low, a.high);
        let end = self.r.next_int_bounded(4);
        let y = y0 - 1 + self.r.next_int_bounded(3);
        let along_z = d.axis() == 2;
        let (to, way) = match (end, d) {
            (0 | 1, Dir::South) => ([x0, y, z1 + 1], d),
            (0 | 1, Dir::West) => ([x0 - 1, y, z0], d),
            (0 | 1, Dir::East) => ([x1 + 1, y, z0], d),
            (0 | 1, _) => ([x0, y, z0 - 1], d),
            (2, Dir::South) => ([x0 - 1, y, z1 - 3], Dir::West),
            (2, Dir::West) => ([x0, y, z0 - 1], Dir::North),
            (2, Dir::East) => ([x1 - 3, y, z0 - 1], Dir::North),
            (2, _) => ([x0 - 1, y, z0], Dir::West),
            (_, Dir::South) => ([x1 + 1, y, z1 - 3], Dir::East),
            (_, Dir::West) => ([x0, y, z1 + 1], Dir::South),
            (_, Dir::East) => ([x1 - 3, y, z1 + 1], Dir::South),
            (_, _) => ([x1 + 1, y, z0], Dir::East),
        };
        self.add(to, way, depth);
        if depth >= 8 {
            return;
        }
        let (from, last) = if along_z { (z0, z1) } else { (x0, x1) };
        for v in (from + 3..=last - 3).step_by(5) {
            match (self.r.next_int_bounded(5), along_z) {
                (0, true) => self.add([x0 - 1, y0, v], Dir::West, depth + 1),
                (1, true) => self.add([x1 + 1, y0, v], Dir::East, depth + 1),
                (0, false) => self.add([v, y0, z0 - 1], Dir::North, depth + 1),
                (1, false) => self.add([v, y0, z1 + 1], Dir::South, depth + 1),
                _ => None,
            };
        }
    }

    fn after_crossing(&mut self, a: Area, d: Dir, depth: i32) {
        let ([x0, y0, z0], [x1, _, z1]) = (a.low, a.high);
        let side = |w: Dir, y: i32| match w {
            Dir::South => [x0 + 1, y, z1 + 1],
            Dir::West => [x0 - 1, y, z0 + 1],
            Dir::East => [x1 + 1, y, z0 + 1],
            _ => [x0 + 1, y, z0 - 1],
        };
        let ways = match d {
            Dir::South => [Dir::South, Dir::West, Dir::East],
            Dir::West => [Dir::North, Dir::South, Dir::West],
            Dir::East => [Dir::North, Dir::South, Dir::East],
            _ => [Dir::North, Dir::West, Dir::East],
        };
        for w in ways {
            self.add(side(w, y0), w, depth);
        }
        if a.span(1) > 3 {
            for w in [Dir::North, Dir::West, Dir::East, Dir::South] {
                if self.r.next_bool() {
                    self.add(side(w, y0 + 4), w, depth);
                }
            }
        }
    }

    fn after_room(&mut self, a: Area) -> Vec<Area> {
        let high = (a.span(1) - 4).max(1);
        let mut out = Vec::new();
        for (d, axis) in [(Dir::North, 0), (Dir::South, 0), (Dir::West, 2), (Dir::East, 2)] {
            let long = a.span(axis);
            let mut at = 0;
            while at < long {
                at += self.r.next_int_bounded(long);
                if at + 3 > long {
                    break;
                }
                let y = a.low[1] + self.r.next_int_bounded(high) + 1;
                let to = match d {
                    Dir::South => [a.low[0] + at, y, a.high[2] + 1],
                    Dir::West => [a.low[0] - 1, y, a.low[2] + at],
                    Dir::East => [a.high[0] + 1, y, a.low[2] + at],
                    _ => [a.low[0] + at, y, a.low[2] - 1],
                };
                if let Some(i) = self.add(to, d, 0) {
                    let mut hole = self.areas[i];
                    let k = 2 - axis;
                    (hole.low[k], hole.high[k]) = if matches!(d, Dir::North | Dir::West) { (a.low[k], a.low[k] + 1) } else { (a.high[k] - 1, a.high[k]) };
                    out.push(hole);
                }
                at += 4;
            }
        }
        out
    }
}

pub fn lay_out(p: &mut Plan, mesa: bool) -> Option<Vec<Piece>> {
    let (x, z) = (p.chunk.x * 16, p.chunk.z * 16);
    // Whether it belongs here depends on how deep it is, but in most places no depth would do.
    if !p.may_fit(x + 8, z) {
        return None;
    }
    p.r.next_double();
    let r = &mut p.r;
    let mut size = |n: i32| n + r.next_int_bounded(6);
    let (wide, top, deep) = (size(7), size(54), size(7));
    let room = Area { low: [x + 2, 50, z + 2], high: [x + 2 + wide, top, z + 2 + deep] };
    let mut plot = Plot { r, areas: vec![room], shapes: vec![(Shape::Room(Vec::new()), None)] };
    let holes = plot.after_room(room);
    plot.shapes[0].0 = Shape::Room(holes);
    let Plot { areas, shapes, .. } = plot;
    let all = areas.iter().fold(room, |a, b| a.with(b));
    let dy = if mesa {
        let c = all.center();
        let ground = p.height(c.x, c.z, false);
        let y = if ground <= SEA_LEVEL { SEA_LEVEL } else { p.r.next_int_between_inclusive(SEA_LEVEL, ground) };
        y - c.y
    } else {
        super::below_sea(&all, &mut p.r)
    };
    if !p.fits(BlockPos::new(x + 8, 50 + dy, z)) {
        return None;
    }
    let up = |a: &Area| a.moved([0, dy, 0]);
    let piece = |(a, (shape, way)): (Area, (Shape, Option<Dir>))| {
        let shape = if let Shape::Room(holes) = shape { Shape::Room(holes.iter().map(up).collect()) } else { shape };
        // Crossings and rooms are drawn as they stand in the world.
        let way = way.filter(|_| !matches!(shape, Shape::Crossing));
        Piece::new(up(&a), Shaft { shape, way, mesa })
    };
    Some(areas.into_iter().zip(shapes).map(piece).collect())
}

struct Wood {
    log: State,
    planks: State,
    fence: State,
}

impl Shaft {
    fn wood(&self) -> Wood {
        if self.mesa {
            Wood { log: default_state(block::DARK_OAK_LOG), planks: default_state(block::DARK_OAK_PLANKS), fence: default_state(block::DARK_OAK_FENCE) }
        } else {
            Wood { log: default_state(block::OAK_LOG), planks: default_state(block::OAK_PLANKS), fence: default_state(block::OAK_FENCE) }
        }
    }
}

/// Whether part of the piece would be under water, or in a place where there are no mineshafts.
fn unfit(s: &Site, own: &Area) -> bool {
    let (a, b) = (own.grown(1), &s.area);
    let low: [i32; 3] = std::array::from_fn(|i| a.low[i].max(b.low[i]));
    let high: [i32; 3] = std::array::from_fn(|i| a.high[i].min(b.high[i]));
    let middle = BlockPos::new((low[0] + high[0]) / 2, (low[1] + high[1]) / 2, (low[2] + high[2]) / 2);
    if s.all.no_mines[s.w.biome(middle) as usize] {
        return true;
    }
    let wet = |x: i32, y: i32, z: i32| liquid(s.w.get(BlockPos::new(x, y, z)));
    let (xs, ys, zs) = (low[0]..=high[0], low[1]..=high[1], low[2]..=high[2]);
    xs.clone().any(|x| zs.clone().any(|z| wet(x, low[1], z) || wet(x, high[1], z)))
        || xs.clone().any(|x| ys.clone().any(|y| wet(x, y, low[2]) || wet(x, y, high[2])))
        || zs.clone().any(|z| ys.clone().any(|y| wet(low[0], y, z) || wet(high[0], y, z)))
}

impl Part for Shaft {
    fn place(&self, s: &mut Site, own: &Area) {
        if unfit(s, own) {
            return;
        }
        let b = &mut Brush::new(s, *own, self.way);
        b.spare = Some(if self.mesa {
            |s| matches!(s.block(), block::DARK_OAK_PLANKS | block::DARK_OAK_LOG | block::DARK_OAK_FENCE | block::IRON_CHAIN)
        } else {
            |s| matches!(s.block(), block::OAK_PLANKS | block::OAK_LOG | block::OAK_FENCE | block::IRON_CHAIN)
        });
        let air = st!("cave_air");
        let ([x0, y0, z0], [x1, y1, z1]) = (own.low, own.high);
        match &self.shape {
            Shape::Room(holes) => {
                b.fill(air, [x0, y0 + 1, z0, x1, (y0 + 3).min(y1), z1]);
                for h in holes {
                    b.fill(air, [h.low[0], h.high[1] - 2, h.low[2], h.high[0], h.high[1], h.high[2]]);
                }
                b.dome(air, [x0, y0 + 4, z0, x1, y1, z1]);
            }
            Shape::Stairs => {
                b.fill(air, [0, 5, 0, 2, 7, 1]);
                b.fill(air, [0, 0, 7, 2, 2, 8]);
                for i in 0..5 {
                    b.fill(air, [0, 5 - i - (i < 4) as i32, 2 + i, 2, 7 - i, 2 + i]);
                }
            }
            Shape::Crossing => {
                if own.span(1) > 3 {
                    b.fill(air, [x0 + 1, y0, z0, x1 - 1, y0 + 2, z1]);
                    b.fill(air, [x0, y0, z0 + 1, x1, y0 + 2, z1 - 1]);
                    b.fill(air, [x0 + 1, y1 - 2, z0, x1 - 1, y1, z1]);
                    b.fill(air, [x0, y1 - 2, z0 + 1, x1, y1, z1 - 1]);
                    b.fill(air, [x0 + 1, y0 + 3, z0 + 1, x1 - 1, y0 + 3, z1 - 1]);
                } else {
                    b.fill(air, [x0 + 1, y0, z0, x1 - 1, y1, z1]);
                    b.fill(air, [x0, y0, z0 + 1, x1, y1, z1 - 1]);
                }
                let planks = self.wood().planks;
                for (x, z) in [(x0 + 1, z0 + 1), (x0 + 1, z1 - 1), (x1 - 1, z0 + 1), (x1 - 1, z1 - 1)] {
                    if !b.get(x, y1 + 1, z).is_air() {
                        b.fill(planks, [x, y0, z, x, y1, z]);
                    }
                }
                for x in x0..=x1 {
                    for z in z0..=z1 {
                        board(b, planks, x, y0 - 1, z);
                    }
                }
            }
            Shape::Corridor { rails, spiders, sections } => self.corridor(b, *rails, *spiders, *sections),
        }
    }
}

/// A floor board, where there is no floor.
fn board(b: &mut Brush, planks: State, x: i32, y: i32, z: i32) {
    if b.covered(x, y, z) {
        let p = b.at(x, y, z);
        if !b.s.w.get(p).sturdy(Dir::Up.id(), Support::Full) {
            b.s.w.set(p, planks, flag::CLIENTS);
        }
    }
}

fn web(b: &mut Brush, chance: f32, x: i32, y: i32, z: i32) {
    if !b.covered(x, y, z) || b.s.r.next_float() >= chance {
        return;
    }
    let p = b.at(x, y, z);
    let holds = |d: &Dir| b.s.area.has(p.rel(*d)) && b.s.w.get(p.rel(*d)).sturdy(d.opposite().id(), Support::Full);
    if Dir::ALL.iter().filter(|d| holds(d)).count() >= 2 {
        b.put(st!("cobweb"), x, y, z);
    }
}

impl Shaft {
    fn corridor(&self, b: &mut Brush, rails: bool, spiders: bool, sections: i32) {
        let air = st!("cave_air");
        let wood = self.wood();
        let end = sections * 5 - 1;
        b.fill(air, [0, 0, 0, 2, 1, end]);
        b.sprinkle(0.8, air, air, [0, 2, 0, 2, 2, end], false);
        if spiders {
            b.sprinkle(0.6, st!("cobweb"), air, [0, 0, 0, 2, 1, end], true);
        }
        for i in 0..sections {
            let z = 2 + i * 5;
            self.support(b, &wood, z);
            for (chance, off) in [(0.1, -1), (0.1, 1), (0.05, -2), (0.05, 2)] {
                web(b, chance, 0, 2, z + off);
                web(b, chance, 2, 2, z + off);
            }
            if b.s.r.next_int_bounded(100) == 0 {
                cart(b, 2, 0, z - 1);
            }
            if b.s.r.next_int_bounded(100) == 0 {
                cart(b, 0, 0, z + 1);
            }
            if spiders && !b.s.memory.is_done(b.s.piece, 0) {
                let z = z - 1 + b.s.r.next_int_bounded(3);
                if b.inside(1, 0, z) && b.covered(1, 0, z) {
                    b.s.memory.first(b.s.piece, 0);
                    b.spawner(entity::CAVE_SPIDER, 1, 0, z);
                }
            }
        }
        for x in 0..=2 {
            for z in 0..=end {
                board(b, wood.planks, x, -1, z);
            }
        }
        for z in [2, end - 2].into_iter().take(if sections > 1 { 2 } else { 1 }) {
            for x in [0, 2] {
                if b.get(x, -1, z).is(wood.planks.block()) {
                    hold_up(b, &wood, x, -1, z);
                }
            }
        }
        if rails {
            for z in 0..=end {
                let floor = b.get(1, -1, z);
                if !floor.is_air() && floor.solid_render() {
                    let chance = if b.covered(1, 0, z) { 0.7 } else { 0.9 };
                    b.maybe(chance, st!("rail[shape=north_south]"), 1, 0, z);
                }
            }
        }
    }

    fn support(&self, b: &mut Brush, wood: &Wood, z: i32) {
        if (0..=2).any(|x| b.get(x, 3, z).is_air()) {
            return;
        }
        use vs_data::ids::Prop;
        b.fill(wood.fence.with_bool(Prop::West, true), [0, 0, z, 0, 1, z]);
        b.fill(wood.fence.with_bool(Prop::East, true), [2, 0, z, 2, 1, z]);
        if b.s.r.next_int_bounded(4) == 0 {
            b.fill(wood.planks, [0, 2, z, 0, 2, z]);
            b.fill(wood.planks, [2, 2, z, 2, 2, z]);
        } else {
            b.fill(wood.planks, [0, 2, z, 2, 2, z]);
            b.maybe(0.05, st!("wall_torch[facing=south]"), 1, 2, z - 1);
            b.maybe(0.05, st!("wall_torch[facing=north]"), 1, 2, z + 1);
        }
    }
}

/// A minecart with a chest.
fn cart(b: &mut Brush, x: i32, y: i32, z: i32) {
    let p = b.at(x, y, z);
    if !b.inside(x, y, z) || !b.s.w.get(p).is_air() || b.s.w.get(p.rel(Dir::Down)).is_air() {
        return;
    }
    let rail = if b.s.r.next_bool() { st!("rail[shape=north_south]") } else { st!("rail[shape=east_west]") };
    b.put(rail, x, y, z);
    let mut c = Compound::new();
    c.set("id", "minecraft:chest_minecart");
    c.set("LootTable", "minecraft:chests/abandoned_mineshaft");
    c.set("LootTableSeed", b.s.r.next_long());
    b.s.w.born(c, p.center(), 0.0);
}

/// Stands a corridor on a pillar, or hangs it from the ceiling, whichever is closer.
fn hold_up(b: &mut Brush, wood: &Wood, x: i32, y: i32, z: i32) {
    if !b.inside(x, y, z) {
        return;
    }
    let p = b.at(x, y, z);
    let w = &mut *b.s.w;
    let at = |y: i32| BlockPos::new(p.x, y, p.z);
    let (mut down, mut up) = (true, true);
    let mut n = 1;
    while down || up {
        if down {
            let q = at(p.y - n);
            let s = w.get(q);
            let open = gives_way(s) && !s.is(block::LAVA);
            if !open && s.sturdy(Dir::Up.id(), Support::Full) {
                (q.y + 1..p.y).for_each(|y| _ = w.set(at(y), wood.log, flag::CLIENTS));
                return;
            }
            down = n <= 20 && open && q.y > MIN_Y + 1;
        }
        if up {
            let q = at(p.y + n);
            let s = w.get(q);
            let open = gives_way(s);
            if !open && s.sturdy(Dir::Down.id(), Support::Center) && !falls(s) {
                w.set(at(p.y + 1), wood.fence, flag::CLIENTS);
                (p.y + 2..q.y).for_each(|y| _ = w.set(at(y), default_state(block::IRON_CHAIN), flag::CLIENTS));
                return;
            }
            up = n <= 50 && open && q.y < MAX_Y - 1;
        }
        n += 1;
    }
}

fn falls(s: State) -> bool {
    matches!(s.kind(), Kind::ColoredFallingBlock | Kind::ConcretePowderBlock | Kind::AnvilBlock | Kind::DragonEggBlock)
}
