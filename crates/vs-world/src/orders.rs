//! What plugins made for Paper want mobs and blocks to do right now, and what they carry.

use crate::entity::living::Gear;
use crate::entity::{Body, Entity};
use crate::geo::V3;
use crate::item::Stack;
use crate::pos::{BlockPos, Dir};
use crate::world::World;
use vs_data::ids::entity;
use vs_net::nbt::{Compound, Nbt};

/// Whoever looks into a chest because a plugin wants it open.
const NOBODY: i32 = -7;

/// Has a block do something. Whether it could.
pub fn block(w: &mut World, p: BlockPos, what: &str) -> bool {
    use vs_data::ids::Kind::*;
    let s = w.get(p);
    match what {
        "tick" => crate::blocks::tick(w, s, p),
        "random tick" => crate::blocks::grow::random_tick(w, s, p),
        "bone meal" => return crate::blocks::grow::bone_meal(w, p),
        "dispense" if matches!(s.kind(), DispenserBlock | DropperBlock) => crate::blocks::tick(w, s, p),
        "craft" if s.kind() == CrafterBlock => crate::blocks::tick(w, s, p),
        "open" | "close" => crate::blocks::container::watch(w, p, NOBODY, what == "open"),
        "eject" => crate::blocks::container::eject_disc(w, p),
        "music" if s.kind() == JukeboxBlock => crate::blocks::container::content_changed(w, p),
        "ring" => crate::blocks::redstone::ring(w, s, p, Dir::North),
        _ => return false,
    }
    true
}

/// How many things some mobs can hold besides what they wear.
fn pockets(kind: u16) -> usize {
    match kind {
        entity::VILLAGER | entity::WANDERING_TRADER | entity::PIGLIN => 8,
        entity::PILLAGER => 5,
        entity::ALLAY => 1,
        _ => 0,
    }
}

/// Animals whose saddle and armour come first in their bag.
fn is_mount(kind: u16) -> bool {
    use entity::*;
    matches!(kind, HORSE | DONKEY | MULE | SKELETON_HORSE | ZOMBIE_HORSE | LLAMA | TRADER_LLAMA | CAMEL | CAMEL_HUSK | NAUTILUS | ZOMBIE_NAUTILUS)
}

/// What a cart, a boat, an animal or a villager carries.
pub fn bag(e: &Entity) -> Option<Vec<Stack>> {
    if let Body::Vehicle(v) = &e.body {
        return v.items.clone();
    }
    let own = crate::entity::mob::of(e)?.items.as_ref();
    if is_mount(e.kind) {
        let mut l = vec![e.gear(Gear::Saddle).clone(), e.gear(Gear::Body).clone()];
        l.extend(own.into_iter().flatten().cloned());
        return Some(l);
    }
    match pockets(e.kind) {
        0 => None,
        n => {
            let mut l = own.cloned().unwrap_or_default();
            l.resize(n.max(l.len()), Stack::EMPTY);
            Some(l)
        }
    }
}

/// A slot of the same, to be filled.
pub fn pocket(e: &mut Entity, n: usize) -> Option<&mut Stack> {
    let kind = e.kind;
    if matches!(e.body, Body::Vehicle(_)) {
        let Body::Vehicle(v) = &mut e.body else { return None };
        return v.items.as_mut()?.get_mut(n);
    }
    if is_mount(kind) {
        return match n {
            0 => e.gear_mut(Gear::Saddle),
            1 => e.gear_mut(Gear::Body),
            _ => crate::entity::mob::of_mut(e)?.items.as_mut()?.get_mut(n - 2),
        };
    }
    let most = pockets(kind);
    if n >= most {
        return None;
    }
    let l = crate::entity::mob::of_mut(e)?.items.get_or_insert_default();
    l.resize(most.max(l.len()), Stack::EMPTY);
    l.get_mut(n)
}

fn place(c: &Compound, k: &str) -> Option<V3> {
    let [x, y, z] = c.list(k) else { return None };
    Some([x.as_float()?, y.as_float()?, z.as_float()?])
}

/// Has a mob walk, look or stop having a will of its own, and says how that goes.
pub fn mob(e: &mut Entity, w: &mut World, c: &Compound) -> Compound {
    let mut out = Compound::new();
    let what = c.str("do").unwrap_or_default();
    // Those that players can be told as well.
    match what {
        "use" => crate::interact::start(e, c.int("off") == Some(1)),
        "stop using" => crate::interact::stop_using(e),
        "use up" => crate::interact::use_to_the_end(e, w),
        "use for" => {
            if let (Some(u), Some(n)) = (e.living.as_mut().and_then(|l| l.using.as_mut()), c.int("n")) {
                u.left = n as i32;
            }
        }
        "wake" => e.wake(w),
        "hit" => {
            let who = c.get("whom").and_then(crate::claims::read_uuid).and_then(|u| w.entities.by_uuid(u)).filter(|i| *i != e.id);
            who.into_iter().for_each(|i| crate::entity::shot::hit_now(e, w, i));
        }
        "watch" if e.is_spectator() => {
            let who = c.get("whom").and_then(crate::claims::read_uuid).and_then(|u| w.entities.by_uuid(u));
            e.look_through(w, who);
        }
        "broken" => e.event(w, c.int("n").unwrap_or(47) as u8),
        _ => {}
    }
    if crate::entity::mob::of(e).is_none() {
        return out;
    }
    let whom = c.get("whom").and_then(crate::claims::read_uuid);
    let n = c.int("n").unwrap_or(0) as i32;
    let now = w.env.game_time;
    let way = |out: &mut Compound, l: Vec<BlockPos>, next: usize| {
        out.set("path", Nbt::IntArray(l.iter().flat_map(|p| [p.x, p.y, p.z]).collect()));
        out.set("next", next as i32);
    };
    let speed = c.float("speed").unwrap_or(1.0);
    match what {
        "find" => {
            if let Some(at) = place(c, "at")
                && let Some((l, _)) = crate::entity::ai::way_to(e, w, at)
            {
                way(&mut out, l, 0);
            }
        }
        "walk" => out.set("done", place(c, "at").is_some_and(|at| crate::entity::ai::walk_to(e, w, at, speed))),
        "stop" => crate::entity::ai::stop(e),
        "path" => {
            if let Some((l, next)) = crate::entity::ai::way_of(e) {
                way(&mut out, l, next);
            }
        }
        "look" => {
            if let Some(at) = place(c, "at") {
                crate::entity::ai::look_there(e, at, c.float("turn").map(|n| n as f32), c.float("tilt").map(|n| n as f32));
            }
        }
        "will" => crate::entity::mob::of_mut(e).into_iter().for_each(|m| m.brain.off = c.int("off").unwrap_or(0) as u8),
        "jump" => crate::entity::ai::hop_now(e),
        "anger" | "more anger" if e.kind == entity::WARDEN => {
            let who = whom.unwrap_or_default();
            let player = w.entities.by_uuid(who).and_then(|i| w.entities.get(i)).is_some_and(|t| t.player().is_some());
            crate::entity::ai::warden::told(e, w, who, player, n, what == "more anger");
        }
        "noise" if e.kind == entity::WARDEN => {
            if let Some(p) = place(c, "at") {
                crate::entity::ai::warden::told_of_noise(e, w, crate::pos::block_at(p));
            }
        }
        "ram" if e.kind == entity::GOAT => {
            let who = whom.and_then(|u| w.entities.by_uuid(u));
            e.m().wild.get_or_insert_default().prey = who;
        }
        "dance" if e.kind == entity::PIGLIN => crate::entity::ai::nether::party(e, now + c.int("n").unwrap_or(0)),
        "phase" if e.kind == entity::ENDER_DRAGON => crate::entity::ai::dragon::change(e, w, n.clamp(0, 10)),
        "shake head" if e.kind == entity::VILLAGER => {
            e.m().clock = 40;
            e.sound(w, vs_data::ids::sound::ENTITY_VILLAGER_NO, 1.0, 1.0);
        }
        "restock" | "demand" | "fame" | "no fame" => {
            if let Some(t) = &mut e.m().trade {
                match (what, c.get("all")) {
                    ("no fame", _) => t.forget_all(),
                    ("fame", Some(Nbt::IntArray(l))) if l.len() == 5 => t.told_of(whom.unwrap_or_default(), [l[0], l[1], l[2], l[3], l[4]]),
                    ("fame", _) => {}
                    _ => t.refill(now, what == "restock"),
                }
            }
        }
        // Traders make up their minds when somebody looks for the first time.
        "offers" => {
            let (wandering, at) = (e.kind == vs_data::ids::entity::WANDERING_TRADER, e.block());
            if let Some(mut t) = e.m().trade.take() {
                t.prepare(w, wandering, at);
                e.m().trade = Some(t);
            }
        }
        _ => {}
    }
    out
}
