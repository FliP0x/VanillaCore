//! Health, damage, status effects and the way living things move.

use crate::rare::{self, Rare};
use vs_plugin::kit::{Event, On};
use crate::advance::{Blow, Feat, Snap};
use super::physics::{Mover, Mover3, input_vector};
use super::{Body, Entity, Harm, Pose};
use crate::geo::{V3, add, flat2, grow, scale, sub, unit};
use crate::item::Stack;
use crate::loot::{Case, Who};
use crate::pos::{BlockPos, block_at};
use crate::stats::Stat;
use crate::world::World;
use std::sync::LazyLock;
use vs_data::ids::{BlockTag as T, DamageTag as D, EntityTag, Kind, Prop, attribute as attr, block, custom_stat, damage, effect, entity, play_out, sound};
use vs_data::{ATTRIBUTES, data};
use vs_math::mth;
use vs_math::random::RandomSource;
use vs_net::Writer;
use vs_net::nbt::Compound;

/// Where an entity wears or holds things. Numbered as on the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Gear {
    Hand,
    OffHand,
    Feet,
    Legs,
    Chest,
    Head,
    Body,
    Saddle,
}

impl Gear {
    pub const ALL: [Gear; 8] = [Gear::Hand, Gear::OffHand, Gear::Feet, Gear::Legs, Gear::Chest, Gear::Head, Gear::Body, Gear::Saddle];
    pub const ARMOR: [Gear; 4] = [Gear::Feet, Gear::Legs, Gear::Chest, Gear::Head];

    /// The slot an item belongs in, by the name in its `equippable` component.
    pub fn name(self) -> &'static str {
        ["mainhand", "offhand", "feet", "legs", "chest", "head", "body", "saddle"][self as usize]
    }

    pub fn by_name(n: &str) -> Option<Gear> {
        Some(match n {
            "mainhand" => Gear::Hand,
            "offhand" => Gear::OffHand,
            "feet" => Gear::Feet,
            "legs" => Gear::Legs,
            "chest" => Gear::Chest,
            "head" => Gear::Head,
            "body" => Gear::Body,
            "saddle" => Gear::Saddle,
            _ => return None,
        })
    }

    /// Whether an attribute modifier for the slot group `n` counts here.
    pub fn in_group(self, n: &str) -> bool {
        match n {
            "any" => true,
            "hand" => matches!(self, Gear::Hand | Gear::OffHand),
            "armor" => matches!(self, Gear::Feet | Gear::Legs | Gear::Chest | Gear::Head | Gear::Body),
            _ => Gear::by_name(n) == Some(self),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Effect {
    pub kind: u8,
    /// Ticks left. Negative means forever.
    pub time: i32,
    pub level: i32,
    pub ambient: bool,
    pub visible: bool,
}

pub struct Living {
    pub health: f32,
    pub absorption: f32,
    /// Ticks until the next hit counts in full.
    pub cooldown: i32,
    pub last_hurt: f32,
    pub hurt_time: i32,
    pub death_time: i32,
    pub dead: bool,
    /// Who hit last, and when.
    pub attacker: Option<i32>,
    pub attacked_at: i32,
    /// When a shield last stopped a hit.
    pub blocked_at: i32,
    pub last_target: Option<i32>,
    /// Who a charging spear touched lately, and when.
    pub stabbed: Vec<(i32, i64)>,
    pub last_target_at: i32,
    /// Kind and time of the last damage.
    pub last_harm: Option<(u8, i32)>,
    /// The player who gets the credit, and for how much longer.
    pub killer: Option<i32>,
    pub credit: i32,
    pub effects: Vec<Effect>,
    /// What mobs wear and hold. Players keep theirs in the inventory.
    pub gear: [Stack; 8],
    shown_gear: [Stack; 8],
    base: [f64; ATTRIBUTES],
    attrs: [f64; ATTRIBUTES],
    /// The attributes have to be worked out again.
    pub stale: bool,
    /// How cold it was when the attributes were last worked out.
    slowed_by: i32,
    pub shown_attrs: bool,
    /// Soul speed boots are at work.
    pub hurries: bool,
    /// The block it stood in when the boots were last asked.
    trod: Option<BlockPos>,
    /// What enchantments of data packs are at work because of where it is: the slot, which one, and the how manieth.
    pub charmed: Vec<(u8, u16, u8)>,
    pub jumping: bool,
    /// Keeps its speed in the air, as in a long jump.
    pub glides: bool,
    pub jump_delay: i32,
    /// Sideways, up, forward.
    pub input: V3,
    pub speed: f32,
    pub body_yaw: f32,
    pub using: Option<Using>,
    pub sleeping: Option<BlockPos>,
    /// Arrows stuck in the body.
    pub arrows: i32,
}

/// An item held in use, such as food, a bow or a shield.
#[derive(Clone, Debug)]
pub struct Using {
    pub off_hand: bool,
    pub left: i32,
    pub total: i32,
    pub stack: Stack,
}

impl Living {
    pub fn new(kind: u16) -> Self {
        let mut l = Self {
            health: 1.0,
            glides: false,
            absorption: 0.0,
            cooldown: 0,
            last_hurt: 0.0,
            hurt_time: 0,
            death_time: 0,
            dead: false,
            attacker: None,
            attacked_at: 0,
            blocked_at: -1,
            last_target: None,
            stabbed: Vec::new(),
            last_target_at: 0,
            last_harm: None,
            killer: None,
            credit: 0,
            effects: Vec::new(),
            gear: Default::default(),
            shown_gear: Default::default(),
            base: data().entities[kind as usize].attributes,
            attrs: data().entities[kind as usize].attributes,
            stale: true,
            slowed_by: 0,
            hurries: false,
            trod: None,
            charmed: Vec::new(),
            shown_attrs: false,
            jumping: false,
            jump_delay: 0,
            input: [0.0; 3],
            speed: 0.0,
            body_yaw: 0.0,
            using: None,
            sleeping: None,
            arrows: 0,
        };
        l.health = l.attrs[attr::MAX_HEALTH as usize] as f32;
        l
    }

    /// Changes attributes of this one alone, before modifiers.
    pub fn set_base(&mut self, all: &[(u8, f64)]) {
        for (a, v) in all {
            self.base[*a as usize] = *v;
        }
        self.stale = true;
    }

    pub fn base(&self, a: u8) -> f64 {
        self.base[a as usize]
    }
}

/// `computeModifiedFriction`.
pub fn eased(f: f32, by: f64) -> f32 {
    if by == 1.0 { f } else { (1.0 - (1.0 - f) * by as f32).clamp(0.0, 1.0) }
}

/// Ids of the enchantments with a meaning in the server's own code.
pub struct Enchantments {
    pub protection: u16,
    pub fire_protection: u16,
    pub feather_falling: u16,
    pub blast_protection: u16,
    pub projectile_protection: u16,
    pub respiration: u16,
    pub aqua_affinity: u16,
    pub thorns: u16,
    pub depth_strider: u16,
    pub sharpness: u16,
    pub smite: u16,
    pub bane: u16,
    pub knockback: u16,
    pub fire_aspect: u16,
    pub looting: u16,
    pub sweeping: u16,
    pub efficiency: u16,
    pub silk_touch: u16,
    pub unbreaking: u16,
    pub power: u16,
    pub punch: u16,
    pub flame: u16,
    pub infinity: u16,
    pub mending: u16,
    pub swift_sneak: u16,
    pub quick_charge: u16,
    pub multishot: u16,
    pub piercing: u16,
    pub lunge: u16,
    pub breach: u16,
    pub density: u16,
    pub wind_burst: u16,
    pub vanishing: u16,
    pub binding: u16,
    pub loyalty: u16,
    pub channeling: u16,
    pub impaling: u16,
    pub riptide: u16,
    pub lure: u16,
    pub sea_luck: u16,
    pub soul_speed: u16,
    pub frost_walker: u16,
}

pub static ENCHANTS: LazyLock<Enchantments> = LazyLock::new(|| {
    let id = |n: &str| data().entry("enchantment", n).unwrap_or(u16::MAX);
    Enchantments {
        protection: id("protection"),
        fire_protection: id("fire_protection"),
        feather_falling: id("feather_falling"),
        blast_protection: id("blast_protection"),
        projectile_protection: id("projectile_protection"),
        respiration: id("respiration"),
        aqua_affinity: id("aqua_affinity"),
        thorns: id("thorns"),
        depth_strider: id("depth_strider"),
        sharpness: id("sharpness"),
        smite: id("smite"),
        bane: id("bane_of_arthropods"),
        knockback: id("knockback"),
        fire_aspect: id("fire_aspect"),
        looting: id("looting"),
        sweeping: id("sweeping_edge"),
        efficiency: id("efficiency"),
        silk_touch: id("silk_touch"),
        unbreaking: id("unbreaking"),
        power: id("power"),
        punch: id("punch"),
        flame: id("flame"),
        infinity: id("infinity"),
        mending: id("mending"),
        swift_sneak: id("swift_sneak"),
        quick_charge: id("quick_charge"),
        multishot: id("multishot"),
        piercing: id("piercing"),
        lunge: id("lunge"),
        breach: id("breach"),
        density: id("density"),
        wind_burst: id("wind_burst"),
        vanishing: id("vanishing_curse"),
        binding: id("binding_curse"),
        loyalty: id("loyalty"),
        channeling: id("channeling"),
        impaling: id("impaling"),
        riptide: id("riptide"),
        lure: id("lure"),
        sea_luck: id("luck_of_the_sea"),
        soul_speed: id("soul_speed"),
        frost_walker: id("frost_walker"),
    }
});

/// How a modifier changes an attribute, in the order in which Mojang applies them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Op {
    Add,
    Base,
    Total,
}

/// What effects do to attributes: attribute, amount per level, operation.
fn effect_modifiers(kind: u8) -> &'static [(u8, f64, Op)] {
    match kind {
        effect::SPEED => &[(attr::MOVEMENT_SPEED, 0.2f32 as f64, Op::Total)],
        effect::SLOWNESS => &[(attr::MOVEMENT_SPEED, -0.15f32 as f64, Op::Total)],
        effect::HASTE => &[(attr::ATTACK_SPEED, 0.1f32 as f64, Op::Total)],
        effect::MINING_FATIGUE => &[(attr::ATTACK_SPEED, -0.1f32 as f64, Op::Total)],
        effect::STRENGTH => &[(attr::ATTACK_DAMAGE, 3.0, Op::Add)],
        effect::WEAKNESS => &[(attr::ATTACK_DAMAGE, -4.0, Op::Add)],
        effect::JUMP_BOOST => &[(attr::SAFE_FALL_DISTANCE, 1.0, Op::Add)],
        effect::INVISIBILITY => &[(attr::WAYPOINT_TRANSMIT_RANGE, -1.0, Op::Total)],
        effect::HEALTH_BOOST => &[(attr::MAX_HEALTH, 4.0, Op::Add)],
        effect::ABSORPTION => &[(attr::MAX_ABSORPTION, 4.0, Op::Add)],
        effect::LUCK => &[(attr::LUCK, 1.0, Op::Add)],
        effect::UNLUCK => &[(attr::LUCK, -1.0, Op::Add)],
        _ => &[],
    }
}

impl Entity {
    #[inline]
    pub fn is_dead(&self) -> bool {
        self.living.as_ref().is_some_and(|l| l.health <= 0.0)
    }

    pub fn can_be_hurt(&self) -> bool {
        self.player().is_none_or(|p| !p.mode.invulnerable())
    }

    /// What the entity holds or wears in a slot.
    pub fn gear(&self, g: Gear) -> &Stack {
        static NOTHING: Stack = Stack::EMPTY;
        if let Body::Player(p) = &self.body {
            return p.inv.gear(g);
        }
        self.living.as_ref().map_or(&NOTHING, |l| &l.gear[g as usize])
    }

    pub fn gear_mut(&mut self, g: Gear) -> Option<&mut Stack> {
        if let Body::Player(p) = &mut self.body {
            return p.inv.gear_mut(g);
        }
        self.living.as_mut().map(|l| &mut l.gear[g as usize])
    }

    /// An attribute, one of `ids::attribute`, with all modifiers.
    pub fn attr(&self, a: u8) -> f64 {
        self.living.as_ref().map_or(0.0, |l| l.attrs[a as usize])
    }

    /// The highest level of an enchantment on worn or held items.
    pub fn enchantment(&self, id: u16) -> i32 {
        Gear::ALL.iter().map(|g| self.gear(*g).enchantment(Some(id))).max().unwrap_or(0)
    }

    pub(crate) fn work_out_attributes(&mut self) {
        let mut out = self.living.as_ref().map_or([0.0; ATTRIBUTES], |l| l.base);
        let mut mods: Vec<(u8, f64, Op)> = Vec::new();
        for g in Gear::ALL {
            let s = self.gear(g);
            if s.is_empty() {
                continue;
            }
            for m in &s.info().modifiers {
                if g.in_group(&m.slot) {
                    mods.push((m.attribute, m.amount, [Op::Add, Op::Base, Op::Total][m.operation as usize]));
                }
            }
            for (id, n) in s.enchantments() {
                let n = *n as f64;
                let e = &*ENCHANTS;
                let hand = g == Gear::Hand;
                match *id {
                    i if i == e.efficiency && hand => mods.push((attr::MINING_EFFICIENCY, n * n + 1.0, Op::Add)),
                    i if i == e.sweeping && hand => mods.push((attr::SWEEPING_DAMAGE_RATIO, n / (n + 1.0), Op::Add)),
                    i if i == e.respiration && g == Gear::Head => mods.push((attr::OXYGEN_BONUS, n, Op::Add)),
                    i if i == e.aqua_affinity && g == Gear::Head => mods.push((attr::SUBMERGED_MINING_SPEED, 4.0 * n, Op::Total)),
                    i if i == e.depth_strider && g == Gear::Feet => mods.push((attr::WATER_MOVEMENT_EFFICIENCY, n / 3.0, Op::Add)),
                    i if i == e.swift_sneak && g == Gear::Legs => mods.push((attr::SNEAKING_SPEED, 0.15 * n, Op::Add)),
                    i if i == e.fire_protection && !hand => mods.push((attr::BURNING_TIME, -0.15 * n, Op::Base)),
                    i if i == e.blast_protection && !hand => mods.push((attr::EXPLOSION_KNOCKBACK_RESISTANCE, 0.15 * n, Op::Add)),
                    _ => {}
                }
            }
        }
        crate::charms::attributes(self, &mut mods);
        if self.living.as_ref().is_some_and(|l| l.hurries) {
            let n = self.gear(Gear::Feet).enchantment(Some(ENCHANTS.soul_speed));
            if n > 0 {
                mods.push((attr::MOVEMENT_SPEED, (0.0405f32 + 0.0105f32 * (n - 1) as f32) as f64, Op::Add));
                mods.push((attr::MOVEMENT_EFFICIENCY, 1.0, Op::Add));
            }
        }
        if self.is_baby() {
            // Young monsters are quick, young hoglins weak.
            use vs_data::ids::entity::*;
            match self.kind {
                ZOMBIE | HUSK | DROWNED | FROSTBITE | ZOMBIE_VILLAGER | ZOMBIFIED_PIGLIN => mods.push((attr::MOVEMENT_SPEED, 0.5, Op::Base)),
                PIGLIN => mods.push((attr::MOVEMENT_SPEED, 0.2f32 as f64, Op::Base)),
                HOGLIN | ZOGLIN => out[attr::ATTACK_DAMAGE as usize] = 0.5,
                _ => {}
            }
        }
        match (self.kind, super::mob::of(self)) {
            (entity::STRIDER, Some(m)) if m.look != 0 => mods.push((attr::MOVEMENT_SPEED, -0.34f32 as f64, Op::Base)),
            (entity::ENDERMAN, Some(m)) if m.is(super::mob::bit::CREEPY) => mods.push((attr::MOVEMENT_SPEED, 0.15f32 as f64, Op::Add)),
            (entity::ZOMBIFIED_PIGLIN, Some(m)) if m.is(super::mob::bit::CREEPY) && !self.is_baby() => mods.push((attr::MOVEMENT_SPEED, 0.05, Op::Add)),
            (entity::SULFUR_CUBE, _) => {
                if let Some(s) = super::ai::sulfur::stuff(self) {
                    mods.push((attr::KNOCKBACK_RESISTANCE, s.resists, Op::Add));
                    mods.push((attr::EXPLOSION_KNOCKBACK_RESISTANCE, s.resists, Op::Add));
                    mods.push((attr::BOUNCINESS, s.bounce, Op::Add));
                    mods.push((attr::FRICTION_MODIFIER, s.grip, Op::Total));
                    mods.push((attr::AIR_DRAG_MODIFIER, s.drag, Op::Total));
                }
            }
            (entity::SHULKER, Some(m)) if m.is(super::mob::bit::BUSY) => mods.push((attr::ARMOR, 20.0, Op::Add)),
            _ => {}
        }
        if self.frozen > 0 {
            mods.push((attr::MOVEMENT_SPEED, (-0.05 * (self.frozen.min(140) as f32 / 140.0)) as f64, Op::Add));
        }
        let creative = self.player().is_some_and(|p| p.mode == crate::player::Mode::Creative);
        if creative {
            mods.push((attr::BLOCK_INTERACTION_RANGE, 0.5, Op::Add));
            mods.push((attr::ENTITY_INTERACTION_RANGE, 2.0, Op::Add));
        }
        let Some(l) = &mut self.living else { return };
        for e in &l.effects {
            mods.extend(effect_modifiers(e.kind).iter().map(|m| (m.0, m.1 * (e.level + 1) as f64, m.2)));
        }
        for (a, base) in out.iter_mut().enumerate() {
            let mine = || mods.iter().filter(|m| m.0 as usize == a);
            if mine().next().is_none() {
                continue;
            }
            *base += mine().filter(|m| m.2 == Op::Add).map(|m| m.1).sum::<f64>();
            *base += *base * mine().filter(|m| m.2 == Op::Base).map(|m| m.1).sum::<f64>();
            *base = mine().filter(|m| m.2 == Op::Total).fold(*base, |v, m| v * (1.0 + m.1));
            *base = base.max(if a == attr::KNOCKBACK_RESISTANCE as usize { -2.0 } else { 0.0 });
        }
        out[attr::ARMOR as usize] = out[attr::ARMOR as usize].min(30.0);
        for a in [attr::KNOCKBACK_RESISTANCE, attr::EXPLOSION_KNOCKBACK_RESISTANCE, attr::BOUNCINESS] {
            out[a as usize] = out[a as usize].min(1.0);
        }
        l.attrs = out;
        l.stale = false;
        l.shown_attrs = false;
        l.health = l.health.min(out[attr::MAX_HEALTH as usize] as f32);
    }

    /// Movement speed including sprinting.
    pub fn walk_speed(&self) -> f32 {
        let s = self.attr(attr::MOVEMENT_SPEED);
        (if self.flags.sprinting { s * (1.0 + 0.3f32 as f64) } else { s }) as f32
    }

    /// Notices changed equipment, and tells others about it.
    pub fn check_gear(&mut self, w: &mut World) {
        let (mut changed, mut feet) = (false, false);
        let mut told = (Vec::new(), Vec::new());
        for g in Gear::ALL {
            let Some(l) = &self.living else { return };
            if *self.gear(g) == l.shown_gear[g as usize] {
                continue;
            }
            let now = self.gear(g).clone();
            changed = true;
            feet |= g == if self.kind == entity::SULFUR_CUBE { Gear::Body } else { Gear::Feet };
            if rare::on(Rare::Worn) && Gear::ARMOR.contains(&g) && self.player().is_some() {
                let was = l.shown_gear[g as usize].clone();
                let slot = format!("{g:?}").to_lowercase();
                w.rarely(Some(&mut *self), Rare::Worn, |_, _| Event { screen: slot, data: rare::pack(&[was, now.clone()]), ..rare::some() });
            }
            let Some(l) = &self.living else { return };
            let was = &l.shown_gear[g as usize];
            if rare::on(Rare::Gear) {
                told.0.push(format!("{g:?}").to_lowercase());
                told.1.extend([was.clone(), now.clone()]);
            }
            // Wear alone does not make another item of it.
            if (was.item != now.item || was.enchantments() != now.enchantments()) && self.ticks > 1 && !self.is_spectator() {
                let part = &now.info().components["minecraft:equippable"];
                let on = !now.is_empty() && !part.is_null();
                if on && Gear::by_name(part["slot"].as_str().unwrap_or("")) == Some(g)
                    && !self.flags.silent
                    && let Some(s) = part["equip_sound"].as_str().and_then(vs_data::sound_id)
                {
                    let s = if s == sound::ENTITY_HORSE_SADDLE && g == Gear::Saddle { self.saddle_sound() } else { s };
                    w.sound_at(None, self.pos, s, self.sound_source(), 1.0, 1.0);
                }
                if self.player().is_none() || Gear::ARMOR.contains(&g) {
                    w.notice_at(if on { vs_data::ids::game_event::EQUIP } else { vs_data::ids::game_event::UNEQUIP }, self.pos, self, None);
                }
            }
            if let Some(l) = &mut self.living {
                l.shown_gear[g as usize] = now;
                l.stale = true;
            }
        }
        if !told.0.is_empty() {
            w.rarely(Some(&mut *self), Rare::Gear, |_, e| Event { list: told.0, data: rare::pack(&told.1), ..e.map_or_else(rare::some, rare::about) });
        }
        if changed {
            let now = self.gear_packet(true);
            self.tell(w, now);
        }
        if changed && !feet {
            crate::charms::moved(self, w);
        }
        if feet && self.ticks > 0 {
            if let Some(l) = &mut self.living {
                l.hurries = false;
            }
            self.trod(w);
        }
        if self.living.as_ref().is_some_and(|l| l.stale) {
            self.work_out_attributes();
        }
    }

    /// `Saddleable.getSaddleEquipSound`.
    fn saddle_sound(&self) -> u16 {
        match self.kind {
            entity::PIG => sound::ENTITY_PIG_SADDLE,
            entity::STRIDER => sound::ENTITY_STRIDER_SADDLE,
            entity::CAMEL => sound::ENTITY_CAMEL_SADDLE,
            entity::CAMEL_HUSK => sound::ENTITY_CAMEL_HUSK_SADDLE,
            entity::NAUTILUS | entity::ZOMBIE_NAUTILUS if self.water.eyes => sound::ITEM_NAUTILUS_SADDLE_UNDERWATER_EQUIP,
            entity::NAUTILUS | entity::ZOMBIE_NAUTILUS => sound::ITEM_NAUTILUS_SADDLE_EQUIP,
            _ => sound::ENTITY_HORSE_SADDLE,
        }
    }

    /// The `set_equipment` packet. `all` includes empty slots.
    pub fn gear_packet(&self, all: bool) -> Writer {
        let list: Vec<Gear> = Gear::ALL.into_iter().filter(|g| all || !self.gear(*g).is_empty()).collect();
        let mut w = Writer::packet(play_out::SET_EQUIPMENT);
        w.varint(self.id);
        for (i, g) in list.iter().enumerate() {
            w.u8(*g as u8 | if i + 1 < list.len() { 0x80 } else { 0 });
            self.gear(*g).write(&mut w);
        }
        w
    }

    /// The `update_attributes` packet with everything clients care about.
    pub fn attribute_packet(&self) -> Writer {
        const SHOWN: [u8; 18] = [
            attr::ARMOR, attr::ARMOR_TOUGHNESS, attr::ATTACK_SPEED, attr::BLOCK_BREAK_SPEED, attr::BLOCK_INTERACTION_RANGE,
            attr::ENTITY_INTERACTION_RANGE, attr::GRAVITY, attr::JUMP_STRENGTH, attr::LUCK, attr::MAX_HEALTH, attr::MINING_EFFICIENCY,
            attr::MOVEMENT_EFFICIENCY, attr::MOVEMENT_SPEED, attr::SCALE, attr::SNEAKING_SPEED, attr::STEP_HEIGHT,
            attr::SUBMERGED_MINING_SPEED, attr::WATER_MOVEMENT_EFFICIENCY,
        ];
        let mut w = Writer::packet(play_out::UPDATE_ATTRIBUTES);
        w.varint(self.id);
        let known = |a: &&u8| self.info().has_attribute(**a);
        w.varint(SHOWN.iter().filter(known).count() as i32);
        for a in SHOWN.iter().filter(known) {
            w.varint(*a as i32).f64(self.attr(*a));
            // Clients add the sprint modifier themselves and would lose it if it were missing here.
            if *a == attr::MOVEMENT_SPEED && self.flags.sprinting {
                w.varint(1).str("minecraft:sprinting").f64(0.3f32 as f64).varint(2);
            } else {
                w.varint(0);
            }
        }
        w
    }

    // ---- status effects ----

    pub fn effect(&self, kind: u8) -> Option<&Effect> {
        self.living.as_ref()?.effects.iter().find(|e| e.kind == kind)
    }

    pub fn add_effect(&mut self, w: &mut World, kind: u8, time: i32, level: i32) -> bool {
        self.add_effect_with(w, Effect { kind, time, level, ambient: false, visible: true })
    }

    pub fn add_effect_with(&mut self, w: &mut World, new: Effect) -> bool {
        let undead = self.tag(EntityTag::Undead);
        let immune = match new.kind {
            effect::INFESTED => self.tag(EntityTag::ImmuneToInfested),
            effect::FREEZING => self.tag(EntityTag::ImmuneToFreezing),
            effect::OOZING => self.tag(EntityTag::ImmuneToOozing),
            effect::REGENERATION => self.tag(EntityTag::ImmuneToRegeneration),
            effect::POISON => self.tag(EntityTag::ImmuneToPoison),
            effect::WITHER => self.tag(EntityTag::ImmuneToWither),
            effect::WEAKNESS => self.tag(EntityTag::ImmuneToWeakness),
            _ => false,
        };
        if immune || self.kind == entity::WITHER || self.is_dead() {
            return false;
        }
        match new.kind {
            effect::INSTANT_HEALTH | effect::INSTANT_DAMAGE => {
                if (new.kind == effect::INSTANT_HEALTH) != undead {
                    self.recover(w, (4 << new.level.min(28)).max(0) as f32, "potion");
                } else {
                    self.hurt(w, Harm::plain(damage::MAGIC), (6 << new.level.min(28)) as f32);
                }
                return true;
            }
            effect::SATURATION => {
                if let Some(p) = self.player_mut() {
                    p.food.eat(new.level + 1, (new.level + 1) as f32 * 2.0);
                }
                return true;
            }
            _ => {}
        }
        let id = self.id;
        let mut fresh = false;
        let longer = |a: i32, b: i32| a < 0 && b >= 0 || b >= 0 && a > b;
        if rare::on(Rare::Effect) {
            let old = self.effect(new.kind).copied();
            let same = old.is_some_and(|old| new.level < old.level || new.level == old.level && !longer(new.time, old.time));
            if !same && !self.may_affect(w, old, Some(new)) {
                return false;
            }
        }
        let Some(l) = &mut self.living else { return false };
        match l.effects.iter_mut().find(|e| e.kind == new.kind) {
            Some(old) => {
                if new.level < old.level || new.level == old.level && !longer(new.time, old.time) {
                    return false;
                }
                *old = new;
            }
            None => {
                l.effects.push(new);
                fresh = true;
            }
        }
        l.stale = true;
        if new.kind == effect::ABSORPTION {
            l.absorption = l.absorption.max(4.0 * (new.level + 1) as f32);
        }
        if let Some(p) = self.player_mut() {
            p.send(&effect_packet(id, &new, fresh));
            w.feat(id, Feat::Affected(None));
        }
        self.show_effects();
        let heard = match new.kind {
            effect::BAD_OMEN => sound::EVENT_MOB_EFFECT_BAD_OMEN,
            effect::TRIAL_OMEN => sound::EVENT_MOB_EFFECT_TRIAL_OMEN,
            effect::RAID_OMEN => sound::EVENT_MOB_EFFECT_RAID_OMEN,
            effect::FREEZING => sound::EVENT_MOB_EFFECT_FREEZING,
            _ => return true,
        };
        if fresh {
            self.sound_for_all(w, heard, 1.0, 1.0);
        }
        true
    }

    pub fn remove_effect(&mut self, kind: u8) -> bool {
        let id = self.id;
        let Some(l) = &mut self.living else { return false };
        let before = l.effects.len();
        l.effects.retain(|e| e.kind != kind);
        if l.effects.len() == before {
            return false;
        }
        l.stale = true;
        if kind == effect::ABSORPTION {
            l.absorption = 0.0;
        }
        if let Some(p) = self.player_mut() {
            let mut w = Writer::packet(play_out::REMOVE_MOB_EFFECT);
            w.varint(id).varint(kind as i32);
            p.send(&w);
        }
        self.show_effects();
        true
    }

    /// Whether plugins let an effect come, change or go.
    #[cold]
    fn may_affect(&mut self, w: &mut World, old: Option<Effect>, new: Option<Effect>) -> bool {
        let mut c = Compound::new();
        for (k, e) in [("old", old), ("new", new)] {
            if let Some(e) = e {
                c.set(k, crate::paper::effect(&e));
            }
        }
        let ev = rare::with_data(Event { screen: rare::why(), ..rare::about(self) }, c);
        w.rare(Some(self), Rare::Effect, ev).is_some()
    }

    /// `remove_effect`, if plugins let it.
    pub fn lose_effect(&mut self, w: &mut World, kind: u8) -> bool {
        if rare::on(Rare::Effect) {
            let old = self.effect(kind).copied();
            if old.is_some() && !self.may_affect(w, old, None) {
                return false;
            }
        }
        self.remove_effect(kind)
    }

    pub fn clear_effects(&mut self, w: &mut World) {
        let all: Vec<u8> = self.living.iter().flat_map(|l| l.effects.iter().map(|e| e.kind)).collect();
        all.into_iter().for_each(|k| _ = self.lose_effect(w, k));
    }

    pub(crate) fn show_effects(&mut self) {
        self.flags.invisible = self.effect(effect::INVISIBILITY).is_some() || self.is_spectator();
    }

    fn tick_effects(&mut self, w: &mut World) {
        let Some(l) = &mut self.living else { return };
        if l.effects.is_empty() {
            return;
        }
        for e in l.effects.clone() {
            let (time, n) = (e.time, e.level);
            let ticks = if time < 0 { self.ticks } else { time };
            let every = |base: i32| {
                let step = if n >= 31 { 0 } else { base >> n };
                step <= 0 || ticks % step == 0
            };
            match e.kind {
                effect::REGENERATION if every(50) => self.recover(w, 1.0, "effect"),
                effect::POISON if every(25) && self.living.as_ref().is_some_and(|l| l.health > 1.0) => {
                    self.hurt(w, Harm::plain(damage::MAGIC), 1.0);
                }
                effect::WITHER if every(40) => _ = self.hurt(w, Harm::plain(damage::WITHER), 1.0),
                effect::FREEZING if self.can_freeze() => self.frozen = (self.frozen + 1).min(140),
                effect::HUNGER => {
                    if self.player().is_some() {
                        self.tire(w, 0.005 * (n + 1) as f32, "HUNGER_EFFECT");
                    }
                }
                effect::BAD_OMEN | effect::RAID_OMEN => crate::raid::omen(self, w, &e),
                _ => {}
            }
            let Some(l) = &mut self.living else { return };
            if let Some(e) = l.effects.iter_mut().find(|x| x.kind == e.kind) {
                if e.time > 0 {
                    e.time -= 1;
                }
                if e.time == 0 || e.kind == effect::ABSORPTION && l.absorption <= 0.0 {
                    let kind = e.kind;
                    // It is over, whatever plugins say to it.
                    if rare::on(Rare::Effect) {
                        let old = *e;
                        rare::because("expiration", || self.may_affect(w, Some(old), None));
                    }
                    self.remove_effect(kind);
                }
            }
        }
    }

    // ---- health ----

    pub fn heal(&mut self, by: f32) {
        let most = self.attr(attr::MAX_HEALTH) as f32;
        if let Some(l) = &mut self.living
            && l.health > 0.0
        {
            l.health = (l.health + by).min(most);
        }
    }

    /// The breath of a nautilus keeps the air as it is, everything else fills it up.
    fn breath_refills(&self) -> bool {
        self.effect(effect::BREATH_OF_THE_NAUTILUS).is_none() || self.effect(effect::WATER_BREATHING).is_some() || self.effect(effect::CONDUIT_POWER).is_some()
    }

    /// `isWearingFreezeImmuneWearables`.
    pub fn dressed_warmly(&self) -> bool {
        Gear::ARMOR.into_iter().chain([Gear::Body]).any(|g| self.gear(g).tag(vs_data::ids::ItemTag::FreezeImmuneWearables))
    }

    pub fn can_freeze(&self) -> bool {
        let burns = self.fire > 0 && !self.fire_immune();
        !burns && !self.is_spectator() && !self.tag(EntityTag::ImmuneToFreezing) && !super::ai::sulfur::full(self) && !self.dressed_warmly()
    }

    /// `isInvulnerableTo`.
    pub fn immune_to(&self, w: &World, kind: u8) -> bool {
        let is = |t| data().damage_tag(t, kind);
        if self.removed || self.away || (self.untouchable() && !is(D::BypassesInvulnerability)) || self.fire_immune() && is(D::IsFire) {
            return true;
        }
        if is(D::IsFall) && self.tag(EntityTag::FallDamageImmune) {
            return true;
        }
        match self.kind {
            entity::WITHER | entity::WITHER_SKELETON if kind == damage::WITHER => return true,
            _ => {}
        }
        if is(D::BurnFromStepping) && !is(D::BypassesInvulnerability) && self.gear(Gear::Feet).enchantment(Some(ENCHANTS.frost_walker)) > 0 {
            return true;
        }
        if crate::charms::immune(w, self, kind) {
            return true;
        }
        let Some(p) = self.player() else { return false };
        let r = &w.env.rules;
        p.mode.invulnerable() && !is(D::BypassesInvulnerability)
            || is(D::IsDrowning) && !r.drowning_damage
            || is(D::IsFall) && !r.fall_damage
            || is(D::IsFire) && !r.fire_damage
            || is(D::IsFreezing) && !r.freeze_damage
    }

    /// Whether a ghast gets its own fireball back from a player.
    pub fn hit_back(&self, w: &World, by: &Harm, amount: f32) -> bool {
        self.kind == entity::GHAST && by.kind == damage::FIREBALL && amount == 6.0 && by.foe(w).is_some_and(|f| f.player)
    }

    /// `LivingEntity.hurtServer`.
    pub fn hurt_living(&mut self, w: &mut World, by: Harm, mut amount: f32) -> bool {
        let is = |t| data().damage_tag(t, by.kind);
        if self.kind == entity::SULFUR_CUBE
            && let Some(done) = super::ai::sulfur::hurt(self, w, &by, amount)
        {
            return done;
        }
        // Also what players do to themselves counts.
        if self.player().is_some()
            && let Some(f) = by.foe(w).map(|f| (f.uuid, f.player)).or(by.by.filter(|b| *b == self.id).map(|_| (self.uuid, true)))
            && f.1
            && (!w.env.rules.pvp || w.env.board.spares(self.uuid, f.0))
        {
            return false;
        }
        let back = self.hit_back(w, &by, amount);
        if back {
            amount = 1000.0;
        }
        if self.immune_to(w, by.kind) && !back || self.is_dead() || is(D::IsFire) && self.effect(effect::FIRE_RESISTANCE).is_some() {
            return false;
        }
        if self.player().is_some() {
            let from_mob = by.by_mob(w);
            if data().damages[by.kind as usize].scales(from_mob) {
                amount = match w.env.difficulty {
                    0 => 0.0,
                    1 => (amount / 2.0 + 1.0).min(amount),
                    3 => amount * 3.0 / 2.0,
                    _ => amount,
                };
            }
            if amount == 0.0 && !w.pelts {
                return false;
            }
        }
        if w.heeds(On::Hurt) {
            let (by_kind, harm) = (by.kind, by);
            let by = by.foe(w).map(|f| crate::plugins::foe(w, &f));
            let text = data().entries("damage_type").get(by_kind as usize).map(|n| n.to_string()).unwrap_or_default();
            let ev = Event { target: Some(crate::plugins::being(self)), by, number: amount as f64, text, list: self::direct(w, &harm), ..crate::plugins::event(On::Hurt) };
            match crate::plugins::ask(Some(self), w, ev) {
                Ok(ev) if ev.number as f32 != amount => amount = ev.number as f32,
                Ok(_) => {}
                Err(_) => return false,
            }
        }
        if matches!(self.kind, entity::WOLF | entity::PARROT) {
            self.m().sitting = false;
        }
        if self.living.as_ref().is_some_and(|l| l.sleeping.is_some()) {
            self.wake(w);
        }
        if self.player().is_some() {
            super::ai::habits::shake_off(self, w);
        }
        if self.kind == entity::WARDEN {
            if super::ai::warden::untouchable(self) && !is(D::BypassesInvulnerability) {
                return false;
            }
            super::ai::warden::hurt(self, w, &by);
        }
        if matches!(self.kind, entity::SILVERFISH | entity::FOX | entity::PANDA | entity::CREAKING)
            && let Some(done) = super::ai::more::hit(self, w, &by)
        {
            return done;
        }
        if self.kind == entity::WITHER && super::ai::wither::shrugs_off(self, w, &by) {
            return false;
        }
        if self.kind == entity::SHULKER && super::ai::shulker::shrugs_off(self, by.kind) {
            return false;
        }
        if matches!(self.kind, entity::AXOLOTL | entity::ARMADILLO) {
            amount = super::ai::wild::hit(self, &by, amount);
        }
        let mut amount = amount.max(0.0);
        let dealt = amount;
        let blocked = self.block_with_shield(w, &by, amount);
        amount -= blocked.unwrap_or(0.0);
        if is(D::IsFreezing) && self.tag(EntityTag::FreezeHurtsExtraTypes) {
            amount *= 5.0;
        }
        if is(D::DamagesHelmet) && !self.gear(Gear::Head).is_empty() {
            self.wear_down(w, Gear::Head, (amount / 4.0).max(1.0) as i32);
            amount *= 0.75;
        }
        if !amount.is_finite() {
            amount = f32::MAX;
        }
        let spared = self.most_spared();
        let Some(l) = &mut self.living else { return false };
        let mut full = true;
        if l.cooldown > spared / 2 && !is(D::BypassesCooldown) {
            if amount <= l.last_hurt {
                return false;
            }
            let more = amount - l.last_hurt;
            l.last_hurt = amount;
            full = false;
            self.lose_health(w, &by, more);
        } else {
            l.last_hurt = amount;
            l.cooldown = spared;
            l.hurt_time = 10;
            self.lose_health(w, &by, amount);
        }
        let now = self.ticks;
        if let Some(l) = &mut self.living {
            l.last_harm = Some((by.kind, now));
        }
        let attacker = by.foe(w).filter(|f| f.living);
        let Some(l) = &mut self.living else { return false };
        if let Some(super::Foe { id, player, uuid: who, .. }) = attacker {
            if !is(D::NoAnger) {
                (l.attacker, l.attacked_at) = (Some(id), now);
            }
            if player {
                (l.killer, l.credit) = (Some(id), 100);
                if self.kind == entity::VILLAGER && !is(D::NoAnger) {
                    super::ai::village::hurt(self, w, who);
                }
            }
        }
        if let Some(f) = &attacker
            && super::ai::nether::belongs(self.kind)
        {
            w.upset.push(super::ai::nether::Upset::Hurt(self.id, f.id));
        }
        if full {
            if blocked.is_none() {
                self.show_damage(w, &by);
            } else {
                let pitch = 0.8 + self.rng.next_float() * 0.4;
                w.sound_at(None, self.pos, sound::ITEM_SHIELD_BLOCK, self.sound_source(), 1.0, pitch);
            }
            if !is(D::NoImpact) && (blocked.is_none() || amount > 0.0) {
                self.sync_vel = true;
            }
            if !is(D::NoKnockback) && !(blocked.is_some() && amount <= 0.0) {
                let (x, z) = self.default_knockback(w, &by, amount);
                if blocked.is_none() && self.player().is_some() {
                    // `indicateDamage`: the screen tilts away from where it came from.
                    let side = vs_math::mth::atan2(z, x) * 180.0 / std::f32::consts::PI as f64 - self.yaw as f64;
                    let mut p = Writer::packet(play_out::HURT_ANIMATION);
                    p.varint(self.id).f32(side as f32);
                    self.p().send(&p);
                }
            }
        }
        if super::ai::rears(self) && self.rng.next_int_bounded(3) == 0 {
            super::ai::rear(self);
        }
        if self.is_dead() {
            if !self.saved_by_totem(w, &by) {
                if full {
                    self.voice(w, Voice::Death);
                }
                self.die(w, by);
            }
        } else if full && self.plated(by.kind) {
            let pitch = self.spread() * 0.2 + if self.is_baby() { 1.5 } else { 1.0 };
            self.sound(w, sound::ITEM_WOLF_ARMOR_DAMAGE, 0.4, pitch);
        } else if full && !is(D::NoHurtSound) {
            self.voice(w, if self.player().is_some() { hurt_voice(by.kind) } else { Voice::Hurt });
        }
        if full && by.kind == damage::THORNS && !self.flags.silent {
            use crate::update::Source;
            let from = if self.player().is_some() { Source::Players } else { Source::Hostile };
            w.sound_at(None, self.pos, sound::ENCHANT_THORNS_HIT, from, 1.0, 1.0);
        }
        if blocked.is_none() || amount > 0.0 {
            self.swarm(w);
        }
        if let Some(n) = blocked.filter(|n| *n < f32::MAX) {
            self.count(Stat::general(custom_stat::DAMAGE_BLOCKED_BY_SHIELD), tenths(n));
        }
        if w.env.achievements {
            if self.player().is_some() {
                w.feat(self.id, Feat::WasHurt(Blow::of(w, &by), blocked.is_some()));
            }
            if let Some(f) = by.foe(w).filter(|f| f.player) {
                w.feat(f.id, Feat::Hurt(Blow::of(w, &by), dealt));
            }
        }
        blocked.is_none() || amount > 0.0
    }

    /// Whether wolf armour takes this in place of the wolf.
    fn plated(&self, kind: u8) -> bool {
        self.kind == entity::WOLF && self.gear(Gear::Body).is(vs_data::ids::item::WOLF_ARMOR) && !data().damage_tag(D::BypassesWolfArmor, kind)
    }

    /// `actuallyHurt`.
    fn lose_health(&mut self, w: &mut World, by: &Harm, mut n: f32) {
        let is = |t| data().damage_tag(t, by.kind);
        if self.plated(by.kind) {
            let cracks = |s: &Stack| {
                let left = (s.max_damage() - s.damage()) as f32 / s.max_damage().max(1) as f32;
                [0.95, 0.69, 0.32].iter().filter(|f| left < **f).count()
            };
            let before = cracks(self.gear(Gear::Body));
            self.wear_down(w, Gear::Body, n.ceil() as i32);
            let after = self.gear(Gear::Body);
            if !after.is_empty() && cracks(after) != before || after.is_empty() && before > 0 {
                self.sound(w, sound::ITEM_WOLF_ARMOR_CRACK, 1.0, 1.0);
                let scute = Stack::new(vs_data::ids::item::ARMADILLO_SCUTE, 1);
                let at = [self.pos[0], self.pos[1] + 1.0, self.pos[2]];
                w.item_particles(&scute, at, 20, [0.2, 0.1, 0.2], 0.1);
            }
            return;
        }
        if !is(D::BypassesArmor) {
            let wear = (n / 4.0).max(1.0) as i32;
            for g in Gear::ARMOR {
                if n > 0.0 && !self.gear(g).is_empty() && !super::item::resists(self.gear(g), by.kind) && self.gear(g).info().armor > 0.0 {
                    self.wear_down(w, g, wear);
                }
            }
            let (armor, tough) = (self.attr(attr::ARMOR).floor() as f32, self.attr(attr::ARMOR_TOUGHNESS) as f32);
            let real = (armor - n / (2.0 + tough / 4.0)).clamp(armor * 0.2, 20.0);
            let pierced = w.wields.filter(|h| Some(h.0) == by.direct).map_or(0.0, |h| h.2 as f32 * 0.15);
            n *= 1.0 - (real / 25.0 - pierced).clamp(0.0, 1.0);
        }
        if !is(D::BypassesEffects) {
            if let Some(e) = self.effect(effect::RESISTANCE)
                && !is(D::BypassesResistance)
            {
                let old = n;
                n = (n * (25 - (e.level + 1) * 5) as f32 / 25.0).max(0.0);
                self.tell_of(w, by, old - n, Some(custom_stat::DAMAGE_RESISTED), custom_stat::DAMAGE_DEALT_RESISTED);
            }
            if n > 0.0 && !is(D::BypassesEnchantments) {
                let guard = self.protection(by.kind);
                let guard = crate::charms::change_by_all(w, crate::charms::What::Protection, self, guard as f32, crate::charms::Around::blow(w, self, None, by));
                n *= 1.0 - guard.clamp(0.0, 20.0) / 25.0;
            }
            if self.kind == entity::WITCH {
                n = if by.by == Some(self.id) { 0.0 } else if is(D::WitchResistantTo) { n * 0.15 } else { n };
            }
        }
        let Some(l) = &mut self.living else { return };
        // In this order, so that boundless damage leaves the yellow hearts, as in Mojang's game.
        let left = (n - l.absorption).max(0.0);
        let soaked = n - left;
        l.absorption = (l.absorption - soaked).max(0.0);
        n = left;
        if n != 0.0 {
            l.health = (l.health - n).max(0.0);
        }
        self.tell_of(w, by, soaked, Some(custom_stat::DAMAGE_ABSORBED), custom_stat::DAMAGE_DEALT_ABSORBED);
        if n != 0.0 {
            self.count(Stat::general(custom_stat::DAMAGE_TAKEN), tenths(n));
            w.notice_at(vs_data::ids::game_event::ENTITY_DAMAGE, self.pos, self, None);
            let Some(_) = &self.living else { return };
            let tired = data().damages[by.kind as usize].exhaustion;
            if let Some(p) = self.player_mut() {
                p.exhaust(tired);
            }
        }
    }

    /// Counts damage that did not get through, for the player it spared or else for the one who dealt it.
    fn tell_of(&mut self, w: &mut World, by: &Harm, n: f32, own: Option<u8>, dealt: u8) {
        if n <= 0.0 || n >= f32::MAX {
            return;
        }
        if let (Some(p), Some(own)) = (self.player_mut(), own) {
            p.counts.add(Stat::general(own), tenths(n));
        } else if let Some(f) = by.foe(w).filter(|f| f.player) {
            w.count(f.id, Stat::general(dealt), tenths(n));
        }
    }

    /// Points of protection from enchantments.
    fn protection(&self, kind: u8) -> i32 {
        let is = |t| data().damage_tag(t, kind);
        if is(D::BypassesInvulnerability) {
            return 0;
        }
        let e = &*ENCHANTS;
        Gear::ARMOR
            .into_iter()
            .flat_map(|g| self.gear(g).enchantments().iter())
            .map(|(id, n)| match *id {
                i if i == e.protection => *n,
                i if i == e.fire_protection && is(D::IsFire) => n * 2,
                i if i == e.blast_protection && is(D::IsExplosion) => n * 2,
                i if i == e.projectile_protection && is(D::IsProjectile) => n * 2,
                i if i == e.feather_falling && is(D::IsFall) => n * 3,
                _ => 0,
            })
            .sum()
    }

    /// Shields stop hits from the front.
    pub fn block_with_shield(&mut self, w: &mut World, by: &Harm, amount: f32) -> Option<f32> {
        let u = self.living.as_ref().and_then(|l| l.using.as_ref())?;
        let raised = u.stack.is(vs_data::ids::item::SHIELD) && u.total - u.left >= 5;
        if !raised || amount <= 0.0 && !w.pelts || data().damage_tag(D::BypassesShield, by.kind) {
            return None;
        }
        let from = by.at.or_else(|| by.direct.and_then(|d| w.entities.get(d)).map(|d| d.pos));
        let look = super::look_vector(self.head, 0.0);
        let mut d = sub(from?, self.pos);
        d[1] = 0.0;
        if crate::geo::dot(unit(d), look) <= 0.0 {
            return None;
        }
        if amount <= 0.0 {
            return Some(0.0);
        }
        let slot = if u.off_hand { Gear::OffHand } else { Gear::Hand };
        let shield = u.stack.item;
        self.count(Stat::used(shield), 1);
        if amount >= 3.0 {
            self.wear_down(w, slot, 1 + amount.floor() as i32);
        }
        let now = self.ticks;
        if let Some(l) = &mut self.living {
            l.blocked_at = now;
        }
        if !data().damage_tag(D::IsProjectile, by.kind) && self.player().is_some() {
            self.lose_shield(w, by, shield);
        }
        Some(amount)
    }

    /// `BlocksAttacks.disable`: after a blow with an axe nobody can block for a while.
    fn lose_shield(&mut self, w: &mut World, by: &Harm, shield: u16) {
        let who = by.foe(w).filter(|f| f.living && by.direct.is_none_or(|d| d == f.id));
        let seconds = match who {
            Some(f) => f.breaks,
            None => 0.0,
        };
        let part = data().items[shield as usize].components["minecraft:blocks_attacks"]["disable_cooldown_scale"].as_f64().unwrap_or(1.0) as f32;
        let mut ticks = (seconds * part * 20.0).round() as i32;
        if ticks <= 0 {
            return;
        }
        if rare::on(Rare::Shield) {
            let ev = Event { number: ticks as f64, by: rare::behind(w, by), ..rare::some() };
            match w.rare(Some(&mut *self), Rare::Shield, ev) {
                Some(ev) => ticks = ev.number as i32,
                None => return,
            }
        }
        crate::interact::cool_down(self, w, shield, ticks);
        crate::interact::stop_using(self);
        let pitch = 0.8 + w.rng.next_float() * 0.4;
        w.sound_at(None, self.pos, sound::ITEM_SHIELD_BREAK, self.sound_source(), 0.8, pitch);
    }

    fn show_damage(&mut self, w: &mut World, by: &Harm) {
        let mut p = Writer::packet(play_out::DAMAGE_EVENT);
        p.varint(self.id).varint(by.kind as i32);
        p.varint(by.by.map_or(0, |i| i + 1)).varint(by.direct.map_or(0, |i| i + 1));
        p.bool(by.at.is_some() && by.direct.is_none());
        if let (Some(at), None) = (by.at, by.direct) {
            at.iter().for_each(|c| _ = p.f64(*c));
        }
        self.tell_all(w, p);
    }

    /// `dealDefaultKnockback`. Returns where the blow came from.
    pub fn default_knockback(&mut self, w: &mut World, by: &Harm, amount: f32) -> (f64, f64) {
        let from = by.at.or_else(|| by.direct.and_then(|d| w.entities.get(d)).map(|d| d.pos));
        let d = from.map_or([0.0; 3], |f| sub(f, self.pos));
        let (x, z) = by.dir.map_or((d[0], d[2]), |v| (-v[0], -v[1]));
        self.knock_by(w, by, 0.4f32 as f64, x, z, amount, false);
        (x, z)
    }

    /// `LivingEntity.knockback` with somebody behind it, which balls made of blocks care about.
    #[allow(clippy::too_many_arguments)]
    pub fn knock_by(&mut self, w: &mut World, by: &Harm, power: f64, x: f64, z: f64, damage: f32, extra: bool) {
        if super::ai::sulfur::full(self)
            && let Some(f) = by.foe(w)
        {
            return super::ai::sulfur::kick(self, w, &f, power, x, z, damage, extra);
        }
        if !rare::on(Rare::Knock) {
            return self.knock_back(power, x, z);
        }
        let (before, sync) = (self.vel, self.needs_sync);
        self.knock_back(power, x, z);
        let push = sub(self.vel, before);
        if push == [0.0; 3] {
            return;
        }
        let ev = Event { to: Some(rare::vector(push)), by: rare::behind(w, by), number: power, ..rare::about(self) };
        match w.rare(Some(self), Rare::Knock, ev) {
            Some(ev) => self.vel = add(before, ev.to.map_or(push, |t| [t.x, t.y, t.z])),
            None => (self.vel, self.needs_sync) = (before, sync),
        }
    }

    pub fn knock_back(&mut self, power: f64, mut x: f64, mut z: f64) {
        let power = power * (1.0 - self.attr(attr::KNOCKBACK_RESISTANCE));
        if power <= 0.0 || self.kind == entity::ENDER_DRAGON && super::ai::dragon::holds_ground(self) {
            return;
        }
        self.needs_sync = true;
        while x * x + z * z < 1.0e-5f32 as f64 {
            x = (self.rng.next_double() - self.rng.next_double()) * 0.01;
            z = (self.rng.next_double() - self.rng.next_double()) * 0.01;
        }
        let d = scale(unit([x, 0.0, z]), power);
        let up = if self.on_ground { (self.vel[1] / 2.0 + power).min(0.4) } else { self.vel[1] };
        self.vel = [self.vel[0] / 2.0 - d[0], up, self.vel[2] / 2.0 - d[2]];
    }

    fn saved_by_totem(&mut self, w: &mut World, by: &Harm) -> bool {
        if data().damage_tag(D::BypassesInvulnerability, by.kind) {
            return false;
        }
        let totem = vs_data::ids::item::TOTEM_OF_UNDYING;
        let Some(g) = [Gear::Hand, Gear::OffHand].into_iter().find(|g| self.gear(*g).is(totem)) else { return false };
        if w.heeds(On::Saved) && !crate::plugins::agreed(self, w, On::Saved, crate::plugins::being(self), None, "") {
            return false;
        }
        if let Some(s) = self.gear_mut(g) {
            s.shrink(1);
        }
        if self.player().is_some() {
            self.count(Stat::used(totem), 1);
            w.feat(self.id, Feat::Saved(totem));
        }
        if let Some(l) = &mut self.living {
            l.health = 1.0;
        }
        rare::because("totem", || {
            self.clear_effects(w);
            self.add_effect(w, effect::REGENERATION, 900, 1);
            self.add_effect(w, effect::ABSORPTION, 100, 1);
            self.add_effect(w, effect::FIRE_RESISTANCE, 800, 0);
        });
        self.event_all(w, 35);
        true
    }

    fn die(&mut self, w: &mut World, by: Harm) {
        let Some(l) = &mut self.living else { return };
        if self.removed || std::mem::replace(&mut l.dead, true) {
            return;
        }
        let mut passing = crate::player::Passing::default();
        if self.player().is_some() && w.heeds(On::Dying) {
            let Some(p) = crate::player::passing(self, w, &by) else {
                self.stay_alive();
                return;
            };
            passing = p;
        }
        let Some(l) = &mut self.living else { return };
        l.using = None;
        let slayer = l.killer.filter(|_| l.credit > 0).or(l.attacker.filter(|_| self.ticks - l.attacked_at <= 100));
        w.slain.extend(slayer.filter(|k| *k != self.id));
        if w.env.achievements {
            let recent = l.attacker.filter(|_| self.ticks - l.attacked_at <= 100);
            let killer = l.killer.filter(|_| l.credit > 0).or(recent);
            if let Some(k) = killer.filter(|k| *k != self.id) {
                w.feat(k, Feat::Killed(Snap::of(self), Blow::of(w, &by)));
                if self.player().is_some() {
                    w.feat(self.id, Feat::KilledBy);
                }
            }
        }
        w.score_death(self, slayer);
        let slain_by = slayer.and_then(|k| w.entities.get(k)).map(crate::plugins::being);
        if let Some(k) = slayer {
            if let Some(kind) = w.entities.get(k).map(|k| k.kind) {
                self.count(Stat::killed_by(kind), 1);
            }
            if k != self.id {
                w.count(k, Stat::general(if self.player().is_some() { custom_stat::PLAYER_KILLS } else { custom_stat::MOB_KILLS }), 1);
            }
        }
        // Whoever dealt the last blow is not always the one who gets the points for it.
        if let Some(f) = by.foe(w).filter(|f| f.player && self.player().is_none()) {
            w.count(f.id, Stat::killed(self.kind), 1);
        }
        if self.player().is_some() {
            crate::player::died(self, w, by, passing);
            if w.heeds(On::Died) {
                let ev = Event { target: Some(crate::plugins::being(self)), by: slain_by, ..crate::plugins::event(On::Died) };
                crate::plugins::tell(Some(self), w, ev);
            }
        } else {
            if w.heeds(On::Dying) {
                if !self.die_with_plugins(w, by, slain_by.clone()) {
                    return;
                }
            } else {
                super::mob::died(self, w, by);
            }
            if w.heeds(On::Killed) {
                let ev = Event { target: Some(crate::plugins::being(self)), by: slain_by, ..crate::plugins::event(On::Killed) };
                crate::plugins::tell(Some(self), w, ev);
            }
        }
        w.notice_at(vs_data::ids::game_event::ENTITY_DIE, self.pos, self, None);
        self.event_all(w, 3);
        self.pose = Pose::Dying;
        if self.kind == entity::ENDER_DRAGON {
            self.living.iter_mut().for_each(|l| l.dead = false);
            super::ai::dragon::falls(self, w);
        }
    }

    /// Plugins do not let them die.
    pub(crate) fn stay_alive(&mut self) {
        if let Some(l) = &mut self.living {
            l.dead = false;
            l.health = l.health.max(1.0);
        }
    }

    /// Collects what a mob leaves instead of dropping it, for plugins to change or refuse.
    fn die_with_plugins(&mut self, w: &mut World, by: Harm, slayer: Option<vs_plugin::kit::Being>) -> bool {
        let worn = Gear::ALL.map(|g| self.gear(g).clone());
        let before = w.caught.replace(Default::default());
        super::mob::died(self, w, by);
        let Some((drops, xp)) = std::mem::replace(&mut w.caught, before) else { return true };
        let ev = Event {
            target: Some(crate::plugins::being(self)),
            by: slayer.or_else(|| by.foe(w).map(|f| crate::plugins::foe(w, &f))),
            screen: data().entries("damage_type").get(by.kind as usize).cloned().unwrap_or_default(),
            number: xp as f64,
            list: direct(w, &by),
            data: crate::paper::pack_items(&drops),
            ..crate::plugins::event(On::Dying)
        };
        let Ok(ev) = crate::plugins::ask(Some(self), w, ev) else {
            self.stay_alive();
            for (g, s) in Gear::ALL.into_iter().zip(worn) {
                self.gear_mut(g).into_iter().for_each(|t| *t = s.clone());
            }
            return false;
        };
        let drops = if ev.list.iter().any(|f| f == "other drops") { crate::paper::unpack_items(&ev.data) } else { drops };
        drops.into_iter().for_each(|s| w.spawn_item(self.pos, s));
        w.spawn_experience(self.pos, ev.number as i32);
        true
    }

    /// What the list of loot for its kind gives.
    pub fn drop_loot_of(&mut self, w: &mut World, by: &Harm) {
        let by_player = self.living.as_ref().is_some_and(|l| l.credit > 0);
        if w.env.rules.mob_drops && !self.is_child() {
            let case = Case {
                pos: self.block(),
                this: Some(self.describe(w)),
                attacker: by.foe(w).map(|f| f.who),
                direct: if by.direct == by.by { by.foe(w).map(|f| f.who) } else { by.direct.and_then(|b| w.entities.get(b)).map(|e| e.describe(w)) },
                by_player,
                damage: Some(by.kind),
                others: [Some(self.id), by.by, by.direct],
                me: Some(self),
                ..Case::default()
            };
            let own = self.whim.as_ref().and_then(|w| Some((w.loot.clone()?, w.loot_seed)));
            let all = match own {
                Some((l, 0)) => w.loot(&l, &case),
                Some((l, seed)) => w.seeded_loot(&l, seed, &case).0,
                None => w.loot(&format!("entities/{}", self.info().name), &case),
            };
            for s in all {
                w.spawn_item(self.pos, s);
            }
        }
    }

    /// Loot and experience of a killed mob.
    pub fn drop_loot(&mut self, w: &mut World, by: &Harm, experience: i32) {
        let by_player = self.living.as_ref().is_some_and(|l| l.credit > 0);
        self.drop_loot_of(w, by);
        for g in Gear::ALL {
            let keep = super::mob::drops_gear(self, g, by_player);
            if let Some(s) = self.gear_mut(g) {
                let s = s.take();
                if keep && !s.is_empty() && !crate::charms::vanishes(&s) {
                    w.spawn_item(self.pos, s);
                }
            }
        }
        if by_player && w.env.rules.mob_drops && (!self.is_child() || self.kind == vs_data::ids::entity::HOGLIN) {
            w.spawn_experience(self.pos, experience);
        }
    }

    /// Uses up an item by `n`, which may break it.
    pub fn wear_down(&mut self, w: &mut World, g: Gear, n: i32) {
        if self.player().is_some_and(|p| p.mode == crate::player::Mode::Creative) {
            return;
        }
        let armor = Gear::ARMOR.contains(&g);
        let level = self.gear(g).enchantment(Some(ENCHANTS.unbreaking));
        let mut n = n;
        if level > 0 {
            // Unbreaking on armour works less often.
            let spared = (0..n).filter(|_| (!armor || self.rng.next_float() >= 0.6) && self.rng.next_int_bounded(level + 1) > 0).count() as i32;
            n -= spared;
        }
        if crate::charms::any() {
            n = crate::charms::change(w, crate::charms::What::Wear, self.gear(g), n as f32, Default::default()) as i32;
        }
        let (who, worn_by_player) = (self.id, self.player().is_some());
        if worn_by_player && n > 0 && rare::on(Rare::WearItem) && self.gear(g).max_damage() > 0 {
            let ev = rare::with_item(Event { number: n as f64, ..rare::some() }, self.gear(g));
            let Some(ev) = w.rare(Some(self), Rare::WearItem, ev) else { return };
            n = ev.number as i32;
        }
        let Some(s) = self.gear_mut(g) else { return };
        if n <= 0 || s.is_empty() || s.max_damage() == 0 {
            return;
        }
        if worn_by_player {
            w.feat(who, Feat::Wore(s.item));
        }
        let d = s.damage() + n;
        if d >= s.max_damage() {
            let (what, broken) = (s.item, s.with_count(1));
            s.shrink(1);
            if worn_by_player {
                w.rarely(Some(self), Rare::BreakItem, |_, _| rare::with_item(rare::some(), &broken));
            }
            self.count(Stat::broken(what), 1);
            let code = match g {
                Gear::Hand => 47,
                Gear::OffHand => 48,
                Gear::Head => 49,
                Gear::Chest => 50,
                Gear::Legs => 51,
                Gear::Feet => 52,
                Gear::Body => 65,
                Gear::Saddle => 68,
            };
            self.event_all(w, code);
        } else {
            s.set_damage(d);
        }
    }

    // ---- falling ----

    /// `causeFallDamage`. Returns whether it hurt.
    pub fn land(&mut self, w: &mut World, mut far: f64, factor: f32, by: Harm) -> bool {
        if matches!(self.body, Body::Falling(_)) {
            return super::falling::hit(self, w, far);
        }
        for r in self.riders.clone() {
            w.with_entity(r, |w, r| r.land(w, far, factor, by));
        }
        if self.living.is_none() || self.tag(EntityTag::FallDamageImmune) || self.player().is_some_and(|p| p.mode.may_fly() || p.let_fly) {
            return false;
        }
        if far >= 2.0 {
            self.count(Stat::general(custom_stat::FALL_ONE_CM), (far * 100.0).round() as i32);
        }
        let y = self.pos[1];
        if let Some(p) = self.player_mut()
            && let Some(c) = p.cushion
        {
            far = far.min(c - y);
            if far <= 0.0 || p.grace == 0 {
                (p.cushion, p.grace) = (None, 0);
            }
        }
        let power = far + 1.0e-6 - self.attr(attr::SAFE_FALL_DISTANCE);
        let mut n = (power * factor as f64 * self.attr(attr::FALL_DAMAGE_MULTIPLIER)).floor() as i32;
        n -= match self.kind {
            entity::GOAT => 10,
            entity::FROG => 5,
            _ => 0,
        };
        if n <= 0 {
            return false;
        }
        if let Some(p) = self.player_mut() {
            (p.cushion, p.grace) = (None, 0);
        }
        let player = self.player().is_some();
        let s = match (n > 4, player) {
            (true, true) => sound::ENTITY_PLAYER_BIG_FALL,
            (false, true) => sound::ENTITY_PLAYER_SMALL_FALL,
            (true, false) => sound::ENTITY_GENERIC_BIG_FALL,
            (false, false) => sound::ENTITY_GENERIC_SMALL_FALL,
        };
        self.sound(w, s, 1.0, 1.0);
        let below = w.get(block_at([self.pos[0], self.pos[1] - 0.2f32 as f64, self.pos[2]]));
        if !below.is_air() {
            let b = below.block_info();
            self.sound(w, b.fall_sound as u16, b.volume * 0.5, b.pitch * 0.75);
        }
        self.hurt(w, by, n as f32);
        true
    }

    // ---- every tick ----

    /// `LivingEntity.baseTick` after the part common to all entities.
    pub fn tick_living(&mut self, w: &mut World) {
        if self.living.is_none() {
            return;
        }
        crate::charms::tick(self, w);
        if !self.is_dead() {
            if self.in_wall(w) {
                self.hurt(w, Harm::plain(damage::IN_WALL), 1.0);
            } else if self.player().is_some() && !w.env.border().has_box(&self.aabb()) {
                let b = w.env.border();
                let (far, damage) = (b.distance(self.pos[0], self.pos[2]) + b.safe, b.damage);
                if far < 0.0 && damage > 0.0 {
                    self.hurt(w, Harm::plain(damage::OUTSIDE_BORDER), (-far * damage).floor().max(1.0) as f32);
                }
            }
            let bubble = || w.get(block_at(self.eyes())).is(block::BUBBLE_COLUMN);
            if self.water.eyes && !bubble() {
                let breathes = self.tag(EntityTag::CanBreatheUnderWater)
                    || super::ai::sulfur::full(self)
                    || self.effect(effect::WATER_BREATHING).is_some()
                    || self.effect(effect::CONDUIT_POWER).is_some()
                    || self.effect(effect::BREATH_OF_THE_NAUTILUS).is_some()
                    || self.player().is_some_and(|p| p.mode.invulnerable());
                if !breathes {
                    let bonus = self.attr(attr::OXYGEN_BONUS);
                    if bonus <= 0.0 || self.rng.next_double() < 1.0 / (bonus + 1.0) {
                        self.set_air(w, self.air - 1);
                    }
                    if self.air <= -20 {
                        self.set_air(w, 0);
                        self.event_all(w, 67);
                        self.hurt(w, Harm::plain(damage::DROWN), 2.0);
                    }
                } else if self.air < self.most_air() && !super::ai::dries_out(self.kind) && self.breath_refills() {
                    self.set_air(w, (self.air + 4).min(self.most_air()));
                }
                if self.vehicle.and_then(|v| w.entities.get(v)).is_some_and(|v| v.tag(EntityTag::DismountsUnderwater)) {
                    w.dismount(self);
                }
            } else if self.air < self.most_air() && !super::ai::dries_out(self.kind) {
                self.set_air(w, (self.air + 4).min(self.most_air()));
            }
            let here = self.block();
            if let Some(l) = &mut self.living
                && l.trod != Some(here)
            {
                l.trod = Some(here);
                self.trod(w);
            }
        }
        let Some(l) = &mut self.living else { return };
        l.hurt_time = (l.hurt_time - 1).max(0);
        l.cooldown = (l.cooldown - 1).max(0);
        if l.health <= 0.0 && self.player().is_none() {
            self.fade(w);
        }
        let Some(l) = &mut self.living else { return };
        if l.credit > 0 {
            l.credit -= 1;
        } else {
            l.killer = None;
        }
        if l.attacker.is_some_and(|a| self.ticks - l.attacked_at > 100 || w.entities.get(a).is_none_or(Entity::is_dead)) {
            l.attacker = None;
        }
        self.tick_effects(w);
    }

    fn fade(&mut self, w: &mut World) {
        let Some(l) = &mut self.living else { return };
        if self.kind == entity::ENDER_DRAGON {
            return super::ai::dragon::fade(self, w);
        }
        l.death_time += 1;
        let time = l.death_time;
        if self.kind == entity::CREAKING && self.m().more.as_ref().is_some_and(|m| m.torn) {
            if time > 45 {
                crate::blocks::heart::crumble(self, w);
            }
        } else if time >= 20 {
            self.event_all(w, 60);
            super::mob::split(self, w);
            self.part(w);
            self.removed = true;
        }
    }

    /// Freezing in powder snow or from the effect of that name.
    pub fn tick_frost(&mut self, w: &mut World) {
        let chilled = self.effect(effect::FREEZING).is_some();
        if self.frozen > 0 && (!self.in_powder_snow && !chilled || !self.can_freeze()) {
            self.frozen = (self.frozen - 2).max(0);
        }
        if let Some(l) = &mut self.living
            && l.slowed_by != self.frozen
        {
            l.slowed_by = self.frozen;
            self.work_out_attributes();
        }
        if self.frozen >= 140 && self.ticks % 40 == 0 && self.can_freeze() {
            self.hurt(w, Harm::plain(damage::FREEZE), if chilled { 1.5 } else { 1.0 });
        }
    }

    /// `pushEntities`: living things do not like to share their place.
    pub fn push_others(&mut self, w: &mut World) {
        // While the game is frozen, players go on, but leave others alone.
        if self.is_spectator() || self.flags.apart || self.player().is_some() && w.env.still {
            return;
        }
        let id = self.id;
        let (mine, kind) = (self.pos, self.kind);
        let near = w.entities.find(&self.aabb(), |o| {
            o.id != id
                && match kind {
                    entity::BAT => false,
                    // They only get into the way of carts.
                    entity::ARMOR_STAND => o.kind == entity::MINECART && crate::geo::dist2(mine, o.pos) <= 0.2,
                    _ => o.pushable(w),
                }
                && w.may_shove(self, o)
        });
        if near.is_empty() {
            return;
        }
        let most = w.env.rules.max_cramming;
        if most > 0 && near.len() as i32 >= most && self.rng.next_int_bounded(4) == 0 {
            let free = near.iter().filter(|o| w.entities.get(**o).is_some_and(|o| o.vehicle.is_none())).count();
            if free as i32 >= most {
                self.hurt(w, Harm::plain(damage::CRAMMING), 6.0);
            }
        }
        let movable = self.pushable(w);
        for o in near {
            match kind {
                entity::WARDEN if !self.has_bit(super::mob::bit::NO_AI) => super::ai::warden::bumped(self, w, o),
                entity::IRON_GOLEM => super::ai::golem_bumped(self, w, o),
                entity::PARROT if w.entities.player(o).is_some() => continue,
                _ => {}
            }
            let together = self.rides_with(w, o);
            if let Some(o) = w.entities.get_mut(o) {
                o.meets(self, together, movable);
            }
            if self.kind == entity::SULFUR_CUBE {
                w.with_entity(o, |w, o| super::ai::sulfur::burns(self, w, o));
            }
        }
    }

    pub fn pushable(&self, w: &World) -> bool {
        use entity::*;
        if self.flags.apart {
            return false;
        }
        match self.kind {
            BAT | ARMOR_STAND | ENDER_DRAGON | SHULKER => false,
            PARROT => true,
            // Even dead ones.
            k if super::vehicle::is_horse(k) => self.riders.is_empty(),
            CREAKING if super::mob::of(self).and_then(|m| m.more.as_ref()).is_some_and(|m| m.frozen) => false,
            WARDEN if matches!(self.pose, Pose::Digging | Pose::Emerging) => false,
            _ => self.living.is_some() && !self.is_dead() && !self.is_spectator() && !self.climbing(w) || self.is_vehicle_kind(),
        }
    }

    pub fn climbing(&self, w: &World) -> bool {
        if self.is_spectator() {
            return false;
        }
        let p = self.block();
        let s = w.get(p);
        if s.tag(T::Climbable) {
            return true;
        }
        if !matches!(s.kind(), Kind::TrapDoorBlock | Kind::WeatheringCopperTrapDoorBlock) || !s.on(Prop::Open) {
            return false;
        }
        let below = w.get(BlockPos::new(p.x, p.y - 1, p.z));
        below.is(block::LADDER) && below.val(Prop::Facing) == s.val(Prop::Facing)
    }

    fn jump_power(&self, w: &World, share: f32) -> f32 {
        let here = w.get(self.block()).block_info().jump;
        let below = self.floor_block(w).block_info().jump;
        let f = if here == 1.0 { below } else { here };
        let boost = self.effect(effect::JUMP_BOOST).map_or(0.0, |e| 0.1 * (e.level + 1) as f32);
        self.attr(attr::JUMP_STRENGTH) as f32 * share * f + boost
    }

    /// Changes how much air is left, if no plugin says otherwise.
    pub fn set_air(&mut self, w: &mut World, n: i32) {
        if n == self.air {
            return;
        }
        if !rare::on(Rare::Air) {
            self.air = n;
        } else if let Some(ev) = w.rare_ok_ev(self, Rare::Air, n) {
            self.air = ev;
        }
    }

    pub fn jump(&mut self, w: &mut World) {
        if self.player().is_none() && !w.rare_ok(Some(&mut *self), Rare::MobJump, |_, e| e.map_or_else(rare::some, rare::about)) {
            return;
        }
        let (share, push) = if self.kind == entity::RABBIT { super::ai::hop_power(self) } else { (1.0, false) };
        let power = self.jump_power(w, share);
        if power <= 1.0e-5 {
            return;
        }
        self.vel[1] = match self.kind {
            // Cubes ignore how fast they rise already.
            entity::SLIME | entity::SULFUR_CUBE => power as f64,
            entity::MAGMA_CUBE => (power + self.m().size as f32 * 0.1) as f64,
            _ => self.vel[1].max(power as f64),
        };
        if self.flags.sprinting {
            let a = (self.yaw * (std::f32::consts::PI / 180.0)) as f64;
            self.vel[0] += -mth::sin(a) as f64 * 0.2;
            self.vel[2] += mth::cos(a) as f64 * 0.2;
        }
        if push && crate::geo::flat2(self.vel) < 0.01 {
            let up = if self.is_baby() { 0.5 } else { 1.5 };
            self.vel = crate::geo::add(self.vel, super::physics::input_vector([0.0, up, 1.0], 0.1, self.yaw));
        }
        self.needs_sync = true;
    }

    /// `aiStep` up to where a mob thinks: tiny speeds end, and what it wanted to do last fades a little.
    pub fn ease_off(&mut self) {
        for a in 0..3 {
            if self.vel[a].abs() < 0.003 {
                self.vel[a] = 0.0;
            }
        }
        if let Some(l) = &mut self.living {
            l.input[0] *= 0.98f32 as f64;
            l.input[2] *= 0.98f32 as f64;
        }
    }

    /// `aiStep` from the jump on, for everything the server moves itself.
    pub fn tick_movement(&mut self, w: &mut World) {
        let least = if self.on_ground { self.shallow() } else { 0.0 };
        let Some(l) = &mut self.living else { return };
        l.jump_delay = (l.jump_delay - 1).max(0);
        if l.jumping {
            let (water, lava) = (self.water.height > least, self.lava.height > least);
            if water || lava {
                if self.kind == entity::MAGMA_CUBE && !water {
                    self.vel[1] = (0.22 + self.m().size as f32 * 0.05) as f64;
                    self.needs_sync = true;
                } else {
                    self.vel[1] += match self.kind {
                        entity::BEE => 0.01,
                        k if super::ai::floats(k) => 0.04f32 as f64,
                        _ => 0.3,
                    };
                }
            } else if self.on_ground && l.jump_delay == 0 {
                l.jump_delay = 10;
                self.jump(w);
                if self.kind == entity::RABBIT {
                    self.event(w, 1);
                }
            }
        } else {
            l.jump_delay = 0;
        }
        if self.effect(effect::SLOW_FALLING).is_some() || self.effect(effect::LEVITATION).is_some() {
            self.fall = 0.0;
        }
        let input = self.living.as_ref().map_or([0.0; 3], |l| l.input);
        if super::ai::drift(self, w, input) {
            // Fish, squids and ghasts move in their own way.
        } else if self.in_water() || self.in_lava() && self.kind != entity::STRIDER {
            self.swim(w, input);
            super::ai::sulfur::buoy(self);
        } else {
            self.walk(w, input);
        }
        self.touch_blocks(w);
        self.tick_frost(w);
        if !w.env.still || self.player().is_none() {
            self.push_others(w);
        }
        if self.kind == entity::RABBIT {
            super::ai::end_hop(self);
        }
    }

    /// `getFluidJumpThreshold`.
    fn shallow(&self) -> f64 {
        if self.kind == entity::SULFUR_CUBE {
            self.height as f64 * 0.2
        } else if self.kind == entity::BREEZE {
            self.eye as f64
        } else if self.eye < 0.4 {
            0.0
        } else {
            0.4
        }
    }

    pub fn fall_speed(&self) -> f64 {
        let g = self.gravity();
        if self.vel[1] <= 0.0 && self.effect(effect::SLOW_FALLING).is_some() { g.min(0.01) } else { g }
    }

    fn accelerate(&mut self, speed: f32, input: V3) {
        self.vel = crate::geo::add(self.vel, input_vector(input, speed, self.yaw));
    }

    fn walk(&mut self, w: &mut World, input: V3) {
        if self.kind == entity::ARMOR_STAND && self.no_physics {
            return;
        }
        let below = self.ground_block(w, 0.500001);
        let grip = if self.on_ground { eased(w.get(below).block_info().friction, self.attr(attr::FRICTION_MODIFIER)) } else { 1.0 };
        let own = self.living.as_ref().map_or(0.0, |l| l.speed);
        let speed = if !self.on_ground {
            0.02
        } else if grip as f64 > 0.6 {
            own * (0.216_000_02 / (grip * grip * grip))
        } else {
            own
        };
        self.accelerate(speed, input);
        if self.climbing(w) {
            self.fall = 0.0;
            let most = 0.15f32 as f64;
            self.vel = [self.vel[0].clamp(-most, most), self.vel[1].max(-most), self.vel[2].clamp(-most, most)];
        }
        self.travel(w, Mover::Own, self.vel);
        let jumping = self.player().is_none() && self.living.as_ref().is_some_and(|l| l.jumping);
        if (self.hit_wall || jumping) && (self.climbing(w) || self.was_in_powder_snow && Mover3::of(self).on_snow) {
            self.vel[1] = 0.2;
        }
        let mut up = self.vel[1];
        match self.effect(effect::LEVITATION) {
            Some(e) => up += (0.05 * (e.level + 1) as f64 - up) * 0.2,
            None => up -= self.fall_speed(),
        }
        if self.slides() || self.living.as_ref().is_some_and(|l| l.glides) {
            self.vel[1] = up;
            return;
        }
        let air = eased(0.91, self.attr(attr::AIR_DRAG_MODIFIER));
        let drag = (grip * air) as f64;
        self.vel = [self.vel[0] * drag, up * self.air_drag() as f64, self.vel[2] * drag];
    }

    /// `Player.travel` on the server: works out where a player would go on its own. Only the speed and the fall count,
    /// since the client decides about the place.
    pub fn drift_along(&mut self, w: &mut World, flying: bool) {
        let rise = self.vel[1];
        if self.flags.swimming {
            let look = super::look_vector(self.yaw, self.pitch)[1];
            let p = self.pos;
            if look <= 0.0 || w.get(block_at([p[0], p[1] + 1.0 - 0.1, p[2]])).has_fluid() {
                self.vel[1] += (look - rise) * if look < -0.2 { 0.085 } else { 0.06 };
            }
        }
        if (self.in_water() || self.in_lava()) && !flying {
            self.swim(w, [0.0; 3]);
        } else if self.flags.gliding && !self.climbing(w) {
            self.soar(w);
        } else {
            self.walk(w, [0.0; 3]);
            self.glide(w, false);
        }
        if flying {
            self.vel[1] = rise * 0.6;
        }
    }

    /// Begins or ends flying with elytra, if plugins let it.
    #[inline]
    pub fn glide(&mut self, w: &mut World, on: bool) {
        if self.flags.gliding != on && w.rare_ok(Some(&mut *self), Rare::Glide, |_, e| Event { number: on as i32 as f64, ..e.map_or_else(rare::some, rare::about) }) {
            self.flags.gliding = on;
        }
    }

    /// `travelFallFlying`.
    fn soar(&mut self, w: &mut World) {
        let look = super::look_vector(self.yaw, self.pitch);
        let lean = self.pitch * (std::f32::consts::PI / 180.0);
        let (ahead, before) = (flat2(look).sqrt(), flat2(self.vel).sqrt());
        let lift = (lean as f64).cos().powi(2);
        let mut v = self.vel;
        v[1] += self.fall_speed() * (lift * 0.75 - 1.0);
        if ahead > 0.0 {
            if v[1] < 0.0 {
                let k = v[1] * -0.1 * lift;
                v = [v[0] + look[0] * k / ahead, v[1] + k, v[2] + look[2] * k / ahead];
            }
            if lean < 0.0 {
                let k = before * -vs_math::mth::sin(lean as f64) as f64 * 0.04;
                v = [v[0] - look[0] * k / ahead, v[1] + k * 3.2, v[2] - look[2] * k / ahead];
            }
            v[0] += (look[0] / ahead * before - v[0]) * 0.1;
            v[2] += (look[2] / ahead * before - v[2]) * 0.1;
        }
        self.vel = [v[0] * 0.99f32 as f64, v[1] * 0.98f32 as f64, v[2] * 0.99f32 as f64];
        self.travel(w, Mover::Own, self.vel);
        let crash = ((before - flat2(self.vel).sqrt()) * 10.0 - 3.0) as f32;
        if self.hit_wall && crash > 0.0 {
            let s = if crash as i32 > 4 { sound::ENTITY_PLAYER_BIG_FALL } else { sound::ENTITY_PLAYER_SMALL_FALL };
            self.sound(w, s, 1.0, 1.0);
            self.hurt(w, Harm::plain(damage::FLY_INTO_WALL), crash);
        }
    }

    fn swim(&mut self, w: &mut World, input: V3) {
        let falling = self.vel[1] <= 0.0;
        let old = self.pos[1];
        let g = self.fall_speed();
        let sink = |v: f64| {
            if falling && (v - 0.005).abs() >= 0.003 && (v - g / 16.0).abs() < 0.003 { -0.003 } else { v - g / 16.0 }
        };
        if self.in_water() {
            let mut slow = match self.kind {
                _ if self.flags.sprinting => 0.9,
                entity::POLAR_BEAR => 0.98,
                entity::SKELETON_HORSE => 0.96,
                _ => 0.8f32,
            };
            let mut speed = 0.02f32;
            let mut skill = self.attr(attr::WATER_MOVEMENT_EFFICIENCY) as f32;
            if !self.on_ground {
                skill *= 0.5;
            }
            if skill > 0.0 {
                slow += (0.546_000_06 - slow) * skill;
                speed += (self.living.as_ref().map_or(0.0, |l| l.speed) - speed) * skill;
            }
            self.accelerate(speed, input);
            self.travel(w, Mover::Own, self.vel);
            if self.hit_wall && self.climbing(w) {
                self.vel[1] = 0.2;
            }
            self.vel = [self.vel[0] * slow as f64, self.vel[1] * 0.8f32 as f64, self.vel[2] * slow as f64];
            if g != 0.0 && !self.flags.sprinting {
                self.vel[1] = sink(self.vel[1]);
            }
        } else {
            self.accelerate(0.02, input);
            self.travel(w, Mover::Own, self.vel);
            let shallow = self.shallow();
            if self.lava.height <= shallow {
                self.vel = [self.vel[0] * 0.5, self.vel[1] * 0.8f32 as f64, self.vel[2] * 0.5];
                if g != 0.0 && !self.flags.sprinting {
                    self.vel[1] = sink(self.vel[1]);
                }
            } else {
                self.vel = scale(self.vel, 0.5);
            }
            self.vel[1] -= g / 4.0;
        }
        // Climbs out of the fluid when there is room above the edge.
        let eager = self.living.as_ref().is_some_and(|l| l.jumping) || self.flags.swimming;
        if self.hit_wall && (eager || super::vehicle::driver(self, w).is_some()) {
            let up = self.vel[1] + 0.6f32 as f64 - self.pos[1] + old;
            let b = crate::geo::shifted(self.aabb(), [self.vel[0], up, self.vel[2]]);
            if w.is_free(&grow(b, 0.0), Mover3::of(self), self.id) && !w.any_liquid(&b) {
                self.vel[1] = 0.3f32 as f64;
            }
        }
    }

    /// Young and not a monster: leaves nothing behind.
    pub fn is_child(&self) -> bool {
        self.is_baby() && super::mob::of(self).is_some_and(|m| m.brain.ageable)
    }

    pub fn is_baby(&self) -> bool {
        matches!(&self.body, Body::Mob(m) if m.age < 0)
    }

    pub fn wake(&mut self, w: &mut World) {
        if let Some(l) = &mut self.living
            && let Some(p) = l.sleeping.take()
        {
            crate::player::left_bed(self, w, p);
        }
    }
}

/// The `update_mob_effect` packet. `blend` lets it come on slowly.
pub fn effect_packet(id: i32, e: &Effect, blend: bool) -> Writer {
    let mut w = Writer::packet(play_out::UPDATE_MOB_EFFECT);
    w.varint(id).varint(e.kind as i32).varint(e.level).varint(e.time);
    w.u8(e.ambient as u8 | (e.visible as u8) << 1 | (e.visible as u8) << 2 | (blend as u8) << 3);
    w
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    Ambient,
    Hurt,
    Burnt,
    Drowned,
    Pricked,
    Frozen,
    Death,
    /// Raiders that have won.
    Cheer,
}

fn cheer(kind: u16) -> Option<u16> {
    match kind {
        entity::PILLAGER => Some(sound::ENTITY_PILLAGER_CELEBRATE),
        entity::VINDICATOR => Some(sound::ENTITY_VINDICATOR_CELEBRATE),
        entity::EVOKER => Some(sound::ENTITY_EVOKER_CELEBRATE),
        entity::RAVAGER => Some(sound::ENTITY_RAVAGER_CELEBRATE),
        entity::WITCH => Some(sound::ENTITY_WITCH_CELEBRATE),
        entity::VILLAGER => Some(sound::ENTITY_VILLAGER_CELEBRATE),
        _ => None,
    }
}

/// Statistics count damage in tenths.
pub fn tenths(n: f32) -> i32 {
    (n * 10.0).round() as i32
}

fn hurt_voice(kind: u8) -> Voice {
    let is = |t| data().damage_tag(t, kind);
    if is(D::IsFire) {
        Voice::Burnt
    } else if is(D::IsDrowning) {
        Voice::Drowned
    } else if is(D::IsFreezing) {
        Voice::Frozen
    } else if kind == damage::SWEET_BERRY_BUSH {
        Voice::Pricked
    } else {
        Voice::Hurt
    }
}

impl Entity {
    pub fn voice(&mut self, w: &mut World, v: Voice) {
        if let (Voice::Ambient, Some((s, loud))) = (v, super::ai::habits::ambient(self, w)) {
            let pitch = self.spread() * 0.2 + if self.is_baby() { 1.5 } else { 1.0 };
            return self.sound(w, s, loud, pitch);
        }
        match self.words(w, v) {
            Ok(None) => return,
            Ok(Some(s)) => return self.say(w, s),
            Err(()) => {}
        }
        let s = if self.player().is_some() {
            Some(match v {
                Voice::Burnt => sound::ENTITY_PLAYER_HURT_ON_FIRE,
                Voice::Drowned => sound::ENTITY_PLAYER_HURT_DROWN,
                Voice::Pricked => sound::ENTITY_PLAYER_HURT_SWEET_BERRY_BUSH,
                Voice::Frozen => sound::ENTITY_PLAYER_HURT_FREEZE,
                Voice::Death => sound::ENTITY_PLAYER_DEATH,
                _ => sound::ENTITY_PLAYER_HURT,
            })
        } else {
            let i = self.info();
            match v {
                Voice::Cheer => cheer(self.kind).or(i.ambient_sound),
                Voice::Ambient if super::ai::nether::belongs(self.kind) => super::ai::nether::sound(self, w, true),
                Voice::Ambient if self.kind == entity::STRIDER && super::ai::nether::distracted(self) => None,
                Voice::Ambient if self.kind == entity::SHULKER && super::ai::shulker::closed(self) => None,
                Voice::Ambient if self.kind == entity::ENDERMAN && self.has_bit(super::mob::bit::CREEPY) => Some(sound::ENTITY_ENDERMAN_SCREAM),
                Voice::Ambient => i.ambient_sound,
                Voice::Death => i.death_sound,
                _ if super::ai::sulfur::is_cube(self.kind) => Some(super::ai::sulfur::voice(self, v)),
                _ if self.kind == entity::SHULKER && !super::ai::shulker::closed(self) => Some(sound::ENTITY_SHULKER_HURT),
                _ => i.hurt_sound,
            }
        };
        if let Some(s) = s {
            self.say(w, s);
        }
    }
}

impl Entity {
    /// What loot tables may want to know about this entity.
    pub fn describe(&self, w: &World) -> Who {
        Who { vehicle: self.vehicle.and_then(|v| w.entities.get(v)).map(|v| v.kind), ..self.sketch() }
    }

    /// The same without what it rides on.
    pub fn sketch(&self) -> Who {
        use vs_data::ids::entity::*;
        const MOOSHROOMS: [&str; 2] = ["red", "brown"];
        let m = super::mob::of(self);
        let look = match (self.kind, m) {
            (SHEEP, Some(m)) => crate::menu::COLOURS[m.colour as usize & 15],
            (MOOSHROOM, Some(m)) => MOOSHROOMS[m.look as usize & 1],
            (CAT, Some(m)) => data().entries("cat_variant").get(m.look as usize).map_or("", |s| s.as_str()),
            (WOLF, Some(m)) => data().entries("wolf_variant").get(m.look as usize).map_or("", |s| s.as_str()),
            (FROG, Some(m)) => data().entries("frog_variant").get(m.look as usize).map_or("", |s| s.as_str()),
            _ => "",
        };
        let tool = self.gear(Gear::Hand);
        Who {
            kind: self.kind,
            on_fire: self.fire > 0,
            baby: self.is_baby(),
            vehicle: None,
            size: m.map_or(0, |m| m.size),
            look,
            sheared: self.has_bit(super::mob::bit::SHEARED),
            captain: crate::raid::is_captain(self) && crate::raid::band(self).is_some_and(|b| b.raid.is_none()),
            looting: tool.enchantment_named("looting"),
            smelts: tool.enchantment_named("fire_aspect") > 0,
        }
    }

    /// A player comes back: a new body with the old id.
    pub fn resume_after_respawn(&mut self, keep: bool) {
        let info = self.info();
        let mut new = Living::new(self.kind);
        if let Some(old) = &self.living {
            new.base = old.base;
        }
        self.living = Some(Box::new(new));
        self.work_out_attributes();
        let full = self.attr(attr::MAX_HEALTH) as f32;
        if let Some(l) = &mut self.living {
            l.health = full;
        }
        (self.width, self.height, self.eye, self.pose) = (info.width, info.height, info.eye, super::Pose::Standing);
        (self.fall, self.fire, self.frozen, self.air) = (0.0, 0, 0, self.most_air());
        (self.vel, self.stuck) = ([0.0; 3], [0.0; 3]);
        (self.flags, self.vehicle, self.boarding) = (super::Flags::default(), None, 0);
        self.riders.clear();
        self.moves.clear();
        (self.removed, self.first_tick) = (false, true);
        self.p().resume_after_respawn(keep);
    }
}

crate::saved!(Effect { kind, time, level, ambient, visible });
crate::saved!(Living { health, absorption, cooldown, last_hurt, hurt_time, death_time, effects, gear, base, sleeping, arrows });

/// What dealt a blow itself, like an arrow, as plugins want to know it.
pub(crate) fn direct(w: &World, by: &Harm) -> Vec<String> {
    match by.direct.filter(|d| by.by != Some(*d)).and_then(|d| w.entities.get(d)) {
        Some(e) => vec![crate::paper::uuid_text(e.uuid), data().entities[e.kind as usize].name.clone()],
        None => Vec::new(),
    }
}
