//! Minecraft's binary tag format, for the network and for save files.

use crate::{DecodeError, Reader, Result, Writer};

#[derive(Clone, Debug, PartialEq)]
pub enum Nbt {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    List(Vec<Nbt>),
    Compound(Compound),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

/// Entries in insertion order. Compounds are small, so a scan beats hashing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compound(pub Vec<(String, Nbt)>);

const MAX_DEPTH: usize = 512;

macro_rules! from {
    ($($t:ty => $v:ident),*) => { $(impl From<$t> for Nbt { fn from(v: $t) -> Self { Nbt::$v(v) } })* };
}
from!(i8 => Byte, i16 => Short, i32 => Int, i64 => Long, f32 => Float, f64 => Double, String => String,
    Vec<Nbt> => List, Compound => Compound, Vec<i32> => IntArray, Vec<i64> => LongArray, Vec<i8> => ByteArray);

impl From<bool> for Nbt {
    fn from(v: bool) -> Self {
        Nbt::Byte(v as i8)
    }
}

impl From<&str> for Nbt {
    fn from(v: &str) -> Self {
        Nbt::String(v.to_owned())
    }
}

impl Compound {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, key: &str, value: impl Into<Nbt>) -> Self {
        self.set(key, value);
        self
    }

    pub fn set(&mut self, key: &str, value: impl Into<Nbt>) {
        let value = value.into();
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value,
            None => self.0.push((key.to_owned(), value)),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Nbt> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// Any numeric tag as an integer.
    pub fn int(&self, key: &str) -> Option<i64> {
        self.get(key)?.as_int()
    }

    /// Any numeric tag as a floating point number.
    pub fn float(&self, key: &str) -> Option<f64> {
        self.get(key)?.as_float()
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Nbt::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn list(&self, key: &str) -> &[Nbt] {
        match self.get(key) {
            Some(Nbt::List(l)) => l,
            _ => &[],
        }
    }

    pub fn compound(&self, key: &str) -> Option<&Compound> {
        self.get(key)?.as_compound()
    }

    pub fn entries(&self) -> impl Iterator<Item = (&str, &Nbt)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub fn remove(&mut self, key: &str) -> Option<Nbt> {
        let i = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.0.remove(i).1)
    }

    pub fn longs(&self, key: &str) -> Option<&[i64]> {
        match self.get(key)? {
            Nbt::LongArray(l) => Some(l),
            _ => None,
        }
    }
}

impl Nbt {
    pub fn as_int(&self) -> Option<i64> {
        Some(match self {
            Nbt::Byte(v) => *v as i64,
            Nbt::Short(v) => *v as i64,
            Nbt::Int(v) => *v as i64,
            Nbt::Long(v) => *v,
            Nbt::Float(v) => *v as i64,
            Nbt::Double(v) => *v as i64,
            _ => return None,
        })
    }

    pub fn as_float(&self) -> Option<f64> {
        match self {
            Nbt::Float(v) => Some(*v as f64),
            Nbt::Double(v) => Some(*v),
            other => other.as_int().map(|v| v as f64),
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Nbt::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_compound(&self) -> Option<&Compound> {
        match self {
            Nbt::Compound(c) => Some(c),
            _ => None,
        }
    }

    fn id(&self) -> u8 {
        match self {
            Nbt::Byte(_) => 1,
            Nbt::Short(_) => 2,
            Nbt::Int(_) => 3,
            Nbt::Long(_) => 4,
            Nbt::Float(_) => 5,
            Nbt::Double(_) => 6,
            Nbt::ByteArray(_) => 7,
            Nbt::String(_) => 8,
            Nbt::List(_) => 9,
            Nbt::Compound(_) => 10,
            Nbt::IntArray(_) => 11,
            Nbt::LongArray(_) => 12,
        }
    }

    /// Network form: the root tag has no name.
    pub fn write(&self, w: &mut Writer) {
        w.u8(self.id());
        self.payload(w);
    }

    /// File form: the root tag has an empty name.
    pub fn write_file(&self, w: &mut Writer) {
        w.u8(self.id()).i16(0);
        self.payload(w);
    }

    /// `None` stands for an absent tag.
    pub fn read(r: &mut Reader) -> Result<Option<Nbt>> {
        match r.u8()? {
            0 => Ok(None),
            id => Self::read_payload(id, r, 0).map(Some),
        }
    }

    pub fn read_file(r: &mut Reader) -> Result<Nbt> {
        let id = r.u8()?;
        read_string(r)?;
        Self::read_payload(id, r, 0)
    }

    fn payload(&self, w: &mut Writer) {
        match self {
            Nbt::Byte(v) => _ = w.u8(*v as u8),
            Nbt::Short(v) => _ = w.i16(*v),
            Nbt::Int(v) => _ = w.i32(*v),
            Nbt::Long(v) => _ = w.i64(*v),
            Nbt::Float(v) => _ = w.f32(*v),
            Nbt::Double(v) => _ = w.f64(*v),
            Nbt::ByteArray(v) => {
                w.i32(v.len() as i32);
                w.0.extend(v.iter().map(|b| *b as u8));
            }
            Nbt::String(v) => write_string(w, v),
            Nbt::List(v) => {
                // Lists hold one type. Mixed ones are stored as compounds with an empty key.
                let id = match v.first() {
                    None => 0,
                    Some(f) if v.iter().all(|e| e.id() == f.id()) => f.id(),
                    Some(_) => 10,
                };
                let mixed = v.iter().any(|e| e.id() != id);
                w.u8(id).i32(v.len() as i32);
                for e in v {
                    if mixed && e.id() != 10 {
                        w.u8(e.id()).i16(0);
                        e.payload(w);
                        w.u8(0);
                    } else {
                        e.payload(w);
                    }
                }
            }
            Nbt::Compound(c) => {
                for (k, v) in &c.0 {
                    w.u8(v.id());
                    write_string(w, k);
                    v.payload(w);
                }
                w.u8(0);
            }
            Nbt::IntArray(v) => {
                w.i32(v.len() as i32);
                v.iter().for_each(|i| _ = w.i32(*i));
            }
            Nbt::LongArray(v) => {
                w.i32(v.len() as i32);
                v.iter().for_each(|i| _ = w.i64(*i));
            }
        }
    }

    fn read_payload(id: u8, r: &mut Reader, depth: usize) -> Result<Nbt> {
        if depth > MAX_DEPTH {
            return Err(DecodeError("NBT nested too deeply"));
        }
        // Lengths are checked against the data that is left before anything is allocated.
        let len = |r: &mut Reader, size: usize| -> Result<usize> {
            let n = r.i32()?;
            if n < 0 || (n as usize).saturating_mul(size) > r.remaining().len() {
                return Err(DecodeError("bad NBT length"));
            }
            Ok(n as usize)
        };
        Ok(match id {
            1 => Nbt::Byte(r.u8()? as i8),
            2 => Nbt::Short(r.i16()?),
            3 => Nbt::Int(r.i32()?),
            4 => Nbt::Long(r.i64()?),
            5 => Nbt::Float(r.f32()?),
            6 => Nbt::Double(r.f64()?),
            7 => {
                let n = len(r, 1)?;
                Nbt::ByteArray(r.bytes(n)?.iter().map(|b| *b as i8).collect())
            }
            8 => Nbt::String(read_string(r)?),
            9 => {
                let kind = r.u8()?;
                if kind == 0 {
                    r.i32()?;
                    return Ok(Nbt::List(Vec::new()));
                }
                let n = len(r, 1)?;
                let mut v = Vec::with_capacity(n.min(1024));
                for _ in 0..n {
                    let mut e = Self::read_payload(kind, r, depth + 1)?;
                    if let Nbt::Compound(c) = &mut e
                        && c.0.len() == 1
                        && c.0[0].0.is_empty()
                    {
                        e = c.0.remove(0).1;
                    }
                    v.push(e);
                }
                Nbt::List(v)
            }
            10 => {
                let mut c = Compound::new();
                loop {
                    let kind = r.u8()?;
                    if kind == 0 {
                        break;
                    }
                    let key = read_string(r)?;
                    c.0.push((key, Self::read_payload(kind, r, depth + 1)?));
                }
                Nbt::Compound(c)
            }
            11 => {
                let n = len(r, 4)?;
                Nbt::IntArray((0..n).map(|_| r.i32()).collect::<Result<_>>()?)
            }
            12 => {
                let n = len(r, 8)?;
                Nbt::LongArray((0..n).map(|_| r.i64()).collect::<Result<_>>()?)
            }
            _ => return Err(DecodeError("unknown NBT tag")),
        })
    }
}

/// Java's "modified UTF-8": UTF-16 units encoded one by one, and zero as two bytes.
fn write_string(w: &mut Writer, s: &str) {
    let at = w.0.len();
    w.i16(0);
    if s.bytes().all(|b| b != 0 && b < 0x80) {
        w.bytes(s.as_bytes());
    } else {
        for u in s.encode_utf16() {
            match u {
                1..=0x7F => _ = w.u8(u as u8),
                0 | 0x80..=0x7FF => _ = w.u8(0xC0 | (u >> 6) as u8).u8(0x80 | (u & 0x3F) as u8),
                _ => {
                    w.u8(0xE0 | (u >> 12) as u8).u8(0x80 | (u >> 6 & 0x3F) as u8).u8(0x80 | (u & 0x3F) as u8);
                }
            }
        }
    }
    let len = w.0.len() - at - 2;
    debug_assert!(len <= u16::MAX as usize, "NBT text too long");
    w.0[at..at + 2].copy_from_slice(&(len as u16).to_be_bytes());
}

fn read_string(r: &mut Reader) -> Result<String> {
    let n = r.u16()? as usize;
    let raw = r.bytes(n)?;
    if raw.is_ascii() {
        return Ok(raw.iter().map(|b| *b as char).collect());
    }
    let bad = DecodeError("bad NBT text");
    let mut units = Vec::with_capacity(raw.len());
    let mut it = raw.iter().map(|b| *b as u16);
    let mut next = || it.next();
    while let Some(a) = next() {
        units.push(match a {
            0..=0x7F => a,
            0xC0..=0xDF => (a & 0x1F) << 6 | next().ok_or(bad.clone())? & 0x3F,
            0xE0..=0xEF => {
                let b = next().ok_or(bad.clone())?;
                (a & 0xF) << 12 | (b & 0x3F) << 6 | next().ok_or(bad.clone())? & 0x3F
            }
            _ => return Err(bad),
        });
    }
    Ok(String::from_utf16_lossy(&units))
}

impl Default for Nbt {
    fn default() -> Self {
        Nbt::Compound(Compound::new())
    }
}
