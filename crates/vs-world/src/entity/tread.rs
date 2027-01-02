//! What happens when somebody steps onto another block: frost walker, soul speed, and cubes full of ice.

use super::ai::sulfur;
use super::living::{ENCHANTS, Gear};
use super::Entity;
use crate::geo::flat2;
use crate::pos::{BlockPos, PosExt};
use crate::world::World;
use vs_data::default_state;
use vs_data::ids::{BlockTag, block, entity, game_event, particle, sound};
use vs_math::random::{LegacyRandom, RandomSource};

impl Entity {
    /// `setSynchronizedRandomSeed`: numbers that clients roll in the same way.
    pub fn shared_random(&self, w: &World) -> LegacyRandom {
        LegacyRandom::new(self.uuid as u64 as i64 ^ w.env.game_time)
    }

    fn floats_about(&self) -> bool {
        self.flags.gliding || self.player().is_some_and(|p| p.flying)
    }

    fn on_souls(&self, w: &World) -> bool {
        w.get(self.ground_block(w, 0.500001)).tag(BlockTag::SoulSpeedBlocks)
    }

    /// `onChangedBlock`: another block underfoot, a landing, or other boots.
    pub fn trod(&mut self, w: &mut World) {
        crate::charms::moved(self, w);
        let e = &*ENCHANTS;
        let boots = self.gear(Gear::Feet);
        let (soul, frost) = if boots.enchantments().is_empty() { (0, 0) } else { (boots.enchantment(Some(e.soul_speed)), boots.enchantment(Some(e.frost_walker))) };
        if soul > 0 {
            self.hurries(w);
        }
        if !self.on_ground || self.vehicle.is_some() {
            return;
        }
        if frost > 0 {
            self.freeze_around(w, (2 + frost).min(16));
        }
        if sulfur::stuff(self).is_some_and(|s| s.cold) {
            self.freeze_around(w, 3);
        }
    }

    fn hurries(&mut self, w: &mut World) {
        let here = self.on_souls(w);
        let ground = self.on_ground;
        let free = self.vehicle.is_none() && !self.floats_about();
        if let Some(l) = &mut self.living {
            // Once it runs, a jump does not end it.
            let on = free && (here || l.hurries && !ground);
            l.stale |= on != l.hurries;
            l.hurries = on;
        }
        if here && ground && self.rng.next_float() < 0.04 {
            self.wear_down(w, Gear::Feet, 1);
        }
    }

    /// `ReplaceDisk`: still water around the feet turns to ice.
    fn freeze_around(&mut self, w: &mut World, r: i32) {
        if self.player().is_none() && self.kind != entity::ARMOR_STAND && !w.env.rules.mob_griefing {
            return;
        }
        let mid = self.block().add(0, -1, 0);
        for z in -r..=r {
            for x in -r..=r {
                let p: BlockPos = mid.add(x, 0, z);
                let d = [p.x as f64 + 0.5 - self.pos[0], 0.0, p.z as f64 + 0.5 - self.pos[2]];
                if flat2(d) >= (r * r) as f64 || !w.get(p).is_source() || w.get(p).block() != block::WATER || !w.get(p.add(0, 1, 0)).is_air() {
                    continue;
                }
                let c = p.corner();
                if w.entities.any(&[c[0], c[1], c[2], c[0] + 1.0, c[1] + 1.0, c[2] + 1.0], Entity::blocks_building) {
                    continue;
                }
                if w.set_all(p, default_state(block::FROSTED_ICE)) {
                    w.notice_at(game_event::BLOCK_PLACE, p.center(), self, None);
                }
            }
        }
    }

    /// Souls that rise behind fast boots.
    pub fn leave_souls(&mut self, w: &mut World) {
        if self.ticks % 5 != 0 || !self.on_ground || self.floats_about() {
            return;
        }
        let boots = self.gear(Gear::Feet);
        if boots.enchantments().is_empty() || boots.enchantment(Some(ENCHANTS.soul_speed)) == 0 {
            return;
        }
        let v = self.player().map_or(self.vel, |p| p.known_move);
        if flat2(v).sqrt() * 20.0 < 9.999999747378752e-6 || !self.on_souls(w) {
            return;
        }
        let mut beside = || (self.rng.next_double() - 0.5) * self.width as f64;
        let at = [self.pos[0] + beside(), self.pos[1] + 0.1f32 as f64, self.pos[2] + beside()];
        w.particles(particle::SOUL, at, 0, [v[0] * -0.2f32 as f64, 0.1f32 as f64, v[2] * -0.2f32 as f64], 1.0);
        if self.rng.next_float() < 0.35 && !self.flags.silent {
            let pitch = 0.6 + self.rng.next_float() * 0.4;
            w.sound_at(None, self.pos, sound::PARTICLE_SOUL_ESCAPE, self.sound_source(), 0.6, pitch);
        }
    }
}
