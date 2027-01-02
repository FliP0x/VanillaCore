//! Piglins, brutes, hoglins and zoglins: whom they hate, fear and trade with.
//!
//! What they notice is looked up once a second and kept. Every tick they first note what always applies,
//! then follow the activity that comes first. Times are ticks of the world at which something ends.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use super::*;
use crate::entity::living::Using;
use crate::loot::Case;
use crate::pos::ChunkPos;
use vs_data::State;

/// How long gold is admired, how long anger lasts, and how long a hunt is celebrated.
const ADMIRE: i64 = 119;
const ANGER: i64 = 600;
const PARTY: i64 = 300;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Mood {
    #[default]
    Idle,
    Admire,
    Fight,
    Avoid,
    Cheer,
    Ride,
}

/// What was in sight a moment ago, nearest first.
#[derive(Debug, Default)]
struct Senses {
    repellent: Option<BlockPos>,
    nemesis: Option<i32>,
    /// A hoglin worth hunting, and a young one.
    prey: Option<i32>,
    foal: Option<i32>,
    zombified: Option<i32>,
    /// Players: any, one that may be attacked, one without gold, and one who holds some.
    player: Option<i32>,
    foe: Option<i32>,
    bare: Option<i32>,
    holder: Option<i32>,
    /// Grown piglins nearby whether seen or not, and those in sight.
    clan: Vec<i32>,
    piglins: Vec<i32>,
    hoglins: Vec<i32>,
    /// The nearest of its own kind, and whom else it could look at.
    friend: Option<i32>,
    brute: Option<i32>,
    any: Option<i32>,
    item: Option<i32>,
}

#[derive(Debug, Default)]
pub struct Clan {
    mood: Mood,
    saw: Senses,
    awake: bool,
    angry: Option<u128>,
    angry_until: i64,
    /// Hates all players until then.
    enraged: i64,
    avoid: Option<i32>,
    avoid_until: i64,
    admire: i64,
    /// Takes no gold, does not walk to it, has just eaten, has just hunted, wants no fight.
    no_admire: i64,
    no_walk: i64,
    ate: i64,
    hunted: i64,
    pacified: i64,
    trying: i32,
    party: Option<BlockPos>,
    party_until: i64,
    dance_until: i64,
    pub dances: bool,
    ride: Option<i32>,
    ride_until: i64,
    ride_wait: i32,
    pub zombifies: i32,
    pub immune: bool,
    /// Piglins that never hunt and hoglins that are never hunted.
    pub peaceful: bool,
    target_until: i64,
    /// Since when there has been no way to the target.
    lost: Option<i64>,
    hit: i64,
    rest: i64,
    stuck: i64,
    look: Option<i32>,
    look_until: i64,
    look_rest: i64,
    walk: i32,
    home_at: [i64; 2],
    mate: Option<(i32, i64)>,
    bow: (u8, i32),
    lance: Lance,
}

crate::saved!(Clan { angry, angry_until, enraged, admire, no_admire, ate, hunted, zombifies, immune, peaceful });

/// Charging with a spear.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Lance {
    step: u8,
    left: i32,
    to: Option<V3>,
}

const COMING: u8 = 0;
const CHARGING: u8 = 1;
const LEAVING: u8 = 2;

pub fn belongs(kind: u16) -> bool {
    matches!(kind, entity::PIGLIN | entity::PIGLIN_BRUTE | entity::HOGLIN | entity::ZOGLIN)
}

fn swine(kind: u16) -> bool {
    matches!(kind, entity::PIGLIN | entity::PIGLIN_BRUTE)
}

fn clan(e: &mut Entity) -> &mut Clan {
    e.m().clan.get_or_insert_default()
}

fn of(e: &Entity) -> Option<&Clan> {
    mob::of(e)?.clan.as_deref()
}

pub fn loved(s: &Stack) -> bool {
    s.tag(ItemTag::PiglinLoved)
}

pub fn holds_spear(s: &Stack) -> bool {
    s.tag(ItemTag::Spears)
}

fn hunts(e: &Entity) -> bool {
    e.kind == entity::PIGLIN && of(e).is_none_or(|c| !c.peaceful)
}

fn game(t: &Entity) -> bool {
    t.kind == entity::HOGLIN && !t.is_baby() && of(t).is_none_or(|c| !c.peaceful)
}

fn undead(kind: u16) -> bool {
    matches!(kind, entity::ZOMBIFIED_PIGLIN | entity::ZOGLIN)
}

fn golden(t: &Entity) -> bool {
    Gear::ARMOR.iter().any(|g| t.gear(*g).tag(ItemTag::PiglinSafeArmor))
}

fn holds_gold(t: &Entity) -> bool {
    t.player().is_some() && (loved(t.gear(Gear::Hand)) || loved(t.gear(Gear::OffHand)))
}

/// Whether the air here turns them into zombies.
pub fn turning(e: &Entity, w: &World) -> bool {
    e.kind != entity::ZOGLIN && w.env.dimension.kind() != vs_data::Dimension::Nether && !e.has_bit(bit::NO_AI) && of(e).is_none_or(|c| !c.immune)
}

/// `isEntityAttackableIgnoringLineOfSight`.
fn attackable(e: &Entity, w: &World, id: i32) -> bool {
    let Some(t) = w.entities.get(id) else { return false };
    if !may_attack(w, e, t) {
        return false;
    }
    let known = mob::of(e).is_some_and(|m| m.target == Some(id));
    let far = (range(e) * if known { 1.0 } else { visible(t, e.kind) }).max(2.0);
    dist2(e.pos, t.pos) <= far * far
}

fn at(w: &World, id: i32) -> Option<V3> {
    w.entities.get(id).map(|t| t.pos)
}

/// The nearer of two, the second if both are as near.
fn nearer(e: &Entity, w: &World, a: Option<i32>, b: i32) -> i32 {
    match (a.and_then(|a| at(w, a)), at(w, b)) {
        (Some(p), Some(q)) if dist2(e.pos, p) < dist2(e.pos, q) => a.unwrap_or(b),
        (Some(_), None) => a.unwrap_or(b),
        _ => b,
    }
}

fn much_further(e: &mut Entity, w: &World, t: i32) -> bool {
    let now = e.m().target.and_then(|t| at(w, t)).map(|p| dist2(e.pos, p));
    now.is_some_and(|d| at(w, t).is_some_and(|p| dist2(e.pos, p) > d + 16.0))
}

fn between(e: &mut Entity, low: i32, high: i32) -> i64 {
    (low + e.rng.next_int_bounded(high - low + 1)) as i64
}

fn enough_hunting(e: &mut Entity, now: i64) {
    let n = between(e, 600, 2400);
    clan(e).hunted = now + n;
}

/// Takes over what a file or a command says about it.
/// Has a piglin dance until some time.
pub fn party(e: &mut Entity, until: i64) {
    clan(e).dance_until = until;
}

pub fn told(e: &mut Entity, c: &vs_net::nbt::Compound) {
    if let Some(v) = c.int("dances").filter(|_| e.kind == entity::PIGLIN) {
        party(e, if v != 0 { i64::MAX } else { 0 });
    }
    if e.kind == entity::SHULKER {
        let m = e.m();
        if let Some(d) = c.int("AttachFace") {
            m.look = d.clamp(0, 5) as i32;
        }
        if let Some(n) = c.int("Color") {
            m.colour = n as u8;
        }
    }
    if !belongs(e.kind) {
        return;
    }
    let on = |k: &str| c.int(k).map(|n| n != 0);
    if let Some(v) = on("IsImmuneToZombification") {
        clan(e).immune = v;
    }
    if let Some(v) = on("CannotHunt").or_else(|| on("CannotBeHunted")) {
        clan(e).peaceful = v;
    }
}

/// A new piglin does not start with a hunt.
pub fn begin(e: &mut Entity, w: &World) {
    if e.kind == entity::PIGLIN {
        enough_hunting(e, w.env.game_time);
    } else if e.kind == entity::PIGLIN_BRUTE {
        e.m().home = Some(e.block());
    }
}

fn hate(e: &Entity, w: &World) -> Option<i32> {
    let c = of(e)?;
    c.angry.filter(|_| c.angry_until > w.env.game_time).and_then(|u| w.entities.by_uuid(u))
}

/// `setAngerTarget`.
fn set_hate(e: &mut Entity, w: &World, t: i32) {
    if !attackable(e, w, t) {
        return;
    }
    let Some(o) = w.entities.get(t) else { return };
    let now = w.env.game_time;
    let c = clan(e);
    (c.angry, c.angry_until, c.lost) = (Some(o.uuid), now + ANGER, None);
    if o.player().is_some() && w.env.rules.universal_anger {
        c.enraged = now + ANGER;
    }
    if o.kind == entity::HOGLIN && hunts(e) {
        enough_hunting(e, now);
    }
}

fn visible_player(e: &Entity, w: &World) -> Option<i32> {
    of(e).and_then(|c| c.saw.foe).filter(|p| w.entities.has(*p))
}

fn hate_player_or(e: &mut Entity, w: &World, t: i32) {
    let p = visible_player(e, w).unwrap_or(t);
    set_hate(e, w, p);
}

/// Does something with everyone in a list who is still there.
fn each(w: &mut World, all: Vec<i32>, mut f: impl FnMut(&mut World, &mut Entity)) {
    for id in all {
        if w.entities.get(id).is_some_and(|o| !o.is_dead() && belongs(o.kind)) {
            w.with_entity(id, |w, o| f(w, o));
        }
    }
}

fn spread_hate(e: &mut Entity, w: &mut World, t: i32) {
    let hoglin = w.entities.get(t).filter(|t| t.kind == entity::HOGLIN).map(game);
    each(w, clan(e).saw.clan.clone(), |w, o| {
        if hoglin.is_some_and(|fair| !fair || !hunts(o)) {
            return;
        }
        let now = hate(o, w);
        let t = nearer(o, w, now, t);
        if now != Some(t) {
            set_hate(o, w, t);
        }
    });
}

fn run_from(e: &mut Entity, w: &World, t: i32) {
    let now = w.env.game_time;
    let time = between(e, 100, 400);
    let swine = e.kind == entity::PIGLIN;
    e.m().target = None;
    let c = clan(e);
    (c.avoid, c.avoid_until, c.walk) = (Some(t), now + time, 0);
    if swine {
        c.angry = None;
        enough_hunting(e, now);
    }
}

fn run_from_nearest(e: &mut Entity, w: &World, t: i32) {
    let avoid = clan(e).avoid.filter(|_| clan(e).avoid_until > w.env.game_time);
    let t = nearer(e, w, avoid, t);
    let target = e.m().target;
    let t = nearer(e, w, target, t);
    run_from(e, w, t);
}

/// Whether the other side is in the majority, as far as this one can see.
fn outnumbered(e: &mut Entity) -> bool {
    if e.is_baby() && e.kind == entity::HOGLIN {
        return false;
    }
    let hoglin = e.kind == entity::HOGLIN;
    let s = &clan(e).saw;
    let (p, h) = (s.piglins.len(), s.hoglins.len());
    if hoglin { p > h + 1 } else { h > p + 1 }
}

fn chase(e: &mut Entity, now: i64, t: i32) {
    e.m().target = Some(t);
    let c = clan(e);
    (c.lost, c.mate, c.target_until, c.walk) = (None, None, now + 200, 0);
}

fn rouse(e: &mut Entity, w: &mut World, t: i32) {
    let now = w.env.game_time;
    each(w, clan(e).saw.hoglins.clone(), |w, o| {
        if clan(o).pacified <= now {
            let old = o.m().target;
            let t = nearer(o, w, old, t);
            chase(o, now, t);
        }
    });
}

/// `maybeRetaliate` of piglins and brutes.
fn strike_back(e: &mut Entity, w: &mut World, t: i32) {
    if clan(e).mood == Mood::Avoid || !attackable(e, w, t) || much_further(e, w, t) {
        return;
    }
    if w.env.rules.universal_anger && w.entities.get(t).is_some_and(|t| t.player().is_some()) {
        hate_player_or(e, w, t);
        each(w, clan(e).saw.clan.clone(), |w, o| {
            if let Some(p) = visible_player(o, w) {
                set_hate(o, w, p);
            }
        });
    } else {
        set_hate(e, w, t);
        spread_hate(e, w, t);
    }
}

fn hurt(e: &mut Entity, w: &mut World, t: i32) {
    let now = w.env.game_time;
    let Some((kind, player)) = w.entities.get(t).map(|t| (t.kind, t.player().is_some())) else { return };
    match e.kind {
        entity::PIGLIN if kind != entity::PIGLIN => {
            if !e.gear(Gear::OffHand).is_empty() {
                let_go(e, w, false);
            }
            let old = clan(e).avoid.and_then(|a| w.entities.get(a)).map(|a| a.kind);
            let c = clan(e);
            (c.party, c.dance_until, c.admire) = (None, 0, 0);
            if player {
                c.no_admire = now + 400;
            }
            if old.is_some_and(|k| k != kind) {
                c.avoid = None;
            }
            if e.is_baby() {
                let c = clan(e);
                (c.avoid, c.avoid_until) = (Some(t), now + 100);
                if attackable(e, w, t) {
                    spread_hate(e, w, t);
                }
            } else if kind == entity::HOGLIN && outnumbered(e) {
                run_from(e, w, t);
                each(w, clan(e).saw.piglins.clone(), |w, o| {
                    if o.kind == entity::PIGLIN {
                        run_from_nearest(o, w, t);
                    }
                });
            } else {
                strike_back(e, w, t);
            }
        }
        entity::PIGLIN_BRUTE if !swine(kind) => strike_back(e, w, t),
        entity::HOGLIN => {
            let c = clan(e);
            (c.pacified, c.mate) = (0, None);
            if e.is_baby() {
                run_from_nearest(e, w, t);
            } else if !(clan(e).mood == Mood::Avoid && kind == entity::PIGLIN) && kind != entity::HOGLIN && !much_further(e, w, t) && attackable(e, w, t) {
                chase(e, now, t);
                rouse(e, w, t);
            }
        }
        entity::ZOGLIN => {
            let may = w.entities.get(t).is_some_and(|t| may_attack(w, e, t));
            if may && !much_further(e, w, t) {
                chase(e, now, t);
            }
        }
        _ => {}
    }
}

/// Things that upset them and wait until everyone involved can be looked up.
#[derive(Clone, Copy, Debug)]
pub enum Upset {
    /// One of them was hurt by somebody.
    Hurt(i32, i32),
    /// A player touches what piglins guard, and whether they have to see it.
    Theft(i32, bool),
}

/// Lets them react to what has happened to them.
pub fn react(w: &mut World) {
    for u in std::mem::take(&mut w.upset) {
        match u {
            Upset::Hurt(e, by) => _ = w.with_entity(e, |w, e| hurt(e, w, by)),
            Upset::Theft(player, seen) => {
                let Some(p) = w.entities.get(player).filter(|p| !p.is_spectator()) else { continue };
                let near = w.entities.find(&crate::geo::grow(p.aabb(), 16.0), |o| o.kind == entity::PIGLIN && of(o).is_none_or(|c| c.mood == Mood::Idle));
                let near = near.into_iter().filter(|i| !seen || w.entities.get(*i).is_some_and(|o| may_see(w, o, p))).collect();
                each(w, near, |w, o| if w.env.rules.universal_anger { hate_player_or(o, w, player) } else { set_hate(o, w, player) });
            }
        }
    }
}

fn may_see(w: &World, e: &Entity, t: &Entity) -> bool {
    let far = (range(e) * visible(t, e.kind)).max(2.0);
    dist2(e.pos, t.pos) <= far * far && crate::combat::sees(w, e, t)
}

// ---- things ----

fn swing_and_toss(e: &mut Entity, w: &mut World, all: Vec<Stack>, to: Option<i32>) {
    if all.iter().all(Stack::is_empty) {
        return;
    }
    let to = to.and_then(|p| at(w, p)).or_else(|| somewhere(e, w, 4, 2, true, None)).unwrap_or(e.pos);
    e.swing(w, true, true);
    let from = [e.pos[0], e.pos[1] + e.eye as f64 - 0.3f32 as f64, e.pos[2]];
    let way = scale(unit(sub(add(to, [0.0, 1.0, 0.0]), e.pos)), 0.3f32 as f64);
    all.into_iter().filter(|s| !s.is_empty()).for_each(|s| w.throw_item(from, way, s));
}

/// Puts as much as fits into the bag, and returns the rest.
fn stow(bag: &mut [Stack], mut s: Stack) -> Stack {
    for b in bag.iter_mut().filter(|b| !b.is_empty()) {
        if b.same(&s) {
            let n = (b.max_stack() - b.count).clamp(0, s.count);
            b.count += n;
            s.shrink(n);
        }
    }
    if !s.is_empty()
        && let Some(b) = bag.iter_mut().find(|b| b.is_empty())
    {
        *b = s.take();
    }
    s
}

fn keep(e: &mut Entity, w: &mut World, s: Stack) {
    let left = stow(e.m().items.get_or_insert_with(|| vec![Stack::EMPTY; 8]), s);
    swing_and_toss(e, w, vec![left], None);
}

fn has_room(e: &Entity, s: &Stack) -> bool {
    let bag = mob::of(e).and_then(|m| m.items.as_ref());
    bag.is_none_or(|b| b.iter().any(|b| b.is_empty() || b.same(s) && b.count < b.max_stack()))
}

fn put_in(e: &mut Entity, g: Gear, s: Stack, stays: bool) {
    if let Some(x) = e.gear_mut(g) {
        *x = s;
    }
    let m = e.m();
    m.drops[g as usize] = 2.0;
    if stays {
        m.mark(bit::STAYS, true);
    }
}

/// Takes gold into the other hand and looks at it.
pub fn admire(e: &mut Entity, w: &mut World, s: Stack) {
    if let Some(old) = e.gear_mut(Gear::OffHand).map(Stack::take).filter(|s| !s.is_empty()) {
        w.let_fall(e, e.pos, old);
    }
    let stays = !s.is(item::GOLD_INGOT);
    put_in(e, Gear::OffHand, s, stays);
    let c = clan(e);
    (c.trying, c.admire) = (0, w.env.game_time + ADMIRE);
    e.m().brain.stop();
}

/// Whether a player can hand it this.
pub fn takes(e: &Entity, w: &World, s: &Stack) -> bool {
    let now = w.env.game_time;
    e.kind == entity::PIGLIN && !e.is_baby() && s.is(item::GOLD_INGOT) && of(e).is_none_or(|c| c.no_admire <= now && c.admire <= now)
}

/// `stopHoldingOffHandItem`: trades it, wears it or puts it away.
fn let_go(e: &mut Entity, w: &mut World, trade: bool) {
    let s = e.gear_mut(Gear::OffHand).map(Stack::take).unwrap_or(Stack::EMPTY);
    let to = clan(e).saw.player;
    if e.is_baby() {
        if equip(e, w, &s) == 0 {
            let old = e.gear_mut(Gear::Hand).map(Stack::take).unwrap_or(Stack::EMPTY);
            if loved(&old) { keep(e, w, old) } else { swing_and_toss(e, w, vec![old], to) }
            put_in(e, Gear::Hand, s, true);
        }
    } else if s.is(item::GOLD_INGOT) {
        if trade {
            let case = Case { pos: e.block(), this: Some(e.describe(w)), ..Case::default() };
            let mut all = w.loot("gameplay/piglin_bartering", &case);
            if rare::on(Rare::Barter) {
                let ev = rare::with_item(Event { data: rare::pack(&all), ..rare::about(e) }, &s);
                all = match w.rare(Some(&mut *e), Rare::Barter, ev) {
                    Some(ev) => crate::paper::unpack_items(&ev.data),
                    None => return,
                };
            }
            swing_and_toss(e, w, all, to);
        }
    } else if equip(e, w, &s) == 0 {
        keep(e, w, s);
    }
}

/// `wantsToPickup`.
pub(super) fn wants(e: &Entity, w: &World, s: &Stack) -> bool {
    let now = w.env.game_time;
    let hates = mob::of(e).is_some_and(|m| m.target.is_some()) && of(e).is_some_and(|c| c.no_admire > now);
    if e.is_baby() && s.tag(ItemTag::IgnoredByPiglinBabies) || s.tag(ItemTag::PiglinRepellents) || hates {
        return false;
    }
    let free = !loved(e.gear(Gear::OffHand));
    if s.is(item::GOLD_INGOT) {
        free
    } else if s.is(item::GOLD_NUGGET) {
        has_room(e, s)
    } else if s.tag(ItemTag::PiglinFood) {
        of(e).is_none_or(|c| c.ate <= now) && has_room(e, s)
    } else if loved(s) {
        free && has_room(e, s)
    } else {
        let g = crate::menu::gear_of(s).unwrap_or(Gear::Hand);
        better(e, s, e.gear(g), g)
    }
}

/// Picks up something from the ground, already taken from the pile.
pub(super) fn picked(e: &mut Entity, w: &mut World, s: Stack) {
    e.m().brain.stop();
    let now = w.env.game_time;
    if loved(&s) {
        admire(e, w, s);
    } else if s.tag(ItemTag::PiglinFood) && clan(e).ate <= now {
        clan(e).ate = now + 200;
    } else if equip(e, w, &s) == 0 {
        keep(e, w, s);
    }
}

/// `hurtAndThrowTarget` throws those it hits.
pub(super) fn throw(from: &Entity, t: &mut Entity) {
    let power = from.attr(attr::ATTACK_KNOCKBACK) - t.attr(attr::KNOCKBACK_RESISTANCE);
    if power <= 0.0 {
        return;
    }
    let r = &mut t.rng;
    // Mojang takes these degrees for radians.
    let turn = (r.next_int_bounded(21) - 10) as f64;
    let flat = power * (r.next_float() * 0.5 + 0.2) as f64;
    let up = power * r.next_float() as f64 * 0.5;
    let d = scale(unit([t.pos[0] - from.pos[0], 0.0, t.pos[2] - from.pos[2]]), flat);
    let (sin, cos) = (mth::sin(turn) as f64, mth::cos(turn) as f64);
    t.push([d[0] * cos + d[2] * sin, up, d[2] * cos - d[0] * sin]);
    t.sync_vel = true;
}

/// What a hoglin thinks of having hit somebody.
pub(super) fn has_hit(e: &mut Entity, w: &mut World, t: i32) {
    if e.kind != entity::HOGLIN || e.is_baby() {
        return;
    }
    if w.entities.get(t).is_some_and(|t| t.kind == entity::PIGLIN) && outnumbered(e) {
        run_from(e, w, t);
        each(w, clan(e).saw.hoglins.clone(), |w, o| run_from_nearest(o, w, t));
    } else {
        rouse(e, w, t);
    }
}

/// What it says now. Piglins only speak up by themselves while they are idle.
pub fn sound(e: &Entity, w: &World, ambient: bool) -> Option<u16> {
    let now = w.env.game_time;
    let c = of(e);
    let mood = c.map_or(Mood::Idle, |c| c.mood);
    if ambient && swine(e.kind) && mood != Mood::Idle {
        return None;
    }
    let scared = c.is_some_and(|c| c.saw.repellent.is_some());
    Some(match e.kind {
        entity::ZOGLIN if mood == Mood::Fight => sound::ENTITY_ZOGLIN_ANGRY,
        entity::ZOGLIN => sound::ENTITY_ZOGLIN_AMBIENT,
        entity::PIGLIN_BRUTE if mood == Mood::Fight => sound::ENTITY_PIGLIN_BRUTE_ANGRY,
        entity::PIGLIN_BRUTE => sound::ENTITY_PIGLIN_BRUTE_AMBIENT,
        entity::HOGLIN if mood == Mood::Avoid || turning(e, w) => sound::ENTITY_HOGLIN_RETREAT,
        entity::HOGLIN if mood == Mood::Fight => sound::ENTITY_HOGLIN_ANGRY,
        entity::HOGLIN if scared => sound::ENTITY_HOGLIN_RETREAT,
        entity::HOGLIN => sound::ENTITY_HOGLIN_AMBIENT,
        _ if mood == Mood::Fight => sound::ENTITY_PIGLIN_ANGRY,
        _ if turning(e, w) => sound::ENTITY_PIGLIN_RETREAT,
        _ if mood == Mood::Avoid && c.and_then(|c| c.avoid.filter(|_| c.avoid_until > now)).and_then(|a| at(w, a)).is_some_and(|p| dist2(p, e.pos) < 144.0) => {
            sound::ENTITY_PIGLIN_RETREAT
        }
        _ if mood == Mood::Admire => sound::ENTITY_PIGLIN_ADMIRING_ITEM,
        _ if mood == Mood::Cheer => sound::ENTITY_PIGLIN_CELEBRATE,
        _ if c.is_some_and(|c| c.saw.holder.is_some()) => sound::ENTITY_PIGLIN_JEALOUS,
        _ if scared => sound::ENTITY_PIGLIN_RETREAT,
        _ => sound::ENTITY_PIGLIN_AMBIENT,
    })
}

/// How much a hoglin likes a place.
pub(super) fn likes_place(e: &Entity, w: &World, p: BlockPos) -> f32 {
    let bad = of(e).and_then(|c| c.saw.repellent).is_some_and(|r| {
        let d = [r.x - p.x, r.y - p.y, r.z - p.z];
        d.iter().map(|v| v * v).sum::<i32>() < 64
    });
    if bad { -1.0 } else if w.get(p.rel(Dir::Down)).is(block::CRIMSON_NYLIUM) { 10.0 } else { 0.0 }
}

/// The closest block of a kind, counted in steps. Sections without any are skipped.
fn find_block(w: &World, c: BlockPos, wide: i32, high: i32, test: impl Fn(State) -> bool) -> Option<BlockPos> {
    let (low, top) = (c.add(-wide, -high, -wide), c.add(wide, high, wide));
    let mut best: Option<(i32, BlockPos)> = None;
    for (sx, sz) in (low.x >> 4..=top.x >> 4).flat_map(|x| (low.z >> 4..=top.z >> 4).map(move |z| (x, z))) {
        let Some(ch) = w.chunks.get(&ChunkPos::new(sx, sz)) else { continue };
        for sy in low.y.max(w.low()) >> 4..=top.y.min(w.high()) >> 4 {
            if !ch.section_at(sy << 4).may_contain(&test) {
                continue;
            }
            for x in low.x.max(sx << 4)..=top.x.min((sx << 4) + 15) {
                for z in low.z.max(sz << 4)..=top.z.min((sz << 4) + 15) {
                    for y in low.y.max(sy << 4)..=top.y.min((sy << 4) + 15) {
                        let d = (x - c.x).abs() + (y - c.y).abs() + (z - c.z).abs();
                        if best.is_none_or(|b| d < b.0) && test(ch.get((x & 15) as usize, y, (z & 15) as usize)) {
                            best = Some((d, BlockPos::new(x, y, z)));
                        }
                    }
                }
            }
        }
    }
    best.map(|b| b.1)
}

impl Turn<'_> {
    pub(super) fn horde(&mut self) {
        let now = self.w.env.game_time;
        if !clan(self.e).awake || (self.e.ticks + self.e.id) % 20 == 0 {
            clan(self.e).awake = true;
            self.sense();
        }
        match self.e.kind {
            entity::HOGLIN | entity::ZOGLIN => self.hoglin(now),
            _ => self.piglin(now),
        }
        self.keep_looking(now);
        self.new_mood(now);
        self.zombify();
    }

    fn zombify(&mut self) {
        if !turning(self.e, self.w) {
            clan(self.e).zombifies = 0;
            return;
        }
        clan(self.e).zombifies += 1;
        if clan(self.e).zombifies <= 300 {
            return;
        }
        let (kind, snd) = match self.e.kind {
            entity::HOGLIN => (entity::ZOGLIN, sound::ENTITY_HOGLIN_CONVERTED_TO_ZOMBIFIED),
            entity::PIGLIN_BRUTE => (entity::ZOMBIFIED_PIGLIN, sound::ENTITY_PIGLIN_BRUTE_CONVERTED_TO_ZOMBIFIED),
            _ => (entity::ZOMBIFIED_PIGLIN, sound::ENTITY_PIGLIN_CONVERTED_TO_ZOMBIFIED),
        };
        if self.w.env.difficulty > 0 || kind == entity::ZOGLIN {
            self.call(snd);
        }
        if clan(self.e).admire > self.w.env.game_time
            && let Some(s) = self.e.gear_mut(Gear::OffHand).map(Stack::take).filter(|s| !s.is_empty())
        {
            self.w.let_fall(self.e, self.e.pos, s);
        }
        for s in self.e.m().items.take().into_iter().flatten().filter(|s| !s.is_empty()) {
            self.w.let_fall(self.e, self.e.pos, s);
        }
        let id = mob::turn_into(self.e, self.w, kind);
        self.w.with_entity(id, |w, z| crate::rare::because("conversion", || z.add_effect(w, effect::NAUSEA, 200, 0)));
    }

    fn call(&mut self, s: u16) {
        let base = if self.e.is_baby() { 1.5 } else { 1.0 };
        let pitch = self.e.spread() * 0.2 + base;
        self.e.sound(self.w, s, 1.0, pitch);
    }

    fn new_mood(&mut self, now: i64) {
        let kind = self.e.kind;
        let target = self.e.m().target.is_some();
        let c = clan(self.e);
        if c.party.is_none() || c.party_until <= now {
            c.party = None;
        }
        if c.avoid_until <= now {
            c.avoid = None;
        }
        if c.ride_until <= now {
            c.ride = None;
        }
        c.dances = c.dance_until > now;
        let mood = if kind == entity::PIGLIN && c.admire > now {
            Mood::Admire
        } else if target {
            Mood::Fight
        } else if c.avoid.is_some() {
            Mood::Avoid
        } else if c.party.is_some() {
            Mood::Cheer
        } else if c.ride.is_some() {
            Mood::Ride
        } else {
            Mood::Idle
        };
        let old = std::mem::replace(&mut c.mood, mood);
        let rides = c.ride.is_some();
        if mood == Mood::Fight {
            c.look = None;
        }
        if old != mood {
            if old == Mood::Fight {
                self.lower();
            }
            let speaks = matches!(kind, entity::PIGLIN | entity::HOGLIN) || mood == Mood::Fight;
            if speaks && let Some(s) = sound(self.e, self.w, false) {
                self.call(s);
            }
        }
        self.e.m().mark(bit::ANGRY, target);
        if kind == entity::PIGLIN && !rides && self.e.is_baby() {
            let on = self.e.vehicle.and_then(|v| self.w.entities.get(v)).is_some_and(|v| matches!(v.kind, entity::PIGLIN | entity::HOGLIN) && v.is_baby());
            if on {
                let e = &mut *self.e;
                self.w.dismount(e);
            }
        }
    }

    /// Puts the weapon down.
    fn lower(&mut self) {
        self.drop_item_use();
        self.e.m().mark(bit::BUSY, false);
        let c = clan(self.e);
        (c.bow, c.lance) = ((0, 0), Lance::default());
    }

    // ---- senses ----

    fn notices(&mut self, id: i32, far: f64) -> bool {
        let Some(t) = self.w.entities.get(id) else { return false };
        let far = (far * visible(t, self.e.kind)).max(2.0);
        !t.is_spectator() && dist2(self.e.pos, t.pos) <= far * far && self.c.sees(self.w, self.e, id)
    }

    fn sense(&mut self) {
        use entity::*;
        let kind = self.e.kind;
        let far = range(self.e);
        let mut near: Vec<(f64, i32, u16, bool)> = Vec::new();
        let e = &*self.e;
        self.w.entities.visit(&inflate(e.aabb(), [far; 3]), |o| {
            if o.id != e.id && o.info().is_living() && o.alive() && !o.is_dead() {
                near.push((dist2(e.pos, o.pos), o.id, o.kind, o.is_baby()));
            }
            true
        });
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut s = Senses::default();
        for (d, id, k, baby) in near {
            if swine(k) && !baby {
                s.clan.push(id);
            }
            if s.any.is_none() && d <= 64.0 && self.notices(id, far) {
                s.any = Some(id);
            }
            let grown = !baby;
            let wanted = match k {
                PLAYER => s.player.is_none() || s.foe.is_none() || s.bare.is_none() || s.holder.is_none(),
                PIGLIN => grown || s.friend.is_none(),
                PIGLIN_BRUTE => true,
                HOGLIN => grown || s.foal.is_none(),
                WITHER_SKELETON | WITHER => s.nemesis.is_none() && swine(kind),
                ZOMBIFIED_PIGLIN | ZOGLIN => s.zombified.is_none() && kind == PIGLIN,
                _ => false,
            } || kind == ZOGLIN && s.prey.is_none() && !matches!(k, ZOGLIN | CREEPER);
            if !wanted || !self.notices(id, far) {
                continue;
            }
            let Some(t) = self.w.entities.get(id) else { continue };
            let fair = may_attack(self.w, self.e, t);
            if kind == ZOGLIN && fair && !matches!(k, ZOGLIN | CREEPER) {
                s.prey.get_or_insert(id);
            }
            match k {
                PLAYER => {
                    s.player.get_or_insert(id);
                    if fair {
                        s.foe.get_or_insert(id);
                        if !golden(t) {
                            s.bare.get_or_insert(id);
                        }
                    }
                    if holds_gold(t) {
                        s.holder.get_or_insert(id);
                    }
                }
                PIGLIN | PIGLIN_BRUTE => {
                    if k == PIGLIN { s.friend.get_or_insert(id) } else { s.brute.get_or_insert(id) };
                    // Hoglins do not count brutes.
                    if grown && (k == PIGLIN || kind != HOGLIN) {
                        s.piglins.push(id);
                    }
                }
                HOGLIN if baby => _ = s.foal.get_or_insert(id),
                HOGLIN => {
                    s.hoglins.push(id);
                    if kind == PIGLIN && game(t) {
                        s.prey.get_or_insert(id);
                    }
                }
                WITHER_SKELETON | WITHER => _ = s.nemesis.get_or_insert(id),
                ZOMBIFIED_PIGLIN => _ = s.zombified.get_or_insert(id),
                ZOGLIN => _ = s.zombified.get_or_insert(id),
                _ => {}
            }
        }
        let here = self.e.block();
        s.repellent = match kind {
            HOGLIN => find_block(self.w, here, 8, 4, |b| b.tag(T::HoglinRepellents)),
            PIGLIN => find_block(self.w, here, 8, 4, |b| b.tag(T::PiglinRepellents) && (!b.is(block::SOUL_CAMPFIRE) || b.on(Prop::Lit))),
            _ => None,
        };
        if kind == PIGLIN && self.e.has_bit(bit::LOOTS) && self.w.env.rules.mob_griefing {
            let (e, w) = (&*self.e, &*self.w);
            let mut items: Vec<(f64, i32)> = Vec::new();
            w.entities.visit(&inflate(e.aabb(), [32.0, 16.0, 32.0]), |o| {
                if let Body::Item(i) = &o.body
                    && dist2(o.pos, e.pos) < 1024.0
                    && wants(e, w, &i.stack)
                {
                    items.push((dist2(o.pos, e.pos), o.id));
                }
                true
            });
            items.sort_by(|a, b| a.0.total_cmp(&b.0));
            s.item = items.into_iter().map(|i| i.1).find(|i| self.c.sees(self.w, self.e, *i));
        }
        clan(self.e).saw = s;
    }

    fn there(&self, id: Option<i32>) -> Option<i32> {
        id.filter(|i| self.w.entities.has(*i))
    }

    fn close(&self, id: i32, far: f64) -> bool {
        self.far(id) < far * far
    }

    // ---- looking and walking ----

    fn eye_up(&mut self, t: Option<i32>, far: f64, now: i64) -> bool {
        let Some(t) = self.there(t).filter(|t| self.far(*t) <= far * far) else { return false };
        let time = between(self.e, 45, 90);
        let c = clan(self.e);
        (c.look, c.look_until) = (Some(t), now + time);
        true
    }

    fn keep_looking(&mut self, now: i64) {
        if let Some(t) = clan(self.e).look {
            if clan(self.e).look_until <= now || !self.w.entities.has(t) {
                clan(self.e).look = None;
            } else {
                self.watch(t, 10.0, 40.0);
            }
        }
    }

    fn looks(&self) -> bool {
        of(self.e).is_some_and(|c| c.look.is_some())
    }

    /// Now and then looks at somebody.
    fn idle_looks(&mut self, now: i64) {
        if clan(self.e).look_rest > now {
            return;
        }
        let brute = self.e.kind == entity::PIGLIN_BRUTE;
        let s = &clan(self.e).saw;
        let all = [s.player, s.friend, s.any, s.brute];
        let first = self.e.rng.next_int_bounded(if brute { 5 } else { 4 });
        let free = !self.looks();
        let pick = if brute { [0, 1, 2, 3, 4] } else { [0, 1, 2, 4, 4] };
        for i in 0..pick.len() {
            let i = pick[(first as usize + i) % pick.len()];
            if i == 4 {
                clan(self.e).look_rest = now + between(self.e, 30, 60);
                return;
            }
            if free && self.eye_up(all[i], 8.0, now) {
                return;
            }
        }
    }

    fn may_walk(&self) -> bool {
        self.c.idle() && of(self.e).is_none_or(|c| c.stuck <= self.w.env.game_time)
    }

    fn walked(&mut self, ok: bool) -> bool {
        if !ok {
            let wait = self.e.rng.next_int_bounded(40) as i64;
            clan(self.e).stuck = self.w.env.game_time + wait;
        }
        ok
    }

    fn walk_to(&mut self, t: Option<i32>, reach: i32, speed: f64) -> bool {
        let Some(t) = self.there(t) else { return false };
        let ok = self.c.to_entity(self.e, self.w, t, reach, speed);
        self.walked(ok)
    }

    /// Follows somebody or something that moves.
    fn pursue(&mut self, t: i32, reach: i32, speed: f64, now: i64) {
        let c = clan(self.e);
        c.walk -= 1;
        if c.walk > 0 {
            return;
        }
        c.walk = 4;
        let ok = self.c.to_entity(self.e, self.w, t, reach, speed);
        let there = ok && self.c.nav.path.as_ref().is_some_and(|p| p.reached);
        let c = clan(self.e);
        if there { c.lost = None } else { _ = c.lost.get_or_insert(now) }
        if !ok {
            c.walk = 10;
        }
    }

    /// `SetWalkTargetAwayFrom`.
    fn get_away(&mut self, from: V3, far: f64, speed: f64, interrupts: bool) -> bool {
        let busy = !self.c.idle();
        if busy && !interrupts || dist2(self.e.pos, from) >= far * far || clan(self.e).stuck > self.w.env.game_time {
            return false;
        }
        let away = sub(self.e.pos, from);
        if busy && self.c.nav.speed == speed {
            let end = self.c.nav.path.as_ref().and_then(Path::end).map(|p| p.center());
            if end.is_some_and(|p| crate::geo::dot(sub(p, self.e.pos), away) > 0.0) {
                return false;
            }
        }
        for _ in 0..3 {
            if let Some(to) = somewhere(self.e, self.w, 16, 7, true, Some(away)) {
                let ok = self.c.to(self.e, self.w, to, speed);
                return self.walked(ok);
            }
        }
        self.walked(false)
    }

    fn flee_block(&mut self, interrupts: bool) {
        if let Some(p) = clan(self.e).saw.repellent {
            self.get_away([p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5], 8.0, 1.0, interrupts);
        }
    }

    /// Strolls, joins others, or stands around.
    fn idle_walks(&mut self, speed: f64, now: i64) {
        if clan(self.e).rest > now {
            return;
        }
        if !self.c.idle() {
            clan(self.e).rest = now + between(self.e, 30, 60);
            return;
        }
        if !self.may_walk() {
            return;
        }
        let kind = self.e.kind;
        // Stroll, join a piglin, go where it looks, join a brute, go home, walk around home, nothing.
        let weights = match kind {
            entity::PIGLIN => [2, 2, 2, 0, 0, 0, 1],
            entity::PIGLIN_BRUTE => [2, 2, 0, 2, 2, 2, 1],
            _ => [2, 0, 2, 0, 0, 0, 1],
        };
        for i in self.order(weights) {
            let done = weights[i] > 0
                && match i {
                    0 => {
                        let to = somewhere(self.e, self.w, 10, 7, true, None);
                        to.is_some_and(|to| {
                            let ok = self.c.to(self.e, self.w, to, speed);
                            self.walked(ok)
                        })
                    }
                    1 | 3 => {
                        let t = if i == 1 { clan(self.e).saw.friend } else { clan(self.e).saw.brute };
                        let t = self.there(t).filter(|t| self.close(*t, 8.0));
                        t.is_some() && {
                            self.eye_up(t, 8.0, now);
                            self.walk_to(t, 2, speed)
                        }
                    }
                    2 => {
                        let shy = kind == entity::PIGLIN && clan(self.e).saw.holder.is_some();
                        let t = clan(self.e).look;
                        !shy && t.is_some() && self.walk_to(t, 3, speed)
                    }
                    4 | 5 => self.home(i == 5, speed, now),
                    _ => {
                        clan(self.e).rest = now + between(self.e, 30, 60);
                        true
                    }
                };
            if done {
                return;
            }
        }
    }

    /// `StrollToPoi` and `StrollAroundPoi`.
    fn home(&mut self, around: bool, speed: f64, now: i64) -> bool {
        let Some(h) = self.e.m().home else { return false };
        let d = dist2(h.center(), self.e.pos);
        if clan(self.e).home_at[around as usize] > now || d > if around { 25.0 } else { 10_000.0 } {
            return false;
        }
        clan(self.e).home_at[around as usize] = now + if around { 180 } else { 80 };
        if around {
            let Some(to) = somewhere(self.e, self.w, 8, 6, true, None) else { return true };
            self.c.to(self.e, self.w, to, speed);
        } else {
            self.set_out(h, 2, speed);
        }
        true
    }

    // ---- piglins ----

    fn beside_undead(&self) -> bool {
        of(self.e).and_then(|c| c.saw.zombified).is_some_and(|z| self.close(z, 6.0))
    }

    /// `findNearestValidAttackTarget`.
    fn enemy(&mut self) -> Option<i32> {
        let now = self.w.env.game_time;
        if self.e.kind == entity::PIGLIN && self.beside_undead() {
            return None;
        }
        if let Some(t) = hate(self.e, self.w).filter(|t| attackable(self.e, self.w, *t)) {
            return Some(t);
        }
        let brute = self.e.kind == entity::PIGLIN_BRUTE;
        let c = clan(self.e);
        let (foe, nemesis, bare) = (c.saw.foe, c.saw.nemesis, c.saw.bare);
        if (brute || c.enraged > now) && self.there(foe).is_some() {
            return foe;
        }
        if self.there(nemesis).is_some() {
            return nemesis;
        }
        let bare = bare.filter(|_| !brute)?;
        (attackable(self.e, self.w, bare) && self.c.sees(self.w, self.e, bare)).then_some(bare)
    }

    fn piglin(&mut self, now: i64) {
        let brute = self.e.kind == entity::PIGLIN_BRUTE;
        let baby = self.e.is_baby();
        if !brute {
            self.always_piglin(now, baby);
        }
        if let Some(t) = hate(self.e, self.w)
            && self.w.entities.get(t).is_some_and(|t| t.is_dead() && (t.player().is_none() || self.w.env.rules.forgive_dead_players))
        {
            clan(self.e).angry = None;
        }
        let holder = clan(self.e).saw.holder;
        match clan(self.e).mood {
            Mood::Admire => self.admires(now),
            Mood::Fight => self.fights(now, brute),
            Mood::Avoid => {
                let from = clan(self.e).avoid;
                if let Some(p) = from.and_then(|t| at(self.w, t)) {
                    self.get_away(p, 12.0, 1.0, true);
                }
                self.idle_looks(now);
                self.idle_walks(0.6, now);
                let kind = from.and_then(|t| self.w.entities.get(t)).map(|t| t.kind);
                let enough = match kind {
                    None => true,
                    Some(entity::HOGLIN) => !outnumbered(self.e),
                    Some(k) if undead(k) => clan(self.e).saw.zombified != from,
                    _ => false,
                };
                if enough {
                    clan(self.e).avoid = None;
                }
            }
            Mood::Cheer => {
                self.flee_block(false);
                if !self.looks() {
                    self.eye_up(holder, 14.0, now);
                }
                self.pick_fight(now, baby);
                self.cheers(now);
            }
            Mood::Ride => self.rides(now),
            Mood::Idle => {
                if !brute && !self.looks() {
                    self.eye_up(holder, 14.0, now);
                }
                self.pick_fight(now, baby);
                if !brute {
                    self.starts_hunt(now, baby);
                    self.flee_block(false);
                    if baby {
                        self.wants_ride(now);
                    }
                }
                self.idle_looks(now);
                self.idle_walks(0.6, now);
            }
        }
        if brute && clan(self.e).mood == Mood::Fight && self.e.rng.next_float() < 0.0125 {
            self.call(sound::ENTITY_PIGLIN_BRUTE_ANGRY);
        }
    }

    fn always_piglin(&mut self, now: i64, baby: bool) {
        let s = &clan(self.e).saw;
        let (nemesis, zombified, item) = (s.nemesis, s.zombified, s.item);
        let near = self.beside_undead();
        for (t, on) in [(nemesis, baby), (zombified, near)] {
            if on && self.there(t).is_some() && clan(self.e).avoid.is_none_or(|_| clan(self.e).avoid_until <= now) {
                let time = between(self.e, 100, 140);
                let c = clan(self.e);
                (c.avoid, c.avoid_until) = (t, now + time);
            }
        }
        if clan(self.e).admire <= now && !self.e.gear(Gear::OffHand).is_empty() && self.e.gear(Gear::OffHand).info().components["minecraft:blocks_attacks"].is_null() {
            let_go(self.e, self.w, true);
        }
        let gold = item.and_then(|i| self.w.entities.get(i)).is_some_and(|i| matches!(&i.body, Body::Item(i) if loved(&i.stack)));
        let c = clan(self.e);
        if gold && c.admire <= now && c.no_admire <= now && c.no_walk <= now {
            c.admire = now + ADMIRE;
        }
        let target = self.e.m().target;
        if let Some(t) = target.and_then(|t| self.w.entities.get(t)).filter(|t| t.is_dead())
            && clan(self.e).party.is_none()
        {
            let (at, hoglin, player) = (t.block(), t.kind == entity::HOGLIN, t.player().is_some());
            let dances = hoglin && self.e.rng.next_float() < 0.1;
            if hoglin {
                enough_hunting(self.e, now);
            }
            let c = clan(self.e);
            (c.party, c.party_until) = (Some(at), now + PARTY);
            if dances {
                c.dance_until = now + PARTY;
            }
            if !player || self.w.env.rules.forgive_dead_players {
                c.angry = None;
                self.e.m().target = None;
            }
        }
    }

    fn pick_fight(&mut self, now: i64, baby: bool) {
        if !baby && let Some(t) = self.enemy() {
            chase(self.e, now, t);
        }
    }

    fn starts_hunt(&mut self, now: i64, baby: bool) {
        let c = clan(self.e);
        let Some(t) = c.saw.prey.filter(|_| !baby && c.hunted <= now && c.angry_until.min(if c.angry.is_some() { i64::MAX } else { 0 }) <= now) else { return };
        let friends = c.saw.piglins.clone();
        let hunted = |i: &i32| self.w.entities.get(*i).and_then(of).is_some_and(|c| c.hunted > now);
        if !hunts(self.e) || self.there(Some(t)).is_none() || friends.iter().any(hunted) {
            return;
        }
        set_hate(self.e, self.w, t);
        enough_hunting(self.e, now);
        spread_hate(self.e, self.w, t);
        each(self.w, friends, |_, o| enough_hunting(o, now));
    }

    fn admires(&mut self, now: i64) {
        if loved(self.e.gear(Gear::OffHand)) {
            return;
        }
        let empty = self.e.gear(Gear::OffHand).is_empty();
        let item = clan(self.e).saw.item;
        let item = self.there(item).filter(|i| self.close(*i, 9.0));
        if let Some(i) = item {
            let at = self.w.entities.get(i).map_or([0.0; 3], |i| i.pos);
            self.c.look_with(at, 10.0, 40.0);
            self.pursue(i, 0, 1.0, now);
        }
        let c = clan(self.e);
        if empty && item.is_none() {
            c.admire = 0;
        } else if empty {
            c.trying += 1;
            if c.trying > 200 {
                (c.admire, c.trying, c.no_walk) = (0, 0, now + 200);
            }
        }
    }

    fn cheers(&mut self, now: i64) {
        let Some(p) = clan(self.e).party else { return };
        let dances = clan(self.e).dance_until > now;
        if self.may_walk() {
            let (reach, speed) = if dances { (4, 0.6) } else { (2, 1.0) };
            let mut near = || self.e.rng.next_int_bounded(3) - 1;
            let to = p.add(near(), 0, near());
            if dist2(to.center(), self.e.pos) >= (reach * reach) as f64 {
                let ok = self.set_out(to, reach, speed);
                self.walked(ok);
                return;
            }
        }
        if clan(self.e).rest > now {
            return;
        }
        match self.e.rng.next_int_bounded(3) {
            0 if !self.looks() => {
                let t = clan(self.e).saw.friend;
                self.eye_up(t, 8.0, now);
            }
            1 if self.may_walk() => {
                if let Some(to) = somewhere(self.e, self.w, 2, 1, true, None) {
                    let ok = self.c.to(self.e, self.w, to, 0.6);
                    self.walked(ok);
                }
            }
            _ => clan(self.e).rest = now + between(self.e, 10, 20),
        }
    }

    /// Young piglins sometimes ride young hoglins.
    fn wants_ride(&mut self, now: i64) {
        if clan(self.e).saw.foal.is_none() || clan(self.e).ride.is_some() {
            return;
        }
        let c = clan(self.e);
        if c.ride_wait > 0 {
            c.ride_wait -= 1;
            if c.ride_wait > 0 {
                return;
            }
            let (wait, time) = (between(self.e, 200, 800), between(self.e, 200, 600));
            let c = clan(self.e);
            (c.ride, c.ride_until, c.ride_wait) = (c.saw.foal, now + time, wait as i32);
        } else {
            clan(self.e).ride_wait = between(self.e, 200, 800) as i32;
        }
    }

    fn rides(&mut self, now: i64) {
        let hit = |e: &Entity| e.living.as_ref().is_some_and(|l| l.attacker.is_some());
        let target = clan(self.e).ride;
        if self.e.vehicle.is_none()
            && let Some(t) = self.there(target)
        {
            if self.close(t, 1.0) {
                // On top of whoever sits there already, up to three.
                let mut top = t;
                for _ in 0..2 {
                    match self.w.entities.get(top).and_then(|v| v.riders.first().copied()) {
                        Some(r) if r != self.e.id => top = r,
                        _ => break,
                    }
                }
                let e = &mut *self.e;
                self.w.with_entity(top, |w, v| w.mount(e, v));
            } else if self.may_walk() {
                self.eye_up(Some(t), 16.0, now);
                self.walk_to(Some(t), 1, 0.8);
            }
        }
        if !self.looks() {
            let holder = clan(self.e).saw.holder;
            self.eye_up(holder, 8.0, now);
        }
        if self.e.vehicle.is_some() && !self.looks() {
            self.idle_looks(now);
        }
        let on = self.e.vehicle.or(target);
        let fine = on.and_then(|v| self.w.entities.get(v)).is_some_and(|v| {
            let lonely = v.kind == entity::PIGLIN && v.vehicle.is_none();
            !v.is_dead() && dist2(v.pos, self.e.pos) < 64.0 && (mob::of(v).is_none() || v.is_baby() && !hit(v) && !hit(self.e) && !lonely)
        });
        if !fine {
            clan(self.e).ride = None;
            let e = &mut *self.e;
            self.w.dismount(e);
        }
    }

    // ---- fights ----

    /// Whether a target is still worth it, whoever chose it.
    fn worth(&mut self, t: i32, now: i64) -> bool {
        let lost = clan(self.e).lost.is_some_and(|s| now - s > 200);
        !lost && self.w.entities.get(t).is_some_and(|o| may_attack(self.w, self.e, o))
    }

    fn fights(&mut self, now: i64, brute: bool) {
        let Some(t) = self.e.m().target else { return };
        if !self.worth(t, now) || self.enemy() != Some(t) || !brute && self.beside_undead() {
            self.e.m().target = None;
            return;
        }
        let hand = self.e.gear(Gear::Hand).clone();
        let sees = self.c.sees(self.w, self.e, t);
        if holds_spear(&hand) && !brute {
            let mut l = clan(self.e).lance;
            self.watch(t, 10.0, 40.0);
            self.charge(&mut l, t, 10.0, 1);
            clan(self.e).lance = l;
            return;
        }
        let bow = self.holds(item::CROSSBOW) && !brute;
        let reach = bow.then_some(8.0);
        if bow && sees && self.c.idle() && self.close(t, 5.0) {
            self.watch(t, 10.0, 40.0);
            self.c.step = Step::Strafe;
            self.c.strafe = (-0.75, 0.0);
            self.e.yaw = self.e.head;
        }
        let within = match reach {
            Some(far) => self.close(t, far - 1.0),
            None => in_reach(self.w, self.e, t),
        };
        if sees && within {
            if !self.c.idle() {
                self.c.halt();
            }
            clan(self.e).walk = 0;
        } else {
            self.watch(t, 10.0, 40.0);
            self.pursue(t, 0, 1.0, now);
        }
        if bow {
            let in_range = reach.map_or(within, |far| self.close(t, far));
            if sees && in_range { self.shoots(t) } else { self.lower() }
        } else if sees && clan(self.e).hit <= now && in_reach(self.w, self.e, t) {
            clan(self.e).hit = now + 20;
            self.watch(t, 10.0, 40.0);
            self.e.swing(self.w, false, true);
            strike(self.e, self.w, t);
        }
    }

    /// `CrossbowAttack`.
    fn shoots(&mut self, t: i32) {
        self.watch(t, 10.0, 40.0);
        let (step, wait) = clan(self.e).bow;
        clan(self.e).bow = match step {
            0 => {
                self.raise(item::CROSSBOW);
                self.e.m().mark(bit::BUSY, true);
                (1, 0)
            }
            1 => {
                let held = self.e.living.as_ref().and_then(|l| l.using.as_ref()).map(|u| (u.total - u.left, 25 - 5 * u.stack.enchantment(Some(ENCHANTS.quick_charge))));
                match held {
                    None => (0, 0),
                    Some((n, need)) if n >= need => {
                        self.drop_item_use();
                        self.e.m().mark(bit::BUSY, false);
                        (2, 20 + self.e.rng.next_int_bounded(20))
                    }
                    _ => (1, 0),
                }
            }
            2 if wait > 1 => (2, wait - 1),
            2 => (3, 0),
            _ => {
                throw_at(self.e, self.w, t, 1.0);
                self.e.m().idle = 0;
                (0, 0)
            }
        };
    }

    /// Comes, charges with the spear lowered, and backs off. `every`: how many ticks pass between calls.
    pub(super) fn charge(&mut self, l: &mut Lance, t: i32, near: f64, every: i32) {
        let d = self.far(t);
        let more = if self.e.vehicle.is_some() { 2.0 } else { 0.0 };
        let speed = self.e.vehicle.and_then(|v| self.w.entities.get(v)).map_or(1.0, |v| match v.kind {
            entity::CAMEL_HUSK => 4.0,
            entity::ZOMBIE_HORSE => 1.4,
            _ => 1.0,
        });
        let Some(foe) = at(self.w, t) else { return };
        let away = sub(self.e.pos, foe);
        if l.step == COMING {
            if d > near * near {
                self.c.to_entity(self.e, self.w, t, 0, speed);
                return;
            }
            let hand = self.e.gear(Gear::Hand).clone();
            let k = &hand.info().components["minecraft:kinetic_weapon"];
            let n = |v: &serde_json::Value| v.as_i64().unwrap_or(0) as i32;
            self.c.halt();
            *l = Lance { step: CHARGING, left: (n(&k["delay_ticks"]) + n(&k["damage_conditions"]["max_duration_ticks"]) + every - 1) / every, to: None };
            if let Some(x) = &mut self.e.living {
                x.using = Some(Using { off_hand: false, left: 72000, total: 72000, stack: hand });
            }
        }
        if l.step == CHARGING {
            l.left -= 1;
            if l.left > 0 {
                if let Some(to) = l.to {
                    self.c.to(self.e, self.w, to, speed);
                    if self.c.idle() {
                        l.to = None;
                    }
                } else {
                    self.c.to_entity(self.e, self.w, t, 0, speed);
                    if d < 4.0 || self.c.idle() {
                        let far = d.sqrt();
                        l.to = self.back_off(6.0 + more - far, 7.0 + more - far, away);
                    }
                }
                return;
            }
            self.drop_item_use();
            self.c.halt();
            let far = d.sqrt();
            *l = Lance { step: LEAVING, left: 100 / every, to: self.back_off((9.0 + more - far).max(0.0), (11.0 + more - far).max(1.0), away) };
        }
        l.left -= 1;
        let Some(to) = l.to.filter(|_| l.left > 0) else {
            *l = Lance::default();
            return;
        };
        self.c.to(self.e, self.w, to, speed);
        if self.c.idle() {
            self.c.halt();
            *l = Lance::default();
        }
    }

    /// `SpearUseGoal`, which thinks every other tick.
    pub(super) fn lance(&mut self, m: &mut Memo) {
        let Some(t) = self.target() else { return };
        let mut l = Lance { step: m.b as u8, left: m.c, to: (m.a == 1).then_some(m.at) };
        let to = self.eyes_of(t);
        face(self.e, to, 30.0, 30.0);
        self.watch(t, 30.0, 30.0);
        self.charge(&mut l, t, 10.0, 2);
        (m.b, m.c, m.a, m.at) = (l.step as i32, l.left, l.to.is_some() as i32, l.to.unwrap_or_default());
    }

    /// `LandRandomPos.getPosAway` with a smallest distance.
    fn back_off(&mut self, least: f64, most: f64, away: V3) -> Option<V3> {
        let me = self.e.pos;
        let wide = most.max(1.0).ceil() as i32;
        (0..4).find_map(|_| somewhere(self.e, self.w, wide, 7, true, Some(away)).filter(|p| flat2(sub(*p, me)) >= least * least))
    }

    // ---- hoglins ----

    fn hoglin(&mut self, now: i64) {
        let zoglin = self.e.kind == entity::ZOGLIN;
        let baby = self.e.is_baby();
        if !zoglin && clan(self.e).mood != Mood::Avoid {
            if clan(self.e).saw.repellent.is_some() && clan(self.e).pacified <= now {
                clan(self.e).pacified = now + 200;
                self.e.m().target = None;
            }
            self.courts(now);
        }
        match clan(self.e).mood {
            Mood::Fight => {
                let Some(t) = self.e.m().target else { return };
                if clan(self.e).target_until <= now || !self.worth(t, now) || clan(self.e).mate.is_some() {
                    self.e.m().target = None;
                    return;
                }
                let sees = self.c.sees(self.w, self.e, t);
                if sees && in_reach(self.w, self.e, t) {
                    if !self.c.idle() {
                        self.c.halt();
                    }
                    clan(self.e).walk = 0;
                    if clan(self.e).hit <= now {
                        clan(self.e).hit = now + if baby { 15 } else { 40 };
                        self.watch(t, 10.0, 40.0);
                        self.e.swing(self.w, false, true);
                        strike(self.e, self.w, t);
                    }
                } else {
                    self.watch(t, 10.0, 40.0);
                    self.pursue(t, 0, 1.0, now);
                }
            }
            Mood::Avoid => {
                let from = clan(self.e).avoid;
                if let Some(p) = from.and_then(|t| at(self.w, t)) {
                    self.get_away(p, 15.0, 1.3, false);
                }
                self.idle_walks(0.4, now);
                self.sometimes_looks(now);
                if !baby && !outnumbered(self.e) || self.there(from).is_none() {
                    clan(self.e).avoid = None;
                }
            }
            _ => {
                let courting = clan(self.e).mate.is_some();
                if !zoglin {
                    self.flee_block(true);
                }
                let c = clan(self.e);
                let t = if zoglin { c.saw.prey } else { c.saw.foe.filter(|_| c.pacified <= now && !courting) };
                if let Some(t) = self.there(t).filter(|t| self.w.entities.get(*t).is_some_and(|t| !t.is_dead())) {
                    chase(self.e, now, t);
                    // Only what others tell it is forgotten after a while.
                    clan(self.e).target_until = i64::MAX;
                }
                if !zoglin && !baby {
                    let p = clan(self.e).saw.piglins.first().copied().and_then(|p| at(self.w, p));
                    if let Some(p) = p {
                        self.get_away(p, 8.0, 0.4, false);
                    }
                }
                self.sometimes_looks(now);
                if baby && !zoglin && self.may_walk() {
                    let t = clan(self.e).saw.hoglins.first().copied();
                    if t.is_some_and(|t| self.close(t, 17.0) && !self.close(t, 5.0)) {
                        self.eye_up(t, 17.0, now);
                        self.walk_to(t, 4, 0.6);
                    }
                }
                if !courting {
                    self.idle_walks(0.4, now);
                }
            }
        }
    }

    fn sometimes_looks(&mut self, now: i64) {
        if clan(self.e).look_rest > now {
            return;
        }
        clan(self.e).look_rest = now + between(self.e, 30, 60);
        if !self.looks() {
            let t = clan(self.e).saw.any;
            self.eye_up(t, 8.0, now);
        }
    }

    /// `AnimalMakeLove`.
    fn courts(&mut self, now: i64) {
        if self.e.m().love <= 0 {
            clan(self.e).mate = None;
            return;
        }
        if clan(self.e).mate.is_none() {
            let e = &*self.e;
            let o = nearest(self.w, e, &Who::Kinds(vec![e.kind]), [8.0; 3], |o| mob::of(o).is_some_and(|m| m.love > 0) && mob::matches_up(e, o));
            let Some(o) = o else { return };
            let time = between(self.e, 60, 110);
            clan(self.e).mate = Some((o, now + time));
        }
        let Some((o, when)) = clan(self.e).mate else { return };
        if !alive(self.w, Some(o)).and_then(mob::of).is_some_and(|m| m.love > 0) || !self.close(o, 8.0) {
            clan(self.e).mate = None;
            return;
        }
        self.watch(o, 10.0, 40.0);
        self.pursue(o, 2, 0.6, now);
        if when <= now && self.close(o, 3.0) {
            mob::breed(self.e, self.w, o);
            clan(self.e).mate = None;
        }
    }
}

// ---- striders ----

fn cold(e: &Entity) -> bool {
    e.kind == entity::STRIDER && mob::of(e).is_some_and(|m| m.look != 0)
}

/// Striders shiver away from the heat, and float on lava.
pub(super) fn stride(e: &mut Entity, w: &mut World, before: bool) {
    if !before {
        if e.in_lava() {
            let p = e.block();
            if e.pos[1] > p.y as f64 + 0.5 - 1.0e-5 && !w.get(p.rel(Dir::Up)).is_lava() {
                e.on_ground = true;
            } else {
                e.vel = scale(e.vel, 0.5);
                e.vel[1] += 0.05;
            }
        }
        return;
    }
    if e.in_lava() {
        e.fall = 0.0;
    }
    let (tempted, panics) = (doing(e, |g| matches!(g, Goal::Tempt { .. })), doing(e, |g| matches!(g, Goal::Panic { .. })));
    if tempted && e.rng.next_int_bounded(140) == 0 {
        cry(e, w, sound::ENTITY_STRIDER_HAPPY);
    } else if panics && e.rng.next_int_bounded(60) == 0 {
        cry(e, w, sound::ENTITY_STRIDER_RETREAT);
    }
    if e.has_bit(bit::NO_AI) {
        return;
    }
    let hot = |s: State| s.tag(T::StriderWarmBlocks);
    let warm = e.in_lava()
        || hot(w.get(e.block()))
        || hot(w.get(e.ground_block(w, 0.2)))
        || e.vehicle.and_then(|v| w.entities.get(v)).is_some_and(|v| v.kind == entity::STRIDER && !cold(v));
    if cold(e) == warm {
        e.m().look = !warm as i32;
        if let Some(l) = &mut e.living {
            l.stale = true;
        }
    }
}

fn cry(e: &mut Entity, w: &mut World, s: u16) {
    let pitch = e.spread() * 0.2 + if e.is_baby() { 1.5 } else { 1.0 };
    e.sound(w, s, 1.0, pitch);
}

/// Whether it is too busy to make its usual noises.
pub fn distracted(e: &Entity) -> bool {
    doing(e, |g| matches!(g, Goal::Tempt { .. } | Goal::Panic { .. }))
}

fn lava_top(w: &World, p: BlockPos) -> bool {
    w.get(p).is_lava() && path::passable(w.get(p.rel(Dir::Up)))
}

impl Turn<'_> {
    /// `StriderGoToLavaGoal`.
    pub(super) fn wants_lava(&mut self, m: &mut Memo) -> bool {
        !self.e.in_lava() && self.seek(m, 0, 8, 2, 0, lava_top)
    }

    pub(super) fn still_wants_lava(&self, m: &Memo) -> bool {
        !self.e.in_lava() && lava_top(self.w, block_at(m.at))
    }

    pub(super) fn to_lava(&mut self, m: &mut Memo) {
        let p = block_at(m.at);
        if dist2(p.center(), self.e.pos) < 1.0 {
            m.a -= 1;
            return;
        }
        m.a += 1;
        if m.a % 20 == 0 {
            self.set_out(p, 1, 1.0);
        }
    }
}
