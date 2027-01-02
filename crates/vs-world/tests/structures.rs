//! Compares the layout of structures with those that Mojang's server made.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use vs_data::Dimension;
use vs_world::making::Maker;
use vs_world::pos::ChunkPos;

struct Want {
    name: String,
    chunk: ChunkPos,
    area: [i32; 6],
    pieces: Vec<String>,
}

fn numbers<'a>(w: impl Iterator<Item = &'a str>) -> [i32; 6] {
    let v: Vec<i32> = w.take(6).map(|n| n.parse().unwrap()).collect();
    v.try_into().unwrap()
}

fn compare(file: &str) {
    compare_in(file, Dimension::Overworld);
}

fn compare_in(file: &str, world: Dimension) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1");
    let Ok(text) = std::fs::read_to_string(root.join("oracle").join(file)) else {
        eprintln!("no recording; skipped");
        return;
    };
    vs_world::load(&root).unwrap();
    let mut lines = text.lines();
    let seed: i64 = lines.next().unwrap().trim_start_matches("seed ").parse().unwrap();
    let mut list: Vec<Want> = Vec::new();
    for l in lines {
        let mut w = l.split(' ');
        if w.next() == Some("start") {
            let name = w.next().unwrap().to_owned();
            let chunk = ChunkPos::new(w.next().unwrap().parse().unwrap(), w.next().unwrap().parse().unwrap());
            list.push(Want { name, chunk, area: numbers(w), pieces: Vec::new() });
        } else {
            list.last_mut().unwrap().pieces.push(l.to_owned());
        }
    }
    let start = Instant::now();
    let maker = Maker::new(&root, seed, world, true, "").unwrap();
    let all = maker.structures.as_ref().unwrap();
    println!("setup {:?}, missing {:?}", start.elapsed(), all.missing());
    let only = std::env::var("ONLY").ok();
    let result: Mutex<BTreeMap<&str, (usize, usize, f64)>> = Mutex::default();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                while let Some(want) = list.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if all.missing().contains(&want.name.as_str()) || only.as_ref().is_some_and(|o| !want.name.contains(o.as_str())) {
                        continue;
                    }
                    let begin = Instant::now();
                    let made = all.starts(want.chunk);
                    let time = begin.elapsed().as_secs_f64() * 1000.0;
                    let mut good = false;
                    if std::env::var("TIMES").is_ok() {
                        println!("{} {time:.2} ms, {} pieces", want.name, want.pieces.len());
                    }
                    if let Some(s) = made.iter().find(|s| all.all[s.kind].name == want.name) {
                        let flat = |a: &vs_world::structure::Area| [a.low[0], a.low[1], a.low[2], a.high[0], a.high[1], a.high[2]];
                        let mut first = None;
                        for i in 0..want.pieces.len().max(s.pieces.len()) {
                            let theirs = want.pieces.get(i).map(|p| {
                                let w: Vec<&str> = p.split(' ').collect();
                                (numbers(w[2..].iter().copied()), w.get(8..).map(|r| r.join(" ")).unwrap_or_default())
                            });
                            let mine = s.pieces.get(i).map(|p| {
                                let rest = if theirs.as_ref().is_some_and(|t| t.1.is_empty()) {
                                    String::new()
                                } else {
                                    let floor = p.floor.map(|f| f.to_string()).unwrap_or("1".into());
                                    format!("{floor} {} {}", if p.floor.is_some() { "rigid" } else { "terrain_matching" }, p.joins.len())
                                };
                                (flat(&p.area), rest)
                            });
                            if theirs != mine && first.is_none() {
                                first = Some((i, theirs, mine));
                            }
                        }
                        good = first.is_none() && flat(&s.area) == want.area;
                        if !good {
                            println!("{} at {:?}: {} pieces instead of {}; {first:?}; {:?} for {:?}", want.name, want.chunk, s.pieces.len(), want.pieces.len(), flat(&s.area), want.area);
                        }
                    } else {
                        println!("{} at {:?} is missing", want.name, want.chunk);
                    }
                    let mut r = result.lock().unwrap();
                    let r = r.entry(&want.name).or_default();
                    r.0 += good as usize;
                    r.1 += !good as usize;
                    r.2 += time;
                }
            });
        }
    });
    let result = result.into_inner().unwrap();
    let mut bad = 0;
    for (n, (g, b, t)) in &result {
        println!("{n:40} {g:3} good {b:3} bad {:8.2} ms each", t / (g + b) as f64);
        bad += b;
    }
    // Nothing may start where Mojang's server has nothing.
    assert_eq!(bad, 0);
}

#[test]
fn layout_a() {
    compare("struct_a.txt");
}

#[test]
fn layout_b() {
    compare("struct_b.txt");
}

#[test]
fn layout_c() {
    compare("struct_c.txt");
}

#[test]
fn layout_nether() {
    compare_in("struct_nether.txt", Dimension::Nether);
}

#[test]
fn layout_end() {
    compare_in("struct_end.txt", Dimension::End);
}

#[test]
fn blocks_nether() {
    common::compare_in("struct_nether.bin", Dimension::Nether, true);
}

#[test]
fn blocks_end() {
    common::compare_in("struct_end.bin", Dimension::End, true);
}

#[test]
fn blocks_b() {
    common::compare("struct_b.bin", true);
}

#[test]
fn blocks_c() {
    common::compare("struct_c.bin", true);
}
