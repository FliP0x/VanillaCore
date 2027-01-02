//! What a plugin made for Paper is made of, read without running any of it.

use std::io::Read;
use std::path::Path;

/// Larger ones are data, not code.
const LONGEST: usize = 16 << 20;
/// Libraries within libraries, no deeper.
pub(crate) const DEEPEST: u32 = 3;
/// How they name what only Mojang's and Paper's own classes have, in code and in texts.
const THEIRS: [&[u8]; 8] = [b"io/papermc/paper/dialog/", b"connection/configuration/", b"org/eclipse/aether/", b"getHandle", b"net/minecraft/", b"net.minecraft.", b"org/bukkit/craftbukkit/", b"org.bukkit.craftbukkit"];

/// Whether a plugin reaches for Mojang's or Paper's own classes, behind the interface that is meant for plugins.
pub fn reaches_deep(jar: &Path) -> bool {
    std::fs::read(jar).is_ok_and(|d| any(&d, DEEPEST, &|n| n.ends_with(".class"), &mut |_, d| deep(d)))
}

pub(crate) fn deep(class: &[u8]) -> bool {
    THEIRS.iter().any(|t| has(class, t))
}

pub(crate) fn has(d: &[u8], what: &[u8]) -> bool {
    // Most of it is ruled out by one letter, which compilers are good at.
    d.windows(what.len()).any(|w| w[0] == what[0] && w == what)
}

/// Whether something is so for any of the wanted files in a jar, or in a jar within it.
pub(crate) fn any(d: &[u8], deep: u32, wants: &impl Fn(&str) -> bool, is: &mut impl FnMut(&str, &[u8]) -> bool) -> bool {
    let n2 = |i: usize| d.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let n4 = |i: usize| d.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    // The list of what is in it is at the end, before a remark that is hardly ever there.
    let Some(end) = (0..=d.len().saturating_sub(22)).rev().take(1 << 16).find(|i| d[*i..].starts_with(b"PK\x05\x06")) else { return false };
    let mut one = |at: &mut usize| -> Option<bool> {
        let i = *at;
        let (how, packed, full) = (n2(i + 10)?, n4(i + 20)?, n4(i + 24)?);
        let (name, more, remark) = (n2(i + 28)?, n2(i + 30)?, n2(i + 32)?);
        *at = i + 46 + name + more + remark;
        let name = std::str::from_utf8(d.get(i + 46..i + 46 + name)?).unwrap_or_default();
        let within = deep > 0 && name.ends_with(".jar");
        if full > LONGEST || !(within || wants(name)) {
            return Some(false);
        }
        let from = n4(i + 42)?;
        let from = from + 30 + n2(from + 26)? + n2(from + 28)?;
        let raw = d.get(from..from + packed)?;
        let mut made = Vec::new();
        let data = match how {
            0 => raw,
            8 => {
                flate2::read::DeflateDecoder::new(raw).take(LONGEST as u64).read_to_end(&mut made).ok()?;
                &made
            }
            _ => return Some(false),
        };
        Some(if within { any(data, deep - 1, wants, is) } else { is(name, data) })
    };
    let Some(mut at) = n4(end + 16) else { return false };
    while d.get(at..at + 4) == Some(b"PK\x01\x02") {
        let before = at;
        if one(&mut at) == Some(true) {
            return true;
        }
        if at == before {
            break;
        }
    }
    false
}

/// The files in an archive that are wanted, by their names.
pub fn files(d: &[u8], wants: impl Fn(&str) -> bool) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    any(d, 0, &wants, &mut |n, d| {
        if !n.ends_with('/') {
            out.push((n.to_owned(), d.to_vec()));
        }
        false
    });
    out
}

/// Whether a plugin has data packs in it, and hands them to the server.
pub fn hands_packs(d: &[u8]) -> bool {
    has(d, b"pack.mcmeta") && any(d, 0, &|n| n.ends_with(".class"), &mut |_, d| has(d, b"discoverPack"))
}

/// What a data pack brings that this server takes no notice of, in plain words, and whether there is anything else in it.
/// The names are those of its files from the name of the space on, as in `minecraft/recipe/stick.json`.
pub fn unheeded<'a>(names: impl Iterator<Item = &'a str>) -> (std::collections::BTreeSet<String>, bool) {
    let (mut out, mut more) = (std::collections::BTreeSet::new(), false);
    for n in names {
        let mut w = n.split('/').skip(1);
        let (Some(kind), Some(_)) = (w.next(), w.next()) else { continue };
        match kind {
            "advancement" | "dialog" | "function" | "item_modifier" | "loot_table" | "predicate" | "recipe" | "tags" => more = true,
            "dimension_type" | "dimension" => _ = out.insert("It changes how worlds are made up, such as how high one can build. That is fixed here".into()),
            "enchantment" if n.starts_with("minecraft/") => _ = out.insert("It changes enchantments of the game itself. Where to find them and what they cost counts, but what they do stays as it is".into()),
            "enchantment" => more = true,
            "worldgen" | "structure" => _ = out.insert("It changes how the land is made, and new kinds of land or buildings do not appear here yet".into()),
            k => _ = out.insert(format!("It brings its own things of the kind {}, which this server does not take yet", k.replace('_', " "))),
        }
    }
    (out, more)
}

/// Says which plugins of a folder reach deep: `JARS=folder cargo test -p vs-plugin reach -- --ignored --nocapture`
#[test]
#[ignore]
fn reach() {
    let start = std::time::Instant::now();
    let mut all: Vec<_> = std::fs::read_dir(std::env::var("JARS").unwrap()).unwrap().map(|f| f.unwrap().path()).collect();
    all.sort();
    let (deep, light): (Vec<_>, Vec<_>) = all.iter().partition(|p| reaches_deep(p));
    let names = |l: Vec<&std::path::PathBuf>| l.iter().map(|p| p.file_stem().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
    println!("{} deep: {}\n{} light: {}\n{:?}", deep.len(), names(deep), light.len(), names(light), start.elapsed());
}
