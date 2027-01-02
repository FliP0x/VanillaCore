//! Habits of pandas, foxes, parrots, llamas, wolves, drowned and others that only a few kinds share.

use super::*;
use crate::entity::physics;
use crate::interact::Did;
use crate::loot::Case;
use crate::player::Player;
use crate::points::{BELL, HOME, JOBS};
use std::f32::consts::FRAC_PI_2;
use vs_data::ids::game_event;
use vs_net::nbt::Compound;

/// What such a mob keeps in mind.
#[derive(Debug, Default)]
pub struct Kept {
    /// Counters of a panda that its players see.
    pub unhappy: i32,
    pub sneeze: i32,
    pub eat: i32,
    pub flags: u8,
    rolled: i32,
    roll: [f64; 2],
    got_bamboo: bool,
    did_bite: bool,
    /// When a panda without bamboo may sulk again, and at whom it looks then.
    sulks_at: i32,
    blames: Option<i32>,
    /// The llama ahead in a caravan, and the one behind.
    head: Option<i32>,
    tail: Option<i32>,
    /// Ticks since a parrot last sat on a shoulder.
    walks: i32,
    /// A drowned on its way up.
    ashore: bool,
    /// Whom a fox trusts, and whether it is defending one of them.
    pub trusted: Vec<u128>,
    defends: bool,
}

crate::saved!(Kept { trusted });

#[derive(Clone, Copy, Debug)]
pub(super) enum Habit {
    PandaSit,
    PandaLie,
    PandaSneeze,
    PandaRoll,
    /// Jumps out of powder snow.
    Climb,
    Shelter { speed: f64 },
    ThroughVillage,
    Perch,
    Guard,
    GuardTrader,
    Shoulder,
    FollowMob { speed: f64, stop: f64, far: f64 },
    Caravan,
    Eggs { speed: f64, high: i32 },
    ToWater { speed: f64 },
    Beach { speed: f64, far: i32, high: i32 },
    SwimUp { speed: f64 },
    FindWater,
    Escort { boats: bool },
    Beg { far: f64 },
    BackToVillage { speed: f64, every: i32 },
}

mod panda {
    pub const SNEEZES: u8 = 2;
    pub const ROLLS: u8 = 4;
    pub const SITS: u8 = 8;
    pub const LIES: u8 = 16;
    pub const LAZY: i32 = 1;
    pub const WORRIED: i32 = 2;
    pub const PLAYFUL: i32 = 3;
    pub const WEAK: i32 = 5;
    pub const AGGRESSIVE: i32 = 6;
}

/// Flags of a fox.
mod fox {
    pub const SITS: u8 = 1;
    pub const CROUCHES: u8 = 4;
    pub const INTERESTED: u8 = 8;
    pub const POUNCES: u8 = 16;
    pub const SLEEPS: u8 = 32;
    pub const STUCK: u8 = 64;
}

pub(super) fn always(h: &Habit) -> bool {
    matches!(h, Habit::Climb | Habit::Eggs { .. } | Habit::Beach { .. })
}

/// Goals by the name of Mojang's class.
pub(super) fn translate(kind: u16, name: &str, g: &GoalInfo) -> Option<(u8, Habit)> {
    use Habit::*;
    let (n, speed) = (|k: &str| g.num(k), g.num("speedModifier"));
    Some(match name {
        "PandaSitGoal" => (MOVE, PandaSit),
        "PandaLieOnBackGoal" => (0, PandaLie),
        "PandaSneezeGoal" => (0, PandaSneeze),
        "PandaRollGoal" => (MOVE | LOOK | JUMP, PandaRoll),
        "ClimbOnTopOfPowderSnowGoal" if data().entity_tag(EntityTag::PowderSnowWalkableMobs, kind) => (JUMP, Climb),
        "SeekShelterGoal" => (MOVE, Shelter { speed }),
        "FoxStrollThroughVillageGoal" => (MOVE, ThroughVillage),
        "PerchAndSearchGoal" => (MOVE | LOOK, Perch),
        "DefendTrustedTargetGoal" => (AIM, Guard),
        "TraderLlamaDefendWanderingTraderGoal" => (AIM, GuardTrader),
        "LandOnOwnersShoulderGoal" => (0, Shoulder),
        "FollowMobGoal" => (MOVE | LOOK, FollowMob { speed, stop: n("stopDistance"), far: n("areaSize") }),
        "LlamaFollowCaravanGoal" => (MOVE, Caravan),
        "ZombieAttackTurtleEggGoal" => (MOVE | JUMP, Eggs { speed, high: n("verticalSearchRange") as i32 }),
        "DrownedGoToWaterGoal" => (MOVE, ToWater { speed }),
        "DrownedGoToBeachGoal" => (MOVE | JUMP, Beach { speed, far: n("searchRange") as i32, high: n("verticalSearchRange") as i32 }),
        "DrownedSwimUpGoal" => (0, SwimUp { speed }),
        "TryFindLiquidGoal" => (0, FindWater),
        "FollowPlayerRiddenEntityGoal" => (0, Escort { boats: g.text("entityTypeToFollow").ends_with("AbstractBoat") }),
        "BegGoal" => (LOOK, Beg { far: n("lookDistance") }),
        "MoveBackToVillageGoal" => (MOVE, BackToVillage { speed, every: n("interval") as i32 }),
        _ => return None,
    })
}

fn kept(e: &Entity) -> Option<&Kept> {
    mob::of(e)?.more.as_ref().map(|m| &m.kept)
}

fn kept_mut(e: &mut Entity) -> &mut Kept {
    &mut e.m().more.get_or_insert_default().kept
}

fn flags(e: &Entity) -> u8 {
    kept(e).map_or(0, |k| k.flags)
}

// ---- pandas ----

/// What the two genes of a panda make of it. Brown and weak ones need both.
fn nature(e: &Entity) -> i32 {
    mob::of(e).map_or(0, |m| if matches!(m.look, 4 | 5) && m.look != m.look2 { 0 } else { m.look })
}

/// `Panda.setAttributes`.
pub fn take_after(e: &mut Entity) {
    let n = nature(e);
    let Some(l) = &mut e.living else { return };
    let (health, speed) = (if n == panda::WEAK { 10.0 } else { 20.0 }, if n == panda::LAZY { 0.07f32 } else { 0.15 });
    l.set_base(&[(attr::MAX_HEALTH, health), (attr::MOVEMENT_SPEED, speed as f64)]);
    l.health = health as f32;
}

/// Whether a mob helps when one of its kind is hurt.
pub(super) fn joins_in(e: &Entity) -> bool {
    e.kind != entity::PANDA || nature(e) == panda::AGGRESSIVE
}

fn scared(e: &Entity, w: &World) -> bool {
    nature(e) == panda::WORRIED && w.env.thundering
}

/// `canPerformAction`.
pub(super) fn is_free(e: &Entity, w: &World) -> bool {
    let busy = kept(e).is_some_and(|k| k.flags & (panda::LIES | panda::ROLLS | panda::SITS) != 0 || k.eat > 0);
    !busy && !scared(e, w)
}

fn bamboo(w: &World, e: &Entity, far: f64) -> Option<i32> {
    let near = w.entities.find(&grow(e.aabb(), far), |o| matches!(&o.body, Body::Item(i) if i.delay == 0 && i.stack.tag(ItemTag::PandaEatsFromGround)));
    near.first().copied()
}

fn sit_down(e: &mut Entity) {
    if e.in_water() {
        return;
    }
    if let Some(l) = &mut e.living {
        l.input[2] = 0.0;
    }
    e.m().brain.halt = true;
    kept_mut(e).flags |= panda::SITS;
}

fn tick_panda(e: &mut Entity, w: &mut World) {
    let grounded = e.gear(Gear::Hand).is_empty() && w.griefing(e.block());
    if grounded && let Some(id) = w.entities.find(&inflate(e.aabb(), [1.0, 0.0, 1.0]), |o| matches!(&o.body, Body::Item(i) if i.delay == 0 && i.stack.tag(ItemTag::PandaEatsFromGround))).first().copied() {
        take_bamboo(e, w, id);
    }
    if nature(e) == panda::WORRIED {
        let thunder = w.env.thundering && !e.in_water();
        let k = kept_mut(e);
        if thunder {
            k.flags |= panda::SITS;
            k.eat = 0;
        } else if k.eat <= 0 {
            k.flags &= !panda::SITS;
        }
    }
    let target = alive(w, e.m().target).map(Entity::eyes);
    let k = kept_mut(e);
    if target.is_none() {
        (k.got_bamboo, k.did_bite) = (false, false);
    }
    if k.unhappy > 0 {
        let n = k.unhappy;
        k.unhappy -= 1;
        if let Some(at) = target {
            face(e, at, 90.0, 90.0);
        }
        if n == 29 || n == 14 {
            e.sound(w, sound::ENTITY_PANDA_CANT_BREED, 1.0, 1.0);
        }
    }
    if flags(e) & panda::SNEEZES != 0 {
        let k = kept_mut(e);
        k.sneeze += 1;
        if k.sneeze > 20 {
            k.sneeze = 0;
            k.flags &= !panda::SNEEZES;
            sneezed(e, w);
        } else if k.sneeze == 1 {
            e.sound(w, sound::ENTITY_PANDA_PRE_SNEEZE, 1.0, 1.0);
        }
    }
    if flags(e) & panda::ROLLS != 0 { roll(e) } else { kept_mut(e).rolled = 0 }
    if flags(e) & panda::SITS != 0 {
        e.pitch = 0.0;
    }
    munch(e, w);
}

/// `Panda.pickUpItem`: takes all of it.
fn take_bamboo(e: &mut Entity, w: &mut World, id: i32) {
    let Some(Body::Item(i)) = w.entities.get(id).map(|o| &o.body) else { return };
    let (it, from) = (i.stack.clone(), i.thrower);
    e.tell_all(w, crate::player::take_packet(id, e.id, it.count));
    if let Some(p) = from.and_then(|u| w.entities.by_uuid(u)) {
        w.feat(p, Feat::Gave(Snap::of(e), it.item));
    }
    if let Some(h) = e.gear_mut(Gear::Hand) {
        *h = it;
    }
    e.m().drops[Gear::Hand as usize] = 2.0;
    w.remove_entity(id);
}

fn roll(e: &mut Entity) {
    let (small, on_ground, v) = (e.is_baby(), e.on_ground, e.vel);
    let a = (e.yaw * (std::f32::consts::PI / 180.0)) as f64;
    let k = kept_mut(e);
    k.rolled += 1;
    match k.rolled {
        33.. => k.flags &= !panda::ROLLS,
        1 => {
            let by = if small { 0.1f32 } else { 0.2 };
            k.roll = [v[0] + (-mth::sin(a) * by) as f64, v[2] + (mth::cos(a) * by) as f64];
            e.vel = [k.roll[0], 0.27, k.roll[1]];
        }
        7 | 15 | 23 => e.vel = [0.0, if on_ground { 0.27 } else { v[1] }, 0.0],
        _ => e.vel = [k.roll[0], v[1], k.roll[1]],
    }
}

fn sneezed(e: &mut Entity, w: &mut World) {
    e.sound(w, sound::ENTITY_PANDA_SNEEZE, 1.0, 1.0);
    let id = e.id;
    let startled = w.entities.find(&grow(e.aabb(), 10.0), |o| o.kind == entity::PANDA && o.id != id && !o.is_baby() && o.on_ground && !o.in_water());
    for o in startled {
        w.with_entity(o, |w, o| {
            if is_free(o, w) {
                o.jump(w);
            }
        });
    }
    if w.env.rules.mob_drops {
        let case = Case { pos: e.block(), this: Some(e.describe(w)), ..Default::default() };
        for s in w.loot("gameplay/panda_sneeze", &case) {
            w.let_fall(e, e.pos, s);
        }
    }
}

/// `Panda.handleEating`.
fn munch(e: &mut Entity, w: &mut World) {
    let (empty, sits) = (e.gear(Gear::Hand).is_empty(), flags(e) & panda::SITS != 0);
    let eats = kept(e).is_some_and(|k| k.eat > 0);
    if !eats && sits && !scared(e, w) && !empty && e.rng.next_int_bounded(80) == 1 {
        kept_mut(e).eat = 1;
    } else if empty || !sits {
        kept_mut(e).eat = 0;
    }
    let n = kept_mut(e).eat;
    if n <= 0 {
        return;
    }
    if n % 5 == 0 {
        let loud = 0.5 + 0.5 * e.rng.next_int_bounded(2) as f32;
        let pitch = e.spread() * 0.2 + 1.0;
        e.sound(w, sound::ENTITY_PANDA_EAT, loud, pitch);
    }
    if n > 80 && e.rng.next_int_bounded(20) == 1 {
        if n > 100 && e.gear(Gear::Hand).tag(ItemTag::PandaEatsFromGround) {
            if let Some(h) = e.gear_mut(Gear::Hand) {
                *h = Stack::EMPTY;
            }
            w.notice_at(game_event::EAT, e.pos, e, None);
            kept_mut(e).flags &= !panda::SITS;
        }
        kept_mut(e).eat = 0;
        return;
    }
    kept_mut(e).eat = n + 1;
}

/// `Panda.mobInteract`. `feed` is what works for every animal.
pub fn panda_meets(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool, feed: fn(&mut Entity, &mut Entity, &mut World, bool) -> Did) -> Did {
    if scared(t, w) {
        return Did::Pass;
    }
    if flags(t) & panda::LIES != 0 {
        kept_mut(t).flags &= !panda::LIES;
        return Did::Done;
    }
    let it = e.p().inv.hand(off).clone();
    if !it.tag(ItemTag::PandaFood) {
        return if t.is_baby() { feed(t, e, w, off) } else { Did::Pass };
    }
    if t.m().target.is_some() {
        kept_mut(t).got_bamboo = true;
    }
    let grows = super::super::mob::can_grow(t);
    if t.is_baby() && !grows {
        return Did::Pass;
    }
    if grows || t.m().age == 0 && t.m().love <= 0 {
        return match feed(t, e, w, off) {
            Did::Done => Did::Told,
            d => d,
        };
    }
    if flags(t) & panda::SITS != 0 || t.in_water() {
        return Did::Pass;
    }
    sit_down(t);
    kept_mut(t).eat = 1;
    let old = t.gear_mut(Gear::Hand).map(|h| std::mem::replace(h, it.with_count(1)));
    if let Some(old) = old.filter(|s| !s.is_empty() && !e.creative()) {
        w.spawn_item(t.pos, old);
    }
    if !e.creative() {
        e.p().inv.hand_mut(off).shrink(1);
    }
    Did::Told
}

// ---- foxes ----

pub(super) fn trusts(e: &Entity, o: &Entity) -> bool {
    kept(e).is_some_and(|k| k.trusted.contains(&o.uuid))
}

/// Whether a fox has no reason to run from somebody.
pub(super) fn at_ease(e: &Entity, o: &Entity) -> bool {
    e.kind == entity::FOX && (o.flags.sneaking && o.player().is_some() || o.has_bit(bit::TAME) || trusts(e, o))
}

/// Young foxes trust those who fed their parents.
pub fn befriend(e: &mut Entity, who: impl Iterator<Item = u128>) {
    let k = kept_mut(e);
    for u in who {
        if !k.trusted.contains(&u) {
            k.trusted.push(u);
        }
    }
}

fn fox_flags(e: &Entity) -> u8 {
    mob::of(e).and_then(|m| m.more.as_ref()).map_or(0, |m| m.flags)
}

/// `clearStates`.
fn come_to(e: &mut Entity) {
    let m = e.m().more.get_or_insert_default();
    m.flags = 0;
    m.kept.defends = false;
}

// ---- parrots ----

/// What a parrot makes of the voices of other mobs.
const IMITATED: [(u16, u16); 42] = [
    (entity::BLAZE, sound::ENTITY_PARROT_IMITATE_BLAZE),
    (entity::BOGGED, sound::ENTITY_PARROT_IMITATE_BOGGED),
    (entity::BREEZE, sound::ENTITY_PARROT_IMITATE_BREEZE),
    (entity::CAMEL_HUSK, sound::ENTITY_PARROT_IMITATE_CAMEL_HUSK),
    (entity::CREAKING, sound::ENTITY_PARROT_IMITATE_CREAKING),
    (entity::CREEPER, sound::ENTITY_PARROT_IMITATE_CREEPER),
    (entity::DROWNED, sound::ENTITY_PARROT_IMITATE_DROWNED),
    (entity::ELDER_GUARDIAN, sound::ENTITY_PARROT_IMITATE_ELDER_GUARDIAN),
    (entity::ENDER_DRAGON, sound::ENTITY_PARROT_IMITATE_ENDER_DRAGON),
    (entity::ENDERMITE, sound::ENTITY_PARROT_IMITATE_ENDERMITE),
    (entity::EVOKER, sound::ENTITY_PARROT_IMITATE_EVOKER),
    (entity::FROSTBITE, sound::ENTITY_PARROT_IMITATE_FROSTBITE),
    (entity::GHAST, sound::ENTITY_PARROT_IMITATE_GHAST),
    (entity::GUARDIAN, sound::ENTITY_PARROT_IMITATE_GUARDIAN),
    (entity::HOGLIN, sound::ENTITY_PARROT_IMITATE_HOGLIN),
    (entity::HUSK, sound::ENTITY_PARROT_IMITATE_HUSK),
    (entity::ILLUSIONER, sound::ENTITY_PARROT_IMITATE_ILLUSIONER),
    (entity::MAGMA_CUBE, sound::ENTITY_PARROT_IMITATE_MAGMA_CUBE),
    (entity::PHANTOM, sound::ENTITY_PARROT_IMITATE_PHANTOM),
    (entity::PARCHED, sound::ENTITY_PARROT_IMITATE_PARCHED),
    (entity::PIGLIN, sound::ENTITY_PARROT_IMITATE_PIGLIN),
    (entity::PIGLIN_BRUTE, sound::ENTITY_PARROT_IMITATE_PIGLIN_BRUTE),
    (entity::PILLAGER, sound::ENTITY_PARROT_IMITATE_PILLAGER),
    (entity::RAVAGER, sound::ENTITY_PARROT_IMITATE_RAVAGER),
    (entity::SHULKER, sound::ENTITY_PARROT_IMITATE_SHULKER),
    (entity::SILVERFISH, sound::ENTITY_PARROT_IMITATE_SILVERFISH),
    (entity::SKELETON, sound::ENTITY_PARROT_IMITATE_SKELETON),
    (entity::SLIME, sound::ENTITY_PARROT_IMITATE_SLIME),
    (entity::SPIDER, sound::ENTITY_PARROT_IMITATE_SPIDER),
    (entity::STRAY, sound::ENTITY_PARROT_IMITATE_STRAY),
    (entity::VEX, sound::ENTITY_PARROT_IMITATE_VEX),
    (entity::VINDICATOR, sound::ENTITY_PARROT_IMITATE_VINDICATOR),
    (entity::WARDEN, sound::ENTITY_PARROT_IMITATE_WARDEN),
    (entity::WITCH, sound::ENTITY_PARROT_IMITATE_WITCH),
    (entity::WITHER, sound::ENTITY_PARROT_IMITATE_WITHER),
    (entity::WITHER_SKELETON, sound::ENTITY_PARROT_IMITATE_WITHER_SKELETON),
    (entity::ZOGLIN, sound::ENTITY_PARROT_IMITATE_ZOGLIN),
    (entity::ZOMBIE, sound::ENTITY_PARROT_IMITATE_ZOMBIE),
    (entity::ZOMBIE_HORSE, sound::ENTITY_PARROT_IMITATE_ZOMBIE_HORSE),
    (entity::ZOMBIE_NAUTILUS, sound::ENTITY_PARROT_IMITATE_ZOMBIE_NAUTILUS),
    (entity::ZOMBIE_VILLAGER, sound::ENTITY_PARROT_IMITATE_ZOMBIE_VILLAGER),
    (entity::CAVE_SPIDER, sound::ENTITY_PARROT_IMITATE_SPIDER),
];

/// `Parrot.imitateNearbyMobs`.
fn imitate(e: &mut Entity, w: &mut World) -> bool {
    if e.is_dead() || w.random(2) != 0 {
        return false;
    }
    let known = |k: u16| IMITATED.iter().any(|i| i.0 == k);
    let near = w.entities.find(&grow(e.aabb(), 20.0), |o| !o.flags.silent && known(o.kind) && o.id != e.id && !o.is_dead());
    if near.is_empty() {
        return false;
    }
    let n = w.random(near.len() as i32) as usize;
    let kind = w.entities.get(near[n]).map_or(0, |o| o.kind);
    let pitch = (w.rng.next_float() - w.rng.next_float()) * 0.2 + 1.0;
    if let Some(s) = IMITATED.iter().find(|i| i.0 == kind) {
        e.sound_for_all(w, s.1, 0.7, pitch);
    }
    true
}

/// `Parrot.getAmbient`.
fn chatter(w: &mut World) -> u16 {
    if w.env.difficulty > 0 && w.random(1000) == 0 {
        let n = w.random(IMITATED.len() as i32) as usize;
        return IMITATED[n].1;
    }
    sound::ENTITY_PARROT_AMBIENT
}

/// `ServerPlayer.setEntityOnShoulder`.
fn sit_on(p: &mut Entity, w: &World, bird: Compound) -> bool {
    if p.vehicle.is_some() || !p.on_ground || p.in_water() || p.in_powder_snow {
        return false;
    }
    let now = w.env.game_time;
    let me: &mut Player = p.p();
    let Some(s) = me.perched.iter_mut().find(|s| s.is_none()) else { return false };
    *s = Some(bird);
    me.perched_at = now;
    true
}

/// `handleShoulderEntities`.
pub fn shoulders(e: &mut Entity, w: &mut World) {
    if e.p().perched.iter().all(Option::is_none) {
        return;
    }
    for i in 0..2 {
        if e.p().perched[i].is_some() && e.rng.next_int_bounded(200) == 0 && !imitate(e, w) {
            let s = chatter(w);
            let pitch = e.spread() * 0.2 + 1.0;
            e.sound_for_all(w, s, 1.0, pitch);
        }
    }
    let sleeps = e.living.as_ref().is_some_and(|l| l.sleeping.is_some());
    if e.fall > 0.5 || e.in_water() || e.p().flying || sleeps || e.in_powder_snow {
        shake_off(e, w);
    }
}

/// `removeEntitiesOnShoulder`.
pub fn shake_off(e: &mut Entity, w: &mut World) {
    if e.p().perched.iter().all(Option::is_none) || e.p().perched_at + 20 >= w.env.game_time {
        return;
    }
    let at = add(e.pos, [0.0, 0.7f32 as f64, 0.0]);
    for bird in std::mem::take(&mut e.p().perched).into_iter().flatten() {
        w.load_moved(&bird, at);
    }
}

/// Which parrot sits there, as players see it.
pub fn plumage(bird: &Option<Compound>) -> i32 {
    let look = bird.as_ref().and_then(|b| b.compound(crate::save::OWN)?.compound("body")?.int("look"));
    if bird.is_some() { look.unwrap_or(0) as i32 + 1 } else { 0 }
}

// ---- the voice, and every tick ----

/// What these mobs say, or `None` if they are like the rest. The number is how loud.
pub fn ambient(e: &mut Entity, w: &mut World) -> Option<(u16, f32)> {
    Some(match e.kind {
        entity::PANDA => (
            match nature(e) {
                panda::AGGRESSIVE => sound::ENTITY_PANDA_AGGRESSIVE_AMBIENT,
                panda::WORRIED => sound::ENTITY_PANDA_WORRIED_AMBIENT,
                _ => sound::ENTITY_PANDA_AMBIENT,
            },
            1.0,
        ),
        entity::PARROT => (chatter(w), 1.0),
        entity::FOX if fox_flags(e) & fox::SLEEPS != 0 => (sound::ENTITY_FOX_SLEEP, 1.0),
        entity::FOX if w.env.sky_darken() >= 4 && e.rng.next_float() < 0.1 => {
            let b = grow(e.aabb(), 16.0);
            let near = w.entities.players.iter().filter_map(|p| w.entities.get(*p)).any(|p| !p.is_spectator() && overlap(&b, &p.aabb()));
            if near { (sound::ENTITY_FOX_AMBIENT, 1.0) } else { (sound::ENTITY_FOX_SCREECH, 2.0) }
        }
        _ => return None,
    })
}

/// What happens at the end of a tick.
pub(super) fn after(e: &mut Entity, w: &mut World) {
    match e.kind {
        entity::PANDA => tick_panda(e, w),
        entity::PARROT => {
            kept_mut(e).walks += 1;
            if w.random(400) == 0 {
                imitate(e, w);
            }
        }
        entity::DROWNED => {
            let swims = e.water.eyes && e.in_water() && likes_to_swim(e, w);
            e.flags.swimming = swims;
        }
        entity::FOX => {
            if kept(e).is_some_and(|k| k.defends) && alive(w, e.m().target).is_none() {
                kept_mut(e).defends = false;
            }
        }
        _ => {}
    }
}

/// A panda that is hurt gets up.
pub fn hurt(e: &mut Entity) {
    kept_mut(e).flags &= !panda::SITS;
}

/// After a successful bite.
pub(super) fn has_bitten(e: &mut Entity, w: &mut World) {
    match e.kind {
        entity::PANDA => {
            if nature(e) != panda::AGGRESSIVE {
                kept_mut(e).did_bite = true;
            }
            e.sound(w, sound::ENTITY_PANDA_BITE, 1.0, 1.0);
        }
        entity::DOLPHIN => e.sound(w, sound::ENTITY_DOLPHIN_ATTACK, 1.0, 1.0),
        entity::RABBIT if mob::of(e).is_some_and(|m| m.look == mob::KILLER) => {
            let pitch = e.spread() * 0.2 + 1.0;
            e.sound(w, sound::ENTITY_RABBIT_ATTACK, 1.0, pitch);
        }
        _ => {}
    }
}

// ---- drowned ----

/// `Drowned.wantsToSwim`.
pub(super) fn likes_to_swim(e: &Entity, w: &World) -> bool {
    kept(e).is_some_and(|k| k.ashore) || mob::of(e).and_then(|m| w.entities.get(m.target?)).is_some_and(Entity::in_water)
}

/// `Drowned.okTarget`: by day they leave those on land alone.
pub(super) fn within_reach(t: &Entity, w: &World) -> bool {
    w.env.sky_darken() >= 4 || t.in_water()
}

impl Ctl {
    /// `DrownedMoveControl`. False if it walks like others.
    pub(super) fn move_drowned(&mut self, e: &mut Entity, w: &World) -> bool {
        if !e.in_water() || !likes_to_swim(e, w) {
            if !e.on_ground {
                e.vel[1] -= 0.008;
            }
            return false;
        }
        let above = mob::of(e).and_then(|m| w.entities.get(m.target?)).is_some_and(|t| t.pos[1] > e.pos[1]);
        if above || kept(e).is_some_and(|k| k.ashore) {
            e.vel[1] += 0.002;
        }
        if self.step != Step::Go || self.idle() {
            set_speed(e, 0.0);
            return true;
        }
        let d = sub(self.want, e.pos);
        e.yaw = turn_wrapped(e.yaw, yaw_of(d[0], d[2]), 90.0);
        let want = (self.speed * e.attr(attr::MOVEMENT_SPEED)) as f32;
        let now = e.living.as_ref().map_or(0.0, |l| l.speed);
        let speed = now + 0.125 * (want - now);
        set_speed(e, speed);
        if let Some(l) = &mut e.living {
            l.body_yaw = e.yaw;
        }
        let v = speed as f64;
        e.vel = add(e.vel, [v * d[0] * 0.005, v * (d[1] / len(d).max(1e-9)) * 0.1, v * d[2] * 0.005]);
        true
    }
}

// ---- villages ----

/// The sections around with a taken bed, bell or work block.
fn homes(w: &World, p: BlockPos, reach: i32) -> Vec<[i32; 3]> {
    const VILLAGE: u32 = JOBS | 1 << HOME | 1 << BELL;
    let (cx, cy, cz) = (p.x >> 4, p.y >> 4, p.z >> 4);
    let mut l = Vec::new();
    for x in cx - reach..=cx + reach {
        for z in cz - reach..=cz + reach {
            let Some(c) = w.chunks.get(&crate::pos::ChunkPos { x, z }) else { continue };
            l.extend(c.points.iter().filter(|q| q.taken > 0 && VILLAGE >> q.kind & 1 != 0).map(|q| [x, q.at.y >> 4, z]).filter(|s| (s[1] - cy).abs() <= reach));
        }
    }
    l.sort_unstable();
    l.dedup();
    l
}

/// `sectionsToVillage`: 7 if it is further than anybody cares.
fn steps_home(homes: &[[i32; 3]], s: [i32; 3]) -> i32 {
    homes.iter().map(|h| (0..3).map(|i| (h[i] - s[i]).abs()).max().unwrap_or(0)).min().unwrap_or(7).min(7)
}

fn section(p: BlockPos) -> [i32; 3] {
    [p.x >> 4, p.y >> 4, p.z >> 4]
}

fn is_turtle_egg(w: &World, p: BlockPos) -> bool {
    w.get(p).is(block::TURTLE_EGG)
}

fn trail(w: &World, id: i32) -> (Option<i32>, Option<i32>, bool) {
    let Some(e) = w.entities.get(id) else { return (None, None, false) };
    let k = kept(e);
    (k.and_then(|k| k.head), k.and_then(|k| k.tail), e.leash().is_some())
}

impl Turn<'_> {
    /// Conditions of some kinds on goals that others have, too.
    pub(super) fn habit_allows(&mut self, g: &Goal) -> bool {
        let e = &*self.e;
        match (e.kind, g) {
            (entity::PANDA, Goal::Melee { .. } | Goal::LookAt { .. }) => is_free(e, self.w),
            (entity::PANDA, Goal::Avoid { .. }) => nature(e) == panda::WORRIED && is_free(e, self.w),
            (entity::FOX, Goal::Melee { .. }) => fox_flags(e) & (fox::SITS | fox::SLEEPS | fox::CROUCHES | fox::STUCK) == 0,
            (entity::FOX, Goal::LookAt { .. }) => fox_flags(e) & (fox::STUCK | fox::INTERESTED) == 0,
            (entity::FOX, Goal::Avoid { .. }) => !kept(e).is_some_and(|k| k.defends),
            (entity::DROWNED, Goal::Melee { .. }) => mob::of(e).and_then(|m| self.w.entities.get(m.target?)).is_some_and(|t| within_reach(t, self.w)),
            (entity::RABBIT, Goal::Melee { .. } | Goal::Revenge { .. } | Goal::Nearest { .. }) => mob::of(e).is_some_and(|m| m.look == mob::KILLER),
            (entity::HAPPY_GHAST, Goal::Panic { .. } | Goal::Tempt { .. }) => e.is_baby(),
            (entity::FROG, Goal::Stroll { .. }) => !e.in_water(),
            (entity::HAPPY_GHAST, Goal::Float) => glad::waits(e) == 0,
            (entity::RABBIT, Goal::Avoid { .. }) => mob::of(e).is_some_and(|m| m.look != mob::KILLER),
            _ => true,
        }
    }

    /// Whether such a condition ends a goal.
    pub(super) fn habit_ends(&mut self, g: &Goal) -> bool {
        match (self.e.kind, g) {
            (entity::PANDA, Goal::Panic { .. }) if flags(self.e) & panda::SITS != 0 => {
                self.c.halt();
                true
            }
            (entity::PANDA, Goal::Revenge { .. }) => kept(self.e).is_some_and(|k| k.got_bamboo || k.did_bite),
            (entity::FOX, Goal::LookAt { .. }) | (entity::DROWNED, Goal::Melee { .. }) => !self.habit_allows(g),
            _ => false,
        }
    }

    /// At whom a panda looks because it wants bamboo.
    pub(super) fn blamed(&mut self) -> Option<i32> {
        self.e.m().more.as_mut()?.kept.blames.take()
    }

    /// `PandaBreedGoal.canUse`: only with bamboo around.
    pub(super) fn agrees(&mut self) -> bool {
        if self.e.kind != entity::PANDA {
            return true;
        }
        if kept_mut(self.e).unhappy != 0 {
            return false;
        }
        let at = self.e.block();
        if (0..3).any(|y| (-7..=7).any(|x| (-7..=7).any(|z| self.w.get(at.add(x, y, z)).is(block::BAMBOO)))) {
            return true;
        }
        let now = self.e.ticks;
        if kept_mut(self.e).sulks_at <= now {
            let e = &*self.e;
            let who = nearest(self.w, e, &Who::Player, [0.0; 3], |p| !p.is_spectator() && dist2(p.pos, e.pos) <= 64.0);
            let k = kept_mut(self.e);
            (k.unhappy, k.sulks_at, k.blames) = (32, now + 600, who);
        }
        false
    }

    /// `FleeSunGoal.getHidePos`.
    pub(super) fn shade(&mut self) -> Option<V3> {
        let p = self.e.block();
        for _ in 0..10 {
            let (x, y, z) = (self.e.rng.next_int_bounded(20) - 10, self.e.rng.next_int_bounded(6) - 3, self.e.rng.next_int_bounded(20) - 10);
            let q = p.add(x, y, z);
            if !self.w.sees_sky(q) && likes(self.e, self.w, q) < 0.0 {
                return Some(q.center());
            }
        }
        None
    }

    /// Where parrots and bees fly to: close above the ground ahead, or else through the air. Parrots prefer trees.
    pub(super) fn fly_spot(&mut self) -> Option<V3> {
        let parrot = self.e.kind == entity::PARROT;
        if parrot {
            let wet = if self.e.in_water() { somewhere(self.e, self.w, 15, 15, true, None) } else { None };
            let p = if self.e.rng.next_float() >= 0.001 { self.tree() } else { wet };
            if p.is_some() {
                return p;
            }
        }
        let look = more::heading(self.e, self.w).unwrap_or_else(|| self.e.look());
        self.fly_ahead(look, true, 8, 7).or_else(|| self.fly_ahead(look, false, 8, 4))
    }

    fn tree(&self) -> Option<V3> {
        let [x, y, z] = self.e.pos;
        let (me, lo, hi) = (self.e.block(), block_at([x - 3.0, y - 6.0, z - 3.0]), block_at([x + 3.0, y + 6.0, z + 3.0]));
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let p = BlockPos::new(x, y, z);
                    let below = self.w.get(p.rel(Dir::Down));
                    if (below.block_info().leaves || below.tag(T::Logs)) && p != me && self.w.get(p).is_air() && self.w.get(p.rel(Dir::Up)).is_air() {
                        return Some([x as f64 + 0.5, y as f64, z as f64 + 0.5]);
                    }
                }
            }
        }
        None
    }

    /// `HoverRandomPos` and `AirAndWaterRandomPos`.
    pub(super) fn fly_ahead(&mut self, look: V3, low: bool, wide: i32, high: i32) -> Option<V3> {
        let wide = wide as f64;
        let home = bound(self.e);
        let strict = home.is_some_and(|h| near_bound(self.e, h, wide));
        let solid = |w: &World, p: BlockPos| !w.get(p).collision().is_empty();
        let middle = mth::atan2(look[2], look[0]) - FRAC_PI_2 as f64;
        let mut best: Option<(f32, BlockPos)> = None;
        for _ in 0..10 {
            let a = middle + ((2.0 * self.e.rng.next_float() - 1.0) * FRAC_PI_2) as f64;
            let far = self.e.rng.next_double().sqrt() * wide * std::f32::consts::SQRT_2 as f64;
            let (x, z) = (-far * a.sin(), far * a.cos());
            if x.abs() > wide || z.abs() > wide {
                continue;
            }
            let y = self.e.rng.next_int_bounded(2 * high + 1) - high - if low { 0 } else { 2 };
            let mut by = [x.floor(), y as f64, z.floor()];
            if let Some((h, _)) = home {
                // A little towards home.
                for (a, h) in [(0, h.x), (2, h.z)] {
                    let pull = self.e.rng.next_double() * wide / 2.0;
                    by[a] += if self.e.pos[a] > h as f64 { -pull } else { pull };
                }
            }
            let mut p = block_at(add(self.e.pos, by));
            if !self.w.inside(p.y) || !self.w.loaded(p) || strict && !within_bound(self.e, p) {
                continue;
            }
            if low && !if self.e.kind == entity::BEE { !self.w.get(p.rel(Dir::Down)).is_air() } else { solid(self.w, p) } {
                continue;
            }
            let more = if low { self.e.rng.next_int_bounded(3) + 1 } else { 0 };
            if solid(self.w, p) {
                while p.y < self.w.high() && solid(self.w, p) {
                    p = p.rel(Dir::Up);
                }
                for _ in 0..more {
                    if solid(self.w, p.rel(Dir::Up)) {
                        break;
                    }
                    p = p.rel(Dir::Up);
                }
            }
            if low && self.w.get(p).is_water() || path::cost(self.e.kind, path::way_at(self.w, p.x, p.y, p.z)) != 0.0 {
                continue;
            }
            let good = likes(self.e, self.w, p);
            if best.is_none_or(|b| good > b.0) {
                best = Some((good, p));
            }
        }
        best.map(|(_, p)| [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5])
    }

    /// Whether a fox may roam now.
    fn roams(&mut self) -> bool {
        fox_flags(self.e) & (fox::SITS | fox::SLEEPS) == 0 && !kept(self.e).is_some_and(|k| k.defends) && self.target().is_none()
    }

    /// `StrollThroughVillageGoal`.
    fn village_spot(&mut self) -> Option<BlockPos> {
        let at = self.e.block();
        if !self.w.near_village(at, 6) {
            return None;
        }
        let homes = homes(self.w, at, 8);
        let mut best: Option<(i32, BlockPos)> = None;
        for _ in 0..10 {
            let mut r = |n: i32| self.e.rng.next_int_bounded(2 * n + 1) - n;
            let mut p = at.add(r(15), r(7), r(15));
            if !self.w.loaded(p) {
                continue;
            }
            while p.y < self.w.high() && !self.w.get(p).collision().is_empty() {
                p = p.rel(Dir::Up);
            }
            let far = steps_home(&homes, section(p));
            if path::way_at(self.w, p.x, p.y, p.z) == Way::Walkable && best.is_none_or(|b| far < b.0) {
                best = Some((far, p));
            }
        }
        best.map(|b| b.1)
    }

    fn begs_from(&mut self, far: f64) -> Option<i32> {
        let e = &*self.e;
        let c = &mut *self.c;
        let w = &*self.w;
        nearest(w, e, &Who::Player, [0.0; 3], |p| !p.is_spectator() && dist2(p.pos, e.pos) <= far * far && c.sees(w, e, p.id))
    }

    fn tasty(&self, p: i32) -> bool {
        let food = &self.e.info().mob.as_ref().map(|m| &m.food);
        let good = |s: &Stack| s.is(item::BONE) || food.is_some_and(|f| f.contains(&s.item));
        self.w.entities.get(p).is_some_and(|p| good(p.gear(Gear::Hand)) || good(p.gear(Gear::OffHand)))
    }

    /// The player who drives a boat or a nautilus close by.
    fn captain(&self, boats: bool) -> Option<i32> {
        let mut found = None;
        self.w.entities.visit(&grow(self.e.aabb(), 5.0), |o| {
            if if boats { o.is_boat() } else { matches!(o.kind, entity::NAUTILUS | entity::ZOMBIE_NAUTILUS) } {
                found = found.or(o.riders.first().copied().filter(|r| self.sails(*r)));
            }
            found.is_none()
        });
        found
    }

    fn sails(&self, p: i32) -> bool {
        self.w.entities.get(p).is_some_and(|p| p.player().is_some() && p.vehicle.is_some() && flat2(p.known_move()).sqrt() > 1.0e-5)
    }

    /// `firstIsLeashed`.
    fn is_led(&self, id: i32) -> bool {
        let mut at = id;
        for _ in 0..=9 {
            let Some(h) = trail(self.w, at).0 else { return false };
            if trail(self.w, h).2 {
                return true;
            }
            at = h;
        }
        false
    }

    fn egg_close(&self) -> Option<BlockPos> {
        let p = self.e.block();
        [p, p.add(0, -1, 0), p.add(-1, 0, 0), p.add(1, 0, 0), p.add(0, 0, -1), p.add(0, 0, 1), p.add(0, -2, 0)].into_iter().find(|q| is_turtle_egg(self.w, *q))
    }

    /// The closest turtle egg. Looks into whole sections first, so that zombies far from any beach cost next to nothing.
    fn egg_far(&mut self, m: &mut Memo, high: i32) -> bool {
        const FAR: i32 = 24;
        let at = self.e.block();
        let rows = (at.y - 1 - high) >> 4..=(at.y - 1 + high) >> 4;
        let any = ((at.x - FAR) >> 4..=(at.x + FAR) >> 4).any(|x| {
            ((at.z - FAR) >> 4..=(at.z + FAR) >> 4).any(|z| {
                let c = self.w.chunks.get(&crate::pos::ChunkPos { x, z });
                c.is_some_and(|c| c.own_sections().any(|(y, s)| rows.contains(&y) && s.may_hold(|s| s.is(block::TURTLE_EGG))))
            })
        });
        let good = |w: &World, p: BlockPos| is_turtle_egg(w, p) && w.get(p.add(0, 1, 0)).is_air() && w.get(p.add(0, 2, 0)).is_air();
        match any.then(|| self.spot(FAR, high, 0, good)).flatten() {
            Some(p) => {
                m.at = p.corner();
                true
            }
            None => false,
        }
    }

    pub(super) fn habit_wants(&mut self, h: Habit, m: &mut Memo) -> bool {
        use Habit::*;
        match h {
            PandaSit => {
                let free = m.c <= self.e.ticks && !self.e.is_baby() && !self.e.in_water() && is_free(self.e, self.w) && kept(self.e).is_none_or(|k| k.unhappy <= 0);
                free && (!self.e.gear(Gear::Hand).is_empty() || bamboo(self.w, self.e, 6.0).is_some())
            }
            PandaLie => m.c < self.e.ticks && nature(self.e) == panda::LAZY && is_free(self.e, self.w) && self.e.rng.next_int_bounded(half(400)) == 1,
            PandaSneeze => {
                let young = self.e.is_baby() && is_free(self.e, self.w);
                young && (nature(self.e) == panda::WEAK && self.e.rng.next_int_bounded(half(500)) == 1 || self.e.rng.next_int_bounded(half(6000)) == 1)
            }
            PandaRoll => {
                let playful = nature(self.e) == panda::PLAYFUL;
                if !(self.e.is_baby() || playful) || !self.e.on_ground || !is_free(self.e, self.w) {
                    return false;
                }
                let a = (self.e.yaw * (std::f32::consts::PI / 180.0)) as f64;
                let step = |v: f32| if v.abs() > 0.5 { v.signum() as i32 } else { 0 };
                let ahead = self.e.block().add(step(-mth::sin(a)), -1, step(mth::cos(a)));
                self.w.get(ahead).is_air() || playful && self.e.rng.next_int_bounded(half(60)) == 1 || self.e.rng.next_int_bounded(half(500)) == 1
            }
            Climb => {
                if !self.e.in_powder_snow && !self.e.was_in_powder_snow {
                    return false;
                }
                let above = self.w.get(self.e.block().rel(Dir::Up));
                above.is(block::POWDER_SNOW) || above.collision().is_empty()
            }
            Shelter { .. } => {
                if fox_flags(self.e) & fox::SLEEPS != 0 || self.target().is_some() {
                    return false;
                }
                let at = self.e.block();
                let open = self.w.sees_sky(at);
                if !(self.w.env.thundering && open) {
                    // Starts at 50, so that 0 means a fresh memory.
                    if m.a == 0 {
                        m.a = half(100) + 1;
                    }
                    if m.a > 1 {
                        m.a -= 1;
                        return false;
                    }
                    m.a = 101;
                    if self.w.env.sky_darken() >= 4 || !open || self.w.is_village(at) {
                        return false;
                    }
                }
                self.shade().is_some_and(|p| {
                    m.at = p;
                    true
                })
            }
            ThroughVillage => {
                if self.driven() || self.w.env.sky_darken() < 4 || !self.chance(half(200)) || !self.roams() {
                    return false;
                }
                self.village_spot().is_some_and(|p| {
                    m.at = p.corner();
                    true
                })
            }
            Perch => {
                let calm = self.e.living.as_ref().is_some_and(|l| l.attacker.is_none()) && self.e.rng.next_float() < 0.02;
                calm && fox_flags(self.e) & (fox::SLEEPS | fox::POUNCES | fox::CROUCHES) == 0 && self.target().is_none() && self.c.idle() && !self.wary()
            }
            Guard => {
                if !self.chance(half(10)) {
                    return false;
                }
                let friend = kept(self.e).and_then(|k| k.trusted.iter().find_map(|u| self.w.entities.by_uuid(*u)));
                self.avenges(friend, m, range(self.e)) && !m.who.and_then(|t| self.w.entities.get(t)).is_some_and(|t| trusts(self.e, t))
            }
            GuardTrader => {
                let trader = self.e.leash().filter(|l| self.w.entities.get(*l).is_some_and(|l| l.kind == entity::WANDERING_TRADER));
                self.avenges(trader, m, f64::MAX)
            }
            Shoulder => {
                let Some(o) = self.owner().and_then(|o| self.w.entities.get(o)) else { return false };
                let ok = !o.is_spectator() && !o.player().is_some_and(|p| p.flying) && !o.in_water() && !o.in_powder_snow;
                ok && !mob::of(self.e).is_some_and(|m| m.sitting) && kept(self.e).is_some_and(|k| k.walks > 100)
            }
            FollowMob { far, .. } => {
                let kind = self.e.kind;
                let mut found = None;
                self.w.entities.visit(&grow(self.e.aabb(), far), |o| {
                    if o.kind != kind && o.info().mob.is_some() && !o.is_dead() && !o.flags.invisible {
                        found = Some(o.id);
                    }
                    found.is_none()
                });
                m.who = found;
                found.is_some()
            }
            Caravan => {
                if self.e.leash().is_some() || kept(self.e).is_some_and(|k| k.head.is_some()) {
                    return false;
                }
                let me = self.e.id;
                let near = self.w.entities.find(&inflate(self.e.aabb(), [9.0, 4.0, 9.0]), |o| o.id != me && matches!(o.kind, entity::LLAMA | entity::TRADER_LLAMA));
                let closest = |t: &Self, test: fn((Option<i32>, Option<i32>, bool)) -> bool| {
                    near.iter().copied().filter(|i| test(trail(t.w, *i))).min_by(|a, b| t.far(*a).total_cmp(&t.far(*b)))
                };
                let Some(ahead) = closest(self, |(head, tail, _)| head.is_some() && tail.is_none()).or_else(|| closest(self, |(_, tail, led)| led && tail.is_none())) else { return false };
                if self.far(ahead) < 4.0 || !trail(self.w, ahead).2 && !self.is_led(ahead) {
                    return false;
                }
                kept_mut(self.e).head = Some(ahead);
                if let Some(o) = self.w.entities.get_mut(ahead) {
                    kept_mut(o).tail = Some(me);
                }
                m.at[0] = 2.1f32 as f64;
                true
            }
            Eggs { high, .. } => {
                if !self.w.griefing(self.e.block()) {
                    return false;
                }
                if m.path > 0 {
                    m.path -= 1;
                    return false;
                }
                let found = self.egg_far(m, high);
                m.path = if found { half(20) } else { half(200 + self.e.rng.next_int_bounded(200)) };
                found
            }
            ToWater { .. } => {
                if self.w.env.sky_darken() >= 4 || self.e.in_water() {
                    return false;
                }
                let p = self.e.block();
                for _ in 0..10 {
                    let mut r = |n: i32| self.e.rng.next_int_bounded(n);
                    let q = p.add(r(20) - 10, 2 - r(8), r(20) - 10);
                    if self.w.get(q).is(block::WATER) {
                        m.at = q.center();
                        return true;
                    }
                }
                false
            }
            Beach { far, high, .. } => {
                if self.w.env.sky_darken() < 4 || !self.e.in_water() || self.e.pos[1] < (crate::climate::SEA_LEVEL - 3) as f64 {
                    m.path = if m.path > 0 { m.path - 1 } else { half(200 + self.e.rng.next_int_bounded(200)) };
                    return false;
                }
                self.seek(m, 0, far, high, 0, Self::dry_land)
            }
            SwimUp { .. } => self.w.env.sky_darken() >= 4 && self.e.in_water() && self.e.pos[1] < (crate::climate::SEA_LEVEL - 2) as f64,
            FindWater => self.e.on_ground && !self.w.get(self.e.block()).is_water_source(),
            Escort { boats } => {
                m.who = self.captain(boats);
                m.who.is_some()
            }
            Beg { far } => {
                m.who = self.begs_from(far);
                m.who.is_some_and(|p| self.tasty(p))
            }
            BackToVillage { every, .. } => {
                if self.driven() || !self.chance(half(every)) {
                    return false;
                }
                let at = self.e.block();
                if self.w.is_village(at) {
                    return false;
                }
                let homes = homes(self.w, at, 8);
                let here = section(at);
                let mut best = (steps_home(&homes, here), None);
                for i in 0..125 {
                    let s = [here[0] + i % 5 - 2, here[1] + i / 5 % 5 - 2, here[2] + i / 25 - 2];
                    let n = steps_home(&homes, s);
                    if n < best.0 {
                        best = (n, Some(s));
                    }
                }
                let Some(s) = best.1 else { return false };
                let to = s.map(|v| (v * 16 + 8) as f64);
                let d = sub([to[0] + 0.5, to[1], to[2] + 0.5], self.e.pos);
                somewhere_in(self.e, self.w, 10, 7, false, Some(d), FRAC_PI_2).is_some_and(|p| {
                    m.at = p;
                    true
                })
            }
        }
    }

    fn dry_land(w: &World, p: BlockPos) -> bool {
        w.get(p.add(0, 1, 0)).is_air() && w.get(p.add(0, 2, 0)).is_air() && crate::blocks::face_full(w.get(p), Dir::Up)
    }

    /// Whether somebody just hurt a friend.
    fn avenges(&mut self, friend: Option<i32>, m: &mut Memo, far: f64) -> bool {
        let Some(l) = friend.and_then(|f| self.w.entities.get(f)?.living.as_ref()) else { return false };
        let (who, at) = (l.attacker, l.attacked_at);
        let Some(t) = who.filter(|_| at != m.a) else { return false };
        (m.who, m.b) = (Some(t), at);
        good_target(self.c, self.w, self.e, t, far, true) && self.w.entities.get(t).is_some_and(|t| within_bound(self.e, t.block()))
    }

    pub(super) fn habit_goes_on(&mut self, h: Habit, m: &mut Memo) -> bool {
        use Habit::*;
        let lazy = |t: &mut Self| {
            !t.e.in_water() && (nature(t.e) == panda::LAZY || t.e.rng.next_int_bounded(half(600)) != 1) && t.e.rng.next_int_bounded(half(2000)) != 1
        };
        match h {
            PandaSit | PandaLie => lazy(self),
            PandaSneeze | PandaRoll | ThroughVillage | FindWater => false,
            Climb | SwimUp { .. } => m.b == 0 && self.habit_wants(h, m),
            Shoulder => m.b != 0 || self.habit_wants(h, m),
            Shelter { .. } | ToWater { .. } | BackToVillage { .. } => !self.c.idle(),
            Perch => m.b > 0,
            Guard | GuardTrader => self.keeps_target(&Goal::Protect, m),
            FollowMob { stop, .. } => !self.c.idle() && m.who.is_some_and(|t| self.w.entities.get(t).is_some() && self.far(t) > stop * stop),
            Caravan => {
                let Some(ahead) = kept(self.e).and_then(|k| k.head).filter(|a| alive(self.w, Some(*a)).is_some()) else { return false };
                if !self.is_led(self.e.id) && !trail(self.w, ahead).2 {
                    return false;
                }
                if self.far(ahead) > 676.0 {
                    if m.at[0] <= 3.0 {
                        m.at[0] *= 1.2;
                        m.a = half(40);
                        return true;
                    }
                    if m.a == 0 {
                        return false;
                    }
                }
                m.a = (m.a - 1).max(0);
                true
            }
            Eggs { .. } => self.seek_goes_on(m, is_turtle_egg(self.w, block_at(m.at))),
            Beach { .. } => self.seek_goes_on(m, Self::dry_land(self.w, block_at(m.at))),
            Escort { .. } => m.who.is_some_and(|p| self.sails(p)),
            Beg { far } => m.a > 0 && alive(self.w, m.who).is_some() && m.who.is_some_and(|p| self.far(p) <= far * far && self.tasty(p)),
        }
    }

    pub(super) fn habit_begin(&mut self, h: Habit, m: &mut Memo) {
        use Habit::*;
        match h {
            PandaSit => {
                if !self.e.gear(Gear::Hand).is_empty() {
                    self.settle();
                } else if let Some(i) = bamboo(self.w, self.e, 8.0) {
                    self.c.to_entity(self.e, self.w, i, 0, 1.2f32 as f64);
                }
                m.c = 0;
            }
            PandaLie => {
                kept_mut(self.e).flags |= panda::LIES;
                m.c = 0;
            }
            PandaSneeze => kept_mut(self.e).flags |= panda::SNEEZES,
            PandaRoll => kept_mut(self.e).flags |= panda::ROLLS,
            Shelter { speed } => {
                come_to(self.e);
                self.c.to(self.e, self.w, m.at, speed);
            }
            ToWater { speed } | BackToVillage { speed, .. } => _ = self.c.to(self.e, self.w, m.at, speed),
            ThroughVillage => {
                come_to(self.e);
                let to = block_at(m.at);
                let me = self.e.pos;
                if !self.c.idle() || dist2(to.center(), me) < 100.0 {
                    return;
                }
                // Mojang goes the first ten blocks and then forgets about it.
                let d = unit(sub([to.x as f64 + 0.5, to.y as f64, to.z as f64 + 0.5], me));
                let mut p = block_at(add(me, scale(d, 10.0)));
                p.y = self.w.ground_height(p);
                if !self.set_out(p, 1, 1.0) {
                    let mut r = || self.e.rng.next_int_bounded(16) - 8;
                    let (x, z) = (r(), r());
                    let mut q = self.e.block().add(x, 0, z);
                    q.y = self.w.ground_height(q);
                    self.set_out(q, 1, 1.0);
                }
            }
            Perch => {
                self.look_elsewhere(m);
                m.b = 2 + self.e.rng.next_int_bounded(3);
                self.e.m().more.get_or_insert_default().flags |= fox::SITS;
                self.c.halt();
            }
            Guard | GuardTrader => {
                (m.a, m.c) = (m.b, 0);
                set_target(self.e, self.w, m.who);
                if matches!(h, Guard) {
                    self.noise(sound::ENTITY_FOX_AGGRO);
                    let x = self.e.m().more.get_or_insert_default();
                    x.flags &= !fox::SLEEPS;
                    x.kept.defends = true;
                }
            }
            Shoulder | SwimUp { .. } => {
                m.b = 0;
                kept_mut(self.e).ashore = matches!(h, SwimUp { .. });
            }
            FollowMob { .. } => m.path = 0,
            Caravan => m.a = 0,
            Eggs { speed, .. } => {
                self.seek_begin(m, speed);
                m.c = 0;
            }
            Beach { speed, .. } => {
                kept_mut(self.e).ashore = false;
                self.seek_begin(m, speed);
            }
            FindWater => {
                let [x, y, z] = self.e.pos;
                let (lo, hi) = (block_at([x - 2.0, y - 2.0, z - 2.0]), block_at([x + 2.0, y, z + 2.0]));
                for z in lo.z..=hi.z {
                    for y in lo.y..=hi.y {
                        for x in lo.x..=hi.x {
                            let p = BlockPos::new(x, y, z);
                            if self.w.get(p).is_water_source() {
                                return self.c.go(p.corner(), 1.0);
                            }
                        }
                    }
                }
            }
            Escort { .. } => (m.path, m.a) = (0, 0),
            Beg { .. } => {
                self.e.m().mark(bit::BUSY, true);
                m.a = half(40 + self.e.rng.next_int_bounded(40));
            }
            Climb => {}
        }
    }

    fn settle(&mut self) {
        if !self.e.in_water() {
            sit_down(self.e);
            self.c.halt();
        }
    }

    fn look_elsewhere(&mut self, m: &mut Memo) {
        let a = std::f64::consts::TAU * self.e.rng.next_double();
        m.at = [a.cos(), 0.0, a.sin()];
        m.a = half(80 + self.e.rng.next_int_bounded(20));
    }

    pub(super) fn habit_end(&mut self, h: Habit, m: &mut Memo) {
        use Habit::*;
        match h {
            PandaSit => {
                let it = self.e.gear_mut(Gear::Hand).map(std::mem::take).filter(|s| !s.is_empty());
                if let Some(it) = it {
                    self.w.spawn_item(self.e.pos, it);
                    let n = if nature(self.e) == panda::LAZY { 50 } else { 150 };
                    m.c = self.e.ticks + (self.e.rng.next_int_bounded(n) + 10) * 20;
                }
                kept_mut(self.e).flags &= !panda::SITS;
            }
            PandaLie => {
                kept_mut(self.e).flags &= !panda::LIES;
                m.c = self.e.ticks + 200;
            }
            Perch => self.e.m().more.get_or_insert_default().flags &= !fox::SITS,
            Guard | GuardTrader => self.e.m().target = None,
            FollowMob { .. } => self.c.halt(),
            Caravan => {
                if let Some(ahead) = kept_mut(self.e).head.take()
                    && let Some(o) = self.w.entities.get_mut(ahead)
                {
                    kept_mut(o).tail = None;
                }
            }
            Eggs { .. } => self.e.fall = 1.0,
            SwimUp { .. } => kept_mut(self.e).ashore = false,
            Beg { .. } => self.e.m().mark(bit::BUSY, false),
            _ => {}
        }
    }

    pub(super) fn habit_work(&mut self, h: Habit, m: &mut Memo) {
        use Habit::*;
        match h {
            PandaSit => {
                if flags(self.e) & panda::SITS == 0 && !self.e.gear(Gear::Hand).is_empty() {
                    self.settle();
                }
            }
            Climb => self.c.jump = true,
            Perch => {
                m.a -= 1;
                if m.a <= 0 {
                    m.b -= 1;
                    self.look_elsewhere(m);
                }
                let at = add(self.e.eyes(), m.at);
                let (turn, tilt) = (neck(self.e), self.tilt());
                self.c.look_with(at, turn, tilt);
            }
            Shoulder => {
                if m.b != 0 || self.e.has_bit(bit::RESTING) || self.e.leash().is_some() {
                    return;
                }
                let Some(o) = self.owner().filter(|o| self.w.entities.get(*o).is_some_and(|o| overlap(&o.aabb(), &self.e.aabb()))) else { return };
                let Some(me) = crate::save::entity::save(self.w, self.e) else { return };
                if self.w.with_entity(o, |w, o| sit_on(o, w, me)) == Some(true) {
                    m.b = 1;
                    self.e.removed = true;
                }
            }
            FollowMob { speed, stop, .. } => {
                let Some(t) = m.who.filter(|_| self.e.leash().is_none()) else { return };
                let tilt = self.tilt();
                self.watch(t, 10.0, tilt);
                m.path -= 1;
                if m.path > 0 {
                    return;
                }
                m.path = half(10);
                let d = self.far(t);
                if d > stop * stop {
                    self.c.to_entity(self.e, self.w, t, 1, speed);
                    return;
                }
                self.c.halt();
                if d <= stop {
                    let to = self.w.entities.get(t).map_or(self.e.pos, |t| t.pos);
                    let p = self.e.pos;
                    self.c.to(self.e, self.w, [2.0 * p[0] - to[0], p[1], 2.0 * p[2] - to[2]], speed);
                }
            }
            Caravan => {
                let Some(ahead) = kept(self.e).and_then(|k| self.w.entities.get(k.head?)).map(|a| a.pos) else { return };
                let d = sub(ahead, self.e.pos);
                let by = scale(unit(d), (len(d) - 2.0).max(0.0));
                self.c.to(self.e, self.w, add(self.e.pos, by), m.at[0]);
            }
            Eggs { speed, .. } => self.trample(m, speed),
            Beach { speed, .. } => _ = self.seek_work(m, speed, 1.0, 40),
            SwimUp { speed } => {
                let top = (crate::climate::SEA_LEVEL - 1) as f64;
                let there = self.c.nav.path.is_some() && self.c.nav.target.is_some_and(|t| dist2(t.corner(), self.e.pos) < 4.0);
                if self.e.pos[1] < top && (self.c.idle() || there) {
                    let up = [0.0, top - self.e.pos[1], 0.0];
                    match somewhere_in(self.e, self.w, 4, 8, false, Some(up), FRAC_PI_2) {
                        Some(p) => _ = self.c.to(self.e, self.w, p, speed),
                        None => m.b = 1,
                    }
                }
            }
            Escort { .. } => {
                let Some(p) = m.who.and_then(|p| self.w.entities.get(p)) else { return };
                let (at, pos, d) = (p.block(), p.pos, Dir::from_yaw(p.yaw));
                let input = self.e.living.as_ref().map_or([0.0; 3], |l| l.input);
                let speed = if m.a == 1 { 0.01 } else { 0.015 };
                self.e.vel = add(self.e.vel, physics::input_vector(input, speed, self.e.yaw));
                self.e.travel(self.w, Mover::Own, self.e.vel);
                m.path -= 1;
                if m.path > 0 {
                    return;
                }
                m.path = half(10);
                let far = dist2(pos, self.e.pos);
                let (to, turns) = if m.a == 0 { (at.rel(d.opposite()), far < 16.0) } else { ((0..10).fold(at, |p, _| p.rel(d)), far > 144.0) };
                self.set_out(to.rel(Dir::Down), 1, 1.0);
                if turns {
                    (m.a, m.path) = (1 - m.a, 0);
                }
            }
            Beg { .. } => {
                if let Some(p) = m.who {
                    let tilt = self.tilt();
                    self.watch(p, 10.0, tilt);
                }
                m.a -= 1;
            }
            _ => {}
        }
    }

    /// `RemoveBlockGoal.tick`: jumps on an egg until it breaks.
    fn trample(&mut self, m: &mut Memo, speed: f64) {
        let there = self.seek_work(m, speed, 1.14, 40);
        let Some(egg) = self.egg_close().filter(|_| there) else { return };
        let mid = [egg.x as f64 + 0.5, egg.y as f64 + 0.7, egg.z as f64 + 0.5];
        if m.c > 0 {
            self.e.vel[1] = 0.3;
            let mut r = || (self.e.rng.next_float() as f64 - 0.5) * 0.08;
            let spread = [r(), r(), r()];
            self.w.item_particles(&Stack::new(item::EGG, 1), mid, 3, spread, 0.15f32 as f64);
        }
        if m.c % 2 == 0 {
            self.e.vel[1] = -0.3;
            if m.c % 6 == 0 && !self.e.flags.silent {
                let pitch = 0.9 + self.e.rng.next_float() * 0.2;
                self.w.sound_at(None, block_at(m.at).center(), sound::ENTITY_ZOMBIE_DESTROY_EGG, crate::update::Source::Hostile, 0.5, pitch);
            }
        }
        if m.c > 60 {
            self.w.remove(egg, false);
            for _ in 0..20 {
                let mut r = || self.e.rng.next_gaussian() * 0.02;
                let spread = [r(), r(), r()];
                self.w.particles(particle::POOF, [mid[0], egg.y as f64, mid[2]], 1, spread, 0.15f32 as f64);
            }
            if !self.e.flags.silent {
                let pitch = 0.9 + self.w.rng.next_float() * 0.2;
                self.w.sound_at(None, egg.center(), sound::ENTITY_TURTLE_EGG_BREAK, crate::update::Source::Blocks, 0.7, pitch);
            }
        }
        m.c += 1;
    }
}
