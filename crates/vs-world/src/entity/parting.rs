//! Effects that act when their bearer is hurt or killed: oozing, weaving, wind charged and infested.

use super::tnt::Blast;
use super::{Entity, mob};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::ids::{block, effect, entity, sound};
use vs_data::{Support, default_state};
use vs_math::mth;
use vs_math::random::RandomSource;

impl Entity {
    /// `onMobHurt`: silverfish crawl out of the infested.
    pub(super) fn swarm(&mut self, w: &mut World) {
        if self.effect(effect::INFESTED).is_none() || self.rng.next_float() > 0.1 {
            return;
        }
        for _ in 0..self.rng.next_int_between_inclusive(1, 2) {
            const QUARTER: f32 = std::f32::consts::FRAC_PI_2;
            let a = (-QUARTER + self.rng.next_float() * (QUARTER + QUARTER)) as f64;
            let l = self.look().map(|c| c as f32 * 0.3);
            let (sin, cos) = (mth::sin(a), mth::cos(a));
            let at = [self.pos[0], self.pos[1] + self.height as f64 / 2.0, self.pos[2]];
            let yaw = w.rng.next_float() * 360.0;
            let mut s = mob::make(w, entity::SILVERFISH, at, yaw);
            s.vel = [(cos * l[0] + sin * l[2]) as f64, (l[1] * 1.5) as f64, (-sin * l[0] + cos * l[2]) as f64];
            s.sound(w, sound::ENTITY_SILVERFISH_HURT, 1.0, 1.0);
            s.why = "potion_effect";
            w.add_entity(s);
        }
    }

    /// `triggerOnDeathMobEffects`, when a body goes away for good.
    pub fn part(&mut self, w: &mut World) {
        let Some(l) = &mut self.living else { return };
        for x in std::mem::take(&mut l.effects) {
            match x.kind {
                effect::OOZING => self.ooze(w),
                effect::WEAVING if self.player().is_some() || w.env.rules.mob_griefing => self.weave(w),
                effect::WIND_CHARGED => {
                    let at = [self.pos[0], self.pos[1] + (self.height / 2.0) as f64, self.pos[2]];
                    let power = 3.0 + self.rng.next_float() * 2.0;
                    w.explode(&Blast { at, power, source: Some(self.id), cause: Some(entity::BREEZE_WIND_CHARGE), wind: Some(1.0), ..Blast::default() });
                }
                _ => {}
            }
        }
    }

    fn ooze(&mut self, w: &mut World) {
        let most = w.env.rules.max_cramming;
        let near = w.entities.find(&crate::geo::grow(self.aabb(), 2.0), |o| o.kind == entity::SLIME).len() as i32;
        let n = if most < 1 { 2 } else { 2.min((most - near).max(0)) };
        for _ in 0..n {
            let yaw = w.rng.next_float() * 360.0;
            let mut s = mob::make(w, entity::SLIME, [self.pos[0], self.pos[1] + 0.5, self.pos[2]], yaw);
            mob::set_size(&mut s, 2);
            s.why = "potion_effect";
            w.add_entity(s);
        }
    }

    fn weave(&mut self, w: &mut World) {
        let n = self.rng.next_int_between_inclusive(2, 3) as usize;
        let mut spots: Vec<BlockPos> = Vec::new();
        for _ in 0..15 {
            let here = self.block();
            let mut one = || self.rng.next_int_bounded(3) - 1;
            let p = here.add(one(), one(), one());
            if !spots.contains(&p) && w.get(p).replaceable() && w.get(p.rel(Dir::Down)).sturdy(Dir::Up as u8, Support::Full) {
                spots.push(p);
                if spots.len() >= n {
                    break;
                }
            }
        }
        for p in spots {
            w.set_all(p, default_state(block::COBWEB));
            w.level_event(None, 3018, p, 0);
        }
    }
}
