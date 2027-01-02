//! Gets what plugins made for Paper need, once, when there is the first of them: Java, and Paper from those who make it.
//! Nothing of theirs comes with Voxspire. What is made here from their files stays on this computer.

use sha2::{Digest, Sha256};
use std::error::Error;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use vs_world::say;

type Res<T> = Result<T, Box<dyn Error>>;

/// The Java that Minecraft wants.
const JAVA: u32 = 25;
/// Beside the program. `ours` comes with Voxspire, and all the rest is made from it.
const FOLDER: &str = "paper-support";
const PROGRAM: &str = if cfg!(windows) { "java.exe" } else { "java" };
/// Libraries that only Paper's own server uses.
const UNUSED: [&str; 5] = ["azure-json", "msal4j", "netty-transport-native-", "spark-paper", "log4j-slf4j2-impl"];

/// Whether there are plugins made for Paper in a folder.
fn wanted(plugins: &Path) -> bool {
    fs::read_dir(plugins).is_ok_and(|d| d.flatten().any(|f| f.path().extension().is_some_and(|e| e == "jar")))
}

/// Has everything ready for `vs_plugin::set_java`, if anybody needs it. The first time takes minutes.
pub fn ready(plugins: &Path) {
    // For trying things out, somebody can say where it is.
    if !wanted(plugins) || std::env::var_os("VOXSPIRE_LIGHT").is_some() {
        return;
    }
    let made = std::env::current_exe().map_err(Into::into).and_then(|e| make(&e.with_file_name(FOLDER)));
    match made {
        Ok(d) => vs_plugin::set_java(d.join("light"), d.join("deep")),
        Err(e) => vs_world::warning!("plugins made for Paper cannot run, as something they need is missing: {e}"),
    }
}

fn make(home: &Path) -> Res<PathBuf> {
    let ours = home.join("ours");
    let read = |n: &str| fs::read_to_string(ours.join(n)).map_err(|_| format!("the folder {} has to be beside the program, with {n} in it", ours.display()));
    let list = read("light.txt")?;
    let from = read("paper.txt")?;
    let mut from = from.split_whitespace();
    let (Some(url), Some(sum)) = (from.next(), from.next()) else { return Err("paper.txt says nothing".into()) };
    let made = home.join("made");
    // What it was made from. If something of that is new, only the quick part has to be done again.
    let mut h = Sha256::new();
    h.update(sum);
    for n in ["light.jar", "small.jar", "deep.jar", "make.jar", "light.txt"] {
        h.update(fs::read(ours.join(n))?);
    }
    let stamp = hex(&h.finalize());
    let java = java(&made)?;
    if fs::read_to_string(made.join("stamp.txt")).is_ok_and(|s| s == stamp) {
        fs::write(made.join("light/java.txt"), java.to_string_lossy().as_bytes())?;
        return Ok(made);
    }
    let start = Instant::now();
    let paper = made.join("paper");
    fs::create_dir_all(&paper)?;
    let jar = paper.join(format!("{}.jar", &sum[..16]));
    if !jar.exists() {
        say!("there is a plugin made for Paper: getting Paper from papermc.io, which happens only once");
        load(url, sum, &jar, "Paper")?;
    }
    say!("preparing Paper's and Minecraft's classes for plugins ...");
    // It fetches Minecraft from Mojang, checks it, and unpacks its libraries.
    run(Command::new(&java).current_dir(&paper).args(["-Dpaperclip.patchonly=true", "-jar"]).arg(&jar))?;
    let mut jars = Vec::new();
    find(&paper.join("libraries"), &mut jars)?;
    let mut server = Vec::new();
    find(&paper.join("versions"), &mut server)?;
    let server = server.first().ok_or("Paper did not unpack itself")?;
    let (light, deep) = (made.join("light"), made.join("deep"));
    for d in [&light, &deep] {
        _ = fs::remove_dir_all(d);
        fs::create_dir_all(d.join("lib"))?;
    }
    let list: Vec<&str> = list.split_whitespace().collect();
    let mut count = 0;
    for j in jars {
        let name = j.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // `gson` is `gson-2.15.0.jar`, but not `gson-more-1.jar`.
        let is = |n: &&str| name.strip_prefix(*n).is_some_and(|r| r.strip_prefix('-').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())));
        let to = if list.iter().any(is) {
            count += 1;
            &light
        } else if UNUSED.iter().any(|u| name.starts_with(u)) {
            continue;
        } else {
            &deep
        };
        put(&j, &to.join("lib").join(&name))?;
    }
    if count < list.len() {
        return Err(format!("Paper came with {count} of {} libraries", list.len()).into());
    }
    put(&ours.join("light.jar"), &light.join("light.jar"))?;
    put(&ours.join("small.jar"), &light.join("small.jar"))?;
    put(&ours.join("deep.jar"), &deep.join("deep.jar"))?;
    let mut path = vec![ours.join("make.jar"), deep.join("deep.jar")];
    find(&light.join("lib"), &mut path)?;
    // Every library, as it looks up what extends what.
    let all = deep.join("lib");
    run(Command::new(&java).arg("-cp").arg(std::env::join_paths(path)?).arg("light.Make").arg(server).arg(&all).arg(deep.join("paper.jar")))?;
    fs::write(light.join("java.txt"), java.to_string_lossy().as_bytes())?;
    fs::write(made.join("stamp.txt"), stamp)?;
    say!("plugins made for Paper can run now; that took {:.0} s", start.elapsed().as_secs_f32());
    Ok(made)
}

fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// The same file in another place, if the disk can do that.
fn put(from: &Path, to: &Path) -> Res<()> {
    if fs::hard_link(from, to).is_err() {
        fs::copy(from, to)?;
    }
    Ok(())
}

/// All jars below a folder.
fn find(d: &Path, to: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for f in fs::read_dir(d)?.flatten() {
        let p = f.path();
        if p.is_dir() {
            find(&p, to)?;
        } else if p.extension().is_some_and(|e| e == "jar") {
            to.push(p);
        }
    }
    Ok(())
}

fn run(c: &mut Command) -> Res<()> {
    quiet(c);
    let o = c.output().map_err(|e| format!("{} cannot be started: {e}", c.get_program().to_string_lossy()))?;
    if !o.status.success() {
        let t = String::from_utf8_lossy(&o.stderr).into_owned() + &String::from_utf8_lossy(&o.stdout);
        vs_world::note!("{t}");
        return Err(t.lines().find(|l| l.contains("Exception") || l.contains("rror") || l.contains("ailed")).unwrap_or("Java gave up").to_owned().into());
    }
    Ok(())
}

fn quiet(_c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        _c.creation_flags(CREATE_NO_WINDOW);
    }
}

// ---- Java ----

fn new_enough(java: &Path) -> bool {
    let mut c = Command::new(java);
    quiet(&mut c);
    // `openjdk version "25.0.1" 2025-10-21`
    let Ok(o) = c.arg("-version").output() else { return false };
    let t = String::from_utf8_lossy(&o.stderr).into_owned() + &String::from_utf8_lossy(&o.stdout);
    let n = t.split('"').nth(1).and_then(|v| v.split(['.', '-', '+']).next()?.parse::<u32>().ok());
    n.is_some_and(|n| n >= JAVA) && t.contains("64-Bit")
}

/// A Java that is there already, or a new one just for this.
fn java(made: &Path) -> Res<PathBuf> {
    let own = made.join("java");
    let mut known = Vec::new();
    for d in fs::read_dir(&own).into_iter().flatten().flatten() {
        // On a Mac it lies deeper, and Voxspire is not made for that.
        known.push(d.path().join("bin").join(PROGRAM));
    }
    known.extend(std::env::var_os("JAVA_HOME").map(|h| Path::new(&h).join("bin").join(PROGRAM)));
    known.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths).map(|d| d.join(PROGRAM)));
    if let Some(j) = known.into_iter().find(|j| j.is_file() && new_enough(j)) {
        return Ok(std::path::absolute(j)?);
    }
    let os = if cfg!(windows) { "windows" } else { "linux" };
    let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x64" };
    let ask = format!("https://api.adoptium.net/v3/assets/latest/{JAVA}/hotspot?architecture={arch}&image_type=jre&os={os}&vendor=eclipse");
    say!("plugins made for Paper need Java {JAVA}: getting it from adoptium.net, which happens only once");
    let text = agent().get(&ask).call().map_err(|e| format!("adoptium.net: {e}"))?.body_mut().read_to_string()?;
    let v: serde_json::Value = serde_json::from_str(&text)?;
    let p = &v[0]["binary"]["package"];
    let (Some(url), Some(sum), Some(name)) = (p["link"].as_str(), p["checksum"].as_str(), p["name"].as_str()) else { return Err("adoptium.net has no such Java".into()) };
    fs::create_dir_all(&own)?;
    let file = own.join(if name.ends_with(".zip") { "java.zip" } else { "java.tar.gz" });
    load(url, sum, &file, "Java")?;
    // Windows has one as well since version 10, which also knows zip files.
    let tar = std::env::var_os("SystemRoot").map_or("tar".into(), |r| Path::new(&r).join("System32/tar.exe"));
    run(Command::new(tar).current_dir(&own).arg("-xf").arg(file.file_name().unwrap_or_default()))?;
    _ = fs::remove_file(&file);
    let found = fs::read_dir(&own)?.flatten().map(|d| d.path().join("bin").join(PROGRAM)).find(|j| j.is_file() && new_enough(j));
    Ok(std::path::absolute(found.ok_or("the Java from adoptium.net does not run here")?)?)
}

// ---- the net ----

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(20))).timeout_recv_response(Some(Duration::from_secs(30))).user_agent("Voxspire").https_only(true).build().into()
}

/// Loads a file and only keeps it if it is what it should be.
fn load(url: &str, sum: &str, to: &Path, what: &str) -> Res<()> {
    let r = agent().get(url).call().map_err(|e| format!("{what} cannot be loaded: {e}"))?;
    let size = r.headers().get("content-length").and_then(|l| l.to_str().ok()?.parse::<u64>().ok()).unwrap_or(0);
    let mut from = r.into_body().into_with_config().limit(1 << 30).reader();
    let half = to.with_extension("part");
    let mut f = fs::File::create(&half)?;
    let (mut h, mut buf, mut n) = (Sha256::new(), vec![0; 1 << 16], 0u64);
    let mut last = Instant::now();
    loop {
        let k = from.read(&mut buf).map_err(|e| format!("{what} broke off: {e}"))?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        f.write_all(&buf[..k])?;
        n += k as u64;
        if last.elapsed() > Duration::from_secs(5) {
            last = Instant::now();
            say!("{what}: {} of {} MB", n >> 20, size >> 20);
        }
    }
    drop(f);
    if hex(&h.finalize()) != sum.to_lowercase() {
        _ = fs::remove_file(&half);
        return Err(format!("{what} arrived damaged; the next start tries again").into());
    }
    fs::rename(half, to)?;
    Ok(())
}
