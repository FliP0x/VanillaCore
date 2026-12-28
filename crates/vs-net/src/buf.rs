use std::fmt;

/// Input from a client or file that does not follow the format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError(pub &'static str);

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for DecodeError {}

pub type Result<T> = std::result::Result<T, DecodeError>;

/// Appends values in Minecraft's network encoding.
#[derive(Default, Clone, Debug)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    /// Starts a packet with its id.
    pub fn packet(id: i32) -> Self {
        let mut w = Self(Vec::with_capacity(32));
        w.varint(id);
        w
    }

    pub fn bytes(&mut self, v: &[u8]) -> &mut Self {
        self.0.extend_from_slice(v);
        self
    }

    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }

    pub fn bool(&mut self, v: bool) -> &mut Self {
        self.u8(v as u8)
    }

    pub fn i16(&mut self, v: i16) -> &mut Self {
        self.bytes(&v.to_be_bytes())
    }

    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.bytes(&v.to_be_bytes())
    }

    pub fn i64(&mut self, v: i64) -> &mut Self {
        self.bytes(&v.to_be_bytes())
    }

    pub fn f32(&mut self, v: f32) -> &mut Self {
        self.bytes(&v.to_be_bytes())
    }

    pub fn f64(&mut self, v: f64) -> &mut Self {
        self.bytes(&v.to_be_bytes())
    }

    pub fn varint(&mut self, v: i32) -> &mut Self {
        self.varlong(v as u32 as i64)
    }

    pub fn varlong(&mut self, v: i64) -> &mut Self {
        let mut v = v as u64;
        while v >= 0x80 {
            self.0.push(v as u8 | 0x80);
            v >>= 7;
        }
        self.u8(v as u8)
    }

    pub fn str(&mut self, v: &str) -> &mut Self {
        self.varint(v.len() as i32).bytes(v.as_bytes())
    }

    pub fn uuid(&mut self, v: u128) -> &mut Self {
        self.bytes(&v.to_be_bytes())
    }

    /// A block position: 26 bits x, 26 bits z, 12 bits y.
    pub fn pos(&mut self, x: i32, y: i32, z: i32) -> &mut Self {
        let v = (x as i64 & 0x3FF_FFFF) << 38 | (z as i64 & 0x3FF_FFFF) << 12 | (y as i64 & 0xFFF);
        self.i64(v)
    }

    pub fn angle(&mut self, degrees: f32) -> &mut Self {
        self.u8((degrees * 256.0 / 360.0).floor() as i32 as u8)
    }

    /// The compact vector used for velocities.
    pub fn lp_vec3(&mut self, v: [f64; 3]) -> &mut Self {
        const LIMIT: f64 = 1.7179869183e10;
        let v = v.map(|c| if c.is_nan() { 0.0 } else { c.clamp(-LIMIT, LIMIT) });
        let longest = v.iter().fold(0.0f64, |a, c| a.max(c.abs()));
        if longest < 3.051944088384301e-5 {
            return self.u8(0);
        }
        let scale = longest.ceil() as i64;
        let partial = scale & 3 != scale;
        let pack = |c: f64| ((c / scale as f64 * 0.5 + 0.5) * 32766.0 + 0.5).floor() as i64;
        let marks = if partial { scale & 3 | 4 } else { scale };
        let all = marks | pack(v[0]) << 3 | pack(v[1]) << 18 | pack(v[2]) << 33;
        self.u8(all as u8).u8((all >> 8) as u8).i32((all >> 16) as i32);
        if partial {
            self.varint((scale >> 2) as i32);
        }
        self
    }
}

/// Reads values in Minecraft's network encoding.
#[derive(Clone, Debug)]
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self(data)
    }

    pub fn remaining(&self) -> &'a [u8] {
        self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n).ok_or(DecodeError("data ends too early"))?;
        self.0 = tail;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (head, tail) = self.0.split_first_chunk().ok_or(DecodeError("data ends too early"))?;
        self.0 = tail;
        Ok(*head)
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    pub fn bool(&mut self) -> Result<bool> {
        Ok(self.u8()? != 0)
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    pub fn i16(&mut self) -> Result<i16> {
        Ok(self.u16()? as i16)
    }

    pub fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    pub fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.array()?))
    }

    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_be_bytes(self.array()?))
    }

    pub fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_be_bytes(self.array()?))
    }

    pub fn uuid(&mut self) -> Result<u128> {
        Ok(u128::from_be_bytes(self.array()?))
    }

    pub fn varint(&mut self) -> Result<i32> {
        let mut v = 0u32;
        for shift in (0..35).step_by(7) {
            let b = self.u8()?;
            v |= ((b & 0x7F) as u32) << shift;
            if b & 0x80 == 0 {
                return Ok(v as i32);
            }
        }
        Err(DecodeError("varint too long"))
    }

    pub fn varlong(&mut self) -> Result<i64> {
        let mut v = 0u64;
        for shift in (0..70).step_by(7) {
            let b = self.u8()?;
            v |= ((b & 0x7F) as u64) << shift;
            if b & 0x80 == 0 {
                return Ok(v as i64);
            }
        }
        Err(DecodeError("varlong too long"))
    }

    /// A list length. Every element takes at least one byte, so longer claims are rejected.
    pub fn count(&mut self, max: usize) -> Result<usize> {
        let n = self.varint()?;
        if n < 0 || n as usize > max || n as usize > self.0.len() {
            return Err(DecodeError("list too long"));
        }
        Ok(n as usize)
    }

    /// Text of at most `max` UTF-16 units, the unit Java counts in.
    pub fn str(&mut self, max: usize) -> Result<&'a str> {
        let n = self.count(max * 3)?;
        let s = std::str::from_utf8(self.bytes(n)?).map_err(|_| DecodeError("text is not UTF-8"))?;
        if s.encode_utf16().count() > max {
            return Err(DecodeError("text too long"));
        }
        Ok(s)
    }

    pub fn pos(&mut self) -> Result<(i32, i32, i32)> {
        let v = self.i64()?;
        Ok(((v >> 38) as i32, (v << 52 >> 52) as i32, (v << 26 >> 38) as i32))
    }

    pub fn lp_vec3(&mut self) -> Result<[f64; 3]> {
        let low = self.u8()? as i64;
        if low == 0 {
            return Ok([0.0; 3]);
        }
        let mid = self.u8()? as i64;
        let all = (self.i32()? as u32 as i64) << 16 | mid << 8 | low;
        let mut scale = low & 3;
        if low & 4 != 0 {
            scale |= (self.varint()? as u32 as i64) << 2;
        }
        let unpack = |v: i64| ((v & 0x7FFF) as f64).min(32766.0) * 2.0 / 32766.0 - 1.0;
        Ok([3, 18, 33].map(|s| unpack(all >> s) * scale as f64))
    }
}
