//! Replays scenes that Mojang's server ran (tools/oracle/LiveOracle.java) and compares every block
//! after every tick, together with the state of the random number generator.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use vs_data::{State, data};
use vs_math::random::LegacyRandom;
use vs_world::pos::PosExt;
use vs_world::update::flag;
use vs_world::world::{Env, Rules};
use vs_world::{BlockPos, Chunk, ChunkPos, World};

const W: i32 = 14;
const H: i32 = 12;
const CELLS: usize = (W * H * W) as usize;

struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (a, b) = self.0.split_first_chunk().unwrap();
        self.0 = b;
        *a
    }
    fn u16(&mut self) -> u16 {
        u16::from_be_bytes(self.take())
    }
    fn i32(&mut self) -> i32 {
        i32::from_be_bytes(self.take())
    }
    fn i64(&mut self) -> i64 {
        i64::from_be_bytes(self.take())
    }
}

fn show(s: State) -> String {
    let b = s.block_info();
    let props: Vec<_> = b.properties(s).map(|(p, v)| format!("{p:?}={v}")).collect();
    format!("{}[{}]", b.name, props.join(","))
}

fn at(base: BlockPos, i: usize) -> BlockPos {
    let i = i as i32;
    base.add(i % W, i / W / W, i / W % W)
}

fn replay(theme: &str) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1");
    vs_world::load(&root).unwrap();
    let bytes = std::fs::read(std::env::var("RECORDING").map_or_else(|_| root.join(format!("oracle/live_{theme}.bin")), PathBuf::from)).unwrap();
    let mut input = Input(&bytes);
    let (scenes, ticks) = (input.i32(), input.i32());
    let (mut spent, mut good, mut good_ticks) = (Duration::ZERO, 0, 0);
    let mut wrong: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for scene in 0..scenes {
        let base = BlockPos { x: input.i32(), y: input.i32(), z: input.i32() };
        let seed = input.i64();
        let game_time = input.i64();
        let env = Env { game_time, day_time: 6000, seed: 0, spawn: base, difficulty: 2, rules: Rules { block_drops: false, random_tick_speed: 0, fire_spread_radius: -1, spawn_mobs: false, ..Rules::default() }, ..Env::default() };
        let mut w = World::new(env, 0);
        for i in 0..36 {
            let pos = ChunkPos::new(i % 6 - 1, i / 6 - 1);
            w.chunks.insert(pos, Box::new(Chunk::flat(pos, 0)));
        }
        for i in 0..CELLS {
            let p = at(base, i);
            let d = [p.x - base.x, p.y - base.y, p.z - base.z];
            if d.contains(&0) || d[0] == W - 1 || d[1] == H - 1 || d[2] == W - 1 {
                w.put(p, vs_data::default_state(vs_data::ids::block::STONE));
            }
        }
        w.update_light();
        w.rng = LegacyRandom::new(seed);
        let mut want: Vec<State> = (0..CELLS).map(|i| w.get(at(base, i))).collect();
        let mut ok = true;
        for t in 0..ticks {
            let ops = input.u16();
            for n in 0..=ops {
                let op = (n < ops).then(|| (input.u16() as usize, State(input.u16())));
                let before = want.clone();
                if ok {
                    let start = Instant::now();
                    match op {
                        Some((i, s)) => {
                            w.set(at(base, i), s, flag::ALL);
                            w.update_light();
                        }
                        None => {
                            w.env.game_time += 1;
                            w.tick();
                            good_ticks += 1;
                        }
                    }
                    spent += start.elapsed();
                }
                let rng = input.i64();
                loop {
                    match input.u16() {
                        0xFFFF => break,
                        i => want[i as usize] = State(input.u16()),
                    }
                }
                let entities = if op.is_none() { input.u16() } else { 0 };
                if !ok {
                    continue;
                }
                let got: Vec<State> = (0..CELLS).map(|i| w.get(at(base, i))).collect();
                let same_rng = w.rng.seed() == rng;
                ok = same_rng && got == want;
                if ok {
                    continue;
                }
                let name = |s: State| data().blocks[s.block() as usize].name.clone();
                let diff: Vec<usize> = (0..CELLS).filter(|i| got[*i] != want[*i]).collect();
                let cause = op.map_or("tick".into(), |(i, s)| format!("set {} over {}", name(s), name(before[i])));
                let kind = match diff.first() {
                    Some(i) => format!("{cause}: {} -> got {} want {}", name(before[*i]), name(got[*i]), name(want[*i])),
                    None => format!("{cause}: random numbers"),
                };
                let e = wrong.entry(kind).or_insert_with(|| {
                    let mut text = format!("scene {scene} tick {t} op {n} ({} differ, rng same {same_rng}, {entities} entities) {}", diff.len(), op.map_or(String::new(), |(i, s)| format!("{i}={}", show(s))));
                    if !same_rng {
                        // How many numbers one side drew more than the other.
                        let step = |s: i64| s.wrapping_mul(25214903917).wrapping_add(11) & ((1 << 48) - 1);
                        let steps = |mut a: i64, b: i64| (0..2000).find(|_| { a = step(a); a == b }).map(|n| n + 1);
                        text += &format!(" draws missing {:?}, too many {:?}", steps(w.rng.seed(), rng), steps(rng, w.rng.seed()));
                    }
                    let main = diff.first().copied().or(op.map(|o| o.0));
                    let mut around = |i: usize, what: &str| {
                        text += &format!("\n    {what} {i} at {:?}: before {} got {} want {}", at(base, i), show(before[i]), show(got[i]), show(want[i]));
                        for d in vs_world::Dir::ALL {
                            let (x, y, z) = d.offset();
                            if let Some(j) = usize::try_from(i as i32 + x + z * W + y * W * W).ok().filter(|j| *j < CELLS) {
                                text += &format!("\n        {d:?}: {}{}", show(before[j]), if before[j] == want[j] { String::new() } else { format!(" => {}", show(want[j])) });
                            }
                        }
                    };
                    main.into_iter().for_each(|i| around(i, "first"));
                    if let Some(m) = main {
                        let light = |i: usize| w.raw_brightness(at(base, i), 0);
                        text += &format!("\n    light {}, sources:", light(m));
                        for i in (0..CELLS).filter(|i| before[*i].info().light > 0) {
                            text += &format!(" {i}={} ({})", show(before[i]), light(i));
                        }
                    }
                    let others: Vec<_> = (0..CELLS).filter(|i| before[*i] != want[*i]).take(8).map(|i| format!("{i}: {} => {}", show(before[i]), show(want[i]))).collect();
                    text += &format!("\n    expected changes: {others:#?}");
                    (0, text)
                });
                e.0 += 1;
            }
            w.shouts.clear();
            w.changed_chunks.clear();
            w.chunks.values_mut().for_each(|c| c.changed.clear());
        }
        good += ok as i32;
    }
    println!("{theme}: {good} of {scenes} scenes identical, {:.1} us per tick over {good_ticks} ticks", spent.as_secs_f64() * 1e6 / good_ticks.max(1) as f64);
    let mut list: Vec<_> = wrong.into_iter().collect();
    list.sort_by_key(|(_, (n, _))| std::cmp::Reverse(*n));
    for (what, (n, detail)) in list.iter().take(8) {
        println!("{n:4}x {what}\n    {detail}");
    }
    assert!(list.is_empty(), "{theme} differs");
}

macro_rules! themes {
    ($($name:ident)*) => { $(#[test] fn $name() { replay(stringify!($name)); })* };
}

themes!(redstone pistons fluids rails plants fire);
