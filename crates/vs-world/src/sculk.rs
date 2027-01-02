//! Vibrations: sculk sensors, shriekers, catalysts and wardens notice what happens around them.
//!
//! `World::tell` is called for every step and every changed block, so it costs next to nothing
//! while nobody listens: listeners are kept by section and most worlds have none nearby.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use crate::block_entity::Data;
use crate::blocks::signal;
use crate::entity::living::Effect;
use crate::entity::{Body, Entity, mob};
use crate::feature::sculk::Spreader;
use crate::geo::{V3, add, dist2};
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::update::{Source, flag};
use crate::world::World;
use rustc_hash::FxHashMap;
use vs_data::ids::{BlockTag as T, ItemTag, Kind, Prop, block, effect, entity, game_event as ev, particle, sound, val};
use vs_data::State;
use vs_math::random::RandomSource;

/// How each event sounds to a sensor, in the order of the ids. 0 for events it cannot hear.
const PITCH: [u8; 61] = {
    let mut t = [0; 61];
    let known = [
        (ev::STEP, 1), (ev::SWIM, 1), (ev::FLAP, 1), (ev::PROJECTILE_LAND, 2), (ev::HIT_GROUND, 2), (ev::SPLASH, 2), (ev::BOUNCE, 2),
        (ev::ITEM_INTERACT_FINISH, 3), (ev::PROJECTILE_SHOOT, 3), (ev::INSTRUMENT_PLAY, 3), (ev::ENTITY_ACTION, 4),
        (ev::ELYTRA_GLIDE, 4), (ev::UNEQUIP, 4), (ev::ENTITY_DISMOUNT, 5), (ev::EQUIP, 5), (ev::ENTITY_INTERACT, 6), (ev::SHEAR, 6),
        (ev::ENTITY_MOUNT, 6), (ev::ENTITY_DAMAGE, 7), (ev::DRINK, 8), (ev::EAT, 8), (ev::CONTAINER_CLOSE, 9), (ev::BLOCK_CLOSE, 9),
        (ev::BLOCK_DEACTIVATE, 9), (ev::BLOCK_DETACH, 9), (ev::CONTAINER_OPEN, 10), (ev::BLOCK_OPEN, 10), (ev::BLOCK_ACTIVATE, 10),
        (ev::BLOCK_ATTACH, 10), (ev::PRIME_FUSE, 10), (ev::NOTE_BLOCK_PLAY, 10), (ev::BLOCK_CHANGE, 11), (ev::BLOCK_DESTROY, 12),
        (ev::FLUID_PICKUP, 12), (ev::BLOCK_PLACE, 13), (ev::FLUID_PLACE, 13), (ev::ENTITY_PLACE, 14), (ev::LIGHTNING_STRIKE, 14),
        (ev::TELEPORT, 14), (ev::ENTITY_DIE, 15), (ev::EXPLODE, 15),
    ];
    let mut i = 0;
    while i < known.len() {
        t[known[i].0 as usize] = known[i].1;
        i += 1;
    }
    let mut i = 0;
    while i < 15 {
        t[ev::RESONATE_1 as usize + i] = i as u8 + 1;
        i += 1;
    }
    t
};

/// Notes that amethyst plays, by the pitch of what it repeats.
const TONES: [i32; 16] = [0, 0, 2, 4, 6, 7, 9, 10, 12, 14, 15, 18, 19, 21, 22, 24];

/// Who or what made a noise.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cause {
    pub by: Option<i32>,
    /// Who shot the projectile that made the noise.
    pub shooter: Option<i32>,
    /// The player behind it: on foot, riding, shooting or throwing.
    player: Option<i32>,
    careful: bool,
    unheard: bool,
    /// Whether a warden would leave the source alone.
    spared: bool,
    state: Option<State>,
}

impl Cause {
    pub fn of(e: &Entity, w: &World) -> Self {
        let is_player = |i: &i32| w.entities.get(*i).is_some_and(|p| p.player().is_some());
        let by_uuid = |u: Option<u128>| u.and_then(|u| w.entities.by_uuid(u)).filter(is_player);
        let shooter = match &e.body {
            Body::Shot(s) => s.owner,
            _ => None,
        };
        let player = if e.player().is_some() {
            Some(e.id)
        } else {
            e.riders.first().copied().filter(is_player).or_else(|| shooter.filter(is_player)).or_else(|| match &e.body {
                Body::Item(i) => by_uuid(i.thrower),
                _ => None,
            })
        };
        let soft = e.kind == entity::WARDEN || matches!(&e.body, Body::Item(i) if i.stack.tag(ItemTag::DampensVibrations));
        Self {
            by: Some(e.id),
            shooter,
            player,
            careful: e.flags.sneaking,
            unheard: e.is_spectator() || soft,
            spared: e.living.is_some() && !crate::entity::ai::warden::minds(e),
            state: None,
        }
    }

    /// A projectile, whose owner is known apart from it.
    pub fn shot(e: &Entity, owner: Option<i32>, w: &World) -> Self {
        let player = owner.filter(|i| w.entities.get(*i).is_some_and(|p| p.player().is_some()));
        Self { by: Some(e.id), shooter: owner, player, ..Self::default() }
    }

    pub fn on(mut self, s: State) -> Self {
        self.state = Some(s);
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Noise {
    pub event: u8,
    far: f32,
    pub at: V3,
    pub cause: Cause,
}

/// What one listener has heard and is about to hear.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ear {
    heard: Option<(Noise, i64)>,
    coming: Option<(Noise, i32)>,
}

impl Ear {
    pub fn busy(&self) -> bool {
        self.coming.is_some()
    }

    /// Of all noises of a tick the nearest counts, then the highest.
    fn hear(&mut self, n: Noise, now: i64) {
        let better = match &self.heard {
            None => true,
            Some((_, t)) if *t != now => false,
            Some((o, _)) if n.far != o.far => n.far < o.far,
            Some((o, _)) => PITCH[n.event as usize] > PITCH[o.event as usize],
        };
        if better {
            self.heard = Some((n, now));
        }
    }

    /// Lets the noise travel. Returns it once it arrives, and whether it set out just now.
    fn tick(&mut self, now: i64) -> (Option<Noise>, Option<(V3, i32)>) {
        let mut left = None;
        if self.coming.is_none()
            && let Some((n, t)) = self.heard
            && t < now
        {
            let time = n.far.floor() as i32;
            self.coming = Some((n, time));
            self.heard = None;
            left = Some((n.at, time));
        }
        let Some((n, time)) = &mut self.coming else { return (None, left) };
        *time = (*time - 1).max(0);
        (if *time == 0 { Some(*n) } else { None }, left)
    }
}

/// A sculk sensor or shrieker.
#[derive(Clone, Debug, Default)]
pub struct Listener {
    ear: Ear,
    known: bool,
    pitch: i32,
    warning: i32,
}

crate::saved!(Listener { pitch, warning });

/// Where the listeners are.
#[derive(Default)]
pub struct Ears {
    blocks: FxHashMap<(i32, i32, i32), Vec<BlockPos>>,
    pub mobs: Vec<i32>,
}

fn section(p: BlockPos) -> (i32, i32, i32) {
    (p.x >> 4, p.y >> 4, p.z >> 4)
}

fn block_dist2(a: BlockPos, b: BlockPos) -> i32 {
    let (x, y, z) = (a.x - b.x, a.y - b.y, a.z - b.z);
    x * x + y * y + z * z
}

fn span(a: BlockPos, b: BlockPos) -> f32 {
    (block_dist2(a, b) as f64).sqrt() as f32
}

impl Ears {
    #[inline]
    pub fn quiet(&self) -> bool {
        self.blocks.is_empty() && self.mobs.is_empty() && !rare::on(Rare::Noise)
    }

    pub(crate) fn absorb(&mut self, o: Ears) {
        self.blocks.extend(o.blocks);
        self.mobs.extend(o.mobs);
    }

    pub(crate) fn split(&mut self, block: impl Fn(BlockPos) -> usize, mob: impl Fn(i32) -> usize, to: &mut [Box<World>]) {
        for (s, l) in std::mem::take(&mut self.blocks) {
            match block(l[0]) {
                0 => &mut self.blocks,
                n => &mut to[n - 1].ears.blocks,
            }
            .insert(s, l);
        }
        for id in std::mem::take(&mut self.mobs) {
            match mob(id) {
                0 => &mut self.mobs,
                n => &mut to[n - 1].ears.mobs,
            }
            .push(id);
        }
    }

    pub fn add(&mut self, p: BlockPos) {
        let l = self.blocks.entry(section(p)).or_default();
        if !l.contains(&p) {
            l.push(p);
        }
    }

    fn remove(&mut self, p: BlockPos) {
        if let Some(l) = self.blocks.get_mut(&section(p)) {
            l.retain(|q| *q != p);
            if l.is_empty() {
                self.blocks.remove(&section(p));
            }
        }
    }

    fn near(&self, p: BlockPos, r: i32) -> Vec<BlockPos> {
        let (a, b) = (section(p.add(-r, -r, -r)), section(p.add(r, r, r)));
        let mut out = Vec::new();
        for x in a.0..=b.0 {
            for z in a.2..=b.2 {
                for y in a.1..=b.1 {
                    if let Some(l) = self.blocks.get(&(x, y, z)) {
                        out.extend(l.iter().copied().filter(|q| block_dist2(*q, p) <= r * r));
                    }
                }
            }
        }
        out
    }
}

fn listener(w: &mut World, p: BlockPos) -> Option<&mut Listener> {
    match &mut w.block_entity(p)?.data {
        Data::Listener(l) => Some(l),
        _ => None,
    }
}

fn is_sensor(s: State) -> bool {
    matches!(s.kind(), Kind::SculkSensorBlock | Kind::CalibratedSculkSensorBlock)
}

fn reach(s: State) -> i32 {
    if s.kind() == Kind::CalibratedSculkSensorBlock { 16 } else { 8 }
}

impl World {
    /// Something happened to a block, without anybody behind it.
    #[inline]
    pub fn notice(&mut self, event: u8, p: BlockPos) {
        if !self.ears.quiet() {
            self.tell(event, p.center(), self.actor.unwrap_or_default());
        }
    }

    /// Somebody did something to a block.
    #[inline]
    pub fn notice_by(&mut self, event: u8, p: BlockPos, e: &Entity) {
        self.notice_at(event, p.center(), e, None);
    }

    /// Something happened at a place, through the player who acts right now if there is one.
    pub fn notice_here(&mut self, event: u8, at: V3) {
        if !self.ears.quiet() {
            self.tell(event, at, self.actor.unwrap_or_default());
        }
    }

    /// Something happened to a block by itself, even while a player acts.
    pub fn notice_alone(&mut self, event: u8, p: BlockPos) {
        if !self.ears.quiet() {
            self.tell(event, p.center(), Cause::default());
        }
    }

    /// Something happened at a place through an entity, which may be the acting player.
    pub fn notice_from(&mut self, event: u8, at: V3, by: Option<i32>) {
        if !self.ears.quiet() {
            let c = by.and_then(|i| self.entities.get(i).map(|e| Cause::of(e, self)).or(self.actor));
            self.tell(event, at, c.unwrap_or_default());
        }
    }

    /// An entity makes a noise. `s` is a block that takes part and may swallow it.
    #[inline]
    pub fn notice_at(&mut self, event: u8, at: V3, e: &Entity, s: Option<State>) {
        if !self.ears.quiet() {
            let c = Cause::of(e, self);
            self.tell(event, at, Cause { state: s, ..c });
        }
    }

    /// `GameEventDispatcher.post`.
    pub fn tell(&mut self, event: u8, at: V3, c: Cause) {
        if self.ears.quiet() {
            return;
        }
        if rare::on(Rare::Noise) {
            let ev = Event { screen: vs_data::data().entries("game_event")[event as usize].clone(), to: Some(rare::spot(self, at)), by: rare::who(self, c.by), number: 16.0, ..rare::some() };
            if self.rare(None, Rare::Noise, ev).is_none() {
                return;
            }
        }
        let quiet = matches!(event, ev::HIT_GROUND | ev::PROJECTILE_SHOOT | ev::STEP | ev::SWIM | ev::ITEM_INTERACT_START | ev::ITEM_INTERACT_FINISH);
        if let (true, Some(by)) = (c.careful && quiet && !c.unheard && self.env.achievements, c.by) {
            self.sneaked_past(at, event, by);
        }
        if c.unheard || c.careful && quiet || c.state.is_some_and(|s| s.tag(T::DampensVibrations)) {
            return;
        }
        let pitch = PITCH[event as usize];
        let from = block_at(at);
        let now = self.env.game_time;
        if pitch > 0 || event == ev::SCULK_SENSOR_TENDRILS_CLICKING {
            for p in self.ears.near(from, 16) {
                let s = self.get(p);
                let to = p.center();
                if !matches!(self.block_data(p), Some(Data::Listener(_) | Data::Spreader(_))) {
                    self.ears.remove(p);
                    continue;
                }
                let r = reach(s);
                if block_dist2(p, from) > r * r || !self.hears(s, p, from, event, &c) || self.muffled(at, to) {
                    continue;
                }
                let n = Noise { event, far: dist2(at, to).sqrt() as f32, at, cause: c };
                if !self.rare_ok(None, Rare::Notice, |w, _| Event { screen: vs_data::data().entries("game_event")[event as usize].clone(), by: rare::who(w, c.by), ..rare::at(w, p) }) {
                    continue;
                }
                if let Some(l) = listener(self, p).filter(|l| !l.ear.busy()) {
                    l.ear.hear(n, now);
                }
            }
        }
        // Wardens hear everything but wings, and also shriekers.
        if pitch == 0 && !matches!(event, ev::SCULK_SENSOR_TENDRILS_CLICKING | ev::SHRIEK) || event == ev::FLAP || c.spared {
            return;
        }
        for id in self.ears.mobs.clone() {
            let Some(e) = self.entities.get(id) else {
                // Out of the arena only while it acts itself, and then it does not listen.
                continue;
            };
            let to = add(e.pos, [0.0, e.eye as f64, 0.0]);
            if block_dist2(block_at(to), from) > 256 || !self.env.border().has(from) || Some(id) == c.by || !crate::entity::ai::warden::listens(e, now) || self.muffled(at, to) {
                continue;
            }
            let n = Noise { event, far: dist2(at, to).sqrt() as f32, at, cause: c };
            if let Some(e) = self.entities.get_mut(id) {
                e.m().warden.get_or_insert_default().ear.hear(n, now);
            }
        }
    }

    /// Somebody was quiet enough for a sensor or a warden that would have heard them.
    fn sneaked_past(&mut self, at: V3, event: u8, by: i32) {
        let from = block_at(at);
        let sensor = self.ears.near(from, 16).into_iter().any(|p| {
            let (s, r) = (self.get(p), reach(self.get(p)));
            is_sensor(s) && PITCH[event as usize] > 0 && block_dist2(p, from) <= r * r
        });
        let warden = || self.ears.mobs.iter().filter_map(|m| self.entities.get(*m)).any(|e| block_dist2(e.block(), from) <= 256);
        if sensor || warden() {
            self.feat(by, crate::advance::Feat::Unheard);
        }
    }

    fn hears(&self, s: State, p: BlockPos, from: BlockPos, event: u8, c: &Cause) -> bool {
        if is_sensor(s) {
            let own = from == p && matches!(event, ev::BLOCK_DESTROY | ev::BLOCK_PLACE);
            return !own && self.tuned(s, p, event) && s.val(Prop::SculkSensorPhase) == val::INACTIVE;
        }
        s.kind() == Kind::SculkShriekerBlock && event == ev::SCULK_SENSOR_TENDRILS_CLICKING && !s.on(Prop::Shrieking) && c.player.is_some()
    }

    /// Calibrated sensors with a signal at their back hear one pitch only.
    fn tuned(&self, s: State, p: BlockPos, event: u8) -> bool {
        let pitch = PITCH[event as usize] as i32;
        if s.kind() != Kind::CalibratedSculkSensorBlock {
            return pitch != 0;
        }
        let back = Dir::from_id(s.val(Prop::Facing)).opposite();
        let only = signal::power(self, p.rel(back), back);
        pitch != 0 && (only == 0 || only == pitch)
    }

    /// Whether wool lies in between, seen from all six sides of the middle.
    fn muffled(&self, a: V3, b: V3) -> bool {
        let middle = |v: V3| v.map(|c| c.floor() + 0.5);
        let (a, b) = (middle(a), middle(b));
        Dir::ALL.iter().all(|d| {
            let mut from = a;
            from[d.axis() as usize] += if d.positive() { 1.0e-5f32 as f64 } else { -(1.0e-5f32 as f64) };
            self.walk_line(from, b, |p| self.get(p).tag(T::OccludesVibrationSignals).then_some(())).is_some()
        })
    }

    fn all_loaded(&self, p: BlockPos) -> bool {
        [-16, 0, 16].iter().all(|x| [-16, 0, 16].iter().all(|z| self.loaded(p.add(*x, 0, *z))))
    }

    /// Shows a noise on its way to a block or a mob.
    fn show_noise(&mut self, at: V3, to: Result<BlockPos, (i32, f32)>, time: i32) {
        let kind = match to {
            Ok(_) => 0,
            Err(_) => 1,
        };
        let write = |w: &mut vs_net::Writer| {
            w.varint(kind);
            match to {
                Ok(p) => _ = w.i64(p.pack()),
                Err((id, eye)) => _ = w.varint(id).f32(eye),
            }
            w.varint(time);
        };
        self.particles_with(particle::VIBRATION, write, at, 1, [0.0; 3], 0.0);
    }
}

pub fn tick(w: &mut World, p: BlockPos) {
    let now = w.env.game_time;
    let Some(l) = listener(w, p) else { return };
    let new = !std::mem::replace(&mut l.known, true);
    let (got, left) = l.ear.tick(now);
    if new {
        w.ears.add(p);
    }
    if let Some((at, time)) = left {
        w.show_noise(at, Ok(p), time);
    }
    let Some(n) = got else { return };
    if !w.all_loaded(p) {
        return;
    }
    let s = w.get(p);
    if is_sensor(s) {
        if s.val(Prop::SculkSensorPhase) == val::INACTIVE {
            let far = span(block_at(n.at), p);
            let pitch = PITCH[n.event as usize] as i32;
            let power = (15 - (15.0 / reach(s) as f64 * far as f64).floor() as i32).max(1);
            if let Some(l) = listener(w, p) {
                l.pitch = pitch;
            }
            click(w, s, p, power, pitch, n.cause);
        }
    } else {
        let who = match n.cause.shooter {
            Some(o) => Some(o).filter(|o| w.entities.get(*o).is_some_and(|o| o.player().is_some())),
            None => n.cause.player,
        };
        shriek(w, p, who);
    }
    if let Some(l) = listener(w, p) {
        l.ear.coming = None;
    }
}

/// What travels to a warden.
pub fn arrives(e: &mut Entity, w: &mut World) -> Option<Noise> {
    let now = w.env.game_time;
    let (got, left) = e.m().warden.get_or_insert_default().ear.tick(now);
    if let Some((at, time)) = left {
        w.show_noise(at, Err((e.id, e.eye)), time);
    }
    if got.is_some() {
        e.m().warden.get_or_insert_default().ear.coming = None;
    }
    got
}

// ---- sensors ----

fn around(w: &mut World, s: State, p: BlockPos) {
    w.update_around(p, s.block());
    w.update_around(p.rel(Dir::Down), s.block());
}

fn click(w: &mut World, s: State, p: BlockPos, power: i32, pitch: i32, c: Cause) {
    let on = s.with(Prop::SculkSensorPhase, val::ACTIVE).with(Prop::Power, power as u8 as _);
    w.set_all(p, on);
    w.schedule(p, s.block(), if s.kind() == Kind::CalibratedSculkSensorBlock { 10 } else { 30 });
    around(w, s, p);
    let c = Cause { state: None, ..c };
    for d in Dir::ALL {
        let q = p.rel(d);
        let t = w.get(q);
        if t.tag(T::VibrationResonators) && pitch > 0 {
            w.tell(ev::RESONATE_1 + pitch as u8 - 1, q.center(), c.on(t));
            let tone = 2f64.powf((TONES[pitch as usize] - 12) as f64 / 12.0) as f32;
            w.sound(None, q, sound::BLOCK_AMETHYST_BLOCK_RESONATE, 1.0, tone);
        }
    }
    w.tell(ev::SCULK_SENSOR_TENDRILS_CLICKING, p.center(), c);
    if !s.on(Prop::Waterlogged) {
        let tone = w.rng.next_float() * 0.2 + 0.8;
        w.sound(None, p, sound::BLOCK_SCULK_SENSOR_CLICKING, 1.0, tone);
    }
}

pub fn sensor_tick(w: &mut World, s: State, p: BlockPos) {
    match s.val(Prop::SculkSensorPhase) {
        val::ACTIVE => {
            w.set_all(p, s.with(Prop::SculkSensorPhase, val::COOLDOWN).with(Prop::Power, 0));
            w.schedule(p, s.block(), 10);
            around(w, s, p);
        }
        val::COOLDOWN => {
            w.set_all(p, s.with(Prop::SculkSensorPhase, val::INACTIVE));
            if !s.on(Prop::Waterlogged) {
                let tone = w.rng.next_float() * 0.2 + 0.8;
                w.sound(None, p, sound::BLOCK_SCULK_SENSOR_CLICKING_STOP, 1.0, tone);
            }
        }
        _ => {}
    }
}

/// A sensor that was moved or placed with a signal forgets it.
pub fn sensor_placed(w: &mut World, s: State, p: BlockPos) {
    if s.val(Prop::Power) > 0 && !w.is_scheduled(p, s.block()) {
        w.set(p, s.with(Prop::Power, 0), flag::CLIENTS | flag::NO_SHAPES);
    }
}

pub fn sensor_removed(w: &mut World, s: State, p: BlockPos) {
    if s.val(Prop::SculkSensorPhase) == val::ACTIVE {
        around(w, s, p);
    }
}

pub fn pitch(w: &World, s: State, p: BlockPos) -> i32 {
    match w.block_data(p) {
        Some(Data::Listener(l)) if s.val(Prop::SculkSensorPhase) == val::ACTIVE => l.pitch,
        _ => 0,
    }
}

/// Something walks over a sensor or shrieker.
pub fn stepped_on(e: &mut Entity, w: &mut World, s: State, p: BlockPos) {
    if is_sensor(s) {
        if s.val(Prop::SculkSensorPhase) != val::INACTIVE || e.kind == entity::WARDEN || !w.tuned(s, p, ev::STEP) {
            return;
        }
        let now = w.env.game_time;
        let n = Noise { event: ev::STEP, far: dist2(e.pos, p.center()).sqrt() as f32, at: e.pos, cause: Cause::of(e, w) };
        if let Some(l) = listener(w, p) {
            l.ear.hear(n, now);
        }
        return;
    }
    if e.player().is_some() {
        shriek_by(w, p, e);
    } else if let Some(who) = Cause::of(e, w).player {
        shriek(w, p, Some(who));
    }
}

// ---- shriekers ----

/// How close a player is to calling a warden.
#[derive(Clone, Copy, Debug, Default)]
pub struct Warnings {
    pub since: i32,
    pub level: i32,
    pub wait: i32,
}

crate::saved!(Warnings { since, level, wait });

impl Warnings {
    pub fn tick(&mut self) {
        if self.since >= 12000 {
            (self.level, self.since) = ((self.level - 1).max(0), 0);
        } else {
            self.since += 1;
        }
        self.wait = (self.wait - 1).max(0);
    }
}

fn shriek(w: &mut World, p: BlockPos, who: Option<i32>) {
    if let Some(who) = who {
        w.with_entity(who, |w, e| shriek_by(w, p, e));
    }
}

fn answers(w: &World, s: State) -> bool {
    s.on(Prop::CanSummon) && w.env.difficulty > 0 && w.env.rules.spawn_wardens
}

/// `tryShriek`. `e` is a player outside of the arena.
fn shriek_by(w: &mut World, p: BlockPos, e: &mut Entity) {
    let s = w.get(p);
    if s.kind() != Kind::SculkShriekerBlock || s.on(Prop::Shrieking) || e.player().is_none() {
        return;
    }
    let mut level = 0;
    if answers(w, s) {
        match warn(w, p, e) {
            Some(n) => level = n,
            None => {
                if let Some(l) = listener(w, p) {
                    l.warning = 0;
                }
                return;
            }
        }
    }
    if let Some(l) = listener(w, p) {
        l.warning = level;
    }
    w.set(p, s.with_bool(Prop::Shrieking, true), flag::CLIENTS);
    w.schedule(p, s.block(), 90);
    w.level_event(None, 3007, p, 0);
    w.notice_by(ev::SHRIEK, p, e);
}

/// `WardenSpawnTracker.tryWarn`: all players nearby share the warning.
fn warn(w: &mut World, p: BlockPos, e: &mut Entity) -> Option<i32> {
    let c = p.center();
    let area = [c[0] - 24.0, c[1] - 24.0, c[2] - 24.0, c[0] + 24.0, c[1] + 24.0, c[2] + 24.0];
    if w.entities.any(&area, |o| o.kind == entity::WARDEN) {
        return None;
    }
    let near = |o: &Entity| !o.is_spectator() && !o.is_dead() && dist2(o.pos, c) < 256.0;
    let all: Vec<i32> = w.entities.players.iter().copied().filter(|i| *i != e.id && w.entities.get(*i).is_some_and(near)).collect();
    let mut top = e.p().warnings;
    for o in &all {
        let v = w.entities.get_mut(*o)?.p().warnings;
        if v.wait > 0 {
            return None;
        }
        if v.level > top.level {
            top = v;
        }
    }
    if e.p().warnings.wait > 0 {
        return None;
    }
    let new = Warnings { since: 0, wait: 200, level: (top.level + 1).min(4) };
    e.p().warnings = new;
    for o in all {
        if let Some(o) = w.entities.get_mut(o) {
            o.p().warnings = new;
        }
    }
    Some(new.level)
}

pub fn shrieker_tick(w: &mut World, s: State, p: BlockPos) {
    if s.on(Prop::Shrieking) {
        w.set_all(p, s.with_bool(Prop::Shrieking, false));
        answer(w, s, p);
    }
}

/// `tryRespond`: a warden comes, or at least lets itself be heard.
pub fn answer(w: &mut World, s: State, p: BlockPos) {
    let level = listener(w, p).map_or(0, |l| l.warning);
    if !answers(w, s) || level <= 0 {
        return;
    }
    if level < 4 || !summon(w, p) {
        let near = |w: &mut World| w.rng.next_int_between_inclusive(-10, 10);
        let at = [near(w), near(w), near(w)];
        let at = [(p.x + at[0]) as f64, (p.y + at[1]) as f64, (p.z + at[2]) as f64];
        let s = match level {
            1 => sound::ENTITY_WARDEN_NEARBY_CLOSE,
            2 => sound::ENTITY_WARDEN_NEARBY_CLOSER,
            3 => sound::ENTITY_WARDEN_NEARBY_CLOSEST,
            _ => sound::ENTITY_WARDEN_LISTENING_ANGRY,
        };
        w.sound_at(None, at, s, Source::Hostile, 5.0, 1.0);
    }
    darken(w, p.center(), 40.0, None);
}

fn summon(w: &mut World, p: BlockPos) -> bool {
    for _ in 0..20 {
        let (x, z) = (w.rng.next_int_between_inclusive(-5, 5), w.rng.next_int_between_inclusive(-5, 5));
        let mut q = p.add(x, 6, z);
        if !w.env.border().has(q) {
            continue;
        }
        let mut found = false;
        for _ in 0..13 {
            let under = q.rel(Dir::Down);
            if w.get(q).collision().is_empty() && w.face_carries(under) {
                found = true;
                break;
            }
            q = under;
        }
        if !found || !w.loaded(q) {
            continue;
        }
        let at = [q.x as f64 + 0.5, q.y as f64, q.z as f64 + 0.5];
        let yaw = w.rng.next_float() * 360.0;
        let mut e = mob::make(w, entity::WARDEN, at, yaw);
        if !w.is_free(&e.aabb(), crate::entity::physics::Mover3::NOBODY, -1) || w.any_liquid(&e.aabb()) {
            continue;
        }
        mob::settle(&mut e, w, mob::Why::Other);
        crate::entity::ai::warden::emerge(&mut e, w);
        w.add_entity(e);
        return true;
    }
    false
}

impl World {
    /// `Block.isFaceFull` of the collision shape, seen from above.
    fn face_carries(&self, p: BlockPos) -> bool {
        crate::blocks::top_full(self.get(p))
    }
}

/// `Warden.applyDarknessAround`.
pub fn darken(w: &mut World, at: V3, far: f64, by: Option<&Entity>) {
    curse(w, at, far, by, Effect { kind: effect::DARKNESS, time: 260, level: 0, ambient: false, visible: false }, 200);
}

/// `MobEffectUtil.addEffectToPlayersAround`: `x` for all players near, unless they have it for at least another `limit` ticks. Returns those who got it.
pub fn curse(w: &mut World, at: V3, far: f64, by: Option<&Entity>, x: Effect, limit: i32) -> Vec<i32> {
    let fits = |e: &Entity| {
        let mode = e.player().is_some_and(|p| !p.mode.invulnerable());
        let due = e.effect(x.kind).is_none_or(|o| o.level < x.level || (0..limit).contains(&o.time));
        mode && dist2(e.pos, at) < far * far && due && by.is_none_or(|by| !w.allied(by, e))
    };
    let all: Vec<i32> = w.entities.players.iter().copied().filter(|i| w.entities.get(*i).is_some_and(fits)).collect();
    for id in &all {
        w.with_entity(*id, |w, e| e.add_effect_with(w, x.clone()));
    }
    all
}

// ---- catalysts ----

fn spreader(w: &mut World, p: BlockPos) -> Option<&mut Spreader> {
    match &mut w.block_entity(p)?.data {
        Data::Spreader(s) => Some(s),
        _ => None,
    }
}

/// Somebody dies. The nearest catalyst takes the experience. Returns whether one did.
pub fn feed(w: &mut World, e: &Entity, xp: i32) -> bool {
    if w.ears.blocks.is_empty() {
        return false;
    }
    let from = block_at(e.pos);
    let all = w.ears.near(from, 8).into_iter().filter(|p| w.get(*p).is(block::SCULK_CATALYST));
    let Some(p) = all.min_by(|a, b| dist2(a.center(), e.pos).total_cmp(&dist2(b.center(), e.pos))) else { return false };
    let s = w.get(p);
    if xp > 0
        && let Some(c) = spreader(w, p)
    {
        c.feed(block_at(add(e.pos, [0.0, 0.5, 0.0])), xp);
        if let Some(k) = e.living.as_ref().and_then(|l| l.attacker) {
            w.feat(k, crate::advance::Feat::FedCatalyst);
        }
    }
    w.set_all(p, s.with_bool(Prop::Bloom, true));
    w.schedule(p, s.block(), 8);
    let c = p.center();
    w.particles(particle::SCULK_SOUL, [c[0], c[1] + 0.65, c[2]], 2, [0.2, 0.0, 0.2], 0.0);
    let tone = 0.6 + w.rng.next_float() * 0.4;
    w.sound(None, p, sound::BLOCK_SCULK_CATALYST_BLOOM, 2.0, tone);
    true
}

pub fn catalyst_tick(w: &mut World, p: BlockPos) {
    let Some(c) = spreader(w, p) else { return };
    let new = !std::mem::replace(&mut c.known, true);
    if c.idle() {
        if new {
            w.ears.add(p);
        }
        return;
    }
    let mut all = std::mem::take(c);
    if new {
        w.ears.add(p);
    }
    let mut r = std::mem::replace(&mut w.rng, vs_math::random::LegacyRandom::new(0));
    all.grow(w, &mut r, p);
    w.rng = r;
    if let Some(c) = spreader(w, p) {
        *c = all;
    }
}
