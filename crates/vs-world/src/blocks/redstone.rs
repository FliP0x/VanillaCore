//! Repeaters, comparators, torches, levers and other components.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use super::signal::{self, is_diode};
use super::survive::attached_to;
use crate::block_entity::Data;
use crate::entity::Entity;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::schedule::priority;
use crate::update::flag;
use crate::world::World;
use vs_data::ids::{Kind, Prop, block, game_event, sound, val};
use vs_data::{State, data, default_state};
use vs_math::random::RandomSource;

pub fn facing(s: State) -> Dir {
    Dir::from_id(s.val(Prop::Facing))
}

// ---- repeaters and comparators ----

fn side_power(w: &World, p: BlockPos, s: State) -> i32 {
    let repeater = s.kind() == Kind::RepeaterBlock;
    let f = facing(s);
    let at = |d: Dir| signal::control(w, p.rel(d), d, repeater);
    at(f.clockwise()).max(at(f.counter_clockwise()))
}

pub fn repeater_locked(w: &World, p: BlockPos, s: State) -> bool {
    s.kind() == Kind::RepeaterBlock && side_power(w, p, s) > 0
}

fn back_power(w: &World, p: BlockPos, s: State) -> i32 {
    let d = facing(s);
    let at = p.rel(d);
    let mut input = signal::power(w, at, d);
    let n = w.get(at);
    if input < 15 && n.is(block::REDSTONE_WIRE) {
        input = input.max(n.val(Prop::Power) as i32);
    }
    if s.kind() == Kind::RepeaterBlock {
        return input;
    }
    if n.has_analog() {
        return super::analog(w, n, at, d.opposite());
    }
    if input < 15 && n.conductor() {
        let behind = at.rel(d);
        let b = w.get(behind);
        let frame = super::container::frame_signal(w, behind, d);
        let block = b.has_analog().then(|| super::analog(w, b, behind, d.opposite()));
        if let Some(v) = frame.max(block) {
            return v;
        }
    }
    input
}

fn comparator_value(w: &World, p: BlockPos, s: State) -> i32 {
    let input = back_power(w, p, s);
    if input == 0 {
        return 0;
    }
    let side = side_power(w, p, s);
    if side > input {
        0
    } else if s.val(Prop::Mode) == val::SUBTRACT {
        input - side
    } else {
        input
    }
}

fn should_be_on(w: &World, p: BlockPos, s: State) -> bool {
    let input = back_power(w, p, s);
    if s.kind() == Kind::RepeaterBlock || input == 0 {
        return input > 0;
    }
    let side = side_power(w, p, s);
    input > side || input == side && s.val(Prop::Mode) == val::COMPARE
}

fn delay(s: State) -> i32 {
    if s.kind() == Kind::RepeaterBlock { s.val(Prop::Delay) as i32 * 2 } else { 2 }
}

/// Whether the diode feeds another one from the side or behind, which makes it tick earlier.
fn urgent(w: &World, p: BlockPos, s: State) -> bool {
    let d = facing(s).opposite();
    let n = w.get(p.rel(d));
    is_diode(n) && facing(n) != d
}

pub fn update_front(w: &mut World, p: BlockPos, s: State) {
    let d = facing(s);
    let at = p.rel(d.opposite());
    w.update_one(at, s.block());
    w.update_around_except(at, s.block(), d);
}

pub fn diode_neighbor(w: &mut World, s: State, p: BlockPos) {
    let b = s.block();
    if !w.get(p).is(b) {
        return;
    }
    if !w.can_survive(s, p) {
        w.drop_block(s, p);
        w.remove(p, false);
        Dir::ALL.iter().for_each(|d| w.update_around(p.rel(*d), b));
        return;
    }
    let on = s.on(Prop::Powered);
    if s.kind() == Kind::ComparatorBlock {
        if w.ticks_now(p, b) {
            return;
        }
        if comparator_value(w, p, s) != signal::comparator_output(w, p) || on != should_be_on(w, p, s) {
            let prio = if urgent(w, p, s) { priority::HIGH } else { priority::NORMAL };
            w.schedule_with(p, b, 2, prio);
        }
    } else if !repeater_locked(w, p, s) && on != should_be_on(w, p, s) && !w.ticks_now(p, b) {
        let prio = if urgent(w, p, s) {
            priority::EXTREMELY_HIGH
        } else if on {
            priority::VERY_HIGH
        } else {
            priority::HIGH
        };
        w.schedule_with(p, b, delay(s), prio);
    }
}

pub fn repeater_tick(w: &mut World, s: State, p: BlockPos) {
    if repeater_locked(w, p, s) {
        return;
    }
    let should = should_be_on(w, p, s);
    if s.on(Prop::Powered) {
        if !should {
            w.set(p, s.with_bool(Prop::Powered, false), flag::CLIENTS);
        }
    } else {
        w.set(p, s.with_bool(Prop::Powered, true), flag::CLIENTS);
        if !should {
            w.schedule_with(p, s.block(), delay(s), priority::VERY_HIGH);
        }
    }
}

pub fn comparator_tick(w: &mut World, s: State, p: BlockPos) {
    let value = comparator_value(w, p, s);
    let mut old = 0;
    if let Some(e) = w.block_entity(p) {
        if let Data::Comparator(v) = &mut e.data {
            old = std::mem::replace(v, value);
        }
    }
    if old != value || s.val(Prop::Mode) == val::COMPARE {
        let should = should_be_on(w, p, s);
        if should != s.on(Prop::Powered) {
            w.set(p, s.with_bool(Prop::Powered, should), flag::CLIENTS);
        }
        update_front(w, p, s);
    }
}

pub fn diode_placed_by(w: &mut World, s: State, p: BlockPos) {
    if should_be_on(w, p, s) {
        w.schedule(p, s.block(), 1);
    }
}

// ---- observers ----

pub fn observer_tick(w: &mut World, s: State, p: BlockPos) {
    let on = s.on(Prop::Powered);
    w.set(p, s.with_bool(Prop::Powered, !on), flag::CLIENTS);
    if !on {
        w.schedule(p, s.block(), 2);
    }
    update_front(w, p, s);
}

pub fn observer_placed(w: &mut World, s: State, p: BlockPos, old: State) {
    if !old.is(s.block()) && s.on(Prop::Powered) && !w.is_scheduled(p, s.block()) {
        let off = s.with_bool(Prop::Powered, false);
        w.set(p, off, flag::CLIENTS | flag::NO_SHAPES);
        update_front(w, p, off);
    }
}

// ---- torches ----

/// The block a torch hangs on or stands on.
fn torch_input(w: &World, s: State, p: BlockPos) -> bool {
    let d = if s.kind() == Kind::RedstoneWallTorchBlock { facing(s).opposite() } else { Dir::Down };
    signal::power(w, p.rel(d), d) > 0
}

pub fn torch_notify(w: &mut World, s: State, p: BlockPos) {
    Dir::ALL.iter().for_each(|d| w.update_around(p.rel(*d), s.block()));
}

pub fn torch_neighbor(w: &mut World, s: State, p: BlockPos) {
    if s.on(Prop::Lit) == torch_input(w, s, p) && !w.ticks_now(p, s.block()) {
        w.schedule(p, s.block(), 2);
    }
}

fn burnt_out(w: &mut World, p: BlockPos, add: bool) -> bool {
    if add {
        let now = w.env.game_time;
        w.torch_toggles.push_back((p, now));
    }
    w.torch_toggles.iter().filter(|t| t.0 == p).count() >= 8
}

pub fn torch_tick(w: &mut World, s: State, p: BlockPos) {
    let input = torch_input(w, s, p);
    while w.torch_toggles.front().is_some_and(|t| w.env.game_time - t.1 > 60) {
        w.torch_toggles.pop_front();
    }
    if s.on(Prop::Lit) {
        if input {
            w.set_all(p, s.with_bool(Prop::Lit, false));
            if burnt_out(w, p, true) {
                w.level_event(None, 1502, p, 0);
                let b = w.get(p).block();
                w.schedule(p, b, 160);
            }
        }
    } else if !input && !burnt_out(w, p, false) {
        w.set_all(p, s.with_bool(Prop::Lit, true));
    }
}

// ---- levers, buttons, lightning rods ----

/// Neighbours of the block itself and of the block it is attached to.
pub fn update_attached(w: &mut World, s: State, p: BlockPos) {
    w.update_around(p, s.block());
    w.update_around(p.rel(attached_to(s)), s.block());
}

pub fn pull_lever(w: &mut World, s: State, p: BlockPos, by: Option<i32>) {
    let on = !s.on(Prop::Powered);
    w.set_all(p, s.with_bool(Prop::Powered, on));
    update_attached(w, s, p);
    w.sound(by, p, sound::BLOCK_LEVER_CLICK, 0.3, if on { 0.6 } else { 0.5 });
    w.notice(if on { game_event::BLOCK_ACTIVATE } else { game_event::BLOCK_DEACTIVATE }, p);
}

pub fn press_button(w: &mut World, s: State, p: BlockPos, by: Option<i32>) {
    let info = s.block_info();
    w.set_all(p, s.with_bool(Prop::Powered, true));
    update_attached(w, s, p);
    w.schedule(p, s.block(), info.press_ticks);
    w.sound(by, p, info.sounds.button_on, 1.0, 1.0);
    w.notice(game_event::BLOCK_ACTIVATE, p);
}

/// Buttons spring back unless an arrow sticks in them.
pub fn check_button(w: &mut World, s: State, p: BlockPos) {
    check_button_with(w, s, p, None);
}

/// `who` is an entity that is ticking right now.
pub fn check_button_with(w: &mut World, s: State, p: BlockPos, who: Option<&Entity>) {
    let info = s.block_info();
    let pressed = info.sounds.by_arrow && super::contact::arrow_in(w, s, p, who);
    if pressed != s.on(Prop::Powered) {
        w.set_all(p, s.with_bool(Prop::Powered, pressed));
        update_attached(w, s, p);
        w.sound(None, p, if pressed { info.sounds.button_on } else { info.sounds.button_off }, 1.0, 1.0);
        w.notice(if pressed { game_event::BLOCK_ACTIVATE } else { game_event::BLOCK_DEACTIVATE }, p);
    }
    if pressed {
        w.schedule(p, s.block(), info.press_ticks);
    }
}

pub fn rod_update(w: &mut World, s: State, p: BlockPos) {
    w.update_around(p.rel(facing(s).opposite()), s.block());
}

// ---- lamps, bulbs, note blocks ----

pub fn lamp_neighbor(w: &mut World, s: State, p: BlockPos) {
    let lit = s.on(Prop::Lit);
    if lit != w.has_signal(p) {
        if lit {
            w.schedule(p, s.block(), 4);
        } else {
            w.set(p, s.with_bool(Prop::Lit, true), flag::CLIENTS);
        }
    }
}

pub fn bulb_check(w: &mut World, s: State, p: BlockPos) {
    let on = w.has_signal(p);
    if on == s.on(Prop::Powered) {
        return;
    }
    let mut new = s.with_bool(Prop::Powered, on);
    if on {
        let lit = !s.on(Prop::Lit);
        new = new.with_bool(Prop::Lit, lit);
        w.sound(None, p, if lit { sound::BLOCK_COPPER_BULB_TURN_ON } else { sound::BLOCK_COPPER_BULB_TURN_OFF }, 1.0, 1.0);
    }
    w.set_all(p, new);
}

pub fn note_instrument(w: &World, p: BlockPos, s: State) -> State {
    let of = |d: Dir| &data().instruments[w.get(p.rel(d)).info().instrument as usize];
    let (above, below) = (of(Dir::Up), of(Dir::Down));
    s.with(Prop::Instrument, if above.above { above.value } else if below.above { val::HARP } else { below.value })
}

fn instrument(s: State) -> &'static vs_data::Instrument {
    let v = s.val(Prop::Instrument);
    let list = &data().instruments;
    list.iter().find(|i| i.value == v).unwrap_or(&list[0])
}

pub fn play_note(w: &mut World, s: State, p: BlockPos) {
    if (instrument(s).above || w.get(p.rel(Dir::Up)).is_air()) && w.rare_ok(None, Rare::Note, |w, _| rare::at(w, p)) {
        w.event(p, s.block(), 0, 0);
        w.notice(game_event::NOTE_BLOCK_PLAY, p);
    }
}

pub fn note_event(w: &mut World, s: State, p: BlockPos) -> bool {
    let i = instrument(s);
    if s.val(Prop::Instrument) == val::CUSTOM_HEAD {
        return false;
    }
    let pitch = if i.tunable { vs_math::java::pow(2.0, (s.val(Prop::Note) as i32 - 12) as f64 / 12.0) as f32 } else { 1.0 };
    // Mojang draws the seed of this sound from the world's own random numbers.
    w.rng.next_long();
    w.sound_at(None, p.center(), i.sound, crate::update::Source::Records, 3.0, pitch);
    crate::entity::ai::wild::note(w, p);
    true
}

pub fn note_neighbor(w: &mut World, s: State, p: BlockPos) {
    let on = w.has_signal(p);
    if on != s.on(Prop::Powered) {
        if on {
            play_note(w, s, p);
        }
        w.set_all(p, s.with_bool(Prop::Powered, on));
    }
}

// ---- doors and the like ----

/// The sound something makes when it opens or closes.
fn open_sound(s: State, open: bool) -> i32 {
    let a = &s.block_info().sounds;
    match (s.kind(), open) {
        (Kind::FenceGateBlock, true) => a.open,
        (Kind::FenceGateBlock, false) => a.close,
        (Kind::TrapDoorBlock | Kind::WeatheringCopperTrapDoorBlock, true) => a.trapdoor_open,
        (Kind::TrapDoorBlock | Kind::WeatheringCopperTrapDoorBlock, false) => a.trapdoor_close,
        (_, true) => a.door_open,
        (_, false) => a.door_close,
    }
}

pub fn announce_open(w: &mut World, s: State, p: BlockPos, open: bool, by: Option<i32>) {
    let pitch = w.rng.next_float() * 0.1 + 0.9;
    w.sound(by, p, open_sound(s, open), 1.0, pitch);
    let c = by.and(w.actor).unwrap_or_default();
    w.tell(if open { game_event::BLOCK_OPEN } else { game_event::BLOCK_CLOSE }, p.center(), c);
}

pub fn door_neighbor(w: &mut World, s: State, p: BlockPos, source: u16) {
    if source == s.block() {
        return;
    }
    let other = p.rel(if s.val(Prop::Half) == val::LOWER { Dir::Up } else { Dir::Down });
    let on = w.has_signal(p) || w.has_signal(other);
    if on != s.on(Prop::Powered) {
        if on != s.on(Prop::Open) {
            announce_open(w, s, p, on, None);
        }
        w.set(p, s.with_bool(Prop::Powered, on).with_bool(Prop::Open, on), flag::CLIENTS);
    }
}

pub fn gate_neighbor(w: &mut World, s: State, p: BlockPos) {
    let on = w.has_signal(p);
    if on != s.on(Prop::Powered) {
        w.set(p, s.with_bool(Prop::Powered, on).with_bool(Prop::Open, on), flag::CLIENTS);
        if on != s.on(Prop::Open) {
            announce_open(w, s, p, on, None);
        }
    }
}

pub fn trapdoor_neighbor(w: &mut World, s: State, p: BlockPos) {
    let on = w.has_signal(p);
    if on != s.on(Prop::Powered) {
        if on != s.on(Prop::Open) {
            announce_open(w, s, p, on, None);
        }
        w.set(p, s.with_bool(Prop::Open, on).with_bool(Prop::Powered, on), flag::CLIENTS);
        if s.on(Prop::Waterlogged) {
            w.schedule_water(p);
        }
    }
}

// ---- tripwire ----

fn hook_update(w: &mut World, p: BlockPos, d: Dir) {
    w.update_around(p, block::TRIPWIRE_HOOK);
    w.update_around(p.rel(d.opposite()), block::TRIPWIRE_HOOK);
}

fn hook_sound(w: &mut World, p: BlockPos, [attached, powered, was_attached, was_powered]: [bool; 4]) {
    let (sound, pitch, event) = if powered && !was_powered {
        (sound::BLOCK_TRIPWIRE_CLICK_ON, 0.6, game_event::BLOCK_ACTIVATE)
    } else if !powered && was_powered {
        (sound::BLOCK_TRIPWIRE_CLICK_OFF, 0.5, game_event::BLOCK_DEACTIVATE)
    } else if attached && !was_attached {
        (sound::BLOCK_TRIPWIRE_ATTACH, 0.7, game_event::BLOCK_ATTACH)
    } else if !attached && was_attached {
        (sound::BLOCK_TRIPWIRE_DETACH, 1.2 / (w.rng.next_float() * 0.2 + 0.9), game_event::BLOCK_DETACH)
    } else {
        return;
    };
    w.sound(None, p, sound, 0.4, pitch);
    w.notice(event, p);
}

/// `TripWireHookBlock.calculateState`. `wire` is the wire that caused this and its state.
pub fn hook_check(w: &mut World, p: BlockPos, s: State, destroyed: bool, update: bool, wire: Option<(i32, State)>) {
    const REACH: usize = 42;
    let d = facing(s);
    let (was_attached, was_powered) = (s.on(Prop::Attached), s.on(Prop::Powered));
    let (mut attached, mut powered, mut end) = (!destroyed, false, 0);
    let mut wires = [None; REACH];
    for i in 1..REACH as i32 {
        let mut n = w.get(p.rel_n(d, i));
        if n.is(block::TRIPWIRE_HOOK) {
            if facing(n) == d.opposite() {
                end = i;
            }
            break;
        }
        let source = wire.filter(|x| x.0 == i);
        if !n.is(block::TRIPWIRE) && source.is_none() {
            attached = false;
            continue;
        }
        if let Some((_, state)) = source {
            n = state;
        }
        let armed = !n.on(Prop::Disarmed);
        powered |= armed && n.on(Prop::Powered);
        wires[i as usize] = Some(n);
        if source.is_some() {
            w.schedule(p, block::TRIPWIRE_HOOK, 10);
            attached &= armed;
        }
    }
    attached &= end > 1;
    powered &= attached;
    let new = default_state(block::TRIPWIRE_HOOK).with_bool(Prop::Attached, attached).with_bool(Prop::Powered, powered);
    let change = [attached, powered, was_attached, was_powered];
    if end > 0 {
        let (other, back) = (p.rel_n(d, end), d.opposite());
        w.set_all(other, new.with(Prop::Facing, back.id()));
        hook_update(w, other, back);
        if !w.get(p).is(block::TRIPWIRE_HOOK) {
            hook_removed(w, new, p);
            return;
        }
        hook_sound(w, other, change);
    }
    hook_sound(w, p, change);
    if !destroyed {
        w.set_all(p, new.with(Prop::Facing, d.id()));
        if update {
            hook_update(w, p, d);
        }
    }
    if was_attached != attached {
        for i in 1..end {
            let at = p.rel_n(d, i);
            if let Some(n) = wires[i as usize] {
                if matches!(w.get(at).block(), block::TRIPWIRE | block::TRIPWIRE_HOOK) {
                    w.set_all(at, n.with_bool(Prop::Attached, attached));
                }
            }
        }
    }
}

pub fn hook_removed(w: &mut World, s: State, p: BlockPos) {
    if s.on(Prop::Attached) || s.on(Prop::Powered) {
        hook_check(w, p, s, true, false, None);
    }
    if s.on(Prop::Powered) {
        hook_update(w, p, facing(s));
    }
}

/// A wire changed: tells the hooks at its ends.
pub fn wire_source(w: &mut World, p: BlockPos, s: State) {
    for d in [Dir::South, Dir::West] {
        for i in 1..42 {
            let at = p.rel_n(d, i);
            let n = w.get(at);
            if n.is(block::TRIPWIRE_HOOK) {
                if facing(n) == d.opposite() {
                    hook_check(w, at, n, false, true, Some((i, s)));
                }
                break;
            }
            if !n.is(block::TRIPWIRE) {
                break;
            }
        }
    }
}

// ---- targets, daylight and wind ----

/// Something hit a target block.
pub fn target_hit(e: &mut Entity, w: &mut World, s: State, p: BlockPos, at: [f64; 3], face: Dir, arrow: bool) -> u8 {
    let off = at.map(|c| (c - c.floor() - 0.5).abs());
    let axis = face.axis() as usize;
    let far = (0..3).filter(|a| *a != axis).map(|a| off[a]).fold(0.0, f64::max);
    let mut power = ((15.0 * ((0.5 - far) / 0.5).clamp(0.0, 1.0)).ceil() as u8).max(1);
    if rare::on(Rare::Target) {
        let ev = Event { number: power as f64, screen: face.name().into(), block: rare::at(w, p).block, ..rare::about(e) };
        match w.rare(Some(e), Rare::Target, ev) {
            Some(ev) => power = ev.number.clamp(0.0, 15.0) as u8,
            None => return power,
        }
    }
    if !w.is_scheduled(p, s.block()) {
        w.set_all(p, s.with(Prop::Power, power));
        w.schedule(p, s.block(), if arrow { 20 } else { 8 });
    }
    power
}

/// `DoorBlock.setOpen`, for mobs.
pub fn set_door(w: &mut World, p: BlockPos, open: bool) {
    let s = w.get(p);
    if s.get(Prop::Hinge).is_some() && s.on(Prop::Open) != open {
        w.set(p, s.with_bool(Prop::Open, open), flag::CLIENTS | 8);
        announce_open(w, s, p, open, None);
    }
}

/// Where the sun stands, in degrees from noon.
fn sun_angle(time: i64) -> f32 {
    const X: [f32; 3] = [3.0 * 0.362 - 3.0 * 0.638 + 1.0, -6.0 * 0.362 + 3.0 * 0.638, 3.0 * 0.362];
    const Y: [f32; 3] = [3.0 * 0.241 - 3.0 * 0.759 + 1.0, -6.0 * 0.241 + 3.0 * 0.759, 3.0 * 0.241];
    let at = |c: [f32; 3], t: f32| ((c[0] * t + c[1]) * t + c[2]) * t;
    let x = (time - 6000).rem_euclid(24000) as f32 / 24000.0;
    // The curve is steep everywhere, so Newton's method gets there in a few steps.
    let mut t = x;
    for _ in 0..8 {
        let miss = at(X, t) - x;
        if miss.abs() < 1.0e-5 {
            break;
        }
        t -= (miss / ((3.0 * X[0] * t + 2.0 * X[1]) * t + X[2])).clamp(-0.25, 0.25);
    }
    at(Y, t) * 360.0
}

/// `DaylightDetectorBlock.updateSignalStrength`.
pub fn daylight(w: &mut World, s: State, p: BlockPos) {
    use std::f32::consts::PI;
    let mut n = (w.light_at(crate::light::Layer::Sky, p) - w.env.sky_darken()).max(0);
    if s.on(Prop::Inverted) {
        n = 15 - n;
    } else if n > 0 {
        let time = if w.env.dimension.kind() == vs_data::Dimension::Overworld { w.env.day_time } else { 6000 };
        let mut a = sun_angle(time) * (PI / 180.0);
        a += (if a < PI { 0.0 } else { PI * 2.0 } - a) * 0.2;
        n = (n as f32 * vs_math::mth::cos(a as f64) + 0.5).floor() as i32;
    }
    let n = n.clamp(0, 15) as u8;
    if s.val(Prop::Power) != n {
        w.set_all(p, s.with(Prop::Power, n));
    }
}

/// `onExplosionHit` for bursts of wind, which trigger blocks instead of breaking them.
pub fn blown(w: &mut World, s: State, p: BlockPos) {
    use Kind::*;
    let powered = s.on(Prop::Powered);
    match s.kind() {
        DoorBlock | WeatheringCopperDoorBlock if s.block_info().sounds.by_wind && !powered && s.val(Prop::Half) == val::LOWER => {
            set_door(w, p, !s.on(Prop::Open));
        }
        TrapDoorBlock | WeatheringCopperTrapDoorBlock if s.block_info().sounds.by_wind && !powered => {
            let open = !s.on(Prop::Open);
            w.set(p, s.with_bool(Prop::Open, open), flag::CLIENTS);
            if s.on(Prop::Waterlogged) {
                w.schedule_water(p);
            }
            announce_open(w, s, p, open, None);
        }
        FenceGateBlock if !powered => {
            let open = !s.on(Prop::Open);
            w.set_all(p, s.with_bool(Prop::Open, open));
            announce_open(w, s, p, open, None);
        }
        ButtonBlock if !powered => press_button(w, s, p, None),
        LeverBlock => pull_lever(w, s, p, None),
        BellBlock => ring(w, s, p, Dir::from_id(s.val(Prop::Facing))),
        CandleBlock | CandleCakeBlock if s.on(Prop::Lit) => {
            w.set_all(p, s.with_bool(Prop::Lit, false));
            w.sound(None, p, sound::BLOCK_CANDLE_EXTINGUISH, 1.0, 1.0);
            w.notice(game_event::BLOCK_CHANGE, p);
        }
        _ => {}
    }
}

pub fn ring(w: &mut World, s: State, p: BlockPos, from: Dir) {
    if !w.rare_ok(None, Rare::Bell, |w, _| Event { screen: from.name().into(), ..rare::at(w, p) }) {
        return;
    }
    w.event(p, s.block(), 1, from.id());
    w.sound(None, p, sound::BLOCK_BELL_USE, 2.0, 1.0);
    w.notice(game_event::BLOCK_CHANGE, p);
}
