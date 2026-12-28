//! Connections up to the point where a player enters the game, and moving packets after that.

use bytes::{Bytes, BytesMut};
use md5::{Digest, Md5};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::SyncSender;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use vs_data::ids::{configuration_in as cfg_in, configuration_out as cfg_out, login_in, login_out, status_in, status_out};
use vs_net::{DecodeError, Reader, Writer, frame};
use crate::login::{self, Locks};
use cfb8::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use vs_world::accounts::{Accounts, Welcome, random};
use vs_world::game::{Input, Sink};
use vs_world::player::{COMPRESSION, Profile, Settings};

const PROTOCOL: i32 = 777;
const VERSION: &str = "26.3";
/// Time to get from connecting to the game.
const LOGIN_TIME: Duration = Duration::from_secs(30);
/// Connections that may be on their way into the game at once.
const MAX_LOGINS: usize = 128;
/// Ticks of output a client may lag behind before it is dropped.
const MAX_BACKLOG: usize = 600;

/// Packets prepared by Mojang's own code, because their content depends only on the game version.
pub struct Statics {
    /// Who may join, unless anybody may.
    pub accounts: Option<(Arc<Accounts>, Arc<Locks>)>,
    known_packs: Vec<u8>,
    features: Vec<u8>,
    pub recipes: Vec<u8>,
    registries_known: Vec<Vec<u8>>,
    registries_full: Vec<Vec<u8>>,
}

impl Statics {
    pub fn load(dir: &Path) -> io::Result<Self> {
        let read = |name: &str| -> io::Result<Vec<Vec<u8>>> {
            let all = std::fs::read(dir.join(name))?;
            let mut rest = &all[..];
            let mut out = Vec::new();
            while let Some((len, tail)) = rest.split_first_chunk::<4>() {
                let bad = || io::Error::new(io::ErrorKind::InvalidData, format!("{name} is cut off"));
                let (packet, tail) = tail.split_at_checked(u32::from_be_bytes(*len) as usize).ok_or_else(bad)?;
                out.push(packet.to_vec());
                rest = tail;
            }
            Ok(out)
        };
        let [known_packs, features, recipes] = read("packets.bin")?
            .try_into()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "packets.bin should hold three packets"))?;
        Ok(Self {
            accounts: None,
            known_packs,
            features,
            recipes,
            registries_known: read("registries_known.bin")?,
            registries_full: read("registries_full.bin")?,
        })
    }
}

type Error = Box<dyn std::error::Error + Send + Sync>;

struct Source {
    read: OwnedReadHalf,
    data: BytesMut,
    compressed: bool,
    cipher: Option<cfb8::Decryptor<aes::Aes128>>,
}

struct Wire {
    input: Source,
    write: OwnedWriteHalf,
    cipher: Option<Encryptor>,
}

type Encryptor = cfb8::Encryptor<aes::Aes128>;

/// Encrypts in place, byte by byte, as the protocol wants it.
fn encrypt(c: &mut Encryptor, b: &mut [u8]) {
    for b in b {
        c.encrypt_block_mut(std::slice::from_mut(b).into());
    }
}

impl Source {
    /// The next packet, or `None` when the client hung up.
    async fn next(&mut self) -> Result<Option<Bytes>, Error> {
        loop {
            if let Some(p) = frame::decode(&mut self.data, self.compressed)? {
                return Ok(Some(p));
            }
            let old = self.data.len();
            if self.read.read_buf(&mut self.data).await? == 0 {
                return Ok(None);
            }
            if let Some(c) = &mut self.cipher {
                for b in &mut self.data[old..] {
                    c.decrypt_block_mut(std::slice::from_mut(b).into());
                }
            }
        }
    }

}

impl Wire {
    async fn expect(&mut self) -> Result<Bytes, Error> {
        Ok(self.input.next().await?.ok_or("client hung up")?)
    }

    async fn send(&mut self, w: &[u8]) -> Result<(), Error> {
        let framed = frame::encode(w, self.input.compressed.then_some(COMPRESSION));
        let mut out = framed.to_vec();
        if let Some(c) = &mut self.cipher {
            encrypt(c, &mut out);
        }
        self.write.write_all(&out).await?;
        Ok(())
    }

    fn encrypt(&mut self, secret: &[u8; 16]) {
        // The protocol uses the secret as the start value as well.
        self.cipher = Some(Encryptor::new(secret.into(), secret.into()));
        self.input.cipher = Some(cfb8::Decryptor::new(secret.into(), secret.into()));
        // Nothing may come before the encryption is on.
        self.input.data.clear();
    }

    /// The answer to a question for a mod, or `None` if the client does not know the question.
    async fn answer(&mut self, id: i32) -> Result<Option<Vec<u8>>, Error> {
        let p = self.expect().await?;
        let mut r = Reader::new(&p);
        if r.varint()? != login_in::CUSTOM_QUERY_ANSWER || r.varint()? != id {
            return Err("expected an answer to the login question".into());
        }
        Ok(if r.bool()? { Some(r.remaining().to_vec()) } else { None })
    }
}

pub async fn accept(listener: TcpListener, statics: Arc<Statics>, game: SyncSender<Input>, online: Arc<AtomicUsize>, max: i32) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let logging_in = Arc::new(tokio::sync::Semaphore::new(MAX_LOGINS));
    loop {
        let (stream, from) = match listener.accept().await {
            Ok(c) => c,
            Err(e) => {
                vs_world::warning!("could not accept a connection: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let Ok(turn) = logging_in.clone().try_acquire_owned() else { continue };
        let (statics, game, online) = (statics.clone(), game.clone(), online.clone());
        tokio::spawn(async move {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            if let Err(e) = serve(stream, id, &statics, &game, online.load(Ordering::Relaxed), max, turn).await {
                vs_world::warning!("connection from {from} ended: {e}");
            }
        });
    }
}

async fn serve(stream: TcpStream, id: u64, statics: &Statics, game: &SyncSender<Input>, online: usize, max: i32, turn: tokio::sync::OwnedSemaphorePermit) -> Result<(), Error> {
    stream.set_nodelay(true)?;
    let (read, write) = stream.into_split();
    let input = Source { read, data: BytesMut::with_capacity(4096), compressed: false, cipher: None };
    let mut wire = Wire { input, write, cipher: None };
    let entered = tokio::time::timeout(LOGIN_TIME, enter(&mut wire, statics, online, max)).await;
    let Some((profile, settings)) = entered.map_err(|_| "took too long to log in")?? else { return Ok(()) };
    drop(turn);

    let (tx, mut rx) = mpsc::channel::<Vec<frame::Outgoing>>(MAX_BACKLOG);
    let (mut write, mut cipher) = (wire.write, wire.cipher);
    let writer = tokio::spawn(async move {
        let mut batch = Vec::new();
        while let Some(packets) = rx.recv().await {
            // One write per tick instead of one per packet.
            batch.clear();
            packets.iter().for_each(|p| p.write(&mut batch, COMPRESSION));
            if let Some(c) = &mut cipher {
                encrypt(c, &mut batch);
            }
            if write.write_all(&batch).await.is_err() {
                break;
            }
        }
        let _ = write.shutdown().await;
    });
    // The queue to the game is only full when the game is badly overloaded. Waiting there slows this client down.
    let put = |i| tokio::task::block_in_place(|| game.send(i)).map_err(|_| "the game has stopped");
    put(Input::Join { conn: id, profile, settings, sink: Box::new(Out(Some(tx))) })?;
    let result = loop {
        match wire.input.next().await {
            Ok(Some(data)) => put(Input::Packet { conn: id, data })?,
            Ok(None) => break Ok(()),
            Err(e) => break Err(e),
        }
        if writer.is_finished() {
            break Ok(());
        }
    };
    put(Input::Leave { conn: id })?;
    result
}

struct Out(Option<mpsc::Sender<Vec<frame::Outgoing>>>);

impl Sink for Out {
    fn send(&mut self, packets: Vec<frame::Outgoing>) -> bool {
        self.0.as_ref().is_some_and(|s| s.try_send(packets).is_ok())
    }

    fn close(&mut self) {
        self.0 = None;
    }
}

/// Handles everything before the game. `None` means the client only wanted the server list entry.
async fn enter(wire: &mut Wire, statics: &Statics, online: usize, max: i32) -> Result<Option<(Profile, Settings)>, Error> {
    let first = wire.expect().await?;
    let mut r = Reader::new(&first);
    if r.varint()? != 0 {
        return Err("expected a handshake".into());
    }
    let protocol = r.varint()?;
    r.str(255)?;
    r.u16()?;
    match r.varint()? {
        1 => return status(wire, online, max).await.map(|()| None),
        2 => {}
        _ => return Err("unsupported handshake".into()),
    }
    if protocol != PROTOCOL {
        let mut w = Writer::packet(login_out::LOGIN_DISCONNECT);
        w.str(&serde_json::json!({ "text": format!("This server runs Minecraft {VERSION}") }).to_string());
        wire.send(&w.0).await?;
        return Err(format!("client speaks protocol {protocol}").into());
    }

    let hello = wire.expect().await?;
    let mut r = Reader::new(&hello);
    if r.varint()? != login_in::HELLO {
        return Err("expected a login".into());
    }
    let name = r.str(16)?.to_owned();
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(DecodeError("invalid player name").into());
    }
    let (name, operator) = match &statics.accounts {
        Some((a, locks)) => {
            let who = identify(wire, a, locks, &name).await?;
            (who.name, who.operator)
        }
        None => {
            let mut w = Writer::packet(login_out::LOGIN_COMPRESSION);
            w.varint(COMPRESSION as i32);
            wire.send(&w.0).await?;
            wire.input.compressed = true;
            (name, true)
        }
    };
    let profile = Profile { uuid: offline_uuid(&name), name, properties: Vec::new(), operator };
    let mut w = Writer::packet(login_out::LOGIN_FINISHED);
    w.uuid(profile.uuid).str(&profile.name);
    profile.write_properties(&mut w);
    w.uuid(profile.uuid);
    wire.send(&w.0).await?;
    if Reader::new(&wire.expect().await?).varint()? != login_in::LOGIN_ACKNOWLEDGED {
        return Err("expected the login to be acknowledged".into());
    }

    let mut w = Writer::packet(cfg_out::CUSTOM_PAYLOAD);
    w.str("minecraft:brand").str("Voxspire");
    wire.send(&w.0).await?;
    wire.send(&statics.features).await?;
    wire.send(&statics.known_packs).await?;
    let mut settings = Settings::default();
    loop {
        let p = wire.expect().await?;
        let mut r = Reader::new(&p);
        match r.varint()? {
            cfg_in::CLIENT_INFORMATION => settings = Settings::read(&mut r)?,
            cfg_in::SELECT_KNOWN_PACKS => {
                // The answer has the same layout as the offer, apart from the packet id.
                let mut offer = Reader::new(&statics.known_packs);
                offer.varint()?;
                let same = r.remaining() == offer.remaining();
                for p in if same { &statics.registries_known } else { &statics.registries_full } {
                    wire.send(p).await?;
                }
                wire.send(&Writer::packet(cfg_out::FINISH_CONFIGURATION).0).await?;
            }
            cfg_in::FINISH_CONFIGURATION => return Ok(Some((profile, settings))),
            _ => {}
        }
    }
}

async fn refuse(wire: &mut Wire, text: &str) -> Error {
    let mut w = Writer::packet(login_out::LOGIN_DISCONNECT);
    w.str(&serde_json::json!({ "text": text }).to_string());
    match wire.send(&w.0).await {
        Ok(()) => text.replace('\n', " ").into(),
        Err(e) => e,
    }
}

/// Switches the encryption on, then lets this server and the login mod prove to each other who they are.
async fn identify(wire: &mut Wire, accounts: &Accounts, locks: &Locks, name: &str) -> Result<Welcome, Error> {
    let lock = locks.take();
    let challenge: [u8; 16] = random();
    let mut w = Writer::packet(login_out::HELLO);
    // No question to Mojang: the last value.
    w.str("").varint(lock.public.len() as i32).bytes(&lock.public).varint(challenge.len() as i32).bytes(&challenge).bool(false);
    wire.send(&w.0).await?;
    let answer = wire.expect().await?;
    let mut r = Reader::new(&answer);
    if r.varint()? != login_in::KEY {
        return Err("expected the key for the encryption".into());
    }
    let n = r.count(512)?;
    let secret = lock.open(r.bytes(n)?);
    let n = r.count(512)?;
    let echo = lock.open(r.bytes(n)?);
    let secret = secret.filter(|_| echo == Some(challenge)).ok_or("the encryption could not be set up")?;
    wire.encrypt(&secret);
    let mut w = Writer::packet(login_out::LOGIN_COMPRESSION);
    w.varint(COMPRESSION as i32);
    wire.send(&w.0).await?;
    wire.input.compressed = true;

    let nonce: [u8; 32] = random();
    let seen = login::transcript(&lock.public, &challenge, &nonce, &accounts.public);
    let mut w = Writer::packet(login_out::CUSTOM_QUERY);
    w.varint(1).str(login::CHANNEL).u8(login::VERSION).u8(1).bytes(&accounts.public).bytes(&nonce).bytes(&login::sign(&accounts.secret, &seen));
    wire.send(&w.0).await?;
    let Some(answer) = wire.answer(1).await? else {
        return Err(refuse(wire, "This server needs an invite and the Voxspire Login mod.\nAsk whoever runs the server for both.").await);
    };
    let Ok(a) = login::check(&answer, &seen, name) else {
        return Err(refuse(wire, "Your login was not accepted. Is the Voxspire Login mod up to date?").await);
    };
    let who = match accounts.judge(name, &a.key, &a.password, a.proof) {
        Ok(who) => who,
        Err(why) => return Err(refuse(wire, &why).await),
    };
    let mut w = Writer::packet(login_out::CUSTOM_QUERY);
    w.varint(2).str(login::CHANNEL).u8(login::VERSION).u8(2).bytes(&who.token);
    wire.send(&w.0).await?;
    if wire.answer(2).await?.is_none() {
        return Err(refuse(wire, "The login mod could not store its key file.").await);
    }
    if let Err(why) = accounts.confirm(&who) {
        return Err(refuse(wire, &why).await);
    }
    Ok(who)
}

async fn status(wire: &mut Wire, online: usize, max: i32) -> Result<(), Error> {
    while let Some(p) = wire.input.next().await? {
        let mut r = Reader::new(&p);
        match r.varint()? {
            status_in::STATUS_REQUEST => {
                let text = serde_json::json!({
                    "description": { "text": "Voxspire" },
                    "favicon": include_str!("../icon.txt"),
                    "players": { "max": max, "online": online },
                    "version": { "name": VERSION, "protocol": PROTOCOL },
                });
                let mut w = Writer::packet(status_out::STATUS_RESPONSE);
                w.str(&text.to_string());
                wire.send(&w.0).await?;
            }
            status_in::PING_REQUEST => {
                let mut w = Writer::packet(status_out::PONG_RESPONSE);
                w.i64(r.i64()?);
                wire.send(&w.0).await?;
                return Ok(());
            }
            _ => return Err("unexpected status packet".into()),
        }
    }
    Ok(())
}

/// The id Vanilla gives a player without authentication: a name-based UUID, version 3.
fn offline_uuid(name: &str) -> u128 {
    let hash: [u8; 16] = Md5::digest(format!("OfflinePlayer:{name}")).into();
    u128::from_be_bytes(hash) & !(0xF << 76) & !(0x3 << 62) | 0x3 << 76 | 0x2 << 62
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AES-128 in CFB8 mode, from NIST SP 800-38A.
    #[test]
    fn encryption_matches_the_standard() {
        let hex = |s: &str| -> Vec<u8> { (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect() };
        let (key, iv) = (hex("2b7e151628aed2a6abf7158809cf4f3c"), hex("000102030405060708090a0b0c0d0e0f"));
        let mut text = hex("6bc1bee22e409f96e93d7e117393172aae2d");
        encrypt(&mut Encryptor::new_from_slices(&key, &iv).unwrap(), &mut text);
        assert_eq!(text, hex("3b79424c9c0dd436bace9e0ed4586a4f32b9"));
    }
}
