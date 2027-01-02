//! Runs plugins, whatever they do, without the world noticing more than what they may.
//!
//! An instance is kept for each core that calls a plugin at the same time. After each call, the part of its memory
//! that can change is put back as it was. That takes a tenth of a microsecond; a fresh instance would take fifty.

pub use voxspire_plugin as kit;
pub mod check;
pub mod jar;
mod java;
pub mod relay;

/// Where our Java part and Paper's classes are, once they are there.
static JAVA: std::sync::OnceLock<(std::path::PathBuf, std::path::PathBuf)> = std::sync::OnceLock::new();

/// Says where the two folders are that plugins made for Paper need.
pub fn set_java(light: std::path::PathBuf, deep: std::path::PathBuf) {
    _ = JAVA.set((light, deep));
}

/// The first of them, or what somebody says who tries things out.
pub fn java() -> Option<std::path::PathBuf> {
    std::env::var_os("VOXSPIRE_LIGHT").map(Into::into).or_else(|| JAVA.get().map(|j| j.0.clone()))
}

fn deep() -> Option<std::path::PathBuf> {
    match std::env::var_os("VOXSPIRE_LIGHT") {
        Some(_) => std::env::var_os("VOXSPIRE_DEEP").map(Into::into),
        None => JAVA.get().map(|j| j.1.clone()),
    }
}

use kit::wire::Wire;
use kit::{About, Answer, Ask, Call, On, Usage};
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};
use wasmtime::{Caller, Config, InstancePre, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TypedFunc};

/// Time is looked at this often.
const BEAT: Duration = Duration::from_millis(10);
/// After so many of them a call has taken too long.
const PATIENCE: u64 = 10;
const MOST_MEMORY: usize = 64 << 20;
/// One command, or one kind of event, that breaks this often without ever working in between is switched off.
const CHANCES: u32 = 5;
/// What plugins made for Paper always hear of: that the server starts, stops, who comes and goes, and their timers.
const START: u128 = 1 << On::Started as u8 | 1 << On::Stopping as u8 | 1 << On::Joined as u8 | 1 << On::Left as u8 | 1 << On::Timer as u8;

/// Why a question has no answer.
pub enum Stop {
    /// It needs the world in one piece.
    Later,
    Wrong(String),
}

/// What plugins talk to.
pub trait Host {
    /// The packed answer.
    fn ask(&mut self, a: Ask) -> Result<Vec<u8>, Stop>;
    /// Whether nothing else happens anywhere at the same time.
    fn alone(&self) -> bool;
}

#[derive(Debug, PartialEq)]
pub enum Fail {
    Later,
    Broken(String),
}

struct State {
    /// Only set during a call.
    host: Option<*mut (dyn Host + 'static)>,
    answer: Vec<u8>,
    why: Option<Fail>,
    limits: StoreLimits,
}

struct Kept {
    store: Store<State>,
    memory: Memory,
    room: TypedFunc<u32, u32>,
    call: TypedFunc<(u32, u32), u64>,
    /// Where the part begins that can change, and how it was.
    from: usize,
    clean: Box<[u8]>,
}

// SAFETY: the pointer in it is only there during a call, which stays on one thread.
unsafe impl Send for Kept {}

/// What a plugin runs in.
enum Home {
    Wasm { engine: wasmtime::Engine, pre: InstancePre<State>, idle: Mutex<Vec<Kept>> },
    Java(java::Java),
}

pub struct Plugin {
    pub about: About,
    home: Home,
    /// Commands that it has told of since it started, and what it listens to, a bit for each event.
    learned: RwLock<Arc<Vec<Usage>>>,
    /// One bit for each event.
    ears: [AtomicU64; 2],
    /// How often in a row, for each kind of event and then each command.
    broke: Vec<AtomicU32>,
    calls: AtomicU64,
    nanos: AtomicU64,
}

pub struct Engine {
    engine: wasmtime::Engine,
    linker: Linker<State>,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn slice(data: &[u8], at: u32, len: u32) -> Option<&[u8]> {
    data.get(at as usize..(at as usize).checked_add(len as usize)?)
}

type Res<T> = Result<T, wasmtime::Error>;

fn stop(c: &mut Caller<State>, f: Fail) -> wasmtime::Error {
    c.data_mut().why = Some(f);
    wasmtime::Error::msg("stopped")
}

fn wrong(c: &mut Caller<State>, why: &str) -> wasmtime::Error {
    stop(c, Fail::Broken(why.into()))
}

fn ask(mut c: Caller<State>, at: u32, len: u32) -> Res<u32> {
    let m = c.get_export("memory").and_then(|m| m.into_memory());
    let q = m.and_then(|m| Ask::unpacked(slice(m.data(&c), at, len)?));
    let Some(q) = q else { return Err(wrong(&mut c, "it asked something the server does not understand")) };
    let Some(h) = c.data().host else { return Err(wrong(&mut c, "it asked before it was called")) };
    // SAFETY: `Plugin::call` keeps what it points to for as long as the plugin runs, and nobody else uses it.
    match unsafe { (*h).ask(q) } {
        Ok(a) => {
            let n = a.len() as u32;
            c.data_mut().answer = a;
            Ok(n)
        }
        Err(Stop::Later) => Err(stop(&mut c, Fail::Later)),
        Err(Stop::Wrong(t)) => Err(wrong(&mut c, &t)),
    }
}

fn answer(mut c: Caller<State>, to: u32) -> Res<()> {
    let a = std::mem::take(&mut c.data_mut().answer);
    let m = c.get_export("memory").and_then(|m| m.into_memory());
    match m.map(|m| m.write(&mut c, to as usize, &a)) {
        Some(Ok(())) => Ok(()),
        _ => Err(wrong(&mut c, "it has no room for an answer")),
    }
}

fn broke(mut c: Caller<State>, at: u32, len: u32) -> Res<()> {
    let m = c.get_export("memory").and_then(|m| m.into_memory());
    let t = m.and_then(|m| slice(m.data(&c), at, len.min(500))).map(|t| String::from_utf8_lossy(t).into_owned());
    Err(wrong(&mut c, &t.unwrap_or_default()))
}

impl Engine {
    pub fn new() -> Result<Self, String> {
        let mut c = Config::new();
        // Without signals nothing can get mixed up with what watches over the server itself.
        c.epoch_interruption(true).signals_based_traps(false).max_wasm_stack(256 << 10);
        let engine = wasmtime::Engine::new(&c).map_err(|e| e.to_string())?;
        let mut linker = Linker::new(&engine);
        linker.func_wrap("voxspire", "ask", ask).and_then(|l| l.func_wrap("voxspire", "answer", answer)).and_then(|l| l.func_wrap("voxspire", "broke", broke)).map_err(|e| e.to_string())?;
        let weak = engine.weak();
        let beat = move || {
            while let Some(e) = weak.upgrade() {
                e.increment_epoch();
                drop(e);
                std::thread::sleep(BEAT);
            }
        };
        std::thread::Builder::new().name("plugin clock".into()).spawn(beat).map_err(|e| e.to_string())?;
        Ok(Self { engine, linker })
    }

    pub fn open(&self, file: &Path) -> Result<Plugin, String> {
        self.load(&std::fs::read(file).map_err(|e| e.to_string())?)
    }

    pub fn load(&self, data: &[u8]) -> Result<Plugin, String> {
        let text = |e: wasmtime::Error| format!("{e:#}");
        let module = Module::new(&self.engine, data).map_err(|e| format!("this is no plugin ({e})"))?;
        if module.get_export("voxspire_version").is_none() {
            return Err("this is no plugin for Voxspire".into());
        }
        let pre = self.linker.instantiate_pre(&module).map_err(text)?;
        let mut k = fresh(&self.engine, &pre)?;
        let i = pre.instantiate(&mut k.store).map_err(text)?;
        let version = i.get_typed_func::<(), i32>(&mut k.store, "voxspire_version").and_then(|f| f.call(&mut k.store, ())).map_err(text)?;
        if version != kit::VERSION {
            return Err(format!("it was made for version {version} of the plugin interface, this server has {}", kit::VERSION));
        }
        let at = i.get_typed_func::<(), u64>(&mut k.store, "voxspire_about").and_then(|f| f.call(&mut k.store, ())).map_err(text)?;
        let m = i.get_memory(&mut k.store, "memory").ok_or("it has no memory")?;
        let about = slice(m.data(&k.store), (at >> 32) as u32, at as u32).and_then(About::unpacked).ok_or("it does not say what it is")?;
        Ok(Plugin::new(about, Home::Wasm { engine: self.engine.clone(), pre, idle: Mutex::default() }))
    }
}

fn fresh(engine: &wasmtime::Engine, pre: &InstancePre<State>) -> Result<Kept, String> {
    let text = |e: wasmtime::Error| format!("{e:#}");
    let limits = StoreLimitsBuilder::new().memory_size(MOST_MEMORY).table_elements(100_000).build();
    let mut store = Store::new(engine, State { host: None, answer: Vec::new(), why: None, limits });
    store.limiter(|s| &mut s.limits);
    store.set_epoch_deadline(PATIENCE);
    let i = pre.instantiate(&mut store).map_err(text)?;
    let memory = i.get_memory(&mut store, "memory").ok_or("it has no memory")?;
    let mut number = |n: &str| i.get_global(&mut store, n).and_then(|g| g.get(&mut store).i32()).map(|n| n as u32 as usize).ok_or(format!("it was not built with the plugin kit ({n} is missing)"));
    // The stack comes first. What is below its top is never read before it is written.
    let (from, to) = (number("__stack_pointer")?, number("__heap_base")?);
    let clean = memory.data(&store).get(from..to).ok_or("its memory is arranged in another way")?.into();
    let room = i.get_typed_func(&mut store, "voxspire_room").map_err(text)?;
    let call = i.get_typed_func(&mut store, "voxspire_call").map_err(text)?;
    Ok(Kept { store, memory, room, call, from, clean })
}

impl Kept {
    fn run(&mut self, q: &[u8]) -> Res<Option<Result<Answer, String>>> {
        self.store.set_epoch_deadline(PATIENCE);
        let at = self.room.call(&mut self.store, q.len() as u32)?;
        self.memory.write(&mut self.store, at as usize, q)?;
        let r = self.call.call(&mut self.store, (at, q.len() as u32))?;
        Ok(slice(self.memory.data(&self.store), (r >> 32) as u32, r as u32).and_then(Wire::unpacked))
    }
}

impl Plugin {
    fn new(about: About, home: Home) -> Self {
        let broke = (0..On::ALL.len() + about.commands.len()).map(|_| AtomicU32::new(0)).collect();
        let ears = if matches!(home, Home::Java(_)) { START } else { u128::MAX };
        let learned = RwLock::new(Arc::new(about.commands.clone()));
        Self { about, home, learned, ears: [AtomicU64::new(ears as u64), AtomicU64::new((ears >> 64) as u64)], broke, calls: AtomicU64::new(0), nanos: AtomicU64::new(0) }
    }

    pub fn commands(&self) -> Arc<Vec<Usage>> {
        self.learned.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn learn(&self, all: Vec<Usage>) {
        *self.learned.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(all);
    }

    pub fn hears(&self, on: On) -> bool {
        self.ears[on as usize >> 6].load(Relaxed) >> (on as u8 & 63) & 1 != 0
    }

    pub fn hear(&self, on: &[u8]) {
        let all = on.iter().filter(|o| (**o as usize) < On::ALL.len()).fold(START, |a, o| a | 1 << o);
        self.ears[0].store(all as u64, Relaxed);
        self.ears[1].store((all >> 64) as u64, Relaxed);
    }

    /// Starts one Java for all plugins made for Paper in a folder. Together they are one plugin here.
    pub fn java(light: &Path, plugins: &Path, tables: Vec<u8>) -> Result<Self, String> {
        let (about, j) = java::start(light, plugins, &tables)?;
        Ok(Self::new(about, Home::Java(j)))
    }

    /// Whether it keeps something in mind that is not taken back when a call fails, so that no call may be repeated.
    pub fn remembers(&self) -> bool {
        matches!(self.home, Home::Java(_))
    }

    /// Whether it wants to be called although nothing has happened.
    pub fn waits(&self) -> bool {
        matches!(&self.home, Home::Java(j) if j.wakes())
    }

    /// Has Java make the ground of a chunk. Other threads may ask at the same time.
    pub fn make(&self, what: &[u8]) -> Result<Vec<u8>, String> {
        match &self.home {
            Home::Java(j) => j.make(what),
            _ => Err("this plugin makes no ground".into()),
        }
    }

    /// Which of its parts this belongs to. Each can be off by itself.
    fn part(&self, what: &Call) -> usize {
        match what {
            Call::Event(e) => e.on as usize,
            // It has no more than one part for all its commands, as it takes care of what breaks.
            Call::Command(_) if self.remembers() => usize::MAX,
            Call::Command(c) => On::ALL.len() + self.about.commands.iter().position(|u| u.name() == c.name).unwrap_or_default(),
        }
    }

    /// Whether this part broke too often.
    pub fn off(&self, what: &Call) -> bool {
        self.broke.get(self.part(what)).is_some_and(|b| b.load(Relaxed) >= CHANCES)
    }

    /// All parts that are off.
    pub fn parts_off(&self) -> Vec<String> {
        let name = |i: usize| On::ALL.get(i).map_or_else(|| format!("/{}", self.about.commands[i - On::ALL.len()].name()), |o| format!("{o:?}"));
        self.broke.iter().enumerate().filter(|(_, b)| b.load(Relaxed) >= CHANCES).map(|(i, _)| name(i)).collect()
    }

    /// Calls so far, and the time they took.
    pub fn cost(&self) -> (u64, Duration) {
        (self.calls.load(Relaxed), Duration::from_nanos(self.nanos.load(Relaxed)))
    }

    /// Runs it once. The error inside is the plugin's own answer, the one outside means that it did not finish. Then
    /// nothing it asked for may count.
    pub fn call(&self, what: &Call, host: &mut dyn Host) -> Result<Result<Answer, String>, Fail> {
        let start = Instant::now();
        let none = AtomicU32::new(0);
        let part = self.broke.get(self.part(what)).unwrap_or(&none);
        let (engine, pre, idle) = match &self.home {
            Home::Wasm { engine, pre, idle } => (engine, pre, idle),
            Home::Java(j) => {
                let r = j.call(what, host);
                self.calls.fetch_add(1, Relaxed);
                self.nanos.fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
                return r.map_err(Fail::Broken);
            }
        };
        let kept = locked(idle).pop();
        let mut k = match kept {
            Some(k) => k,
            None => fresh(engine, pre).map_err(Fail::Broken)?,
        };
        // SAFETY: only the lifetime changes. The pointer is taken away again before this returns.
        k.store.data_mut().host = Some(unsafe { std::mem::transmute::<*mut (dyn Host + '_), *mut (dyn Host + 'static)>(host) });
        let r = k.run(&what.packed());
        k.store.data_mut().host = None;
        self.calls.fetch_add(1, Relaxed);
        self.nanos.fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
        match r {
            Ok(Some(r)) => {
                part.store(0, Relaxed);
                let (from, to) = (k.from, k.from + k.clean.len());
                // One that has used much memory is not worth keeping.
                if k.memory.data_size(&k.store) <= 4 << 20 {
                    k.memory.data_mut(&mut k.store)[from..to].copy_from_slice(&k.clean);
                    locked(idle).push(k);
                }
                Ok(r)
            }
            Ok(None) => Err(breaks(part, "it gave an answer that makes no sense".into())),
            Err(e) => match k.store.data_mut().why.take() {
                Some(Fail::Later) => Err(Fail::Later),
                Some(Fail::Broken(t)) => Err(breaks(part, t)),
                None if e.downcast_ref() == Some(&wasmtime::Trap::Interrupt) => Err(breaks(part, "it took too long".into())),
                None => Err(breaks(part, e.root_cause().to_string())),
            },
        }
    }
}

fn breaks(part: &AtomicU32, why: String) -> Fail {
    part.fetch_add(1, Relaxed);
    Fail::Broken(why)
}
