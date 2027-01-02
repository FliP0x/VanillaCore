//! Compares terrain with chunks that Mojang's server made.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;
use vs_data::{Dimension, State, data};
use vs_gen::Generator;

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
}

#[test]
fn places_to_start() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1");
    if !root.join("oracle").exists() {
        return;
    }
    vs_data::game::load(&root).unwrap();
    for (seed, want) in [(12345, (6, -2)), (-987654321, (-3, -19)), (777, (0, 0))] {
        assert_eq!(Generator::new(&root, seed).unwrap().origin(), want);
    }
}

#[test]
fn terrain_near_spawn() {
    compare("terrain_a.bin");
}

#[test]
fn terrain_of_many_biomes() {
    compare("terrain_b.bin");
}

#[test]
fn terrain_at_odd_places() {
    compare("terrain_c.bin");
}

#[test]
fn terrain_at_more_odd_places() {
    compare("terrain_d.bin");
    compare("terrain_e.bin");
}

#[test]
fn nether() {
    compare_in("nether_a.bin", Dimension::Nether);
    compare_in("nether_b.bin", Dimension::Nether);
}

#[test]
fn end() {
    compare_in("end_a.bin", Dimension::End);
    compare_in("end_b.bin", Dimension::End);
}

fn compare(file: &str) {
    compare_in(file, Dimension::Overworld);
}

fn compare_in(file: &str, dimension: Dimension) {
    // The recordings hold as many sections as the world has.
    let (low, count) = (dimension.min_y(), (dimension.max_y() - dimension.min_y()) as usize / 16);
    let skip = (low + 64) as usize / 16;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1");
    let Ok(raw) = std::fs::read(root.join("oracle").join(file)) else {
        eprintln!("no recording; skipped");
        return;
    };
    vs_data::game::load(&root).unwrap();
    let mut r = Reader(&raw);
    let seed = i64::from_be_bytes(r.take());
    for i in 0..r.int() {
        let n = u16::from_be_bytes(r.take()) as usize;
        let (name, rest) = r.0.split_at(n);
        r.0 = rest;
        assert_eq!(name, data().entries("worldgen/biome")[i as usize].as_bytes());
    }
    let start = Instant::now();
    let g = Generator::of(&root, seed, dimension).unwrap();
    println!("setup {:?}", start.elapsed());
    let (mut blocks, mut biomes, mut marks, mut good, mut time) = (0, 0, 0, 0, 0.0);
    let mut kinds: BTreeMap<(String, String), (usize, [i32; 3])> = BTreeMap::new();
    let chunks = r.int();
    for _ in 0..chunks {
        let (cx, cz) = (r.int(), r.int());
        let start = Instant::now();
        let t = g.terrain(cx, cz, None);
        time += start.elapsed().as_secs_f64();
        // Mojang's server had already decorated its spawn, which reaches into the chunks around it.
        let spoilt = file == "terrain_a.bin" && (cx - 6).abs() <= 2 && (cz + 2).abs() <= 4;
        let before = (blocks, biomes, marks);
        for s in skip..skip + count {
            for i in 0..4096usize {
                let want = State(u16::from_be_bytes(r.take()));
                let (x, y, z) = (i & 15, s * 16 + (i >> 8), i >> 4 & 15);
                let have = t.blocks[(z << 4 | x) * 384 + y];
                if want != have && !spoilt {
                    blocks += 1;
                    let name = |s: State| data().blocks[s.block() as usize].name.clone();
                    let at = [cx * 16 + x as i32, y as i32 - 64, cz * 16 + z as i32];
                    kinds.entry((name(want), name(have))).or_insert((0, at)).0 += 1;
                }
            }
            for i in 0..4096usize {
                let want = r.take::<1>()[0];
                let have = t.biomes[s].at(i);
                if want != have && !spoilt {
                    biomes += 1;
                    let name = |b: u8| data().entries("worldgen/biome")[b as usize].clone();
                    let at = [cx * 16 + (i as i32 & 15), (s * 16 + (i >> 8)) as i32 - 64, cz * 16 + (i as i32 >> 4 & 15)];
                    kinds.entry((name(want), name(have))).or_insert((0, at)).0 += 1;
                }
            }
        }
        for s in skip..skip + count {
            let n = r.int();
            let mut want: Vec<i16> = (0..n).map(|_| i16::from_be_bytes(r.take())).collect();
            let here = t.flows.iter().filter(|m| (m.1 + 64) as usize / 16 == s);
            let mut have: Vec<i16> = here.map(|m| m.0 as i16 | (m.1 & 15) << 4 | (m.2 as i16) << 8).collect();
            want.sort();
            have.sort();
            marks += (want != have) as usize;
        }
        if before != (blocks, biomes, marks) {
            println!("chunk {cx} {cz} differs by {} blocks, {} biomes", blocks - before.0, biomes - before.1);
        }
        if before != (blocks, biomes, marks) && g.undecided(cx, cz) {
            println!("chunk {cx} {cz} was left to chance");
            (blocks, biomes, marks) = before;
        }
        good += (before == (blocks, biomes, marks)) as usize;
    }
    println!("{good}/{chunks} chunks equal; wrong: {blocks} blocks, {biomes} biomes, {marks} sections of marks");
    println!("{:.2} ms per chunk", time * 1000.0 / chunks as f64);
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_by_key(|k| std::cmp::Reverse(k.1.0));
    for ((want, have), (n, at)) in kinds.iter().take(25) {
        println!("{n:8} {want} but got {have}, first at {at:?}");
    }
    assert_eq!((blocks, biomes, marks), (0, 0, 0));
}

/// Single columns agree with whole chunks, wherever no cave or surface rule changed the top.
#[test]
fn columns() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1");
    if !root.exists() {
        return;
    }
    vs_data::game::load(&root).unwrap();
    let g = Generator::new(&root, 1234).unwrap();
    let (mut same, mut all) = (0, 0);
    let mut time = std::time::Duration::ZERO;
    for c in 0..40 {
        let (cx, cz) = (c * 37 - 700, c * -53 + 300);
        let t = g.terrain(cx, cz, None);
        for (x, z) in [(0usize, 0usize), (8, 8), (15, 3)] {
            let column = &t.blocks[(z << 4 | x) * 384..][..384];
            let top = column.iter().rposition(|s| !s.is_air()).map_or(-64, |y| y as i32 - 63);
            let start = std::time::Instant::now();
            let h = g.base_height(cx * 16 + x as i32, cz * 16 + z as i32, false);
            time += start.elapsed();
            all += 1;
            same += (h == top) as i32;
        }
        // Cells and blocks tell of the same biomes.
        let cells = g.biomes_in([cx * 4 - 1, -17, cz * 4 - 1], [6, 98, 6]);
        let cell = |[x, y, z]: [i32; 3]| cells[((z - cz * 4 + 1) * 6 + x - cx * 4 + 1) as usize * 98 + (y.clamp(-16, 79) + 17) as usize];
        for i in (0..98304).step_by(37) {
            let [x, y, z] = [i & 15, i >> 8, i >> 4 & 15];
            let zoomed = vs_gen::terrain::zoomed(vs_gen::terrain::zoom_seed(1234), cx * 16 + x, y - 64, cz * 16 + z, cell);
            let here = t.biomes[y as usize >> 4].at(i as usize & 4095);
            assert!(zoomed == here || g.undecided(cx, cz), "{zoomed} is not {here}");
        }
    }
    println!("{same} of {all} heights alike, {:?} each", time / all as u32);
    assert!(same * 10 > all * 9);
}
