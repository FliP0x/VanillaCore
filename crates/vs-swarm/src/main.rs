//! Many players at once for load tests, on any server for this version of the game that needs no Mojang account.
//!
//! `vs-swarm ADDRESS VIEW` reads orders, one on each line:
//! - `add COUNT PREFIX JOB X Z RADIUS`: players PREFIX0, PREFIX1, … join. They stand still until they start.
//! - `go`: everybody starts working around X and Z, once the server has moved them there.
//! - `stats`: one line about the time since the last `stats`.
//!
//! Jobs: `idle`, `walk`, `build` (places and breaks blocks), `fight` (walks and hits what is near), `drop` (walks and
//! throws items away), `fly` (30 blocks a second in a straight line).

use bytes::BytesMut;
use std::collections::HashMap;
use std::io::BufRead;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use vs_data::ids::{configuration_in as cfg_in, configuration_out as cfg_out, entity, login_in, login_out, play_in, play_out};
use vs_net::{Reader, Writer, frame};

type Error = Box<dyn std::error::Error + Send + Sync>;
const PROTOCOL: i32 = 779;

#[derive(Default)]
struct Shared {
    go: AtomicBool,
    online: AtomicU64,
    bytes: AtomicU64,
    packets: AtomicU64,
    /// How many packets of each kind came in the game, and their uncompressed size.
    kinds: std::sync::Mutex<std::collections::BTreeMap<i32, (u64, u64)>>,
    chunks: AtomicU64,
    /// Times the server put a player back, after the start.
    corrected: AtomicU64,
    /// Game time and when it arrived, for each player.
    clocks: Mutex<HashMap<usize, Clock>>,
    failures: Mutex<Vec<String>>,
}

#[derive(Clone, Copy)]
struct Clock {
    first: (i64, Instant),
    last: (i64, Instant),
    /// The longest wait for 20 ticks.
    gap: Duration,
}

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Idle,
    Walk,
    Build,
    Fight,
    Drop,
    Fly,
}

struct Bot {
    n: usize,
    name: String,
    job: Job,
    home: (f64, f64),
    radius: f64,
    view: u8,
    shared: Arc<Shared>,
    out: Vec<u8>,
    threshold: Option<usize>,
    /// Agreed on, but not in use until the login is done.
    compression: Option<usize>,
    pos: Option<[f64; 3]>,
    goal: (f64, f64),
    yaw: f32,
    ticks: u64,
    sequence: i32,
    placed: Option<(i32, i32, i32)>,
    /// Where things were when they came into sight or were last seen exactly.
    seen: HashMap<i32, [f64; 3]>,
    dice: u64,
    /// Whether to report the login, for finding out why a server refuses.
    talkative: bool,
}

fn main() -> Result<(), Error> {
    let mut args = std::env::args().skip(1);
    let address = args.next().ok_or("needs an address")?;
    let view: u8 = args.next().ok_or("needs a view distance")?.parse()?;
    let threads = std::env::var("SWARM_THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or(6);
    let run = tokio::runtime::Builder::new_multi_thread().worker_threads(threads).enable_all().build()?;
    let shared = Arc::new(Shared::default());
    let mut count = 0;
    let mut since = Instant::now();
    println!("ready");
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let w: Vec<&str> = line.split_whitespace().collect();
        match w.first().copied() {
            Some("add") if w.len() == 7 => {
                let job = match w[3] {
                    "walk" => Job::Walk,
                    "build" => Job::Build,
                    "fight" => Job::Fight,
                    "drop" => Job::Drop,
                    "fly" => Job::Fly,
                    _ => Job::Idle,
                };
                let home = (w[4].parse()?, w[5].parse()?);
                for i in 0..w[1].parse::<usize>()? {
                    let name = format!("{}{i}", w[2]);
                    let bot = Bot {
                        n: count,
                        job,
                        home,
                        radius: w[6].parse()?,
                        view,
                        shared: shared.clone(),
                        out: Vec::new(),
                        threshold: None,
                        compression: None,
                        pos: None,
                        goal: home,
                        yaw: 0.0,
                        ticks: 0,
                        sequence: 0,
                        placed: None,
                        seen: HashMap::new(),
                        dice: 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(count as u64 + 1),
                        name,
                        talkative: std::env::var_os("SWARM_LOG").is_some(),
                    };
                    let (address, shared) = (address.clone(), shared.clone());
                    let wait = Duration::from_millis(40 * i as u64);
                    run.spawn(async move {
                        tokio::time::sleep(wait).await;
                        let name = bot.name.clone();
                        let joined = Arc::new(AtomicBool::new(false));
                        let end = bot.live(&address, joined.clone()).await;
                        if joined.load(Relaxed) {
                            shared.online.fetch_sub(1, Relaxed);
                        }
                        let why = end.err().map_or("the server hung up".into(), |e| e.to_string());
                        shared.failures.lock().unwrap().push(format!("{name}: {why}"));
                    });
                    count += 1;
                }
                println!("ok");
            }
            Some("go") => {
                shared.go.store(true, Relaxed);
                println!("ok");
            }
            Some("stats") => {
                let mut rates = Vec::new();
                let mut gap = Duration::ZERO;
                for c in shared.clocks.lock().unwrap().values_mut() {
                    let t = c.last.1.duration_since(c.first.1).as_secs_f64();
                    if t > 0.0 {
                        rates.push((c.last.0 - c.first.0) as f64 / t);
                    }
                    gap = gap.max(c.gap).max(c.last.1.elapsed());
                    c.first = c.last;
                    c.gap = Duration::ZERO;
                }
                rates.sort_by(f64::total_cmp);
                let failures = shared.failures.lock().unwrap();
                let kinds = std::mem::take(&mut *shared.kinds.lock().unwrap());
                let kinds: Vec<_> = kinds.into_iter().map(|(k, (n, b))| [k as u64, n, b]).collect();
                println!(
                    r#"{{"online":{},"seconds":{:.1},"tps":{:.2},"longest_20_ticks":{:.2},"megabytes":{:.1},"packets":{},"chunks":{},"corrected":{},"failed":{},"failure":{:?},"kinds":{:?}}}"#,
                    shared.online.load(Relaxed),
                    since.elapsed().as_secs_f64(),
                    rates.get(rates.len() / 2).copied().unwrap_or(0.0),
                    gap.as_secs_f64(),
                    shared.bytes.swap(0, Relaxed) as f64 / 1e6,
                    shared.packets.swap(0, Relaxed),
                    shared.chunks.swap(0, Relaxed),
                    shared.corrected.swap(0, Relaxed),
                    failures.len(),
                    failures.first().cloned().unwrap_or_default(),
                    kinds,
                );
                since = Instant::now();
            }
            _ => println!("unknown order"),
        }
    }
    Ok(())
}

impl Bot {
    fn send(&mut self, w: &Writer) {
        self.out.extend_from_slice(&frame::encode(&w.0, self.threshold));
    }

    fn random(&mut self) -> f64 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 7;
        self.dice ^= self.dice << 17;
        (self.dice >> 11) as f64 / (1u64 << 53) as f64
    }

    async fn live(mut self, address: &str, joined: Arc<AtomicBool>) -> Result<(), Error> {
        let mut stream = TcpStream::connect(address).await?;
        stream.set_nodelay(true)?;
        let mut w = Writer::packet(0);
        w.varint(PROTOCOL).str("localhost").bytes(&25565u16.to_be_bytes()).varint(2);
        self.send(&w);
        let mut w = Writer::packet(login_in::HELLO);
        w.str(&self.name).uuid(self.n as u128 + 1);
        self.send(&w);
        let mut data = BytesMut::with_capacity(1 << 16);
        // 0 while logging in, 1 while the server sends its settings, 2 in the game.
        let mut stage = 0;
        let mut clock = tokio::time::interval(Duration::from_millis(50));
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            if !self.out.is_empty() {
                stream.write_all(&self.out).await?;
                self.out.clear();
            }
            tokio::select! {
                n = stream.read_buf(&mut data) => {
                    let n = n?;
                    if n == 0 {
                        return Ok(());
                    }
                    self.shared.bytes.fetch_add(n as u64, Relaxed);
                    while let Some(p) = frame::decode(&mut data, self.threshold.is_some())? {
                        self.shared.packets.fetch_add(1, Relaxed);
                        let mut r = Reader::new(&p);
                        let kind = r.varint()?;
                        if stage == 2 {
                            let mut all = self.shared.kinds.lock().unwrap();
                            let k = all.entry(kind).or_default();
                            *k = (k.0 + 1, k.1 + p.len() as u64);
                        }
                        if stage < 2 && self.talkative {
                            eprintln!("{} stage {stage} packet {kind}: {}", self.name, told(&r));
                        }
                        match stage {
                            0 => self.login(kind, &mut r, &mut stage)?,
                            1 => {
                                self.configure(kind, &mut r, &mut stage)?;
                                if stage == 2 {
                                    joined.store(true, Relaxed);
                                    self.shared.online.fetch_add(1, Relaxed);
                                }
                            }
                            _ => self.hear(kind, &mut r)?,
                        }
                    }
                }
                _ = clock.tick(), if stage == 2 => self.act(),
            }
        }
    }

    fn login(&mut self, kind: i32, r: &mut Reader, stage: &mut i32) -> Result<(), Error> {
        match kind {
            login_out::SETUP_COMPRESSION => self.compression = Some(r.varint()? as usize),
            login_out::LOGIN_FINISHED => {
                self.send(&Writer::packet(login_in::LOGIN_ACKNOWLEDGED));
                self.threshold = self.compression;
                let mut w = Writer::packet(cfg_in::CLIENT_INFORMATION);
                w.str("en_us").u8(self.view).varint(0).bool(true).u8(127).varint(1).bool(false).bool(true).varint(0);
                self.send(&w);
                *stage = 1;
            }
            login_out::LOGIN_DISCONNECT => return Err(format!("refused: {}", r.str(32767)?).into()),
            login_out::KEY => return Err("the server wants a Mojang login".into()),
            login_out::CUSTOM_QUERY => {
                let mut w = Writer::packet(login_in::CUSTOM_QUERY_ANSWER);
                w.varint(r.varint()?).bool(false);
                self.send(&w);
            }
            _ => {}
        }
        Ok(())
    }

    fn configure(&mut self, kind: i32, r: &mut Reader, stage: &mut i32) -> Result<(), Error> {
        match kind {
            cfg_out::SELECT_KNOWN_PACKS => {
                let mut w = Writer::packet(cfg_in::SELECT_KNOWN_PACKS);
                w.bytes(r.remaining());
                self.send(&w);
            }
            cfg_out::KEEP_ALIVE => {
                let mut w = Writer::packet(cfg_in::KEEP_ALIVE);
                w.i64(r.i64()?);
                self.send(&w);
            }
            cfg_out::PING => {
                let mut w = Writer::packet(cfg_in::PONG);
                w.i32(r.i32()?);
                self.send(&w);
            }
            cfg_out::DISCONNECT => return Err(told(r).into()),
            cfg_out::FINISH_CONFIGURATION => {
                self.send(&Writer::packet(cfg_in::FINISH_CONFIGURATION));
                *stage = 2;
            }
            _ => {}
        }
        Ok(())
    }

    fn hear(&mut self, kind: i32, r: &mut Reader) -> Result<(), Error> {
        match kind {
            play_out::KEEP_ALIVE => {
                let mut w = Writer::packet(play_in::KEEP_ALIVE);
                w.i64(r.i64()?);
                self.send(&w);
            }
            play_out::PING => {
                let mut w = Writer::packet(play_in::PONG);
                w.i32(r.i32()?);
                self.send(&w);
            }
            play_out::LEVEL_CHUNK_WITH_LIGHT => _ = self.shared.chunks.fetch_add(1, Relaxed),
            play_out::CHUNK_BATCH_FINISHED => {
                let mut w = Writer::packet(play_in::CHUNK_BATCH_RECEIVED);
                w.f32(20.0);
                self.send(&w);
            }
            play_out::PLAYER_POSITION => {
                let id = r.varint()?;
                let mut to = [r.f64()?, r.f64()?, r.f64()?];
                for _ in 0..3 {
                    r.f64()?;
                }
                let (yaw, _) = (r.f32()?, r.f32()?);
                let flags = r.i32()?;
                if let Some(p) = self.pos {
                    (0..3).filter(|i| flags & 1 << i != 0).for_each(|i| to[i] += p[i]);
                    if self.shared.go.load(Relaxed) {
                        self.shared.corrected.fetch_add(1, Relaxed);
                    }
                } else {
                    self.send(&Writer::packet(play_in::PLAYER_LOADED));
                }
                self.pos = Some(to);
                self.goal = (to[0], to[2]);
                self.yaw = yaw;
                let mut w = Writer::packet(play_in::ACCEPT_TELEPORTATION);
                // The answer names the place since 26.3.
                w.varint(id);
                w.f64(to[0]).f64(to[1]).f64(to[2]).f32(yaw).f32(0.0);
                self.send(&w);
            }
            play_out::SET_TIME => {
                let now = (r.i64()?, Instant::now());
                let mut all = self.shared.clocks.lock().unwrap();
                let c = all.entry(self.n).or_insert(Clock { first: now, last: now, gap: Duration::ZERO });
                if now.0 > c.last.0 {
                    c.gap = c.gap.max((now.1 - c.last.1).mul_f64(20.0 / (now.0 - c.last.0) as f64));
                    c.last = now;
                }
            }
            play_out::ADD_ENTITY if self.job == Job::Fight => {
                let id = r.varint()?;
                r.uuid()?;
                // Servers throw out whoever hits these.
                if [entity::ITEM, entity::EXPERIENCE_ORB, entity::ARROW].contains(&(r.varint()? as u16)) {
                    return Ok(());
                }
                self.seen.insert(id, [r.f64()?, r.f64()?, r.f64()?]);
            }
            play_out::ENTITY_POSITION_SYNC if self.job == Job::Fight => {
                let id = r.varint()?;
                // How many steps it took to get there. Our server never tells any.
                r.varint()?;
                if let Some(e) = self.seen.get_mut(&id) {
                    *e = [r.f64()?, r.f64()?, r.f64()?];
                }
            }
            play_out::REMOVE_ENTITIES if self.job == Job::Fight => {
                for _ in 0..r.varint()? {
                    self.seen.remove(&r.varint()?);
                }
            }
            play_out::SET_HEALTH if r.f32()? <= 0.0 => {
                let mut w = Writer::packet(play_in::CLIENT_COMMAND);
                w.varint(0);
                self.send(&w);
            }
            play_out::RESPAWN => self.pos = None,
            play_out::DISCONNECT => return Err(told(r).into()),
            _ => {}
        }
        Ok(())
    }

    /// What a client does in every tick.
    fn act(&mut self) {
        let Some(mut p) = self.pos else { return };
        self.ticks += 1;
        let away = (p[0] - self.home.0).hypot(p[2] - self.home.1);
        // Not before the server has brought the player to the place of work.
        let working = self.shared.go.load(Relaxed) && (self.job == Job::Fly || away < self.radius + 40.0);
        if working {
            match self.job {
                Job::Idle | Job::Build => {}
                Job::Fly => {
                    let a = self.n as f64 * 2.399963;
                    p[0] += 1.5 * a.cos();
                    p[2] += 1.5 * a.sin();
                }
                _ => self.walk(&mut p),
            }
            self.pos = Some(p);
            match self.job {
                Job::Build if self.ticks % 4 == 0 => self.build(p),
                Job::Fight if self.ticks % 12 == 0 => self.hit(p),
                Job::Drop if self.ticks % 2 == 0 => {
                    // A slot holds 64 blocks. Then comes the next one.
                    if self.ticks % 128 == 0 {
                        let mut w = Writer::packet(play_in::SET_CARRIED_ITEM);
                        w.i16((self.ticks / 128 % 9) as i16);
                        self.send(&w);
                    }
                    let mut w = Writer::packet(play_in::PLAYER_ACTION);
                    w.varint(5).pos(0, 0, 0).u8(0).varint(0);
                    self.send(&w);
                }
                _ => {}
            }
        }
        if self.job == Job::Fly && self.ticks == 1 {
            let mut w = Writer::packet(play_in::PLAYER_ABILITIES);
            w.u8(2);
            self.send(&w);
        }
        if working && self.job != Job::Idle {
            let mut w = Writer::packet(play_in::MOVE_PLAYER_POS_ROT);
            w.f64(p[0]).f64(p[1]).f64(p[2]).f32(self.yaw).f32(20.0).u8((self.job != Job::Fly) as u8);
            self.send(&w);
        } else if self.ticks % 20 == 0 {
            let mut w = Writer::packet(play_in::MOVE_PLAYER_POS);
            w.f64(p[0]).f64(p[1]).f64(p[2]).u8(1);
            self.send(&w);
        }
        self.send(&Writer::packet(play_in::CLIENT_TICK_END));
    }

    fn walk(&mut self, p: &mut [f64; 3]) {
        let (dx, dz) = (self.goal.0 - p[0], self.goal.1 - p[2]);
        let far = dx.hypot(dz);
        if far < 0.3 {
            let (a, d) = (self.random() * std::f64::consts::TAU, self.random().sqrt() * self.radius);
            self.goal = (self.home.0 + a.cos() * d, self.home.1 + a.sin() * d);
            return;
        }
        self.yaw = (-dx).atan2(dz).to_degrees() as f32;
        p[0] += dx / far * 0.2158;
        p[2] += dz / far * 0.2158;
    }

    /// Places a block nearby, and breaks it with the next turn.
    fn build(&mut self, p: [f64; 3]) {
        self.sequence += 1;
        let (seq, y) = (self.sequence, p[1].floor() as i32);
        match self.placed.take() {
            Some((x, y, z)) => {
                let mut w = Writer::packet(play_in::PLAYER_ACTION);
                w.varint(0).pos(x, y, z).u8(1).varint(seq);
                self.send(&w);
            }
            None => {
                let (dx, dz) = ((self.random() * 3.0) as i32 + 1, (self.random() * 5.0) as i32 - 2);
                let (x, z) = (p[0].floor() as i32 + dx, p[2].floor() as i32 + dz);
                let mut w = Writer::packet(play_in::USE_ITEM_ON);
                w.varint(0).pos(x, y - 1, z).varint(1).f32(0.5).f32(1.0).f32(0.5).bool(false).bool(false).varint(seq);
                self.send(&w);
                self.placed = Some((x, y, z));
            }
        }
        self.send(&Writer::packet(play_in::PUNCH));
    }

    fn hit(&mut self, p: [f64; 3]) {
        let near: Vec<i32> = self.seen.iter().filter(|(_, e)| (e[0] - p[0]).hypot(e[2] - p[2]) < 4.0).map(|(id, _)| *id).collect();
        self.send(&Writer::packet(play_in::PUNCH));
        if near.is_empty() {
            return;
        }
        let id = near[(self.random() * near.len() as f64) as usize % near.len()];
        let mut w = Writer::packet(play_in::ATTACK);
        w.varint(id);
        self.send(&w);
    }
}

/// The readable parts of a message.
fn told(r: &Reader) -> String {
    r.remaining().iter().take(300).map(|b| if (32..127).contains(b) { *b as char } else { ' ' }).collect()
}
