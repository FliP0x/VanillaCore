//! What enchantments from data packs do. Mojang's own are made where they act and cost nothing here. Those of packs are read from
//! their files: numbers they change, and things that happen when somebody hits, is hit, moves or just wears them.

use crate::entity::living::{Gear, Op};
use crate::entity::tnt::Blast;
use crate::entity::{Entity, Harm};
use crate::feature::provider;
use crate::geo::V3;
use crate::item::Stack;
use crate::pos::{PosExt, block_at};
use crate::pred::{self, Cond, Scene};
use crate::world::World;
use serde_json::Value as Json;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use vs_data::{State, data};

/// A number that an enchantment changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Damage, Protection, Knockback, Wear, Smash, BlockXp, MobXp, Ammo, Pierce, Shots, Spread, Loading, FishingLuck, FishingTime, Loyalty,
}

/// When something happens.
#[derive(Clone, Copy, Debug, PartialEq)]
enum When {
    Tick, Attack, Pierced, HitBlock, Shot, Moved,
}

/// `LevelBasedValue`.
#[derive(Clone, Debug)]
enum Worth {
    Const(f32),
    Linear(f32, f32),
    Clamped(Box<Worth>, f32, f32),
    Fraction(Box<Worth>, Box<Worth>),
    Squared(f32),
    Power(Box<Worth>, Box<Worth>),
    Lookup(Vec<f32>, Box<Worth>),
}

enum Change {
    Add(Worth),
    Set(Worth),
    Times(Worth),
    Spare(Worth),
    Exponent(Worth, Worth),
    All(Vec<Change>),
}

enum Deed {
    All(Vec<Deed>),
    Effect { kinds: Vec<u16>, time: [Worth; 2], level: [Worth; 2] },
    Wear(Worth),
    Hurt { kind: u8, n: [Worth; 2] },
    Explode { own: bool, kind: Option<u8>, push: Option<Worth>, at: V3, power: Worth, fire: bool, breaks: bool },
    Burn(Worth),
    Push { way: V3, by: V3, n: Worth },
    Tire(Worth),
    Call(String),
    Sound { sounds: Vec<String>, volume: Json, pitch: Json },
    Dust { kind: String, over: [(bool, f64, f64); 2], speed: [(f64, Json); 2], fast: Json },
    Summon(Vec<u16>),
    Block { at: [i32; 3], test: Option<provider::Test>, to: Vec<(State, i32)>, disc: Option<[Worth; 2]> },
    Turn { at: [i32; 3], to: Vec<(String, String)> },
    Attribute(u8, Worth, Op),
}

struct Clause<T> {
    when: Option<Cond>,
    does: T,
    /// For attacks: whether the attacker or the victim has it, and whom it befalls: the victim, the attacker or what touched.
    by_victim: bool,
    on: usize,
}

#[derive(Default)]
struct Charm {
    slots: Vec<String>,
    changes: Vec<(What, Vec<Clause<Change>>)>,
    deeds: Vec<(When, Vec<Clause<Deed>>)>,
    attributes: Vec<(u8, Worth, Op)>,
    immune: Vec<Option<Cond>>,
    vanishes: bool,
    binds: bool,
}

static ALL: OnceLock<Vec<Option<Charm>>> = OnceLock::new();
static ANY: AtomicBool = AtomicBool::new(false);

/// Something that will happen to somebody as soon as they are at hand.
pub struct Act {
    what: &'static Deed,
    level: i32,
    /// Who has the item, and where.
    owner: Option<(i32, Gear)>,
    target: i32,
    at: V3,
}

fn bare(j: &Json) -> &str {
    j.as_str().unwrap_or_default().trim_start_matches("minecraft:")
}

fn list(j: &Json) -> Vec<&Json> {
    match j {
        Json::Null => Vec::new(),
        Json::Array(a) => a.iter().collect(),
        j => vec![j],
    }
}

fn kinds(registry: &str, j: &Json) -> Vec<u16> {
    let one = |v: &Json| match v.as_str().unwrap_or_default().strip_prefix('#') {
        Some(t) => data().tagged(registry, t.trim_start_matches("minecraft:")),
        None if registry == "entity_type" => data().entity_id(bare(v)).into_iter().collect(),
        None => data().entry(registry, bare(v)).into_iter().collect(),
    };
    list(j).into_iter().flat_map(one).collect()
}

fn three(j: &Json, or: f64) -> V3 {
    std::array::from_fn(|i| j[i].as_f64().unwrap_or(or))
}

fn spot(j: &Json) -> [i32; 3] {
    std::array::from_fn(|i| j[i].as_i64().unwrap_or(0) as i32)
}

impl Worth {
    fn read(j: &Json) -> Self {
        let f = |k: &str| j[k].as_f64().unwrap_or(0.0) as f32;
        let of = |k: &str| Box::new(Worth::read(&j[k]));
        match bare(&j["type"]) {
            "linear" => Worth::Linear(f("base"), f("per_level_above_first")),
            "clamped" => Worth::Clamped(of("value"), f("min"), f("max")),
            "fraction" => Worth::Fraction(of("numerator"), of("denominator")),
            "levels_squared" => Worth::Squared(f("added")),
            "exponent" => Worth::Power(of("base"), of("power")),
            "lookup" => Worth::Lookup(list(&j["values"]).iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect(), of("fallback")),
            "constant" => Worth::Const(f("value")),
            _ => Worth::Const(j.as_f64().unwrap_or(0.0) as f32),
        }
    }

    fn at(&self, level: i32) -> f32 {
        let l = level as f32;
        match self {
            Worth::Const(n) => *n,
            Worth::Linear(a, b) => a + b * (l - 1.0),
            Worth::Clamped(v, a, b) => v.at(level).max(*a).min(*b),
            Worth::Fraction(a, b) => match b.at(level) {
                0.0 => 0.0,
                b => a.at(level) / b,
            },
            Worth::Squared(n) => l * l + n,
            Worth::Power(a, b) => (a.at(level) as f64).powf(b.at(level) as f64) as f32,
            Worth::Lookup(all, or) => all.get(level.max(1) as usize - 1).copied().unwrap_or_else(|| or.at(level)),
        }
    }
}

impl Change {
    fn read(j: &Json) -> Option<Self> {
        let of = |k: &str| Worth::read(&j[k]);
        Some(match bare(&j["type"]) {
            "add" => Change::Add(of("value")),
            "set" => Change::Set(of("value")),
            "multiply" => Change::Times(of("factor")),
            "remove_binomial" => Change::Spare(of("chance")),
            "exponential" => Change::Exponent(of("base"), of("exponent")),
            "all_of" => Change::All(list(&j["effects"]).into_iter().filter_map(Change::read).collect()),
            _ => return None,
        })
    }

    fn of(&self, l: i32, n: f32) -> f32 {
        match self {
            Change::Add(w) => n + w.at(l),
            Change::Set(w) => w.at(l),
            Change::Times(w) => n * w.at(l),
            Change::Spare(w) => {
                let p = w.at(l);
                // Above this nobody can tell a drawn number from the usual one.
                if n > 128.0 { (n * (1.0 - p)).round() } else { n - (0..n.ceil().max(0.0) as i32).filter(|_| pred::dice() < p).count() as f32 }
            }
            Change::Exponent(a, b) => (n as f64 * (a.at(l) as f64).powf(b.at(l) as f64)) as f32,
            Change::All(all) => all.iter().fold(n, |n, c| c.of(l, n)),
        }
    }
}

fn modifier(j: &Json) -> Option<(u8, Worth, Op)> {
    let name = bare(&j["attribute"]);
    let a = vs_data::ids::ATTRIBUTE_NAMES.iter().position(|n| *n == name)? as u8;
    let op = match j["operation"].as_str()? {
        "add_value" => Op::Add,
        "add_multiplied_base" => Op::Base,
        _ => Op::Total,
    };
    Some((a, Worth::read(&j["amount"]), op))
}

fn states(j: &Json) -> Vec<(State, i32)> {
    match bare(&j["type"]) {
        "weighted_state_provider" => list(&j["entries"]).iter().map(|e| (provider::state(&e["data"]), e["weight"].as_i64().unwrap_or(1) as i32)).collect(),
        "" => vec![(provider::state(j), 1)],
        _ => vec![(provider::state(&j["state"]), 1)],
    }
}

impl Deed {
    fn read(j: &Json) -> Option<Self> {
        let of = |k: &str| Worth::read(&j[k]);
        let kind = |k: &str| data().entry("damage_type", bare(&j[k])).map(|n| n as u8);
        let test = || (!j["predicate"].is_null()).then(|| provider::Test::read(&j["predicate"]));
        Some(match bare(&j["type"]) {
            "all_of" => Deed::All(list(&j["effects"]).into_iter().filter_map(Deed::read).collect()),
            "apply_mob_effect" => Deed::Effect { kinds: kinds("mob_effect", &j["to_apply"]), time: [of("min_duration"), of("max_duration")], level: [of("min_amplifier"), of("max_amplifier")] },
            "change_item_damage" => Deed::Wear(of("amount")),
            "damage_entity" => Deed::Hurt { kind: kind("damage_type")?, n: [of("min_damage"), of("max_damage")] },
            "explode" => Deed::Explode {
                own: j["attribute_to_user"] == true,
                kind: kind("damage_type"),
                push: (!j["knockback_multiplier"].is_null()).then(|| of("knockback_multiplier")),
                at: three(&j["offset"], 0.0),
                power: of("radius"),
                fire: j["create_fire"] == true,
                breaks: !matches!(j["block_interaction"].as_str(), Some("none" | "trigger")),
            },
            "ignite" => Deed::Burn(of("duration")),
            "apply_impulse" => Deed::Push { way: three(&j["direction"], 0.0), by: three(&j["coordinate_scale"], 1.0), n: of("magnitude") },
            "apply_exhaustion" => Deed::Tire(of("amount")),
            "run_function" => Deed::Call(j["function"].as_str()?.to_owned()),
            "play_sound" => {
                let name = |s: &Json| s.as_str().or(s["sound_id"].as_str()).unwrap_or_default().to_owned();
                Deed::Sound { sounds: list(&j["sound"]).into_iter().map(name).collect(), volume: j["volume"].clone(), pitch: j["pitch"].clone() }
            }
            "spawn_particles" => {
                let mut p = j["particle"].clone();
                let kind = p.as_object_mut().and_then(|o| o.remove("type")).and_then(|t| t.as_str().map(str::to_owned))?;
                let kind = if p.as_object().is_some_and(|o| !o.is_empty()) { format!("{kind}{}", crate::snbt::show(&crate::told::json(&p))) } else { kind };
                let over = |k: &str| (j[k]["type"] == "in_bounding_box", j[k]["offset"].as_f64().unwrap_or(0.0), j[k]["scale"].as_f64().unwrap_or(1.0));
                let speed = |k: &str| (j[k]["movement_scale"].as_f64().unwrap_or(0.0), j[k]["base"].clone());
                Deed::Dust { kind, over: [over("horizontal_position"), over("vertical_position")], speed: [speed("horizontal_velocity"), speed("vertical_velocity")], fast: j["speed"].clone() }
            }
            "summon_entity" => Deed::Summon(kinds("entity_type", &j["entity"])),
            "replace_block" => Deed::Block { at: spot(&j["offset"]), test: test(), to: states(&j["block_state"]), disc: None },
            "replace_disk" => Deed::Block { at: spot(&j["offset"]), test: test(), to: states(&j["block_state"]), disc: Some([of("radius"), of("height")]) },
            "set_block_properties" => {
                let text = |v: &Json| v.as_str().map_or_else(|| v.to_string(), str::to_owned);
                Deed::Turn { at: spot(&j["offset"]), to: j["properties"].as_object()?.iter().map(|(k, v)| (k.clone(), text(v))).collect() }
            }
            "attribute" => {
                let (a, n, op) = modifier(j)?;
                Deed::Attribute(a, n, op)
            }
            _ => return None,
        })
    }

    fn attributes<'a>(&'a self, out: &mut Vec<(u8, &'a Worth, Op)>) {
        match self {
            Deed::All(l) => l.iter().for_each(|d| d.attributes(out)),
            Deed::Attribute(a, n, op) => out.push((*a, n, *op)),
            _ => {}
        }
    }
}

fn clauses<T>(j: &Json, read: impl Fn(&Json) -> Option<T>) -> Vec<Clause<T>> {
    let one = |j: &Json| {
        let on = match j["affected"].as_str() {
            Some("attacker") => 1,
            Some("damaging_entity") => 2,
            _ => 0,
        };
        let when = &j["requirements"];
        Some(Clause { when: (!when.is_null()).then(|| pred::cond(when)), does: read(&j["effect"])?, by_victim: j["enchanted"] == "victim", on })
    };
    list(j).into_iter().filter_map(one).collect()
}

/// Reads what one enchantment does. Returns nothing if it does nothing by itself.
fn charm(j: &Json) -> Option<Charm> {
    let mut c = Charm { slots: list(&j["slots"]).iter().map(|s| bare(s).to_owned()).collect(), ..Charm::default() };
    for (k, v) in j["effects"].as_object()? {
        let number = match k.trim_start_matches("minecraft:") {
            "damage" => Some(What::Damage),
            "damage_protection" => Some(What::Protection),
            "knockback" => Some(What::Knockback),
            "item_damage" => Some(What::Wear),
            "smash_damage_per_fallen_block" => Some(What::Smash),
            "block_experience" => Some(What::BlockXp),
            "mob_experience" => Some(What::MobXp),
            "ammo_use" => Some(What::Ammo),
            "projectile_piercing" => Some(What::Pierce),
            "projectile_count" => Some(What::Shots),
            "projectile_spread" => Some(What::Spread),
            "fishing_luck_bonus" => Some(What::FishingLuck),
            "fishing_time_reduction" => Some(What::FishingTime),
            "trident_return_acceleration" => Some(What::Loyalty),
            _ => None,
        };
        if let Some(n) = number {
            c.changes.push((n, clauses(v, Change::read)));
            continue;
        }
        let when = match k.trim_start_matches("minecraft:") {
            "tick" => When::Tick,
            "post_attack" => When::Attack,
            "post_piercing_attack" => When::Pierced,
            "hit_block" => When::HitBlock,
            "projectile_spawned" => When::Shot,
            "location_changed" => When::Moved,
            "crossbow_charge_time" => {
                c.changes.push((What::Loading, Change::read(v).into_iter().map(|does| Clause { when: None, does, by_victim: false, on: 0 }).collect()));
                continue;
            }
            "attributes" => {
                c.attributes.extend(list(v).into_iter().filter_map(modifier));
                continue;
            }
            "damage_immunity" => {
                c.immune.extend(list(v).iter().map(|j| Some(&j["requirements"]).filter(|r| !r.is_null()).map(pred::cond)));
                continue;
            }
            "prevent_equipment_drop" => {
                c.vanishes = true;
                continue;
            }
            "prevent_armor_change" => {
                c.binds = true;
                continue;
            }
            _ => continue,
        };
        c.deeds.push((when, clauses(v, Deed::read)));
    }
    Some(c)
}

pub fn load(all: Vec<Option<Json>>) {
    let all: Vec<Option<Charm>> = all.into_iter().map(|j| charm(&j?)).collect();
    ANY.store(all.iter().any(Option::is_some), Relaxed);
    let _ = ALL.set(all);
}

#[inline]
pub fn any() -> bool {
    ANY.load(Relaxed)
}

fn on(s: &Stack) -> impl Iterator<Item = (&'static Charm, u16, i32)> {
    let all: &'static [Option<Charm>] = ALL.get().map_or(&[], Vec::as_slice);
    s.enchantments().iter().filter_map(move |(id, l)| Some((all.get(*id as usize)?.as_ref()?, *id, *l)))
}

impl Charm {
    fn works_in(&self, g: Gear) -> bool {
        self.slots.iter().any(|s| g.in_group(s))
    }
}

/// Those around it: it or the victim, the attacker, and what touched.
#[derive(Clone, Copy, Default)]
pub struct Around<'a> {
    pub who: [Option<&'a Entity>; 3],
    pub damage: Option<u8>,
}

impl<'a> Around<'a> {
    pub fn of(e: &'a Entity) -> Self {
        Self { who: [Some(e), None, None], damage: None }
    }

    pub fn blow(w: &'a World, victim: &'a Entity, attacker: Option<&'a Entity>, by: &Harm) -> Self {
        let find = |id: Option<i32>| id.and_then(|id| attacker.filter(|a| a.id == id).or_else(|| w.entities.get(id)));
        Self { who: [Some(victim), find(by.by), find(by.direct)], damage: Some(by.kind) }
    }

    fn scene(&self, w: &'a World, tool: Option<&'a Stack>, level: i32, active: Option<bool>) -> Scene<'a> {
        Scene { who: self.who, damage: self.damage, tool, level: Some(level), active, ..Scene::at(w, self.who[0].map_or([0.0; 3], |e| e.pos)) }
    }
}

fn fits(c: &Option<Cond>, s: &Scene) -> bool {
    c.as_ref().is_none_or(|c| c.fits(s, &mut pred::dice))
}

/// What enchantments of packs on an item make of a number.
pub fn change(w: &World, what: What, s: &Stack, n: f32, a: Around) -> f32 {
    if !any() || s.enchantments().is_empty() {
        return n;
    }
    let mut n = n;
    for (c, _, l) in on(s) {
        for does in c.changes.iter().filter(|c| c.0 == what).flat_map(|c| &c.1) {
            if fits(&does.when, &a.scene(w, Some(s), l, None)) {
                n = does.does.of(l, n);
            }
        }
    }
    n
}

/// The same over everything somebody wears or holds.
pub fn change_by_all(w: &World, what: What, e: &Entity, n: f32, a: Around) -> f32 {
    if !any() || e.living.is_none() {
        return n;
    }
    let mut n = n;
    for g in Gear::ALL {
        for (c, _, l) in on(e.gear(g)).filter(|c| c.0.works_in(g)) {
            for does in c.changes.iter().filter(|c| c.0 == what).flat_map(|c| &c.1) {
                if fits(&does.when, &a.scene(w, Some(e.gear(g)), l, None)) {
                    n = does.does.of(l, n);
                }
            }
        }
    }
    n
}

pub fn immune(w: &World, e: &Entity, kind: u8) -> bool {
    any() && e.living.is_some() && Gear::ALL.into_iter().any(|g| {
        on(e.gear(g)).filter(|c| c.0.works_in(g)).any(|(c, _, l)| c.immune.iter().any(|i| fits(i, &Around { damage: Some(kind), ..Around::of(e) }.scene(w, None, l, None))))
    })
}

/// Whether it is gone when its owner dies.
pub fn vanishes(s: &Stack) -> bool {
    !s.enchantments().is_empty() && (s.enchantment(Some(crate::entity::living::ENCHANTS.vanishing)) > 0 || any() && on(s).any(|c| c.0.vanishes))
}

/// Whether it cannot be taken off.
pub fn binds(s: &Stack) -> bool {
    !s.enchantments().is_empty() && (s.enchantment(Some(crate::entity::living::ENCHANTS.binding)) > 0 || any() && on(s).any(|c| c.0.binds))
}

/// Attributes that come with what somebody wears.
pub(crate) fn attributes(e: &Entity, out: &mut Vec<(u8, f64, Op)>) {
    if !any() {
        return;
    }
    let active = e.living.as_ref().map_or(&[][..], |l| &l.charmed);
    for g in Gear::ALL {
        for (c, id, l) in on(e.gear(g)).filter(|c| c.0.works_in(g)) {
            out.extend(c.attributes.iter().map(|(a, n, op)| (*a, n.at(l) as f64, *op)));
            let mut more = Vec::new();
            let moved = c.deeds.iter().filter(|d| d.0 == When::Moved).flat_map(|d| &d.1).enumerate();
            moved.filter(|(i, _)| active.contains(&(g as u8, id, *i as u8))).for_each(|(_, d)| d.does.attributes(&mut more));
            out.extend(more.into_iter().map(|(a, n, op)| (a, n.at(l) as f64, op)));
        }
    }
}

fn deeds(c: &'static Charm, when: When) -> impl Iterator<Item = &'static Clause<Deed>> {
    c.deeds.iter().filter(move |d| d.0 == when).flat_map(|d| &d.1)
}

/// Every tick of whoever wears something.
pub fn tick(e: &Entity, w: &mut World) {
    if !any() || e.living.is_none() {
        return;
    }
    let mut out = Vec::new();
    for g in Gear::ALL {
        for (c, _, l) in on(e.gear(g)).filter(|c| c.0.works_in(g)) {
            for d in deeds(c, When::Tick).filter(|d| fits(&d.when, &Around::of(e).scene(w, None, l, None))) {
                out.push(Act { what: &d.does, level: l, owner: Some((e.id, g)), target: e.id, at: e.pos });
            }
        }
    }
    w.charmed.extend(out);
}

/// Another block underfoot, a landing, or something else to wear.
pub fn moved(e: &mut Entity, w: &mut World) {
    if !any() || e.living.is_none() {
        return;
    }
    let (mut out, mut now) = (Vec::new(), Vec::new());
    let was = e.living.as_ref().map_or(Vec::new(), |l| l.charmed.clone());
    for g in Gear::ALL {
        for (c, id, l) in on(e.gear(g)).filter(|c| c.0.works_in(g)) {
            for (i, d) in deeds(c, When::Moved).enumerate() {
                let key = (g as u8, id, i as u8);
                if fits(&d.when, &Around::of(e).scene(w, None, l, Some(was.contains(&key)))) {
                    now.push(key);
                    out.push(Act { what: &d.does, level: l, owner: Some((e.id, g)), target: e.id, at: e.pos });
                }
            }
        }
    }
    w.charmed.extend(out);
    if let Some(l) = &mut e.living
        && was != now
    {
        l.charmed = now;
        l.stale = true;
    }
}

/// After a hit that hurt. `with` is what it was done with, if that is known.
pub fn hit(w: &mut World, victim: &Entity, attacker: Option<&Entity>, with: Option<&Stack>, by: &Harm) {
    if !any() {
        return;
    }
    let mut out = Vec::new();
    let a = Around::blow(w, victim, attacker, by);
    let mut go = |c: &'static Charm, l: i32, owner: Option<(i32, Gear)>, by_victim: bool| {
        for d in deeds(c, When::Attack).filter(|d| d.by_victim == by_victim) {
            if let Some(t) = a.who[d.on].filter(|_| fits(&d.when, &a.scene(w, None, l, None))) {
                out.push(Act { what: &d.does, level: l, owner, target: t.id, at: t.pos });
            }
        }
    };
    if victim.living.is_some() {
        for g in Gear::ALL {
            on(victim.gear(g)).filter(|c| c.0.works_in(g)).for_each(|(c, _, l)| go(c, l, Some((victim.id, g)), true));
        }
    }
    if let Some(s) = with {
        let owner = a.who[1].filter(|e| e.living.is_some()).map(|e| (e.id, Gear::Hand));
        on(s).filter(|c| owner.is_none() || c.0.works_in(Gear::Hand)).for_each(|(c, _, l)| go(c, l, owner, false));
    }
    w.charmed.extend(out);
}

/// A thrown or shot thing with the enchantments of what it came from: new, or in a block.
pub fn flies(w: &mut World, e: &Entity, owner: Option<i32>, from: &Stack, into: Option<(V3, State)>) {
    if !any() {
        return;
    }
    let mut out = Vec::new();
    for (c, _, l) in on(from) {
        for d in deeds(c, if into.is_some() { When::HitBlock } else { When::Shot }) {
            let at = into.map_or(e.pos, |i| i.0);
            if fits(&d.when, &Scene { at, state: into.map(|i| i.1), ..Around::of(e).scene(w, None, l, None) }) {
                out.push(Act { what: &d.does, level: l, owner: owner.map(|o| (o, Gear::Hand)), target: e.id, at });
            }
        }
    }
    w.charmed.extend(out);
}

/// After a thrust with a spear.
pub fn pierced(w: &mut World, e: &Entity, with: &Stack) {
    if !any() {
        return;
    }
    let mut out = Vec::new();
    for (c, _, l) in on(with).filter(|c| c.0.works_in(Gear::Hand)) {
        for d in deeds(c, When::Pierced).filter(|d| fits(&d.when, &Around::of(e).scene(w, None, l, None))) {
            out.push(Act { what: &d.does, level: l, owner: Some((e.id, Gear::Hand)), target: e.id, at: e.pos });
        }
    }
    w.charmed.extend(out);
}

fn between(l: [f32; 2]) -> f32 {
    l[0] + pred::dice() * (l[1] - l[0])
}

/// `FloatProvider`, of which packs hardly use more than these.
fn float(j: &Json, or: f64) -> f64 {
    let n = |k: &str| j[k].as_f64().unwrap_or(0.0);
    let pick = || pred::dice() as f64;
    match bare(&j["type"]) {
        "uniform" => n("min_inclusive") + pick() * (n("max_exclusive") - n("min_inclusive")),
        "trapezoid" => {
            let (a, b, flat) = (n("min"), n("max"), n("plateau"));
            let side = (b - a - flat) / 2.0;
            a + pick() * (b - a - side) + pick() * side
        }
        "clamped_normal" => {
            let r = (-2.0 * (pick().max(1e-9)).ln()).sqrt() * (std::f64::consts::TAU * pick()).cos();
            (n("mean") + n("deviation") * r).clamp(n("min"), n("max"))
        }
        "constant" => n("value"),
        _ => j.as_f64().unwrap_or(or),
    }
}

impl World {
    /// Does what enchantments brought about since the last time.
    pub(crate) fn settle_charms(&mut self) {
        // What they bring about may lead to more, though not forever.
        for _ in 0..8 {
            if self.charmed.is_empty() {
                return;
            }
            for a in std::mem::take(&mut self.charmed) {
                self.act(a.what, &a);
            }
        }
        self.charmed.clear();
    }

    /// A command in the name of somebody, before the next tick.
    fn order(&mut self, a: &Act, line: String) {
        self.calls.push((a.target, format!("/execute positioned {} {} {} run {line}", a.at[0], a.at[1], a.at[2])));
    }

    fn act(&mut self, what: &'static Deed, a: &Act) {
        let l = a.level;
        match what {
            Deed::All(all) => all.iter().for_each(|d| self.act(d, a)),
            Deed::Attribute(..) => {}
            Deed::Call(f) => self.calls.push((a.target, f.clone())),
            Deed::Wear(n) => {
                if let Some((id, g)) = a.owner {
                    self.with_entity(id, |w, e| e.wear_down(w, g, n.at(l) as i32));
                }
            }
            Deed::Explode { own, kind, push, at, power, fire, breaks } => {
                let mut b = Blast { at: crate::geo::add(a.at, *at), power: power.at(l).max(0.0), fire: *fire, breaks: *breaks, kind: *kind, wind: kind.is_none().then(|| push.as_ref().map_or(1.0, |p| p.at(l))), ..Blast::default() };
                if *own && let Some(e) = self.entities.get(a.target) {
                    (b.source, b.side, b.cause, b.owner, b.foe) = (Some(e.id), Some(e.uuid), Some(e.kind), Some(e.id), Some(crate::entity::Foe::of(e)));
                }
                self.explode(&b);
            }
            Deed::Summon(kinds) if !kinds.is_empty() => {
                let k = kinds[(pred::dice() * kinds.len() as f32) as usize % kinds.len()];
                let name = data().entities[k as usize].name.clone();
                self.order(a, format!("summon {name} ~ ~ ~"));
            }
            Deed::Summon(_) => {}
            Deed::Dust { kind, over, speed, fast } => {
                let Some(e) = self.entities.get(a.target) else { return };
                let moves = e.player().map_or(e.vel, |p| p.known_move);
                let size = [e.width as f64, e.height as f64, e.width as f64];
                let spot = |i: usize| {
                    let o = &over[(i == 1) as usize];
                    let mid = a.at[i] + if i == 1 { size[1] / 2.0 } else { 0.0 };
                    o.1 + if o.0 { mid + (pred::dice() as f64 - 0.5) * size[i] * o.2 } else { a.at[i] }
                };
                let way = |i: usize| {
                    let s = &speed[(i == 1) as usize];
                    moves[i] * s.0 + float(&s.1, 0.0)
                };
                let (p, v) = ([spot(0), spot(1), spot(2)], [way(0), way(1), way(2)]);
                self.order(a, format!("particle {kind} {} {} {} {} {} {} {} 0", p[0], p[1], p[2], v[0], v[1], v[2], float(fast, 1.0)));
            }
            Deed::Sound { sounds, volume, pitch } => {
                let Some(s) = sounds.get((l.max(1) as usize - 1).min(sounds.len().saturating_sub(1))) else { return };
                let Some(e) = self.entities.get(a.target).filter(|e| !e.flags.silent) else { return };
                let (v, p, from) = (float(volume, 1.0) as f32, float(pitch, 1.0) as f32, e.sound_source());
                if let Some(s) = data().entry("sound_event", s.trim_start_matches("minecraft:")) {
                    self.sound_at(None, a.at, s, from, v, p);
                }
            }
            Deed::Block { at, test, to, disc } => {
                let griefs = self.entities.get(a.target).is_none_or(|e| e.player().is_some() || crate::entity::mob::of(e).is_none() || self.env.rules.mob_griefing);
                let mid = block_at(a.at).add(at[0], at[1], at[2]);
                let (r, low) = disc.as_ref().map_or((0, 0), |d| (d[0].at(l) as i32, (d[1].at(l) as i32 - 1).min(0)));
                if disc.is_some() && !griefs || to.is_empty() {
                    return;
                }
                let sum: i32 = to.iter().map(|t| t.1).sum();
                for y in low.min(0)..=0 {
                    for z in -r..=r {
                        for x in -r..=r {
                            let p = mid.add(x, y, z);
                            let d = [p.x as f64 + 0.5 - a.at[0], p.z as f64 + 0.5 - a.at[2]];
                            if disc.is_some() && d[0] * d[0] + d[1] * d[1] >= (r * r) as f64 || !self.loaded(p) || !test.as_ref().is_none_or(|t| t.holds(self, p)) {
                                continue;
                            }
                            let mut n = (pred::dice() * sum as f32) as i32;
                            let s = to.iter().find(|t| { n -= t.1; n < 0 }).unwrap_or(&to[0]).0;
                            self.set_all(p, s);
                        }
                    }
                }
            }
            Deed::Turn { at, to } => {
                let p = block_at(a.at).add(at[0], at[1], at[2]);
                let s = self.get(p);
                let info = s.block_info();
                let new = to.iter().fold(s, |s, (k, v)| info.parse(k, v).map_or(s, |(p, v)| s.with(p, v)));
                if new != s {
                    self.set_all(p, new);
                }
            }
            _ => {
                let by = a.owner.map(|o| o.0);
                self.with_entity(a.target, |w, e| match what {
                    Deed::Effect { kinds, time, level } if e.living.is_some() && !kinds.is_empty() => {
                        let k = kinds[(pred::dice() * kinds.len() as f32) as usize % kinds.len()];
                        let t = (between([time[0].at(l), time[1].at(l)]) * 20.0).round() as i32;
                        let n = (between([level[0].at(l), level[1].at(l)]).round() as i32).max(0);
                        crate::rare::because("attack", || e.add_effect(w, k as u8, t, n));
                    }
                    Deed::Hurt { kind, n } => {
                        let by = Harm { by, direct: by, ..Harm::plain(*kind) };
                        e.hurt(w, by, between([n[0].at(l), n[1].at(l)]));
                    }
                    Deed::Burn(n) => e.kindle(w, (n.at(l) * 20.0).ceil() as i32, "attack", None),
                    Deed::Tire(n) => {
                        if let Some(p) = e.player_mut() {
                            p.exhaust(n.at(l));
                        }
                    }
                    Deed::Push { way, by, n } => {
                        // The client turns it the same way: first up and down, then around.
                        let (yaw, pitch) = ((e.yaw as f64).to_radians(), (e.pitch as f64).to_radians());
                        let (y, z) = (way[1] * pitch.cos() - way[2] * pitch.sin(), way[1] * pitch.sin() + way[2] * pitch.cos());
                        let v = [way[0] * yaw.cos() - z * yaw.sin(), y, way[0] * yaw.sin() + z * yaw.cos()];
                        e.push(std::array::from_fn(|i| v[i] * by[i] * n.at(l) as f64));
                        let m = e.motion_packet(e.vel);
                        if let Some(p) = e.player_mut() {
                            p.send(&m);
                        } else {
                            e.sync_vel = true;
                        }
                    }
                    _ => {}
                });
            }
        }
    }
}

#[test]
fn worths_and_changes() {
    let w = |s: &str| Worth::read(&serde_json::from_str(s).unwrap());
    assert_eq!(w("3").at(5), 3.0);
    assert_eq!(w(r#"{"type":"minecraft:linear","base":1,"per_level_above_first":0.5}"#).at(3), 2.0);
    assert_eq!(w(r#"{"type":"lookup","values":[1,4],"fallback":9}"#).at(2), 4.0);
    assert_eq!(w(r#"{"type":"lookup","values":[1,4],"fallback":9}"#).at(3), 9.0);
    assert_eq!(w(r#"{"type":"levels_squared","added":1}"#).at(4), 17.0);
    let c = Change::read(&serde_json::json!({"type": "all_of", "effects": [{"type": "add", "value": 2}, {"type": "multiply", "factor": 3}]})).unwrap();
    assert_eq!(c.of(1, 1.0), 9.0);
}
