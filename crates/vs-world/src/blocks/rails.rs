//! Rails finding each other.

use super::signal;
use crate::entity::Entity;
use crate::pos::{BlockPos, Dir, PosExt};
use crate::world::World;
use vs_data::ids::{Kind, Prop, val};
use vs_data::{State, Support};

pub fn is_rail(s: State) -> bool {
    matches!(s.kind(), Kind::RailBlock | Kind::PoweredRailBlock | Kind::DetectorRailBlock)
}

/// Rails that never curve.
fn is_straight(s: State) -> bool {
    s.kind() != Kind::RailBlock
}

pub fn is_slope(shape: u8) -> bool {
    matches!(shape, val::ASCENDING_EAST | val::ASCENDING_WEST | val::ASCENDING_NORTH | val::ASCENDING_SOUTH)
}

/// Both ends of a rail: direction, and whether the end is one block higher.
fn ends(shape: u8) -> [(Dir, bool); 2] {
    use Dir::*;
    match shape {
        val::EAST_WEST => [(West, false), (East, false)],
        val::ASCENDING_EAST => [(West, false), (East, true)],
        val::ASCENDING_WEST => [(West, true), (East, false)],
        val::ASCENDING_NORTH => [(North, true), (South, false)],
        val::ASCENDING_SOUTH => [(North, false), (South, true)],
        val::SOUTH_EAST => [(East, false), (South, false)],
        val::SOUTH_WEST => [(West, false), (South, false)],
        val::NORTH_WEST => [(West, false), (North, false)],
        val::NORTH_EAST => [(East, false), (North, false)],
        _ => [(North, false), (South, false)],
    }
}

struct Rail {
    pos: BlockPos,
    state: State,
    links: Vec<BlockPos>,
}

impl Rail {
    fn new(pos: BlockPos, state: State) -> Self {
        let mut r = Self { pos, state, links: Vec::with_capacity(3) };
        r.link(state.val(Prop::Shape));
        r
    }

    fn link(&mut self, shape: u8) {
        self.links.clear();
        self.links.extend(ends(shape).map(|(d, up)| if up { self.pos.rel(d).rel(Dir::Up) } else { self.pos.rel(d) }));
    }

    fn find(w: &World, p: BlockPos) -> Option<Rail> {
        [p, p.rel(Dir::Up), p.rel(Dir::Down)].into_iter().find_map(|at| {
            let s = w.get(at);
            is_rail(s).then(|| Rail::new(at, s))
        })
    }

    fn links_to(&self, p: BlockPos) -> bool {
        self.links.iter().any(|l| l.x == p.x && l.z == p.z)
    }

    /// Forgets ends whose rail does not point back.
    fn drop_loose(&mut self, w: &World) {
        let me = self.pos;
        self.links.retain_mut(|l| match Rail::find(w, *l) {
            Some(r) if r.links_to(me) => {
                *l = r.pos;
                true
            }
            _ => false,
        });
    }

    fn accepts(&self, other: BlockPos) -> bool {
        self.links_to(other) || self.links.len() != 2
    }

    fn climb(w: &World, p: BlockPos, shape: u8) -> u8 {
        let up = |d: Dir| is_rail(w.get(p.rel(d).rel(Dir::Up)));
        match shape {
            val::NORTH_SOUTH if up(Dir::South) => val::ASCENDING_SOUTH,
            val::NORTH_SOUTH if up(Dir::North) => val::ASCENDING_NORTH,
            val::EAST_WEST if up(Dir::West) => val::ASCENDING_WEST,
            val::EAST_WEST if up(Dir::East) => val::ASCENDING_EAST,
            s => s,
        }
    }

    fn connect(&mut self, w: &mut World, other: BlockPos) {
        self.links.push(other);
        let [n, s, we, e] = [Dir::North, Dir::South, Dir::West, Dir::East].map(|d| self.links_to(self.pos.rel(d)));
        let mut shape = if we || e { val::EAST_WEST } else { val::NORTH_SOUTH };
        if !is_straight(self.state) {
            shape = match (n, s, we, e) {
                (false, true, false, true) => val::SOUTH_EAST,
                (false, true, true, false) => val::SOUTH_WEST,
                (true, false, true, false) => val::NORTH_WEST,
                (true, false, false, true) => val::NORTH_EAST,
                _ => shape,
            };
        }
        self.state = self.state.with(Prop::Shape, Self::climb(w, self.pos, shape));
        w.set_all(self.pos, self.state);
    }
}

/// `RailState.place`: turns a rail towards its neighbours. Returns the new state.
pub fn turn(w: &mut World, s: State, p: BlockPos, first: bool) -> State {
    let powered = w.has_signal(p);
    let current = s.val(Prop::Shape);
    let joins = |d: Dir| {
        Rail::find(w, p.rel(d)).is_some_and(|mut r| {
            r.drop_loose(w);
            r.accepts(p)
        })
    };
    let [n, so, we, e] = [Dir::North, Dir::South, Dir::West, Dir::East].map(joins);
    let (ns, ew) = (n || so, we || e);
    let curves = !is_straight(s);
    let mut shape = match (ns, ew) {
        (true, false) => Some(val::NORTH_SOUTH),
        (false, true) => Some(val::EAST_WEST),
        _ => None,
    };
    if curves {
        shape = match (n, so, we, e) {
            (false, true, false, true) => Some(val::SOUTH_EAST),
            (false, true, true, false) => Some(val::SOUTH_WEST),
            (true, false, true, false) => Some(val::NORTH_WEST),
            (true, false, false, true) => Some(val::NORTH_EAST),
            _ => shape,
        };
    }
    if shape.is_none() && ns && ew {
        shape = Some(current);
        if curves {
            // At a junction, power decides which corner wins.
            let mut corners =
                [(so && e, val::SOUTH_EAST), (so && we, val::SOUTH_WEST), (n && e, val::NORTH_EAST), (n && we, val::NORTH_WEST)];
            if powered {
                corners.reverse();
            }
            shape = corners.iter().find(|c| c.0).map(|c| c.1).or(shape);
        }
    }
    let shape = shape.map_or(current, |s| Rail::climb(w, p, s));
    let new = s.with(Prop::Shape, shape);
    if first || w.get(p) != new {
        w.set_all(p, new);
        for l in Rail::new(p, new).links {
            if let Some(mut r) = Rail::find(w, l) {
                r.drop_loose(w);
                if r.accepts(p) {
                    r.connect(w, p);
                }
            }
        }
    }
    new
}

/// Neighbours a detector rail passes its power on to.
pub fn notify_links(w: &mut World, s: State, p: BlockPos) {
    for at in Rail::new(p, s).links {
        let n = w.get(at);
        w.update_known(at, n, n.block(), false);
    }
}

pub fn placed(w: &mut World, s: State, p: BlockPos, moved: bool) -> State {
    let s = turn(w, s, p, true);
    if is_straight(s) {
        w.update_known(p, s, s.block(), moved);
    }
    if s.kind() == Kind::DetectorRailBlock {
        detect(w, s, p);
    }
    s
}

pub fn removed(w: &mut World, s: State, p: BlockPos, moved: bool) {
    if moved {
        return;
    }
    let b = s.block();
    if is_slope(s.val(Prop::Shape)) {
        w.update_around(p.rel(Dir::Up), b);
    }
    if is_straight(s) {
        w.update_around(p, b);
        w.update_around(p.rel(Dir::Down), b);
    }
}

pub fn neighbor(w: &mut World, s: State, p: BlockPos, source: u16, moved: bool) {
    if !w.get(p).is(s.block()) {
        return;
    }
    let holds = |d: Dir| w.firm_at(p.rel(d), Dir::Up, Support::Rigid);
    let climbs = match s.val(Prop::Shape) {
        val::ASCENDING_EAST => Some(Dir::East),
        val::ASCENDING_WEST => Some(Dir::West),
        val::ASCENDING_NORTH => Some(Dir::North),
        val::ASCENDING_SOUTH => Some(Dir::South),
        _ => None,
    };
    if !holds(Dir::Down) || climbs.is_some_and(|d| !holds(d)) {
        w.drop_block(s, p);
        w.remove(p, moved);
        return;
    }
    match s.kind() {
        Kind::RailBlock => {
            let around = || Dir::HORIZONTAL.iter().filter(|d| Rail::find(w, p.rel(**d)).is_some()).count();
            if vs_data::default_state(source).signal_source() && around() == 3 {
                turn(w, s, p, false);
            }
        }
        Kind::PoweredRailBlock => power(w, s, p),
        _ => {}
    }
}

/// `DetectorRailBlock.checkPressed`: gives power while a minecart is on the rail.
pub fn detect(w: &mut World, s: State, p: BlockPos) {
    detect_with(w, s, p, None);
}

/// `who` is an entity that is ticking right now.
pub fn detect_with(w: &mut World, s: State, p: BlockPos, who: Option<&Entity>) {
    if !w.can_survive(s, p) || !w.get(p).is(s.block()) {
        return;
    }
    let on = super::contact::cart_on(w, p, who);
    if on != s.on(Prop::Powered) {
        let new = s.with_bool(Prop::Powered, on);
        w.set_all(p, new);
        notify_links(w, new, p);
        w.update_around(p, s.block());
        w.update_around(p.rel(Dir::Down), s.block());
    }
    if on {
        w.schedule(p, s.block(), 20);
    }
    w.update_comparators(p, s.block());
}

fn power(w: &mut World, s: State, p: BlockPos) {
    let on = signal::powered(w, p) || finds_power(w, p, s, true, 0) || finds_power(w, p, s, false, 0);
    if on != s.on(Prop::Powered) {
        let b = s.block();
        w.set_all(p, s.with_bool(Prop::Powered, on));
        w.update_around(p.rel(Dir::Down), b);
        if is_slope(s.val(Prop::Shape)) {
            w.update_around(p.rel(Dir::Up), b);
        }
    }
}

/// Looks for a powered rail up to eight rails away.
fn finds_power(w: &World, p: BlockPos, s: State, forward: bool, depth: i32) -> bool {
    if depth >= 8 {
        return false;
    }
    let shape = s.val(Prop::Shape);
    let along_x = matches!(shape, val::EAST_WEST | val::ASCENDING_EAST | val::ASCENDING_WEST);
    let d = match (along_x, forward) {
        (true, true) => Dir::West,
        (true, false) => Dir::East,
        (false, true) => Dir::South,
        (false, false) => Dir::North,
    };
    let climbs = matches!(
        (shape, d),
        (val::ASCENDING_EAST, Dir::East) | (val::ASCENDING_WEST, Dir::West) | (val::ASCENDING_NORTH, Dir::North) | (val::ASCENDING_SOUTH, Dir::South)
    );
    let at = p.rel(d);
    let check = |at: BlockPos| {
        let n = w.get(at);
        if !n.is(s.block()) || !n.on(Prop::Powered) {
            return false;
        }
        let x = matches!(n.val(Prop::Shape), val::EAST_WEST | val::ASCENDING_EAST | val::ASCENDING_WEST);
        x == along_x && (signal::powered(w, at) || finds_power(w, at, n, forward, depth + 1))
    };
    if climbs { check(at.rel(Dir::Up)) } else { check(at) || check(at.rel(Dir::Down)) }
}

