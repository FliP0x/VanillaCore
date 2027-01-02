//! Compares single-block rules with Mojang's answers for random neighbourhoods
//! (tools/oracle/BlockOracle.java): survival, signals, shape updates and placement.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;
use vs_data::{State, data};
use vs_math::random::{LegacyRandom, RandomSource};
use vs_world::blocks::{place, shape, signal};
use vs_world::light::{Layer, Levels};
use vs_world::pos::PosExt;
use vs_world::world::{Env, Rules};
use vs_world::{BlockPos, Chunk, ChunkPos, Dir, World};

struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (a, b) = self.0.split_first_chunk().unwrap();
        self.0 = b;
        *a
    }
    fn u8(&mut self) -> u8 {
        self.take::<1>()[0]
    }
    fn u16(&mut self) -> u16 {
        u16::from_be_bytes(self.take())
    }
    fn i32(&mut self) -> i32 {
        i32::from_be_bytes(self.take())
    }
    fn f32(&mut self) -> f32 {
        f32::from_be_bytes(self.take())
    }
    fn f64(&mut self) -> f64 {
        f64::from_be_bytes(self.take())
    }
    fn ticks(&mut self) -> Vec<Due> {
        let mut all = (0..self.u8()).map(|_| (self.u8() == 1, self.u16(), self.u8() as i64, self.u8() as i8)).collect::<Vec<Due>>();
        // Blocks and fluids have separate queues, which refuse a second tick for the same thing.
        all.sort_by_key(|t| t.0);
        let mut seen = Vec::new();
        all.retain(|t| !seen.contains(&(t.0, t.1)) && { seen.push((t.0, t.1)); true });
        all
    }
}

/// Fluid or block, which, delay, priority.
type Due = (bool, u16, i64, i8);

const FAILED: u16 = 0xFFFF;
const NONE: u16 = 0xFFFE;
const MID: BlockPos = BlockPos { x: 8, y: 66, z: 8 };
const HOME: ChunkPos = ChunkPos { x: 0, z: 0 };

fn world(light: u8) -> World {
    let env = Env { game_time: 0, day_time: 6000, seed: 0, spawn: MID, difficulty: 2, rules: Rules { block_drops: false, ..Rules::default() }, ..Env::default() };
    let mut w = World::new(env, 0);
    let mut c = Chunk::empty(HOME, 0);
    c.levels_mut(Layer::Block).iter_mut().for_each(|l| *l = Levels::Uniform(light));
    c.levels_mut(Layer::Sky).iter_mut().for_each(|l| *l = Levels::Uniform(0));
    w.chunks.insert(HOME, Box::new(c));
    w
}

/// Everything scheduled since the last call, in order.
fn due(w: &mut World) -> Vec<Due> {
    let c = w.chunks.get_mut(&HOME).unwrap();
    let mut all: Vec<_> = [&c.block_ticks, &c.fluid_ticks]
        .into_iter()
        .enumerate()
        .flat_map(|(i, q)| q.iter().map(move |t| (t.order, (i == 1, t.what, t.time, t.priority))))
        .collect();
    c.block_ticks = Default::default();
    c.fluid_ticks = Default::default();
    all.sort_by_key(|t| (t.1.0, t.0));
    all.into_iter().map(|t| t.1).collect()
}

fn show(s: State) -> String {
    let b = s.block_info();
    let props: Vec<_> = b.properties(s).map(|(p, v)| format!("{p:?}={v}")).collect();
    format!("{}[{}]", b.name, props.join(","))
}

fn name(s: u16) -> String {
    match s {
        FAILED => "(failed)".into(),
        NONE => "(none)".into(),
        s => show(State(s)),
    }
}

#[derive(Default)]
struct Report(BTreeMap<String, (usize, String)>);

impl Report {
    fn wrong(&mut self, what: String, detail: impl FnOnce() -> String) {
        let e = self.0.entry(what).or_insert_with(|| (0, detail()));
        e.0 += 1;
    }
}

#[test]
fn block_rules_match_mojangs() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1");
    vs_world::load(&root).unwrap();
    let bytes = std::fs::read(root.join("oracle/blocks.bin")).unwrap();
    let mut input = Input(&bytes);
    let mut report = Report::default();
    let mut worlds: Vec<_> = (0..16).map(world).collect();
    let count = input.i32();
    let mut answers = 0u64;
    let start = Instant::now();
    for _ in 0..count {
        let states: [State; 125] = std::array::from_fn(|_| State(input.u16()));
        let w = &mut worlds[input.u8() as usize];
        let seed = input.i32() as i64;
        let at = |i: usize| BlockPos { x: 6 + (i % 5) as i32, y: 64 + (i / 25) as i32, z: 6 + (i / 5 % 5) as i32 };
        for (i, s) in states.iter().enumerate() {
            w.put(at(i), *s);
        }
        let mid = states[62];
        let kind = format!("{:?}", mid.kind());
        let around = |w: &World| {
            Dir::ALL.map(|d| format!("{d:?}={}", show(w.get(MID.rel(d))))).join(", ")
        };
        w.rng = LegacyRandom::new(seed);
        let want = input.u8();
        if want != 2 {
            answers += 1;
            let got = w.can_survive(mid, MID);
            if got != (want == 1) {
                report.wrong(format!("survive {kind}"), || format!("{} got {got}; {}", show(mid), around(w)));
            }
        }
        let want = input.u8();
        if want != 2 && w.has_signal(MID) != (want == 1) {
            report.wrong("powered".into(), || format!("want {want}; {}", around(w)));
        }
        for d in Dir::ALL {
            let (weak, strong) = (input.u8(), input.u8());
            answers += 2;
            if weak != 99 && signal::power(w, MID, d) != weak as i32 {
                let got = signal::power(w, MID, d);
                report.wrong(format!("signal {kind}"), || format!("{} {d:?} got {got} want {weak}; {}", show(mid), around(w)));
            }
            if strong != 99 && signal::strong(w, mid, MID, d) != strong as i32 {
                let got = signal::strong(w, mid, MID, d);
                report.wrong(format!("strong {kind}"), || format!("{} {d:?} got {got} want {strong}; {}", show(mid), around(w)));
            }
        }
        for d in Dir::ALL {
            let want = input.u16();
            let ticks = input.ticks();
            if want == FAILED {
                continue;
            }
            answers += 1;
            let got = shape::shape(w, mid, MID, d, w.get(MID.rel(d))).0;
            let got_ticks = due(w);
            if got != want {
                report.wrong(format!("shape {kind}"), || format!("{} {d:?} got {} want {}; {}", show(mid), name(got), name(want), around(w)));
            } else if got_ticks != ticks {
                report.wrong(format!("shape ticks {kind}"), || format!("{} {d:?} got {got_ticks:?} want {ticks:?}; {}", show(mid), around(w)));
            }
        }

        w.put(MID, State(input.u16()));
        let item = input.u16();
        let face = Dir::ALL[input.u8() as usize];
        let clicked = if input.u8() == 1 { MID } else { MID.rel(face.opposite()) };
        let click = [input.f64(), input.f64(), input.f64()];
        let look = (input.f32(), input.f32());
        let (sneaking, inside) = (input.u8() == 1, input.u8() == 1);
        let want = input.u16();
        let target = BlockPos { x: input.u8() as i32, y: input.u8() as i32, z: input.u8() as i32 };
        let ticks = input.ticks();
        let next = input.i32();
        if want == FAILED {
            continue;
        }
        answers += 1;
        w.rng = LegacyRandom::new(seed);
        let c = place::Place::new(w, clicked, face, click, inside, look, sneaking, item);
        let it = &data().items[item as usize];
        let c = if !c.can_place(w) {
            None
        } else if it.name == "scaffolding" {
            place::scaffold_target(w, &c)
        } else {
            Some(c)
        };
        let got = c.as_ref().and_then(|c| place::item_state(w, c));
        let id = got.map_or(NONE, |s| s.0);
        let block = data().blocks[it.block.unwrap() as usize].name.to_string();
        let kind = format!("{:?}", vs_data::default_state(it.block.unwrap()).kind());
        let got_ticks = due(w);
        if id != want {
            report.wrong(format!("place {kind}"), || {
                format!("{block} at {clicked:?} {face:?} {click:?} look {look:?} sneak {sneaking} got {} want {}; middle {:?}, {}", name(id), name(want), show(w.get(MID)), around(w))
            });
        } else if want != NONE && (c.unwrap().pos != target || got_ticks != ticks) {
            report.wrong(format!("place target {kind}"), || format!("{block} want {target:?} {ticks:?} got {got_ticks:?}"));
        } else if w.rng.next_int() != next {
            report.wrong(format!("place random {kind}"), || block);
        }
    }
    println!("{count} scenes, {answers} answers in {:?}", start.elapsed());
    for (what, (n, detail)) in &report.0 {
        println!("{n:6} {what}: {detail}");
    }
    assert!(report.0.is_empty(), "{} rules differ", report.0.len());
}
