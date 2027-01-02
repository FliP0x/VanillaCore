//! Where a world lives on disk. Shared by the worker threads.

use super::backup::Key;
use super::region::{self, Region};
use crate::pos::ChunkPos;
use flate2::Compression;
use flate2::read::{GzDecoder, ZlibDecoder};
use flate2::write::{GzEncoder, ZlibEncoder};
use rustc_hash::{FxHashMap, FxHashSet};
use std::fs::{File, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use vs_data::Dimension;
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Writer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Blocks,
    Entities,
}

/// Region files kept open.
const OPEN: usize = 64;

/// Files that belong together, until each of them is in its place.
const TOGETHER_FILE: &str = "vs_together.dat";

/// Single files written at the same time.
const TOGETHER: usize = 32;

type Files = FxHashMap<Key, (Region, u64)>;

pub struct Store {
    root: PathBuf,
    files: Mutex<(Files, u64)>,
    /// Region files written to since the last backup.
    touched: Mutex<FxHashSet<Key>>,
    /// What a backup still has to copy. Always locked after `files`.
    held: Mutex<Option<Held>>,
    /// Held as long as the world is open.
    _lock: File,
}

/// Chunks as they were when a backup began.
#[derive(Default)]
struct Held {
    /// Those not copied yet.
    waiting: FxHashMap<Key, Box<[bool; 1024]>>,
    /// Those overwritten since then.
    old: FxHashMap<(Key, u16), Vec<u8>>,
}

fn lock_up<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn index(c: ChunkPos) -> u16 {
    (c.x & 31 | (c.z & 31) << 5) as u16
}

/// Where region files are.
pub fn folder(root: &Path, d: Dimension, kind: Kind) -> PathBuf {
    root.join("dimensions").join(d.path()).join(match kind {
        Kind::Blocks => "region",
        Kind::Entities => "entities",
    })
}

fn bad(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

/// Two programs writing to one world would destroy it, so it gets the same lock as in Vanilla.
fn lock(root: &Path) -> io::Result<File> {
    let mut f = File::options().create(true).truncate(false).write(true).open(root.join("session.lock"))?;
    match f.try_lock() {
        Ok(()) => {
            f.write_all("\u{2603}".as_bytes())?;
            Ok(f)
        }
        Err(TryLockError::WouldBlock) => Err(io::Error::new(io::ErrorKind::ResourceBusy, format!("the world in {} is already open in another server or game", root.display()))),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

fn parse(data: &[u8]) -> io::Result<Compound> {
    match Nbt::read_file(&mut Reader::new(data)).map_err(bad)? {
        Nbt::Compound(c) => Ok(c),
        _ => Err(bad("not a compound")),
    }
}

/// The bytes of a chunk as they go into a region file.
pub fn pack(n: Compound) -> io::Result<Vec<u8>> {
    let mut raw = Writer::new();
    Nbt::from(n).write_file(&mut raw);
    let mut z = ZlibEncoder::new(Vec::with_capacity(raw.0.len() / 4), Compression::fast());
    z.write_all(&raw.0)?;
    z.finish()
}

impl Store {
    pub fn new(root: &Path) -> io::Result<Store> {
        std::fs::create_dir_all(root.join("players/data"))?;
        let s = Store { root: root.to_owned(), files: Mutex::default(), touched: Mutex::default(), held: Mutex::default(), _lock: lock(root)? };
        s.finish_together()?;
        Ok(s)
    }

    fn with<R>(&self, d: Dimension, kind: Kind, c: ChunkPos, create: bool, f: impl FnOnce(&mut Region) -> io::Result<R>) -> io::Result<Option<R>> {
        let mut lock = self.files.lock().unwrap_or_else(|e| e.into_inner());
        let (files, clock) = &mut *lock;
        *clock += 1;
        let key = (d, kind, c.x >> 5, c.z >> 5);
        if !files.contains_key(&key) {
            let folder = folder(&self.root, d, kind);
            let Some(r) = Region::open(&folder, key.2, key.3, create)? else { return Ok(None) };
            if files.len() >= OPEN
                && let Some(old) = files.iter().min_by_key(|(_, f)| f.1).map(|(k, _)| *k)
            {
                files.remove(&old);
            }
            files.insert(key, (r, 0));
        }
        let Some(r) = files.get_mut(&key) else { return Ok(None) };
        r.1 = *clock;
        f(&mut r.0).map(Some)
    }

    pub fn read(&self, d: Dimension, kind: Kind, c: ChunkPos) -> io::Result<Option<Compound>> {
        let Some(data) = self.with(d, kind, c, false, |r| r.read(c.x, c.z))?.flatten() else { return Ok(None) };
        let mut raw = Vec::with_capacity(data.len() * 6);
        ZlibDecoder::new(&data[..]).read_to_end(&mut raw)?;
        parse(&raw).map(Some)
    }

    pub fn write(&self, d: Dimension, kind: Kind, c: ChunkPos, n: Compound) -> io::Result<()> {
        self.put(d, kind, c, &pack(n)?)
    }

    /// Writes what `pack` made.
    pub fn put(&self, d: Dimension, kind: Kind, c: ChunkPos, data: &[u8]) -> io::Result<()> {
        let key = (d, kind, c.x >> 5, c.z >> 5);
        lock_up(&self.touched).insert(key);
        self.with(d, kind, c, true, |r| {
            if let Some(h) = &mut *lock_up(&self.held)
                && let Some(w) = h.waiting.get_mut(&key).map(|w| &mut w[index(c) as usize])
                && std::mem::take(w)
            {
                // A backup still needs the old one.
                match r.read(c.x, c.z) {
                    Ok(old) => _ = old.map(|o| h.old.insert((key, index(c)), o)),
                    Err(e) => crate::warning!("a chunk is missing in the backup: {e}"),
                }
            }
            r.write(c.x, c.z, data)
        })
        .map(|_| ())
    }

    // ---- backups ----

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// From now on, chunks stay available as they are now. Gives the first sector and time of every chunk in the
    /// region files that were touched, or in all. Only for the thread that writes.
    pub fn begin_backup(&self, all: bool) -> io::Result<Vec<(Key, Vec<(u32, u32)>)>> {
        let mut keys: Vec<Key> = std::mem::take(&mut *lock_up(&self.touched)).into_iter().collect();
        if all {
            keys.clear();
            for d in Dimension::all() {
                for kind in [Kind::Blocks, Kind::Entities] {
                    let Ok(list) = std::fs::read_dir(folder(&self.root, d, kind)) else { continue };
                    for f in list {
                        let name = f?.file_name().to_string_lossy().into_owned();
                        let place = name.strip_prefix("r.").and_then(|n| n.strip_suffix(".mca")).and_then(|n| n.split_once('.'));
                        if let Some((Ok(x), Ok(z))) = place.map(|(x, z)| (x.parse(), z.parse())) {
                            keys.push((d, kind, x, z));
                        }
                    }
                }
            }
        }
        keys.sort_unstable_by_key(|k| (k.0, k.1 as u8, k.2, k.3));
        let mut out = Vec::new();
        for k in keys {
            match region::cells(&folder(&self.root, k.0, k.1).join(format!("r.{}.{}.mca", k.2, k.3))) {
                Ok(cells) => out.push((k, cells)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        let waiting = out.iter().map(|(k, c)| (*k, Box::new(std::array::from_fn(|i| c[i].0 != 0)))).collect();
        *lock_up(&self.held) = Some(Held { waiting, old: FxHashMap::default() });
        Ok(out)
    }

    /// The backup only needs some chunks of a region.
    pub fn release(&self, key: Key, needed: impl Fn(u16) -> bool) {
        if let Some(h) = &mut *lock_up(&self.held) {
            if let Some(w) = h.waiting.get_mut(&key) {
                w.iter_mut().enumerate().for_each(|(i, w)| *w &= needed(i as u16));
            }
            h.old.retain(|(k, i), _| *k != key || needed(*i));
        }
    }

    /// A chunk as it was when the backup began, still packed.
    pub fn take_old(&self, key: Key, i: u16) -> io::Result<Option<Vec<u8>>> {
        let c = ChunkPos::new((key.2 << 5) + (i as i32 & 31), (key.3 << 5) + (i as i32 >> 5));
        let r = self.with(key.0, key.1, c, false, |r| {
            let mut held = lock_up(&self.held);
            let Some(h) = &mut *held else { return Ok(None) };
            if let Some(old) = h.old.remove(&(key, i)) {
                return Ok(Some(old));
            }
            if let Some(w) = h.waiting.get_mut(&key) {
                w[i as usize] = false;
            }
            drop(held);
            r.read(c.x, c.z)
        });
        r.map(Option::flatten)
    }

    pub fn end_backup(&self) {
        *lock_up(&self.held) = None;
    }

    /// Makes sure everything has reached the disk.
    pub fn sync(&self) {
        let lock = self.files.lock().unwrap_or_else(|e| e.into_inner());
        for (r, _) in lock.0.values() {
            if let Err(e) = r.sync() {
                crate::warning!("cannot finish writing a region file: {e}");
            }
        }
    }

    /// Closes the files of a world.
    pub fn let_go(&self, d: Dimension) {
        self.files.lock().unwrap_or_else(|e| e.into_inner()).0.retain(|k, _| k.0 != d);
    }

    // ---- single files ----

    /// Reads `name`, or the copy from before the last write if that fails.
    pub fn read_file(&self, name: &str) -> Option<Compound> {
        for p in [self.root.join(name), self.root.join(format!("{name}_old"))] {
            match read_packed(&p) {
                Ok(c) => return Some(c),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => crate::warning!("cannot read {}: {e}", p.display()),
            }
        }
        None
    }

    /// Writes single files of different names. Each takes the place of its old one only once it is safe on the disk.
    pub fn write_files(&self, files: Vec<(String, Compound)>) -> io::Result<()> {
        // Something older that could not be finished must not come after this.
        self.finish_together()?;
        self.put_files(files)
    }

    /// Writes files so that after a crash either all of them are new or none.
    pub fn write_together(&self, files: Vec<(String, Compound)>) -> io::Result<()> {
        self.finish_together()?;
        if files.len() < 2 {
            return self.put_files(files);
        }
        let mut c = Compound::new();
        files.into_iter().for_each(|(n, f)| c.set(&n, f));
        let mut raw = Writer::new();
        Nbt::from(c).write_file(&mut raw);
        let new = self.root.join(format!("{TOGETHER_FILE}_new"));
        let mut z = GzEncoder::new(File::create(&new)?, Compression::fast());
        z.write_all(&raw.0)?;
        z.finish()?.sync_all()?;
        // From here on they count.
        std::fs::rename(new, self.root.join(TOGETHER_FILE))?;
        self.finish_together()
    }

    /// Puts files that belong together in their places, also those that a crash has left.
    fn finish_together(&self) -> io::Result<()> {
        let from = self.root.join(TOGETHER_FILE);
        if !from.exists() {
            return Ok(());
        }
        let files = read_packed(&from)?.0.into_iter().filter_map(|(n, f)| if let Nbt::Compound(c) = f { Some((n, c)) } else { None });
        self.put_files(files.collect())?;
        std::fs::remove_file(from)
    }

    fn put_files(&self, files: Vec<(String, Compound)>) -> io::Result<()> {
        let part = files.len().div_ceil(TOGETHER).max(1);
        // Worlds of plugins keep theirs in folders of their own.
        for p in files.iter().filter(|f| f.0.starts_with("dimensions/")).filter_map(|f| self.root.join(&f.0).parent().map(Path::to_owned)) {
            std::fs::create_dir_all(p)?;
        }
        let mut files = files.into_iter();
        std::thread::scope(|s| {
            let mut all = Vec::new();
            loop {
                let some: Vec<_> = files.by_ref().take(part).collect();
                if some.is_empty() {
                    break;
                }
                let work = move || some.into_iter().map(|(name, n)| self.write_file(&name, n)).fold(Ok(()), io::Result::and);
                all.push(s.spawn(work));
            }
            all.into_iter().map(|t| t.join().unwrap_or_else(|_| Err(io::Error::other("a writer broke")))).fold(Ok(()), io::Result::and)
        })
    }

    pub fn write_file(&self, name: &str, n: Compound) -> io::Result<()> {
        let mut raw = Writer::new();
        Nbt::from(n).write_file(&mut raw);
        let path = self.root.join(name);
        let new = self.root.join(format!("{name}_new"));
        let mut z = GzEncoder::new(File::create(&new)?, Compression::default());
        z.write_all(&raw.0)?;
        z.finish()?.sync_all()?;
        if path.exists() {
            std::fs::rename(&path, self.root.join(format!("{name}_old")))?;
        }
        std::fs::rename(new, path)
    }
}

/// Reads one packed file of data.
pub fn read_packed(p: &Path) -> io::Result<Compound> {
    unpacked(File::open(p)?)
}

pub fn unpacked(from: impl io::Read) -> io::Result<Compound> {
    let mut raw = Vec::new();
    GzDecoder::new(from).read_to_end(&mut raw)?;
    parse(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_at_a_time() {
        let d = std::env::temp_dir().join(format!("vs-lock-{}", std::process::id()));
        let first = Store::new(&d).unwrap();
        assert_eq!(Store::new(&d).err().map(|e| e.kind()), Some(io::ErrorKind::ResourceBusy));
        drop(first);
        assert!(Store::new(&d).is_ok());
        std::fs::remove_dir_all(d).unwrap();
    }

    /// A crash after some of the files are written, and one before they count.
    #[test]
    fn all_or_none() {
        let d = std::env::temp_dir().join(format!("vs-together-{}", std::process::id()));
        let n = |i: i32| Compound::new().with("n", i);
        let all = |s: &Store| ["a.dat", "b.dat"].map(|f| s.read_file(f).and_then(|c| c.int("n")));
        let s = Store::new(&d).unwrap();
        s.write_together(vec![("a.dat".into(), n(1)), ("b.dat".into(), n(1))]).unwrap();
        assert_eq!(all(&s), [Some(1); 2]);
        assert!(!d.join(TOGETHER_FILE).exists());
        let both = Compound::new().with("a.dat", n(2)).with("b.dat", n(2));
        s.write_file(TOGETHER_FILE, both).unwrap();
        s.write_file("a.dat", n(2)).unwrap();
        assert_eq!(all(&s), [Some(2), Some(1)]);
        drop(s);
        let s = Store::new(&d).unwrap();
        assert_eq!(all(&s), [Some(2); 2]);
        assert!(!d.join(TOGETHER_FILE).exists());
        std::fs::write(d.join(format!("{TOGETHER_FILE}_new")), "half").unwrap();
        drop(s);
        assert_eq!(all(&Store::new(&d).unwrap()), [Some(2); 2]);
        std::fs::remove_dir_all(d).unwrap();
    }
}
