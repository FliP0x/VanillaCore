//! Mobs that come on special occasions: phantoms, patrols, stray cats, zombie sieges and wandering traders.

use crate::chunk::Height;
use crate::climate::SEA_LEVEL;
use crate::entity::mob::{self, Why, local_difficulty};
use crate::geo::{V3, inflate};
use crate::points::{BELL, HOME};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::spawn::{self, By};
use crate::world::World;
use vs_data::data;
use vs_data::ids::{BiomeTag, entity};
use vs_math::mth;
use vs_math::random::RandomSource;

#[derive(Debug, Default)]
pub struct Visitors {
    phantoms: i32,
    patrols: i32,
    cats: i32,
    siege: Siege,
    trader: i32,
    /// Ticks until the next trader may come, and how likely that is.
    delay: i32,
    chance: i32,
}

#[derive(Debug, Default)]
struct Siege {
    tonight: bool,
    ready: bool,
    left: i32,
    next: i32,
    at: BlockPos,
}

crate::saved!(Visitors { phantoms, patrols, cats, trader, delay, chance });

/// All islands. The first one has the clocks and the random numbers.
type All<'a> = [&'a mut World];

fn players(w: &World) -> Vec<(i32, BlockPos)> {
    w.entities.players.iter().filter_map(|p| w.entities.get(*p)).filter(|e| !e.is_spectator() && !e.has_left()).map(|e| (e.id, e.block())).collect()
}

/// `getRandomPlayer`: somebody alive, and their island.
fn anybody(all: &mut All) -> Option<(usize, BlockPos)> {
    let alive = |(i, w): (usize, &&mut World)| {
        let list = w.entities.players.iter().filter_map(|p| w.entities.get(*p)).filter(|e| !e.is_dead());
        list.map(|e| (i, e.block())).collect::<Vec<_>>()
    };
    let list: Vec<(usize, BlockPos)> = all.iter().enumerate().flat_map(alive).collect();
    if list.is_empty() { None } else { Some(list[all[0].random(list.len() as i32) as usize]) }
}

fn middle(p: BlockPos) -> V3 {
    [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5]
}

fn apart(w: &mut World, least: i32, more: i32) -> i32 {
    let n = least + w.random(more);
    if w.rng.next_bool() { -n } else { n }
}

impl Visitors {
    pub fn tick(&mut self, all: &mut All) {
        let monsters = all[0].env.difficulty > 0 && all[0].env.rules.spawn_monsters;
        if monsters {
            self.tick_phantoms(all);
            self.tick_patrols(all);
        }
        self.tick_cats(all);
        self.tick_siege(all, monsters);
        self.tick_trader(all);
    }

    fn tick_phantoms(&mut self, all: &mut All) {
        if !all[0].env.rules.spawn_phantoms {
            return;
        }
        self.phantoms -= 1;
        if self.phantoms > 0 {
            return;
        }
        self.phantoms += (60 + all[0].random(60)) * 20;
        if all[0].env.sky_darken() < 5 {
            return;
        }
        for w in all {
            for (id, p) in players(w) {
                if p.y < SEA_LEVEL || !w.sees_sky(p) || local_difficulty(w) <= w.rng.next_float() * 3.0 {
                    continue;
                }
                let awake = w.entities.get(id).and_then(|e| e.player()).map_or(0, |p| p.counts.general(vs_data::ids::custom_stat::TIME_SINCE_REST)).max(1);
                if w.random(awake) < 72000 {
                    continue;
                }
                let at = p.add(0, 20 + w.random(15), 0);
                let at = at.add(-10 + w.random(21), 0, 0);
                let at = at.add(0, 0, -10 + w.random(21));
                if spawn::is_empty(w.get(at), entity::PHANTOM) {
                    let n = 1 + w.random(w.env.difficulty + 1);
                    for _ in 0..n {
                        mob::spawn(w, entity::PHANTOM, middle(at), Why::Natural);
                    }
                }
            }
        }
    }

    fn tick_patrols(&mut self, all: &mut All) {
        if !all[0].env.rules.spawn_patrols {
            return;
        }
        self.patrols -= 1;
        if self.patrols > 0 {
            return;
        }
        self.patrols += 12000 + all[0].random(1200);
        let list: Vec<(usize, i32)> = all.iter().enumerate().flat_map(|(i, w)| w.entities.players.iter().map(move |p| (i, *p))).collect();
        if all[0].env.is_dark() || all[0].random(5) != 0 || list.is_empty() {
            return;
        }
        let (i, id) = list[all[0].random(list.len() as i32) as usize];
        let w = &mut *all[i];
        let Some(p) = w.entities.get(id).filter(|e| !e.is_spectator()).map(|e| e.block()) else { return };
        if w.near_village(p, 2) {
            return;
        }
        let x = apart(w, 24, 24);
        let z = apart(w, 24, 24);
        send_patrol(w, p.add(x, 0, z), false);
    }

    fn tick_cats(&mut self, all: &mut All) {
        self.cats -= 1;
        if self.cats > 0 {
            return;
        }
        self.cats = 1200;
        let Some((i, p)) = anybody(all) else { return };
        let w = &mut *all[i];
        let x = apart(w, 8, 24);
        let z = apart(w, 8, 24);
        let at = p.add(x, 0, z);
        if !w.loaded_around(at, 10) || !spawn::place_ok(w, entity::CAT, at) {
            return;
        }
        let cats = |w: &World, wide: f64| {
            let c = at.corner();
            let b = inflate([c[0], c[1], c[2], c[0] + 1.0, c[1] + 1.0, c[2] + 1.0], [wide, 8.0, wide]);
            w.entities.find(&b, |e| e.kind == entity::CAT).len()
        };
        let hut = if w.near_village(at, 2) {
            if w.points(at, 48, 1 << HOME).iter().filter(|p| p.1.taken > 0).count() <= 4 || cats(w, 48.0) >= 5 {
                return;
            }
            false
        } else if w.in_tagged_structure("cats_spawn_in", at) && cats(w, 16.0) == 0 {
            true
        } else {
            return;
        };
        let id = mob::spawn(w, entity::CAT, middle(at), Why::Natural);
        if let Some(m) = w.entities.get_mut(id).and_then(mob::of_mut) {
            m.mark(mob::bit::STAYS, hut);
        }
    }

    fn tick_siege(&mut self, all: &mut All, monsters: bool) {
        let w = &mut *all[0];
        let s = &mut self.siege;
        if !w.env.is_dark() || !monsters {
            (s.tonight, s.ready) = (false, false);
            return;
        }
        if w.env.day_time.rem_euclid(24000) == 18000 {
            s.tonight = w.random(10) == 0;
        }
        if !s.tonight {
            return;
        }
        if !s.ready {
            let target = |w: &World| players(w).into_iter().find(|(_, p)| w.is_village(*p) && !data().biome_tag(BiomeTag::WithoutZombieSieges, w.biome(*p)));
            let Some((i, p)) = all.iter().enumerate().find_map(|(i, w)| Some((i, target(w)?.1))) else { return };
            let w = &mut *all[i];
            for _ in 0..10 {
                let a = (w.rng.next_float() * std::f32::consts::TAU) as f64;
                s.at = p.add((mth::cos(a) * 32.0).floor() as i32, 0, (mth::sin(a) * 32.0).floor() as i32);
                if siege_place(w, s.at).is_some() {
                    (s.next, s.left) = (0, 20);
                    break;
                }
            }
            s.ready = true;
        }
        if s.next > 0 {
            s.next -= 1;
            return;
        }
        s.next = 2;
        if s.left > 0 {
            s.left -= 1;
            let Some(w) = all.iter_mut().find(|w| w.loaded(s.at)) else { return };
            if let Some(p) = siege_place(w, s.at) {
                mob::spawn(w, entity::ZOMBIE, middle(p), Why::Event);
            }
        } else {
            s.tonight = false;
        }
    }

    fn tick_trader(&mut self, all: &mut All) {
        if !all[0].env.rules.spawn_traders {
            return;
        }
        if self.chance == 0 {
            (self.trader, self.delay, self.chance) = (1200, 24000, 25);
        }
        self.trader -= 1;
        if self.trader > 0 {
            return;
        }
        self.trader = 1200;
        self.delay -= 1200;
        if self.delay > 0 {
            return;
        }
        self.delay = 24000;
        let chance = self.chance;
        self.chance = (chance + 25).clamp(25, 75);
        let empty = all.iter().all(|w| w.entities.players.is_empty());
        if all[0].random(100) <= chance && (empty || all[0].random(10) == 0 && send_trader(all)) {
            self.chance = 25;
        }
    }
}

/// A patrol close to a place. Used by the command as well, which does not care about the first days.
pub fn send_patrol(w: &mut World, mut at: BlockPos, anyway: bool) -> bool {
    let early = w.env.day_time < 120_000;
    if !w.loaded_around(at, 10) || !anyway && (early || data().biomes[w.biome(at) as usize].ends_with("mushroom_fields")) {
        return false;
    }
    let n = local_difficulty(w).ceil() as i32 + 1;
    for i in 0..n {
        at.y = w.ground_height(at);
        let ok = spawn::is_empty(w.get(at), entity::PILLAGER) && w.block_light(at) <= 8 && spawn::rules_ok(w, entity::PILLAGER, at, By::Nature);
        if ok {
            let mut e = mob::make(w, entity::PILLAGER, at.corner(), 0.0);
            if i == 0 {
                let (x, z) = (e.rng.next_int_bounded(1000), e.rng.next_int_bounded(1000));
                if let Some(b) = crate::raid::band_mut(&mut e) {
                    (b.leader, b.patrols, b.goal) = (true, true, Some(at.add(x - 500, 0, z - 500)));
                }
            }
            mob::settle(&mut e, w, Why::Patrol);
            w.add_entity(e);
        } else if i == 0 {
            return false;
        }
        at.x += w.random(5) - w.random(5);
        at.z += w.random(5) - w.random(5);
    }
    true
}

fn siege_place(w: &mut World, near: BlockPos) -> Option<BlockPos> {
    for _ in 0..10 {
        let (x, z) = (near.x + w.random(16) - 8, near.z + w.random(16) - 8);
        let p = BlockPos::new(x, w.height(Height::WorldSurface, BlockPos::new(x, 0, z)), z);
        if w.is_village(p) && spawn::dark_enough(w, p) && spawn::carries(w.get(p.rel(Dir::Down)), entity::ZOMBIE) {
            return Some(p);
        }
    }
    None
}

fn place_near(w: &mut World, near: BlockPos, far: i32) -> Option<BlockPos> {
    for _ in 0..10 {
        let (x, z) = (near.x + w.random(far * 2) - far, near.z + w.random(far * 2) - far);
        let p = BlockPos::new(x, w.ground_height(BlockPos::new(x, 0, z)), z);
        if w.loaded(p) && spawn::place_ok(w, entity::WANDERING_TRADER, p) {
            return Some(p);
        }
    }
    None
}

/// Brings a wandering trader with two llamas.
fn send_trader(all: &mut All) -> bool {
    let Some((i, p)) = anybody(all) else { return true };
    let w = &mut *all[i];
    let goal = w.points(p, 48, 1 << BELL).first().map_or(p, |b| b.1.at);
    let Some(at) = place_near(w, goal, 48) else { return false };
    let room = crate::feature::cube(at, 1, 2).filter(|q| q.x >= at.x && q.y >= at.y && q.z >= at.z).all(|q| w.get(q).collision().is_empty());
    if !room || data().biome_tag(BiomeTag::WithoutWanderingTraderSpawns, w.biome(at)) {
        return false;
    }
    let trader = mob::spawn(w, entity::WANDERING_TRADER, middle(at), Why::Event);
    for _ in 0..2 {
        if let Some(q) = place_near(w, at, 4) {
            let l = mob::spawn(w, entity::TRADER_LLAMA, middle(q), Why::Event);
            if let Some(m) = w.entities.get_mut(l).and_then(mob::of_mut) {
                m.clock = 47999;
            }
            crate::entity::lead::bind(w, l, trader);
        }
    }
    if let Some(m) = w.entities.get_mut(trader).and_then(mob::of_mut) {
        (m.clock, m.flower, m.home) = (48000, Some(goal), Some(goal));
    }
    true
}
