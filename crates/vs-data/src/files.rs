//! The files the server reads while it starts, all in one.
//!
//! These are thousands of small ones. A hard disk that has not read them since the computer was switched on needs half a
//! minute to find them all. So the first start writes down everything it has read, and later ones only read that.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

const NAME: &str = "voxspire.pack";
const MARK: &[u8; 8] = b"VOXPACK1";

#[derive(Clone, PartialEq, Debug)]
enum Thing {
    File(Arc<[u8]>),
    /// What is in a folder, and whether that is a folder too.
    Folder(Vec<(String, bool)>),
    Missing,
}

struct Pack {
    root: PathBuf,
    key: u64,
    things: BTreeMap<String, Thing>,
    /// Whether something was read that is not in the file yet.
    grown: bool,
}

static PACK: Mutex<Option<Pack>> = Mutex::new(None);

fn pack() -> MutexGuard<'static, Option<Pack>> {
    PACK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Changes when the data was made anew.
fn key(root: &Path) -> u64 {
    let mut all: Vec<_> = ["gamedata", "datagen/generated", "source"].iter().map(|f| root.join(f)).collect();
    all.extend(std::fs::read_dir(root.join("gamedata")).into_iter().flatten().flatten().map(|f| f.path()));
    all.sort();
    let mut k = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |n: u64| n.to_le_bytes().iter().for_each(|b| k = (k ^ *b as u64).wrapping_mul(0x100_0000_01b3));
    for p in all {
        let Ok(m) = p.metadata() else { continue };
        let when = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        add(when.map_or(0, |t| t.as_nanos() as u64));
        add(if m.is_file() { m.len() } else { 0 });
    }
    k
}

/// From now on what is below `root` comes from the one file, as far as it is in there.
pub fn open(root: &Path) {
    let key = key(root);
    let things = std::fs::read(root.join(NAME)).ok().and_then(|raw| unpack(&raw, key));
    *pack() = Some(Pack { root: root.to_owned(), key, grown: things.is_none(), things: things.unwrap_or_default() });
}

/// The start is over: writes down what was read, and frees the memory.
pub fn close() {
    // Buildings are only read when they are needed.
    let o = over().map(|o| Arc::new(Over { root: o.root.clone(), files: o.files.iter().filter(|f| f.0.contains("/structure/")).map(|(k, v)| (k.clone(), v.clone())).collect() }));
    *OVER.lock().unwrap_or_else(|e| e.into_inner()) = o.filter(|o| !o.files.is_empty());
    let Some(p) = pack().take().filter(|p| p.grown) else { return };
    let (to, new) = (p.root.join(NAME), p.root.join(format!("{NAME}.{}", std::process::id())));
    // Without it the next start is only slower. Several servers may do this at once.
    if std::fs::write(&new, bytes(&p)).and_then(|_| std::fs::rename(&new, &to)).is_err() {
        _ = std::fs::remove_file(&new);
    }
}

fn bytes(p: &Pack) -> Vec<u8> {
    let mut out = MARK.to_vec();
    out.extend(p.key.to_le_bytes());
    let text = |out: &mut Vec<u8>, t: &[u8]| {
        out.extend((t.len() as u32).to_le_bytes());
        out.extend(t);
    };
    for (name, t) in &p.things {
        text(&mut out, name.as_bytes());
        match t {
            Thing::Missing => out.push(0),
            Thing::File(b) => {
                out.push(1);
                text(&mut out, b);
            }
            Thing::Folder(l) => {
                out.push(2);
                out.extend((l.len() as u32).to_le_bytes());
                for (n, folder) in l {
                    text(&mut out, n.as_bytes());
                    out.push(*folder as u8);
                }
            }
        }
    }
    let sum = sum(&out);
    out.extend(sum.to_le_bytes());
    out
}

/// Notices a file that was cut off or damaged.
fn sum(b: &[u8]) -> u64 {
    b.chunks(8).fold(b.len() as u64, |s, c| {
        let mut n = [0; 8];
        n[..c.len()].copy_from_slice(c);
        (s.rotate_left(5) ^ u64::from_le_bytes(n)).wrapping_mul(0x517c_c1b7_2722_0a95)
    })
}

fn unpack(raw: &[u8], key: u64) -> Option<BTreeMap<String, Thing>> {
    let (body, end) = raw.split_last_chunk::<8>()?;
    let mut r = body.strip_prefix(MARK)?.strip_prefix(&key.to_le_bytes())?;
    if sum(body) != u64::from_le_bytes(*end) {
        return None;
    }
    fn take<'a>(r: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
        let (a, b) = r.split_at_checked(n)?;
        *r = b;
        Some(a)
    }
    fn number(r: &mut &[u8]) -> Option<usize> {
        Some(u32::from_le_bytes(take(r, 4)?.try_into().ok()?) as usize)
    }
    fn text(r: &mut &[u8]) -> Option<String> {
        let n = number(r)?;
        String::from_utf8(take(r, n)?.to_vec()).ok()
    }
    let mut all = BTreeMap::new();
    while !r.is_empty() {
        let name = text(&mut r)?;
        let t = match take(&mut r, 1)?[0] {
            0 => Thing::Missing,
            1 => {
                let n = number(&mut r)?;
                Thing::File(take(&mut r, n)?.into())
            }
            _ => Thing::Folder((0..number(&mut r)?).map(|_| Some((text(&mut r)?, take(&mut r, 1)?[0] == 1))).collect::<Option<_>>()?),
        };
        all.insert(name, t);
    }
    Some(all)
}

/// Looks something up, or gets it from the disk and remembers it.
fn find(path: &Path, load: impl Fn() -> io::Result<Thing>) -> io::Result<Thing> {
    let name = pack().as_ref().and_then(|p| Some(path.strip_prefix(&p.root).ok()?.to_string_lossy().replace('\\', "/")));
    let Some(name) = name else { return load() };
    if let Some(t) = pack().as_ref().and_then(|p| p.things.get(&name)) {
        return Ok(t.clone());
    }
    // Not while holding the lock, since several threads read at once.
    let t = match load() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Thing::Missing,
        t => t?,
    };
    if let Some(p) = pack().as_mut() {
        p.things.insert(name, t.clone());
        p.grown = true;
    }
    Ok(t)
}

fn missing(path: &Path) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("{} does not exist", path.display()))
}

pub fn read(path: &Path) -> io::Result<Arc<[u8]>> {
    match over().and_then(|o| Some((o.files.get(&o.name(path)?)?.clone(), o))) {
        Some((all, o)) if o.name(path).is_some_and(|n| is_tag(&n)) => Ok(joined(original(path).ok(), &all).into()),
        Some((all, _)) => all.last().cloned().ok_or_else(|| missing(path)),
        None => original(path),
    }
}

fn original(path: &Path) -> io::Result<Arc<[u8]>> {
    match find(path, || Ok(Thing::File(std::fs::read(path)?.into())))? {
        Thing::File(b) => Ok(b),
        _ => Err(missing(path)),
    }
}

// ---- data packs ----

/// What data packs lay over the files of the game, by names like `minecraft/recipe/stick.json`; later packs come last.
struct Over {
    root: PathBuf,
    files: BTreeMap<String, Vec<Arc<[u8]>>>,
}

static OVER: Mutex<Option<Arc<Over>>> = Mutex::new(None);

fn over() -> Option<Arc<Over>> {
    OVER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

impl Over {
    /// How packs would name a file or folder of the game.
    fn name(&self, path: &Path) -> Option<String> {
        let p = path.strip_prefix(&self.root).ok()?;
        let p = p.strip_prefix("datagen/generated/data").or_else(|_| p.strip_prefix("source/data")).ok()?;
        Some(p.to_string_lossy().replace('\\', "/"))
    }

    /// What is right below a folder.
    fn below(&self, dir: &str) -> Vec<(String, bool)> {
        let from = format!("{dir}/");
        let mut all: Vec<(String, bool)> = Vec::new();
        for (n, _) in self.files.range(from.clone()..).take_while(|(n, _)| n.starts_with(&from)) {
            let rest = &n[from.len()..];
            let one = rest.split_once('/').map_or((rest, false), |(f, _)| (f, true));
            if all.last().is_none_or(|l| l.0 != one.0) {
                all.push((one.0.to_owned(), one.1));
            }
        }
        all
    }
}

/// Lays the files of data packs over those of the game, the most important pack last.
pub fn lay(root: &Path, packs: Vec<Vec<(String, Arc<[u8]>)>>) {
    let mut files: BTreeMap<String, Vec<_>> = BTreeMap::new();
    for (name, data) in packs.into_iter().flatten() {
        files.entry(name).or_default().push(data);
    }
    *OVER.lock().unwrap_or_else(|e| e.into_inner()) = (!files.is_empty()).then(|| Arc::new(Over { root: root.to_owned(), files }));
}

fn is_tag(name: &str) -> bool {
    name.split('/').nth(1) == Some("tags")
}

/// Tags add to each other, unless one wants to start anew.
fn joined(first: Option<Arc<[u8]>>, more: &[Arc<[u8]>]) -> Vec<u8> {
    let mut all = Vec::new();
    for j in first.iter().chain(more).filter_map(|b| serde_json::from_slice::<serde_json::Value>(b).ok()) {
        if j["replace"] == true {
            all.clear();
        }
        all.extend(j["values"].as_array().into_iter().flatten().cloned());
    }
    serde_json::json!({ "values": all }).to_string().into_bytes()
}

/// The namespaces there are besides Mojang's.
fn spaces() -> Vec<String> {
    let mut all: Vec<String> = over().iter().flat_map(|o| o.files.keys()).filter_map(|n| Some(n.split_once('/')?.0.to_owned())).filter(|n| n != "minecraft").collect();
    all.dedup();
    all
}

/// Which kinds of tags the packs change, such as `block` or `worldgen/biome`, out of these.
pub fn tags_changed<'a>(kinds: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let Some(o) = over() else { return Vec::new() };
    let has = |k: &&str| o.files.keys().any(|n| n.split_once("/tags/").is_some_and(|(_, r)| r.strip_prefix(*k).is_some_and(|r| r.starts_with('/'))));
    kinds.filter(has).collect()
}

/// All files of one kind, such as `recipe`, by name and in a fixed order. Only what packs bring along has its namespace
/// in front.
pub fn all(root: &Path, kind: &str) -> io::Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    for space in std::iter::once("minecraft".to_owned()).chain(spaces()) {
        let base = root.join("datagen/generated/data").join(&space).join(kind);
        let mut folders = vec![base.clone()];
        while let Some(dir) = folders.pop() {
            let l = match list(&dir) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                l => l?,
            };
            for (path, folder) in l {
                if folder {
                    folders.push(path);
                    continue;
                }
                let name = path.strip_prefix(&base).unwrap_or(&path).with_extension("").to_string_lossy().replace('\\', "/");
                out.push((if space == "minecraft" { name } else { format!("{space}:{name}") }, path));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Whether there is such a file.
pub fn exists(path: &Path) -> bool {
    read(path).is_ok()
}

/// What is in a folder, and whether that is a folder too.
pub fn list(dir: &Path) -> io::Result<Vec<(PathBuf, bool)>> {
    let load = || {
        let all = std::fs::read_dir(dir)?.map(|f| f.and_then(|f| Ok((f.file_name().to_string_lossy().into_owned(), f.path().is_dir()))));
        Ok(Thing::Folder(all.collect::<io::Result<_>>()?))
    };
    let more = over().and_then(|o| Some(o.below(&o.name(dir)?))).unwrap_or_default();
    let mut l = match find(dir, load)? {
        Thing::Folder(l) => l,
        _ if !more.is_empty() => Vec::new(),
        _ => return Err(missing(dir)),
    };
    for m in more {
        if !l.contains(&m) {
            l.push(m);
        }
    }
    Ok(l.into_iter().map(|(n, folder)| (dir.join(n), folder)).collect())
}

#[test]
fn later_starts_need_one_file() {
    let d = std::env::temp_dir().join(format!("vs-pack-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("a/b")).unwrap();
    std::fs::write(d.join("a/x"), "one").unwrap();
    std::fs::write(d.join("a/b/y"), "two").unwrap();
    let look = || {
        let mut l: Vec<_> = list(&d.join("a")).unwrap().into_iter().map(|(p, f)| (p.file_name().unwrap().to_owned(), f)).collect();
        l.sort();
        assert_eq!(l, [("b".into(), true), ("x".into(), false)]);
        assert_eq!(&*read(&d.join("a").join("x")).unwrap(), b"one");
        assert_eq!(&*read(&d.join("a/b/y")).unwrap(), b"two");
        assert!(!exists(&d.join("a/z")) && list(&d.join("c")).is_err());
    };
    open(&d);
    look();
    close();
    // The small files are not needed any more.
    std::fs::remove_dir_all(d.join("a")).unwrap();
    open(&d);
    look();
    close();
    // A damaged one is not believed.
    let mut raw = std::fs::read(d.join(NAME)).unwrap();
    raw[40] ^= 1;
    std::fs::write(d.join(NAME), raw).unwrap();
    open(&d);
    assert!(read(&d.join("a/x")).is_err());
    *pack() = None;
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn packs_lie_on_top() {
    let d = std::env::temp_dir().join(format!("vs-over-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&d);
    let base = d.join("datagen/generated/data/minecraft");
    std::fs::create_dir_all(base.join("recipe")).unwrap();
    std::fs::create_dir_all(base.join("tags/item")).unwrap();
    std::fs::write(base.join("recipe/a.json"), "1").unwrap();
    std::fs::write(base.join("tags/item/t.json"), r#"{"values":["x"]}"#).unwrap();
    let f = |n: &str, t: &str| (n.to_owned(), Arc::from(t.as_bytes()));
    let one = vec![f("minecraft/recipe/a.json", "2"), f("minecraft/tags/item/t.json", r#"{"values":["y"]}"#), f("own/recipe/deep/b.json", "3")];
    let o = Over { root: d.clone(), files: one.into_iter().map(|(n, d)| (n, vec![d])).collect() };
    assert_eq!(o.name(&base.join("recipe/a.json")).as_deref(), Some("minecraft/recipe/a.json"));
    assert_eq!(o.below("own/recipe"), [("deep".to_owned(), true)]);
    let tag = joined(original(&base.join("tags/item/t.json")).ok(), &o.files["minecraft/tags/item/t.json"]);
    assert_eq!(tag, br#"{"values":["x","y"]}"#);
    let again: Arc<[u8]> = Arc::from(&br#"{"replace":true,"values":["z"]}"#[..]);
    assert_eq!(joined(Some(tag.into()), &[again]), br#"{"values":["z"]}"#);
    std::fs::remove_dir_all(&d).unwrap();
}
