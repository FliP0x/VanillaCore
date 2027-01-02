//! What clients get to know about entities.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use super::living::Gear;
use super::{Body, Entity, Pose};
use crate::geo::{V3, dist2, sub};
use crate::item::Stack;
use crate::player::COMPRESSION;
use crate::pos::BlockPos;
use crate::world::{Shout, To, World};
use bytes::Bytes;
use vs_data::State;
use vs_data::ids::{effect, play_out};
use vs_net::nbt::Nbt;
use vs_net::{Writer, frame};

/// What was last sent about an entity.
#[derive(Debug, Default)]
pub struct Sent {
    pos: V3,
    vel: V3,
    yaw: u8,
    pitch: u8,
    head: u8,
    on_ground: bool,
    riding: bool,
    since_teleport: i32,
    ticks: i32,
    riders: Vec<i32>,
    leash: Option<i32>,
    /// Set by entities whose exact place matters, such as falling blocks next to a wall.
    pub precise: bool,
    values: Vec<(u8, Val)>,
    /// A display changed, or has to start again.
    anew: bool,
    section: Option<(i32, i32, i32)>,
}

/// One synchronized value.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Byte(u8),
    Int(i32),
    Float(f32),
    Bool(bool),
    Text(Option<Nbt>),
    Item(Stack),
    Pos(BlockPos),
    MaybePos(Option<BlockPos>),
    State(State),
    Pose(Pose),
    /// Particles of effects: kind, and whether they are faint.
    Effects(Vec<(u8, bool)>),
    Arm(bool),
    Dir(crate::pos::Dir),
    /// Type number, then the value already encoded.
    Raw(u8, Vec<u8>),
}

impl Val {
    pub fn write(&self, w: &mut Writer) {
        match self {
            Val::Byte(v) => _ = w.varint(0).u8(*v),
            Val::Int(v) => _ = w.varint(1).varint(*v),
            Val::Float(v) => _ = w.varint(3).f32(*v),
            Val::Text(v) => {
                w.varint(6).bool(v.is_some());
                if let Some(v) = v {
                    v.write(w);
                }
            }
            Val::Item(s) => s.write(w.varint(7)),
            Val::Bool(v) => _ = w.varint(8).bool(*v),
            Val::Pos(p) => _ = w.varint(10).pos(p.x, p.y, p.z),
            Val::MaybePos(p) => {
                w.varint(11).bool(p.is_some());
                if let Some(p) = p {
                    w.pos(p.x, p.y, p.z);
                }
            }
            Val::State(s) => _ = w.varint(14).varint(s.0 as i32),
            Val::Effects(l) => {
                w.varint(17).varint(l.len() as i32);
                for (kind, faint) in l {
                    use vs_data::ids::particle;
                    let own = match *kind {
                        effect::OOZING => particle::ITEM_SLIME,
                        effect::INFESTED => particle::INFESTED,
                        effect::WEAVING => particle::ITEM_COBWEB,
                        effect::WIND_CHARGED => particle::SMALL_GUST,
                        effect::TRIAL_OMEN => particle::TRIAL_OMEN,
                        effect::RAID_OMEN => particle::RAID_OMEN,
                        effect::FREEZING => particle::FREEZING,
                        k => {
                            let alpha = if *faint { 38 } else { 255 };
                            w.varint(particle::ENTITY_EFFECT as i32).i32(effect_colour(k) | alpha << 24);
                            continue;
                        }
                    };
                    w.varint(own as i32);
                }
            }
            Val::Pose(p) => _ = w.varint(20).varint(*p as i32),
            Val::Dir(d) => _ = w.varint(12).varint(*d as i32),
            Val::Arm(right) => _ = w.varint(42).varint(*right as i32),
            Val::Raw(kind, b) => _ = w.varint(*kind as i32).bytes(b),
        }
    }
}

/// Colours of the status effects, as clients show them.
pub fn effect_colour(kind: u8) -> i32 {
    match kind {
        effect::SPEED => 0x33EBFF,
        effect::SLOWNESS => 0x8BAFE0,
        effect::HASTE => 0xD9C043,
        effect::MINING_FATIGUE => 0x4A4217,
        effect::STRENGTH => 0xFFC700,
        effect::JUMP_BOOST => 0xFDFF84,
        effect::NAUSEA => 0x551D4A,
        effect::REGENERATION => 0xCD5CAB,
        effect::RESISTANCE => 0x9146F0,
        effect::FIRE_RESISTANCE => 0xFF9900,
        effect::WATER_BREATHING => 0x98DAC0,
        effect::INVISIBILITY => 0xF6F6F6,
        effect::BLINDNESS => 0x1F1F23,
        effect::NIGHT_VISION => 0xC2FF66,
        effect::HUNGER => 0x587653,
        effect::WEAKNESS => 0x484D48,
        effect::POISON => 0x87A363,
        effect::WITHER => 0x736156,
        effect::HEALTH_BOOST => 0xF87D23,
        effect::ABSORPTION => 0x2552A5,
        effect::GLOWING => 0x94A061,
        effect::LEVITATION => 0xCEFFFF,
        effect::LUCK => 0x59C106,
        effect::UNLUCK => 0xC0A44D,
        effect::SLOW_FALLING => 0xF3CFB9,
        effect::CONDUIT_POWER => 0x1DC2D1,
        effect::DOLPHINS_GRACE => 0x88A3BE,
        effect::DARKNESS => 0x292721,
        effect::INSTANT_HEALTH | effect::SATURATION => 16262179,
        effect::INSTANT_DAMAGE => 11101546,
        effect::HERO_OF_THE_VILLAGE => 4521796,
        effect::TRIAL_OMEN => 1484454,
        effect::RAID_OMEN => 14565464,
        effect::WIND_CHARGED => 12438015,
        effect::WEAVING => 7891290,
        effect::OOZING => 10092451,
        effect::INFESTED => 9214860,
        effect::BREATH_OF_THE_NAUTILUS => 65518,
        effect::FREEZING => 10415854,
        _ => 0x0B6138,
    }
}

#[inline]
fn angle(a: f32) -> u8 {
    (a * 256.0 / 360.0).floor() as i32 as u8
}

#[inline]
fn steps(c: f64) -> i64 {
    // `Math.round`: halves go up.
    (c * 4096.0 + 0.5).floor() as i64
}

impl Entity {
    /// Everything clients know about the entity beyond place and speed.
    pub fn values(&self, out: &mut Vec<(u8, Val)>) {
        let f = &self.flags;
        out.push((0, Val::Byte(self.state_bits())));
        out.push((1, Val::Int(self.air)));
        out.push((2, Val::Text(self.name.clone())));
        out.push((3, Val::Bool(f.name_shown)));
        out.push((4, Val::Bool(f.silent)));
        out.push((5, Val::Bool(f.no_gravity)));
        out.push((6, Val::Pose(self.shown_pose())));
        out.push((7, Val::Int(self.frozen)));
        if let Some(l) = &self.living {
            let hand = l.using.as_ref().map_or(0, |u| 1 | (u.off_hand as u8) << 1);
            out.push((8, Val::Byte(hand)));
            out.push((9, Val::Float(l.health)));
            let shown = l.effects.iter().filter(|e| e.visible);
            // Full opacity, or a faint one for effects of beacons.
            out.push((10, Val::Effects(shown.map(|e| (e.kind, e.ambient)).collect())));
            out.push((11, Val::Bool(!l.effects.is_empty() && l.effects.iter().all(|e| e.ambient))));
            out.push((14, Val::MaybePos(l.sleeping)));
        }
        match &self.body {
            Body::Item(i) => out.push((8, Val::Item(i.stack.clone()))),
            Body::Falling(b) => out.push((8, Val::Pos(b.start))),
            Body::Tnt(t) => {
                out.push((8, Val::Int(t.fuse)));
                out.push((9, Val::State(t.state)));
            }
            Body::Xp(o) => out.push((8, Val::Int(o.value))),
            Body::Player(p) => {
                out.push((15, Val::Arm(!p.settings.left_handed)));
                out.push((16, Val::Byte(p.settings.skin_parts)));
                out.push((17, Val::Float(self.living.as_ref().map_or(0.0, |l| l.absorption))));
                out.push((18, Val::Int(p.score)));
                for (i, b) in p.perched.iter().enumerate() {
                    let mut w = Writer::new();
                    w.varint(super::ai::habits::plumage(b));
                    out.push((19 + i as u8, Val::Raw(19, w.0)));
                }
            }
            Body::Mob(m) => m.values(self, out),
            Body::Shot(s) => s.values(out),
            Body::Vehicle(v) => v.values(out, self.kind),
            Body::Cloud(c) => c.values(out),
            Body::Bolt(_) | Body::Fangs(_) => {}
            Body::Drop(d) => out.push((8, Val::Item(d.item.clone()))),
            Body::Eye(b) => out.push((8, Val::Item(b.item.clone()))),
            Body::Show(s) => s.values(out),
            Body::Display(d) => d.values(out),
            Body::Touch(t) => t.values(out),
            Body::Plain => {}
        }
    }

    fn value_packet(&self, values: &[(u8, Val)]) -> Writer {
        let mut w = Writer::packet(play_out::SET_ENTITY_DATA);
        w.varint(self.id);
        for (id, v) in values {
            w.u8(*id);
            v.write(&mut w);
        }
        w.u8(255);
        w
    }

    fn add_packet(&self) -> Writer {
        let mut w = Writer::packet(play_out::ADD_ENTITY);
        w.varint(self.id).uuid(self.uuid).varint(self.kind as i32);
        self.sent.pos.iter().for_each(|c| _ = w.f64(*c));
        w.lp_vec3(self.sent.vel).u8(self.sent.pitch).u8(self.sent.yaw).u8(self.sent.head);
        w.varint(match &self.body {
            Body::Falling(f) => f.state.0 as i32,
            Body::Shot(s) => s.owner.map_or(0, |o| o + if s.is_arrow() { 1 } else { 0 }),
            Body::Vehicle(v) => v.extra(),
            _ => 0,
        });
        w
    }

    fn riders_packet(&self) -> Writer {
        let mut w = Writer::packet(play_out::SET_PASSENGERS);
        w.varint(self.id).varint(self.riders.len() as i32);
        self.riders.iter().for_each(|r| _ = w.varint(*r));
        w
    }

    pub fn motion_packet(&self, v: V3) -> Writer {
        let mut w = Writer::packet(play_out::SET_ENTITY_MOTION);
        w.varint(self.id).lp_vec3(v);
        w
    }

    /// Whether clients assume this as long as they are told nothing else.
    fn is_usual(&self, v: &(u8, Val), scratch: &mut Writer) -> bool {
        match v {
            (0, Val::Byte(0)) | (2, Val::Text(None)) | (3..=5, Val::Bool(false)) | (6, Val::Pose(Pose::Standing)) | (7, Val::Int(0)) => true,
            // Health always comes along.
            (9, Val::Float(_)) if self.living.is_some() => false,
            _ if self.player().is_some() => match v {
                (1, Val::Int(300)) | (8 | 16, Val::Byte(0)) | (11, Val::Bool(false)) | (14, Val::MaybePos(None)) | (15, Val::Arm(true)) | (18, Val::Int(0)) => true,
                (10, Val::Effects(l)) => l.is_empty(),
                (17, Val::Float(hearts)) => *hearts == 0.0,
                (19 | 20, Val::Raw(_, b)) => b[..] == [0],
                _ => false,
            },
            _ => {
                scratch.0.clear();
                v.1.write(scratch.u8(v.0));
                self.info().defaults.get(v.0 as usize).is_some_and(|d| *d == scratch.0)
            }
        }
    }

    /// Everything a client needs to show the entity.
    fn introduce(&self) -> Vec<Bytes> {
        let mut out = vec![Writer::packet(play_out::BUNDLE_DELIMITER), self.add_packet()];
        let mut scratch = Writer::new();
        let told: Vec<_> = self.sent.values.iter().filter(|v| !self.is_usual(v, &mut scratch)).cloned().collect();
        if !told.is_empty() {
            out.push(self.value_packet(&told));
        }
        if self.living.is_some() {
            out.push(self.attribute_packet());
            if Gear::ALL.iter().any(|g| !self.gear(*g).is_empty()) {
                out.push(self.gear_packet(false));
            }
        }
        if !self.riders.is_empty() {
            out.push(self.riders_packet());
        }
        if self.sent.leash.is_some() {
            out.push(super::lead::leash_packet(self.id, self.sent.leash));
        }
        out.push(Writer::packet(play_out::BUNDLE_DELIMITER));
        if self.kind == vs_data::ids::entity::WITHER {
            out.push(super::ai::wither::bar(self, 0));
        }
        out.iter().map(|w| frame::encode(&w.0, Some(COMPRESSION))).collect()
    }

    /// How far away clients see the entity, in blocks.
    fn range(&self) -> f64 {
        (self.info().range * 16) as f64
    }

    /// Queues a packet for those who see the entity.
    pub fn tell(&self, w: &mut World, packet: Writer) {
        if !self.seen_by.is_empty() {
            w.shouts.push(Shout { to: To::These(self.seen_by.clone()), packet });
        }
    }

    /// Like `tell`, and also for the player if this is one.
    pub fn tell_all(&self, w: &mut World, packet: Writer) {
        let mut to = self.seen_by.clone();
        if self.player().is_some() {
            to.push(self.id);
        }
        if !to.is_empty() {
            w.shouts.push(Shout { to: To::These(to), packet });
        }
    }

    /// `broadcastEntityEvent`: something short happens to the entity.
    pub fn event(&self, w: &mut World, code: u8) {
        self.tell(w, self.event_packet(code));
    }

    pub fn event_all(&self, w: &mut World, code: u8) {
        self.tell_all(w, self.event_packet(code));
    }

    pub fn event_packet(&self, code: u8) -> Writer {
        let mut p = Writer::packet(play_out::ENTITY_EVENT);
        p.i32(self.id).u8(code);
        p
    }

    /// `ServerEntity.sendChanges`: what changed since the last time.
    fn changes(&mut self, out: &mut Vec<Writer>, scratch: &mut Vec<(u8, Val)>) {
        if self.riders != self.sent.riders {
            self.sent.riders.clone_from(&self.riders);
            out.push(self.riders_packet());
        }
        if self.leash() != self.sent.leash {
            self.sent.leash = self.leash();
            out.push(super::lead::leash_packet(self.id, self.sent.leash));
        }
        if let Body::Display(d) = &mut self.body
            && std::mem::take(&mut d.starts)
            && let Some(v) = self.sent.values.get_mut(8)
        {
            // Told again even if it is the same, since that is what makes clients begin.
            v.1 = Val::Bool(false);
            self.sent.anew = true;
        }
        let dirty = (std::mem::take(&mut self.sent.anew) || !self.is_known()) && {
            scratch.clear();
            self.values(scratch);
            *scratch != self.sent.values
        };
        let every = self.info().interval;
        if std::mem::take(&mut self.sync_pos) && every > 0 {
            self.sent.ticks = (self.sent.ticks + every - 1) / every * every;
        }
        let due = every > 0 && self.sent.ticks % every == 0;
        if self.needs_sync || due || dirty {
            let (yaw, pitch) = (angle(self.yaw), angle(self.pitch));
            let turned = yaw != self.sent.yaw || pitch != self.sent.pitch;
            if self.vehicle.is_some() {
                if turned {
                    let mut w = Writer::packet(play_out::MOVE_ENTITY_ROT);
                    w.varint(self.id).bool(self.on_ground).u8(yaw).u8(pitch);
                    out.push(w);
                    (self.sent.yaw, self.sent.pitch) = (yaw, pitch);
                }
                self.sent.pos = self.pos;
                self.sent.riding = true;
            } else {
                self.send_move(out, yaw, pitch, turned);
            }
            if dirty {
                let news: Vec<_> = scratch.iter().filter(|v| !self.sent.values.contains(v)).cloned().collect();
                out.push(self.value_packet(&news));
                std::mem::swap(&mut self.sent.values, scratch);
            }
            let head = angle(self.head);
            if head != self.sent.head {
                let mut w = Writer::packet(play_out::ROTATE_HEAD);
                w.varint(self.id).u8(head);
                out.push(w);
                self.sent.head = head;
            }
            self.needs_sync = false;
        }
        self.sent.ticks += 1;
    }

    fn send_move(&mut self, out: &mut Vec<Writer>, yaw: u8, pitch: u8, turned: bool) {
        self.sent.since_teleport += 1;
        let gliding = self.flags.gliding;
        if self.needs_sync || self.info().track_deltas || gliding {
            let diff = dist2(self.vel, self.sent.vel);
            if diff > 1e-7 || diff > 0.0 && self.vel == [0.0; 3] {
                self.sent.vel = self.vel;
                out.push(self.motion_packet(self.vel));
            }
        }
        let by = [0, 1, 2].map(|a| steps(self.pos[a]) - steps(self.sent.pos[a]));
        let far = crate::geo::len2(sub(self.pos, self.sent.pos)) >= 7.629_394_5e-6f32 as f64;
        let moved = far || self.sent.ticks % 60 == 0;
        let s = &mut self.sent;
        let fits = by.iter().all(|c| (-32768..=32767).contains(c));
        if s.precise || s.since_teleport > 400 || s.riding || s.on_ground != self.on_ground || moved && !fits {
            s.on_ground = self.on_ground;
            s.since_teleport = 0;
            let mut w = Writer::packet(play_out::ENTITY_POSITION_SYNC);
            w.varint(self.id).varint(0);
            self.pos.iter().for_each(|c| _ = w.f64(*c));
            w.f32(self.yaw).f32(self.pitch).f32(self.head).bool(self.on_ground);
            out.push(w);
            s.head = angle(self.head);
            s.pos = self.pos;
            (s.yaw, s.pitch) = (yaw, pitch);
        } else if moved {
            let mut w = Writer::packet(if turned { play_out::MOVE_ENTITY_POS_ROT } else { play_out::MOVE_ENTITY_POS });
            // Above the lowest bit: how many steps follow, none for a straight line.
            w.varint(self.id).varint(self.on_ground as i32);
            by.iter().for_each(|c| _ = w.i16(*c as i16));
            if turned {
                w.u8(yaw).u8(pitch);
                (s.yaw, s.pitch) = (yaw, pitch);
            }
            out.push(w);
            s.pos = self.pos;
        } else if turned {
            let mut w = Writer::packet(play_out::MOVE_ENTITY_ROT);
            w.varint(self.id).bool(self.on_ground).u8(yaw).u8(pitch);
            out.push(w);
            (s.yaw, s.pitch) = (yaw, pitch);
        }
        s.riding = false;
    }
}

/// Packets for those who see an entity, and whether the player that it is gets them too.
type News = Vec<(Bytes, bool)>;

impl Entity {
    /// Everything to tell about it in this tick.
    fn news(&mut self) -> News {
        let own = self.player().is_some();
        if self.seen_by.is_empty() && !own {
            return News::new();
        }
        thread_local! {
            static SCRATCH: std::cell::RefCell<(Vec<Writer>, Vec<(u8, Val)>)> = Default::default();
        }
        let pack = |w: &Writer| frame::encode(&w.0, Some(COMPRESSION));
        let mut out = SCRATCH.with_borrow_mut(|(news, scratch)| {
            self.changes(news, scratch);
            // Players know their own place, but not what happened to them.
            let own = |w: &Writer| own && matches!(w.0.first(), Some(b) if *b == play_out::SET_ENTITY_DATA as u8);
            news.drain(..).map(|w| (pack(&w), own(&w))).collect::<News>()
        });
        if let Some(l) = self.living.as_mut().filter(|l| !l.shown_attrs) {
            l.shown_attrs = true;
            out.push((pack(&self.attribute_packet()), own));
        }
        if std::mem::take(&mut self.sync_vel) {
            out.push((pack(&self.motion_packet(self.vel)), own));
        }
        out
    }

    /// The first of the values below: what can be seen of the state.
    fn state_bits(&self) -> u8 {
        let f = &self.flags;
        let burning = self.looks_burning();
        let glowing = f.glowing || self.effect(vs_data::ids::effect::GLOWING).is_some();
        let bits = [burning, f.sneaking, false, f.sprinting, f.swimming, f.invisible, glowing, f.gliding];
        bits.iter().enumerate().fold(0, |b, (i, on)| b | (*on as u8) << i)
    }

    /// Whether an item or a display has the values that clients know. There are often thousands, and nearly always they have.
    fn is_known(&self) -> bool {
        if !matches!(self.body, Body::Item(_) | Body::Display(_)) {
            return false;
        }
        let [bits, air, name, shown, silent, still, pose, frozen, stack, ..] = &self.sent.values[..] else { return false };
        let f = &self.flags;
        bits.1 == Val::Byte(self.state_bits())
            && air.1 == Val::Int(self.air)
            && matches!(&name.1, Val::Text(t) if *t == self.name)
            && shown.1 == Val::Bool(f.name_shown)
            && silent.1 == Val::Bool(f.silent)
            && still.1 == Val::Bool(f.no_gravity)
            && pose.1 == Val::Pose(self.shown_pose())
            && frozen.1 == Val::Int(self.frozen)
            && match &self.body {
                Body::Item(i) => matches!(&stack.1, Val::Item(s) if *s == i.stack),
                _ => true,
            }
    }
}

/// So many entities are worth asking a second core.
const AT_ONCE: usize = 128;

impl World {
    /// Prepares an entity that was just added for being shown.
    pub(super) fn start_tracking(&mut self, id: i32) {
        if let Some(e) = self.entities.get_mut(id) {
            let mut values = Vec::new();
            e.values(&mut values);
            if let Body::Display(d) = &mut e.body {
                d.starts = false;
            }
            e.sent = Sent {
                pos: e.pos,
                vel: e.vel,
                yaw: angle(e.yaw),
                pitch: angle(e.pitch),
                head: angle(e.head),
                on_ground: e.on_ground,
                values,
                ..Sent::default()
            };
        }
        self.look_at(id);
    }

    /// Lets it vanish and appear again for everybody who sees it, for what clients only learn when something appears.
    pub fn show_again(&mut self, id: i32) {
        self.with_entity(id, |w, e| w.stop_tracking(e));
        self.start_tracking(id);
    }

    /// Decides anew who sees an entity.
    fn look_at(&mut self, id: i32) {
        for i in 0..self.entities.players.len() {
            let p = self.entities.players[i];
            self.update_sight(p, id);
        }
    }

    pub(crate) fn stop_tracking(&mut self, e: &mut Entity) {
        if !e.seen_by.is_empty() {
            if e.kind == vs_data::ids::entity::WITHER {
                self.shouts.push(Shout { to: To::These(e.seen_by.clone()), packet: super::ai::wither::bar(e, 1) });
            }
            let mut w = Writer::packet(play_out::REMOVE_ENTITIES);
            w.varint(1).varint(e.id);
            self.shouts.push(Shout { to: To::These(std::mem::take(&mut e.seen_by)), packet: w });
        }
    }

    /// `TrackedEntity.updatePlayer`: whether this player should see this entity.
    pub fn update_sight(&mut self, player: i32, id: i32) {
        if player == id {
            return;
        }
        let (Some(viewer), Some(e)) = (self.entities.get(player), self.entities.get(id)) else { return };
        let Some(p) = viewer.player() else { return };
        let view = p.view.map_or(0, |v| v.1) as f64 * 16.0;
        let far = e.range().min(view);
        let d = sub(viewer.pos, e.pos);
        let sees = crate::geo::flat2(d) <= far * far && p.sent.contains(&e.chunk()) && (!e.is_spectator() || viewer.is_spectator()) && !e.away && (p.hidden.is_empty() || !p.hidden.contains(&e.uuid));
        let knows = e.seen_by.contains(&player);
        if sees == knows {
            return;
        }
        let k = if sees { Rare::Track } else { Rare::Untrack };
        if rare::on(k) {
            let ev = Event { player: crate::plugins::person(viewer), ..rare::about(e) };
            if !self.rare_ok(None, k, |_, _| ev) && sees {
                return;
            }
        }
        if sees {
            // Earlier news about the entity would confuse a client that does not know it yet.
            self.deliver();
            let Some(e) = self.entities.get_mut(id) else { return };
            let all = e.introduce();
            e.seen_by.push(player);
            if let Some(p) = self.entities.player(player) {
                p.out.extend(all.into_iter().map(Into::into));
            }
        } else {
            if let Some(e) = self.entities.get_mut(id) {
                e.seen_by.retain(|p| *p != player);
            }
            let mut w = Writer::packet(play_out::REMOVE_ENTITIES);
            w.varint(1).varint(id);
            let bar = self.entities.get(id).filter(|e| e.kind == vs_data::ids::entity::WITHER).map(|e| super::ai::wither::bar(e, 1));
            if let Some(p) = self.entities.player(player) {
                p.send(&w);
                bar.into_iter().for_each(|b| p.send(&b));
            }
        }
    }

    /// `ChunkMap.tick`: works out anew who sees whom.
    pub fn track_entities(&mut self) {
        if self.entities.players.is_empty() {
            return;
        }
        let ids = self.entities.ids();
        let elsewhere = self.ask_all(&ids, AT_ONCE, |w, id| w.entities.get(*id).is_some_and(|e| e.sent.section != Some(e.section)));
        let mut moved = Vec::new();
        for (id, _) in ids.iter().zip(elsewhere).filter(|e| e.1) {
            self.look_at(*id);
            if let Some(e) = self.entities.get_mut(*id) {
                e.sent.section = Some(e.section);
                if e.player().is_some() {
                    moved.push(*id);
                }
            }
        }
        for p in moved {
            for id in &ids {
                self.update_sight(p, *id);
            }
        }
    }

    /// `ChunkMap.sendEntityChanges`: tells clients about everything that moved or changed in this very tick.
    pub fn tell_changes(&mut self) {
        if self.entities.players.is_empty() {
            return;
        }
        if crate::rare::on(crate::rare::Rare::Velocity) {
            for id in self.entities.players.clone() {
                self.with_entity(id, |w, e| crate::rare::told_speed(w, e));
            }
        }
        let ids = self.entities.ids();
        // Entities only need themselves to find out what is new about them.
        let helpers = self.helpers.clone();
        let mut all = self.entities.many_mut(&ids);
        let news = match helpers {
            Some(h) if all.len() > AT_ONCE => h.map_mut(&mut all, AT_ONCE, |e| e.news()),
            _ => all.iter_mut().map(|e| e.news()).collect(),
        };
        let news: Vec<(i32, News)> = all.iter().map(|e| e.id).zip(news).filter(|n| !n.1.is_empty()).collect();
        for (id, news) in news {
            let Some(e) = self.entities.get_mut(id) else { continue };
            let to = std::mem::take(&mut e.seen_by);
            for p in &to {
                if let Some(p) = self.entities.player(*p) {
                    p.out.extend(news.iter().map(|n| n.0.clone().into()));
                }
            }
            if let Some(e) = self.entities.get_mut(id) {
                e.seen_by = to;
                if let Some(p) = e.player_mut() {
                    p.out.extend(news.into_iter().filter(|n| n.1).map(|n| n.0.into()));
                }
            }
        }
    }

    /// Shows a player the entities in chunks that were just sent.
    pub fn chunks_shown(&mut self, player: i32, chunks: &[crate::pos::ChunkPos]) {
        for id in self.entities.ids() {
            if self.entities.get(id).is_some_and(|e| chunks.contains(&e.chunk())) {
                self.update_sight(player, id);
            }
        }
    }

    /// Hands out queued packets.
    pub fn deliver(&mut self) {
        if !self.missed.is_empty() {
            // Whoever was busy when the others got theirs.
            for (id, s) in std::mem::take(&mut self.missed) {
                if self.entities.get(id).is_some() {
                    self.give_to(&s, &[id]);
                } else if self.entities.players.contains(&id) {
                    self.missed.push((id, s));
                }
            }
        }
        if self.shouts.is_empty() {
            return;
        }
        let players = self.entities.players.clone();
        // Players who are doing something right now are taken out of the world for it.
        let busy: Vec<i32> = players.iter().copied().filter(|id| self.entities.get(*id).is_none()).collect();
        for s in std::mem::take(&mut self.shouts) {
            self.give_to(&s, &players);
            self.missed.extend(busy.iter().map(|id| (*id, s.clone())));
            if self.many && s.goes_far() {
                self.afar.push(s);
            }
        }
    }

    /// Gives a packet to those of this island it is meant for.
    pub(crate) fn give(&mut self, s: &Shout) {
        self.give_to(s, &self.entities.players.clone());
    }

    fn give_to(&mut self, s: &Shout, players: &[i32]) {
        let mut bytes = None;
        for id in players {
            let Some(e) = self.entities.get_mut(*id) else { continue };
            let pos = e.pos;
            let Some(p) = e.player_mut() else { continue };
            let meant = match &s.to {
                To::These(ids) => ids.contains(id),
                To::All | To::Here => true,
                To::Near { except, at, range } => Some(*id) != *except && dist2(pos, *at) < range * range,
                To::Chunk(c) => p.sent.contains(c),
                To::Loud { kind, at, home } => {
                    // From far away it seems to come from 32 blocks off.
                    let c = crate::pos::PosExt::center(*at);
                    let from = match self.env.dimension == *home {
                        true if dist2(c, pos) < 1024.0 => c,
                        true => crate::geo::add(pos, crate::geo::scale(crate::geo::unit(sub(c, pos)), 32.0)),
                        false => pos,
                    };
                    let from = crate::pos::block_at(from);
                    let mut w = Writer::packet(play_out::LEVEL_EVENT);
                    w.i32(*kind).pos(from.x, from.y, from.z).i32(0).bool(true);
                    p.send(&w);
                    false
                }
            };
            if meant {
                p.out.push(bytes.get_or_insert_with(|| frame::encode(&s.packet.0, Some(COMPRESSION))).clone().into());
            }
        }
    }

    /// Everyone within `range` of a place.
    pub fn nearest_player(&self, at: V3, range: f64) -> Option<i32> {
        let far = |id: &i32| self.entities.get(*id).map(|e| (dist2(e.pos, at), *id));
        let all = self.entities.players.iter().filter(|p| !self.entities.get(**p).is_some_and(Entity::has_left)).filter_map(far).filter(|f| range < 0.0 || f.0 < range * range);
        all.min_by(|a, b| a.0.total_cmp(&b.0)).map(|f| f.1)
    }
}
