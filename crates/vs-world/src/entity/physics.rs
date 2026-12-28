//! Moving through the world: collisions, steps, fluids and what blocks do to those who pass.

use super::{Depth, Entity, inside};
use crate::blocks;
use crate::geo::{Aabb, V3, add, expand, flat2, grow, len, len2, mul, overlap, scale, shifted, sub, unit};
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::world::World;
use vs_data::ids::{BlockTag as T, Kind, attribute as attr, Prop, block, sound};
use vs_data::{State, data};
use vs_math::mth;
use vs_math::random::RandomSource;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mover {
    Own,
    Piston,
}

const EPS: f64 = 1e-7;
/// `1.0E-5F` as Java widens it.
const SMALL: f64 = 1.0e-5f32 as f64;

/// The blocks a box touches.
#[inline]
pub fn blocks_in(b: &Aabb) -> impl Iterator<Item = BlockPos> + use<> {
    let [x0, y0, z0, x1, y1, z1] = b.map(|c| c.floor() as i32);
    (z0..=z1).flat_map(move |z| (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| BlockPos::new(x, y, z))))
}

/// `Shapes.collide`: how far `b` gets along `axis`.
fn slide(axis: usize, b: &Aabb, walls: &[Aabb], mut by: f64) -> f64 {
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    for w in walls {
        if by.abs() < EPS {
            return 0.0;
        }
        if w[u] >= b[u + 3] - EPS || w[u + 3] <= b[u] + EPS || w[v] >= b[v + 3] - EPS || w[v + 3] <= b[v] + EPS {
            continue;
        }
        if by > 0.0 {
            let gap = w[axis] - b[axis + 3];
            if gap >= -EPS {
                by = by.min(gap);
            }
        } else {
            let gap = w[axis + 3] - b[axis];
            if gap <= EPS {
                by = by.max(gap);
            }
        }
    }
    by
}

/// Vertical first, then the longer horizontal way.
#[inline]
fn axis_order(v: V3) -> [usize; 3] {
    if v[0].abs() < v[2].abs() { [1, 2, 0] } else { [1, 0, 2] }
}

fn sweep(by: V3, b: &Aabb, walls: &[Aabb]) -> V3 {
    if walls.is_empty() {
        return by;
    }
    let mut done = [0.0; 3];
    for a in axis_order(by) {
        if by[a] != 0.0 {
            done[a] = slide(a, &shifted(*b, done), walls, by[a]);
        }
    }
    done
}

/// Who is moving, as far as the shape of blocks depends on it.
#[derive(Clone, Copy, Debug)]
pub struct Mover3 {
    pub feet: f64,
    pub sneaking: bool,
    pub fall: f64,
    /// Walks on powder snow, or on lava.
    pub on_snow: bool,
    pub on_lava: bool,
}

impl Mover3 {
    pub const NOBODY: Mover3 = Mover3 { feet: f64::INFINITY, sneaking: false, fall: 0.0, on_snow: false, on_lava: false };

    pub fn of(e: &Entity) -> Self {
        let boots = e.player().is_some_and(|p| p.inv.armor(0).is(vs_data::ids::item::LEATHER_BOOTS));
        Self {
            feet: e.pos[1],
            sneaking: e.flags.sneaking,
            fall: e.fall,
            on_snow: boots || e.tag(vs_data::ids::EntityTag::PowderSnowWalkableMobs),
            on_lava: e.kind == vs_data::ids::entity::STRIDER,
        }
    }
}

impl World {
    /// Adds the parts of the block at `p` that `m` cannot pass, in world coordinates.
    #[inline]
    pub fn solid_parts(&self, s: State, p: BlockPos, m: Mover3, out: &mut Vec<Aabb>) {
        let at = [p.x as f64, p.y as f64, p.z as f64];
        match s.kind() {
            Kind::MovingPistonBlock => return out.extend(blocks::piston::moving_shape(self, p).iter().map(|b| shifted(*b, at))),
            Kind::ScaffoldingBlock => {
                let above = m.feet > at[1] + 1.0 - SMALL;
                if !(above && !m.sneaking) {
                    let bottom = s.val(Prop::Distance) != 0 && s.on(Prop::Bottom) && m.feet > at[1] - SMALL;
                    if bottom {
                        out.push(shifted([0.0, 0.0, 0.0, 1.0, 0.125, 1.0], at));
                    }
                    return;
                }
            }
            Kind::PowderSnowBlock => {
                if m.fall > 2.5 {
                    out.push(shifted([0.0, 0.0, 0.0, 1.0, 0.9f32 as f64, 1.0], at));
                } else if m.on_snow && m.feet > at[1] + 1.0 - SMALL && !m.sneaking {
                    out.push(shifted([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], at));
                }
                return;
            }
            Kind::LiquidBlock => {
                if m.on_lava && s.is_lava() && s.is_source() && m.feet > at[1] + 0.5 - SMALL && !self.get(p.rel(crate::pos::Dir::Up)).is_lava() {
                    out.push(shifted([0.0, 0.0, 0.0, 1.0, 0.5, 1.0], at));
                }
                return;
            }
            _ => {}
        }
        let by = blocks::shift(s, p).unwrap_or([0.0; 2]);
        let at = [at[0] + by[0], at[1], at[2] + by[1]];
        out.extend(s.collision().iter().map(|b| shifted(*b, at)));
    }

    /// Collects everything solid that touches the box.
    pub fn walls(&self, b: &Aabb, m: Mover3) -> Vec<Aabb> {
        let mut out = Vec::new();
        self.each_wall(b, m, |parts, _| {
            out.extend_from_slice(parts);
            true
        });
        out
    }

    /// Calls `f` with the parts of every block that touches the box, until it returns false.
    pub(super) fn each_wall(&self, b: &Aabb, m: Mover3, mut f: impl FnMut(&[Aabb], BlockPos) -> bool) {
        // Fences and walls reach half a block higher than their own space.
        let lo = [0, 1, 2].map(|a| (b[a] - EPS).floor() as i32);
        let hi = [3, 4, 5].map(|a| (b[a] + EPS).floor() as i32);
        let mut parts = Vec::new();
        // Blocks that pistons move may stand outside their own space.
        let far = self.moving_blocks > 0;
        for x in lo[0] - far as i32..=hi[0] + far as i32 {
            for z in lo[2] - far as i32..=hi[2] + far as i32 {
                let Some(c) = self.chunk(BlockPos::new(x, 0, z)) else { continue };
                let outside = x < lo[0] || x > hi[0] || z < lo[2] || z > hi[2];
                for y in lo[1] - 1..=hi[1] + far as i32 {
                    let s = c.get(x as usize & 15, y, z as usize & 15);
                    if s.is_air() || (outside || y > hi[1]) && !s.is(block::MOVING_PISTON) {
                        continue;
                    }
                    let p = BlockPos::new(x, y, z);
                    if y < lo[1] && s.collision().iter().all(|b| b[4] <= 1.0) && !s.is(block::MOVING_PISTON) {
                        continue;
                    }
                    parts.clear();
                    self.solid_parts(s, p, m, &mut parts);
                    if parts.iter().any(|w| overlap(w, b)) && !f(&parts, p) {
                        return;
                    }
                }
            }
        }
    }

    /// Whether the space is free of solid blocks, and of solid entities such as boats.
    pub fn is_free(&self, b: &Aabb, m: Mover3, except: i32) -> bool {
        let mut free = true;
        self.each_wall(b, m, |_, _| {
            free = false;
            false
        });
        if free {
            self.entities.visit_solid(&grow(*b, EPS), |e| {
                free = e.id == except;
                free
            });
        }
        free
    }

    fn supporting_block(&self, b: &Aabb, m: Mover3, from: V3) -> Option<BlockPos> {
        let mut best: Option<(f64, BlockPos)> = None;
        self.each_wall(b, m, |_, p| {
            let far = crate::geo::dist2(p.center(), from);
            let better = best.is_none_or(|(d, q)| far < d || far == d && (q.y, q.z, q.x) < (p.y, p.z, p.x));
            if better {
                best = Some((far, p));
            }
            true
        });
        best.map(|b| b.1)
    }

    pub fn any_liquid(&self, b: &Aabb) -> bool {
        blocks_in(&[b[0], b[1], b[2], b[3], b[4], b[5]]).any(|p| self.get(p).has_fluid())
    }

    /// `FluidState.getHeight`.
    pub fn fluid_height(&self, s: State, p: BlockPos) -> f64 {
        let above = self.get(p.rel(Dir::Up));
        let same = s.is_water() && above.is_water() || s.is_lava() && above.is_lava();
        if same { 1.0 } else { (s.info().fluid_amount as f32 / 9.0) as f64 }
    }

    /// `FlowingFluid.getFlow`: the direction in which a fluid pulls.
    pub fn flow(&self, s: State, p: BlockPos) -> V3 {
        let own = s.info().fluid_amount as f32 / 9.0;
        let height = |n: State| {
            if !n.has_fluid() {
                Some(0.0)
            } else if n.is_water() == s.is_water() {
                Some(n.info().fluid_amount as f32 / 9.0)
            } else {
                None
            }
        };
        let mut flow = [0.0; 3];
        for d in Dir::HORIZONTAL {
            let at = p.rel(d);
            let n = self.get(at);
            let Some(h) = height(n) else { continue };
            let mut far = 0.0f32;
            if h == 0.0 {
                if !n.tag(T::BlocksFluidFlow)
                    && let Some(h) = height(self.get(at.rel(Dir::Down)))
                    && h > 0.0
                {
                    far = own - (h - 0.888_888_9);
                }
            } else {
                far = own - h;
            }
            if far != 0.0 {
                let (x, _, z) = d.offset();
                flow[0] += (x as f32 * far) as f64;
                flow[2] += (z as f32 * far) as f64;
            }
        }
        if s.is_liquid_block() && s.val(Prop::Level) >= 8 {
            let wall = |at: BlockPos, d: Dir| {
                let n = self.get(at);
                let same = n.has_fluid() && n.is_water() == s.is_water();
                !same && n.kind() != Kind::IceBlock && self.firm(n, at, d, vs_data::Support::Full)
            };
            if Dir::HORIZONTAL.iter().any(|d| wall(p.rel(*d), *d) || wall(p.rel(*d).rel(Dir::Up), *d)) {
                flow = add(unit(flow), [0.0, -6.0, 0.0]);
            }
        }
        unit(flow)
    }
}

impl Entity {
    /// Boats and shulkers, which others cannot walk through.
    pub(crate) fn is_solid_kind(&self) -> bool {
        use vs_data::ids::entity;
        self.kind == entity::SHULKER || self.info().name.ends_with("boat") || self.info().name.ends_with("raft")
    }

    pub fn step_height(&self) -> f32 {
        if self.info().is_living() && !super::ai::sulfur::full(self) { self.attr(attr::STEP_HEIGHT) as f32 } else { 0.0 }
    }

    fn collide(&self, w: &World, by: V3) -> V3 {
        let b = self.aabb();
        let up = self.step_height();
        let m = Mover3::of(self);
        let mut others = Vec::new();
        let near = grow(expand(expand(b, by), [0.0, up as f64, 0.0]), EPS);
        w.entities.visit_solid(&near, |e| {
            if e.id != self.id && self.vehicle != Some(e.id) && !self.riders.contains(&e.id) {
                others.push(e.aabb());
            }
            true
        });
        if len2(by) == 0.0 {
            return by;
        }
        let mut walls = w.walls(&expand(b, by), m);
        walls.extend_from_slice(&others);
        let done = sweep(by, &b, &walls);
        let landed = by[1] != done[1] && by[1] < 0.0;
        let blocked = by[0] != done[0] || by[2] != done[2];
        if up <= 0.0 || !(landed || self.on_ground) || !blocked {
            return done;
        }
        let ground = if landed { shifted(b, [0.0, done[1], 0.0]) } else { b };
        let mut area = expand(ground, [by[0], up as f64, by[2]]);
        if !landed {
            area[1] -= SMALL;
        }
        let mut walls = w.walls(&area, m);
        walls.extend_from_slice(&others);
        let skip = done[1] as f32;
        let mut heights: Vec<f32> = Vec::new();
        for h in walls.iter().flat_map(|w| [w[1], w[4]]) {
            let h = (h - ground[1]) as f32;
            if h >= 0.0 && h != skip && h <= up && !heights.contains(&h) {
                heights.push(h);
            }
        }
        heights.sort_by(f32::total_cmp);
        for h in heights {
            let step = sweep([by[0], h as f64, by[2]], &ground, &walls);
            if flat2(step) > flat2(done) {
                return [step[0], step[1] - (b[1] - ground[1]), step[2]];
            }
        }
        done
    }

    /// `limitPistonMovement`: several pistons together push at most half a block per tick.
    fn limit_piston(&mut self, now: i64, by: V3) -> V3 {
        if len2(by) <= EPS {
            return by;
        }
        if self.piston.0 != now {
            self.piston = (now, [0.0; 3]);
        }
        let Some(a) = (0..3).find(|a| by[*a] != 0.0) else { return [0.0; 3] };
        let total = (by[a] + self.piston.1[a]).clamp(-0.51, 0.51);
        let left = total - self.piston.1[a];
        self.piston.1[a] = total;
        let mut out = [0.0; 3];
        if left.abs() > SMALL {
            out[a] = left;
        }
        out
    }

    /// `Entity.move`.
    pub fn travel(&mut self, w: &mut World, mover: Mover, mut by: V3) {
        if self.no_physics {
            self.pos = add(self.pos, by);
            (self.hit_wall, self.hit_y, self.landed) = (false, false, false);
            return;
        }
        if mover == Mover::Piston {
            by = self.limit_piston(w.env.game_time, by);
            if by == [0.0; 3] {
                return;
            }
        }
        if len2(self.stuck) > EPS {
            if mover != Mover::Piston {
                by = mul(by, self.stuck);
            }
            self.stuck = [0.0; 3];
            self.vel = [0.0; 3];
        }
        let done = self.collide(w, by);
        let far = len2(done);
        if far > EPS || len2(by) - far < EPS {
            if self.fall != 0.0 && far >= 1.0 {
                let to = add(self.pos, scale(unit(done), len(done).min(8.0)));
                if w.falls_softly(self.pos, to) {
                    self.fall = 0.0;
                }
            }
            let from = self.pos;
            self.pos = add(self.pos, done);
            if self.moves.len() >= 100 {
                let second = self.moves.remove(1);
                self.moves[0] = (self.moves[0].0, second.1, None);
            }
            self.moves.push((from, self.pos, Some(by)));
        }
        let hit = |a: usize| (by[a] - done[a]).abs() >= SMALL;
        let (hit_x, hit_z) = (hit(0), hit(2));
        self.hit_wall = hit_x || hit_z;
        if by[1].abs() > 0.0 {
            self.hit_y = by[1] != done[1];
            self.landed = self.hit_y && by[1] < 0.0;
            self.set_ground(w, self.landed, Some(done));
        }
        let at = self.ground_block(w, 0.2);
        let s = w.get(at);
        // Players say themselves how far they fell.
        if self.player().is_none() {
            self.check_fall(w, done[1], self.on_ground, s, at);
        }
        if self.removed {
            return;
        }
        if by[1].abs() > 0.0 && self.hit_y || self.hit_wall {
            self.bounce(w, s, hit_x, hit_z, done);
        }
        self.walk_noise(w, done, at, s);
        let f = self.block_speed(w) as f64;
        self.vel = mul(self.vel, [f, 1.0, f]);
    }

    /// `restituteMovementAfterCollisions`.
    fn bounce(&mut self, w: &mut World, s: State, hit_x: bool, hit_z: bool, done: V3) {
        let own = self.own_bounce();
        let v = self.vel;
        let mut out = v;
        if hit_x {
            out[0] = -v[0] * own;
        }
        if hit_z {
            out[2] = -v[2] * own;
        }
        let mut bounced = own > 0.0 && (hit_x || hit_z);
        if self.hit_y {
            let mut keep = own;
            if self.landed {
                let calm = -v[1] <= self.gravity() || self.flags.sneaking || s.tag(T::SuppressesBounce);
                keep = if calm { 0.0 } else { keep.max(self.block_bounce(s)) };
            }
            let (mut extra, mut drag) = (0.0, 1.0);
            if keep > 0.0 {
                let part = done[1] / v[1];
                extra = part * self.gravity();
                drag = 1.0 + part * (self.air_drag() as f64 - 1.0);
                bounced = true;
            }
            out[1] = (extra - v[1]) * drag * keep;
        }
        if bounced {
            w.notice_at(vs_data::ids::game_event::BOUNCE, self.pos, self, None);
            self.sync_pos = true;
        }
        self.vel = out.map(|c| if c == 0.0 { 0.0 } else { c });
    }

    fn own_bounce(&self) -> f64 {
        if self.living.is_some() { self.attr(attr::BOUNCINESS) } else { 0.0 }
    }

    fn block_bounce(&self, s: State) -> f64 {
        let living = self.info().is_living();
        match s.kind() {
            Kind::SlimeBlock => if living { 1.0 } else { 0.8 },
            Kind::BedBlock | Kind::StrawBedBlock => if living { 0.75 } else { 0.75 * 0.8 },
            _ => 0.0,
        }
    }

    pub fn gravity(&self) -> f64 {
        use super::Body::*;
        if self.flags.no_gravity {
            return 0.0;
        }
        match &self.body {
            Item(_) | Falling(_) | Tnt(_) => 0.04,
            Xp(_) => 0.03,
            _ if self.info().is_living() => self.attr(attr::GRAVITY),
            _ => 0.0,
        }
    }

    pub fn fall_faster(&mut self) {
        self.vel[1] -= self.gravity();
    }

    pub fn air_drag(&self) -> f32 {
        if self.living.is_none() {
            return 0.98;
        }
        let all_ways = super::ai::sulfur::full(self);
        super::living::eased(if all_ways { 0.91 } else { 0.98 }, self.attr(attr::AIR_DRAG_MODIFIER))
    }

    pub fn set_ground(&mut self, w: &World, on: bool, moved: Option<V3>) {
        self.on_ground = on;
        if !on {
            self.unsupported = false;
            self.support = None;
            return;
        }
        let b = self.aabb();
        let under = [b[0], b[1] - 1e-6, b[2], b[3], b[1], b[5]];
        let m = Mover3::of(self);
        let found = w.supporting_block(&under, m, self.pos);
        if found.is_some() || self.unsupported {
            self.support = found;
            self.unsupported = found.is_none();
        } else if let Some(d) = moved {
            self.support = w.supporting_block(&shifted(under, [-d[0], 0.0, -d[2]]), m, self.pos);
            self.unsupported = self.support.is_none();
        } else {
            self.unsupported = true;
        }
    }

    /// `getOnPos`: the block the entity stands on, `below` its feet.
    pub fn ground_block(&self, w: &World, below: f32) -> BlockPos {
        let y = (self.pos[1] - below as f64).floor() as i32;
        let Some(p) = self.support else { return BlockPos::new(self.pos[0].floor() as i32, y, self.pos[2].floor() as i32) };
        if below <= 1.0e-5 {
            return p;
        }
        let s = w.get(p);
        let tall = below as f64 <= 0.5 && s.tag(T::Fences) || s.tag(T::Walls) || s.kind() == Kind::FenceGateBlock;
        if tall { p } else { BlockPos::new(p.x, y, p.z) }
    }

    pub fn floor_block(&self, w: &World) -> State {
        w.get(self.ground_block(w, 0.500001))
    }

    fn block_speed(&self, w: &World) -> f32 {
        if self.player().is_some_and(|p| p.flying) || self.flags.gliding {
            return 1.0;
        }
        let here = w.get(self.block());
        let f = here.block_info().speed;
        if here.is(block::WATER) || here.is(block::BUBBLE_COLUMN) || f as f64 != 1.0 { f } else { self.floor_block(w).block_info().speed }
    }

    /// `checkFallDamage`: counts how far the entity fell, and lets it land.
    pub fn check_fall(&mut self, w: &mut World, by: f64, on_ground: bool, s: State, p: BlockPos) {
        if self.is_boat() {
            return super::vehicle::boat_fell(self, w, by, on_ground);
        }
        if !self.in_water() && by < 0.0 {
            self.fall -= by as f32 as f64;
        }
        if on_ground {
            if self.fall > 0.0 {
                let far = self.fall;
                inside::fall_on(self, w, s, p, far);
                let on = self.support.map_or(s, |p| w.get(p));
                w.notice_at(vs_data::ids::game_event::HIT_GROUND, self.pos, self, Some(on));
            }
            self.fall = 0.0;
        }
    }

    /// Updates how deep the entity is in water and lava, and lets currents pull it.
    pub fn update_fluids(&mut self, w: &mut World) -> bool {
        let pushed = !matches!(self.body, super::Body::Player(ref p) if p.flying);
        let (depths, flows, any) = self.look_for_fluids(w, pushed);
        [self.water, self.lava] = depths;
        if self.in_water() {
            self.fall = 0.0;
            if !self.was_in_water && !self.first_tick && !matches!(self.body, super::Body::Xp(_)) {
                self.splash(w);
            }
        }
        self.was_in_water = self.in_water();
        if pushed && any {
            for (i, strength) in [(0, 0.014), (1, if w.env.is_hot() { 0.007 } else { 0.0023333333333333335 })] {
                if depths[i].height > 0.0 {
                    self.drift(flows[i], strength);
                }
            }
        }
        any
    }

    #[inline]
    fn look_for_fluids(&self, w: &World, pushed: bool) -> ([Depth; 2], [(V3, i32); 2], bool) {
        let mut depths = [Depth::default(); 2];
        let mut flows = [([0.0; 3], 0); 2];
        let b = grow(self.aabb(), -0.001);
        let lo = [0, 1, 2].map(|a| b[a].floor() as i32);
        let hi = [3, 4, 5].map(|a| b[a].ceil() as i32 - 1);
        let mut any = false;
        if !w.sections_hold_fluid(lo, hi) {
            return (depths, flows, any);
        }
        let eyes = self.eyes();
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    let p = BlockPos::new(x, y, z);
                    let s = w.get(p);
                    if !s.has_fluid() {
                        continue;
                    }
                    let top = y as f64 + w.fluid_height(s, p);
                    if top < b[1] {
                        continue;
                    }
                    any = true;
                    let i = s.is_lava() as usize;
                    let d = &mut depths[i];
                    if x == eyes[0].floor() as i32 && z == eyes[2].floor() as i32 && eyes[1] >= y as f64 && eyes[1] <= top {
                        d.eyes = true;
                    }
                    d.height = d.height.max(top - self.pos[1]);
                    if pushed {
                        let mut f = w.flow(s, p);
                        if d.height < 0.4 {
                            f = scale(f, d.height);
                        }
                        flows[i].0 = add(flows[i].0, f);
                        flows[i].1 += 1;
                    }
                }
            }
        }
        (depths, flows, any)
    }

    fn drift(&mut self, (flow, n): (V3, i32), strength: f64) {
        if n == 0 || len2(flow) < SMALL {
            return;
        }
        let mut by = if self.player().is_some() { scale(flow, 1.0 / n as f64) } else { unit(flow) };
        by = scale(by, strength);
        const MIN: f64 = 0.0045000000000000005;
        if self.vel[0].abs() < 0.003 && self.vel[2].abs() < 0.003 && len(by) < MIN {
            by = scale(unit(by), MIN);
        }
        self.vel = add(self.vel, by);
    }

    fn splash(&mut self, w: &mut World) {
        let v = self.vel;
        let part = 0.2f32 as f64;
        let speed = ((v[0] * v[0] * part + v[1] * v[1] + v[2] * v[2] * part).sqrt() as f32 * 0.2).min(1.0);
        let player = self.player().is_some();
        let quiet = if player { sound::ENTITY_PLAYER_SPLASH } else { sound::ENTITY_GENERIC_SPLASH };
        let loud = if player { sound::ENTITY_PLAYER_SPLASH_HIGH_SPEED } else { sound::ENTITY_GENERIC_SPLASH };
        let pitch = 1.0 + self.spread() * 0.4;
        self.sound(w, if speed < 0.25 { quiet } else { loud }, speed, pitch);
        w.notice_at(vs_data::ids::game_event::SPLASH, self.pos, self, None);
    }

    /// `Entity.playSound`. Players do not hear their own sounds from the server, because their game plays them by itself.
    pub fn sound(&mut self, w: &mut World, sound: u16, volume: f32, pitch: f32) {
        if self.flags.silent {
            return;
        }
        let but = self.player().map(|_| self.id);
        w.sound_at(but, self.pos, sound, self.sound_source(), volume, pitch);
    }

    /// A sound that also the player who makes it hears.
    pub fn sound_for_all(&mut self, w: &mut World, sound: u16, volume: f32, pitch: f32) {
        if self.flags.silent {
            return;
        }
        w.sound_at(None, self.pos, sound, self.sound_source(), volume, pitch);
    }

    pub fn sound_source(&self) -> crate::update::Source {
        use crate::update::Source;
        match self.body {
            super::Body::Player(_) => Source::Players,
            super::Body::Xp(_) => Source::Ambient,
            _ if self.info().category == "monster" => Source::Hostile,
            _ => Source::Neutral,
        }
    }

    /// `moveTowardsClosestSpace`: gets out of a block it is stuck in.
    pub fn squeeze_out(&mut self, w: &World, at: V3) {
        let p = block_at(at);
        let d = [at[0] - p.x as f64, at[1] - p.y as f64, at[2] - p.z as f64];
        let mut best = (f64::MAX, Dir::Up);
        for dir in [Dir::North, Dir::South, Dir::West, Dir::East, Dir::Up] {
            if blocks::full_collision(w.get(p.rel(dir))) {
                continue;
            }
            let c = d[dir.axis() as usize];
            let far = if dir.positive() { 1.0 - c } else { c };
            if far < best.0 {
                best = (far, dir);
            }
        }
        let speed = self.rng.next_float() * 0.2 + 0.1;
        let step = if best.1.positive() { speed } else { -speed };
        self.vel = scale(self.vel, 0.75);
        self.vel[best.1.axis() as usize] = step as f64;
    }

    /// `applyEffectsFromBlocks`: everything that blocks on the way do to the entity.
    pub fn touch_blocks(&mut self, w: &mut World) {
        let mut moves = std::mem::take(&mut self.moves);
        match moves.last() {
            None => moves.push((self.old, self.pos, None)),
            Some(l) if crate::geo::dist2(l.1, self.pos) > 9.999_999_4e-11f32 as f64 => {
                let from = l.1;
                moves.push((from, self.pos, None));
            }
            _ => {}
        }
        self.touch(w, &moves);
        // Reusing both lists keeps this free of allocations.
        std::mem::swap(&mut self.last_moves, &mut moves);
        moves.clear();
        self.moves = moves;
    }

    /// The same for one move of its own.
    pub fn touch_between(&mut self, w: &mut World, from: V3, to: V3) {
        self.touch(w, &[(from, to, None)]);
    }

    pub fn touch_blocks_again(&mut self, w: &mut World) {
        let moves = std::mem::take(&mut self.last_moves);
        self.touch(w, &moves);
        self.last_moves = moves;
    }

    fn touch(&mut self, w: &mut World, moves: &[(V3, V3, Option<V3>)]) {
        if self.removed || self.no_physics && self.kind != vs_data::ids::entity::VEX {
            return;
        }
        if self.on_ground {
            let p = self.ground_block(w, 0.2);
            let s = w.get(p);
            inside::step_on(self, w, s, p);
        }
        let (was_burning, was_freezing) = (self.fire > 0 && !self.fire_immune(), self.frozen > 0);
        let fire = self.fire;
        inside::pass(self, w, moves);
        if w.env.raining && self.in_rain(w) {
            self.clear_fire();
        }
        let burning = self.fire > 0 && !self.fire_immune();
        if was_burning && !burning || was_freezing && self.frozen <= 0 {
            let pitch = 1.6 + self.spread() * 0.4;
            self.sound_for_all(w, sound::ENTITY_GENERIC_EXTINGUISH_FIRE, 0.7, pitch);
        }
        if !burning && self.fire <= fire {
            // Being in fire for a moment is harmless: 1 tick, or 20 for players.
            self.fire = -(if self.player().is_some() { 20 } else { 0 });
        }
    }

    pub fn in_rain(&self, w: &World) -> bool {
        let p = self.block();
        w.rains_at(p) || w.rains_at(BlockPos::new(p.x, self.aabb()[4].floor() as i32, p.z))
    }

    /// `isInWall`: whether the eyes are inside a solid block.
    pub fn in_wall(&self, w: &World) -> bool {
        if self.no_physics {
            return false;
        }
        let r = (self.width * 0.8 / 2.0) as f64;
        let e = self.eyes();
        let b = [e[0] - r, e[1] - 5e-7, e[2] - r, e[0] + r, e[1] + 5e-7, e[2] + r];
        let mut parts = Vec::new();
        blocks_in(&b).any(|p| {
            let s = w.get(p);
            if s.is_air() || !s.suffocates() {
                return false;
            }
            parts.clear();
            w.solid_parts(s, p, Mover3::NOBODY, &mut parts);
            parts.iter().any(|w| overlap(w, &b))
        })
    }

    /// `Entity.push(Entity)`: two entities shove each other apart.
    pub fn shove(&mut self, w: &mut World, other: i32) {
        let Some(o) = w.entities.get_mut(other) else { return };
        if self.vehicle == Some(other) || o.vehicle == Some(self.id) || self.no_physics || o.no_physics {
            return;
        }
        let d = [o.pos[0] - self.pos[0], 0.0, o.pos[2] - self.pos[2]];
        let far = d[0].abs().max(d[2].abs());
        if far < 0.01f32 as f64 {
            return;
        }
        let far = far.sqrt();
        let f = (1.0 / far).min(1.0) / far * 0.05f32 as f64;
        if self.riders.is_empty() {
            self.push([-d[0] * f, 0.0, -d[2] * f]);
        }
        if o.riders.is_empty() {
            o.push([d[0] * f, 0.0, d[2] * f]);
        }
    }
}

/// `Entity.getInputVector`: turns a wish to move into world directions.
pub fn input_vector(input: V3, speed: f32, yaw: f32) -> V3 {
    let l = len2(input);
    if l < EPS {
        return [0.0; 3];
    }
    let m = scale(if l > 1.0 { unit(input) } else { input }, speed as f64);
    let a = (yaw * (std::f32::consts::PI / 180.0)) as f64;
    let (sin, cos) = (mth::sin(a) as f64, mth::cos(a) as f64);
    [m[0] * cos - m[2] * sin, m[1], m[2] * cos + m[0] * sin]
}

/// What a line of sight can hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    /// Collision shapes only.
    Solid,
    /// What players see and can click.
    Outline,
    /// What blocks the view: like `Solid`, without glass and bars.
    Visual,
    /// Collision shapes, and still fluids.
    SolidOrSource,
    /// Fluids of any kind, and collision shapes.
    SolidOrFluid,
    OutlineOrSource,
}

/// Where a line hits a block.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub at: V3,
    pub block: BlockPos,
    pub face: Dir,
    pub inside: bool,
}

impl World {
    /// Follows a line from block to block. `f` ends the search by returning something.
    pub fn walk_line<R>(&self, a: V3, b: V3, mut f: impl FnMut(BlockPos) -> Option<R>) -> Option<R> {
        if a == b {
            return None;
        }
        let mix = |t: f64, x: f64, y: f64| x + t * (y - x);
        let to = [0, 1, 2].map(|i| mix(-EPS, b[i], a[i]));
        let from = [0, 1, 2].map(|i| mix(-EPS, a[i], b[i]));
        let mut at = from.map(|c| c.floor() as i32);
        let pos = |at: [i32; 3]| BlockPos::new(at[0], at[1], at[2]);
        if let Some(r) = f(pos(at)) {
            return Some(r);
        }
        let d = sub(to, from);
        let sign = d.map(|c| if c > 0.0 { 1 } else if c < 0.0 { -1 } else { 0 });
        let step = [0, 1, 2].map(|i| if sign[i] == 0 { f64::MAX } else { sign[i] as f64 / d[i] });
        let mut t = [0, 1, 2].map(|i| {
            let part = from[i] - from[i].floor();
            step[i] * if sign[i] > 0 { 1.0 - part } else { part }
        });
        while t.iter().any(|t| *t <= 1.0) {
            let i = if t[0] < t[1] { if t[0] < t[2] { 0 } else { 2 } } else if t[1] < t[2] { 1 } else { 2 };
            at[i] += sign[i];
            t[i] += step[i];
            if let Some(r) = f(pos(at)) {
                return Some(r);
            }
        }
        None
    }

    /// `BlockGetter.clip`: the first block on the way from `a` to `b`.
    pub fn trace(&self, a: V3, b: V3, aim: Aim, m: Mover3) -> Option<Hit> {
        let mut parts = Vec::new();
        self.walk_line(a, b, |p| {
            let s = self.get(p);
            if s.is_air() {
                return None;
            }
            parts.clear();
            let i = s.block_info();
            if aim == Aim::Visual && ["TransparentBlock", "IronBarsBlock", "PowderSnowBlock"].iter().any(|c| i.extends(c)) {
                return None;
            }
            if aim == Aim::Visual && matches!(s.kind(), Kind::MudBlock | Kind::SoulSandBlock) {
                parts.push(shifted([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], p.corner()));
            } else if matches!(aim, Aim::Outline | Aim::OutlineOrSource) || aim == Aim::Visual && (i.extends("FenceBlock") || s.kind() == Kind::SnowLayerBlock) {
                self.outline_parts(s, p, &mut parts);
            } else {
                self.solid_parts(s, p, m, &mut parts);
            }
            let wet = match aim {
                Aim::SolidOrFluid => s.has_fluid(),
                Aim::SolidOrSource | Aim::OutlineOrSource => s.has_fluid() && s.is_source(),
                _ => false,
            };
            if wet {
                let at = [p.x as f64, p.y as f64, p.z as f64];
                parts.push([at[0], at[1], at[2], at[0] + 1.0, at[1] + self.fluid_height(s, p), at[2] + 1.0]);
            }
            hit_parts(&parts, a, b, p)
        })
    }

    pub fn outline_parts(&self, s: State, p: BlockPos, out: &mut Vec<Aabb>) {
        let by = blocks::shift(s, p).unwrap_or([0.0; 2]);
        let at = [p.x as f64 + by[0], p.y as f64, p.z as f64 + by[1]];
        out.extend(s.outline().iter().map(|b| shifted(*b, at)));
    }

    /// Whether something on the way takes away the fall, such as water or a cobweb.
    fn falls_softly(&self, a: V3, b: V3) -> bool {
        self.walk_line(a, b, |p| {
            let s = self.get(p);
            if s.is_air() {
                return None;
            }
            (s.tag(T::FallDamageResetting) || s.is_water()).then_some(())
        })
        .is_some()
    }

    /// Whether any of the chunk sections around these blocks holds water or lava.
    #[inline]
    fn sections_hold_fluid(&self, lo: [i32; 3], hi: [i32; 3]) -> bool {
        for x in (lo[0] - 1) >> 4..=(hi[0] + 1) >> 4 {
            for z in (lo[2] - 1) >> 4..=(hi[2] + 1) >> 4 {
                let Some(c) = self.chunks.get(&crate::pos::ChunkPos::new(x, z)) else { return false };
                let rows = (lo[1] - crate::pos::MIN_Y) >> 4..=(hi[1] - crate::pos::MIN_Y) >> 4;
                if rows.filter(|r| *r >= 0).any(|r| c.sections.get(r as usize).is_some_and(|s| s.has_fluid())) {
                    return true;
                }
            }
        }
        false
    }
}

/// `VoxelShape.clip`: also reports starting inside the shape.
fn hit_parts(parts: &[Aabb], a: V3, b: V3, p: BlockPos) -> Option<Hit> {
    if parts.is_empty() || len2(sub(b, a)) < EPS {
        return None;
    }
    let probe = add(a, scale(sub(b, a), 0.001));
    if parts.iter().any(|b| crate::geo::inside(b, probe)) {
        let d = sub(b, a);
        let face = super::super::blocks::place::nearest(d).opposite();
        return Some(Hit { at: probe, block: p, face, inside: true });
    }
    let (t, axis, positive) = crate::geo::clip(parts.iter().copied(), a, b)?;
    Some(Hit { at: add(a, scale(sub(b, a), t)), block: p, face: Dir::of_axis(axis as u8, positive), inside: false })
}

/// Makes sure the game data is there before the first entity moves.
#[inline]
pub fn friction(s: State) -> f32 {
    data().blocks[s.block() as usize].friction
}
