//! Connections up to the point where a player enters the game, and moving packets after that.

use bytes::{Bytes, BytesMut};
use md5::{Digest, Md5};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::SyncSender;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use vs_data::ids::{configuration_in as cfg_in, configuration_out as cfg_out, login_in, login_out, status_in, status_out};
use vs_net::{DecodeError, Reader, Writer, frame};
use crate::login::{self, Lock};
use crate::mojang::Sessions;
use cfb8::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use vs_plugin::relay::{self, Back, Relay};
use vs_world::accounts::{Accounts, Welcome, random};
use vs_world::game::{Input, Sink};
use vs_world::members::{Members, Refusal};
use vs_world::player::{COMPRESSION, Profile, Settings};

use vs_world::PROTOCOL;
use vs_world::save::VERSION_NAME as VERSION;
/// Bits of the options that `ClientboundApplyOptionsPacket` and `ClientboundLoginFinishedPacket` switch on.
const ENCRYPTION: u8 = 1;
const COMPRESSED: u8 = 2;
/// Time to get from connecting to the game.
const LOGIN_TIME: Duration = Duration::from_secs(30);
/// How long a login waits for the world to be ready.
const STARTING: Duration = Duration::from_secs(12);
/// Connections that may be on their way into the game at once.
const MAX_LOGINS: usize = 128;
/// How long the last packets for somebody may take on their way through plugins.
const LAST_WORDS: Duration = Duration::from_secs(2);
/// Ticks of output a client may lag behind before it is dropped.
const MAX_BACKLOG: usize = 600;

/// How players show who they are.
pub enum Door {
    /// Not at all: every name is believed.
    Open,
    /// With an invite, and a key from then on.
    Invited(Arc<Accounts>),
    /// Mojang knows them.
    Mojang(Arc<Sessions>),
}

/// Packets prepared by Mojang's own code, because their content depends only on the game version.
pub struct Statics {
    pub door: Door,
    pub members: Arc<Members>,
    known_packs: Vec<u8>,
    features: Vec<u8>,
    pub recipes: Vec<u8>,
    registries_known: Vec<Vec<u8>>,
    registries_full: Vec<Vec<u8>>,
}

impl Statics {
    pub fn load(dir: &Path, members: Arc<Members>) -> io::Result<Self> {
        let read = |name: &str| -> io::Result<Vec<Vec<u8>>> {
            let all = vs_data::files::read(&dir.join(name))?;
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
        let base = dir.parent().unwrap_or(dir);
        let [known_packs, features, recipes] = read("packets.bin")?
            .try_into()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "packets.bin should hold three packets"))?;
        let registries_full = adapt(read("registries_full.bin")?, base);
        vs_world::paper::learn(&registries_full);
        Ok(Self {
            door: Door::Open,
            members,
            known_packs,
            features,
            recipes,
            registries_known: adapt(read("registries_known.bin")?, base),
            registries_full,
        })
    }
}

/// Puts what data packs change into the registries and tags that clients are told.
fn adapt(mut all: Vec<Vec<u8>>, root: &Path) -> Vec<Vec<u8>> {
    use vs_world::{packs::full, told};
    let d = vs_data::data();
    for p in &mut all {
        let mut r = Reader::new(p);
        let kind = r.varint().unwrap_or(-1);
        let mut entries = || -> vs_net::Result<Option<Vec<u8>>> {
            let list = r.str(1 << 15)?;
            let kind = list.trim_start_matches("minecraft:");
            if !matches!(kind, "dialog" | "enchantment") {
                return Ok(None);
            }
            let mut files = vs_data::files::all(root, kind).unwrap_or_default();
            files.retain(|f| f.0.contains(':'));
            files.sort_by(|a, b| a.0.cmp(&b.0));
            if files.is_empty() {
                return Ok(None);
            }
            let n = r.varint()?;
            let mut w = Writer::packet(cfg_out::REGISTRY_DATA);
            w.str(list).varint(n + files.len() as i32).bytes(r.remaining());
            for (name, path) in files {
                let j = vs_data::files::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
                w.str(&name).bool(true);
                told::json(&j).write(&mut w);
            }
            Ok(Some(w.0))
        };
        let new = match kind {
            cfg_out::REGISTRY_DATA => entries().ok().flatten(),
            cfg_out::UPDATE_TAGS if !d.changed.is_empty() => tags(&mut r).ok(),
            _ => None,
        };
        if let Some(n) = new {
            *p = n;
        }
    }
    return all;

    fn tags(r: &mut Reader) -> vs_net::Result<Vec<u8>> {
        let d = vs_data::data();
        let mut w = Writer::packet(cfg_out::UPDATE_TAGS);
        let n = r.count(1000)?;
        w.varint(n as i32);
        for _ in 0..n {
            let list = r.str(1 << 15)?.to_owned();
            let kind = list.trim_start_matches("minecraft:");
            let new = d.all_tags().find(|t| t.0 == kind && d.changed.iter().any(|c| c == kind)).map(|t| t.1);
            let mut old = Vec::new();
            for _ in 0..r.count(1 << 16)? {
                let name = r.str(1 << 15)?.to_owned();
                let ids = (0..r.count(1 << 16)?).map(|_| r.varint()).collect::<vs_net::Result<Vec<_>>>()?;
                old.push((name, ids));
            }
            if let Some(new) = new {
                old = new.iter().map(|(n, l)| (full(n), l.iter().map(|i| *i as i32).collect())).collect();
                old.sort();
            }
            w.str(&list).varint(old.len() as i32);
            for (name, ids) in old {
                w.str(&name).varint(ids.len() as i32);
                ids.iter().for_each(|i| _ = w.varint(*i));
            }
        }
        Ok(w.0)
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
    tap: Option<Tap>,
    /// Packets that came through while something was sent.
    early: std::collections::VecDeque<Bytes>,
}

/// The way of a connection through plugins that put something into it (`vs_plugin::relay`).
struct Tap {
    relay: Arc<Relay>,
    who: u64,
    back: mpsc::UnboundedReceiver<Back>,
    /// How often Java has not said yet that it is through.
    open: u32,
}

impl Tap {
    fn new(relay: Arc<Relay>, who: u64, from: &str, early: bool) -> Self {
        let (tx, back) = mpsc::unbounded_channel();
        relay.open(who, from, early, Box::new(move |b| _ = tx.send(b)));
        Self { relay, who, back, open: 0 }
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        self.relay.close(self.who);
    }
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
        Ok(self.next().await?.ok_or("client hung up")?)
    }

    /// The next packet, after all plugins have seen it.
    async fn next(&mut self) -> Result<Option<Bytes>, Error> {
        loop {
            let Some(tap) = &mut self.tap else { return self.input.next().await };
            if let Some(p) = self.early.pop_front() {
                return Ok(Some(p));
            }
            // How the next packet is to be read may depend on this one, so nothing is read ahead.
            let ready = tap.open == 0;
            let back = tokio::select! {
                biased;
                b = tap.back.recv() => b.unwrap_or(Back::Close),
                p = self.input.next(), if ready => {
                    let Some(p) = p? else { return Ok(None) };
                    tap.relay.come(tap.who, &p, true);
                    tap.open += 1;
                    continue;
                }
            };
            match back {
                Back::In(d) => return Ok(Some(d.into())),
                Back::Out(d) => self.write(&d).await?,
                Back::Done => tap.open = tap.open.saturating_sub(1),
                Back::Tap => {}
                Back::Close => return Err("a plugin ended it".into()),
            }
        }
    }

    async fn send(&mut self, w: &[u8]) -> Result<(), Error> {
        let Some(tap) = &mut self.tap else { return self.write(w).await };
        tap.relay.go(tap.who, w, true);
        tap.open += 1;
        // What comes in meanwhile is for later.
        let mut later = Vec::new();
        while let Some(tap) = self.tap.as_mut().filter(|t| t.open > 0) {
            match tap.back.recv().await.unwrap_or(Back::Close) {
                Back::Out(d) => self.write(&d).await?,
                Back::Done => tap.open -= 1,
                Back::In(d) => later.push(d),
                Back::Tap => {}
                Back::Close => return Err("a plugin ended it".into()),
            }
        }
        self.early.extend(later.into_iter().map(Bytes::from));
        Ok(())
    }

    async fn write(&mut self, w: &[u8]) -> Result<(), Error> {
        let framed = frame::encode(w, self.input.compressed.then_some(COMPRESSION));
        let mut out = framed.to_vec();
        if let Some(c) = &mut self.cipher {
            encrypt(c, &mut out);
        }
        self.write.write_all(&out).await?;
        Ok(())
    }

    /// Switches the encryption on, once the client is ready for it.
    async fn encrypt(&mut self, keys: &login::Keys) -> Result<(), Error> {
        let mut w = Writer::packet(login_out::APPLY_OPTIONS);
        self.send(&w.u8(ENCRYPTION).0).await?;
        if Reader::new(&self.expect().await?).varint()? != login_in::OPTIONS_APPLIED {
            return Err("expected the encryption to be switched on".into());
        }
        self.cipher = Some(Encryptor::new(&keys.out.0.into(), &keys.out.1.into()));
        let mut back = cfb8::Decryptor::<aes::Aes128>::new(&keys.back.0.into(), &keys.back.1.into());
        // What came along with the answer is already encrypted.
        for b in &mut self.input.data[..] {
            back.decrypt_block_mut(std::slice::from_mut(b).into());
        }
        self.input.cipher = Some(back);
        Ok(())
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
    let from = stream.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default();
    let (read, write) = stream.into_split();
    let input = Source { read, data: BytesMut::with_capacity(4096), compressed: false, cipher: None };
    let way = relay::relay();
    let tap = way.clone().filter(|r| r.early()).map(|r| Tap::new(r, id, &from, true));
    let early = tap.is_some();
    let mut wire = Wire { input, write, cipher: None, tap, early: Default::default() };
    let entered = tokio::time::timeout(LOGIN_TIME, enter(&mut wire, statics, online, max, &from)).await;
    let Some(profile) = entered.map_err(|_| "took too long to log in")?? else { return Ok(()) };
    // Others need not wait while a plugin shows them something.
    drop(turn);
    let mut settings = configure(&mut wire, statics).await?;
    let mut tap = wire.tap.or_else(|| way.map(|r| Tap::new(r, id, &from, false)));
    if let Some(t) = &tap {
        t.relay.who(id, profile.uuid, &profile.name);
        t.relay.state(id, relay::PLAY);
    }
    settings.address = from;

    let (tx, mut rx) = mpsc::channel::<Vec<frame::Outgoing>>(MAX_BACKLOG);
    // What comes back from plugins, and nothing once all of it has.
    let (through, mut back) = mpsc::channel::<Option<Vec<u8>>>(MAX_BACKLOG * 16);
    let tapped = Arc::new(AtomicBool::new(early && tap.as_ref().is_some_and(|t| t.relay.always())));
    let (mut write, mut cipher) = (wire.write, wire.cipher);
    let (relayed, on) = (tap.as_ref().map(|t| t.relay.clone()), tapped.clone());
    let writer = tokio::spawn(async move {
        let mut batch = Vec::new();
        let mut open = relayed.is_some();
        loop {
            batch.clear();
            tokio::select! {
                packets = rx.recv() => {
                    let Some(packets) = packets else { break };
                    match &relayed {
                        Some(r) if on.load(Ordering::Relaxed) => tokio::task::block_in_place(|| packets.iter().filter_map(|p| p.packet().ok()).for_each(|p| r.go(id, &p, false))),
                        // One write per tick instead of one per packet.
                        _ => packets.iter().for_each(|p| p.write(&mut batch, COMPRESSION)),
                    }
                }
                p = back.recv(), if open => {
                    let mut p = p;
                    while let Some(Some(d)) = p {
                        batch.extend_from_slice(&frame::encode(&d, Some(COMPRESSION)));
                        p = if batch.len() < 1 << 16 { back.try_recv().ok() } else { None };
                    }
                    open = !back.is_closed();
                }
            }
            if let Some(c) = &mut cipher {
                encrypt(c, &mut batch);
            }
            if !batch.is_empty() && write.write_all(&batch).await.is_err() {
                break;
            }
        }
        // The last words, like why somebody has to leave, may still be on their way through plugins.
        if let Some(r) = relayed.filter(|_| on.load(Ordering::Relaxed)) {
            r.go(id, &[], true);
            while let Ok(Some(Some(d))) = tokio::time::timeout(LAST_WORDS, back.recv()).await {
                let mut b = frame::encode(&d, Some(COMPRESSION)).to_vec();
                if let Some(c) = &mut cipher {
                    encrypt(c, &mut b);
                }
                if write.write_all(&b).await.is_err() {
                    break;
                }
            }
        }
        let _ = write.shutdown().await;
    });
    // The queue to the game is only full when the game is badly overloaded. Waiting there slows this client down.
    let put = |i| tokio::task::block_in_place(|| game.send(i)).map_err(|_| "the game has stopped");
    put(Input::Join { conn: id, profile, settings, sink: Box::new(Out(Some(tx))) })?;
    for data in wire.early {
        put(Input::Packet { conn: id, data })?;
    }
    let result = loop {
        tokio::select! {
            p = wire.input.next() => match p {
                Ok(Some(data)) => match &tap {
                    Some(t) if tapped.load(Ordering::Relaxed) => tokio::task::block_in_place(|| t.relay.come(id, &data, false)),
                    _ => put(Input::Packet { conn: id, data })?,
                },
                Ok(None) => break Ok(()),
                Err(e) => break Err(e),
            },
            b = async { tap.as_mut()?.back.recv().await }, if tap.is_some() => match b.unwrap_or(Back::Close) {
                Back::In(d) => put(Input::Packet { conn: id, data: d.into() })?,
                // Somebody who does not read what they get would otherwise fill the memory.
                Back::Out(d) => if through.try_send(Some(d)).is_err() { break Err("too far behind".into()) },
                Back::Done => _ = through.try_send(None),
                Back::Tap => tapped.store(true, Ordering::Relaxed),
                Back::Close if tapped.load(Ordering::Relaxed) => break Ok(()),
                Back::Close => tap = None,
            },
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

    fn is_behind(&self) -> bool {
        self.0.as_ref().is_some_and(|s| s.capacity() < MAX_BACKLOG / 2)
    }

    fn close(&mut self) {
        self.0 = None;
    }
}

/// Handles everything before the game. `None` means the client only wanted the server list entry.
async fn enter(wire: &mut Wire, statics: &Statics, online: usize, max: i32, from: &str) -> Result<Option<Profile>, Error> {
    let first = wire.expect().await?;
    let mut r = Reader::new(&first);
    if r.varint()? != 0 {
        return Err("expected a handshake".into());
    }
    let protocol = r.varint()?;
    r.str(1024)?;
    r.u16()?;
    match r.varint()? {
        1 => return status(wire, online, max, from).await.map(|()| None),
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
    let named = |name: String, operator| {
        // Somebody who has played here with a Mojang account is still the same player.
        let uuid = statics.members.named(&name).unwrap_or_else(|| offline_uuid(&name));
        Profile { uuid, name, properties: Vec::new(), operator }
    };
    let profile = match &statics.door {
        Door::Invited(a) => {
            let who = identify(wire, a, &name).await?;
            named(who.name, who.operator)
        }
        Door::Mojang(s) => {
            ask_mojang(wire, s.clone(), &statics.members, name).await?
        }
        Door::Open => {
            named(name, true)
        }
    };
    let mut w = Writer::packet(login_out::SETUP_COMPRESSION);
    w.varint(COMPRESSION as i32);
    wire.send(&w.0).await?;
    let mut w = Writer::packet(login_out::LOGIN_FINISHED);
    w.uuid(profile.uuid).str(&profile.name);
    profile.write_properties(&mut w);
    w.uuid(profile.uuid).u8(COMPRESSED);
    wire.send(&w.0).await?;
    if Reader::new(&wire.expect().await?).varint()? != login_in::LOGIN_ACKNOWLEDGED {
        return Err("expected the login to be acknowledged".into());
    }
    wire.input.compressed = true;
    if let Some(t) = &wire.tap {
        t.relay.who(t.who, profile.uuid, &profile.name);
        t.relay.state(t.who, relay::CONFIGURATION);
    }
    Ok(Some(profile))
}

/// What the client has to know before it sees the world. Plugins may hold on to the last packet of it for as long as somebody
/// looks at what they show, and until then they keep the client awake.
async fn configure(wire: &mut Wire, statics: &Statics) -> Result<Settings, Error> {
    let mut w = Writer::packet(cfg_out::CUSTOM_PAYLOAD);
    w.str("minecraft:brand").str("Voxspire");
    wire.send(&w.0).await?;
    wire.send(&statics.features).await?;
    wire.send(&statics.known_packs).await?;
    let mut settings = Settings::default();
    loop {
        let p = tokio::time::timeout(LOGIN_TIME, wire.expect()).await.map_err(|_| "took too long to log in")??;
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
            cfg_in::FINISH_CONFIGURATION => return Ok(settings),
            _ => {}
        }
    }
}

async fn refuse(wire: &mut Wire, text: &str) -> Error {
    turn_away(wire, serde_json::json!({ "text": text }), &text.replace('\n', " ")).await
}

/// With a text of the game's own, or any other.
async fn turn_away(wire: &mut Wire, text: serde_json::Value, why: &str) -> Error {
    let mut w = Writer::packet(login_out::LOGIN_DISCONNECT);
    w.str(&text.to_string());
    match wire.send(&w.0).await {
        Ok(()) => why.into(),
        Err(e) => e,
    }
}

/// Agrees on keys with the client. Nothing is encrypted yet.
async fn exchange(wire: &mut Wire, lock: &Lock, name: &str) -> Result<login::Keys, Error> {
    let mut w = Writer::packet(login_out::KEY);
    w.bytes(&lock.salt).str(login::SERVER).varint(lock.public.len() as i32).bytes(&lock.public).bool(lock.mojang);
    wire.send(&w.0).await?;
    let answer = wire.expect().await?;
    let mut r = Reader::new(&answer);
    if r.varint()? != login_in::KEY {
        return Err("expected the key for the encryption".into());
    }
    let n = r.count(512)?;
    let theirs = r.bytes(n)?;
    lock.open(theirs, r.remaining(), name, PROTOCOL).ok_or_else(|| "the encryption could not be set up".into())
}

/// Lets Mojang say whose account it is, and then the list of members whether they may join.
async fn ask_mojang(wire: &mut Wire, sessions: Arc<Sessions>, members: &Members, name: String) -> Result<Profile, Error> {
    let keys = exchange(wire, &Lock::new(true), &name).await?;
    let connection = keys.connection.clone();
    let asked = name.clone();
    let answer = tokio::task::spawn_blocking(move || sessions.owner(&asked, &connection)).await?;
    let game = |key: &str| serde_json::json!({ "translate": format!("multiplayer.disconnect.{key}") });
    let owner = match answer {
        Ok(Some(o)) => o,
        Ok(None) => return Err(turn_away(wire, game("unverified_username"), &format!("Mojang does not confirm that this is {name}")).await),
        Err(e) => return Err(turn_away(wire, game("authservers_down"), &format!("{name} could not be checked, because Mojang gave no answer: {e}")).await),
    };
    wire.encrypt(&keys).await?;
    let mut entry = members.admit(owner.id, &owner.name);
    // While the world is loading, nobody knows yet who has played in it.
    for _ in 0..STARTING.as_millis() / 100 {
        if entry != Err(Refusal::Starting) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        entry = members.admit(owner.id, &owner.name);
    }
    match entry {
        Ok(e) => Ok(Profile { uuid: e.uuid, name: owner.name, properties: owner.properties, operator: e.operator }),
        Err(Refusal::NotListed) => {
            let text = "You are not white-listed on this server yet.\nWhoever runs it can see now that you want to join. Try again once they have let you in.";
            Err(turn_away(wire, serde_json::json!({ "text": text }), &format!("{0} is not on the whitelist; to let them in: invite {0}, or as an operator: invite {0} op", owner.name)).await)
        },
        Err(Refusal::Starting) => Err(refuse(wire, "This server is still starting. Try again in a moment.").await),
        Err(Refusal::Broken(e)) => Err(refuse(wire, &e).await),
    }
}

/// Lets this server and the login mod prove to each other who they are.
async fn identify(wire: &mut Wire, accounts: &Accounts, name: &str) -> Result<Welcome, Error> {
    let lock = Lock::new(false);
    let keys = exchange(wire, &lock, name).await?;
    wire.encrypt(&keys).await?;

    let nonce: [u8; 32] = random();
    let seen = login::transcript(&lock.public, &lock.salt, &nonce, &accounts.public);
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

/// What plugins make of an entry in the list of servers, if any of them wants to. They have a second.
async fn ask_plugins(text: &serde_json::Value, online: usize, max: i32, from: &str) -> Option<Option<serde_json::Value>> {
    use vs_world::rare::{LOOKS, Look, Rare, on, some, vector};
    if !on(Rare::Ping) {
        return None;
    }
    let (answer, got) = std::sync::mpsc::sync_channel(1);
    let mut ev = some();
    ev.list = vec![text["description"].to_string(), text["version"]["name"].as_str().unwrap_or_default().into()];
    ev.number = online as f64;
    ev.to = Some(vector([max as f64, PROTOCOL as f64, 0.0]));
    ev.screen = from.into();
    LOOKS.lock().unwrap_or_else(|e| e.into_inner()).push(Look { ev, answer });
    let ev = tokio::task::spawn_blocking(move || got.recv_timeout(std::time::Duration::from_secs(1))).await.ok()?.ok()?;
    let Some(ev) = ev else { return Some(None) };
    let mut out = text.clone();
    if let Some(d) = ev.list.first().and_then(|d| serde_json::from_str(d).ok()) {
        out["description"] = d;
    }
    if let Some(n) = ev.list.get(1) {
        out["version"]["name"] = n.as_str().into();
    }
    // An icon and the names shown under the number of players.
    if let Some(i) = ev.list.get(2).filter(|i| !i.is_empty()) {
        out["favicon"] = i.as_str().into();
    }
    let to = ev.to?;
    if to.z != 0.0 {
        out.as_object_mut()?.remove("players");
        return Some(Some(out));
    }
    out["players"]["online"] = (ev.number as i64).into();
    out["players"]["max"] = (to.x as i64).into();
    out["version"]["protocol"] = (to.y as i64).into();
    let names: Vec<serde_json::Value> = ev.list.iter().skip(3).map(|n| serde_json::json!({ "name": n, "id": "00000000-0000-0000-0000-000000000000" })).collect();
    if !names.is_empty() {
        out["players"]["sample"] = names.into();
    }
    Some(Some(out))
}

async fn status(wire: &mut Wire, online: usize, max: i32, from: &str) -> Result<(), Error> {
    while let Some(p) = wire.next().await? {
        let mut r = Reader::new(&p);
        match r.varint()? {
            status_in::STATUS_REQUEST => {
                // Clients show the name of the version only if theirs is another one, so the description says it too.
                let mut text = serde_json::json!({
                    "description": { "text": format!("Voxspire {VERSION}") },
                    "favicon": include_str!("../icon.txt"),
                    "players": { "max": max, "online": online },
                    "version": { "name": format!("Voxspire {VERSION}"), "protocol": PROTOCOL },
                });
                match ask_plugins(&text, online, max, from).await {
                    Some(Some(t)) => text = t,
                    // A plugin does not want to be seen.
                    Some(None) => return Ok(()),
                    None => {}
                }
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
