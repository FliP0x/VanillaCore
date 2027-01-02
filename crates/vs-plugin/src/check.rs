//! Reads a plugin made for Paper without running any of it, and says in plain words what will become of it here.

use crate::jar;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;
use std::sync::OnceLock;

/// The newest Java that plugins may be made for.
const JAVA: u16 = 25;
/// Reasons somebody can still read.
const SHOWN: usize = 6;

/// What is known of a plugin.
#[derive(Default, Debug)]
pub struct Report {
    pub name: String,
    pub version: String,
    /// Why it cannot run at all.
    pub no: Option<String>,
    /// What of it has no use here.
    pub part: Option<String>,
    /// It uses Mojang's or Paper's own classes.
    pub deep: bool,
    /// Plugins without which it does not start.
    pub needs: Vec<String>,
    /// What it may ask for that does nothing yet, and what it waits for that never comes.
    pub silent: BTreeSet<String>,
    pub never: BTreeSet<String>,
    /// Names other plugins may know it by.
    pub provides: Vec<String>,
}

/// What does nothing here yet: written by `tools/paper/Lacks.java`.
struct Gaps {
    /// By name and descriptor, whose methods those are.
    calls: HashMap<(&'static str, &'static str), HashSet<&'static str>>,
    events: Vec<(&'static str, String)>,
}

fn gaps() -> &'static Gaps {
    static GAPS: OnceLock<Gaps> = OnceLock::new();
    GAPS.get_or_init(|| {
        let mut g = Gaps { calls: HashMap::new(), events: Vec::new() };
        for l in include_str!("../data/gaps.txt").lines() {
            let mut w = l.split(' ');
            match (w.next(), w.next()) {
                (Some("event"), Some(e)) => g.events.push((e, format!("(L{e};)V"))),
                (Some("missing" | "nothing"), Some(name)) => {
                    if let Some(with) = w.next() {
                        g.calls.entry((name, with)).or_default().extend(w);
                    }
                }
                _ => {}
            }
        }
        g
    })
}

fn simple(class: &str) -> &str {
    class.rsplit('/').next().unwrap_or(class)
}

/// The parts of a class file that say what it uses.
struct Class<'a> {
    java: u16,
    texts: HashMap<u16, &'a str>,
    /// Class, name and descriptor of each method it calls.
    calls: Vec<(&'a str, &'a str, &'a str)>,
}

fn class(d: &[u8]) -> Option<Class<'_>> {
    let n2 = |i: usize| d.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    if !d.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]) {
        return None;
    }
    let (java, count) = (n2(6)?.saturating_sub(44), n2(8)?);
    let mut texts = HashMap::new();
    let mut pairs: HashMap<u16, (u8, u16, u16)> = HashMap::new();
    let (mut at, mut i) = (10, 1);
    while i < count {
        let kind = *d.get(at)?;
        let long = match kind {
            1 => {
                let n = n2(at + 1)? as usize;
                // Mojang's way to write rare letters differs a little. Those are in no name that matters here.
                if let Ok(t) = std::str::from_utf8(d.get(at + 3..at + 3 + n)?) {
                    texts.insert(i, t);
                }
                2 + n
            }
            7 | 8 | 16 | 19 | 20 => {
                pairs.insert(i, (kind, n2(at + 1)?, 0));
                2
            }
            9 | 10 | 11 | 12 | 17 | 18 => {
                pairs.insert(i, (kind, n2(at + 1)?, n2(at + 3)?));
                4
            }
            3 | 4 => 4,
            5 | 6 => 8,
            15 => 3,
            _ => return None,
        };
        at += 1 + long;
        // Large numbers take two places.
        i += if matches!(kind, 5 | 6) { 2 } else { 1 };
    }
    let call = |(kind, of, what): &(u8, u16, u16)| {
        let (_, owner, _) = pairs.get(of).filter(|_| matches!(kind, 10 | 11))?;
        let (_, name, with) = pairs.get(what)?;
        Some((*texts.get(owner)?, *texts.get(name)?, *texts.get(with)?))
    };
    let calls = pairs.values().filter_map(call).collect();
    Some(Class { java, texts, calls })
}

/// The little of YAML that these files need: `key: value` with how far it is moved in, and `- value`.
fn yaml(t: &str) -> Vec<(usize, String, String)> {
    let clean = |s: &str| s.trim().trim_matches(['"', '\'']).trim().to_owned();
    let line = |l: &str| {
        let l = l.split(" #").next().unwrap_or_default().trim_end();
        let t = l.trim_start();
        if t.is_empty() || t.starts_with('#') {
            return None;
        }
        let deep = l.len() - t.len();
        if let Some(v) = t.strip_prefix("- ") {
            return Some((deep, "-".to_owned(), clean(v)));
        }
        let (k, v) = t.split_once(':')?;
        Some((deep, clean(k), clean(v)))
    };
    t.lines().filter_map(line).collect()
}

/// A list, on one line or on many.
fn list(l: &[(usize, String, String)], key: &str) -> Vec<String> {
    let Some(i) = l.iter().position(|(d, k, _)| *d == 0 && k == key) else { return Vec::new() };
    let on = l[i].2.trim_matches(['[', ']']);
    let clean = |s: &str| s.trim().trim_matches(['"', '\'']).to_owned();
    let mut all: Vec<String> = on.split(',').map(clean).collect();
    all.extend(l[i + 1..].iter().take_while(|(_, k, _)| k == "-").map(|(_, _, v)| clean(v)));
    all.retain(|s| !s.is_empty());
    all
}

/// Plugins it cannot start without, as `paper-plugin.yml` says it.
fn required(l: &[(usize, String, String)]) -> Vec<String> {
    let Some(from) = l.iter().position(|(d, k, _)| *d == 0 && k == "dependencies") else { return Vec::new() };
    let mine = l[from + 1..].iter().take_while(|(d, ..)| *d > 0);
    let (mut out, mut name, mut server, mut deep) = (Vec::new(), None, false, 0);
    // Whatever does not say that it can do without is needed.
    let mut done = |name: &mut Option<(String, bool)>| out.extend(name.take().filter(|n| n.1).map(|n| n.0));
    let top = l.get(from + 1).map_or(0, |x| x.0);
    for (d, k, v) in mine {
        if *d == top {
            done(&mut name);
            server = k == "server";
            deep = 0;
        } else if server && (deep == 0 || *d == deep) {
            deep = *d;
            done(&mut name);
            name = Some((k.clone(), true));
        } else if server && k == "required" && v == "false" {
            name.iter_mut().for_each(|n| n.1 = false);
        }
    }
    done(&mut name);
    out
}

/// Whether a version of Minecraft is newer than ours.
fn newer(theirs: &str, ours: &str) -> bool {
    let parts = |v: &str| v.split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    parts(theirs) > parts(ours)
}

/// Reads one file. `game` is the version of Minecraft that is played here.
pub fn check(file: &Path, game: &str) -> Report {
    let mut r = Report { name: file.file_stem().unwrap_or_default().to_string_lossy().into_owned(), ..Report::default() };
    let data = match std::fs::read(file) {
        Ok(d) => d,
        Err(e) => {
            r.no = Some(format!("It cannot be read ({e})"));
            return r;
        }
    };
    let g = gaps();
    let (mut about, mut paper, mut other, mut java, mut classes) = (None, None, None, 0, 0);
    // The files of data packs in it, without their folder.
    let mut packed: Vec<String> = Vec::new();
    let in_pack = |n: &str| n.ends_with(".json").then(|| if n.starts_with("data/") { Some(&n[5..]) } else { n.split_once("/data/").map(|n| n.1) }).flatten().map(str::to_owned);
    let hands = jar::hands_packs(&data);
    let wants = |n: &str| hands && in_pack(n).is_some() || n.ends_with(".class") && !n.starts_with("META-INF/") || !n.contains('/') && (n.ends_with(".yml") || n.ends_with(".json")) || n.ends_with("mods.toml");
    jar::any(&data, jar::DEEPEST, &wants, &mut |name, d| {
        let text = || Some(String::from_utf8_lossy(d).into_owned());
        match name {
            "plugin.yml" if about.is_none() => about = text(),
            "paper-plugin.yml" if paper.is_none() => paper = text(),
            "fabric.mod.json" | "quilt.mod.json" => other = other.or(Some("It is a mod for Fabric, not a plugin. Look for its version for Paper")),
            "velocity-plugin.json" | "bungee.yml" => other = other.or(Some("It is for a proxy in front of several servers, not for a server")),
            _ if name.ends_with("mods.toml") => other = other.or(Some("It is a mod for Forge or NeoForge, not a plugin. Look for its version for Paper")),
            _ if name.ends_with(".class") => {
                classes += 1;
                r.deep |= jar::deep(d);
                let Some(c) = class(d) else { return false };
                java = java.max(c.java);
                for (owner, name, with) in &c.calls {
                    if let Some(whose) = g.calls.get(&(*name, *with))
                        && whose.contains(owner)
                    {
                        r.silent.insert(format!("{}.{name}", simple(owner)));
                    }
                }
                let listens = c.texts.values().any(|t| *t == "Lorg/bukkit/event/EventHandler;");
                if listens {
                    let heard: HashSet<&str> = c.texts.values().copied().filter(|t| t.ends_with("Event;)V")).collect();
                    r.never.extend(g.events.iter().filter(|(_, with)| heard.contains(with.as_str())).map(|(e, _)| simple(e).to_owned()));
                }
            }
            _ => packed.extend(in_pack(name)),
        }
        false
    });
    let (about, paper) = (about.as_deref().map(yaml), paper.as_deref().map(yaml));
    let Some(l) = paper.as_ref().or(about.as_ref()) else {
        r.no = Some(match other {
            Some(why) => why.into(),
            None if classes == 0 => "It is no plugin, there is no code in it".into(),
            None => "It is no plugin for Paper, there is no plugin.yml in it".into(),
        });
        return r;
    };
    let value = |k: &str| l.iter().find(|(d, n, _)| *d == 0 && n == k).map(|x| x.2.clone()).filter(|v| !v.is_empty());
    r.name = value("name").unwrap_or(r.name);
    r.version = value("version").unwrap_or_default();
    r.provides = list(l, "provides");
    r.needs = if paper.is_some() { required(l) } else { list(l, "depend") };
    for t in include_str!("../data/cannot.txt").lines().filter(|l| !l.starts_with('#')) {
        let p: Vec<_> = t.splitn(3, " | ").collect();
        if let [name, how, why] = p[..]
            && name.eq_ignore_ascii_case(&r.name)
        {
            *(if how == "no" { &mut r.no } else { &mut r.part }) = Some(why.into());
        }
    }
    let (lost, more) = jar::unheeded(packed.iter().map(String::as_str));
    if !lost.is_empty() {
        let why = lost.into_iter().collect::<Vec<_>>().join(". ");
        // Hardly any code, and nothing in the pack that counts: there is no point in it.
        let to = if !more && classes < 8 { &mut r.no } else { &mut r.part };
        to.get_or_insert(why);
    }
    if let Some(v) = value("api-version").filter(|v| newer(v, game)) {
        r.no.get_or_insert(format!("It is made for Minecraft {v}, this server is {game}"));
    }
    if java > JAVA {
        r.no.get_or_insert(format!("It needs Java {java}, this server runs plugins with Java {JAVA}"));
    }
    r
}

fn some(all: &BTreeSet<String>) -> String {
    let l: Vec<&str> = all.iter().take(SHOWN).map(String::as_str).collect();
    let more = if all.len() > SHOWN { format!(" and {} more", all.len() - SHOWN) } else { String::new() };
    l.join(", ") + &more
}

impl Report {
    /// Whether there is anything to say about it.
    pub fn fine(&self) -> bool {
        self.no.is_none() && self.part.is_none() && self.needs.is_empty() && self.silent.is_empty() && self.never.is_empty()
    }

    /// Whether it does what it is for, as far as can be read.
    pub fn runs(&self) -> bool {
        self.no.is_none() && self.needs.is_empty()
    }

    /// For people.
    pub fn text(&self) -> String {
        let mut t = format!("{} {}: ", self.name, self.version).replace(" :", ":");
        if let Some(why) = &self.no {
            return t + "does not work here. " + why;
        }
        t += if !self.needs.is_empty() {
            "cannot start yet"
        } else if self.part.is_some() || !self.never.is_empty() || !self.silent.is_empty() {
            "should run, but not everything in it"
        } else {
            "should work"
        };
        if !self.needs.is_empty() {
            _ = write!(t, ". It needs {}, which is not in the folder", self.needs.join(" and "));
        }
        if let Some(why) = &self.part {
            _ = write!(t, ". {why}");
        }
        if !self.never.is_empty() {
            _ = write!(t, ". It waits for something that never happens here yet: {}", some(&self.never));
        }
        if !self.silent.is_empty() {
            _ = write!(t, ". It can ask for something that does nothing here yet: {}", some(&self.silent));
        }
        t
    }
}

/// Reads all plugins in a folder, several at once, and what they need of each other.
pub fn folder(folder: &Path, game: &str) -> Vec<Report> {
    let mut files: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().filter_map(|f| Some(f.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "jar")).collect();
    files.sort();
    let many = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 8));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let mut l = Vec::new();
        while let Some(f) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            l.push(check(f, game));
        }
        l
    };
    let mut all: Vec<Report> = std::thread::scope(|s| {
        let l: Vec<_> = (0..many).map(|_| s.spawn(work)).collect();
        l.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    all.sort_by_key(|r| r.name.to_lowercase());
    settle(&mut all);
    all
}

/// Forgets what they need of each other, and tells of two with the same name.
fn settle(all: &mut [Report]) {
    let here: HashSet<String> = all.iter().filter(|r| r.no.is_none()).flat_map(|r| r.provides.iter().chain([&r.name])).map(|n| n.to_lowercase()).collect();
    let mut seen = BTreeMap::new();
    for r in all {
        r.needs.retain(|n| !here.contains(&n.to_lowercase()));
        let n = seen.entry(r.name.to_lowercase()).or_insert(0);
        *n += 1;
        if *n > 1 {
            r.no.get_or_insert("There are two files with this plugin. Take one of them out".into());
        }
    }
}

/// One that is not in the folder yet, together with those that are.
pub fn one(file: &Path, others: &Path, game: &str) -> Report {
    let mut r = check(file, game);
    let here: HashSet<String> = folder(others, game).iter().filter(|r| r.no.is_none()).flat_map(|r| r.provides.iter().chain([&r.name])).map(|n| n.to_lowercase()).collect();
    r.needs.retain(|n| !here.contains(&n.to_lowercase()));
    r
}

/// Says it for all in a folder: `JARS=folder cargo test -p vs-plugin checks -- --ignored --nocapture`
#[test]
#[ignore]
fn checks() {
    let start = std::time::Instant::now();
    let all = folder(Path::new(&std::env::var("JARS").unwrap()), "26.4.1");
    all.iter().for_each(|r| println!("{}", r.text()));
    println!("{} of {} fine, {:?}", all.iter().filter(|r| r.fine()).count(), all.len(), start.elapsed());
}

#[test]
fn reads_yaml() {
    let l = yaml("name: 'A B' # yes\nversion: \"1.2\"\ndepend: [Vault, 'X']\nloadbefore:\n  - Q\nprovides:\n- C\n- D\n");
    assert_eq!((list(&l, "depend"), list(&l, "provides"), l[0].2.as_str()), (vec!["Vault".into(), "X".into()], vec!["C".into(), "D".into()], "A B"));
    let l = yaml("name: M\ndependencies:\n  bootstrap:\n    Z:\n      required: true\n  server:\n    # one\n    A:\n      load: BEFORE\n      required: true\n    B:\n      required: false\n    C:\n      load: BEFORE\nother: 1\n");
    assert_eq!(required(&l), ["A", "C"]);
    assert!(newer("26.5", "26.4.1") && !newer("1.21", "26.4.1") && !newer("26.4", "26.4.1"));
}
