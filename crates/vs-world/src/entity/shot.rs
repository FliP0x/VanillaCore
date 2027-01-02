//! Everything that is shot or thrown.

use crate::charms::{self, Around, What};
use crate::rare::{self, Rare};
use vs_plugin::kit::{Event, On};
use super::living::{ENCHANTS, Effect, Gear};
use super::physics::{Aim, Hit, Mover, Mover3};
use super::track::Val;
use super::tnt::Blast;
use super::ai::dragon;
use super::{Body, Entity, Harm};
use crate::blocks::click;
use crate::geo::{Aabb, V3, add, clip, dist2, expand, flat2, grow, len, len2, scale, sub, unit};
use crate::interact::{apply, contents};
use crate::item::{Stack, Value};
use crate::loot::Case;
use crate::advance::{Feat, Snap};
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::update::{Source, flag};
use crate::stats::Stat;
use crate::world::World;
use vs_data::ids::{BlockTag, EntityTag, ItemTag, Kind, Prop, block, component, custom_stat, damage, entity, item, particle, play_out, sound};
use vs_data::State;
use vs_math::mth;
use vs_math::random::{LegacyRandom, RandomSource};
use vs_net::{Reader, Writer};

/// Who may pick up an arrow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pickup {
    #[default]
    Nobody,
    Anyone,
    Creative,
}

#[derive(Debug, Default)]
pub struct Shot {
    pub owner: Option<i32>,
    turned_by: Option<i32>,
    left_owner: bool,
    /// What is thrown, or what an arrow turns into when picked up.
    pub item: Stack,
    pub weapon: Option<Stack>,
    pub pickup: Pickup,
    /// What a mob's arrow does besides hurting.
    pub tip: Vec<super::living::Effect>,
    pub damage: f64,
    pub crit: bool,
    pierce: u8,
    pierced: Vec<i32>,
    /// Whom it killed on its way.
    killed: Vec<Snap>,
    /// The block an arrow sticks in.
    stuck_in: Option<State>,
    ground_time: i32,
    shake: i32,
    pub life: i32,
    /// Tridents: already hit something, and how fast they return.
    dealt: bool,
    loyalty: i32,
    /// Fireworks: how long they fly, whom they pull along, and whether they were aimed.
    lifetime: i32,
    pulls: Option<i32>,
    aimed: bool,
    /// How strongly fireballs speed up.
    pub push: f64,
    pub power: f32,
    pub prey: Option<Box<Prey>>,
    /// A blue skull of a wither.
    fierce: bool,
    pub from_crossbow: bool,
    pub hook: Option<Box<Hook>>,
    /// Ender pearls keep the chunk they are in awake until some time.
    pub(crate) awake: Option<(crate::pos::ChunkPos, i64)>,
    /// What plugins want different from others: the sound when it hits, how long it lets glow, and whether it shines.
    odd: Option<Box<Odd>>,
}

#[derive(Debug, Default)]
pub struct Odd {
    sound: Option<u16>,
    glow: Option<i32>,
    shines: Option<bool>,
}

/// Whom a shulker's bullet follows, and how.
#[derive(Debug, Default)]
pub struct Prey {
    who: Option<u128>,
    way: Option<u8>,
    steps: i32,
    to: V3,
}

/// A fishing bobber.
#[derive(Debug, Default)]
pub struct Hook {
    state: Float,
    pub hooked: Option<i32>,
    biting: bool,
    nibble: i32,
    until_lured: i32,
    until_hooked: i32,
    angle: f32,
    open: bool,
    dry: i32,
    luck: i32,
    lure: i32,
    /// Clients roll the same numbers.
    dips: Option<LegacyRandom>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Float {
    #[default]
    Flying,
    Hooked,
    Bobbing,
}

impl Shot {
    /// Whether it sticks in a block.
    pub fn is_stuck(&self) -> bool {
        self.stuck_in.is_some()
    }

    fn shines(&self) -> bool {
        self.odd.as_ref().and_then(|o| o.shines).unwrap_or_else(|| !self.item.enchantments().is_empty())
    }

    pub fn is_arrow(&self) -> bool {
        self.item.tag(ItemTag::Arrows) && self.weapon.is_some() || self.damage > 0.0
    }

    pub fn values(&self, out: &mut Vec<(u8, Val)>) {
        if self.fierce {
            out.push((8, Val::Bool(true)));
        } else if let Some(h) = &self.hook {
            out.push((8, Val::Int(h.hooked.map_or(0, |i| i + 1))));
            out.push((9, Val::Bool(h.biting)));
        } else if self.is_arrow() {
            out.push((8, Val::Byte(self.crit as u8 | (self.dealt && self.loyalty > 0) as u8 * 2)));
            out.push((9, Val::Byte(self.pierce)));
            out.push((10, Val::Bool(self.stuck_in.is_some())));
            if self.item.is(item::TRIDENT) {
                out.push((11, Val::Byte(self.loyalty as u8)));
                out.push((12, Val::Bool(self.shines())));
            } else if !self.item.is(item::SPECTRAL_ARROW) {
                let c = colour(&contents(&self.item));
                out.push((11, Val::Int(if self.item.potion().is_some() { c } else { -1 })));
            }
        } else if self.item.is(item::FIREWORK_ROCKET) {
            out.push((8, Val::Item(self.item.clone())));
            let mut w = Writer::new();
            w.varint(self.pulls.map_or(0, |i| i + 1));
            out.push((9, Val::Raw(19, w.0)));
            out.push((10, Val::Bool(self.aimed)));
        } else if !self.item.is_empty() {
            out.push((8, Val::Item(self.item.clone())));
        }
    }
}

/// The colour that several effects have together.
pub fn colour(list: &[Effect]) -> i32 {
    let (mut sum, mut n) = ([0; 3], 0);
    for e in list.iter().filter(|e| e.visible) {
        let c = super::track::effect_colour(e.kind);
        let f = e.level + 1;
        for (i, s) in sum.iter_mut().enumerate() {
            *s += f * (c >> (16 - i * 8) & 255);
        }
        n += f;
    }
    if n == 0 { 0x385DC6u32 as i32 | 255 << 24 } else { 255 << 24 | (sum[0] / n) << 16 | (sum[1] / n) << 8 | sum[2] / n }
}

fn triangle(e: &mut Entity, mid: f64, by: f64) -> f64 {
    mid + by * (e.rng.next_double() - e.rng.next_double())
}

fn angles(v: V3) -> (f32, f32) {
    let deg = 180.0f32 as f64 / std::f32::consts::PI as f64;
    ((mth::atan2(v[0], v[2]) * deg) as f32, (mth::atan2(v[1], flat2(v).sqrt()) * deg) as f32)
}

/// `Projectile.lerpRotation`.
fn turn(mut old: f32, new: f32) -> f32 {
    while new - old < -180.0 {
        old -= 360.0;
    }
    while new - old >= 180.0 {
        old += 360.0;
    }
    old + 0.2 * (new - old)
}

fn face_motion(e: &mut Entity) {
    let (yaw, pitch) = angles(e.vel);
    (e.yaw, e.pitch) = (turn(e.yaw, yaw), turn(e.pitch, pitch));
}

/// `Projectile.shoot`.
pub fn aim(e: &mut Entity, d: V3, power: f32, spread: f32) {
    let by = 0.0172275 * spread as f64;
    let u = unit(d);
    let v = [u[0] + triangle(e, 0.0, by), u[1] + triangle(e, 0.0, by), u[2] + triangle(e, 0.0, by)];
    e.vel = scale(v, power as f64);
    e.needs_sync = true;
    (e.yaw, e.pitch) = angles(e.vel);
}

/// `shootFromRotation`.
fn aim_like(e: &mut Entity, by: &Entity, yaw: f32, up: f32, power: f32, spread: f32) {
    const RAD: f32 = std::f32::consts::PI / 180.0;
    let (sy, cy) = (mth::sin((yaw * RAD) as f64), mth::cos((yaw * RAD) as f64));
    let cx = mth::cos((by.pitch * RAD) as f64);
    let d = [(-sy * cx) as f64, -mth::sin(((by.pitch + up) * RAD) as f64) as f64, (cy * cx) as f64];
    aim(e, d, power, spread);
    let m = by.known_move();
    e.vel = add(e.vel, [m[0], if by.on_ground { 0.0 } else { m[1] }, m[2]]);
}

fn kind_of(it: &Stack) -> u16 {
    match it.item {
        item::SNOWBALL => entity::SNOWBALL,
        item::ICE_BALL => entity::ICE_BALL,
        item::ENDER_PEARL => entity::ENDER_PEARL,
        item::EXPERIENCE_BOTTLE => entity::EXPERIENCE_BOTTLE,
        item::SPLASH_POTION => entity::SPLASH_POTION,
        item::LINGERING_POTION => entity::LINGERING_POTION,
        item::SPECTRAL_ARROW => entity::SPECTRAL_ARROW,
        item::TRIDENT => entity::TRIDENT,
        _ if it.tag(ItemTag::Arrows) => entity::ARROW,
        _ => entity::EGG,
    }
}

/// Makes something to throw out of an item. It is not in the world yet.
pub fn make(w: &mut World, at: V3, it: &Stack, owner: Option<i32>) -> Entity {
    let kind = kind_of(it);
    let arrow = matches!(kind, entity::ARROW | entity::SPECTRAL_ARROW | entity::TRIDENT);
    let shot = Shot { owner, item: it.with_count(1), damage: if arrow { 2.0 } else { 0.0 }, ..Shot::default() };
    Entity::new(w, kind, at, Body::Shot(Box::new(shot)))
}

/// Throws one of the held items.
pub fn throw(e: &mut Entity, w: &mut World, it: &Stack, up: f32, power: f32, spread: f32) -> i32 {
    let at = [e.pos[0], e.pos[1] + e.eye as f64 - 0.1f32 as f64, e.pos[2]];
    let mut s = make(w, at, it, Some(e.id));
    aim_like(&mut s, e, e.yaw, up, power, spread);
    w.add_entity(s)
}

/// Whether plugins let somebody shoot or throw something.
pub fn allowed(e: &mut Entity, w: &mut World, it: &Stack) -> bool {
    if e.player().is_none() || !w.heeds(On::Shoot) {
        return true;
    }
    let ev = Event { item: crate::plugins::an_item(it), ..crate::plugins::event(On::Shoot) };
    crate::plugins::allow(e, w, ev)
}

/// A ball that nobody has thrown.
pub fn bare(w: &mut World, kind: u16, at: V3) -> Entity {
    let push = if kind == entity::WIND_CHARGE || kind == entity::SHULKER_BULLET { 0.0 } else { 0.1 };
    let mut s = Shot { push, power: 1.0, ..Shot::default() };
    if kind == entity::SHULKER_BULLET {
        s.prey = Some(Box::default());
    }
    Entity::new(w, kind, at, Body::Shot(Box::new(s)))
}

/// A cloud that does nothing yet.
pub fn still(w: &mut World, at: V3) -> Entity {
    let c = Cloud::default();
    let mut e = Entity::new(w, entity::AREA_EFFECT_CLOUD, at, Body::Cloud(Box::new(c)));
    (e.width, e.height) = (6.0, 0.5);
    e
}

/// What Mojang calls the item that a shot holds.
pub fn item_key(kind: u16) -> &'static str {
    match kind {
        entity::FIREWORK_ROCKET => "FireworksItem",
        entity::ARROW | entity::SPECTRAL_ARROW | entity::TRIDENT => "item",
        _ => "Item",
    }
}

impl Shot {
    /// What Mojang's files only say about arrows and tridents.
    pub fn as_arrow(&self, kind: u16, c: &mut vs_net::nbt::Compound) {
        if item_key(kind) != "item" {
            return;
        }
        c.set("life", self.life as i16);
        c.set("shake", self.shake as i8);
        c.set("inGround", self.is_stuck());
        c.set("pickup", self.pickup as i8);
        c.set("damage", self.damage);
        c.set("crit", self.crit);
        c.set("PierceLevel", self.pierce as i8);
        if let Some(w) = self.weapon.as_ref().filter(|w| !w.is_empty()) {
            c.set("weapon", crate::told::nbt(w));
        }
    }
}

/// What is known of a shot or a cloud, in the words of Mojang's files.
pub fn describe(e: &Entity, c: &mut vs_net::nbt::Compound) {
    match &e.body {
        Body::Shot(s) => {
            c.set("damage", s.damage);
            c.set("crit", s.crit);
            c.set("PierceLevel", s.pierce as i32);
            c.set("pickup", s.pickup as i32);
            c.set("inGround", s.is_stuck());
            c.set("shake", s.shake);
            c.set("acceleration_power", s.push);
            c.set("ExplosionPower", s.power);
            c.set("dangerous", s.fierce);
            c.set("LifeTime", s.lifetime);
            c.set("Life", s.life);
            c.set("ShotAtAngle", s.aimed);
            c.set("left_owner", s.left_owner);
            match e.kind {
                entity::TRIDENT => {
                    c.set("DealtDamage", s.dealt);
                    c.set("loyalty", s.loyalty);
                    c.set("shines", s.shines());
                }
                entity::SPECTRAL_ARROW => c.set("Duration", s.odd.as_ref().and_then(|o| o.glow).unwrap_or(200)),
                _ => {}
            }
            if let Some(n) = s.odd.as_ref().and_then(|o| o.sound) {
                c.set("hit_sound", vs_data::ids::SOUND_NAMES[n as usize]);
            }
            if let Some(p) = &s.prey {
                p.who.into_iter().for_each(|u| c.set("target", crate::save::Save::save(&u)));
                p.way.into_iter().for_each(|d| c.set("way", d as i32));
                c.set("Steps", p.steps);
                c.set("delta", p.to.map(vs_net::nbt::Nbt::Double).to_vec());
            }
            if !s.item.is_empty() {
                let i = crate::told::nbt(&s.item);
                if e.kind == entity::ARROW
                    && let Some(p) = i.compound("components").and_then(|c| c.get("minecraft:potion_contents"))
                {
                    c.set("potion_contents", p.clone());
                }
                c.set(item_key(e.kind), i);
            }
        }
        Body::Cloud(b) => {
            c.set("Radius", b.radius);
            c.set("Duration", b.left);
            c.set("RadiusPerTick", b.grows);
            c.set("WaitTime", b.wait);
            c.set("ReapplicationDelay", b.again);
            c.set("RadiusOnUse", b.use_radius);
            c.set("DurationOnUse", b.use_time);
            if let Some(p) = crate::told::nbt(&b.potion).compound("components").and_then(|c| c.get("minecraft:potion_contents")) {
                c.set("potion_contents", p.clone());
            }
            if !b.look.is_empty() {
                c.set("custom_particle", vs_net::nbt::Compound::new().with("type", b.look.as_str()));
            }
        }
        _ => {}
    }
}

/// A bottle or an arrow with something in it, from what Mojang's files say about that.
fn filled(id: &str, p: &vs_net::nbt::Compound) -> Stack {
    use vs_net::nbt::Compound;
    Stack::read_nbt(&Compound::new().with("id", id).with("count", 1).with("components", Compound::new().with("minecraft:potion_contents", p.clone())))
}

/// Takes over what a command or a plugin says about a shot or a cloud.
pub fn told(e: &mut Entity, c: &vs_net::nbt::Compound) {
    let num = |k: &str| c.float(k).filter(|n| n.is_finite());
    let int = |k: &str| c.int(k).map(|n| n as i32);
    match &mut e.body {
        Body::Shot(s) => {
            num("damage").into_iter().for_each(|v| s.damage = v);
            int("crit").into_iter().for_each(|v| s.crit = v != 0);
            int("PierceLevel").into_iter().for_each(|v| s.pierce = v.clamp(0, 127) as u8);
            int("pickup").into_iter().for_each(|v| s.pickup = [Pickup::Nobody, Pickup::Anyone, Pickup::Creative][v.clamp(0, 2) as usize]);
            num("acceleration_power").into_iter().for_each(|v| s.push = v);
            num("ExplosionPower").into_iter().for_each(|v| s.power = v as f32);
            int("dangerous").into_iter().for_each(|v| s.fierce = v != 0);
            int("LifeTime").into_iter().for_each(|v| s.lifetime = v);
            int("ShotAtAngle").into_iter().for_each(|v| s.aimed = v != 0);
            int("Life").or(int("life")).into_iter().for_each(|v| s.life = v);
            int("left_owner").into_iter().for_each(|v| s.left_owner = v != 0);
            int("DealtDamage").into_iter().for_each(|v| s.dealt = v != 0);
            int("loyalty").into_iter().for_each(|v| s.loyalty = v.clamp(0, 127));
            if let Some(n) = c.str("hit_sound") {
                s.odd.get_or_insert_default().sound = vs_data::sound_id(n);
            }
            if let Some(n) = int("Duration").filter(|_| e.kind == entity::SPECTRAL_ARROW) {
                s.odd.get_or_insert_default().glow = Some(n);
            }
            if let Some(n) = int("shines") {
                s.odd.get_or_insert_default().shines = Some(n != 0);
            }
            if let Some(p) = &mut s.prey {
                if let Some(n) = c.get("target") {
                    p.who = crate::claims::read_uuid(n);
                }
                int("way").into_iter().for_each(|v| p.way = u8::try_from(v).ok().filter(|d| *d < 6));
                int("Steps").into_iter().for_each(|v| p.steps = v);
                if let [x, y, z] = c.list("delta") {
                    p.to = [x, y, z].map(|v| v.as_float().unwrap_or(0.0));
                }
            }
            if let Some(i) = c.compound(item_key(e.kind)).or(c.compound("Item")).map(Stack::read_nbt).filter(|i| !i.is_empty()) {
                s.item = i;
            }
            if let Some(p) = c.compound("potion_contents").filter(|_| e.kind == entity::ARROW) {
                s.item = filled("minecraft:tipped_arrow", p);
            }
        }
        Body::Cloud(b) => {
            num("Radius").into_iter().for_each(|v| b.radius = (v as f32).clamp(0.0, 32.0));
            int("Duration").into_iter().for_each(|v| b.left = v);
            num("RadiusPerTick").into_iter().for_each(|v| b.grows = v as f32);
            int("WaitTime").into_iter().for_each(|v| b.wait = v);
            int("ReapplicationDelay").into_iter().for_each(|v| b.again = v);
            num("RadiusOnUse").into_iter().for_each(|v| b.use_radius = v as f32);
            int("DurationOnUse").into_iter().for_each(|v| b.use_time = v);
            if let Some(p) = c.compound("potion_contents") {
                b.potion = filled("minecraft:potion", p);
                b.effects = crate::interact::contents(&b.potion);
                b.tint = p.int("custom_color").map(|n| n as i32);
            }
            if let Some(vs_net::nbt::Nbt::ByteArray(raw)) = c.compound("custom_particle").and_then(|p| p.get("raw")) {
                b.drawn = raw.iter().map(|n| *n as i8).collect();
                b.look = c.compound("custom_particle").and_then(|p| p.str("type")).unwrap_or("").to_owned();
            }
            (e.width, e.height) = (b.radius * 2.0, 0.5);
        }
        _ => {}
    }
}

pub fn wind_charge(e: &mut Entity, w: &mut World) {
    let shot = Shot { owner: Some(e.id), push: 0.0, ..Shot::default() };
    let mut s = Entity::new(w, entity::WIND_CHARGE, e.eyes(), Body::Shot(Box::new(shot)));
    aim_like(&mut s, e, e.yaw, 0.0, 1.5, 1.0);
    w.add_entity(s);
}

pub fn breeze_charge(w: &mut World, at: V3, d: V3, owner: i32, power: f32, spread: f32) {
    let shot = Shot { owner: Some(owner), push: 0.1, ..Shot::default() };
    let mut s = Entity::new(w, entity::BREEZE_WIND_CHARGE, at, Body::Shot(Box::new(shot)));
    aim(&mut s, d, power, spread);
    w.add_entity(s);
}

/// Breezes send everything but wind back where it came from.
/// `ProjectileDeflection.REVERSE`.
fn turn_back(e: &mut Entity, by: f64) {
    e.vel = scale(e.vel, -by);
    e.yaw += 170.0 + e.rng.next_float() * 20.0;
    e.needs_sync = true;
}

fn deflected(e: &mut Entity, w: &mut World, s: &mut Shot, id: i32) -> bool {
    let breeze = w.entities.get(id).is_some_and(|o| o.kind == entity::BREEZE);
    if !breeze || matches!(e.kind, entity::WIND_CHARGE | entity::BREEZE_WIND_CHARGE) {
        return false;
    }
    if s.turned_by != Some(id) {
        s.turned_by = Some(id);
        w.with_entity(id, |w, o| o.sound(w, sound::ENTITY_BREEZE_DEFLECT, 1.0, 1.0));
        turn_back(e, 0.5);
        e.sync_vel = true;
    }
    true
}

/// Sends a fireball or the like where somebody looks.
pub fn redirect(e: &mut Entity, d: V3, owner: Option<i32>) {
    e.vel = d;
    e.needs_sync = true;
    e.sync_vel = true;
    let wind = matches!(e.kind, entity::WIND_CHARGE | entity::BREEZE_WIND_CHARGE);
    if let Some(s) = of_mut(e) {
        s.owner = owner;
        if !wind {
            s.push = 0.1;
        }
    }
}

/// A shulker's bullet.
pub fn seeker(e: &Entity, w: &mut World, t: i32, side: Dir) {
    let b = e.aabb();
    let at = [(b[0] + b[3]) / 2.0, (b[1] + b[4]) / 2.0, (b[2] + b[5]) / 2.0];
    let who = w.entities.get(t).map(|t| t.uuid);
    let shot = Shot { owner: Some(e.id), prey: Some(Box::new(Prey { who, ..Prey::default() })), ..Shot::default() };
    let mut s = Entity::new(w, entity::SHULKER_BULLET, at, Body::Shot(Box::new(shot)));
    let Some(mut p) = of_mut(&mut s).and_then(|s| s.prey.take()) else { return };
    choose_way(&mut s, w, &mut p, Some(side), Some(t));
    if let Some(x) = of_mut(&mut s) {
        x.prey = Some(p);
    }
    w.add_entity(s);
}

/// `selectNextMoveDirection`. `not`: a direction along the axis it must not take.
fn choose_way(e: &mut Entity, w: &World, p: &mut Prey, not: Option<Dir>, t: Option<i32>) {
    let here = e.block();
    let (q, up) = match t.and_then(|t| w.entities.get(t)) {
        Some(t) => {
            let h = t.height as f64 * 0.5;
            (block_at([t.pos[0], t.pos[1] + h, t.pos[2]]), h)
        }
        None => (here.rel(Dir::Down), 0.5),
    };
    let mut to = [q.x as f64 + 0.5, q.y as f64 + up, q.z as f64 + 0.5];
    p.way = None;
    if dist2(q.center(), e.pos) >= 4.0 {
        let free = |d: Dir| w.get(here.rel(d)).is_air();
        let axis = |d: Dir| d.id() / 2;
        let mut ways = Vec::new();
        for (d, a, b) in [(Dir::East, here.x, q.x), (Dir::Up, here.y, q.y), (Dir::South, here.z, q.z)] {
            let d = if a < b { d } else { d.opposite() };
            if a != b && not.is_none_or(|n| axis(n) != axis(d)) && free(d) {
                ways.push(d);
            }
        }
        let mut d = Dir::from_id(e.rng.next_int_bounded(6) as u8);
        if ways.is_empty() {
            for _ in 0..5 {
                if free(d) {
                    break;
                }
                d = Dir::from_id(e.rng.next_int_bounded(6) as u8);
            }
        } else {
            d = ways[e.rng.next_int_bounded(ways.len() as i32) as usize];
        }
        let (x, y, z) = d.offset();
        to = add(e.pos, [x as f64, y as f64, z as f64]);
        p.way = Some(d.id());
    }
    p.to = scale(unit(sub(to, e.pos)), 0.15);
    p.steps = 10 + e.rng.next_int_bounded(5) * 10;
    e.needs_sync = true;
}

/// A bullet that was hit bursts.
pub fn pop(e: &mut Entity, w: &mut World) {
    e.sound(w, sound::ENTITY_SHULKER_BULLET_HURT, 1.0, 1.0);
    w.particles(particle::CRIT, e.pos, 15, [0.2; 3], 0.0);
    e.removed = true;
    w.notice_at(vs_data::ids::game_event::ENTITY_DAMAGE, e.pos, e, None);
}

fn tick_seeker(e: &mut Entity, w: &mut World, s: &mut Shot) {
    if w.env.difficulty == 0 {
        e.removed = true;
        return;
    }
    let Some(mut p) = s.prey.take() else { return };
    let t = p.who.and_then(|u| w.entities.by_uuid(u));
    if t.is_none() {
        p.who = None;
    }
    if t.and_then(|t| w.entities.get(t)).is_some_and(|t| !t.is_dead() && !t.is_spectator()) {
        p.to = p.to.map(|v| (v * 1.025).clamp(-1.0, 1.0));
        e.vel = add(e.vel, scale(sub(p.to, e.vel), 0.2));
    } else if !e.flags.no_gravity {
        e.vel[1] -= 0.04;
    }
    let hit = find_hit(e, w, s);
    let old = e.pos;
    e.pos = add(e.pos, e.vel);
    let to = e.pos;
    e.touch_between(w, old, to);
    common(e, w, s);
    if let Some(h) = hit
        && !e.removed
        && !matches!(&h, Target::Entity(id, _) if deflected(e, w, s, *id))
        && strikes(e, w, &h)
    {
        match h {
            Target::Entity(id, at) => {
                landed(e, w, s, at, None);
                let by = Harm { kind: damage::MOB_PROJECTILE, direct: Some(e.id), by: s.owner, at: Some(e.pos), dir: Some([e.vel[0], e.vel[2]]), foe: None };
                w.with_entity(id, |w, o| {
                    if w.lending(e, |w| o.hurt(w, by, 4.0)) && o.living.is_some() {
                        crate::rare::because("attack", || o.add_effect(w, vs_data::ids::effect::LEVITATION, 200, 0));
                    }
                });
            }
            Target::Block(b) => {
                hit_block(e, w, s, &b);
                w.particles(particle::EXPLOSION, e.pos, 2, [0.2; 3], 0.0);
                e.sound(w, sound::ENTITY_SHULKER_BULLET_HIT, 1.0, 1.0);
            }
        }
        e.removed = true;
        w.notice_at(vs_data::ids::game_event::ENTITY_DAMAGE, e.pos, e, None);
        return;
    }
    face_motion(e);
    if let Some(id) = t {
        let along = p.way.map(Dir::from_id);
        if p.steps > 0 {
            p.steps -= 1;
            if p.steps == 0 {
                choose_way(e, w, &mut p, along, t);
            }
        }
        if let Some(d) = p.way.map(Dir::from_id) {
            let here = e.block();
            let there = w.entities.get(id).map_or(here, Entity::block);
            let level = match d {
                Dir::Down | Dir::Up => here.y == there.y,
                Dir::North | Dir::South => here.z == there.z,
                _ => here.x == there.x,
            };
            if level || w.get(here.rel(d)).sturdy(Dir::Up.id(), vs_data::Support::Full) {
                choose_way(e, w, &mut p, Some(d), t);
            }
        }
    }
    s.prey = Some(p);
}

/// A fireball or the like, flying on its own power.
pub fn fireball(w: &mut World, kind: u16, at: V3, d: V3, owner: Option<i32>, power: f32) -> i32 {
    let it = match kind {
        entity::WIND_CHARGE | entity::BREEZE_WIND_CHARGE | entity::WITHER_SKULL | entity::DRAGON_FIREBALL => Stack::EMPTY,
        _ => Stack::new(item::FIRE_CHARGE, 1),
    };
    let shot = Shot { owner, item: it, push: 0.1, power, ..Shot::default() };
    let mut e = Entity::new(w, kind, at, Body::Shot(Box::new(shot)));
    e.vel = scale(unit(d), 0.1);
    (e.yaw, e.pitch) = angles(e.vel);
    w.add_entity(e)
}

pub fn skull(w: &mut World, at: V3, d: V3, owner: i32, fierce: bool) {
    let shot = Shot { owner: Some(owner), push: 0.1, fierce, ..Shot::default() };
    let mut e = Entity::new(w, entity::WITHER_SKULL, at, Body::Shot(Box::new(shot)));
    e.vel = scale(unit(d), 0.1);
    (e.yaw, e.pitch) = angles(e.vel);
    w.add_entity(e);
}

// ---- bows ----

/// The ammunition a player has: its slot, or none for the endless arrow of creative players.
pub fn ammo(e: &mut Entity, rockets: bool) -> Option<(Option<usize>, Stack)> {
    let creative = e.creative();
    let inv = &e.p().inv;
    match rounds(inv, rockets).next() {
        Some(i) => Some((Some(i), inv.slots[i].clone())),
        None => creative.then(|| (None, Stack::new(item::ARROW, 1))),
    }
}

/// The slots that hold something to shoot with, the best first.
fn rounds(inv: &crate::inventory::Inventory, rockets: bool) -> impl Iterator<Item = usize> {
    let hands = [crate::inventory::OFF_HAND, inv.selected];
    let good = move |s: &Stack, held: bool| s.tag(ItemTag::Arrows) || held && rockets && s.is(item::FIREWORK_ROCKET);
    hands.into_iter().filter(move |i| good(&inv.slots[*i], true)).chain((0..inv.slots.len()).filter(move |i| good(&inv.slots[*i], false)))
}

/// The same with what plugins say about each of them.
pub fn ready(e: &mut Entity, w: &mut World, weapon: &Stack, rockets: bool) -> Option<(Option<usize>, Stack)> {
    if !rare::on(Rare::Ready) || e.player().is_none() {
        return ammo(e, rockets);
    }
    let all: Vec<usize> = rounds(&e.p().inv, rockets).collect();
    for (_, i) in all.iter().enumerate().filter(|(n, i)| !all[..*n].contains(i)) {
        let it = e.p().inv.slots[*i].clone();
        let ev = Event { data: rare::pack(std::slice::from_ref(&it)), ..rare::with_item(rare::some(), weapon) };
        if w.rare(Some(&mut *e), Rare::Ready, ev).is_some() {
            return Some((Some(*i), it));
        }
    }
    e.creative().then(|| (None, Stack::new(item::ARROW, 1)))
}

/// `ProjectileWeaponItem.draw`: takes ammunition, tripled by multishot. The flag marks arrows that are free.
fn draw(e: &mut Entity, w: &mut World, weapon: &Stack, rockets: bool, keep: bool) -> Vec<(Stack, bool)> {
    let Some((slot, it)) = ready(e, w, weapon, rockets) else { return Vec::new() };
    let free = keep || e.creative() || it.is(item::ARROW) && weapon.enchantment(Some(ENCHANTS.infinity)) > 0 || charms::any() && charms::change(w, What::Ammo, weapon, 1.0, Around::default()) < 1.0;
    if let (Some(i), false) = (slot, free) {
        e.p().inv.slots[i].shrink(1);
    }
    let n = if weapon.enchantment(Some(ENCHANTS.multishot)) > 0 { 3 } else { 1 };
    let n = charms::change(w, What::Shots, weapon, n as f32, Around::of(e)).max(0.0) as i32;
    (0..n).map(|i| (it.with_count(1), free || i > 0)).collect()
}

pub fn release_bow(e: &mut Entity, w: &mut World, off: bool, held: i32) {
    if e.player().is_none() || ammo(e, false).is_none() {
        return;
    }
    let t = held as f32 / 20.0;
    let pow = ((t * t + t * 2.0) / 3.0).min(1.0);
    if pow < 0.1 {
        return;
    }
    let bow = e.p().inv.hand(off).clone();
    if !allowed(e, w, &bow) {
        return;
    }
    let shots = draw(e, w, &bow, false, false);
    volley_of(e, w, off, shots, pow * 3.0, pow == 1.0, false);
    e.count(Stat::used(bow.item), 1);
    let pitch = 1.0 / (w.rng.next_float() * 0.4 + 1.2) + pow * 0.5;
    w.sound_at(None, e.pos, sound::ENTITY_ARROW_SHOOT, Source::Players, 1.0, pitch);
}

/// What a crossbow is loaded with.
pub fn loaded(it: &Stack) -> Vec<Stack> {
    match it.get(component::CHARGED_PROJECTILES) {
        Some(Value::Items(l)) => l.iter().filter(|s| !s.is_empty()).cloned().collect(),
        _ => Vec::new(),
    }
}

pub fn load_crossbow(e: &mut Entity, w: &mut World, off: bool, held: i32) {
    let bow = e.gear(if off { Gear::OffHand } else { Gear::Hand }).clone();
    let quick = bow.enchantment(Some(ENCHANTS.quick_charge));
    let full = (charms::change(w, What::Loading, &bow, 1.25 - 0.25 * quick as f32, Around::default()) * 20.0).floor().max(1.0) as i32;
    let sounds = match quick {
        1 => [sound::ITEM_CROSSBOW_QUICK_CHARGE_1; 2],
        2 => [sound::ITEM_CROSSBOW_QUICK_CHARGE_2; 2],
        3.. => [sound::ITEM_CROSSBOW_QUICK_CHARGE_3; 2],
        _ => [sound::ITEM_CROSSBOW_LOADING_START, sound::ITEM_CROSSBOW_LOADING_MIDDLE],
    };
    let passed = |part: f32| held as f32 / full as f32 >= part && ((held - 1) as f32 / full as f32) < part;
    if passed(0.2) {
        w.sound_at(None, e.pos, sounds[0], Source::Players, 0.5, 1.0);
    }
    if passed(0.5) && quick == 0 {
        w.sound_at(None, e.pos, sounds[1], Source::Players, 0.5, 1.0);
    }
    if held < full || !loaded(&bow).is_empty() {
        return;
    }
    let mut keep = false;
    if rare::on(Rare::Load) {
        let ev = Event { number: 1.0, screen: crate::plugins::hand(off), ..rare::with_item(rare::about(e), &bow) };
        match w.rare(Some(&mut *e), Rare::Load, ev) {
            Some(ev) => keep = ev.number == 0.0,
            None => return,
        }
    }
    let shots = if e.player().is_some() { draw(e, w, &bow, true, keep) } else { vec![(Stack::new(item::ARROW, 1), true)] };
    if shots.is_empty() {
        return;
    }
    let list = shots.into_iter().map(|(mut s, free)| {
        if free {
            s.set(component::INTANGIBLE_PROJECTILE, Value::Raw(Default::default()));
        }
        s
    });
    let list = list.collect();
    if let Some(s) = e.gear_mut(if off { Gear::OffHand } else { Gear::Hand }) {
        s.set(component::CHARGED_PROJECTILES, Value::Items(list));
    }
    let pitch = 1.0 / (w.rng.next_float() * 0.5 + 1.0) + 0.2;
    w.sound_at(None, e.pos, sound::ITEM_CROSSBOW_LOADING_END, e.sound_source(), 1.0, pitch);
}

/// Fires what a crossbow holds.
pub fn volley(e: &mut Entity, w: &mut World, off: bool, shots: Vec<Stack>, power: f32, crit: bool, crossbow: bool) {
    let shots = shots.into_iter().map(|mut s| {
        let free = s.get(component::INTANGIBLE_PROJECTILE).is_some();
        s.unset(component::INTANGIBLE_PROJECTILE);
        (s, free)
    });
    let shots = shots.collect();
    volley_of(e, w, off, shots, power, crit, crossbow);
}

fn volley_of(e: &mut Entity, w: &mut World, off: bool, shots: Vec<(Stack, bool)>, power: f32, crit: bool, crossbow: bool) {
    let g = if off { Gear::OffHand } else { Gear::Hand };
    let weapon = e.gear(g).clone();
    let n = shots.len();
    let wide = if charms::any() { charms::change(w, What::Spread, &weapon, if weapon.enchantment(Some(ENCHANTS.multishot)) > 0 { 10.0 } else { 0.0 }, Around::of(e)).max(0.0) } else { 10.0 };
    let step = if n <= 1 { 0.0 } else { 2.0 * wide / (n - 1) as f32 };
    let start = (n + 1) as f32 % 2.0 * step / 2.0;
    let mut side = 1.0;
    for (i, (it, free)) in shots.into_iter().enumerate() {
        let angle = start + side * i.div_ceil(2) as f32 * step;
        side = -side;
        if it.is(item::FIREWORK_ROCKET) {
            let at = [e.pos[0], e.pos[1] + e.eye as f64 - 0.15f32 as f64, e.pos[2]];
            let id = firework(w, at, &it, Some(e.id), false, true);
            if let Some(s) = w.entities.get_mut(id) {
                aim(s, super::look_vector(e.yaw + angle, e.pitch), power, 1.0);
            }
        } else {
            arrow(e, w, &it, free, &weapon, power, 1.0, angle, crit, crossbow);
        }
        if crossbow {
            let pitch = if i == 0 { 1.0 } else { 1.0 / (e.rng.next_float() * 0.5 + 1.8) + if i % 2 == 1 { 0.63 } else { 0.43 } };
            w.sound_at(None, e.pos, sound::ITEM_CROSSBOW_SHOOT, e.sound_source(), 1.0, pitch);
        }
        e.wear_down(w, g, if it.is(item::FIREWORK_ROCKET) { 3 } else { 1 });
        if e.gear(g).is_empty() {
            break;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn arrow(e: &mut Entity, w: &mut World, it: &Stack, free: bool, weapon: &Stack, power: f32, spread: f32, angle: f32, crit: bool, crossbow: bool) {
    let at = [e.pos[0], e.pos[1] + e.eye as f64 - 0.1f32 as f64, e.pos[2]];
    let mut a = make(w, at, it, Some(e.id));
    let player = e.player().is_some();
    arm(&mut a, weapon, free, player);
    if let Body::Shot(s) = &mut a.body {
        s.crit = crit;
        s.from_crossbow = crossbow;
        s.pierce = charms::change(w, What::Pierce, weapon, s.pierce as f32, Around::default()).clamp(0.0, 127.0) as u8;
    }
    aim_like(&mut a, e, e.yaw + angle, 0.0, power, spread);
    charms::flies(w, &a, Some(e.id), weapon, None);
    w.add_entity(a);
}

/// Passes the weapon's enchantments on to an arrow.
pub fn arm(a: &mut Entity, weapon: &Stack, free: bool, player: bool) {
    if weapon.enchantment(Some(ENCHANTS.flame)) > 0 {
        a.ignite(2000);
    }
    if let Body::Shot(s) = &mut a.body {
        s.pierce = weapon.enchantment(Some(ENCHANTS.piercing)) as u8;
        s.weapon = Some(weapon.clone());
        s.pickup = if free { Pickup::Creative } else if player { Pickup::Anyone } else { Pickup::Nobody };
    }
}

pub fn release_trident(e: &mut Entity, w: &mut World, off: bool, held: i32) {
    if held < 10 || e.player().is_none() {
        return;
    }
    let g = if off { Gear::OffHand } else { Gear::Hand };
    let it = e.gear(g).clone();
    let spin = it.enchantment(Some(ENCHANTS.riptide));
    if spin > 0 && (!(e.in_water() || e.in_rain(w)) || e.vehicle.is_some()) || it.damage() >= it.max_damage() - 1 {
        return;
    }
    if spin == 0 && !allowed(e, w, &it) {
        return;
    }
    e.count(Stat::used(it.item), 1);
    e.wear_down(w, g, 1);
    if spin == 0 {
        let it = e.gear(g).clone();
        let mut t = make(w, [e.pos[0], e.pos[1] + e.eye as f64 - 0.1f32 as f64, e.pos[2]], &it, Some(e.id));
        let creative = e.creative();
        if let Body::Shot(s) = &mut t.body {
            s.damage = 8.0;
            s.loyalty = charms::change(w, What::Loyalty, &it, it.enchantment(Some(ENCHANTS.loyalty)) as f32, Around::of(e)).clamp(0.0, 127.0) as i32;
            s.pickup = if creative { Pickup::Creative } else { Pickup::Anyone };
            s.weapon = Some(it);
        }
        aim_like(&mut t, e, e.yaw, 0.0, 2.5, 1.0);
        charms::flies(w, &t, Some(e.id), e.gear(g), None);
        w.sound_at(None, t.pos, sound::ITEM_TRIDENT_THROW, Source::Players, 1.0, 1.0);
        w.add_entity(t);
        if !creative && let Some(s) = e.gear_mut(g) {
            s.shrink(1);
        }
        return;
    }
    // The client moves by itself; the server only has to expect it.
    let by = scale(e.look(), 1.5 + 0.75 * spin as f64);
    if !w.rare_ok(Some(&mut *e), Rare::Riptide, |_, _| rare::with_item(Event { to: Some(rare::vector(by)), ..rare::some() }, &it)) {
        return;
    }
    e.vel = add(e.vel, by);
    let snd = [sound::ITEM_TRIDENT_RIPTIDE_1, sound::ITEM_TRIDENT_RIPTIDE_2, sound::ITEM_TRIDENT_RIPTIDE_3][(spin - 1).clamp(0, 2) as usize];
    w.sound_at(None, e.pos, snd, Source::Players, 1.0, 1.0);
}

/// The sound of a goat horn.
pub fn horn_sound(it: &Stack) -> u16 {
    const ORDER: [&str; 8] = ["ponder", "sing", "seek", "feel", "admire", "call", "yearn", "dream"];
    let id = match it.get(component::INSTRUMENT) {
        Some(Value::Raw(b)) => Reader::new(b).varint().unwrap_or(0) as usize,
        _ => 0,
    };
    // Zero would stand for a horn described in full.
    let name = id.checked_sub(1).and_then(|i| vs_data::data().entries("instrument").get(i));
    let n = name.and_then(|n| ORDER.iter().position(|o| n.starts_with(o))).unwrap_or(0) as u16;
    sound::ITEM_GOAT_HORN_SOUND_0 + n
}

// ---- fireworks ----

/// Flight duration and number of explosions of a rocket.
fn rocket(it: &Stack) -> (i32, i32) {
    match it.get(component::FIREWORKS) {
        Some(Value::Raw(b)) => {
            let mut r = Reader::new(b);
            (r.varint().unwrap_or(1), r.varint().unwrap_or(0))
        }
        _ => (1, 0),
    }
}

/// Launches a rocket. `pulls` ties it to its gliding owner.
pub fn firework(w: &mut World, at: V3, it: &Stack, owner: Option<i32>, pulls: bool, aimed: bool) -> i32 {
    let shot = Shot { owner, item: it.with_count(1), pulls: pulls.then_some(owner).flatten(), aimed, ..Shot::default() };
    let mut e = Entity::new(w, entity::FIREWORK_ROCKET, at, Body::Shot(Box::new(shot)));
    let side = [triangle(&mut e, 0.0, 0.002297), triangle(&mut e, 0.0, 0.002297)];
    e.vel = [side[0], 0.05, side[1]];
    let time = 10 * (1 + rocket(it).0) + e.rng.next_int_bounded(6) + e.rng.next_int_bounded(7);
    if let Body::Shot(s) = &mut e.body {
        s.lifetime = time;
    }
    w.add_entity(e)
}

fn tick_firework(e: &mut Entity, w: &mut World, s: &mut Shot) {
    common(e, w, s);
    let hit;
    if let Some(id) = s.pulls {
        let mut place = None;
        if let Some(o) = w.entities.get_mut(id) {
            if o.flags.gliding {
                let (l, v) = (o.look(), o.vel);
                o.vel = std::array::from_fn(|i| v[i] + l[i] * 0.1 + (l[i] * 1.5 - v[i]) * 0.5);
            }
            place = Some((o.pos, o.vel));
        }
        if let Some((p, v)) = place {
            (e.pos, e.vel) = (p, v);
        }
        hit = find_hit(e, w, s);
    } else {
        if !s.aimed {
            let f = if e.hit_wall { 1.0 } else { 1.15 };
            e.vel = [e.vel[0] * f, e.vel[1] + 0.04, e.vel[2] * f];
        }
        let v = e.vel;
        hit = find_hit(e, w, s);
        e.travel(w, Mover::Own, v);
        e.touch_blocks(w);
        e.vel = v;
    }
    let bursts = rocket(&s.item).1;
    match hit {
        Some(Target::Entity(_, _)) => burst(e, w, s, bursts),
        Some(Target::Block(h)) => {
            if bursts > 0 {
                burst(e, w, s, bursts);
            }
            hit_block(e, w, s, &h);
        }
        None => {}
    }
    face_motion(e);
    if s.life == 0 {
        w.sound_at(None, e.pos, sound::ENTITY_FIREWORK_ROCKET_LAUNCH, Source::Ambient, 3.0, 1.0);
    }
    s.life += 1;
    if s.life > s.lifetime && !e.removed {
        burst(e, w, s, bursts);
    }
}

fn burst(e: &mut Entity, w: &mut World, s: &Shot, n: i32) {
    if !w.rare_ok(Some(&mut *e), Rare::Firework, |_, e| e.map_or_else(rare::some, rare::about)) {
        e.removed = true;
        return;
    }
    e.event(w, 17);
    w.notice_from(vs_data::ids::game_event::EXPLODE, e.pos, s.owner);
    e.removed = true;
    if n <= 0 {
        return;
    }
    let most = 5.0 + n as f32 * 2.0;
    let by = Harm { kind: damage::FIREWORKS, direct: Some(e.id), by: s.owner, at: Some(e.pos), dir: None, foe: None };
    if let Some(id) = s.pulls {
        w.with_entity(id, |w, o| w.lending(e, |w| o.hurt(w, by, most)));
    }
    let at = e.pos;
    for id in w.entities.find(&grow(e.aabb(), 5.0), |o| o.living.is_some()) {
        let Some(o) = w.entities.get(id) else { continue };
        let far = dist2(at, o.pos);
        let seen = [0.0, 0.5].iter().any(|h| {
            let to = [o.pos[0], o.pos[1] + o.height as f64 * h, o.pos[2]];
            w.trace(at, to, Aim::Solid, Mover3::NOBODY).is_none()
        });
        if Some(id) != s.pulls && far <= 25.0 && seen {
            let n = most * ((5.0 - far.sqrt()) / 5.0).sqrt() as f32;
            w.with_entity(id, |w, o| w.lending(e, |w| o.hurt(w, by, n)));
        }
    }
}

// ---- flying ----

/// What a shot runs into.
enum Target {
    Entity(i32, V3),
    Block(Hit),
}

fn hittable(o: &Entity) -> bool {
    let solid = o.living.is_some() && !o.is_dead() || matches!(o.body, Body::Vehicle(_)) || o.tag(EntityTag::RedirectableProjectile);
    solid && !o.removed && !o.is_spectator() && !o.is_marker()
}

fn may_hit(e: &Entity, w: &World, s: &Shot, o: &Entity) -> bool {
    if o.id == e.id || !hittable(o) || s.pierced.contains(&o.id) {
        return false;
    }
    match s.owner.and_then(|i| w.entities.get(i)) {
        Some(by) if !s.left_owner => o.id != by.id && w.bottom(by) != w.bottom(o),
        Some(by) if by.player().is_some() && o.player().is_some() => w.env.rules.pvp && !w.spares(by, o) || o.id == by.id,
        _ => true,
    }
}

fn on_way(b: Aabb, a: V3, z: V3) -> Option<V3> {
    clip(std::iter::once(b), a, z).map(|(t, ..)| add(a, scale(sub(z, a), t)))
}

/// Entities between two points, with the place where each is hit.
fn in_way(e: &Entity, w: &World, s: &Shot, a: V3, z: V3) -> Vec<(i32, V3)> {
    let margin = ((e.ticks - 2) as f32 / 20.0).clamp(0.0, 0.3) as f64;
    let mut out = Vec::new();
    w.entities.visit(&grow(expand(e.aabb(), e.vel), 1.0), |o| {
        if o.kind != entity::ENDER_DRAGON && may_hit(e, w, s, o) && let Some(p) = on_way(grow(o.aabb(), margin), a, z) {
            out.push((o.id, p));
        }
        true
    });
    for o in w.entities.dragons.iter().filter_map(|d| w.entities.get(*d)) {
        if may_hit(e, w, s, o) && let Some(p) = dragon::met(o, margin, a, z) {
            out.push((o.id, p));
        }
    }
    out
}

/// `getHitResultOnMoveVector`.
fn find_hit(e: &Entity, w: &World, s: &Shot) -> Option<Target> {
    let a = e.pos;
    let mut z = add(a, e.vel);
    let wall = w.trace_within(a, z, Aim::Solid, Mover3::of(e));
    if let Some(h) = &wall {
        z = h.at;
    }
    let near = in_way(e, w, s, a, z).into_iter().min_by(|x, y| dist2(a, x.1).total_cmp(&dist2(a, y.1)));
    near.map(|(i, p)| Target::Entity(i, p)).or(wall.map(Target::Block))
}

/// The part of the tick that all shots share. What is thrown has already flown a bit
/// when it is heard to be shot.
fn common(e: &mut Entity, w: &mut World, s: &mut Shot) {
    if e.first_tick && let Some(o) = s.owner.and_then(|o| w.entities.get(o)) {
        let c = crate::sculk::Cause::of(o, w);
        w.tell(vs_data::ids::game_event::PROJECTILE_SHOOT, e.pos, c);
    }
    leave_owner(e, w, s);
    e.base_tick(w);
}

fn leave_owner(e: &Entity, w: &World, s: &mut Shot) {
    if !s.left_owner {
        let area = grow(expand(e.aabb(), e.vel), 1.0);
        let near = |o: &Entity| crate::geo::overlap(&area, &o.aabb());
        s.left_owner = !s.owner.and_then(|o| w.entities.get(o)).is_some_and(|o| {
            if o.vehicle.is_none() && o.riders.is_empty() {
                return near(o);
            }
            let mut all = vec![w.bottom(o)];
            while let Some(i) = all.pop() {
                let Some(x) = (if i == o.id { Some(o) } else { w.entities.get(i) }) else { continue };
                if near(x) {
                    return true;
                }
                all.extend(&x.riders);
            }
            false
        });
    }
}

/// Lets it hit somebody at once, wherever that is, because a plugin wants it.
pub fn hit_now(e: &mut Entity, w: &mut World, id: i32) {
    let at = e.pos;
    let Body::Shot(b) = &mut e.body else { return };
    let mut s = std::mem::take(b);
    match e.kind {
        entity::ARROW | entity::SPECTRAL_ARROW | entity::TRIDENT => {
            if !deflected(e, w, &mut s, id) && strikes(e, w, &Target::Entity(id, at)) {
                landed(e, w, &s, at, None);
                if e.kind == entity::TRIDENT { trident_hits(e, w, &mut s, id) } else { arrow_hits(e, w, &mut s, id) }
            }
        }
        entity::FISHING_BOBBER | entity::SHULKER_BULLET | entity::FIREWORK_ROCKET => {}
        _ if s.push > 0.0 || e.kind == entity::WIND_CHARGE => fireball_hits(e, w, &mut s, Target::Entity(id, at)),
        _ => thrown_hit(e, w, &mut s, Target::Entity(id, at), at),
    }
    if let Body::Shot(b) = &mut e.body {
        *b = s;
    }
}

pub fn tick(e: &mut Entity, w: &mut World) {
    // The shot is worked on beside its entity, and put back afterwards.
    let Body::Shot(b) = &mut e.body else { return };
    let mut s = std::mem::take(b);
    w.flies = Some((e.id, e.kind));
    match e.kind {
        entity::ARROW | entity::SPECTRAL_ARROW => tick_arrow(e, w, &mut s),
        entity::TRIDENT => {
            if come_back(e, w, &mut s) {
                tick_arrow(e, w, &mut s);
            }
        }
        entity::FIREWORK_ROCKET => tick_firework(e, w, &mut s),
        entity::FISHING_BOBBER => tick_hook(e, w, &mut s),
        entity::SHULKER_BULLET => tick_seeker(e, w, &mut s),
        _ if s.push > 0.0 || e.kind == entity::WIND_CHARGE => tick_fireball(e, w, &mut s),
        _ => tick_thrown(e, w, &mut s),
    }
    w.flies = None;
    if let Body::Shot(b) = &mut e.body {
        *b = s;
    }
}

fn tick_thrown(e: &mut Entity, w: &mut World, s: &mut Shot) {
    let weight = match e.kind {
        entity::EXPERIENCE_BOTTLE => 0.07,
        entity::SPLASH_POTION | entity::LINGERING_POTION => 0.05,
        _ => 0.03,
    };
    e.vel[1] -= if e.flags.no_gravity { 0.0 } else { weight };
    e.vel = scale(e.vel, if e.in_water() { 0.8f32 } else { 0.99 } as f64);
    let hit = find_hit(e, w, s);
    let old = e.pos;
    e.pos = match &hit {
        Some(Target::Entity(_, p)) => *p,
        Some(Target::Block(h)) => h.at,
        None => add(e.pos, e.vel),
    };
    face_motion(e);
    let to = e.pos;
    e.touch_between(w, old, to);
    common(e, w, s);
    if let (Some(h), false) = (hit, e.removed) {
        thrown_hit(e, w, s, h, old);
    }
}

/// Something thrown at a fireball sends it where the thrower looks.
fn bat(_e: &Entity, w: &mut World, s: &Shot, id: i32) {
    if !w.entities.get(id).is_some_and(|o| o.tag(EntityTag::RedirectableProjectile)) {
        return;
    }
    if let Some(d) = s.owner.and_then(|o| w.entities.get(o)).map(Entity::look) {
        w.with_entity(id, |_, o| redirect(o, d, s.owner));
    }
}

fn thrown_hit(e: &mut Entity, w: &mut World, s: &mut Shot, h: Target, old: V3) {
    if matches!(&h, Target::Entity(id, _) if deflected(e, w, s, *id)) {
        return;
    }
    if !strikes(e, w, &h) {
        return;
    }
    let by = Harm { kind: damage::THROWN, direct: Some(e.id), by: s.owner, at: Some(e.pos), dir: Some([e.vel[0], e.vel[2]]), foe: None };
    match &h {
        Target::Entity(id, at) => {
            landed(e, w, s, *at, None);
            bat(e, w, s, *id);
            if matches!(e.kind, entity::SNOWBALL | entity::EGG | entity::ENDER_PEARL) {
                let snow = e.kind == entity::SNOWBALL;
                w.pelts = snow;
                w.with_entity(*id, |w, o| w.lending(e, |w| o.hurt(w, by, if snow && o.kind == entity::BLAZE { 3.0 } else { 0.0 })));
                w.pelts = false;
            }
        }
        Target::Block(b) => hit_block(e, w, s, b),
    }
    if e.kind == entity::ICE_BALL {
        if let Target::Entity(id, _) = &h {
            let n = (len(e.vel) as f32 * 1.3).ceil().max(0.0);
            w.with_entity(*id, |w, o| {
                if w.lending(e, |w| o.hurt(w, by, n)) && n > 0.0 && o.living.is_some() {
                    crate::combat::thorns_afar(w, o, s.owner, &by, e, None);
                }
            });
        }
        e.event(w, 3);
        if !e.flags.silent {
            let pitch = 0.4 / (w.rng.next_float() * 0.4 + 0.8);
            let p = match &h {
                Target::Entity(_, p) => *p,
                Target::Block(b) => b.at,
            };
            w.sound_at(None, p, sound::ENTITY_ICE_BALL_BREAK, crate::update::Source::Neutral, 0.5, pitch);
        }
    }
    let at = block_at(e.pos);
    match e.kind {
        entity::EGG => {
            let mut n = if e.rng.next_int_bounded(8) != 0 {
                0
            } else if e.rng.next_int_bounded(32) == 0 {
                4
            } else {
                1
            };
            let mut kind = entity::CHICKEN;
            if rare::on(Rare::Egg) {
                let ev = Event { by: rare::who(w, s.owner), number: n as f64, list: vec!["chicken".into()], ..rare::about(e) };
                match w.rare(Some(e), Rare::Egg, ev) {
                    Some(ev) => {
                        n = (ev.number as i32).clamp(0, 127);
                        kind = ev.list.first().and_then(|k| vs_data::data().entity_id(k)).unwrap_or(kind);
                    }
                    None => n = 0,
                }
            }
            if n > 0 {
                for _ in 0..n {
                    super::mob::hatch(w, kind, e.pos, e.yaw, &s.item);
                }
            }
            e.event(w, 3);
        }
        entity::SNOWBALL => e.event(w, 3),
        entity::EXPERIENCE_BOTTLE => {
            w.level_event(None, 2002, at, -13083194);
            w.level_event(None, 1053, at, 0);
            let mut n = 3 + e.rng.next_int_bounded(5) + e.rng.next_int_bounded(5);
            if rare::on(Rare::Bottle) {
                let ev = Event { number: n as f64, ..rare::about(e) };
                n = w.rare(Some(e), Rare::Bottle, ev).map_or(0, |ev| ev.number as i32);
            }
            w.spawn_experience(e.pos, n);
        }
        entity::ENDER_PEARL => {
            for _ in 0..32 {
                e.rng.next_double();
            }
            if let Some(id) = s.owner {
                let cool = e.portal_wait > 0;
                if w.with_entity(id, |w, o| pearl(o, w, old, cool)).is_none() {
                    w.landed.push((id, old, cool));
                }
            }
        }
        entity::SPLASH_POTION | entity::LINGERING_POTION => {
            let face = match &h {
                Target::Block(b) => Some((b.block, b.face)),
                _ => None,
            };
            splash(e, w, s, face);
        }
        _ => {}
    }
    e.removed = true;
}

/// Whether an ender pearl can move somebody.
pub(crate) fn can_follow(o: &Entity) -> bool {
    !o.is_dead() && o.living.as_ref().is_none_or(|l| l.sleeping.is_none())
}

/// Sometimes an endermite comes along, where the thrower was.
pub(crate) fn stowaway(w: &mut World, at: V3, yaw: f32) {
    if w.rng.next_float() < 0.05 && w.env.rules.monsters() && w.env.difficulty > 0 {
        super::mob::hatch(w, entity::ENDERMITE, at, yaw, &Stack::EMPTY);
    }
}

pub(crate) fn pearl(o: &mut Entity, w: &mut World, to: V3, cool: bool) {
    if !can_follow(o) {
        return;
    }
    let Some(to) = crate::plugins::way(o, w, to, "pearl") else { return };
    stowaway(w, o.pos, o.yaw);
    if cool {
        o.portal_wait = o.portal_delay(w);
    }
    if o.vehicle.is_some() {
        w.dismount(o);
    }
    let (yaw, pitch) = (o.yaw, o.pitch);
    o.teleport(to, yaw, pitch);
    after_pearl(o, w, to);
}

pub(crate) fn after_pearl(o: &mut Entity, w: &mut World, to: V3) {
    o.fall = 0.0;
    o.hurt(w, Harm::plain(damage::ENDER_PEARL), 5.0);
    w.sound_at(None, to, sound::ENTITY_PLAYER_TELEPORT, Source::Players, 1.0, 1.0);
}

/// Splash and lingering potions break.
fn splash(e: &mut Entity, w: &mut World, s: &Shot, face: Option<(BlockPos, Dir)>) {
    let list = contents(&s.item);
    let water = s.item.potion() == Some(crate::interact::WATER);
    let at = block_at(e.pos);
    if water {
        if let Some((p, d)) = face {
            let q = p.rel(d);
            for p in [q, p].into_iter().chain(Dir::HORIZONTAL.map(|d| q.rel(d))) {
                douse(w, p);
            }
        }
        for id in w.entities.find(&crate::geo::inflate(e.aabb(), [4.0, 2.0, 4.0]), |o| o.living.is_some()) {
            let near = w.entities.get(id).is_some_and(|o| dist2(o.pos, e.pos) < 16.0);
            let by = Harm { kind: damage::INDIRECT_MAGIC, direct: Some(e.id), by: s.owner, at: None, dir: None, foe: None };
            if near {
                w.with_entity(id, |w, o| {
                    if o.kind == entity::ENDERMAN {
                        super::ai::grudge::splashed(o, w, by, true);
                    } else if matches!(o.kind, entity::BLAZE | entity::STRIDER | entity::SNOW_GOLEM) {
                        w.lending(e, |w| o.hurt(w, by, 1.0));
                    }
                    o.clear_fire();
                });
            }
        }
    }
    if e.kind == entity::LINGERING_POTION && !list.is_empty() {
        cloud(w, e.pos, &s.item, s.owner);
    } else if !list.is_empty() {
        let b = e.aabb();
        for id in w.entities.find(&crate::geo::inflate(b, [4.0, 2.0, 4.0]), |o| o.living.is_some() && !o.is_dead()) {
            let Some(o) = w.entities.get(id) else { continue };
            let far = gap(&b, &grow(o.aabb(), 0.3));
            if far >= 16.0 {
                continue;
            }
            let part = 1.0 - far.sqrt() / 4.0;
            let by = Harm { kind: damage::INDIRECT_MAGIC, direct: Some(e.id), by: s.owner, at: None, dir: None, foe: None };
            w.with_entity(id, |w, o| {
                for x in &list {
                    let time = if x.time > 1 { (part * x.time as f64 + 0.5) as i32 } else { x.time };
                    if o.kind == entity::ENDERMAN && x.kind == vs_data::ids::effect::INSTANT_DAMAGE {
                        super::ai::grudge::splashed(o, w, by, false);
                    } else if x.time == 1 || time > 20 {
                        crate::rare::because("potion_splash", || apply(o, w, Effect { time, ..*x }, part, Some(by)));
                    }
                }
            });
        }
    }
    let instant = list.iter().any(|x| x.time == 1);
    w.level_event(None, if instant { 2007 } else { 2002 }, at, colour(&list) & 0xFFFFFF);
}

/// Squared distance between two boxes.
fn gap(a: &Aabb, b: &Aabb) -> f64 {
    (0..3).map(|i| (a[i] - b[i + 3]).max(b[i] - a[i + 3]).max(0.0).powi(2)).sum()
}

fn douse(w: &mut World, p: BlockPos) {
    let s = w.get(p);
    if s.tag(BlockTag::Fire) {
        w.destroy(p, false);
    } else if s.on(Prop::Lit) && matches!(s.kind(), Kind::CandleBlock | Kind::CandleCakeBlock) {
        click::put_out(w, s, p, None);
    } else if s.on(Prop::Lit) && s.kind() == Kind::CampfireBlock {
        w.level_event(None, 1009, p, 0);
        w.set_all(p, s.with_bool(Prop::Lit, false));
    }
}

/// Whether plugins let it hit that. If not, it flies on.
fn strikes(e: &mut Entity, w: &mut World, h: &Target) -> bool {
    if !w.heeds(On::Hit) {
        return true;
    }
    match h {
        Target::Entity(id, _) => struck(e, w, Some(*id), None),
        Target::Block(b) => struck(e, w, None, Some((b.block, b.face))),
    }
}

fn struck(e: &mut Entity, w: &mut World, who: Option<i32>, at: Option<(BlockPos, Dir)>) -> bool {
    let by = who.and_then(|i| w.entities.get(i)).map(crate::plugins::being);
    let block = at.and_then(|(p, _)| crate::plugins::block(w, p, w.get(p)));
    let ev = Event { target: Some(crate::plugins::being(e)), by, block, text: at.map_or(String::new(), |a| a.1.name().into()), ..crate::plugins::event(On::Hit) };
    match crate::plugins::ask(Some(&mut *e), w, ev) {
        Ok(_) => true,
        Err(why) => {
            // A potion that does nothing is gone all the same.
            e.removed |= why == "spent";
            false
        }
    }
}

/// Something thrown or shot hits something.
fn landed(e: &Entity, w: &mut World, s: &Shot, at: V3, on: Option<State>) {
    let c = crate::sculk::Cause::shot(e, s.owner, w);
    w.tell(vs_data::ids::game_event::PROJECTILE_LAND, at, on.map_or(c, |b| c.on(b)));
}

/// `Projectile.onHitBlock`: how blocks react to being hit.
fn hit_block(e: &mut Entity, w: &mut World, s: &Shot, h: &Hit) {
    let p = h.block;
    let b = w.get(p);
    landed(e, w, s, p.center(), Some(b));
    if charms::any() {
        let from = if e.kind == entity::TRIDENT { Some(&s.item) } else { s.weapon.as_ref() };
        from.into_iter().for_each(|f| charms::flies(w, e, s.owner, f, Some((h.at, b))));
    }
    let hot = e.fire > 0;
    let breaks = w.env.rules.shots_break
        && e.tag(EntityTag::ImpactProjectiles)
        && s.owner.and_then(|o| w.entities.get(o)).is_none_or(|o| match o.player() {
            Some(p) => p.mode != crate::player::Mode::Adventure,
            None => w.env.rules.mob_griefing,
        });
    match b.kind() {
        Kind::CandleBlock | Kind::CandleCakeBlock | Kind::CampfireBlock if hot && crate::interact::light(b) => {
            w.set(p, b.with_bool(Prop::Lit, true), flag::ALL | 8);
        }
        Kind::AmethystBlock | Kind::BuddingAmethystBlock | Kind::AmethystClusterBlock => {
            let pitch = 0.5 + w.rng.next_float() * 1.2;
            w.sound(None, p, sound::BLOCK_AMETHYST_BLOCK_CHIME, 1.0, pitch);
        }
        Kind::BellBlock => _ = click::ring_if_hit(w, b, h),
        Kind::BigDripleafBlock => crate::blocks::contact::tilt(w, b, p, vs_data::ids::val::FULL),
        Kind::ChorusFlowerBlock if breaks => _ = w.destroy(p, true),
        Kind::DecoratedPotBlock if breaks => {
            w.set(p, b.with_bool(Prop::Cracked, true), flag::KEEP_CONTENTS | 4);
            w.destroy(p, true);
        }
        Kind::PointedDripstoneBlock | Kind::SulfurSpikeBlock | Kind::IcicleBlock if breaks && e.kind == entity::TRIDENT && len(e.vel) > 0.6 => _ = w.destroy(p, true),
        Kind::TargetBlock => {
            let power = crate::blocks::redstone::target_hit(e, w, b, p, h.at, h.face, s.is_arrow());
            if let Some(o) = s.owner {
                w.count(o, Stat::general(custom_stat::TARGET_HIT), 1);
                w.feat(o, Feat::Target(Snap::thing(e.kind, e.pos), power as i32));
            }
        }
        Kind::TntBlock if hot => {
            if w.prime(p, s.owner) {
                w.remove(p, false);
            }
        }
        _ => {}
    }
}

/// The explosion of fireballs, skulls and wind charges.
fn bursts(e: &mut Entity, w: &mut World, s: &Shot, at: V3) {
    let blast = Blast { at, source: Some(e.id), side: Some(e.uuid), cause: Some(e.kind), owner: s.owner, breaks: w.griefing(e.block()), decay: w.env.rules.mob_decay, ..Blast::default() };
    let blast = match e.kind {
        entity::FIREBALL => Blast { power: s.power, fire: w.griefing(e.block()) && e.sets_fire(true), ..blast },
        entity::WITHER_SKULL => Blast { power: if s.power > 0.0 { s.power } else { 1.0 }, fierce: s.fierce, fire: e.sets_fire(false), ..blast },
        entity::WIND_CHARGE => Blast { power: 1.2, wind: Some(1.22), breaks: true, ..blast },
        entity::BREEZE_WIND_CHARGE => Blast { power: 3.0, wind: Some(1.0), breaks: w.env.rules.mob_griefing, ..blast },
        _ => return,
    };
    w.lending(e, |w| w.explode(&blast));
}

fn tick_fireball(e: &mut Entity, w: &mut World, s: &mut Shot) {
    let wind = matches!(e.kind, entity::WIND_CHARGE | entity::BREEZE_WIND_CHARGE);
    let drag = if wind { 1.0 } else if s.fierce { 0.73f32 as f64 } else if e.in_water() { 0.8f32 as f64 } else { 0.95f32 as f64 };
    e.vel = scale(add(e.vel, scale(unit(e.vel), if wind { 0.0 } else { s.push })), drag);
    if !w.loaded(e.block()) {
        e.removed = true;
        return;
    }
    if e.block().y > w.high() - 1 + 30 {
        // Too high up. What explodes does so there.
        bursts(e, w, s, e.pos);
        e.removed = true;
        return;
    }
    let hit = find_hit(e, w, s);
    let old = e.pos;
    e.pos = match &hit {
        Some(Target::Entity(_, p)) => *p,
        Some(Target::Block(h)) => h.at,
        None => add(e.pos, e.vel),
    };
    face_motion(e);
    let to = e.pos;
    e.touch_between(w, old, to);
    common(e, w, s);
    if !matches!(e.kind, entity::WITHER_SKULL | entity::DRAGON_FIREBALL) && !wind {
        e.ignite(20);
    }
    if let Some(hit) = hit {
        fireball_hits(e, w, s, hit);
    }
}

fn fireball_hits(e: &mut Entity, w: &mut World, s: &mut Shot, hit: Target) {
    if e.removed || matches!(&hit, Target::Entity(id, _) if deflected(e, w, s, *id)) || !strikes(e, w, &hit) {
        return;
    }
    match &hit {
        Target::Block(b) => hit_block(e, w, s, b),
        Target::Entity(_, at) => landed(e, w, s, *at, None),
    }
    let by = Harm { kind: damage::FIREBALL, direct: Some(e.id), by: s.owner, at: Some(e.pos), dir: Some([e.vel[0], e.vel[2]]), foe: None };
    match (e.kind, hit) {
        (entity::FIREBALL, h) => {
            if let Target::Entity(id, _) = h {
                w.with_entity(id, |w, o| w.lending(e, |w| o.hurt(w, by, 6.0)));
            }
            bursts(e, w, s, e.pos);
        }
        (entity::SMALL_FIREBALL, Target::Entity(id, _)) => {
            w.with_entity(id, |w, o| {
                let before = o.fire;
                o.kindle(w, 100, "attack", Some(crate::plugins::being(e)));
                if !w.lending(e, |w| o.hurt(w, by, 5.0)) {
                    o.fire = before;
                }
            });
        }
        (entity::SMALL_FIREBALL, Target::Block(h)) => {
            let p = h.block.rel(h.face);
            let from_mob = s.owner.and_then(|o| w.entities.get(o)).is_some_and(|o| o.player().is_none());
            if e.sets_fire(true) && w.get(p).is_air() && !w.fire_proof(p) && (!from_mob || w.env.rules.mob_griefing) {
                let f = crate::blocks::fire::fire_for(w, p);
                w.set_all(p, f);
            }
        }
        (entity::WITHER_SKULL, h) => {
            if let Target::Entity(id, _) = h {
                let owned = by.foe(w).is_some_and(|f| f.living);
                let (by, n) = if owned { (Harm { kind: damage::WITHER_SKULL, ..by }, 8.0) } else { (Harm { kind: damage::MAGIC, ..by }, 5.0) };
                let was = w.entities.get(id).is_some_and(|o| !o.is_dead());
                let time = [0, 0, 200, 800][w.env.difficulty.clamp(0, 3) as usize];
                w.with_entity(id, |w, o| {
                    if w.lending(e, |w| o.hurt(w, by, n)) && time > 0 {
                        crate::rare::because("attack", || o.add_effect(w, vs_data::ids::effect::WITHER, time, 1));
                    }
                });
                if owned && was && w.entities.get(id).is_none_or(Entity::is_dead) {
                    // Killing keeps the wither going.
                    s.owner.and_then(|o| w.with_entity(o, |_, o| o.heal(5.0)));
                }
            }
            bursts(e, w, s, e.pos);
        }
        (entity::DRAGON_FIREBALL, _) => {
            let mut at = e.pos;
            let near = w.entities.find(&crate::geo::inflate(e.aabb(), [4.0, 2.0, 4.0]), |o| o.living.is_some());
            if let Some(o) = near.iter().filter_map(|o| w.entities.get(*o)).find(|o| dist2(o.pos, at) < 16.0) {
                at = o.pos;
            }
            w.level_event(None, 2006, e.block(), if e.flags.silent { -1 } else { 1 });
            breath(w, at, s.owner, 3.0, 600, (7.0 - 3.0) / 600.0, 1);
        }
        (entity::WIND_CHARGE | entity::BREEZE_WIND_CHARGE, h) => {
            if let Target::Entity(id, _) = h {
                let by = Harm { kind: damage::WIND_CHARGE, ..by };
                w.with_entity(id, |w, o| w.lending(e, |w| o.hurt(w, by, 1.0)));
            }
            let at = sub(e.pos, scale(unit(e.vel), 0.25));
            bursts(e, w, s, at);
        }
        _ => {}
    }
    e.removed = true;
}

// ---- arrows ----

fn in_block(e: &Entity, w: &World) -> Option<State> {
    let p = e.block();
    let s = w.get(p);
    if s.is_air() {
        return None;
    }
    let mut parts = Vec::new();
    w.solid_parts(s, p, Mover3::of(e), &mut parts);
    parts.iter().any(|b| crate::geo::inside(b, e.pos)).then_some(s)
}

fn loosened(e: &Entity, w: &World) -> bool {
    let p = e.pos;
    w.is_free(&grow([p[0], p[1], p[2], p[0], p[1], p[2]], 0.06), Mover3::of(e), e.id)
}

fn tick_arrow(e: &mut Entity, w: &mut World, s: &mut Shot) {
    let ghost = s.dealt && s.loyalty > 0 && e.no_physics;
    let here = w.get(e.block());
    if !ghost && s.stuck_in.is_none() && let Some(b) = in_block(e, w) {
        e.vel = [0.0; 3];
        s.stuck_in = Some(b);
    }
    s.shake = (s.shake - 1).max(0);
    if e.in_water() || e.in_rain(w) {
        e.clear_fire();
    }
    if let (Some(old), false) = (s.stuck_in, ghost) {
        if old != here && loosened(e, w) {
            s.stuck_in = None;
            e.vel = std::array::from_fn(|i| e.vel[i] * (e.rng.next_float() * 0.2) as f64);
            s.life = 0;
        } else if s.pickup != Pickup::Anyone || s.loyalty <= 0 {
            s.life += 1;
            e.removed |= s.life >= 1200;
        }
        s.ground_time += 1;
        if s.ground_time > 4 && e.kind == entity::TRIDENT {
            s.dealt = true;
        }
        if s.ground_time >= 600 && s.item.potion().is_some() {
            e.event(w, 0);
            s.item = Stack::new(item::ARROW, 1);
        }
        e.touch_blocks_again(w);
        e.old = e.pos;
        return;
    }
    s.ground_time = 0;
    let v = e.vel;
    let wet = e.in_water();
    if wet {
        e.vel = scale(e.vel, if e.kind == entity::TRIDENT { 0.99f32 } else { 0.6 } as f64);
    }
    let (yaw, pitch) = angles(if ghost { scale(v, -1.0) } else { v });
    (e.yaw, e.pitch) = (turn(e.yaw, yaw), turn(e.pitch, pitch));
    leave_owner(e, w, s);
    if ghost {
        e.pos = add(e.pos, v);
    } else {
        fly(e, w, s, v);
    }
    if !e.in_water() {
        e.vel = scale(e.vel, 0.99f32 as f64);
    }
    if !ghost && s.stuck_in.is_none() && !e.flags.no_gravity {
        e.vel[1] -= 0.05;
    }
    common(e, w, s);
}

/// `stepMoveAndHit`.
fn fly(e: &mut Entity, w: &mut World, s: &mut Shot, v: V3) {
    let goal = add(e.pos, v);
    let wall = w.trace_within(e.pos, goal, Aim::Solid, Mover3::of(e));
    let end = wall.as_ref().map_or(goal, |h| h.at);
    while !e.removed {
        let from = e.pos;
        let mut hits = if s.dealt { Vec::new() } else { in_way(e, w, s, from, end) };
        let place = |id: i32| w.entities.get(id).map_or(0.0, |o| dist2(from, o.pos));
        hits.sort_by(|a, b| place(a.0).total_cmp(&place(b.0)));
        let to = hits.first().map_or(end, |h| h.1);
        e.pos = to;
        e.touch_between(w, from, to);
        if e.removed {
            return;
        }
        if hits.is_empty() {
            if wall.as_ref().is_some_and(|h| h.edge) {
                turn_back(e, 0.1);
            } else if let Some(h) = &wall {
                stick(e, w, s, h);
                e.needs_sync = true;
            }
            return;
        }
        e.needs_sync = true;
        for (id, at) in hits {
            if deflected(e, w, s, id) {
                return;
            }
            if !strikes(e, w, &Target::Entity(id, at)) {
                continue;
            }
            landed(e, w, s, at, None);
            if e.kind == entity::TRIDENT { trident_hits(e, w, s, id) } else { arrow_hits(e, w, s, id) }
            if e.removed {
                return;
            }
        }
        if s.pierce == 0 {
            return;
        }
    }
}

fn stick(e: &mut Entity, w: &mut World, s: &mut Shot, h: &Hit) {
    if w.heeds(On::Hit) && !struck(e, w, None, Some((h.block, h.face))) {
        return;
    }
    s.stuck_in = Some(w.get(h.block));
    hit_block(e, w, s, h);
    let v = e.vel;
    e.pos = std::array::from_fn(|i| e.pos[i] - v[i].partial_cmp(&0.0).map_or(0.0, |o| o as i8 as f64) * 0.05f32 as f64);
    e.vel = [0.0; 3];
    let pitch = 1.2 / (e.rng.next_float() * 0.2 + 0.9);
    e.sound(w, hit_sound(e.kind, s), 1.0, pitch);
    s.shake = 7;
    s.crit = false;
    s.pierce = 0;
    s.pierced.clear();
}

fn hit_sound(kind: u16, s: &Shot) -> u16 {
    s.odd.as_ref().and_then(|o| o.sound).unwrap_or(match (kind, s.from_crossbow) {
        (entity::TRIDENT, _) => sound::ITEM_TRIDENT_HIT_GROUND,
        (_, true) => sound::ITEM_CROSSBOW_HIT,
        _ => sound::ENTITY_ARROW_HIT,
    })
}

fn bounce(e: &mut Entity, by: V3) {
    e.vel = std::array::from_fn(|i| -e.vel[i] * by[i]);
    e.yaw += 180.0;
}

fn arrow_hits(e: &mut Entity, w: &mut World, s: &mut Shot, id: i32) {
    bat(e, w, s, id);
    if s.pierce > 0 {
        if s.pierced.len() > s.pierce as usize {
            e.removed = true;
            return;
        }
        s.pierced.push(id);
    }
    let speed = len(e.vel) as f32;
    let mut power = s.damage;
    let weapon = s.weapon.clone().unwrap_or_default();
    let strong = weapon.enchantment(Some(ENCHANTS.power));
    if strong > 0 {
        power += 0.5 * strong as f64 + 0.5;
    }
    let mut n = (speed as f64 * power).clamp(0.0, i32::MAX as f64).ceil() as i32;
    if s.crit {
        n = n.saturating_add(e.rng.next_int_bounded(n / 2 + 2));
    }
    let by = Harm { kind: damage::ARROW, direct: Some(e.id), by: s.owner.or(Some(e.id)), at: Some(e.pos), dir: Some([e.vel[0], e.vel[2]]), foe: None };
    let hot = e.fire > 0;
    let (v, item, tip) = (e.vel, s.item.clone(), s.tip.clone());
    let punch = weapon.enchantment(Some(ENCHANTS.punch));
    let sticks = s.pierce == 0;
    let glow = e.kind == entity::SPECTRAL_ARROW;
    let glows = s.odd.as_ref().and_then(|o| o.glow).unwrap_or(200);
    let mut slain = None;
    let worked = w.with_entity(id, |w, o| {
        let before = o.fire;
        if hot {
            o.kindle(w, 100, "attack", Some(crate::plugins::being(e)));
        }
        let n = charms::change(w, What::Damage, &weapon, n as f32, Around::blow(w, o, Some(e), &by));
        if !w.lending(e, |w| o.hurt(w, by, n)) {
            o.fire = before;
            return (false, false);
        }
        if o.living.is_some() {
            if sticks && let Some(l) = &mut o.living {
                l.arrows += 1;
            }
            let punch = charms::change(w, What::Knockback, &weapon, punch as f32, Around::blow(w, o, Some(e), &by));
            if punch > 0.0 {
                shove(o, v, punch as f64);
            }
            for x in contents(&item) {
                let time = if x.time > 1 { (x.time / 8).max(1) } else { x.time };
                crate::rare::because("arrow", || apply(o, w, Effect { time, ..x }, 1.0, Some(by)));
            }
            for x in &tip {
                crate::rare::because("arrow", || apply(o, w, x.clone(), 1.0, Some(by)));
            }
            if glow {
                crate::rare::because("arrow", || o.add_effect(w, vs_data::ids::effect::GLOWING, glows, 0));
            }
            crate::combat::thorns_afar(w, o, s.owner, &by, e, Some(&weapon));
            slain = o.is_dead().then(|| Snap::of(o));
        }
        (true, o.player().is_some())
    });
    let Some((worked, player)) = worked else { return };
    if worked {
        if let (true, Some(o)) = (player && s.owner != Some(id), s.owner) {
            let mut p = Writer::packet(play_out::GAME_EVENT);
            p.u8(6).f32(0.0);
            if let Some(p2) = w.entities.player(o) {
                p2.send(&p);
            }
        }
        if let Some(o) = s.owner.and_then(|o| w.entities.get_mut(o)).and_then(|o| o.living.as_mut()) {
            o.last_target = Some(id);
        }
        if let (Some(v), Some(o)) = (slain, s.owner) {
            s.killed.push(v);
            w.feat(o, Feat::ShotDown { victims: s.killed.clone(), weapon: weapon.item });
        }
        let pitch = 1.2 / (e.rng.next_float() * 0.2 + 0.9);
        e.sound(w, hit_sound(e.kind, s), 1.0, pitch);
        e.removed |= sticks;
    } else if w.entities.get(id).is_none_or(|o| o.kind != entity::ENDERMAN) {
        bounce(e, [0.2; 3]);
        if len2(e.vel) < 1.0e-7 {
            if s.pickup == Pickup::Anyone {
                {
                    let it = s.item.clone();
                    w.let_fall(e, add(e.pos, [0.0, 0.1, 0.0]), it);
                }
            }
            e.removed = true;
        }
    }
}

/// Knockback from punch.
fn shove(o: &mut Entity, v: V3, level: f64) {
    let hold = (1.0 - o.attr(vs_data::ids::attribute::KNOCKBACK_RESISTANCE)).max(0.0);
    let d = scale(unit([v[0], 0.0, v[2]]), level * 0.6 * hold);
    if len2(d) > 0.0 {
        o.push([d[0], 0.1, d[2]]);
    }
}

fn trident_hits(e: &mut Entity, w: &mut World, s: &mut Shot, id: i32) {
    let by = Harm { kind: damage::TRIDENT, direct: Some(e.id), by: s.owner.or(Some(e.id)), at: Some(e.pos), dir: Some([e.vel[0], e.vel[2]]), foe: None };
    let sharp = s.item.enchantment(Some(ENCHANTS.impaling)) as f32 * 2.5;
    let storm = s.item.enchantment(Some(ENCHANTS.channeling)) > 0 && w.env.thundering;
    s.dealt = true;
    let mut strike = None;
    w.with_entity(id, |w, o| {
        let extra = if o.tag(EntityTag::SensitiveToImpaling) { sharp } else { 0.0 };
        let n = charms::change(w, What::Damage, &s.item, 8.0 + extra, Around::blow(w, o, Some(e), &by));
        if w.lending(e, |w| o.hurt(w, by, n)) {
            charms::hit(w, o, Some(e), Some(&s.item), &by);
            if storm && w.raw_brightness(o.block(), 0) == 15 {
                strike = Some(o.pos);
            }
        }
    });
    if let Some(at) = strike {
        let bolt = crate::rare::because("trident", || super::bolt::lightning(w, at, false));
        super::bolt::blame(w, bolt, s.owner);
        e.sound(w, sound::ITEM_TRIDENT_THUNDER, 5.0, 1.0);
    }
    if w.entities.get(id).is_none_or(|o| o.kind != entity::ENDERMAN) {
        e.sound(w, sound::ITEM_TRIDENT_HIT, 1.0, 1.0);
        bounce(e, [0.02, 0.2, 0.02]);
    }
}

/// Loyal tridents return. Whether the trident still flies on by itself.
fn come_back(e: &mut Entity, w: &mut World, s: &mut Shot) -> bool {
    let Some(o) = s.owner.and_then(|o| w.entities.get(o)).filter(|_| s.loyalty > 0 && s.dealt) else {
        e.no_physics = false;
        return true;
    };
    if o.is_dead() || o.is_spectator() {
        if s.pickup == Pickup::Anyone {
            {
                    let it = s.item.clone();
                    w.let_fall(e, add(e.pos, [0.0, 0.1, 0.0]), it);
                }
        }
        e.removed = true;
        return false;
    }
    let d = sub(o.eyes(), e.pos);
    let back = !e.no_physics;
    e.no_physics = true;
    s.stuck_in = None;
    e.pos[1] += d[1] * 0.015 * s.loyalty as f64;
    e.vel = add(scale(e.vel, 0.95), scale(unit(d), 0.05 * s.loyalty as f64));
    if back {
        e.sound(w, sound::ITEM_TRIDENT_RETURN, 10.0, 1.0);
    }
    true
}

/// A player touches an arrow lying around.
pub fn picked_up(e: &mut Entity, w: &mut World, id: i32) {
    let me = e.id;
    let creative = e.creative();
    let Some(a) = w.entities.get(id) else { return };
    let Body::Shot(s) = &a.body else { return };
    let mine = s.owner == Some(me);
    let returns = a.no_physics && mine;
    if !s.is_arrow() || s.stuck_in.is_none() && !returns || s.shake > 0 {
        return;
    }
    if a.kind == entity::TRIDENT && !mine && s.owner.is_some_and(|o| w.entities.get(o).is_some()) {
        return;
    }
    let mut it = s.item.clone();
    let how = s.pickup;
    if rare::on(Rare::PickArrow) && (how == Pickup::Anyone || how == Pickup::Creative && creative) {
        let ev = rare::with_item(rare::about(a), &it);
        if w.rare(Some(&mut *e), Rare::PickArrow, ev).is_none() {
            return;
        }
    }
    let Some(a) = w.entities.get(id) else { return };
    let took = match how {
        Pickup::Anyone => e.p().inv.add(&mut it, creative),
        Pickup::Creative => creative,
        Pickup::Nobody => false,
    };
    if !took {
        return;
    }
    let mut p = Writer::packet(play_out::TAKE_ITEM_ENTITY);
    p.varint(id).varint(me).varint(1);
    let seen = a.seen_by.clone();
    w.shouts.push(crate::world::Shout { to: crate::world::To::These(seen), packet: p });
    w.remove_later(id);
}

// ---- lingering clouds ----

/// The cloud a lingering potion leaves.
#[derive(Debug)]
pub struct Cloud {
    pub radius: f32,
    left: i32,
    effects: Vec<Effect>,
    pub owner: Option<i32>,
    /// From a dragon.
    breath: bool,
    /// By this much a tick.
    grows: f32,
    waits: bool,
    /// Ticks until it works, and until it does so again for the same creature.
    wait: i32,
    again: i32,
    /// What each use costs.
    use_radius: f32,
    use_time: i32,
    /// A potion with what is in it, if somebody has said so.
    potion: Stack,
    tint: Option<i32>,
    /// Particles somebody else has chosen: their name, and as clients read them.
    look: String,
    drawn: Vec<i8>,
    /// Who was affected, and until when they are spared.
    spared: Vec<(i32, i32)>,
}

impl Default for Cloud {
    fn default() -> Self {
        Self {
            radius: 3.0,
            left: -1,
            effects: Vec::new(),
            owner: None,
            breath: false,
            grows: 0.0,
            waits: false,
            wait: 20,
            again: 20,
            use_radius: 0.0,
            use_time: 0,
            potion: Stack::EMPTY,
            tint: None,
            look: String::new(),
            drawn: Vec::new(),
            spared: Vec::new(),
        }
    }
}

impl Cloud {
    pub fn values(&self, out: &mut Vec<(u8, Val)>) {
        out.push((8, Val::Float(self.radius)));
        out.push((9, Val::Bool(self.waits)));
        if !self.drawn.is_empty() {
            out.push((10, Val::Raw(16, self.drawn.iter().map(|b| *b as u8).collect())));
            return;
        }
        let mut w = Writer::new();
        if self.breath {
            w.varint(particle::DRAGON_BREATH as i32).f32(1.0);
        } else {
            w.varint(particle::ENTITY_EFFECT as i32).i32(self.tint.map_or_else(|| colour(&self.effects), |t| t | 0xFFu32.wrapping_shl(24) as i32));
        }
        out.push((10, Val::Raw(16, w.0)));
    }
}

fn cloud(w: &mut World, at: V3, it: &Stack, owner: Option<i32>) {
    let mut effects = contents(it);
    for x in &mut effects {
        if x.time > 1 {
            x.time = (x.time / 4).max(1);
        }
    }
    let c = Cloud { radius: 3.0, left: 600, effects, owner, grows: -3.0 / 600.0, wait: 10, use_radius: -0.5, potion: it.with_count(1), ..Cloud::default() };
    let mut e = Entity::new(w, entity::AREA_EFFECT_CLOUD, at, Body::Cloud(Box::new(c)));
    (e.width, e.height) = (6.0, 0.5);
    w.add_entity(e);
}

/// `Creeper.spawnLingeringCloud`: what a creeper drank stays behind.
pub fn creeper_cloud(w: &mut World, at: V3, mut effects: Vec<Effect>) {
    for x in &mut effects {
        if x.time > 1 {
            x.time = ((x.time as f32 * 0.25) as i32).max(1);
        }
    }
    let c = Cloud { radius: 2.5, left: 300, effects, grows: -2.5 / 300.0, wait: 10, use_radius: -0.5, ..Cloud::default() };
    let mut e = Entity::new(w, entity::AREA_EFFECT_CLOUD, at, Body::Cloud(Box::new(c)));
    (e.width, e.height) = (5.0, 0.5);
    w.add_entity(e);
}

/// The breath of a dragon that stays on the ground.
pub fn breath(w: &mut World, at: V3, owner: Option<i32>, radius: f32, time: i32, grows: f32, level: u8) -> i32 {
    let effects = vec![Effect { kind: vs_data::ids::effect::INSTANT_DAMAGE, level: level as _, time: 1, ..Effect::default() }];
    let c = Cloud { radius, left: time, effects, owner, breath: true, grows, ..Cloud::default() };
    let mut e = Entity::new(w, entity::AREA_EFFECT_CLOUD, at, Body::Cloud(Box::new(c)));
    (e.width, e.height) = (radius * 2.0, 0.5);
    w.add_entity(e)
}

/// Takes some breath of a dragon into a bottle, if there is any around the player.
pub fn bottle_breath(e: &Entity, w: &mut World) -> bool {
    let from_dragon = |c: &Cloud| c.owner.and_then(|o| w.entities.get(o)).is_some_and(|o| o.kind == entity::ENDER_DRAGON);
    let found = w.entities.find(&grow(e.aabb(), 2.0), |o| matches!(&o.body, Body::Cloud(c) if !o.removed && from_dragon(c)));
    let Some(id) = found.first() else { return false };
    if let Some(Body::Cloud(c)) = w.entities.get_mut(*id).map(|o| &mut o.body) {
        c.radius -= 0.5;
    }
    true
}

pub fn tick_cloud(e: &mut Entity, w: &mut World) {
    e.base_tick(w);
    let (at, ticks, me) = (e.pos, e.ticks, e.id);
    let Body::Cloud(c) = &mut e.body else { return };
    let mut ends = false;
    c.waits = ticks < c.wait;
    if !c.waits {
        ends = c.left == 0;
        c.left -= (c.left > 0) as i32;
        c.radius += c.grows;
    }
    if ends || c.radius < 0.5 {
        e.removed = true;
        return;
    }
    e.width = c.radius * 2.0;
    if ticks % 5 != 0 || c.waits {
        return;
    }
    c.spared.retain(|s| s.1 > ticks);
    let r = c.radius as f64;
    let area = [at[0] - r, at[1], at[2] - r, at[0] + r, at[1] + 0.5, at[2] + r];
    let mut all = w.entities.find(&area, |o| o.living.is_some() && !o.is_dead());
    if rare::on(Rare::Cloud) {
        let reach = (c.radius * c.radius) as f64;
        all.retain(|i| w.entities.get(*i).is_some_and(|o| flat2(sub(o.pos, at)) <= reach) && !c.spared.iter().any(|s| s.0 == *i));
        let list = all.iter().filter_map(|i| w.entities.get(*i)).map(crate::plugins::being).map(|b| format!("{:032x} {} {}", b.id, b.kind, b.name)).collect();
        if !all.is_empty() {
            let ev = Event { list, ..rare::about(e) };
            let left = w.rare(Some(&mut *e), Rare::Cloud, ev).map_or(Vec::new(), |ev| ev.list);
            let left: Vec<u128> = left.iter().filter_map(|l| u128::from_str_radix(l.get(..32)?, 16).ok()).collect();
            all.retain(|i| w.entities.get(*i).is_some_and(|o| left.contains(&o.uuid)));
        }
    }
    let Body::Cloud(c) = &mut e.body else { return };
    for id in all {
        let near = w.entities.get(id).is_some_and(|o| flat2(sub(o.pos, at)) <= (c.radius * c.radius) as f64);
        if !near || c.spared.iter().any(|s| s.0 == id) {
            continue;
        }
        c.spared.push((id, ticks + c.again));
        let by = Harm { kind: damage::INDIRECT_MAGIC, direct: Some(me), by: c.owner, at: None, dir: None, foe: None };
        for x in c.effects.clone() {
            w.with_entity(id, |w, o| crate::rare::because("area_effect_cloud", || apply(o, w, x, 0.5, Some(by))));
        }
        c.radius += c.use_radius;
        if c.left > 0 && c.use_time != 0 {
            c.left = (c.left + c.use_time).max(0);
        }
        if c.radius < 0.5 || c.left == 0 {
            e.removed = true;
            return;
        }
    }
}

// ---- fishing ----

/// Casts a fishing rod, or pulls it in.
pub fn fish(e: &mut Entity, w: &mut World, off: bool, rod: &Stack) {
    let noise = |w: &mut World| 0.4 / (w.rng.next_float() * 0.4 + 0.8);
    let old = e.p().fishing.filter(|i| w.entities.get(*i).is_some());
    if let Some(id) = old {
        let worn = w.with_entity(id, |w, h| reel_in(h, w, e, rod)).unwrap_or(0);
        e.wear_down(w, if off { Gear::OffHand } else { Gear::Hand }, worn);
        e.p().fishing = None;
        let pitch = noise(w);
        w.sound_at(None, e.pos, sound::ENTITY_FISHING_BOBBER_RETRIEVE, Source::Neutral, 1.0, pitch);
        return;
    }
    let pitch = noise(w);
    w.sound_at(None, e.pos, sound::ENTITY_FISHING_BOBBER_THROW, Source::Neutral, 0.5, pitch);
    const RAD: f32 = std::f32::consts::PI / 180.0;
    let turn = (-e.yaw * RAD - std::f32::consts::PI) as f64;
    let (cy, sy) = (mth::cos(turn), mth::sin(turn));
    let (cx, sx) = (-mth::cos((-e.pitch * RAD) as f64), mth::sin((-e.pitch * RAD) as f64));
    let at = [e.pos[0] - sy as f64 * 0.3, e.pos[1] + e.eye as f64, e.pos[2] - cy as f64 * 0.3];
    let hook = Hook {
        luck: charms::change(w, What::FishingLuck, &rod, rod.enchantment(Some(ENCHANTS.sea_luck)) as f32, Around::of(e)).max(0.0) as i32,
        lure: (charms::change(w, What::FishingTime, &rod, rod.enchantment(Some(ENCHANTS.lure)) as f32 * 5.0, Around::of(e)).max(0.0) * 20.0) as i32,
        ..Hook::default()
    };
    let shot = Shot { owner: Some(e.id), hook: Some(Box::new(hook)), ..Shot::default() };
    let mut h = Entity::new(w, entity::FISHING_BOBBER, at, Body::Shot(Box::new(shot)));
    let d = [-sy as f64, (-(sx / cx)).clamp(-5.0, 5.0) as f64, -cy as f64];
    let l = len(d);
    h.vel = std::array::from_fn(|i| d[i] * (0.6 / l + triangle(&mut h, 0.5, 0.0103365)));
    (h.yaw, h.pitch) = angles(h.vel);
    if !fishes(e, w, &h, "cast", None, None) {
        return;
    }
    e.p().fishing = Some(w.add_entity(h));
}

/// Whether plugins let somebody do this with a fishing rod.
fn fishes(e: &mut Entity, w: &mut World, hook: &Entity, what: &str, target: Option<vs_plugin::kit::Being>, item: Option<&Stack>) -> bool {
    !w.heeds(On::Fish) || {
        let ev = Event { target, by: Some(crate::plugins::being(hook)), item: item.and_then(crate::plugins::an_item), text: what.into(), ..crate::plugins::event(On::Fish) };
        crate::plugins::allow(e, w, ev)
    }
}

fn reel_in(h: &mut Entity, w: &mut World, by: &mut Entity, rod: &Stack) -> i32 {
    let (at, ground) = (h.pos, h.on_ground);
    if w.heeds(On::Fish) && let Body::Shot(s) = &h.body && let Some(k) = &s.hook {
        let target = k.hooked.and_then(|i| w.entities.get(i)).map(crate::plugins::being);
        let what = if target.is_some() { "entity" } else if k.nibble > 0 { "fish" } else if ground { "ground" } else { "nothing" };
        if what != "fish" && !fishes(by, w, h, what, target, None) {
            h.removed = true;
            return 0;
        }
    }
    h.removed = true;
    let mut worn = 0;
    let Body::Shot(s) = &mut h.body else { return 0 };
    let Some(k) = &s.hook else { return 0 };
    if let Some(id) = k.hooked {
        let pull = scale(sub(by.pos, at), 0.1);
        let item = w.entities.get(id).is_some_and(|o| matches!(o.body, Body::Item(_)));
        if let Some(o) = w.entities.get_mut(id) {
            o.vel = add(o.vel, pull);
            o.needs_sync = true;
        }
        w.feat(by.id, Feat::Fished(Vec::new()));
        worn = if item { 3 } else { 5 };
        h.event(w, 31);
    } else if k.nibble > 0 {
        let luck = k.luck as f32 + by.attr(vs_data::ids::attribute::LUCK) as f32;
        let open = k.open;
        let case = Case { pos: block_at(at), tool: Some(rod), luck, open_water: open, this: Some(crate::loot::Who { kind: entity::FISHING_BOBBER, ..Default::default() }), ..Case::default() };
        let all = w.loot("gameplay/fishing", &case);
        w.feat(by.id, Feat::Fished(all.iter().map(|s| s.item).collect()));
        for it in all {
            if w.heeds(On::Fish) {
                // The hook is out of the world, and only its name counts here.
                let ev = Event { by: Some(vs_plugin::kit::Being { id: 0, kind: "fishing_bobber".into(), name: String::new() }), item: crate::plugins::an_item(&it), text: "fish".into(), ..crate::plugins::event(On::Fish) };
                if !crate::plugins::allow(by, w, ev) {
                    continue;
                }
            }
            if it.tag(vs_data::ids::ItemTag::Fishes) {
                by.tick_off(custom_stat::FISH_CAUGHT);
            }
            let d = sub(by.pos, at);
            let v = [d[0] * 0.1, d[1] * 0.1 + len(d).sqrt() * 0.08, d[2] * 0.1];
            w.drop_item(at, v, it, 0);
            let n = h.rng.next_int_bounded(6) + 1;
            w.spawn_experience(add(by.pos, [0.0, 0.5, 0.5]), n);
        }
        worn = 1;
    }
    if ground { 2 } else { worn }
}

fn tick_hook(e: &mut Entity, w: &mut World, s: &mut Shot) {
    common(e, w, s);
    let good = s.owner.and_then(|o| w.entities.get(o)).is_some_and(|o| {
        let rod = o.gear(Gear::Hand).is(item::FISHING_ROD) || o.gear(Gear::OffHand).is(item::FISHING_ROD);
        rod && !o.is_dead() && !o.is_spectator() && dist2(o.pos, e.pos) <= 1024.0 && o.player().is_some_and(|p| p.fishing == Some(e.id))
    });
    if !good {
        e.removed = true;
        return;
    }
    s.life = if e.on_ground { s.life + 1 } else { 0 };
    if s.life >= 1200 {
        e.removed = true;
        return;
    }
    let p = e.block();
    let b = w.get(p);
    let water = b.is_water();
    let high = if water { w.fluid_height(b, p) } else { 0.0 };
    let Some(mut h) = s.hook.take() else { return };
    let go = float(e, w, s, &mut h, p, high);
    let hooked = h.hooked.is_some();
    s.hook = Some(h);
    if !go {
        return;
    }
    if !water && !e.on_ground && !hooked {
        e.vel[1] -= 0.03;
    }
    e.travel(w, Mover::Own, e.vel);
    e.touch_blocks(w);
    face_motion(e);
    if s.hook.as_ref().is_some_and(|h| h.state == Float::Flying) && (e.on_ground || e.hit_wall) {
        e.vel = [0.0; 3];
    }
    e.vel = scale(e.vel, 0.92);
}

/// The bobber's state. Whether it still moves this tick.
fn float(e: &mut Entity, w: &mut World, s: &Shot, h: &mut Hook, p: BlockPos, high: f64) -> bool {
    match h.state {
        Float::Flying => {
            if h.hooked.is_some() {
                e.vel = [0.0; 3];
                h.state = Float::Hooked;
                return false;
            }
            if high > 0.0 {
                e.vel = [e.vel[0] * 0.3, e.vel[1] * 0.2, e.vel[2] * 0.3];
                h.state = Float::Bobbing;
                return false;
            }
            match find_hit(e, w, s) {
                Some(Target::Entity(id, _)) => h.hooked = Some(id),
                Some(Target::Block(b)) if b.edge => turn_back(e, 0.1),
                Some(Target::Block(b)) => {
                    hit_block(e, w, s, &b);
                    e.vel = scale(unit(e.vel), dist2(b.at, e.pos).sqrt());
                }
                None => {}
            }
        }
        Float::Hooked => {
            match h.hooked.and_then(|i| w.entities.get(i)).filter(|o| !o.is_dead()) {
                Some(o) => e.pos = [o.pos[0], o.pos[1] + o.height as f64 * 0.8, o.pos[2]],
                None => {
                    h.hooked = None;
                    h.state = Float::Flying;
                }
            }
            return false;
        }
        Float::Bobbing => {
            let mut force = e.pos[1] + e.vel[1] - p.y as f64 - high;
            if force.abs() < 0.01 {
                force += force.signum() * 0.1;
            }
            let sink = force * e.rng.next_float() as f64 * 0.2;
            e.vel = [e.vel[0] * 0.9, e.vel[1] - sink, e.vel[2] * 0.9];
            h.open = if h.nibble <= 0 && h.until_hooked <= 0 { true } else { h.open && h.dry < 10 && open_water(w, p) };
            if high > 0.0 {
                h.dry = (h.dry - 1).max(0);
                if h.biting {
                    let mut r = e.shared_random(w);
                    e.vel[1] += -0.1 * r.next_float() as f64 * r.next_float() as f64;
                    h.dips = Some(r);
                }
                nibble(e, w, h, p);
            } else {
                h.dry = (h.dry + 1).min(10);
            }
        }
    }
    true
}

/// `calculateOpenWater`: treasure needs a pool of five by five by four.
/// Whether a hook has enough water around it, if this is one.
pub fn in_open_water(e: &Entity) -> Option<bool> {
    let Body::Shot(s) = &e.body else { return None };
    s.hook.as_ref().map(|h| h.open)
}

fn open_water(w: &World, p: BlockPos) -> bool {
    let layer = |y: i32| {
        let mut all = None;
        for x in -2..=2 {
            for z in -2..=2 {
                let s = w.get(BlockPos::new(p.x + x, p.y + y, p.z + z));
                let one = if s.is_air() || s.is(block::LILY_PAD) {
                    1
                } else if s.is_water_source() && s.collision().is_empty() {
                    2
                } else {
                    0
                };
                if one == 0 || all.is_some_and(|a| a != one) {
                    return 0;
                }
                all = Some(one);
            }
        }
        all.unwrap_or(0)
    };
    let mut before = 0;
    for y in -1..=2 {
        let l = layer(y);
        if l == 0 || l == 1 && before == 0 || l == 2 && before == 1 {
            return false;
        }
        before = l;
    }
    true
}

/// `catchingFish`.
fn nibble(e: &mut Entity, w: &mut World, h: &mut Hook, p: BlockPos) {
    let up = p.rel(Dir::Up);
    let mut speed = 1;
    if e.rng.next_float() < 0.25 && w.rains_at(up) {
        speed += 1;
    }
    if e.rng.next_float() < 0.5 && !w.sees_sky(up) {
        speed -= 1;
    }
    let y = e.pos[1].floor() + 1.0;
    let splash = |w: &World, x: f64, z: f64| w.get(block_at([x, y - 1.0, z])).is_water();
    if h.nibble > 0 {
        h.nibble -= 1;
        if h.nibble <= 0 {
            (h.until_lured, h.until_hooked, h.biting) = (0, 0, false);
        }
    } else if h.until_hooked > 0 {
        h.until_hooked -= speed;
        if h.until_hooked > 0 {
            h.angle += triangle(e, 0.0, 9.188) as f32;
            let a = (h.angle * (std::f32::consts::PI / 180.0)) as f64;
            let (sin, cos) = (mth::sin(a), mth::cos(a));
            let far = h.until_hooked as f32 * 0.1;
            let (x, z) = (e.pos[0] + (sin * far) as f64, e.pos[2] + (cos * far) as f64);
            if splash(w, x, z) {
                if e.rng.next_float() < 0.15 {
                    w.particles(particle::BUBBLE, [x, y - 0.1, z], 1, [sin as f64, 0.1, cos as f64], 0.0);
                }
                let (dx, dz) = ((sin * 0.04) as f64, (cos * 0.04) as f64);
                w.particles(particle::FISHING, [x, y, z], 0, [dz, 0.01, -dx], 1.0);
                w.particles(particle::FISHING, [x, y, z], 0, [-dz, 0.01, dx], 1.0);
            }
        } else {
            let pitch = 1.0 + (e.rng.next_float() - e.rng.next_float()) * 0.4;
            e.sound(w, sound::ENTITY_FISHING_BOBBER_SPLASH, 0.25, pitch);
            let at = [e.pos[0], e.pos[1] + 0.5, e.pos[2]];
            for k in [particle::BUBBLE, particle::FISHING] {
                w.particles(k, at, 6, [0.25, 0.0, 0.25], 0.2);
            }
            h.nibble = e.rng.next_int_between_inclusive(20, 40);
            h.biting = true;
            let r = h.dips.get_or_insert_with(|| LegacyRandom::new(0));
            e.vel[1] = (-0.4f32 * (0.6 + r.next_float() * (1.0 - 0.6))) as f64;
        }
    } else if h.until_lured > 0 {
        h.until_lured -= speed;
        let t = h.until_lured;
        let more = match t {
            ..20 => (20 - t) as f32 * 0.05,
            20..40 => (40 - t) as f32 * 0.02,
            40..60 => (60 - t) as f32 * 0.01,
            _ => 0.0,
        };
        if e.rng.next_float() < 0.15 + more {
            let a = (e.rng.next_float() * std::f32::consts::TAU) as f64;
            let far = (25.0 + e.rng.next_float() * 35.0) * 0.1;
            let (x, z) = (e.pos[0] + (mth::sin(a) * far) as f64, e.pos[2] + (mth::cos(a) * far) as f64);
            if splash(w, x, z) {
                let n = 2 + e.rng.next_int_bounded(2);
                w.particles(particle::SPLASH, [x, y, z], n, [0.1, 0.0, 0.1], 0.0);
            }
        }
        if h.until_lured <= 0 {
            h.angle = e.rng.next_float() * 360.0;
            h.until_hooked = e.rng.next_int_between_inclusive(20, 80);
        }
    } else {
        h.until_lured = e.rng.next_int_between_inclusive(100, 600) - h.lure;
    }
}

pub fn of_mut(e: &mut Entity) -> Option<&mut Shot> {
    match &mut e.body {
        Body::Shot(s) => Some(s),
        _ => None,
    }
}

crate::saved!(Shot {
    left_owner, item, weapon, pickup, tip, damage, crit, pierce, stuck_in, ground_time, shake, life, dealt, loyalty, lifetime, aimed, push, power,
    from_crossbow, prey, fierce,
});
crate::saved!(Prey { who, way, steps, to });
crate::saved!(Cloud { radius, left, effects, breath, grows, wait, again, use_radius, use_time, potion, tint, look, drawn });

impl crate::save::Save for Pickup {
    fn save(&self) -> vs_net::nbt::Nbt {
        (*self as i8).into()
    }
    fn load(&mut self, n: &vs_net::nbt::Nbt) {
        *self = [Pickup::Nobody, Pickup::Anyone, Pickup::Creative][n.as_int().unwrap_or(0).clamp(0, 2) as usize];
    }
}
