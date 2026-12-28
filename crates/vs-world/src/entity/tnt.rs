//! Lit TNT, and explosions of any kind.

use super::physics::{Aim, Mover, Mover3};
use super::ai::dragon;
use super::{Body, Entity, Harm};
use crate::geo::{Aabb, V3, dist2, mul, overlap, scale, sub, unit};
use crate::item::Stack;
use crate::loot::Case;
use crate::pos::{BlockPos, PosExt, block_at};
use crate::world::World;
use std::sync::LazyLock;
use vs_data::ids::{Kind, block, damage, entity, particle, play_out, sound};
use vs_data::{AIR, State, default_state};
use vs_math::hash::JavaHashSet;
use vs_math::random::RandomSource;
use vs_net::Writer;

#[derive(Default)]
pub struct Tnt {
    pub fuse: i32,
    pub state: State,
    pub power: f32,
    pub owner: Option<i32>,
}

impl World {
    /// Lights TNT at a block. Does not remove the block.
    pub fn light_tnt(&mut self, p: BlockPos, owner: Option<i32>) -> i32 {
        let at = [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5];
        let body = Body::Tnt(Tnt { fuse: 80, state: default_state(block::TNT), power: 4.0, owner });
        let turn = self.rng.next_double() * (std::f64::consts::TAU as f32 as f64);
        let mut e = Entity::new(self, entity::TNT, at, body);
        e.vel = [-vs_math::java::sin(turn) * 0.02, 0.2f32 as f64, -vs_math::java::cos(turn) * 0.02];
        self.add_entity(e)
    }

    /// `TntBlock.prime`. Returns false if TNT is turned off.
    pub fn prime(&mut self, p: BlockPos, by: Option<i32>) -> bool {
        if !self.env.rules.tnt_explodes {
            return false;
        }
        self.light_tnt(p, by);
        self.sound_at(None, [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5], sound::ENTITY_TNT_PRIMED, crate::update::Source::Blocks, 1.0, 1.0);
        self.notice(vs_data::ids::game_event::PRIME_FUSE, p);
        true
    }
}

pub fn tick(e: &mut Entity, w: &mut World) {
    if (e.passage.is_some() || e.portal_wait > 0) && e.handle_portal(w) {
        return;
    }
    e.fall_faster();
    e.travel(w, Mover::Own, e.vel);
    e.touch_blocks(w);
    e.vel = scale(e.vel, e.air_drag() as f64);
    if e.on_ground {
        e.vel = mul(e.vel, [0.7, -0.5, 0.7]);
    }
    let Body::Tnt(t) = &mut e.body else { return };
    t.fuse -= 1;
    if t.fuse <= 0 {
        let (power, owner) = (t.power, t.owner);
        e.removed = true;
        if w.env.rules.tnt_explodes {
            let at = [e.pos[0], e.pos[1] + e.height as f64 * 0.0625, e.pos[2]];
            w.explode(&Blast { at, power, source: Some(e.id), owner, decay: w.env.rules.tnt_decay, ..Blast::default() });
        }
    } else {
        e.update_fluids(w);
    }
    e.sent.precise = e.hit_wall || e.hit_y;
}

#[derive(Clone, Copy, Debug)]
pub struct Blast {
    pub at: V3,
    pub power: f32,
    /// The entity that explodes.
    pub source: Option<i32>,
    /// Who is to blame.
    pub owner: Option<i32>,
    /// The same, if they are acting.
    pub foe: Option<super::Foe>,
    pub fire: bool,
    pub breaks: bool,
    /// Whether drops are lost with distance, as with creepers.
    pub decay: bool,
    pub kind: Option<u8>,
    /// A strong wither skull: hardly any block resists it.
    pub fierce: bool,
    /// Wind only pushes, this strongly, and flips what hands could flip.
    pub wind: Option<f32>,
    /// What kind of entity explodes.
    pub cause: Option<u16>,
}

impl Default for Blast {
    fn default() -> Self {
        Self { at: [0.0; 3], power: 0.0, source: None, owner: None, foe: None, fire: false, breaks: true, decay: false, kind: None, fierce: false, wind: None, cause: None }
    }
}

/// Directions of the 1352 rays, one step long.
static RAYS: LazyLock<Vec<V3>> = LazyLock::new(|| {
    let mut out = Vec::with_capacity(1352);
    let edge = |i: i32| i == 0 || i == 15;
    let c = |i: i32| (i as f32 / 15.0 * 2.0 - 1.0) as f64;
    for x in 0..16 {
        for y in 0..16 {
            for z in 0..16 {
                if edge(x) || edge(y) || edge(z) {
                    let v = [c(x), c(y), c(z)];
                    let l = crate::geo::len(v);
                    out.push(v.map(|c| c / l * 0.3f32 as f64));
                }
            }
        }
    }
    out
});

/// Blast resistance of the blocks around an explosion, looked up at most once each.
struct Nearby {
    corner: [i32; 3],
    size: i32,
    cost: Vec<f32>,
    hit: Vec<bool>,
}

/// Not looked up yet.
const UNKNOWN: f32 = -1.0;
/// Rays end here.
const OUTSIDE: f32 = f32::INFINITY;

impl Blast {
    fn harm(&self) -> Harm {
        let kind = self.kind.unwrap_or(if self.owner.is_some() { damage::PLAYER_EXPLOSION } else { damage::EXPLOSION });
        Harm { kind, direct: self.source, by: self.owner.or(self.source), at: Some(self.at), dir: None, foe: self.foe }
    }
}

impl World {
    /// `ServerExplosion.explode`, with everything around it.
    pub fn explode(&mut self, b: &Blast) {
        self.explode_at(b, &mut []);
    }

    /// `near` are entities which are acting, and so are not among the others.
    pub fn explode_at(&mut self, b: &Blast, near: &mut [&mut Entity]) {
        let hit = self.blast_blocks(b);
        let mut pushed = self.blast_entities(b);
        for e in near.iter_mut() {
            if let Some(v) = self.blast_one(b, e, &mut Vec::new()) {
                pushed.push((e.id, v));
            }
        }
        if self.env.history && b.breaks {
            self.hand = Some(self.blaster(b));
        }
        match (b.breaks, b.wind) {
            (true, None) => self.break_blocks(b, &hit),
            (true, _) => {
                let mut order = hit.clone();
                self.shuffle(&mut order);
                for p in order {
                    crate::blocks::redstone::blown(self, self.get(p), p);
                }
            }
            _ => {}
        }
        if b.fire {
            for p in &hit {
                if self.random(3) == 0 && self.get(*p).is_air() && self.get(p.add(0, -1, 0)).solid_render() {
                    let s = crate::blocks::fire::fire_for(self, *p);
                    self.set_all(*p, s);
                }
            }
        }
        self.hand = None;
        let who = b.source.and_then(|i| self.entities.get(i)).map(|e| crate::sculk::Cause::of(e, self));
        self.tell(vs_data::ids::game_event::EXPLODE, b.at, who.unwrap_or_default());
        let count = hit.len() as i32;
        let small = b.power < 2.0 || !b.breaks;
        let looks = match (small, b.wind.is_some()) {
            (true, false) => particle::EXPLOSION,
            (false, false) => particle::EXPLOSION_EMITTER,
            (true, true) => particle::GUST_EMITTER_SMALL,
            (false, true) => particle::GUST_EMITTER_LARGE,
        };
        let noise = match b.wind {
            None => sound::ENTITY_GENERIC_EXPLODE,
            Some(_) if b.cause == Some(entity::BREEZE_WIND_CHARGE) => sound::ENTITY_BREEZE_WIND_BURST,
            Some(_) => sound::ENTITY_WIND_CHARGE_WIND_BURST,
        };
        let tell = |e: &mut Entity| {
            if e.player().is_none() || dist2(e.pos, b.at) >= 4096.0 {
                return;
            }
            let id = e.id;
            let mut w = Writer::packet(play_out::EXPLODE);
            b.at.iter().for_each(|c| _ = w.f64(*c));
            w.f32(b.power).i32(count);
            let push = pushed.iter().find(|p| p.0 == id);
            w.bool(push.is_some());
            if let Some((_, v)) = push {
                v.iter().for_each(|c| _ = w.f64(*c));
            }
            w.varint(looks as i32);
            w.varint(noise as i32 + 1);
            // Two kinds of particles at the blocks: kind, scale, speed and weight.
            if b.wind.is_some() {
                w.varint(0);
            } else {
                w.varint(2);
                w.varint(particle::POOF as i32).f32(0.5).f32(1.0).varint(1);
                w.varint(particle::SMOKE as i32).f32(1.0).f32(1.0).varint(1);
            }
            w.bool(true);
            if let Some(p) = e.player_mut() {
                p.send(&w);
            }
        };
        for id in self.entities.players.clone() {
            self.entities.get_mut(id).map(&tell);
        }
        near.iter_mut().for_each(|e| tell(e));
    }

    fn shuffle(&mut self, order: &mut [BlockPos]) {
        for i in (2..=order.len()).rev() {
            let j = self.random(i as i32) as usize;
            order.swap(i - 1, j);
        }
    }

    /// The blocks an explosion reaches, in the order in which Mojang's hash set lists them.
    fn blast_blocks(&mut self, b: &Blast) -> Vec<BlockPos> {
        // The strongest ray loses at least 0.225 per 0.3 blocks.
        let reach = (b.power * 1.3 / 0.225 * 0.3).ceil() as i32 + 2;
        let mid = block_at(b.at);
        let size = reach * 2 + 1;
        let total = (size * size * size) as usize;
        let mut near = Nearby {
            corner: [mid.x - reach, mid.y - reach, mid.z - reach],
            size,
            cost: vec![UNKNOWN; total],
            hit: vec![false; total],
        };
        let mut found = JavaHashSet::new();
        let claims = !self.land.is_empty();
        for d in RAYS.iter() {
            let mut power = b.power * (0.7 + self.rng.next_float() * 0.6);
            let mut at = b.at;
            while power > 0.0 {
                let c = at.map(|c| c.floor() as i32);
                let i = near.index(c);
                if near.cost[i] == UNKNOWN {
                    near.cost[i] = self.blast_cost(BlockPos::new(c[0], c[1], c[2]), b);
                }
                let cost = near.cost[i];
                if cost == OUTSIDE {
                    break;
                }
                power -= cost;
                if power > 0.0 && !near.hit[i] {
                    near.hit[i] = true;
                    found.insert(BlockPos::new(c[0], c[1], c[2]));
                }
                for a in 0..3 {
                    at[a] += d[a];
                }
                power -= 0.225_000_01;
            }
        }
        found.iter().copied().filter(|p| !claims || !self.blast_proof(*p)).collect()
    }

    fn blast_cost(&self, p: BlockPos, b: &Blast) -> f32 {
        if !self.inside(p.y) || p.x.abs() >= 30_000_000 || p.z.abs() >= 30_000_000 {
            return OUTSIDE;
        }
        let s = self.get(p);
        if s.is_air() {
            return 0.0;
        }
        if b.wind.is_some() {
            // Wind goes around everything but the hardest blocks.
            return if s.tag(vs_data::ids::BlockTag::BlocksWindChargeExplosions) { OUTSIDE } else { 0.0 };
        }
        let fluid = if s.has_fluid() { 100.0 } else { 0.0f32 };
        let hard = s.block_info().resistance.max(fluid);
        let hard = if b.fierce && !s.tag(vs_data::ids::BlockTag::WitherImmune) { hard.min(0.8) } else { hard };
        (hard + 0.3) * 0.3
    }

    /// Hurts and pushes entities. Returns the players who were pushed.
    fn blast_entities(&mut self, b: &Blast) -> Vec<(i32, V3)> {
        let mut pushed = Vec::new();
        if b.power < 1.0e-5 {
            return pushed;
        }
        let twice = b.power * 2.0;
        let far = twice as f64 + 1.0;
        let area: Aabb = std::array::from_fn(|i| (b.at[i % 3] + if i < 3 { -far } else { far }).floor());
        // Piles of TNT share a place, and so do their answers.
        let mut views: Vec<(Aabb, f32)> = Vec::new();
        for id in self.entities.find(&area, |e| Some(e.id) != b.source) {
            if let Some(Some(v)) = self.with_entity(id, |w, e| w.blast_one(b, e, &mut views)) {
                pushed.push((id, v));
            }
        }
        if b.wind.is_none() {
            self.blast_dragons(b, &area);
        }
        pushed
    }

    /// Returns how a player was pushed.
    fn blast_one(&mut self, b: &Blast, e: &mut Entity, views: &mut Vec<(Aabb, f32)>) -> Option<V3> {
        let twice = b.power * 2.0;
        let harm = b.harm();
            let dist = dist2(e.pos, b.at).sqrt() / twice as f64;
            if dist > 1.0 || e.ignores_blast(b, self.env.rules.mob_griefing) {
                return None;
            }
            let soars = e.player().is_some_and(|p| p.flying);
            let strong = b.wind.map_or(1.0, |v| if soars { 0.0 } else { v });
            let from = if matches!(e.body, Body::Tnt(_)) { e.pos } else { e.eyes() };
            let dir = unit(sub(from, b.at));
            let bb = e.aabb();
            let seen = match views.iter().find(|v| v.0 == bb) {
                Some(v) => v.1,
                None => {
                    let v = self.visible_part(b.at, &bb, Mover3::of(e));
                    views.push((bb, v));
                    v
                }
            };
            let part = (1.0 - dist) * seen as f64;
            let amount = ((part * part + part) / 2.0 * 7.0 * twice as f64 + 1.0) as f32;
                if b.wind.is_none() {
                    e.hurt(self, harm, amount);
                }
                let resist = e.attr(vs_data::ids::attribute::EXPLOSION_KNOCKBACK_RESISTANCE);
                let push = scale(dir, (1.0 - dist) * seen as f64 * strong as f64 * (1.0 - resist));
                e.push(push);
                let (at, still) = (e.pos, e.is_spectator());
                let p = e.player_mut()?;
                p.feats.blast = Some((at, b.cause.map(|k| crate::advance::Snap::thing(k, b.at))));
                if b.cause == Some(entity::WIND_CHARGE) {
                    p.shield_fall(at[1]);
                } else {
                    p.grace = 0;
                }
                (!still && !(p.mode == crate::player::Mode::Creative && p.flying)).then_some(push)
    }

    fn blast_dragons(&mut self, b: &Blast, area: &Aabb) {
        let twice = b.power * 2.0;
        let harm = b.harm();
        for id in self.entities.dragons.clone() {
            let Some(e) = self.entities.get(id) else { continue };
            let mover = Mover3::of(e);
            let boxes: Vec<(usize, Aabb)> = dragon::boxes(e).filter(|b| overlap(&b.1, area)).collect();
            for (i, bb) in boxes {
                let foot = [(bb[0] + bb[3]) / 2.0, bb[1], (bb[2] + bb[5]) / 2.0];
                let dist = dist2(foot, b.at).sqrt() / twice as f64;
                if dist > 1.0 {
                    continue;
                }
                let part = (1.0 - dist) * self.visible_part(b.at, &bb, mover) as f64;
                let amount = ((part * part + part) / 2.0 * 7.0 * twice as f64 + 1.0) as f32;
                self.with_entity(id, |w, e| {
                    dragon::aim_at(e, i);
                    e.hurt(w, harm, amount)
                });
            }
        }
    }

    /// `getSeenPercent`: how much of a box an explosion can see.
    fn visible_part(&self, at: V3, b: &Aabb, m: Mover3) -> f32 {
        let step = [0, 1, 2].map(|a| 1.0 / ((b[a + 3] - b[a]) * 2.0 + 1.0));
        if step.iter().any(|s| *s < 0.0) {
            return 0.0;
        }
        let edge = |a: usize| (1.0 - (1.0 / step[a]).floor() * step[a]) / 2.0;
        let (ox, oz) = (edge(0), edge(2));
        let mix = |t: f64, a: usize| b[a] + t * (b[a + 3] - b[a]);
        let (mut hits, mut count) = (0, 0);
        let mut x = 0.0;
        while x <= 1.0 {
            let mut y = 0.0;
            while y <= 1.0 {
                let mut z = 0.0;
                while z <= 1.0 {
                    let from = [mix(x, 0) + ox, mix(y, 1), mix(z, 2) + oz];
                    hits += self.trace(from, at, Aim::Solid, m).is_none() as i32;
                    count += 1;
                    z += step[2];
                }
                y += step[1];
            }
            x += step[0];
        }
        hits as f32 / count as f32
    }

    /// Who is to blame: the player if there is one, or else what blew up.
    fn blaster(&self, b: &Blast) -> crate::journal::Hand {
        let player = b.owner.and_then(|i| self.entities.get(i)?.player()).map(|p| p.handle.clone());
        let who = player.unwrap_or_else(|| {
            let known = |i: i32| self.entities.get(i).map(|e| e.kind);
            let kind = b.foe.map(|f| f.who.kind).or_else(|| b.owner.and_then(known)).or_else(|| b.source.and_then(known));
            kind.map_or(if b.source.is_some() { "tnt" } else { "explosion" }, |k| vs_data::data().entities[k as usize].name.as_str()).into()
        });
        crate::journal::Hand { who, how: crate::journal::How::Blast }
    }

    fn break_blocks(&mut self, b: &Blast, hit: &[BlockPos]) {
        let mut order = hit.to_vec();
        self.shuffle(&mut order);
        let mut piles: Vec<(BlockPos, Stack)> = Vec::new();
        for p in order {
            let s = self.get(p);
            if s.is_air() {
                continue;
            }
            let tnt = s.kind() == Kind::TntBlock;
            if !tnt {
                let case = Case { state: s, pos: p, explosion: b.decay.then_some(b.power), kept: crate::blocks::container::kept(self, p), ..Case::default() };
                let loot = self.block_loot(&case);
                self.block_experience(s, p, None);
                for mut stack in loot {
                    for (_, pile) in &mut piles {
                        if !stack.is_empty() && pile.same(&stack) && pile.count + stack.count <= stack.max_stack() {
                            pile.absorb(&mut stack, 16);
                        }
                    }
                    if !stack.is_empty() {
                        piles.push((p, stack));
                    }
                }
            }
            self.set_all(p, AIR);
            if tnt && self.env.rules.tnt_explodes {
                let id = self.light_tnt(p, b.owner);
                let fuse = self.random(20) + 10;
                if let Some(Body::Tnt(t)) = self.entities.get_mut(id).map(|e| &mut e.body) {
                    t.fuse = fuse;
                }
            }
        }
        for (p, stack) in piles {
            self.pop_item(p, stack);
        }
    }
}

impl Nearby {
    #[inline]
    fn index(&self, c: [i32; 3]) -> usize {
        let [x, y, z] = [0, 1, 2].map(|a| (c[a] - self.corner[a]) as usize);
        let n = self.size as usize;
        (y * n + z) * n + x
    }
}

impl Entity {
    /// Item frames and dropped items stay unharmed if mobs may not change the world.
    fn ignores_blast(&self, b: &Blast, griefing: bool) -> bool {
        self.is_spectator() || matches!(self.body, Body::Item(_)) && !(griefing || b.breaks)
    }
}

impl World {
    /// Beds and respawn anchors blow up where they do not belong. Water around keeps blocks safe.
    pub fn explode_respawn_point(&mut self, p: BlockPos, wet: bool) {
        let kind = Some(damage::BAD_RESPAWN_POINT);
        self.explode(&Blast { at: p.center(), power: 5.0, fire: !wet, breaks: !wet, decay: self.env.rules.block_decay, kind, ..Blast::default() });
    }
}

crate::saved!(Tnt { fuse, state, power });
