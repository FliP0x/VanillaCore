//! 16x16x16 blocks with a palette.
//!
//! Indices are 4, 8 or 16 bits wide. Vanilla also uses 5, 6 and 7, which saves a little memory but
//! needs a division per access. The widths used here divide 64 evenly, and the words have the bit order
//! of the network, so sending a section is a byte swap.

use vs_data::{AIR, State};
use vs_net::Writer;

#[derive(Clone, Debug)]
enum Blocks {
    Single(State),
    Nibbles(Vec<u16>, Box<[u64; 256]>),
    Bytes(Vec<u16>, Box<[u64; 512]>),
    Direct(Box<[u64; 1024]>),
}

/// One biome for each block, as numbers in a palette. They take 1, 2, 4 or 8 bits.
#[derive(Clone, Debug)]
pub enum Biomes {
    Single(u8),
    Mixed(Vec<u8>, Box<[u64]>),
}

impl Biomes {
    pub fn new(at: impl Fn(usize) -> u8) -> Self {
        let mut palette = vec![at(0)];
        let mut last = 0;
        let mut codes = [0u8; 4096];
        for (i, c) in codes.iter_mut().enumerate() {
            let b = at(i);
            if palette[last] != b {
                last = palette.iter().position(|p| *p == b).unwrap_or_else(|| {
                    palette.push(b);
                    palette.len() - 1
                });
            }
            *c = last as u8;
        }
        let bits = match palette.len() {
            1 => return Self::Single(palette[0]),
            2 => 1,
            3..=4 => 2,
            5..=16 => 4,
            _ => 8,
        };
        let words = codes.chunks_exact(64 / bits).map(|c| c.iter().rev().fold(0, |a, v| a << bits | *v as u64));
        Self::Mixed(palette, words.collect())
    }

    /// The biomes that are in here.
    pub fn all(&self) -> &[u8] {
        match self {
            Self::Single(b) => std::slice::from_ref(b),
            Self::Mixed(p, _) => p,
        }
    }

    #[inline]
    pub fn at(&self, i: usize) -> u8 {
        match self {
            Self::Single(b) => *b,
            Self::Mixed(p, d) => {
                // 64 words for each bit.
                let bits = d.len() / 64;
                let per = 64 / bits;
                p[(d[i / per] >> (i % per * bits)) as usize & ((1 << bits) - 1)]
            }
        }
    }
}

impl From<&vs_gen::terrain::Fine> for Biomes {
    fn from(f: &vs_gen::terrain::Fine) -> Self {
        match f {
            vs_gen::terrain::Fine::One(b) => Self::Single(*b),
            vs_gen::terrain::Fine::Many(all) => Self::new(|i| all[i]),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Section {
    blocks: Blocks,
    pub biomes: Biomes,
    non_air: u16,
    fluids: u16,
    ticking: u16,
}

fn boxed<const N: usize>() -> Box<[u64; N]> {
    vec![0u64; N].into_boxed_slice().try_into().expect("length matches")
}

/// Position within a section: y, then z, then x.
#[inline]
pub const fn index(x: usize, y: usize, z: usize) -> usize {
    y << 8 | z << 4 | x
}

impl Section {
    pub fn filled(state: State, biome: u8) -> Self {
        let mut s = Self { blocks: Blocks::Single(state), biomes: Biomes::Single(biome), non_air: 0, fluids: 0, ticking: 0 };
        s.recount();
        s
    }

    /// Builds the section from all 4096 states.
    pub fn from_states(states: &[State; 4096], biomes: Biomes) -> Self {
        let mut s = Self::filled(AIR, 0);
        s.biomes = biomes;
        let mut palette: Vec<u16> = Vec::with_capacity(16);
        let mut last = u32::MAX;
        for st in states {
            if st.0 as u32 != last {
                last = st.0 as u32;
                if !palette.contains(&st.0) {
                    palette.push(st.0);
                    if palette.len() > 256 {
                        break;
                    }
                }
            }
        }
        let mut at = 0;
        let mut code = |st: State| {
            if palette[at] != st.0 {
                at = palette.iter().position(|p| *p == st.0).expect("collected above");
            }
            at as u64
        };
        s.blocks = match palette.len() {
            1 => Blocks::Single(states[0]),
            2..=16 => {
                let mut d = boxed::<256>();
                states.iter().enumerate().for_each(|(i, st)| d[i >> 4] |= code(*st) << ((i & 15) * 4));
                Blocks::Nibbles(palette, d)
            }
            17..=256 => {
                let mut d = boxed::<512>();
                states.iter().enumerate().for_each(|(i, st)| d[i >> 3] |= code(*st) << ((i & 7) * 8));
                Blocks::Bytes(palette, d)
            }
            _ => {
                let mut d = boxed::<1024>();
                states.iter().enumerate().for_each(|(i, st)| d[i >> 2] |= (st.0 as u64) << ((i & 3) * 16));
                Blocks::Direct(d)
            }
        };
        s.recount();
        s
    }

    #[inline]
    pub fn get(&self, i: usize) -> State {
        debug_assert!(i < 4096);
        State(match &self.blocks {
            Blocks::Single(s) => s.0,
            Blocks::Nibbles(p, d) => p[(d[i >> 4 & 255] >> ((i & 15) * 4) & 15) as usize],
            Blocks::Bytes(p, d) => p[(d[i >> 3 & 511] >> ((i & 7) * 8) & 255) as usize],
            Blocks::Direct(d) => (d[i >> 2 & 1023] >> ((i & 3) * 16)) as u16,
        })
    }

    /// Whether a block may be in here. False is certain; true may be a leftover of one that is gone.
    pub fn may_hold(&self, is: impl Fn(State) -> bool) -> bool {
        match &self.blocks {
            Blocks::Single(s) => is(*s),
            Blocks::Nibbles(p, _) | Blocks::Bytes(p, _) => p.iter().any(|s| is(State(*s))),
            Blocks::Direct(_) => true,
        }
    }

    /// Replaces one block and returns the previous one.
    pub fn set(&mut self, i: usize, state: State) -> State {
        let old = self.get(i);
        if old == state {
            return old;
        }
        self.count(old, u16::wrapping_sub);
        self.count(state, u16::wrapping_add);
        self.put(i, state);
        old
    }

    fn put(&mut self, i: usize, state: State) {
        let code = |p: &mut Vec<u16>, max: usize| -> Option<u64> {
            if let Some(at) = p.iter().position(|v| *v == state.0) {
                return Some(at as u64);
            }
            (p.len() < max).then(|| {
                p.push(state.0);
                p.len() as u64 - 1
            })
        };
        match &mut self.blocks {
            Blocks::Single(s) => {
                self.blocks = Blocks::Nibbles(vec![s.0], boxed());
                self.put(i, state);
            }
            Blocks::Nibbles(p, d) => match code(p, 16) {
                Some(c) => d[i >> 4] = d[i >> 4] & !(15 << ((i & 15) * 4)) | c << ((i & 15) * 4),
                None => self.repack(i, state),
            },
            Blocks::Bytes(p, d) => match code(p, 256) {
                Some(c) => d[i >> 3] = d[i >> 3] & !(255 << ((i & 7) * 8)) | c << ((i & 7) * 8),
                None => self.repack(i, state),
            },
            Blocks::Direct(d) => {
                d[i >> 2] = d[i >> 2] & !(0xFFFF << ((i & 3) * 16)) | (state.0 as u64) << ((i & 3) * 16);
            }
        }
    }

    /// The palette is full. Rebuilding drops entries no longer in use and picks the right width.
    #[cold]
    fn repack(&mut self, i: usize, state: State) {
        let mut all = self.states();
        all[i] = state;
        let biomes = std::mem::replace(&mut self.biomes, Biomes::Single(0));
        *self = Self::from_states(&all, biomes);
    }

    pub fn states(&self) -> Box<[State; 4096]> {
        let v: Vec<State> = (0..4096).map(|i| self.get(i)).collect();
        v.into_boxed_slice().try_into().expect("length matches")
    }

    #[inline]
    fn count(&mut self, s: State, op: fn(u16, u16) -> u16) {
        self.non_air = op(self.non_air, !s.is_air() as u16);
        self.fluids = op(self.fluids, s.has_fluid() as u16);
        self.ticking = op(self.ticking, s.random_ticks() as u16);
    }

    fn recount(&mut self) {
        (self.non_air, self.fluids, self.ticking) = (0, 0, 0);
        if let Blocks::Single(s) = self.blocks {
            self.non_air = 4096 * !s.is_air() as u16;
            self.fluids = 4096 * s.has_fluid() as u16;
            self.ticking = 4096 * s.random_ticks() as u16;
            return;
        }
        for i in 0..4096 {
            self.count(self.get(i), u16::wrapping_add);
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.non_air == 0
    }

    /// Whether random ticks can do anything here. Lava and other ticking fluids count as ticking blocks.
    #[inline]
    pub fn has_random_ticks(&self) -> bool {
        self.ticking != 0
    }

    /// Whether any state in the palette satisfies `f`. A quick way to rule a section out.
    pub fn may_contain(&self, mut f: impl FnMut(State) -> bool) -> bool {
        match &self.blocks {
            Blocks::Single(s) => f(*s),
            Blocks::Nibbles(p, _) | Blocks::Bytes(p, _) => p.iter().any(|s| f(State(*s))),
            Blocks::Direct(_) => true,
        }
    }

    /// Biome at block coordinates within the section.
    #[inline]
    pub fn biome(&self, x: usize, y: usize, z: usize) -> u8 {
        self.biomes.at(index(x, y, z))
    }

    /// Network form, as in `LevelChunkSection.write`.
    pub fn write(&self, w: &mut Writer) {
        w.i16(self.non_air as i16).i16(self.fluids as i16);
        let words = |w: &mut Writer, d: &[u64]| {
            let at = w.0.len();
            w.0.resize(at + d.len() * 8, 0);
            for (to, from) in w.0[at..].chunks_exact_mut(8).zip(d) {
                to.copy_from_slice(&from.to_be_bytes());
            }
        };
        let palette = |w: &mut Writer, p: &[u16]| {
            w.varint(p.len() as i32);
            p.iter().for_each(|s| _ = w.varint(*s as i32));
        };
        match &self.blocks {
            Blocks::Single(s) => _ = w.u8(0).varint(s.0 as i32),
            Blocks::Nibbles(p, d) => {
                w.u8(4);
                palette(w, p);
                words(w, &d[..]);
            }
            Blocks::Bytes(p, d) => {
                w.u8(8);
                palette(w, p);
                words(w, &d[..]);
            }
            Blocks::Direct(d) => {
                w.u8(16);
                words(w, &d[..]);
            }
        }
        match &self.biomes {
            Biomes::Single(b) => _ = w.u8(0).varint(*b as i32),
            Biomes::Mixed(p, d) => {
                w.u8((d.len() / 64) as u8).varint(p.len() as i32);
                p.iter().for_each(|b| _ = w.varint(*b as i32));
                words(w, d);
            }
        }
    }
}

impl Section {
    #[inline]
    pub fn has_fluid(&self) -> bool {
        self.fluids != 0
    }
}
