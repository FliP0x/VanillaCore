//! Packets on their way between players and the server, for plugins made for Paper that put something of theirs in between.
//! None of this is used unless one does. It goes over a connection of its own, so that it never waits for the world.

use std::collections::HashMap;
use std::io::{BufReader, BufWriter, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use crate::locked;

// What Java is told.
const OPEN: u8 = 0;
const IN: u8 = 1;
const OUT: u8 = 2;
/// The same, and it says when it is through with it.
const IN_ASK: u8 = 3;
const OUT_ASK: u8 = 4;
const STATE: u8 = 5;
const WHO: u8 = 6;
const CLOSE: u8 = 7;

/// Kinds of packets, as Java is told them.
pub const CONFIGURATION: u8 = 3;
pub const PLAY: u8 = 4;

/// Packets that may wait for Java before those who send them have to wait too.
const ROOM: usize = 1 << 14;
const LONGEST: usize = 16 << 20;
/// Java connects as soon as it has loaded its classes.
const START: Duration = Duration::from_secs(60);

/// What comes back for one connection.
#[derive(Debug)]
pub enum Back {
    /// From the player to the server.
    In(Vec<u8>),
    /// From the server to the player.
    Out(Vec<u8>),
    /// Everything up to the last question is through.
    Done,
    /// From now on all packets are wanted.
    Tap,
    Close,
}

type End = Box<dyn Fn(Back) + Send>;

pub struct Relay {
    to: SyncSender<Vec<u8>>,
    ends: Mutex<HashMap<u64, End>>,
    /// Whether connections go through Java from their first packet on: 0 no, 1 yes, 2 only until somebody is in the world.
    early: AtomicU8,
}

static RELAY: RwLock<Option<Arc<Relay>>> = RwLock::new(None);

/// The way through Java, if there is one.
pub fn relay() -> Option<Arc<Relay>> {
    RELAY.read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set(r: Option<Arc<Relay>>) {
    *RELAY.write().unwrap_or_else(|e| e.into_inner()) = r;
}

/// Waits for Java to connect. Gives what it has to know for that: where, and a word that nobody else on this computer knows.
pub fn listen() -> std::io::Result<String> {
    set(None);
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    l.set_nonblocking(true)?;
    // The seeds of a hash map are the only random numbers of the standard library, and good enough for a minute.
    let part = || std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), 0u8);
    let word = format!("{:016x}{:016x}", part(), part());
    let says = format!("{} {word}", l.local_addr()?.port());
    std::thread::Builder::new().name("relay".into()).spawn(move || {
        let start = Instant::now();
        while start.elapsed() < START {
            let Ok((mut s, _)) = l.accept() else {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            let mut got = vec![0; word.len()];
            let ready = s.set_nonblocking(false).and_then(|()| s.set_read_timeout(Some(Duration::from_secs(2)))).and_then(|()| s.read_exact(&mut got));
            if ready.is_err() || got != word.as_bytes() || s.set_read_timeout(None).is_err() || s.set_nodelay(true).is_err() {
                continue;
            }
            let Ok(write) = s.try_clone() else { return };
            let (to, from) = sync_channel(ROOM);
            let r = Arc::new(Relay { to, ends: Mutex::default(), early: AtomicU8::new(0) });
            if std::thread::Builder::new().name("relay out".into()).spawn(move || say(write, from)).is_err() {
                return;
            }
            set(Some(r.clone()));
            hear(s, &r);
            // Without Java, whoever is connected through it is gone, and everybody else goes on as before.
            set(None);
            for (_, end) in locked(&r.ends).drain() {
                end(Back::Close);
            }
            return;
        }
    })?;
    Ok(says)
}

fn say(s: std::net::TcpStream, from: Receiver<Vec<u8>>) {
    let mut w = BufWriter::with_capacity(1 << 16, s);
    while let Ok(m) = from.recv() {
        if w.write_all(&m).is_err() {
            return;
        }
        // What has piled up meanwhile goes along.
        while let Ok(m) = from.try_recv() {
            if w.write_all(&m).is_err() {
                return;
            }
        }
        if w.flush().is_err() {
            return;
        }
    }
}

fn hear(s: std::net::TcpStream, r: &Relay) {
    let mut s = BufReader::with_capacity(1 << 16, s);
    let mut head = [0; 13];
    while s.read_exact(&mut head).is_ok() {
        let n = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let who = u64::from_le_bytes(std::array::from_fn(|i| head[5 + i]));
        if !(9..LONGEST).contains(&n) {
            return;
        }
        let mut d = vec![0; n - 9];
        if s.read_exact(&mut d).is_err() {
            return;
        }
        let back = match head[4] {
            0 => {
                r.early.store(d.first().copied().unwrap_or(0), Relaxed);
                continue;
            }
            1 => Back::In(d),
            2 => Back::Out(d),
            3 => Back::Done,
            4 => Back::Tap,
            _ => Back::Close,
        };
        if let Some(end) = locked(&r.ends).get(&who) {
            end(back);
        }
    }
}

impl Relay {
    /// Whether plugins want to see connections from their first packet on.
    pub fn early(&self) -> bool {
        self.early.load(Relaxed) != 0
    }

    /// And whether that goes on once they are in the world.
    pub fn always(&self) -> bool {
        self.early.load(Relaxed) == 1
    }

    fn tell(&self, kind: u8, who: u64, d: &[u8]) {
        let mut m = Vec::with_capacity(13 + d.len());
        m.extend((9 + d.len() as u32).to_le_bytes());
        m.push(kind);
        m.extend(who.to_le_bytes());
        m.extend(d);
        _ = self.to.send(m);
    }

    /// A new connection. With `early`, all of it goes through Java, and else only once Java says so.
    pub fn open(&self, who: u64, from: &str, early: bool, end: End) {
        locked(&self.ends).insert(who, end);
        let mut d = vec![early as u8];
        d.extend(from.as_bytes());
        self.tell(OPEN, who, &d);
    }

    /// Who it is, once that is known.
    pub fn who(&self, who: u64, uuid: u128, name: &str) {
        self.tell(WHO, who, &[&uuid.to_be_bytes(), name.as_bytes()].concat());
    }

    pub fn state(&self, who: u64, state: u8) {
        self.tell(STATE, who, &[state]);
    }

    /// A packet from the player. With `ask`, there will be a `Back::Done`.
    pub fn come(&self, who: u64, packet: &[u8], ask: bool) {
        self.tell(if ask { IN_ASK } else { IN }, who, packet);
    }

    /// A packet for the player. An empty one with `ask` only finds out when all before it are through.
    pub fn go(&self, who: u64, packet: &[u8], ask: bool) {
        self.tell(if ask { OUT_ASK } else { OUT }, who, packet);
    }

    pub fn close(&self, who: u64) {
        locked(&self.ends).remove(&who);
        self.tell(CLOSE, who, &[]);
    }
}
