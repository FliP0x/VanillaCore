//! What plugins want otherwise about one entity, beyond what the game itself ever changes, and the moods of mobs in words that plugins use.
//! Hardly any entity has a `Whim`; without one everything goes by the rules.

use super::mob::{self, bit};
use super::shot::Shot;
use super::{Body, Entity, Pose};
use crate::geo::V3;
use vs_data::ids::entity;
use vs_net::nbt::{Compound, Nbt};

/// What a plugin may say about something that otherwise goes by the rules: 0 for nothing, 1 for yes, -1 for no.
type Says = i8;

#[derive(Clone, Debug, Default)]
pub struct Whim {
    /// Gone when its chunk is saved.
    pub unsaved: bool,
    /// Looks as if it burned, or as if it did not.
    pub burning: Says,
    pub in_sun: Says,
    /// Stays on peaceful.
    pub peaceful: Says,
    /// Slides on without friction, or not.
    pub slides: Says,
    /// Goes through walls.
    pub ghost: bool,
    pub pose: Option<i32>,
    pub air: Option<i32>,
    /// Ticks without harm after a hit.
    pub spared: Option<i32>,
    pub temper: Option<i32>,
    /// Creepers: ticks until they blow up, and how far that reaches. Ghasts: how strong their fireballs are.
    pub fuse: Option<i32>,
    pub power: Option<i32>,
    /// Carts and boats: how fast they go, and what is left of their speed each tick in the air and off the rails.
    pub speed: Option<f64>,
    pub flying: Option<[f64; 3]>,
    pub derailed: Option<[f64; 3]>,
    /// Whether what explodes sets fire to things.
    pub kindles: Says,
    /// What it drops instead of the usual, and the seed for that.
    pub loot: Option<String>,
    pub loot_seed: i64,
    /// Carts keep their speed without a rider.
    pub rolls: bool,
}

crate::saved!(Whim { unsaved, burning, in_sun, peaceful, slides, ghost, pose, air, spared, temper, fuse, power, kindles, loot, loot_seed, speed, flying, derailed, rolls });

#[inline]
fn or(s: Says, rule: bool) -> bool {
    if s == 0 { rule } else { s > 0 }
}

fn pose(n: i32) -> Option<Pose> {
    use Pose::*;
    [Standing, FallFlying, Sleeping, Swimming, SpinAttack, Crouching, LongJumping, Dying, Croaking, UsingTongue, Sitting, Roaring, Sniffing, Emerging, Digging, Sliding, Shooting, Inhaling].get(n as usize).copied()
}

impl Entity {
    pub fn whim(&mut self) -> &mut Whim {
        self.whim.get_or_insert_default()
    }

    /// Whether it is seen burning.
    #[inline]
    pub fn looks_burning(&self) -> bool {
        let rule = self.fire > 0 && !self.fire_immune();
        self.whim.as_ref().map_or(rule, |w| or(w.burning, rule))
    }

    #[inline]
    pub fn shown_pose(&self) -> Pose {
        self.whim.as_ref().and_then(|w| w.pose).and_then(pose).unwrap_or(self.pose)
    }

    #[inline]
    pub fn most_air(&self) -> i32 {
        self.whim.as_ref().and_then(|w| w.air).unwrap_or(300)
    }

    #[inline]
    pub fn most_spared(&self) -> i32 {
        self.whim.as_ref().and_then(|w| w.spared).unwrap_or(20)
    }

    pub fn burns_in_sun(&self) -> bool {
        let rule = self.tag(vs_data::ids::EntityTag::BurnInDaylight);
        self.whim.as_ref().map_or(rule, |w| or(w.in_sun, rule))
    }

    pub fn sets_fire(&self, rule: bool) -> bool {
        self.whim.as_ref().map_or(rule, |w| or(w.kindles, rule))
    }

    pub fn stays_on_peaceful(&self, rule: bool) -> bool {
        self.whim.as_ref().map_or(rule, |w| or(w.peaceful, rule))
    }

    #[inline]
    pub fn is_ghost(&self) -> bool {
        self.whim.as_ref().is_some_and(|w| w.ghost)
    }

    /// Whether it loses no speed by itself.
    #[inline]
    pub fn slides(&self) -> bool {
        self.whim.as_ref().is_some_and(|w| w.slides < 0)
    }
}

/// Mobs whose anger runs out.
fn grumbles(kind: u16) -> bool {
    matches!(kind, entity::WOLF | entity::BEE | entity::ZOMBIFIED_PIGLIN | entity::POLAR_BEAR | entity::ENDERMAN | entity::IRON_GOLEM)
}

/// Flags of mobs with a word for each.
fn flags(kind: u16) -> &'static [(&'static str, u32)] {
    use entity::*;
    match kind {
        ENDERMAN => &[("screams", bit::CREEPY), ("stared", bit::STARED_AT)],
        VEX | GHAST | PIGLIN | PILLAGER => &[("charging", bit::BUSY)],
        WOLF => &[("interested", bit::BUSY)],
        CAMEL | CAMEL_HUSK | NAUTILUS | ZOMBIE_NAUTILUS => &[("dashing", bit::BUSY)],
        CAT => &[("lying", bit::BUSY), ("head_up", bit::RESTING)],
        BAT => &[("BatFlags", bit::RESTING)],
        POLAR_BEAR => &[("standing", bit::REARING)],
        HORSE | DONKEY | MULE | LLAMA | TRADER_LLAMA | SKELETON_HORSE | ZOMBIE_HORSE => &[("rearing", bit::REARING)],
        AXOLOTL | COD | SALMON | TROPICAL_FISH | PUFFERFISH | TADPOLE | SULFUR_CUBE => &[("FromBucket", bit::STAYS)],
        OCELOT => &[("Trusting", bit::TAME)],
        _ => &[],
    }
}

/// How long a zombie or a skeleton still needs to turn into something else, or how long a pigling has been at it.
fn changing(e: &Entity) -> Option<i32> {
    let m = mob::of(e)?;
    let left = |n: i32, start: i32| if n >= start { start + mob::CHANGING - n } else { -1 };
    use entity::*;
    match e.kind {
        ZOMBIE | HUSK | DROWNED | FROSTBITE => Some(left(m.clock, mob::SOAKED).max(left(m.chill, mob::CHILLED))),
        SKELETON => Some(left(m.chill, mob::CHILLED)),
        ZOMBIE_VILLAGER => Some(if m.clock > 0 { m.clock } else { -1 }),
        PIGLIN | PIGLIN_BRUTE | HOGLIN => Some(m.clan.as_ref().map_or(0, |c| c.zombifies)),
        _ => None,
    }
}

fn change_in(e: &mut Entity, n: i32) {
    use entity::*;
    let kind = e.kind;
    let m = e.m();
    let at = |start: i32| if n < 0 { 0 } else { (start + mob::CHANGING - n).max(start) };
    match kind {
        ZOMBIE | HUSK => m.clock = at(mob::SOAKED),
        DROWNED | FROSTBITE | SKELETON => m.chill = at(mob::CHILLED),
        ZOMBIE_VILLAGER => m.clock = n.max(0),
        PIGLIN | PIGLIN_BRUTE | HOGLIN => m.clan.get_or_insert_default().zombifies = n.max(0),
        _ => {}
    }
}

pub fn describe(e: &Entity, now: i64, c: &mut Compound) {
    if let Some(w) = &e.whim {
        c.set("unsaved", w.unsaved);
        for (k, v) in [("visual_fire", w.burning), ("in_sun", w.in_sun), ("peaceful", w.peaceful), ("slides", w.slides)] {
            c.set(k, v);
        }
        c.set("ghost", w.ghost);
        for (k, v) in [("max_air", w.air), ("max_nodamage", w.spared), ("max_temper", w.temper), ("Fuse", w.fuse), ("ExplosionRadius", w.power), ("ExplosionPower", w.power)] {
            v.into_iter().for_each(|v| c.set(k, v));
        }
        w.speed.into_iter().for_each(|v| c.set("max_speed", v));
        for (k, v) in [("flying_drag", w.flying), ("derailed_drag", w.derailed)] {
            v.into_iter().for_each(|v| c.set(k, v.map(Nbt::Double).to_vec()));
        }
        c.set("rolls", w.rolls);
        if w.kindles != 0 {
            c.set("incendiary", w.kindles > 0);
        }
        if let Some(l) = &w.loot {
            c.set("DeathLootTable", l.as_str());
        }
        c.set("DeathLootTableSeed", w.loot_seed);
        c.set("fixed_pose", w.pose.is_some());
    }
    c.set("pose", format!("{:?}", e.shown_pose()));
    match &e.body {
        Body::Falling(f) => {
            c.set("DropItem", f.drops);
            c.set("HurtEntities", f.hurts.is_some());
            let (each, most) = f.hurts.unwrap_or((0.0, 40));
            c.set("FallHurtAmount", each);
            c.set("FallHurtMax", most);
            c.set("CancelDrop", f.breaks);
            c.set("BlockState", crate::block_entity::state_nbt(f.state));
        }
        Body::Tnt(t) => c.set("block_state", crate::block_entity::state_nbt(t.state)),
        Body::Shot(s) => {
            c.set("explosion_power", s.power);
            c.set("from_crossbow", s.from_crossbow);
            if let Some(i) = &s.weapon {
                c.set("weapon", crate::told::nbt(i));
            }
        }
        _ => {}
    }
    super::eye::describe(e, c);
    super::display::describe(e, c);
    let Some(m) = mob::of(e) else { return };
    super::ai::warden::describe(e, c);
    if let Some(t) = &m.trade {
        c.set("fame", t.rumours().into_iter().map(|(u, k, n)| Nbt::from(Compound::new().with("who", crate::claims::uuid(u)).with("what", k as i32).with("n", n))).collect::<Vec<_>>());
    }
    for (k, b) in flags(e.kind) {
        c.set(k, m.is(*b));
    }
    if let Some(n) = super::voice::name(e) {
        c.set("sound_variant", n);
    }
    c.set("idle", m.idle);
    c.set("aggressive", m.is(bit::ANGRY));
    if grumbles(e.kind) {
        c.set("AngerTicks", (m.anger - now).clamp(0, i32::MAX as i64) as i32);
    }
    if let Some(n) = changing(e) {
        c.set("converts", n);
    }
    if let Some(b) = &m.band {
        c.set("Wave", b.wave);
        c.set("PatrolLeader", b.leader);
        c.set("Patrolling", b.patrols);
        c.set("CanJoinRaid", b.joins);
        c.set("outside", b.outside);
        c.set("cheers", b.cheers);
        c.set("Johnny", b.johnny);
        c.set("spell", b.spell as i32);
        c.set("AttackTick", b.hit);
        c.set("StunTick", b.stun);
        c.set("RoarTick", b.roar);
    }
    if let Some(l) = &m.clan {
        c.set("IsImmuneToZombification", l.immune);
        c.set(if e.kind == entity::HOGLIN { "CannotBeHunted" } else { "CannotHunt" }, l.peaceful);
        c.set("dances", l.dances);
    }
    use entity::*;
    let more = m.more.as_ref();
    match e.kind {
        CREEPER => c.set("swell", m.swell),
        PHANTOM => c.set("Size", m.size),
        AXOLOTL => {
            c.set("Variant", m.look);
            c.set("playing_dead", m.wild.as_ref().is_some_and(|w| w.danger > 0));
        }
        SALMON => c.set("Variant", m.look),
        ALLAY => {
            c.set("dances", m.wild.as_ref().is_some_and(|w| w.dances));
            c.set("DuplicationCooldown", m.wild.as_ref().map_or(0, |w| w.twins) as i64);
        }
        FOX => c.set("fox", more.map_or(0, |x| x.flags) as i32),
        PANDA => {
            let k = more.map(|x| &x.kept);
            c.set("panda", k.map_or(0, |k| k.flags) as i32);
            c.set("unhappy", k.map_or(0, |k| k.unhappy));
            c.set("sneeze", k.map_or(0, |k| k.sneeze));
            c.set("eats", k.map_or(0, |k| k.eat));
        }
        BEE => {
            let (hive, tired, since) = more.map_or((0, 0, 0), |x| x.bee());
            c.set("CannotEnterHiveTicks", hive);
            c.set("TicksSincePollination", tired);
            c.set("TimeSinceSting", since);
            c.set("CropsGrownSincePollination", more.map_or(0, |x| x.grown));
        }
        STRIDER => c.set("shivers", m.look != 0),
        GLOW_SQUID => c.set("DarkTicksRemaining", m.clock),
        VEX => {
            if m.clock > 0 {
                c.set("life_ticks", m.clock);
            }
            if let Some(p) = m.home {
                c.set("bound_pos", Nbt::IntArray(vec![p.x, p.y, p.z]));
            }
        }
        ENDERMITE => c.set("Lifetime", m.clock),
        WANDERING_TRADER => c.set("DespawnDelay", m.clock),
        SHULKER => c.set("AttachFace", m.look as i8),
        WITHER => c.set("Invul", m.wither.as_ref().map_or(0, |w| w.birth)),
        ENDER_DRAGON => c.set("DragonPhase", m.dragon.as_ref().map_or(10, |d| d.phase)),
        _ => {}
    }
}

/// What Mojang's own files say about creepers and ghasts, for `/summon` as well.
pub fn told_bangs(e: &mut Entity, c: &Compound) {
    let int = |k: &str| c.int(k).map(|n| n as i32);
    match e.kind {
        entity::CREEPER => {
            if let Some(n) = int("Fuse") {
                e.whim().fuse = Some(n);
            }
            if let Some(n) = int("ExplosionRadius") {
                e.whim().power = Some(n);
            }
        }
        entity::GHAST => {
            if let Some(n) = int("ExplosionPower") {
                e.whim().power = Some(n);
            }
        }
        _ => {}
    }
    if let Some(l) = c.str("DeathLootTable") {
        let l = l.trim_start_matches("minecraft:");
        e.whim().loot = Some(l.to_owned()).filter(|l| !l.is_empty());
    }
    if let Some(n) = c.int("DeathLootTableSeed") {
        e.whim().loot_seed = n;
    }
    if let Some(n) = int("DarkTicksRemaining").filter(|_| e.kind == entity::GLOW_SQUID) {
        e.m().clock = n.max(0);
    }
}

pub fn state(n: &Nbt) -> Option<vs_data::State> {
    match n {
        Nbt::String(s) => crate::feature::template::state_of(s.trim_start_matches("minecraft:")),
        Nbt::Compound(c) => crate::block_entity::read_state(c),
        _ => None,
    }
}

pub fn told(e: &mut Entity, now: i64, c: &Compound) {
    let int = |k: &str| c.int(k).map(|n| n as i32);
    let on = |k: &str| c.int(k).map(|n| n != 0);
    let num = |k: &str| c.float(k).filter(|n| n.is_finite());
    let three = |k: &str| -> Option<V3> { if let [x, y, z] = c.list(k) { Some([x.as_float()?, y.as_float()?, z.as_float()?]) } else { None } };
    if let Some(v) = on("unsaved") {
        e.whim().unsaved = v;
    }
    for (k, to) in [("visual_fire", 0), ("in_sun", 1), ("peaceful", 2), ("slides", 3)] {
        if let Some(v) = int(k) {
            let w = e.whim();
            *[&mut w.burning, &mut w.in_sun, &mut w.peaceful, &mut w.slides][to] = v.clamp(-1, 1) as i8;
        }
    }
    if let Some(v) = on("ghost") {
        (e.whim().ghost, e.no_physics) = (v, v);
    }
    for (k, to) in [("max_air", 0), ("max_nodamage", 1), ("max_temper", 2)] {
        if let Some(v) = int(k) {
            let w = e.whim();
            *[&mut w.air, &mut w.spared, &mut w.temper][to] = Some(v);
        }
    }
    if let Some(v) = num("max_speed") {
        e.whim().speed = Some(v);
    }
    if let Some(v) = three("flying_drag") {
        e.whim().flying = Some(v);
    }
    if let Some(v) = three("derailed_drag") {
        e.whim().derailed = Some(v);
    }
    if let Some(v) = on("rolls") {
        e.whim().rolls = v;
    }
    if let Some(p) = int("new_pose") {
        e.pose = pose(p).unwrap_or(e.pose);
        if on("fixed_pose") == Some(true) {
            e.whim().pose = Some(p);
        } else if let Some(w) = &mut e.whim {
            w.pose = None;
        }
    }
    if let Some(v) = on("incendiary") {
        e.whim().kindles = if v { 1 } else { -1 };
    }
    super::eye::told(e, c);
    on("sneaks").into_iter().for_each(|v| e.flags.sneaking = v);
    on("swims").into_iter().for_each(|v| e.flags.swimming = v);
    told_bangs(e, c);
    match &mut e.body {
        Body::Falling(f) => {
            on("DropItem").into_iter().for_each(|v| f.drops = v);
            on("CancelDrop").into_iter().for_each(|v| f.breaks = v);
            if let Some(v) = on("HurtEntities") {
                f.hurts = v.then(|| f.hurts.unwrap_or((0.0, 40)));
            }
            if let Some(v) = num("FallHurtAmount") {
                f.hurts = Some((v as f32, f.hurts.map_or(40, |h| h.1)));
            }
            if let Some(v) = int("FallHurtMax") {
                f.hurts = Some((f.hurts.map_or(0.0, |h| h.0), v));
            }
            if let Some(s) = c.get("BlockState").and_then(state) {
                f.state = s;
            }
        }
        Body::Tnt(t) => {
            if let Some(s) = c.get("block_state").and_then(state) {
                t.state = s;
            }
        }
        Body::Shot(s) => shot(s, c),
        _ => {}
    }
    if mob::of(e).is_some() {
        moods(e, now, c);
    }
}

fn shot(s: &mut Shot, c: &Compound) {
    if let Some(v) = c.float("explosion_power").filter(|n| n.is_finite()) {
        s.power = v.clamp(0.0, 128.0) as f32;
    }
    if let Some(v) = c.int("from_crossbow") {
        s.from_crossbow = v != 0;
    }
    if let Some(i) = c.compound("weapon") {
        s.weapon = Some(crate::item::Stack::read_nbt(i)).filter(|i| !i.is_empty());
    }
}

fn moods(e: &mut Entity, now: i64, c: &Compound) {
    use entity::*;
    let kind = e.kind;
    let int = |k: &str| c.int(k).map(|n| n as i32);
    let on = |k: &str| c.int(k).map(|n| n != 0);
    if let Some(n) = c.str("sound_variant") {
        super::voice::told(e, n);
    }
    if let Some(n) = int("converts") {
        change_in(e, n);
    }
    let m = e.m();
    for (k, b) in flags(kind) {
        on(k).into_iter().for_each(|v| m.mark(*b, v));
    }
    int("idle").into_iter().for_each(|v| m.idle = v);
    on("aggressive").into_iter().for_each(|v| m.mark(bit::ANGRY, v));
    if let Some(n) = int("AngerTicks").filter(|_| grumbles(kind)) {
        m.anger = if n <= 0 { 0 } else { now + n as i64 };
    }
    if let Some(b) = &mut m.band {
        for (k, to) in [("Wave", &mut b.wave), ("outside", &mut b.outside), ("AttackTick", &mut b.hit), ("StunTick", &mut b.stun), ("RoarTick", &mut b.roar)] {
            int(k).into_iter().for_each(|v| *to = v);
        }
        for (k, to) in [("PatrolLeader", &mut b.leader), ("Patrolling", &mut b.patrols), ("CanJoinRaid", &mut b.joins), ("cheers", &mut b.cheers), ("Johnny", &mut b.johnny)] {
            on(k).into_iter().for_each(|v| *to = v);
        }
        int("spell").into_iter().for_each(|v| b.spell = v.clamp(0, 5) as u8);
    }
    if let Some(v) = on("dances") {
        match kind {
            PIGLIN => m.clan.get_or_insert_default().dances = v,
            ALLAY => m.wild.get_or_insert_default().dances = v,
            _ => {}
        }
    }
    match kind {
        CREEPER => int("swell").into_iter().for_each(|v| m.swell = v.max(0)),
        LLAMA | TRADER_LLAMA => int("Strength").into_iter().for_each(|v| m.size = v.clamp(1, 5)),
        AXOLOTL => {
            int("Variant").into_iter().for_each(|v| m.look = v.clamp(0, 4));
            on("playing_dead").into_iter().for_each(|v| m.wild.get_or_insert_default().danger = if v { 200 } else { 0 });
        }
        SALMON => int("Variant").into_iter().for_each(|v| m.look = v.clamp(0, 2)),
        ALLAY => int("DuplicationCooldown").into_iter().for_each(|v| m.wild.get_or_insert_default().twins = v.max(0)),
        FOX => int("fox").into_iter().for_each(|v| m.more.get_or_insert_default().flags = v as u8 & !1),
        PANDA => {
            for (k, n) in [("panda", 0), ("unhappy", 1), ("sneeze", 2), ("eats", 3)] {
                let Some(v) = int(k) else { continue };
                let k = &mut m.more.get_or_insert_default().kept;
                match n {
                    0 => k.flags = v as u8,
                    1 => k.unhappy = v,
                    2 => k.sneeze = v,
                    _ => k.eat = v,
                }
            }
        }
        BEE => {
            for (k, n) in [("CannotEnterHiveTicks", 0), ("TicksSincePollination", 1), ("TimeSinceSting", 2)] {
                int(k).into_iter().for_each(|v| m.more.get_or_insert_default().set_bee(n, v));
            }
            int("CropsGrownSincePollination").into_iter().for_each(|v| m.more.get_or_insert_default().grown = v);
        }
        STRIDER => on("shivers").into_iter().for_each(|v| m.look = v as i32),
        VEX => {
            int("life_ticks").into_iter().for_each(|v| m.clock = v.max(0));
            if let Some(Nbt::IntArray(p)) = c.get("bound_pos") {
                m.home = if let [x, y, z] = p[..] { Some(crate::pos::BlockPos::new(x, y, z)) } else { None };
            }
        }
        ENDERMITE => int("Lifetime").into_iter().for_each(|v| m.clock = v),
        WANDERING_TRADER => int("DespawnDelay").into_iter().for_each(|v| m.clock = v),
        WITHER => int("Invul").into_iter().for_each(|v| m.wither.get_or_insert_default().birth = v.max(0)),
        PHANTOM => {
            if let Some(v) = int("Size").or(int("size")) {
                m.size = v.clamp(0, 64);
                e.resize();
            }
        }
        SULFUR_CUBE => {
            if let Some(v) = int("Size") {
                mob::set_size(e, v + 1);
            }
        }
        _ => {}
    }
}
