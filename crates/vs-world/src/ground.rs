//! Ground that plugins make. The threads that make chunks ask Java for it, and the game does not wait.

use crate::chunk::{Chunk, Stage};
use crate::making::Making;
use crate::plugins::Hub;
use crate::pos::{BlockPos, ChunkPos, SECTIONS};
use crate::section::Section;
use crate::world::{Env, World};
use std::sync::Arc;
use vs_data::{AIR, Dimension, State, data};
use vs_net::Reader;
use vs_net::nbt::{Compound, Nbt};

/// What a plugin wants to do about chunks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wants {
    /// Whether it makes the ground, or only comes afterwards.
    pub make: bool,
    /// Minecraft's own ground, below whatever the plugin makes of it.
    pub hills: bool,
    /// Minecraft's own trees, ores and buildings.
    pub decorate: bool,
    /// Whether it puts something into chunks once they have neighbours.
    pub populate: bool,
}

pub struct Ground {
    pub hub: Arc<Hub>,
    pub world: Dimension,
    pub wants: Wants,
}

#[derive(Default)]
struct Pack(Vec<u8>);

impl Pack {
    fn i32(&mut self, n: i32) -> &mut Self {
        self.0.extend(n.to_le_bytes());
        self
    }

    fn bytes(&mut self, d: &[u8]) -> &mut Self {
        self.i32(d.len() as i32).0.extend(d);
        self
    }

    fn names(&mut self, l: impl ExactSizeIterator<Item = String>) -> &mut Self {
        self.i32(l.len() as i32);
        for n in l {
            self.bytes(n.as_bytes());
        }
        self
    }

    /// Blocks from the bottom up, row by row, and biomes for every four blocks.
    fn chunk(&mut self, c: &Chunk) {
        let (low, high) = (c.dimension.min_y(), c.dimension.max_y());
        let mut names: Vec<State> = Vec::new();
        let mut cells = Vec::with_capacity((high - low) as usize * 512);
        let mut last = (AIR, u16::MAX);
        for y in low..high {
            for i in 0..256 {
                let s = c.get(i & 15, y, i >> 4);
                if s != last.0 || last.1 == u16::MAX {
                    let n = names.iter().position(|n| *n == s).unwrap_or_else(|| {
                        names.push(s);
                        names.len() - 1
                    });
                    last = (s, n as u16);
                }
                cells.extend(last.1.to_le_bytes());
            }
        }
        self.names(names.into_iter().map(crate::paper::state_name)).bytes(&cells);
        let mut biomes: Vec<u8> = Vec::new();
        let mut cells = Vec::new();
        for y in (low..high).step_by(4) {
            for i in 0..16usize {
                let s = &c.sections[((y - crate::pos::MIN_Y) >> 4) as usize];
                let b = s.biome((i & 3) * 4 + 2, (y & 15) as usize + 2, (i >> 2) * 4 + 2);
                let n = biomes.iter().position(|n| *n == b).unwrap_or_else(|| {
                    biomes.push(b);
                    biomes.len() - 1
                });
                cells.push(n as u8);
            }
        }
        self.names(biomes.into_iter().map(|b| data().biomes[b as usize].clone())).bytes(&cells);
    }
}

struct Unpack<'a>(&'a [u8]);

impl<'a> Unpack<'a> {
    fn i32(&mut self) -> Option<i32> {
        let (n, rest) = self.0.split_first_chunk::<4>()?;
        self.0 = rest;
        Some(i32::from_le_bytes(*n))
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.i32()? as usize;
        let (d, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(d)
    }

    fn names(&mut self) -> Option<Vec<String>> {
        (0..self.i32()?).map(|_| Some(String::from_utf8_lossy(self.bytes()?).into_owned())).collect()
    }

    fn states(&mut self) -> Option<Vec<State>> {
        Some(self.names()?.iter().map(|n| crate::paper::state_named(n.trim_start_matches("minecraft:")).unwrap_or(AIR)).collect())
    }

    fn chunk(&mut self, d: Dimension, pos: ChunkPos) -> Option<Box<Chunk>> {
        let (low, high) = (d.min_y(), d.max_y());
        let names = self.states()?;
        let cells = self.bytes()?;
        let biome = |n: &String| data().entry("worldgen/biome", n.trim_start_matches("minecraft:")).unwrap_or(0) as u8;
        let biomes: Vec<u8> = self.names()?.iter().map(biome).collect();
        let small = self.bytes()?;
        if cells.len() != (high - low) as usize * 512 || small.len() != (high - low) as usize * 4 {
            return None;
        }
        let mut c = Box::new(Chunk::empty_in(d, pos, 0));
        let mut states = Box::new([AIR; 4096]);
        for i in 0..SECTIONS {
            let y = crate::pos::MIN_Y + i as i32 * 16;
            if y < low || y >= high {
                continue;
            }
            let from = (y - low) as usize;
            for (s, n) in states.iter_mut().zip(cells[from * 512..(from + 16) * 512].chunks_exact(2)) {
                *s = *names.get(u16::from_le_bytes([n[0], n[1]]) as usize)?;
            }
            let at = |i: usize| {
                let (x, y, z) = (i & 15, i >> 8, i >> 4 & 15);
                biomes.get(small[((from + y) >> 2) * 16 + (z >> 2) * 4 + (x >> 2)] as usize).copied().unwrap_or(0)
            };
            c.sections[i] = Section::from_states(&states, crate::section::Biomes::new(at));
        }
        c.rebuild_heights();
        c.keep_bare();
        c.unsaved = true;
        Some(c)
    }
}

/// Whether plugins let a structure be made, from any thread.
pub fn may_build(hub: &crate::plugins::Hub, world: Dimension, name: &str, pos: ChunkPos, area: &crate::structure::Area) -> bool {
    let mut p = Pack(vec![2]);
    p.bytes(world.name().as_bytes()).i32(pos.x).i32(pos.z).bytes(name.as_bytes());
    for n in area.low.iter().chain(&area.high) {
        p.i32(*n);
    }
    hub.make(&p.0).map_or(true, |d| d.first() != Some(&0))
}

impl Ground {
    fn ask(&self, kind: u8, pos: ChunkPos, more: impl FnOnce(&mut Pack)) -> Result<Vec<u8>, String> {
        let mut p = Pack(vec![kind]);
        p.bytes(self.world.name().as_bytes()).i32(pos.x).i32(pos.z);
        more(&mut p);
        self.hub.make(&p.0)
    }

    /// The ground of a chunk. Without an answer it stays empty and is not written down, so that it can be made again.
    pub fn make(&self, pos: ChunkPos, hills: Option<Box<Chunk>>) -> Box<Chunk> {
        let hills = match hills {
            Some(mut h) if !self.wants.make => {
                h.stage = if self.wants.decorate || self.wants.populate { Stage::Terrain } else { Stage::Full };
                return h;
            }
            h => h,
        };
        let marks = hills.as_ref().map(|h| h.marks.clone()).unwrap_or_default();
        let r = self.ask(0, pos, |p| {
            p.0.push(hills.is_some() as u8);
            if let Some(h) = &hills {
                p.chunk(h);
            }
        });
        let c = r.and_then(|d| Unpack(&d).chunk(self.world, pos).ok_or("it is not a chunk".into()));
        let mut c = c.unwrap_or_else(|e| {
            crate::warning!("no plugin could make the chunk {} {} of {}: {e}", pos.x, pos.z, self.world.name());
            let mut c = Box::new(Chunk::empty_in(self.world, pos, 0));
            c.unsaved = false;
            c
        });
        c.marks = marks;
        for y in self.world.min_y()..self.world.max_y() {
            // Blocks that hold something need what they hold.
            if c.sections[((y - crate::pos::MIN_Y) >> 4) as usize].may_contain(|s| s.has_block_entity()) {
                for i in 0..256 {
                    let (s, p) = (c.get(i & 15, y, i >> 4), BlockPos::new(pos.x * 16 + (i & 15) as i32, y, pos.z * 16 + (i >> 4) as i32));
                    if s.has_block_entity()
                        && let Some(d) = crate::blocks::new_block_entity(s)
                    {
                        c.entities.insert(Chunk::key(p), crate::block_entity::BlockEntity { state: s, ticker: crate::blocks::entity_ticks(&d) as _, data: d });
                    }
                }
            }
        }
        c.stage = if self.wants.decorate || self.wants.populate { Stage::Terrain } else { Stage::Full };
        c
    }

    /// Lets plugins put things into the middle one of nine chunks, and a little beyond.
    pub fn populate(&self, center: ChunkPos, seed: i64, chunks: Vec<Box<Chunk>>) -> Vec<Box<Chunk>> {
        let order: Vec<ChunkPos> = chunks.iter().map(|c| c.pos).collect();
        let r = self.ask(1, center, |p| chunks.iter().for_each(|c| p.chunk(c)));
        let mut w = World::new(Env { dimension: self.world, ..Env::new(seed) }, 0);
        w.chunks.extend(chunks.into_iter().map(|c| (c.pos, c)));
        w.making = Some(Box::new(Making::simple(center, seed)));
        match r {
            Ok(d) => _ = self.put(&mut w, &d),
            Err(e) => crate::warning!("no plugin could furnish the chunk {} {} of {}: {e}", center.x, center.z, self.world.name()),
        }
        let mut out: Vec<Box<Chunk>> = order.into_iter().map(|p| w.chunks.remove(&p).expect("put in above")).collect();
        out[4].stage = Stage::Decorated;
        out[4].unsaved = true;
        out
    }

    fn put(&self, w: &mut World, d: &[u8]) -> Option<()> {
        let mut r = Unpack(d);
        let names = r.states()?;
        let read = |d: &[u8]| match Nbt::read_file(&mut Reader::new(d)) {
            Ok(Nbt::Compound(c)) => c,
            _ => Compound::new(),
        };
        for _ in 0..r.i32()? {
            let (p, n) = (BlockPos::new(r.i32()?, r.i32()?, r.i32()?), r.i32()?);
            let s = *names.get(n as usize)?;
            w.make(p, s, 0);
        }
        for _ in 0..r.i32()? {
            let (p, c) = (BlockPos::new(r.i32()?, r.i32()?, r.i32()?), read(r.bytes()?));
            let s = w.get(p);
            if s.has_block_entity() && w.makes(p) {
                w.set_block_entity(p, s, crate::save::chunk::load_block_entity(s, &c));
            }
        }
        for _ in 0..r.i32()? {
            let mut c = read(r.bytes()?);
            c.set(crate::entity::born::ASKED, true);
            let n = |k: &str, i: usize| c.list(k).get(i).and_then(Nbt::as_float);
            if let (Some(x), Some(y), Some(z)) = (n("Pos", 0), n("Pos", 1), n("Pos", 2)) {
                let yaw = n("Rotation", 0).unwrap_or(0.0) as f32;
                w.born(c, [x, y, z], yaw);
            }
        }
        Some(())
    }
}
