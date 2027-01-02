//! Structures put together from templates that fit to each other, like villages.

use super::{Area, Part, Piece, Plan, Site};
use crate::feature::template::{Change, Joint, Template, Way, token};
use crate::feature::{self, Count, Files, Placed, Weighted, int, shuffle};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use rustc_hash::FxHashMap;
use serde_json::Value as Json;
use std::cell::Cell;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, OnceLock};
use vs_data::{DataError, Dimension};
use vs_math::random::{LegacyRandom, RandomSource};

pub enum Element {
    Empty,
    Feature { what: Placed, rigid: bool },
    Single(Single),
    /// Several in the same place. The first decides what fits.
    List(Vec<Arc<Element>>, bool),
}

pub struct Single {
    id: String,
    template: OnceLock<Arc<Template>>,
    changes: Vec<Change>,
    rigid: bool,
    /// Whether water stays out, if that does not depend on the structure.
    dry: Option<bool>,
}

struct Pool {
    /// As often as their weight says.
    list: Vec<Arc<Element>>,
    fallback: u32,
    tallest: OnceLock<i32>,
}

/// All template pools that structures of this world use, by the number of their name.
#[derive(Default)]
pub struct Pools {
    all: FxHashMap<u32, Pool>,
    wanted: Vec<String>,
}

impl Single {
    fn template(&self, f: &Files) -> &Template {
        self.template.get_or_init(|| f.template(&self.id).unwrap_or_else(|e| panic!("cannot read template {}: {e}", self.id)))
    }
}

impl Element {
    fn read(f: &Files, j: &Json) -> Result<Self, DataError> {
        let rigid = j["projection"] != "terrain_matching";
        Ok(match feature::name(&j["element_type"]) {
            k @ ("single_pool_element" | "legacy_single_pool_element") => {
                let old = k == "legacy_single_pool_element";
                let skip = |names: &[&str]| {
                    let list: Vec<Json> = names.iter().map(|n| Json::from(*n)).collect();
                    Change::Skip(feature::block_set(&Json::from(list)))
                };
                let mut changes = Vec::new();
                if !old {
                    changes.push(skip(&["structure_block"]));
                }
                changes.push(Change::Joints);
                changes.extend(f.changes(&j["processors"])?);
                if !rigid {
                    changes.push(Change::Fall(false, -1));
                }
                if old {
                    changes.push(skip(&["structure_block", "air"]));
                }
                let dry = j["override_liquid_settings"].as_str().map(|s| s == "ignore_waterlogging");
                Element::Single(Single { id: j["location"].as_str().unwrap_or_default().to_owned(), template: OnceLock::new(), changes, rigid, dry })
            }
            "feature_pool_element" => Element::Feature { what: f.placed(&j["feature"])?, rigid },
            "list_pool_element" => {
                let mut list = Vec::new();
                for e in feature::list(&j["elements"]) {
                    let mut e = e.clone();
                    e["projection"] = j["projection"].clone();
                    list.push(Arc::new(Element::read(f, &e)?));
                }
                Element::List(list, rigid)
            }
            _ => Element::Empty,
        })
    }

    fn is_empty(&self) -> bool {
        matches!(self, Element::Empty)
    }

    fn rigid(&self) -> bool {
        match self {
            Element::Empty => false,
            Element::Feature { rigid, .. } | Element::List(_, rigid) => *rigid,
            Element::Single(s) => s.rigid,
        }
    }

    fn area(&self, f: &Files, p: BlockPos, turns: u8) -> Area {
        match self {
            Element::Single(s) => Area::of(s.template(f).bounds(p, turns)),
            Element::List(l, _) => l.iter().filter(|e| !e.is_empty()).fold(None, |a: Option<Area>, e| {
                let b = e.area(f, p, turns);
                Some(a.map_or(b, |a| a.with(&b)))
            }).unwrap_or(Area::of((p, p))),
            _ => Area::of((p, p)),
        }
    }

    fn joints(&self, f: &Files, turns: u8, r: &mut LegacyRandom) -> Vec<Joint> {
        match self {
            Element::Single(s) => s.template(f).joints(turns, r),
            Element::List(l, _) => l[0].joints(f, turns, r),
            Element::Feature { .. } => {
                let empty = token("empty");
                vec![Joint { at: BlockPos::default(), front: Dir::Down, top: Dir::South, rolls: true, name: None, target: empty, pool: empty, choose: 0, place: 0 }]
            }
            Element::Empty => Vec::new(),
        }
    }

    /// Returns whether the ones after it are placed as well.
    fn place(&self, s: &mut Site, at: BlockPos, turns: u8, dry: bool) -> bool {
        match self {
            Element::Empty => true,
            Element::Feature { what, .. } => what.place(s.w, s.r, at),
            Element::List(l, _) => l.iter().all(|e| e.place(s, at, turns, dry)),
            Element::Single(e) => {
                let way = Way {
                    turns,
                    bounds: Some(s.area.corners()),
                    changes: e.changes.iter().collect(),
                    start: Some(s.start),
                    fixed: true,
                    dry: e.dry.unwrap_or(dry),
                    beings: true,
                    ..Way::default()
                };
                e.template(&s.all.files).place(s.w, s.r, at, &way, flag::CLIENTS | flag::NO_SHAPES)
            }
        }
    }
}

impl Pools {
    fn want(&mut self, name: &str) -> u32 {
        self.wanted.push(name.trim_start_matches("minecraft:").to_owned());
        token(name)
    }

    /// Reads the pools. Which ones the templates name is only known once those are read, so this takes all that
    /// belong to one of the wanted ones by name.
    pub fn finish(&mut self, f: &Files) -> Result<(), DataError> {
        if self.wanted.is_empty() {
            return Ok(());
        }
        let mut same: FxHashMap<String, Arc<Element>> = FxHashMap::default();
        for name in f.names("template_pool")? {
            // Those of bastions are of no use elsewhere, and the others are of no use in the Nether.
            if name != "empty" && name.starts_with("bastion/") != (f.dimension.kind() == Dimension::Nether) {
                continue;
            }
            let j = f.read("template_pool", &name)?;
            let mut list = Vec::new();
            for e in feature::list(&j["elements"]) {
                let key = e["element"].to_string();
                let one = match same.get(&key) {
                    Some(e) => e.clone(),
                    None => {
                        let new = Arc::new(Element::read(f, &e["element"])?);
                        same.insert(key, new.clone());
                        new
                    }
                };
                (0..int(e, "weight", 1)).for_each(|_| list.push(one.clone()));
            }
            self.all.insert(token(&name), Pool { list, fallback: token(feature::name(&j["fallback"])), tallest: OnceLock::new() });
        }
        Ok(())
    }

    fn tallest(&self, f: &Files, pool: u32) -> i32 {
        let Some(p) = self.all.get(&pool) else { return 0 };
        *p.tallest.get_or_init(|| p.list.iter().filter(|e| !e.is_empty()).map(|e| e.area(f, BlockPos::default(), 0).span(1)).max().unwrap_or(0))
    }
}

enum Alias {
    Direct(u32, u32),
    One(u32, Weighted<u32>),
    Group(Weighted<Vec<Alias>>),
}

impl Alias {
    fn read(p: &mut Pools, j: &Json) -> Self {
        let mut name = |j: &Json| p.want(feature::name(j));
        match feature::name(&j["type"]) {
            "random" => {
                let own = name(&j["alias"]);
                Alias::One(own, Weighted::new(feature::list(&j["targets"]).map(|t| (name(&t["data"]), int(t, "weight", 1))).collect()))
            }
            "random_group" => {
                let mut out = Vec::new();
                for g in feature::list(&j["groups"]) {
                    let mut group = Vec::new();
                    for a in feature::list(&g["data"]) {
                        group.push(Alias::read(p, a));
                    }
                    out.push((group, int(g, "weight", 1)));
                }
                Alias::Group(Weighted::new(out))
            }
            _ => {
                let own = name(&j["alias"]);
                Alias::Direct(own, name(&j["target"]))
            }
        }
    }

    fn resolve(&self, r: &mut LegacyRandom, out: &mut FxHashMap<u32, u32>) {
        match self {
            Alias::Direct(a, b) => _ = out.insert(*a, *b),
            Alias::One(a, l) => _ = l.pick(r).map(|b| out.insert(*a, *b)),
            Alias::Group(g) => g.pick(r).into_iter().flatten().for_each(|a| a.resolve(r, out)),
        }
    }
}

/// `JigsawStructure`.
pub struct Assembly {
    pool: u32,
    first: Option<u32>,
    depth: i32,
    height: Count,
    /// Makes room below houses for what grows on them.
    roomy: bool,
    /// The heightmap that decides where the first piece goes, if any does: whether it is that of the sea floor.
    ground: Option<bool>,
    reach: [i32; 2],
    aliases: Vec<Alias>,
    /// Distance from the bottom and top of the world.
    apart: [i32; 2],
    dry: bool,
}

/// Pieces that are not finished yet keep to a space, and out of the pieces already in it.
struct Space {
    all: Area,
    taken: Vec<Area>,
}

struct Laid {
    element: Arc<Element>,
    at: BlockPos,
    turns: u8,
    area: Area,
    floor: i32,
    joins: Vec<[i32; 3]>,
}

struct Todo {
    piece: usize,
    space: usize,
    depth: i32,
}

fn height_of(j: &Json, d: Dimension) -> i32 {
    match (j["absolute"].as_i64(), j["above_bottom"].as_i64(), j["below_top"].as_i64()) {
        (Some(y), ..) => y as i32,
        (_, Some(y), _) => d.min_y() + y as i32,
        (_, _, Some(y)) => d.min_y() + d.land_height() - 1 - y as i32,
        _ => 0,
    }
}

impl Assembly {
    pub fn read(files: &Files, pools: &mut Pools, j: &Json) -> Result<Self, DataError> {
        let start = &j["start_height"];
        let far = &j["max_distance_from_center"];
        let pad = &j["dimension_padding"];
        let pad = |k: &str| pad.as_i64().or(pad[k].as_i64()).unwrap_or(0) as i32;
        let across = far.as_i64().unwrap_or(int(far, "horizontal", 80) as i64) as i32;
        Ok(Self {
            pool: pools.want(feature::name(&j["start_pool"])),
            first: j["start_jigsaw_name"].as_str().map(token),
            depth: int(j, "size", 0),
            height: match feature::name(&start["type"]) {
                "uniform" => Count::Between(height_of(&start["min_inclusive"], files.dimension), height_of(&start["max_inclusive"], files.dimension)),
                _ => Count::Always(height_of(start, files.dimension)),
            },
            roomy: j["use_expansion_hack"] == true,
            ground: j["project_start_to_heightmap"].as_str().map(|h| h.starts_with("OCEAN_FLOOR")),
            reach: [across, if far.is_object() { int(far, "vertical", files.dimension.max_y() - files.dimension.min_y()) } else { across }],
            aliases: feature::list(&j["pool_aliases"]).map(|a| Alias::read(pools, a)).collect(),
            apart: [pad("bottom"), pad("top")],
            dry: j["liquid_settings"] == "ignore_waterlogging",
        })
    }

    /// `JigsawPlacement.addPieces`.
    pub fn lay_out(&self, plan: &mut Plan) -> Option<Vec<Piece>> {
        let (all, files) = (plan.all, &plan.all.files);
        let start = BlockPos::new(plan.chunk.x * 16, self.height.pick(&mut plan.r), plan.chunk.z * 16);
        let mut alias = FxHashMap::default();
        if !self.aliases.is_empty() {
            let mut r = LegacyRandom::new(all.seed).fork_positional().at(start.x, start.y, start.z);
            self.aliases.iter().for_each(|a| a.resolve(&mut r, &mut alias));
        }
        let lookup = |p: u32| alias.get(&p).copied().unwrap_or(p);

        let turns = plan.r.next_int_bounded(4) as u8;
        let pool = &all.pools.all.get(&lookup(self.pool))?.list;
        let element = if pool.is_empty() { return None } else { pool[plan.r.next_int_bounded(pool.len() as i32) as usize].clone() };
        if element.is_empty() {
            return None;
        }
        let anchor = match self.first {
            Some(name) => element.joints(files, turns, &mut plan.r).into_iter().find(|j| j.name == Some(name))?.at,
            None => BlockPos::default(),
        };
        let at = start.add(-anchor.x, -anchor.y, -anchor.z);
        let area = element.area(files, at, turns);
        let (cx, cz) = ((area.low[0] + area.high[0]) / 2, (area.low[2] + area.high[2]) / 2);
        let bottom = match self.ground {
            None => at.y,
            Some(_) if !plan.may_fit(cx, cz) => return None,
            Some(floor) => start.y + plan.height(cx, cz, floor),
        };
        let up = bottom - (area.low[1] + 1);
        let (at, area) = (at.add(0, up, 0), area.moved([0, up, 0]));
        let [across, along] = self.reach;
        let (bottom_y, top_y) = (plan.world().min_y() + self.apart[0], plan.world().max_y() - 1 - self.apart[1]);
        if self.apart != [0; 2] && (area.low[1] < bottom_y || area.high[1] > top_y) {
            return None;
        }
        let cy = bottom + anchor.y;
        if !plan.fits(BlockPos::new(cx, cy, cz)) || self.depth == 0 {
            return None;
        }

        let whole = Area {
            low: [cx - across, (cy - along).max(bottom_y), cz - across],
            high: [cx + across, (cy + along).min(top_y), cz + across],
        };
        let mut w = Work {
            this: self,
            plan,
            lookup: &lookup,
            pieces: vec![Laid { element, at, turns, area, floor: 1, joins: Vec::new() }],
            spaces: vec![Space { all: whole, taken: vec![area] }],
            open: BTreeMap::new(),
        };
        w.attach(Todo { piece: 0, space: 0, depth: 0 });
        while let Some(mut e) = w.open.last_entry() {
            let next = e.get_mut().pop_front();
            if e.get().is_empty() {
                e.remove();
            }
            if let Some(t) = next {
                w.attach(t);
            }
        }
        let piece = |l: Laid| Piece {
            area: l.area,
            floor: l.element.rigid().then_some(l.floor),
            joins: l.joins,
            part: Box::new(Pooled { element: l.element, at: l.at, turns: l.turns, dry: self.dry }),
        };
        Some(w.pieces.into_iter().map(piece).collect())
    }
}

struct Work<'a, 'b, L> {
    this: &'a Assembly,
    plan: &'a mut Plan<'b>,
    lookup: &'a L,
    pieces: Vec<Laid>,
    spaces: Vec<Space>,
    /// By priority, the ones added first come first.
    open: BTreeMap<i32, VecDeque<Todo>>,
}

impl<L: Fn(u32) -> u32> Work<'_, '_, L> {
    /// `Placer.tryPlacingChildren`.
    fn attach(&mut self, t: Todo) {
        let pools = &self.plan.all.pools.all;
        let files = &self.plan.all.files;
        let from = &self.pieces[t.piece];
        let (element, at, turns, area, floor) = (from.element.clone(), from.at, from.turns, from.area, from.floor);
        let mut inside = None;
        for j in element.joints(files, turns, &mut self.plan.r) {
            let own = at.add(j.at.x, j.at.y, j.at.z);
            let Some(pool) = pools.get(&(self.lookup)(j.pool)) else { continue };
            let empty = token("empty");
            if pool.list.is_empty() && (self.lookup)(j.pool) != empty {
                continue;
            }
            let Some(fallback) = pools.get(&pool.fallback).filter(|f| !f.list.is_empty() || pool.fallback == empty) else { continue };
            let next = own.rel(j.front);
            let space = if area.has(next) {
                *inside.get_or_insert_with(|| {
                    self.spaces.push(Space { all: area, taken: Vec::new() });
                    self.spaces.len() - 1
                })
            } else {
                t.space
            };
            let mut choice: Vec<&Arc<Element>> = Vec::new();
            if t.depth != self.this.depth {
                choice.extend(&pool.list);
                shuffle(&mut choice, &mut self.plan.r);
            }
            let n = choice.len();
            choice.extend(&fallback.list);
            shuffle(&mut choice[n..], &mut self.plan.r);
            self.fill(&t, &j, own, next, space, (&element, area, floor), choice);
        }
    }

    /// Puts the first element that fits next to a joint.
    fn fill(&mut self, t: &Todo, j: &Joint, own: BlockPos, next: BlockPos, space: usize, (source, area, floor): (&Element, Area, i32), choice: Vec<&Arc<Element>>) {
        let files = &self.plan.all.files;
        let own_y = own.y - area.low[1];
        let ground = Cell::new(None);
        for e in choice {
            if e.is_empty() {
                return;
            }
            let mut ways = [0u8, 1, 2, 3];
            shuffle(&mut ways, &mut self.plan.r);
            for turns in ways {
                let joints = e.joints(files, turns, &mut self.plan.r);
                let fits = |o: &&Joint| j.front == o.front.opposite() && (j.rolls || j.top == o.top) && o.name.is_none_or(|n| n == j.target);
                if !joints.iter().any(|o| fits(&o)) {
                    continue;
                }
                let bare = e.area(files, BlockPos::default(), turns);
                let room = if self.this.roomy && bare.span(1) <= 16 { self.room(&joints, &bare) } else { 0 };
                for o in joints.iter().filter(fits) {
                    let raw = next.add(-o.at.x, -o.at.y, -o.at.z);
                    let raw_area = bare.moved([raw.x, raw.y, raw.z]);
                    let dy = own_y - o.at.y + j.front.offset().1;
                    let (rigid, new_rigid) = (source.rigid(), e.rigid());
                    let height = || {
                        ground.get().unwrap_or_else(|| {
                            let h = self.plan.height(own.x, own.z, false);
                            ground.set(Some(h));
                            h
                        })
                    };
                    let y = if rigid && new_rigid { area.low[1] + dy } else { height() - o.at.y };
                    let up = y - raw_area.low[1];
                    let mut new = raw_area.moved([0, up, 0]);
                    if room > 0 {
                        new.high[1] = new.high[1].max(new.low[1] + (room + 1).max(new.high[1] - new.low[1]));
                    }
                    let s = &mut self.spaces[space];
                    if !s.all.holds(&new) || s.taken.iter().any(|t| t.meets(&new)) {
                        continue;
                    }
                    let new_floor = if new_rigid { floor - dy } else { 1 };
                    let level = if rigid {
                        area.low[1] + own_y
                    } else if new_rigid {
                        y + o.at.y
                    } else {
                        height() + dy / 2
                    };
                    self.spaces[space].taken.push(new);
                    self.pieces[t.piece].joins.push([next.x, level - own_y + floor, next.z]);
                    self.pieces.push(Laid {
                        element: e.clone(),
                        at: raw.add(0, up, 0),
                        turns,
                        area: new,
                        floor: new_floor,
                        joins: vec![[own.x, level - o.at.y + new_floor, own.z]],
                    });
                    if t.depth + 1 <= self.this.depth {
                        self.open.entry(j.place).or_default().push_back(Todo { piece: self.pieces.len() - 1, space, depth: t.depth + 1 });
                    }
                    return;
                }
            }
        }
    }

    /// How much space has to stay free above, so that whatever can be attached fits.
    fn room(&self, joints: &[Joint], area: &Area) -> i32 {
        let (pools, files) = (&self.plan.all.pools, &self.plan.all.files);
        let one = |j: &Joint| {
            let pool = (self.lookup)(j.pool);
            let fallback = pools.all.get(&pool).map_or(0, |p| pools.tallest(files, p.fallback));
            pools.tallest(files, pool).max(fallback)
        };
        joints.iter().filter(|j| area.has(j.at.rel(j.front))).map(one).max().unwrap_or(0)
    }
}

struct Pooled {
    element: Arc<Element>,
    at: BlockPos,
    turns: u8,
    dry: bool,
}

impl Part for Pooled {
    fn place(&self, s: &mut Site, _: &Area) {
        self.element.place(s, self.at, self.turns, self.dry);
    }
}
