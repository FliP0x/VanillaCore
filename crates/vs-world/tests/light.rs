//! Compares light with what Mojang's engine computed for the same scenes (tools/oracle/LightOracle.java).

use std::path::PathBuf;
use std::time::{Duration, Instant};
use vs_data::State;
use vs_world::light::{Layer, LightQueues, Window, light_alone};
use vs_world::{Chunk, ChunkPos};

struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn int(&mut self) -> i32 {
        let (a, b) = self.0.split_first_chunk().unwrap();
        self.0 = b;
        i32::from_be_bytes(*a)
    }

    fn block(&mut self) -> (i32, i32, i32, State) {
        (self.int(), self.int(), self.int(), State(self.int() as u16))
    }
}

/// The 3x3 window around chunk `c` of a 3x3 scene.
fn window<'a>(chunks: &'a mut [Chunk], c: usize, queues: &'a mut LightQueues) -> Window<'a> {
    let (cx, cz) = (c as i32 % 3, c as i32 / 3);
    let mut out = [const { None }; 9];
    for (i, chunk) in chunks.iter_mut().enumerate() {
        let (x, z) = (i as i32 % 3 - cx + 1, i as i32 / 3 - cz + 1);
        if (0..3).contains(&x) && (0..3).contains(&z) {
            out[(z * 3 + x) as usize] = Some(chunk);
        }
    }
    Window { chunks: out, queues }
}

fn compare(chunks: &[Chunk], input: &mut Input, what: &str) {
    for y in -65..80 {
        let (layer, rest) = input.0.split_at(48 * 48);
        input.0 = rest;
        for (i, want) in layer.iter().enumerate() {
            let (x, z) = (i % 48, i / 48);
            let c = &chunks[z / 16 * 3 + x / 16];
            let got = [Layer::Sky, Layer::Block].map(|l| c.light(l, x & 15, y, z & 15));
            assert_eq!(got, [want >> 4, want & 15], "{what}: [sky, block] at {x} {y} {z}");
        }
    }
}

#[test]
fn light_matches_mojangs_engine() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1");
    vs_data::game::load(&root).unwrap();
    let bytes = std::fs::read(root.join("oracle/light.bin")).unwrap();
    let mut input = Input(&bytes);
    let mut queues = LightQueues::default();
    let (mut alone, mut edits_time, mut edit_count) = (Duration::ZERO, Duration::ZERO, 0);
    let scenes = input.int();
    for scene in 0..scenes {
        let mut chunks: Vec<_> = (0..9).map(|i| Chunk::empty(ChunkPos::new(i % 3, i / 3), 0)).collect();
        for _ in 0..input.int() {
            let (x, y, z, s) = input.block();
            chunks[(z >> 4) as usize * 3 + (x >> 4) as usize].set(x as usize & 15, y, z as usize & 15, s);
        }
        let start = Instant::now();
        chunks.iter_mut().for_each(|c| light_alone(c, &mut queues));
        (0..9).for_each(|c| window(&mut chunks, c, &mut queues).join_edges());
        alone += start.elapsed();
        compare(&chunks, &mut input, &format!("scene {scene}, first light"));
        for round in 0..3 {
            let mut edits = Vec::new();
            for _ in 0..input.int() {
                let (x, y, z, s) = input.block();
                chunks[4].set(x as usize & 15, y, z as usize & 15, s);
                edits.push((x, y, z));
            }
            let start = Instant::now();
            window(&mut chunks, 4, &mut queues).blocks_changed(&edits);
            edits_time += start.elapsed();
            edit_count += edits.len();
            compare(&chunks, &mut input, &format!("scene {scene}, edit round {round}"));
        }
    }
    assert!(input.0.is_empty());
    println!("first light {:?} per chunk, edits {:?} each", alone / (scenes as u32 * 9), edits_time / edit_count as u32);
}
