//! Breezes: they leap and slide around whom they fight, and shoot wind in between.

use super::{Turn, may_attack, somewhere};
use crate::entity::physics::{Aim, Mover3};
use crate::entity::{Entity, Pose, shot};
use crate::geo::{V3, add, dist2, len, scale, sub, unit};
use crate::pos::{BlockPos, Dir, PosExt, block_at};
use crate::world::World;
use vs_data::ids::{attribute as attr, block, effect, entity, sound};
use vs_math::random::RandomSource;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Doing {
    #[default]
    Nothing,
    Slide,
    Inhale,
    Fly,
    Shoot,
}

/// Times are ticks of the world at which something ends.
#[derive(Debug, Default)]
pub struct Breeze {
    doing: Doing,
    at: i32,
    goal: Option<BlockPos>,
    /// Until when it wants to shoot.
    shoot: i64,
    shot: i64,
    jump: i64,
    rest: i64,
    seen: i64,
    wet: bool,
}

fn state(e: &mut Entity) -> &mut Breeze {
    e.m().breeze.get_or_insert_default()
}

fn begin(e: &mut Entity, d: Doing) {
    let b = state(e);
    (b.doing, b.at) = (d, 0);
    e.set_pose(match d {
        Doing::Nothing => Pose::Standing,
        Doing::Slide => Pose::Sliding,
        Doing::Inhale => Pose::Inhaling,
        Doing::Fly => Pose::LongJumping,
        Doing::Shoot => Pose::Shooting,
    });
}

fn prey(w: &World, e: &Entity, t: &Entity) -> bool {
    matches!(t.kind, entity::PLAYER | entity::IRON_GOLEM) && may_attack(w, e, t)
}

fn clear(w: &World, e: &Entity, to: V3) -> bool {
    dist2(to, e.pos) <= 2500.0 && w.trace(e.pos, to, Aim::Solid, Mover3::of(e)).is_none()
}

impl Turn<'_> {
    pub(super) fn breeze(&mut self) {
        let now = self.w.env.game_time;
        let target = self.target().filter(|t| self.w.entities.get(*t).is_some_and(|t| prey(self.w, self.e, t)));
        if let Some(t) = target
            && self.c.sees(self.w, self.e, t)
        {
            state(self.e).seen = now;
        }
        let lost = now - state(self.e).seen > 100;
        self.e.m().target = target.filter(|_| !lost).or_else(|| self.find_prey(now));
        let Some(t) = self.e.m().target else { return self.breeze_idle(now) };
        let Some((at, eyes)) = self.w.entities.get(t).map(|t| (t.pos, t.eyes())) else { return };
        self.c.look_at(self.e, eyes);
        state(self.e).at += 1;
        let step = state(self.e).at;
        match state(self.e).doing {
            Doing::Shoot => {
                self.c.halt();
                self.c.look_with(at, 90.0, 90.0);
                if step == 15 {
                    self.shoot_wind(t);
                }
                if step >= 19 {
                    begin(self.e, Doing::Nothing);
                    let b = state(self.e);
                    (b.shoot, b.shot) = (0, now + 10);
                }
            }
            Doing::Inhale => {
                self.c.halt();
                if let Some(g) = state(self.e).goal {
                    self.c.look_with(g.center(), 90.0, 90.0);
                }
                if step < 10 {
                    return;
                }
                let goal = state(self.e).goal.take();
                let Some(v) = goal.and_then(|g| self.breeze_way(g)) else {
                    return begin(self.e, Doing::Nothing);
                };
                self.noise(sound::ENTITY_BREEZE_JUMP);
                begin(self.e, Doing::Fly);
                if let Some(l) = &self.e.living {
                    self.e.yaw = l.body_yaw;
                }
                state(self.e).wet = self.e.in_water();
                self.glide(true);
                self.e.vel = v;
                self.e.on_ground = false;
                self.e.needs_sync = true;
            }
            Doing::Fly => {
                let water = self.e.in_water();
                if !water {
                    state(self.e).wet = false;
                }
                if self.e.on_ground || water && !state(self.e).wet || step > 200 {
                    self.noise(sound::ENTITY_BREEZE_LAND);
                    begin(self.e, Doing::Nothing);
                    self.glide(false);
                    let hurt = self.e.living.as_ref().is_some_and(|l| l.cooldown > 0);
                    let b = state(self.e);
                    (b.jump, b.shoot) = (now + if hurt { 2 } else { 10 }, now + 100);
                }
            }
            Doing::Slide => {
                if self.c.idle() || step > 40 {
                    self.c.halt();
                    begin(self.e, Doing::Nothing);
                    state(self.e).shoot = now + 60;
                }
            }
            Doing::Nothing => self.breeze_choose(t, at, now),
        }
    }

    fn find_prey(&mut self, now: i64) -> Option<i32> {
        if (self.e.ticks + self.e.id) % 20 != 0 {
            return None;
        }
        let e = &*self.e;
        let area = crate::geo::grow(e.aabb(), e.attr(attr::FOLLOW_RANGE));
        let mut all = self.w.entities.find(&area, |t| t.id != e.id && prey(self.w, e, t));
        all.sort_by(|a, b| self.far(*a).total_cmp(&self.far(*b)));
        let t = all.into_iter().find(|t| self.c.sees(self.w, self.e, *t))?;
        state(self.e).seen = now;
        Some(t)
    }

    fn breeze_idle(&mut self, now: i64) {
        let doing = state(self.e).doing;
        match doing {
            Doing::Slide if !self.c.idle() => return,
            Doing::Fly if !self.e.on_ground => return,
            Doing::Nothing => {}
            _ => {
                self.glide(false);
                begin(self.e, Doing::Nothing);
            }
        }
        if state(self.e).rest > now {
            return;
        }
        if self.w.random(3) < 2 {
            if let Some(to) = somewhere(self.e, self.w, 10, 7, true, None)
                && self.c.to(self.e, self.w, to, 0.6)
            {
                self.noise(sound::ENTITY_BREEZE_SLIDE);
                begin(self.e, Doing::Slide);
            }
        } else {
            let wait = 20 + self.w.random(81) as i64;
            state(self.e).rest = now + wait;
        }
    }

    fn breeze_choose(&mut self, t: i32, at: V3, now: i64) {
        let me = self.e.pos;
        let far = dist2(me, at);
        let (shoot, shot, jump) = (state(self.e).shoot, state(self.e).shot, state(self.e).jump);
        if shoot > now {
            if far >= 256.0 {
                state(self.e).shoot = 0;
            } else if shot <= now {
                begin(self.e, Doing::Shoot);
                self.noise(sound::ENTITY_BREEZE_INHALE);
            }
            return;
        }
        if jump <= now
            && let Some(g) = self.breeze_jump(t, at)
        {
            state(self.e).goal = Some(g);
            begin(self.e, Doing::Inhale);
            self.noise(sound::ENTITY_BREEZE_CHARGE);
            return;
        }
        if self.e.m().target.is_none() {
            return;
        }
        if self.e.vehicle.is_some() || self.e.in_water() || self.e.effect(effect::LEVITATION).is_some() {
            state(self.e).shoot = now + 60;
            return;
        }
        if jump > now || !self.e.on_ground {
            return;
        }
        let here = self.e.block().center();
        let flat = (here[0] - at[0]).powi(2) + (here[2] - at[2]).powi(2);
        let mut to = None;
        if flat < 16.0 && (here[1] - at[1]).abs() < 10.0 {
            let away = sub(me, at);
            to = somewhere(self.e, self.w, 5, 5, true, Some(away)).filter(|p| clear(self.w, self.e, *p) && dist2(*p, at) > far);
        }
        let to = to.unwrap_or_else(|| {
            if self.e.rng.next_bool() {
                self.behind(t, at)
            } else {
                let d = sub(at, me);
                let n = len(d) - (8.0 - 4.0 * self.e.rng.next_double());
                add(me, scale(unit(d), n))
            }
        });
        if self.set_out(block_at(to), 1, 0.6) {
            self.noise(sound::ENTITY_BREEZE_SLIDE);
            begin(self.e, Doing::Slide);
        }
    }

    /// A random point behind somebody's back.
    fn behind(&mut self, t: i32, at: V3) -> V3 {
        let head = self.w.entities.get(t).map_or(0.0, |t| t.head);
        let yaw = head + 180.0 + self.e.rng.next_gaussian() as f32 * 90.0 / 2.0;
        let r = 4.0 + self.e.rng.next_float() * 4.0;
        add(at, scale(crate::entity::look_vector(yaw, 0.0), r as f64))
    }

    fn breeze_jump(&mut self, t: i32, at: V3) -> Option<BlockPos> {
        let e = &*self.e;
        if !e.on_ground && !e.in_water() || e.water.height > e.eye as f64 || e.lava.height > 0.0 {
            return None;
        }
        let far = dist2(e.pos, at);
        if far >= e.attr(attr::FOLLOW_RANGE).powi(2) {
            self.e.m().target = None;
            return None;
        }
        let p = e.block();
        let open = |q: BlockPos| {
            let s = self.w.get(q);
            s.is_air() || s.is_water()
        };
        if far <= 16.0 || self.w.get(p).is(block::HONEY_BLOCK) || !(1..=4).all(|i| open(p.add(0, i, 0))) {
            return None;
        }
        let to = self.behind(t, at);
        let down = self.w.trace(to, add(to, [0.0, -10.0, 0.0]), Aim::Solid, Mover3::NOBODY);
        let hit = down.or_else(|| self.w.trace(to, add(to, [0.0, 10.0, 0.0]), Aim::Solid, Mover3::NOBODY))?;
        let g = block_at(hit.at).rel(Dir::Up);
        let ground = self.w.get(g.rel(Dir::Down));
        let burns = matches!(ground.block(), block::MAGMA_BLOCK | block::CAMPFIRE | block::SOUL_CAMPFIRE | block::LAVA);
        let seen = clear(self.w, self.e, g.center()) || clear(self.w, self.e, g.add(0, 4, 0).center());
        (!burns && seen).then_some(g)
    }

    fn breeze_way(&mut self, g: BlockPos) -> Option<V3> {
        let mut angles = [40.0f32, 55.0, 60.0, 75.0, 80.0];
        crate::feature::shuffle(&mut angles, &mut self.e.rng);
        let most = 0.058_333_334f32 * self.e.attr(attr::FOLLOW_RANGE) as f32;
        let c = g.corner();
        let to = [c[0] + 0.5, c[1], c[2] + 0.5];
        let v = angles.into_iter().find_map(|a| self.throw_at(to, most as f64, a))?;
        let boost = self.e.effect(effect::JUMP_BOOST).map_or(0.0, |x| 0.1 * (x.level + 1) as f64);
        Some(add(v, [0.0, unit(v)[1] * boost, 0.0]))
    }

    fn shoot_wind(&mut self, t: i32) {
        let Some(o) = self.w.entities.get(t) else { return };
        let part = if o.vehicle.is_some() { 0.8 } else { 0.3 };
        let to = add(o.pos, [0.0, o.height as f64 * part, 0.0]);
        let from = add(self.e.pos, [0.0, (self.e.height / 2.0 + 0.3) as f64, 0.0]);
        let spread = 5 - self.w.env.difficulty * 4;
        let d = [to[0] - self.e.pos[0], to[1] - from[1], to[2] - self.e.pos[2]];
        shot::breeze_charge(self.w, from, d, self.e.id, 0.7, spread as f32);
        self.e.sound(self.w, sound::ENTITY_BREEZE_SHOOT, 1.5, 1.0);
    }
}
