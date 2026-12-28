//! A column of 16x16 blocks.

use crate::block_entity::BlockEntity;
use crate::light::{LIGHT_SECTIONS, Layer, Levels, NO_FLOOR};
use crate::pos::{BlockPos, ChunkPos, MAX_Y, MIN_Y, SECTIONS};
use crate::schedule::TickQueue;
use crate::section::{Section, index};
use vs_data::ids::{BlockTag, block, play_out};
use vs_data::{AIR, Dimension, State, data, default_state};
use vs_net::Writer;
use rustc_hash::FxHashMap;

/// Highest matching block plus one, per column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Height {
    WorldSurface,
    OceanFloor,
    MotionBlocking,
    MotionBlockingNoLeaves,
}

impl Height {
    pub const ALL: [Height; 4] =
        [Height::WorldSurface, Height::OceanFloor, Height::MotionBlocking, Height::MotionBlockingNoLeaves];

    #[inline]
    fn counts(self, s: State) -> bool {
        match self {
            Height::WorldSurface => !s.is_air(),
            Height::OceanFloor => s.tag(BlockTag::BlocksMotionInHeightmap),
            Height::MotionBlocking => s.has_fluid() || s.tag(BlockTag::BlocksMotionInHeightmap),
            Height::MotionBlockingNoLeaves => s.has_fluid() || s.tag(BlockTag::BlocksMotionInHeightmapNoLeaves),
        }
    }
}

#[derive(Debug)]
pub struct Chunk {
    pub pos: ChunkPos,
    /// Chunks of all worlds have the same sections, but in some worlds the lowest and highest stay empty.
    pub dimension: Dimension,
    pub sections: Vec<Section>,
    pub heights: [Box<[i16; 256]>; 4],
    /// Per column, the lowest block with full sky light.
    pub sky_floor: Box<[i16; 256]>,
    pub sky_light: Vec<Levels>,
    pub block_light: Vec<Levels>,
    /// Light sections changed since the last send, for sky and block light.
    pub light_changed: [u32; 2],
    /// Blocks changed since the last send, as section number and index in the section.
    pub changed: Vec<u32>,
    pub unsaved: bool,
    /// Goes up with every changed block.
    pub version: u32,
    /// Whether the file holds entities for this chunk.
    pub had_entities: bool,
    pub inhabited: i64,
    pub block_ticks: TickQueue,
    pub fluid_ticks: TickQueue,
    pub entities: FxHashMap<u32, BlockEntity>,
    pub points: Vec<crate::points::Point>,
    /// Whether blocks here are simulated.
    pub active: bool,
    /// Heights of the sea floor and the surface before anything was placed on them.
    pub bare: Option<Box<[[i16; 256]; 2]>>,
    /// Blocks that meet their neighbours, or start to flow, once the chunk is part of the world.
    pub marks: Vec<u32>,
    /// How far a chunk that is still being made has come.
    pub stage: Stage,
    /// Mobs and the like that come alive once the chunk is part of the world.
    pub born: Vec<vs_net::nbt::Nbt>,
    /// Structures that reach into the chunk.
    pub near: Vec<std::sync::Arc<crate::structure::Start>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// Bare ground.
    Terrain,
    /// Its own plants, ores and so on are there, but those of neighbours may still be missing.
    Decorated,
    Full,
}

impl Chunk {
    pub fn empty(pos: ChunkPos, biome: u8) -> Self {
        Self::empty_in(Dimension::Overworld, pos, biome)
    }

    pub fn empty_in(dimension: Dimension, pos: ChunkPos, biome: u8) -> Self {
        let sky = if dimension.has_sky() { 15 } else { 0 };
        Self {
            sections: vec![Section::filled(AIR, biome); SECTIONS],
            sky_light: vec![Levels::Uniform(sky); LIGHT_SECTIONS],
            block_light: vec![Levels::Uniform(0); LIGHT_SECTIONS],
            ..Self::bare(dimension, pos)
        }
    }

    fn bare(dimension: Dimension, pos: ChunkPos) -> Self {
        Self {
            pos,
            dimension,
            sections: Vec::new(),
            heights: std::array::from_fn(|_| Box::new([dimension.min_y() as i16; 256])),
            sky_floor: Box::new([NO_FLOOR; 256]),
            sky_light: Vec::new(),
            block_light: Vec::new(),
            light_changed: [0; 2],
            points: Vec::new(),
            changed: Vec::new(),
            unsaved: true,
            version: 0,
            had_entities: false,
            inhabited: 0,
            block_ticks: TickQueue::default(),
            fluid_ticks: TickQueue::default(),
            entities: FxHashMap::default(),
            active: true,
            bare: None,
            marks: Vec::new(),
            stage: Stage::Full,
            born: Vec::new(),
            near: Vec::new(),
        }
    }

    /// Number of a block inside its chunk: section and index in the section.
    /// A copy of all that is saved.
    pub fn snapshot(&self) -> Box<Chunk> {
        Box::new(Chunk {
            sections: self.sections.clone(),
            heights: self.heights.clone(),
            sky_light: Vec::new(),
            block_light: Vec::new(),
            inhabited: self.inhabited,
            block_ticks: self.block_ticks.clone(),
            fluid_ticks: self.fluid_ticks.clone(),
            entities: self.entities.clone(),
            marks: self.marks.clone(),
            stage: self.stage,
            ..Chunk::bare(self.dimension, self.pos)
        })
    }

    #[inline]
    pub fn key(p: BlockPos) -> u32 {
        let row = (p.y - MIN_Y) as usize;
        ((row >> 4) << 12 | index(p.x as usize & 15, row & 15, p.z as usize & 15)) as u32
    }

    /// The position belonging to a `key`.
    pub fn unkey(&self, key: u32) -> BlockPos {
        let k = key as i32;
        BlockPos::new(self.pos.x * 16 + (k & 15), MIN_Y + (k >> 12) * 16 + (k >> 8 & 15), self.pos.z * 16 + (k >> 4 & 15))
    }

    /// The sections that this world has, with their number by height.
    pub fn own_sections(&self) -> impl Iterator<Item = (i32, &Section)> {
        let own = self.dimension.min_y() >> 4..self.dimension.max_y() >> 4;
        self.sections.iter().enumerate().map(|(i, s)| (i as i32 + (MIN_Y >> 4), s)).filter(move |(y, _)| own.contains(y))
    }

    #[inline]
    pub fn section_at(&self, y: i32) -> &Section {
        &self.sections[(y - MIN_Y) as usize >> 4]
    }

    /// The block at local x and z. Outside the build height it is air.
    #[inline]
    pub fn get(&self, x: usize, y: i32, z: usize) -> State {
        let row = (y - MIN_Y) as usize;
        match self.sections.get(row >> 4) {
            Some(s) => s.get(index(x, row & 15, z)),
            // `void_air` in Vanilla, which behaves the same.
            None => AIR,
        }
    }

    /// Replaces a block and keeps the height maps correct. Light is the caller's concern.
    pub fn set(&mut self, x: usize, y: i32, z: usize, state: State) -> State {
        debug_assert!((self.dimension.min_y()..self.dimension.max_y()).contains(&y));
        let row = (y - MIN_Y) as usize;
        let i = index(x, row & 15, z);
        let old = self.sections[row >> 4].set(i, state);
        if old == state {
            return old;
        }
        self.unsaved = true;
        self.version = self.version.wrapping_add(1);
        let at = BlockPos::new(self.pos.x * 16 + x as i32, y, self.pos.z * 16 + z as i32);
        self.point_changed(at, old, state);
        let column = z << 4 | x;
        for h in Height::ALL {
            let top = self.heights[h as usize][column] as i32;
            if y + 1 < top {
                continue;
            }
            if h.counts(state) {
                if y >= top {
                    self.heights[h as usize][column] = (y + 1) as i16;
                }
            } else if y + 1 == top {
                self.heights[h as usize][column] = self.find_top(h, x, z, y) as i16;
            }
        }
        old
    }

    fn find_top(&self, h: Height, x: usize, z: usize, below: i32) -> i32 {
        let mut y = below;
        while y > MIN_Y {
            if y & 15 == 0 && self.section_at(y - 1).is_empty() {
                y -= 16;
                continue;
            }
            if h.counts(self.get(x, y - 1, z)) {
                return y;
            }
            y -= 1;
        }
        self.dimension.min_y()
    }

    /// Recomputes all height maps, after the blocks were filled in directly.
    pub fn rebuild_heights(&mut self) {
        for h in Height::ALL {
            for c in 0..256 {
                self.heights[h as usize][c] = self.find_top(h, c & 15, c >> 4, MAX_Y) as i16;
            }
        }
    }

    #[inline]
    pub fn height(&self, h: Height, x: usize, z: usize) -> i32 {
        self.heights[h as usize][z << 4 | x] as i32
    }

    #[inline]
    pub fn levels(&self, l: Layer) -> &[Levels] {
        match l {
            Layer::Sky => &self.sky_light,
            Layer::Block => &self.block_light,
        }
    }

    #[inline]
    pub fn levels_mut(&mut self, l: Layer) -> &mut [Levels] {
        match l {
            Layer::Sky => &mut self.sky_light,
            Layer::Block => &mut self.block_light,
        }
    }

    pub fn light(&self, l: Layer, x: usize, y: i32, z: usize) -> u8 {
        let row = y - crate::light::LIGHT_MIN_Y;
        match self.levels(l).get((row >> 4) as usize) {
            Some(s) => s.get(index(x, row as usize & 15, z)),
            None if l == Layer::Sky && row > 0 && self.dimension.has_sky() => 15,
            None => 0,
        }
    }

    /// The complete `level_chunk_with_light` packet with the sections of sky light in `sky`. `block_entities` appends
    /// its list, count first.
    pub fn packet(&self, sky: u32, block_entities: impl FnOnce(&mut Writer)) -> Writer {
        let mut w = Writer(Vec::with_capacity(32 * 1024));
        w.varint(play_out::LEVEL_CHUNK_WITH_LIGHT).i32(self.pos.x).i32(self.pos.z);
        w.varint(3);
        for (id, h) in [(1, Height::WorldSurface), (4, Height::MotionBlocking), (5, Height::MotionBlockingNoLeaves)] {
            w.varint(id).varint(37);
            for part in self.heights[h as usize].chunks(7) {
                let word = part.iter().rev().fold(0u64, |a, v| a << 9 | (*v as i32 - self.dimension.min_y()) as u64);
                w.i64(word as i64);
            }
        }
        let mut body = Writer(Vec::with_capacity(24 * 1024));
        let biomes = data().biomes.len();
        self.own_sections().for_each(|(_, s)| s.write(&mut body, biomes));
        w.varint(body.0.len() as i32).bytes(&body.0);
        block_entities(&mut w);
        self.write_light(&mut w, [sky, u32::MAX]);
        w
    }

    /// Light data of the sections in `masks`, for sky and block light.
    pub fn write_light(&self, w: &mut Writer, masks: [u32; 2]) {
        // Sections as other parts of the server count them, and how many of them lie below this world.
        let below = (self.dimension.min_y() - MIN_Y) / 16;
        let all = ((1u64 << ((self.dimension.max_y() - self.dimension.min_y()) / 16 + 2)) - 1) << below;
        let sky = if self.dimension.has_sky() { masks[0] } else { 0 };
        let layers = [(&self.sky_light, sky & all as u32), (&self.block_light, masks[1] & all as u32)];
        let select = |f: fn(&Levels) -> bool| {
            layers.map(|(l, m)| {
                let hits = l.iter().enumerate().filter(|(i, s)| m >> i & 1 != 0 && f(s));
                hits.fold(0u64, |a, (i, _)| a | 1 << i)
            })
        };
        let full = select(|s| *s != Levels::Uniform(0));
        let empty = select(|s| *s == Levels::Uniform(0));
        for bits in [full, empty].concat() {
            let bits = bits >> below;
            // `BitSet.toByteArray`: lowest byte first, without trailing zeros.
            let len = (u64::BITS - bits.leading_zeros()).div_ceil(8) as usize;
            w.varint(len as i32).bytes(&bits.to_le_bytes()[..len]);
        }
        for ((l, _), bits) in layers.iter().zip(full) {
            w.varint(bits.count_ones() as i32);
            for s in l.iter().enumerate().filter(|(i, _)| bits >> i & 1 != 0).map(|(_, s)| s) {
                w.varint(2048);
                match s {
                    Levels::Uniform(v) => w.0.resize(w.0.len() + 2048, v * 17),
                    Levels::Data(d) => _ = w.bytes(&d[..]),
                }
            }
        }
    }

    /// Vanilla's default flat world, for tests and as a fallback.
    pub fn flat(pos: ChunkPos, biome: u8) -> Self {
        let mut c = Self::empty(pos, biome);
        let mut states = Box::new([AIR; 4096]);
        let layers = [block::BEDROCK, block::DIRT, block::DIRT, block::GRASS_BLOCK];
        for (y, b) in layers.into_iter().enumerate() {
            states[y << 8..(y + 1) << 8].fill(default_state(b));
        }
        let biomes = c.sections[0].biomes.clone();
        c.sections[0] = Section::from_states(&states, biomes);
        c.rebuild_heights();
        c
    }
}
