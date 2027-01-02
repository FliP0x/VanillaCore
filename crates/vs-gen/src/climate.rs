//! Finds the biome that fits a climate best.

use serde_json::Value as Json;

/// Temperature, humidity, continentalness, erosion, depth, weirdness.
pub type Climate = [i32; 6];

pub fn quantize(v: f32) -> i32 {
    (v * 10000.0) as i32
}

#[derive(Clone, Copy)]
struct Space {
    min: [i32; 7],
    max: [i32; 7],
}

impl Space {
    #[inline(always)]
    fn distance(&self, t: &[i32; 7]) -> i64 {
        let mut sum = 0;
        for i in 0..7 {
            // The upper end does not belong to it.
            let d = (t[i] - self.max[i] + 1).max(self.min[i] - t[i]).max(0) as i64;
            sum += d * d;
        }
        sum
    }

    fn center(&self, d: usize) -> i64 {
        (self.min[d] as i64 + self.max[d] as i64) / 2
    }

    fn around(nodes: &[Built]) -> Space {
        let mut s = nodes[0].space;
        for n in &nodes[1..] {
            for d in 0..7 {
                s.min[d] = s.min[d].min(n.space.min[d]);
                s.max[d] = s.max[d].max(n.space.max[d]);
            }
        }
        s
    }
}

#[derive(Clone)]
struct Built {
    space: Space,
    biome: u8,
    children: Vec<Built>,
}

const CHILDREN: usize = 19;

fn build(mut nodes: Vec<Built>) -> Built {
    if nodes.len() == 1 {
        return nodes.remove(0);
    }
    if nodes.len() <= CHILDREN {
        nodes.sort_by_key(|n| (0..7).map(|d| n.space.center(d).abs()).sum::<i64>());
        return Built { space: Space::around(&nodes), biome: 0, children: nodes };
    }
    let sort = |nodes: &mut Vec<Built>, first: usize, absolute: bool| {
        nodes.sort_by_cached_key(|n| -> [i64; 7] {
            std::array::from_fn(|d| {
                let c = n.space.center((first + d) % 7);
                if absolute { c.abs() } else { c }
            })
        });
    };
    let size = (CHILDREN as f64).powf(((nodes.len() as f64 - 0.01).ln() / (CHILDREN as f64).ln()).floor()) as usize;
    let mut best: Option<(i64, usize, Vec<Built>)> = None;
    for d in 0..7 {
        sort(&mut nodes, d, false);
        let buckets: Vec<Built> = nodes.chunks(size).map(|c| Built { space: Space::around(c), biome: 0, children: c.to_vec() }).collect();
        let cost = buckets.iter().flat_map(|b| (0..7).map(|d| (b.space.max[d] - b.space.min[d]).abs() as i64)).sum();
        if best.as_ref().is_none_or(|b| b.0 > cost) {
            best = Some((cost, d, buckets));
        }
    }
    let (_, d, mut buckets) = best.expect("there are seven dimensions");
    sort(&mut buckets, d, true);
    let children: Vec<Built> = buckets.into_iter().map(|b| build(b.children)).collect();
    Built { space: Space::around(&children), biome: 0, children }
}

struct Node {
    space: Space,
    /// Its children, or for a leaf nothing.
    from: u32,
    to: u32,
    biome: u8,
}

/// All biomes with their climates, in the order Mojang's search looks at them.
pub struct Table(Vec<Node>);

/// Remembers the last find, where the next search starts.
#[derive(Default)]
pub struct Last(Option<u32>);

impl Table {
    pub fn read(j: &Json, id: impl Fn(&str) -> u8) -> Self {
        let leaf = |b: &Json| {
            let p = &b["parameters"];
            let names = ["temperature", "humidity", "continentalness", "erosion", "depth", "weirdness", "offset"];
            let side = |i: usize| {
                names.map(|n| {
                    let v = &p[n];
                    quantize(v.as_f64().or(v[i].as_f64()).expect("a climate value") as f32)
                })
            };
            Built { space: Space { min: side(0), max: side(1) }, biome: id(b["biome"].as_str().unwrap_or_default()), children: Vec::new() }
        };
        let root = build(j["biomes"].as_array().into_iter().flatten().map(leaf).collect());
        let mut out = vec![Node { space: root.space, from: 0, to: 0, biome: root.biome }];
        let mut open = std::collections::VecDeque::from([(0, root)]);
        while let Some((at, b)) = open.pop_front() {
            let from = out.len() as u32;
            for c in b.children {
                open.push_back((out.len(), Built { children: c.children, ..c }));
                let c = &open.back().expect("just pushed").1;
                out.push(Node { space: c.space, from: 0, to: 0, biome: c.biome });
            }
            (out[at].from, out[at].to) = (from, out.len() as u32);
        }
        Self(out)
    }

    pub fn find(&self, c: &Climate, last: &mut Last) -> u8 {
        let t = [c[0], c[1], c[2], c[3], c[4], c[5], 0];
        let mut best = last.0.map_or((i64::MAX, 0), |l| (self.0[l as usize].space.distance(&t), l));
        self.search(0, &t, &mut best);
        last.0 = Some(best.1);
        self.0[best.1 as usize].biome
    }

    /// Whether several biomes fit equally well. Mojang's server then takes the one its thread found last, whatever
    /// chunk that was in, so nobody can tell which one it will be.
    pub fn undecided(&self, c: &Climate) -> bool {
        let t = [c[0], c[1], c[2], c[3], c[4], c[5], 0];
        let leaves = || self.0.iter().filter(|n| n.from == n.to).map(|n| (n.space.distance(&t), n.biome));
        let Some(best) = leaves().min() else { return false };
        leaves().any(|(d, b)| d == best.0 && b != best.1)
    }

    fn search(&self, node: usize, t: &[i32; 7], best: &mut (i64, u32)) {
        let n = &self.0[node];
        for c in n.from..n.to {
            // Nothing is closer than a perfect fit, which is one away as the seventh range is always empty.
            if best.0 <= 1 {
                return;
            }
            let child = &self.0[c as usize];
            let d = child.space.distance(t);
            if d < best.0 {
                if child.from == child.to {
                    *best = (d, c);
                } else {
                    self.search(c as usize, t, best);
                }
            }
        }
    }
}
