//! Mobs: what they are, how players deal with them, how they come and go. What they decide is in `ai`.

use crate::advance::{Feat, Snap};
use super::ai::Brain;
use super::living::Gear;
use super::physics::Mover3;
use super::track::Val;
use super::{Body, Entity, Harm, vehicle};
use crate::geo::{V3, add, dist2, grow, scale, sub, unit};
use crate::interact::{Did, fill};
use crate::item::{Stack, Value};
use crate::loot::Case;
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::update::Source;
use crate::world::World;
use vs_net::nbt::{Compound, Nbt};
use vs_data::ids::{component, BiomeTag, BlockTag, DamageTag, EntityTag, ItemTag, attribute as attr, block, damage, effect, entity, item, sound};
use vs_data::{State, data};
use vs_math::random::RandomSource;
use vs_net::Writer;

/// Things a mob is or has done, one bit each.
pub mod bit {
    pub const NO_AI: u32 = 1;
    pub const LEFT_HANDED: u32 = 2;
    /// Arms raised, or teeth shown.
    pub const ANGRY: u32 = 4;
    pub const SHEARED: u32 = 8;
    pub const CHARGED: u32 = 16;
    pub const LIT: u32 = 32;
    pub const TAME: u32 = 64;
    pub const CHEST: u32 = 128;
    /// Never disappears by itself.
    pub const STAYS: u32 = 256;
    pub const LOOTS: u32 = 512;
    pub const STARED_AT: u32 = 1024;
    pub const HAS_EGG: u32 = 2048;
    pub const NECTAR: u32 = 4096;
    pub const STUNG: u32 = 8192;
    pub const BUSY: u32 = 16384;
    pub const BUILT: u32 = 32768;
    pub const REARING: u32 = 65536;
    pub const EATING: u32 = 1 << 17;
    pub const CLIMBING: u32 = 1 << 18;
    pub const AGE_LOCKED: u32 = 1 << 19;
    pub const SMALL: u32 = 1 << 20;
    pub const ARMS: u32 = 1 << 21;
    pub const NO_PLATE: u32 = 1 << 22;
    pub const BRED: u32 = 1 << 23;
    pub const CREEPY: u32 = 1 << 24;
    pub const RESTING: u32 = 1 << 25;
    pub const TRAP: u32 = 1 << 26;
    pub const BREAKS_DOORS: u32 = 1 << 27;
}

#[derive(Default)]
pub struct Mob {
    pub brain: Brain,
    /// Below zero for young ones, above while breeding is not possible.
    pub age: i32,
    pub love: i32,
    pub lover: Option<i32>,
    pub owner: Option<u128>,
    pub sitting: bool,
    pub target: Option<i32>,
    /// What the kind of mob makes of these: colour, breed, size.
    pub look: i32,
    pub look2: i32,
    pub colour: u8,
    pub size: i32,
    pub bits: u32,
    pub swell: i32,
    pub swell_dir: i32,
    pub anger: i64,
    pub hates: Option<u128>,
    pub temper: i32,
    pub carries: Option<State>,
    pub leash: Option<i32>,
    pub idle: i32,
    pub quiet: i32,
    /// Ticks until something of its own happens, such as laying an egg.
    pub clock: i32,
    pub drops: [f32; 8],
    pub items: Option<Vec<Stack>>,
    pub trade: Option<Box<super::trade::Trader>>,
    pub life: Option<Box<super::ai::village::Life>>,
    pub wild: Option<Box<super::ai::wild::Wild>>,
    pub more: Option<Box<super::ai::more::More>>,
    pub warden: Option<Box<super::ai::warden::Warden>>,
    pub breeze: Option<Box<super::ai::breeze::Breeze>>,
    pub clan: Option<Box<super::ai::nether::Clan>>,
    pub wither: Option<Box<super::ai::wither::Wither>>,
    pub dragon: Option<Box<super::ai::dragon::Dragon>>,
    /// Poses of an armour stand.
    pub posed: [[f32; 3]; 6],
    pub home: Option<BlockPos>,
    /// Where a bee found nectar last.
    pub flower: Option<BlockPos>,
    /// Raiders only.
    pub band: Option<Box<crate::raid::Band>>,
    /// Places in villages it has already been to.
    pub visited: Vec<BlockPos>,
}

impl Mob {
    #[inline]
    pub fn is(&self, b: u32) -> bool {
        self.bits & b != 0
    }

    #[inline]
    pub fn mark(&mut self, b: u32, on: bool) {
        if on { self.bits |= b } else { self.bits &= !b }
    }

    pub fn is_animal(&self) -> bool {
        self.brain.animal
    }

    pub fn values(&self, e: &Entity, out: &mut Vec<(u8, Val)>) {
        use entity::*;
        if e.kind == ARMOR_STAND {
            let on = |b, v| if self.is(b) { v } else { 0 };
            out.push((15, Val::Byte(on(bit::SMALL, 1) | on(bit::ARMS, 4) | on(bit::NO_PLATE, 8))));
            for (i, p) in self.posed.iter().enumerate() {
                let mut w = Writer::new();
                p.iter().for_each(|a| _ = w.f32(*a));
                out.push((16 + i as u8, Val::Raw(9, w.0)));
            }
            return;
        }
        out.push((15, Val::Byte((self.bits & 7) as u8)));
        if matches!(e.kind, CAMEL | CAMEL_HUSK) {
            out.push((19, Val::Bool(self.is(bit::BUSY))));
            let mut w = Writer::new();
            w.varlong(self.wild.as_ref().map_or(0, |w| w.posed_at));
            out.push((20, Val::Raw(2, w.0)));
        }
        let byte = |v: u32| Val::Byte(v as u8);
        let id = |kind: u8, v: i32| {
            let mut w = Writer::new();
            w.varint(v);
            Val::Raw(kind, w.0)
        };
        let on = |b: u32, v: u32| if self.is(b) { v } else { 0 };
        let grows = self.brain.ageable || matches!(e.kind, ZOMBIE | HUSK | DROWNED | ZOMBIE_VILLAGER | ZOMBIFIED_PIGLIN | ZOGLIN);
        if grows {
            out.push((16, Val::Bool(self.age < 0)));
        }
        let tame = |out: &mut Vec<(u8, Val)>| {
            out.push((18, byte((self.sitting || e.kind == CAT && self.is(bit::BUSY)) as u32 | on(bit::TAME, 4))));
            let mut w = Writer::new();
            w.bool(self.owner.is_some());
            if let Some(o) = self.owner {
                w.uuid(o);
            }
            out.push((19, Val::Raw(13, w.0)));
        };
        if let Some(b) = &self.band {
            out.push((16, Val::Bool(b.cheers)));
        }
        match e.kind {
            NAUTILUS | ZOMBIE_NAUTILUS => {
                tame(out);
                out.push((20, Val::Bool(self.is(bit::BUSY))));
            }
            SHEEP => out.push((18, byte(self.colour as u32 & 15 | on(bit::SHEARED, 16)))),
            COW => out.push((18, id(23, self.look))),
            CHICKEN => out.push((18, id(30, self.look))),
            PIG => {
                out.push((18, Val::Int(self.clock)));
                out.push((19, id(28, self.look)));
            }
            AXOLOTL => {
                out.push((18, Val::Int(self.look)));
                out.push((19, Val::Bool(self.wild.as_ref().is_some_and(|w| w.danger > 0))));
            }
            FOX => {
                out.push((18, Val::Int(self.look)));
                out.push((19, byte(self.more.as_ref().map_or(0, |m| m.flags as u32) | self.sitting as u32)));
            }
            DOLPHIN => out.push((18, Val::Bool(self.is(bit::BUSY)))),
            PIGLIN | PIGLIN_BRUTE | HOGLIN => {
                let c = self.clan.as_deref();
                let immune = Val::Bool(c.is_some_and(|c| c.immune));
                out.push((if e.kind == HOGLIN { 18 } else { 16 }, immune));
                if e.kind == PIGLIN {
                    out.push((17, Val::Bool(self.age < 0)));
                    out.push((18, Val::Bool(self.is(bit::BUSY))));
                    out.push((19, Val::Bool(c.is_some_and(|c| c.dances))));
                }
            }
            WARDEN => out.push((16, Val::Int(self.warden.as_ref().map_or(0, |x| x.shown)))),
            CREAKING => {
                let m = self.more.as_deref();
                out.push((16, Val::Bool(m.is_none_or(|m| !m.frozen))));
                out.push((17, Val::Bool(m.is_some_and(|m| m.active))));
                out.push((18, Val::Bool(m.is_some_and(|m| m.torn))));
                let mut w = Writer::new();
                w.bool(self.home.is_some());
                if let Some(p) = self.home {
                    w.i64(p.pack());
                }
                out.push((19, Val::Raw(11, w.0)));
            }
            MOOSHROOM | RABBIT => out.push((18, Val::Int(self.look))),
            FROG => {
                out.push((18, id(27, self.look)));
                out.push((19, id(19, self.target.map_or(0, |t| t + 1))));
            }
            ARMADILLO => out.push((18, id(36, self.wild.as_ref().map_or(0, |w| w.state)))),
            SNIFFER => {
                let (s, at) = self.wild.as_ref().map_or((0, 0), |w| (w.state, w.seed_at));
                out.push((18, id(35, s)));
                out.push((19, Val::Int(at)));
            }
            ALLAY => {
                let (dances, twins) = self.wild.as_ref().map_or((false, 0), |w| (w.dances, w.twins));
                out.push((16, Val::Bool(dances)));
                out.push((17, Val::Bool(twins == 0)));
            }
            COPPER_GOLEM => {
                out.push((16, id(38, self.look)));
                out.push((17, id(37, self.wild.as_ref().map_or(0, |w| w.state))));
            }
            CREEPER => {
                out.push((16, Val::Int(self.swell_dir)));
                out.push((17, Val::Bool(self.is(bit::CHARGED))));
                out.push((18, Val::Bool(self.is(bit::LIT))));
            }
            SULFUR_CUBE => {
                out.push((18, Val::Int(self.size)));
                out.push((19, Val::Int(if self.swell > 0 { self.swell.max(self.swell_dir) - 1 } else { -1 })));
                out.push((20, Val::Bool(self.is(bit::STAYS))));
            }
            SLIME | MAGMA_CUBE => out.push((18, Val::Int(self.size))),
            PHANTOM => out.push((16, Val::Int(self.size))),
            ENDERMAN => {
                let mut w = Writer::new();
                w.varint(self.carries.map_or(0, |s| s.0 as i32));
                out.push((16, Val::Raw(15, w.0)));
                out.push((17, Val::Bool(self.is(bit::CREEPY))));
                out.push((18, Val::Bool(self.is(bit::STARED_AT))));
            }
            WOLF => {
                tame(out);
                out.push((20, Val::Bool(self.is(bit::BUSY))));
                out.push((21, Val::Int(self.colour as i32)));
                let mut w = Writer::new();
                w.varlong(self.anger);
                out.push((22, Val::Raw(2, w.0)));
                out.push((23, id(25, self.look)));
            }
            CAT => {
                tame(out);
                out.push((20, id(21, self.look)));
                out.push((21, Val::Bool(self.is(bit::RESTING))));
                out.push((23, Val::Int(self.colour as i32)));
            }
            PARROT => {
                tame(out);
                out.push((20, Val::Int(self.look)));
            }
            HORSE | DONKEY | MULE | LLAMA | TRADER_LLAMA | SKELETON_HORSE | ZOMBIE_HORSE => {
                out.push((18, byte(on(bit::TAME, 2) | on(bit::BRED, 8) | on(bit::EATING, 16) | on(bit::REARING, 32))));
                match e.kind {
                    HORSE => out.push((19, Val::Int(self.look | self.look2 << 8))),
                    DONKEY | MULE => out.push((19, Val::Bool(self.is(bit::CHEST)))),
                    LLAMA | TRADER_LLAMA => {
                        out.push((19, Val::Bool(self.is(bit::CHEST))));
                        out.push((20, Val::Int(self.size)));
                        out.push((21, Val::Int(self.look)));
                    }
                    _ => {}
                }
            }
            TROPICAL_FISH | SALMON | PUFFERFISH => out.push((17, Val::Int(self.look))),
            BEE => out.push((18, byte(on(bit::STUNG, 4) | on(bit::NECTAR, 8) | self.more.as_ref().map_or(0, |m| m.flags as u32)))),
            TURTLE => {
                out.push((18, Val::Bool(self.is(bit::HAS_EGG))));
                out.push((19, Val::Bool(self.is(bit::BUSY))));
            }
            GOAT => {
                out.push((18, Val::Bool(self.look == 1)));
                out.push((19, Val::Bool(self.look2 & 1 == 0)));
                out.push((20, Val::Bool(self.look2 & 2 == 0)));
            }
            PANDA => {
                let k = self.more.as_ref().map(|m| &m.kept);
                out.push((18, Val::Int(k.map_or(0, |k| k.unhappy))));
                out.push((19, Val::Int(k.map_or(0, |k| k.sneeze))));
                out.push((20, Val::Int(k.map_or(0, |k| k.eat))));
                out.push((21, byte(self.look as u32)));
                out.push((22, byte(self.look2 as u32)));
                out.push((23, byte(k.map_or(0, |k| k.flags as u32))));
            }
            VILLAGER | ZOMBIE_VILLAGER => {
                let mut w = Writer::new();
                let t = self.trade.as_deref();
                w.varint(t.map_or(2, |t| t.biome as i32)).varint(t.map_or(0, |t| t.job as i32)).varint(t.map_or(1, |t| t.level));
                out.push((if e.kind == VILLAGER { 19 } else { 20 }, Val::Raw(18, w.0)));
                if e.kind == ZOMBIE_VILLAGER {
                    out.push((19, Val::Bool(self.clock > 0)));
                } else {
                    out.push((18, Val::Int(self.clock)));
                }
            }
            IRON_GOLEM => out.push((16, byte(on(bit::BUILT, 1)))),
            SNOW_GOLEM => out.push((16, byte(if self.is(bit::SHEARED) { 0 } else { 16 }))),
            SPIDER | CAVE_SPIDER => out.push((16, byte(on(bit::CLIMBING, 1)))),
            EVOKER | ILLUSIONER => out.push((17, byte(self.band.as_ref().map_or(0, |b| b.spell as u32)))),
            BLAZE | VEX => out.push((16, byte(on(bit::BUSY, 1)))),
            BAT => out.push((16, byte(on(bit::RESTING, 1)))),
            GHAST => out.push((16, Val::Bool(self.is(bit::BUSY)))),
            GUARDIAN | ELDER_GUARDIAN => out.push((17, Val::Int(if self.is(bit::BUSY) { self.target.unwrap_or(0) } else { 0 }))),
            PILLAGER | WITCH => out.push((17, Val::Bool(self.is(bit::BUSY)))),
            ENDER_DRAGON => out.push((16, Val::Int(self.dragon.as_ref().map_or(10, |d| d.phase)))),
            WITHER => {
                let (heads, birth) = self.wither.as_ref().map_or(([0; 3], 0), |s| (s.heads, s.birth));
                heads.iter().enumerate().for_each(|(i, h)| out.push((16 + i as u8, Val::Int(*h))));
                out.push((19, Val::Int(birth)));
            }
            STRIDER => {
                out.push((18, Val::Int(self.clock)));
                out.push((19, Val::Bool(self.look != 0)));
            }
            SHULKER => {
                out.push((16, Val::Dir(Dir::from_id(self.look as u8))));
                out.push((17, Val::Byte(self.look2 as u8)));
                out.push((18, Val::Byte(self.colour)));
            }
            BOGGED => out.push((16, Val::Bool(self.is(bit::SHEARED)))),
            _ => {}
        }
    }
}

/// The mob part of an entity.
#[inline]
pub fn of(e: &Entity) -> Option<&Mob> {
    match &e.body {
        Body::Mob(m) => Some(m),
        _ => None,
    }
}

#[inline]
pub fn of_mut(e: &mut Entity) -> Option<&mut Mob> {
    match &mut e.body {
        Body::Mob(m) => Some(m),
        _ => None,
    }
}

impl Entity {
    /// The mob part, for code that only runs for mobs. A mistake names the place that made it.
    #[inline]
    #[track_caller]
    pub fn m(&mut self) -> &mut Mob {
        match &mut self.body {
            Body::Mob(m) => m,
            _ => unreachable!("only mobs get here"),
        }
    }

    pub fn has_bit(&self, b: u32) -> bool {
        of(self).is_some_and(|m| m.is(b))
    }

    /// Changes size with age and kind.
    pub fn resize(&mut self) {
        if let Some(l) = &mut self.living {
            // Being young changes how fast and strong some are.
            l.stale = true;
        }
        let info = self.info();
        let (mut w, mut h, mut y) = (info.width, info.height, info.eye);
        if let Body::Mob(m) = &self.body {
            if matches!(self.kind, entity::SLIME | entity::MAGMA_CUBE | entity::SULFUR_CUBE) {
                let s = m.size.max(1) as f32;
                (w, h, y) = (w * s, h * s, y * s);
            } else if self.kind == entity::PHANTOM {
                let s = 1.0 + 0.15 * m.size as f32;
                (w, h, y) = (w * s, h * s, y * s);
            } else if self.kind == entity::PUFFERFISH && m.look < 2 {
                let s = if m.look == 0 { 0.5 } else { 0.7 };
                (w, h, y) = (w * s, h * s, y * s);
            } else if self.kind == entity::ARMOR_STAND && m.is(bit::SMALL) {
                (w, h, y) = (w * 0.5, h * 0.5, y * 0.5);
            } else if m.age < 0 {
                (w, h, y) = info.mob.as_ref().and_then(|i| i.baby).map_or((w * 0.5, h * 0.5, y * 0.5), |[a, b, c]| (a, b, c));
            }
        }
        (self.width, self.height, self.eye) = (w, h, y);
    }
}

// ---- coming into the world ----

/// Why a mob appears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Natural,
    Egg,
    Bred,
    Spawner,
    Structure,
    Patrol,
    /// Sent by a raid, a siege or the like.
    Event,
    Other,
}

/// Makes a mob that is not in the world yet, plain and grown up.
pub fn make(w: &mut World, kind: u16, at: V3, yaw: f32) -> Entity {
    let mut m = Mob { brain: Brain::of(kind), drops: [0.085; 8], ..Mob::default() };
    if matches!(kind, entity::SLIME | entity::MAGMA_CUBE | entity::SULFUR_CUBE) {
        m.size = 1;
    }
    if crate::raid::is_raider(kind) {
        m.band = Some(Box::default());
    }
    if matches!(kind, entity::PIGLIN | entity::PIGLIN_BRUTE) {
        m.mark(bit::LOOTS, true);
    }
    if kind == entity::BAT {
        // It hangs until it notices that there is nothing to hang from.
        m.mark(bit::RESTING, true);
    }
    if kind == entity::SHULKER {
        m.colour = 16;
    }
    if kind == entity::ENDER_DRAGON {
        m.dragon = Some(Box::default());
    }
    if kind == entity::TRADER_LLAMA {
        m.clock = 47999;
    }
    let mut e = Entity::new(w, kind, at, Body::Mob(Box::new(m)));
    (e.yaw, e.head) = (yaw, yaw);
    if let Some(l) = &mut e.living {
        l.body_yaw = yaw;
    }
    e.resize();
    e
}

fn pick(w: &mut World, n: i32) -> i32 {
    w.rng.next_int_bounded(n)
}

/// How hard it is here, from 0 to 6.75. Without the time players have spent in a chunk this is the base value.
pub fn local_difficulty(w: &World) -> f32 {
    let d = w.env.difficulty as f32;
    if d == 0.0 {
        return 0.0;
    }
    let age = ((w.env.day_time as f32 - 72000.0) / 1_440_000.0).clamp(0.0, 1.0) * 0.25;
    d * (0.75 + age)
}

/// `getSpecialMultiplier`.
fn special(w: &World) -> f32 {
    ((local_difficulty(w) - 2.0) / 2.0).clamp(0.0, 1.0)
}

/// What mobs that appear together have in common.
#[derive(Default)]
pub struct Group {
    size: i32,
    look: Option<i32>,
    baby: Option<bool>,
}

/// `finalizeSpawn` for one of several mobs that come at once.
pub fn settle_in_group(e: &mut Entity, w: &mut World, why: Why, g: &mut Group) {
    use entity::*;
    settle(e, w, why);
    if matches!(e.kind, HORSE | LLAMA | WOLF | AXOLOTL | RABBIT | FOX | PARROT) {
        let look = e.m().look;
        e.m().look = *g.look.get_or_insert(look);
    }
    if matches!(e.kind, ZOMBIE | HUSK | DROWNED | ZOMBIE_VILLAGER | ZOMBIFIED_PIGLIN) {
        let baby = e.m().age < 0;
        e.m().age = if *g.baby.get_or_insert(baby) { -24000 } else { 0 };
    } else if e.kind == STRIDER {
        // Those that came with a rider have no young ones among them.
        if g.size == 0 {
            g.look = Some(e.m().brain.on_top.is_some() as i32);
        } else if g.look == Some(0) && w.rng.next_float() <= 0.5 {
            e.m().age = -24000;
        }
    } else if e.kind == HOGLIN {
        if g.size > 0 && w.rng.next_float() <= 0.05 {
            e.m().age = -24000;
        }
    } else if e.m().brain.ageable && g.size == 0 {
        // The first of a group is never a young one.
        e.m().age = 0;
    }
    g.size += 1;
    e.resize();
}

/// The horse that waits where lightning strikes.
pub fn spawn_trap(w: &mut World, at: V3) {
    let mut e = make(w, entity::SKELETON_HORSE, at, 0.0);
    settle(&mut e, w, Why::Other);
    e.m().age = 0;
    e.m().mark(bit::TRAP, true);
    w.add_entity(e);
}

/// `finalizeSpawn`: gives a new mob its colour, gear and the like.
pub fn settle(e: &mut Entity, w: &mut World, why: Why) {
    use entity::*;
    let left = w.rng.next_float() < 0.05;
    e.m().mark(bit::LEFT_HANDED, left);
    let kind = e.kind;
    if kind == COPPER_GOLEM {
        e.sound(w, sound::ENTITY_COPPER_GOLEM_SPAWN, 1.0, 1.0);
    }
    if let Some(l) = &mut e.living {
        let more = 0.11485 * (w.rng.next_double() - w.rng.next_double());
        l.set_base(&[(attr::FOLLOW_RANGE, l.base(attr::FOLLOW_RANGE) * (1.0 + more))]);
    }
    let hard = w.env.difficulty == 3;
    // The breed for a mild climate; colder and warmer places have their own.
    let biome = w.biome(e.block());
    let (cold, warm) = if kind == FROG {
        (BiomeTag::SpawnsColdVariantFrogs, BiomeTag::SpawnsWarmVariantFrogs)
    } else {
        (BiomeTag::SpawnsColdVariantFarmAnimals, BiomeTag::SpawnsWarmVariantFarmAnimals)
    };
    let climate = if data().biome_tag(cold, biome) {
        "cold"
    } else if data().biome_tag(warm, biome) {
        "warm"
    } else {
        "temperate"
    };
    let breed = |registry: &str| data().entry(registry, climate).map_or(0, |i| i as i32);
    match kind {
        SHEEP => {
            let n = pick(w, 100_000) as f32 / 1000.0;
            let black = 15;
            e.m().colour = match n {
                n if n < 5.0 => black,
                n if n < 10.0 => 7,
                n if n < 15.0 => 8,
                n if n < 18.0 => 12,
                n if n < 18.164 => 6,
                _ => 0,
            };
        }
        COW => e.m().look = breed("cow_variant"),
        PIG => e.m().look = breed("pig_variant"),
        CHICKEN => {
            e.m().look = breed("chicken_variant");
            e.m().clock = pick(w, 6000) + 6000;
        }
        FROG => e.m().look = breed("frog_variant"),
        WOLF => {
            e.m().look = data().entry("wolf_variant", "pale").map_or(0, |i| i as i32);
            e.m().colour = 14;
        }
        CAT => {
            // Black ones belong to witches and the full moon.
            let black = data().entry("cat_variant", "all_black").map_or(-1, |i| i as i32);
            let witch = w.in_tagged_structure("cats_spawn_as_black", e.block());
            let n = data().entries("cat_variant").len().max(1) as i32;
            let free = witch || w.env.day_time / 24000 % 8 == 0;
            let mut look = pick(w, if free { n } else { n - 1 });
            if !free && look >= black {
                look += 1;
            }
            e.m().look = if witch { black } else { look };
            e.m().colour = 14;
        }
        PARROT => e.m().look = pick(w, 5),
        RABBIT => {
            let n = pick(w, 100);
            e.m().look = if n < 50 { 0 } else if n < 90 { 5 } else { 2 };
        }
        AXOLOTL => e.m().look = if pick(w, 1200) == 0 { 4 } else { pick(w, 4) },
        HORSE => {
            e.m().look = pick(w, 7);
            e.m().look2 = pick(w, 5);
        }
        LLAMA | TRADER_LLAMA => {
            let most = if w.rng.next_float() < 0.04 { 5 } else { 3 };
            e.m().size = 1 + pick(w, most);
            e.m().look = pick(w, 4);
        }
        TROPICAL_FISH => {
            let (shape, pattern, a, b) = (pick(w, 2), pick(w, 6), pick(w, 16), pick(w, 16));
            e.m().look = shape | pattern << 8 | a << 16 | b << 24;
        }
        SALMON => {
            let n = pick(w, 95);
            e.m().look = if n < 30 { 0 } else if n < 80 { 1 } else { 2 };
        }
        GOAT => {
            let screams = w.rng.next_double() < 0.02;
            e.m().look = screams as i32;
        }
        PANDA => {
            let gene = |w: &mut World| match pick(w, 16) {
                0 => 1,
                1 => 2,
                2 => 3,
                4 => 6,
                3..=8 => 5,
                9 | 10 => 4,
                _ => 0,
            };
            e.m().look = gene(w);
            e.m().look2 = gene(w);
            super::ai::habits::take_after(e);
        }
        SLIME | MAGMA_CUBE => {
            let mut n = pick(w, 3);
            if n < 2 && w.rng.next_float() < 0.5 * special(w) {
                n += 1;
            }
            set_size(e, 1 << n);
        }
        SULFUR_CUBE => {
            let young = e.is_baby();
            set_size(e, if young { 1 } else { 2 });
        }
        SHULKER => (e.yaw, e.head) = (0.0, 0.0),
        STRIDER if e.m().age >= 0 && why != Why::Bred => {
            if w.rng.next_int_bounded(30) == 0 && w.env.rules.monsters() && w.env.difficulty > 0 {
                e.m().brain.on_top = Some(ZOMBIFIED_PIGLIN);
                wear_one(e, Gear::Saddle, item::SADDLE);
                e.m().drops[Gear::Saddle as usize] = 2.0;
            } else if w.rng.next_int_bounded(10) == 0 {
                e.m().brain.on_top = Some(STRIDER);
            }
        }
        VILLAGER | WANDERING_TRADER | ZOMBIE_VILLAGER => super::trade::settle(e, w),
        ZOMBIE | HUSK | DROWNED | SKELETON | STRAY | BOGGED | PARCHED | WITHER_SKELETON | ZOMBIFIED_PIGLIN | PIGLIN_BRUTE | PILLAGER
        | VINDICATOR | ILLUSIONER | VEX => gear_up(e, w),
        PIGLIN => {
            if why != Why::Structure {
                if w.rng.next_float() < 0.2 {
                    e.m().age = -24000;
                } else {
                    let arm = if w.rng.next_float() < 0.5 {
                        item::CROSSBOW
                    } else if w.rng.next_int_bounded(10) == 0 {
                        item::GOLDEN_SPEAR
                    } else {
                        item::GOLDEN_SWORD
                    };
                    wear_one(e, Gear::Hand, arm);
                }
            }
            gear_up(e, w);
        }
        HOGLIN | ZOGLIN if why != Why::Bred && w.rng.next_float() < 0.2 => e.m().age = -24000,
        SPIDER => {
            if hard && w.rng.next_float() < 0.1 * special(w) {
                let kind = [effect::SPEED, effect::STRENGTH, effect::REGENERATION, effect::INVISIBILITY][pick(w, 5).clamp(1, 4) as usize - 1];
                e.add_effect(w, kind, -1, 0);
            }
        }
        _ => {}
    }
    if kind == ZOMBIE_VILLAGER {
        gear_up(e, w);
    }
    let rides = kind == DROWNED
        && matches!(why, Why::Natural | Why::Structure)
        && e.gear(Gear::Hand).item == item::TRIDENT
        && w.rng.next_float() < 0.5
        && !data().biome_tag(BiomeTag::MoreFrequentDrownedSpawns, biome);
    if rides {
        let mut n = make(w, ZOMBIE_NAUTILUS, e.pos, e.yaw);
        settle(&mut n, w, why);
        n.m().mark(bit::STAYS, why == Why::Structure);
        e.m().brain.wants_ride = Some(w.add_entity(n));
    }
    if e.m().band.is_some() {
        crate::raid::settle(e, w, why);
    }
    super::ai::nether::begin(e, w);
    if kind == PHANTOM {
        e.m().home = Some(e.block().add(0, 5, 0));
    }
    if kind == TRADER_LLAMA && why == Why::Event {
        e.m().age = 0;
    }
    let zombie = matches!(kind, ZOMBIE | HUSK | DROWNED | ZOMBIE_VILLAGER | ZOMBIFIED_PIGLIN);
    if zombie {
        let breaks = kind != DROWNED && w.rng.next_float() < special(w) * 0.1;
        e.m().mark(bit::BREAKS_DOORS, breaks);
        let m = special(w);
        let loots = w.rng.next_float() < 0.55 * m;
        e.m().mark(bit::LOOTS, loots);
        if w.rng.next_float() < 0.05 {
            e.m().age = -24000;
            let free = |o: &Entity| o.kind == CHICKEN && o.riders.is_empty() && !o.is_dead();
            let near = if w.rng.next_float() < 0.05 { w.entities.find(&crate::geo::inflate(e.aabb(), [5.0, 3.0, 5.0]), free).first().copied() } else { None };
            if near.is_some() {
                e.m().brain.wants_ride = near;
            } else if w.rng.next_float() < 0.05 {
                let mut c = make(w, CHICKEN, e.pos, e.yaw);
                settle(&mut c, w, Why::Other);
                w.mount(e, &mut c);
                e.vehicle = None;
                c.riders.clear();
                let id = w.add_entity(c);
                e.m().brain.wants_ride = Some(id);
            }
        }
        strengthen(e, w, m);
    } else if e.m().brain.ageable && !matches!(kind, HOGLIN | STRIDER) && !matches!(why, Why::Bred) && w.rng.next_float() <= 0.05 && why == Why::Natural {
        e.m().age = -24000;
    }
    if matches!(kind, SKELETON | STRAY | BOGGED | PARCHED | WITHER_SKELETON) {
        let loots = w.rng.next_float() < 0.55 * special(w);
        e.m().mark(bit::LOOTS, loots);
    }
    if matches!(kind, HORSE | DONKEY | MULE | LLAMA | TRADER_LLAMA) {
        let health = 15.0 + (w.rng.next_int_bounded(8) + w.rng.next_int_bounded(9)) as f64;
        let mut three = |by: f64| (0..3).map(|_| w.rng.next_double() * by).sum::<f64>();
        let mut base = vec![(attr::MAX_HEALTH, health)];
        if kind == HORSE {
            base.push((attr::MOVEMENT_SPEED, (0.45f32 as f64 + three(0.3)) * 0.25));
            base.push((attr::JUMP_STRENGTH, 0.4f32 as f64 + three(0.2)));
        }
        if let Some(l) = &mut e.living {
            l.set_base(&base);
            l.health = health as f32;
        }
    }
    e.resize();
}

/// `Zombie.handleAttributes`. A few are leaders, who live longer and call many others.
fn strengthen(e: &mut Entity, w: &mut World, special: f32) {
    let calls = if e.kind == entity::ZOMBIFIED_PIGLIN { 0.0 } else { w.rng.next_double() * 0.1f32 as f64 };
    let stands = w.rng.next_double() * 0.05f32 as f64;
    let sees = w.rng.next_double() * 1.5 * special as f64;
    let leads = w.rng.next_float() < special * 0.05;
    let (more, lives) = if leads { (w.rng.next_double() * 0.25 + 0.5, w.rng.next_double() * 3.0 + 2.0) } else { (0.0, 1.0) };
    let Some(l) = &mut e.living else { return };
    let far = l.base(attr::FOLLOW_RANGE) * if sees > 1.0 { 1.0 + sees } else { 1.0 };
    let health = l.base(attr::MAX_HEALTH) * lives;
    let steady = l.base(attr::KNOCKBACK_RESISTANCE) + stands;
    l.set_base(&[(attr::SPAWN_REINFORCEMENTS, calls + more), (attr::KNOCKBACK_RESISTANCE, steady), (attr::FOLLOW_RANGE, far), (attr::MAX_HEALTH, health)]);
    if leads {
        l.health = health as f32;
        e.m().mark(bit::BREAKS_DOORS, true);
    }
}

pub fn set_size(e: &mut Entity, n: i32) {
    e.m().size = n.clamp(1, 127);
    let n = e.m().size as f64;
    let magma = e.kind == entity::MAGMA_CUBE;
    let health = if e.kind == entity::SULFUR_CUBE { 4.0 * n } else { n * n };
    let mut base = vec![(attr::MAX_HEALTH, health), (attr::MOVEMENT_SPEED, 0.2 + 0.1 * n), (attr::ATTACK_DAMAGE, n)];
    if magma {
        base.push((attr::ARMOR, n * 3.0));
    }
    if let Some(l) = &mut e.living {
        l.set_base(&base);
        l.health = health as f32;
    }
    e.resize();
}

fn armour(g: Gear, level: i32) -> u16 {
    let stuff = ["leather", "copper", "golden", "chainmail", "iron", "diamond"][level.clamp(0, 5) as usize];
    let part = match g {
        Gear::Head => "helmet",
        Gear::Chest => "chestplate",
        Gear::Legs => "leggings",
        _ => "boots",
    };
    data().item_id(&format!("{stuff}_{part}")).unwrap_or(0)
}

/// `populateDefaultEquipmentSlots` and its variants.
fn gear_up(e: &mut Entity, w: &mut World) {
    use entity::*;
    let hard = w.env.difficulty == 3;
    let armed = matches!(e.kind, ZOMBIE | HUSK | ZOMBIE_VILLAGER | SKELETON | STRAY | BOGGED | PARCHED);
    if armed && w.rng.next_float() < 0.15 * special(w) {
        let mut level = w.rng.next_int_bounded(3);
        for _ in 0..3 {
            level += (w.rng.next_float() < 0.1087) as i32;
        }
        for (i, g) in [Gear::Head, Gear::Chest, Gear::Legs, Gear::Feet].into_iter().enumerate() {
            if i > 0 && w.rng.next_float() < if hard { 0.1 } else { 0.25 } {
                break;
            }
            wear_one(e, g, armour(g, level));
        }
    }
    match e.kind {
        ZOMBIE | HUSK | ZOMBIE_VILLAGER => {
            if w.rng.next_float() < if hard { 0.05 } else { 0.01 } {
                let i = match w.rng.next_int_bounded(6) {
                    0 => item::IRON_SWORD,
                    1 => item::IRON_SPEAR,
                    _ => item::IRON_SHOVEL,
                };
                wear_one(e, Gear::Hand, i);
            }
        }
        DROWNED => {
            if w.rng.next_float() > 0.9 {
                let i = if w.rng.next_int_bounded(16) < 10 { item::TRIDENT } else { item::FISHING_ROD };
                wear_one(e, Gear::Hand, i);
            }
            if e.gear(Gear::OffHand).is_empty() && w.rng.next_float() < 0.03 {
                wear_one(e, Gear::OffHand, item::NAUTILUS_SHELL);
                e.m().drops[1] = 2.0;
            }
        }
        SKELETON | STRAY | BOGGED | PARCHED | ILLUSIONER => wear_one(e, Gear::Hand, item::BOW),
        WITHER_SKELETON => wear_one(e, Gear::Hand, item::STONE_SWORD),
        ZOMBIFIED_PIGLIN => wear_one(e, Gear::Hand, if w.rng.next_int_bounded(20) == 0 { item::GOLDEN_SPEAR } else { item::GOLDEN_SWORD }),
        PIGLIN => {
            for (g, i) in [(Gear::Head, item::GOLDEN_HELMET), (Gear::Chest, item::GOLDEN_CHESTPLATE), (Gear::Legs, item::GOLDEN_LEGGINGS), (Gear::Feet, item::GOLDEN_BOOTS)] {
                if e.m().age >= 0 && w.rng.next_float() < 0.1 {
                    wear_one(e, g, i);
                }
            }
        }
        PIGLIN_BRUTE => wear_one(e, Gear::Hand, item::GOLDEN_AXE),
        PILLAGER => wear_one(e, Gear::Hand, item::CROSSBOW),
        VINDICATOR => wear_one(e, Gear::Hand, item::IRON_AXE),
        VEX => {
            wear_one(e, Gear::Hand, item::IRON_SWORD);
            e.m().drops[0] = 0.0;
        }
        _ => {}
    }
    if !matches!(e.kind, ILLUSIONER | PIGLIN_BRUTE) {
        enchant_gear(e, w);
    }
}

/// `populateDefaultEquipmentEnchantments`.
fn enchant_gear(e: &mut Entity, w: &mut World) {
    let m = special(w);
    let mut one = |g: Gear, chance: f32| {
        if e.gear(g).is_empty() || w.rng.next_float() >= chance * m {
            return;
        }
        let cost = 5 + w.rng.next_int_bounded((m * 17.0) as i32 + 1);
        let list = crate::enchant::select(&mut w.rng, e.gear(g), cost, crate::enchant::for_mobs());
        if let Some(s) = e.gear_mut(g).filter(|_| !list.is_empty()) {
            crate::enchant::put(s, list);
        }
    };
    one(Gear::Hand, 0.25);
    [Gear::Feet, Gear::Legs, Gear::Chest, Gear::Head].into_iter().for_each(|g| one(g, 0.5));
    if e.kind == entity::PILLAGER && w.rng.next_int_bounded(300) == 0 && e.gear(Gear::Hand).is(item::CROSSBOW) {
        let mut list = crate::enchant::on(e.gear(Gear::Hand)).to_vec();
        if let (Some(i), Some(s)) = (data().entry("enchantment", "piercing"), e.gear_mut(Gear::Hand)) {
            if !list.iter().any(|x| x.0 == i) {
                list.push((i, 1));
            }
            crate::enchant::put(s, list);
        }
    }
}

fn wear_one(e: &mut Entity, g: Gear, i: u16) {
    if let Some(s) = e.gear_mut(g) {
        *s = Stack::new(i, 1);
    }
}

/// Adds a mob the usual way.
pub fn spawn(w: &mut World, kind: u16, at: V3, why: Why) -> i32 {
    let yaw = w.rng.next_float() * 360.0;
    let mut e = make(w, kind, at, yaw);
    settle(&mut e, w, why);
    enter(e, w)
}

/// Adds a mob, on top of what it wants to ride.
pub fn enter(mut e: Entity, w: &mut World) -> i32 {
    let ride = e.m().brain.wants_ride.take();
    let (top, at, yaw) = (e.m().brain.on_top.take(), e.pos, e.yaw);
    let id = w.add_entity(e);
    if let Some(k) = top {
        let mut r = make(w, k, at, yaw);
        settle(&mut r, w, Why::Other);
        r.m().brain.on_top = None;
        if k == entity::STRIDER {
            r.m().age = -24000;
        } else {
            wear_one(&mut r, Gear::Hand, item::WARPED_FUNGUS_ON_A_STICK);
        }
        r.resize();
        r.m().brain.wants_ride = Some(id);
        enter(r, w);
    }
    if let Some(v) = ride {
        w.with_entity(id, |w, e| w.with_entity(v, |w, v| w.mount(e, v)));
    }
    id
}

/// A young one out of an egg, or something small out of a pearl.
pub fn hatch(w: &mut World, kind: u16, at: V3, yaw: f32, egg: &Stack) {
    let mut e = make(w, kind, at, yaw);
    settle(&mut e, w, Why::Bred);
    if kind == entity::CHICKEN {
        e.m().age = -24000;
        let breed = match egg.item {
            item::BLUE_EGG => "cold",
            item::BROWN_EGG => "warm",
            _ => "temperate",
        };
        e.m().look = data().entry("chicken_variant", breed).map_or(0, |i| i as i32);
        e.resize();
    }
    w.add_entity(e);
}

/// Uses a spawn egg on a place. `up` puts the mob on top of what is there.
pub fn spawn_from_egg(w: &mut World, kind: u16, p: BlockPos, up: bool, it: &Stack) -> bool {
    let info = &data().entities[kind as usize];
    if info.mob.is_none() || w.env.difficulty == 0 && info.mob.as_ref().is_some_and(|m| !m.peaceful) {
        return false;
    }
    let c = p.center();
    let mut y = p.y as f64;
    if up {
        // Stands on what is below, even if that is no full block.
        let half = (info.width / 2.0) as f64;
        let b = [c[0] - half, y - 1.0, c[2] - half, c[0] + half, y + info.height as f64, c[2] + half];
        let top = w.walls(&b, Mover3::NOBODY).iter().filter(|x| x[4] <= y + 1.0).map(|x| x[4]).fold(y - 1.0, f64::max);
        y = if top > y - 1.0 { top } else { y };
    }
    let at = [c[0], y, c[2]];
    let yaw = crate::player::wrap_degrees(w.rng.next_float() * 360.0);
    let mut e = make(w, kind, at, yaw);
    settle(&mut e, w, Why::Egg);
    e.name = it.custom_name();
    if let Some(s) = info.ambient_sound {
        e.sound(w, s, info.volume, 1.0);
    }
    w.add_entity(e);
    true
}

pub fn from_bucket(w: &mut World, kind: u16, p: BlockPos, it: &Stack) {
    let c = p.center();
    let mut e = make(w, kind, [c[0], p.y as f64, c[2]], 0.0);
    settle(&mut e, w, Why::Other);
    e.m().mark(bit::STAYS, true);
    e.name = it.custom_name();
    out_of_bucket(&mut e, it);
    let id = w.add_entity(e);
    w.with_entity(id, |w, e| e.voice(w, super::living::Voice::Ambient));
}

/// Keeps what is special about a mob in its bucket.
fn into_bucket(t: &Entity, b: &mut Stack) {
    let Some(m) = of(t) else { return };
    let tag = Compound::new()
        .with("Health", t.living.as_ref().map_or(1.0, |l| l.health))
        .with("Age", m.age)
        .with("AgeLocked", m.is(bit::AGE_LOCKED))
        .with("look", m.look)
        .with("look2", m.look2)
        .with("size", m.size);
    let mut w = vs_net::Writer::new();
    Nbt::from(tag).write(&mut w);
    b.set(component::BUCKET_ENTITY_DATA, Value::Raw(w.0.into()));
    let inside = t.gear(Gear::Body);
    if t.kind == entity::SULFUR_CUBE && !inside.is_empty() {
        b.set(component::SULFUR_CUBE_CONTENT, inside.as_content());
    }
}

fn out_of_bucket(e: &mut Entity, b: &Stack) {
    if let Some(Value::Raw(raw)) = b.get(component::BUCKET_ENTITY_DATA)
        && let Ok(Some(n)) = Nbt::read(&mut vs_net::Reader::new(raw))
        && let Some(c) = n.as_compound()
        && c.int("Age").is_some()
    {
        let m = e.m();
        let int = |k| c.int(k).map(|v| v as i32);
        m.age = int("Age").unwrap_or(0);
        m.mark(bit::AGE_LOCKED, c.int("AgeLocked").unwrap_or(0) != 0);
        (m.look, m.look2) = (int("look").unwrap_or(m.look), int("look2").unwrap_or(m.look2));
        let size = int("size").unwrap_or(m.size);
        if e.kind == entity::SULFUR_CUBE { set_size(e, size) } else { e.resize() }
        if let (Some(l), Some(h)) = (&mut e.living, c.float("Health")) {
            l.health = h as f32;
        }
    }
    if let Some(s) = b.content().filter(|_| e.kind == entity::SULFUR_CUBE)
        && let Some(g) = e.gear_mut(Gear::Body)
    {
        *g = s;
        super::ai::sulfur::changed(e);
    }
}

/// An armour stand in its usual pose.
pub fn stand(w: &mut World, at: V3, yaw: f32) -> Entity {
    let mut e = make(w, entity::ARMOR_STAND, at, yaw);
    e.m().posed = [[0.0; 3], [0.0; 3], [-10.0, 0.0, -10.0], [-15.0, 0.0, 10.0], [-1.0, 0.0, -1.0], [1.0, 0.0, 1.0]];
    e
}

pub fn place_armor_stand(w: &mut World, p: BlockPos, yaw: f32, it: &Stack) -> bool {
    let c = p.center();
    let mut e = stand(w, [c[0], p.y as f64, c[2]], yaw);
    let b = e.aabb();
    if !w.is_free(&b, Mover3::NOBODY, 0) || w.entities.any(&b, |_| true) {
        return false;
    }
    e.name = it.custom_name();
    w.sound_at(None, e.pos, sound::ENTITY_ARMOR_STAND_PLACE, Source::Blocks, 0.75, 0.8);
    w.add_entity(e);
    true
}

/// Builds a golem out of the blocks below a freshly placed pumpkin.
pub fn check_golem(w: &mut World, p: BlockPos) {
    if let Some((kind, parts, feet)) = golem_shape(w, p) {
        build(w, kind, &parts, feet);
    }
}

/// Whether only the pumpkin is missing.
pub fn golem_waits(w: &World, p: BlockPos) -> bool {
    golem_shape(w, p).is_some()
}

fn golem_shape(w: &World, p: BlockPos) -> Option<(u16, Vec<BlockPos>, BlockPos)> {
    let below = |n| BlockPos::new(p.x, p.y - n, p.z);
    let is = |q: BlockPos, b: u16| w.get(q).is(b);
    if is(below(1), block::SNOW_BLOCK) && is(below(2), block::SNOW_BLOCK) {
        return Some((entity::SNOW_GOLEM, vec![p, below(1), below(2)], below(2)));
    }
    if is(below(1), block::IRON_BLOCK) && is(below(2), block::IRON_BLOCK) {
        for d in [Dir::East, Dir::South] {
            let (a, b) = (below(1).rel(d), below(1).rel(d.opposite()));
            let free = |q: BlockPos| w.get(q).is_air();
            let open = [p.rel(d), p.rel(d.opposite()), below(2).rel(d), below(2).rel(d.opposite())].into_iter().all(free);
            if is(a, block::IRON_BLOCK) && is(b, block::IRON_BLOCK) && open {
                return Some((entity::IRON_GOLEM, vec![p, below(1), below(2), a, b], below(2)));
            }
        }
    }
    w.get(below(1)).tag(BlockTag::Copper).then(|| (entity::COPPER_GOLEM, vec![p, below(1)], below(1)))
}

fn build(w: &mut World, kind: u16, parts: &[BlockPos], feet: BlockPos) {
    // How far the copper has turned green.
    let name = w.get(feet).block_info().name.clone();
    let green = ["exposed", "weathered", "oxidized"].iter().position(|n| name.contains(n)).map_or(0, |i| i as i32 + 1);
    for q in parts {
        let s = w.get(*q);
        w.set(*q, vs_data::AIR, crate::update::flag::CLIENTS);
        w.level_event(None, 2001, *q, s.0 as i32);
    }
    let c = feet.center();
    let mut e = make(w, kind, [c[0], feet.y as f64 + 0.05, c[2]], 0.0);
    if kind == entity::COPPER_GOLEM {
        e.sound(w, sound::ENTITY_COPPER_GOLEM_SPAWN, 1.0, 1.0);
        e.m().look = green;
    }
    e.m().mark(bit::BUILT, true);
    if kind == entity::WITHER {
        // It looks along its shoulders.
        let yaw = if parts[1].x == parts[0].x { 0.0 } else { 90.0 };
        (e.yaw, e.head, e.pos[1]) = (yaw, yaw, feet.y as f64 + 0.55);
        if let Some(l) = &mut e.living {
            l.body_yaw = yaw;
        }
        super::ai::wither::gather(&mut e);
    }
    let far = if kind == entity::WITHER { 50.0 } else { 5.0 };
    let made = Snap::of(&e);
    if w.env.achievements {
        w.feats_near.push((crate::geo::inflate(e.aabb(), [far; 3]), Feat::Summoned(made)));
    }
    w.add_entity(e);
    for q in parts {
        w.update_around(*q, block::AIR);
    }
}

/// `CopperGolemStatueBlockEntity.removeStatue`: an axe frees the golem.
pub fn wake_statue(w: &mut World, p: BlockPos) {
    let yaw = Dir::from_id(w.get(p).val(vs_data::ids::Prop::Facing)).yaw();
    let c = p.center();
    let mut e = make(w, entity::COPPER_GOLEM, [c[0], p.y as f64, c[2]], yaw);
    if let Some(crate::block_entity::Data::Other(d)) = w.block_entity(p).map(|b| &b.data) {
        e.name = d.get("CustomName").cloned();
    }
    e.sound(w, sound::ENTITY_COPPER_GOLEM_SPAWN, 1.0, 1.0);
    w.add_entity(e);
    w.remove(p, false);
}

/// Brings a wither to life when its last skull is placed.
pub fn check_wither(w: &mut World, p: BlockPos) {
    if let Some((parts, feet)) = wither_shape(w, p, false) {
        build(w, entity::WITHER, &parts, feet);
    }
}

/// Whether the body of a wither is ready for a skull here.
pub fn wither_waits(w: &World, p: BlockPos) -> bool {
    wither_shape(w, p, true).is_some()
}

fn wither_shape(w: &World, p: BlockPos, body_only: bool) -> Option<([BlockPos; 7], BlockPos)> {
    if w.env.difficulty == 0 || p.y < w.low() + 2 {
        return None;
    }
    let skull = |q: &BlockPos| w.get(*q).is(block::WITHER_SKELETON_SKULL) || w.get(*q).is(block::WITHER_SKELETON_WALL_SKULL);
    let soul = |q: &BlockPos| w.get(*q).tag(BlockTag::WitherSummonBaseBlocks);
    for d in [Dir::East, Dir::South] {
        for shift in -1..=1 {
            let mid = p.rel_n(d, shift);
            let (c, f) = (mid.rel(Dir::Down), mid.rel_n(Dir::Down, 2));
            let parts = [mid, mid.rel(d), mid.rel(d.opposite()), c, c.rel(d), c.rel(d.opposite()), f];
            let open = [f.rel(d), f.rel(d.opposite())].into_iter().all(|q| w.get(q).is_air());
            if open && parts[3..].iter().all(soul) && (body_only || parts[..3].iter().all(skull)) {
                return Some((parts, f));
            }
        }
    }
    None
}

// ---- leaving it ----

/// Whether a worn or held item drops when the mob dies.
pub fn drops_gear(e: &mut Entity, g: Gear, by_player: bool) -> bool {
    let Body::Mob(m) = &e.body else { return false };
    if e.kind == entity::ARMOR_STAND {
        return true;
    }
    let chance = m.drops[g as usize];
    let sure = chance > 1.0 || g == Gear::Saddle || g == Gear::Body;
    if !(by_player || sure) || !sure && e.rng.next_float() >= chance {
        return false;
    }
    if !sure {
        let most = e.gear(g).max_damage();
        if most > 0 {
            let n = e.rng.next_int_bounded((most - 3).max(1));
            let n = e.rng.next_int_bounded(1 + n);
            if let Some(s) = e.gear_mut(g) {
                s.set_damage(most - n);
            }
        }
    }
    true
}

pub fn died(e: &mut Entity, w: &mut World, by: Harm) {
    if e.kind == entity::ARMOR_STAND {
        return;
    }
    let info = e.info().mob.as_ref();
    let mut xp = info.map_or(0, |m| m.experience);
    let flat = matches!(e.kind, entity::HOGLIN | entity::PIGLIN);
    if e.kind == entity::HOGLIN {
        xp = if e.is_baby() { 3 } else { 5 };
    } else if e.m().brain.animal {
        xp = 1 + e.rng.next_int_bounded(3);
    } else if data().entity_tag(EntityTag::Zombies, e.kind) && e.is_baby() && e.kind != entity::ZOGLIN {
        xp = (xp as f64 * 2.5) as i32;
    } else if matches!(e.kind, entity::SLIME | entity::MAGMA_CUBE) {
        xp = e.m().size;
    } else if e.kind == entity::SULFUR_CUBE {
        xp = if e.is_baby() { 0 } else { 1 + e.rng.next_int_bounded(2) };
    }
    for g in Gear::ALL {
        if !e.gear(g).is_empty() && e.m().drops[g as usize] <= 1.0 && !e.m().brain.animal && !flat {
            xp += 1 + e.rng.next_int_bounded(3);
        }
    }
    let xp = if crate::sculk::feed(w, e, if e.is_child() && e.kind != entity::HOGLIN || !w.env.rules.mob_drops { 0 } else { xp }) { 0 } else { xp };
    e.drop_loot(w, &by, xp);
    if e.kind == entity::WITHER && w.env.rules.mob_drops {
        w.spawn_item(e.pos, Stack::new(item::NETHER_STAR, 1));
        if let Some(id) = w.entities.newest()
            && let Some(Body::Item(i)) = w.entities.get_mut(id).map(|e| &mut e.body)
        {
            // It stays twice as long as other items.
            i.age = -6000;
        }
    }
    crate::raid::died(e, w, &by);
    if e.kind == entity::VILLAGER
        && let Some(who) = by.foe(w).filter(|f| f.player).map(|f| f.uuid)
    {
        super::ai::village::killed(e, w, who);
    }
    let at = e.pos;
    if let Some(items) = e.m().items.take() {
        items.into_iter().filter(|s| !s.is_empty()).for_each(|s| w.scatter_at(at, s));
    }
    if e.has_bit(bit::CHEST) {
        w.spawn_item(at, Stack::new(item::CHEST, 1));
    }
    if e.m().leash.take().is_some() {
        w.spawn_item(at, Stack::new(item::LEAD, 1));
    }
    if let Some(s) = e.m().carries.take() {
        w.spawn_item(at, Stack::new(s.block_info().item, 1));
    }
    if super::ai::sulfur::is_cube(e.kind) && e.m().size > 1 {
        split(e, w);
    }
    if e.kind == entity::VILLAGER && w.env.difficulty > 1 {
        let zombie = by.foe(w).is_some_and(|z| data().entity_tag(EntityTag::Zombies, z.who.kind));
        if zombie && (w.env.difficulty == 3 || e.rng.next_bool()) {
            infect(e, w);
        }
    }
}

fn split(e: &mut Entity, w: &mut World) {
    let size = e.m().size;
    let sulfur = e.kind == entity::SULFUR_CUBE;
    let n = match (sulfur, super::ai::sulfur::primed(e)) {
        (true, true) => 0,
        (true, _) => 2,
        _ => 2 + e.rng.next_int_bounded(3),
    };
    let off = (e.width / 4.0) as f64;
    for i in 0..n {
        let d = [((i % 2) as f64 - 0.5) * off * 2.0, 0.5, ((i / 2) as f64 - 0.5) * off * 2.0];
        let yaw = e.rng.next_float() * 360.0;
        let mut s = make(w, e.kind, add(e.pos, d), yaw);
        if sulfur {
            s.m().age = -24000;
        }
        set_size(&mut s, size / 2);
        s.name = e.name.clone();
        let stays = e.has_bit(bit::STAYS);
        s.m().mark(bit::STAYS, stays);
        w.add_entity(s);
    }
}

fn infect(e: &mut Entity, w: &mut World) {
    let mut z = make(w, entity::ZOMBIE_VILLAGER, e.pos, e.yaw);
    z.m().trade = e.m().trade.take();
    z.m().age = e.m().age.min(0);
    z.name = e.name.clone();
    z.m().mark(bit::STAYS, true);
    z.resize();
    w.level_event(None, 1026, e.block(), 0);
    w.add_entity(z);
    e.removed = true;
}

/// Turns a mob into another kind, in the same place.
pub fn turn_into(e: &mut Entity, w: &mut World, kind: u16) -> i32 {
    let mut n = make(w, kind, e.pos, e.yaw);
    n.vel = e.vel;
    n.name = e.name.clone();
    n.flags.name_shown = e.flags.name_shown;
    n.m().age = e.m().age;
    n.m().bits = e.m().bits & (bit::STAYS | bit::LOOTS | bit::LEFT_HANDED);
    n.m().drops = e.m().drops;
    n.fire = e.fire;
    if let (Some(a), Some(b)) = (&mut n.living, &mut e.living) {
        a.gear = std::mem::take(&mut b.gear);
        a.effects = std::mem::take(&mut b.effects);
    }
    n.resize();
    e.removed = true;
    w.add_entity(n)
}

/// `checkDespawn`. True if the mob goes.
pub fn vanishes(e: &mut Entity, w: &World) -> bool {
    let info = e.info();
    let Some(i) = &info.mob else { return false };
    if w.env.difficulty == 0 && !i.peaceful {
        return true;
    }
    if e.kind == entity::WITHER {
        e.m().idle = 0;
        return false;
    }
    let (far, near) = match info.category.as_str() {
        "water_ambient" => (64.0f64, 32.0f64),
        _ => (128.0, 32.0),
    };
    let Some(d) = w.nearest_player(e.pos, -1.0).and_then(|p| w.entities.get(p)).map(|p| dist2(p.pos, e.pos)) else { return false };
    let named = e.name.is_some();
    let riding = e.vehicle.is_some();
    let full = super::ai::sulfur::full(e);
    let m = e.m();
    let stays = m.is(bit::STAYS) || named || riding || m.leash.is_some() || m.carries.is_some() || full || m.band.as_ref().is_some_and(|b| b.raid.is_some());
    let goes = i.despawns && !stays && !m.is(bit::TAME | bit::BUILT);
    if goes && d > far * far {
        return true;
    }
    let long = m.idle > 600;
    if d < near * near {
        m.idle = 0;
        return false;
    }
    goes && long && m.band.as_ref().is_none_or(|b| !b.patrols) && e.rng.next_int_bounded(800) == 0
}

// ---- leads ----

/// Ties everything a player leads to the fence.
pub fn tie_to(w: &mut World, p: BlockPos, player: i32) -> bool {
    let c = p.center();
    let area = grow([c[0], c[1], c[2], c[0], c[1], c[2]], 32.0);
    let led = w.entities.find(&area, |o| of(o).is_some_and(|m| m.leash == Some(player)));
    if led.is_empty() {
        return false;
    }
    let knot = vehicle::knot(w, p);
    for id in led {
        lead(w, id, Some(knot));
    }
    true
}

/// Clicking a knot ties the player's mobs to it, or takes those that are tied.
pub fn retie(w: &mut World, player: i32, knot: i32, take: bool) -> bool {
    let Some(at) = w.entities.get(player).map(|e| e.pos).or_else(|| w.entities.players.first().and_then(|p| w.entities.get(*p)).map(|e| e.pos)) else {
        return false;
    };
    let area = grow([at[0], at[1], at[2], at[0], at[1], at[2]], 32.0);
    let mine = w.entities.find(&area, |o| of(o).is_some_and(|m| m.leash == Some(player)));
    if !mine.is_empty() {
        mine.into_iter().for_each(|id| lead(w, id, Some(knot)));
        return true;
    }
    if !take {
        return false;
    }
    let tied = w.entities.find(&area, |o| of(o).is_some_and(|m| m.leash == Some(knot)));
    let any = !tied.is_empty();
    tied.into_iter().for_each(|id| lead(w, id, Some(player)));
    any
}

pub fn tied(w: &World, knot: i32) -> bool {
    w.entities.ids().into_iter().filter_map(|i| w.entities.get(i)).any(|o| of(o).is_some_and(|m| m.leash == Some(knot)))
}

fn lead(w: &mut World, id: i32, to: Option<i32>) {
    if let Some(e) = w.entities.get_mut(id) {
        set_leash(e, to);
        let p = leash_packet(id, to);
        let seen = e.seen_by.clone();
        w.shouts.push(crate::world::Shout { to: crate::world::To::These(seen), packet: p });
    }
}

fn set_leash(e: &mut Entity, to: Option<i32>) {
    e.m().leash = to;
}

pub fn leash_packet(id: i32, to: Option<i32>) -> Writer {
    let mut p = Writer::packet(vs_data::ids::play_out::SET_ENTITY_LINK);
    p.i32(id).i32(to.unwrap_or(0));
    p
}

/// Pulls a mob along on its lead, or breaks the lead.
pub fn tick_leash(e: &mut Entity, w: &mut World) {
    let Some(h) = e.m().leash else { return };
    let holder = w.entities.get(h).filter(|h| !h.removed && !h.is_dead()).map(|h| h.pos);
    let far = holder.map_or(f64::MAX, |p| dist2(p, e.pos).sqrt());
    if far > 12.0 {
        drop_leash(e, w, true);
        return;
    }
    let Some(to) = holder else { return };
    if far > 6.0 {
        let d = sub(to, e.pos);
        let pull = |c: f64| c / far * (c / far).abs() * 0.4;
        e.vel = add(e.vel, [pull(d[0]), pull(d[1]), pull(d[2])]);
        e.fall = 0.0;
    } else if far > 2.0 {
        let d = sub(to, e.pos);
        let goal = add(e.pos, crate::geo::scale(d, (far - 2.0).max(0.0) / far));
        super::ai::follow_lead(e, w, goal);
    }
}

/// `dropPreservedEquipment`: what a mob picked up or was given is never lost.
pub fn drop_kept(e: &mut Entity, w: &mut World) {
    if !matches!(e.body, Body::Mob(_)) {
        return;
    }
    for g in Gear::ALL {
        if e.m().drops[g as usize] > 1.0
            && let Some(s) = e.gear_mut(g).map(Stack::take).filter(|s| !s.is_empty())
        {
            w.spawn_item(e.pos, s);
        }
    }
}

pub fn drop_leash(e: &mut Entity, w: &mut World, drops: bool) {
    if e.m().leash.take().is_some() {
        e.tell(w, leash_packet(e.id, None));
        if drops && w.env.rules.entity_drops {
            w.spawn_item(e.pos, Stack::new(item::LEAD, 1));
        }
    }
}

/// Cuts every lead that ends here.
pub fn snip(t: &mut Entity, w: &mut World, by: Option<&Entity>) -> bool {
    let me = t.id;
    let c = t.pos;
    let area = grow([c[0], c[1], c[2], c[0], c[1], c[2]], 32.0);
    let tied = w.entities.find(&area, |o| of(o).is_some_and(|m| m.leash == Some(me)));
    if t.m().leash.is_none() && tied.is_empty() {
        return false;
    }
    drop_leash(t, w, true);
    for id in tied {
        w.with_entity(id, |w, o| drop_leash(o, w, true));
    }
    w.notice_at(vs_data::ids::game_event::SHEAR, t.pos, by.unwrap_or(t), None);
    let from = by.map_or(t.sound_source(), |_| Source::Players);
    w.sound_at(None, t.block().center(), sound::ITEM_SHEARS_SNIP, from, 1.0, 1.0);
    true
}

/// `Mob.attemptToShearEquipment`: takes off a saddle or animal armour.
fn strip(t: &mut Entity, e: &mut Entity, w: &mut World) -> bool {
    let may = if t.kind == entity::WOLF { t.m().owner == Some(e.uuid) } else { t.riders.is_empty() };
    if !may {
        return false;
    }
    let off = [Gear::Hand, Gear::OffHand, Gear::Feet, Gear::Legs, Gear::Chest, Gear::Head, Gear::Body, Gear::Saddle].into_iter().find(|g| {
        let s = t.gear(*g);
        let free = !s.is_empty() && s.info().components["minecraft:equippable"]["can_be_sheared"] == true;
        free && (e.creative() || s.enchantment(Some(super::living::ENCHANTS.binding)) == 0)
    });
    let Some(s) = off.and_then(|g| t.gear_mut(g)).map(Stack::take) else { return false };
    let snd = s.info().components["minecraft:equippable"]["shearing_sound"].as_str().and_then(vs_data::sound_id).unwrap_or(sound::ITEM_SADDLE_UNEQUIP);
    w.notice_at(vs_data::ids::game_event::SHEAR, t.pos, e, None);
    w.feat(e.id, Feat::Sheared(Snap::of(t), s.item));
    w.spawn_item(vehicle::seat(t, e), s);
    t.sound(w, snd, 1.0, 1.0);
    true
}

/// Brushes a scute off an armadillo. Also used by dispensers.
pub fn brushed(t: &mut Entity, w: &mut World, tool: &Stack) -> bool {
    if t.is_baby() {
        return false;
    }
    let case = Case { pos: t.block(), tool: Some(tool), this: Some(t.describe(w)), ..Case::default() };
    for s in w.loot("brush/armadillo", &case) {
        w.spawn_item(t.pos, s);
    }
    t.sound(w, sound::ENTITY_ARMADILLO_BRUSH, 1.0, 1.0);
    w.notice_at(vs_data::ids::game_event::ENTITY_INTERACT, t.pos, t, None);
    true
}

// ---- players and mobs ----

fn use_up(e: &mut Entity, off: bool) {
    if !e.creative() {
        e.p().inv.hand_mut(off).shrink(1);
    }
}

fn is_food(t: &Entity, it: &Stack) -> bool {
    t.info().mob.as_ref().is_some_and(|m| m.food.contains(&it.item))
}

fn eats(t: &mut Entity, w: &mut World) {
    let snd = match t.kind {
        entity::HORSE | entity::SKELETON_HORSE | entity::ZOMBIE_HORSE => sound::ENTITY_HORSE_EAT,
        entity::DONKEY => sound::ENTITY_DONKEY_EAT,
        entity::MULE => sound::ENTITY_MULE_EAT,
        entity::LLAMA | entity::TRADER_LLAMA => sound::ENTITY_LLAMA_EAT,
        entity::CAT => sound::ENTITY_CAT_EAT,
        entity::PARROT => sound::ENTITY_PARROT_EAT,
        entity::FROG => sound::ENTITY_FROG_EAT,
        entity::AXOLOTL => return,
        _ => sound::ENTITY_GENERIC_EAT,
    };
    let pitch = 1.0 + (t.rng.next_float() - t.rng.next_float()) * 0.2;
    if snd != sound::ENTITY_GENERIC_EAT {
        t.sound(w, snd, 1.0, pitch);
    }
}

pub fn fall_in_love(t: &mut Entity, w: &World, by: Option<i32>) {
    t.m().love = 600;
    t.m().lover = by;
    let _ = w;
}

/// Feeding: love for adults, growth for the young.
fn feed(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool) -> Did {
    let it = e.p().inv.hand(off).clone();
    if !is_food(t, &it) || !t.m().brain.animal && !t.m().brain.ageable {
        return Did::Pass;
    }
    if t.kind == entity::HOGLIN {
        t.m().mark(bit::STAYS, true);
    }
    if t.m().age == 0 && t.m().love <= 0 && t.m().brain.animal {
        use_up(e, off);
        fall_in_love(t, w, Some(e.id));
        t.event(w, 18);
        eats(t, w);
        return Did::Told;
    }
    if t.m().age < 0 && !t.has_bit(bit::AGE_LOCKED) {
        use_up(e, off);
        let by = (-t.m().age / 20) / 10 * 20;
        t.m().age = (t.m().age + by.max(1)).min(0);
        if t.m().age == 0 {
            t.resize();
        }
        let at = [t.pos[0], t.pos[1] + t.height as f64 * 0.5, t.pos[2]];
        w.particles(vs_data::ids::particle::HAPPY_VILLAGER, at, 4, [0.3; 3], 0.0);
        eats(t, w);
        return Did::Done;
    }
    Did::Pass
}

fn adopt(t: &mut Entity, e: &Entity, w: &mut World) {
    w.feat(e.id, Feat::Tamed(Snap::of(t)));
    let m = t.m();
    m.owner = Some(e.uuid);
    m.mark(bit::TAME, true);
    m.target = None;
    m.brain.stop();
    let health = match t.kind {
        entity::WOLF => Some(40.0),
        _ => None,
    };
    if let (Some(h), Some(l)) = (health, &mut t.living) {
        l.set_base(&[(attr::MAX_HEALTH, h)]);
        l.health = h as f32;
    }
}

fn shear(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool, table: &str, snd: u16) -> Did {
    w.sound_at(None, t.pos, snd, Source::Players, 1.0, 1.0);
    let tool = e.p().inv.hand(off).clone();
    w.notice_at(vs_data::ids::game_event::SHEAR, t.pos, e, None);
    shear_off(t, w, table, &tool);
    e.wear_down(w, if off { Gear::OffHand } else { Gear::Hand }, 1);
    Did::Told
}

/// Drops what shears take off, and changes the mob. Also used by dispensers.
pub fn shear_off(t: &mut Entity, w: &mut World, table: &str, tool: &Stack) {
    let colour = crate::menu::COLOURS[t.m().colour as usize & 15];
    let table = if t.kind == entity::SHEEP { format!("shearing/sheep/{colour}") } else { table.to_string() };
    let case = Case { pos: t.block(), tool: Some(tool), this: Some(t.describe(w)), ..Case::default() };
    let up = if t.kind == entity::SNOW_GOLEM { t.eye as f64 } else { 1.0 };
    for s in w.loot(&table, &case) {
        for _ in 0..s.count {
            let v = [
                w.rng.next_double() * 0.2 - 0.1 + (t.spread() * 0.1) as f64,
                0.2 + (t.rng.next_float() * 0.05) as f64,
                w.rng.next_double() * 0.2 - 0.1 + (t.spread() * 0.1) as f64,
            ];
            w.throw_item(add(t.pos, [0.0, up, 0.0]), v, s.with_count(1));
        }
    }
    if t.kind == entity::MOOSHROOM {
        w.particles(vs_data::ids::particle::EXPLOSION, add(t.pos, [0.0, 0.7, 0.0]), 1, [0.0; 3], 0.0);
        turn_into(t, w, entity::COW);
    } else {
        t.m().mark(bit::SHEARED, true);
    }
}

/// What shears take from this mob now: loot table and sound.
pub fn shearable(t: &Entity) -> Option<(&'static str, u16)> {
    let m = of(t)?;
    if m.age < 0 || t.is_dead() || m.is(bit::SHEARED) {
        return None;
    }
    match t.kind {
        entity::SHEEP => Some(("", sound::ENTITY_SHEEP_SHEAR)),
        entity::MOOSHROOM => Some((if m.look == 1 { "shearing/mooshroom/brown" } else { "shearing/mooshroom/red" }, sound::ENTITY_MOOSHROOM_SHEAR)),
        entity::SNOW_GOLEM => Some(("shearing/snow_golem", sound::ENTITY_SNOW_GOLEM_SHEAR)),
        entity::BOGGED => Some(("shearing/bogged", sound::ENTITY_BOGGED_SHEAR)),
        _ => None,
    }
}

/// `Mob.interact`: a player right-clicks a mob.
pub fn used(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool, at: V3) -> Did {
    use entity::*;
    if t.is_dead() {
        return Did::Pass;
    }
    if t.kind == ARMOR_STAND {
        return dress(t, e, w, off, at);
    }
    let it = e.p().inv.hand(off).clone();
    let mine = t.m().owner == Some(e.uuid);
    if it.is(item::NAME_TAG) && item_on(t, e, w, off, &it).worked() {
        return Did::Done;
    }
    if it.info().kind == vs_data::ids::ItemKind::SpawnEggItem {
        return egg_on(t, e, w, off, &it);
    }
    if it.is(item::SHEARS) && (snip(t, w, Some(e)) || !e.flags.sneaking && strip(t, e, w)) {
        e.wear_down(w, if off { Gear::OffHand } else { Gear::Hand }, 1);
        return Did::Done;
    }
    if t.m().leash == Some(e.id) {
        drop_leash(t, w, !e.creative());
        t.sound(w, sound::ITEM_LEAD_UNTIED, 1.0, 1.0);
        return Did::Done;
    }
    if it.is(item::LEAD) && t.m().leash.is_none() && can_be_led(t) {
        use_up(e, off);
        t.m().leash = Some(e.id);
        w.dismount(t);
        let holder = Some(e.id);
        t.tell(w, leash_packet(t.id, holder));
        // The player's own client needs to know as well.
        e.p().send(&leash_packet(t.id, holder));
        t.sound(w, sound::ITEM_LEAD_TIED, 1.0, 1.0);
        return Did::Done;
    }
    if it.is(item::SHEARS)
        && let Some((table, snd)) = shearable(t)
    {
        return shear(t, e, w, off, table, snd);
    }
    let baby = t.m().age < 0;
    match t.kind {
        COW | MOOSHROOM | GOAT if it.is(item::BUCKET) && !baby => {
            let snd = if t.kind == GOAT { if t.m().look == 1 { sound::ENTITY_GOAT_SCREAMING_MILK } else { sound::ENTITY_GOAT_MILK } } else { sound::ENTITY_COW_MILK };
            e.sound(w, snd, 1.0, 1.0);
            fill(e, w, off, Stack::new(item::MILK_BUCKET, 1), true);
            return Did::Done;
        }
        MOOSHROOM if it.is(item::BOWL) && !baby => {
            fill(e, w, off, Stack::new(item::MUSHROOM_STEW, 1), false);
            t.sound(w, sound::ENTITY_MOOSHROOM_MILK, 1.0, 1.0);
            return Did::Done;
        }
        ALLAY => {
            if super::ai::wild::used_allay(t, w, e.uuid, &it).is_some() {
                use_up(e, off);
                return Did::Done;
            }
            if off || !it.is_empty() || t.gear(Gear::Hand).is_empty() {
                return Did::Pass;
            }
            hand_back(t, e, w);
            for s in t.m().items.take().into_iter().flatten().filter(|s| !s.is_empty()) {
                w.spawn_item(t.pos, s);
            }
            if let Some(a) = super::ai::wild::of_mut(t) {
                a.likes = None;
            }
            t.sound(w, sound::ENTITY_ALLAY_ITEM_TAKEN, 2.0, 1.0);
            return Did::Done;
        }
        ARMADILLO => {
            if it.is(item::BRUSH) && brushed(t, w, &it) {
                e.wear_down(w, if off { Gear::OffHand } else { Gear::Hand }, 16);
                return Did::Done;
            }
            if super::ai::wild::rolled_up(t) {
                return Did::Fail;
            }
        }
        COPPER_GOLEM => return golem_used(t, e, w, off, &it),
        DOLPHIN if it.tag(ItemTag::Fishes) => {
            t.sound(w, sound::ENTITY_DOLPHIN_EAT, 1.0, 1.0);
            use_up(e, off);
            if baby {
                let left = t.m().age;
                t.m().age = (left + (-left / 200).max(1) * 20).min(0);
            } else {
                t.m().mark(bit::BUSY, true);
            }
            return Did::Done;
        }
        CREEPER if it.tag(ItemTag::CreeperIgniters) => {
            let fire = it.is(item::FIRE_CHARGE);
            let pitch = t.rng.next_float() * 0.4 + 0.8;
            t.sound(w, if fire { sound::ITEM_FIRECHARGE_USE } else { sound::ITEM_FLINTANDSTEEL_USE }, 1.0, pitch);
            t.m().mark(bit::LIT, true);
            if it.max_damage() > 0 {
                e.wear_down(w, if off { Gear::OffHand } else { Gear::Hand }, 1);
            } else {
                use_up(e, off);
            }
            return Did::Done;
        }
        IRON_GOLEM => {
            let (now, most) = (t.living.as_ref().map_or(0.0, |l| l.health), t.attr(attr::MAX_HEALTH) as f32);
            if !it.is(item::IRON_INGOT) || now >= most {
                return Did::Pass;
            }
            t.heal(25.0);
            let pitch = 1.0 + t.spread() * 0.2;
            t.sound(w, sound::ENTITY_IRON_GOLEM_REPAIR, 1.0, pitch);
            use_up(e, off);
            return Did::Done;
        }
        PIGLIN => {
            if !super::ai::nether::takes(t, w, &it) {
                return Did::Pass;
            }
            use_up(e, off);
            super::ai::nether::admire(t, w, it.with_count(1));
            return Did::Done;
        }
        SNOW_GOLEM => return Did::Pass,
        VILLAGER | WANDERING_TRADER => return super::trade::used(t, e, w),
        ZOMBIE_VILLAGER if it.is(item::GOLDEN_APPLE) => {
            if t.effect(effect::WEAKNESS).is_none() {
                return Did::Quiet;
            }
            use_up(e, off);
            let n = t.rng.next_int_bounded(2401) + 3600;
            t.m().clock = n;
            t.m().owner = Some(e.uuid);
            t.remove_effect(effect::WEAKNESS);
            // Mojang means to go by the difficulty, but always ends up at the lowest level.
            t.add_effect(w, effect::STRENGTH, n, 0);
            t.event(w, 16);
            return Did::Told;
        }
        WOLF | CAT => return pet(t, e, w, off, &it, mine),
        PARROT => {
            if !t.has_bit(bit::TAME) && it.tag(ItemTag::ParrotFood) {
                use_up(e, off);
                eats(t, w);
                let yes = t.rng.next_int_bounded(10) == 0;
                if yes {
                    adopt(t, e, w);
                }
                t.event(w, if yes { 7 } else { 6 });
                return Did::Done;
            }
            if it.tag(ItemTag::ParrotPoisonousFood) {
                use_up(e, off);
                t.add_effect(w, effect::POISON, 900, 0);
                t.hurt(w, Harm::from(damage::PLAYER_ATTACK, e), f32::MAX);
                return Did::Done;
            }
            if mine && t.on_ground {
                let s = &mut t.m().sitting;
                *s = !*s;
                return Did::Done;
            }
        }
        HORSE | DONKEY | MULE | LLAMA | TRADER_LLAMA | SKELETON_HORSE | ZOMBIE_HORSE | CAMEL | CAMEL_HUSK => return horse(t, e, w, off, &it),
        NAUTILUS | ZOMBIE_NAUTILUS if !baby && e.flags.sneaking && t.has_bit(bit::TAME) => {
            e.p().wants_cart = Some(t.id);
            return Did::Done;
        }
        PIG | STRIDER | HAPPY_GHAST | NAUTILUS => {
            let ready = !t.gear(Gear::Saddle).is_empty() || !t.gear(Gear::Body).is_empty() && t.kind == HAPPY_GHAST;
            if !is_food(t, &it) && ready && !e.flags.sneaking && !baby {
                return if w.mount(e, t) { Did::Done } else { Did::Pass };
            }
        }
        SULFUR_CUBE if baby && it.tag(ItemTag::SulfurCubeFood) && !t.has_bit(bit::AGE_LOCKED) => {
            use_up(e, off);
            let by = (-t.m().age / 20) / 10 * 20;
            t.m().age = (t.m().age + by.max(1)).min(0);
            if t.m().age == 0 {
                set_size(t, 2);
            }
            let at = [t.pos[0], t.pos[1] + t.height as f64 * 0.5, t.pos[2]];
            w.particles(vs_data::ids::particle::HAPPY_VILLAGER, at, 4, [0.3; 3], 0.0);
            t.sound(w, sound::ENTITY_SMALL_SULFUR_CUBE_EAT, 1.0, 1.0);
            return Did::Done;
        }
        SULFUR_CUBE if !baby && super::ai::sulfur::primed(t) => return Did::Pass,
        SULFUR_CUBE if !baby && super::ai::sulfur::stuff(t).is_some_and(|s| s.explodes) && (it.is(item::FLINT_AND_STEEL) || it.is(item::FIRE_CHARGE)) => {
            if !super::ai::sulfur::prime(t, w, false) {
                return Did::Pass;
            }
            if it.max_damage() > 0 {
                e.wear_down(w, if off { Gear::OffHand } else { Gear::Hand }, 1);
            } else {
                use_up(e, off);
            }
            return Did::Told;
        }
        SULFUR_CUBE if !baby && it.is(item::SHEARS) && super::ai::sulfur::full(t) => {
            let s = super::ai::sulfur::emptied(t, w);
            w.notice_at(vs_data::ids::game_event::SHEAR, t.pos, e, None);
            w.feat(e.id, Feat::Sheared(Snap::of(t), s.item));
            e.wear_down(w, if off { Gear::OffHand } else { Gear::Hand }, 1);
            return Did::Done;
        }
        SULFUR_CUBE if !baby && super::ai::sulfur::edible(&it) => {
            if !super::ai::sulfur::swallow(t, w, &it) {
                return Did::Pass;
            }
            use_up(e, off);
            w.notice_at(vs_data::ids::game_event::ENTITY_INTERACT, t.pos, t, None);
            return Did::Told;
        }
        COD | SALMON | TROPICAL_FISH | PUFFERFISH | AXOLOTL | TADPOLE | SULFUR_CUBE if it.is(if t.kind == SULFUR_CUBE { item::BUCKET } else { item::WATER_BUCKET }) => {
            let name = format!("{}_bucket", t.info().name.trim_start_matches("minecraft:"));
            if let Some(i) = data().item_id(&name) {
                let snd = match t.kind {
                    AXOLOTL => sound::ITEM_BUCKET_FILL_AXOLOTL,
                    TADPOLE => sound::ITEM_BUCKET_FILL_TADPOLE,
                    SULFUR_CUBE => sound::ITEM_BUCKET_FILL_SULFUR_CUBE,
                    _ => sound::ITEM_BUCKET_FILL_FISH,
                };
                t.sound(w, snd, 1.0, 1.0);
                let mut b = Stack::new(i, 1);
                b.set_name(t.name.as_ref());
                into_bucket(t, &mut b);
                drop_leash(t, w, true);
                w.feat(e.id, Feat::Filled(i));
                fill(e, w, off, b, false);
                t.removed = true;
                return Did::Done;
            }
        }
        PANDA => return super::ai::habits::panda_meets(t, e, w, off, feed),
        _ => {}
    }
    feed(t, e, w, off)
}

fn can_be_led(t: &Entity) -> bool {
    let m = t.info().category == "monster" || matches!(t.kind, entity::VILLAGER | entity::WANDERING_TRADER | entity::BAT | entity::TURTLE | entity::PANDA);
    !m || super::ai::sulfur::full(t)
}

fn egg_on(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool, it: &Stack) -> Did {
    if it.info().entity != Some(t.kind) || t.info().mob.as_ref().is_none_or(|m| m.baby.is_none()) {
        return Did::Pass;
    }
    let mut b = make(w, t.kind, t.pos, t.yaw);
    settle(&mut b, w, Why::Bred);
    inherit(&mut b, t, t.m_ref(), w);
    if b.kind == entity::FOX {
        super::ai::habits::befriend(&mut b, [e.uuid].into_iter());
    } else if b.kind == entity::PANDA {
        super::ai::habits::take_after(&mut b);
    }
    b.m().age = -24000;
    b.name = it.custom_name();
    b.resize();
    w.add_entity(b);
    use_up(e, off);
    Did::Told
}

/// Wolves and cats.
fn pet(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool, it: &Stack, mine: bool) -> Did {
    let wolf = t.kind == entity::WOLF;
    let hurt = t.living.as_ref().is_some_and(|l| (l.health as f64) < t.attr(attr::MAX_HEALTH));
    if t.has_bit(bit::TAME) {
        if is_food(t, it) && hurt && (wolf || mine) {
            let n = it.info().food.as_ref().map_or(1.0, |f| f.nutrition as f32);
            use_up(e, off);
            t.heal(if wolf { 2.0 * n } else { n });
            eats(t, w);
            return Did::Done;
        }
        if mine && let Some(c) = crate::menu::dye_of(it) {
            if c == t.m().colour {
                return Did::Pass;
            }
            t.m().colour = c;
            use_up(e, off);
            return Did::Done;
        }
        if wolf && mine && it.is(item::WOLF_ARMOR) && t.gear(Gear::Body).is_empty() && !t.is_baby() {
            wear_one(t, Gear::Body, it.item);
            if let Some(s) = t.gear_mut(Gear::Body) {
                *s = it.with_count(1);
            }
            use_up(e, off);
            t.sound(w, sound::ITEM_ARMOR_EQUIP_WOLF, 1.0, 1.0);
            return Did::Done;
        }
        if wolf && mine && t.m().sitting && it.is(item::ARMADILLO_SCUTE) && t.gear(Gear::Body).damage() > 0 {
            e.p().inv.hand_mut(off).shrink(1);
            t.sound(w, sound::ITEM_WOLF_ARMOR_REPAIR, 1.0, 1.0);
            if let Some(s) = t.gear_mut(Gear::Body) {
                let unit = (s.max_damage() as f32 * 0.125) as i32;
                s.set_damage((s.damage() - unit).max(0));
            }
            return Did::Done;
        }
        let d = feed(t, e, w, off);
        if !d.worked() && mine {
            let m = t.m();
            m.sitting = !m.sitting;
            m.target = None;
            m.brain.stop();
            if let Some(l) = &mut t.living {
                l.jumping = false;
            }
            return Did::Done;
        }
        return d;
    }
    let bait = if wolf { it.is(item::BONE) && t.m().anger == 0 } else { is_food(t, it) };
    if !bait {
        return feed(t, e, w, off);
    }
    use_up(e, off);
    let yes = t.rng.next_int_bounded(3) == 0;
    if yes {
        adopt(t, e, w);
        t.m().sitting = true;
    }
    t.m().mark(bit::STAYS, true);
    t.event(w, if yes { 7 } else { 6 });
    Did::Told
}

/// Horses and their kin.
fn horse(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool, it: &Stack) -> Did {
    let (tame, baby) = (t.has_bit(bit::TAME) || matches!(t.kind, entity::SKELETON_HORSE | entity::ZOMBIE_HORSE | entity::CAMEL | entity::CAMEL_HUSK), t.is_baby());
    let llama = matches!(t.kind, entity::LLAMA | entity::TRADER_LLAMA);
    if tame && !baby && e.flags.sneaking && t.riders.is_empty() {
        // The screen looks the animal up in the world, where it is again after this packet.
        e.p().wants_cart = Some(t.id);
        return Did::Done;
    }
    if !it.is_empty() && t.riders.is_empty() {
        if is_food(t, it) {
            let (heal, age, temper) = match it.item {
                item::WHEAT if llama => (2.0, 10, 3),
                item::HAY_BLOCK if llama => (10.0, 90, 6),
                item::WHEAT => (2.0, 20, 3),
                item::SUGAR => (1.0, 30, 3),
                item::HAY_BLOCK => (20.0, 180, 0),
                item::APPLE | item::CARROT => (3.0, 60, 3),
                item::RED_MUSHROOM => (3.0, 0, 3),
                item::GOLDEN_CARROT => (4.0, 60, 5),
                item::GOLDEN_APPLE | item::ENCHANTED_GOLDEN_APPLE => (10.0, 240, 10),
                _ => (2.0, 10, 0),
            };
            let love = matches!(it.item, item::GOLDEN_CARROT | item::GOLDEN_APPLE | item::ENCHANTED_GOLDEN_APPLE) || llama && it.is(item::HAY_BLOCK);
            let mut used = false;
            if love && tame && t.m().age == 0 && t.m().love <= 0 {
                fall_in_love(t, w, Some(e.id));
                t.event(w, 18);
                used = true;
            }
            if t.living.as_ref().is_some_and(|l| (l.health as f64) < t.attr(attr::MAX_HEALTH)) {
                t.heal(heal);
                used = true;
            }
            if baby && age > 0 {
                t.m().age = (t.m().age + age * 20).min(0);
                t.resize();
                used = true;
            }
            let most = if llama { 30 } else { 100 };
            if temper > 0 && (used || !tame) && t.m().temper < most {
                t.m().temper = (t.m().temper + temper).clamp(0, most);
                used = true;
            }
            if !used {
                return Did::Pass;
            }
            eats(t, w);
            if !llama {
                w.notice_at(vs_data::ids::game_event::EAT, t.pos, t, None);
            }
            use_up(e, off);
            return Did::Told;
        }
        if !tame {
            // Rears up and complains.
            super::ai::rear(t);
            let snd = match t.kind {
                entity::DONKEY => sound::ENTITY_DONKEY_ANGRY,
                entity::MULE => sound::ENTITY_MULE_ANGRY,
                entity::LLAMA | entity::TRADER_LLAMA => sound::ENTITY_LLAMA_ANGRY,
                _ => sound::ENTITY_HORSE_ANGRY,
            };
            t.sound(w, snd, 1.0, 1.0);
            return Did::Done;
        }
        if matches!(t.kind, entity::DONKEY | entity::MULE | entity::LLAMA | entity::TRADER_LLAMA) && it.is(item::CHEST) && !t.has_bit(bit::CHEST) {
            t.m().mark(bit::CHEST, true);
            let n = if llama { 3 * t.m().size as usize } else { 15 };
            t.m().items = Some(vec![Stack::EMPTY; n]);
            let pitch = 1.0 + t.spread() * 0.2;
            t.sound(w, sound::ENTITY_DONKEY_CHEST, 1.0, pitch);
            use_up(e, off);
            return Did::Done;
        }
        if equip(t, e, w, off, it) {
            return Did::Done;
        }
    }
    if baby || !t.riders.is_empty() {
        return feed(t, e, w, off);
    }
    t.m().bits &= !(bit::EATING | bit::REARING);
    (e.yaw, e.pitch) = (t.yaw, t.pitch);
    if w.mount(e, t) { Did::Done } else { Did::Pass }
}

/// Whether players may look at what the animal wears and carries.
pub fn has_screen(t: &Entity) -> bool {
    use entity::*;
    match t.kind {
        SKELETON_HORSE | ZOMBIE_HORSE | CAMEL | CAMEL_HUSK => true,
        HORSE | DONKEY | MULE | LLAMA | TRADER_LLAMA | NAUTILUS | ZOMBIE_NAUTILUS => t.has_bit(bit::TAME),
        _ => false,
    }
}

/// Where the animal wears an item of this kind.
pub fn worn_at(t: &Entity, it: &Stack) -> Option<Gear> {
    let part = &it.info().components["minecraft:equippable"];
    let slot = match part["slot"].as_str() {
        Some("saddle") => Gear::Saddle,
        Some("body") => Gear::Body,
        _ => return None,
    };
    let name = t.info().name.trim_start_matches("minecraft:");
    let fits = match &part["allowed_entities"] {
        serde_json::Value::String(s) => match s.strip_prefix('#') {
            Some(tag) => data().tagged("entity_type", tag.trim_start_matches("minecraft:")).contains(&t.kind),
            None => s.trim_start_matches("minecraft:") == name,
        },
        serde_json::Value::Array(a) => a.iter().filter_map(|v| v.as_str()).any(|s| s.trim_start_matches("minecraft:") == name),
        _ => true,
    };
    fits.then_some(slot)
}

/// Somebody puts a saddle or armour on it in its screen.
pub fn saddled(w: &mut World, id: i32, it: &Stack) {
    let snd = it.info().components["minecraft:equippable"]["equip_sound"].as_str().and_then(vs_data::sound_id).unwrap_or(sound::ITEM_ARMOR_EQUIP_GENERIC);
    w.with_entity(id, |w, t| {
        t.m().mark(bit::STAYS, true);
        t.sound(w, snd, 1.0, 1.0);
    });
}

/// Puts a saddle or animal armour on.
fn equip(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool, it: &Stack) -> bool {
    use entity::*;
    let Some(slot) = worn_at(t, it) else { return false };
    let part = &it.info().components["minecraft:equippable"];
    let tameable = matches!(t.kind, HORSE | DONKEY | MULE | LLAMA | TRADER_LLAMA);
    if !t.gear(slot).is_empty() || t.is_baby() || tameable && !t.has_bit(bit::TAME) {
        return false;
    }
    if let Some(s) = t.gear_mut(slot) {
        *s = it.with_count(1);
    }
    t.m().mark(bit::STAYS, true);
    let snd = part["equip_sound"].as_str().and_then(vs_data::sound_id).unwrap_or(sound::ENTITY_HORSE_SADDLE);
    t.sound(w, snd, 1.0, 1.0);
    use_up(e, off);
    true
}

/// An item with an effect on whatever it is used on.
pub fn item_on(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool, it: &Stack) -> Did {
    if it.is(item::NAME_TAG) {
        let Some(n) = it.custom_name() else { return Did::Pass };
        if t.player().is_some() || t.kind == entity::ENDER_DRAGON {
            return Did::Pass;
        }
        t.name = Some(n);
        if let Some(m) = of_mut(t) {
            m.mark(bit::STAYS, true);
        }
        use_up(e, off);
        return Did::Done;
    }
    if t.kind == entity::SHEEP
        && !t.has_bit(bit::SHEARED)
        && let Some(c) = crate::menu::dye_of(it)
        && c != t.m().colour
    {
        t.sound(w, sound::ITEM_DYE_USE, 1.0, 1.0);
        t.m().colour = c;
        use_up(e, off);
        return Did::Done;
    }
    if of(t).is_some() && t.kind != entity::ARMOR_STAND && equip(t, e, w, off, it) {
        return Did::Done;
    }
    Did::Pass
}

/// Swaps what an armour stand wears with what a player holds.
fn dress(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool, at: V3) -> Did {
    if e.is_spectator() {
        return Did::Done;
    }
    let held = e.p().inv.hand(off).clone();
    if held.is(item::NAME_TAG) {
        return Did::Pass;
    }
    let small = t.has_bit(bit::SMALL);
    let f = if small { 2.0 } else { 1.0 };
    let y = at[1] * f;
    let worn = |g: Gear| !t.gear(g).is_empty();
    let clicked = if (0.1..0.1 + if small { 0.8 } else { 0.45 }).contains(&y) && worn(Gear::Feet) {
        Gear::Feet
    } else if (0.9 + if small { 0.3 } else { 0.0 }..0.9 + if small { 1.0 } else { 0.7 }).contains(&y) && worn(Gear::Chest) {
        Gear::Chest
    } else if (0.4..0.4 + if small { 1.0 } else { 0.8 }).contains(&y) && worn(Gear::Legs) {
        Gear::Legs
    } else if y >= 1.6 && worn(Gear::Head) {
        Gear::Head
    } else if !worn(Gear::Hand) && worn(Gear::OffHand) {
        Gear::OffHand
    } else {
        Gear::Hand
    };
    let arms = t.has_bit(bit::ARMS);
    let g = if held.is_empty() { clicked } else { crate::menu::gear_of(&held).unwrap_or(Gear::Hand) };
    if matches!(g, Gear::Hand | Gear::OffHand) && !arms || held.is_empty() && t.gear(g).is_empty() {
        return Did::Pass;
    }
    let old = t.gear(g).clone();
    if e.creative() && old.is_empty() && !held.is_empty() {
        if let Some(s) = t.gear_mut(g) {
            *s = held.with_count(1);
        }
    } else if held.count > 1 {
        if !old.is_empty() {
            return Did::Pass;
        }
        if let Some(s) = t.gear_mut(g) {
            *s = held.with_count(1);
        }
        e.p().inv.hand_mut(off).shrink(1);
    } else {
        if let Some(s) = t.gear_mut(g) {
            *s = held;
        }
        *e.p().inv.hand_mut(off) = old;
    }
    t.sound(w, sound::ITEM_ARMOR_EQUIP_GENERIC, 1.0, 1.0);
    Did::Done
}

/// Armour stands break in their own way.
pub fn hurt_stand(e: &mut Entity, w: &mut World, by: Harm) -> bool {
    let is = |t| data().damage_tag(t, by.kind);
    let creative = by.foe(w).is_some_and(|f| f.creative);
    if is(DamageTag::IsExplosion) || by.kind == damage::OUT_OF_WORLD {
        break_stand(e, w, false);
        return true;
    }
    if is(DamageTag::IsFire) {
        let l = e.living.as_mut();
        if let Some(l) = l {
            l.health -= if by.kind == damage::IN_FIRE { 0.15 } else { 4.0 };
            if l.health <= 0.5 {
                break_stand(e, w, false);
            }
        }
        return true;
    }
    let punched = by.foe(w).is_some_and(|f| f.player) || is(DamageTag::IsProjectile);
    if !punched {
        return false;
    }
    if creative {
        e.sound(w, sound::ENTITY_ARMOR_STAND_BREAK, 1.0, 1.0);
        w.notice_from(vs_data::ids::game_event::ENTITY_DIE, e.pos, by.by);
        e.removed = true;
        return true;
    }
    let now = w.env.game_time;
    if now - e.m().anger > 5 && !is(DamageTag::IsProjectile) {
        e.event(w, 32);
        w.notice_from(vs_data::ids::game_event::ENTITY_DAMAGE, e.pos, by.by);
        e.m().anger = now;
    } else {
        break_stand(e, w, true);
        w.notice_from(vs_data::ids::game_event::ENTITY_DIE, e.pos, by.by);
    }
    true
}

fn break_stand(e: &mut Entity, w: &mut World, whole: bool) {
    let p = e.block();
    if whole {
        let mut s = Stack::new(item::ARMOR_STAND, 1);
        s.set_name(e.name.as_ref());
        w.pop_item(p, s);
    }
    e.sound(w, sound::ENTITY_ARMOR_STAND_BREAK, 1.0, 1.0);
    for g in Gear::ALL {
        if let Some(s) = e.gear_mut(g) {
            let s = s.take();
            if !s.is_empty() {
                w.pop_item(p.rel(Dir::Up), s);
            }
        }
    }
    e.removed = true;
}

// ---- breeding ----

impl Entity {
    /// A copy of what a child takes from its parent.
    pub fn m_ref(&self) -> Traits {
        let m = of(self);
        Traits {
            kind: self.kind,
            look: m.map_or(0, |m| m.look),
            look2: m.map_or(0, |m| m.look2),
            colour: m.map_or(0, |m| m.colour),
            size: m.map_or(0, |m| m.size),
            base: [attr::MAX_HEALTH, attr::MOVEMENT_SPEED, attr::JUMP_STRENGTH].map(|a| self.living.as_ref().map_or(0.0, |l| l.base(a))),
        }
    }
}

/// What children take from their parents.
#[derive(Clone, Copy)]
pub struct Traits {
    pub kind: u16,
    look: i32,
    look2: i32,
    colour: u8,
    size: i32,
    base: [f64; 3],
}

/// `getBreedOffspring`: `a` is one parent, `b` the traits of the other.
fn inherit(child: &mut Entity, a: &Entity, b: Traits, w: &mut World) {
    use entity::*;
    let a_t = a.m_ref();
    let one = |w: &mut World, x: i32, y: i32| if w.rng.next_bool() { x } else { y };
    match child.kind {
        SHEEP => child.m().colour = blend(w, a_t.colour, b.colour),
        HORSE => {
            let n = pick(w, 9);
            let look = if n < 4 { a_t.look } else if n < 8 { b.look } else { pick(w, 7) };
            let n = pick(w, 5);
            let marks = if n < 2 { a_t.look2 } else if n < 4 { b.look2 } else { pick(w, 5) };
            child.m().look = look;
            child.m().look2 = marks;
        }
        RABBIT => {
            let own = child.m().look;
            child.m().look = if pick(w, 20) != 0 { one(w, a_t.look, b.look) } else { own };
        }
        AXOLOTL => child.m().look = if pick(w, 1200) == 0 { 4 } else { one(w, a_t.look, b.look) },
        MOOSHROOM => {
            let look = one(w, a_t.look, b.look);
            child.m().look = if a_t.look == b.look && pick(w, 1024) == 0 { 1 - a_t.look } else { look };
        }
        LLAMA | TRADER_LLAMA => {
            let most = a_t.size.max(b.size);
            let extra = (w.rng.next_float() < 0.03) as i32;
            child.m().size = (pick(w, most.max(1)) + 1 + extra).min(5);
            child.m().look = one(w, a_t.look, b.look);
        }
        PANDA => {
            let (x, y) = if w.rng.next_bool() { (a_t, b) } else { (b, a_t) };
            // Now and then a gene is a new one, which the young one already has.
            let fresh = (child.m().look, child.m().look2);
            let (main, hidden) = (one(w, x.look, x.look2), one(w, y.look, y.look2));
            child.m().look = if pick(w, 32) == 0 { fresh.0 } else { main };
            child.m().look2 = if pick(w, 32) == 0 { fresh.1 } else { hidden };
        }
        _ => child.m().look = one(w, a_t.look, b.look),
    }
    if matches!(child.kind, HORSE | DONKEY | MULE | LLAMA | TRADER_LLAMA) {
        let range = [(attr::MAX_HEALTH, 15.0, 30.0), (attr::MOVEMENT_SPEED, 0.1125, 0.3375), (attr::JUMP_STRENGTH, 0.4, 1.0)];
        let mut base = Vec::new();
        for (i, (id, low, high)) in range.into_iter().enumerate() {
            let (x, y) = (a_t.base[i].clamp(low, high), b.base[i].clamp(low, high));
            let wide = (x - y).abs() + 0.3 * (high - low);
            let n = (w.rng.next_double() + w.rng.next_double() + w.rng.next_double()) / 3.0 - 0.5;
            let mut v = (x + y) / 2.0 + wide * n;
            if v > high {
                v = high - (v - high);
            } else if v < low {
                v = low + (low - v);
            }
            if i == 0 || child.kind == HORSE || child.kind == MULE {
                base.push((id, v));
            }
        }
        if let Some(l) = &mut child.living {
            l.set_base(&base);
            l.health = l.base(attr::MAX_HEALTH) as f32;
        }
    }
}

/// Two dyes mix where a recipe for it exists.
fn blend(w: &mut World, a: u8, b: u8) -> u8 {
    let dye = |c: u8| data().item_id(&format!("{}_dye", crate::menu::COLOURS[c as usize & 15])).map_or(Stack::EMPTY, |i| Stack::new(i, 1));
    let grid = [dye(a), dye(b), Stack::EMPTY, Stack::EMPTY];
    let mixed = crate::recipe::crafted(&grid, 2).and_then(|s| crate::menu::dye_of(&s));
    mixed.unwrap_or(if w.rng.next_bool() { a } else { b })
}

/// Whether two animals can have young together.
pub fn matches_up(a: &Entity, b: &Entity) -> bool {
    use entity::*;
    let (Some(x), Some(y)) = (of(a), of(b)) else { return false };
    let kinds = a.kind == b.kind || matches!((a.kind, b.kind), (HORSE, DONKEY) | (DONKEY, HORSE));
    let sits = |m: &Mob, e: &Entity| matches!(e.kind, WOLF | CAT) && (m.sitting || !m.is(bit::TAME));
    a.id != b.id && kinds && x.love > 0 && y.love > 0 && a.kind != MULE && !sits(x, a) && !sits(y, b)
}

/// `spawnChildFromBreeding`.
pub fn breed(e: &mut Entity, w: &mut World, mate: i32) {
    use entity::*;
    let Some(o) = w.entities.get(mate) else { return };
    let (theirs, kind, at) = (o.m_ref(), o.kind, e.pos);
    let child = if e.kind != kind { MULE } else { e.kind };
    let fed = [of(e), of(o)].map(|m| m.and_then(|m| m.lover));
    let lover = of(e).and_then(|m| m.lover).or(of(o).and_then(|m| m.lover));
    let two = [Snap::of(e), Snap::of(o)];
    let mut young = None;
    match child {
        TURTLE => e.m().mark(bit::HAS_EGG, true),
        FROG => e.m().mark(bit::HAS_EGG, true),
        SNIFFER => _ = w.drop_item(add(at, [0.0, 0.5, 0.0]), [0.0, 0.2, 0.0], Stack::new(item::SNIFFER_EGG, 1), 10),
        _ => {
            let mut c = make(w, child, at, 0.0);
            settle(&mut c, w, Why::Bred);
            c.m().age = -24000;
            young = Some(Snap::of(&c));
            inherit(&mut c, e, theirs, w);
            if child == PANDA {
                super::ai::habits::take_after(&mut c);
            }
            if child == FOX {
                super::ai::habits::befriend(&mut c, fed.into_iter().flatten().filter_map(|p| w.entities.get(p)).map(|p| p.uuid));
            }
            c.m().age = -24000;
            c.m().mark(bit::STAYS, true);
            if let Some(o) = e.m().owner {
                c.m().owner = Some(o);
                let tame = matches!(child, WOLF | CAT);
                c.m().mark(bit::TAME, tame);
                if child == WOLF {
                    let colour = blend(w, e.m().colour, theirs.colour);
                    c.m().colour = colour;
                }
            }
            c.resize();
            w.add_entity(c);
        }
    }
    e.m().age = 6000;
    e.m().love = 0;
    if let Some(m) = w.entities.get_mut(mate).and_then(of_mut) {
        m.age = 6000;
        m.love = 0;
    }
    if let Some(who) = lover {
        w.feat(who, Feat::Bred(young, two));
    }
    e.event(w, 18);
    if w.env.rules.mob_drops {
        let n = e.rng.next_int_bounded(7) + 1;
        w.spawn_experience(at, n);
    }
}

// ---- odds and ends that blocks ask for ----

pub fn kick_out_of_bed(w: &mut World, p: BlockPos) -> bool {
    let c = p.corner();
    let area = [c[0], c[1], c[2], c[0] + 1.0, c[1] + 1.0, c[2] + 1.0];
    let who = w.entities.find(&area, |o| o.kind == entity::VILLAGER && o.living.as_ref().is_some_and(|l| l.sleeping.is_some()));
    who.first().is_some_and(|id| {
        w.with_entity(*id, |w, e| e.wake(w));
        true
    })
}

/// Monsters that keep players from sleeping.
pub fn keeps_awake(o: &Entity, player: i32) -> bool {
    let Some(m) = of(o) else { return false };
    let calm = matches!(o.kind, entity::ZOMBIFIED_PIGLIN) && m.target != Some(player);
    o.info().category == "monster" && !calm && !matches!(o.kind, entity::SLIME | entity::MAGMA_CUBE | entity::GHAST | entity::PHANTOM | entity::SHULKER)
}

/// Jumps to the ground at a place, if there is room.
pub fn land_at(e: &mut Entity, w: &mut World, to: V3, avoid: BlockTag) {
    if let Some(at) = settle_down(e, w, to, Some(avoid)) {
        go(e, at);
    }
}

/// Chorus fruit: jumps to a random place nearby.
pub fn jump_away(e: &mut Entity, w: &mut World, wide: f64) -> bool {
    for _ in 0..16 {
        let mut near = |c: f64| c + (e.rng.next_double() - 0.5) * wide;
        let to = [near(e.pos[0]), near(e.pos[1]).clamp(w.low() as f64, (w.high() - 1) as f64), near(e.pos[2])];
        if e.vehicle.is_some() {
            w.dismount(e);
        }
        if let Some(at) = settle_down(e, w, to, None) {
            let (old, from) = (e.pos, e.block());
            go(e, at);
            e.event_all(w, 46);
            w.notice_at(vs_data::ids::game_event::TELEPORT, old, e, None);
            let (snd, source) = if e.kind == entity::FOX { (sound::ENTITY_FOX_TELEPORT, Source::Neutral) } else { (sound::ITEM_CHORUS_FRUIT_TELEPORT, Source::Players) };
            w.sound_at(None, e.pos, snd, source, 1.0, 1.0);
            w.level_event(None, 2017, from, packed(from, e.block()));
            e.fall = 0.0;
            return true;
        }
    }
    false
}

/// How far one block is from another, as clients want it for the trail of particles.
pub fn packed(a: BlockPos, b: BlockPos) -> i32 {
    let d = |a: i32, b: i32| (b - a).clamp(-127, 127) + 127;
    d(a.x, b.x) << 16 | d(a.y, b.y) << 8 | d(a.z, b.z)
}

/// `randomTeleport`: the ground below a place, if the entity fits there and it is dry.
pub fn settle_down(e: &Entity, w: &World, to: V3, avoid: Option<BlockTag>) -> Option<V3> {
    let bad = |p: BlockPos| avoid.is_some_and(|t| w.get(p).tag(t));
    let mut p = block_at(to);
    if !w.loaded(p) {
        return None;
    }
    let mut y = to[1];
    while p.y > w.low() {
        let below = p.rel(Dir::Down);
        if w.get(below).tag(BlockTag::EntitiesCanTeleportTo) {
            if bad(below) {
                return None;
            }
            let at = [to[0], y, to[2]];
            let b = e.aabb_at(at);
            return (w.is_free(&b, Mover3::NOBODY, e.id) && !w.any_liquid(&b) && !super::physics::blocks_in(&b).any(bad)).then_some(at);
        }
        y -= 1.0;
        p = below;
    }
    None
}

pub fn go(e: &mut Entity, to: V3) {
    let (yaw, pitch) = (e.yaw, e.pitch);
    if e.player().is_some() {
        e.teleport(to, yaw, pitch);
    } else {
        e.pos = to;
        e.needs_sync = true;
    }
    e.fall = 0.0;
}

pub fn traded(e: &mut Entity, w: &mut World, who: Option<i32>, choice: i32, own: &mut [Stack]) {
    super::trade::traded(e, w, who, choice, own);
}

pub fn offer_result(w: &World, who: Option<i32>, choice: i32, own: &[Stack]) -> Stack {
    super::trade::result(w, who, choice, own)
}

pub fn prices(w: &World, who: Option<i32>, choice: i32) -> [Stack; 2] {
    super::trade::prices(w, who, choice)
}

/// The player takes what the mob holds.
fn hand_back(t: &mut Entity, e: &mut Entity, w: &mut World) {
    let mut held = t.gear_mut(Gear::Hand).map(Stack::take).unwrap_or(Stack::EMPTY);
    e.p().inv.add(&mut held, false);
    if !held.is_empty() {
        w.spawn_item(e.pos, held);
    }
}

fn golem_used(t: &mut Entity, e: &mut Entity, w: &mut World, off: bool, it: &Stack) -> Did {
    if it.is_empty() && !t.gear(Gear::Hand).is_empty() {
        let held = t.gear_mut(Gear::Hand).map(Stack::take).unwrap_or(Stack::EMPTY);
        let way = scale(unit(sub(e.pos, t.pos)), 0.3);
        w.throw_item([t.pos[0], t.pos[1] + t.eye as f64 - 0.3, t.pos[2]], way, held);
        return Did::Done;
    }
    let now = w.env.game_time;
    let look = t.m().look;
    let wild = t.m().wild.get_or_insert_default();
    if it.is(item::HONEYCOMB) && wild.greens_at >= 0 {
        wild.greens_at = -2;
        w.level_event(None, 3003, t.block(), 0);
        use_up(e, off);
        return Did::Done;
    }
    if it.tag(ItemTag::Axes) && (wild.greens_at < 0 || look > 0) {
        if wild.greens_at < 0 {
            wild.greens_at = 0;
            t.sound(w, sound::ITEM_AXE_WAX_OFF, 1.0, 1.0);
            w.level_event(None, 3004, t.block(), 0);
        } else {
            wild.greens_at = now + 504_000 + w.rng.next_int_bounded(48_001) as i64;
            t.m().look = look - 1;
            t.sound(w, sound::ITEM_AXE_SCRAPE, 1.0, 1.0);
            w.level_event(None, 3005, t.block(), 0);
        }
        e.wear_down(w, if off { Gear::OffHand } else { Gear::Hand }, 1);
        return Did::Done;
    }
    Did::Pass
}

/// Lightning turns some mobs into others. Whether that happened.
pub fn struck(e: &mut Entity, w: &mut World) -> bool {
    match e.kind {
        entity::CREEPER => {
            e.m().mark(bit::CHARGED, true);
            false
        }
        entity::PIG if w.env.difficulty > 0 => {
            let id = turn_into(e, w, entity::ZOMBIFIED_PIGLIN);
            w.with_entity(id, |w, z| gear_up(z, w));
            true
        }
        entity::VILLAGER if w.env.difficulty > 0 => {
            turn_into(e, w, entity::WITCH);
            true
        }
        entity::MOOSHROOM => {
            let m = e.m();
            m.look = 1 - m.look;
            e.sound(w, sound::ENTITY_MOOSHROOM_CONVERT, 2.0, 1.0);
            true
        }
        entity::COPPER_GOLEM => {
            if e.m().look > 0 {
                e.m().look -= 1;
                e.m().wild.get_or_insert_default().greens_at = 0;
            }
            false
        }
        entity::TURTLE => {
            e.hurt(w, Harm::plain(damage::LIGHTNING_BOLT), f32::MAX);
            true
        }
        _ => false,
    }
}

crate::saved!(Mob {
    age, love, owner, sitting, look, look2, colour, size, bits, swell, anger, hates, temper, carries, idle, clock, drops, items, trade, life, wild, more, warden, clan, wither, dragon, posed,
    home, flower, band, visited,
});
