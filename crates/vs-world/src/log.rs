//! What the server tells: on the console, and with more detail in a file.
//!
//! One thread writes it all, so a slow disk or a console window that is held never delays the game.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, OnceLock, mpsc};
use std::time::Duration;
use vs_net::nbt::{Compound, Nbt};

/// Told to players whose action broke something.
pub const SORRY: &str = "Something in the server broke. It is written down in its log. You can join again.";

/// Whether the world goes on when something breaks. Tests should rather fail.
pub(crate) static GO_ON: AtomicBool = AtomicBool::new(!cfg!(test));

/// Does something that may break, and gives nothing if it does. What broke has been told by then.
#[inline]
pub(crate) fn caught<R>(f: impl FnOnce() -> R) -> Option<R> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => Some(r),
        Err(e) if GO_ON.load(Ordering::Relaxed) => {
            drop(e);
            None
        }
        Err(e) => std::panic::resume_unwind(e),
    }
}

/// Logs of earlier runs that stay.
const KEPT: usize = 30;

#[derive(Clone, Copy, PartialEq)]
pub enum To {
    /// Console and file.
    Both,
    /// Only the file: details nobody has to watch.
    File,
    /// Only the console: secrets like invites.
    Console,
    /// Console and file, and it counts as a problem.
    Warning,
}

/// Gets every line that goes to the console.
pub type Tap = Box<dyn Fn(To, &str) + Send>;

enum Job {
    Line(To, String),
    Open(File),
    Done(mpsc::Sender<()>),
    Tap(Tap),
}

static JOBS: LazyLock<mpsc::Sender<Job>> = LazyLock::new(|| {
    let (to, jobs) = mpsc::channel();
    _ = std::thread::Builder::new().name("log".into()).spawn(move || write(jobs));
    to
});
static WARNINGS: AtomicU64 = AtomicU64::new(0);
static WORDS: OnceLock<HashMap<String, String>> = OnceLock::new();

fn write(jobs: mpsc::Receiver<Job>) {
    let mut file: Option<File> = None;
    let mut tap: Option<Tap> = None;
    for j in jobs {
        match j {
            Job::Open(f) => file = Some(f),
            Job::Tap(t) => tap = Some(t),
            Job::Done(tell) => _ = tell.send(()),
            Job::Line(to, text) => {
                let now = chrono::Local::now().format("%H:%M:%S");
                let mark = if to == To::Warning { "WARNING: " } else { "" };
                let line = format!("[{now}] {mark}{text}\n");
                // The file first: a console window may hold everything up while text in it is selected.
                if to != To::Console && file.as_mut().is_some_and(|f| f.write_all(line.as_bytes()).is_err()) {
                    file = None;
                    _ = writeln!(std::io::stderr(), "[{now}] WARNING: cannot write the log any longer");
                }
                if let Some(t) = tap.as_ref().filter(|_| to != To::File) {
                    t(to, &line);
                }
                if to != To::File {
                    let mut out = std::io::stdout().lock();
                    _ = out.write_all(line.as_bytes()).and_then(|_| out.flush());
                }
            }
        }
    }
}

pub fn line(to: To, text: String) {
    if to == To::Warning {
        WARNINGS.fetch_add(1, Ordering::Relaxed);
    }
    _ = JOBS.send(Job::Line(to, text));
}

/// From now on `t` gets what the console gets.
pub fn tap(t: Tap) {
    _ = JOBS.send(Job::Tap(t));
}

/// A dimension as part of a sentence.
pub fn place(d: vs_data::Dimension) -> &'static str {
    if d.is_extra() { d.name() } else { ["the overworld", "the Nether", "the End"][d.i()] }
}

/// A length of time in words.
pub fn span(t: Duration) -> String {
    let s = t.as_secs();
    match (s / 3600, s / 60 % 60) {
        (0, 0) => format!("{s} s"),
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m} min"),
    }
}

pub fn warnings() -> u64 {
    WARNINGS.load(Ordering::Relaxed)
}

/// Waits until everything is written.
pub fn finish() {
    let (tell, done) = mpsc::channel();
    if JOBS.send(Job::Done(tell)).is_ok() {
        _ = done.recv_timeout(Duration::from_secs(5));
    }
}

/// Starts `latest.log` in `folder`. The one of the run before gets its date as its name.
pub fn open(folder: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let latest = folder.join("latest.log");
    if let Ok(m) = std::fs::metadata(&latest) {
        let when = chrono::DateTime::<chrono::Local>::from(m.modified()?).format("%Y-%m-%d_%H-%M-%S");
        std::fs::rename(&latest, folder.join(format!("{when}.log")))?;
    }
    let mut old: Vec<PathBuf> = std::fs::read_dir(folder)?.filter_map(|f| Some(f.ok()?.path())).filter(|p| is_old_log(p)).collect();
    old.sort();
    for p in old.iter().rev().skip(KEPT) {
        _ = std::fs::remove_file(p);
    }
    let file = OpenOptions::new().create(true).append(true).open(&latest)?;
    _ = JOBS.send(Job::Open(file));
    Ok(latest)
}

/// Whether `open` gave the file its name. Nothing else in the folder may be deleted.
fn is_old_log(p: &Path) -> bool {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    name.strip_suffix(".log").is_some_and(|n| chrono::NaiveDateTime::parse_from_str(n, "%Y-%m-%d_%H-%M-%S").is_ok())
}

/// Reads the English texts, for messages that only have keys. Without them, the keys must do.
pub fn load_words(root: &Path) {
    let file = root.join("source/assets/minecraft/lang/en_us.json");
    if let Some(all) = vs_data::files::read(&file).ok().and_then(|t| serde_json::from_slice(&t).ok()) {
        _ = WORDS.set(all);
    }
}

/// All of them as JSON.
pub fn words() -> Nbt {
    Nbt::ByteArray(WORDS.get().and_then(|w| serde_json::to_vec(w).ok()).unwrap_or_default().into_iter().map(|b| b as i8).collect())
}

/// A chat message as plain text.
pub fn plain(text: &Nbt) -> String {
    match text {
        Nbt::Compound(c) => part(c) + &c.list("extra").iter().map(plain).collect::<String>(),
        Nbt::List(l) => l.iter().map(plain).collect(),
        Nbt::String(s) => s.clone(),
        other => other.as_int().map_or_else(|| other.as_float().map_or(String::new(), |f| f.to_string()), |i| i.to_string()),
    }
}

fn part(c: &Compound) -> String {
    let Some(key) = c.str("translate") else { return c.str("text").unwrap_or_default().to_owned() };
    let with: Vec<String> = c.list("with").iter().map(plain).collect();
    match WORDS.get().and_then(|w| w.get(key)) {
        Some(t) => insert(t, &with),
        None if with.is_empty() => key.to_owned(),
        None => format!("{key} ({})", with.join(", ")),
    }
}

/// Puts `with` in the places of `%s` and `%1$s`.
fn insert(text: &str, with: &[String]) -> String {
    let (mut out, mut rest, mut next) = (String::new(), text, 0);
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if let Some(r) = rest.strip_prefix('s') {
            out.push_str(with.get(next).map_or("", |s| s));
            (rest, next) = (r, next + 1);
        } else if let (Ok(n), Some(r)) = (rest[..digits].parse::<usize>(), rest[digits..].strip_prefix("$s")) {
            out.push_str(with.get(n.wrapping_sub(1)).map_or("", |s| s));
            rest = r;
        } else {
            out.push('%');
            rest = rest.strip_prefix('%').unwrap_or(rest);
        }
    }
    out + rest
}

/// For the console and the log file.
#[macro_export]
macro_rules! say {
    ($($t:tt)*) => { $crate::log::line($crate::log::To::Both, format!($($t)*)) };
}

/// Only for the log file.
#[macro_export]
macro_rules! note {
    ($($t:tt)*) => { $crate::log::line($crate::log::To::File, format!($($t)*)) };
}

/// Something is wrong.
#[macro_export]
macro_rules! warning {
    ($($t:tt)*) => { $crate::log::line($crate::log::To::Warning, format!($($t)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts() {
        let w = ["Anna".to_owned(), "Zombie".to_owned()];
        assert_eq!(insert("%1$s was slain by %2$s", &w), "Anna was slain by Zombie");
        assert_eq!(insert("%s: 100%% %s", &w), "Anna: 100% Zombie");
        assert_eq!(insert("50 %", &w), "50 %");
    }

    #[test]
    fn only_own_files() {
        assert!(is_old_log(Path::new("logs/2026-12-26_11-24-23.log")));
        assert!(!is_old_log(Path::new("logs/latest.log")));
        assert!(!is_old_log(Path::new("logs/my notes.log")));
    }
}
