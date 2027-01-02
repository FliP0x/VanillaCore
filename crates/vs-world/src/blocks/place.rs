//! Which state a block gets when it is placed.

use super::{connect, plants, wire};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::ids::{BlockTag, Kind, Prop, block, val};
use vs_data::{State, Support, data, default_state};
use vs_math::mth;

/// Everything about the click that placement can depend on.
#[derive(Clone, Debug)]
pub struct Place {
    /// Where the block will go.
    pub pos: BlockPos,
    pub face: Dir,
    /// Exact point that was clicked, in world coordinates.
    pub click: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub sneaking: bool,
    /// Whether the clicked block itself is replaced, instead of the space next to it.
    pub replacing: bool,
    pub inside: bool,
    pub item: u16,
}

impl Place {
    /// `BlockPlaceContext`: finds the target position for a click on `clicked`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(w: &World, clicked: BlockPos, face: Dir, click: [f64; 3], inside: bool, look: (f32, f32), sneaking: bool, item: u16) -> Self {
        let mut p = Self { pos: clicked, face, click, yaw: look.0, pitch: look.1, sneaking, replacing: true, inside, item };
        p.replacing = p.can_replace(w, w.get(clicked));
        if !p.replacing {
            p.pos = clicked.rel(face);
        }
        p
    }

    /// `BlockPlaceContext.at`: the same click, aimed at another position.
    pub fn at(&self, pos: BlockPos, dir: Dir) -> Self {
        let (x, y, z) = dir.offset();
        let c = pos.center();
        let click = [c[0] + x as f64 * 0.5, c[1] + y as f64 * 0.5, c[2] + z as f64 * 0.5];
        Self { pos, face: dir, click, replacing: true, inside: false, ..self.clone() }
    }

    pub fn can_place(&self, w: &World) -> bool {
        self.replacing || self.can_replace(w, w.get(self.pos))
    }

    pub fn horizontal(&self) -> Dir {
        Dir::from_yaw(self.yaw)
    }

    /// All six directions, starting with the one looked at. If the space next to the clicked block is
    /// used, that block comes first.
    pub fn looking(&self) -> [Dir; 6] {
        let mut d = nearest_directions(self.yaw, self.pitch);
        if !self.replacing {
            let first = self.face.opposite();
            let i = d.iter().position(|x| *x == first).unwrap_or(0);
            d[..=i].rotate_right(1);
        }
        d
    }

    fn looking_first(&self) -> Dir {
        nearest_directions(self.yaw, self.pitch)[0]
    }

    fn upper_half(&self) -> bool {
        self.face == Dir::Down || (self.face != Dir::Up && self.click[1] - self.pos.y as f64 > 0.5)
    }

    /// `BlockState.canBeReplaced(context)`.
    pub fn can_replace(&self, w: &World, s: State) -> bool {
        let same = data().items[self.item as usize].block == Some(s.block());
        match s.kind() {
            Kind::SlabBlock | Kind::WeatheringCopperSlabBlock => {
                let half = s.val(Prop::Type);
                if half == val::DOUBLE || !same {
                    return false;
                }
                if !self.replacing {
                    return true;
                }
                let above = self.click[1] - self.pos.y as f64 > 0.5;
                if half == val::BOTTOM {
                    self.face == Dir::Up || above && self.face.is_horizontal()
                } else {
                    self.face == Dir::Down || !above && self.face.is_horizontal()
                }
            }
            Kind::SnowLayerBlock => {
                let layers = s.val(Prop::Layers);
                if !same || layers >= 8 { layers == 1 } else { !self.replacing || self.face == Dir::Up }
            }
            Kind::CandleBlock => !self.sneaking && same && s.val(Prop::Candles) < 4 || s.replaceable() && !same,
            Kind::SeaPickleBlock => !self.sneaking && same && s.val(Prop::Pickles) < 4 || s.replaceable() && !same,
            Kind::TurtleEggBlock => !self.sneaking && same && s.val(Prop::Eggs) < 4 || s.replaceable() && !same,
            Kind::FlowerBedBlock => !self.sneaking && same && s.val(Prop::FlowerAmount) < 4 || s.replaceable() && !same,
            Kind::LeafLitterBlock => !self.sneaking && same && s.val(Prop::SegmentAmount) < 4 || s.replaceable() && !same,
            // Looks at the block being replaced, whichever item is used: a full vine resists everything.
            Kind::VineBlock => {
                let here = w.get(self.pos);
                if here.is(s.block()) { connect::vine_faces(here) < 5 } else { s.replaceable() && !same }
            }
            Kind::MultifaceBlock | Kind::GlowLichenBlock | Kind::SculkVeinBlock => {
                !same || connect::FACE_PROPS.iter().any(|p| !s.on(*p))
            }
            Kind::ScaffoldingBlock => same,
            Kind::PitcherCropBlock => false,
            Kind::KelpPlantBlock | Kind::WeepingVinesPlantBlock | Kind::TwistingVinesPlantBlock | Kind::CaveVinesPlantBlock => {
                s.replaceable() && data().items[self.item as usize].block != Some(plants::head_of(s.block()))
            }
            _ => s.replaceable() && !same,
        }
    }
}

/// `Direction.orderedByNearest`.
pub fn nearest_directions(yaw: f32, pitch: f32) -> [Dir; 6] {
    const RAD: f32 = std::f32::consts::PI / 180.0;
    let (px, py) = (pitch * RAD, -yaw * RAD);
    let (sin_x, cos_x) = (mth::sin(px as f64), mth::cos(px as f64));
    let (sin_y, cos_y) = (mth::sin(py as f64), mth::cos(py as f64));
    let x = if sin_y > 0.0 { Dir::East } else { Dir::West };
    let y = if sin_x < 0.0 { Dir::Up } else { Dir::Down };
    let z = if cos_y > 0.0 { Dir::South } else { Dir::North };
    let (yaw_x, mag_y, yaw_z) = (sin_y.abs(), sin_x.abs(), cos_y.abs());
    let (mag_x, mag_z) = (yaw_x * cos_x, yaw_z * cos_x);
    let [a, b, c] = if yaw_x > yaw_z {
        if mag_y > mag_x {
            [y, x, z]
        } else if mag_z > mag_y {
            [x, z, y]
        } else {
            [x, y, z]
        }
    } else if mag_y > mag_z {
        [y, z, x]
    } else if mag_x > mag_y {
        [z, x, y]
    } else {
        [z, y, x]
    };
    [a, b, c, c.opposite(), b.opposite(), a.opposite()]
}

/// Sixteenths of a turn, for signs, banners and heads.
pub fn segment(degrees: f32) -> u8 {
    ((degrees * 16.0 / 360.0 + 0.5).floor() as i32 & 15) as u8
}

/// `Block.getStateForPlacement`. `None` means the block cannot go there.
pub fn state_for(w: &mut World, b: u16, c: &Place) -> Option<State> {
    let base = default_state(b);
    let pos = c.pos;
    let here = w.get(pos);
    let water = here.is_water_source();
    let wet = |s: State| s.with_bool(Prop::Waterlogged, water);
    let toward = c.horizontal();
    let facing = |d: Dir| base.with(Prop::Facing, d.id());
    // The first direction looked at, among the horizontal ones, that gives a state able to stay.
    let first_wall = |w: &World, away: bool| {
        let dirs = c.looking().into_iter().filter(|d| d.is_horizontal());
        dirs.map(|d| facing(if away { d.opposite() } else { d })).find(|s| w.can_survive(*s, pos))
    };
    let info = &data().blocks[b as usize];
    use Kind::*;
    Some(match info.kind {
        BedBlock | StrawBedBlock => {
            let head = pos.rel(toward);
            if !c.can_replace(w, w.get(head)) || !w.env.border().has(head) {
                return None;
            }
            facing(toward)
        }
        // Facing the player.
        FurnaceBlock | SmokerBlock | BlastFurnaceBlock | BeehiveBlock | CarvedPumpkinBlock | ChiseledBookShelfBlock | GlazedTerracottaBlock
        | LecternBlock | LoomBlock | StonecutterBlock | VaultBlock | EndPortalFrameBlock | ComparatorBlock => facing(toward.opposite()),
        CopperGolemStatueBlock | WeatheringCopperGolemStatueBlock | DriedGhastBlock | EnderChestBlock => wet(facing(toward.opposite())),
        SkullBlock | WitherSkullBlock | PlayerHeadBlock => {
            base.with_bool(Prop::Powered, w.has_signal(pos)).with(Prop::Rotation, segment(c.yaw))
        }
        WallSkullBlock | WitherWallSkullBlock | PlayerWallHeadBlock | PiglinWallSkullBlock => {
            let d = c.looking().into_iter().filter(|d| d.is_horizontal()).find(|d| !c.can_replace(w, w.get(pos.rel(*d))))?;
            base.with_bool(Prop::Powered, w.has_signal(pos)).with(Prop::Facing, d.opposite().id())
        }
        AmethystClusterBlock | IceCrystalBlock | LightningRodBlock | WeatheringLightningRodBlock => wet(facing(c.face)),
        AnvilBlock => facing(toward.clockwise()),
        BambooStalkBlock => return plants::bamboo_for(w, pos),
        BannerBlock => base.with(Prop::Rotation, segment(c.yaw + 180.0)),
        BarrelBlock | CommandBlock | DispenserBlock | DropperBlock | PistonBaseBlock => facing(c.looking_first().opposite()),
        ObserverBlock => facing(c.looking_first()),
        BarrierBlock | HeavyCoreBlock | SculkSensorBlock | SculkShriekerBlock | MangroveRootsBlock | HangingRootsBlock
        | WaterloggedTransparentBlock | WeatheringCopperGrateBlock => wet(base),
        CalibratedSculkSensorBlock => wet(facing(toward)),
        BaseCoralPlantBlock | CoralPlantBlock | BaseCoralFanBlock | CoralFanBlock | ConduitBlock => {
            base.with_bool(Prop::Waterlogged, here.is_full_water())
        }
        BaseCoralWallFanBlock | CoralWallFanBlock => first_wall(w, true)?.with_bool(Prop::Waterlogged, here.is_full_water()),
        FireBlock | SoulFireBlock => super::fire::fire_for(w, pos),
        RailBlock | PoweredRailBlock | DetectorRailBlock => {
            let shape = if toward.axis() == 0 { val::EAST_WEST } else { val::NORTH_SOUTH };
            wet(base.with(Prop::Shape, shape))
        }
        BellBlock => return bell(w, base, c),
        BigDripleafBlock => {
            let below = w.get(pos.rel(Dir::Down));
            let joined = matches!(below.kind(), BigDripleafBlock | BigDripleafStemBlock);
            wet(base.with(Prop::Facing, if joined { below.val(Prop::Facing) } else { toward.opposite().id() }))
        }
        CampfireBlock => wet(facing(toward))
            .with_bool(Prop::SignalFire, w.get(pos.rel(Dir::Down)).is(block::HAY_BLOCK))
            .with_bool(Prop::Lit, !water),
        CandleBlock if here.is(b) => here.with(Prop::Candles, here.val(Prop::Candles) + 1),
        CandleBlock => wet(base),
        CeilingHangingSignBlock => ceiling_sign(w, base, c),
        ChainBlock | WeatheringCopperChainBlock => wet(base.with(Prop::Axis, c.face.axis())),
        ChestBlock | TrappedChestBlock | CopperChestBlock | WeatheringCopperChestBlock => wet(connect::chest_for(w, base, c)),
        ChorusPlantBlock => connect::chorus(w, base, pos),
        CocoaBlock => first_wall(w, false)?,
        ShelfMushroomBlock | WallBannerBlock | WallTorchBlock | TripWireHookBlock => first_wall(w, true)?,
        RedstoneWallTorchBlock => first_wall(w, true)?,
        WallSignBlock => wet(first_wall(w, true)?),
        WallHangingSignBlock => {
            let dirs = c.looking().into_iter().filter(|d| d.is_horizontal() && d.axis() != c.face.axis());
            let mut states = dirs.map(|d| facing(d.opposite()));
            wet(states.find(|s| w.can_survive(*s, pos) && connect::hanging_sign_fits(w, *s, pos))?)
        }
        ConcretePowderBlock => super::falling::powder_for(w, base, pos),
        CoralBlock => {
            if !super::plants::near_water(w, pos) {
                let delay = 60 + w.random(40);
                w.schedule(pos, b, delay);
            }
            base
        }
        CrafterBlock => {
            let front = c.looking_first().opposite();
            let top = match front {
                Dir::Down => toward.opposite(),
                Dir::Up => toward,
                _ => Dir::Up,
            };
            base.with(Prop::Orientation, orientation(front, top)).with_bool(Prop::Triggered, w.has_signal(pos))
        }
        JigsawBlock => {
            let top = if c.face.is_horizontal() { Dir::Up } else { toward.opposite() };
            base.with(Prop::Orientation, orientation(c.face, top))
        }
        CreakingHeartBlock => connect::creaking_heart(w, base.with(Prop::Axis, c.face.axis()), pos),
        DecoratedPotBlock => wet(facing(toward)).with_bool(Prop::Cracked, false),
        RepeaterBlock => {
            let s = facing(toward.opposite());
            s.with_bool(Prop::Locked, super::redstone::repeater_locked(w, pos, s))
        }
        DoorBlock | WeatheringCopperDoorBlock => {
            let above = pos.rel(Dir::Up);
            if above.y >= w.high() || !c.can_replace(w, w.get(above)) {
                return None;
            }
            let on = w.has_signal(pos) || w.has_signal(above);
            facing(toward)
                .with(Prop::Hinge, connect::door_hinge(w, c, b))
                .with_bool(Prop::Powered, on)
                .with_bool(Prop::Open, on)
                .with(Prop::Half, val::LOWER)
        }
        DoublePlantBlock | TallFlowerBlock | SmallDripleafBlock | TallSeagrassBlock => {
            let above = pos.rel(Dir::Up);
            if above.y >= w.high() || !c.can_replace(w, w.get(above)) {
                return None;
            }
            match info.kind {
                SmallDripleafBlock => wet(facing(toward.opposite())),
                TallSeagrassBlock if !w.get(above).is_full_water() => return None,
                _ => base,
            }
        }
        EndRodBlock => {
            let behind = w.get(pos.rel(c.face.opposite()));
            let flip = behind.is(b) && behind.val(Prop::Facing) == c.face.id();
            facing(if flip { c.face.opposite() } else { c.face })
        }
        LeverBlock | ButtonBlock | GrindstoneBlock => {
            let states = c.looking().map(|d| match d {
                Dir::Up => facing(toward).with(Prop::Face, val::CEILING),
                Dir::Down => facing(toward).with(Prop::Face, val::FLOOR),
                _ => facing(d.opposite()).with(Prop::Face, val::WALL),
            });
            states.into_iter().find(|s| w.can_survive(*s, pos))?
        }
        FarmlandBlock | PathBlock if !w.can_survive(base, pos) => {
            w.push_entities_up(pos, base, default_state(block::DIRT));
            default_state(block::DIRT)
        }
        FenceBlock => connect::fence(w, wet(base), pos),
        IronBarsBlock | WeatheringCopperBarsBlock | StainedGlassPaneBlock => connect::bars(w, wet(base), pos),
        WallBlock => connect::wall(w, wet(base), pos),
        FenceGateBlock => {
            let on = w.has_signal(pos);
            let sides = [toward.clockwise(), toward.counter_clockwise()];
            let in_wall = sides.iter().any(|d| w.get(pos.rel(*d)).tag(BlockTag::Walls));
            facing(toward).with_bool(Prop::Open, on).with_bool(Prop::Powered, on).with_bool(Prop::InWall, in_wall)
        }
        FlowerBedBlock | LeafLitterBlock => {
            let amount = if info.kind == FlowerBedBlock { Prop::FlowerAmount } else { Prop::SegmentAmount };
            if here.is(b) { here.with(amount, (here.val(amount) + 1).min(4)) } else { facing(toward.opposite()) }
        }
        WeepingVinesBlock | TwistingVinesBlock | CaveVinesBlock | KelpBlock => {
            if info.kind == KelpBlock && !here.is_full_water() {
                return None;
            }
            plants::vine_head_for(w, b, pos)
        }
        SeagrassBlock if !here.is_full_water() => return None,
        HopperBlock => {
            let d = c.face.opposite();
            facing(if d.is_horizontal() { d } else { Dir::Down }).with_bool(Prop::Enabled, true)
        }
        HugeMushroomBlock => {
            Dir::ALL.into_iter().fold(base, |s, d| s.with_bool(connect::side_prop(d), !w.get(pos.rel(d)).is(b)))
        }
        LadderBlock => {
            if !c.replacing {
                let behind = w.get(pos.rel(c.face.opposite()));
                if behind.is(b) && behind.val(Prop::Facing) == c.face.id() {
                    return None;
                }
            }
            wet(first_wall(w, true)?)
        }
        LanternBlock | WeatheringLanternBlock => {
            let dirs = c.looking().into_iter().filter(|d| !d.is_horizontal());
            let mut states = dirs.map(|d| base.with_bool(Prop::Hanging, d == Dir::Up));
            wet(states.find(|s| w.can_survive(*s, pos))?)
        }
        LeavesBlock | UntintedParticleLeavesBlock | TintedParticleLeavesBlock | MangroveLeavesBlock => {
            plants::leaf_distance(w, wet(base.with_bool(Prop::Persistent, true)), pos)
        }
        MangrovePropaguleBlock => wet(base).with(Prop::Age, 4),
        MossyCarpetBlock => connect::mossy_carpet(w, base, pos, true),
        MultifaceBlock | GlowLichenBlock | SculkVeinBlock => {
            let d = c.looking().into_iter().find(|d| connect::face_fits(w, b, here, pos, *d))?;
            let from = if here.is(b) { here } else { wet(base) };
            from.with_bool(connect::side_prop(d), true)
        }
        NoteBlock => super::redstone::note_instrument(w, pos, base),
        PotentSulfurBlock => super::sulfur::valid_state(w, base, pos),
        RedstoneLampBlock => base.with_bool(Prop::Lit, w.has_signal(pos)),
        RedstoneWireBlock => wire::placed_state(w, pos),
        RotatedPillarBlock | InfestedRotatedPillarBlock | HayBlock => base.with(Prop::Axis, c.face.axis()),
        ScaffoldingBlock => plants::scaffold(w, wet(base), pos),
        SeaPickleBlock if here.is(b) => here.with(Prop::Pickles, (here.val(Prop::Pickles) + 1).min(4)),
        SeaPickleBlock => wet(base),
        TurtleEggBlock if here.is(b) => here.with(Prop::Eggs, (here.val(Prop::Eggs) + 1).min(4)),
        ShelfBlock => wet(facing(toward.opposite())).with_bool(Prop::Powered, w.has_signal(pos)),
        ShulkerBoxBlock => facing(c.face),
        SlabBlock | WeatheringCopperSlabBlock if here.is(b) => here.with(Prop::Type, val::DOUBLE).with_bool(Prop::Waterlogged, false),
        SlabBlock | WeatheringCopperSlabBlock => wet(base.with(Prop::Type, if c.upper_half() { val::TOP } else { val::BOTTOM })),
        SnowLayerBlock if here.is(b) => here.with(Prop::Layers, (here.val(Prop::Layers) + 1).min(8)),
        GrassBlock | MyceliumBlock | SnowyBlock => base.with_bool(Prop::Snowy, w.get(pos.rel(Dir::Up)).tag(BlockTag::Snow)),
        JukeboxBlock => super::container::jukebox_mode(w, base, pos),
        IcicleBlock => {
            let default = if c.pitch < 0.0 { Dir::Down } else { Dir::Up };
            let s = super::dripstone::state_for(w, base, pos, default, !c.sneaking)?;
            wet(s.with_bool(Prop::Attached, super::dripstone::starts(w, s, pos)))
        }
        PointedDripstoneBlock | SulfurSpikeBlock => {
            let default = if c.pitch < 0.0 { Dir::Down } else { Dir::Up };
            wet(super::dripstone::state_for(w, base, pos, default, !c.sneaking)?)
        }
        StairBlock | WeatheringCopperStairBlock => {
            let s = wet(facing(toward).with(Prop::Half, if c.upper_half() { val::TOP } else { val::BOTTOM }));
            s.with(Prop::Shape, connect::stairs_shape(w, s, pos))
        }
        StandingSignBlock => wet(base.with(Prop::Rotation, segment(c.yaw + 180.0))),
        TrapDoorBlock | WeatheringCopperTrapDoorBlock => {
            let mut s = if !c.replacing && c.face.is_horizontal() {
                let top = c.click[1] - pos.y as f64 > 0.5;
                facing(c.face).with(Prop::Half, if top { val::TOP } else { val::BOTTOM })
            } else {
                facing(toward.opposite()).with(Prop::Half, if c.face == Dir::Up { val::BOTTOM } else { val::TOP })
            };
            if w.has_signal(pos) {
                s = s.with_bool(Prop::Open, true).with_bool(Prop::Powered, true);
            }
            wet(s)
        }
        TripWireBlock => connect::tripwire(w, base, pos),
        VineBlock => {
            let from = if here.is(b) { here } else { base };
            let mut dirs = c.looking().into_iter().filter(|d| *d != Dir::Down);
            match dirs.find(|d| !(here.is(b) && here.on(connect::side_prop(*d))) && connect::vine_holds(w, pos, *d)) {
                Some(d) => from.with_bool(connect::side_prop(d), true),
                None if here.is(b) => from,
                None => return None,
            }
        }
        _ => base,
    })
}

/// Value of the `orientation` property.
pub fn orientation(front: Dir, top: Dir) -> u8 {
    let up = |f: [u8; 4]| match top {
        Dir::North => f[0],
        Dir::East => f[1],
        Dir::South => f[2],
        _ => f[3],
    };
    match front {
        Dir::Down => up([val::DOWN_NORTH, val::DOWN_EAST, val::DOWN_SOUTH, val::DOWN_WEST]),
        Dir::Up => up([val::UP_NORTH, val::UP_EAST, val::UP_SOUTH, val::UP_WEST]),
        Dir::North => val::NORTH_UP,
        Dir::South => val::SOUTH_UP,
        Dir::West => val::WEST_UP,
        Dir::East => val::EAST_UP,
    }
}

/// Where a crafter or jigsaw points: the way back from `orientation`.
pub fn orientation_front(s: State) -> Dir {
    match s.val(Prop::Orientation) {
        val::DOWN_NORTH | val::DOWN_EAST | val::DOWN_SOUTH | val::DOWN_WEST => Dir::Down,
        val::UP_NORTH | val::UP_EAST | val::UP_SOUTH | val::UP_WEST => Dir::Up,
        val::NORTH_UP => Dir::North,
        val::SOUTH_UP => Dir::South,
        val::WEST_UP => Dir::West,
        _ => Dir::East,
    }
}

/// `Direction.getApproximateNearest`: the way a vector mostly points.
pub fn nearest(v: [f64; 3]) -> Dir {
    let along = |d: &Dir| {
        let (x, y, z) = d.offset();
        v[0] as f32 * x as f32 + v[1] as f32 * y as f32 + v[2] as f32 * z as f32
    };
    let mut best = (Dir::North, f32::MIN_POSITIVE);
    for d in Dir::ALL {
        let n = along(&d);
        if n > best.1 {
            best = (d, n);
        }
    }
    best.0
}

fn bell(w: &World, base: State, c: &Place) -> Option<State> {
    let pos = c.pos;
    let holds = |d: Dir| w.firm_at(pos.rel(d), d.opposite(), Support::Full);
    let fits = |s: State| w.can_survive(s, pos).then_some(s);
    if !c.face.is_horizontal() {
        let how = if c.face == Dir::Down { val::CEILING } else { val::FLOOR };
        return fits(base.with(Prop::Attachment, how).with(Prop::Facing, c.horizontal().id()));
    }
    let side = Dir::of_axis(c.face.axis(), false);
    let both = holds(side) && holds(side.opposite());
    let s = base.with(Prop::Facing, c.face.opposite().id());
    fits(s.with(Prop::Attachment, if both { val::DOUBLE_WALL } else { val::SINGLE_WALL }))
        .or_else(|| fits(s.with(Prop::Attachment, if holds(Dir::Down) { val::FLOOR } else { val::CEILING })))
}

fn ceiling_sign(w: &World, base: State, c: &Place) -> State {
    let above = w.get(c.pos.rel(Dir::Up));
    let toward = c.horizontal();
    let mut middle = !super::face_full(above, Dir::Down) || c.sneaking;
    if above.tag(BlockTag::AllHangingSigns) && !c.sneaking {
        let axis = match (above.get(Prop::Facing), above.get(Prop::Rotation)) {
            (Some(f), _) => Some(Dir::from_id(f).axis()),
            (_, Some(r)) if r % 4 == 0 => Some(if r % 8 == 0 { 2 } else { 0 }),
            _ => None,
        };
        if axis == Some(toward.axis()) {
            middle = false;
        }
    }
    let turn = if middle { segment(c.yaw + 180.0) } else { toward.opposite().quarter() as u8 * 4 };
    let water = w.get(c.pos).is_water_source();
    base.with_bool(Prop::Attached, middle).with(Prop::Rotation, turn).with_bool(Prop::Waterlogged, water)
}

/// The state an item puts into the world, including the checks that belong to the item.
pub fn item_state(w: &mut World, c: &Place) -> Option<State> {
    let it = &data().items[c.item as usize];
    let b = it.block?;
    let Some(wall) = it.wall_block else {
        let s = state_for(w, b, c)?;
        // Scaffolding is the one item that may be placed where the block cannot stay.
        let stays = it.name == "scaffolding" || w.can_survive(s, c.pos);
        return (stays && w.unobstructed(s, c.pos)).then_some(s);
    };
    let hanging = it.name.ends_with("hanging_sign");
    let attach = if hanging { Dir::Up } else { Dir::Down };
    let on_wall = state_for(w, wall, c);
    for d in c.looking() {
        if d == attach.opposite() {
            continue;
        }
        let s = if d == attach { state_for(w, b, c) } else { on_wall };
        let Some(s) = s else { continue };
        let fits = s.kind() != Kind::WallHangingSignBlock || connect::hanging_sign_fits(w, s, c.pos);
        if fits && w.can_survive(s, c.pos) {
            return w.unobstructed(s, c.pos).then_some(s);
        }
    }
    None
}

/// `ScaffoldingBlockItem.updatePlacementContext`: clicking scaffolding extends it.
pub fn scaffold_target(w: &World, c: &Place) -> Option<Place> {
    let b = block::SCAFFOLDING;
    if !w.get(c.pos).is(b) {
        return (plants::scaffold_distance(w, c.pos) < 7).then(|| c.clone());
    }
    let d = match (c.sneaking, c.face) {
        (true, f) => if c.inside { f.opposite() } else { f },
        (false, Dir::Up) => c.horizontal(),
        _ => Dir::Up,
    };
    let (mut p, mut far) = (c.pos.rel(d), 0);
    while far < 7 && w.inside(p.y) {
        let s = w.get(p);
        if !s.is(b) {
            return c.can_replace(w, s).then(|| c.at(p, d));
        }
        p = p.rel(d);
        far += d.is_horizontal() as i32;
    }
    None
}

