//! What mobs say, as far as it depends on more than their kind.

use super::ai::wild::{is_curled, seeks};
use super::living::{Gear, Voice};
use super::mob::{self, bit};
use super::Entity;
use crate::world::World;
use std::sync::LazyLock;
use vs_data::ids::{entity::*, sound::*};
use vs_data::data;
use vs_math::random::RandomSource;

/// Kinds whose members sound different from each other, and the list their voices are in.
const LISTS: [(u16, &str); 5] = [(WOLF, "wolf_sound_variant"), (CAT, "cat_sound_variant"), (PIG, "pig_sound_variant"), (COW, "cow_sound_variant"), (CHICKEN, "chicken_sound_variant")];

fn list(kind: u16) -> Option<&'static str> {
    LISTS.iter().find(|l| l.0 == kind).map(|l| l.1)
}

/// The number of the voice every such mob has unless it got another one.
static CLASSIC: LazyLock<[u16; 5]> = LazyLock::new(|| LISTS.map(|l| data().entry(l.1, "classic").unwrap_or(0)));

/// The number that clients know the voice of this mob by. `tone` counts from one, zero is the classic voice.
pub fn number(kind: u16, tone: u8) -> i32 {
    let classic = LISTS.iter().position(|l| l.0 == kind).map_or(0, |i| CLASSIC[i]);
    if tone == 0 { classic as i32 } else { tone as i32 - 1 }
}

/// The name of its voice.
pub fn name(e: &Entity) -> Option<&'static str> {
    let tone = super::mob::of(e)?.tone;
    data().entries(list(e.kind)?).get(number(e.kind, tone) as usize).map(|n| n.as_str())
}

pub fn told(e: &mut Entity, n: &str) {
    if let Some(i) = list(e.kind).and_then(|l| data().entry(l, n.trim_start_matches("minecraft:"))) {
        e.m().tone = i as u8 + 1;
    }
}

/// Gives a new mob one of the voices of its kind.
pub fn choose(e: &mut Entity, r: &mut impl RandomSource) {
    if let Some(l) = list(e.kind) {
        e.m().tone = r.next_int_bounded(data().entries(l).len().max(1) as i32) as u8 + 1;
    }
}

impl Entity {
    /// A sound from the voice of this very animal, such as `growl`.
    pub fn own_sound(&self, what: &str) -> Option<u16> {
        let m = mob::of(self)?;
        data().voice(list(self.kind)?, number(self.kind, m.tone) as usize, self.is_baby(), what)
    }

    /// What it says, or none if it stays silent. Kinds with one sound for each occasion are `Err`.
    pub(super) fn words(&mut self, w: &World, v: Voice) -> Result<Option<u16>, ()> {
        let (wet, deep, young) = (self.in_water(), self.water.eyes, self.is_baby());
        let pick = |yes: bool, a: u16, b: u16| if yes { a } else { b };
        let three = |a: u16, h: u16, d: u16| match v {
            Voice::Ambient => a,
            Voice::Death => d,
            _ => h,
        };
        if !matches!(self.body, super::Body::Mob(_)) {
            return Err(());
        }
        // Only wolves and cats have moods that come by chance.
        let whim = match self.kind {
            WOLF if matches!(v, Voice::Ambient) => self.rng.next_int_bounded(3) == 0,
            CAT if matches!(v, Voice::Ambient) => self.rng.next_int_bounded(4) == 0,
            _ => false,
        };
        let Some(m) = mob::of(self) else { return Err(()) };
        let (tame, calm) = (m.is(bit::TAME), m.anger <= w.env.game_time);
        if matches!(v, Voice::Cheer) {
            return Err(());
        }
        let idle = matches!(v, Voice::Ambient);
        Ok(Some(match self.kind {
            WOLF | CAT | PIG | COW | CHICKEN => {
                let what = match (v, self.kind) {
                    (Voice::Death, _) => "death",
                    (Voice::Ambient, WOLF) if !calm => "growl",
                    (Voice::Ambient, WOLF) if whim => {
                        if tame && self.living.as_ref().is_some_and(|l| l.health < 20.0) { "whine" } else { "pant" }
                    }
                    (Voice::Ambient, CAT) if !tame => "stray_ambient",
                    (Voice::Ambient, CAT) if m.love > 0 => "purr",
                    (Voice::Ambient, CAT) if whim => "purreow",
                    (Voice::Ambient, _) => "ambient",
                    _ => "hurt",
                };
                return Ok(self.own_sound(what));
            }
            HORSE if young => three(ENTITY_BABY_HORSE_AMBIENT, ENTITY_BABY_HORSE_HURT, ENTITY_BABY_HORSE_DEATH),
            TURTLE if idle && (wet || !self.on_ground || young) => return Ok(None),
            TURTLE if young => three(ENTITY_TURTLE_AMBIENT_LAND, ENTITY_TURTLE_HURT_BABY, ENTITY_TURTLE_DEATH_BABY),
            POLAR_BEAR if idle && young => ENTITY_POLAR_BEAR_AMBIENT_BABY,
            HAPPY_GHAST if young => three(ENTITY_GHASTLING_AMBIENT, ENTITY_GHASTLING_HURT, ENTITY_GHASTLING_DEATH),
            NAUTILUS if young && deep => three(ENTITY_BABY_NAUTILUS_AMBIENT, ENTITY_BABY_NAUTILUS_HURT, ENTITY_BABY_NAUTILUS_DEATH),
            NAUTILUS if young => three(ENTITY_BABY_NAUTILUS_AMBIENT_LAND, ENTITY_BABY_NAUTILUS_HURT_LAND, ENTITY_BABY_NAUTILUS_DEATH_LAND),
            NAUTILUS if deep => three(ENTITY_NAUTILUS_AMBIENT, ENTITY_NAUTILUS_HURT, ENTITY_NAUTILUS_DEATH),
            ZOMBIE_NAUTILUS if deep => three(ENTITY_ZOMBIE_NAUTILUS_AMBIENT, ENTITY_ZOMBIE_NAUTILUS_HURT, ENTITY_ZOMBIE_NAUTILUS_DEATH),
            GOAT if m.look == 1 => three(ENTITY_GOAT_SCREAMING_AMBIENT, ENTITY_GOAT_SCREAMING_HURT, ENTITY_GOAT_SCREAMING_DEATH),
            GUARDIAN if wet => three(ENTITY_GUARDIAN_AMBIENT, ENTITY_GUARDIAN_HURT, ENTITY_GUARDIAN_DEATH),
            ELDER_GUARDIAN if wet => three(ENTITY_ELDER_GUARDIAN_AMBIENT, ENTITY_ELDER_GUARDIAN_HURT, ENTITY_ELDER_GUARDIAN_DEATH),
            DROWNED if wet => three(ENTITY_DROWNED_AMBIENT_WATER, ENTITY_DROWNED_HURT_WATER, ENTITY_DROWNED_DEATH_WATER),
            ALLAY if idle => pick(!self.gear(Gear::Hand).is_empty(), ENTITY_ALLAY_AMBIENT_WITH_ITEM, ENTITY_ALLAY_AMBIENT_WITHOUT_ITEM),
            ARMADILLO if is_curled(self) && idle => return Ok(None),
            ARMADILLO if is_curled(self) && !matches!(v, Voice::Death) => ENTITY_ARMADILLO_HURT_REDUCED,
            SNIFFER if idle && seeks(self) => return Ok(None),
            AXOLOTL if idle => pick(wet, ENTITY_AXOLOTL_IDLE_WATER, ENTITY_AXOLOTL_IDLE_AIR),
            DOLPHIN if idle => pick(wet, ENTITY_DOLPHIN_AMBIENT_WATER, ENTITY_DOLPHIN_AMBIENT),
            BREEZE if idle => pick(self.on_ground, ENTITY_BREEZE_IDLE_GROUND, ENTITY_BREEZE_IDLE_AIR),
            CREAKING if idle && m.more.as_ref().is_some_and(|m| m.active) => return Ok(None),
            CREAKING if idle => ENTITY_CREAKING_AMBIENT,
            CREAKING if m.home.is_some() && !matches!(v, Voice::Death) => ENTITY_CREAKING_SWAY,
            ZOMBIFIED_PIGLIN if idle && !calm => ENTITY_ZOMBIFIED_PIGLIN_ANGRY,
            VILLAGER if idle && self.living.as_ref().is_some_and(|l| l.sleeping.is_some()) => return Ok(None),
            VILLAGER | WANDERING_TRADER if idle && m.trade.as_ref().is_some_and(|t| t.customer.is_some()) => pick(self.kind == VILLAGER, ENTITY_VILLAGER_TRADE, ENTITY_WANDERING_TRADER_TRADE),
            _ => return Err(()),
        }))
    }

    /// How high it speaks.
    pub(super) fn pitch_of_voice(&mut self) -> f32 {
        let base = match self.kind {
            HAPPY_GHAST => return 1.0,
            ZOMBIE_VILLAGER if self.is_baby() => 2.0,
            _ if self.is_baby() => 1.5,
            _ => 1.0,
        };
        self.spread() * 0.2 + base
    }

    /// `makeSound`.
    pub(super) fn say(&mut self, w: &mut World, s: u16) {
        let pitch = self.pitch_of_voice();
        let loud = match self.kind {
            HAPPY_GHAST if self.is_baby() => 1.0,
            _ if super::ai::sulfur::is_cube(self.kind) => super::ai::sulfur::volume(self),
            _ => self.info().volume,
        };
        self.sound(w, s, loud, pitch);
    }

    /// `playEatingSound`: what is heard when somebody feeds it.
    pub(super) fn munch(&mut self, w: &mut World) {
        let mut lively = |low: f32| low + self.rng.next_float() * 0.4;
        let (s, pitch) = match self.kind {
            PIG => {
                if let Some(s) = self.own_sound("eat") {
                    self.say(w, s);
                }
                return;
            }
            NAUTILUS => return self.say(w, if self.is_baby() { ENTITY_BABY_NAUTILUS_EAT } else { ENTITY_NAUTILUS_EAT }),
            ZOMBIE_NAUTILUS => return self.say(w, ENTITY_ZOMBIE_NAUTILUS_EAT),
            ARMADILLO => return self.say(w, ENTITY_ARMADILLO_EAT),
            CAT => (self.own_sound("eat").unwrap_or(ENTITY_CAT_EAT), 1.0),
            FOX => (ENTITY_FOX_EAT, 1.0),
            FROG => return self.sound(w, ENTITY_FROG_EAT, 2.0, 1.0),
            GOAT => {
                let pitch = lively(0.8);
                (if self.m().look == 1 { ENTITY_GOAT_SCREAMING_EAT } else { ENTITY_GOAT_EAT }, pitch)
            }
            SNIFFER => (ENTITY_SNIFFER_EAT, lively(0.8)),
            _ => {
                let s = match self.kind {
                    HORSE if self.is_baby() => ENTITY_BABY_HORSE_EAT,
                    HORSE => ENTITY_HORSE_EAT,
                    ZOMBIE_HORSE => ENTITY_ZOMBIE_HORSE_EAT,
                    CAMEL => ENTITY_CAMEL_EAT,
                    CAMEL_HUSK => ENTITY_CAMEL_HUSK_EAT,
                    DONKEY => ENTITY_DONKEY_EAT,
                    MULE => ENTITY_MULE_EAT,
                    LLAMA | TRADER_LLAMA => ENTITY_LLAMA_EAT,
                    PARROT => ENTITY_PARROT_EAT,
                    STRIDER => ENTITY_STRIDER_EAT,
                    _ => return,
                };
                (s, 1.0 + self.spread() * 0.2)
            }
        };
        self.sound(w, s, 1.0, pitch);
    }
}
