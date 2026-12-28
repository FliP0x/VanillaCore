//! Redstone power: who gives how much to whom.

use super::wire;
use crate::block_entity::Data;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::State;
use vs_data::ids::{Kind, Prop, block};

pub fn is_diode(s: State) -> bool {
    matches!(s.kind(), Kind::RepeaterBlock | Kind::ComparatorBlock)
}

/// Strength a block has by itself, whatever the direction.
/// What the block here gives off itself.
pub fn own_power(w: &World, p: BlockPos) -> i32 {
    own(w, w.get(p), p)
}

fn own(w: &World, s: State, p: BlockPos) -> i32 {
    use Kind::*;
    match s.kind() {
        PoweredBlock => 15,
        RedstoneTorchBlock | RedstoneWallTorchBlock => s.on(Prop::Lit) as i32 * 15,
        DaylightDetectorBlock | SculkSensorBlock | CalibratedSculkSensorBlock | TargetBlock | RedstoneWireBlock
        | WeightedPressurePlateBlock => s.val(Prop::Power) as i32,
        ComparatorBlock if s.on(Prop::Powered) => comparator_output(w, p),
        TrappedChestBlock => super::container::viewers(w, p).clamp(0, 15),
        JukeboxBlock => super::container::jukebox_plays(w, p) as i32 * 15,
        RepeaterBlock | ObserverBlock | LeverBlock | ButtonBlock | PressurePlateBlock | DetectorRailBlock | LecternBlock
        | LightningRodBlock | WeatheringLightningRodBlock | TripWireHookBlock => s.on(Prop::Powered) as i32 * 15,
        _ => 0,
    }
}

pub fn comparator_output(w: &World, p: BlockPos) -> i32 {
    match w.block_data(p) {
        Some(Data::Comparator(v)) => *v,
        _ => 0,
    }
}

/// `BlockState.getSignal`: power towards a neighbour that sees this block in direction `d`.
pub fn weak(w: &World, s: State, p: BlockPos, d: Dir) -> i32 {
    use Kind::*;
    if !s.signal_source() {
        return 0;
    }
    match s.kind() {
        RedstoneWireBlock => wire::weak(w, s, p, d),
        RepeaterBlock | ComparatorBlock | ObserverBlock if s.val(Prop::Facing) != d.id() => 0,
        RedstoneTorchBlock if d == Dir::Up => 0,
        RedstoneWallTorchBlock | CalibratedSculkSensorBlock if s.val(Prop::Facing) == d.id() => 0,
        _ => own(w, s, p),
    }
}

/// `BlockState.getDirectSignal`: power that also passes through a solid block.
pub fn strong(w: &World, s: State, p: BlockPos, d: Dir) -> i32 {
    use Kind::*;
    if !s.signal_source() {
        return 0;
    }
    match s.kind() {
        RedstoneWireBlock | RepeaterBlock | ComparatorBlock | ObserverBlock => weak(w, s, p, d),
        RedstoneTorchBlock | RedstoneWallTorchBlock if d == Dir::Down => weak(w, s, p, d),
        PressurePlateBlock | WeightedPressurePlateBlock | DetectorRailBlock | SculkSensorBlock | CalibratedSculkSensorBlock
        | TrappedChestBlock | LecternBlock
            if d == Dir::Up =>
        {
            weak(w, s, p, d)
        }
        LeverBlock | ButtonBlock if super::survive::attached_to(s).opposite() == d => own(w, s, p),
        LightningRodBlock | WeatheringLightningRodBlock | TripWireHookBlock if s.val(Prop::Facing) == d.id() => own(w, s, p),
        _ => 0,
    }
}

/// Power that solid blocks get from any side.
fn strong_into(w: &World, p: BlockPos) -> i32 {
    let mut best = 0;
    for d in Dir::ALL {
        let at = p.rel(d);
        best = best.max(strong(w, w.get(at), at, d));
        if best >= 15 {
            break;
        }
    }
    best
}

/// `Level.getSignal`: power the block at `p` gives towards the side opposite of `d`.
pub fn power(w: &World, p: BlockPos, d: Dir) -> i32 {
    let s = w.get(p);
    let direct = weak(w, s, p, d);
    if s.conductor() { direct.max(strong_into(w, p)) } else { direct }
}

/// `hasNeighborSignal`.
pub fn powered(w: &World, p: BlockPos) -> bool {
    Dir::ALL.iter().any(|d| power(w, p.rel(*d), *d) > 0)
}

pub fn best_around(w: &World, p: BlockPos) -> i32 {
    let mut best = 0;
    for d in Dir::ALL {
        best = best.max(power(w, p.rel(d), d));
        if best >= 15 {
            return 15;
        }
    }
    best
}

/// Side input of repeaters and comparators.
pub fn control(w: &World, p: BlockPos, d: Dir, diodes_only: bool) -> i32 {
    let s = w.get(p);
    if diodes_only {
        return if is_diode(s) { strong(w, s, p, d) } else { 0 };
    }
    match s.block() {
        block::REDSTONE_BLOCK => 15,
        block::REDSTONE_WIRE => s.val(Prop::Power) as i32,
        _ => strong(w, s, p, d),
    }
}

/// Whether dust bends towards this block. `d` is `None` for dust on another height.
pub fn attracts_wire(s: State, d: Option<Dir>) -> bool {
    use Kind::*;
    match s.kind() {
        RedstoneWireBlock => true,
        RepeaterBlock => d.is_some_and(|d| Dir::from_id(s.val(Prop::Facing)).axis() == d.axis()),
        ObserverBlock => d.is_some_and(|d| s.val(Prop::Facing) == d.id()),
        _ => s.signal_source() && d.is_some(),
    }
}

