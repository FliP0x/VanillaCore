//! The text form of tags, as in `{Size:0,NoAI:1b,Item:{id:"minecraft:dirt",count:3}}`.

use crate::entity::living::Gear;
use crate::entity::mob::{self, bit};
use crate::entity::{Body, Entity};
use crate::item::Stack;
use crate::save::Save as _;
use vs_data::data;
use vs_data::ids::entity;
use vs_net::nbt::{Compound, Nbt};

struct Text<'a> {
    left: &'a str,
}

/// Reads one value and returns what follows it.
pub fn parse(s: &str) -> Result<(Nbt, &str), String> {
    let mut t = Text { left: s };
    let v = t.value(0)?;
    Ok((v, t.left))
}

/// Reads what stands between the brackets behind an item's name, and what follows them.
pub fn item<'a>(name: &str, s: &'a str) -> Result<(Stack, &'a str), String> {
    let (mut all, mut left) = (Compound::new(), s.trim_start());
    while !left.starts_with(']') {
        let end = left.find(['=', ']']).ok_or("Missing ]")?;
        let key = left[..end].trim();
        let key = if key.contains(':') { key.to_owned() } else { format!("minecraft:{key}") };
        let v = left[end..].strip_prefix('=').ok_or(format!("Missing value of {key}"))?;
        let (v, rest) = parse(v)?;
        let c = Compound::new().with("id", name).with("components", Compound::new().with(&key, v.clone()));
        if Stack::read_nbt(&c) == Stack::read_nbt(&Compound::new().with("id", name)) {
            return Err(format!("Cannot set {key} here"));
        }
        all = all.with(&key, v);
        left = rest.trim_start();
        left = left.strip_prefix(',').unwrap_or(left).trim_start();
    }
    Ok((Stack::read_nbt(&Compound::new().with("id", name).with("components", all)), &left[1..]))
}

impl Text<'_> {
    fn peek(&mut self) -> Option<char> {
        self.left = self.left.trim_start();
        self.left.chars().next()
    }

    fn eat(&mut self, c: char) -> bool {
        let yes = self.peek() == Some(c);
        if yes {
            self.left = &self.left[c.len_utf8()..];
        }
        yes
    }

    fn need(&mut self, c: char) -> Result<(), String> {
        if self.eat(c) { Ok(()) } else { Err(format!("Expected '{c}' at: {}", self.left.chars().take(20).collect::<String>())) }
    }

    fn word(&mut self) -> Result<(String, bool), String> {
        match self.peek() {
            Some(q @ ('"' | '\'')) => {
                let mut out = String::new();
                let mut escaped = false;
                for (i, c) in self.left.char_indices().skip(1) {
                    if escaped {
                        out.push(c);
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else if c == q {
                        self.left = &self.left[i + 1..];
                        return Ok((out, true));
                    } else {
                        out.push(c);
                    }
                }
                Err("A quote is not closed".into())
            }
            _ => {
                let n = self.left.find(|c: char| !(c.is_alphanumeric() || "_-+.".contains(c))).unwrap_or(self.left.len());
                if n == 0 {
                    return Err(format!("Expected a value at: {}", self.left.chars().take(20).collect::<String>()));
                }
                let (w, rest) = self.left.split_at(n);
                let w = w.to_owned();
                self.left = rest;
                Ok((w, false))
            }
        }
    }

    fn value(&mut self, depth: u32) -> Result<Nbt, String> {
        if depth > 64 {
            return Err("Nested too deeply".into());
        }
        if self.eat('{') {
            let mut c = Compound::new();
            while !self.eat('}') {
                let k = self.word()?.0;
                self.need(':')?;
                let v = self.value(depth + 1)?;
                c.set(&k, v);
                if !self.eat(',') {
                    self.need('}')?;
                    break;
                }
            }
            return Ok(Nbt::Compound(c));
        }
        if self.eat('[') {
            let left = self.left.trim_start();
            let kind = left.chars().next().filter(|k| "BIL".contains(*k) && left[1..].trim_start().starts_with(';'));
            if kind.is_some() {
                self.left = left[1..].trim_start().split_at(1).1;
            }
            let mut l = Vec::new();
            while !self.eat(']') {
                l.push(self.value(depth + 1)?);
                if !self.eat(',') {
                    self.need(']')?;
                    break;
                }
            }
            let ints = l.iter().filter_map(Nbt::as_int);
            return Ok(match kind {
                Some('B') => Nbt::ByteArray(ints.map(|i| i as i8).collect()),
                Some('I') => Nbt::IntArray(ints.map(|i| i as i32).collect()),
                Some('L') => Nbt::LongArray(ints.collect()),
                _ => Nbt::List(l),
            });
        }
        let (w, quoted) = self.word()?;
        if quoted {
            return Ok(Nbt::String(w));
        }
        Ok(plain(&w).unwrap_or(Nbt::String(w)))
    }
}

fn plain(w: &str) -> Option<Nbt> {
    match w {
        "true" => return Some(Nbt::Byte(1)),
        "false" => return Some(Nbt::Byte(0)),
        _ => {}
    }
    let (n, last) = w.split_at(w.len() - w.chars().last()?.len_utf8());
    match last {
        "b" | "B" => n.parse().ok().map(Nbt::Byte),
        "s" | "S" => n.parse().ok().map(Nbt::Short),
        "l" | "L" => n.parse().ok().map(Nbt::Long),
        "f" | "F" => n.parse().ok().map(Nbt::Float),
        "d" | "D" => n.parse().ok().map(Nbt::Double),
        _ if w.starts_with(|c: char| c.is_ascii_digit() || "-+.".contains(c)) => w.parse().ok().map(Nbt::Int).or_else(|| w.parse().ok().map(Nbt::Double)),
        _ => None,
    }
}

/// Writes a value the way it could be read again.
pub fn show(v: &Nbt) -> String {
    let quoted = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    let key = |k: &str| if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || "_-.+".contains(c)) { k.to_owned() } else { quoted(k) };
    fn all<T>(open: &str, list: &[T], close: char, f: impl Fn(&T) -> String) -> String {
        format!("{open}{}{close}", list.iter().map(f).collect::<Vec<_>>().join(", "))
    }
    match v {
        Nbt::Byte(n) => format!("{n}b"),
        Nbt::Short(n) => format!("{n}s"),
        Nbt::Int(n) => n.to_string(),
        Nbt::Long(n) => format!("{n}L"),
        Nbt::Float(n) => format!("{n:?}f"),
        Nbt::Double(n) => format!("{n:?}d"),
        Nbt::String(s) => quoted(s),
        Nbt::List(l) => all("[", l, ']', show),
        Nbt::Compound(c) => all("{", &c.0, '}', |(k, v)| format!("{}: {}", key(k), show(v))),
        Nbt::ByteArray(l) => all("[B; ", l, ']', |n| format!("{n}B")),
        Nbt::IntArray(l) => all("[I; ", l, ']', i32::to_string),
        Nbt::LongArray(l) => all("[L; ", l, ']', |n| format!("{n}L")),
    }
}

/// Changes a new entity the way the text after `/summon` says. Unknown keys do nothing, as in Mojang's game.
pub fn apply(e: &mut Entity, c: &Compound) {
    let on = |k: &str| c.int(k).map(|v| v != 0);
    if let Some(v) = on("NoGravity") {
        e.flags.no_gravity = v;
    }
    if let Some(v) = on("Invulnerable") {
        e.flags.invulnerable = v;
    }
    if let Some(v) = on("Silent") {
        e.flags.silent = v;
    }
    if let Some(v) = on("Glowing") {
        e.flags.glowing = v;
    }
    if let Some(v) = on("CustomNameVisible") {
        e.flags.name_shown = v;
    }
    match c.get("CustomName") {
        Some(Nbt::String(s)) => e.name = Some(Compound::new().with("text", s.as_str()).into()),
        Some(v @ Nbt::Compound(_)) => e.name = Some(v.clone()),
        _ => {}
    }
    e.tags.extend(c.list("Tags").iter().filter_map(Nbt::as_str).map(str::to_owned));
    if let [x, y, z] = c.list("Motion")
        && let (Some(x), Some(y), Some(z)) = (x.as_float(), y.as_float(), z.as_float())
    {
        e.vel = [x, y, z];
    }
    if let [yaw, ..] = c.list("Rotation")
        && let Some(yaw) = yaw.as_float()
    {
        e.yaw = yaw as f32;
    }
    if let Body::Item(i) = &mut e.body {
        if let Some(s) = c.compound("Item").map(Stack::read_nbt).filter(|s| !s.is_empty()) {
            i.stack = s;
        }
        if let Some(d) = c.int("PickupDelay") {
            i.delay = d as i32;
        }
    }
    let kind = e.kind;
    if let Some(m) = mob::of_mut(e) {
        for (k, b) in [("NoAI", bit::NO_AI), ("PersistenceRequired", bit::STAYS), ("Tame", bit::TAME), ("powered", bit::CHARGED), ("has_egg", bit::HAS_EGG), ("HasNectar", bit::NECTAR), ("HasStung", bit::STUNG)] {
            if let Some(v) = on(k) {
                m.mark(b, v);
            }
        }
        if let Some(a) = c.int("Age") {
            m.age = a as i32;
        } else if on("IsBaby") == Some(true) {
            m.age = -24000;
        }
        if kind == entity::GOAT
            && let Some(v) = on("IsScreamingGoat")
        {
            m.look = v as i32;
        }
        if kind == entity::PANDA {
            let gene = |k: &str| c.str(k).and_then(|n| ["normal", "lazy", "worried", "playful", "brown", "weak", "aggressive"].iter().position(|g| *g == n));
            if let Some(g) = gene("MainGene") {
                m.look = g as i32;
            }
            if let Some(g) = gene("HiddenGene") {
                m.look2 = g as i32;
            }
        }
        if let Some(v) = c.str("Type").filter(|_| kind == entity::FOX) {
            m.look = (v == "snow") as i32;
        }
        if let Some(v) = c.int("Variant").filter(|_| matches!(kind, entity::PARROT | entity::LLAMA | entity::TRADER_LLAMA)) {
            m.look = v as i32;
        }
        if let Some(v) = c.str("variant").and_then(|v| data().entry(&format!("{}_variant", data().entities[kind as usize].name), v.trim_start_matches("minecraft:"))) {
            m.look = v as i32;
        }
        if let Some(o) = c.get("Owner") {
            let mut u = 0u128;
            u.load(o);
            m.owner = Some(u);
            m.mark(bit::TAME, true);
        }
        if let Some(v) = on("Sitting") {
            m.sitting = v;
        }
        if let Some(n) = c.int("InLove") {
            m.love = n as i32;
        }
        if let Some(n) = c.int("Size").filter(|_| matches!(kind, entity::SLIME | entity::MAGMA_CUBE)) {
            mob::set_size(e, n as i32 + 1);
        }
        e.resize();
    }
    crate::entity::ai::nether::told(e, c);
    for (k, v) in c.compound("equipment").into_iter().flat_map(|c| c.entries()) {
        if let (Some(g), Some(v)) = (Gear::by_name(k), v.as_compound())
            && let Some(s) = e.gear_mut(g)
        {
            *s = Stack::read_nbt(v);
        }
    }
    if let (Some(h), Some(l)) = (c.float("Health"), &mut e.living) {
        l.health = h as f32;
    }
}
