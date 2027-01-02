//! Small building blocks of feature descriptions: random counts, block choices and conditions.

use super::{Files, int, list, name, num};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use serde_json::Value as Json;
use vs_data::ids::Prop;
use vs_gen::noise::Noise;
use vs_data::{DataError, State, Support, data, default_state};
use vs_math::random::RandomSource;

/// A choice where some entries come up more often.
pub struct Weighted<T> {
    list: Vec<(T, i32)>,
    total: i32,
}

impl<T> Weighted<T> {
    pub fn new(list: Vec<(T, i32)>) -> Self {
        let total = list.iter().map(|e| e.1).sum();
        Self { list, total }
    }

    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.list.iter().map(|e| &e.0)
    }

    pub fn first(&self) -> Option<&T> {
        self.list.first().map(|e| &e.0)
    }

    pub fn pick(&self, r: &mut impl RandomSource) -> Option<&T> {
        if self.is_empty() {
            return None;
        }
        let mut n = r.next_int_bounded(self.total);
        self.list.iter().find(|(_, weight)| {
            n -= weight;
            n < 0
        }).map(|e| &e.0)
    }
}

/// A number, drawn anew each time.
pub enum Count {
    Always(i32),
    Between(i32, i32),
    Pick(Weighted<Count>),
    Low(i32, i32),
    /// Lowest, highest, width of the flat top.
    Hill(i32, i32, i32),
    Clamped(Box<Count>, i32, i32),
    Bell { mean: f32, spread: f32, low: i32, high: i32 },
}

impl Count {
    pub fn read(j: &Json) -> Count {
        if let Some(n) = j.as_i64() {
            return Count::Always(n as i32);
        }
        let n = |k: &str| j[k].as_i64().unwrap_or(0) as i32;
        let (low, high) = (n("min_inclusive"), n("max_inclusive"));
        match name(&j["type"]) {
            "weighted_list" => {
                Count::Pick(Weighted::new(list(&j["distribution"]).map(|e| (Count::read(&e["data"]), e["weight"].as_i64().unwrap_or(1) as i32)).collect()))
            }
            "biased_to_bottom" => Count::Low(low, high),
            "trapezoid" => Count::Hill(n("min"), n("max"), n("plateau")),
            "clamped" => Count::Clamped(Box::new(Count::read(&j["source"])), low, high),
            "clamped_normal" => Count::Bell {
                mean: j["mean"].as_f64().unwrap_or(0.0) as f32,
                spread: j["deviation"].as_f64().unwrap_or(0.0) as f32,
                low,
                high,
            },
            "constant" => Count::Always(n("value")),
            _ => Count::Between(low, high),
        }
    }

    pub fn pick(&self, r: &mut impl RandomSource) -> i32 {
        match self {
            Count::Always(n) => *n,
            Count::Between(low, high) => r.next_int_between_inclusive(*low, *high),
            Count::Pick(list) => list.pick(r).map_or(0, |c| c.pick(r)),
            Count::Low(low, high) => {
                let n = r.next_int_bounded(high - low + 1) + 1;
                low + r.next_int_bounded(n)
            }
            Count::Hill(low, high, 0) if *high == -low => r.next_int_bounded(high + 1) - r.next_int_bounded(high + 1),
            Count::Hill(low, high, flat) => Self::hill(r, *low, *high, *flat),
            Count::Clamped(c, low, high) => c.pick(r).clamp(*low, *high),
            Count::Bell { mean, spread, low, high } => ((mean + r.next_gaussian() as f32 * spread).clamp(*low as f32, *high as f32)) as i32,
        }
    }

    /// Numbers in the middle are more likely.
    pub fn hill(r: &mut impl RandomSource, low: i32, high: i32, flat: i32) -> i32 {
        let range = high - low;
        if flat >= range {
            return r.next_int_between_inclusive(low, high);
        }
        let side = (range - flat) / 2;
        low + r.next_int_between_inclusive(0, range - side) + r.next_int_between_inclusive(0, side)
    }

    pub fn range(&self) -> (i32, i32) {
        match self {
            Count::Always(n) => (*n, *n),
            Count::Between(a, b) | Count::Low(a, b) | Count::Hill(a, b, _) | Count::Clamped(_, a, b) | Count::Bell { low: a, high: b, .. } => (*a, *b),
            Count::Pick(_) => (0, 0),
        }
    }
}

/// A condition on a place.
pub enum Test {
    /// Nobody stands in the way.
    Free((i32, i32, i32)),
    Always,
    Never,
    Not(Box<Test>),
    All(Vec<Test>),
    Any(Vec<Test>),
    /// Blocks, by number, at an offset.
    Blocks((i32, i32, i32), Vec<bool>),
    /// No fluid, water, lava; and whether only sources count.
    Fluids((i32, i32, i32), [bool; 3], bool),
    /// Lower than one of the height maps.
    Below(super::place::Map),
    Solid((i32, i32, i32)),
    Replaceable((i32, i32, i32)),
    Sturdy((i32, i32, i32), Dir),
    Survives((i32, i32, i32), State),
    InWorld((i32, i32, i32)),
    Heights([Level; 2]),
}

/// A height that depends on the world.
#[derive(Clone, Copy)]
pub enum Level {
    At(i32),
    AboveBottom(i32),
    BelowTop(i32),
    AboveSea(i32),
}

impl Level {
    fn read(j: &Json) -> Level {
        let n = |k: &str| j[k].as_i64().map(|v| v as i32);
        None.or(n("above_bottom").map(Level::AboveBottom))
            .or(n("below_top").map(Level::BelowTop))
            .or(n("relative_to_sea_level").map(Level::AboveSea))
            .unwrap_or(Level::At(n("absolute").unwrap_or(0)))
    }

    fn of(self, d: vs_data::Dimension) -> i32 {
        match self {
            Level::At(y) => y,
            Level::AboveBottom(y) => d.min_y() + y,
            Level::BelowTop(y) => d.min_y() + d.land_height() - 1 - y,
            Level::AboveSea(y) => d.sea_level() + y,
        }
    }
}

/// Blocks from names, tags or a mix of them, in the game's order.
pub fn blocks(j: &Json) -> Vec<u16> {
    let mut out = Vec::new();
    for n in list(j) {
        match n.as_str().and_then(|n| n.strip_prefix('#')) {
            Some(tag) => out.extend(data().tagged("block", name(&Json::from(tag))).iter().copied()),
            None => out.extend(data().block_id(name(n))),
        }
    }
    out
}

/// One flag per block for a list of names, tags or a mix of them.
pub fn block_set(j: &Json) -> Vec<bool> {
    let mut out = vec![false; data().blocks.len()];
    blocks(j).into_iter().for_each(|b| out[b as usize] = true);
    out
}

pub fn direction(j: &Json) -> Dir {
    match name(j) {
        "down" => Dir::Down,
        "north" => Dir::North,
        "south" => Dir::South,
        "west" => Dir::West,
        "east" => Dir::East,
        _ => Dir::Up,
    }
}

impl Test {
    pub fn read(j: &Json) -> Test {
        let o = &j["offset"];
        let at = (0..3).map(|i| o[i].as_i64().unwrap_or(0) as i32).collect::<Vec<_>>();
        let at = (at[0], at[1], at[2]);
        let many = || list(&j["predicates"]).map(Test::read).collect();
        match name(&j["type"]) {
            "true" => Test::Always,
            "not" => Test::Not(Box::new(Test::read(&j["predicate"]))),
            "all_of" => Test::All(many()),
            "any_of" => Test::Any(many()),
            "matching_blocks" => Test::Blocks(at, block_set(&j["blocks"])),
            "matching_block_tag" => Test::Blocks(at, block_set(&Json::from(format!("#{}", j["tag"].as_str().unwrap_or_default())))),
            "matching_fluids" => {
                let has = |n: &str| list(&j["fluids"]).any(|f| name(f).trim_start_matches("flowing_") == n || name(f) == format!("#{n}"));
                Test::Fluids(at, ["empty", "water", "lava"].map(has), j["state"]["source"] == "true")
            }
            "solid" => Test::Solid(at),
            "unobstructed" => Test::Free(at),
            "replaceable" => Test::Replaceable(at),
            "has_sturdy_face" => Test::Sturdy(at, direction(&j["direction"])),
            "would_survive" => Test::Survives(at, state(&j["state"])),
            "inside_world_bounds" => Test::InWorld(at),
            "below_heightmap" => Test::Below(super::place::Map::read(&j["heightmap"])),
            "height_range" => Test::Heights(["min_inclusive", "max_inclusive"].map(|k| Level::read(&j[k]))),
            _ => Test::Never,
        }
    }

    pub fn holds(&self, w: &World, p: BlockPos) -> bool {
        let at = |o: &(i32, i32, i32)| p.add(o.0, o.1, o.2);
        match self {
            Test::Always => true,
            Test::Never => false,
            Test::Not(t) => !t.holds(w, p),
            Test::All(l) => l.iter().all(|t| t.holds(w, p)),
            Test::Any(l) => l.iter().any(|t| t.holds(w, p)),
            Test::Blocks(o, set) => set[w.get(at(o)).block() as usize],
            Test::Fluids(o, [none, water, lava], source) => {
                let s = w.get(at(o));
                let kind = if s.is_water() { *water } else if s.is_lava() { *lava } else { *none };
                kind && (!source || s.is_source())
            }
            Test::Below(m) => p.y < m.at(w, p),
            Test::Free(o) => {
                let c = at(o).corner();
                !w.entities.any(&[c[0], c[1], c[2], c[0] + 1.0, c[1] + 1.0, c[2] + 1.0], crate::entity::Entity::blocks_building)
            }
            Test::Solid(o) => w.get(at(o)).solid(),
            Test::Replaceable(o) => w.get(at(o)).replaceable(),
            Test::Sturdy(o, d) => {
                let q = at(o);
                w.firm(w.get(q), q, *d, Support::Full)
            }
            Test::Survives(o, s) => w.can_survive(*s, at(o)),
            Test::Heights([a, b]) => (a.of(w.env.dimension)..=b.of(w.env.dimension)).contains(&p.y),
            Test::InWorld(o) => w.inside(at(o).y),
        }
    }
}

/// A block with its properties.
pub fn state(j: &Json) -> State {
    let id = if j.is_string() { j } else if j["id"].is_null() { &j["Name"] } else { &j["id"] };
    let Some(b) = data().block_id(name(id)) else { return vs_data::AIR };
    let props = if j["properties"].is_null() { &j["Properties"] } else { &j["properties"] };
    let given = props.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.as_str(), v.as_str()?)));
    if props.is_null() { default_state(b) } else { data().blocks[b as usize].state_with(given) }
}

/// Which block goes to a place.
pub enum Provider {
    One(State),
    Some(Weighted<State>),
    Rules(Vec<(Test, Provider)>, Option<Box<Provider>>),
    Number(Box<Provider>, String, Count),
    /// Facing some way, by chance unless given.
    Turned(Box<Provider>, Option<Dir>),
    /// Along a noise that is the same in every world.
    Along { noise: Noise, scale: f64, states: Vec<State> },
    /// Along two noises: the slow one picks a few states for an area, the other one of these.
    Mixed { noise: Noise, scale: f64, slow: Noise, slow_scale: f64, variety: (i32, i32), states: Vec<State> },
    /// Some states where the noise is low, others by chance where it is not.
    Split { noise: Noise, scale: f64, below: f32, low: Vec<State>, chance: f32, high: Vec<State>, or: State },
}

/// One of a list by the value of a noise.
fn along(states: &[State], v: f32) -> State {
    states[(((1.0 + v) / 2.0).clamp(0.0, 0.9999) * states.len() as f32) as usize]
}

fn sample(n: &Noise, p: BlockPos, scale: f64) -> f32 {
    n.get(p.x as f64 * scale, p.y as f64 * scale, p.z as f64 * scale)
}

pub fn any<T: Copy>(list: &[T], r: &mut impl RandomSource) -> T {
    list[r.next_int_bounded(list.len() as i32) as usize]
}

impl Files {
    pub fn provider(&self, j: &Json) -> Result<Provider, DataError> {
        // A plain name is either a block or a file of its own.
        if let Some(n) = j.as_str() {
            let file = self.dir.join("block_state_provider").join(format!("{}.json", n.trim_start_matches("minecraft:")));
            return if vs_data::files::exists(&file) { self.provider(&vs_data::read_json(&file)?) } else { Ok(Provider::One(state(j))) };
        }
        let states = |k: &str| list(&j[k]).map(state).collect::<Vec<_>>();
        let noise = |k: &str| Noise::legacy(&j[k], j["seed"].as_i64().unwrap_or(0));
        let scale = |k: &str| num(j, k, 1.0) as f64;
        Ok(match name(&j["type"]) {
            "weighted" => Provider::Some(Weighted::new(
                list(&j["entries"]).map(|e| (state(&e["data"]), e["weight"].as_i64().unwrap_or(1) as i32)).collect(),
            )),
            "rule_based" => {
                let rules = list(&j["rules"]).map(|r| Ok((Test::read(&r["if_true"]), self.provider(&r["then"])?)));
                let rest = if j["fallback"].is_null() { None } else { Some(Box::new(self.provider(&j["fallback"])?)) };
                Provider::Rules(rules.collect::<Result<_, DataError>>()?, rest)
            }
            "randomized_int" => {
                Provider::Number(Box::new(self.provider(&j["source"])?), j["property"].as_str().unwrap_or_default().to_owned(), Count::read(&j["values"]))
            }
            "rotated" => Provider::Turned(
                Box::new(self.provider(&j["state"])?),
                (!j["direction"].is_null()).then(|| direction(&j["direction"])),
            ),
            "random_block" => Provider::Some(Weighted::new(blocks(&j["blocks"]).into_iter().map(|b| (default_state(b), 1)).collect())),
            "noise" => Provider::Along { noise: noise("noise"), scale: scale("scale"), states: states("states") },
            "dual_noise" => Provider::Mixed {
                noise: noise("noise"),
                scale: scale("scale"),
                slow: noise("slow_noise"),
                slow_scale: scale("slow_scale"),
                variety: match &j["variety"] {
                    Json::Array(v) => (v[0].as_i64().unwrap_or(1) as i32, v[1].as_i64().unwrap_or(1) as i32),
                    v => (int(v, "min_inclusive", 1), int(v, "max_inclusive", 1)),
                },
                states: states("states"),
            },
            "noise_threshold" => Provider::Split {
                noise: noise("noise"),
                scale: scale("scale"),
                below: num(j, "threshold", 0.0),
                low: states("low_states"),
                chance: num(j, "high_chance", 0.0),
                high: states("high_states"),
                or: state(&j["default_state"]),
            },
            _ => Provider::One(state(j)),
        })
    }
}

impl Provider {
    pub fn maybe(&self, w: &World, r: &mut impl RandomSource, p: BlockPos) -> Option<State> {
        match self {
            Provider::One(s) => Some(*s),
            Provider::Some(list) => list.pick(r).copied(),
            Provider::Rules(rules, rest) => {
                let hit = rules.iter().filter(|(t, _)| t.holds(w, p)).find_map(|(_, then)| then.maybe(w, r, p));
                hit.or_else(|| rest.as_ref()?.maybe(w, r, p))
            }
            Provider::Number(from, prop, n) => {
                let s = from.maybe(w, r, p)?;
                let v = n.pick(r);
                Some(s.block_info().parse(prop, &v.to_string()).map_or(s, |(p, v)| s.with(p, v)))
            }
            Provider::Turned(from, d) => {
                let d = d.unwrap_or_else(|| any(&Dir::ALL, r));
                let s = from.maybe(w, r, p)?;
                let s = if s.get(Prop::Axis).is_some() { s.with(Prop::Axis, d.axis()) } else { s };
                Some(if s.block_info().allows(Prop::Facing, d.id()) { s.with(Prop::Facing, d.id()) } else { s })
            }
            Provider::Along { noise, scale, states } => Some(along(states, sample(noise, p, *scale))),
            Provider::Mixed { noise, scale, slow, slow_scale, variety, states } => {
                let at = |p: BlockPos| sample(slow, p, *slow_scale);
                let part = ((at(p) as f64 + 1.0) / 2.0).clamp(0.0, 1.0);
                let (min, max) = (variety.0 as f64, (variety.1 + 1) as f64);
                let n = (min + part * (max - min)) as i32;
                let few: Vec<State> = (0..n).map(|i| along(states, at(p.add(i * 54545, 0, i * 34234)))).collect();
                Some(along(&few, sample(noise, p, *scale)))
            }
            Provider::Split { noise, scale, below, low, chance, high, or } => Some(if sample(noise, p, *scale) < *below {
                any(low, r)
            } else if r.next_float() < *chance {
                any(high, r)
            } else {
                *or
            }),
        }
    }

    pub fn pick(&self, w: &World, r: &mut impl RandomSource, p: BlockPos) -> State {
        self.maybe(w, r, p).unwrap_or_else(|| w.get(p))
    }
}
