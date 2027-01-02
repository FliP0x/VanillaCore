//! Raids on villages, and what raiders know about them.
//!
//! A raid only holds the ids of its raiders. Their health is added up once per tick for the bar, instead of on every
//! hit.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use crate::chunk::Height;
use crate::entity::living::{Effect, Gear};
use crate::entity::mob::{self, Mob, Why};
use crate::entity::{Entity, Harm};
use crate::geo::{V3, dist2};
use crate::item::{Stack, Value};
use crate::points::{BELL, HOME, JOBS};
use crate::pos::{BlockPos, ChunkPos, Dir, PosExt, block_at};
use crate::save::Save;
use crate::world::{Shout, To, World};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, LazyLock};
use vs_data::data;
use vs_data::ids::{block, component, effect, entity, item, play_out, sound};
use vs_math::mth;
use vs_math::random::RandomSource;
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

/// What a raider or a member of a patrol keeps in mind.
#[derive(Clone, Debug, Default)]
pub struct Band {
    /// Where the patrol is going.
    pub goal: Option<BlockPos>,
    pub leader: bool,
    pub patrols: bool,
    pub wave: i32,
    pub joins: bool,
    pub raid: Option<i32>,
    pub outside: i32,
    pub cheers: bool,
    /// Ticks left of the current spell, and which one it is.
    pub cast: i32,
    pub spell: u8,
    /// Attacks everything.
    pub johnny: bool,
    /// Ravagers: ticks after a hit, stunned, and roaring.
    pub hit: i32,
    pub stun: i32,
    pub roar: i32,
    /// Beds it has already been to.
    pub visited: Vec<BlockPos>,
    /// Banners that cannot be reached, and until when.
    pub lost: Vec<(i32, i64)>,
    pub heals_at: i64,
}

crate::saved!(Band { goal, leader, patrols, wave, joins, raid, cheers, cast, johnny, stun, roar });

pub fn is_raider(kind: u16) -> bool {
    use entity::*;
    matches!(kind, PILLAGER | VINDICATOR | EVOKER | ILLUSIONER | RAVAGER | WITCH)
}

pub fn is_illager(kind: u16) -> bool {
    use entity::*;
    matches!(kind, PILLAGER | VINDICATOR | EVOKER | ILLUSIONER)
}

pub fn can_lead(kind: u16) -> bool {
    !matches!(kind, entity::RAVAGER | entity::WITCH)
}

pub fn band(e: &Entity) -> Option<&Band> {
    mob::of(e)?.band.as_deref()
}

pub fn band_mut(e: &mut Entity) -> Option<&mut Band> {
    mob::of_mut(e)?.band.as_deref_mut()
}

// ---- the banner ----

static BANNER: LazyLock<Stack> = LazyLock::new(|| {
    let mut s = Stack::new(item::WHITE_BANNER, 1);
    let layers = [("rhombus", 9), ("stripe_bottom", 8), ("stripe_center", 7), ("border", 8), ("stripe_middle", 15), ("half_horizontal", 8), ("circle", 8), ("border", 15)];
    let mut w = Writer::new();
    w.varint(layers.len() as i32);
    for (name, colour) in layers {
        w.varint(data().entry("banner_pattern", name).unwrap_or(0) as i32 + 1).varint(colour);
    }
    s.set(component::BANNER_PATTERNS, Value::Raw(w.0.into()));
    // Shown without its patterns listed.
    let mut w = Writer::new();
    w.bool(true).bool(false).varint(1).varint(component::BANNER_PATTERNS as i32);
    s.set(component::TOOLTIP_DISPLAY, Value::Raw(w.0.into()));
    let mut w = Writer::new();
    text("block.minecraft.ominous_banner").write(&mut w);
    s.set(component::ITEM_NAME, Value::Raw(w.0.into()));
    let mut w = Writer::new();
    w.varint(1);
    s.set(component::RARITY, Value::Raw(w.0.into()));
    s
});

pub fn banner() -> &'static Stack {
    &BANNER
}

pub fn is_banner(s: &Stack) -> bool {
    s.count == 1 && s.same(&BANNER)
}

pub fn is_captain(e: &Entity) -> bool {
    band(e).is_some_and(|b| b.leader) && is_banner(e.gear(Gear::Head))
}

/// Puts the banner on.
pub fn crown(e: &mut Entity) {
    if let Some(s) = e.gear_mut(Gear::Head) {
        *s = BANNER.clone();
    }
    e.m().drops[Gear::Head as usize] = 2.0;
}

/// The part of `finalizeSpawn` that raiders have in common.
pub fn settle(e: &mut Entity, w: &mut World, why: Why) {
    let own = !matches!(why, Why::Patrol | Why::Event | Why::Structure);
    let picked = own && w.rng.next_float() < 0.06 && can_lead(e.kind);
    let witch = e.kind == entity::WITCH;
    let Some(b) = band_mut(e) else { return };
    b.leader |= picked;
    b.patrols |= why == Why::Patrol;
    b.joins = !witch || why != Why::Natural;
    if b.leader {
        crown(e);
    }
}

// ---- the bar on top of the screen ----

fn text(key: &str) -> Nbt {
    Compound::new().with("translate", key).into()
}

#[derive(Debug)]
pub struct Bar {
    id: u128,
    name: Nbt,
    progress: f32,
    colour: i32,
    marks: i32,
    flags: u8,
    pub players: Vec<i32>,
    visible: bool,
}

impl Bar {
    pub fn new(id: u128, name: Nbt, colour: i32, marks: i32, flags: u8) -> Self {
        Self { id, name, progress: 0.0, colour, marks, flags, players: Vec::new(), visible: true }
    }

    fn packet(&self, what: i32) -> Writer {
        let mut w = Writer::packet(play_out::BOSS_EVENT);
        w.uuid(self.id).varint(what);
        match what {
            0 => {
                self.name.write(&mut w);
                w.f32(self.progress).varint(self.colour).varint(self.marks).u8(self.flags);
            }
            2 => _ = w.f32(self.progress),
            3 => self.name.write(&mut w),
            _ => {}
        }
        w
    }

    fn tell(&self, w: &mut World, to: Vec<i32>, what: i32) {
        self.tell_into(&mut w.shouts, to, what);
    }

    fn tell_into(&self, out: &mut Vec<Shout>, to: Vec<i32>, what: i32) {
        if !to.is_empty() {
            out.push(Shout { to: To::These(to), packet: self.packet(what) });
        }
    }

    /// Takes the bar from players who are elsewhere now.
    pub(crate) fn part(&mut self, stays: impl Fn(i32) -> bool, out: &mut Vec<Shout>) {
        let (stay, gone): (Vec<i32>, Vec<i32>) = self.players.iter().partition(|p| stays(**p));
        self.players = stay;
        if self.visible {
            self.tell_into(out, gone, 1);
        }
    }

    pub fn progress(&mut self, w: &mut World, v: f32) {
        let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        if v != self.progress {
            self.progress = v;
            if self.visible {
                self.tell(w, self.players.clone(), 2);
            }
        }
    }

    pub fn rename(&mut self, w: &mut World, name: Nbt) {
        if name != self.name {
            self.name = name;
            if self.visible {
                self.tell(w, self.players.clone(), 3);
            }
        }
    }

    pub fn show_to(&mut self, w: &mut World, now: Vec<i32>) {
        if now == self.players {
            return;
        }
        let new = now.iter().copied().filter(|p| !self.players.contains(p)).collect();
        let gone = self.players.iter().copied().filter(|p| !now.contains(p)).collect();
        self.players = now;
        if self.visible {
            self.tell(w, new, 0);
            self.tell(w, gone, 1);
        }
    }

    pub fn show(&mut self, w: &mut World, on: bool) {
        if on != self.visible {
            self.visible = on;
            self.tell(w, self.players.clone(), if on { 0 } else { 1 });
        }
    }
}

// ---- raids ----

const ONGOING: u8 = 0;
const VICTORY: u8 = 1;
const LOSS: u8 = 2;
const STOPPED: u8 = 3;

#[derive(Debug)]
pub struct Raid {
    pub center: BlockPos,
    started: bool,
    active: bool,
    ticks: i64,
    /// How bad the omen is, up to 5.
    omen: i32,
    pub waves: i32,
    cooldown: i32,
    after: i32,
    total: f32,
    groups: i32,
    status: u8,
    heroes: Vec<u128>,
    celebrated: i32,
    next_at: Option<BlockPos>,
    /// Wave, id and health of every raider.
    raiders: Vec<(i32, i32, f32)>,
    leaders: Vec<(i32, i32)>,
    bar: Bar,
}

impl Default for Raid {
    fn default() -> Self {
        Self {
            center: BlockPos::default(),
            started: false,
            active: true,
            ticks: 0,
            omen: 0,
            waves: 0,
            cooldown: 300,
            after: 0,
            total: 0.0,
            groups: 0,
            status: ONGOING,
            heroes: Vec::new(),
            celebrated: 0,
            next_at: None,
            raiders: Vec::new(),
            leaders: Vec::new(),
            bar: Bar::new(0, text(NAME), 2, 2, 0),
        }
    }
}

crate::saved!(Raid { center, started, active, ticks, omen, waves, cooldown, after, total, groups, status, heroes });

const NAME: &str = "event.minecraft.raid";

fn waves_of(difficulty: i32) -> i32 {
    [0, 3, 5, 7][difficulty.clamp(0, 3) as usize]
}

const WAVES: [(u16, [i32; 8]); 5] = [
    (entity::VINDICATOR, [0, 0, 2, 0, 1, 4, 2, 5]),
    (entity::EVOKER, [0, 0, 0, 0, 0, 1, 1, 2]),
    (entity::PILLAGER, [0, 4, 3, 3, 4, 4, 4, 2]),
    (entity::WITCH, [0, 0, 0, 0, 3, 0, 0, 1]),
    (entity::RAVAGER, [0, 0, 0, 1, 0, 1, 0, 2]),
];

fn block_dist2(a: BlockPos, b: BlockPos) -> i64 {
    let d = [a.x - b.x, a.y - b.y, a.z - b.z].map(i64::from);
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}

impl Raid {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn is_won(&self) -> bool {
        self.status == VICTORY
    }

    pub fn is_lost(&self) -> bool {
        self.status == LOSS
    }

    pub fn is_over(&self) -> bool {
        matches!(self.status, VICTORY | LOSS)
    }

    pub fn has_begun(&self) -> bool {
        self.waves > 0
    }

    pub fn between_waves(&self) -> bool {
        self.waves > 0 && self.raiders.is_empty() && self.cooldown > 0
    }

    pub fn can_grow(&self) -> bool {
        self.omen < 5
    }

    pub fn leader(&self, wave: i32) -> Option<i32> {
        self.leaders.iter().find(|l| l.0 == wave).map(|l| l.1)
    }

    pub fn set_leader(&mut self, wave: i32, id: i32) {
        self.leaders.retain(|l| l.0 != wave);
        self.leaders.push((wave, id));
    }

    fn bonus_wave(&self) -> bool {
        self.omen > 1
    }

    fn more_waves(&self) -> bool {
        if self.bonus_wave() { self.waves <= self.groups } else { self.waves != self.groups }
    }

    /// Plugins hear of what becomes of it.
    fn tells(&self, w: &mut World, id: i32, what: &str, who: Vec<u128>) {
        if rare::on(Rare::Raid) {
            let c = crate::paper::raid(w, self.one(id));
            let list = who.iter().filter_map(|u| w.entities.get(w.entities.by_uuid(*u)?)).map(|e| format!("{:032x} {}", e.uuid, crate::plugins::being(e).kind)).collect();
            w.rarely(None, Rare::Raid, |w, _| Event { screen: what.into(), list, data: crate::paper::pack(c), ..rare::at(w, self.center) });
        }
    }

    fn stop(&mut self, w: &mut World, id: i32, why: &str) {
        self.tells(w, id, &format!("stop {why}"), Vec::new());
        self.active = false;
        self.bar.show_to(w, Vec::new());
        self.status = STOPPED;
    }

    fn tick(&mut self, w: &mut World, id: i32, all: &[(i32, BlockPos)]) {
        if self.status == STOPPED {
            return;
        }
        if self.is_over() {
            self.celebrated += 1;
            if self.celebrated >= 600 {
                return self.stop(w, id, "FINISHED");
            }
            if self.celebrated % 20 == 0 {
                self.update_players(w, id, all);
                self.bar.show(w, true);
                if self.is_won() {
                    self.bar.progress(w, 0.0);
                    self.bar.rename(w, text("event.minecraft.raid.victory.full"));
                } else {
                    self.bar.rename(w, text("event.minecraft.raid.defeat.full"));
                }
            }
            return;
        }
        let was = self.active;
        self.active = w.loaded(self.center);
        if w.env.difficulty == 0 {
            return self.stop(w, id, "PEACE");
        }
        if was != self.active {
            self.bar.show(w, self.active);
        }
        if !self.active {
            return;
        }
        if !w.is_village(self.center) {
            self.move_center(w);
            if !w.is_village(self.center) {
                if self.waves > 0 {
                    self.status = LOSS;
                    self.tells(w, id, "finish", Vec::new());
                } else {
                    self.stop(w, id, "NOT_IN_VILLAGE");
                }
            }
        }
        self.ticks += 1;
        if self.ticks >= 48000 {
            return self.stop(w, id, "TIMEOUT");
        }
        let mut health = 0.0;
        for r in &mut self.raiders {
            if let Some(l) = w.entities.get(r.1).and_then(|e| e.living.as_ref()) {
                r.2 = l.health;
            }
            health += r.2;
        }
        let alive = self.raiders.len();
        if alive > 0 {
            self.bar.progress(w, health / self.total);
        }
        if alive == 0 && self.more_waves() {
            if self.cooldown <= 0 {
                if self.cooldown == 0 && self.waves > 0 {
                    self.cooldown = 300;
                    self.bar.rename(w, text(NAME));
                    return;
                }
            } else {
                let stale = self.next_at.is_some_and(|p| !w.is_active(p));
                if self.next_at.is_none() && self.cooldown % 5 == 0 || stale {
                    self.next_at = self.find_place(w, 8);
                }
                if self.cooldown == 300 || self.cooldown % 20 == 0 {
                    self.update_players(w, id, all);
                }
                self.cooldown -= 1;
                self.bar.progress(w, (300 - self.cooldown) as f32 / 300.0);
            }
        }
        if self.ticks % 20 == 0 {
            self.update_players(w, id, all);
            self.update_raiders(w);
            let name = if (1..=2).contains(&alive) {
                let left = Compound::new().with("translate", "event.minecraft.raid.raiders_remaining").with("with", vec![Nbt::Int(alive as i32)]);
                Compound::new().with("translate", NAME).with("extra", vec![Nbt::from(Compound::new().with("text", " - ")), left.into()]).into()
            } else {
                text(NAME)
            };
            self.bar.rename(w, name);
        }
        let (mut horn, mut failed) = (false, 0);
        while self.cooldown == 0 && (self.waves < self.groups || self.waves == self.groups && self.bonus_wave()) && self.raiders.is_empty() {
            match self.next_at.or_else(|| self.find_place(w, 20)) {
                Some(p) => {
                    self.started = true;
                    self.spawn(w, id, p);
                    if !std::mem::replace(&mut horn, true) {
                        self.blow_horn(w, p);
                    }
                }
                None => failed += 1,
            }
            if failed > 5 {
                self.stop(w, id, "UNSPAWNABLE");
                break;
            }
        }
        if self.started && !self.more_waves() && alive == 0 {
            if self.after < 40 {
                self.after += 1;
            } else {
                self.status = VICTORY;
                self.tells(w, id, "finish", self.heroes.clone());
                let level = self.omen - 1;
                for h in self.heroes.iter().filter_map(|h| w.entities.by_uuid(*h)).collect::<Vec<_>>() {
                    w.with_entity(h, |w, e| {
                        if !e.is_spectator() {
                            e.add_effect_with(w, Effect { kind: effect::HERO_OF_THE_VILLAGE, time: 48000, level, ambient: false, visible: false });
                        }
                        w.feat(e.id, crate::advance::Feat::WonRaid);
                        e.tick_off(vs_data::ids::custom_stat::RAID_WIN);
                    });
                }
            }
        }
    }

    /// Goes to the closest part of the village that is left.
    fn move_center(&mut self, w: &World) {
        let c = self.center;
        let (sx, sy, sz) = (c.x >> 4, c.y >> 4, c.z >> 4);
        let middle = |x: i32, y: i32, z: i32| BlockPos::new(x * 16 + 8, y * 16 + 8, z * 16 + 8);
        let all = crate::feature::cube(BlockPos::new(sx, sy, sz), 2, 2).map(|s| middle(s.x, s.y, s.z));
        if let Some(p) = all.filter(|p| w.is_village(*p)).min_by_key(|p| block_dist2(*p, c)) {
            self.center = p;
        }
    }

    fn update_players(&mut self, w: &mut World, id: i32, all: &[(i32, BlockPos)]) {
        let here = |e: &&Entity| !e.is_dead() && closest(all, e.block()) == Some(id);
        let now = w.entities.players.iter().filter_map(|p| w.entities.get(*p)).filter(here).map(|e| e.id).collect();
        self.bar.show_to(w, now);
    }

    /// Forgets raiders that are gone or do not take part.
    fn update_raiders(&mut self, w: &mut World) {
        let mut out = Vec::new();
        for (wave, id, health) in &self.raiders {
            let Some(e) = w.entities.get(*id) else {
                out.push((*wave, *id, *health));
                continue;
            };
            let p = e.block();
            let bored = e.ticks > 600 && mob::of(e).is_some_and(|m| m.idle > 2400);
            let mut gone = block_dist2(self.center, p) >= 12544;
            if !gone && e.ticks > 600 {
                let far = bored && !w.is_village(p);
                if let Some(b) = w.entities.get_mut(*id).and_then(band_mut) {
                    b.outside += far as i32;
                    gone = b.outside >= 30;
                }
            }
            if gone {
                out.push((*wave, *id, *health));
            }
        }
        for (wave, id, health) in out {
            self.total -= health;
            self.raiders.retain(|r| r.1 != id);
            if self.leader(wave) == Some(id) {
                self.leaders.retain(|l| l.0 != wave);
            }
            if let Some(b) = w.entities.get_mut(id).and_then(band_mut) {
                b.raid = None;
            }
        }
    }

    fn blow_horn(&self, w: &mut World, from: BlockPos) {
        let at = from.center();
        let seed = w.rng.next_long();
        for id in w.entities.players.clone() {
            let Some(p) = w.entities.get(id).map(|e| e.pos) else { continue };
            let far = ((at[0] - p[0]).powi(2) + (at[2] - p[2]).powi(2)).sqrt();
            if far > 64.0 && !self.bar.players.contains(&id) {
                continue;
            }
            let near = [p[0] + 13.0 / far * (at[0] - p[0]), p[1], p[2] + 13.0 / far * (at[2] - p[2])];
            let mut s = Writer::packet(play_out::SOUND);
            s.varint(sound::EVENT_RAID_HORN as i32 + 1).varint(crate::update::Source::Neutral as i32);
            near.iter().for_each(|c| _ = s.i32((c * 8.0) as i32));
            s.f32(64.0).f32(1.0).i64(seed);
            w.shouts.push(Shout { to: To::These(vec![id]), packet: s });
        }
    }

    fn bonus(&self, w: &mut World, kind: u16, wave: i32, last: bool) -> i32 {
        let d = w.env.difficulty;
        let most = match kind {
            entity::VINDICATOR | entity::PILLAGER => match d {
                1 => w.rng.next_int_bounded(2),
                2 => 1,
                _ => 2,
            },
            entity::WITCH if d == 1 || wave <= 2 || wave == 4 => 0,
            entity::WITCH => 1,
            entity::RAVAGER => (d != 1 && last) as i32,
            _ => 0,
        };
        if most > 0 { w.rng.next_int_bounded(most + 1) } else { 0 }
    }

    fn spawn(&mut self, w: &mut World, id: i32, at: BlockPos) {
        let wave = self.waves + 1;
        let last = self.waves == self.groups && self.bonus_wave();
        self.total = 0.0;
        let mut led = false;
        for (kind, counts) in WAVES {
            let n = counts[if last { self.groups } else { wave }.clamp(0, 7) as usize] + self.bonus(w, kind, wave, last);
            for i in 0..n {
                let leads = !led && can_lead(kind);
                led |= leads;
                let mount = self.raider(w, id, kind, wave, at, leads, None);
                if kind == entity::RAVAGER {
                    let rider = if wave == waves_of(2) {
                        entity::PILLAGER
                    } else if wave >= waves_of(3) {
                        if i == 0 { entity::EVOKER } else { entity::VINDICATOR }
                    } else {
                        continue;
                    };
                    self.raider(w, id, rider, wave, at, false, Some(mount));
                }
            }
        }
        self.next_at = None;
        self.waves += 1;
        self.bar.progress(w, 1.0);
        let new = self.raiders.iter().filter_map(|r| Some(w.entities.get(r.1)?.uuid)).collect();
        self.tells(w, id, "wave", new);
    }

    fn raider(&mut self, w: &mut World, id: i32, kind: u16, wave: i32, at: BlockPos, leads: bool, on: Option<i32>) -> i32 {
        let pos = [at.x as f64 + 0.5, at.y as f64 + 1.0, at.z as f64 + 0.5];
        let mut e = mob::make(w, kind, pos, 0.0);
        if let Some(b) = band_mut(&mut e) {
            (b.raid, b.wave, b.leader, b.patrols) = (Some(id), wave, leads, leads);
        }
        mob::settle(&mut e, w, Why::Event);
        self.arm(&mut e, w, wave);
        if let Some(b) = band_mut(&mut e) {
            b.joins = true;
        }
        e.on_ground = true;
        e.m().brain.wants_ride = on;
        let health = e.living.as_ref().map_or(0.0, |l| l.health);
        let n = mob::enter(e, w);
        self.raiders.push((wave, n, health));
        self.total += health;
        if leads {
            self.set_leader(wave, n);
        }
        n
    }

    /// `applyRaidBuffs`.
    fn arm(&self, e: &mut Entity, w: &World, wave: i32) {
        if !matches!(e.kind, entity::PILLAGER | entity::VINDICATOR) {
            return;
        }
        let odds = [0.0, 0.0, 0.1, 0.25, 0.5, 0.75][self.omen.clamp(0, 5) as usize];
        let lucky = e.rng.next_float() <= odds;
        let _ = w;
        let (what, spell) = if e.kind == entity::VINDICATOR {
            (item::IRON_AXE, Some(("sharpness", if wave > waves_of(2) { 2 } else { 1 })))
        } else {
            (item::CROSSBOW, if wave > waves_of(2) { Some(("quick_charge", 2)) } else { (wave > waves_of(1)).then_some(("quick_charge", 1)) })
        };
        let mut s = Stack::new(what, 1);
        if lucky && let Some((name, level)) = spell && let Some(i) = data().entry("enchantment", name) {
            crate::enchant::put(&mut s, vec![(i, level)]);
        }
        if let Some(h) = e.gear_mut(Gear::Hand)
            && (h.is_empty() || lucky)
        {
            *h = s;
        }
    }

    /// `findRandomSpawnPos`: the less time is left, the closer.
    fn find_place(&self, w: &mut World, tries: i32) -> Option<BlockPos> {
        let seconds = self.cooldown / 20;
        let far = 0.22 * seconds as f32 - 0.24;
        let start = w.rng.next_float() * std::f32::consts::TAU;
        for i in 0..tries {
            let a = (start + std::f32::consts::PI * i as f32 / 8.0) as f64;
            let near = far.floor() as i32;
            let x = self.center.x + (mth::cos(a) * 32.0 * far).floor() as i32 + w.rng.next_int_bounded(3) * near;
            let z = self.center.z + (mth::sin(a) * 32.0 * far).floor() as i32 + w.rng.next_int_bounded(3) * near;
            let p = BlockPos::new(x, w.height(Height::WorldSurface, BlockPos::new(x, 0, z)), z);
            if (p.y - self.center.y).abs() > 96 || w.is_village(p) && seconds > 7 || !w.loaded_around(p, 10) || !w.is_active(p) {
                continue;
            }
            let snow = w.get(p.rel(Dir::Down)).is(block::SNOW) && w.get(p).is_air();
            if snow || crate::spawn::place_ok(w, entity::RAVAGER, p) {
                return Some(p);
            }
        }
        None
    }
}

/// The raid somebody at this place is part of.
fn closest(all: &[(i32, BlockPos)], p: BlockPos) -> Option<i32> {
    all.iter().map(|(id, c)| (block_dist2(*c, p), *id)).filter(|d| d.0 < 9216).min_by_key(|d| d.0).map(|d| d.1)
}

#[derive(Debug, Default)]
pub struct Raids {
    list: Vec<(i32, Raid)>,
    /// The last number given to a raid, on any island.
    last: Arc<AtomicI32>,
    bells: Vec<Bell>,
}

impl Raids {
    /// What there is to say about all raids.
    pub fn told(&self) -> Vec<Compound> {
        self.list.iter().map(|(id, r)| r.one(*id)).collect()
    }
}

impl Raid {
    fn one(&self, id: i32) -> Compound {
        let r = self;
        {
            let raiders: Vec<Nbt> = r.raiders.iter().map(|(_, e, _)| Nbt::Int(*e)).collect();
            Compound::new()
                .with("id", id)
                .with("at", vec![Nbt::Int(r.center.x), Nbt::Int(r.center.y), Nbt::Int(r.center.z)])
                .with("started", r.started)
                .with("ticks", r.ticks)
                .with("omen", r.omen)
                .with("waves", r.waves)
                .with("groups", r.groups)
                .with("total", r.total)
                .with("status", r.status as i32)
                .with("heroes", r.heroes.iter().map(|h| crate::claims::uuid(*h)).collect::<Vec<_>>())
                .with("raiders", raiders)
        }
    }
}

impl Raids {

    pub(crate) fn share_ids(&mut self, with: &Raids) {
        self.last = with.last.clone();
    }

    pub(crate) fn centers(&self) -> impl Iterator<Item = BlockPos> {
        self.list.iter().map(|r| r.1.center)
    }

    pub(crate) fn absorb(&mut self, o: Raids) {
        self.list.extend(o.list);
        self.list.sort_by_key(|r| r.0);
        self.bells.extend(o.bells);
    }

    pub(crate) fn split(&mut self, part: impl Fn(BlockPos) -> usize, to: &mut [Box<World>]) {
        for r in std::mem::take(&mut self.list) {
            match part(r.1.center) {
                0 => &mut self.list,
                n => &mut to[n - 1].raids.list,
            }
            .push(r);
        }
        for b in std::mem::take(&mut self.bells) {
            match part(b.at) {
                0 => &mut self.bells,
                n => &mut to[n - 1].raids.bells,
            }
            .push(b);
        }
    }

    /// Takes the bar from players who are no longer on the same island as the raid.
    pub(crate) fn part_viewers(&mut self, block: impl Fn(BlockPos) -> usize, player: impl Fn(i32) -> usize, out: &mut Vec<Shout>) {
        for (_, r) in &mut self.list {
            let here = block(r.center);
            r.bar.part(|p| player(p) == here, out);
        }
    }

    pub fn get(&self, id: i32) -> Option<&Raid> {
        self.list.iter().find(|r| r.0 == id).map(|r| &r.1)
    }

    pub fn get_mut(&mut self, id: i32) -> Option<&mut Raid> {
        self.list.iter_mut().find(|r| r.0 == id).map(|r| &mut r.1)
    }

    pub fn at(&self, p: BlockPos) -> Option<(i32, &Raid)> {
        let near = self.list.iter().filter(|r| r.1.active).map(|r| (block_dist2(r.1.center, p), r)).filter(|d| d.0 < 9216);
        near.min_by_key(|d| d.0).map(|(_, r)| (r.0, &r.1))
    }

    pub fn save(&self) -> Compound {
        let list: Vec<Nbt> = self.list.iter().map(|(id, r)| Compound::new().with("id", *id).with("raid", r.save()).into()).collect();
        Compound::new().with("next", self.last.load(Ordering::Relaxed)).with("raids", list)
    }

    pub fn load(&mut self, c: &Compound) {
        self.last.store(c.int("next").unwrap_or(0) as i32, Ordering::Relaxed);
        for c in c.list("raids").iter().filter_map(Nbt::as_compound) {
            let mut r = Raid::default();
            c.get("raid").into_iter().for_each(|n| r.load(n));
            let id = c.int("id").unwrap_or(0) as i32;
            r.bar.id = 0x7261_6964_0000_4000_8000_0000_0000_0000 | id as u128;
            self.list.push((id, r));
        }
    }
}

/// A bell that swings, and may find raiders by its sound.
#[derive(Debug)]
struct Bell {
    at: BlockPos,
    rung: i64,
    near: Vec<i32>,
    ticks: i32,
    swings: bool,
    hums: bool,
    hummed: i32,
}

/// A bell was struck: whoever lives here hears it.
pub fn bell(w: &mut World, at: BlockPos) {
    let now = w.env.game_time;
    let old = w.raids.bells.iter().position(|b| b.at == at);
    let fresh = old.is_none_or(|i| now > w.raids.bells[i].rung + 60);
    let c = at.corner();
    let area = [c[0] - 48.0, c[1] - 48.0, c[2] - 48.0, c[0] + 49.0, c[1] + 49.0, c[2] + 49.0];
    let mut b = match old {
        Some(i) => w.raids.bells.swap_remove(i),
        None => Bell { at, rung: now, near: Vec::new(), ticks: 0, swings: true, hums: false, hummed: 0 },
    };
    if fresh {
        b.rung = now;
        b.near = w.entities.find(&area, |e| e.info().is_living());
    }
    (b.ticks, b.hummed, b.swings) = (0, 0, true);
    for i in &b.near {
        if let Some(e) = w.entities.get_mut(*i).filter(|e| e.kind == entity::VILLAGER && !e.is_dead() && near(at, e.pos, 32.0))
            && let Some(l) = mob::of_mut(e).and_then(|m| m.life.as_mut())
        {
            l.alarm = Some(now);
        }
    }
    w.raids.bells.push(b);
}

impl World {
    fn tick_bells(&mut self) {
        let mut all = std::mem::take(&mut self.raids.bells);
        let now = self.env.game_time;
        for b in &mut all {
            if b.swings {
                b.ticks += 1;
                if b.ticks >= 50 {
                    (b.swings, b.ticks) = (false, 0);
                }
            }
            let raiders = |w: &World, far: f64| -> Vec<i32> {
                b.near.iter().copied().filter(|i| w.entities.get(*i).is_some_and(|e| is_raider(e.kind) && !e.is_dead() && near(b.at, e.pos, far))).collect()
            };
            if b.ticks >= 5 && b.hummed == 0 && !b.hums && !raiders(self, 32.0).is_empty() {
                b.hums = true;
                self.sound(None, b.at, sound::BLOCK_BELL_RESONATE, 1.0, 1.0);
            }
            if b.hums {
                if b.hummed < 40 {
                    b.hummed += 1;
                } else {
                    let mut all = raiders(self, 48.0);
                    if rare::on(Rare::Resonate) {
                        let list = all.iter().filter_map(|i| self.entities.get(*i)).map(|e| format!("{:032x} {}", e.uuid, crate::plugins::being(e).kind)).collect();
                        let ev = Event { list, ..rare::at(self, b.at) };
                        let left = self.rare(None, Rare::Resonate, ev).map_or(Vec::new(), |ev| ev.list);
                        all.retain(|i| self.entities.get(*i).is_some_and(|e| left.contains(&format!("{:032x}", e.uuid))));
                    }
                    for i in all {
                        self.with_entity(i, |w, e| e.add_effect(w, effect::GLOWING, 60, 0));
                    }
                    b.hums = false;
                }
            }
        }
        all.retain(|b| b.swings || b.hums || now <= b.rung + 60);
        all.append(&mut self.raids.bells);
        self.raids.bells = all;
    }

    /// Whether a taken bed, bell or work block is within so many sections.
    pub fn near_village(&self, p: BlockPos, sections: i32) -> bool {
        const VILLAGE: u32 = JOBS | 1 << HOME | 1 << BELL;
        let (cx, cy, cz) = (p.x >> 4, p.y >> 4, p.z >> 4);
        (cx - sections..=cx + sections).any(|x| {
            (cz - sections..=cz + sections).any(|z| {
                self.chunks.get(&ChunkPos { x, z }).is_some_and(|c| {
                    c.points.iter().any(|q| q.taken > 0 && VILLAGE >> q.kind & 1 != 0 && ((q.at.y >> 4) - cy).abs() <= sections)
                })
            })
        })
    }

    pub fn is_village(&self, p: BlockPos) -> bool {
        self.near_village(p, 1)
    }

    pub fn is_active(&self, p: BlockPos) -> bool {
        self.chunk(p).is_some_and(|c| c.active)
    }

    pub fn loaded_around(&self, p: BlockPos, by: i32) -> bool {
        [(0, 0), (-by, -by), (-by, by), (by, -by), (by, by), (0, by), (0, -by), (by, 0), (-by, 0)].iter().all(|(x, z)| self.loaded(p.add(*x, 0, *z)))
    }

    pub(crate) fn tick_raids(&mut self) {
        if !self.raids.bells.is_empty() {
            self.tick_bells();
        }
        if self.raids.list.is_empty() {
            return;
        }
        let mut all = std::mem::take(&mut self.raids);
        let places: Vec<(i32, BlockPos)> = all.list.iter().filter(|r| r.1.active).map(|r| (r.0, r.1.center)).collect();
        for (id, r) in &mut all.list {
            if !self.env.rules.raids {
                r.stop(self, *id, "PEACE");
            }
            r.tick(self, *id, &places);
        }
        all.list.retain(|r| r.1.status != STOPPED);
        self.raids = all;
    }

    /// `createOrExtendRaid`.
    pub fn start_raid(&mut self, by: i32, level: i32, at: BlockPos) {
        if !self.env.rules.raids || self.raid_proof(at) {
            return;
        }
        let near: Vec<BlockPos> = self.points(at, 64, JOBS | 1 << HOME | 1 << BELL).into_iter().filter(|p| p.1.taken > 0).map(|p| p.1.at).collect();
        let n = near.len() as f64;
        let mean = |f: fn(&BlockPos) -> i32| near.iter().map(|p| f(p) as f64).sum::<f64>() * (1.0 / n);
        let center = if near.is_empty() { at } else { block_at([mean(|p| p.x), mean(|p| p.y), mean(|p| p.z)]) };
        let id = match self.raids.at(center).map(|r| r.0) {
            Some(id) => id,
            None => {
                let id = self.raids.last.fetch_add(1, Ordering::Relaxed) + 1;
                let mut r = Raid { center, groups: waves_of(self.env.difficulty), ..Raid::default() };
                r.bar.id = 0x7261_6964_0000_4000_8000_0000_0000_0000 | id as u128;
                if !self.rare_ok(None, Rare::Raid, |w, _| {
                    let c = crate::paper::raid(w, r.one(id));
                    Event { screen: "trigger".into(), by: rare::who(w, Some(by)), data: crate::paper::pack(c), ..rare::at(w, center) }
                }) {
                    return;
                }
                self.raids.list.push((id, r));
                id
            }
        };
        if let Some(r) = self.raids.get_mut(id)
            && (!r.started || r.omen < 5)
        {
            r.omen = (r.omen + level + 1).clamp(0, 5);
            if r.waves == 0 {
                self.count(by, crate::stats::Stat::general(vs_data::ids::custom_stat::RAID_TRIGGER), 1);
            }
        }
    }
}

/// A raider that is not part of a raid yet becomes one.
pub fn join(w: &mut World, id: i32, e: &mut Entity) {
    let health = e.living.as_ref().map_or(0.0, |l| l.health);
    let Some(r) = w.raids.get_mut(id) else { return };
    let wave = r.waves;
    r.raiders.push((wave, e.id, health));
    r.total += health;
    if let Some(b) = band_mut(e) {
        (b.raid, b.wave, b.joins, b.outside) = (Some(id), wave, true, 0);
    }
}

/// `Raids.canJoinRaid`, for one without a raid.
pub fn may_join(e: &Entity) -> bool {
    !e.is_dead() && mob::of(e).is_some_and(|m: &Mob| m.idle <= 2400) && band(e).is_some_and(|b| b.joins)
}

/// A raider that came back with its chunk.
pub fn returned(w: &mut World, id: i32) {
    let Some((b, health)) = w.entities.get(id).and_then(|e| Some((band(e)?.clone(), e.living.as_ref()?.health))) else { return };
    let Some(raid) = b.raid else { return };
    match w.raids.get_mut(raid) {
        Some(r) => {
            r.raiders.push((b.wave, id, health));
            if b.leader {
                r.set_leader(b.wave, id);
            }
        }
        None => {
            if let Some(b) = w.entities.get_mut(id).and_then(band_mut) {
                b.raid = None;
            }
        }
    }
}

/// The first part of `aiStep`.
pub fn tick_raider(e: &mut Entity, w: &mut World) {
    e.m().idle += 2;
    let Some(b) = band(e).filter(|b| b.joins) else { return };
    if b.raid.is_none() {
        if w.env.game_time % 20 == 0
            && may_join(e)
            && let Some(id) = w.raids.at(e.block()).map(|r| r.0)
        {
            join(w, id, e);
        }
    } else if e.m().target.and_then(|t| w.entities.get(t)).is_some_and(|t| matches!(t.kind, entity::PLAYER | entity::IRON_GOLEM)) {
        e.m().idle = 0;
    }
}

pub fn died(e: &mut Entity, w: &mut World, by: &Harm) {
    let Some(b) = band(e).cloned() else { return };
    let Some(r) = b.raid.and_then(|r| w.raids.get_mut(r)) else { return };
    if b.leader {
        r.leaders.retain(|l| l.0 != b.wave);
    }
    r.raiders.retain(|r| r.1 != e.id);
    let empty = r.raiders.is_empty();
    let killer = by.foe(w).filter(|k| k.player).map(|k| k.uuid);
    if let Some(r) = b.raid.and_then(|r| w.raids.get_mut(r))
        && let Some(k) = killer
        && !r.heroes.contains(&k)
    {
        r.heroes.push(k);
    }
    if empty {
        // The bar is empty as soon as nobody is left.
        let id = b.raid.unwrap_or(0);
        if let Some(i) = w.raids.list.iter().position(|r| r.0 == id) {
            let (id, mut r) = w.raids.list.remove(i);
            r.bar.progress(w, 0.0);
            w.raids.list.insert(i, (id, r));
        }
    }
    if let Some(b) = band_mut(e) {
        b.raid = None;
    }
}

/// Bad omens over players.
pub fn omen(e: &mut Entity, w: &mut World, x: &Effect) {
    if e.player().is_none() || e.is_spectator() {
        return;
    }
    let p = e.block();
    if x.kind == effect::BAD_OMEN {
        if w.env.difficulty > 0 && w.is_village(p) && w.raids.at(p).is_none_or(|r| r.1.can_grow()) {
            e.add_effect(w, effect::RAID_OMEN, 600, x.level);
            e.p().omen_at = Some(p);
            e.remove_effect(effect::BAD_OMEN);
        }
    } else if x.time == 1
        && let Some(at) = e.p().omen_at.take()
    {
        w.start_raid(e.id, x.level, at);
        e.remove_effect(effect::RAID_OMEN);
    }
}

/// Ravagers shake off or are stunned by a shield.
pub fn blocked(e: &mut Entity, w: &mut World, by: &mut Entity) {
    if band(e).is_none_or(|b| b.roar != 0) {
        return;
    }
    if e.rng.next_double() < 0.5 {
        if let Some(b) = band_mut(e) {
            b.stun = 40;
        }
        e.sound(w, sound::ENTITY_RAVAGER_STUNNED, 1.0, 1.0);
        e.event(w, 39);
        by.push(push_from(e.pos, by.pos));
    } else {
        throw_back(e.pos, by);
    }
    by.sync_vel = true;
}

fn push_from(a: V3, b: V3) -> V3 {
    let (x, z) = (b[0] - a[0], b[2] - a[2]);
    let most = x.abs().max(z.abs());
    if most < 0.01 {
        return [0.0; 3];
    }
    let by = most.sqrt();
    let f = 0.05 * (1.0 / by).min(1.0) / by;
    [x * f, 0.0, z * f]
}

fn throw_back(from: V3, e: &mut Entity) {
    let (x, z) = (e.pos[0] - from[0], e.pos[2] - from[2]);
    let d = (x * x + z * z).max(0.001);
    e.push([x / d * 4.0, 0.2, z / d * 4.0]);
}

/// Whether a ravager stands still.
pub fn frozen(e: &Entity) -> bool {
    e.kind == entity::RAVAGER && band(e).is_some_and(|b| b.hit > 0 || b.stun > 0 || b.roar > 0)
}

pub fn tick_ravager(e: &mut Entity, w: &mut World) {
    use vs_data::ids::{attribute as attr, damage};
    let still = frozen(e);
    let hunts = e.m().target.is_some();
    if let Some(l) = &mut e.living {
        let now = l.base(attr::MOVEMENT_SPEED);
        let new = if still { 0.0 } else { now + 0.1 * (if hunts { 0.35 } else { 0.3 } - now) };
        if (new - now).abs() > 1e-9 {
            l.set_base(&[(attr::MOVEMENT_SPEED, new)]);
        }
    }
    if e.hit_wall && w.griefing(e.block()) {
        let b = crate::geo::grow(e.aabb(), 0.2).map(|v| v.floor() as i32);
        let mut broke = false;
        for y in b[1]..=b[4] {
            for z in b[2]..=b[5] {
                for x in b[0]..=b[3] {
                    let p = BlockPos::new(x, y, z);
                    if w.get(p).block_info().leaves {
                        broke |= w.destroy(p, true);
                    }
                }
            }
        }
        if !broke && e.on_ground {
            e.jump(w);
        }
    }
    let Some(b) = band_mut(e) else { return };
    b.hit = (b.hit - 1).max(0);
    let roars = b.roar == 11;
    b.roar = (b.roar - 1).max(0);
    let wakes = b.stun == 1;
    b.stun = (b.stun - 1).max(0);
    if wakes {
        b.roar = 20;
        e.sound(w, sound::ENTITY_RAVAGER_ROAR, 1.0, 1.0);
    }
    if roars {
        w.notice_at(vs_data::ids::game_event::ENTITY_ACTION, e.pos, e, None);
        let area = crate::geo::grow(e.aabb(), 4.0);
        let grief = w.env.rules.mob_griefing;
        let near = w.entities.find(&area, |o| o.living.is_some() && o.kind != entity::RAVAGER && !o.is_dead() && (grief || o.kind != entity::ARMOR_STAND));
        let by = Harm::from(damage::MOB_ATTACK, e);
        let from = e.pos;
        for id in near {
            w.with_entity(id, |w, o| {
                if !is_illager(o.kind) {
                    w.lending(e, |w| o.hurt(w, by, 6.0));
                }
                if o.player().is_none() {
                    throw_back(from, o);
                }
            });
        }
        e.event(w, 69);
    }
}

/// Raiders pick up a banner that lost its bearer.
pub fn take_banner(e: &mut Entity, w: &mut World, id: i32) {
    let Some(b) = band(e) else { return };
    let (raid, wave) = (b.raid, b.wave);
    let Some(r) = raid.and_then(|r| w.raids.get_mut(r)) else { return };
    if !r.active || r.leader(wave).is_some() {
        return;
    }
    r.set_leader(wave, e.id);
    let old = e.gear_mut(Gear::Head).map(Stack::take).unwrap_or_default();
    let odds = e.m().drops[Gear::Head as usize];
    if !old.is_empty() && (e.rng.next_float() - 0.1).max(0.0) < odds {
        w.spawn_item(e.pos, old);
    }
    crown(e);
    let took = crate::player::take_packet(id, e.id, 1);
    e.tell_all(w, took);
    w.remove_entity(id);
    if let Some(b) = band_mut(e) {
        (b.leader, b.patrols) = (true, true);
    }
}

pub fn near(a: BlockPos, p: V3, far: f64) -> bool {
    dist2(a.center(), p) < far * far
}
