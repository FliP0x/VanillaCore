//! The talk with the login mod: this server proves who it is, then the player does.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rsa::pkcs8::EncodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPrivateKey};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use vs_net::{DecodeError, Reader, Result};
use vs_world::accounts::{Bytes32, Proof};

pub const CHANNEL: &str = "voxspire:login";
pub const VERSION: u8 = 2;

/// The key under which a client sends the secret for the encryption.
pub struct Lock {
    key: RsaPrivateKey,
    /// The public half as Java reads it.
    pub public: Vec<u8>,
}

impl Lock {
    fn new() -> rsa::Result<Self> {
        let key = RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048)?;
        let public = key.to_public_key().to_public_key_der().map_err(|e| rsa::Error::Pkcs8(e.into()))?.into_vec();
        Ok(Self { key, public })
    }

    /// Unlocks what `ServerboundKeyPacket` carries.
    pub fn open(&self, b: &[u8]) -> Option<[u8; 16]> {
        self.key.decrypt_blinded(&mut rsa::rand_core::OsRng, Pkcs1v15Encrypt, b).ok()?.try_into().ok()
    }
}

/// Always has a lock ready, and replaces it once somebody has used it. So a stolen lock opens hardly any old recording,
/// and nobody gets to ask one often enough to learn from how long its answers take.
pub struct Locks {
    now: Mutex<(Arc<Lock>, bool)>,
    used: Condvar,
}

impl Locks {
    pub fn new() -> rsa::Result<Arc<Self>> {
        let l = Arc::new(Self { now: Mutex::new((Arc::new(Lock::new()?), false)), used: Condvar::new() });
        let mine = l.clone();
        std::thread::spawn(move || {
            loop {
                let g = mine.now.lock().unwrap_or_else(|e| e.into_inner());
                drop(mine.used.wait_while(g, |n| !n.1));
                if let Ok(new) = Lock::new() {
                    *mine.now.lock().unwrap_or_else(|e| e.into_inner()) = (Arc::new(new), false);
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        Ok(l)
    }

    pub fn take(&self) -> Arc<Lock> {
        let mut n = self.now.lock().unwrap_or_else(|e| e.into_inner());
        n.1 = true;
        self.used.notify_one();
        n.0.clone()
    }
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
