//! Trial spawners and vaults.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use super::dispense;
use crate::block_entity::Data;
use crate::entity::living::Gear;
use crate::entity::physics::{Aim, Mover3};
use crate::entity::{Body, Entity, mob};
use crate::geo::{V3, dist2};
use crate::interact::Did;
use crate::item::Stack;
use crate::loot::Case;
use crate::menu::gear_of;
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::save::Save;
use crate::spawn::{self, By};
use crate::update::Source;
use crate::world::World;
use rustc_hash::FxHashMap;
use serde_json::Value as Json;
use std::path::Path;
use std::sync::{Arc, LazyLock, OnceLock};
use vs_data::ids::{Prop, effect, entity, game_event, item, sound, val};
use vs_data::{DataError, State, data};
use vs_math::random::RandomSource;
use vs_net::nbt::{Compound, Nbt};

// ---- what a trial spawner is made to do ----

/// One of the things a spawner may make, with the settings of the mob as Mojang writes them.
type Potential = (i32, Compound);

#[derive(Debug)]
pub struct Config {
    range: i32,
    total: f32,
    at_once: f32,
    total_more: f32,
    at_once_more: f32,
    pause: i32,
    mobs: Vec<Potential>,
    rewards: Vec<(i32, String)>,
    ominous_items: String,
}

static NAMED: OnceLock<FxHashMap<String, Arc<Config>>> = OnceLock::new();
static PLAIN: LazyLock<Arc<Config>> = LazyLock::new(|| Arc::new(Config::read(&Compound::new())));

use crate::told::json as nbt;

fn bare(s: &str) -> &str {
    s.trim_start_matches("minecraft:")
}

/// Reads all named configurations below `root`, the folder with `datagen`.
pub fn load(root: &Path) -> Result<(), DataError> {
    let base = root.join("datagen/generated/data/minecraft/trial_spawner");
    let mut all = FxHashMap::default();
    let mut folders = vec![base.clone()];
    while let Some(dir) = folders.pop() {
        let io = |e| DataError::Io(dir.display().to_string(), e);
        for (path, folder) in vs_data::files::list(&dir).map_err(io)? {
            if folder {
                folders.push(path);
                continue;
            }
            let name = path.strip_prefix(&base).unwrap_or(&path).with_extension("").to_string_lossy().replace('\\', "/");
            let text = vs_data::files::read(&path).map_err(io)?;
            let json: Json = serde_json::from_slice(&text).map_err(|e| DataError::Json(name.clone(), e))?;
            if let Nbt::Compound(c) = nbt(&json) {
                all.insert(name, Arc::new(Config::read(&c)));
            }
        }
    }
    let _ = NAMED.set(all);
    Ok(())
}

impl Config {
    fn read(c: &Compound) -> Self {
        let f = |k: &str, or: f32| c.float(k).map_or(or, |v| v as f32);
        let weighted = |k: &str| {
            let one = |n: &Nbt| {
                let c = n.as_compound()?;
                Some((c.int("weight").unwrap_or(1) as i32, c.get("data")?.clone()))
            };
            c.list(k).iter().filter_map(one).collect::<Vec<_>>()
        };
        let mut rewards: Vec<_> = weighted("loot_tables_to_eject").into_iter().filter_map(|(n, d)| Some((n, bare(d.as_str()?).to_owned()))).collect();
        if c.get("loot_tables_to_eject").is_none() {
            rewards = ["consumables", "key"].map(|n| (1, format!("spawners/trial_chamber/{n}"))).into();
        }
        Self {
            range: c.int("spawn_range").unwrap_or(4) as i32,
            total: f("total_mobs", 6.0),
            at_once: f("simultaneous_mobs", 2.0),
            total_more: f("total_mobs_added_per_player", 2.0),
            at_once_more: f("simultaneous_mobs_added_per_player", 1.0),
            pause: c.int("ticks_between_spawn").unwrap_or(40) as i32,
            mobs: weighted("spawn_potentials").into_iter().filter_map(|(n, d)| Some((n, d.as_compound()?.clone()))).collect(),
            rewards,
            ominous_items: bare(c.str("items_to_drop_when_ominous").unwrap_or("spawners/trial_chamber/items_to_drop_when_ominous")).to_owned(),
        }
    }

    /// The other way round, for those who look into it.
    fn written(&self) -> Compound {
        let weighted = |n: i32, d: Nbt| Nbt::from(Compound::new().with("weight", n).with("data", d));
        let mut c = Compound::new().with("spawn_range", self.range).with("total_mobs", self.total).with("simultaneous_mobs", self.at_once);
        c.set("total_mobs_added_per_player", self.total_more);
        c.set("simultaneous_mobs_added_per_player", self.at_once_more);
        c.set("ticks_between_spawn", self.pause);
        c.set("spawn_potentials", self.mobs.iter().map(|(n, d)| weighted(*n, d.clone().into())).collect::<Vec<_>>());
        c.set("loot_tables_to_eject", self.rewards.iter().map(|(n, d)| weighted(*n, full(d).as_str().into())).collect::<Vec<_>>());
        c.set("items_to_drop_when_ominous", full(&self.ominous_items));
        c
    }

    /// A configuration by name or written out.
    fn of(n: Option<&Nbt>) -> Arc<Config> {
        match n {
            Some(Nbt::String(s)) => NAMED.get().and_then(|m| m.get(bare(s))).unwrap_or(&PLAIN).clone(),
            Some(Nbt::Compound(c)) => Arc::new(Config::read(c)),
            _ => PLAIN.clone(),
        }
    }
}

/// `WeightedList.getRandom`.
fn draw<'a, T>(list: &'a [(i32, T)], w: &mut World) -> Option<&'a T> {
    let total = list.iter().map(|e| e.0).sum::<i32>();
    if total <= 0 {
        return None;
    }
    let mut n = w.random(total);
    list.iter().find(|e| (n -= e.0, n < 0).1).map(|e| &e.1)
}

// ---- trial spawners ----

#[derive(Clone, Debug)]
pub struct Trial {
    players: Vec<u128>,
    mobs: Vec<u128>,
    cooldown_ends: i64,
    next_at: i64,
    made: i32,
    next: Option<Compound>,
    reward: Option<String>,
    /// The configurations as written, for saving, and what they say.
    raw: [Option<Nbt>; 2],
    plans: [Arc<Config>; 2],
    cooldown: i32,
    range: i32,
    /// What rains down on players of an ominous trial. Follows from the place alone.
    rain: Option<Arc<[(i32, Stack)]>>,
}

impl Default for Trial {
    fn default() -> Self {
        Self {
            players: Vec::new(),
            mobs: Vec::new(),
            cooldown_ends: 0,
            next_at: 0,
            made: 0,
            next: None,
            reward: None,
            raw: [None, None],
            plans: [PLAIN.clone(), PLAIN.clone()],
            cooldown: 36000,
            range: 14,
            rain: None,
        }
    }
}

const INACTIVE: u8 = val::INACTIVE;
const WAITING: u8 = val::WAITING_FOR_PLAYERS;
const ACTIVE: u8 = val::ACTIVE;
const WAITING_TO_EJECT: u8 = val::WAITING_FOR_REWARD_EJECTION;
const EJECTING: u8 = val::EJECTING_REWARD;
const COOLDOWN: u8 = val::COOLDOWN;

/// What the named configuration of a trial spawner says; without a name, the usual one.
pub fn plan(name: &str) -> Compound {
    Config::of(Some(&name.into())).written()
}

fn ids(list: &[u128]) -> Nbt {
    list.iter().map(Save::save).collect::<Vec<_>>().into()
}

fn read_ids(c: &Compound, k: &str) -> Vec<u128> {
    let one = |n: &Nbt| {
        let mut u = 0u128;
        u.load(n);
        u
    };
    c.list(k).iter().map(one).collect()
}

fn full(name: &str) -> String {
    crate::packs::full(name)
}

impl Trial {
    pub fn shown(&self, s: State) -> Compound {
        let mut c = Compound::new();
        if s.val(Prop::TrialSpawnerState) == ACTIVE {
            c.set("next_mob_spawns_at", self.next_at);
        }
        if let Some(n) = &self.next {
            c.set("spawn_data", n.clone());
        }
        c
    }

    pub fn save(&self, c: &mut Compound) {
        c.set("registered_players", ids(&self.players));
        c.set("current_mobs", ids(&self.mobs));
        c.set("cooldown_ends_at", self.cooldown_ends);
        c.set("next_mob_spawns_at", self.next_at);
        c.set("total_mobs_spawned", self.made);
        if let Some(n) = &self.next {
            c.set("spawn_data", n.clone());
        }
        if let Some(r) = &self.reward {
            c.set("ejecting_loot_table", full(r));
        }
        for (k, r) in ["normal_config", "ominous_config"].iter().zip(&self.raw) {
            if let Some(r) = r {
                c.set(k, r.clone());
            }
        }
        c.set("target_cooldown_length", self.cooldown);
        c.set("required_player_range", self.range);
    }

    pub fn load(&mut self, c: &Compound) {
        let raw = [c.get("normal_config").cloned(), c.get("ominous_config").cloned()];
        *self = Self {
            players: read_ids(c, "registered_players"),
            mobs: read_ids(c, "current_mobs"),
            cooldown_ends: c.int("cooldown_ends_at").unwrap_or(0),
            next_at: c.int("next_mob_spawns_at").unwrap_or(0),
            made: c.int("total_mobs_spawned").unwrap_or(0) as i32,
            next: c.compound("spawn_data").cloned(),
            reward: c.str("ejecting_loot_table").map(|s| bare(s).to_owned()),
            plans: [Config::of(raw[0].as_ref()), Config::of(raw[1].as_ref())],
            raw,
            cooldown: c.int("target_cooldown_length").unwrap_or(36000) as i32,
            range: c.int("required_player_range").unwrap_or(14) as i32,
            rain: None,
        };
    }

    fn forget(&mut self) {
        self.players.clear();
        self.made = 0;
        self.next_at = 0;
        self.cooldown_ends = 0;
    }

    fn reset(&mut self) {
        self.mobs.clear();
        self.next = None;
        self.forget();
    }
}

fn of(w: &mut World, p: BlockPos) -> Option<&mut Trial> {
    match &mut w.block_entity(p)?.data {
        Data::Trial(t) => Some(t),
        _ => None,
    }
}

/// A spawn egg changes what the spawner makes.
pub fn set(w: &mut World, p: BlockPos, kind: u16) {
    let one = Compound::new().with("entity", Compound::new().with("id", full(&data().entities[kind as usize].name)));
    let Some(t) = of(w, p) else { return };
    t.reset();
    for i in 0..2 {
        let old = &t.plans[i];
        let list = |l: &[(i32, Nbt)]| Nbt::from(l.iter().map(|(n, d)| Compound::new().with("data", d.clone()).with("weight", *n).into()).collect::<Vec<Nbt>>());
        let c = Compound::new()
            .with("spawn_range", old.range)
            .with("total_mobs", old.total)
            .with("simultaneous_mobs", old.at_once)
            .with("total_mobs_added_per_player", old.total_more)
            .with("simultaneous_mobs_added_per_player", old.at_once_more)
            .with("ticks_between_spawn", old.pause)
            .with("spawn_potentials", list(&[(1, one.clone().into())]))
            .with("loot_tables_to_eject", list(&old.rewards.iter().map(|(n, s)| (*n, full(s).into())).collect::<Vec<_>>()))
            .with("items_to_drop_when_ominous", full(&old.ominous_items));
        t.plans[i] = Arc::new(Config::read(&c));
        t.raw[i] = Some(c.into());
    }
    let s = w.get(p);
    w.set_all(p, s.with(Prop::TrialSpawnerState, INACTIVE));
    w.block_entity_changed(p);
    w.show_block_entity(p);
}

/// Whether nothing solid to the eye is between a spawner and a place.
fn in_sight(w: &World, p: BlockPos, to: V3) -> bool {
    w.trace(to, p.center(), Aim::Visual, Mover3::NOBODY).is_none_or(|h| h.block == p)
}

fn apart(a: BlockPos, b: BlockPos) -> f64 {
    dist2(a.corner(), b.corner())
}

/// Players within reach, by unique id.
fn detect(w: &World, p: BlockPos, range: f64, creative: bool, in_view: bool) -> Vec<u128> {
    let near = |e: &&Entity| {
        apart(e.block(), p) < range * range && !e.is_spectator() && !e.has_left() && (creative || !e.creative()) && (!in_view || in_sight(w, p, e.eyes()))
    };
    w.entities.players.iter().filter_map(|i| w.entities.get(*i)).filter(near).map(|e| e.uuid).collect()
}

/// One tick of a trial spawner while its data is out of the world.
struct Turn<'a> {
    w: &'a mut World,
    p: BlockPos,
    t: Trial,
    ominous: bool,
    /// Clients have to hear about the data.
    show: bool,
}

pub fn tick(w: &mut World, p: BlockPos) {
    let s = w.get(p);
    let (state, now) = (s.val(Prop::TrialSpawnerState), w.env.game_time);
    let allowed = w.env.rules.spawner_blocks_work && w.env.difficulty != 0 && w.env.rules.spawn_mobs;
    let Some(t) = of(w, p) else { return };
    // Nearly all of them only wait, and look around no more than once a second.
    let looks = p.pack().wrapping_add(now) % 20 == 0;
    if t.mobs.is_empty() && !looks && t.next.is_some() {
        let idle = match state {
            WAITING => allowed && t.players.is_empty(),
            COOLDOWN => t.players.is_empty() && now < t.cooldown_ends,
            _ => false,
        };
        if idle {
            return;
        }
    }
    let t = std::mem::take(t);
    let mut o = Turn { w, p, t, ominous: s.on(Prop::Ominous), show: false };
    let before = o.t.mobs.len();
    let (w, mobs) = (&*o.w, &mut o.t.mobs);
    mobs.retain(|u| {
        let e = w.entities.by_uuid(*u).and_then(|i| w.entities.get(i));
        e.is_some_and(|e| e.alive() && !e.is_dead() && apart(e.block(), p) <= (47 * 47) as f64)
    });
    if o.t.mobs.len() != before {
        o.t.next_at = now + o.plan().pause as i64;
    }
    let next = o.step(state, now, allowed);
    let Turn { t, show, w, .. } = o;
    if let Some(to) = of(w, p) {
        *to = t;
    } else {
        return;
    }
    w.block_entity_changed(p);
    if next != state {
        let s = w.get(p);
        w.set_all(p, s.with(Prop::TrialSpawnerState, next));
        w.show_block_entity(p);
    } else if show {
        w.show_block_entity(p);
    }
}

impl Turn<'_> {
    fn plan(&self) -> Arc<Config> {
        self.t.plans[self.ominous as usize].clone()
    }

    /// Chooses the next mob if there is none yet. Returns whether there is one.
    fn has_mob(&mut self) -> bool {
        let plan = self.plan();
        if self.t.next.is_none() {
            self.t.next = Some(draw(&plan.mobs, self.w).cloned().unwrap_or_else(|| Compound::new().with("entity", Compound::new())));
            self.show = true;
        }
        self.t.next.as_ref().and_then(|n| n.compound("entity")).is_some_and(|e| e.str("id").is_some())
    }

    fn step(&mut self, state: u8, now: i64, allowed: bool) -> u8 {
        let plan = self.plan();
        let since = |t: &Trial| now - (t.cooldown_ends - t.cooldown as i64);
        match state {
            INACTIVE => if self.has_mob() { WAITING } else { INACTIVE },
            WAITING => {
                if !allowed {
                    self.t.forget();
                    return WAITING;
                }
                if !self.has_mob() && plan.mobs.is_empty() {
                    return INACTIVE;
                }
                self.look(state, now);
                if self.t.players.is_empty() { WAITING } else { ACTIVE }
            }
            ACTIVE => {
                if !allowed {
                    self.t.forget();
                    return WAITING;
                }
                if !self.has_mob() && plan.mobs.is_empty() {
                    return INACTIVE;
                }
                let more = (self.t.players.len() as f32 - 1.0).max(0.0);
                self.look(state, now);
                if self.ominous {
                    self.rain(now);
                }
                if self.t.made >= (plan.total + plan.total_more * more).floor() as i32 {
                    if self.t.mobs.is_empty() {
                        self.t.cooldown_ends = now + self.t.cooldown as i64;
                        self.t.made = 0;
                        self.t.next_at = 0;
                        return WAITING_TO_EJECT;
                    }
                } else if now >= self.t.next_at
                    && (self.t.mobs.len() as i32) < (plan.at_once + plan.at_once_more * more).floor() as i32
                    && let Some(id) = self.spawn()
                {
                    self.t.mobs.push(id);
                    self.t.made += 1;
                    self.t.next_at = now + plan.pause as i64;
                    if let Some(n) = draw(&plan.mobs, self.w) {
                        self.t.next = Some(n.clone());
                        self.show = true;
                    }
                }
                ACTIVE
            }
            WAITING_TO_EJECT => {
                if since(&self.t) < 40 {
                    return state;
                }
                self.w.sound(None, self.p, sound::BLOCK_TRIAL_SPAWNER_OPEN_SHUTTER, 1.0, 1.0);
                EJECTING
            }
            EJECTING => {
                if since(&self.t) % 30 != 0 {
                    return state;
                }
                if self.t.players.is_empty() {
                    self.w.sound(None, self.p, sound::BLOCK_TRIAL_SPAWNER_CLOSE_SHUTTER, 1.0, 1.0);
                    self.t.reward = None;
                    return COOLDOWN;
                }
                if self.t.reward.is_none() {
                    self.t.reward = draw(&plan.rewards, self.w).cloned();
                }
                if let Some(r) = &self.t.reward {
                    let out = self.w.loot(r, &Case { pos: self.p, ..Case::default() });
                    let out = given(self.w, None, self.p, r, out);
                    if !out.is_empty() {
                        out.into_iter().for_each(|s| eject(self.w, self.p, s));
                        self.w.level_event(None, 3014, self.p, 0);
                    }
                }
                self.t.players.remove(0);
                state
            }
            _ => {
                self.look(state, now);
                if !self.t.players.is_empty() {
                    self.t.made = 0;
                    self.t.next_at = 0;
                    ACTIVE
                } else if now >= self.t.cooldown_ends {
                    let s = self.w.get(self.p);
                    self.w.set_all(self.p, s.with_bool(Prop::Ominous, false));
                    self.ominous = false;
                    self.t.reset();
                    WAITING
                } else {
                    state
                }
            }
        }
    }

    /// Looks for players once a second, and whether they bring an omen.
    fn look(&mut self, state: u8, now: i64) {
        let p = self.p;
        if p.pack().wrapping_add(now) % 20 != 0 || state == COOLDOWN && self.ominous {
            return;
        }
        let range = self.t.range as f64;
        let seen = detect(self.w, p, range, false, true);
        let mut turned = false;
        if !self.ominous
            && let Some((id, bad)) = self.omen(&seen)
        {
            turned = true;
            let mut eyes = p;
            self.w.with_entity(id, |w, e| {
                if bad && let Some(level) = e.effect(effect::BAD_OMEN).map(|b| b.level) {
                    e.remove_effect(effect::BAD_OMEN);
                    e.add_effect(w, effect::TRIAL_OMEN, 18000 * (level + 1), 0);
                }
                eyes = block_at(e.eyes());
            });
            self.w.level_event(None, 3020, eyes, 0);
            self.turn_ominous(now);
        }
        if state == COOLDOWN && !turned {
            return;
        }
        let found = if self.t.players.is_empty() { seen } else { detect(self.w, p, range, false, false) };
        let before = self.t.players.len();
        for u in found {
            if !self.t.players.contains(&u) {
                self.t.players.push(u);
            }
        }
        if self.t.players.len() != before {
            self.t.next_at = self.t.next_at.max(now + 40);
            if !turned {
                self.w.level_event(None, if self.ominous { 3019 } else { 3013 }, p, self.t.players.len() as i32);
            }
        }
    }

    /// The first player with a trial omen, or else the last one with a bad omen.
    fn omen(&self, seen: &[u128]) -> Option<(i32, bool)> {
        let mut bad = None;
        for u in seen {
            let Some(id) = self.w.entities.by_uuid(*u) else { continue };
            let Some(l) = self.w.entities.get(id) else { continue };
            if l.effect(effect::TRIAL_OMEN).is_some() {
                return Some((id, false));
            }
            if l.effect(effect::BAD_OMEN).is_some() {
                bad = Some((id, true));
            }
        }
        bad
    }

    fn turn_ominous(&mut self, now: i64) {
        let s = self.w.get(self.p);
        self.w.set_all(self.p, s.with_bool(Prop::Ominous, true));
        self.w.level_event(None, 3020, self.p, 1);
        self.ominous = true;
        for u in std::mem::take(&mut self.t.mobs) {
            let Some(id) = self.w.entities.by_uuid(u) else { continue };
            self.w.with_entity(id, |w, e| {
                w.level_event(None, 3012, e.block(), 0);
                mob::drop_kept(e, w);
                e.removed = true;
            });
        }
        let plan = self.plan();
        if !plan.mobs.is_empty() {
            self.t.next = None;
        }
        self.t.made = 0;
        self.t.next_at = now + plan.pause as i64;
        self.t.cooldown_ends = now + 160;
        self.show = true;
    }

    fn spawn(&mut self) -> Option<u128> {
        self.has_mob();
        let (p, plan) = (self.p, self.plan());
        let what = self.t.next.clone()?;
        let c = what.compound("entity")?;
        let kind = data().entity_id(bare(c.str("id")?))?;
        let w = &mut *self.w;
        let at = match c.list("Pos") {
            [x, y, z] => [x.as_float()?, y.as_float()?, z.as_float()?],
            _ => {
                let r = plan.range as f64;
                let x = p.x as f64 + (w.rng.next_double() - w.rng.next_double()) * r + 0.5;
                let y = p.y as f64 + w.random(3) as f64 - 1.0;
                [x, y, p.z as f64 + (w.rng.next_double() - w.rng.next_double()) * r + 0.5]
            }
        };
        let info = &data().entities[kind as usize];
        let half = (info.width / 2.0) as f64;
        if !w.is_free(&[at[0] - half, at[1], at[2] - half, at[0] + half, at[1] + info.height as f64, at[2] + half], Mover3::NOBODY, 0)
            || !in_sight(w, p, at)
            || !spawn::rules_ok(w, kind, block_at(at), By::Trial)
        {
            return None;
        }
        let yaw = w.rng.next_float() * 360.0;
        let mut e = w.entity_from(c, kind, at, yaw);
        if !spawn::clear(w, &e) {
            return None;
        }
        if c.0.len() == 1 {
            mob::settle(&mut e, w, mob::Why::Spawner);
        }
        e.m().mark(mob::bit::STAYS, true);
        if let Some(q) = what.compound("equipment") {
            equip(&mut e, w, q);
        }
        let (id, flame) = (e.uuid, self.ominous as i32);
        e.why = "trial_spawner";
        if !w.rare_ok(Some(&mut e), Rare::Spawner, |w, e| Event { block: rare::at(w, p).block, ..e.map_or_else(rare::some, rare::about) }) {
            return None;
        }
        mob::enter(e, w);
        w.level_event(None, 3011, p, flame);
        w.level_event(None, 3012, block_at(at), flame);
        w.notice(game_event::ENTITY_PLACE, block_at(at));
        Some(id)
    }

    /// Lets something fall on the players or mobs of an ominous trial.
    fn rain(&mut self, now: i64) {
        let p = self.p;
        if self.t.rain.is_none() {
            let low = BlockPos::new(p.x.div_euclid(30), p.y.div_euclid(20), p.z.div_euclid(30));
            let seed = self.w.env.seed.wrapping_add(low.pack());
            let made = self.w.loot_from(&self.plan().ominous_items, seed, &Case::default());
            self.t.rain = Some(made.into_iter().filter(|s| !s.is_empty()).map(|s| (s.count, s.with_count(1))).collect());
        }
        let Some(it) = self.t.rain.clone().and_then(|r| draw(&r, self.w).cloned()) else { return };
        if now < self.t.cooldown_ends {
            return;
        }
        let near = |w: &World, u: &u128, player: bool| {
            let id = w.entities.by_uuid(*u)?;
            let e = w.entities.get(id)?;
            let ok = e.alive() && !e.is_dead() && dist2(e.pos, p.center()) <= (self.t.range * self.t.range) as f64;
            (ok && (!player || !e.creative() && !e.is_spectator())).then_some(id)
        };
        let players: Vec<i32> = self.t.players.iter().filter_map(|u| near(self.w, u, true)).collect();
        if players.is_empty() {
            return;
        }
        let mobs: Vec<i32> = self.t.mobs.iter().filter_map(|u| near(self.w, u, false)).collect();
        let w = &mut *self.w;
        let pick = if w.rng.next_bool() { mobs } else { players };
        let id = match pick[..] {
            [] => return,
            [one] => one,
            _ => pick[w.random(pick.len() as i32) as usize],
        };
        let Some((from, tall)) = w.entities.get(id).map(|e| (e.pos, e.height)) else { return };
        let to = [from[0], from[1] + (tall + 2.0 + w.random(4) as f32) as f64, from[2]];
        let hit = w.trace(from, to, Aim::Visual, Mover3::NOBODY).map_or(block_at(to), |h| h.block);
        let q = hit.rel(Dir::Down);
        if !w.get(q).collision().is_empty() {
            return;
        }
        let wait = w.rng.next_int_between_inclusive(60, 120);
        let o = Entity::new(w, entity::OMINOUS_ITEM_SPAWNER, q.center(), Body::Drop(Drop { item: it, wait }));
        w.add_entity(o);
        let pitch = (w.rng.next_float() - w.rng.next_float()) * 0.2 + 1.0;
        w.sound(None, q, sound::BLOCK_TRIAL_SPAWNER_SPAWN_ITEM_BEGIN, 1.0, pitch);
        self.t.cooldown_ends = now + 160;
    }
}

/// `EquipmentUser.equip`.
fn equip(e: &mut Entity, w: &mut World, q: &Compound) {
    let Some(table) = q.str("loot_table") else { return };
    let chance = q.float("slot_drop_chances").map(|f| f as f32);
    let mut taken = Vec::new();
    for s in w.loot(bare(table), &Case { pos: e.block(), ..Case::default() }) {
        let slot = gear_of(&s).unwrap_or(Gear::Hand);
        if s.is_empty() || taken.contains(&slot) {
            continue;
        }
        if let Some(to) = e.gear_mut(slot) {
            *to = if slot == Gear::Hand { s } else { s.with_count(1) };
        }
        if let Some(c) = chance {
            e.m().drops[slot as usize] = c;
        }
        taken.push(slot);
    }
}

/// What plugins leave of something that is given.
fn given(w: &mut World, e: Option<&mut Entity>, p: BlockPos, table: &str, out: Vec<Stack>) -> Vec<Stack> {
    if out.is_empty() || !rare::on(Rare::Gives) {
        return out;
    }
    let ev = Event { screen: full(table), data: rare::pack(&out), ..rare::at(w, p) };
    w.rare(e, Rare::Gives, ev).map_or(Vec::new(), |ev| crate::paper::unpack_items(&ev.data))
}

fn eject(w: &mut World, p: BlockPos, s: Stack) {
    let at = [p.x as f64 + 0.5, p.y as f64 + 1.2, p.z as f64 + 0.5];
    dispense::shoot_out(w, s, 2, Dir::Up, at);
}

// ---- what falls down in ominous trials ----

#[derive(Clone, Debug, Default)]
pub struct Drop {
    pub item: Stack,
    wait: i32,
}

crate::saved!(Drop { item, wait });

pub fn tick_drop(e: &mut Entity, w: &mut World) {
    let (now, p, at) = (e.ticks, e.block(), e.pos);
    let Body::Drop(d) = &mut e.body else { return };
    if now == d.wait - 36 {
        w.sound_at(None, p.center(), sound::BLOCK_TRIAL_SPAWNER_ABOUT_TO_SPAWN_ITEM, Source::Neutral, 1.0, 1.0);
    }
    if now < d.wait {
        return;
    }
    let it = d.item.take();
    e.removed = true;
    if it.is_empty() {
        return;
    }
    if dispense::is_projectile(it.item) {
        dispense::shot_sound(w, at, it.item, Source::Neutral, false);
        dispense::fall(w, at, &it);
    } else {
        w.spawn_item(at, it);
    }
    w.level_event(None, 3021, p, 1);
    w.notice(game_event::ENTITY_PLACE, p);
}

// ---- vaults ----

#[derive(Clone, Debug)]
pub struct Vault {
    table: String,
    shown_table: Option<String>,
    near: f64,
    far: f64,
    key: Stack,
    rewarded: Vec<u128>,
    resumes: i64,
    out: Vec<Stack>,
    needed: i32,
    failed: i64,
    display: Stack,
    linked: Vec<u128>,
    /// Something to save, and something clients see.
    dirty: bool,
    show: bool,
}

const V_INACTIVE: u8 = val::INACTIVE;
const V_ACTIVE: u8 = val::ACTIVE;
const V_UNLOCKING: u8 = val::UNLOCKING;
const V_EJECTING: u8 = val::EJECTING;

impl Default for Vault {
    fn default() -> Self {
        Self {
            table: "chests/trial_chambers/reward".into(),
            shown_table: None,
            near: 4.0,
            far: 4.5,
            key: Stack::new(item::TRIAL_KEY, 1),
            rewarded: Vec::new(),
            resumes: 0,
            out: Vec::new(),
            needed: 0,
            failed: 0,
            display: Stack::EMPTY,
            linked: Vec::new(),
            dirty: false,
            show: false,
        }
    }
}

impl Vault {
    pub fn shown(&self) -> Compound {
        let mut c = Compound::new();
        if !self.display.is_empty() {
            c.set("display_item", self.display.nbt());
        }
        if !self.linked.is_empty() {
            c.set("connected_players", ids(&self.linked));
        }
        Compound::new().with("shared_data", c)
    }

    pub fn save(&self, c: &mut Compound) {
        let mut conf = Compound::new()
            .with("loot_table", full(&self.table))
            .with("activation_range", self.near)
            .with("deactivation_range", self.far)
            .with("key_item", self.key.nbt());
        if let Some(t) = &self.shown_table {
            conf.set("override_loot_table_to_display", full(t));
        }
        c.set("config", conf);
        c.set("shared_data", self.shown().compound("shared_data").cloned().unwrap_or_default());
        let own = Compound::new()
            .with("rewarded_players", ids(&self.rewarded))
            .with("state_updating_resumes_at", self.resumes)
            .with("items_to_eject", self.out.iter().map(|s| s.nbt().into()).collect::<Vec<Nbt>>())
            .with("total_ejections_needed", self.needed);
        c.set("server_data", own);
    }

    pub fn load(&mut self, c: &Compound) {
        *self = Self::default();
        let item = |c: &Compound, k: &str| c.compound(k).map(Stack::read_nbt);
        if let Some(f) = c.compound("config") {
            if let Some(t) = f.str("loot_table") {
                self.table = bare(t).to_owned();
            }
            self.shown_table = f.str("override_loot_table_to_display").map(|t| bare(t).to_owned());
            self.near = f.float("activation_range").unwrap_or(self.near);
            self.far = f.float("deactivation_range").unwrap_or(self.far);
            if let Some(k) = item(f, "key_item") {
                self.key = k;
            }
        }
        if let Some(s) = c.compound("shared_data") {
            self.display = item(s, "display_item").unwrap_or(Stack::EMPTY);
            self.linked = read_ids(s, "connected_players");
        }
        if let Some(s) = c.compound("server_data") {
            self.rewarded = read_ids(s, "rewarded_players");
            self.resumes = s.int("state_updating_resumes_at").unwrap_or(0);
            self.out = s.list("items_to_eject").iter().filter_map(Nbt::as_compound).map(Stack::read_nbt).collect();
            self.needed = s.int("total_ejections_needed").unwrap_or(0) as i32;
        }
    }

    fn display(&mut self, s: Stack) {
        if !(s.same(&self.display) && s.count == self.display.count) {
            self.display = s;
            (self.dirty, self.show) = (true, true);
        }
    }

    fn pause(&mut self, until: i64) {
        self.resumes = until;
        self.dirty = true;
    }

    fn link(&mut self, w: &World, p: BlockPos, range: f64) {
        let mut now = detect(w, p, range, true, false);
        now.retain(|u| !self.rewarded.contains(u));
        now.sort_unstable();
        if now != self.linked {
            self.linked = now;
            (self.dirty, self.show) = (true, true);
        }
    }

    fn cycle(&mut self, w: &mut World, p: BlockPos, state: u8) {
        if self.key.is_empty() || state == V_INACTIVE {
            return self.display(Stack::EMPTY);
        }
        let made = w.loot_by_chance(self.shown_table.as_ref().unwrap_or(&self.table), &Case { pos: p, ..Case::default() });
        let mut one = if made.is_empty() { Stack::EMPTY } else { made[w.random(made.len() as i32) as usize].clone() };
        if rare::on(Rare::Shows) {
            let ev = rare::with_item(rare::at(w, p), &one);
            let Some(ev) = w.rare(None, Rare::Shows, ev) else { return };
            one = rare::item_of(&ev);
        }
        self.display(one);
    }

    /// Who is near decides whether the vault is awake.
    fn wake(&mut self, w: &World, p: BlockPos, range: f64) -> u8 {
        self.link(w, p, range);
        self.pause(w.env.game_time + 20);
        if self.linked.is_empty() { V_INACTIVE } else { V_ACTIVE }
    }

    fn enter(&mut self, w: &mut World, p: BlockPos, s: State, from: u8, to: u8) {
        w.set_all(p, s.with(Prop::VaultState, to));
        if from == V_EJECTING {
            w.sound(None, p, sound::BLOCK_VAULT_CLOSE_SHUTTER, 1.0, 1.0);
        }
        let ominous = s.on(Prop::Ominous) as i32;
        match to {
            V_INACTIVE => {
                self.display(Stack::EMPTY);
                w.level_event(None, 3016, p, ominous);
            }
            V_ACTIVE => {
                if self.display.is_empty() {
                    self.cycle(w, p, to);
                }
                w.level_event(None, 3015, p, ominous);
            }
            V_UNLOCKING => w.sound(None, p, sound::BLOCK_VAULT_INSERT_ITEM, 1.0, 1.0),
            _ => w.sound(None, p, sound::BLOCK_VAULT_OPEN_SHUTTER, 1.0, 1.0),
        }
    }
}

fn vault(w: &mut World, p: BlockPos) -> Option<&mut Vault> {
    match &mut w.block_entity(p)?.data {
        Data::Vault(v) => Some(v),
        _ => None,
    }
}

/// Runs something with a vault while its data is out of the world, then puts it back and tells everyone.
fn with_vault(w: &mut World, p: BlockPos, f: impl FnOnce(&mut World, &mut Vault)) {
    let Some(v) = vault(w, p) else { return };
    let mut v = std::mem::take(v);
    f(w, &mut v);
    let (dirty, show) = (std::mem::take(&mut v.dirty), std::mem::take(&mut v.show));
    if let Some(to) = vault(w, p) {
        *to = v;
        if dirty {
            w.block_entity_changed(p);
        }
        if show {
            w.show_block_entity(p);
        }
    }
}

pub fn tick_vault(w: &mut World, p: BlockPos) {
    let (s, now) = (w.get(p), w.env.game_time);
    let state = s.val(Prop::VaultState);
    let cycles = state == V_ACTIVE && now % 20 == 0;
    if !cycles && vault(w, p).is_none_or(|v| now < v.resumes) {
        return;
    }
    with_vault(w, p, |w, v| {
        if cycles {
            v.cycle(w, p, state);
        }
        if now < v.resumes {
            return;
        }
        let next = match state {
            V_INACTIVE => v.wake(w, p, v.near),
            V_ACTIVE => v.wake(w, p, v.far),
            V_UNLOCKING => {
                v.pause(now + 20);
                V_EJECTING
            }
            _ => match v.out.pop() {
                None => {
                    v.needed = 0;
                    v.wake(w, p, v.far)
                }
                Some(it) => {
                    let done = if v.needed == 1 { 1.0 } else { 1.0 - (v.out.len() as f32) / (v.needed as f32 - 1.0) };
                    eject(w, p, it);
                    w.level_event(None, 3017, p, 0);
                    w.sound(None, p, sound::BLOCK_VAULT_EJECT_ITEM, 1.0, 0.8 + 0.4 * done);
                    v.display(v.out.last().cloned().unwrap_or(Stack::EMPTY));
                    v.pause(now + 20);
                    V_EJECTING
                }
            },
        };
        if next != state {
            v.enter(w, p, s, state, next);
        }
    });
}

/// A click with an item in hand.
pub fn insert_key(e: &mut Entity, w: &mut World, s: State, p: BlockPos, off: bool) -> Did {
    let state = s.val(Prop::VaultState);
    let held = e.p().inv.hand(off).clone();
    if held.is_empty() || state != V_ACTIVE || vault(w, p).is_none() {
        return Did::Empty;
    }
    let now = w.env.game_time;
    with_vault(w, p, |w, v| {
        if v.key.is_empty() {
            return;
        }
        let wrong = if !held.same(&v.key) || held.count < v.key.count {
            Some(sound::BLOCK_VAULT_INSERT_ITEM_FAIL)
        } else if v.rewarded.contains(&e.uuid) {
            Some(sound::BLOCK_VAULT_REJECT_REWARDED_PLAYER)
        } else {
            None
        };
        if let Some(noise) = wrong {
            if now >= v.failed + 15 {
                w.sound(None, p, noise, 1.0, 1.0);
                v.failed = now;
            }
            return;
        }
        let luck = e.attr(vs_data::ids::attribute::LUCK) as f32;
        let out = w.loot(&v.table, &Case { pos: p, luck, tool: Some(&held), ..Case::default() });
        let out = given(w, Some(&mut *e), p, &v.table, out);
        if out.is_empty() {
            return;
        }
        e.count(crate::stats::Stat::used(held.item), 1);
        if !e.creative() {
            e.p().inv.hand_mut(off).shrink(v.key.count);
        }
        v.needed = out.len() as i32;
        v.out = out;
        v.display(v.out.last().cloned().unwrap_or(Stack::EMPTY));
        v.pause(now + 14);
        v.enter(w, p, s, state, V_UNLOCKING);
        v.rewarded.push(e.uuid);
        if v.rewarded.len() > 128 {
            v.rewarded.remove(0);
        }
        // The one with the key is out of the world while clicking, so nobody else is mistaken for them.
        v.link(w, p, v.far);
    });
    Did::Told
}
