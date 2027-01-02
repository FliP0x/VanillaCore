//! Footsteps, swimming strokes and wing beats: what others hear, and what sculk notices.

use super::{Body, Entity};
use crate::geo::{V3, flat2, len};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use std::sync::LazyLock;
use vs_data::ids::{BlockTag as T, block, entity, game_event as ev, sound};
use vs_data::{State, data, sound_id};
use vs_math::random::RandomSource;

/// Own footsteps by kind of entity. Others sound like the block they walk on.
static STEPS: LazyLock<Vec<Option<(u16, f32)>>> = LazyLock::new(|| {
    let find = |i: usize| {
        let name = data().entries("entity_type")[i].as_str();
        let name = match name.trim_start_matches("minecraft:") {
            "horse" | "donkey" | "mule" | "zombie_horse" | "skeleton_horse" => return None,
            "cave_spider" => "spider",
            "mooshroom" => "cow",
            "trader_llama" => "llama",
            "zombified_piglin" => "zombie",
            n => n,
        };
        let loud = match name {
            "iron_golem" | "copper_golem" | "camel" | "strider" => 1.0,
            "camel_husk" => 0.4,
            "warden" => 10.0,
            _ => 0.15,
        };
        sound_id(&format!("entity.{name}.step")).map(|s| (s, loud))
    };
    (0..data().entries("entity_type").len()).map(find).collect()
});

/// Steps on wood, by which horses tell what they walk on.
static WOODEN: LazyLock<Vec<u16>> =
    LazyLock::new(|| ["wood", "nether_wood", "stem", "cherry_wood", "bamboo_wood"].iter().filter_map(|n| sound_id(&format!("block.{n}.step"))).collect());

/// Whether an entity makes any noise when it moves, and whether that can be heard by others.
fn emits(e: &Entity) -> (bool, bool) {
    use entity::*;
    match e.kind {
        BAT | SQUID | GLOW_SQUID | BREEZE | ENDERMITE | GUARDIAN | ELDER_GUARDIAN | SILVERFISH => (true, false),
        SHULKER => (false, false),
        PLAYER => {
            let still = e.is_spectator() || e.player().is_some_and(|p| p.flying) || e.on_ground && e.flags.sneaking;
            (!still, !still)
        }
        _ if e.living.is_some() => (true, true),
        // Boats and carts.
        _ => (e.is_vehicle_kind(), false),
    }
}

impl Entity {
    /// `applyMovementEmissionAndPlaySound`. `at` and `s` are the block felt below the feet.
    pub(super) fn walk_noise(&mut self, w: &mut World, done: V3, at: BlockPos, s: State) {
        if self.vehicle.is_some() {
            return;
        }
        let (any, loud) = emits(self);
        if !any {
            return;
        }
        let all = (len(done) * 0.6f32 as f64) as f32;
        let flat = (flat2(done).sqrt() * 0.6f32 as f64) as f32;
        let under = self.ground_block(w, 1.0e-5);
        let ground = if under == at { s } else { w.get(under) };
        let climbs = |s: State| s.tag(T::Climbable) || s.is(block::POWDER_SNOW);
        self.walked += if climbs(ground) { all } else { flat };
        self.flown += all;
        if ground.is_air() {
            return self.flap(w);
        }
        if self.walked <= self.next_step {
            return;
        }
        let rails = self.on_ground || matches!(&self.body, Body::Vehicle(_)) && s.tag(T::Rails);
        let walks = |s: State| !s.is_air() && (rails || climbs(s) || self.flags.sneaking && done[1] == 0.0) && !self.flags.swimming;
        let (a, b) = (walks(s), under != at && walks(ground));
        if a || b {
            self.next_step = self.stride();
            if a && loud {
                self.step_sound(w, at, s);
            }
            if a && under == at {
                w.notice_at(ev::STEP, self.pos, self, Some(s));
            }
            if b {
                w.notice_at(ev::STEP, self.pos, self, Some(ground));
            }
        } else if self.in_water() {
            self.next_step = self.stride();
            if loud {
                self.swim_sound(w);
            }
            w.notice_at(ev::SWIM, self.pos, self, None);
        }
    }

    fn stride(&self) -> f32 {
        match self.kind {
            entity::TURTLE => self.walked + 0.15,
            entity::STRIDER => self.walked + 0.6,
            entity::WARDEN => self.walked + 0.55,
            _ => (self.walked as i32 + 1) as f32,
        }
    }

    fn flap(&mut self, w: &mut World) {
        use entity::*;
        let beats = match self.kind {
            BAT => self.ticks % 10 == 0 && !self.has_bit(super::mob::bit::RESTING),
            ALLAY => !self.on_ground,
            BEE => !self.on_ground && self.ticks % 15 == 0,
            VEX => self.ticks % 4 == 0,
            PHANTOM => (self.id * 3 + self.ticks) % 25 == 0,
            CHICKEN | PARROT => self.flown > self.next_flap,
            _ => false,
        };
        if !beats {
            return;
        }
        if matches!(self.kind, CHICKEN | PARROT) {
            // Wings beat fully once in the air.
            self.next_flap = self.flown + 0.5;
            if self.kind == PARROT {
                self.sound(w, sound::ENTITY_PARROT_FLY, 0.15, 1.0);
            }
        }
        w.notice_at(ev::FLAP, self.pos, self, None);
    }

    fn step_sound(&mut self, w: &mut World, at: BlockPos, s: State) {
        use entity::*;
        if self.flags.silent {
            return;
        }
        if s.tag(T::CrystalSoundBlocks) && self.ticks >= self.chimed + 20 {
            self.chimed = self.ticks;
            let pitch = 0.5 + 0.07 * self.rng.next_float() * 1.2;
            self.heard(w, sound::BLOCK_AMETHYST_BLOCK_CHIME, 0.1 + 0.07 * 1.2, pitch);
        }
        match self.kind {
            ALLAY | BEE | COD | SALMON | PUFFERFISH | TROPICAL_FISH | HAPPY_GHAST | NAUTILUS | ZOMBIE_NAUTILUS => {}
            TURTLE => {
                let s = if self.is_baby() { sound::ENTITY_TURTLE_SHAMBLE_BABY } else { sound::ENTITY_TURTLE_SHAMBLE };
                self.heard(w, s, 0.15, 1.0);
            }
            STRIDER => {
                let s = if self.in_lava() { sound::ENTITY_STRIDER_STEP_LAVA } else { sound::ENTITY_STRIDER_STEP };
                self.heard(w, s, 1.0, 1.0);
            }
            PLAYER if self.in_water() => {
                self.swim_sound(w);
                let i = s.block_info();
                self.heard(w, i.step_sound as u16, i.volume * 0.05, i.pitch * 0.8);
            }
            HORSE | DONKEY | MULE | ZOMBIE_HORSE | SKELETON_HORSE => self.hoof(w, at, s),
            CAMEL if s.tag(T::CamelSandStepSoundBlocks) => self.heard(w, sound::ENTITY_CAMEL_STEP_SAND, 1.0, 1.0),
            CAMEL_HUSK if s.tag(T::CamelSandStepSoundBlocks) => self.heard(w, sound::ENTITY_CAMEL_HUSK_STEP_SAND, 0.4, 1.0),
            _ => {
                if let Some(n) = self.own_sound("step") {
                    return self.heard(w, n, 0.15, 1.0);
                }
                if let Some((n, loud)) = STEPS[self.kind as usize] {
                    return self.heard(w, n, loud, 1.0);
                }
                let above = w.get(at.rel(Dir::Up));
                let mut i = s.block_info();
                if above.tag(T::InsideStepSoundBlocks) || above.tag(T::CombinationStepSoundBlocks) {
                    if above.tag(T::CombinationStepSoundBlocks) {
                        self.heard(w, i.step_sound as u16, i.volume * 0.05, i.pitch * 0.8);
                    }
                    i = above.block_info();
                }
                self.heard(w, i.step_sound as u16, i.volume * 0.15, i.pitch);
            }
        }
    }

    /// Hooves walk, or gallop after a few steps under a rider.
    fn hoof(&mut self, w: &mut World, at: BlockPos, s: State) {
        if s.is_liquid_block() {
            return;
        }
        let above = w.get(at.rel(Dir::Up));
        let i = if above.is(block::SNOW) { above } else { s }.block_info();
        let (loud, pitch) = (i.volume * 0.15, i.pitch);
        if !self.riders.is_empty() && !matches!(self.kind, entity::DONKEY | entity::MULE) {
            let n = self.stride_on();
            if n > 5 && n % 3 == 0 {
                self.heard(w, sound::ENTITY_HORSE_GALLOP, loud, pitch);
                if self.kind == entity::HORSE && self.rng.next_int_bounded(10) == 0 {
                    let s = if self.is_baby() { sound::ENTITY_BABY_HORSE_BREATHE } else { sound::ENTITY_HORSE_BREATHE };
                    self.heard(w, s, i.volume * 0.6, pitch);
                }
            } else if n <= 5 {
                self.heard(w, sound::ENTITY_HORSE_STEP_WOOD, loud, pitch);
            }
        } else if WOODEN.contains(&(i.step_sound as u16)) {
            self.heard(w, sound::ENTITY_HORSE_STEP_WOOD, loud, pitch);
        } else {
            self.heard(w, if self.is_baby() { sound::ENTITY_BABY_HORSE_STEP } else { sound::ENTITY_HORSE_STEP }, loud, pitch);
        }
    }

    fn stride_on(&mut self) -> i32 {
        let m = self.m();
        m.gallop += 1;
        m.gallop
    }

    fn swim_sound(&mut self, w: &mut World) {
        use entity::*;
        let v = self.vel;
        let part = 0.2f32 as f64;
        let mut loud = ((v[0] * v[0] * part + v[1] * v[1] + v[2] * v[2] * part).sqrt() as f32 * 0.35).min(1.0);
        let walks = self.on_ground;
        if self.kind == SKELETON_HORSE {
            loud = if walks { 0.3 } else { (loud * 25.0).min(0.1) };
        }
        let s = match self.kind {
            // They walk on the bottom.
            SKELETON_HORSE if walks => {
                let n = if self.riders.is_empty() { 0 } else { self.stride_on() };
                match n {
                    ..=5 => sound::ENTITY_SKELETON_HORSE_STEP_WATER,
                    _ if n % 3 == 0 => sound::ENTITY_SKELETON_HORSE_GALLOP_WATER,
                    _ => sound::ENTITY_SKELETON_HORSE_SWIM,
                }
            }
            SKELETON_HORSE => sound::ENTITY_SKELETON_HORSE_SWIM,
            PLAYER => sound::ENTITY_PLAYER_SWIM,
            AXOLOTL => sound::ENTITY_AXOLOTL_SWIM,
            DOLPHIN => sound::ENTITY_DOLPHIN_SWIM,
            COD | SALMON | PUFFERFISH | TROPICAL_FISH | TADPOLE => sound::ENTITY_FISH_SWIM,
            TURTLE => sound::ENTITY_TURTLE_SWIM,
            NAUTILUS if self.is_baby() => sound::ENTITY_BABY_NAUTILUS_SWIM,
            NAUTILUS => sound::ENTITY_NAUTILUS_SWIM,
            ZOMBIE_NAUTILUS => sound::ENTITY_ZOMBIE_NAUTILUS_SWIM,
            DROWNED => sound::ENTITY_DROWNED_SWIM,
            _ if self.info().category == "monster" => sound::ENTITY_HOSTILE_SWIM,
            _ => sound::ENTITY_GENERIC_SWIM,
        };
        let pitch = 1.0 + self.spread() * 0.4;
        self.heard(w, s, loud, pitch);
    }

    /// Players hear their own steps without help from the server.
    fn heard(&mut self, w: &mut World, s: u16, loud: f32, pitch: f32) {
        if !self.flags.silent && loud > 0.0 {
            let but = self.player().is_some().then_some(self.id);
            w.sound_at(but, self.pos, s, self.sound_source(), loud, pitch);
        }
    }
}
