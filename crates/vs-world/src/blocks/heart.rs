//! Creaking hearts: they call a creaking at night and keep it alive.

use crate::block_entity::Data;
use crate::entity::physics::Mover3;
use crate::entity::{Entity, mob};
use crate::geo::{V3, add, dist2, scale, sub};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::Source;
use crate::world::World;
use vs_data::ids::{BlockTag, Prop, block, entity, particle, sound, val};
use vs_data::default_state;
use vs_math::random::RandomSource;

#[derive(Clone, Debug, Default)]
pub struct Heart {
    /// The creaking that belongs to this heart.
    pub creaking: Option<u128>,
    age: i64,
    wait: i32,
    /// Ticks for which it still groans after its creaking was hurt, and where that was.
    groans: i32,
    from: V3,
    signal: i32,
}

crate::saved!(Heart { creaking });

fn heart_of(w: &mut World, p: BlockPos) -> Option<&mut Heart> {
    match &mut w.block_entity(p)?.data {
        Data::Heart(h) => Some(h),
        _ => None,
    }
}

/// Whether a creaking still has its heart.
pub fn guards(w: &World, p: BlockPos, id: u128) -> bool {
    matches!(w.block_data(p), Some(Data::Heart(h)) if h.creaking == Some(id))
}

pub fn signal(w: &World, p: BlockPos) -> i32 {
    match w.block_data(p) {
        Some(Data::Heart(h)) => h.signal,
        _ => 0,
    }
}

fn middle(e: &Entity) -> V3 {
    add(e.pos, [0.0, e.height as f64 / 2.0, 0.0])
}

pub fn tick(w: &mut World, p: BlockPos) {
    let s = w.get(p);
    let Some(h) = heart_of(w, p) else { return };
    h.age += 1;
    let mine = h.creaking;
    let id = mine.and_then(|u| w.entities.by_uuid(u));
    let at = id.and_then(|i| w.entities.get(i)).map(middle);
    let feet = id.and_then(|i| w.entities.get(i)).map(|e| e.pos);
    let bottom = [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5];
    let far = feet.map_or(0.0, |f| dist2(f, bottom).sqrt());
    let signal = if mine.is_none() || id.is_none() || s.val(Prop::CreakingHeartState) == val::UPROOTED { 0 } else { 15 - (far.clamp(0.0, 32.0) / 32.0 * 15.0).floor() as i32 };
    let Some(h) = heart_of(w, p) else { return };
    let changed = std::mem::replace(&mut h.signal, signal) != signal;
    let groans = h.groans;
    if groans > 0 {
        if groans % 10 == 0 && let Some(a) = at {
            h.from = a;
        }
        h.groans -= 1;
    }
    let from = h.from;
    h.wait -= 1;
    let due = h.wait < -1;
    if changed {
        w.update_comparators(p, s.block());
    }
    if groans > 0 {
        let c = p.center();
        if groans > 50 && let Some(a) = at {
            trail(w, a, c, 1, true);
            trail(w, a, c, 1, false);
        }
        if groans % 10 == 0 {
            let part = 0.2 + 0.8 * (100 - groans) as f64 / 100.0;
            let at = add(scale(sub(c, from), part), from);
            w.sound_at(None, at, sound::BLOCK_CREAKING_HEART_HURT, Source::Blocks, groans as f32 / 200.0 + 0.5, 1.0);
        }
    }
    if !due {
        return;
    }
    let wait = w.random(5) + 20;
    if let Some(h) = heart_of(w, p) {
        h.wait = wait;
    }
    let awake = w.env.creaking_active();
    let state = if mine.is_none() && !super::connect::heart_has_logs(w, s, p) {
        val::UPROOTED
    } else if awake {
        val::AWAKE
    } else {
        val::DORMANT
    };
    if s.val(Prop::CreakingHeartState) != state {
        w.set_all(p, s.with(Prop::CreakingHeartState, state));
        if state == val::UPROOTED {
            return;
        }
    }
    if mine.is_none() {
        let near = w.nearest_player(p.corner(), 32.0).is_some();
        if state == val::AWAKE && w.env.rules.monsters() && w.env.difficulty > 0 && near {
            call(w, p);
        }
        return;
    }
    let Some(id) = id else {
        if let Some(h) = heart_of(w, p).filter(|h| h.age >= 30) {
            h.creaking = None;
        }
        return;
    };
    let gone = w.with_entity(id, |w, e| !awake && !e.has_bit(mob::bit::STAYS) || far > 34.0 || crate::entity::ai::more::traps(e, w));
    if gone == Some(true) {
        dismiss(w, p, id);
    }
}

/// `spawnProtector`: five tries to find a place on solid ground.
fn call(w: &mut World, p: BlockPos) {
    for _ in 0..5 {
        let (x, z) = (w.random(33) - 16, w.random(33) - 16);
        let mut q = p.add(x, 8, z);
        let mut found = false;
        for _ in 0..17 {
            let under = q.rel(Dir::Down);
            let s = w.get(under);
            if w.get(q).collision().is_empty() && s.sturdy(Dir::Up.id(), vs_data::Support::Full) && !s.tag(BlockTag::Leaves) {
                found = true;
                break;
            }
            q = under;
        }
        if !found || !w.loaded(q) {
            continue;
        }
        let yaw = w.rng.next_float() * 360.0;
        let mut e = mob::make(w, entity::CREAKING, [q.x as f64 + 0.5, q.y as f64, q.z as f64 + 0.5], yaw);
        if !w.is_free(&e.aabb(), Mover3::NOBODY, -1) {
            continue;
        }
        mob::settle(&mut e, w, mob::Why::Spawner);
        e.m().home = Some(p);
        let uuid = e.uuid;
        e.sound(w, sound::ENTITY_CREAKING_SPAWN, 1.0, 1.0);
        let id = w.add_entity(e);
        if let Some(e) = w.entities.get(id) {
            let e = (e.id, e.pos);
            w.with_entity(e.0, |w, e| {
                w.notice_at(vs_data::ids::game_event::ENTITY_PLACE, e.pos, e, None);
                e.event(w, 60);
            });
        }
        if let Some(h) = heart_of(w, p) {
            (h.creaking, h.age) = (Some(uuid), 0);
        }
        w.sound(None, p, sound::BLOCK_CREAKING_HEART_SPAWN, 1.0, 1.0);
        w.block_entity_changed(p);
        return;
    }
}

fn dismiss(w: &mut World, p: BlockPos, id: i32) {
    w.with_entity(id, |w, e| crumble(e, w));
    if let Some(h) = heart_of(w, p) {
        h.creaking = None;
    }
    w.block_entity_changed(p);
}

/// `Creaking.tearDown`.
pub fn crumble(e: &mut Entity, w: &mut World) {
    let spread = [e.width as f64 * 0.3, e.height as f64 * 0.3, e.width as f64 * 0.3];
    let at = middle(e);
    w.block_particles(particle::BLOCK_CRUMBLE, default_state(block::PALE_OAK_WOOD), at, 100, spread, 0.0);
    w.block_particles(particle::BLOCK_CRUMBLE, default_state(block::CREAKING_HEART).with(Prop::CreakingHeartState, val::AWAKE), at, 10, spread, 0.0);
    e.sound(w, sound::ENTITY_CREAKING_DEATH, 1.0, 1.0);
    e.removed = true;
}

/// Sparks between the creaking and its heart.
fn trail(w: &mut World, from: V3, to: V3, n: i32, towards_creaking: bool) {
    let colour = if towards_creaking { 16545810 } else { 6250335 };
    for _ in 0..n {
        let mut r = |by: f64| (w.rng.next_double() - 0.5) * by;
        let a = add(from, [r(0.9), r(2.7), r(0.9)]);
        let b = add(to, [r(1.0), r(1.0), r(1.0)]);
        let (a, b) = if towards_creaking { (b, a) } else { (a, b) };
        let time = w.random(40) + 10;
        w.trail_particle(a, b, colour, time);
    }
}

/// `creakingHurt`: the heart bleeds resin.
pub fn hurt(w: &mut World, p: BlockPos, e: &Entity) {
    if !guards(w, p, e.uuid) {
        return;
    }
    let from = middle(e);
    let Some(h) = heart_of(w, p).filter(|h| h.groans <= 0) else { return };
    (h.groans, h.from) = (100, from);
    trail(w, from, p.center(), 20, false);
    if w.get(p).val(Prop::CreakingHeartState) == val::AWAKE {
        for _ in 0..2 + w.random(2) {
            bleed(w, p);
        }
    }
}

fn shuffled(w: &mut World) -> [Dir; 6] {
    let mut d = Dir::ALL;
    for i in (1..6).rev() {
        d.swap(i, w.random(i as i32 + 1) as usize);
    }
    d
}

fn bleed(w: &mut World, start: BlockPos) {
    let mut line = std::collections::VecDeque::from([(start, 0)]);
    let mut seen = vec![start];
    while let Some((p, deep)) = line.pop_front().filter(|_| seen.len() <= 64) {
        if w.get(p).tag(BlockTag::PaleOakLogs) {
            for d in shuffled(w) {
                let q = p.rel(d);
                let s = w.get(q);
                let clump = if s.is_air() {
                    default_state(block::RESIN_CLUMP)
                } else if s.is(block::WATER) && s.val(Prop::Level) == 0 {
                    default_state(block::RESIN_CLUMP).with_bool(Prop::Waterlogged, true)
                } else {
                    s
                };
                let side = super::connect::side_prop(d.opposite());
                if clump.is(block::RESIN_CLUMP) && !clump.on(side) {
                    w.set_all(q, clump.with_bool(side, true));
                    w.sound(None, q, sound::BLOCK_RESIN_PLACE, 1.0, 1.0);
                    w.notice(vs_data::ids::game_event::BLOCK_PLACE, q);
                    return;
                }
            }
        }
        if deep < 2 {
            for d in shuffled(w) {
                let q = p.rel(d);
                if !seen.contains(&q) && w.get(q).tag(BlockTag::PaleOakLogs) {
                    seen.push(q);
                    line.push_back((q, deep + 1));
                }
            }
        }
    }
}
