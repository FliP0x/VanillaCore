//! The density functions that describe the shape of the world.
//!
//! Descriptions become a graph in which equal parts exist once. A part is worked out for a whole volume at a time;
//! parts that do not depend on an axis are worked out for one step of it. Single values follow the same rules as
//! Mojang's, because sums over a volume and at a point round differently.

use crate::noise::{Noise, Simplex, Volume, lerp};
use crate::seeds::{Dice, Seeds};
use rustc_hash::FxHashMap;
use serde_json::Value as Json;

/// Where a part is in its graph.
pub type Id = usize;

const X: u8 = 1;
const Y: u8 = 2;
const Z: u8 = 4;

#[derive(Clone, Copy, Debug)]
enum One {
    Abs,
    Square,
    Cube,
    Sqrt,
    /// Scales what is below zero.
    Below(f32),
    Reciprocal,
    Negate,
    Squeeze,
}

#[derive(Clone, Copy, Debug)]
enum Two {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
}

#[derive(Clone, Debug)]
enum Spline {
    Value(f32),
    Points { of: usize, at: Vec<f32>, slope: Vec<f32>, values: Vec<Spline> },
}

#[derive(Clone, Debug)]
enum Node {
    Const(f32),
    /// Along y, from one height to another.
    Slope { from: i32, low: i32, high: i32, value: f32, factor: f32 },
    Noise { noise: usize, xz: f64, y: f64, shift: Option<[Id; 2]> },
    ShiftB(usize),
    One(One, Id),
    AddC(Id, f32),
    MulC(Id, f32),
    MinC(Id, f32),
    MaxC(Id, f32),
    /// A number minus something, and divided by it.
    CSub(f32, Id),
    CDiv(f32, Id),
    Two(Two, Id, Id),
    Lerp(Id, Id, Id),
    Clamp(Id, f32, f32),
    Range { of: Id, min: f32, max: f32, inside: Id, outside: Id },
    Select { of: Id, limits: Vec<f32>, from: Vec<Id> },
    /// Values on the corners of cells, blended for the blocks between.
    Between { of: Id, cell: [i32; 3] },
    Top { density: Id, upper: Id, lower: i32, cell: i32 },
    Spline { of: Vec<Id>, spline: Spline },
    /// Works out its input at 0 on the given axes.
    Slice(u8, Id),
    Cache(usize, Id),
    /// Room for structures.
    Beard,
    /// The distance to a point.
    Far([i32; 3]),
    /// The outer islands of the End.
    Islands,
}

/// Changes to the terrain around structures.
pub trait Beard {
    fn at(&self, at: [i32; 3]) -> f32;
    /// Fills a volume. Returns false if it is zero everywhere.
    fn fill(&self, out: &mut [f32], v: &Volume) -> bool;
}

pub struct Graph {
    nodes: Vec<Node>,
    axes: Vec<u8>,
    known: FxHashMap<String, Id>,
    names: FxHashMap<String, Id>,
    noises: Vec<Noise>,
    noise_names: FxHashMap<String, usize>,
    caches: FxHashMap<Id, Id>,
    cells: usize,
    seeds: Seeds,
    seed: i64,
    islands: Option<Simplex>,
}

type Read<'a> = &'a dyn Fn(&str, &str) -> Json;

impl Graph {
    pub fn new(seeds: Seeds, seed: i64) -> Self {
        Self {
            nodes: Vec::new(),
            axes: Vec::new(),
            known: FxHashMap::default(),
            names: FxHashMap::default(),
            noises: Vec::new(),
            noise_names: FxHashMap::default(),
            caches: FxHashMap::default(),
            cells: 0,
            seeds,
            seed,
            islands: None,
        }
    }

    /// Reads a function and makes it ready to run.
    pub fn load(&mut self, read: Read, j: &Json) -> Id {
        let raw = self.parse(read, j);
        self.slice(raw, X | Y | Z)
    }

    fn put(&mut self, n: Node, axes: u8) -> Id {
        let key = format!("{n:?}");
        if let Some(id) = self.known.get(&key) {
            return *id;
        }
        self.nodes.push(n);
        self.axes.push(axes);
        self.known.insert(key, self.nodes.len() - 1);
        self.nodes.len() - 1
    }

    fn number(&self, id: Id) -> Option<f32> {
        match self.nodes[id] {
            Node::Const(v) => Some(v),
            _ => None,
        }
    }

    pub fn noise(&mut self, read: Read, name: &str) -> usize {
        let name = name.trim_start_matches("minecraft:");
        if let Some(i) = self.noise_names.get(name) {
            return *i;
        }
        let noise = match name {
            "nether/temperature" => Noise::nether(&read("noise", name), self.seed),
            "nether/vegetation" => Noise::nether(&read("noise", name), self.seed.wrapping_add(1)),
            _ => Noise::load(&read, name, &self.seeds),
        };
        self.noises.push(noise);
        self.noise_names.insert(name.to_owned(), self.noises.len() - 1);
        self.noises.len() - 1
    }

    pub fn noise_at(&self, noise: usize, x: f64, y: f64, z: f64) -> f32 {
        self.noises[noise].get(x, y, z)
    }

    fn parse(&mut self, read: Read, j: &Json) -> Id {
        if let Some(n) = j.as_f64() {
            return self.put(Node::Const(n as f32), 0);
        }
        if let Some(name) = j.as_str() {
            if let Some(id) = self.names.get(name) {
                return *id;
            }
            let id = self.parse(read, &read("density_function", name.trim_start_matches("minecraft:")));
            self.names.insert(name.to_owned(), id);
            return id;
        }
        let f = |k: &str| j[k].as_f64().unwrap_or_else(|| panic!("no {k} in {j}")) as f32;
        let d = |k: &str| j[k].as_f64().unwrap_or(0.0);
        let int = |k: &str| j[k].as_i64().unwrap_or(0) as i32;
        let kind = j["type"].as_str().unwrap_or_default().trim_start_matches("minecraft:");
        match kind {
            "constant" => self.put(Node::Const(j["value"].as_f64().or(j["argument"].as_f64()).unwrap_or(0.0) as f32), 0),
            "blend_alpha" => self.put(Node::Const(1.0), 0),
            "blend_offset" => self.put(Node::Const(0.0), 0),
            "blend_density" => self.parse(read, &j["input"]),
            "beardifier" => self.put(Node::Beard, X | Y | Z),
            "gradient" => {
                assert!(j["axis"] == "y" && matches!(j["tiling"].as_str(), None | Some("clamp_to_edge")), "this gradient is not supported");
                let (from, to) = (int("from_coordinate"), int("to_coordinate"));
                let factor = (f("to_value") - f("from_value")) / (to - from) as f32;
                self.put(Node::Slope { from, low: from.min(to), high: from.max(to), value: f("from_value"), factor }, Y)
            }
            "noise" => {
                let noise = self.noise(read, j["noise"].as_str().unwrap_or_default());
                let (xz, y) = (d("xz_scale"), d("y_scale"));
                let mut axes = X | Y | Z;
                if y == 0.0 {
                    axes &= !Y;
                }
                let zero = |k: &str| j[k].is_null() || j[k] == 0.0;
                assert!(zero("shift_y"), "a shift along y is not supported");
                let shift = if zero("shift_x") && zero("shift_z") {
                    None
                } else {
                    Some([self.parse(read, &j["shift_x"]), self.parse(read, &j["shift_z"])])
                };
                self.put(Node::Noise { noise, xz, y, shift }, axes)
            }
            "shift_a" => {
                let noise = self.noise(read, j["noise"].as_str().unwrap_or_default());
                let n = self.put(Node::Noise { noise, xz: 0.25, y: 0.0, shift: None }, X | Z);
                self.put(Node::MulC(n, 4.0), X | Z)
            }
            "shift_b" => {
                let noise = self.noise(read, j["noise"].as_str().unwrap_or_default());
                self.put(Node::ShiftB(noise), X | Z)
            }
            "old_blended_noise" => {
                let (xz, y) = (684.412 * d("xz_scale"), 684.412 * d("y_scale"));
                let smear = y * d("smear_scale_multiplier");
                let mut r = match self.seeds {
                    Seeds::Old(_) => Dice::new(self.seed, true),
                    Seeds::New(_) => self.seeds.from_hash_of("minecraft:terrain"),
                };
                let mut add = |first, smear, value| {
                    self.noises.push(Noise::smeared(&mut r, first, smear, value));
                    self.noises.len() - 1
                };
                let limit = 0.99998474f32 as f64;
                let (low, high) = (add(-15, smear, limit), add(-15, smear, limit));
                let main = add(-7, smear / d("y_factor"), 12.75);
                let all = X | Y | Z;
                let low = self.put(Node::Noise { noise: low, xz, y, shift: None }, all);
                let high = self.put(Node::Noise { noise: high, xz, y, shift: None }, all);
                let main = self.put(Node::Noise { noise: main, xz: xz / d("xz_factor"), y: y / d("y_factor"), shift: None }, all);
                let main = self.put(Node::AddC(main, 0.5), all);
                let choice = self.put(Node::Clamp(main, 0.0, 1.0), all);
                self.put(Node::Lerp(choice, low, high), all)
            }
            "add" | "sub" | "mul" | "div" | "min" | "max" => {
                let (a, b) = (self.parse(read, &j["left"]), self.parse(read, &j["right"]));
                let axes = self.axes[a] | self.axes[b];
                let n = match (kind, self.number(a), self.number(b)) {
                    ("add", Some(c), _) => Node::AddC(b, c),
                    ("add", _, Some(c)) => Node::AddC(a, c),
                    ("sub", Some(c), _) => Node::CSub(c, b),
                    ("sub", _, Some(c)) => Node::AddC(a, -c),
                    ("mul", Some(c), _) => Node::MulC(b, c),
                    ("mul", _, Some(c)) => Node::MulC(a, c),
                    ("div", Some(c), _) => Node::CDiv(c, b),
                    ("div", _, Some(c)) => Node::MulC(a, 1.0 / c),
                    ("min", Some(c), _) => Node::MinC(b, c),
                    ("min", _, Some(c)) => Node::MinC(a, c),
                    ("max", Some(c), _) => Node::MaxC(b, c),
                    ("max", _, Some(c)) => Node::MaxC(a, c),
                    ("add", ..) => Node::Two(Two::Add, a, b),
                    ("sub", ..) => Node::Two(Two::Sub, a, b),
                    ("mul", ..) => Node::Two(Two::Mul, a, b),
                    ("div", ..) => Node::Two(Two::Div, a, b),
                    ("min", ..) => Node::Two(Two::Min, a, b),
                    _ => Node::Two(Two::Max, a, b),
                };
                self.put(n, axes)
            }
            "abs" | "square" | "cube" | "sqrt" | "half_negative" | "quarter_negative" | "reciprocal" | "negate" | "squeeze" => {
                let of = self.parse(read, &j["input"]);
                let one = match kind {
                    "abs" => One::Abs,
                    "square" => One::Square,
                    "cube" => One::Cube,
                    "sqrt" => One::Sqrt,
                    "half_negative" => One::Below(0.5),
                    "quarter_negative" => One::Below(0.25),
                    "reciprocal" => One::Reciprocal,
                    "negate" => One::Negate,
                    _ => One::Squeeze,
                };
                self.put(Node::One(one, of), self.axes[of])
            }
            "lerp" => {
                let [a, x, y] = ["alpha", "first", "second"].map(|k| self.parse(read, &j[k]));
                match self.number(a) {
                    Some(0.0) => x,
                    Some(1.0) => y,
                    _ => self.put(Node::Lerp(a, x, y), self.axes[a] | self.axes[x] | self.axes[y]),
                }
            }
            "clamp" => {
                let of = self.parse(read, &j["input"]);
                self.put(Node::Clamp(of, f("min"), f("max")), self.axes[of])
            }
            "range_choice" => {
                let [of, inside, outside] = ["input", "when_in_range", "when_out_of_range"].map(|k| self.parse(read, &j[k]));
                let n = Node::Range { of, min: f("min_inclusive"), max: f("max_exclusive"), inside, outside };
                self.put(n, self.axes[of] | self.axes[inside] | self.axes[outside])
            }
            "interval_select" => {
                let of = self.parse(read, &j["input"]);
                let list = |k: &str| j[k].as_array().cloned().unwrap_or_default();
                let limits = list("thresholds").iter().filter_map(Json::as_f64).map(|v| v as f32).collect();
                let from: Vec<Id> = list("functions").iter().map(|f| self.parse(read, f)).collect();
                let axes = from.iter().fold(self.axes[of], |a, f| a | self.axes[*f]);
                self.put(Node::Select { of, limits, from }, axes)
            }
            "upscale" => {
                let of = self.parse(read, &j["input"]);
                let cell = ["x", "y", "z"].map(|a| {
                    assert_eq!(j[a]["mode"], "interpolate_linear", "this way of blending is not supported");
                    j[a]["cell_size"].as_i64().unwrap_or(1) as i32
                });
                self.put(Node::Between { of, cell }, self.axes[of])
            }
            "find_top_surface" => {
                let (density, upper) = (self.parse(read, &j["density"]), self.parse(read, &j["upper_bound"]));
                let axes = (self.axes[density] | self.axes[upper]) & !Y;
                self.put(Node::Top { density, upper, lower: int("lower_bound"), cell: int("cell_height") }, axes)
            }
            "spline" => {
                let mut of = Vec::new();
                let spline = self.spline(read, &j["spline"], &mut of);
                let axes = of.iter().fold(0, |a, f| a | self.axes[*f]);
                self.put(Node::Spline { of, spline }, axes)
            }
            "distance_to_point" => {
                assert_eq!(j["metric"], "euclidean", "this distance is not supported");
                self.put(Node::Far(std::array::from_fn(|i| j["point"][i].as_i64().unwrap_or(0) as i32)), X | Y | Z)
            }
            "end_outer_islands" => {
                self.islands.get_or_insert_with(|| Simplex::islands(self.seed));
                self.put(Node::Islands, X | Z)
            }
            "slice" => {
                assert_eq!(j["coordinate"], 0, "slices are only supported at zero");
                let of = self.parse(read, &j["input"]);
                let off = match j["axis"].as_str() {
                    Some("x") => X,
                    Some("y") => Y,
                    _ => Z,
                };
                self.put(Node::Slice(off, of), self.axes[of] & !off)
            }
            "cache" => {
                let of = self.parse(read, &j["input"]);
                // The number of the cell comes later.
                self.put(Node::Cache(usize::MAX, of), self.axes[of])
            }
            _ => panic!("unknown density function {kind:?}"),
        }
    }

    fn spline(&mut self, read: Read, j: &Json, of: &mut Vec<Id>) -> Spline {
        if let Some(v) = j.as_f64() {
            return Spline::Value(v as f32);
        }
        let id = self.parse(read, &j["coordinate"]);
        let i = of.iter().position(|o| *o == id).unwrap_or_else(|| {
            of.push(id);
            of.len() - 1
        });
        let points = j["points"].as_array().cloned().unwrap_or_default();
        let all = |k: &str| points.iter().map(|p| p[k].as_f64().unwrap_or(0.0) as f32).collect();
        let values = points.iter().map(|p| self.spline(read, &p["value"], of)).collect();
        Spline::Points { of: i, at: all("location"), slope: all("derivative"), values }
    }

    /// Puts slices around everything that depends on fewer axes than what uses it, and numbers the caches.
    fn slice(&mut self, id: Id, parent: u8) -> Id {
        if matches!(self.nodes[id], Node::Const(_) | Node::Slope { .. }) {
            return id;
        }
        let axes = self.axes[id];
        let new = if let Node::Cache(usize::MAX, of) = self.nodes[id] {
            match self.caches.get(&of) {
                Some(c) => *c,
                None => {
                    let input = self.slice(of, X | Y | Z);
                    let c = self.put(Node::Cache(self.cells, input), axes);
                    self.cells += 1;
                    self.caches.insert(of, c);
                    c
                }
            }
        } else {
            let mut n = self.nodes[id].clone();
            let mut to = |i: &mut Id| *i = self.slice(*i, axes);
            match &mut n {
                Node::Const(_) | Node::Slope { .. } | Node::ShiftB(_) | Node::Beard | Node::Cache(..) | Node::Far(_) | Node::Islands => {}
                Node::Noise { shift, .. } => shift.iter_mut().flatten().for_each(to),
                Node::One(_, a) | Node::AddC(a, _) | Node::MulC(a, _) | Node::MinC(a, _) | Node::MaxC(a, _) => to(a),
                Node::CSub(_, a) | Node::CDiv(_, a) | Node::Clamp(a, ..) | Node::Between { of: a, .. } | Node::Slice(_, a) => to(a),
                Node::Two(_, a, b) | Node::Top { density: a, upper: b, .. } => [a, b].into_iter().for_each(to),
                Node::Lerp(a, b, c) | Node::Range { of: a, inside: b, outside: c, .. } => [a, b, c].into_iter().for_each(to),
                Node::Select { of, from, .. } => {
                    to(of);
                    from.iter_mut().for_each(to);
                }
                Node::Spline { of, .. } => of.iter_mut().for_each(to),
            }
            self.put(n, axes)
        };
        match parent & !axes {
            0 => new,
            off => self.put(Node::Slice(off, new), axes),
        }
    }
}

struct Cell {
    volume: Option<Volume>,
    values: Vec<f32>,
    key: [i32; 3],
    value: f32,
}

/// Runs the functions of a graph for one chunk and remembers what is needed more than once.
pub struct Sampler<'a> {
    pub graph: &'a Graph,
    cells: Vec<Cell>,
    spare: Vec<Vec<f32>>,
    beard: Option<&'a dyn Beard>,
}

#[inline(always)]
fn squeeze(v: f32) -> f32 {
    let c = v.clamp(-1.0, 1.0);
    c / 2.0 - c * c * c / 24.0
}

fn one(o: One, v: &mut [f32]) {
    let all = |v: &mut [f32], f: fn(f32) -> f32| v.iter_mut().for_each(|v| *v = f(*v));
    match o {
        One::Abs => all(v, f32::abs),
        One::Square => all(v, |v| v * v),
        One::Cube => all(v, |v| v * v * v),
        One::Sqrt => all(v, f32::sqrt),
        One::Below(f) => v.iter_mut().for_each(|v| *v = if *v > 0.0 { *v } else { *v * f }),
        One::Reciprocal => all(v, |v| 1.0 / v),
        One::Negate => all(v, |v| -v),
        One::Squeeze => all(v, squeeze),
    }
}

impl Spline {
    fn get(&self, input: &mut impl FnMut(usize) -> f32) -> f32 {
        let (of, at, slope, values) = match self {
            Spline::Value(v) => return *v,
            Spline::Points { of, at, slope, values } => (of, at, slope, values),
        };
        let x = input(*of);
        let after = at.partition_point(|l| *l <= x);
        let last = at.len() - 1;
        if after == 0 || after > last {
            let i = if after == 0 { 0 } else { last };
            let v = values[i].get(input);
            return if slope[i] == 0.0 { v } else { v + slope[i] * (x - at[i]) };
        }
        let i = after - 1;
        let (x1, x2) = (at[i], at[i + 1]);
        let t = (x - x1) / (x2 - x1);
        let y1 = values[i].get(input);
        let y2 = values[i + 1].get(input);
        let a = slope[i] * (x2 - x1) - (y2 - y1);
        let b = -slope[i + 1] * (x2 - x1) + (y2 - y1);
        lerp(t, y1, y2) + t * (1.0 - t) * lerp(t, a, b)
    }
}

fn mix(alpha: f32, a: f32, b: f32) -> f32 {
    if alpha == 0.0 {
        a
    } else if alpha == 1.0 {
        b
    } else {
        lerp(alpha, a, b)
    }
}

impl<'a> Sampler<'a> {
    pub fn new(graph: &'a Graph, beard: Option<&'a dyn Beard>) -> Self {
        let cell = |_| Cell { volume: None, values: Vec::new(), key: [0; 3], value: f32::NAN };
        Self { graph, cells: (0..graph.cells).map(cell).collect(), spare: Vec::new(), beard }
    }

    fn take(&mut self, n: usize) -> Vec<f32> {
        let mut v = self.spare.pop().unwrap_or_default();
        v.resize(n, 0.0);
        v
    }

    /// The values of a whole volume.
    pub fn volume(&mut self, id: Id, v: &Volume) -> Vec<f32> {
        let mut out = self.take(v.len());
        self.fill(id, v, &mut out);
        out
    }

    /// Gives a volume back for reuse.
    pub fn give(&mut self, v: Vec<f32>) {
        self.spare.push(v);
    }

    fn fill(&mut self, id: Id, v: &Volume, out: &mut [f32]) {
        let g = self.graph;
        match &g.nodes[id] {
            Node::Const(c) => out.fill(*c),
            Node::Slope { from, low, high, value, factor } => {
                let first: Vec<f32> = (0..v.size[1]).map(|y| value + (v.block(1, y).clamp(*low, *high) - from) as f32 * factor).collect();
                out.chunks_exact_mut(v.size[1]).for_each(|c| c.copy_from_slice(&first));
            }
            Node::Noise { noise, xz, y, shift: None } => {
                out.fill(0.0);
                g.noises[*noise].add(out, v, *xz, *y, 1.0);
            }
            Node::Noise { noise, xz, y, shift: Some([sx, sz]) } => {
                self.fill(*sx, v, out);
                let other = self.volume(*sz, v);
                let mut i = 0;
                for z in 0..v.size[2] {
                    for x in 0..v.size[0] {
                        for h in 0..v.size[1] {
                            let at = v.block(0, x) as f64 * xz + out[i] as f64;
                            let to = v.block(2, z) as f64 * xz + other[i] as f64;
                            out[i] = g.noises[*noise].get(at, v.block(1, h) as f64 * y, to);
                            i += 1;
                        }
                    }
                }
                self.give(other);
            }
            Node::ShiftB(noise) => {
                let turned = Volume { size: [v.size[2], v.size[0], 1], min: [v.min[2], v.min[0], 0], step: [v.step[2], v.step[0], 1] };
                let mut t = self.take(turned.len());
                t.fill(0.0);
                g.noises[*noise].add(&mut t, &turned, 0.25, 0.25, 4.0);
                for z in 0..v.size[2] {
                    for x in 0..v.size[0] {
                        let from = v.index(x, 0, z);
                        out[from..from + v.size[1]].fill(t[turned.index(z, x, 0)]);
                    }
                }
                self.give(t);
            }
            Node::One(o, a) => {
                self.fill(*a, v, out);
                one(*o, out);
            }
            Node::AddC(a, c) => {
                self.fill(*a, v, out);
                out.iter_mut().for_each(|v| *v += c);
            }
            Node::MulC(a, c) => {
                self.fill(*a, v, out);
                out.iter_mut().for_each(|v| *v *= c);
            }
            Node::MinC(a, c) => {
                self.fill(*a, v, out);
                out.iter_mut().for_each(|v| *v = if *c < *v { *c } else { *v });
            }
            Node::MaxC(a, c) => {
                self.fill(*a, v, out);
                out.iter_mut().for_each(|v| *v = if *c > *v { *c } else { *v });
            }
            Node::CSub(c, a) => {
                self.fill(*a, v, out);
                out.iter_mut().for_each(|v| *v = c - *v);
            }
            Node::CDiv(c, a) => {
                self.fill(*a, v, out);
                out.iter_mut().for_each(|v| *v = c / *v);
            }
            Node::Two(two, a, b) => {
                self.fill(*a, v, out);
                let other = self.volume(*b, v);
                let pairs = out.iter_mut().zip(&other);
                match two {
                    Two::Add => pairs.for_each(|(a, b)| *a += b),
                    Two::Sub => pairs.for_each(|(a, b)| *a -= b),
                    Two::Mul => pairs.for_each(|(a, b)| *a *= b),
                    Two::Div => pairs.for_each(|(a, b)| *a /= b),
                    Two::Min => pairs.for_each(|(a, b)| *a = if *b < *a { *b } else { *a }),
                    Two::Max => pairs.for_each(|(a, b)| *a = if *b > *a { *b } else { *a }),
                }
                self.give(other);
            }
            Node::Lerp(alpha, a, b) => {
                self.fill(*alpha, v, out);
                let first = (!out.iter().all(|v| *v == 1.0)).then(|| self.volume(*a, v));
                let second = (!out.iter().all(|v| *v == 0.0)).then(|| self.volume(*b, v));
                match (&first, &second) {
                    (Some(a), Some(b)) => out.iter_mut().zip(a.iter().zip(b)).for_each(|(o, (a, b))| *o = mix(*o, *a, *b)),
                    (Some(l), None) | (None, Some(l)) => out.copy_from_slice(l),
                    (None, None) => {}
                }
                first.into_iter().chain(second).for_each(|v| self.give(v));
            }
            Node::Clamp(a, min, max) => {
                self.fill(*a, v, out);
                out.iter_mut().for_each(|v| *v = v.clamp(*min, *max));
            }
            Node::Range { of, min, max, inside, outside } => {
                let input = self.volume(*of, v);
                let fits = |i: f32| i >= *min && i < *max;
                let n = input.iter().filter(|i| fits(**i)).count();
                if n > 0 {
                    self.fill(*inside, v, out);
                }
                if n == 0 {
                    self.fill(*outside, v, out);
                } else if n < input.len() {
                    let other = self.volume(*outside, v);
                    out.iter_mut().zip(input.iter().zip(&other)).for_each(|(o, (i, b))| *o = if fits(*i) { *o } else { *b });
                    self.give(other);
                }
                self.give(input);
            }
            Node::Select { of, limits, from } => {
                let input = self.volume(*of, v);
                for (i, f) in from.iter().enumerate() {
                    let fits = |v: f32| limits.partition_point(|l| *l <= v) == i;
                    if input.iter().any(|v| fits(*v)) {
                        let own = self.volume(*f, v);
                        out.iter_mut().zip(input.iter().zip(&own)).filter(|(_, (i, _))| fits(**i)).for_each(|(o, (_, own))| *o = *own);
                        self.give(own);
                    }
                }
                self.give(input);
            }
            Node::Between { of, cell } => self.between(*of, *cell, v, out),
            Node::Top { density, upper, lower, cell } => {
                let flat = Volume { size: [v.size[0], 1, v.size[2]], min: [v.min[0], 0, v.min[2]], ..*v };
                let mut top = self.volume(*upper, &flat);
                for z in 0..v.size[2] {
                    for x in 0..v.size[0] {
                        let i = x + z * v.size[0];
                        top[i] = self.top(*density, v.block(0, x), v.block(2, z), top[i], *lower, *cell) as f32;
                    }
                }
                out.chunks_exact_mut(v.size[1]).zip(&top).for_each(|(c, t)| c.fill(*t));
                self.give(top);
            }
            Node::Spline { of, spline } => {
                let mut inputs: Vec<Option<Vec<f32>>> = vec![None; of.len()];
                for (i, o) in out.iter_mut().enumerate() {
                    *o = spline.get(&mut |c| inputs[c].get_or_insert_with(|| self.volume(of[c], v))[i]);
                }
                inputs.into_iter().flatten().for_each(|v| self.give(v));
            }
            Node::Slice(off, a) => {
                let mut flat = *v;
                for i in (0..3).filter(|i| off >> i & 1 != 0) {
                    (flat.size[i], flat.min[i]) = (1, 0);
                }
                if flat == *v {
                    return self.fill(*a, v, out);
                }
                let values = self.volume(*a, &flat);
                let mut i = 0;
                for z in 0..v.size[2] {
                    for x in 0..v.size[0] {
                        let from = flat.index(if off & X != 0 { 0 } else { x }, 0, if off & Z != 0 { 0 } else { z });
                        let to = &mut out[i..i + v.size[1]];
                        if off & Y != 0 { to.fill(values[from]) } else { to.copy_from_slice(&values[from..from + v.size[1]]) }
                        i += v.size[1];
                    }
                }
                self.give(values);
            }
            Node::Cache(cell, a) => {
                if self.cells[*cell].volume != Some(*v) {
                    let mut values = std::mem::take(&mut self.cells[*cell].values);
                    values.resize(v.len(), 0.0);
                    self.fill(*a, v, &mut values);
                    let c = &mut self.cells[*cell];
                    (c.values, c.volume) = (values, Some(*v));
                }
                out.copy_from_slice(&self.cells[*cell].values);
            }
            Node::Far(_) | Node::Islands => {
                let mut i = 0;
                for z in 0..v.size[2] {
                    for x in 0..v.size[0] {
                        for y in 0..v.size[1] {
                            out[i] = self.at(id, [v.block(0, x), v.block(1, y), v.block(2, z)]);
                            i += 1;
                        }
                    }
                }
            }
            Node::Beard => {
                if !self.beard.is_some_and(|b| b.fill(out, v)) {
                    out.fill(0.0);
                }
            }
        }
    }

    fn top(&mut self, density: Id, x: i32, z: i32, upper: f32, lower: i32, cell: i32) -> i32 {
        let mut y = (upper / cell as f32).floor() as i32 * cell;
        while y > lower {
            if self.at(density, [x, y, z]) > 0.0 {
                return y;
            }
            y -= cell;
        }
        lower
    }

    /// Works out the corners of cells and blends them for the blocks between.
    fn between(&mut self, of: Id, cell: [i32; 3], v: &Volume, out: &mut [f32]) {
        let axes: [Option<Axis>; 3] = std::array::from_fn(|a| Axis::new(v.min[a], v.size[a], v.step[a], cell[a]));
        let [Some(ax), Some(ay), Some(az)] = axes else {
            // The blocks in between are worked out as well, like Mojang does.
            let all = Volume { size: std::array::from_fn(|a| (v.size[a] - 1) * v.step[a] as usize + 1), min: v.min, step: [1; 3] };
            let mut blocks = self.take(all.len());
            self.between(of, cell, &all, &mut blocks);
            let mut i = 0;
            for z in 0..v.size[2] {
                for x in 0..v.size[0] {
                    for y in 0..v.size[1] {
                        out[i] = blocks[all.index(x * v.step[0] as usize, y * v.step[1] as usize, z * v.step[2] as usize)];
                        i += 1;
                    }
                }
            }
            return self.give(blocks);
        };
        if ax.exact && ay.exact && az.exact {
            return self.fill(of, v, out);
        }
        let corners = Volume { size: [ax.count, ay.count, az.count], min: [ax.min, ay.min, az.min], step: [ax.step, ay.step, az.step] };
        let c = self.volume(of, &corners);
        let high = ay.count;
        // First along x, then z, then y.
        let mut plane = self.take(high * az.count);
        let mut line = self.take(high);
        for x in 0..v.size[0] {
            let (x0, x1, tx) = ax.place(x);
            for (z, to) in plane.chunks_exact_mut(high).enumerate() {
                let column = |x| &c[corners.index(x, 0, z)..][..high];
                if ax.exact {
                    to.copy_from_slice(column(x0));
                } else {
                    let part = tx as f32 / ax.cell as f32;
                    to.iter_mut().zip(column(x0).iter().zip(column(x1))).for_each(|(o, (a, b))| *o = (1.0 - part) * a + part * b);
                }
            }
            for z in 0..v.size[2] {
                let (z0, z1, tz) = az.place(z);
                let (a, b) = (&plane[z0 * high..][..high], &plane[z1 * high..][..high]);
                let pairs = line.iter_mut().zip(a.iter().zip(b));
                if az.exact {
                    line.copy_from_slice(a);
                } else if ay.exact {
                    let inv = 1.0 / az.cell as f32;
                    pairs.for_each(|(o, (a, b))| *o = a + (b - a) * inv * tz as f32);
                } else {
                    let part = tz as f32 / az.cell as f32;
                    pairs.for_each(|(o, (a, b))| *o = (1.0 - part) * a + part * b);
                }
                let from = v.index(x, 0, z);
                let to = &mut out[from..from + v.size[1]];
                if ay.exact {
                    to.copy_from_slice(&line);
                    continue;
                }
                let inv = 1.0 / ay.cell as f32;
                let mut y = 0;
                while y < to.len() {
                    let (y0, y1, ty) = ay.place(y);
                    let step = (line[y1] - line[y0]) * inv;
                    let n = (ay.cell - ty).min(to.len() - y);
                    to[y..y + n].iter_mut().enumerate().for_each(|(i, o)| *o = line[y0] + step * (ty + i) as f32);
                    y += n;
                }
            }
        }
        self.give(line);
        self.give(plane);
        self.give(c);
    }

    /// The value at one block.
    pub fn at(&mut self, id: Id, p: [i32; 3]) -> f32 {
        let g = self.graph;
        match &g.nodes[id] {
            Node::Const(c) => *c,
            Node::Slope { from, low, high, value, factor } => value + (p[1].clamp(*low, *high) - from) as f32 * factor,
            Node::Noise { noise, xz, y, shift } => {
                let mut at = [p[0] as f64 * xz, p[1] as f64 * y, p[2] as f64 * xz];
                if let Some([sx, sz]) = shift {
                    at[0] += self.at(*sx, p) as f64;
                    at[2] += self.at(*sz, p) as f64;
                }
                g.noises[*noise].get(at[0], at[1], at[2])
            }
            Node::ShiftB(noise) => g.noises[*noise].get(p[2] as f64 * 0.25, p[0] as f64 * 0.25, 0.0) * 4.0,
            Node::One(o, a) => {
                let mut v = [self.at(*a, p)];
                one(*o, &mut v);
                v[0]
            }
            Node::AddC(a, c) => self.at(*a, p) + c,
            Node::MulC(a, c) => self.at(*a, p) * c,
            Node::MinC(a, c) => self.at(*a, p).min(*c),
            Node::MaxC(a, c) => self.at(*a, p).max(*c),
            Node::CSub(c, a) => c - self.at(*a, p),
            Node::CDiv(c, a) => c / self.at(*a, p),
            Node::Two(two, a, b) => {
                let a = self.at(*a, p);
                if a == 0.0 && matches!(two, Two::Mul | Two::Div) {
                    return 0.0;
                }
                let b = self.at(*b, p);
                match two {
                    Two::Add => a + b,
                    Two::Sub => a - b,
                    Two::Mul => a * b,
                    Two::Div => a / b,
                    Two::Min => a.min(b),
                    Two::Max => a.max(b),
                }
            }
            Node::Lerp(alpha, a, b) => match self.at(*alpha, p) {
                0.0 => self.at(*a, p),
                1.0 => self.at(*b, p),
                alpha => {
                    let a = self.at(*a, p);
                    lerp(alpha, a, self.at(*b, p))
                }
            },
            Node::Clamp(a, min, max) => self.at(*a, p).clamp(*min, *max),
            Node::Range { of, min, max, inside, outside } => {
                let i = self.at(*of, p);
                self.at(if i >= *min && i < *max { *inside } else { *outside }, p)
            }
            Node::Select { of, limits, from } => {
                let i = self.at(*of, p);
                self.at(from[limits.partition_point(|l| *l <= i)], p)
            }
            Node::Between { of, cell } => {
                let inside: [i32; 3] = std::array::from_fn(|a| p[a].rem_euclid(cell[a]));
                if inside == [0; 3] {
                    return self.at(*of, p);
                }
                let v = Volume { size: [2; 3], min: std::array::from_fn(|a| p[a] - inside[a]), step: *cell };
                let c = self.volume(*of, &v);
                let mix = |a: usize, low: f32, high: f32| {
                    let part = inside[a] as f32 / cell[a] as f32;
                    (1.0 - part) * low + part * high
                };
                let line = |y, z| mix(0, c[v.index(0, y, z)], c[v.index(1, y, z)]);
                let out = mix(1, mix(2, line(0, 0), line(0, 1)), mix(2, line(1, 0), line(1, 1)));
                self.give(c);
                out
            }
            Node::Top { density, upper, lower, cell } => {
                let upper = self.at(*upper, [p[0], 0, p[2]]);
                self.top(*density, p[0], p[2], upper, *lower, *cell) as f32
            }
            Node::Spline { of, spline } => {
                let mut known = vec![f32::NAN; of.len()];
                spline.get(&mut |c| {
                    if known[c].is_nan() {
                        known[c] = self.at(of[c], p);
                    }
                    known[c]
                })
            }
            Node::Slice(off, a) => self.at(*a, std::array::from_fn(|i| if off >> i & 1 != 0 { 0 } else { p[i] })),
            Node::Cache(cell, a) => {
                let c = &self.cells[*cell];
                if c.key == p && !c.value.is_nan() {
                    return c.value;
                }
                if let Some(i) = c.volume.and_then(|v| v.index_of(p)) {
                    return c.values[i];
                }
                let v = self.at(*a, p);
                let c = &mut self.cells[*cell];
                (c.key, c.value) = (p, v);
                v
            }
            Node::Beard => self.beard.map_or(0.0, |b| b.at(p)),
            Node::Far(to) => {
                let d: [f32; 3] = std::array::from_fn(|i| (to[i] - p[i]) as f32);
                (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
            }
            Node::Islands => (islands(g.islands.as_ref().expect("made with the graph"), p[0] / 8, p[2] / 8) - 8.0) / 128.0,
        }
    }
}

/// How the values of a volume lie between the corners of cells, along one axis.
struct Axis {
    /// Whether all of them are corners.
    exact: bool,
    /// The corners that are needed.
    count: usize,
    min: i32,
    step: i32,
    /// How many values lie in one cell, and how many of the first cell are left out.
    cell: usize,
    skip: usize,
}

impl Axis {
    /// `None` if the values do not fall evenly into the cells.
    fn new(min: i32, size: usize, step: i32, cell: i32) -> Option<Self> {
        let step = if size == 1 { cell } else { step };
        let max = min + (size as i32 - 1) * step;
        if step % cell == 0 && min.rem_euclid(cell) == 0 {
            return Some(Self { exact: true, count: size, min, step, cell: 1, skip: 0 });
        }
        let inside = min.rem_euclid(cell);
        let one = if size == 1 { 1 } else { step };
        if cell % step != 0 || inside % one != 0 {
            return None;
        }
        let count = max.div_euclid(cell) - min.div_euclid(cell) + 1 + (max.rem_euclid(cell) != 0) as i32;
        Some(Self { exact: false, count: count as usize, min: min - inside, step: cell, cell: (cell / one) as usize, skip: (inside / one) as usize })
    }

    /// The corners around a value, and how many steps it is away from the first.
    fn place(&self, i: usize) -> (usize, usize, usize) {
        let i = i + self.skip;
        let low = i / self.cell;
        (low, (low + 1).min(self.count - 1), i % self.cell)
    }
}

/// How far a place lies inside the closest of the outer islands of the End. Coordinates count half chunks.
fn islands(noise: &Simplex, x: i32, z: i32) -> f32 {
    let (cx, cz) = (x / 2, z / 2);
    let mut most = -100.0f32;
    for dx in -12..=12 {
        for dz in -12..=12 {
            let (ix, iz) = ((cx + dx) as i64, (cz + dz) as i64);
            // The space around the main island is empty.
            if ix * ix + iz * iz <= 4096 {
                continue;
            }
            let at = ((x % 2 - dx * 2) as f32, (z % 2 - dz * 2) as f32);
            let far = (at.0 * at.0 + at.1 * at.1).sqrt();
            // The smallest islands shrink the slowest, so most places need no noise.
            if 100.0 - far * 9.0 <= most || noise.get(ix as f64, iz as f64) >= -0.9 {
                continue;
            }
            let size = ((ix as f32).abs() * 3439.0 + (iz as f32).abs() * 147.0) % 13.0 + 9.0;
            most = most.max((100.0 - far * size).clamp(-100.0, 80.0));
        }
    }
    most
}
