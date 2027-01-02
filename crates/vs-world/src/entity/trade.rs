//! Villagers and wandering traders: professions, offers, prices.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use super::mob::{self, bit};
use super::{Body, Entity};
use crate::enchant;
use crate::interact::Did;
use crate::item::{Stack, Value};
use crate::pos::BlockPos;
use crate::world::World;
use serde_json::Value as Json;
use std::path::Path;
use std::sync::OnceLock;
use vs_data::ids::{component, effect, entity, item, play_out, sound};
use vs_data::{DataError, data};
use vs_math::random::RandomSource;
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

#[derive(Clone, Debug, Default)]
pub struct Offer {
    want: Stack,
    also: Stack,
    gives: Stack,
    uses: i32,
    max: i32,
    xp: i32,
    discount: f32,
    demand: i32,
    special: i32,
}

impl Offer {
    fn price(&self) -> Stack {
        let n = self.want.count;
        let more = ((n * self.demand) as f32 * self.discount).floor().max(0.0) as i32;
        self.want.with_count((n + more + self.special).clamp(1, self.want.max_stack()))
    }

    fn paid_by(&self, a: &Stack, b: &Stack) -> bool {
        let p = self.price();
        let second = if self.also.is_empty() { b.is_empty() } else { b.item == self.also.item && b.count >= self.also.count };
        self.uses < self.max && a.item == p.item && a.count >= p.count && second
    }

    fn write(&self, w: &mut Writer) {
        let cost = |w: &mut Writer, s: &Stack| _ = w.varint(s.item as i32).varint(s.count).varint(0);
        cost(w, &self.want);
        self.gives.write(w);
        w.bool(!self.also.is_empty());
        if !self.also.is_empty() {
            cost(w, &self.also);
        }
        w.bool(self.uses >= self.max).i32(self.uses).i32(self.max).i32(self.xp);
        w.i32(self.special).f32(self.discount).i32(self.demand);
    }
}

#[derive(Clone, Debug, Default)]
pub struct Trader {
    /// Numbers of the game's lists of climates and professions.
    pub biome: u8,
    pub job: u8,
    pub level: i32,
    pub xp: i32,
    offers: Vec<Offer>,
    ready: bool,
    pub customer: Option<i32>,
    restocked: i64,
    restocks: i32,
    checked: i64,
    /// What players are thought of.
    fame: Vec<(u128, [i32; 5])>,
}

/// What villagers tell each other about players.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rumour {
    MajorNegative,
    MinorNegative,
    MinorPositive,
    MajorPositive,
    Trading,
}

/// Weight, most, loss per day and loss per telling.
const RUMOURS: [[i32; 4]; 5] = [[-5, 100, 10, 10], [-1, 200, 20, 20], [1, 25, 1, 5], [5, 20, 0, 20], [1, 25, 2, 20]];

/// One possible trade, as the game's data describes it.
struct Deal {
    want: Stack,
    also: Stack,
    gives: Stack,
    max: i32,
    xp: i32,
    discount: f32,
    /// Climates it is limited to. Empty for all.
    only: Vec<u8>,
    change: Json,
}

struct Set {
    amount: i32,
    deals: Vec<Deal>,
}

struct Trades {
    /// By profession and level.
    sets: Vec<Vec<Set>>,
    wandering: Vec<Set>,
}

static TRADES: OnceLock<Trades> = OnceLock::new();
pub const PLAINS: u8 = 2;
pub const NONE: u8 = 0;
pub const NITWIT: u8 = 11;
const LEVELS: [i32; 5] = [0, 10, 70, 150, 250];

fn bare(j: &Json) -> &str {
    j.as_str().unwrap_or_default().trim_start_matches("minecraft:")
}

fn stack(j: &Json) -> Stack {
    let id = if j.is_string() { j } else { &j["id"] };
    data().item_id(bare(id)).map_or(Stack::EMPTY, |i| Stack::new(i, j["count"].as_i64().unwrap_or(1) as i32))
}

fn deal(j: &Json) -> Deal {
    let kinds = data().entries("villager_type");
    let variants = &j["merchant_predicate"]["predicate"]["minecraft:predicates"]["minecraft:villager/variant"];
    let names: Vec<&str> = match variants {
        Json::Array(a) => a.iter().map(bare).collect(),
        Json::String(_) => vec![bare(variants)],
        _ => Vec::new(),
    };
    Deal {
        want: stack(&j["wants"]),
        also: stack(&j["additional_wants"]),
        gives: stack(&j["gives"]),
        max: j["max_uses"].as_i64().unwrap_or(4) as i32,
        xp: j["xp"].as_i64().unwrap_or(1) as i32,
        discount: j["reputation_discount"].as_f64().unwrap_or(0.0) as f32,
        only: names.iter().filter_map(|n| kinds.iter().position(|k| k.trim_start_matches("minecraft:") == *n)).map(|i| i as u8).collect(),
        change: j["given_item_modifier"].clone(),
    }
}

pub fn load(root: &Path) -> Result<(), DataError> {
    if TRADES.get().is_some() {
        return Ok(());
    }
    let base = root.join("datagen/generated/data/minecraft");
    fn collect(base: &Path, v: &Json, out: &mut Vec<Deal>) -> Result<(), DataError> {
        match v {
            Json::Array(a) => a.iter().try_for_each(|v| collect(base, v, out)),
            Json::String(s) => match s.strip_prefix('#') {
                Some(tag) => {
                    let tag = tag.trim_start_matches("minecraft:");
                    let j: Json = vs_data::read_json(&base.join(format!("tags/villager_trade/{tag}.json")))?;
                    collect(base, &j["values"], out)
                }
                None => {
                    let j: Json = vs_data::read_json(&base.join(format!("villager_trade/{}.json", s.trim_start_matches("minecraft:"))))?;
                    out.push(deal(&j));
                    Ok(())
                }
            },
            _ => Ok(()),
        }
    }
    let set = |name: &str| -> Result<Option<Set>, DataError> {
        let p = base.join(format!("trade_set/{name}.json"));
        if !vs_data::files::exists(&p) {
            return Ok(None);
        }
        let j: Json = vs_data::read_json(&p)?;
        let mut deals = Vec::new();
        collect(&base, &j["trades"], &mut deals)?;
        Ok(Some(Set { amount: j["amount"].as_i64().unwrap_or(2) as i32, deals }))
    };
    let mut sets = Vec::new();
    for n in data().entries("villager_profession") {
        let n = n.trim_start_matches("minecraft:");
        let mut levels = Vec::new();
        for l in 1..=5 {
            levels.extend(set(&format!("{n}/level_{l}"))?);
        }
        sets.push(levels);
    }
    let mut wandering = Vec::new();
    for n in ["buying", "uncommon", "common"] {
        wandering.extend(set(&format!("wandering_trader/{n}"))?);
    }
    _ = TRADES.set(Trades { sets, wandering });
    Ok(())
}

impl Trader {
    pub fn new(biome: u8, job: u8) -> Self {
        Self { biome, job, level: 1, xp: 0, offers: Vec::new(), ready: false, customer: None, restocked: 0, restocks: 0, checked: 0, fame: Vec::new() }
    }

    /// The same person with a new profession keeps their offers if it is the same one.
    pub fn like(mut self, old: Option<&Trader>) -> Self {
        if let Some(o) = old.filter(|o| o.job == self.job) {
            let (level, biome) = (self.level, self.biome);
            self = o.clone();
            (self.level, self.biome) = (level, biome);
        } else if let Some(o) = old {
            (self.xp, self.fame) = (o.xp, o.fame.clone());
        }
        self
    }

    /// In the words of Mojang's files.
    pub fn describe(&self, c: &mut Compound) {
        let name = |of: &str, i: u8| data().entries(of).get(i as usize).map_or("none".into(), |n| format!("minecraft:{}", n.trim_start_matches("minecraft:")));
        c.set("VillagerData", Compound::new().with("type", name("villager_type", self.biome)).with("profession", name("villager_profession", self.job)).with("level", self.level));
        c.set("Xp", self.xp);
        c.set("RestocksToday", self.restocks);
        let one = |o: &Offer| {
            let mut c = Compound::new().with("buy", crate::told::nbt(&o.want)).with("sell", crate::told::nbt(&o.gives)).with("uses", o.uses).with("maxUses", o.max).with("xp", o.xp);
            if !o.also.is_empty() {
                c.set("buyB", crate::told::nbt(&o.also));
            }
            Nbt::from(c.with("priceMultiplier", o.discount).with("demand", o.demand).with("specialPrice", o.special).with("rewardExp", true))
        };
        c.set("Offers", Compound::new().with("Recipes", self.offers.iter().map(one).collect::<Vec<_>>()));
    }

    pub fn told(&mut self, c: &Compound) {
        if let Some(n) = c.int("Xp") {
            self.xp = n as i32;
        }
        if let Some(n) = c.int("RestocksToday") {
            self.restocks = n as _;
        }
        let Some(l) = c.compound("Offers") else { return };
        let one = |c: &Compound| {
            let s = |k: &str| c.compound(k).map(Stack::read_nbt).unwrap_or(Stack::EMPTY);
            let n = |k: &str, or: i32| c.int(k).map_or(or, |v| v as i32);
            let o = Offer { want: s("buy"), also: s("buyB"), gives: s("sell"), uses: n("uses", 0), max: n("maxUses", 4), xp: n("xp", 1), discount: c.float("priceMultiplier").unwrap_or(0.0) as f32, demand: n("demand", 0), special: n("specialPrice", 0) };
            (!o.want.is_empty() && !o.gives.is_empty()).then_some(o)
        };
        self.offers = l.list("Recipes").iter().filter_map(Nbt::as_compound).filter_map(one).collect();
        self.ready = true;
    }

    /// Whether the profession is settled because of past trades.
    pub fn is_bound(&self) -> bool {
        self.xp > 0 || self.level > 1
    }

    pub fn set_job(&mut self, job: u8) {
        if job != self.job {
            self.job = job;
            self.offers.clear();
            self.ready = false;
            self.level = 1;
            self.xp = 0;
        }
    }

    fn add(&mut self, w: &mut World, set: &Set, at: BlockPos) {
        let mut left: Vec<&Deal> = set.deals.iter().filter(|d| d.only.is_empty() || d.only.contains(&self.biome)).collect();
        let mut n = set.amount;
        while n > 0 && !left.is_empty() {
            let d = left.swap_remove(w.rng.next_int_bounded(left.len() as i32) as usize);
            if let Some(o) = offer(w, d, at) {
                self.offers.push(o);
                n -= 1;
            }
        }
    }

    pub(crate) fn prepare(&mut self, w: &mut World, wandering: bool, at: BlockPos) {
        if std::mem::replace(&mut self.ready, true) {
            return;
        }
        let Some(t) = TRADES.get() else { return };
        if wandering {
            t.wandering.iter().for_each(|s| self.add(w, s, at));
        } else if let Some(s) = t.sets.get(self.job as usize).and_then(|l| l.first()) {
            self.add(w, s, at);
        }
    }

    pub fn remember(&mut self, who: u128, what: Rumour, n: i32) {
        let i = self.fame.iter().position(|f| f.0 == who).unwrap_or_else(|| {
            self.fame.push((who, [0; 5]));
            self.fame.len() - 1
        });
        let v = &mut self.fame[i].1[what as usize];
        *v = (*v + n).min(RUMOURS[what as usize][1]);
        if *v < 2 {
            *v = 0;
        }
    }

    pub fn opinion(&self, who: u128) -> i32 {
        self.fame.iter().find(|f| f.0 == who).map_or(0, |f| f.1.iter().zip(RUMOURS).map(|(v, r)| v * r[0]).sum())
    }

    /// Puts another opinion of somebody in place of the old one.
    pub fn told_of(&mut self, who: u128, n: [i32; 5]) {
        self.fame.retain(|f| f.0 != who);
        if n.iter().any(|v| *v > 0) {
            self.fame.push((who, n));
        }
    }

    pub fn forget_all(&mut self) {
        self.fame.clear();
    }

    /// `updateDemand` and `restock`, whatever the time.
    pub fn refill(&mut self, now: i64, full: bool) {
        for o in &mut self.offers {
            o.demand += o.uses - (o.max - o.uses);
            if full {
                o.uses = 0;
            }
        }
        if full {
            self.restocked = now;
            self.restocks += 1;
        }
    }

    /// What there is to tell.
    pub fn rumours(&self) -> Vec<(u128, u8, i32)> {
        let list = self.fame.iter().flat_map(|(w, v)| v.iter().enumerate().map(move |(k, n)| (*w, k as u8, *n)));
        list.filter(|r| r.2 > 0).collect()
    }

    /// `GossipContainer.transferFrom`: ten draws, the weightier the likelier.
    pub fn listen(&mut self, from: &[(u128, u8, i32)], rng: &mut impl RandomSource) {
        let weight = |r: &(u128, u8, i32)| (r.2 * RUMOURS[r.1 as usize][0]).abs();
        let all: i32 = from.iter().map(weight).sum();
        if all == 0 {
            return;
        }
        let mut told = vec![false; from.len()];
        for _ in 0..10 {
            let mut n = rng.next_int_bounded(all);
            let i = from.iter().position(|r| {
                n -= weight(r);
                n < 0
            });
            told[i.unwrap_or(0)] = true;
        }
        for (r, _) in from.iter().zip(told).filter(|t| t.1) {
            let v = r.2 - RUMOURS[r.1 as usize][3];
            if v >= 2 {
                if !self.fame.iter().any(|f| f.0 == r.0) {
                    self.fame.push((r.0, [0; 5]));
                }
                if let Some(f) = self.fame.iter_mut().find(|f| f.0 == r.0) {
                    let o = &mut f.1[r.1 as usize];
                    *o = (*o).max(v);
                }
            }
        }
    }

    /// Once a day.
    pub fn forget_a_little(&mut self) {
        for (_, v) in &mut self.fame {
            for (v, r) in v.iter_mut().zip(RUMOURS) {
                *v -= r[2];
                if *v < 2 {
                    *v = 0;
                }
            }
        }
        self.fame.retain(|f| f.1.iter().any(|v| *v > 0));
    }

    /// `shouldRestock` and `restock`: at the place of work, twice a day at most.
    pub fn restock(&mut self, now: i64, day: i64) -> bool {
        let new_day = now > self.restocked + 12000 || self.checked > 0 && day > self.checked;
        self.checked = day;
        if new_day {
            self.restocked = now;
            // Missed updates are made up for, as if nothing had been sold since.
            let missed = 2 - self.restocks;
            if missed > 0 {
                for o in &mut self.offers {
                    o.uses = 0;
                    o.demand -= missed * o.max;
                }
            }
            self.restocks = 0;
        }
        let may = self.restocks == 0 || self.restocks < 2 && now > self.restocked + 2400;
        if !may || self.offers.iter().all(|o| o.uses == 0) {
            return false;
        }
        for o in &mut self.offers {
            o.demand += o.uses - (o.max - o.uses);
            o.uses = 0;
        }
        self.restocked = now;
        self.restocks += 1;
        true
    }

    fn rise(&mut self, w: &mut World, at: BlockPos) {
        self.level += 1;
        if let Some(s) = TRADES.get().and_then(|t| t.sets.get(self.job as usize)).and_then(|l| l.get(self.level as usize - 1)) {
            self.add(w, s, at);
        }
    }
}

/// The kind of villager that lives in a biome.
pub fn climate_of(biome: u8) -> u8 {
    let n = data().biomes.get(biome as usize).map_or("", |n| n.trim_start_matches("minecraft:"));
    let kind = match n {
        "badlands" | "desert" | "eroded_badlands" | "wooded_badlands" => "desert",
        "bamboo_jungle" | "jungle" | "sparse_jungle" => "jungle",
        "savanna_plateau" | "savanna" | "windswept_savanna" => "savanna",
        "deep_frozen_ocean" | "frozen_ocean" | "frozen_river" | "ice_caves" | "ice_spikes" | "snowy_beach" | "snowy_taiga" | "snowy_plains" | "grove"
        | "snowy_slopes" | "frozen_peaks" | "jagged_peaks" => "snow",
        "swamp" | "mangrove_swamp" => "swamp",
        "old_growth_spruce_taiga" | "old_growth_pine_taiga" | "windswept_gravelly_hills" | "windswept_hills" | "taiga" | "windswept_forest" => "taiga",
        _ => "plains",
    };
    data().entry("villager_type", kind).map_or(PLAINS, |i| i as u8)
}

/// What a villager of a profession sounds like at work.
pub fn work_sound(job: u8) -> Option<u16> {
    let n = data().entries("villager_profession").get(job as usize)?;
    vs_data::sound_id(&format!("minecraft:entity.villager.work_{n}"))
}

fn number(w: &mut World, j: &Json) -> i32 {
    match j {
        Json::Number(n) => n.as_i64().unwrap_or(0) as i32,
        j => w.rng.next_int_between_inclusive(j["min"].as_i64().unwrap_or(0) as i32, j["max"].as_i64().unwrap_or(0) as i32),
    }
}

/// Makes a real offer of a possible one, with its random parts settled.
fn offer(w: &mut World, d: &Deal, at: BlockPos) -> Option<Offer> {
    let (mut want, mut gives) = (d.want.clone(), d.gives.clone());
    let one = [&d.change];
    let changes: Vec<&Json> = match &d.change {
        Json::Array(a) => a.iter().collect(),
        Json::Null => Vec::new(),
        _ => one.to_vec(),
    };
    for c in changes {
        match bare(&c["type"]) {
            "enchant_with_levels" => {
                let level = number(w, &c["levels"]);
                want.count += level;
                let list = enchant::select(&mut w.rng, &gives, level, &pool(&c["options"]));
                if list.is_empty() {
                    return None;
                }
                enchant::put(&mut gives, list);
            }
            "enchant_randomly" => {
                let all = pool(&c["options"]);
                if all.is_empty() {
                    return None;
                }
                let id = all[w.rng.next_int_bounded(all.len() as i32) as usize];
                let level = w.rng.next_int_between_inclusive(1, enchant::get(id).map_or(1, |e| e.most));
                gives = if gives.is(item::BOOK) { Stack::new(item::ENCHANTED_BOOK, 1) } else { gives };
                enchant::put(&mut gives, vec![(id, level)]);
                let mut cost = 2 + w.rng.next_int_bounded(5 + level * 10) + 3 * level;
                if data().tagged("enchantment", "double_trade_price").contains(&id) {
                    cost *= 2;
                }
                want.count = (want.count + cost).min(64);
            }
            "exploration_map" => crate::maps::Quest::read(c).ask(w, &mut gives, at),
            "filtered" if c["item_filter"]["predicates"]["minecraft:map_id"].is_object() => {
                crate::maps::number(&gives)?;
            }
            "set_random_potion" | "set_potion" => {
                let all = data().tagged("potion", "tradeable");
                let n = data().entries("potion").len().max(1) as i32;
                let p = if all.is_empty() { w.rng.next_int_bounded(n) as u16 } else { all[w.rng.next_int_bounded(all.len() as i32) as usize] };
                gives = gives.with_potion(data().entry("potion", bare(&c["potion"])).unwrap_or(p));
            }
            "set_random_dyes" => {
                gives.set(component::DYED_COLOR, Value::Raw(w.rng.next_int_bounded(0x0100_0000).to_be_bytes().to_vec().into()));
            }
            _ => {}
        }
    }
    want.count = want.count.clamp(1, want.max_stack());
    Some(Offer { want, also: d.also.clone(), gives, uses: 0, max: d.max, xp: d.xp, discount: d.discount, demand: 0, special: 0 })
}

fn pool(j: &Json) -> Vec<u16> {
    match j {
        Json::String(s) => match s.strip_prefix('#') {
            Some(t) => data().tagged("enchantment", t.trim_start_matches("minecraft:")),
            None => data().entry("enchantment", s.trim_start_matches("minecraft:")).into_iter().collect(),
        },
        Json::Array(a) => a.iter().flat_map(pool).collect(),
        _ => (0..data().entries("enchantment").len() as u16).collect(),
    }
}

/// Prepares a villager or trader that comes into the world.
pub fn settle(e: &mut Entity, w: &mut World) {
    if e.m().trade.is_some() {
        return;
    }
    let mut t = Trader::new(climate_of(w.biome(e.block())), NONE);
    if e.kind == entity::ZOMBIE_VILLAGER {
        let n = data().entries("villager_profession").len() as i32;
        t.job = w.rng.next_int_bounded(n) as u8;
    }
    e.m().trade = Some(Box::new(t));
}

fn trader(w: &World, who: Option<i32>) -> Option<&Trader> {
    mob::of(w.entities.get(who?)?)?.trade.as_deref()
}

/// Asks plugins about the offers from `n` on.
fn newly(v: &mut Entity, w: &mut World, n: usize) {
    let all = v.m().trade.as_ref().map_or(0, |t| t.offers.len());
    if !rare::on(Rare::NewTrade) || n >= all {
        return;
    }
    for i in (n..all).rev() {
        let ev = Event { number: i as f64, ..rare::about(v) };
        if w.rare(Some(&mut *v), Rare::NewTrade, ev).is_none() && let Some(t) = &mut v.m().trade {
            t.offers.remove(i);
        }
    }
}

/// `Trader::restock`, with plugins that may keep it from one offer or another.
pub fn restock(v: &mut Entity, w: &mut World, now: i64, day: i64) {
    let Some(t) = &mut v.m().trade else { return };
    let old = if rare::on(Rare::Restock) { t.offers.clone() } else { Vec::new() };
    if !t.restock(now, day) {
        return;
    }
    for (i, o) in old.into_iter().enumerate().filter(|o| o.1.uses > 0) {
        let ev = Event { number: i as f64, ..rare::about(v) };
        if w.rare(Some(&mut *v), Rare::Restock, ev).is_none() && let Some(t) = &mut v.m().trade {
            t.offers[i] = o;
        }
    }
}

/// What somebody with this item could buy here.
pub fn goods_for(v: &mut Entity, w: &mut World, held: u16) -> Vec<Stack> {
    if held == 0 {
        return Vec::new();
    }
    let here = v.block();
    let Some(mut t) = v.m().trade.take() else { return Vec::new() };
    let n = t.offers.len();
    t.prepare(w, false, here);
    v.m().trade = Some(t);
    newly(v, w, n);
    let Some(t) = v.m().trade.take() else { return Vec::new() };
    let out = t.offers.iter().filter(|o| o.uses < o.max && (o.want.is(held) || o.also.is(held))).map(|o| o.gives.clone()).collect();
    v.m().trade = Some(t);
    out
}

/// A player wants to trade.
pub fn used(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool) -> Did {
    let wandering = t.kind == entity::WANDERING_TRADER;
    let asleep = t.living.as_ref().is_some_and(|l| l.sleeping.is_some());
    let baby = t.is_baby();
    let Some(mut o) = t.m().trade.take() else { return Did::Pass };
    let busy = o.customer.is_some_and(|c| c != e.id && w.entities.get(c).is_some());
    if !busy && !asleep && !baby {
        let n = o.offers.len();
        o.prepare(w, wandering, t.block());
        t.m().trade = Some(o);
        newly(t, w, n);
        o = match t.m().trade.take() {
            Some(o) => o,
            None => return Did::Pass,
        };
    }
    let none = o.offers.is_empty();
    if !off && !busy && !asleep && !baby {
        e.tick_off(vs_data::ids::custom_stat::TALKED_TO_VILLAGER);
    }
    if none || baby || busy || asleep {
        t.m().trade = Some(o);
        if !busy && !asleep {
            if !wandering {
                t.m().clock = 40;
            }
            t.sound(w, if wandering { sound::ENTITY_WANDERING_TRADER_NO } else { sound::ENTITY_VILLAGER_NO }, 1.0, 1.0);
        }
        return Did::Quiet;
    }
    let fame = o.opinion(e.uuid);
    let hero = e.effect(effect::HERO_OF_THE_VILLAGE).map(|x| 0.3 + 0.0625 * x.level as f64);
    for f in &mut o.offers {
        f.special = -((fame as f32 * f.discount).floor() as i32);
        if let Some(h) = hero {
            f.special -= ((h * f.want.count as f64).floor() as i32).max(1);
        }
    }
    o.customer = Some(e.id);
    t.m().trade = Some(o);
    t.m().brain.stop();
    e.p().wants_cart = Some(t.id);
    Did::Done
}

/// Opens the screen once the trader is back in the world.
pub fn open(e: &mut Entity, w: &mut World, who: i32) {
    let Some(t) = w.entities.get(who) else { return };
    let title = t.name.clone().unwrap_or_else(|| {
        let job = mob::of(t).and_then(|m| m.trade.as_ref()).map_or(0, |t| t.job);
        let n = &data().entries("villager_profession")[job as usize];
        let key = if t.kind == entity::WANDERING_TRADER { "entity.minecraft.wandering_trader".to_string() } else { format!("entity.minecraft.villager.{}", n.trim_start_matches("minecraft:")) };
        Compound::new().with("translate", key.as_str()).into()
    });
    crate::menu::open_trader(e, w, who, title);
    show(e, w, who);
}

/// Sends the list of offers.
fn show(e: &mut Entity, w: &World, who: i32) {
    let Some(menu) = e.player().and_then(|p| p.menu.as_ref()).map(|m| m.id) else { return };
    let wandering = w.entities.get(who).is_some_and(|t| t.kind == entity::WANDERING_TRADER);
    let Some(t) = trader(w, Some(who)) else { return };
    let mut p = Writer::packet(play_out::MERCHANT_OFFERS);
    p.varint(menu as i32).varint(t.offers.len() as i32);
    t.offers.iter().for_each(|o| o.write(&mut p));
    p.varint(t.level).varint(t.xp).bool(!wandering).bool(!wandering);
    e.p().send(&p);
}

fn wanted<'a>(t: &'a Trader, choice: i32, own: &[Stack]) -> Option<(usize, &'a Offer)> {
    let good = |o: &Offer| o.paid_by(&own[0], &own[1]) || own[0].is_empty() && o.paid_by(&own[1], &Stack::EMPTY);
    if let Some(o) = t.offers.get(choice.max(0) as usize).filter(|o| choice > 0 && good(o)) {
        return Some((choice as usize, o));
    }
    t.offers.iter().enumerate().find(|(_, o)| good(o))
}

pub fn result(w: &World, who: Option<i32>, choice: i32, own: &[Stack]) -> Stack {
    trader(w, who).and_then(|t| wanted(t, choice, own)).map_or(Stack::EMPTY, |(_, o)| o.gives.clone())
}

pub fn prices(w: &World, who: Option<i32>, choice: i32) -> [Stack; 2] {
    let o = trader(w, who).and_then(|t| t.offers.get(choice.max(0) as usize));
    o.map_or([Stack::EMPTY, Stack::EMPTY], |o| [o.price(), o.also.clone()])
}

/// `notifyTradeUpdated`: a trader says what it thinks of the payment laid down.
pub fn judge(w: &mut World, who: i32, fine: bool) {
    w.with_entity(who, |w, v| {
        let every = v.info().mob.as_ref().map_or(80, |m| m.ambient_interval);
        if v.m().quiet <= 20 - every {
            return;
        }
        v.m().quiet = -every;
        let s = match (v.kind == entity::WANDERING_TRADER, fine) {
            (true, true) => sound::ENTITY_WANDERING_TRADER_YES,
            (true, false) => sound::ENTITY_WANDERING_TRADER_NO,
            (false, true) => sound::ENTITY_VILLAGER_YES,
            (false, false) => sound::ENTITY_VILLAGER_NO,
        };
        v.say(w, s);
    });
}

/// The player took the goods out of the menu.
pub fn traded(e: &mut Entity, w: &mut World, who: Option<i32>, choice: i32, own: &mut [Stack]) {
    let Some(id) = who else { return };
    let me = e.uuid;
    w.with_entity(id, |w, v| {
        let (n, here) = (3 + v.rng.next_int_bounded(4), v.block());
        let wandering = v.kind == entity::WANDERING_TRADER;
        let Body::Mob(m) = &mut v.body else { return };
        let Some(t) = m.trade.as_deref_mut() else { return };
        let Some((i, _)) = wanted(t, choice, own) else { return };
        w.feat(e.id, crate::advance::Feat::Traded);
        e.tick_off(vs_data::ids::custom_stat::TRADED_WITH_VILLAGER);
        let o = &mut t.offers[i];
        let p = o.price();
        let first = if own[0].is_empty() { 1 } else { 0 };
        own[first].shrink(p.count);
        if !o.also.is_empty() {
            own[1].shrink(o.also.count);
        }
        o.uses += 1;
        t.xp += o.xp;
        t.remember(me, Rumour::Trading, 2);
        let mut xp = n;
        let mut rose = false;
        let had = t.offers.len();
        if !wandering && t.level < 5 && t.xp >= LEVELS[t.level as usize] {
            t.rise(w, here);
            xp += 5;
            rose = true;
        }
        m.quiet = -data().entities[v.kind as usize].mob.as_ref().map_or(80, |i| i.ambient_interval);
        m.mark(bit::STAYS, true);
        w.spawn_experience([v.pos[0], v.pos[1] + 0.5, v.pos[2]], xp);
        v.sound(w, if wandering { sound::ENTITY_WANDERING_TRADER_YES } else { sound::ENTITY_VILLAGER_YES }, 1.0, 1.0);
        v.event(w, 14);
        if rose {
            newly(v, w, had);
            crate::rare::because("villager_trade", || v.add_effect(w, effect::REGENERATION, 200, 0));
        }
    });
    show(e, w, id);
}

pub fn left(w: &mut World, who: i32) {
    if let Some(t) = w.entities.get_mut(who).and_then(mob::of_mut).and_then(|m| m.trade.as_deref_mut()) {
        t.customer = None;
        t.offers.iter_mut().for_each(|o| o.special = 0);
    }
}

crate::saved!(Offer { want, also, gives, uses, max, xp, discount, demand });
crate::saved!(Trader { biome, job, level, xp, offers, ready, restocked, restocks, checked, fame });
