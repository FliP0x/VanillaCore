//! Fire.

use super::connect::side_prop;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::update::flag;
use crate::world::World;
use vs_data::ids::{BlockTag as T, Kind, Prop, block};
use vs_data::{State, Support, default_state};
use vs_math::random::RandomSource;

fn dry(s: State) -> bool {
    !s.on(Prop::Waterlogged)
}

fn ignite_odds(s: State) -> i32 {
    if dry(s) { s.block_info().ignite } else { 0 }
}

fn can_burn(s: State) -> bool {
    ignite_odds(s) > 0
}

pub fn has_fuel_around(w: &World, p: BlockPos) -> bool {
    Dir::ALL.iter().any(|d| can_burn(w.get(p.rel(*d))))
}

/// The kind of fire that burns at a position, and where its flames point.
pub fn fire_for(w: &World, p: BlockPos) -> State {
    let below = w.get(p.rel(Dir::Down));
    if below.tag(T::SoulFireBaseBlocks) {
        return default_state(block::SOUL_FIRE);
    }
    let fire = default_state(block::FIRE);
    if can_burn(below) || w.firm(below, p.rel(Dir::Down), Dir::Up, Support::Full) {
        return fire;
    }
    let sides = [Dir::Up, Dir::North, Dir::South, Dir::West, Dir::East];
    sides.into_iter().fold(fire, |s, d| s.with_bool(side_prop(d), can_burn(w.get(p.rel(d)))))
}

pub fn aged(w: &World, p: BlockPos, age: u8) -> State {
    let s = fire_for(w, p);
    if s.is(block::FIRE) { s.with(Prop::Age, age) } else { s }
}

pub fn schedule(w: &mut World, p: BlockPos) {
    let delay = 30 + w.random(10);
    w.schedule(p, block::FIRE, delay);
}

pub fn placed(w: &mut World, s: State, p: BlockPos, old: State) {
    if !old.is(s.block()) && !super::portal::light(w, p) && !w.can_survive(s, p) {
        w.remove(p, false);
    }
    if s.is(block::FIRE) {
        schedule(w, p);
    }
}

fn near_rain(w: &World, p: BlockPos) -> bool {
    [p, p.rel(Dir::West), p.rel(Dir::East), p.rel(Dir::North), p.rel(Dir::South)].iter().any(|p| w.rains_at(*p))
}

pub fn tick(w: &mut World, s: State, p: BlockPos) {
    if w.env.history {
        w.hand = Some(crate::journal::Hand { who: "fire".into(), how: crate::journal::How::Fire });
    }
    spread(w, s, p);
    w.hand = None;
}

fn spread(w: &mut World, mut s: State, p: BlockPos) {
    schedule(w, p);
    if !w.fire_may_spread(p) {
        return;
    }
    if !w.can_survive(s, p) {
        w.remove(p, false);
    }
    let below = w.get(p.rel(Dir::Down));
    let forever = below.tag([T::InfiniburnOverworld, T::InfiniburnNether, T::InfiniburnEnd][w.env.dimension.kind().i()]);
    let age = s.val(Prop::Age) as i32;
    if !forever && w.env.raining && near_rain(w, p) && w.rng.next_float() < 0.2 + age as f32 * 0.03 {
        w.remove(p, false);
        return;
    }
    let new_age = (age + w.random(3) / 2).min(15);
    if new_age != age {
        s = s.with(Prop::Age, new_age as u8);
        w.set(p, s, flag::KEEP_CONTENTS | 4);
    }
    if !forever {
        if !has_fuel_around(w, p) {
            if !w.firm_at(p.rel(Dir::Down), Dir::Up, Support::Full) || age > 3 {
                w.remove(p, false);
            }
            return;
        }
        if age == 15 && w.random(4) == 0 && !can_burn(w.get(p.rel(Dir::Down))) {
            w.remove(p, false);
            return;
        }
    }
    let damp = w.fire_burns_out_faster(p);
    let extra = if damp { -50 } else { 0 };
    for (d, chance) in [(Dir::East, 300), (Dir::West, 300), (Dir::Down, 250), (Dir::Up, 250), (Dir::North, 300), (Dir::South, 300)] {
        burn(w, p.rel(d), chance + extra, age);
    }
    for x in -1..=1 {
        for z in -1..=1 {
            for y in -1..=4 {
                if (x, y, z) == (0, 0, 0) {
                    continue;
                }
                let at = p.add(x, y, z);
                if !w.get(at).is_air() || w.fire_proof(at) {
                    continue;
                }
                let ignite = Dir::ALL.iter().map(|d| ignite_odds(w.get(at.rel(*d)))).max().unwrap_or(0);
                if ignite <= 0 {
                    continue;
                }
                let rate = if y > 1 { y * 100 } else { 100 };
                let mut odds = (ignite + 40 + w.env.difficulty * 7) / (age + 30);
                if damp {
                    odds /= 2;
                }
                if odds > 0 && w.random(rate) <= odds && !(w.env.raining && near_rain(w, at)) {
                    let age = (age + w.random(5) / 4).min(15);
                    if !crate::plugins::allow_here(w, vs_plugin::kit::On::Burn, at) {
                        continue;
                    }
                    let fire = aged(w, at, age as u8);
                    w.set_all(at, fire);
                }
            }
        }
    }
}

fn burn(w: &mut World, p: BlockPos, chance: i32, age: i32) {
    if w.fire_proof(p) {
        return;
    }
    let s = w.get(p);
    let odds = if dry(s) { s.block_info().burn } else { 0 };
    if w.random(chance) >= odds || !crate::plugins::allow_here(w, vs_plugin::kit::On::Burn, p) {
        return;
    }
    if w.random(age + 10) < 5 && !w.rains_at(p) {
        let age = (age + w.random(5) / 4).min(15);
        let fire = aged(w, p, age as u8);
        w.set_all(p, fire);
    } else {
        w.remove(p, false);
    }
    if s.kind() == Kind::TntBlock {
        w.prime(p, None);
    }
}
