//! What players have done, as numbers: the statistics screen, and what scores can follow.
//!
//! Some of them grow every tick, so the general ones lie in an array. Clients hear about them only when they ask.

use crate::entity::Entity;
use crate::world::World;
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;
use vs_data::data;
use vs_data::ids::{custom_stat, entity, play_out};
use vs_net::nbt::{Compound, Nbt};
use vs_net::Writer;

/// One thing that is counted: the kind, and of what.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stat(u8, u16);

/// Names of the kinds in Mojang's order, and the list their second half is from.
const KINDS: [(&str, &str); 9] = [
    ("mined", "block"),
    ("crafted", "item"),
    ("used", "item"),
    ("broken", "item"),
    ("picked_up", "item"),
    ("dropped", "item"),
    ("killed", "entity_type"),
    ("killed_by", "entity_type"),
    ("custom", "custom_stat"),
];
const CUSTOM: u8 = 8;
const GENERAL: usize = 78;

impl Stat {
    pub const fn mined(block: u16) -> Self {
        Self(0, block)
    }
    pub const fn crafted(item: u16) -> Self {
        Self(1, item)
    }
    pub const fn used(item: u16) -> Self {
        Self(2, item)
    }
    pub const fn broken(item: u16) -> Self {
        Self(3, item)
    }
    pub const fn picked_up(item: u16) -> Self {
        Self(4, item)
    }
    pub const fn dropped(item: u16) -> Self {
        Self(5, item)
    }
    pub const fn killed(kind: u16) -> Self {
        Self(6, kind)
    }
    pub const fn killed_by(kind: u16) -> Self {
        Self(7, kind)
    }
    /// One of `custom_stat`.
    pub const fn general(n: u8) -> Self {
        Self(CUSTOM, n as u16)
    }

    /// `minecraft.mined:minecraft.stone`, as objectives name it.
    pub fn named(name: &str) -> Option<Self> {
        let (kind, of) = name.split_once(':')?;
        let k = KINDS.iter().position(|k| k.0 == kind.trim_start_matches("minecraft."))?;
        Some(Self(k as u8, data().entry(KINDS[k].1, of.trim_start_matches("minecraft."))?))
    }
}

/// What goes up all the time: how far and how long. Nobody is told of each step.
static COMMON: std::sync::LazyLock<Vec<bool>> = std::sync::LazyLock::new(|| {
    let is = |n: &str| n.ends_with("_one_cm") || n.ends_with("_time") || n.contains("time_since");
    data().entries(KINDS[CUSTOM as usize].1).iter().map(|n| is(n)).collect()
});

impl Stat {
    pub fn is_common(self) -> bool {
        self.0 == CUSTOM && COMMON.get(self.1 as usize).copied().unwrap_or(false)
    }

    pub fn name(self) -> String {
        let (kind, of) = KINDS[self.0 as usize];
        let name = &data().entries(of)[self.1 as usize];
        format!("minecraft.{kind}:minecraft.{}", name.trim_start_matches("minecraft:"))
    }

    pub fn all_names() -> impl Iterator<Item = String> {
        KINDS.iter().enumerate().flat_map(|(k, (_, of))| (0..data().entries(of).len()).map(move |i| Self(k as u8, i as u16).name()))
    }
}

#[derive(Clone, Debug)]
pub struct Counts {
    general: Box<[i32; GENERAL]>,
    /// Which of them were ever counted, and which the client does not know yet.
    known: u128,
    news: u128,
    /// All others, and whether the client does not know them yet.
    others: FxHashMap<Stat, (i32, bool)>,
    /// What scores follow. Each step of those is written down: by how much, or nothing for starting over.
    pub watched: Option<Arc<FxHashSet<Stat>>>,
    /// What plugins have not heard of yet.
    pub told: Vec<(Stat, i32)>,
    pub steps: Vec<(Stat, Option<i32>)>,
}

impl Default for Counts {
    fn default() -> Self {
        Self { general: Box::new([0; GENERAL]), known: 0, news: 0, others: FxHashMap::default(), watched: None, told: Vec::new(), steps: Vec::new() }
    }
}

impl Counts {
    #[inline]
    pub fn add(&mut self, s: Stat, n: i32) {
        if s.0 == CUSTOM {
            let v = &mut self.general[s.1 as usize];
            *v = v.saturating_add(n);
            self.known |= 1 << s.1;
            self.news |= 1 << s.1;
        } else {
            let v = self.others.entry(s).or_default();
            *v = (v.0.saturating_add(n), true);
        }
        self.step(s, Some(n));
        if crate::rare::on(crate::rare::Rare::Count) && !s.is_common() {
            self.told.push((s, n));
        }
    }

    /// Starts a general one over.
    pub fn reset(&mut self, n: u8) {
        self.general[n as usize] = 0;
        self.known |= 1 << n;
        self.news |= 1 << n;
        self.step(Stat::general(n), None);
    }

    #[inline]
    fn step(&mut self, s: Stat, n: Option<i32>) {
        if self.watched.as_ref().is_some_and(|w| w.contains(&s)) {
            self.steps.push((s, n));
        }
    }

    pub fn value(&self, s: Stat) -> i32 {
        if s.0 == CUSTOM { self.general[s.1 as usize] } else { self.others.get(&s).map_or(0, |v| v.0) }
    }

    pub fn general(&self, n: u8) -> i32 {
        self.general[n as usize]
    }

    /// The next answer lists everything.
    pub fn tell_all(&mut self) {
        self.news = self.known;
        self.others.values_mut().for_each(|v| v.1 = true);
    }

    /// `ServerStatsCounter.sendStats`: what has changed since the client asked the last time.
    pub fn answer(&mut self) -> Writer {
        let mut w = Writer::packet(play_out::AWARD_STATS);
        let news = std::mem::take(&mut self.news);
        w.varint(news.count_ones() as i32 + self.others.values().filter(|v| v.1).count() as i32);
        for n in (0..GENERAL).filter(|n| news >> n & 1 != 0) {
            w.varint(CUSTOM as i32).varint(n as i32).varint(self.general[n]);
        }
        for (s, v) in self.others.iter_mut().filter(|v| v.1.1) {
            v.1 = false;
            w.varint(s.0 as i32).varint(s.1 as i32).varint(v.0);
        }
        w
    }

    /// By name, so that a later version of the game finds them again.
    pub fn save(&self) -> Compound {
        let mut c = Compound::new();
        for (k, (kind, list)) in KINDS.iter().enumerate() {
            let names = data().entries(list);
            let name = |i: u16| names[i as usize].trim_start_matches("minecraft:").to_owned();
            let mut own: Vec<(String, Nbt)> = if k as u8 == CUSTOM {
                (0..GENERAL).filter(|n| self.known >> n & 1 != 0).map(|n| (name(n as u16), self.general[n].into())).collect()
            } else {
                self.others.iter().filter(|(s, _)| s.0 == k as u8).map(|(s, v)| (name(s.1), v.0.into())).collect()
            };
            if !own.is_empty() {
                own.sort_by(|a, b| a.0.cmp(&b.0));
                c.set(kind, Compound(own));
            }
        }
        c
    }

    pub fn load(&mut self, c: &Compound) {
        for (k, (kind, list)) in KINDS.iter().enumerate() {
            for (name, v) in c.compound(kind).into_iter().flat_map(|c| &c.0) {
                let (Some(i), Some(v)) = (data().entry(list, name), v.as_int()) else { continue };
                if k as u8 != CUSTOM {
                    self.others.insert(Stat(k as u8, i), (v as i32, true));
                } else if (i as usize) < GENERAL {
                    self.general[i as usize] = v as i32;
                    self.known |= 1 << i;
                }
            }
        }
        self.tell_all();
    }
}

/// Which distance counts for riding it.
pub fn riding(kind: u16) -> Option<u8> {
    use custom_stat::*;
    let i = &data().entities[kind as usize];
    Some(match kind {
        entity::PIG => PIG_ONE_CM,
        entity::STRIDER => STRIDER_ONE_CM,
        entity::HAPPY_GHAST => HAPPY_GHAST_ONE_CM,
        entity::NAUTILUS | entity::ZOMBIE_NAUTILUS => NAUTILUS_ONE_CM,
        _ if i.name.ends_with("minecart") => MINECART_ONE_CM,
        _ if i.name.ends_with("_boat") || i.name.ends_with("_raft") => BOAT_ONE_CM,
        k if crate::entity::vehicle::is_horse(k) => HORSE_ONE_CM,
        _ => return None,
    })
}

impl Entity {
    /// Counts something this one did, if it is a player.
    #[inline]
    pub fn count(&mut self, s: Stat, n: i32) {
        if let Some(p) = self.player_mut() {
            p.counts.add(s, n);
        }
    }

    /// One of `custom_stat`.
    #[inline]
    pub fn tick_off(&mut self, n: u8) {
        self.count(Stat::general(n), 1);
    }
}

impl World {
    /// The same for somebody who may be at work right now, or far away. It counts at the end of the tick.
    pub fn count(&mut self, who: i32, s: Stat, n: i32) {
        self.counted.push((who, s, n));
    }

    pub(crate) fn settle_counts(&mut self) {
        for (who, s, n) in std::mem::take(&mut self.counted) {
            if let Some(e) = self.entities.get_mut(who) {
                e.count(s, n);
            } else if self.is_abroad(|i, _| i == who).is_some() {
                self.errand(move |w| {
                    if let Some(e) = w.entities.get_mut(who) {
                        e.count(s, n);
                    }
                });
            }
        }
    }
}

#[test]
fn counts_survive_saving() {
    crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
    let mut c = Counts::default();
    let stone = Stat::named("minecraft.mined:minecraft.stone").unwrap();
    c.add(stone, 3);
    c.add(Stat::general(custom_stat::JUMP), i32::MAX);
    c.add(Stat::general(custom_stat::JUMP), 5);
    c.reset(custom_stat::TIME_SINCE_REST);
    let mut d = Counts::default();
    d.load(&c.save());
    assert_eq!((d.others.clone(), d.general(custom_stat::JUMP), d.known), (c.others.clone(), i32::MAX, c.known));
    assert_eq!(d.answer().0.len(), c.answer().0.len());
}
