//! Backups that keep only what changed, down to the bytes inside a chunk.
//!
//! A backup is a list of contents (`<number>.backup`) that points into packs (`<number>.pack`). Every backup adds one
//! pack with what is new and uses older ones for the rest, so each is complete although it stores little:
//!
//! - A region file is a table of 1024 chunks. Tables without changes are used again as a whole.
//! - A chunk that changed is kept as its difference from an earlier full copy, if that is smaller. A difference never
//!   builds on another one, so it takes two reads at most to get a chunk back.
//!
//! The world is only stopped to hand its changes to the saving thread. That thread notes what is in the region files
//! at this moment, and this one copies it. Whoever overwrites a chunk before it was copied puts the old one aside.

use super::region::Region;
use super::store::{self, Kind, Store};
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use rustc_hash::{FxHashMap, FxHashSet};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use vs_data::Dimension;
use vs_net::{Reader, Writer};

const PACK: &[u8; 8] = b"VCPACK01";
const LIST: &[u8; 8] = b"VCBACK01";
const CHUNKS: usize = 1024;
const DAY: i64 = 86400;

/// A region file: dimension, kind and place.
pub type Key = (Dimension, Kind, i32, i32);
type Sum = [u8; 16];

/// Something in a pack. Packs count from 1, so an empty one stands for nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct Ref {
    pack: u32,
    n: u32,
}

/// How something is packed.
const PLAIN: u8 = 0;
const ZLIB: u8 = 1;
/// Changes of what `base` holds.
const CHANGES: u8 = 2;
/// No backup needs it any more, and its room is given back.
const GONE: u8 = 255;

/// What a pack says about one of its things.
#[derive(Clone, Copy, Debug)]
struct Card {
    at: u64,
    len: u32,
    how: u8,
    sum: Sum,
    base: Ref,
}

/// A chunk in a table, with the time that its region file gives.
type Cell = (Ref, u32);

#[derive(Clone, Debug, Default)]
struct Entry {
    name: String,
    len: u64,
    changed: i64,
    at: Ref,
}

/// One complete state of the world.
#[derive(Clone, Debug, Default)]
pub struct Backup {
    pub id: u32,
    /// Seconds since 1970.
    pub time: i64,
    pub why: String,
    /// Bytes it added, and chunks that were new or different.
    pub added: u64,
    pub chunks: u32,
    files: Vec<Entry>,
    regions: BTreeMap<(u8, u8, i32, i32), Ref>,
}

fn bad(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn inflate(d: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(d.len() * 6);
    ZlibDecoder::new(d).read_to_end(&mut out)?;
    Ok(out)
}

fn deflate(d: &[u8]) -> io::Result<Vec<u8>> {
    let mut z = ZlibEncoder::new(Vec::with_capacity(d.len() / 4 + 16), Compression::default());
    z.write_all(d)?;
    z.finish()
}

fn sum_of(parts: &[&[u8]]) -> Sum {
    let mut h = Sha256::new();
    parts.iter().for_each(|p| h.update(p));
    std::array::from_fn({
        let d = h.finalize();
        move |i| d[i]
    })
}

/// The sum of a chunk without the time it was saved. How long players were near counts in half hours,
/// or every chunk in sight would be new each time.
fn sum_of_chunk(raw: &[u8]) -> Sum {
    let head = &raw[..raw.len().min(600)];
    let find = |name: &[u8]| {
        let key = [&[4, 0, name.len() as u8], name].concat();
        head.windows(key.len()).position(|w| w == key).map(|i| i + key.len()).filter(|i| i + 8 <= raw.len())
    };
    let mut raw = std::borrow::Cow::Borrowed(raw);
    if let Some(i) = find(b"LastUpdate") {
        raw.to_mut()[i..i + 8].fill(0);
    }
    if let Some(i) = find(b"InhabitedTime") {
        let v: [u8; 8] = std::array::from_fn(|k| raw[i + k]);
        raw.to_mut()[i..i + 8].copy_from_slice(&(i64::from_be_bytes(v) / 36000).to_be_bytes());
    }
    sum_of(&[&raw])
}

// ---- differences ----

/// Bytes that have to agree before a copy is worth it.
const SAME: usize = 16;

/// What has to be done to `old` to get `new`: bytes to add and stretches to copy, in turns.
fn compare(old: &[u8], new: &[u8]) -> Vec<u8> {
    let word = |d: &[u8], i: usize| u128::from_le_bytes(std::array::from_fn(|k| d[i + k]));
    let mut places: FxHashMap<u128, u32> = FxHashMap::default();
    for i in (0..old.len().saturating_sub(SAME - 1)).step_by(8) {
        places.entry(word(old, i)).or_insert(i as u32);
    }
    let mut out = Writer::new();
    out.varint(new.len() as i32);
    let (mut i, mut done) = (0, 0);
    // Where the last copy ended. Most changes replace bytes and move nothing.
    let mut ahead = 0;
    while i + SAME <= new.len() {
        let w = word(new, i);
        let straight = Some(ahead + (i - done)).filter(|o| o + SAME <= old.len() && word(old, *o) == w);
        let Some(o) = straight.or_else(|| places.get(&w).map(|o| *o as usize)) else {
            i += 1;
            continue;
        };
        let back = (0..(i - done).min(o)).take_while(|k| new[i - k - 1] == old[o - k - 1]).count();
        let on = new[i..].iter().zip(&old[o..]).take_while(|(a, b)| a == b).count();
        let (from, at, len) = (o - back, i - back, back + on);
        out.varint((at - done) as i32).bytes(&new[done..at]).varint(from as i32).varint(len as i32);
        (i, done, ahead) = (at + len, at + len, from + len);
    }
    out.varint((new.len() - done) as i32).bytes(&new[done..]);
    out.0.to_vec()
}

fn apply(old: &[u8], changes: &[u8]) -> io::Result<Vec<u8>> {
    let mut r = Reader::new(changes);
    let number = |r: &mut Reader| r.varint().map_err(bad).and_then(|v| usize::try_from(v).map_err(bad));
    let len = number(&mut r)?;
    let mut out = Vec::with_capacity(len.min(1 << 26));
    loop {
        let n = number(&mut r)?;
        out.extend(r.bytes(n).map_err(bad)?);
        if out.len() >= len {
            break;
        }
        let (from, n) = (number(&mut r)?, number(&mut r)?);
        if n == 0 {
            return Err(bad("differences that lead nowhere"));
        }
        out.extend(old.get(from..from + n).ok_or_else(|| bad("differences of something else"))?);
    }
    if out.len() == len { Ok(out) } else { Err(bad("differences of another length")) }
}

// ---- packs ----

struct Packer {
    file: BufWriter<File>,
    path: PathBuf,
    id: u32,
    at: u64,
    cards: Vec<Card>,
}

fn pack_path(folder: &Path, id: u32) -> PathBuf {
    folder.join(format!("{id:06}.pack"))
}

fn list_path(folder: &Path, id: u32) -> PathBuf {
    folder.join(format!("{id:06}.backup"))
}

impl Packer {
    fn new(folder: &Path, id: u32) -> io::Result<Self> {
        let path = pack_path(folder, id);
        let mut file = BufWriter::with_capacity(1 << 18, File::create(path.with_extension("part"))?);
        file.write_all(PACK)?;
        Ok(Self { file, path, id, at: PACK.len() as u64, cards: Vec::new() })
    }

    fn add(&mut self, how: u8, data: &[u8], sum: Sum, base: Ref) -> io::Result<Ref> {
        self.file.write_all(data)?;
        self.cards.push(Card { at: self.at, len: data.len() as u32, how, sum, base });
        self.at += data.len() as u64;
        Ok(Ref { pack: self.id, n: self.cards.len() as u32 - 1 })
    }

    /// Only a finished pack gets its name. Returns its size.
    fn finish(mut self) -> io::Result<u64> {
        let mut w = Writer::new();
        for c in &self.cards {
            w.i64(c.at as i64).i32(c.len as i32).u8(c.how).bytes(&c.sum).i32(c.base.pack as i32).i32(c.base.n as i32);
        }
        let sum = sum_of(&[&w.0]);
        let len = w.0.len();
        w.i64(self.at as i64).i32(self.cards.len() as i32).bytes(&sum).bytes(PACK);
        self.file.write_all(&w.0)?;
        let f = self.file.into_inner().map_err(|e| e.into_error())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(self.path.with_extension("part"), &self.path)?;
        Ok(self.at + len as u64 + END)
    }
}

const CARD: usize = 37;
/// What follows the cards of a pack.
const END: u64 = 36;

/// The folder with all backups of a world.
pub struct Shelf {
    folder: PathBuf,
    /// The oldest first.
    pub backups: Vec<Backup>,
    /// Whether every list could be read. Otherwise nothing is thrown away.
    whole: bool,
    open: FxHashMap<u32, (File, Vec<Card>)>,
}

impl Shelf {
    pub fn open(folder: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let mut s = Self { folder: folder.to_owned(), backups: Vec::new(), whole: true, open: FxHashMap::default() };
        for f in std::fs::read_dir(folder)? {
            let p = f?.path();
            if p.extension().is_some_and(|e| e == "backup") {
                match read_list(&p) {
                    Ok(b) => s.backups.push(b),
                    Err(e) => {
                        s.whole = false;
                        crate::warning!("cannot read the backup {}: {e}", p.display());
                    }
                }
            }
        }
        s.backups.sort_by_key(|b| b.id);
        Ok(s)
    }

    fn numbers(&self, kind: &str) -> io::Result<Vec<u32>> {
        let mut all = Vec::new();
        for f in std::fs::read_dir(&self.folder)? {
            let p = f?.path();
            if p.extension().is_some_and(|e| e == kind)
                && let Some(n) = p.file_stem().and_then(|s| s.to_str()?.parse().ok())
            {
                all.push(n);
            }
        }
        Ok(all)
    }

    /// Numbers are never used twice, or an old list could point into a new pack.
    fn next(&self) -> io::Result<u32> {
        Ok(["backup", "pack", "part"].iter().map(|k| self.numbers(k)).collect::<io::Result<Vec<_>>>()?.concat().into_iter().max().unwrap_or(0) + 1)
    }

    fn pack(&mut self, id: u32) -> io::Result<&mut (File, Vec<Card>)> {
        if !self.open.contains_key(&id) {
            let mut f = File::open(pack_path(&self.folder, id))?;
            let size = f.metadata()?.len();
            let mut end = [0; END as usize];
            f.seek(SeekFrom::Start(size.checked_sub(END).ok_or_else(|| bad("a pack is cut off"))?))?;
            f.read_exact(&mut end)?;
            let (at, n) = (u64::from_be_bytes(std::array::from_fn(|i| end[i])), u32::from_be_bytes(std::array::from_fn(|i| end[8 + i])) as usize);
            if end[28..] != *PACK || at.checked_add((n * CARD) as u64 + END) != Some(size) {
                return Err(bad(format!("pack {id} is damaged")));
            }
            let mut raw = vec![0; n * CARD];
            f.seek(SeekFrom::Start(at))?;
            f.read_exact(&mut raw)?;
            if sum_of(&[&raw]) != end[12..28] {
                return Err(bad(format!("the index of pack {id} is damaged")));
            }
            let four = |c: &[u8], i: usize| u32::from_be_bytes(std::array::from_fn(|k| c[i + k]));
            let cards = raw.chunks_exact(CARD).map(|c| Card {
                at: u64::from_be_bytes(std::array::from_fn(|i| c[i])),
                len: four(c, 8),
                how: c[12],
                sum: std::array::from_fn(|i| c[13 + i]),
                base: Ref { pack: four(c, 29), n: four(c, 33) },
            });
            let cards = cards.collect();
            self.open.insert(id, (f, cards));
        }
        self.open.get_mut(&id).ok_or_else(|| bad("no pack"))
    }

    fn card(&mut self, r: Ref) -> io::Result<Card> {
        self.pack(r.pack)?.1.get(r.n as usize).copied().ok_or_else(|| bad("a pack lacks something"))
    }

    fn stored(&mut self, r: Ref) -> io::Result<(Card, Vec<u8>)> {
        let c = self.card(r)?;
        if c.how == GONE {
            return Err(bad("something was thrown away too early"));
        }
        let f = &mut self.pack(r.pack)?.0;
        f.seek(SeekFrom::Start(c.at))?;
        let mut d = vec![0; c.len as usize];
        f.read_exact(&mut d)?;
        Ok((c, d))
    }

    /// The content itself, unpacked.
    fn read(&mut self, r: Ref) -> io::Result<Vec<u8>> {
        let (c, d) = self.stored(r)?;
        match c.how {
            PLAIN => Ok(d),
            ZLIB => inflate(&d),
            CHANGES => {
                let (b, base) = self.stored(c.base)?;
                if b.how != ZLIB {
                    return Err(bad("differences of differences"));
                }
                apply(&inflate(&base)?, &inflate(&d)?)
            }
            _ => Err(bad("unknown packing")),
        }
    }

    fn table(&mut self, r: Ref) -> io::Result<Vec<Cell>> {
        let raw = self.read(r)?;
        if raw.len() != CHUNKS * 12 || self.card(r)?.sum != sum_of(&[&raw]) {
            return Err(bad("a table is damaged"));
        }
        let four = |c: &[u8], i: usize| u32::from_be_bytes(std::array::from_fn(|k| c[i + k]));
        Ok(raw.chunks_exact(12).map(|c| (Ref { pack: four(c, 0), n: four(c, 4) }, four(c, 8))).collect())
    }

    // ---- making one ----

    fn make(&mut self, plan: Plan, from: &Store, calm: &AtomicBool) -> io::Result<&Backup> {
        let id = self.next()?;
        let last = self.backups.last().cloned().unwrap_or_default();
        let mut out = Packer::new(&self.folder, id)?;
        let mut new = Backup { id, time: plan.time, why: plan.why, regions: last.regions.clone(), ..Backup::default() };
        for (key, cells) in plan.regions {
            let place = (key.0.i() as u8, key.1 as u8, key.2, key.3);
            let old = match last.regions.get(&place) {
                // A damaged table costs room, but must not end all backups.
                Some(r) => self.table(*r).unwrap_or_else(|e| {
                    crate::warning!("an older backup is damaged, so a region is stored anew: {e}");
                    vec![Cell::default(); CHUNKS]
                }),
                None => vec![Cell::default(); CHUNKS],
            };
            let mut table = vec![Cell::default(); CHUNKS];
            let mut copy: Vec<(u32, usize)> = Vec::new();
            for (i, (sector, stamp)) in cells.iter().enumerate() {
                let (r, was) = old[i];
                // The clock of region files counts seconds, so what was written about then has to be looked at.
                if *sector == 0 {
                    continue;
                } else if r.pack != 0 && was == *stamp && (*stamp as i64) < last.time - 2 {
                    table[i] = old[i];
                } else {
                    copy.push((*sector, i));
                }
            }
            from.release(key, |i| table[i as usize].0.pack == 0);
            // In the order of the disk.
            copy.sort_unstable();
            let mut changed = cells.iter().zip(&old).any(|(c, o)| c.0 == 0 && o.0.pack != 0);
            for (_, i) in copy {
                let start = Instant::now();
                let read = from.take_old(key, i as u16).and_then(|d| d.map(|d| inflate(&d).map(|raw| (d, raw))).transpose());
                let took = start.elapsed();
                let (data, raw) = match read {
                    Ok(Some(d)) => d,
                    Ok(None) => continue,
                    Err(e) => {
                        // The rest is still worth keeping, and so is what an earlier backup has of this one.
                        crate::warning!("the backup keeps an older copy of a chunk, as this one cannot be read: {e}");
                        table[i] = (old[i].0, 0);
                        continue;
                    }
                };
                let sum = sum_of_chunk(&raw);
                let r = old[i].0;
                let known = if r.pack == 0 { None } else { self.card(r).ok() };
                let stamp = cells[i].1;
                if known.is_some_and(|c| c.sum == sum) {
                    table[i] = (r, stamp);
                    continue;
                }
                changed = true;
                new.chunks += 1;
                let base = known.map(|c| if c.how == CHANGES { c.base } else { r });
                let smaller = base.and_then(|b| {
                    let old = self.read(b).ok()?;
                    let d = compare(&old, &raw);
                    // Whatever happens, a backup must be right.
                    let d = deflate(&d).ok().filter(|z| z.len() * 2 < data.len() && apply(&old, &d).is_ok_and(|v| v == raw))?;
                    Some((b, d))
                });
                table[i].0 = match smaller {
                    Some((b, d)) => out.add(CHANGES, &d, sum, b)?,
                    None => out.add(ZLIB, &data, sum, Ref::default())?,
                };
                table[i].1 = stamp;
                // Players wait for the same disk.
                if calm.load(Ordering::Relaxed) && took > Duration::from_micros(500) {
                    std::thread::sleep(took * 2);
                }
            }
            if changed || !last.regions.contains_key(&place) {
                let mut raw = Vec::with_capacity(CHUNKS * 12);
                for (r, stamp) in &table {
                    [r.pack, r.n, *stamp].iter().for_each(|v| raw.extend(v.to_be_bytes()));
                }
                let r = out.add(ZLIB, &deflate(&raw)?, sum_of(&[&raw]), Ref::default())?;
                new.regions.insert(place, r);
            }
        }
        let known: FxHashMap<&str, &Entry> = last.files.iter().map(|f| (&*f.name, f)).collect();
        for (mut f, data) in plan.files {
            let old = known.get(&*f.name);
            f.at = match (data, old) {
                (None, Some(o)) => o.at,
                (None, None) => continue,
                (Some(d), o) => {
                    let sum = sum_of(&[&d]);
                    match o.filter(|o| self.card(o.at).is_ok_and(|c| c.sum == sum)) {
                        Some(o) => o.at,
                        None => out.add(PLAIN, &d, sum, Ref::default())?,
                    }
                }
            };
            new.files.push(f);
        }
        new.added = out.finish()?;
        write_list(&list_path(&self.folder, id), &new)?;
        self.backups.push(new);
        self.backups.last().ok_or_else(|| bad("no backup"))
    }

    // ---- throwing old ones away ----

    /// Everything of the last day, then one for each day of two weeks, then one for each week of three months.
    fn outdated(&self, now: i64) -> Vec<u32> {
        let mut slots = FxHashSet::default();
        let mut gone = Vec::new();
        for b in self.backups.iter().rev() {
            let slot = match now - b.time {
                a if a < DAY => (0, b.id as i64),
                a if a < 15 * DAY => (1, b.time.div_euclid(DAY)),
                a if a < 92 * DAY => (2, b.time.div_euclid(7 * DAY)),
                _ => (3, 0),
            };
            // The newest of all stays, however old it is.
            let keep = slots.insert(slot) && slot.0 < 3 || self.backups.last().is_some_and(|l| l.id == b.id);
            if !keep {
                gone.push(b.id);
            }
        }
        gone
    }

    fn tidy(&mut self, now: i64) -> io::Result<()> {
        // What an interrupted backup has left.
        for n in self.numbers("part")? {
            std::fs::remove_file(pack_path(&self.folder, n).with_extension("part"))?;
        }
        let gone = self.outdated(now);
        if gone.is_empty() || !self.whole {
            return Ok(());
        }
        for id in &gone {
            std::fs::remove_file(list_path(&self.folder, *id))?;
        }
        self.backups.retain(|b| !gone.contains(&b.id));
        // What the rest still needs.
        let mut live: FxHashSet<Ref> = FxHashSet::default();
        let tables: FxHashSet<Ref> = self.backups.iter().flat_map(|b| b.regions.values().copied()).collect();
        live.extend(self.backups.iter().flat_map(|b| b.files.iter().map(|f| f.at)));
        for t in tables {
            live.insert(t);
            for (r, _) in self.table(t)?.into_iter().filter(|c| c.0.pack != 0) {
                if live.insert(r) {
                    let base = self.card(r)?.base;
                    if base.pack != 0 {
                        live.insert(base);
                    }
                }
            }
        }
        for id in self.numbers("pack")? {
            let cards = self.pack(id)?.1.clone();
            let used = |n: usize| live.contains(&Ref { pack: id, n: n as u32 });
            let left: u64 = cards.iter().enumerate().filter(|(n, _)| used(*n)).map(|(_, c)| c.len as u64).sum();
            let all: u64 = cards.iter().map(|c| c.len as u64).sum();
            if left == 0 {
                self.open.remove(&id);
                std::fs::remove_file(pack_path(&self.folder, id))?;
            } else if left * 2 < all {
                let mut p = Packer::new(&self.folder, id)?;
                for (n, c) in cards.iter().enumerate() {
                    let r = Ref { pack: id, n: n as u32 };
                    match used(n) {
                        true => p.add(c.how, &self.stored(r)?.1, c.sum, c.base)?,
                        false => p.add(GONE, &[], Sum::default(), Ref::default())?,
                    };
                }
                self.open.remove(&id);
                p.finish()?;
            }
        }
        Ok(())
    }

    /// Bytes of all backups together.
    pub fn size(&self) -> u64 {
        std::fs::read_dir(&self.folder).into_iter().flatten().filter_map(|f| f.ok()?.metadata().ok()).map(|m| m.len()).sum()
    }

    // ---- getting one back ----

    /// Writes a whole world into a new folder. Returns how many chunks it has and what was damaged.
    pub fn restore(&mut self, id: u32, to: &Path) -> io::Result<(u32, Vec<String>)> {
        let b = self.backups.iter().find(|b| b.id == id).cloned().ok_or_else(|| bad(format!("there is no backup {id}")))?;
        if to.exists() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} exists already", to.display())));
        }
        std::fs::create_dir_all(to.join("players/data"))?;
        let (mut n, mut broken) = (0, Vec::new());
        for f in &b.files {
            let inside = !f.name.split('/').any(|p| p.is_empty() || p == "..") && !f.name.contains([':', '\\']);
            let data = self.read(f.at).and_then(|d| if inside && self.card(f.at)?.sum == sum_of(&[&d]) { Ok(d) } else { Err(bad("wrong content")) });
            match data {
                Ok(d) => {
                    let p = to.join(&f.name);
                    p.parent().map_or(Ok(()), std::fs::create_dir_all)?;
                    std::fs::write(p, d)?;
                }
                Err(e) => broken.push(format!("{}: {e}", f.name)),
            }
        }
        // Worlds of plugins have the numbers they had then.
        let more = store::read_packed(&to.join("level.dat")).map(|c| crate::worlds::known(&c)).unwrap_or_default();
        for ((d, k, x, z), t) in &b.regions {
            let d = match (*d as usize).checked_sub(3) {
                None => Dimension::ALL.get(*d as usize).copied(),
                Some(i) => more.get(i).and_then(|(n, k)| Dimension::add(n, *k)),
            };
            let Some(d) = d else {
                broken.push(format!("region {x} {z} of a world that is not in the list"));
                continue;
            };
            let k = if *k == 0 { Kind::Blocks } else { Kind::Entities };
            let table = match self.table(*t) {
                Ok(t) => t,
                Err(e) => {
                    broken.push(format!("region {x} {z} in {}: {e}", d.name()));
                    continue;
                }
            };
            let folder = store::folder(to, d, k);
            let Some(mut file) = Region::open(&folder, *x, *z, true)? else { continue };
            for (i, (r, _)) in table.iter().enumerate().filter(|(_, c)| c.0.pack != 0) {
                let (cx, cz) = ((x << 5) + (i as i32 & 31), (z << 5) + (i as i32 >> 5));
                let data = self.read(*r).and_then(|raw| if self.card(*r)?.sum == sum_of_chunk(&raw) { deflate(&raw) } else { Err(bad("wrong content")) });
                match data {
                    Ok(d) => {
                        file.write(cx, cz, &d)?;
                        n += 1;
                    }
                    Err(e) => broken.push(format!("chunk {cx} {cz} in {}: {e}", d.name())),
                }
            }
            file.sync()?;
        }
        Ok((n, broken))
    }
}

fn write_list(path: &Path, b: &Backup) -> io::Result<()> {
    let mut w = Writer::new();
    w.i32(b.id as i32).i64(b.time).str(&b.why).i64(b.added as i64).i32(b.chunks as i32).i32(b.files.len() as i32);
    for f in &b.files {
        w.str(&f.name).i64(f.len as i64).i64(f.changed).i32(f.at.pack as i32).i32(f.at.n as i32);
    }
    w.i32(b.regions.len() as i32);
    for ((d, k, x, z), r) in &b.regions {
        w.u8(*d).u8(*k).i32(*x).i32(*z).i32(r.pack as i32).i32(r.n as i32);
    }
    let part = path.with_extension("part");
    let mut f = File::create(&part)?;
    f.write_all(LIST)?;
    f.write_all(&sum_of(&[&w.0]))?;
    f.write_all(&w.0)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(part, path)
}

fn read_list(path: &Path) -> io::Result<Backup> {
    let raw = std::fs::read(path)?;
    if raw.len() < 24 || raw[..8] != *LIST || raw[8..24] != sum_of(&[&raw[24..]]) {
        return Err(bad("it is damaged"));
    }
    let r = &mut Reader::new(&raw[24..]);
    let read = |r: &mut Reader| -> Result<Backup, vs_net::DecodeError> {
        let mut b = Backup { id: r.i32()? as u32, time: r.i64()?, why: r.str(1000)?.to_owned(), added: r.i64()? as u64, chunks: r.i32()? as u32, ..Backup::default() };
        for _ in 0..r.i32()? {
            b.files.push(Entry { name: r.str(1000)?.to_owned(), len: r.i64()? as u64, changed: r.i64()?, at: Ref { pack: r.i32()? as u32, n: r.i32()? as u32 } });
        }
        for _ in 0..r.i32()? {
            b.regions.insert((r.u8()?.min(2), r.u8()?, r.i32()?, r.i32()?), Ref { pack: r.i32()? as u32, n: r.i32()? as u32 });
        }
        Ok(b)
    };
    read(r).map_err(|e| bad(format!("{e:?}")))
}

// ---- while the server runs ----

/// What the world consisted of at one moment.
pub struct Plan {
    time: i64,
    why: String,
    /// First sector and time of every chunk, for region files that may have changed.
    regions: Vec<(Key, Vec<(u32, u32)>)>,
    /// Without content if nothing has touched the file since the last backup.
    files: Vec<(Entry, Option<Vec<u8>>)>,
}

/// What others may know about the backups.
#[derive(Default)]
pub struct State {
    /// Number, time, reason, bytes and chunks.
    pub list: Vec<(u32, i64, String, u64, u32)>,
    pub size: u64,
    pub busy: bool,
    files: Vec<Entry>,
    /// Every region file has to be looked at: after a start, or if a backup failed.
    all: bool,
}

pub struct Keeper {
    pub state: Arc<Mutex<State>>,
    /// Whether to leave the disk to others most of the time.
    calm: Arc<AtomicBool>,
    plans: Option<std::sync::mpsc::Sender<Plan>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl State {
    fn learn(&mut self, s: &Shelf) {
        self.list = s.backups.iter().map(|b| (b.id, b.time, b.why.clone(), b.added, b.chunks)).collect();
        self.files = s.backups.last().map(|b| b.files.clone()).unwrap_or_default();
        self.size = s.size();
    }
}

impl Keeper {
    pub fn new(folder: &Path, from: Arc<Store>) -> io::Result<Self> {
        let mut shelf = Shelf::open(folder)?;
        let mut first = State { all: true, ..State::default() };
        first.learn(&shelf);
        let state = Arc::new(Mutex::new(first));
        let calm = Arc::new(AtomicBool::new(true));
        let (plans, waiting) = std::sync::mpsc::channel::<Plan>();
        let (s, c) = (state.clone(), calm.clone());
        let thread = std::thread::Builder::new().name("backup".into()).spawn(move || {
            for p in waiting {
                let start = Instant::now();
                let r = shelf.make(p, &from, &c).map(|b| (b.id, b.added, b.chunks));
                from.end_backup();
                let ok = r.is_ok();
                match r {
                    Ok((id, added, chunks)) => crate::say!("backup {id} is done: {chunks} chunks changed, {} added, {:.1} s", size(added), start.elapsed().as_secs_f32()),
                    Err(e) => crate::warning!("THE BACKUP FAILED: {e}"),
                }
                if let Err(e) = shelf.tidy(now()) {
                    crate::warning!("cannot throw old backups away: {e}");
                }
                // Files stay closed in between, so that the folder can be moved.
                shelf.open.clear();
                let mut s = lock(&s);
                s.learn(&shelf);
                (s.busy, s.all) = (false, !ok);
            }
        })?;
        Ok(Self { state, calm, plans: Some(plans), thread: Some(thread) })
    }

    /// Notes what the world consists of now. Called by the saving thread, after everything before has been written.
    pub fn begin(&self, from: &Store, why: String, last: bool) -> io::Result<()> {
        if last {
            self.calm.store(false, Ordering::Relaxed);
            while lock(&self.state).busy {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let (known, all) = {
            let mut s = lock(&self.state);
            if s.busy {
                return Ok(());
            }
            s.busy = true;
            (std::mem::take(&mut s.files), s.all)
        };
        let plan = from.begin_backup(all).and_then(|regions| Ok(Plan { time: now(), why, regions, files: files_of(from.root(), &known)? }));
        match plan {
            Ok(p) => {
                if let Some(t) = &self.plans {
                    _ = t.send(p);
                }
                Ok(())
            }
            Err(e) => {
                from.end_backup();
                let mut s = lock(&self.state);
                (s.busy, s.all, s.files) = (false, true, known);
                Err(e)
            }
        }
    }
}

impl Drop for Keeper {
    /// Finishes what has begun.
    fn drop(&mut self) {
        self.calm.store(false, Ordering::Relaxed);
        self.plans = None;
        if let Some(t) = self.thread.take() {
            _ = t.join();
        }
    }
}

/// All files of the world besides its region files.
fn files_of(root: &Path, known: &[Entry]) -> io::Result<Vec<(Entry, Option<Vec<u8>>)>> {
    let known: FxHashMap<&str, &Entry> = known.iter().map(|f| (&*f.name, f)).collect();
    let mut out = Vec::new();
    let mut folders = vec![root.to_owned()];
    while let Some(d) = folders.pop() {
        for f in std::fs::read_dir(d)? {
            let f = f?;
            let (path, name) = (f.path(), f.file_name().to_string_lossy().into_owned());
            if path.is_dir() {
                // The first two are kept chunk by chunk. The last is an index that Vanilla makes anew.
                // An earlier world has an earlier history, and the present one stays with the world that is put aside.
                if !["region", "entities", "poi", "history"].contains(&&*name) {
                    folders.push(path);
                }
                continue;
            }
            if name == "session.lock" || name == "vs_together.dat" || ["_old", "_new", ".tmp", ".mca", ".mcc"].iter().any(|e| name.ends_with(e)) {
                continue;
            }
            let Ok(short) = path.strip_prefix(root) else { continue };
            let name = short.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
            let m = f.metadata()?;
            let changed = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_micros() as i64);
            let e = Entry { len: m.len(), changed, at: Ref::default(), name };
            let same = known.get(&*e.name).is_some_and(|o| (o.len, o.changed) == (e.len, e.changed) && changed != 0);
            let data = if same { None } else { Some(std::fs::read(path)?) };
            out.push((e, data));
        }
    }
    out.sort_by(|a, b| a.0.name.cmp(&b.0.name));
    Ok(out)
}

pub fn size(bytes: u64) -> String {
    match bytes {
        b if b < 10 << 10 => format!("{b} bytes"),
        b if b < 10 << 20 => format!("{} KB", b >> 10),
        b if b < 10 << 30 => format!("{} MB", b >> 20),
        b => format!("{} GB", b >> 30),
    }
}

/// `2026-12-26 18:30`, on this computer's clock.
pub fn when(time: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(time, 0).single().map_or_else(|| time.to_string(), |t| t.format("%Y-%m-%d %H:%M").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pos::ChunkPos;
    use vs_net::nbt::{Compound, Nbt};

    #[test]
    fn differences_lead_back() {
        let old: Vec<u8> = (0..60000u32).flat_map(|i| (i.wrapping_mul(2654435761) >> 7).to_be_bytes()).collect();
        let mut new = old.clone();
        new[5000] ^= 1;
        new.splice(90000..90000, [1, 2, 3]);
        new.drain(150000..150100);
        new.extend([7; 40]);
        let d = compare(&old, &new);
        assert!(d.len() < 300, "{}", d.len());
        assert_eq!(apply(&old, &d).unwrap(), new);
        for (a, b) in [(&old[..], &[][..]), (&[], &old[..100]), (&old[..5], &old[..9]), (&old, &old)] {
            assert_eq!(apply(a, &compare(a, b)).unwrap(), b);
        }
        assert!(apply(&old[..50], &d).is_err());
    }

    fn chunk(n: i32, time: i64) -> Compound {
        let blocks: Vec<i64> = (0..3000).map(|i| (i as i64).wrapping_mul(0x1E37_79B9_7F4A_7C15) ^ n as i64 * (i % 100 == 0) as i64).collect();
        Compound::new().with("LastUpdate", time).with("blocks", Nbt::LongArray(blocks))
    }

    fn all(root: &Path) -> Vec<Option<Compound>> {
        let s = Store::new(root).unwrap();
        (0..40).map(|i| s.read(Dimension::Nether, Kind::Blocks, ChunkPos::new(i - 20, i * 3)).unwrap()).collect()
    }

    #[test]
    fn worlds_come_back() {
        let root = std::env::temp_dir().join(format!("vs-backup-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&root);
        let (world, shelf) = (root.join("world"), root.join("backups"));
        let store = Arc::new(Store::new(&world).unwrap());
        let write = |i: i32, n: i32| store.write(Dimension::Nether, Kind::Blocks, ChunkPos::new(i - 20, i * 3), chunk(n, n as i64)).unwrap();
        (0..40).for_each(|i| write(i, i));
        store.write_file("level.dat", Compound::new().with("a", 1)).unwrap();
        let k = Keeper::new(&shelf, store.clone()).unwrap();
        let mut states = Vec::new();
        let wait = || while lock(&k.state).busy { std::thread::sleep(Duration::from_millis(5)) };
        for round in 0..6 {
            states.push((0..40).map(|i| Some(chunk(if i < 5 { i + round * 100 } else { i }, 0))).collect::<Vec<_>>());
            k.begin(&store, "test".into(), false).unwrap();
            // While it is being copied, the world goes on.
            (0..5).for_each(|i| write(i, i + (round + 1) * 100));
            // Saved again, but the same apart from the time.
            write(9, 9);
            wait();
        }
        assert_eq!(lock(&k.state).list.iter().map(|b| b.4).collect::<Vec<_>>(), [40, 5, 5, 5, 5, 5]);
        let sizes: Vec<u64> = lock(&k.state).list.iter().map(|b| b.3).collect();
        assert!(sizes[1] * 10 < sizes[0], "{sizes:?}");
        drop(k);
        let same = |s: &mut Shelf, id: u32, state: &[Option<Compound>], name: &str| {
            let to = root.join(name);
            let (n, broken) = s.restore(id, &to).unwrap();
            assert_eq!((n, broken), (40, vec![]));
            assert_eq!(Store::new(&to).unwrap().read_file("level.dat"), Some(Compound::new().with("a", 1)));
            let plain = |c: &Option<Compound>| c.clone().map(|c| c.with("LastUpdate", 0i64));
            assert_eq!(all(&to).iter().map(plain).collect::<Vec<_>>(), state);
        };
        let mut s = Shelf::open(&shelf).unwrap();
        for (i, state) in states.iter().enumerate() {
            same(&mut s, i as u32 + 1, state, &format!("r{i}"));
        }
        // Old ones go, and the rest stays complete.
        let end = s.backups[5].time;
        for (i, b) in s.backups.iter_mut().enumerate().take(5) {
            b.time = end - 100 * DAY + if i == 3 { 98 * DAY } else { 0 };
        }
        s.tidy(end).unwrap();
        assert_eq!(s.backups.iter().map(|b| b.id).collect::<Vec<_>>(), [4, 6]);
        s.open.clear();
        let mut s = Shelf::open(&shelf).unwrap();
        same(&mut s, 4, &states[3], "after4");
        same(&mut s, 6, &states[5], "after6");
        // A damaged pack is noticed.
        s.open.clear();
        let p = pack_path(&shelf, 1);
        let mut d = std::fs::read(&p).unwrap();
        d[3000] ^= 1;
        std::fs::write(&p, d).unwrap();
        assert!(!s.restore(6, &root.join("damaged")).unwrap().1.is_empty());
        drop(s);
        std::fs::remove_dir_all(root).unwrap();
    }
}
