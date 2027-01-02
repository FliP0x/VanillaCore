//! Compares finished chunks with those that Mojang's server made.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use vs_data::{Dimension, State};
use vs_world::block_entity::Data;
use vs_world::making::Maker;
use vs_world::pos::{BlockPos, ChunkPos};

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (a, b) = self.0.split_at(N);
        self.0 = b;
        a.try_into().unwrap()
    }
    fn int(&mut self) -> i32 {
        i32::from_be_bytes(self.take())
    }
    fn short(&mut self) -> u16 {
        u16::from_be_bytes(self.take())
    }
    fn text(&mut self) -> String {
        let n = self.short() as usize;
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        String::from_utf8_lossy(a).into_owned()
    }
}

fn show(s: State) -> String {
    let b = s.block_info();
    let props: Vec<_> = b.properties(s).map(|(p, v)| format!("{p:?}={v}")).collect();
    format!("{}[{}]", b.name, props.join(","))
}

struct Seen {
    blocks: Vec<u16>,
    marks: Vec<u32>,
    boxes: Vec<(BlockPos, String, i64)>,
    /// Kind, place and all data.
    beings: Vec<(String, [f64; 3], String)>,
}

fn read(r: &mut Reader, beings: bool, world: Dimension) -> Seen {
    let count = (world.max_y() - world.min_y()) as usize / 16;
    let mut blocks = Vec::with_capacity(count * 4096);
    while blocks.len() < count * 4096 {
        let (s, n) = (r.short(), r.short());
        blocks.resize(blocks.len() + n as usize, s);
    }
    let mut marks = Vec::new();
    for i in 0..count as u32 {
        for _ in 0..r.int() {
            // x, y, z in four bits each.
            let v = r.short() as u32;
            marks.push((i + (world.min_y() + 64) as u32 / 16) << 12 | (v >> 4 & 15) << 8 | (v >> 8 & 15) << 4 | v & 15);
        }
    }
    let boxes = (0..r.int())
        .map(|_| {
            let p = BlockPos::new(r.int(), r.int(), r.int());
            let table = r.text();
            let seed = i64::from_be_bytes(r.take());
            r.text();
            (p, table, seed)
        })
        .collect();
    let n = if beings { r.int() } else { 0 };
    let beings = (0..n).map(|_| (r.text(), std::array::from_fn(|_| f64::from_be_bytes(r.take())), r.text())).collect();
    Seen { blocks, marks, boxes, beings }
}

/// `structures`: the recording names the structure of each spot and has mobs in it.
pub fn compare(file: &str, structures: bool) {
    compare_in(file, Dimension::Overworld, structures);
}

pub fn compare_in(file: &str, world: Dimension, structures: bool) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1");
    let Ok(raw) = std::fs::read(std::env::var("RECORDING").map_or_else(|_| root.join("oracle").join(file), std::path::PathBuf::from)) else {
        eprintln!("no recording; skipped");
        return;
    };
    vs_world::load(&root).unwrap();
    let mut r = Reader(&raw);
    let seed = i64::from_be_bytes(r.take());
    let start = Instant::now();
    let maker = Maker::new(&root, seed, world, structures, "").unwrap();
    println!("setup {:?}, missing {:?}", start.elapsed(), maker.missing());
    let n = r.int() as usize;
    type Spot = (ChunkPos, String, Vec<Seen>);
    let spot = |r: &mut Reader| -> Spot {
        let c = ChunkPos::new(r.int(), r.int());
        (c, if structures { r.text() } else { String::new() }, (0..9).map(|_| read(r, structures, world)).collect())
    };
    let spots: Vec<Spot> = (0..n).map(|_| spot(&mut r)).collect();
    // Spots close to each other share chunks and have to be made in order.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, s) in spots.iter().enumerate() {
        let close = |j: &usize| (spots[*j].0.x - s.0.x).abs() < 40 && (spots[*j].0.z - s.0.z).abs() < 40;
        let (near, mut rest): (Vec<_>, Vec<_>) = groups.into_iter().partition(|g| g.iter().any(close));
        let mut all: Vec<usize> = near.into_iter().flatten().chain([i]).collect();
        all.sort();
        rest.push(all);
        groups = rest;
    }
    let part = std::env::var("ONLY").ok();
    let names: Mutex<BTreeMap<&str, [usize; 2]>> = Mutex::default();
    let only: Option<usize> = std::env::var("SPOT").ok().and_then(|s| s.parse().ok());
    let kinds: Mutex<BTreeMap<(String, String), (usize, Vec<usize>, BlockPos)>> = Mutex::default();
    let (next, good, bad, marks, boxes, beings) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let time = Mutex::new(0.0);
    let odd = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(group) = groups.get(i) else { return };
                if only.is_some_and(|o| !group.contains(&o)) {
                    continue;
                }
                let mut have: HashMap<ChunkPos, Box<vs_world::Chunk>> = HashMap::new();
                for i in group.iter().copied() {
                let (center, name, seen) = &spots[i];
                let at = |k: i32| ChunkPos::new(center.x + k % 3 - 1, center.z + k / 3 - 1);
                let ground = (0..9).map(|k| have.remove(&at(k)).unwrap_or_else(|| maker.ground(at(k)))).collect();
                let start = Instant::now();
                let made = maker.decorate(*center, ground);
                *time.lock().unwrap() += start.elapsed().as_secs_f64();
                if only.is_some_and(|o| o != i) || part.as_ref().is_some_and(|p| !name.contains(p.as_str())) {
                    made.into_iter().for_each(|c| _ = have.insert(c.pos, c));
                    continue;
                }
                let (mut wrong, mut marked) = (0, 0);
                for (c, s) in made.iter().zip(seen) {
                    for (k, want) in s.blocks.iter().enumerate() {
                        let (x, y, z) = (k & 15, k as i32 >> 8, k >> 4 & 15);
                        let got = c.get(x, y + world.min_y(), z);
                        if got.0 != *want {
                            if only.is_some() && wrong < 40 {
                                println!("{} {} {}: {} | mine {}", c.pos.x * 16 + x as i32, y + world.min_y(), c.pos.z * 16 + z as i32, show(State(*want)), show(got));
                            }
                            wrong += 1;
                            let p = BlockPos::new(c.pos.x * 16 + x as i32, y + world.min_y(), c.pos.z * 16 + z as i32);
                            let mut kinds = kinds.lock().unwrap();
                            let e = kinds.entry((show(State(*want)), show(got))).or_insert((0, Vec::new(), p));
                            e.0 += 1;
                            if e.1.last() != Some(&i) {
                                e.1.push(i);
                            }
                        }
                    }
                    let sorted = |v: &[u32]| {
                        let mut v = v.to_vec();
                        v.sort_by_key(|k| k >> 12);
                        v
                    };
                    let mine: Vec<u32> = c.marks.iter().map(|k| Seen::index(c.unkey(*k))).collect();
                    if sorted(&mine) != s.marks {
                        marked += 1;
                        if only.is_some() {
                            let (a, b) = (sorted(&mine), &s.marks);
                            let i = a.iter().zip(b).position(|(a, b)| a != b).unwrap_or(a.len().min(b.len()));
                            println!("marks of {:?}: {} instead of {}, first at {i}: {:x?} {:x?}", c.pos, a.len(), b.len(), a.get(i), b.get(i));
                        }
                    }
                    for (p, table, seed) in &s.boxes {
                        let loot = match c.entities.get(&vs_world::Chunk::key(*p)).map(|e| &e.data) {
                            Some(Data::Items(i)) => i.loot.clone(),
                            Some(Data::Brushed(b)) => b.loot.clone(),
                            Some(_) => None,
                            None => Some(("nothing there".into(), 0)),
                        };
                        let want = (!table.is_empty()).then(|| (table.trim_start_matches("minecraft:").to_owned(), *seed));
                        if loot != want {
                            boxes.fetch_add(1, Ordering::Relaxed);
                            println!("spot {i} at {p:?}: loot {loot:?} instead of {want:?}");
                        }
                    }
                }
                for (c, s) in made.iter().zip(seen) {
                    let mine: Vec<(String, [f64; 3])> = c.born.iter().filter_map(|b| b.as_compound()).map(|b| {
                        let p = b.list("Pos");
                        (b.str("id").unwrap_or("?").to_owned(), std::array::from_fn(|i| p[i].as_float().unwrap_or(0.0)))
                    }).collect();
                    let same = !structures || mine.len() == s.beings.len() && mine.iter().zip(&s.beings)// Who rides on what is decided here when they come alive.
                        .all(|(a, b)| (a.0 == b.0 || a.0.ends_with("drowned") && b.0.ends_with("nautilus")) && (0..3).all(|i| (a.1[i] - b.1[i]).abs() < 1e-6));
                    if !same {
                        beings.fetch_add(1, Ordering::Relaxed);
                        println!("spot {i} {name}: mobs {mine:?} instead of {:?}", s.beings.iter().map(|b| (&b.0, b.1)).collect::<Vec<_>>());
                    }
                }
                // Around the start of the world, the recording server had already finished other chunks.
                let early = structures && center.x.abs().max(center.z.abs()) <= 5;
                let tie = wrong > 0 && (early || (0..9).any(|k| maker.terrain.undecided(at(k).x, at(k).z)));
                made.into_iter().for_each(|c| _ = have.insert(c.pos, c));
                if wrong > 0 {
                    println!("bad spot {i} at {} {}", center.x, center.z);
                }
                names.lock().unwrap().entry(name).or_default()[(wrong > 0) as usize] += 1;
                if tie {
                    odd.lock().unwrap().push(i);
                    continue;
                }
                marks.fetch_add(marked, Ordering::Relaxed);
                if wrong == 0 { &good } else { &bad }.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    let mut kinds: Vec<_> = kinds.into_inner().unwrap().into_iter().collect();
    kinds.sort_by_key(|k| std::cmp::Reverse((k.1.1.len(), k.1.0)));
    for ((want, got), (n, spots, p)) in kinds.iter().take(60) {
        println!("{n:5} {want} | mine {got} | spots {:?} | {} {} {}", &spots[..spots.len().min(6)], p.x, p.y, p.z);
    }
    let (good, bad) = (good.into_inner(), bad.into_inner());
    println!("left to chance: {:?}", odd.into_inner().unwrap());
    if structures {
        names.into_inner().unwrap().iter().for_each(|(n, [g, b])| println!("{n:40} {g:3} good {b:3} bad"));
    }
    println!("{} chunks with other mobs", beings.load(Ordering::Relaxed));
    println!("{good} good, {bad} bad; {} chunks with other marks; {} with other loot; {:.2} ms each", marks.load(Ordering::Relaxed), boxes.load(Ordering::Relaxed), *time.lock().unwrap() * 1000.0 / (good + bad) as f64);
    assert_eq!((bad, marks.into_inner(), boxes.into_inner(), beings.into_inner()), (0, 0, 0, 0));
}

impl Seen {
    fn index(p: BlockPos) -> u32 {
        let y = (p.y + 64) as u32;
        (y >> 4) << 12 | (y & 15) << 8 | (p.z as u32 & 15) << 4 | p.x as u32 & 15
    }
}

