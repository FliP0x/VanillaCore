//! Leads: ropes from mobs and boats to players, fences and each other. `Leashable` in Mojang's game.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use super::ai::wild;
use super::mob::{self, bit};
use super::{Entity, vehicle};
use crate::geo::{V3, add, center, dist2, dot, grow, len, mul, scale, sub, unit};
use crate::interact::Did;
use crate::item::Stack;
use crate::pos::{BlockPos, PosExt};
use crate::save::Save;
use crate::update::Source;
use crate::world::World;
use vs_data::ids::{entity, game_event as ev, item, sound};
use vs_math::mth;
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

/// Who holds the other end, in words that outlive a restart.
#[derive(Clone, Copy, Debug)]
enum Tie {
    Who(u128),
    Knot(BlockPos),
}

#[derive(Clone, Debug)]
pub struct Lead {
    tie: Tie,
    /// The holder, once it is there.
    to: Option<i32>,
    /// How fast the lead turns what hangs on it.
    spin: f64,
    /// Ticks without the holder after loading.
    alone: i32,
}

impl Lead {
    /// Reads what `/summon` was told: an account number or the place of a fence.
    pub fn told(c: &Compound) -> Option<Box<Self>> {
        let tie = match c.get("leash")? {
            Nbt::Compound(c) => Tie::Who(number(c.get("UUID")?)),
            Nbt::IntArray(v) => Tie::Knot(BlockPos::new(*v.first()?, *v.get(1)?, *v.get(2)?)),
            Nbt::List(v) => {
                let n = |i: usize| v.get(i).and_then(Nbt::as_int).map(|n| n as i32);
                Tie::Knot(BlockPos::new(n(0)?, n(1)?, n(2)?))
            }
            _ => return None,
        };
        Some(Self::loose(tie))
    }

    fn loose(tie: Tie) -> Box<Self> {
        Box::new(Self { tie, to: None, spin: 0.0, alone: 0 })
    }
}

fn number(n: &Nbt) -> u128 {
    let mut u = 0;
    u128::load(&mut u, n);
    u
}

/// What a saved entity says about its lead.
pub fn load(own: &Compound) -> Option<Box<Lead>> {
    if let Some(n) = own.get("knot") {
        let mut p = BlockPos::default();
        p.load(n);
        return Some(Lead::loose(Tie::Knot(p)));
    }
    own.get("leash").map(|n| Lead::loose(Tie::Who(number(n))))
}

pub fn save(e: &Entity) -> Option<(&'static str, Nbt)> {
    e.lead.as_ref().map(|l| match l.tie {
        Tie::Who(u) => ("leash", u.save()),
        Tie::Knot(p) => ("knot", p.save()),
    })
}

impl Entity {
    /// Who holds its lead.
    #[inline]
    pub fn leash(&self) -> Option<i32> {
        self.lead.as_ref()?.to
    }
}

/// How long a lead gets before it breaks, and before it pulls.
fn lengths(kind: u16) -> (f64, f64) {
    if matches!(kind, entity::GHAST | entity::HAPPY_GHAST) { (16.0, 10.0) } else { (12.0, 6.0) }
}

fn holds_four(kind: u16) -> bool {
    matches!(kind, entity::GHAST | entity::HAPPY_GHAST)
}

/// Whether four ropes go to it when a ghast carries it.
fn has_four(e: &Entity) -> bool {
    e.is_boat() || e.kind == entity::SNIFFER || vehicle::is_horse(e.kind) && !matches!(e.kind, entity::LLAMA | entity::TRADER_LLAMA)
}

fn is_leashable(e: &Entity) -> bool {
    e.is_boat() || e.info().mob.is_some() && e.kind != entity::ARMOR_STAND
}

fn can_be_led(t: &Entity, w: &World) -> bool {
    use entity::*;
    let ruled = || t.riders.first().and_then(|r| w.entities.get(*r)).is_some_and(|r| r.player().is_none()) && vehicle::driver(t, w).is_some();
    let cross = || mob::of(t).is_some_and(|m| m.target.is_some());
    match t.kind {
        BAT | TURTLE | PANDA | VILLAGER | WANDERING_TRADER | COD | SALMON | TROPICAL_FISH | PUFFERFISH | TADPOLE => false,
        HOGLIN | ZOGLIN => true,
        CAMEL_HUSK => !ruled(),
        ZOMBIE_HORSE => t.has_bit(bit::TAME) || !ruled(),
        WOLF => mob::of(t).is_some_and(|m| m.anger <= w.env.game_time),
        NAUTILUS => !cross(),
        ZOMBIE_NAUTILUS => !cross() && !ruled(),
        SULFUR_CUBE => super::ai::sulfur::full(t),
        _ => is_leashable(t) && !super::ai::is_enemy(t),
    }
}

fn middle(e: &Entity) -> V3 {
    center(&e.aabb())
}

/// `canHaveALeashAttachedTo`.
fn may_tie(t: &Entity, to: &Entity, w: &World) -> bool {
    t.id != to.id && len(sub(middle(to), middle(t))) <= lengths(t.kind).0 && can_be_led(t, w)
}

/// Everything around `at` whose lead `holder` has.
fn led_by(w: &World, at: V3, holder: i32) -> Vec<i32> {
    w.entities.find(&grow([at[0], at[1], at[2], at[0], at[1], at[2]], 16.0), |o| o.leash() == Some(holder))
}

pub fn leash_packet(id: i32, to: Option<i32>) -> Writer {
    let mut p = Writer::packet(vs_data::ids::play_out::SET_ENTITY_LINK);
    p.i32(id).i32(to.unwrap_or(0));
    p
}

/// Gives the lead of `t` to `to`.
fn hand_over(t: &mut Entity, w: &mut World, to: &Entity) {
    let old = t.leash().filter(|o| *o != to.id);
    let tie = vehicle::knot_at(to).map_or(Tie::Who(to.uuid), Tie::Knot);
    let spin = t.lead.as_ref().map_or(0.0, |l| l.spin);
    t.lead = Some(Box::new(Lead { tie, to: Some(to.id), spin, alone: 0 }));
    if let Some(o) = old {
        forsaken(w, o);
    }
    if t.vehicle.is_some() {
        w.dismount(t);
    }
}

/// Ties one thing in the world to another.
pub fn bind(w: &mut World, id: i32, to: i32) {
    w.with_entity(to, |w, h| w.with_entity(id, |w, t| hand_over(t, w, h)));
}

/// A knot goes with the last lead.
fn forsaken(w: &mut World, holder: i32) {
    let Some(k) = w.entities.get(holder).filter(|k| k.kind == entity::LEASH_KNOT).map(middle) else { return };
    if led_by(w, k, holder).is_empty()
        && let Some(k) = w.entities.get_mut(holder)
    {
        k.removed = true;
    }
}

/// `dropLeash`, or `removeLeash` where nothing `drops`.
pub fn release(e: &mut Entity, w: &mut World, drops: bool) {
    let Some(h) = e.leash() else { return };
    w.rarely(Some(&mut *e), Rare::Unlead, |_, e| Event { screen: "unknown".into(), number: drops as i32 as f64, ..e.map_or_else(rare::some, rare::about) });
    e.lead = None;
    if let Some(m) = mob::of_mut(e) {
        m.bound = None;
    }
    if drops {
        w.let_fall(e, e.pos, Stack::new(item::LEAD, 1));
    }
    forsaken(w, h);
}

/// The other half of a change of worlds: the lead stays behind.
pub fn torn(e: &mut Entity, w: &mut World) {
    release(e, w, false);
    e.lead = None;
}

// ---- what players do ----

/// Ties everything a player leads to a fence.
pub fn tie_to(w: &mut World, p: BlockPos, player: &Entity) -> bool {
    let led = led_by(w, p.center(), player.id);
    if led.is_empty() {
        return false;
    }
    let had = vehicle::find_knot(w, p);
    let knot = had.unwrap_or_else(|| vehicle::knot(w, p));
    let any = w.with_entity(knot, |w, k| {
        let any = tie_all(w, led, k);
        if any {
            k.sound(w, sound::ITEM_LEAD_TIED, 1.0, 1.0);
        } else if had.is_none() {
            k.removed = true;
        }
        any
    });
    if any != Some(true) {
        return false;
    }
    w.notice_by(ev::BLOCK_ATTACH, p, player);
    true
}

fn tie_all(w: &mut World, who: Vec<i32>, to: &Entity) -> bool {
    let mut any = false;
    for id in who {
        any |= w.with_entity(id, |w, o| {
            let ok = may_tie(o, to, w) && w.rare_ok(Some(&mut *o), Rare::Lead, |w, o| Event { by: Some(crate::plugins::being(to)), player: rare::leader(w, o, to), ..o.map_or_else(rare::some, rare::about) });
            if ok {
                hand_over(o, w, to);
            }
            ok
        }) == Some(true);
    }
    any
}

/// A player clicks a knot: it takes what they lead, or gives them what it holds.
pub fn knot_used(k: &mut Entity, e: &mut Entity, w: &mut World, off: bool) -> Did {
    if e.p().inv.hand(off).is(item::SHEARS) && snip(k, w, Some(e)) {
        return Did::Done;
    }
    let at = middle(k);
    let mut any = tie_all(w, led_by(w, at, e.id), k);
    if !any && !e.flags.sneaking {
        any = tie_all(w, led_by(w, at, k.id), e);
        // The knot was out of the world meanwhile.
        k.removed |= any && led_by(w, at, k.id).is_empty();
    }
    if !any {
        return Did::Pass;
    }
    w.notice_at(ev::BLOCK_ATTACH, k.pos, e, None);
    k.sound(w, sound::ITEM_LEAD_TIED, 1.0, 1.0);
    Did::Done
}

/// The first half of `Entity.interact`: sneaking ties one's animals to `t`.
pub fn tied_to(t: &mut Entity, e: &Entity, w: &mut World) -> bool {
    if !e.flags.sneaking || !is_leashable(t) || !can_be_led(t, w) || t.living.is_some() && t.is_baby() {
        return false;
    }
    let led = led_by(w, middle(t), e.id);
    if !tie_all(w, led, t) {
        return false;
    }
    w.notice_by(ev::ENTITY_ACTION, t.block(), e);
    t.sound(w, sound::ITEM_LEAD_TIED, 1.0, 1.0);
    true
}

/// The second half: takes a lead off, or puts one on.
pub fn led(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool) -> Did {
    if !is_leashable(t) {
        return Did::Pass;
    }
    if t.leash() == Some(e.id) {
        if !w.rare_ok(Some(&mut *e), Rare::Unlead, |_, _| Event { screen: "player_unleash".into(), ..rare::about(t) }) {
            return Did::Fail;
        }
        release(t, w, !e.creative());
        w.notice_at(ev::ENTITY_INTERACT, t.pos, e, None);
        t.sound(w, sound::ITEM_LEAD_UNTIED, 1.0, 1.0);
        return Did::Done;
    }
    let taken = t.leash().and_then(|h| w.entities.get(h)).is_some_and(|h| h.player().is_some());
    if !e.p().inv.hand(off).is(item::LEAD) || taken || !may_tie(t, e, w) || !w.rare_ok(Some(&mut *e), Rare::Lead, |_, e| Event { by: e.map(crate::plugins::being), ..rare::about(t) }) {
        return Did::Pass;
    }
    release(t, w, true);
    hand_over(t, w, e);
    t.sound(w, sound::ITEM_LEAD_TIED, 1.0, 1.0);
    if !e.creative() {
        e.p().inv.hand_mut(off).shrink(1);
    }
    Did::Told
}

/// Cuts every lead that ends here.
pub fn snip(t: &mut Entity, w: &mut World, by: Option<&Entity>) -> bool {
    if !cut(t, w, by) {
        return false;
    }
    let from = by.map_or(t.sound_source(), |_| Source::Players);
    w.sound_at(None, t.block().center(), sound::ITEM_SHEARS_SNIP, from, 1.0, 1.0);
    true
}

/// `dropAllLeashConnections`.
pub fn cut(t: &mut Entity, w: &mut World, by: Option<&Entity>) -> bool {
    let tied = led_by(w, middle(t), t.id);
    if t.leash().is_none() && tied.is_empty() {
        return false;
    }
    release(t, w, true);
    t.removed |= t.kind == entity::LEASH_KNOT;
    for id in tied {
        w.with_entity(id, |w, o| release(o, w, true));
    }
    w.notice_at(ev::SHEAR, t.pos, by.unwrap_or(t), None);
    true
}

/// Whether shears find a lead here.
pub fn is_tied(t: &Entity, w: &World) -> bool {
    t.leash().is_some() || !led_by(w, middle(t), t.id).is_empty()
}

// ---- how leads pull ----

/// What a saved lead leads to, once it is there.
fn find_holder(e: &mut Entity, w: &mut World) {
    let Some(l) = &mut e.lead else { return };
    let found = match l.tie {
        Tie::Who(u) => w.entities.by_uuid(u),
        Tie::Knot(p) if w.loaded(p) => Some(vehicle::find_knot(w, p).unwrap_or_else(|| vehicle::knot(w, p))),
        Tie::Knot(_) => return,
    };
    if let Some(h) = found.filter(|h| *h != e.id) {
        l.to = Some(h);
        if let Some(p) = w.entities.get(h).and_then(vehicle::knot_at) {
            l.tie = Tie::Knot(p);
        }
        if e.vehicle.is_some() {
            w.dismount(e);
        }
        return;
    }
    l.alone += 1;
    if l.alone > 100 {
        e.lead = None;
        w.let_fall(e, e.pos, Stack::new(item::LEAD, 1));
    }
}

/// `getKnownMovement`: players tell the server how they and what they steer moves.
fn motion(e: &Entity, w: &World) -> V3 {
    vehicle::driver(e, w).and_then(|d| w.entities.get(d)).filter(|d| d.player().is_some()).unwrap_or(e).known_move()
}

fn own_motion(e: &Entity, w: &World) -> V3 {
    if mob::of(e).is_some_and(|m| m.is(bit::NO_AI)) { [0.0; 3] } else { motion(e, w) }
}

/// Where a rope is fixed, seen from the feet.
fn fixed(at: V3, e: &Entity) -> V3 {
    let (wide, high) = (e.width as f64, e.height as f64);
    let [x, y, z] = mul(at, [wide, high, wide]);
    let a = (-e.yaw * (std::f32::consts::PI / 180.0)) as f64;
    let (sin, cos) = (mth::sin(a) as f64, mth::cos(a) as f64);
    [x * cos + z * sin, y, z * cos - x * sin]
}

/// `checkElasticInteractions`: springs between both ends. False while all of them are slack.
fn pull(e: &mut Entity, w: &World, holder: &Entity) -> bool {
    const FOUR: [V3; 4] = [[-0.5, 0.5, 0.5], [-0.5, 0.5, -0.5], [0.5, 0.5, -0.5], [0.5, 0.5, 0.5]];
    let slack = lengths(e.kind).1;
    let four = holds_four(holder.kind) && has_four(e);
    let (ends, tops): (&[V3], &[V3]) = if four { (&FOUR, &FOUR) } else { (&[[0.0, 0.5, 0.5]], &[[0.0, 0.5, 0.0]]) };
    let going = own_motion(e, w);
    let (mut force, mut turn, mut taut) = ([0.0; 3], 0.0, false);
    for (end, top) in ends.iter().zip(tops) {
        let lever = fixed(*end, e);
        let d = sub(add(holder.pos, fixed(*top, holder)), add(e.pos, lever));
        let far = len(d);
        if far < slack {
            continue;
        }
        taut = true;
        let f = scale(unit(d), far - slack);
        turn += lever[2] * f[0] - lever[0] * f[2];
        let along = dot(going, f) >= 0.0;
        force = add(force, if along { scale(f, 0.3f32 as f64) } else { f });
    }
    if !taut {
        return false;
    }
    let share = if four { 0.25 } else { 1.0 };
    if let Some(l) = &mut e.lead {
        l.spin += 10.0 * (turn * share);
    }
    let relative = sub(own_motion(holder, w), motion(e, w));
    let by = add(mul(scale(force, share), [0.8, 0.2, 0.8]), scale(relative, 0.11));
    if by.iter().all(|v| v.is_finite()) {
        e.vel = add(e.vel, by);
    }
    true
}

/// `onElasticLeashPull`.
fn pulled(e: &mut Entity, w: &mut World) {
    if e.vel[1] > -0.5 && e.fall > 1.0 {
        e.fall = 1.0;
    }
    if vehicle::is_horse(e.kind) {
        e.m().mark(bit::EATING, false);
    }
    match e.kind {
        entity::CAMEL | entity::CAMEL_HUSK => wild::pulled_up(e, w),
        entity::HAPPY_GHAST => e.m().brain.wait(),
        _ => {}
    }
}

/// `tickLeash`.
pub fn tick(e: &mut Entity, w: &mut World) {
    if e.lead.is_none() {
        return;
    }
    if e.leash().is_none() {
        find_holder(e, w);
    }
    let Some(h) = e.leash() else { return };
    let there = |o: &Entity| !o.removed && !o.is_dead() && !o.is_spectator();
    let drops = w.env.rules.entity_drops;
    if !there(e) {
        return release(e, w, drops);
    }
    let Some(o) = w.entities.get(h) else {
        if w.is_abroad(|i, _| i == h).is_some() {
            // Far away on another island.
            release(e, w, true);
        } else if !w.is_elsewhere(h) {
            release(e, w, drops);
        }
        return;
    };
    if !there(o) {
        return release(e, w, drops);
    }
    let walks = e.living.is_some() && e.kind != entity::SULFUR_CUBE;
    let (snaps, slack) = lengths(e.kind);
    let far = len(sub(middle(o), middle(e)));
    let (at, block, room) = (o.pos, o.block(), slack - o.width as f64 - e.width as f64);
    if walks {
        e.m().bound = Some((block, slack as i32 - 1));
    }
    if holds_four(o.kind) && has_four(e) {
        w.entities.get_mut(h).map(Entity::m).into_iter().for_each(|m| m.ropes = 5);
    }
    if far > snaps {
        w.sound_at(None, at, sound::ITEM_LEAD_BREAK, Source::Neutral, 1.0, 1.0);
        release(e, w, true);
        if walks {
            e.m().brain.stop();
        }
        return;
    }
    if far > room && w.entities.get(h).is_some_and(|o| pull(e, w, o)) {
        pulled(e, w);
    } else if walks && !matches!(e.kind, entity::HAPPY_GHAST | entity::ALLAY) && !e.has_bit(bit::NO_AI) && !super::ai::panics(e) {
        let d = sub(at, e.pos);
        let goal = add(e.pos, scale(unit(d), (dist2(at, e.pos).sqrt() - 2.0).max(0.0)));
        let speed = if matches!(e.kind, entity::LLAMA | entity::TRADER_LLAMA) { 2.0 } else { 1.0 };
        e.m().brain.follow_lead(goal, speed);
    }
    let friction = match e.on_ground {
        true => e.floor_block(w).block_info().friction * 0.91,
        false if e.in_water() || e.in_lava() => 0.8,
        false => 0.91,
    };
    if let Some(l) = &mut e.lead {
        e.yaw = (e.yaw as f64 - l.spin) as f32;
        l.spin *= friction as f64;
    }
}
