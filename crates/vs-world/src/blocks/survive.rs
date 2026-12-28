//! Whether a block can stay where it is.

use super::{connect, dripstone, face_full, fire, piston, plants, wire};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::ids::{BlockTag as T, Kind, Prop, block, val};
use vs_data::{State, Support};

/// `Block.canSupportCenter`.
pub fn holds_center(w: &World, p: BlockPos, face: Dir) -> bool {
    let s = w.get(p);
    !(face == Dir::Down && s.tag(T::UnstableBottomCenter)) && w.firm(s, p, face, Support::Center)
}

/// The face a lever, button or grindstone sticks to, seen from the block.
pub fn attached_to(s: State) -> Dir {
    match s.val(Prop::Face) {
        val::CEILING => Dir::Up,
        val::FLOOR => Dir::Down,
        _ => Dir::from_id(s.val(Prop::Facing)).opposite(),
    }
}

/// `VegetationBlock.mayPlaceOn` and its overrides.
pub fn grows_on(w: &World, plant: State, ground: State, p: BlockPos) -> bool {
    use Kind::*;
    let b = plant.block();
    match plant.kind() {
        AttachedStemBlock | StemBlock => {
            let melon = b == block::MELON_STEM || b == block::ATTACHED_MELON_STEM;
            ground.tag(if melon { T::SupportsMelonStem } else { T::SupportsPumpkinStem })
        }
        AzaleaBlock => ground.tag(T::SupportsAzalea),
        CactusFlowerBlock => ground.tag(T::SupportOverrideCactusFlower) || w.firm(ground, p, Dir::Up, Support::Center),
        CropBlock | CarrotBlock | PotatoBlock | BeetrootBlock | TorchflowerCropBlock | PitcherCropBlock => ground.tag(T::SupportsCrops),
        DryVegetationBlock | ShortDryGrassBlock | TallDryGrassBlock => ground.tag(T::SupportsDryVegetation),
        LilyPadBlock => {
            let fluid = ground.is_water_source() || ground.tag(T::SupportsLilyPad);
            fluid && !w.get(p.rel(Dir::Up)).has_fluid()
        }
        MangrovePropaguleBlock => ground.tag(T::SupportsMangrovePropagule),
        MushroomBlock => ground.solid_render(),
        NetherFungusBlock => ground.tag(if b == block::CRIMSON_FUNGUS { T::SupportsCrimsonFungus } else { T::SupportsWarpedFungus }),
        NetherRootsBlock => ground.tag(if b == block::CRIMSON_ROOTS { T::SupportsCrimsonRoots } else { T::SupportsWarpedRoots }),
        NetherSproutsBlock => ground.tag(T::SupportsNetherSprouts),
        NetherWartBlock => ground.tag(T::SupportsNetherWart),
        SeagrassBlock | TallSeagrassBlock => w.firm(ground, p, Dir::Up, Support::Full) && !ground.tag(T::CannotSupportSeagrass),
        SeaPickleBlock => ground.collision().iter().any(|b| b[4] > 0.999_999_9) || w.firm(ground, p, Dir::Up, Support::Full),
        SmallDripleafBlock => {
            ground.tag(T::SupportsSmallDripleaf) || w.get(p.rel(Dir::Up)).is_water_source() && ground.tag(T::SupportsVegetation)
        }
        WitherRoseBlock => ground.tag(T::SupportsWitherRose),
        _ => ground.tag(T::SupportsVegetation),
    }
}

pub fn can_survive(w: &World, s: State, p: BlockPos) -> bool {
    use Kind::*;
    let below = p.rel(Dir::Down);
    let ground = w.get(below);
    let above = p.rel(Dir::Up);
    // Attached to the block behind it.
    let behind = |support| {
        let d = Dir::from_id(s.val(Prop::Facing));
        w.firm_at(p.rel(d.opposite()), d, support)
    };
    match s.kind() {
        AmethystClusterBlock | BaseCoralWallFanBlock | CoralWallFanBlock | LadderBlock | ShelfMushroomBlock | WallTorchBlock
        | RedstoneWallTorchBlock | TripWireHookBlock => behind(Support::Full),
        WallBannerBlock | WallSignBlock => w.get(p.rel(Dir::from_id(s.val(Prop::Facing)).opposite())).solid(),
        BambooSaplingBlock | BambooStalkBlock => ground.tag(T::SupportsBamboo),
        BannerBlock | StandingSignBlock | CakeBlock | CandleCakeBlock => ground.solid(),
        BaseCoralPlantBlock | CoralPlantBlock | BaseCoralFanBlock | CoralFanBlock | LeafLitterBlock => w.firm(ground, below, Dir::Up, Support::Full),
        PressurePlateBlock | WeightedPressurePlateBlock => w.firm(ground, below, Dir::Up, Support::Rigid) || holds_center(w, below, Dir::Up),
        RailBlock | PoweredRailBlock | DetectorRailBlock | RepeaterBlock | ComparatorBlock => w.firm(ground, below, Dir::Up, Support::Rigid),
        TorchBlock | RedstoneTorchBlock | CandleBlock => holds_center(w, below, Dir::Up),
        BellBlock => match s.val(Prop::Attachment) {
            val::CEILING => holds_center(w, above, Dir::Down),
            val::FLOOR => w.firm_at(below, Dir::Up, Support::Full),
            _ => {
                let d = Dir::from_id(s.val(Prop::Facing));
                w.firm_at(p.rel(d), d.opposite(), Support::Full)
            }
        },
        BigDripleafBlock => ground.is(s.block()) || ground.is(block::BIG_DRIPLEAF_STEM) || ground.tag(T::SupportsBigDripleaf),
        BigDripleafStemBlock => {
            let up = w.get(above);
            (ground.is(s.block()) || ground.tag(T::SupportsBigDripleaf)) && (up.is(s.block()) || up.is(block::BIG_DRIPLEAF))
        }
        BubbleColumnBlock => {
            ground.is(s.block()) || ground.tag(T::EnablesBubbleColumnPushUp) || ground.tag(T::EnablesBubbleColumnDragDown)
        }
        CactusBlock => {
            let free = Dir::HORIZONTAL.iter().map(|d| w.get(p.rel(*d))).all(|n| !n.solid() && !n.is_lava());
            free && (ground.is(s.block()) || ground.tag(T::SupportsCactus)) && !w.get(above).is_liquid_block()
        }
        CarpetBlock | WoolCarpetBlock => !ground.is_air(),
        CeilingHangingSignBlock => w.firm_at(above, Dir::Down, Support::Center),
        ChorusFlowerBlock => {
            if ground.is(block::CHORUS_PLANT) || ground.tag(T::SupportsChorusFlower) {
                return true;
            }
            let around = Dir::HORIZONTAL.map(|d| w.get(p.rel(d)));
            let plants = around.iter().filter(|n| n.is(block::CHORUS_PLANT)).count();
            ground.is_air() && plants == 1 && around.iter().filter(|n| n.is_air()).count() == 3
        }
        ChorusPlantBlock => {
            let squeezed = !w.get(above).is_air() && !ground.is_air();
            for d in Dir::HORIZONTAL {
                if w.get(p.rel(d)).is(s.block()) {
                    if squeezed {
                        return false;
                    }
                    let under = w.get(p.rel(d).rel(Dir::Down));
                    if under.is(s.block()) || under.tag(T::SupportsChorusPlant) {
                        return true;
                    }
                }
            }
            ground.is(s.block()) || ground.tag(T::SupportsChorusPlant)
        }
        CocoaBlock => w.get(p.rel(Dir::from_id(s.val(Prop::Facing)))).tag(T::SupportsCocoa),
        CropBlock | CarrotBlock | PotatoBlock | BeetrootBlock | TorchflowerCropBlock => {
            w.raw_brightness(p, 0) >= 8 && grows_on(w, s, ground, below)
        }
        DoorBlock | WeatheringCopperDoorBlock => {
            if s.val(Prop::Half) == val::LOWER { w.firm(ground, below, Dir::Up, Support::Full) } else { ground.is(s.block()) }
        }
        TallSeagrassBlock if s.val(Prop::Half) != val::UPPER => grows_on(w, s, ground, below) && w.get(p).is_full_water(),
        PitcherCropBlock if s.val(Prop::Half) != val::UPPER => w.raw_brightness(p, 0) >= 8 && grows_on(w, s, ground, below),
        DoublePlantBlock | TallFlowerBlock | PitcherCropBlock | SmallDripleafBlock | TallSeagrassBlock => {
            if s.val(Prop::Half) == val::UPPER {
                ground.is(s.block()) && ground.val(Prop::Half) == val::LOWER
            } else {
                grows_on(w, s, ground, below)
            }
        }
        LeverBlock | ButtonBlock => {
            let d = attached_to(s);
            w.firm_at(p.rel(d), d.opposite(), Support::Full)
        }
        FarmlandBlock => {
            let up = w.get(above);
            !up.solid() || up.tag(T::MaintainsFarmland)
        }
        PathBlock => {
            let up = w.get(above);
            !up.solid() || up.kind() == FenceGateBlock
        }
        FireBlock => w.firm(ground, below, Dir::Up, Support::Full) || fire::has_fuel_around(w, p),
        SoulFireBlock => ground.tag(T::SoulFireBaseBlocks),
        FrogspawnBlock => (ground.is_water_source() || ground.tag(T::SupportsFrogspawn)) && !w.get(p).has_fluid(),
        KelpBlock | KelpPlantBlock | WeepingVinesBlock | WeepingVinesPlantBlock | TwistingVinesBlock | TwistingVinesPlantBlock | CaveVinesBlock
        | CaveVinesPlantBlock => plants::vine_can_stay(w, s, p),
        HangingMossBlock => {
            let up = w.get(above);
            face_full(up, Dir::Down) || w.firm(up, above, Dir::Down, Support::Full) || up.is(block::PALE_HANGING_MOSS)
        }
        HangingRootsBlock => w.firm_at(above, Dir::Down, Support::Full),
        LanternBlock | WeatheringLanternBlock => {
            if s.on(Prop::Hanging) { holds_center(w, above, Dir::Down) } else { holds_center(w, below, Dir::Up) }
        }
        MangrovePropaguleBlock if s.on(Prop::Hanging) => w.get(above).tag(T::SupportsHangingMangrovePropagule),
        MossyCarpetBlock => {
            if s.on(Prop::Bottom) { !ground.is_air() } else { ground.is(s.block()) && ground.on(Prop::Bottom) }
        }
        MultifaceBlock | GlowLichenBlock | SculkVeinBlock => {
            let faces = Dir::ALL.iter().filter(|d| s.on(connect::side_prop(**d)));
            let mut any = false;
            for d in faces {
                if !connect::face_holds(w, w.get(p.rel(*d)), p.rel(*d), *d) {
                    return false;
                }
                any = true;
            }
            any
        }
        MushroomBlock => {
            ground.tag(T::OverridesMushroomLightRequirement) || w.raw_brightness(p, 0) < 13 && ground.solid_render()
        }
        RedstoneWireBlock => wire::stands_on(w, ground, below),
        ScaffoldingBlock => plants::scaffold_distance(w, p) < 7,
        SnowLayerBlock => {
            !ground.tag(T::CannotSupportSnowLayer)
                && (ground.tag(T::SupportOverrideSnowLayer)
                    || face_full(ground, Dir::Up)
                    || ground.is(s.block()) && ground.val(Prop::Layers) == 8)
        }
        PistonHeadBlock => piston::head_can_stay(w, s, p),
        PointedDripstoneBlock | SulfurSpikeBlock => dripstone::fits(w, p, s.block(), dripstone::tip(s)),
        SporeBlossomBlock => holds_center(w, above, Dir::Down) && !w.get(p).is_water(),
        SugarCaneBlock => {
            ground.is(s.block())
                || ground.tag(T::SupportsSugarCane)
                    && Dir::HORIZONTAL.iter().map(|d| w.get(below.rel(*d))).any(|n| n.is_water() || n.tag(T::SupportsSugarCaneAdjacently))
        }
        VineBlock => connect::vine_faces(connect::vine_updated(w, s, p)) > 0,
        _ if s.block_info().vegetation => grows_on(w, s, ground, below),
        _ => true,
    }
}
