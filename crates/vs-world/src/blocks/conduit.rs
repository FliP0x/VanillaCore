//! Conduits: breath for players and harm for monsters under water.

use crate::block_entity::Data;
use crate::entity::Harm;
use crate::entity::living::Effect;
use crate::geo::{grow, shifted};
use crate::pos::{BlockPos, PosExt};
use crate::save::Save;
use crate::update::Source;
use crate::world::World;
use vs_data::ids::{BlockTag, damage, effect, entity, sound};
use vs_math::random::RandomSource;
use vs_net::nbt::Compound;

#[derive(Clone, Debug, Default)]
pub struct Conduit {
    active: bool,
    /// The monster it hurts until that is dead or gone.
    prey: Option<u128>,
    next_hum: i64,
}

crate::saved!(Conduit { prey });

impl Conduit {
    /// Clients draw the beam and open the eye by this.
    pub fn nbt(&self) -> Compound {
        let mut c = Compound::new();
        if let Some(u) = self.prey {
            c.set("Target", u.save());
        }
        c
    }
}

fn of(w: &mut World, p: BlockPos) -> Option<&mut Conduit> {
    match &mut w.block_entity(p)?.data {
        Data::Conduit(c) => Some(c),
        _ => None,
    }
}

/// Number of blocks in the frame, or 0 if there is not enough water or frame.
fn frame(w: &World, p: BlockPos) -> usize {
    let near = -1..=1;
    for x in near.clone() {
        for y in near.clone() {
            for z in near.clone() {
                if !w.get(p.add(x, y, z)).is_water() {
                    return 0;
                }
            }
        }
    }
    let mut n = 0;
    for x in -2i32..=2 {
        for y in -2i32..=2 {
            for z in -2i32..=2 {
                // Three rings around it, one for each axis.
                let far = [x, y, z].iter().any(|v| v.abs() == 2);
                if far && (x == 0 || y == 0 || z == 0) && w.get(p.add(x, y, z)).tag(BlockTag::ConduitEffectBlock) {
                    n += 1;
                }
            }
        }
    }
    if n >= 16 { n } else { 0 }
}

pub fn tick(w: &mut World, p: BlockPos) {
    let now = w.env.game_time;
    if now % 40 == 0 {
        let n = frame(w, p);
        let Some(c) = of(w, p) else { return };
        let was = std::mem::replace(&mut c.active, n > 0);
        if was != (n > 0) {
            w.sound(None, p, if n > 0 { sound::BLOCK_CONDUIT_ACTIVATE } else { sound::BLOCK_CONDUIT_DEACTIVATE }, 1.0, 1.0);
        }
        if n > 0 {
            help(w, p, n as i32 / 7 * 16);
            hunt(w, p, n >= 42);
        }
    }
    if !of(w, p).is_some_and(|c| c.active) {
        return;
    }
    if now % 80 == 0 {
        w.sound(None, p, sound::BLOCK_CONDUIT_AMBIENT, 1.0, 1.0);
    }
    if of(w, p).is_some_and(|c| now > c.next_hum) {
        let next = now + 60 + w.random(40) as i64;
        if let Some(c) = of(w, p) {
            c.next_hum = next;
        }
        w.sound(None, p, sound::BLOCK_CONDUIT_AMBIENT_SHORT, 1.0, 1.0);
    }
}

fn apart(a: BlockPos, b: BlockPos) -> i64 {
    [(a.x, b.x), (a.y, b.y), (a.z, b.z)].iter().map(|(a, b)| (*a as i64 - *b as i64).pow(2)).sum()
}

fn help(w: &mut World, p: BlockPos, range: i32) {
    let mut area = grow(shifted([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], p.corner()), range as f64);
    area[4] += (w.high() - w.low()) as f64;
    let close = |b: BlockPos| apart(p, b) < (range as i64).pow(2);
    for id in w.entities.find(&area, |e| e.player().is_some() && !e.is_spectator() && close(e.block())) {
        w.with_entity(id, |w, e| {
            if e.in_water() || e.in_rain(w) {
                crate::rare::because("conduit", || e.add_effect_with(w, Effect { kind: effect::CONDUIT_POWER, time: 260, level: 0, ambient: true, visible: true }));
            }
        });
    }
}

/// Monsters by family, but not by Mojang's `Enemy`.
const TAME_KIND: [u16; 3] = [entity::CAMEL_HUSK, entity::ZOMBIE_HORSE, entity::ZOMBIE_NAUTILUS];

fn hunt(w: &mut World, p: BlockPos, strong: bool) {
    let old = of(w, p).and_then(|c| c.prey);
    let mut id = None;
    if strong && let Some(u) = old {
        id = w.entities.by_uuid(u).filter(|i| w.entities.get(*i).is_some_and(|e| !e.is_dead() && apart(p, e.block()) < 64));
    } else if strong {
        let area = grow(shifted([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], p.corner()), 8.0);
        let all = w.entities.find(&area, |e| e.info().category == "monster" && !TAME_KIND.contains(&e.kind) && (e.in_water() || e.in_rain(w)));
        if !all.is_empty() {
            id = Some(all[w.rng.next_int_bounded(all.len() as i32) as usize]);
        }
    }
    let new = id.and_then(|i| w.entities.get(i)).map(|e| (e.uuid, e.pos));
    if let (Some(i), Some((_, at))) = (id, new) {
        w.sound_at(None, at, sound::BLOCK_CONDUIT_ATTACK_TARGET, Source::Blocks, 1.0, 1.0);
        w.with_entity(i, |w, e| e.hurt(w, Harm::plain(damage::MAGIC), 4.0));
    }
    let new = new.map(|n| n.0);
    if new != old {
        if let Some(c) = of(w, p) {
            c.prey = new;
        }
        w.show_block_entity(p);
        w.block_entity_changed(p);
    }
}
