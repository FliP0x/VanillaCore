//! Region files: 32x32 chunks each, in sectors of 4 KiB, as Vanilla writes them.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const SECTOR: usize = 4096;
const ZLIB: u8 = 2;
/// Marks a chunk too large for the region file, which has a file of its own.
const OUTSIDE: u8 = 128;

pub struct Region {
    file: File,
    folder: PathBuf,
    /// First sector and number of sectors per chunk.
    places: Vec<(u32, u32)>,
    used: Vec<bool>,
}

/// First sector and time of writing of each of the 1024 chunks.
pub fn cells(file: &Path) -> io::Result<Vec<(u32, u32)>> {
    let mut head = vec![0u8; 2 * SECTOR];
    let mut f = File::open(file)?;
    if (f.metadata()?.len() as usize) < head.len() {
        return Ok(vec![(0, 0); 1024]);
    }
    f.read_exact(&mut head)?;
    let four = |i: usize| u32::from_be_bytes(std::array::from_fn(|k| head[i + k]));
    Ok((0..1024).map(|i| (four(i * 4) >> 8, four(SECTOR + i * 4))).collect())
}

impl Region {
    pub fn open(folder: &Path, x: i32, z: i32, create: bool) -> io::Result<Option<Region>> {
        let path = folder.join(format!("r.{x}.{z}.mca"));
        if !create && !path.exists() {
            return Ok(None);
        }
        std::fs::create_dir_all(folder)?;
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
        let size = file.metadata()?.len() as usize;
        let mut head = vec![0u8; 2 * SECTOR];
        if size < head.len() {
            file.write_all(&head)?;
        } else {
            file.read_exact(&mut head)?;
        }
        let mut used = vec![false; size.div_ceil(SECTOR).max(2)];
        used[..2].fill(true);
        let places = head[..SECTOR]
            .chunks_exact(4)
            .map(|b| {
                let v = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
                let (from, n) = (v >> 8, v & 255);
                match used.get_mut(from as usize..(from + n) as usize) {
                    Some(s) if from >= 2 && n > 0 => {
                        s.fill(true);
                        (from, n)
                    }
                    _ => (0, 0),
                }
            })
            .collect();
        Ok(Some(Region { file, folder: folder.to_owned(), places, used }))
    }

    fn outside(&self, x: i32, z: i32) -> PathBuf {
        self.folder.join(format!("c.{x}.{z}.mcc"))
    }

    /// The compressed data of a chunk, zlib only.
    pub fn read(&mut self, x: i32, z: i32) -> io::Result<Option<Vec<u8>>> {
        let (from, n) = self.places[(x & 31 | (z & 31) << 5) as usize];
        if n == 0 {
            return Ok(None);
        }
        self.file.seek(SeekFrom::Start(from as u64 * SECTOR as u64))?;
        let mut head = [0u8; 5];
        self.file.read_exact(&mut head)?;
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidData, format!("chunk {x} {z}: {what}"));
        if head[4] & !OUTSIDE != ZLIB {
            return Err(bad("unknown compression"));
        }
        if head[4] & OUTSIDE != 0 {
            return std::fs::read(self.outside(x, z)).map(Some);
        }
        if len == 0 || len + 4 > n as usize * SECTOR {
            return Err(bad("wrong length"));
        }
        let mut data = vec![0; len - 1];
        self.file.read_exact(&mut data)?;
        Ok(Some(data))
    }

    /// Writes to free sectors first and changes the index last, so a crash leaves the old chunk readable.
    pub fn write(&mut self, x: i32, z: i32, data: &[u8]) -> io::Result<()> {
        let mut sectors = (data.len() + 5).div_ceil(SECTOR);
        let large = sectors > 255;
        let mut out = Vec::with_capacity(sectors * SECTOR);
        if large {
            sectors = 1;
            let path = self.outside(x, z);
            let new = path.with_extension("tmp");
            std::fs::write(&new, data)?;
            std::fs::rename(new, path)?;
            out.extend([0, 0, 0, 1, ZLIB | OUTSIDE]);
        } else {
            out.extend((data.len() as u32 + 1).to_be_bytes());
            out.push(ZLIB);
            out.extend(data);
        }
        out.resize(sectors * SECTOR, 0);
        let mut run = 0;
        let mut from = self.used.len();
        for (i, u) in self.used.iter().enumerate() {
            run = if *u { 0 } else { run + 1 };
            if run == sectors {
                from = i + 1 - sectors;
                break;
            }
        }
        if from == self.used.len() {
            from -= run;
        }
        if self.used.len() < from + sectors {
            self.used.resize(from + sectors, false);
        }
        self.file.seek(SeekFrom::Start((from * SECTOR) as u64))?;
        self.file.write_all(&out)?;
        self.used[from..from + sectors].fill(true);
        let i = (x & 31 | (z & 31) << 5) as usize;
        let old = std::mem::replace(&mut self.places[i], (from as u32, sectors as u32));
        self.file.seek(SeekFrom::Start(i as u64 * 4))?;
        self.file.write_all(&((from as u32) << 8 | sectors as u32).to_be_bytes())?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
        self.file.seek(SeekFrom::Start((SECTOR + i * 4) as u64))?;
        self.file.write_all(&now.to_be_bytes())?;
        self.used[old.0 as usize..(old.0 + old.1) as usize].fill(false);
        self.used[..2].fill(true);
        if !large {
            _ = std::fs::remove_file(self.outside(x, z));
        }
        Ok(())
    }

    pub fn sync(&self) -> io::Result<()> {
        self.file.sync_data()
    }
}
