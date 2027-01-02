//! Data packs: folders and archives that change what the game reads, and bring functions along. They lie in `datapacks`
//! in the folder of the world, or come with plugins that are made for Paper.

use rustc_hash::FxHashMap;
use serde_json::Value as Json;
use std::path::Path;
use std::sync::{Arc, RwLock};
use vs_net::nbt::{Compound, Nbt};

/// The format of data packs that this version of the game reads.
const FORMAT: (i64, i64) = (129, 0);

pub type Files = Vec<(String, Arc<[u8]>)>;

pub struct Pack {
    pub name: String,
    pub about: String,
    pub files: Files,
}

/// One function, ready to run.
#[derive(Debug)]
pub struct Function {
    pub name: String,
    pub lines: Vec<Line>,
    /// Whether it has to be told something before it can run.
    pub asks: bool,
}

#[derive(Debug, PartialEq)]
pub enum Line {
    Plain(Arc<str>),
    /// Texts, and between them the names of what has to be put in.
    Open(Vec<(String, Option<String>)>),
}

#[derive(Default)]
pub struct Library {
    functions: FxHashMap<String, Arc<Function>>,
    /// Tags of functions, without the `#`.
    tags: FxHashMap<String, Vec<Arc<Function>>>,
    /// What each pack is called.
    pub packs: Vec<(String, String)>,
    /// Whether one of them says what players leave behind when they die.
    pub player_loot: bool,
}

static LIBRARY: RwLock<Option<Arc<Library>>> = RwLock::new(None);

pub fn library() -> Arc<Library> {
    LIBRARY.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// With the namespace that Mojang's own things may leave out.
pub fn full(name: &str) -> String {
    if name.contains(':') { name.to_owned() } else { format!("minecraft:{name}") }
}

impl Library {
    /// A function, or all of a tag.
    pub fn find(&self, name: &str) -> Vec<Arc<Function>> {
        match name.strip_prefix('#') {
            Some(t) => self.tags.get(&full(t)).cloned().unwrap_or_default(),
            None => self.functions.get(&full(name)).cloned().into_iter().collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.functions.is_empty()
    }

    pub fn names(&self) -> impl Iterator<Item = String> {
        self.functions.keys().cloned().chain(self.tags.keys().map(|t| format!("#{t}")))
    }
}

/// `[88, 0]` or `88`. What has no smaller part means all of them where it ends.
fn format_of(j: &Json, end: bool) -> Option<(i64, i64)> {
    match j {
        Json::Array(a) => Some((a.first()?.as_i64()?, a.get(1).and_then(Json::as_i64).unwrap_or(0))),
        j => j.as_i64().map(|n| (n, if end { i64::MAX } else { 0 })),
    }
}

/// Whether a part of a pack is meant for this version of the game.
fn meant(j: &Json) -> bool {
    let old = &j["formats"];
    let (from, to) = match old {
        Json::Object(_) => (&old["min_inclusive"], &old["max_inclusive"]),
        Json::Array(a) if a.len() == 2 => (&a[0], &a[1]),
        Json::Number(_) => (old, old),
        _ => (&j["min_format"], &j["max_format"]),
    };
    format_of(from, false).is_some_and(|f| f <= FORMAT) && format_of(to, true).is_some_and(|t| t >= FORMAT)
}

/// Makes a pack out of its files, whose names count from where its `pack.mcmeta` is.
fn made(name: &str, all: Vec<(String, Vec<u8>)>) -> Result<Pack, String> {
    let meta = all.iter().find(|f| f.0 == "pack.mcmeta").ok_or("it has no pack.mcmeta")?;
    let j: Json = serde_json::from_slice(&meta.1).map_err(|e| format!("its pack.mcmeta cannot be read ({e})"))?;
    let mut roots = vec!["data/".to_owned()];
    for o in j["overlays"]["entries"].as_array().into_iter().flatten().filter(|o| meant(o)) {
        roots.extend(o["directory"].as_str().map(|d| format!("{d}/data/")));
    }
    let mut files = std::collections::BTreeMap::new();
    for r in &roots {
        for (n, d) in &all {
            if let Some(n) = n.strip_prefix(r.as_str()).filter(|n| n.matches('/').count() >= 2) {
                // One bad file must not take the rest with it.
                if n.ends_with(".json") && let Err(e) = serde_json::from_slice::<Json>(d) {
                    crate::warning!("the data pack {name}: {n} is left out, as {e}");
                    continue;
                }
                files.insert(n.to_owned(), Arc::from(&d[..]));
            }
        }
    }
    let about = Nbt::from(crate::told::json(&j["pack"]["description"]));
    Ok(Pack { name: name.to_owned(), about: crate::log::plain(&about), files: files.into_iter().collect() })
}

fn in_folder(dir: &Path) -> std::io::Result<Vec<(String, Vec<u8>)>> {
    let (mut out, mut open) = (Vec::new(), vec![dir.to_owned()]);
    while let Some(d) = open.pop() {
        for f in std::fs::read_dir(&d)? {
            let p = f?.path();
            if p.is_dir() {
                open.push(p);
            } else {
                let n = p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                out.push((n, std::fs::read(&p)?));
            }
        }
    }
    Ok(out)
}

/// Packs within an archive: the names of the folders in it that have a `pack.mcmeta`.
fn in_archive(all: &[(String, Vec<u8>)]) -> Vec<String> {
    all.iter().filter_map(|f| f.0.strip_suffix("pack.mcmeta")).filter(|d| d.is_empty() || d.ends_with('/')).map(str::to_owned).collect()
}

fn below(all: &[(String, Vec<u8>)], dir: &str) -> Vec<(String, Vec<u8>)> {
    all.iter().filter_map(|(n, d)| Some((n.strip_prefix(dir)?.to_owned(), d.clone()))).collect()
}

/// Looks for packs in the folder of the world, and in plugins that hand some to the server.
pub fn find(world: Option<&Path>, plugins: Option<&Path>) -> Vec<Pack> {
    let mut out = Vec::new();
    let sorted = |d: &Path| {
        let mut l: Vec<_> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|f| f.path()).collect();
        l.sort();
        l
    };
    let mut add = |name: String, r: Result<Pack, String>| match r {
        Ok(p) => out.push(p),
        Err(e) => crate::warning!("the data pack {name} is left out, as {e}"),
    };
    for p in world.map(|w| sorted(&w.join("datapacks"))).unwrap_or_default() {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let all = if p.is_dir() {
            if !p.join("pack.mcmeta").exists() {
                continue;
            }
            in_folder(&p).map_err(|e| e.to_string())
        } else if p.extension().is_some_and(|e| e == "zip") {
            std::fs::read(&p).map(|d| vs_plugin::jar::files(&d, |_| true)).map_err(|e| e.to_string())
        } else {
            continue;
        };
        let name = format!("file/{name}");
        add(name.clone(), all.and_then(|a| made(&name, a)));
    }
    for p in plugins.map(sorted).unwrap_or_default().into_iter().filter(|p| p.extension().is_some_and(|e| e == "jar")) {
        let Ok(d) = std::fs::read(&p) else { continue };
        if !vs_plugin::jar::hands_packs(&d) {
            continue;
        }
        let all = vs_plugin::jar::files(&d, |n| !n.ends_with(".class"));
        for dir in in_archive(&all) {
            let name = format!("{}/{}", p.file_stem().unwrap_or_default().to_string_lossy(), dir.trim_end_matches('/'));
            add(name.clone(), made(&name, below(&all, &dir)));
        }
    }
    out
}

/// Lays the packs over the files of the game. Has to come before those are read.
pub fn lay(root: &Path, packs: Vec<Pack>) {
    let names = packs.iter().map(|p| (p.name.clone(), p.about.clone())).collect::<Vec<_>>();
    for p in &packs {
        crate::note!("data pack {}: {} files", p.name, p.files.len());
        for l in vs_plugin::jar::unheeded(p.files.iter().map(|f| f.0.as_str())).0 {
            crate::warning!("the data pack {}: {l}", p.name);
        }
    }
    if !packs.is_empty() {
        crate::say!("{} data pack{}: {}", packs.len(), if packs.len() == 1 { "" } else { "s" }, names.iter().map(|n| n.0.as_str()).collect::<Vec<_>>().join(", "));
    }
    let l = Library::of(&packs, names);
    vs_data::files::lay(root, packs.into_iter().map(|p| p.files).collect());
    *LIBRARY.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(l));
}

/// Reads only the functions anew.
pub fn renew(packs: Vec<Pack>) -> usize {
    let names = packs.iter().map(|p| (p.name.clone(), p.about.clone())).collect();
    let l = Library::of(&packs, names);
    let n = l.functions.len();
    *LIBRARY.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(l));
    n
}

impl Library {
    fn of(packs: &[Pack], names: Vec<(String, String)>) -> Self {
        let mut l = Library { packs: names, ..Default::default() };
        let mut tags: FxHashMap<String, Vec<String>> = FxHashMap::default();
        for (n, d) in packs.iter().flat_map(|p| &p.files) {
            let Some((space, rest)) = n.split_once('/') else { continue };
            l.player_loot |= n == "minecraft/loot_table/entities/player.json";
            if let Some(f) = rest.strip_prefix("function/").and_then(|f| f.strip_suffix(".mcfunction")) {
                let name = format!("{space}:{f}");
                match read(&name, &String::from_utf8_lossy(d)) {
                    Ok(f) => _ = l.functions.insert(name, Arc::new(f)),
                    Err(e) => crate::warning!("the function {name} is left out, as {e}"),
                }
            } else if let Some(t) = rest.strip_prefix("tags/function/").and_then(|t| t.strip_suffix(".json")) {
                let Ok(j) = serde_json::from_slice::<Json>(d) else {
                    crate::warning!("the list of functions {space}:{t} cannot be read");
                    continue;
                };
                let all = tags.entry(format!("{space}:{t}")).or_default();
                if j["replace"] == true {
                    all.clear();
                }
                all.extend(j["values"].as_array().into_iter().flatten().filter_map(|v| v.as_str().or(v["id"].as_str())).map(str::to_owned));
            }
        }
        fn gather(l: &Library, tags: &FxHashMap<String, Vec<String>>, t: &str, seen: &mut Vec<String>, out: &mut Vec<Arc<Function>>) {
            if seen.iter().any(|s| s == t) {
                return;
            }
            seen.push(t.to_owned());
            for v in tags.get(t).into_iter().flatten() {
                match v.strip_prefix('#') {
                    Some(t) => gather(l, tags, &full(t), seen, out),
                    None => out.extend(l.functions.get(&full(v)).filter(|f| !out.iter().any(|o| o.name == f.name)).cloned()),
                }
            }
        }
        for t in tags.keys() {
            let mut out = Vec::new();
            gather(&l, &tags, t, &mut Vec::new(), &mut out);
            l.tags.insert(t.clone(), out);
        }
        l
    }
}

/// Reads the text of a function. A line that ends in `\` goes on in the next one.
fn read(name: &str, text: &str) -> Result<Function, String> {
    let mut lines = Vec::new();
    let mut all = text.lines().map(str::trim);
    while let Some(first) = all.next() {
        let mut line = first.to_owned();
        while line.ends_with('\\') {
            line.pop();
            line += all.next().ok_or("its last line should go on")?;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('/') {
            return Err(format!("no line may begin with a slash: {line}"));
        }
        lines.push(match line.strip_prefix('$') {
            Some(l) => Line::Open(parts(l)?),
            None => Line::Plain(line.into()),
        });
    }
    let asks = lines.iter().any(|l| matches!(l, Line::Open(_)));
    Ok(Function { name: name.to_owned(), lines, asks })
}

/// Splits a line at its `$(name)`.
fn parts(line: &str) -> Result<Vec<(String, Option<String>)>, String> {
    let (mut out, mut text, mut rest) = (Vec::new(), String::new(), line);
    while let Some(i) = rest.find("$(") {
        let (name, after) = rest[i + 2..].split_once(')').ok_or("a $( is not closed")?;
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("$({name}) is no name"));
        }
        text += &rest[..i];
        out.push((std::mem::take(&mut text), Some(name.to_owned())));
        rest = after;
    }
    if out.is_empty() {
        return Err(format!("a line begins with $, but nothing has to be put in: {line}"));
    }
    text += rest;
    out.push((text, None));
    Ok(out)
}

/// How a value is written into a line.
pub(crate) fn written(n: &Nbt) -> String {
    match n {
        Nbt::String(s) => s.clone(),
        Nbt::Float(_) | Nbt::Double(_) => {
            // At most fifteen places, and none that are not needed.
            let v = match n {
                Nbt::Float(f) => *f as f64,
                n => n.as_float().unwrap_or(0.0),
            };
            let s = format!("{v:.15}");
            let s = s.trim_end_matches('0').trim_end_matches('.');
            // Java leaves out the nought before the point.
            match s.strip_prefix('-') {
                Some(r) if r.starts_with("0.") => format!("-{}", &r[1..]),
                None if s.starts_with("0.") => s[1..].to_owned(),
                _ => s.to_owned(),
            }
        }
        n => match n.as_int() {
            Some(i) => i.to_string(),
            None => crate::snbt::tight(n),
        },
    }
}

impl Function {
    /// Its lines with everything put in.
    pub fn filled(&self, with: Option<&Compound>) -> Result<Vec<Arc<str>>, String> {
        let one = |l: &Line| match l {
            Line::Plain(t) => Ok(t.clone()),
            Line::Open(parts) => {
                let mut out = String::new();
                for (t, name) in parts {
                    out += t;
                    if let Some(n) = name {
                        let v = with.and_then(|c| c.get(n)).ok_or_else(|| format!("The function {} needs to be told {n}", self.name))?;
                        out += &written(v);
                    }
                }
                Ok(out.into())
            }
        };
        self.lines.iter().map(one).collect()
    }
}

#[test]
fn functions() {
    let f = read("a:b", "# hello\nsay one \\\n   two\n\n$say $(x) and $(y)!\n").unwrap();
    assert_eq!(f.lines[0], Line::Plain("say one two".into()));
    assert!(f.asks && f.filled(None).is_err());
    let with = crate::snbt::parse(r#"{x:1.50d,y:"z"}"#).unwrap().0;
    assert_eq!(&*f.filled(with.as_compound()).unwrap()[1], "say 1.5 and z!");
    assert!(read("a:b", "/say hi").is_err() && read("a:b", "$say hi").is_err() && read("a:b", "say \\").is_err());
    let j = |t: &str| meant(&serde_json::from_str(t).unwrap());
    assert!(j(r#"{"min_format":94,"max_format":[129,0]}"#) && j(r#"{"formats":[48,200]}"#) && j(r#"{"min_format":[88,0],"max_format":129}"#));
    assert!(!j(r#"{"min_format":107,"max_format":120}"#) && !j(r#"{"formats":{"min_inclusive":1,"max_inclusive":2}}"#) && !j("{}"));
}
