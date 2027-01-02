//! Where chunks grow up: from the disk or bare ground, over decoration, to chunks that can join the world.
//!
//! A chunk joins the world once it and its eight neighbours are decorated, since each of them may still place
//! something in it. Decorating takes nine chunks out of the shared state at once, so two workers never touch the
//! same chunk. Whoever finishes a job looks for the next ones; the game only says what it wants.

use crate::chunk::{Chunk, Stage};
use crate::light::{LightQueues, light_alone};
use crate::making::Maker;
use crate::pos::{ChunkPos, SECTIONS};
use crate::save::chunk::{self, Cells};
use crate::save::store::{Kind, Store};
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use vs_data::Dimension;
use vs_net::nbt::{Compound, Nbt};
use vs_sched::pool::{Pool, Priority};

/// A finished chunk with its entities.
pub struct Loaded {
    pub chunk: Box<Chunk>,
    pub entities: Vec<Nbt>,
    /// Whether nobody has seen it before.
    pub new: bool,
}

enum Place {
    /// Some worker has it.
    Busy,
    Here(Box<Chunk>),
}

#[derive(Default)]
struct State {
    wanted: Vec<ChunkPos>,
    places: FxHashMap<ChunkPos, Place>,
    /// Chunks that are finished, in the world or on the disk.
    full: FxHashSet<ChunkPos>,
    /// On the way to the game.
    given: FxHashSet<ChunkPos>,
    running: usize,
    closed: bool,
}

struct Shared {
    dimension: Dimension,
    /// `None` in flat worlds.
    maker: Option<Arc<Maker>>,
    /// Makes the ground instead.
    ground: Option<Lay>,
    /// Lets plugins put something into nine decorated chunks.
    more: Option<More>,
    store: Option<Arc<Store>>,
    pool: Arc<Pool>,
    state: Mutex<State>,
    idle: Condvar,
    ready: mpsc::Sender<Loaded>,
    most: usize,
    /// Shapes the borders between biomes.
    zoom: i64,
    /// Biomes of chunks from older versions, for their neighbours.
    cells: Mutex<FxHashMap<ChunkPos, Arc<Cells>>>,
}

pub type More = Box<dyn Fn(ChunkPos, Vec<Box<Chunk>>) -> Vec<Box<Chunk>> + Send + Sync>;

/// Makes the ground of a chunk.
pub type Lay = Box<dyn Fn(ChunkPos) -> Box<Chunk> + Send + Sync>;

pub struct Nursery {
    shared: Arc<Shared>,
    ready: mpsc::Receiver<Loaded>,
}

enum Task {
    Fetch(ChunkPos),
    Decorate(ChunkPos, Vec<Option<Box<Chunk>>>),
    Finish(Box<Chunk>),
    Save(ChunkPos, Box<Chunk>, bool),
}

fn around(c: ChunkPos) -> [ChunkPos; 9] {
    std::array::from_fn(|i| ChunkPos::new(c.x + i as i32 % 3 - 1, c.z + i as i32 / 3 - 1))
}

impl Nursery {
    pub fn new(dimension: Dimension, maker: Option<Arc<Maker>>, store: Option<Arc<Store>>, pool: Arc<Pool>, workers: usize, zoom: i64) -> Self {
        let (to, ready) = mpsc::channel();
        let shared = Shared { dimension, maker, ground: None, more: None, store, pool, state: Mutex::default(), idle: Condvar::new(), ready: to, most: workers * 3, zoom, cells: Mutex::default() };
        Self { shared: Arc::new(shared), ready }
    }

    /// Has the ground made in another way. Only before anything is asked for.
    pub fn lay(&mut self, f: Lay, more: Option<More>) {
        let s = Arc::get_mut(&mut self.shared).expect("nobody works yet");
        s.ground = Some(f);
        s.more = more;
    }

    /// Says which chunks the game needs, the most urgent ones first. Chunks nobody asks for any more are left out.
    pub fn want(&self, list: Vec<ChunkPos>) {
        let mut s = self.shared.lock();
        s.wanted = list;
        let State { wanted, given, .. } = &mut *s;
        wanted.retain(|c| !given.contains(c));
        self.shared.advance(&mut s);
    }

    /// Asks for a chunk before all others.
    pub fn hurry(&self, c: ChunkPos) {
        let mut s = self.shared.lock();
        s.wanted.retain(|w| *w != c);
        if !s.given.contains(&c) {
            s.wanted.insert(0, c);
        }
        self.shared.advance(&mut s);
    }

    /// Takes the finished chunks. If told so, waits until there is one.
    pub fn take(&self, wait: bool) -> Vec<Loaded> {
        let mut out: Vec<Loaded> = Vec::new();
        if wait {
            out.extend(self.ready.recv().ok());
        }
        out.extend(self.ready.try_iter());
        if !out.is_empty() {
            let mut s = self.shared.lock();
            out.iter().for_each(|l| _ = s.given.remove(&l.chunk.pos));
        }
        out
    }

    /// Lets go of unfinished chunks that are of no use for now.
    pub fn tidy(&self, near: impl Fn(ChunkPos) -> bool) {
        if self.shared.store.is_none() {
            return;
        }
        let mut s = self.shared.lock();
        let far: Vec<ChunkPos> = s.places.iter().filter(|(p, c)| matches!(c, Place::Here(_)) && !near(**p)).map(|(p, _)| *p).collect();
        for p in far {
            let Some(Place::Here(c)) = s.places.remove(&p) else { continue };
            // Bare ground is made faster than it is read.
            if c.unsaved {
                s.places.insert(p, Place::Busy);
                self.shared.start(&mut s, Task::Save(p, c, false));
            }
        }
    }

    /// Writes down what has changed.
    pub fn save(&self) {
        if self.shared.store.is_none() {
            return;
        }
        let mut s = self.shared.lock();
        let list: Vec<ChunkPos> = s.places.iter().filter(|(_, c)| matches!(c, Place::Here(c) if c.unsaved)).map(|(p, _)| *p).collect();
        for p in list {
            if let Some(Place::Here(c)) = s.places.insert(p, Place::Busy) {
                self.shared.start(&mut s, Task::Save(p, c, true));
            }
        }
    }

    /// Finishes running work and saves what is left.
    pub fn close(&self) {
        let wait = || {
            let mut s = self.shared.lock();
            s.wanted.clear();
            while s.running > 0 {
                s = self.shared.idle.wait(s).unwrap_or_else(|e| e.into_inner());
            }
        };
        wait();
        self.save();
        wait();
        self.shared.lock().closed = true;
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn start(self: &Arc<Self>, s: &mut State, t: Task) {
        s.running += 1;
        let me = self.clone();
        // The last steps first. Otherwise a chunk waits behind the beginnings of all others at every step, and whoever
        // moves fast is gone before anything is done.
        let priority = if matches!(t, Task::Decorate(..) | Task::Finish(_)) { Priority::Soon } else { Priority::Background };
        self.pool.submit(priority, move || me.work(t));
    }

    /// Starts as much as makes sense at the moment.
    fn advance(self: &Arc<Self>, s: &mut State) {
        // Looking through the list costs time, so it happens for several jobs at once.
        if s.running * 2 > self.most || s.closed {
            return;
        }
        let list = std::mem::take(&mut s.wanted);
        let mut later = Vec::with_capacity(list.len());
        for (i, c) in list.iter().enumerate() {
            if s.running >= self.most {
                later.extend_from_slice(&list[i..]);
                break;
            }
            if !self.push(s, *c) {
                later.push(*c);
            }
        }
        s.wanted = later;
    }

    /// Brings a chunk closer to being finished. Returns whether nothing more has to be started for it.
    fn push(self: &Arc<Self>, s: &mut State, c: ChunkPos) -> bool {
        let fetch = |s: &mut State, p: ChunkPos| {
            s.places.insert(p, Place::Busy);
            self.start(s, Task::Fetch(p));
        };
        match s.places.get(&c) {
            Some(Place::Busy) => return false,
            Some(Place::Here(_)) => {}
            // Finished ones only have to be read, which the fetching does by itself.
            None => {
                fetch(s, c);
                return false;
            }
        }
        let mut done = true;
        for q in around(c) {
            match s.places.get(&q) {
                _ if s.full.contains(&q) => continue,
                Some(Place::Here(x)) if x.stage >= Stage::Decorated => continue,
                Some(Place::Busy) => {
                    done = false;
                    continue;
                }
                _ => done = false,
            }
            let mut ready = true;
            for p in around(q) {
                match s.places.get(&p) {
                    _ if s.full.contains(&p) => {}
                    Some(Place::Here(_)) => {}
                    Some(Place::Busy) => ready = false,
                    None => {
                        ready = false;
                        fetch(s, p);
                    }
                }
            }
            if ready {
                let take = |p| match s.places.insert(p, Place::Busy) {
                    Some(Place::Here(c)) => Some(c),
                    _ => {
                        s.places.remove(&p);
                        None
                    }
                };
                let nine = around(q).map(take).into();
                self.start(s, Task::Decorate(q, nine));
            }
        }
        if done && let Some(Place::Here(x)) = s.places.remove(&c) {
            s.full.insert(c);
            s.given.insert(c);
            self.start(s, Task::Finish(x));
        }
        done
    }

    fn work(self: Arc<Self>, t: Task) {
        let mut back: Vec<Box<Chunk>> = Vec::new();
        let mut gone = None;
        let mut full = None;
        match t {
            Task::Fetch(pos) => {
                let c = self.fetch(pos);
                if c.stage == Stage::Full {
                    full = Some(c);
                } else {
                    back.push(c);
                }
            }
            Task::Decorate(pos, mut nine) => {
                // Next to a finished chunk everything has been decorated, unless the server crashed. Then
                // something else stands in for it.
                let strange: Vec<bool> = nine.iter().map(Option::is_none).collect();
                let whole = nine.iter_mut().zip(around(pos)).map(|(c, p)| c.take().unwrap_or_else(|| self.lay(p))).collect();
                back = self.decorate(pos, whole).into_iter().zip(strange).filter(|(_, s)| !s).map(|(c, _)| c).collect();
            }
            Task::Finish(mut c) => {
                c.stage = Stage::Full;
                c.unsaved = true;
                c.bare = None;
                c.find_points();
                let born = std::mem::take(&mut c.born);
                self.hand_over(c, born, true);
            }
            Task::Save(pos, mut c, keep) => {
                if let Some(store) = &self.store {
                    c.unsaved = false;
                    if let Err(e) = store.write(self.dimension, Kind::Blocks, pos, chunk::save(&c, 0)) {
                        crate::warning!("CANNOT SAVE unfinished chunk {} {}: {e}", pos.x, pos.z);
                        c.unsaved = true;
                    }
                }
                if keep || c.unsaved {
                    back.push(c);
                } else {
                    gone = Some(pos);
                }
            }
        }
        let mut s = self.lock();
        let mut read = None;
        if let Some(c) = full {
            s.places.remove(&c.pos);
            s.full.insert(c.pos);
            if let Some(i) = s.wanted.iter().position(|p| *p == c.pos) {
                s.wanted.remove(i);
                s.given.insert(c.pos);
                read = Some(c);
            }
        }
        if let Some(p) = gone {
            s.places.remove(&p);
        }
        for c in back {
            // Without a disk a finished chunk is gone once the world lets go of it.
            s.full.remove(&c.pos);
            s.places.insert(c.pos, Place::Here(c));
        }
        if let Some(c) = read {
            // Still counts as running until it has been handed over.
            drop(s);
            let entities = self.read(Kind::Entities, c.pos).map(|n| n.list("Entities").to_vec()).unwrap_or_default();
            self.hand_over(c, entities, false);
            s = self.lock();
        }
        s.running -= 1;
        self.advance(&mut s);
        if s.running == 0 {
            self.idle.notify_all();
        }
    }

    fn hand_over(&self, mut chunk: Box<Chunk>, entities: Vec<Nbt>, new: bool) {
        if let Some(s) = self.maker.as_ref().and_then(|m| m.structures.as_ref()) {
            chunk.near = s.around(chunk.pos);
        }
        light_alone(&mut chunk, &mut LightQueues::default());
        // The game may already be shutting down.
        _ = self.ready.send(Loaded { chunk, entities, new });
    }

    fn read(&self, kind: Kind, pos: ChunkPos) -> Option<Compound> {
        self.store.as_ref()?.read(self.dimension, kind, pos).unwrap_or_else(|e| {
            crate::warning!("cannot read chunk {} {} ({kind:?}): {e}", pos.x, pos.z);
            None
        })
    }

    /// The biomes of a chunk in the coarse form of older versions. Where there is no chunk yet, the ones it will have.
    fn cells(&self, pos: ChunkPos, known: Option<&Compound>) -> Arc<Cells> {
        let lock = || self.cells.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = lock().get(&pos) {
            return c.clone();
        }
        let saved = match known {
            Some(n) => chunk::cells(n),
            None => self.read(Kind::Blocks, pos).and_then(|n| chunk::cells(&n)),
        };
        let cells = Arc::new(saved.unwrap_or_else(|| match &self.maker {
            Some(m) => m.terrain.cells(pos.x, pos.z),
            None => vec![0; SECTIONS * 64],
        }));
        let mut all = lock();
        // Chunks are read next to each other, so older ones are of little use.
        if all.len() >= 4096 {
            all.clear();
        }
        all.insert(pos, cells.clone());
        cells
    }

    /// Reads a chunk, or makes its ground if there is none.
    fn fetch(&self, pos: ChunkPos) -> Box<Chunk> {
        if let Some(n) = self.read(Kind::Blocks, pos)
            && let Some(mut c) = chunk::load(&n, self.dimension, pos, 0)
        {
            if chunk::needs_refining(&n) {
                let nine: Vec<_> = around(pos).into_iter().map(|p| self.cells(p, (p == pos).then_some(&n))).collect();
                chunk::refine(&mut c, self.zoom, &nine);
                c.unsaved = true;
            }
            return Box::new(c);
        }
        self.lay(pos)
    }

    fn decorate(&self, pos: ChunkPos, mut nine: Vec<Box<Chunk>>) -> Vec<Box<Chunk>> {
        if let Some(m) = &self.maker {
            nine = m.decorate(pos, nine);
        }
        if let Some(f) = &self.more {
            nine = f(pos, nine);
        }
        nine[4].stage = Stage::Decorated;
        nine
    }

    fn lay(&self, pos: ChunkPos) -> Box<Chunk> {
        match (&self.ground, &self.maker) {
            (Some(f), _) => f(pos),
            (_, Some(m)) => m.ground(pos),
            _ => Box::new(Chunk::flat(pos, vs_data::data().biomes.iter().position(|b| b.ends_with(":plains") || b == "plains").unwrap_or(0) as u8)),
        }
    }
}
