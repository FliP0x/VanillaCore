//! One thread that does all the writing. Jobs stay in order, and the game never waits for a disk.

use super::backup::Keeper;
use super::store::{self, Kind, Store};
use crate::chunk::Chunk;
use crate::pos::ChunkPos;
use std::io;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use vs_data::Dimension;
use vs_net::nbt::{Compound, Nbt};

/// Single files written at a time at most.
const FILES: usize = 256;

/// Chunks taken off the queue at a time at most, and threads that pack them.
const CHUNKS: usize = 256;
const PACKERS: usize = 4;

/// A chunk, or nothing if only its entities changed, with its entities and the game time.
pub struct Leaf {
    pub world: Dimension,
    pub pos: ChunkPos,
    pub blocks: Option<Box<Chunk>>,
    pub entities: Option<Vec<Nbt>>,
    pub now: i64,
}

pub enum Job {
    Chunk(Leaf),
    File { name: String, data: Compound },
    /// Files that only make sense together: after a crash either all of them are new or none.
    Together(Vec<(String, Compound)>),
    Sync,
    /// Says when everything before it is done.
    Tell(mpsc::Sender<()>),
    /// Why, and whether the server ends after it.
    Backup { why: String, last: bool },
}

pub struct SaveThread {
    pub store: Arc<Store>,
    jobs: Option<mpsc::Sender<Job>>,
    pub done: mpsc::Receiver<(Dimension, ChunkPos)>,
    thread: Option<JoinHandle<()>>,
    pub backups: Option<Arc<Mutex<super::backup::State>>>,
}

impl SaveThread {
    /// With a folder, it also makes backups there.
    pub fn new(store: Store, folder: Option<&std::path::Path>) -> io::Result<SaveThread> {
        let store = Arc::new(store);
        let keeper = folder.and_then(|f| match Keeper::new(f, store.clone()) {
            Ok(k) => Some(k),
            Err(e) => {
                crate::warning!("THERE WILL BE NO BACKUPS, as {} cannot be used: {e}", f.display());
                None
            }
        });
        let backups = keeper.as_ref().map(|k| k.state.clone());
        let (jobs, waiting) = mpsc::channel::<Job>();
        let (told, done) = mpsc::channel();
        let to = store.clone();
        let thread = std::thread::Builder::new().name("save".into()).spawn(move || {
            let mut next = None;
            while let Some(j) = next.take().or_else(|| waiting.recv().ok()) {
                let r = match (j, &keeper) {
                    (Job::Chunk(l), _) => {
                        let mut leaves = vec![l];
                        while leaves.len() < CHUNKS {
                            match waiting.try_recv() {
                                Ok(Job::Chunk(l)) => leaves.push(l),
                                Ok(j) => {
                                    next = Some(j);
                                    break;
                                }
                                Err(_) => break,
                            }
                        }
                        write_chunks(&to, leaves, &told)
                    }
                    (Job::File { name, data }, _) => {
                        // Files that wait together are finished together, as a disk takes its time for each one.
                        let mut files = vec![(name, data)];
                        while files.len() < FILES {
                            match waiting.try_recv() {
                                Ok(Job::File { name, data }) => match files.iter_mut().find(|f| f.0 == name) {
                                    Some(f) => f.1 = data,
                                    None => files.push((name, data)),
                                },
                                Ok(j) => {
                                    next = Some(j);
                                    break;
                                }
                                Err(_) => break,
                            }
                        }
                        to.write_files(files)
                    }
                    (Job::Backup { why, last }, Some(k)) => k.begin(&to, why, last),
                    (j, _) => work(&to, j),
                };
                if let Err(e) = r {
                    crate::warning!("CANNOT SAVE: {e}");
                }
            }
        })?;
        Ok(SaveThread { store, jobs: Some(jobs), done, thread: Some(thread), backups })
    }

    pub fn send(&self, j: Job) {
        if let Some(s) = &self.jobs
            && s.send(j).is_err()
        {
            crate::warning!("CANNOT SAVE: the saving thread has stopped");
        }
    }
}

impl Drop for SaveThread {
    /// Finishes everything that waits.
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(t) = self.thread.take() {
            _ = t.join();
        }
    }
}

/// The packed blocks and entities of a chunk.
type Packed = (Dimension, ChunkPos, [Option<io::Result<Vec<u8>>>; 2]);

fn pack(l: Leaf) -> Packed {
    let blocks = l.blocks.map(|c| store::pack(super::chunk::save(&c, l.now)));
    let entities = l.entities.map(|list| {
        store::pack(Compound::new().with("DataVersion", super::chunk::VERSION).with("Position", vec![l.pos.x, l.pos.z]).with("Entities", list))
    });
    (l.world, l.pos, [blocks, entities])
}

/// Packs chunks side by side and writes them region by region, so that the disk has less to look for.
fn write_chunks(to: &Store, leaves: Vec<Leaf>, told: &mpsc::Sender<(Dimension, ChunkPos)>) -> io::Result<()> {
    let mut packed: Vec<Packed> = if leaves.len() < 2 * PACKERS {
        leaves.into_iter().map(pack).collect()
    } else {
        let part = leaves.len().div_ceil(PACKERS);
        let mut leaves = leaves.into_iter();
        std::thread::scope(|s| {
            let all: Vec<_> = (0..PACKERS)
                .map(|_| {
                    let some: Vec<Leaf> = leaves.by_ref().take(part).collect();
                    s.spawn(move || some.into_iter().map(pack).collect::<Vec<_>>())
                })
                .collect();
            all.into_iter().flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
        })
    };
    // Stable, as a chunk that comes twice has to end as it was the last time.
    packed.sort_by_key(|(d, c, _)| (*d, c.x >> 5, c.z >> 5));
    let mut out = Ok(());
    for (i, kind) in [Kind::Blocks, Kind::Entities].into_iter().enumerate() {
        for (d, c, data) in &mut packed {
            if let Some(data) = data[i].take() {
                out = out.and(data.and_then(|data| to.put(*d, kind, *c, &data)));
            }
        }
    }
    for (d, c, _) in packed {
        _ = told.send((d, c));
    }
    out
}

fn work(to: &Store, j: Job) -> io::Result<()> {
    match j {
        Job::File { name, data } => to.write_files(vec![(name, data)]),
        Job::Together(files) => to.write_together(files),
        Job::Chunk(_) | Job::Backup { .. } => Ok(()),
        Job::Tell(to) => {
            _ = to.send(());
            Ok(())
        }
        Job::Sync => {
            to.sync();
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Much is written at the same time, but what came last must be what stays.
    #[test]
    fn the_last_one_stays() {
        let d = std::env::temp_dir().join(format!("vs-writer-{}", std::process::id()));
        let t = SaveThread::new(Store::new(&d).unwrap(), None).unwrap();
        let place = |i: i32| ChunkPos::new(i % 40 - 20, i / 40 - 5);
        for round in 0..3 {
            for i in 0..400 {
                let list = vec![Compound::new().with("n", round * 1000 + i).into()];
                t.send(Job::Chunk(Leaf { world: Dimension::Overworld, pos: place(i), blocks: None, entities: Some(list), now: 0 }));
            }
            for i in 0..300 {
                t.send(Job::File { name: format!("{}.dat", i % 100), data: Compound::new().with("n", round * 1000 + i) });
            }
        }
        t.send(Job::Sync);
        let store = t.store.clone();
        drop(t);
        for i in 0..400 {
            let c = store.read(Dimension::Overworld, Kind::Entities, place(i)).unwrap().unwrap();
            assert_eq!(c.list("Entities")[0].as_compound().unwrap().int("n"), Some(2000 + i as i64));
        }
        for i in 0..100 {
            assert_eq!(store.read_file(&format!("{i}.dat")).unwrap().int("n"), Some(2200 + i as i64));
        }
        drop(store);
        std::fs::remove_dir_all(d).unwrap();
    }
}
