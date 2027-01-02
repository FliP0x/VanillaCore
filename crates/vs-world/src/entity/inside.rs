//! What blocks do to entities that stand on them, land on them or move through them.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use crate::advance::Feat;
use super::physics::Mover3;
use super::{Entity, Harm};
use crate::blocks::{self, contact};
use crate::geo::{Aabb, V3, add, dist2, flat2, grow, len2, overlap, scale, shifted, sub};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::travel::Way;
use crate::update::flag;
use crate::world::World;
use vs_data::ids::{Kind, Prop, block, damage, entity, particle, sound, val};
use vs_data::{State, default_state};
use vs_math::random::RandomSource;

/// `Block.fallOn`, called when an entity lands after falling `far` blocks.
pub fn fall_on(e: &mut Entity, w: &mut World, s: State, p: BlockPos, far: f64) {
    let fall = Harm::plain(damage::FALL);
    match s.kind() {
        Kind::HayBlock => _ = e.land(w, far, 0.2, fall),
        Kind::HoneyBlock => {
            e.sound(w, sound::BLOCK_HONEY_BLOCK_SLIDE, 1.0, 1.0);
            e.event(w, 54);
            if e.land(w, far, 0.2, fall) {
                let b = s.block_info();
                e.sound(w, b.fall_sound as u16, b.volume * 0.5, b.pitch * 0.75);
            }
        }
        Kind::SlimeBlock => {
            if !e.flags.sneaking {
                e.land(w, far, 0.0, fall);
            }
        }
        Kind::BedBlock | Kind::StrawBedBlock | Kind::ShelfMushroomBlock => _ = e.land(w, far * 0.5, 1.0, fall),
        Kind::PointedDripstoneBlock | Kind::IcicleBlock if s.val(Prop::VerticalDirection) == val::UP && s.val(Prop::Thickness) == val::TIP => {
            e.land(w, far + 2.5, 2.0, Harm::plain(damage::STALAGMITE));
        }
        Kind::PowderSnowBlock => {
            if far >= 4.0 && e.info().is_living() {
                let small = if e.player().is_some() { sound::ENTITY_PLAYER_SMALL_FALL } else { sound::ENTITY_GENERIC_SMALL_FALL };
                let big = if e.player().is_some() { sound::ENTITY_PLAYER_BIG_FALL } else { sound::ENTITY_GENERIC_BIG_FALL };
                e.sound(w, if far < 7.0 { small } else { big }, 1.0, 1.0);
            }
        }
        Kind::FarmlandBlock => {
            let hit = (w.rng.next_float() as f64) < far - 0.5 && e.info().is_living();
            let may = if e.player().is_some() { !w.protected(p, e.uuid) } else { w.griefing(p) };
            if hit && may && e.width * e.width * e.height > 0.512 && steps(e, w, p) {
                // Whoever tramples the farmland is lifted onto the dirt as well.
                let dirt = default_state(block::DIRT);
                e.lift(s, dirt, p);
                w.to_dirt(s, p);
            }
            e.land(w, far, 1.0, fall);
        }
        Kind::TurtleEggBlock => {
            if !matches!(e.kind, entity::ZOMBIE | entity::HUSK | entity::DROWNED | entity::FROSTBITE | entity::ZOMBIE_VILLAGER | entity::ZOMBIFIED_PIGLIN) {
                trample_eggs(e, w, s, p, 3);
            }
            e.land(w, far, 1.0, fall);
        }
        _ => _ = e.land(w, far, 1.0, fall),
    }
}

/// `Block.stepOn`, called every tick for the block below.
pub fn step_on(e: &mut Entity, w: &mut World, s: State, p: BlockPos) {
    if matches!(s.kind(), Kind::SculkSensorBlock | Kind::CalibratedSculkSensorBlock | Kind::SculkShriekerBlock) {
        return crate::sculk::stepped_on(e, w, s, p);
    }
    if s.kind() == Kind::BrittleIceBlock {
        return blocks::ice::stepped_on(e, w, s, p);
    }
    if e.flags.sneaking {
        return;
    }
    match s.kind() {
        Kind::MagmaBlock if e.info().is_living() => _ = e.hurt(w, Harm::plain(damage::HOT_FLOOR), 1.0),
        Kind::RedStoneOreBlock if !s.on(Prop::Lit) => _ = w.set_all(p, s.with_bool(Prop::Lit, true)),
        Kind::SlimeBlock => {
            let up = e.vel[1].abs();
            if up < 0.1 {
                let f = 0.4 + up * 0.2;
                e.vel[0] *= f;
                e.vel[2] *= f;
            }
        }
        Kind::TurtleEggBlock => trample_eggs(e, w, s, p, 100),
        _ => {}
    }
}

/// Whether `step_on` may do something for this block.
pub(super) fn minds_steps(s: State) -> bool {
    use Kind::*;
    matches!(s.kind(), BrittleIceBlock | SculkSensorBlock | CalibratedSculkSensorBlock | SculkShriekerBlock | MagmaBlock | RedStoneOreBlock | SlimeBlock | TurtleEggBlock)
}

/// Whether plugins let a mob or a thing step on a block. For players there is `On::Use`.
fn steps(e: &mut Entity, w: &mut World, p: BlockPos) -> bool {
    e.player().is_some() || w.rare_ok(Some(e), Rare::Step, |w, e| Event { block: rare::at(w, p).block, ..e.map_or_else(rare::some, rare::about) })
}

fn trample_eggs(e: &mut Entity, w: &mut World, s: State, p: BlockPos, luck: i32) {
    if !s.is(block::TURTLE_EGG) || matches!(e.kind, entity::TURTLE | entity::BAT) {
        return;
    }
    let may = if e.player().is_some() { !w.protected(p, e.uuid) } else { e.info().is_living() && w.griefing(p) };
    if may && w.random(luck) == 0 && steps(e, w, p) {
        fewer_eggs(w, s, p);
    }
}

pub fn fewer_eggs(w: &mut World, s: State, p: BlockPos) {
    let pitch = 0.9 + w.rng.next_float() * 0.2;
    w.sound(None, p, sound::ENTITY_TURTLE_EGG_BREAK, 0.7, pitch);
    let n = s.val(Prop::Eggs);
    if n <= 1 {
        w.destroy(p, false);
    } else {
        w.set(p, s.with(Prop::Eggs, n - 1), flag::CLIENTS);
        w.notice(vs_data::ids::game_event::BLOCK_DESTROY, p);
        w.level_event(None, 2001, p, s.0 as i32);
    }
}

/// `InsideBlockEffectType`, in the order in which effects of one step apply.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Effect {
    Freeze,
    ClearFreeze,
    FireIgnite,
    LavaIgnite,
    Extinguish,
}

#[derive(Clone, Copy)]
enum Act {
    Do(Effect),
    FireHurt(f32),
    LavaHurt,
    /// Putting out a fire uses up the water or snow.
    Drain(BlockPos),
    Melt(BlockPos),
}

/// Collects effects while moving, so that water at the end of a step wins over fire at its start.
#[derive(Default)]
struct Effects {
    step: i32,
    /// Effect, whether before (0), the effect itself (1) or after (2), and what to do.
    now: Vec<(Effect, u8, Act)>,
    all: Vec<Act>,
}

impl Effects {
    fn advance(&mut self, step: i32) {
        if self.step != step {
            self.step = step;
            self.flush();
        }
    }

    fn flush(&mut self) {
        if !self.now.is_empty() {
            self.now.sort_by_key(|a| (a.0, a.1));
            self.all.extend(self.now.drain(..).map(|a| a.2));
        }
    }

    fn apply(&mut self, e: Effect) {
        if !self.now.iter().any(|a| a.0 == e && a.1 == 1) {
            self.now.push((e, 1, Act::Do(e)));
        }
    }

    fn before(&mut self, e: Effect, a: Act) {
        self.now.push((e, 0, a));
    }

    fn after(&mut self, e: Effect, a: Act) {
        self.now.push((e, 2, a));
    }
}

/// Whether passing through the block can have any effect.
#[inline]
pub(super) fn reacts(s: State) -> bool {
    s.has_fluid() || reacts_dry(s)
}

fn reacts_dry(s: State) -> bool {
    use Kind::*;
    matches!(
        s.kind(),
        FireBlock | SoulFireBlock | PressurePlateBlock | WeightedPressurePlateBlock | BigDripleafBlock | BubbleColumnBlock
            | ButtonBlock | CactusBlock | CampfireBlock | CropBlock | BeetrootBlock | CarrotBlock | PotatoBlock | TorchflowerCropBlock
            | PitcherCropBlock | DetectorRailBlock | FrogspawnBlock | HoneyBlock | HopperBlock | LavaCauldronBlock
            | LayeredCauldronBlock | LilyPadBlock | PowderSnowBlock | SweetBerryBushBlock | TripWireBlock | WebBlock | WitherRoseBlock
            | NetherPortalBlock | EndPortalBlock | EndGatewayBlock | EyeblossomBlock
    )
}

/// Whether passing through the block ends a fall.
#[inline]
fn soft(e: &Entity, s: State) -> bool {
    e.fall != 0.0 && s.tag(vs_data::ids::BlockTag::FallDamageResetting)
}

/// `isFallDamageResettingPortal`.
fn soft_portal(w: &World, s: State) -> bool {
    match s.kind() {
        Kind::EndPortalBlock | Kind::EndGatewayBlock => true,
        Kind::NetherPortalBlock => w.env.rules.portal_delay == 0,
        _ => false,
    }
}

/// `fallDamageResettingHack`: what a player's own move passes through.
pub fn soften(e: &mut Entity, w: &World, from: V3) {
    let (to, b, start) = (e.pos, e.aabb(), e.aabb_at(from));
    let by = sub(to, from);
    let mut parts = Vec::new();
    blocks_between(from, to, &b, |p, _| {
        let s = w.get(p);
        if s.is_air() {
            return true;
        }
        let at = p.corner();
        let cube = [shifted([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], at)];
        if soft_portal(w, s) || soft(e, s) && super::physics::hit_parts(&cube, from, to, p).is_some() {
            e.fall = 0.0;
        }
        if s.is_water() && !e.touched_water {
            parts.clear();
            parts.push(shifted([0.0, 0.0, 0.0, 1.0, w.fluid_height(s, p), 1.0], at));
            e.touched_water = touches(&start, by, &parts);
        }
        true
    });
}

/// `Entity.checkInsideBlocks`, followed by the collected effects.
pub fn pass(e: &mut Entity, w: &mut World, moves: &[(V3, V3, Option<V3>)]) {
    // Nearly always nothing around reacts, which a look at the blocks answers cheaply.
    let any = moves.iter().any(|m| {
        let b = grow(e.aabb_at(m.1), 1e-5);
        let b = crate::geo::expand(b, sub(m.0, m.1));
        w.any_block(&b, |s| reacts(s) || soft(e, s))
    });
    if !any {
        return;
    }
    let mut done = Vec::new();
    let mut fx = Effects { step: -1, ..Effects::default() };
    for (from, to, wanted) in moves {
        let mut left = 16;
        let d = sub(*to, *from);
        match wanted {
            Some(by) if len2(d) > 0.0 => {
                let mut at = *from;
                for a in if by[0].abs() < by[2].abs() { [1, 2, 0] } else { [1, 0, 2] } {
                    if d[a] != 0.0 {
                        let mut next = at;
                        next[a] += d[a];
                        left -= pass_line(e, w, at, next, &mut fx, &mut done, left);
                        at = next;
                    }
                }
            }
            _ => left -= pass_line(e, w, *from, *to, &mut fx, &mut done, 16),
        }
        if left <= 0 {
            pass_line(e, w, *to, *to, &mut fx, &mut done, 1);
        }
    }
    fx.flush();
    for a in fx.all {
        if e.removed || e.is_dead() {
            break;
        }
        act(e, w, a);
    }
}

fn act(e: &mut Entity, w: &mut World, a: Act) {
    let burning = e.fire > 0 && !e.fire_immune();
    match a {
        Act::Do(Effect::Freeze) => {
            e.in_powder_snow = true;
            if e.can_freeze() {
                e.frozen = (e.frozen + 1).min(140);
            }
        }
        Act::Do(Effect::ClearFreeze) => e.frozen = 0,
        Act::Do(Effect::FireIgnite) => {
            if !e.fire_immune() {
                if e.fire < 0 {
                    e.fire += 1;
                } else if e.player().is_some() {
                    e.fire += w.random(2) + 1;
                }
                if e.fire >= 0 {
                    e.kindle(w, 160, "fire", None);
                }
            }
        }
        Act::Do(Effect::LavaIgnite) => {
            if !e.fire_immune() {
                e.kindle(w, 300, "lava", None);
            }
        }
        Act::Do(Effect::Extinguish) => e.clear_fire(),
        Act::FireHurt(n) => _ = e.hurt(w, Harm::plain(damage::IN_FIRE), n),
        Act::LavaHurt => {
            if !e.fire_immune() && e.hurt(w, Harm::plain(damage::LAVA), 4.0) && e.burns_loudly() {
                let pitch = 2.0 + e.rng.next_float() * 0.4;
                e.sound_for_all(w, sound::ENTITY_GENERIC_BURN, 0.4, pitch);
            }
        }
        Act::Drain(p) if burning => {
            let s = w.get(p);
            if s.kind() == Kind::LayeredCauldronBlock {
                let s = default_state(block::WATER_CAULDRON).with(Prop::Level, s.val(Prop::Level));
                contact::lower_cauldron(w, s, p);
            }
        }
        Act::Melt(p) if burning && (w.griefing(p) || e.player().is_some()) => _ = w.destroy(p, false),
        Act::Drain(_) | Act::Melt(_) => {}
    }
}

/// `AABB.collidedAlongVector`: whether the box touches one of the parts on its way.
fn touches(b: &Aabb, by: V3, parts: &[Aabb]) -> bool {
    let from = crate::geo::center(b);
    let to = add(from, by);
    let half = [(b[3] - b[0]) * 0.5 - 1e-7, (b[4] - b[1]) * 0.5 - 1e-7, (b[5] - b[2]) * 0.5 - 1e-7];
    parts.iter().any(|p| {
        let p = crate::geo::inflate(*p, half);
        crate::geo::inside(&p, to) || crate::geo::inside(&p, from) || crate::geo::clip(std::iter::once(p), from, to).is_some()
    })
}

/// Handles the blocks on a straight way. Returns how many steps it took.
fn pass_line(e: &mut Entity, w: &mut World, from: V3, to: V3, fx: &mut Effects, done: &mut Vec<BlockPos>, max: i32) -> i32 {
    let target = grow(e.aabb_at(to), -(1.0e-5f32 as f64));
    let far = dist2(from, to) > 0.999_990_000_002_526_f64.powi(2);
    let start = e.aabb_at(from);
    let by = sub(to, from);
    let mut steps = 0;
    let mut parts = Vec::new();
    blocks_between(from, to, &target, |p, step| {
        if e.removed || e.is_dead() || step >= max {
            return false;
        }
        steps = step;
        let s = w.get(p);
        if !reacts(s) && !soft(e, s) || done.contains(&p) {
            return true;
        }
        parts.clear();
        let at = p.corner();
        let solid = match s.kind() {
            Kind::TripWireBlock => {
                w.outline_parts(s, p, &mut parts);
                touches(&start, by, &parts)
            }
            Kind::EndPortalBlock => touches(&start, by, &[shifted([0.0, 0.375, 0.0, 1.0, 0.75, 1.0], at)]),
            Kind::PowderSnowBlock => {
                w.solid_parts(s, p, Mover3::of(e), &mut parts);
                parts.is_empty() || touches(&start, by, &parts)
            }
            Kind::LavaCauldronBlock | Kind::LayeredCauldronBlock => {
                w.solid_parts(s, p, Mover3::NOBODY, &mut parts);
                let top = if s.kind() == Kind::LavaCauldronBlock { 1.0 } else { (6 + 3 * s.val(Prop::Level)) as f64 / 16.0 };
                parts.push(shifted([0.125, 0.25, 0.125, 0.875, top, 0.875], at));
                touches(&start, by, &parts)
            }
            _ => true,
        };
        let wet = s.has_fluid() && touches(&start, by, &[shifted([0.0, 0.0, 0.0, 1.0, w.fluid_height(s, p), 1.0], at)]);
        if !solid && !wet {
            return true;
        }
        done.push(p);
        fx.advance(step);
        if solid {
            let precise = far || overlap(&target, &shifted([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], at));
            enter(e, w, s, p, fx, precise);
            let cube = [shifted([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], at)];
            if soft(e, s) && super::physics::hit_parts(&cube, from, to, p).is_some() || e.player().is_some() && soft_portal(w, s) {
                e.fall = 0.0;
            }
        }
        if wet {
            e.touched_water |= s.is_water();
            if s.is_lava() {
                fx.apply(Effect::ClearFreeze);
                fx.apply(Effect::LavaIgnite);
                fx.after(Effect::LavaIgnite, Act::LavaHurt);
            } else {
                fx.apply(Effect::Extinguish);
            }
        }
        true
    });
    steps + 1
}

/// `BlockState.entityInside`.
fn enter(e: &mut Entity, w: &mut World, s: State, p: BlockPos, fx: &mut Effects, precise: bool) {
    use Kind::*;
    if reacts_dry(s) && !w.rare_ok(Some(&mut *e), Rare::Inside, |w, e| Event { block: rare::at(w, p).block, ..e.map_or_else(rare::some, rare::about) }) {
        return;
    }
    let living = e.info().is_living();
    match s.kind() {
        FireBlock | SoulFireBlock => {
            fx.apply(Effect::ClearFreeze);
            fx.apply(Effect::FireIgnite);
            fx.after(Effect::FireIgnite, Act::FireHurt(if s.is(block::SOUL_FIRE) { 2.0 } else { 1.0 }));
        }
        PressurePlateBlock | WeightedPressurePlateBlock => {
            if contact::plate_signal(s) == 0 && steps(e, w, p) {
                contact::press_plate(w, s, p, Some(e));
            }
        }
        BigDripleafBlock => {
            let on = e.on_ground && e.pos[1] > p.y as f64 + 0.6875;
            if on && s.val(Prop::Tilt) == val::NONE && !w.has_signal(p) {
                contact::tilt(w, s, p, val::UNSTABLE);
            }
        }
        BubbleColumnBlock if precise => {
            let above = w.get(p.rel(Dir::Up));
            let down = s.on(Prop::Drag);
            let surface = above.collision().is_empty() && !above.has_fluid();
            if e.simulated() {
                let (low, high, up) = if surface { (-0.9, 1.8, 0.1) } else { (-0.3, 0.7, 0.06) };
                e.vel[1] = if down { (e.vel[1] - 0.03).max(low) } else { (e.vel[1] + up).min(high) };
            }
            if surface {
                for _ in 0..2 {
                    let mut near = |c: i32| c as f64 + w.rng.next_double();
                    let (a, b) = ([near(p.x), p.y as f64 + 1.0, near(p.z)], [near(p.x), p.y as f64 + 1.0, near(p.z)]);
                    w.particles(particle::SPLASH, a, 1, [0.0; 3], 1.0);
                    w.particles(particle::BUBBLE, b, 1, [0.0, 0.01, 0.0], 0.2);
                }
            } else {
                e.fall = 0.0;
            }
        }
        ButtonBlock if s.block_info().sounds.by_arrow && !s.on(Prop::Powered) => blocks::redstone::check_button_with(w, s, p, Some(e)),
        CactusBlock => _ = e.hurt(w, Harm::plain(damage::CACTUS), 1.0),
        CampfireBlock if living && s.on(Prop::Lit) => {
            let n = if s.is(block::SOUL_CAMPFIRE) { 2.0 } else { 1.0 };
            e.hurt(w, Harm::plain(damage::CAMPFIRE), n);
        }
        CropBlock | BeetrootBlock | CarrotBlock | PotatoBlock | TorchflowerCropBlock | PitcherCropBlock => {
            if e.kind == entity::RAVAGER && w.griefing(p) {
                w.destroy(p, true);
            }
        }
        DetectorRailBlock if !s.on(Prop::Powered) => blocks::rails::detect_with(w, s, p, Some(e)),
        NetherPortalBlock => e.enter_portal(w, Way::Nether, p),
        EndPortalBlock => {
            if w.env.dimension.kind() == vs_data::Dimension::End && e.player().is_some_and(|p| !p.seen_credits) {
                if e.vehicle.is_none() && !e.is_dead() && !e.away {
                    w.roll_credits(e);
                }
            } else {
                e.enter_portal(w, Way::End, p);
            }
        }
        EndGatewayBlock => {
            let rests = !matches!(w.block_data(p), Some(blocks::gateway::Data::Gateway(g)) if g.wait <= 0);
            if !rests && e.vehicle.is_none() && !e.is_dead() && !e.away {
                e.enter_portal(w, Way::Gateway, p);
                blocks::gateway::rest(w, p);
            }
            if e.player().is_some() {
                w.feat(e.id, Feat::Entered(s.block()));
            }
        }
        FrogspawnBlock if e.kind == entity::FALLING_BLOCK => _ = w.destroy(p, false),
        HoneyBlock => slide(e, w, p),
        HopperBlock => blocks::container::hopper_swallow(w, s, p, e),
        LavaCauldronBlock => {
            fx.apply(Effect::ClearFreeze);
            fx.apply(Effect::LavaIgnite);
            fx.after(Effect::LavaIgnite, Act::LavaHurt);
        }
        LayeredCauldronBlock => {
            fx.before(Effect::Extinguish, Act::Drain(p));
            fx.apply(Effect::Extinguish);
        }
        LilyPadBlock if e.info().name.ends_with("boat") || e.info().name.ends_with("raft") => _ = w.destroy(p, true),
        PowderSnowBlock => {
            if !living || w.get(e.block()).is(s.block()) {
                if e.kind != entity::FROSTBITE {
                    e.stick([0.9f32 as f64, 1.5, 0.9f32 as f64]);
                }
                let v = e.known_move();
                if (v[0] != 0.0 || v[2] != 0.0) && w.rng.next_bool() {
                    let mut near = || (w.rng.next_float() * 2.0 - 1.0) * 0.083_333_336;
                    let by = [near() as f64, 0.05, near() as f64];
                    w.particles_fully(particle::SNOWFLAKE, |_| {}, [e.pos[0], p.y as f64 + 1.0, e.pos[2]], 1, [0.0; 3], by, 1);
                }
            }
            fx.before(Effect::Extinguish, Act::Melt(p));
            fx.apply(Effect::Freeze);
            fx.apply(Effect::Extinguish);
        }
        SweetBerryBushBlock if living && !matches!(e.kind, entity::FOX | entity::BEE) => {
            e.stick([0.8f32 as f64, 0.75, 0.8f32 as f64]);
            if s.val(Prop::Age) != 0 {
                let v = if e.player().is_some() { e.known_move() } else { sub(e.old, e.pos) };
                if flat2(v) > 0.0 && (v[0].abs() >= 0.003f32 as f64 || v[2].abs() >= 0.003f32 as f64) {
                    e.hurt(w, Harm::plain(damage::SWEET_BERRY_BUSH), 1.0);
                }
            }
        }
        TripWireBlock if !s.on(Prop::Powered) && !w.is_scheduled(p, s.block()) => contact::press_wire(w, p, Some(e)),
        WebBlock => {
            let weaving = e.effect(vs_data::ids::effect::WEAVING).is_some();
            e.stick(if weaving { [0.5, 0.25, 0.5] } else { [0.25, 0.05f32 as f64, 0.25] });
        }
        WitherRoseBlock if living && w.env.difficulty > 0 && !e.immune_to(w, damage::WITHER) => {
            crate::rare::because("wither_rose", || e.add_effect(w, vs_data::ids::effect::WITHER, 40, 0));
        }
        EyeblossomBlock if e.kind == entity::BEE && w.env.difficulty > 0 && s.tag(vs_data::ids::BlockTag::BeeAttractive) => {
            let poison = vs_data::ids::effect::POISON;
            if e.living.as_ref().is_some_and(|l| !l.effects.iter().any(|f| f.kind == poison)) {
                e.add_effect(w, poison, 25, 0);
            }
        }
        _ => {}
    }
}

/// Sliding down the side of a honey block.
fn slide(e: &mut Entity, w: &mut World, p: BlockPos) {
    let drag = 0.98f32 as f64;
    let before = |v: f64| v / drag + 0.08;
    let after = |v: f64| (v - 0.08) * drag;
    if e.on_ground || e.pos[1] > p.y as f64 + 0.9375 - 1e-7 || before(e.vel[1]) >= -0.08 {
        return;
    }
    let far = 0.4375 + (e.width / 2.0) as f64;
    if (p.x as f64 + 0.5 - e.pos[0]).abs() + 1e-7 <= far && (p.z as f64 + 0.5 - e.pos[2]).abs() + 1e-7 <= far {
        return;
    }
    if w.env.game_time % 20 == 0 && e.player().is_some() {
        let b = w.get(p).block();
        w.feat(e.id, Feat::Slid(b));
    }
    let old = before(e.vel[1]);
    if old < -0.13 {
        let f = -0.05 / old;
        e.vel[0] *= f;
        e.vel[2] *= f;
    }
    e.vel[1] = after(-0.05);
    e.fall = 0.0;
    let loud = e.info().is_living() || matches!(e.kind, entity::TNT) || e.is_vehicle_kind();
    if loud {
        if w.random(5) == 0 {
            e.sound(w, sound::BLOCK_HONEY_BLOCK_SLIDE, 1.0, 1.0);
        }
        if w.random(5) == 0 {
            e.event(w, 53);
        }
    }
}

/// `BlockGetter.forEachBlockIntersectedBetween`: the blocks a box meets on its way, step by step.
fn blocks_between(from: V3, to: V3, target: &Aabb, mut f: impl FnMut(BlockPos, i32) -> bool) {
    const TINY: f64 = 1.0e-5f32 as f64;
    let by = sub(to, from);
    if len2(by) < TINY * TINY {
        for p in super::physics::blocks_in(target) {
            if !f(p, 0) {
                return;
            }
        }
        return;
    }
    let corners = |b: &Aabb| (std::array::from_fn(|a| b[a].floor() as i32), std::array::from_fn(|a| b[a + 3].floor() as i32));
    let mut seen: Vec<[i32; 3]> = Vec::with_capacity(16);
    let mut visit = |a: [i32; 3], b: [i32; 3], step: i32, check: bool, seen: &mut Vec<[i32; 3]>| {
        each_corner(a, b, by, |p| {
            if check && seen.contains(&p) {
                return true;
            }
            seen.push(p);
            f(BlockPos::new(p[0], p[1], p[2]), step)
        })
    };
    let (a, b) = corners(&shifted(*target, scale(by, -1.0)));
    if !visit(a, b, 0, false, &mut seen) {
        return;
    }
    let size = [0, 1, 2].map(|a| target[a + 3] - target[a]);
    let sign = by.map(|c| if c >= 0.0 { 1.0 } else { -1.0 });
    let dots = by.map(f64::abs);
    let dir = if dots[0] <= dots[1] && dots[0] <= dots[2] {
        [-sign[0], -sign[2], sign[1]]
    } else if dots[1] <= dots[2] {
        [sign[2], -sign[1], -sign[0]]
    } else {
        [-sign[1], sign[0], -sign[2]]
    };
    let mid = crate::geo::center(target);
    let end = [0, 1, 2].map(|a| mid[a] + size[a] * 0.5 * dir[a]);
    let start = sub(end, by);
    let mut at = start.map(|c| c.floor() as i32);
    let go = by.map(|c| if c > 0.0 { 1 } else if c < 0.0 { -1 } else { 0 });
    let step = [0, 1, 2].map(|a| if go[a] == 0 { f64::MAX } else { go[a] as f64 / by[a] });
    let mut t = [0, 1, 2].map(|a| {
        let part = start[a] - start[a].floor();
        step[a] * if go[a] > 0 { 1.0 - part } else { part }
    });
    let mut n = 0;
    while t.iter().any(|t| *t <= 1.0) {
        let a = if t[0] < t[1] { if t[0] < t[2] { 0 } else { 2 } } else if t[1] < t[2] { 1 } else { 2 };
        at[a] += go[a];
        t[a] += step[a];
        let cube = [at[0], at[1], at[2], at[0] + 1, at[1] + 1, at[2] + 1].map(|c| c as f64);
        let Some((hit, ..)) = crate::geo::clip(std::iter::once(cube), start, end) else { continue };
        n += 1;
        let hit = add(start, scale(by, hit));
        let other = [0, 1, 2].map(|a| {
            let c = hit[a].clamp(at[a] as f64 + TINY, at[a] as f64 + 1.0 - TINY);
            (c - size[a] * dir[a]).floor() as i32
        });
        if !visit(at, other, n, true, &mut seen) {
            return;
        }
    }
    let (a, b) = corners(target);
    visit(a, b, n + 1, true, &mut seen);
}

/// `BlockPos.betweenCornersInDirection`.
fn each_corner(a: [i32; 3], b: [i32; 3], by: V3, mut f: impl FnMut([i32; 3]) -> bool) -> bool {
    let lo: [i32; 3] = std::array::from_fn(|i| a[i].min(b[i]));
    let hi: [i32; 3] = std::array::from_fn(|i| a[i].max(b[i]));
    let order = if by[0].abs() < by[2].abs() { [1, 2, 0] } else { [1, 0, 2] };
    let at = |axis: usize, n: i32| if by[axis] >= 0.0 { lo[axis] + n } else { hi[axis] - n };
    let mut p = [0; 3];
    for i in 0..=hi[order[0]] - lo[order[0]] {
        p[order[0]] = at(order[0], i);
        for j in 0..=hi[order[1]] - lo[order[1]] {
            p[order[1]] = at(order[1], j);
            for k in 0..=hi[order[2]] - lo[order[2]] {
                p[order[2]] = at(order[2], k);
                if !f(p) {
                    return false;
                }
            }
        }
    }
    true
}

impl World {
    /// Whether a block touching the box satisfies `test`.
    #[inline]
    pub fn any_block(&self, b: &Aabb, test: impl Fn(State) -> bool) -> bool {
        super::physics::blocks_in(b).any(|p| test(self.get(p)))
    }
}

impl Entity {
    /// `makeStuckInBlock`.
    pub fn stick(&mut self, by: V3) {
        if self.kind == entity::WITHER {
            return;
        }
        self.fall = 0.0;
        self.stuck = by;
    }

    /// How the entity moved lately; players tell the server themselves.
    pub fn known_move(&self) -> V3 {
        self.player().map_or(self.vel, |p| p.known_move)
    }

    /// Whether the server decides how the entity moves.
    pub fn simulated(&self) -> bool {
        self.player().is_none()
    }

    /// Dropped items in lava only hiss now and then.
    fn burns_loudly(&self) -> bool {
        match &self.body {
            super::Body::Item(i) => i.health <= 0 || self.ticks % 10 == 0,
            _ => true,
        }
    }

    /// Lifts the entity out of a block that grows below it.
    pub fn lift(&mut self, old: State, new: State, p: BlockPos) {
        if let Some(by) = blocks::contact::lift_by(&self.aabb(), old, new, p) {
            self.pos[1] += by;
            self.needs_sync = true;
        }
    }
}
