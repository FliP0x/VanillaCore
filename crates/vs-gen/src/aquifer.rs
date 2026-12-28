//! Water and lava underground.
//!
//! The world is split into cells of 16 x 12 x 16 blocks with one spot each that has its own fluid level. A block
//! belongs to its closest spot, and rock grows between spots that would otherwise pour into each other.

use crate::density::{Id, Sampler};
use crate::noise::Volume;
use crate::temperature::SEA_LEVEL;
use crate::{HEIGHT, MIN_Y};
use crate::seeds::Seeds;
use vs_math::random::RandomSource;

/// The functions the fluids depend on.
pub struct Config {
    pub barrier: Id,
    pub floodedness: Id,
    pub spread: Id,
    pub lava: Id,
    pub exclusion: Id,
    pub surface: Id,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fluid {
    None,
    Water,
    Lava,
}

/// A fluid that fills everything below a height.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Level {
    top: i32,
    fluid: Fluid,
}

impl Level {
    #[inline]
    fn at(self, y: i32) -> Fluid {
        if y < self.top { self.fluid } else { Fluid::None }
    }
}

const LAVA: Level = Level { top: -54, fluid: Fluid::Lava };
const SEA: Level = Level { top: SEA_LEVEL, fluid: Fluid::Water };
/// For spots without any fluid.
const NOWHERE: i32 = -2032 << 4;

#[inline]
fn global(y: i32) -> Level {
    if y < -54 { LAVA } else { SEA }
}

struct Spot {
    at: [i32; 3],
    level: Option<Level>,
}

const LAYERS: usize = 35;
/// How far around the chunk the surface is known, in steps of four blocks.
const REACH: usize = 4 * 7 + 4;

pub struct Aquifer<'a> {
    /// `None` where all openings below one height hold the same.
    config: Option<&'a Config>,
    sea: Level,
    /// Three by three columns of cells, by layer.
    spots: Vec<Spot>,
    cell: [i32; 3],
    dry_above: i32,
    surface: Box<[i32; REACH * REACH]>,
    surface_from: [i32; 2],
    /// Whether the block asked for last lies where fluids meet and have to start flowing.
    pub flows: bool,
}

fn similarity(a: i32, b: i32) -> f64 {
    1.0 - (b - a) as f64 / 25.0
}

const FLOWS: f64 = 1.0 - (144 - 100) as f64 / 25.0;

impl<'a> Aquifer<'a> {
    pub fn new(config: &'a Config, s: &mut Sampler, random: &Seeds, cx: i32, cz: i32) -> Self {
        let cell = [cx - 1, (MIN_Y + 1).div_euclid(12) - 1, cz - 1];
        let mut spots = Vec::with_capacity(LAYERS * 9);
        for y in 0..LAYERS as i32 {
            for z in 0..3 {
                for x in 0..3 {
                    let c = [cell[0] + x, cell[1] + y, cell[2] + z];
                    let mut r = random.at(c[0], c[1], c[2]);
                    let x = c[0] * 16 + r.next_int_bounded(10);
                    let y = c[1] * 12 + r.next_int_bounded(9);
                    let z = c[2] * 16 + r.next_int_bounded(10);
                    spots.push(Spot { at: [x, y, z], level: None });
                }
            }
        }
        debug_assert_eq!((MIN_Y + HEIGHT as i32).div_euclid(12) + 1 - cell[1] + 1, LAYERS as i32);
        let mut a = Self {
            config: Some(config),
            sea: SEA,
            spots,
            cell,
            dry_above: 0,
            surface: Box::new([i32::MIN; REACH * REACH]),
            surface_from: [(cx - 1) * 4 - 12, (cz - 1) * 4 - 4],
            flows: false,
        };
        let v = Volume { size: [11, 1, 11], min: [(cx - 1) * 16, 0, (cz - 1) * 16], step: [4, 1, 4] };
        let levels = s.volume(config.surface, &v);
        let mut max = i32::MIN;
        for z in 0..11 {
            for x in 0..11 {
                let l = levels[v.index(x, 0, z)].floor() as i32;
                let i = a.surface_index(v.block(0, x), v.block(2, z));
                a.surface[i] = l;
                max = max.max(l);
            }
        }
        s.give(levels);
        let layer = (max + 8 + 12).div_euclid(12) + 1;
        a.dry_above = layer * 12 + 11 - 1;
        a
    }

    /// For worlds with a single sea and nothing else.
    pub fn flat(top: i32, fluid: Fluid) -> Self {
        Self {
            config: None,
            sea: Level { top, fluid },
            spots: Vec::new(),
            cell: [0; 3],
            dry_above: 0,
            surface: Box::new([0; REACH * REACH]),
            surface_from: [0; 2],
            flows: false,
        }
    }

    fn config(&self) -> &'a Config {
        self.config.expect("only asked for where water is underground")
    }

    fn surface_index(&self, x: i32, z: i32) -> usize {
        ((x >> 2) - self.surface_from[0]) as usize + ((z >> 2) - self.surface_from[1]) as usize * REACH
    }

    fn surface(&mut self, s: &mut Sampler, x: i32, z: i32) -> i32 {
        let i = self.surface_index(x, z);
        if self.surface[i] == i32::MIN {
            self.surface[i] = s.at(self.config().surface, [x & !3, 0, z & !3]).floor() as i32;
        }
        self.surface[i]
    }

    /// Above this height every opening holds air or the sea.
    pub fn dry_above(&self) -> i32 {
        self.dry_above
    }

    /// What fills a block if its density alone does not make it rock. `None` means rock.
    pub fn fill(&mut self, s: &mut Sampler, [x, y, z]: [i32; 3], density: f64) -> Option<Fluid> {
        self.flows = false;
        if density > 0.0 {
            return None;
        }
        if self.config.is_none() {
            return Some(self.sea.at(y));
        }
        let global_here = global(y).at(y);
        if y > self.dry_above {
            return Some(global_here);
        }
        if global_here == Fluid::Lava {
            return Some(Fluid::Lava);
        }
        let mut near = [(i32::MAX, 0usize); 4];
        let first = [((x - 5) >> 4) - self.cell[0], (y + 1).div_euclid(12) - 1 - self.cell[1], ((z - 5) >> 4) - self.cell[2]];
        for dx in 0..2 {
            for dy in 0..3 {
                for dz in 0..2 {
                    let i = (((first[1] + dy) * 3 + first[2] + dz) * 3 + first[0] + dx) as usize;
                    let at = &self.spots[i].at;
                    let (dx, dy, dz) = (at[0] - x, at[1] - y, at[2] - z);
                    let d = dx * dx + dy * dy + dz * dz;
                    // Of equally close ones the last comes first.
                    if near[3].0 >= d {
                        let mut to = 3;
                        while to > 0 && near[to - 1].0 >= d {
                            near[to] = near[to - 1];
                            to -= 1;
                        }
                        near[to] = (d, i);
                    }
                }
            }
        }
        let [(d1, i1), (d2, i2), (d3, i3), (d4, i4)] = near;
        let one = self.level(s, i1);
        let near12 = similarity(d1, d2);
        let fluid = one.at(y);
        if near12 <= 0.0 {
            self.flows = near12 >= FLOWS && one != self.level(s, i2);
            return Some(fluid);
        }
        if fluid == Fluid::Water && global(y - 1).at(y - 1) == Fluid::Lava {
            self.flows = true;
            return Some(fluid);
        }
        let barrier = &mut None;
        let two = self.level(s, i2);
        if density + near12 * self.pressure(s, [x, y, z], barrier, one, two) > 0.0 {
            return None;
        }
        let three = self.level(s, i3);
        let near13 = similarity(d1, d3);
        if near13 > 0.0 && density + near12 * near13 * self.pressure(s, [x, y, z], barrier, one, three) > 0.0 {
            return None;
        }
        let near23 = similarity(d2, d3);
        if near23 > 0.0 && density + near12 * near23 * self.pressure(s, [x, y, z], barrier, two, three) > 0.0 {
            return None;
        }
        self.flows = one != two
            || near23 >= FLOWS && two != three
            || near13 >= FLOWS && one != three
            || near13 >= FLOWS && similarity(d1, d4) >= FLOWS && one != self.level(s, i4);
        Some(fluid)
    }

    fn pressure(&self, s: &mut Sampler, at: [i32; 3], barrier: &mut Option<f64>, a: Level, b: Level) -> f64 {
        let y = at[1];
        if matches!((a.at(y), b.at(y)), (Fluid::Lava, Fluid::Water) | (Fluid::Water, Fluid::Lava)) {
            return 2.0;
        }
        let apart = (a.top - b.top).abs();
        if apart == 0 {
            return 0.0;
        }
        let above = y as f64 + 0.5 - 0.5 * (a.top + b.top) as f64;
        let inside = apart as f64 / 2.0 - above.abs();
        let gradient = if above > 0.0 {
            let c = 0.0 + inside;
            if c > 0.0 { c / 1.5 } else { c / 2.5 }
        } else {
            let c = 3.0 + inside;
            if c > 0.0 { c / 3.0 } else { c / 10.0 }
        };
        let noise = if (-2.0..=2.0).contains(&gradient) { *barrier.get_or_insert_with(|| s.at(self.config().barrier, at) as f64) } else { 0.0 };
        2.0 * (noise + gradient)
    }

    fn level(&mut self, s: &mut Sampler, i: usize) -> Level {
        if let Some(l) = self.spots[i].level {
            return l;
        }
        let l = self.find_level(s, self.spots[i].at);
        self.spots[i].level = Some(l);
        l
    }

    fn find_level(&mut self, s: &mut Sampler, [x, y, z]: [i32; 3]) -> Level {
        const AROUND: [[i32; 2]; 13] =
            [[0, 0], [-2, -1], [-1, -1], [0, -1], [1, -1], [-3, 0], [-2, 0], [-1, 0], [1, 0], [-2, 1], [-1, 1], [0, 1], [1, 1]];
        let here = global(y);
        let mut lowest = i32::MAX;
        let mut under_sea = false;
        for (i, [dx, dz]) in AROUND.into_iter().enumerate() {
            let surface = self.surface(s, x + dx * 16, z + dz * 16);
            let raised = surface + 8;
            if i == 0 && y - 12 > raised {
                return here;
            }
            let pokes_out = y + 12 > raised;
            if (pokes_out || i == 0) && global(raised).at(raised) != Fluid::None {
                under_sea |= i == 0;
                if pokes_out {
                    return global(raised);
                }
            }
            lowest = lowest.min(surface);
        }
        let mut top = NOWHERE;
        if s.at(self.config().exclusion, [x, y, z]) <= 0.0 {
            let below = (lowest + 8 - y) as f64;
            let factor = if under_sea { 1.0 - (below / 64.0).clamp(0.0, 1.0) } else { 0.0 };
            let noise = (s.at(self.config().floodedness, [x, y, z]) as f64).clamp(-1.0, 1.0);
            let part = (factor - 1.0) / (0.0 - 1.0);
            let full = -0.3 + part * (0.8 - -0.3);
            let partial = -0.8 + part * (0.4 - -0.8);
            if noise - full > 0.0 {
                top = here.top;
            } else if noise - partial > 0.0 {
                let cell = [x.div_euclid(16), y.div_euclid(40), z.div_euclid(16)];
                let spread = (s.at(self.config().spread, cell) * 10.0) as f64;
                top = lowest.min(cell[1] * 40 + 20 + (spread / 3.0).floor() as i32 * 3);
            }
        }
        let mut fluid = here.fluid;
        if top <= -10 && top != NOWHERE && fluid != Fluid::Lava {
            let cell = [x.div_euclid(64), y.div_euclid(40), z.div_euclid(64)];
            if (s.at(self.config().lava, cell) as f64).abs() > 0.3 {
                fluid = Fluid::Lava;
            }
        }
        Level { top, fluid }
    }
}
