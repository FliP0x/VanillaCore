//! Packet framing: length prefix and optional compression.

use crate::{DecodeError, Reader, Result, Writer};
use bytes::{Bytes, BytesMut};
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use std::cell::RefCell;

const MAX_FRAME: usize = (1 << 21) - 1;
const MAX_PACKET: usize = 8 << 20;

thread_local! {
    // Setting up a compressor costs more than compressing a small packet, so each thread keeps one.
    static COMPRESS: RefCell<Compress> = RefCell::new(Compress::new(Compression::new(4), true));
    static DECOMPRESS: RefCell<Decompress> = RefCell::new(Decompress::new(true));
}

/// A packet on its way to one connection.
#[derive(Clone, Debug)]
pub enum Outgoing {
    /// The bytes for the wire.
    Framed(Bytes),
    /// Still to be compressed, which is left to the thread of the connection.
    Plain(Vec<u8>),
}

impl Outgoing {
    /// For a packet that goes to a single player.
    pub fn new(packet: Vec<u8>, threshold: usize) -> Self {
        if packet.len() < threshold { Self::Framed(encode(&packet, Some(threshold))) } else { Self::Plain(packet) }
    }

    /// The packet itself.
    pub fn packet(&self) -> Result<Bytes> {
        match self {
            Self::Framed(b) => decode(&mut BytesMut::from(&b[..]), true)?.ok_or(DecodeError("half a packet")),
            Self::Plain(p) => Ok(Bytes::from(p.clone())),
        }
    }

    pub fn write(&self, out: &mut Vec<u8>, threshold: usize) {
        match self {
            Self::Framed(b) => out.extend_from_slice(b),
            Self::Plain(p) => out.extend_from_slice(&encode(p, Some(threshold))),
        }
    }
}

impl From<Bytes> for Outgoing {
    fn from(b: Bytes) -> Self {
        Self::Framed(b)
    }
}

/// Turns a packet into the bytes for the wire. The result can be shared between all receivers.
/// With `threshold`, packets at least that long are compressed.
pub fn encode(packet: &[u8], threshold: Option<usize>) -> Bytes {
    let mut body = Writer(Vec::with_capacity(packet.len().min(4096) + 8));
    match threshold {
        None => _ = body.bytes(packet),
        Some(t) if packet.len() < t => _ = body.varint(0).bytes(packet),
        Some(_) => {
            body.varint(packet.len() as i32);
            COMPRESS.with_borrow_mut(|c| {
                c.reset();
                body.0.reserve(packet.len() / 2 + 64);
                loop {
                    let done = c.total_in() as usize;
                    match c.compress_vec(&packet[done..], &mut body.0, FlushCompress::Finish) {
                        Ok(Status::StreamEnd) => break,
                        // Out of room: grow and continue.
                        Ok(_) => body.0.reserve(body.0.len().max(256)),
                        Err(e) => unreachable!("compressing into memory cannot fail: {e}"),
                    }
                }
            });
        }
    }
    let mut out = Writer(Vec::with_capacity(body.0.len() + 3));
    out.varint(body.0.len() as i32).bytes(&body.0);
    Bytes::from(out.0)
}

/// Takes the next complete packet from `input`, or `None` if more data is needed.
pub fn decode(input: &mut BytesMut, compressed: bool) -> Result<Option<Bytes>> {
    let mut len = 0usize;
    let mut head = 0;
    loop {
        let Some(b) = input.get(head) else { return Ok(None) };
        len |= ((b & 0x7F) as usize) << (7 * head);
        head += 1;
        if b & 0x80 == 0 {
            break;
        }
        if head == 3 {
            return Err(DecodeError("frame length too long"));
        }
    }
    debug_assert!(len <= MAX_FRAME);
    if input.len() < head + len {
        return Ok(None);
    }
    let _ = input.split_to(head);
    let body = input.split_to(len).freeze();
    if !compressed {
        return Ok(Some(body));
    }
    let mut r = Reader::new(&body);
    let size = r.varint()?;
    let rest = r.remaining();
    if size == 0 {
        return Ok(Some(body.slice(body.len() - rest.len()..)));
    }
    if size < 0 || size as usize > MAX_PACKET {
        return Err(DecodeError("packet too large"));
    }
    let mut out = Vec::with_capacity(size as usize);
    DECOMPRESS.with_borrow_mut(|d| {
        d.reset(true);
        // Capacity is fixed, so a client cannot make us unpack more than it announced.
        match d.decompress_vec(rest, &mut out, FlushDecompress::Finish) {
            Ok(Status::StreamEnd) if out.len() == size as usize => Ok(()),
            _ => Err(DecodeError("bad compressed packet")),
        }
    })?;
    Ok(Some(Bytes::from(out)))
}
