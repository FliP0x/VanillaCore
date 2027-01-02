//! Who changed which block or container, kept in files of 512 by 512 blocks beside the world.
//!
//! The game only notes what happened. A thread of its own writes it down, finds it again and forgets what is too old.

use crate::item::Stack;
use crate::pos::BlockPos;
use crate::world::World;
use rustc_hash::FxHashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use vs_data::ids::Kind;
use vs_data::{Dimension, State, data};
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Writer};

/// Numbers of blocks only mean something for one version of the game.
const HEAD: &[u8] = b"VanillaCore history 1, 26.4.1\n";
/// Those of 26.3 are translated.
const OLD_HEAD: &[u8] = b"VanillaCore history 1, 26.3\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum How {
    Hand,
    Blast,
    Fire,
}

#[derive(Clone, Debug)]
pub struct Hand {
    pub who: Arc<str>,
    pub how: How,
}

impl Hand {
    pub fn of(p: &crate::player::Player) -> Self {
        Self { who: p.handle.clone(), how: How::Hand }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// With what the old block held.
    Block { old: State, new: State, data: Option<Box<Compound>> },
    Slot { slot: u16, old: Stack, new: Stack },
    /// What a broken block gave, or what fell out of it.
    Goods { stack: Stack, inside: bool },
    /// What came after `since` was undone, for one culprit or, if `who` of the entry is empty, for all. Or it was
    /// done again.
    Undone { since: u32, on: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Seconds since 1970.
    pub time: u32,
    pub world: Dimension,
    pub at: BlockPos,
    pub who: Arc<str>,
    pub how: How,
    pub what: What,
}

pub fn now() -> u32 {
    crate::save::backup::now() as u32
}

impl World {
    /// Notes a changed block. The old one's contents are still there.
    #[cold]
    pub(crate) fn remember(&mut self, p: BlockPos, old: State, new: State) {
        // Pistons only carry things around.
        if self.making.is_some() || [old, new].iter().any(|s| s.kind() == Kind::MovingPistonBlock) {
            return;
        }
        let data = old.has_block_entity().then(|| self.contents(p)).flatten().map(Box::new);
        self.write_down(p, What::Block { old, new, data });
    }

    pub(crate) fn contents(&self, p: BlockPos) -> Option<Compound> {
        self.chunk(p)?.entities.get(&crate::chunk::Chunk::key(p)).map(|e| crate::save::chunk::save_block_entity(e, p))
    }

    pub(crate) fn write_down(&mut self, at: BlockPos, what: What) {
        let Some(h) = &self.hand else { return };
        self.journal.push(Entry { time: now(), world: self.env.dimension, at, who: h.who.clone(), how: h.how, what });
    }
}

fn encode(e: &Entry, out: &mut Vec<u8>) {
    let mut w = Writer::new();
    w.i32(e.time as i32).i32(e.at.x).i32(e.at.y).i32(e.at.z).u8(e.how as u8).str(&e.who);
    let stack = |w: &mut Writer, s: &Stack| {
        w.bool(!s.is_empty());
        if !s.is_empty() {
            Nbt::from(s.nbt()).write(w);
        }
    };
    match &e.what {
        What::Block { old, new, data } => {
            w.u8(0).i32(old.0 as i32).i32(new.0 as i32).bool(data.is_some());
            if let Some(d) = data {
                Nbt::from((**d).clone()).write(&mut w);
            }
        }
        What::Slot { slot, old, new } => {
            w.u8(1).i16(*slot as i16);
            stack(&mut w, old);
            stack(&mut w, new);
        }
        What::Goods { stack: s, inside } => {
            w.u8(3).bool(*inside);
            stack(&mut w, s);
        }
        What::Undone { since, on } => _ = w.u8(2).i32(*since as i32).bool(*on),
    }
    out.extend((w.0.len() as u32).to_le_bytes());
    out.extend_from_slice(&w.0);
}

fn decode(d: &[u8], world: Dimension) -> Option<Entry> {
    let mut r = Reader::new(d);
    let time = r.i32().ok()? as u32;
    let at = BlockPos::new(r.i32().ok()?, r.i32().ok()?, r.i32().ok()?);
    let how = [How::Hand, How::Blast, How::Fire].get(r.u8().ok()? as usize).copied()?;
    let who = r.str(64).ok()?.into();
    fn compound(r: &mut Reader) -> Option<Compound> {
        match Nbt::read(r).ok()?? {
            Nbt::Compound(c) => Some(c),
            _ => None,
        }
    }
    let state = |n: i32| usize::try_from(n).ok().filter(|n| *n < data().states.len()).map(|n| State(n as u16));
    let what = match r.u8().ok()? {
        0 => {
            let (old, new) = (state(r.i32().ok()?)?, state(r.i32().ok()?)?);
            What::Block { old, new, data: if r.bool().ok()? { Some(Box::new(compound(&mut r)?)) } else { None } }
        }
        1 => {
            let slot = r.i16().ok()? as u16;
            let mut stack = || Some(if r.bool().ok()? { Stack::read_nbt(&compound(&mut r)?) } else { Stack::EMPTY });
            What::Slot { slot, old: stack()?, new: stack()? }
        }
        3 => {
            let inside = r.bool().ok()?;
            What::Goods { inside, stack: if r.bool().ok()? { Stack::read_nbt(&compound(&mut r)?) } else { Stack::EMPTY } }
        }
        2 => What::Undone { since: r.i32().ok()? as u32, on: r.bool().ok()? },
        _ => return None,
    };
    Some(Entry { time, world, at, who, how, what })
}

/// The entries in a file, and where the last whole one ends.
fn records(d: &[u8]) -> (Vec<&[u8]>, usize) {
    records_after(d, HEAD.len())
}

fn records_after(d: &[u8], mut at: usize) -> (Vec<&[u8]>, usize) {
    let mut all = Vec::new();
    while let Some(n) = d.get(at..at + 4) {
        let n = u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize;
        let Some(r) = d.get(at + 4..).and_then(|d| d.get(..n)).filter(|r| r.len() >= 16) else { break };
        all.push(r);
        at += 4 + n;
    }
    (all, at)
}

fn time_of(r: &[u8]) -> u32 {
    u32::from_be_bytes([r[0], r[1], r[2], r[3]])
}

/// Which entries to look for: a box, and from when on.
#[derive(Clone, Copy, Debug)]
pub struct Search {
    pub world: Dimension,
    pub low: BlockPos,
    pub high: BlockPos,
    pub since: u32,
}

struct Files {
    folder: PathBuf,
    waiting: Vec<Entry>,
    days: i32,
}

impl Files {
    fn path(&self, d: Dimension, x: i32, z: i32) -> PathBuf {
        self.folder.join(d.name().replace(':', "/")).join(format!("{x}.{z}.log"))
    }

    fn flush(&mut self) {
        let mut parts: FxHashMap<(Dimension, i32, i32), Vec<u8>> = FxHashMap::default();
        for e in std::mem::take(&mut self.waiting) {
            encode(&e, parts.entry((e.world, e.at.x >> 9, e.at.z >> 9)).or_default());
        }
        for ((d, x, z), data) in parts {
            let p = self.path(d, x, z);
            let write = || -> io::Result<()> {
                std::fs::create_dir_all(p.parent().unwrap_or(&self.folder))?;
                let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p)?;
                if f.metadata()?.len() == 0 {
                    f.write_all(HEAD)?;
                }
                f.write_all(&data)
            };
            if let Err(e) = write() {
                crate::warning!("cannot write the history {}: {e}", p.display());
            }
        }
    }

    fn find(&mut self, s: &Search) -> io::Result<Vec<Entry>> {
        self.flush();
        let mut out = Vec::new();
        for x in s.low.x >> 9..=s.high.x >> 9 {
            for z in s.low.z >> 9..=s.high.z >> 9 {
                let d = match std::fs::read(self.path(s.world, x, z)) {
                    Ok(d) if d.starts_with(HEAD) => d,
                    Ok(_) => continue,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(e),
                };
                let inside = |p: BlockPos| (s.low.x..=s.high.x).contains(&p.x) && (s.low.y..=s.high.y).contains(&p.y) && (s.low.z..=s.high.z).contains(&p.z);
                out.extend(records(&d).0.into_iter().filter(|r| time_of(r) >= s.since).filter_map(|r| decode(r, s.world)).filter(|e| inside(e.at)));
            }
        }
        // Each file is in order already, and the order within a second matters.
        out.sort_by_key(|e| e.time);
        Ok(out)
    }

    /// What was moved into and out of containers, anywhere.
    fn trail(&mut self, since: u32) -> Vec<Entry> {
        self.flush();
        let mut out = Vec::new();
        for d in Dimension::all() {
            let Ok(list) = std::fs::read_dir(self.folder.join(d.name().replace(':', "/"))) else { continue };
            for p in list.filter_map(|f| Some(f.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "log")) {
                let Ok(data) = std::fs::read(&p) else { continue };
                if data.starts_with(HEAD) {
                    let l = records(&data).0.into_iter().filter(|r| time_of(r) >= since).filter_map(|r| decode(r, d));
                    out.extend(l.filter(|e| matches!(e.what, What::Slot { .. } | What::Undone { .. })));
                }
            }
        }
        out.sort_by_key(|e| e.time);
        out
    }

    /// Drops what is too old, and what a crash left half written.
    fn tidy(&self) {
        let oldest = now().saturating_sub(self.days as u32 * 86400);
        for d in Dimension::all() {
            let Ok(list) = std::fs::read_dir(self.folder.join(d.name().replace(':', "/"))) else { continue };
            for p in list.filter_map(|f| Some(f.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "log")) {
                if let Err(e) = tidy_file(&p, oldest) {
                    crate::warning!("cannot tidy up the history {}: {e}", p.display());
                }
            }
        }
    }
}

/// Puts the numbers of this version into an entry of 26.3. All else in it goes by name.
fn translate(r: &mut [u8]) -> Option<()> {
    let mut from = Reader::new(r);
    // Time, place and how.
    from.bytes(17).ok()?;
    from.str(64).ok()?;
    let block = from.u8().ok()? == 0;
    let at = r.len() - from.remaining().len();
    if block {
        for i in [at, at + 4] {
            let n = r.get_mut(i..i + 4)?;
            let old = i32::from_be_bytes([n[0], n[1], n[2], n[3]]);
            n.copy_from_slice(&(vs_data::moved::state(old)?.0 as i32).to_be_bytes());
        }
    }
    Some(())
}

/// A file of 26.3 as this version writes it.
fn renew(d: &[u8]) -> Vec<u8> {
    let mut out = HEAD.to_vec();
    for r in records_after(d, OLD_HEAD.len()).0 {
        let mut r = r.to_vec();
        if translate(&mut r).is_some() {
            out.extend((r.len() as u32).to_le_bytes());
            out.extend(r);
        }
    }
    out
}

fn tidy_file(p: &Path, oldest: u32) -> io::Result<()> {
    let mut d = std::fs::read(p)?;
    if d.starts_with(OLD_HEAD) {
        d = renew(&d);
        let part = p.with_extension("tmp");
        std::fs::write(&part, &d)?;
        std::fs::rename(&part, p)?;
    }
    if !d.starts_with(HEAD) {
        // From another version of the game, or not begun properly.
        return std::fs::remove_file(p);
    }
    let (all, end) = records(&d);
    let gone: usize = all.iter().take_while(|r| time_of(r) < oldest).map(|r| r.len() + 4).sum();
    if gone == 0 && end == d.len() {
        return Ok(());
    }
    if HEAD.len() + gone == end {
        return std::fs::remove_file(p);
    }
    let part = p.with_extension("tmp");
    std::fs::write(&part, [HEAD, &d[HEAD.len() + gone..end]].concat())?;
    std::fs::rename(&part, p)
}

enum Job {
    Write(Vec<Entry>),
    Find(Search, mpsc::Sender<io::Result<Vec<Entry>>>),
    Trail(u32, mpsc::Sender<Vec<Entry>>),
    Days(i32),
}

/// The thread that keeps the files. Dropping it writes everything down first.
pub struct Keeper {
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Keeper {
    pub fn new(folder: PathBuf, days: i32) -> io::Result<Self> {
        let (jobs, list) = mpsc::channel();
        let work = move || {
            let mut f = Files { folder, waiting: Vec::new(), days };
            f.tidy();
            let mut tidied = now();
            loop {
                match list.recv_timeout(Duration::from_secs(2)) {
                    Ok(Job::Write(mut l)) => {
                        f.waiting.append(&mut l);
                        if f.waiting.len() < 4096 {
                            continue;
                        }
                    }
                    Ok(Job::Find(s, to)) => _ = to.send(f.find(&s)),
                    Ok(Job::Trail(since, to)) => _ = to.send(f.trail(since)),
                    Ok(Job::Days(n)) => f.days = n,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                f.flush();
                if now() - tidied > 86400 {
                    f.tidy();
                    tidied = now();
                }
            }
            f.flush();
        };
        Ok(Self { jobs: Some(jobs), thread: Some(std::thread::Builder::new().name("history".into()).spawn(work)?) })
    }

    fn send(&self, j: Job) {
        if let Some(s) = &self.jobs {
            _ = s.send(j);
        }
    }

    pub fn write(&self, l: Vec<Entry>) {
        self.send(Job::Write(l));
    }

    pub fn days(&self, n: i32) {
        self.send(Job::Days(n));
    }

    pub fn trail(&self, since: u32) -> mpsc::Receiver<Vec<Entry>> {
        let (to, answer) = mpsc::channel();
        self.send(Job::Trail(since, to));
        answer
    }

    pub fn find(&self, s: Search) -> mpsc::Receiver<io::Result<Vec<Entry>>> {
        let (to, answer) = mpsc::channel();
        self.send(Job::Find(s, to));
        answer
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(t) = self.thread.take() {
            _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_of_26_3() {
        crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
        let folder = std::env::temp_dir().join(format!("vs-history-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let p = folder.join("0.0.log");
        let entry = Entry {
            time: now(),
            world: Dimension::Overworld,
            at: BlockPos::new(1, 2, 3),
            who: "Somebody".into(),
            how: How::Hand,
            // 26.3: a jukebox without a record, and a warped door.
            what: What::Block { old: State(8634), new: State(24935), data: None },
        };
        let goods = Entry { what: What::Goods { stack: Stack::new(vs_data::ids::item::STONE, 3), inside: false }, ..entry.clone() };
        let mut d = OLD_HEAD.to_vec();
        encode(&entry, &mut d);
        encode(&goods, &mut d);
        std::fs::write(&p, &d).unwrap();
        for _ in 0..2 {
            tidy_file(&p, 0).unwrap();
            let d = std::fs::read(&p).unwrap();
            assert!(d.starts_with(HEAD));
            let l: Vec<Entry> = records(&d).0.into_iter().filter_map(|r| decode(r, Dimension::Overworld)).collect();
            let What::Block { old, new, .. } = &l[0].what else { panic!() };
            assert_eq!(*old, vs_data::default_state(vs_data::ids::block::JUKEBOX));
            assert!(new.is(vs_data::ids::block::WARPED_DOOR));
            assert_eq!(l[1], goods);
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
