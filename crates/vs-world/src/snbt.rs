//! The text form of tags, as in `{Size:0,NoAI:1b,Item:{id:"minecraft:dirt",count:3}}`.

use crate::entity::born;
use crate::entity::living::{Effect, Gear};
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

/// What is in there by its names, in the order in which Mojang's game writes them.
fn in_order(c: &Compound) -> Vec<&(String, Nbt)> {
    let mut l: Vec<_> = c.0.iter().collect();
    l.sort_by(|a, b| a.0.cmp(&b.0));
    l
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
        Nbt::Compound(c) => all("{", &in_order(c), '}', |(k, v)| format!("{}: {}", key(k), show(v))),
        Nbt::ByteArray(l) => all("[B; ", l, ']', |n| format!("{n}B")),
        Nbt::IntArray(l) => all("[I; ", l, ']', i32::to_string),
        Nbt::LongArray(l) => all("[L; ", l, ']', |n| format!("{n}L")),
    }
}

/// The same without spaces, the way macros put it into a line.
pub fn tight(v: &Nbt) -> String {
    fn all(open: &str, list: impl Iterator<Item = String>, close: char) -> String {
        format!("{open}{}{close}", list.collect::<Vec<_>>().join(","))
    }
    match v {
        Nbt::List(l) => all("[", l.iter().map(tight), ']'),
        Nbt::Compound(c) => all("{", in_order(c).into_iter().map(|(k, v)| {
            let one = show(&Compound::new().with(k, 0i8).into());
            format!("{}:{}", &one[1..one.len() - 5], tight(v))
        }), '}'),
        Nbt::ByteArray(l) => all("[B;", l.iter().map(|n| format!("{n}B")), ']'),
        Nbt::IntArray(l) => all("[I;", l.iter().map(i32::to_string), ']'),
        Nbt::LongArray(l) => all("[L;", l.iter().map(|n| format!("{n}L")), ']'),
        v => show(v),
    }
}

/// `CompoundTag.merge`: compounds are put together, everything else is replaced.
pub fn merge(to: &mut Compound, from: &Compound) {
    for (k, v) in from.entries() {
        match (to.0.iter_mut().find(|(n, _)| n == k), v) {
            (Some((_, Nbt::Compound(a))), Nbt::Compound(b)) => merge(a, b),
            _ => to.set(k, v.clone()),
        }
    }
}

/// Changes a new entity the way the text after `/summon` says. Unknown keys do nothing, as in Mojang's game.
/// What sets a mob apart, in the words of Mojang's files: the other way round from `apply`.
pub fn describe(e: &Entity, c: &mut Compound) {
    for (k, v) in [("NoGravity", e.flags.no_gravity), ("Silent", e.flags.silent), ("Glowing", e.flags.glowing), ("CustomNameVisible", e.flags.name_shown), ("Invisible", e.flags.invisible)] {
        c.set(k, v);
    }
    c.set("TicksFrozen", e.frozen);
    let kind = e.kind;
    let Some(m) = mob::of(e) else { return };
    if kind == entity::ARMOR_STAND {
        for (k, b) in [("Small", bit::SMALL), ("ShowArms", bit::ARMS), ("NoBasePlate", bit::NO_PLATE), ("Marker", bit::GHOSTLY)] {
            c.set(k, m.is(b));
        }
        let mut pose = Compound::new();
        c.set("DisabledSlots", m.look);
        PARTS.iter().zip(m.posed).for_each(|(k, p)| pose.set(k, p.map(Nbt::Float).to_vec()));
        c.set("Pose", pose);
        return;
    }
    for (k, b) in [("NoAI", bit::NO_AI), ("PersistenceRequired", bit::STAYS), ("LeftHanded", bit::LEFT_HANDED), ("CanPickUpLoot", bit::LOOTS)] {
        c.set(k, m.is(b));
    }
    // These always do.
    if matches!(kind, entity::DOLPHIN | entity::FOX | entity::PANDA | entity::SULFUR_CUBE | entity::VILLAGER) {
        c.set("CanPickUpLoot", true);
    }
    let of = |all: &[u16]| all.contains(&kind);
    let mut mark = |k: &str, b: u32, only: bool| if only { c.set(k, m.is(b)) };
    mark("Tame", bit::TAME, of(&[entity::WOLF, entity::CAT, entity::PARROT, entity::HORSE, entity::DONKEY, entity::MULE, entity::LLAMA, entity::TRADER_LLAMA, entity::SKELETON_HORSE, entity::ZOMBIE_HORSE, entity::NAUTILUS, entity::ZOMBIE_NAUTILUS]));
    mark("Sheared", bit::SHEARED, kind == entity::SHEEP);
    mark("sheared", bit::SHEARED, kind == entity::BOGGED);
    mark("powered", bit::CHARGED, kind == entity::CREEPER);
    mark("ignited", bit::LIT, kind == entity::CREEPER);
    mark("SkeletonTrap", bit::TRAP, kind == entity::SKELETON_HORSE);
    mark("has_egg", bit::HAS_EGG, kind == entity::TURTLE);
    mark("HasNectar", bit::NECTAR, kind == entity::BEE);
    mark("BatFlags", bit::RESTING, kind == entity::BAT);
    mark("Trusting", bit::TAME, kind == entity::OCELOT);
    mark("HasStung", bit::STUNG, kind == entity::BEE);
    mark("PlayerCreated", bit::BUILT, kind == entity::IRON_GOLEM);
    mark("CanBreakDoors", bit::BREAKS_DOORS, of(&[entity::ZOMBIE, entity::HUSK, entity::DROWNED, entity::ZOMBIE_VILLAGER, entity::ZOMBIFIED_PIGLIN]));
    mark("ChestedHorse", bit::CHEST, of(&[entity::DONKEY, entity::MULE, entity::LLAMA, entity::TRADER_LLAMA]));
    if kind == entity::TADPOLE {
        c.set("Age", m.age);
        c.set("AgeLocked", m.is(bit::AGE_LOCKED));
    } else if m.brain.ageable {
        c.set("Age", m.age);
        c.set("AgeLocked", m.is(bit::AGE_LOCKED));
        c.set("InLove", m.love);
    } else if mob::has_young(kind) || m.age < 0 {
        c.set("IsBaby", m.age < 0);
    }
    if let Some(o) = m.owner {
        c.set("Owner", crate::save::Save::save(&o));
    }
    if of(&[entity::WOLF, entity::CAT, entity::PARROT, entity::FOX]) {
        c.set("Sitting", m.sitting);
    }
    if of(&[entity::SHEEP, entity::SHULKER]) {
        c.set("Color", m.colour as i8);
    } else if of(&[entity::WOLF, entity::CAT]) {
        c.set("CollarColor", m.colour as i8);
    }
    if of(&[entity::SLIME, entity::MAGMA_CUBE, entity::SULFUR_CUBE]) {
        c.set("Size", m.size - 1);
    }
    let name = data().entities[kind as usize].name.as_str();
    if let Some(v) = data().entries(&format!("{name}_variant")).get(m.look as usize) {
        c.set("variant", v.as_str());
    }
    match kind {
        entity::GOAT => {
            c.set("IsScreamingGoat", m.look != 0);
            c.set("HasLeftHorn", m.look2 & 1 == 0);
            c.set("HasRightHorn", m.look2 & 2 == 0);
        }
        entity::MOOSHROOM => {
            c.set("Type", if m.look == 1 { "brown" } else { "red" });
            if let Some(l) = m.stew.as_ref().and_then(|s| crate::told::nbt(s).compound("components")?.get("minecraft:suspicious_stew_effects").cloned()) {
                c.set("stew_effects", l);
            }
        }
        entity::RABBIT => c.set("RabbitType", m.look),
        entity::FOX => c.set("Type", if m.look == 1 { "snow" } else { "red" }),
        entity::SNOW_GOLEM => c.set("Pumpkin", !m.is(bit::SHEARED)),
        entity::PARROT | entity::LLAMA | entity::TRADER_LLAMA | entity::TROPICAL_FISH => c.set("Variant", m.look),
        entity::HORSE => c.set("Variant", m.look | m.look2 << 8),
        entity::PUFFERFISH => c.set("PuffState", m.look),
        entity::PANDA => {
            c.set("MainGene", GENES[m.look.clamp(0, 6) as usize]);
            c.set("HiddenGene", GENES[m.look2.clamp(0, 6) as usize]);
        }
        entity::ENDERMAN => {
            if let Some(s) = m.carries {
                c.set("carriedBlockState", crate::paper::state_name(s));
            }
        }
        entity::SHULKER => c.set("Peek", m.look2 as i8),
        entity::CREEPER => {
            let own = e.whim.as_ref().map_or((None, None), |w| (w.fuse, w.power));
            c.set("Fuse", own.0.unwrap_or(30));
            c.set("ExplosionRadius", own.1.unwrap_or(3));
        }
        _ => {}
    }
    if crate::entity::vehicle::is_horse(kind) {
        c.set("Temper", m.temper);
        c.set("EatingHaystack", m.is(bit::EATING));
        c.set("Bred", m.is(bit::BRED));
        if of(&[entity::LLAMA, entity::TRADER_LLAMA]) {
            c.set("Strength", m.size);
        }
    }
    if let Some(p) = m.home {
        c.set("home", Nbt::IntArray(vec![p.x, p.y, p.z]));
    }
    if let Some(p) = m.flower {
        c.set("flower_pos", Nbt::IntArray(vec![p.x, p.y, p.z]));
    }
    let mut odds = Compound::new();
    Gear::ALL.iter().zip(m.drops).filter(|(_, d)| *d != 0.085).for_each(|(g, d)| odds.set(g.name(), d));
    if !odds.0.is_empty() {
        c.set("drop_chances", odds);
    }
    if let Some(t) = &m.trade {
        t.describe(c);
    }
}

const GENES: [&str; 7] = ["normal", "lazy", "worried", "playful", "brown", "weak", "aggressive"];

const PARTS: [&str; 6] = ["Head", "Body", "LeftArm", "RightArm", "LeftLeg", "RightLeg"];

pub fn apply(e: &mut Entity, c: &Compound) {
    let on = |k: &str| c.int(k).map(|v| v != 0);
    if let Some(v) = on("NoGravity") {
        e.flags.no_gravity = v;
    }
    if let Some(l) = crate::entity::lead::Lead::told(c) {
        e.lead = Some(l);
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
        e.vel = [x, y, z].map(|v| if v.abs() > 10.0 { 0.0 } else { v });
    }
    for (k, to) in [("Air", &mut e.air), ("Fire", &mut e.fire), ("TicksFrozen", &mut e.frozen), ("PortalCooldown", &mut e.portal_wait)] {
        if let Some(n) = c.int(k) {
            *to = n as i32;
        }
    }
    if let Some(d) = c.float("fall_distance") {
        e.fall = d;
    }
    if let Some(n) = c.int("invulnerable_time") {
        e.safe_until = e.ticks + n as i32;
    }
    if let (Some(Nbt::IntArray(p)), Some(l)) = (c.get("sleeping_pos"), &mut e.living)
        && let [x, y, z] = p[..]
    {
        l.sleeping = Some(crate::pos::BlockPos::new(x, y, z));
        (e.pos, e.pose) = ([x as f64 + 0.5, y as f64 + 0.6875, z as f64 + 0.5], crate::entity::Pose::Sleeping);
    }
    if let Some(l) = &mut e.living {
        for a in c.list("attributes").iter().filter_map(Nbt::as_compound) {
            let name = a.str("id").unwrap_or_default().trim_start_matches("minecraft:");
            if let (Some(i), Some(v)) = (vs_data::ids::ATTRIBUTE_NAMES.iter().position(|n| *n == name), a.float("base")) {
                l.set_base(&[(i as u8, v)]);
            }
        }
        for f in c.list("active_effects").iter().filter_map(Nbt::as_compound) {
            if let Some(kind) = f.str("id").and_then(|n| data().entry("mob_effect", n.trim_start_matches("minecraft:"))) {
                let on = |k: &str| f.int(k).map(|v| v != 0);
                l.effects.retain(|x| x.kind != kind as u8);
                l.effects.push(Effect {
                    kind: kind as u8,
                    time: f.int("duration").unwrap_or(0) as i32,
                    level: f.int("amplifier").unwrap_or(0) as u8 as i32,
                    ambient: on("ambient").unwrap_or(false),
                    visible: on("show_particles").unwrap_or(true),
                });
                l.stale = true;
            }
        }
    }
    if !c.list("attributes").is_empty() || !c.list("active_effects").is_empty() {
        e.show_effects();
        e.work_out_attributes();
    }
    if let [yaw, more @ ..] = c.list("Rotation")
        && let Some(yaw) = yaw.as_float()
    {
        e.yaw = yaw as f32;
        e.pitch = more.first().and_then(Nbt::as_float).map_or(e.pitch, |p| p as f32);
    }
    if let Body::Xp(o) = &mut e.body {
        for (k, to) in [("Value", &mut o.value), ("Count", &mut o.count), ("Age", &mut o.age), ("Health", &mut o.health)] {
            c.int(k).into_iter().for_each(|n| *to = n as i32);
        }
    }
    if let Body::Item(i) = &mut e.body {
        if let Some(s) = c.compound("Item").map(Stack::read_nbt).filter(|s| !s.is_empty()) {
            i.stack = s;
        }
        if let Some(d) = c.int("PickupDelay") {
            i.delay = d as i32;
        }
        if let Some(a) = c.int("Age") {
            i.age = a as i32;
        }
        if let Some(h) = c.int("Health") {
            i.health = h as i32;
        }
        for (k, to) in [("Owner", &mut i.owner), ("Thrower", &mut i.thrower)] {
            if let Some(u) = c.get(k) {
                *to = crate::claims::read_uuid(u);
            }
        }
    }
    let kind = e.kind;
    if let Some(m) = mob::of_mut(e).filter(|_| kind == entity::ARMOR_STAND) {
        for (k, b) in [("Small", bit::SMALL), ("ShowArms", bit::ARMS), ("NoBasePlate", bit::NO_PLATE), ("Marker", bit::GHOSTLY)] {
            on(k).into_iter().for_each(|v| m.mark(b, v));
        }
        if let Some(pose) = c.compound("Pose") {
            for (k, to) in PARTS.iter().zip(&mut m.posed) {
                pose.list(k).iter().zip(to).for_each(|(n, v)| *v = n.as_float().unwrap_or(0.0) as f32);
            }
        }
        c.int("DisabledSlots").into_iter().for_each(|n| m.look = n as i32);
        on("Invisible").into_iter().for_each(|v| e.flags.invisible = v);
        if ["Small", "Marker"].iter().any(|k| c.get(k).is_some()) {
            e.resize();
        }
        e.resize();
    } else if let Some(m) = mob::of_mut(e) {
        for (k, b) in [("NoAI", bit::NO_AI), ("PersistenceRequired", bit::STAYS), ("Tame", bit::TAME), ("SkeletonTrap", bit::TRAP), ("powered", bit::CHARGED), ("has_egg", bit::HAS_EGG), ("HasNectar", bit::NECTAR), ("HasStung", bit::STUNG), ("AgeLocked", bit::AGE_LOCKED), ("Sheared", bit::SHEARED), ("sheared", bit::SHEARED), ("LeftHanded", bit::LEFT_HANDED), ("CanPickUpLoot", bit::LOOTS), ("ignited", bit::LIT), ("CanBreakDoors", bit::BREAKS_DOORS), ("PlayerCreated", bit::BUILT)] {
            if let Some(v) = on(k) {
                m.mark(b, v);
            }
        }
        if let Some(a) = c.int("Age").filter(|_| mob::has_young(kind) || kind == entity::TADPOLE) {
            m.age = a as i32;
        } else if on("IsBaby") == Some(true) {
            m.age = -24000;
        }
        if let Some(n) = c.int("ForcedAge") {
            m.spared = n as i32;
        }
        if let Some(n) = c.int("EggLayTime").filter(|_| kind == entity::CHICKEN).or(c.int("scute_time").filter(|_| kind == entity::ARMADILLO)) {
            m.clock = n as i32;
        }
        if let Some(v) = on("BatFlags").filter(|_| kind == entity::BAT) {
            m.mark(bit::RESTING, v);
        }
        if let Some(v) = on("Trusting").filter(|_| kind == entity::OCELOT) {
            m.mark(bit::TAME, v);
        }
        if kind == entity::GOAT
            && let Some(v) = on("IsScreamingGoat")
        {
            m.look = v as i32;
        }
        if kind == entity::PANDA {
            let gene = |k: &str| c.str(k).and_then(|n| GENES.iter().position(|g| *g == n));
            if let Some(g) = gene("MainGene") {
                m.look = g as i32;
            }
            if let Some(g) = gene("HiddenGene") {
                m.look2 = g as i32;
            }
        }
        if let Some(v) = c.int("RabbitType").filter(|_| kind == entity::RABBIT) {
            m.look = v as i32;
        }
        if let Some(v) = c.str("Type") {
            match kind {
                entity::FOX => m.look = (v == "snow") as i32,
                entity::MOOSHROOM => m.look = (v == "brown") as i32,
                _ => {}
            }
        }
        if kind == entity::MOOSHROOM && c.get("stew_effects").is_some() {
            m.stew = None;
        }
        if kind == entity::MOOSHROOM && !c.list("stew_effects").is_empty() {
            let tag = Compound::new().with("id", "minecraft:suspicious_stew").with("components", Compound::new().with("minecraft:suspicious_stew_effects", c.list("stew_effects").to_vec()));
            m.stew = Some(Stack::read_nbt(&tag));
        }
        if let Some(v) = on("Pumpkin").filter(|_| kind == entity::SNOW_GOLEM) {
            m.mark(bit::SHEARED, !v);
        }
        if let Some(v) = c.str("weather_state").and_then(|v| ["unaffected", "exposed", "weathered", "oxidized"].iter().position(|s| *s == v)) {
            m.look = v as i32;
        }
        if let Some(n) = c.int("next_weather_age").filter(|_| kind == entity::COPPER_GOLEM) {
            m.wild.get_or_insert_default().greens_at = if n == -1 { 0 } else { n };
        }
        if let Some(v) = c.int("Variant").filter(|_| matches!(kind, entity::PARROT | entity::LLAMA | entity::TRADER_LLAMA | entity::TROPICAL_FISH)) {
            m.look = v as i32;
        }
        if let Some(v) = c.int("Variant").filter(|_| kind == entity::HORSE) {
            (m.look, m.look2) = (v as i32 & 255, v as i32 >> 8 & 255);
        }
        if let Some(v) = c.int("PuffState").filter(|_| kind == entity::PUFFERFISH) {
            m.look = v.clamp(0, 2) as i32;
        }
        if let Some(v) = c.int("Peek").filter(|_| kind == entity::SHULKER) {
            m.look2 = v.clamp(0, 100) as i32;
        }
        if kind == entity::GOAT {
            for (k, b) in [("HasLeftHorn", 1), ("HasRightHorn", 2)] {
                on(k).into_iter().for_each(|has| m.look2 = if has { m.look2 & !b } else { m.look2 | b });
            }
        }
        if kind == entity::ENDERMAN {
            match c.get("carriedBlockState") {
                Some(Nbt::String(s)) => m.carries = crate::feature::template::state_of(s.trim_start_matches("minecraft:")).filter(|s| !s.is_air()),
                Some(Nbt::Compound(s)) => m.carries = crate::block_entity::read_state(s).filter(|s| !s.is_air()),
                _ => {}
            }
        }
        if crate::entity::vehicle::is_horse(kind) {
            c.int("Temper").into_iter().for_each(|n| m.temper = n as i32);
            for (k, b) in [("EatingHaystack", bit::EATING), ("Bred", bit::BRED)] {
                on(k).into_iter().for_each(|v| m.mark(b, v));
            }
        }
        if let Some(l) = c.compound("drop_chances") {
            for (g, d) in Gear::ALL.iter().zip(&mut m.drops) {
                l.float(g.name()).into_iter().for_each(|n| *d = n as f32);
            }
        }
        for (k, to) in [("home", &mut m.home), ("flower_pos", &mut m.flower)] {
            if let Some(Nbt::IntArray(p)) = c.get(k) {
                *to = if let [x, y, z] = p[..] { Some(crate::pos::BlockPos::new(x, y, z)) } else { None };
            }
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
        if let Some(n) = born::colour(c, "Color").or_else(|| born::colour(c, "CollarColor")) {
            m.colour = n;
        }
        if let Some(d) = c.compound("VillagerData").filter(|_| matches!(kind, entity::VILLAGER | entity::ZOMBIE_VILLAGER)) {
            let old = m.trade.take();
            m.trade = Some(Box::new(born::trader(d).like(old.as_deref())));
        }
        if let Some(t) = &mut m.trade {
            t.told(c);
        }
        if let Some(n) = c.int("InLove") {
            m.love = n as i32;
        }
        if let Some(n) = c.int("Size").filter(|_| matches!(kind, entity::SLIME | entity::MAGMA_CUBE)) {
            mob::set_size(e, n as i32 + 1);
        }
        e.resize();
    }
    if kind == entity::RABBIT && mob::of(e).is_some_and(|m| m.look == mob::KILLER) {
        mob::make_killer(e);
    }
    if on("ChestedHorse") == Some(true) && matches!(kind, entity::DONKEY | entity::MULE | entity::LLAMA | entity::TRADER_LLAMA) {
        mob::carry_chest(e);
    }
    crate::entity::ai::nether::told(e, c);
    crate::entity::whim::told_bangs(e, c);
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
