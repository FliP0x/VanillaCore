//! How a block changes when one of its neighbours does.

use super::redstone::facing;
use super::{connect, dripstone, falling, fire, fluid, plants, redstone, sulfur, survive, wire};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::ids::{BlockTag as T, Kind, Prop, block, val};
use vs_data::{AIR, State, Support, default_state};

/// `BlockState.updateShape`: the state of the block at `p` now that its neighbour in direction `d` is `n`.
pub fn shape(w: &mut World, s: State, p: BlockPos, d: Dir, n: State) -> State {
    use Kind::*;
    if s.is_air() {
        return s;
    }
    let wet = s.on(Prop::Waterlogged);
    // These check first whether they fall off.
    let late = matches!(
        s.kind(),
        BigDripleafBlock | CeilingHangingSignBlock | CoralFanBlock | CoralPlantBlock | CoralWallFanBlock | HangingRootsBlock | LadderBlock
            | SeaPickleBlock | StandingSignBlock | WallSignBlock
    );
    if wet && !late {
        w.schedule_water(p);
    }
    let new = rule(w, s, p, d, n);
    if wet && late && !new.is_air() {
        w.schedule_water(p);
    }
    new
}

fn rule(w: &mut World, s: State, p: BlockPos, d: Dir, n: State) -> State {
    use Kind::*;
    let gone_if = |gone: bool| if gone { AIR } else { s };
    match s.kind() {
        // Falls off when the block it is fixed to goes.
        AmethystClusterBlock | IceCrystalBlock | BaseCoralWallFanBlock | LadderBlock | ShelfMushroomBlock | WallTorchBlock | RedstoneWallTorchBlock
        | TripWireHookBlock | WallBannerBlock | WallSignBlock | PistonHeadBlock => {
            gone_if(d.opposite() == facing(s) && !w.can_survive(s, p))
        }
        CoralWallFanBlock => {
            if d.opposite() == facing(s) && !w.can_survive(s, p) {
                return AIR;
            }
            plants::coral_dries(w, s, p);
            s
        }
        CoralPlantBlock | CoralFanBlock => {
            if d == Dir::Down && !w.can_survive(s, p) {
                return AIR;
            }
            plants::coral_dries(w, s, p);
            s
        }
        CoralBlock => {
            plants::coral_dries(w, s, p);
            s
        }
        BannerBlock | BaseCoralPlantBlock | BaseCoralFanBlock | PressurePlateBlock | WeightedPressurePlateBlock | TorchBlock
        | RedstoneTorchBlock | CakeBlock | CandleCakeBlock | ComparatorBlock | FlowerPotBlock | StandingSignBlock => {
            gone_if(d == Dir::Down && !w.can_survive(s, p))
        }
        RepeaterBlock => {
            if d == Dir::Down && !w.firm(n, p.rel(d), Dir::Up, Support::Rigid) {
                AIR
            } else if d.axis() != facing(s).axis() {
                s.with_bool(Prop::Locked, redstone::repeater_locked(w, p, s))
            } else {
                s
            }
        }
        LeverBlock | ButtonBlock | GrindstoneBlock => gone_if(d == survive::attached_to(s) && !w.can_survive(s, p)),
        CocoaBlock => gone_if(d == facing(s) && !w.can_survive(s, p)),
        LanternBlock | WeatheringLanternBlock => {
            let hold = if s.on(Prop::Hanging) { Dir::Up } else { Dir::Down };
            gone_if(d == hold && !w.can_survive(s, p))
        }
        CeilingHangingSignBlock | HangingRootsBlock | SporeBlossomBlock => {
            gone_if(d == Dir::Up && !w.can_survive(s, p))
        }
        WallHangingSignBlock => gone_if(d.axis() == facing(s).clockwise().axis() && !w.can_survive(s, p)),
        CarpetBlock | WoolCarpetBlock | SnowLayerBlock | FrogspawnBlock => gone_if(!w.can_survive(s, p)),
        // Checked again one tick later, so that whole columns collapse block by block.
        CactusBlock | SugarCaneBlock => {
            if !w.can_survive(s, p) {
                w.schedule(p, s.block(), 1);
            }
            s
        }
        ChorusFlowerBlock => {
            if d != Dir::Up && !w.can_survive(s, p) {
                w.schedule(p, s.block(), 1);
            }
            s
        }
        FarmlandBlock | PathBlock => {
            if d == Dir::Up && !w.can_survive(s, p) {
                w.schedule(p, s.block(), 1);
            }
            s
        }
        BigDripleafStemBlock => {
            if !d.is_horizontal() && !w.can_survive(s, p) {
                w.schedule(p, s.block(), 1);
            }
            s
        }
        BigDripleafBlock => {
            if d == Dir::Down && !w.can_survive(s, p) {
                AIR
            } else if d == Dir::Up && n.is(s.block()) {
                default_state(block::BIG_DRIPLEAF_STEM).copy_from(s)
            } else {
                s
            }
        }
        HangingMossBlock => {
            if !w.can_survive(s, p) {
                w.schedule(p, s.block(), 1);
            }
            s.with_bool(Prop::Tip, !w.get(p.rel(Dir::Down)).is(s.block()))
        }
        BambooStalkBlock => {
            if !w.can_survive(s, p) {
                w.schedule(p, s.block(), 1);
            }
            let older = d == Dir::Up && n.is(block::BAMBOO) && n.val(Prop::Age) > s.val(Prop::Age);
            if older { s.with(Prop::Age, s.val(Prop::Age) ^ 1) } else { s }
        }
        BambooSaplingBlock => {
            if !w.can_survive(s, p) {
                AIR
            } else if d == Dir::Up && n.is(block::BAMBOO) {
                default_state(block::BAMBOO)
            } else {
                s
            }
        }
        BedBlock | StrawBedBlock => {
            let foot = s.val(Prop::Part) == val::FOOT;
            if d != if foot { facing(s) } else { facing(s).opposite() } {
                s
            } else if n.is(s.block()) && n.val(Prop::Part) != s.val(Prop::Part) {
                s.with(Prop::Occupied, n.val(Prop::Occupied))
            } else {
                AIR
            }
        }
        DoorBlock | WeatheringCopperDoorBlock => {
            let half = s.val(Prop::Half);
            let lower = half == val::LOWER;
            if d == if lower { Dir::Up } else { Dir::Down } {
                if connect::is_door(n) && n.val(Prop::Half) != half { n.with(Prop::Half, half) } else { AIR }
            } else {
                gone_if(lower && d == Dir::Down && !w.can_survive(s, p))
            }
        }
        DoublePlantBlock | TallFlowerBlock | TallSeagrassBlock | SmallDripleafBlock => plants::double_updated(w, s, p, d, n),
        PitcherCropBlock => {
            // Young crops are one block high.
            if s.val(Prop::Age) >= 3 { plants::double_updated(w, s, p, d, n) } else { gone_if(!w.can_survive(s, p)) }
        }
        BellBlock => bell(w, s, p, d, n),
        AttachedStemBlock => {
            let info = s.block_info();
            if d == facing(s) && !info.other("fruit").is_some_and(|f| n.is(f)) {
                info.other("stem").map_or(s, |b| default_state(b).with(Prop::Age, 7))
            } else {
                gone_if(!w.can_survive(s, p))
            }
        }
        FenceBlock if d.is_horizontal() => s.with_bool(connect::side_prop(d), connect::fence_joins(w, s, n, p.rel(d), d)),
        IronBarsBlock | WeatheringCopperBarsBlock | StainedGlassPaneBlock if d.is_horizontal() => {
            s.with_bool(connect::side_prop(d), connect::bars_join(w, n, p.rel(d), d))
        }
        WallBlock => connect::wall_updated(w, s, p, d, n),
        FenceGateBlock if facing(s).clockwise().axis() == d.axis() => {
            s.with_bool(Prop::InWall, n.tag(T::Walls) || w.get(p.rel(d.opposite())).tag(T::Walls))
        }
        StairBlock | WeatheringCopperStairBlock if d.is_horizontal() => s.with(Prop::Shape, connect::stairs_shape(w, s, p)),
        ChestBlock | TrappedChestBlock | CopperChestBlock | WeatheringCopperChestBlock => connect::chest_updated(s, d, n),
        ChorusPlantBlock => {
            if !w.can_survive(s, p) {
                w.schedule(p, s.block(), 1);
                return s;
            }
            s.with_bool(connect::side_prop(d), connect::chorus_joins(s, n, d))
        }
        HugeMushroomBlock if n.is(s.block()) => s.with_bool(connect::side_prop(d), false),
        MossyCarpetBlock => {
            if !w.can_survive(s, p) {
                return AIR;
            }
            let s = connect::mossy_carpet(w, s, p, false);
            if connect::carpet_has_faces(s) { s } else { AIR }
        }
        MultifaceBlock | GlowLichenBlock | SculkVeinBlock => {
            let faces = |s: State| connect::FACE_PROPS.iter().any(|f| s.on(*f));
            let side = connect::side_prop(d);
            let s = if s.on(side) && !connect::face_holds(w, n, p.rel(d), d) { s.with_bool(side, false) } else { s };
            if faces(s) { s } else { AIR }
        }
        VineBlock if d != Dir::Down => {
            let s = connect::vine_updated(w, s, p);
            if connect::vine_faces(s) > 0 { s } else { AIR }
        }
        TripWireBlock if d.is_horizontal() => s.with_bool(connect::side_prop(d), connect::tripwire_joins(n, d)),
        RedstoneWireBlock => wire::shape(w, s, p, d, n),
        ObserverBlock => {
            if facing(s) == d && !s.on(Prop::Powered) && !w.is_scheduled(p, s.block()) {
                w.schedule(p, s.block(), 2);
            }
            s
        }
        NoteBlock if !d.is_horizontal() => redstone::note_instrument(w, p, s),
        CampfireBlock if d == Dir::Down => s.with_bool(Prop::SignalFire, n.is(block::HAY_BLOCK)),
        CreakingHeartBlock => {
            w.schedule(p, s.block(), 1);
            s
        }
        GrassBlock | MyceliumBlock | SnowyBlock if d == Dir::Up => s.with_bool(Prop::Snowy, n.tag(T::Snow)),
        FireBlock => {
            if w.can_survive(s, p) { fire::aged(w, p, s.val(Prop::Age)) } else { AIR }
        }
        SoulFireBlock => gone_if(!w.can_survive(s, p)),
        LiquidBlock => {
            fluid::shape(w, s, p, d, n);
            s
        }
        BubbleColumnBlock => {
            w.schedule_water(p);
            let grows = d == Dir::Up && !n.is(s.block()) && fluid::can_occupy(n);
            if d == Dir::Down || grows || !w.can_survive(s, p) {
                w.schedule(p, s.block(), 5);
            }
            s
        }
        KelpBlock | KelpPlantBlock | WeepingVinesBlock | WeepingVinesPlantBlock | TwistingVinesBlock | TwistingVinesPlantBlock | CaveVinesBlock
        | CaveVinesPlantBlock => plants::vine_updated(w, s, p, d, n),
        PointedDripstoneBlock | SulfurSpikeBlock | IcicleBlock => dripstone::updated(w, s, p, d),
        JukeboxBlock => super::container::jukebox_mode(w, s, p),
        PotentSulfurBlock => sulfur::valid_state(w, s, p),
        ConcretePowderBlock if falling::touches_water(w, p) => falling::concrete(s),
        BrushableBlock | ScaffoldingBlock => {
            w.schedule(p, s.block(), if s.kind() == BrushableBlock { 2 } else { 1 });
            s
        }
        SeagrassBlock => {
            if !w.can_survive(s, p) {
                return AIR;
            }
            w.schedule_water(p);
            s
        }
        NetherPortalBlock => {
            let axis = s.val(Prop::Axis);
            let across = d.is_horizontal() && d.axis() != axis;
            gone_if(!across && !n.is(s.block()) && !super::portal::complete(w, p, axis))
        }
        BeehiveBlock => {
            if w.get(p.rel(d)).kind() == FireBlock {
                super::hive::empty(w, s, p, None, super::hive::Why::Emergency);
            }
            s
        }
        _ => {
            let info = s.block_info();
            if info.leaves {
                if s.val(Prop::Distance) != plants::log_distance(n) + 1 {
                    w.schedule(p, s.block(), 1);
                }
            } else if info.falls {
                w.schedule(p, s.block(), falling::delay(s));
            } else if info.vegetation && !w.can_survive(s, p) {
                return AIR;
            }
            s
        }
    }
}

fn bell(w: &World, s: State, p: BlockPos, d: Dir, n: State) -> State {
    let how = s.val(Prop::Attachment);
    let fixed = match how {
        val::FLOOR => Dir::Down,
        val::CEILING => Dir::Up,
        _ => facing(s),
    };
    if fixed == d && how != val::DOUBLE_WALL && !w.can_survive(s, p) {
        return AIR;
    }
    if d.axis() == facing(s).axis() {
        if how == val::DOUBLE_WALL && !w.firm(n, p.rel(d), d, Support::Full) {
            return s.with(Prop::Attachment, val::SINGLE_WALL).with(Prop::Facing, d.opposite().id());
        }
        if how == val::SINGLE_WALL && fixed.opposite() == d && w.firm(n, p.rel(d), facing(s), Support::Full) {
            return s.with(Prop::Attachment, val::DOUBLE_WALL);
        }
    }
    s
}
