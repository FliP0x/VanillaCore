//! The talk with the login mod: this server proves who it is, then the player does.

use curve25519_dalek::MontgomeryPoint;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use hmac::{Hmac, Mac as _};
use sha2::{Digest, Sha256};
use vs_math::random::{LegacyRandom, RandomSource};
use vs_net::{DecodeError, Reader, Result};
use vs_world::accounts::{Bytes32, Proof, random};

pub const CHANNEL: &str = "voxspire:login";
pub const VERSION: u8 = 2;

/// What `ClientboundKeyPacket` calls a server.
pub const SERVER: &str = "server";
/// How Java writes an X25519 key: this, then its 32 bytes.
const X25519: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00];

type Mac = Hmac<Sha256>;

/// This server's half of a key exchange, made for one connection.
pub struct Lock {
    secret: Bytes32,
    /// The public half as Java reads it.
    pub public: [u8; 44],
    pub salt: [u8; 8],
    /// Whether the client has to tell Mojang.
    pub mojang: bool,
}

/// The keys of a connection.
pub struct Keys {
    /// Key and start value for what the server sends, and for what the client sends.
    pub out: ([u8; 16], [u8; 16]),
    pub back: ([u8; 16], [u8; 16]),
    /// The name Mojang knows the connection by.
    pub connection: String,
}

fn mac(key: &Bytes32, parts: &[&[u8]]) -> Bytes32 {
    let mut m = Mac::new_from_slice(key).expect("any length will do");
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            m.update(b"+");
        }
        m.update(p);
    }
    m.finalize().into_bytes().into()
}

impl Lock {
    pub fn new(mojang: bool) -> Self {
        Self::with(random(), random(), mojang)
    }

    fn with(secret: Bytes32, salt: [u8; 8], mojang: bool) -> Self {
        let mut public = [0; 44];
        public[..12].copy_from_slice(&X25519);
        public[12..].copy_from_slice(&MontgomeryPoint::mul_base_clamped(secret).0);
        Self { secret, public, salt, mojang }
    }

    /// Works out the keys from the client's half. `None` if its signature shows that it saw something else.
    pub fn open(&self, theirs: &[u8], signature: &[u8], name: &str, protocol: i32) -> Option<Keys> {
        let point: Bytes32 = theirs.strip_prefix(&X25519)?.try_into().ok()?;
        let shared = MontgomeryPoint(point).mul_clamped(self.secret).0;
        // Java refuses keys that lead to nothing as well.
        if shared == [0; 32] {
            return None;
        }
        let mut salt = [0; 32];
        salt[..8].copy_from_slice(&self.salt);
        for (to, part) in salt[8..].chunks_exact_mut(8).zip([3195254534265565831i64, 8302438179253405948, 6794457759077931664]) {
            to.copy_from_slice(&part.to_be_bytes());
        }
        let base = Hkdf::<Sha256>::new(Some(&salt), &shared);
        let names = format!("a={SERVER};b={name}");
        let derive = |what: String| -> Bytes32 {
            let mut out = [0; 32];
            base.expand(what.as_bytes(), &mut out).expect("a short key");
            out
        };
        // A shorter key is the start of a longer one.
        let stream = |way: &str| -> [u8; 16] {
            let long = derive(format!("{way};{names};protocol={protocol}"));
            std::array::from_fn(|i| long[i])
        };
        let seen = mac(
            &derive(format!("verify;{names}")),
            &[&protocol.to_be_bytes(), &self.salt, &[if self.mojang { 1 } else { 2 }], SERVER.as_bytes(), &self.public, name.as_bytes(), theirs],
        );
        // Looks at every byte, so that the time it takes says nothing.
        if signature.len() != 32 || seen.iter().zip(signature).fold(0, |a, (x, y)| a | x ^ y) != 0 {
            return None;
        }
        let mut dice = LegacyRandom::new(seen.iter().fold(1i32, |a, b| a.wrapping_mul(31).wrapping_add(*b as i8 as i32)) as i64);
        let mut start = || -> [u8; 16] {
            let mut out = [0; 16];
            // As `java.util.Random.nextBytes`.
            out.chunks_exact_mut(4).for_each(|c| c.copy_from_slice(&dice.next_int().to_le_bytes()));
            out
        };
        let (out, back) = (start(), start());
        let connection = base32(&mac(&derive(format!("authenticate;{names}")), &[&self.public, theirs])[..25]);
        Some(Keys { out: (stream("a_to_b"), out), back: (stream("b_to_a"), back), connection })
    }
}

/// With digits first, as Java's `Base32` does it in its hexadecimal form.
fn base32(b: &[u8]) -> String {
    let digit = |i: usize| {
        let bits = (0..5).fold(0, |a, k| a << 1 | b[(i * 5 + k) / 8] >> (7 - (i * 5 + k) % 8) & 1);
        b"0123456789ABCDEFGHIJKLMNOPQRSTUV"[bits as usize] as char
    };
    (0..b.len() * 8 / 5).map(digit).collect()
}

/// What both sides saw of the connection. Signatures cover it, so they are worthless on any other connection.
pub fn transcript(lock: &[u8], challenge: &[u8], nonce: &Bytes32, server: &Bytes32) -> Bytes32 {
    let mut h = Sha256::new();
    h.update(b"Voxspire login 2\0");
    for part in [lock, challenge, nonce, server] {
        h.update((part.len() as u32).to_be_bytes());
        h.update(part);
    }
    h.finalize().into()
}

pub fn sign(secret: &Bytes32, seen: &Bytes32) -> [u8; 64] {
    SigningKey::from_bytes(secret).sign(&[b"server\0", &seen[..]].concat()).to_bytes()
}

pub fn public_of(secret: &Bytes32) -> Bytes32 {
    SigningKey::from_bytes(secret).verifying_key().to_bytes()
}

pub struct Answer {
    pub key: Bytes32,
    pub password: Bytes32,
    pub proof: Proof,
}

/// Reads the mod's answer, if its signature is right.
pub fn check(answer: &[u8], seen: &Bytes32, name: &str) -> Result<Answer> {
    const BAD: DecodeError = DecodeError("bad login answer");
    let body = answer.len().checked_sub(64).ok_or(BAD)?;
    let mut r = Reader::new(&answer[..body]);
    let (version, kind) = (r.u8()?, r.u8()?);
    let key: Bytes32 = r.bytes(32)?.try_into().map_err(|_| BAD)?;
    let password: Bytes32 = r.bytes(32)?.try_into().map_err(|_| BAD)?;
    let proof = match kind {
        1 => Proof::Invite(r.bytes(16)?.try_into().map_err(|_| BAD)?),
        2 => Proof::Token(r.bytes(32)?.try_into().map_err(|_| BAD)?),
        _ => return Err(BAD),
    };
    if version != VERSION || !r.is_empty() {
        return Err(BAD);
    }
    let signature = Signature::from_slice(&answer[body..]).map_err(|_| BAD)?;
    let text = [b"client\0", &seen[..], &answer[..body], name.as_bytes()].concat();
    // Strict: refuses the special keys for which one signature fits many texts.
    VerifyingKey::from_bytes(&key).and_then(|k| k.verify_strict(&text, &signature)).map_err(|_| BAD)?;
    Ok(Answer { key, password, proof })
}
