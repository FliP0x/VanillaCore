//! Plugins made for Paper, run by a small Java program of our own (`java/light`) that asks for everything over a pipe.

use crate::kit::wire::Wire;
use crate::kit::{About, Answer, Ask, Call, On};
use crate::{Host, Stop, locked};
use std::io::{BufReader, Read, Write};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Nobody can play while the server waits this long.
const PATIENCE: Duration = Duration::from_secs(10);
/// Plugins may do anything when they start, like loading their data.
const START: Duration = Duration::from_secs(60);
const LONGEST: usize = 64 << 20;

// What comes over the pipe, by its first byte.
const ANSWER: u8 = 0;
const ASK: u8 = 1;
const WAKE: u8 = 2;
const ABOUT: u8 = 4;
/// A plugin loads something from the net, like its libraries, so it takes longer.
const BUSY: u8 = 5;
// And what goes there.
const REPLY: u8 = 0;
/// With everything at rest, so that anything can be asked.
const CALL: u8 = 1;
/// From one part of the world, while others go on.
const NEAR: u8 = 2;
/// Somebody wants the ground of a chunk, whatever else goes on.
const GROUND: u8 = 3;
const DEEPEST: u32 = 20;
/// An answer to that.
const GROUND_DONE: u8 = 6;

/// Those who wait for ground, by the number of their question.
type Waiting = Arc<Mutex<HashMap<u32, Sender<Vec<u8>>>>>;

pub struct Java {
    line: Mutex<Line>,
    wakes: Arc<AtomicBool>,
    /// How many calls are within each other.
    deep: AtomicU32,
    grounds: Waiting,
    asked: AtomicU32,
}

struct Line {
    child: Child,
    to: Option<ChildStdin>,
    from: Receiver<(u8, Vec<u8>)>,
    /// What Java knows of its classes from last time.
    archive: PathBuf,
}

pub fn start(light: &Path, plugins: &Path, tables: &[u8]) -> Result<(About, Java), String> {
    let began = Instant::now();
    start_once(light, plugins, tables).or_else(|(e, archive)| {
        // Java falls over a damaged archive each time. By now that is gone, so without it there is hope.
        let gone = archive.is_some_and(|a| !a.exists());
        if gone && began.elapsed() < START { start_once(light, plugins, tables).map_err(|(e, _)| e) } else { Err(e) }
    })
}

/// If it goes wrong, also where the archive is that was there before.
fn start_once(light: &Path, plugins: &Path, tables: &[u8]) -> Result<(About, Java), (String, Option<PathBuf>)> {
    let mut archive = None;
    start_with(light, plugins, tables, &mut archive).map_err(|e| (e, archive))
}

fn start_with(light: &Path, plugins: &Path, tables: &[u8], had: &mut Option<PathBuf>) -> Result<(About, Java), String> {
    let text = |e: std::io::Error| format!("Java cannot be started: {e}");
    // A plugin writes to `plugins/…`, `backups` and the like from where it stands, which is the folder its own is in,
    // wherever this program was started from.
    let light = &std::path::absolute(light).map_err(text)?;
    let plugins = &std::path::absolute(plugins).map_err(text)?;
    let home = plugins.parent().ok_or("the folder of plugins is in no other")?;
    let program = std::fs::read_to_string(light.join("java.txt")).map_or("java".into(), |t| t.trim().to_owned());
    // In a fixed order, as the archive of classes only fits the same path.
    let within = |d: &Path| -> Result<Vec<_>, String> {
        let mut l: Vec<_> = std::fs::read_dir(d).map_err(text)?.flatten().map(|f| f.path()).collect();
        l.sort();
        Ok(l)
    };
    // Mojang's and Paper's own classes, for plugins that use them. What is alive in them still asks us.
    // They take a few seconds and more memory, so they only come if somebody wants them.
    let wants = |d: &std::path::PathBuf| within(plugins).is_ok_and(|l| d.join("paper.jar").exists() && l.iter().any(|p| p.extension().is_some_and(|e| e == "jar") && crate::jar::reaches_deep(p)));
    let deep = crate::deep().filter(wants);
    let mut jars = match &deep {
        Some(d) => vec![d.join("deep.jar"), d.join("paper.jar"), light.join("light.jar")],
        None => vec![light.join("small.jar"), light.join("light.jar")],
    };
    jars.extend(within(&light.join("lib"))?);
    if let Some(d) = &deep {
        jars.extend(within(&d.join("lib"))?);
    }
    let path = std::env::join_paths(jars).map_err(|e| e.to_string())?;
    let mut c = Command::new(program);
    // Little work and little memory, so the simplest way to clean up is the best one.
    // It should never need more than this, and Java takes what it is given.
    c.args(if deep.is_some() { ["-Xmx1G", "-Xms192M"] } else { ["-Xmx512M", "-Xms8M"] });
    // What Java itself has to say would otherwise end up between what we say to each other.
    c.args(["-Xlog:disable", "-Xlog:all=error:stderr", "-Xlog:cds=off"]);
    c.args(["-XX:+UseSerialGC", "-XX:TieredStopAtLevel=1", "-XX:+UseCompactObjectHeaders", "-Xss512K", "-XX:MinHeapFreeRatio=10", "-XX:MaxHeapFreeRatio=30", "-XX:+AutoCreateSharedArchive", "--enable-native-access=ALL-UNNAMED", "--sun-misc-unsafe-memory-access=allow"]);
    let mut shared = std::ffi::OsString::from("-XX:SharedArchiveFile=");
    let archive = deep.as_deref().unwrap_or(light).join("classes.jsa");
    *had = archive.exists().then(|| archive.clone());
    shared.push(&archive);
    c.arg(shared).arg("-cp").arg(path).arg("light.Light").arg(plugins).current_dir(home);
    // Only plugins that reach deep can put something into connections.
    if deep.is_some() {
        c.env("VOXSPIRE_WIRE", crate::relay::listen().map_err(text)?);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().map_err(text)?;
    let to = child.stdin.take();
    let mut read = BufReader::new(child.stdout.take().ok_or("there is no pipe")?);
    let (tx, from) = channel();
    let wakes = Arc::new(AtomicBool::new(false));
    let bell = wakes.clone();
    let grounds = Waiting::default();
    let waiting = grounds.clone();
    let listen = move || {
        let mut n = [0; 4];
        while read.read_exact(&mut n).is_ok() {
            let mut data = vec![0; (u32::from_le_bytes(n) as usize).min(LONGEST)];
            if data.is_empty() || read.read_exact(&mut data).is_err() {
                break;
            }
            match data[0] {
                GROUND_DONE if data.len() >= 5 => {
                    let n = u32::from_le_bytes([data[1], data[2], data[3], data[4]]);
                    let to = locked(&waiting).remove(&n);
                    _ = to.map(|t| t.send(data.split_off(5)));
                }
                WAKE => bell.store(true, Relaxed),
                k => {
                    data.remove(0);
                    if tx.send((k, data)).is_err() {
                        break;
                    }
                }
            }
        }
        // Nobody will answer any more.
        locked(&waiting).clear();
    };
    std::thread::Builder::new().name("java".into()).spawn(listen).map_err(text)?;
    let j = Java { line: Mutex::new(Line { child, to, from, archive }), wakes, deep: AtomicU32::new(0), grounds, asked: AtomicU32::new(0) };
    locked(&j.line).say(CALL, tables)?;
    let about = loop {
        match locked(&j.line).from.recv_timeout(START) {
            Ok((ABOUT, d)) => break About::unpacked(&d).ok_or("it does not say what it is")?,
            Ok((BUSY, _)) => {}
            _ => return Err("Java did not start, or a plugin in it never became ready".into()),
        }
    };
    Ok((about, j))
}

impl Java {
    pub fn wakes(&self) -> bool {
        self.wakes.load(Relaxed) && self.wakes.swap(false, Relaxed)
    }

    pub fn make(&self, what: &[u8]) -> Result<Vec<u8>, String> {
        let n = self.asked.fetch_add(1, Relaxed);
        let (tx, done) = channel();
        locked(&self.grounds).insert(n, tx);
        let mut d = n.to_le_bytes().to_vec();
        d.extend(what);
        let r = locked(&self.line).say(GROUND, &d);
        let r = r.and_then(|()| done.recv_timeout(START).map_err(|_| "it takes too long".to_owned()));
        locked(&self.grounds).remove(&n);
        let d = r?;
        match d.split_first() {
            Some((1, d)) => Ok(d.to_vec()),
            Some((_, why)) => Err(String::from_utf8_lossy(why).into_owned()),
            None => Err("it said nothing".into()),
        }
    }

    pub fn call(&self, what: &Call, host: &mut dyn Host) -> Result<Result<Answer, String>, String> {
        // Plugins that answer each other's events could go on forever.
        if self.deep.load(Relaxed) >= DEEPEST {
            return Err("events led to each other too often".into());
        }
        self.deep.fetch_add(1, Relaxed);
        let r = self.talk(what, host);
        self.deep.fetch_sub(1, Relaxed);
        r
    }

    fn talk(&self, what: &Call, host: &mut dyn Host) -> Result<Result<Answer, String>, String> {
        let starts = matches!(what, Call::Event(e) if e.on == On::Started as u8);
        let patience = if starts { START } else { PATIENCE };
        let mut l = locked(&self.line);
        l.say(if host.alone() { CALL } else { NEAR }, &what.packed())?;
        loop {
            match l.from.recv_timeout(patience) {
                Ok((ANSWER, d)) => return Wire::unpacked(&d).ok_or_else(|| "it gave an answer that makes no sense".into()),
                Ok((ASK, d)) => {
                    let q = Ask::unpacked(&d);
                    // What it asks for may lead to events that it hears of before this has an answer. That only happens
                    // on this thread, as nothing else goes on then.
                    let r = if host.alone() {
                        drop(l);
                        let r = q.map(|a| host.ask(a));
                        l = locked(&self.line);
                        r
                    } else {
                        q.map(|a| host.ask(a))
                    };
                    let r = match r {
                        Some(Ok(a)) => Ok(a),
                        Some(Err(Stop::Later)) => Err("this can only be asked when nothing else happens at the same time".into()),
                        Some(Err(Stop::Wrong(t))) => Err(t),
                        None => Err("the server does not understand this".to_owned()),
                    };
                    l.say(REPLY, &r.packed())?;
                }
                Ok(_) => {}
                Err(_) => {
                    // A late answer would be taken for that to the next question.
                    l.to = None;
                    _ = l.child.kill();
                    return Err("Java has stopped, or took too long. It is off until the server starts again".into());
                }
            }
        }
    }
}

impl Line {
    fn say(&mut self, kind: u8, d: &[u8]) -> Result<(), String> {
        let to = self.to.as_mut().ok_or("Java has stopped")?;
        let mut m = Vec::with_capacity(d.len() + 5);
        m.extend((d.len() as u32 + 1).to_be_bytes());
        m.push(kind);
        m.extend(d);
        to.write_all(&m).and_then(|()| to.flush()).map_err(|e| format!("Java has stopped: {e}"))
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        // Without the pipe it ends by itself. The first time it also writes its archive.
        self.to = None;
        for _ in 0..500 {
            if let Ok(Some(how)) = self.child.try_wait() {
                if !how.success() {
                    _ = std::fs::remove_file(&self.archive);
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        _ = self.child.kill();
        // It may have been in the middle of writing it.
        _ = self.child.wait();
        _ = std::fs::remove_file(&self.archive);
    }
}
