//! Finding ways through the world.
//!
//! What a block means to a walker is looked up in a table by state, nodes live in one flat list, and all buffers
//! are reused, so a search costs little more than the block reads it needs.

use super::Entity;
use super::physics::Mover3;
use crate::blocks::full_collision;
use crate::geo::{Aabb, V3};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::sync::LazyLock;
use vs_data::ids::{BlockTag as T, Kind, Prop, block};
use vs_data::{State, data};

/// What a mob makes of a place. The order is Mojang's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Way {
    Blocked,
    Open,
    Walkable,
    WalkableDoor,
    Trapdoor,
    PowderSnow,
    OnPowderSnow,
    Fence,
    Lava,
    Water,
    WaterBorder,
    Rail,
    UnpassableRail,
    FireNear,
    Fire,
    DamagingNear,
    Damaging,
    DoorOpen,
    WoodDoor,
    IronDoor,
    Breach,
    Leaves,
    Honey,
    Cocoa,
    Cautious,
    OnTrapdoor,
    CloseToDanger,
}

const WAYS: usize = 27;
const NAMES: [&str; WAYS] = [
    "BLOCKED", "OPEN", "WALKABLE", "WALKABLE_DOOR", "TRAPDOOR", "POWDER_SNOW", "ON_TOP_OF_POWDER_SNOW", "FENCE", "LAVA", "WATER", "WATER_BORDER",
    "RAIL", "UNPASSABLE_RAIL", "FIRE_IN_NEIGHBOR", "FIRE", "DAMAGING_IN_NEIGHBOR", "DAMAGING", "DOOR_OPEN", "DOOR_WOOD_CLOSED", "DOOR_IRON_CLOSED",
    "BREACH", "LEAVES", "STICKY_HONEY", "COCOA", "DAMAGE_CAUTIOUS", "ON_TOP_OF_TRAPDOOR", "BIG_MOBS_CLOSE_TO_DANGER",
];
const COSTS: [f32; WAYS] = [
    -1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, -1.0, -1.0, 8.0, 8.0, 0.0, -1.0, 8.0, 16.0, 8.0, -1.0, 0.0, -1.0, -1.0, 4.0, -1.0, 8.0, 0.0, 0.0, 0.0, 4.0,
];

/// Costs by kind of mob.
static MALUS: LazyLock<Vec<[f32; WAYS]>> = LazyLock::new(|| {
    let of = |e: &vs_data::EntityInfo| {
        let mut c = COSTS;
        for (k, v) in e.mob.iter().flat_map(|m| &m.malus) {
            if let Some(i) = NAMES.iter().position(|n| n == k) {
                c[i] = *v;
            }
        }
        if e.name.ends_with("frog") {
            // The original raises this, but its first search for a path lowers it for good.
            c[Way::Water as usize] = 0.0;
        }
        c
    };
    data().entities.iter().map(of).collect()
});

/// The same while those at home on land and in water look for a path: they would rather swim than walk.
static AMPHIBIOUS: LazyLock<Vec<[f32; WAYS]>> = LazyLock::new(|| {
    let of = |c: &[f32; WAYS]| {
        let mut c = *c;
        c[Way::Water as usize] = 0.0;
        c[Way::Walkable as usize] = 6.0;
        c[Way::WaterBorder as usize] = 4.0;
        c
    };
    MALUS.iter().map(of).collect()
});

pub fn cost(kind: u16, way: Way) -> f32 {
    MALUS[kind as usize][way as usize]
}

/// `WalkNodeEvaluator.getPathTypeFromState`, by state.
static STATES: LazyLock<Vec<Way>> = LazyLock::new(|| (0..data().states.len()).map(|i| judge(State(i as u16))).collect());

fn judge(s: State) -> Way {
    let b = s.block();
    if s.is_air() {
        return Way::Open;
    }
    if s.tag(T::Trapdoors) || matches!(b, block::LILY_PAD | block::BIG_DRIPLEAF) {
        return Way::Trapdoor;
    }
    match b {
        block::POWDER_SNOW => return Way::PowderSnow,
        block::CACTUS | block::SWEET_BERRY_BUSH => return Way::Damaging,
        block::HONEY_BLOCK => return Way::Honey,
        block::COCOA => return Way::Cocoa,
        block::WITHER_ROSE => return Way::Cautious,
        _ if s.tag(T::Speleothems) => return Way::Cautious,
        _ => {}
    }
    if s.has_fluid() && !s.is_water() {
        return Way::Lava;
    }
    if burning(s) {
        return Way::Fire;
    }
    let open = s.on(Prop::Open);
    match s.kind() {
        Kind::DoorBlock | Kind::WeatheringCopperDoorBlock if open => return Way::DoorOpen,
        Kind::DoorBlock | Kind::WeatheringCopperDoorBlock => return if b == block::IRON_DOOR { Way::IronDoor } else { Way::WoodDoor },
        _ if s.tag(T::Rails) => return Way::Rail,
        _ if s.block_info().leaves => return Way::Leaves,
        _ if s.tag(T::Fences) || s.tag(T::Walls) || s.kind() == Kind::FenceGateBlock && !open => return Way::Fence,
        _ => {}
    }
    if !passable(s) {
        Way::Blocked
    } else if s.is_water() {
        Way::Water
    } else {
        Way::Open
    }
}

/// `NodeEvaluator.isBurningBlock`.
pub fn burning(s: State) -> bool {
    s.tag(T::Fire)
        || matches!(s.block(), block::LAVA | block::MAGMA_BLOCK | block::LAVA_CAULDRON)
        || matches!(s.kind(), Kind::CampfireBlock) && s.on(Prop::Lit)
}

/// `isPathfindable` on land.
pub fn passable(s: State) -> bool {
    use Kind::*;
    let i = s.block_info();
    match s.kind() {
        LiquidBlock => s.is_water(),
        PowderSnowBlock => true,
        FenceGateBlock | TrapDoorBlock | WeatheringCopperTrapDoorBlock | DoorBlock | WeatheringCopperDoorBlock => s.on(Prop::Open),
        SnowLayerBlock => s.val(Prop::Layers) < 5,
        _ => {
            const NO: [&str; 50] = [
                "AbstractBedBlock", "BedBlock", "AbstractCauldronBlock", "AbstractSkullBlock", "AnvilBlock", "AzaleaBlock", "BambooStalkBlock", "BellBlock",
                "BrewingStandBlock", "CactusBlock", "CakeBlock", "CampfireBlock", "CandleCakeBlock", "ChainBlock", "ChestBlock", "ChorusPlantBlock",
                "CocoaBlock", "ComposterBlock", "ConduitBlock", "CrossCollisionBlock", "DecoratedPotBlock", "DragonEggBlock", "DriedGhastBlock",
                "EnchantingTableBlock", "EnderChestBlock", "EndPortalFrameBlock", "FarmlandBlock", "FenceBlock", "FlowerPotBlock", "GrindstoneBlock",
                "HeavyCoreBlock", "HopperBlock", "LanternBlock", "LecternBlock", "MudBlock", "PathBlock", "RespawnAnchorBlock", "RodBlock",
                "SculkSensorBlock", "SeaPickleBlock", "ShelfMushroomBlock", "SnifferEggBlock", "SoulSandBlock", "SpeleothemBlock", "StairBlock",
                "StonecutterBlock", "WallBlock", "WallHangingSignBlock", "SlabBlock", "ShelfBlock",
            ];
            let piston = matches!(s.kind(), MovingPistonBlock | PistonBaseBlock | PistonHeadBlock | CopperGolemStatueBlock | WeatheringCopperGolemStatueBlock);
            !piston && !NO.iter().any(|c| i.extends(c)) && !full_collision(s)
        }
    }
}

#[inline]
fn raw(w: &World, x: i32, y: i32, z: i32) -> Way {
    STATES[w.get(BlockPos::new(x, y, z)).0 as usize]
}

/// `getPathTypeStatic`: a place judged by itself and what is around it.
pub fn way_at(w: &World, x: i32, y: i32, z: i32) -> Way {
    let here = raw(w, x, y, z);
    if here != Way::Open || y < w.low() + 1 {
        return here;
    }
    match raw(w, x, y - 1, z) {
        Way::Open | Way::Water | Way::Lava | Way::Walkable => Way::Open,
        Way::Fire => Way::Fire,
        Way::Damaging => Way::Damaging,
        Way::Honey => Way::Honey,
        Way::PowderSnow => Way::OnPowderSnow,
        Way::Cautious => Way::Cautious,
        Way::Trapdoor => Way::OnTrapdoor,
        _ => {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if dx == 0 && dz == 0 {
                            continue;
                        }
                        match raw(w, x + dx, y + dy, z + dz) {
                            Way::Damaging => return Way::DamagingNear,
                            Way::Fire | Way::Lava => return Way::FireNear,
                            Way::Water => return Way::WaterBorder,
                            Way::Cautious => return Way::Cautious,
                            _ => {}
                        }
                    }
                }
            }
            Way::Walkable
        }
    }
}

/// How a mob gets around.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gait {
    #[default]
    Walk,
    Swim,
    Fly,
    /// Walks on the ground and on the sea floor alike.
    Both,
}

#[derive(Clone, Debug, Default)]
pub struct Path {
    pub nodes: Vec<(BlockPos, u8)>,
    pub next: usize,
    pub target: BlockPos,
    pub reached: bool,
}

impl Path {
    #[inline]
    pub fn done(&self) -> bool {
        self.next >= self.nodes.len()
    }

    pub fn end(&self) -> Option<BlockPos> {
        self.nodes.last().map(|n| n.0)
    }
}

/// What the search has to know about the mob.
pub struct Walker<'a> {
    pub e: &'a Entity,
    pub gait: Gait,
    pub floats: bool,
    pub opens_doors: bool,
    pub max_fall: i32,
}

#[derive(Clone, Copy)]
struct Node {
    p: BlockPos,
    way: Way,
    malus: f32,
    g: f32,
    h: f32,
    f: f32,
    walked: f32,
    from: u32,
    /// Place in the heap, or `OUT`.
    heap: u32,
    closed: bool,
}

const OUT: u32 = u32::MAX;

#[derive(Default)]
struct Buffers {
    nodes: Vec<Node>,
    index: FxHashMap<BlockPos, u32>,
    ways: FxHashMap<BlockPos, Way>,
    heap: Vec<u32>,
}

thread_local! {
    static BUFFERS: RefCell<Buffers> = RefCell::new(Buffers::default());
}

struct Finder<'a> {
    w: &'a World,
    m: &'a Walker<'a>,
    costs: &'static [f32; WAYS],
    b: &'a mut Buffers,
    size: (i32, i32),
    on_rail: bool,
}

/// The best way to `target`, or as near to it as possible.
pub fn find(w: &World, m: &Walker, target: BlockPos, reach: i32, far: f32) -> Option<Path> {
    BUFFERS.with_borrow_mut(|b| {
        b.nodes.clear();
        b.index.clear();
        b.ways.clear();
        b.heap.clear();
        let at = m.e.block();
        let rail = |y| way_at(w, at.x, y, at.z) == Way::Rail;
        let size = ((m.e.width + 1.0).floor() as i32, (m.e.height + 1.0).floor() as i32);
        let on_rail = rail(at.y) || rail(at.y - 1);
        let costs = if m.gait == Gait::Both { &AMPHIBIOUS } else { &MALUS };
        Finder { w, m, costs: &costs[m.e.kind as usize], b, size, on_rail }.run(target, reach, far)
    })
}

fn between(a: BlockPos, b: BlockPos) -> f32 {
    let d = [(a.x - b.x) as f32, (a.y - b.y) as f32, (a.z - b.z) as f32];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

impl Finder<'_> {
    fn run(&mut self, target: BlockPos, reach: i32, far: f32) -> Option<Path> {
        let start = self.start()?;
        let from = self.b.nodes[start as usize].p;
        let h = between(from, target);
        let n = &mut self.b.nodes[start as usize];
        (n.g, n.h, n.f) = (0.0, h, h);
        let (mut best, mut best_h) = (start, h);
        self.insert(start);
        let most = (far * 16.0).floor() as i32;
        let mut count = 0;
        let mut reached = false;
        let mut near = Vec::with_capacity(32);
        while let Some(now) = self.pop() {
            count += 1;
            if count >= most {
                break;
            }
            self.b.nodes[now as usize].closed = true;
            let cur = self.b.nodes[now as usize];
            if (cur.p.x - target.x).abs() + (cur.p.y - target.y).abs() + (cur.p.z - target.z).abs() <= reach {
                reached = true;
                break;
            }
            if between(cur.p, from) >= far {
                continue;
            }
            near.clear();
            self.neighbours(now, &mut near);
            for &i in &near {
                let n = &mut self.b.nodes[i as usize];
                let d = between(cur.p, n.p);
                n.walked = cur.walked + d;
                let g = cur.g + d + n.malus;
                if n.walked < far && (n.heap == OUT || g < n.g) {
                    let h = between(n.p, target);
                    if h < best_h {
                        (best, best_h) = (i, h);
                    }
                    n.from = now;
                    n.g = g;
                    n.h = h * 1.5;
                    let f = g + n.h;
                    if n.heap != OUT {
                        self.recost(i, f);
                    } else {
                        n.f = f;
                        self.insert(i);
                    }
                }
            }
        }
        let mut nodes = Vec::new();
        let mut i = best;
        while i != OUT {
            let n = &self.b.nodes[i as usize];
            nodes.push((n.p, n.way as u8));
            i = n.from;
        }
        nodes.reverse();
        Some(Path { nodes, next: 0, target, reached })
    }

    // ---- the heap, with Mojang's way of breaking ties ----

    fn insert(&mut self, n: u32) {
        self.b.nodes[n as usize].heap = self.b.heap.len() as u32;
        self.b.heap.push(n);
        self.up(self.b.heap.len() - 1);
    }

    fn pop(&mut self) -> Option<u32> {
        let top = *self.b.heap.first()?;
        let last = self.b.heap.pop()?;
        if !self.b.heap.is_empty() {
            self.b.heap[0] = last;
            self.down(0);
        }
        self.b.nodes[top as usize].heap = OUT;
        Some(top)
    }

    fn recost(&mut self, n: u32, f: f32) {
        let old = std::mem::replace(&mut self.b.nodes[n as usize].f, f);
        let i = self.b.nodes[n as usize].heap as usize;
        if f < old { self.up(i) } else { self.down(i) }
    }

    fn up(&mut self, mut i: usize) {
        let (heap, nodes) = (&mut self.b.heap, &mut self.b.nodes);
        let n = heap[i];
        let f = nodes[n as usize].f;
        while i > 0 {
            let up = (i - 1) >> 1;
            let p = heap[up];
            if f >= nodes[p as usize].f {
                break;
            }
            heap[i] = p;
            nodes[p as usize].heap = i as u32;
            i = up;
        }
        heap[i] = n;
        nodes[n as usize].heap = i as u32;
    }

    fn down(&mut self, mut i: usize) {
        let (heap, nodes) = (&mut self.b.heap, &mut self.b.nodes);
        let n = heap[i];
        let f = nodes[n as usize].f;
        loop {
            let l = 1 + (i << 1);
            let r = l + 1;
            if l >= heap.len() {
                break;
            }
            let fl = nodes[heap[l] as usize].f;
            let fr = heap.get(r).map_or(f32::INFINITY, |r| nodes[*r as usize].f);
            let c = if fl < fr { l } else { r };
            if fl.min(fr) >= f {
                break;
            }
            heap[i] = heap[c];
            nodes[heap[i] as usize].heap = i as u32;
            i = c;
        }
        heap[i] = n;
        nodes[n as usize].heap = i as u32;
    }

    // ---- judging places ----

    fn node(&mut self, x: i32, y: i32, z: i32) -> u32 {
        let p = BlockPos::new(x, y, z);
        let nodes = &mut self.b.nodes;
        *self.b.index.entry(p).or_insert_with(|| {
            nodes.push(Node { p, way: Way::Blocked, malus: 0.0, g: 0.0, h: 0.0, f: 0.0, walked: 0.0, from: OUT, heap: OUT, closed: false });
            nodes.len() as u32 - 1
        })
    }

    #[inline]
    fn cost(&self, w: Way) -> f32 {
        self.costs[w as usize]
    }

    fn way(&mut self, x: i32, y: i32, z: i32) -> Way {
        let p = BlockPos::new(x, y, z);
        if let Some(w) = self.b.ways.get(&p) {
            return *w;
        }
        let way = match self.m.gait {
            Gait::Swim => self.swim_way(p),
            _ => self.walk_way(p),
        };
        self.b.ways.insert(p, way);
        way
    }

    fn single(&self, x: i32, y: i32, z: i32) -> Way {
        if self.m.gait == Gait::Fly {
            let here = raw(self.w, x, y, z);
            if here != Way::Open || y < self.w.low() + 1 {
                return here;
            }
            return match raw(self.w, x, y - 1, z) {
                Way::Fire | Way::Lava => Way::Fire,
                w @ (Way::Damaging | Way::Cocoa | Way::Fence) => w,
                Way::Walkable | Way::Open | Way::Water => Way::Open,
                _ => Way::Walkable,
            };
        }
        let way = way_at(self.w, x, y, z);
        if self.m.gait == Gait::Both && way == Way::Water {
            // On the floor of the sea, or next to it.
            for d in Dir::ALL {
                if raw(self.w, x + d.offset().0, y + d.offset().1, z + d.offset().2) == Way::Blocked {
                    return Way::WaterBorder;
                }
            }
        }
        way
    }

    fn walk_way(&self, p: BlockPos) -> Way {
        let (wide, high) = self.size;
        let mut seen = 0u32;
        for x in p.x..p.x + wide {
            for y in p.y..p.y + high {
                for z in p.z..p.z + wide {
                    let way = match self.single(x, y, z) {
                        Way::WoodDoor if self.m.opens_doors => Way::WalkableDoor,
                        Way::Rail if !self.on_rail => Way::UnpassableRail,
                        w => w,
                    };
                    seen |= 1 << way as u8;
                }
            }
        }
        let has = |w: Way| seen >> w as u8 & 1 != 0;
        let all = || ALL.into_iter().filter(|w| has(*w));
        if seen.count_ones() == 1 {
            return all().next().unwrap_or(Way::Blocked);
        }
        if has(Way::Fence) {
            return Way::Fence;
        }
        if has(Way::UnpassableRail) {
            return Way::UnpassableRail;
        }
        let mut worst = Way::Blocked;
        let mut most = self.cost(Way::Blocked);
        for w in all() {
            let c = self.cost(w);
            if c < 0.0 {
                return w;
            }
            if c >= most {
                (worst, most) = (w, c);
            }
        }
        let here = self.single(p.x, p.y, p.z);
        if wide > 1 {
            let cheap = self.cost(here) < most && self.cost(Way::CloseToDanger) < most;
            if cheap { Way::CloseToDanger } else { worst }
        } else if here == Way::Open && worst != Way::Open && most == 0.0 {
            Way::Open
        } else {
            worst
        }
    }

    fn swim_way(&self, p: BlockPos) -> Way {
        let (wide, high) = self.size;
        for x in p.x..p.x + wide {
            for y in p.y..p.y + high {
                for z in p.z..p.z + wide {
                    let s = self.w.get(BlockPos::new(x, y, z));
                    if !s.has_fluid() && s.is_air() && self.w.get(BlockPos::new(x, y - 1, z)).is_water() {
                        return Way::Breach;
                    }
                    if !s.is_water() || full_collision(s) {
                        return Way::Blocked;
                    }
                }
            }
        }
        Way::Water
    }

    /// The height of the ground at a place.
    fn floor(&self, p: BlockPos) -> f64 {
        if (self.m.floats || self.m.gait == Gait::Both) && self.w.get(p).is_water() {
            return p.y as f64 + 0.5;
        }
        floor_level(self.w, p)
    }

    fn start(&mut self) -> Option<u32> {
        let e = self.m.e;
        let at = e.block();
        if self.m.gait == Gait::Swim {
            let b = e.aabb();
            let n = self.node(b[0].floor() as i32, (b[1] + 0.5).floor() as i32, b[2].floor() as i32);
            return Some(n);
        }
        if self.m.gait == Gait::Both && e.in_water() {
            // Where it is, not on the ground below.
            let b = e.aabb();
            let up = if e.kind == vs_data::ids::entity::FROG { 0.0 } else { 0.5 };
            let p = BlockPos::new(b[0].floor() as i32, (b[1] + up).floor() as i32, b[2].floor() as i32);
            let way = self.way(p.x, p.y, p.z);
            let n = self.node(p.x, p.y, p.z);
            let malus = self.cost(way);
            let x = &mut self.b.nodes[n as usize];
            (x.way, x.malus) = (way, malus);
            return Some(n);
        }
        let mut y = at.y;
        let on_lava = e.kind == vs_data::ids::entity::STRIDER;
        if on_lava && self.w.get(at).is_lava() {
            while self.w.get(BlockPos::new(at.x, y + 1, at.z)).is_lava() {
                y += 1;
            }
        } else if self.m.floats && e.in_water() {
            while self.w.get(BlockPos::new(at.x, y, at.z)).is_water() {
                y += 1;
            }
            y -= (y > at.y) as i32;
        } else if e.on_ground || self.m.gait == Gait::Fly {
            y = (e.pos[1] + 0.5).floor() as i32;
        } else {
            let mut q = (e.pos[1] + 1.0).floor() as i32;
            while q > self.w.low() {
                y = q;
                q -= 1;
                let s = self.w.get(BlockPos::new(at.x, q, at.z));
                if !s.is_air() && !passable(s) {
                    break;
                }
            }
        }
        let good = |f: &mut Self, x: i32, z: i32| {
            let way = f.way(x, y, z);
            way != Way::Open && f.cost(way) >= 0.0
        };
        let mut from = (at.x, at.z);
        if self.m.gait != Gait::Fly && !good(self, at.x, at.z) {
            let b = e.aabb();
            let i = |c: f64| c.floor() as i32;
            let corners = [(i(b[0]), i(b[2])), (i(b[0]), i(b[5])), (i(b[3]), i(b[2])), (i(b[3]), i(b[5]))];
            if let Some(c) = corners.into_iter().find(|c| good(self, c.0, c.1)) {
                from = c;
            }
        }
        let way = self.way(from.0, y, from.1);
        let n = self.node(from.0, y, from.1);
        let cost = self.cost(way);
        let x = &mut self.b.nodes[n as usize];
        (x.way, x.malus) = (way, cost);
        Some(n)
    }

    // ---- where to go from a place ----

    fn neighbours(&mut self, now: u32, out: &mut Vec<u32>) {
        match self.m.gait {
            Gait::Walk | Gait::Both => self.walk_from(now, out),
            Gait::Swim | Gait::Fly => self.float_from(now, out),
        }
    }

    fn walk_from(&mut self, now: u32, out: &mut Vec<u32>) {
        let cur = self.b.nodes[now as usize];
        let p = cur.p;
        let above = self.way(p.x, p.y + 1, p.z);
        let here = self.way(p.x, p.y, p.z);
        let step = self.m.e.step_height();
        let jump = if self.cost(above) >= 0.0 && here != Way::Honey { step.max(1.0).floor() as i32 } else { 0 };
        let ground = self.floor(p);
        let mut side = [None; 4];
        for d in Dir::HORIZONTAL {
            let (dx, _, dz) = d.offset();
            let n = self.accepted(p.x + dx, p.y, p.z + dz, jump, ground, d, here);
            side[d.quarter() as usize & 3] = n;
            if let Some(i) = n {
                let x = &self.b.nodes[i as usize];
                if !x.closed && (x.malus >= 0.0 || cur.malus < 0.0) {
                    out.push(i);
                }
            }
        }
        for d in Dir::HORIZONTAL {
            let e = d.clockwise();
            let (Some(a), Some(b)) = (side[d.quarter() as usize & 3], side[e.quarter() as usize & 3]) else { continue };
            if !self.corner_ok(p, a, b) {
                continue;
            }
            let (o, q) = (d.offset(), e.offset());
            if let Some(i) = self.accepted(p.x + o.0 + q.0, p.y, p.z + o.2 + q.2, jump, ground, d, here) {
                let x = &self.b.nodes[i as usize];
                if !x.closed && x.way != Way::WalkableDoor && x.malus >= 0.0 {
                    out.push(i);
                }
            }
        }
        if self.m.gait == Gait::Both {
            for dy in [1, -1] {
                let way = self.way(p.x, p.y + dy, p.z);
                if way == Way::Water && self.cost(way) >= 0.0 {
                    let i = self.valued(p.x, p.y + dy, p.z, way, self.cost(way));
                    if !self.b.nodes[i as usize].closed {
                        out.push(i);
                    }
                }
            }
        }
    }

    fn corner_ok(&self, p: BlockPos, a: u32, b: u32) -> bool {
        let (a, b) = (&self.b.nodes[a as usize], &self.b.nodes[b as usize]);
        if a.p.y > p.y || b.p.y > p.y || a.way == Way::WalkableDoor || b.way == Way::WalkableDoor {
            return false;
        }
        let wide = self.m.e.width;
        if wide > 1.0 && (a.malus > 0.0 || b.malus > 0.0) {
            return false;
        }
        let slips = a.way == Way::Fence && b.way == Way::Fence && wide < 0.5;
        (a.p.y < p.y || a.malus >= 0.0 || slips) && (b.p.y < p.y || b.malus >= 0.0 || slips)
    }

    fn valued(&mut self, x: i32, y: i32, z: i32, way: Way, cost: f32) -> u32 {
        let i = self.node(x, y, z);
        let n = &mut self.b.nodes[i as usize];
        n.way = way;
        n.malus = n.malus.max(cost);
        i
    }

    fn blocked(&mut self, x: i32, y: i32, z: i32) -> u32 {
        let i = self.node(x, y, z);
        let n = &mut self.b.nodes[i as usize];
        (n.way, n.malus) = (Way::Blocked, -1.0);
        i
    }

    #[allow(clippy::too_many_arguments)]
    fn accepted(&mut self, x: i32, y: i32, z: i32, jump: i32, ground: f64, d: Dir, here: Way) -> Option<u32> {
        let p = BlockPos::new(x, y, z);
        if self.floor(p) - ground > (self.m.e.step_height() as f64).max(1.125) {
            return None;
        }
        let partial = |w: Way| matches!(w, Way::Fence | Way::WoodDoor | Way::IronDoor);
        let both = self.m.gait == Gait::Both;
        let way = self.way(x, y, z);
        let cost = self.cost(way);
        let mut best = (cost >= 0.0).then(|| self.valued(x, y, z, way, cost));
        if partial(here) && best.is_some() && !self.reaches(p) {
            best = None;
        }
        if way == Way::Walkable || both && matches!(way, Way::Water | Way::WaterBorder) {
            return best;
        }
        if best.is_none_or(|b| self.b.nodes[b as usize].malus < 0.0)
            && jump > 0
            && !matches!(way, Way::Fence | Way::UnpassableRail | Way::Trapdoor | Way::PowderSnow)
        {
            return self.jump_on(p, jump, ground, d, here);
        }
        if !both && way == Way::Water && !self.m.floats {
            let mut y = y - 1;
            while y > self.w.low() && self.way(x, y, z) == Way::Water {
                best = Some(self.valued(x, y, z, Way::Water, self.cost(Way::Water)));
                y -= 1;
            }
            return best;
        }
        if way == Way::Open {
            return Some(self.drop_down(x, y, z));
        }
        if partial(way) && best.is_none() {
            let i = self.node(x, y, z);
            let n = &mut self.b.nodes[i as usize];
            (n.closed, n.way, n.malus) = (true, way, COSTS[way as usize]);
            return Some(i);
        }
        best
    }

    fn drop_down(&mut self, x: i32, y: i32, z: i32) -> u32 {
        for q in (self.w.low()..y).rev() {
            if y - q > self.m.max_fall {
                return self.blocked(x, q, z);
            }
            let way = self.way(x, q, z);
            if way != Way::Open {
                let c = self.cost(way);
                return if c >= 0.0 { self.valued(x, q, z, way, c) } else { self.blocked(x, q, z) };
            }
        }
        self.blocked(x, y, z)
    }

    fn jump_on(&mut self, p: BlockPos, jump: i32, ground: f64, d: Dir, here: Way) -> Option<u32> {
        let up = self.accepted(p.x, p.y + 1, p.z, jump - 1, ground, d, here)?;
        let n = self.b.nodes[up as usize];
        let e = self.m.e;
        if e.width >= 1.0 || !matches!(n.way, Way::Open | Way::Walkable) {
            return Some(up);
        }
        let (dx, _, dz) = d.offset();
        let (cx, cz) = ((p.x - dx) as f64 + 0.5, (p.z - dz) as f64 + 0.5);
        let half = (e.width / 2.0) as f64;
        let low = self.floor(BlockPos::new(p.x - dx, p.y + 1, p.z - dz)) + 0.001;
        let high = e.height as f64 + self.floor(n.p) - 0.002;
        self.clear(&[cx - half, low, cz - half, cx + half, high, cz + half]).then_some(up)
    }

    fn clear(&self, b: &Aabb) -> bool {
        self.w.is_free(b, Mover3::of(self.m.e), self.m.e.id)
    }

    fn reaches(&self, p: BlockPos) -> bool {
        let e = self.m.e;
        let mut b = e.aabb();
        let size = [b[3] - b[0], b[4] - b[1], b[5] - b[2]];
        let by: V3 = [p.x as f64 - e.pos[0] + size[0] / 2.0, p.y as f64 - e.pos[1] + size[1] / 2.0, p.z as f64 - e.pos[2] + size[2] / 2.0];
        let steps = (crate::geo::len(by) / ((size[0] + size[1] + size[2]) / 3.0)).ceil();
        let by = by.map(|c| c * (1.0 / steps as f32) as f64);
        (1..=steps as i32).all(|_| {
            b = crate::geo::shifted(b, by);
            self.clear(&b)
        })
    }

    /// Neighbours for those that need no ground.
    fn float_from(&mut self, now: u32, out: &mut Vec<u32>) {
        let p = self.b.nodes[now as usize].p;
        let mut free = [false; 27];
        let at = |x: i32, y: i32, z: i32| ((x + 1) * 9 + (y + 1) * 3 + z + 1) as usize;
        // Straight ones first, since diagonals need them.
        for n in 1..=3 {
            for x in -1..=1i32 {
                for y in -1..=1i32 {
                    for z in -1..=1i32 {
                        if x.abs() + y.abs() + z.abs() != n || n > 1 && self.m.gait == Gait::Swim && (y != 0 || n == 3) {
                            continue;
                        }
                        let parts = [(x, 0, 0), (0, y, 0), (0, 0, z), (x, y, 0), (x, 0, z), (0, y, z)];
                        let open = parts.iter().all(|(a, b, c)| {
                            let small = a.abs() + b.abs() + c.abs();
                            small == 0 || small >= n || free[at(*a, *b, *c)]
                        });
                        if !open || !self.w.inside(p.y + y) {
                            continue;
                        }
                        let (qx, qy, qz) = (p.x + x, p.y + y, p.z + z);
                        let way = self.way(qx, qy, qz);
                        if self.m.gait == Gait::Swim && way != Way::Water {
                            continue;
                        }
                        let mut c = self.cost(way);
                        if c < 0.0 {
                            continue;
                        }
                        if way == Way::Walkable {
                            c += 1.0;
                        }
                        free[at(x, y, z)] = true;
                        let i = self.valued(qx, qy, qz, way, c);
                        if !self.b.nodes[i as usize].closed {
                            out.push(i);
                        }
                    }
                }
            }
        }
    }
}

const ALL: [Way; WAYS] = [
    Way::Blocked, Way::Open, Way::Walkable, Way::WalkableDoor, Way::Trapdoor, Way::PowderSnow, Way::OnPowderSnow, Way::Fence, Way::Lava, Way::Water,
    Way::WaterBorder, Way::Rail, Way::UnpassableRail, Way::FireNear, Way::Fire, Way::DamagingNear, Way::Damaging, Way::DoorOpen, Way::WoodDoor,
    Way::IronDoor, Way::Breach, Way::Leaves, Way::Honey, Way::Cocoa, Way::Cautious, Way::OnTrapdoor, Way::CloseToDanger,
];

/// The top of whatever is below a position.
pub fn floor_level(w: &World, p: BlockPos) -> f64 {
    let below = p.rel(Dir::Down);
    let top = w.get(below).collision().iter().map(|b| b[4]).fold(0.0, f64::max);
    below.y as f64 + top
}
