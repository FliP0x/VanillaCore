//! Blocks whose shape follows their neighbours: fences, walls, stairs, chests, vines.

use super::place::Place;
use super::{face_full, wall_cover};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::ids::{BlockTag as T, Kind, Prop, block, val};
use vs_data::{State, Support, data, default_state};

/// The six `up`, `north`, ... properties in the order of `Dir`.
pub const FACE_PROPS: [Prop; 6] = [Prop::Down, Prop::Up, Prop::North, Prop::South, Prop::West, Prop::East];

#[inline]
pub fn side_prop(d: Dir) -> Prop {
    FACE_PROPS[d as usize]
}

/// `Block.isExceptionForConnection`: full blocks that nothing connects to.
fn never_joined(s: State) -> bool {
    use Kind::*;
    matches!(s.kind(), LeavesBlock | UntintedParticleLeavesBlock | TintedParticleLeavesBlock | MangroveLeavesBlock)
        || matches!(s.block(), block::BARRIER | block::CARVED_PUMPKIN | block::JACK_O_LANTERN | block::MELON | block::PUMPKIN)
        || s.tag(T::ShulkerBoxes)
}

pub fn is_bars(s: State) -> bool {
    matches!(s.kind(), Kind::IronBarsBlock | Kind::WeatheringCopperBarsBlock | Kind::StainedGlassPaneBlock)
}

pub fn is_stairs(s: State) -> bool {
    matches!(s.kind(), Kind::StairBlock | Kind::WeatheringCopperStairBlock)
}

pub fn is_door(s: State) -> bool {
    matches!(s.kind(), Kind::DoorBlock | Kind::WeatheringCopperDoorBlock)
}

fn gate_joins(s: State, side: Dir) -> bool {
    s.kind() == Kind::FenceGateBlock && Dir::from_id(s.val(Prop::Facing)).axis() == side.clockwise().axis()
}

/// `at` is the position of `n` here and below.
fn solid_side(w: &World, n: State, at: BlockPos, side: Dir) -> bool {
    w.firm(n, at, side, Support::Full) && !never_joined(n)
}

/// Whether a fence connects to its neighbour in direction `d`.
pub fn fence_joins(w: &World, fence: State, n: State, at: BlockPos, d: Dir) -> bool {
    let same = n.tag(T::Fences) && n.tag(T::WoodenFences) == fence.tag(T::WoodenFences);
    same || solid_side(w, n, at, d.opposite()) || gate_joins(n, d.opposite())
}

pub fn bars_join(w: &World, n: State, at: BlockPos, d: Dir) -> bool {
    is_bars(n) || n.tag(T::Walls) || solid_side(w, n, at, d.opposite())
}

fn wall_joins(w: &World, n: State, at: BlockPos, d: Dir) -> bool {
    bars_join(w, n, at, d) || gate_joins(n, d.opposite())
}

pub fn fence(w: &World, s: State, p: BlockPos) -> State {
    Dir::HORIZONTAL.into_iter().fold(s, |s, d| s.with_bool(side_prop(d), fence_joins(w, s, w.get(p.rel(d)), p.rel(d), d)))
}

pub fn bars(w: &World, s: State, p: BlockPos) -> State {
    Dir::HORIZONTAL.into_iter().fold(s, |s, d| s.with_bool(side_prop(d), bars_join(w, w.get(p.rel(d)), p.rel(d), d)))
}

pub fn wall(w: &World, s: State, p: BlockPos) -> State {
    let joined = Dir::HORIZONTAL.map(|d| wall_joins(w, w.get(p.rel(d)), p.rel(d), d));
    wall_with(s, w.get(p.rel(Dir::Up)), joined, p)
}

/// A wall after its neighbour in direction `d` changed.
pub fn wall_updated(w: &World, s: State, p: BlockPos, d: Dir, n: State) -> State {
    if d == Dir::Down {
        return s;
    }
    let joined = Dir::HORIZONTAL.map(|h| if h == d { wall_joins(w, n, p.rel(d), d) } else { s.val(side_prop(h)) != val::NONE });
    wall_with(s, if d == Dir::Up { n } else { w.get(p.rel(Dir::Up)) }, joined, p)
}

fn wall_with(mut s: State, above: State, joined: [bool; 4], p: BlockPos) -> State {
    let cover = if above.tag(T::WallSideShapeOverride) { super::outline_cover(above) } else { wall_cover(above, p) };
    let mut sides = [val::NONE; 4];
    for (i, d) in Dir::HORIZONTAL.into_iter().enumerate() {
        if joined[i] {
            sides[i] = if cover >> (i + 1) & 1 != 0 { val::TALL } else { val::LOW };
        }
        s = s.with(side_prop(d), sides[i]);
    }
    let [n, e, so, we] = sides;
    let none = |v: u8| v == val::NONE;
    let corner = none(n) && none(so) && none(we) && none(e) || none(n) != none(so) || none(we) != none(e);
    let high = n == val::TALL && so == val::TALL || e == val::TALL && we == val::TALL;
    let post = above.kind() == Kind::WallBlock && above.on(Prop::Up)
        || corner
        || !high && (above.tag(T::WallPostOverride) || cover & 1 != 0);
    s.with_bool(Prop::Up, post)
}

pub fn stairs_shape(w: &World, s: State, p: BlockPos) -> u8 {
    let facing = Dir::from_id(s.val(Prop::Facing));
    let half = s.val(Prop::Half);
    let turned = |at: Dir| {
        let n = w.get(p.rel(at));
        let f = Dir::from_id(n.val(Prop::Facing));
        (is_stairs(n) && n.val(Prop::Half) == half && f.axis() != facing.axis()).then_some(f)
    };
    let free = |d: Dir| {
        let n = w.get(p.rel(d));
        !is_stairs(n) || n.val(Prop::Facing) != facing.id() || n.val(Prop::Half) != half
    };
    if let Some(f) = turned(facing).filter(|f| free(f.opposite())) {
        return if f == facing.counter_clockwise() { val::OUTER_LEFT } else { val::OUTER_RIGHT };
    }
    if let Some(f) = turned(facing.opposite()).filter(|f| free(*f)) {
        return if f == facing.counter_clockwise() { val::INNER_LEFT } else { val::INNER_RIGHT };
    }
    val::STRAIGHT
}

pub fn door_hinge(w: &World, c: &Place, _block: u16) -> u8 {
    let d = c.horizontal();
    let up = c.pos.rel(Dir::Up);
    let at = |side: Dir| (w.get(c.pos.rel(side)), w.get(up.rel(side)));
    let (left, left_up) = at(d.counter_clockwise());
    let (right, right_up) = at(d.clockwise());
    let full = |s: State| super::full_collision(s) as i32;
    let balance = full(right) + full(right_up) - full(left) - full(left_up);
    let lower = |s: State| is_door(s) && s.val(Prop::Half) == val::LOWER;
    let (door_left, door_right) = (lower(left), lower(right));
    if door_left && !door_right || balance > 0 {
        return val::RIGHT;
    }
    if door_right && !door_left || balance < 0 {
        return val::LEFT;
    }
    let (x, _, z) = d.offset();
    let (cx, cz) = (c.click[0] - c.pos.x as f64, c.click[2] - c.pos.z as f64);
    let left = (x >= 0 || cz >= 0.5) && (x <= 0 || cz <= 0.5) && (z >= 0 || cx <= 0.5) && (z <= 0 || cx >= 0.5);
    if left { val::LEFT } else { val::RIGHT }
}

// ---- chests ----

/// Chests that can be half of a double chest.
pub fn is_chest(s: State) -> bool {
    matches!(s.kind(), Kind::ChestBlock | Kind::TrappedChestBlock) || is_copper_chest(s)
}

pub fn other_half(s: State, p: BlockPos) -> BlockPos {
    p.rel(chest_other(s))
}

fn is_copper_chest(s: State) -> bool {
    matches!(s.kind(), Kind::CopperChestBlock | Kind::WeatheringCopperChestBlock)
}

pub fn chest_joins(chest: State, n: State) -> bool {
    if is_copper_chest(chest) { n.tag(T::CopperChests) && n.get(Prop::Type).is_some() } else { n.is(chest.block()) }
}

/// Direction from one half of a double chest to the other.
pub fn chest_other(s: State) -> Dir {
    let f = Dir::from_id(s.val(Prop::Facing));
    if s.val(Prop::Type) == val::LEFT { f.clockwise() } else { f.counter_clockwise() }
}

fn chest_partner(w: &World, base: State, p: BlockPos, side: Dir) -> Option<Dir> {
    let n = w.get(p.rel(side));
    (chest_joins(base, n) && n.val(Prop::Type) == val::SINGLE).then(|| Dir::from_id(n.val(Prop::Facing)))
}

fn chest_type(w: &World, base: State, p: BlockPos, facing: Dir) -> u8 {
    if chest_partner(w, base, p, facing.clockwise()) == Some(facing) {
        val::LEFT
    } else if chest_partner(w, base, p, facing.counter_clockwise()) == Some(facing) {
        val::RIGHT
    } else {
        val::SINGLE
    }
}

pub fn chest_for(w: &World, base: State, c: &Place) -> State {
    let mut facing = c.horizontal().opposite();
    let mut kind = val::SINGLE;
    if c.face.is_horizontal() && c.sneaking {
        let side = c.face.opposite();
        if let Some(d) = chest_partner(w, base, c.pos, side).filter(|d| d.axis() != c.face.axis()) {
            facing = d;
            kind = if d.counter_clockwise() == side { val::RIGHT } else { val::LEFT };
        }
    }
    if kind == val::SINGLE && !c.sneaking {
        kind = chest_type(w, base, c.pos, facing);
    }
    let s = base.with(Prop::Facing, facing.id()).with(Prop::Type, kind);
    if is_copper_chest(s) { least_oxidized(w, s, c.pos) } else { s }
}

/// A chest after a neighbour in direction `d` changed.
pub fn chest_updated(s: State, d: Dir, n: State) -> State {
    let mut out = s;
    if chest_joins(s, n) && d.is_horizontal() {
        let other = n.val(Prop::Type);
        if s.val(Prop::Type) == val::SINGLE
            && other != val::SINGLE
            && s.val(Prop::Facing) == n.val(Prop::Facing)
            && chest_other(n) == d.opposite()
        {
            out = s.with(Prop::Type, if other == val::LEFT { val::RIGHT } else { val::LEFT });
        }
    } else if chest_other(s) == d {
        out = s.with(Prop::Type, val::SINGLE);
    }
    if is_copper_chest(s) && chest_joins(s, n) && out.val(Prop::Type) != val::SINGLE && chest_other(out) == d {
        return default_state(n.block()).copy_from(out);
    }
    out
}

/// Oxidation stage and wax of a copper block, by its name.
pub fn copper_stage(b: u16) -> (u8, bool) {
    let name = &data().blocks[b as usize].name;
    let (waxed, rest) = name.strip_prefix("waxed_").map_or((false, name.as_str()), |r| (true, r));
    let stage = ["exposed_", "weathered_", "oxidized_"].iter().position(|p| rest.starts_with(p));
    (stage.map_or(0, |s| s as u8 + 1), waxed)
}

fn unwaxed(s: State) -> State {
    let name = &s.block_info().name;
    let plain = name.strip_prefix("waxed_").and_then(|n| data().block_id(n));
    plain.map_or(s, |b| default_state(b).copy_from(s))
}

fn least_oxidized(w: &World, s: State, p: BlockPos) -> State {
    let other = w.get(p.rel(chest_other(s)));
    if s.val(Prop::Type) == val::SINGLE || !is_copper_chest(other) {
        return s;
    }
    let ((mine, wax), (theirs, wax_other)) = (copper_stage(s.block()), copper_stage(other.block()));
    let (a, b) = if wax != wax_other { (unwaxed(s), unwaxed(other)) } else { (s, other) };
    default_state(if mine <= theirs { a.block() } else { b.block() }).copy_from(a)
}

// ---- things on faces ----

/// `MultifaceBlock.canAttachTo` for the neighbour `n` in direction `d`.
#[inline]
pub fn face_holds(w: &World, n: State, at: BlockPos, d: Dir) -> bool {
    w.firm(n, at, d.opposite(), Support::Full) || face_full(n, d.opposite())
}

pub fn face_fits(w: &World, b: u16, here: State, p: BlockPos, d: Dir) -> bool {
    !(here.is(b) && here.on(side_prop(d))) && face_holds(w, w.get(p.rel(d)), p.rel(d), d)
}

const VINE_PROPS: [Prop; 5] = [Prop::Up, Prop::North, Prop::East, Prop::South, Prop::West];

pub fn vine_faces(s: State) -> usize {
    VINE_PROPS.iter().filter(|p| s.on(**p)).count()
}

pub fn vine_holds(w: &World, p: BlockPos, d: Dir) -> bool {
    if d == Dir::Down {
        return false;
    }
    if face_holds(w, w.get(p.rel(d)), p.rel(d), d) {
        return true;
    }
    let up = w.get(p.rel(Dir::Up));
    d != Dir::Up && up.is(block::VINE) && up.on(side_prop(d))
}

pub fn vine_updated(w: &World, mut s: State, p: BlockPos) -> State {
    if s.on(Prop::Up) {
        // Mojang asks the block above about its upper face here, not its lower one.
        s = s.with_bool(Prop::Up, face_holds(w, w.get(p.rel(Dir::Up)), p.rel(Dir::Up), Dir::Down));
    }
    for d in Dir::HORIZONTAL {
        if s.on(side_prop(d)) {
            s = s.with_bool(side_prop(d), vine_holds(w, p, d));
        }
    }
    s
}

/// `MossyCarpetBlock.getUpdatedState`.
pub fn mossy_carpet(w: &World, mut s: State, p: BlockPos, create: bool) -> State {
    let bottom = s.on(Prop::Bottom);
    let create = create || bottom;
    let (above, below) = (w.get(p.rel(Dir::Up)), w.get(p.rel(Dir::Down)));
    for d in Dir::HORIZONTAL {
        let prop = side_prop(d);
        let mut side = match face_holds(w, w.get(p.rel(d)), p.rel(d), d) {
            false => val::NONE,
            true if create => val::LOW,
            true => s.val(prop),
        };
        if side == val::LOW {
            if above.is(block::PALE_MOSS_CARPET) && above.val(prop) != val::NONE && !above.on(Prop::Bottom) {
                side = val::TALL;
            }
            if !bottom && below.is(block::PALE_MOSS_CARPET) && below.val(prop) == val::NONE {
                side = val::NONE;
            }
        }
        s = s.with(prop, side);
    }
    s
}

pub fn carpet_has_faces(s: State) -> bool {
    s.on(Prop::Bottom) || Dir::HORIZONTAL.iter().any(|d| s.val(side_prop(*d)) != val::NONE)
}

/// The climbing part of pale moss above a carpet. `keep` decides about each side.
pub fn carpet_topper(w: &mut World, p: BlockPos, mut keep: impl FnMut(&mut World) -> bool) -> Option<State> {
    let up = p.rel(Dir::Up);
    let old = w.get(up);
    let carpet = old.is(block::PALE_MOSS_CARPET);
    if if carpet { old.on(Prop::Bottom) } else { !old.replaceable() } {
        return None;
    }
    let base = default_state(block::PALE_MOSS_CARPET).with_bool(Prop::Bottom, false);
    let mut s = mossy_carpet(w, base, up, true);
    for d in Dir::HORIZONTAL {
        if s.val(side_prop(d)) != val::NONE && !keep(w) {
            s = s.with(side_prop(d), val::NONE);
        }
    }
    (carpet_has_faces(s) && s != old).then_some(s)
}

pub fn chorus_joins(plant: State, n: State, d: Dir) -> bool {
    n.is(plant.block()) || n.is(block::CHORUS_FLOWER) || d == Dir::Down && n.tag(T::SupportsChorusPlant)
}

pub fn chorus(w: &World, base: State, p: BlockPos) -> State {
    Dir::ALL.into_iter().fold(base, |s, d| s.with_bool(side_prop(d), chorus_joins(base, w.get(p.rel(d)), d)))
}

pub fn tripwire_joins(n: State, d: Dir) -> bool {
    if n.is(block::TRIPWIRE_HOOK) { n.val(Prop::Facing) == d.opposite().id() } else { n.is(block::TRIPWIRE) }
}

pub fn tripwire(w: &World, base: State, p: BlockPos) -> State {
    Dir::HORIZONTAL.into_iter().fold(base, |s, d| s.with_bool(side_prop(d), tripwire_joins(w.get(p.rel(d)), d)))
}

pub fn heart_has_logs(w: &World, s: State, p: BlockPos) -> bool {
    let axis = s.val(Prop::Axis);
    [false, true].iter().all(|up| {
        let n = w.get(p.rel(Dir::of_axis(axis, *up)));
        n.tag(T::PaleOakLogs) && n.val(Prop::Axis) == axis
    })
}

pub fn creaking_heart(w: &World, s: State, p: BlockPos) -> State {
    if heart_has_logs(w, s, p) && s.val(Prop::CreakingHeartState) == val::UPROOTED {
        s.with(Prop::CreakingHeartState, if w.env.creaking_active() { val::AWAKE } else { val::DORMANT })
    } else {
        s
    }
}

/// `WallHangingSignBlock.canPlace`: something on either side carries the sign.
pub fn hanging_sign_fits(w: &World, s: State, p: BlockPos) -> bool {
    let facing = Dir::from_id(s.val(Prop::Facing));
    [facing.clockwise(), facing.counter_clockwise()].iter().any(|d| {
        let n = w.get(p.rel(*d));
        if n.tag(T::WallHangingSigns) {
            Dir::from_id(n.val(Prop::Facing)).axis() == facing.axis()
        } else {
            w.firm(n, p.rel(*d), d.opposite(), Support::Full)
        }
    })
}
