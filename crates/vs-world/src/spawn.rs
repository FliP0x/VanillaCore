//! Mobs that appear on their own.

use crate::blocks::full_collision;
use crate::chunk::Height;
use crate::climate::SEA_LEVEL;
use crate::entity::Entity;
use crate::entity::mob::{self, Why};
use crate::entity::physics::Mover3;
use crate::geo::{V3, dist2};
use crate::islands::Crowd;
use crate::light::Layer;
use crate::pos::{BlockPos, ChunkPos, Dir, PosExt};
use crate::world::World;
use crate::structure::Spawns;
use std::sync::Arc;
use vs_data::ids::{BiomeTag, BlockTag as T, Kind, block, entity};
use vs_data::{Dimension, State, data};
use vs_math::random::{LegacyRandom, RandomSource};

pub struct Category {
    pub name: &'static str,
    most: i32,
    friendly: bool,
    /// Rarely spawned, since these mobs stay.
    lasting: bool,
    pub despawn: f64,
}

const fn category(name: &'static str, most: i32, friendly: bool, lasting: bool, despawn: f64) -> Category {
    Category { name, most, friendly, lasting, despawn }
}

/// In the order of Mojang's `MobCategory`, without `misc`.
pub const CATEGORIES: [Category; 7] = [
    category("monster", 70, false, false, 128.0),
    category("creature", 10, true, true, 128.0),
    category("ambient", 15, true, false, 128.0),
    category("axolotls", 5, true, false, 128.0),
    category("underground_water_creature", 5, true, false, 128.0),
    category("water_creature", 5, true, false, 128.0),
    category("water_ambient", 20, true, false, 64.0),
];

/// How many mobs of each category there are, in total and around each player.
struct Census {
    total: [i32; 7],
    /// In the order of the list of players.
    near: Vec<[i32; 7]>,
}

fn category_of(kind: u16) -> Option<usize> {
    CATEGORIES.iter().position(|c| c.name == data().entities[kind as usize].category)
}

/// `ChunkMap.playerIsCloseEnoughForSpawning`.
fn close(p: V3, c: ChunkPos) -> bool {
    let (x, z) = ((c.x * 16 + 8) as f64 - p[0], (c.z * 16 + 8) as f64 - p[2]);
    x * x + z * z < 16384.0
}

pub fn player_near(w: &World, p: BlockPos) -> bool {
    w.entities.players.iter().filter_map(|i| w.entities.get(*i)).any(|e| !e.is_spectator() && !e.has_left() && close(e.pos, p.chunk()))
}

pub fn tick(w: &mut World) {
    let mut players: Vec<(i32, V3)> = w.entities.players.iter().filter_map(|id| w.entities.get(*id)).filter(|e| !e.is_spectator() && !e.has_left()).map(|e| (e.id, e.pos)).collect();
    if crate::rare::on(crate::rare::Rare::Around) {
        players.retain(|(id, _)| w.with_entity(*id, |w, e| w.rare_ok(Some(e), crate::rare::Rare::Around, |_, _| crate::rare::some())) != Some(false));
    }
    w.crowd = Default::default();
    w.charges.clear();
    if players.is_empty() {
        return;
    }
    let (mut around, near, spawnable) = surroundings(&players);
    let categories = if w.env.rules.spawn_mobs { due(w, &players, spawnable) } else { (Vec::new(), None) };
    let (due, census) = categories;
    // How long players have been somewhere only matters to mobs that appear, so without any it can be counted at once.
    let quiet = due.is_empty();
    around.retain(|(c, ..)| {
        let Some(x) = w.chunks.get_mut(c).filter(|x| x.active) else { return false };
        x.inhabited += quiet as i64;
        true
    });
    // `Util.shuffle`.
    for i in (2..=around.len()).rev() {
        let j = w.random(i as i32) as usize;
        around.swap(i - 1, j);
    }
    let storm = w.env.raining && w.env.thundering;
    if quiet && !storm {
        return;
    }
    let mut census = census.unwrap_or(Census { total: [0; 7], near: vec![[0; 7]; players.len()] });
    let base = w.rng.next_long();
    let room = |census: &Census, from: u32, to: u32, k: usize| near[from as usize..to as usize].iter().any(|i| census.near[*i as usize][k] < CATEGORIES[k].most);
    // Nearly all attempts fail, without a trace, and mobs that appear meanwhile only make others less likely. So these
    // are found by many threads at once, and only the others get their turn one after the other, with the same dice.
    let hopeful: Vec<u8> = w.ask_all(&around, 32, |w, (c, from, to)| {
        let mut close_by = Vec::new();
        due.iter().filter(|k| room(&census, *from, *to, **k)).fold(0, |all, k| {
            if close_by.is_empty() {
                close_by = around_here(&players, *c);
            }
            let mut r = dice(base, *c, *k);
            all | (Search::new(w, *c, *k, &mut r).is_some_and(|mut s| s.next(w, &close_by, &mut r).is_some()) as u8) << k
        })
    });
    // Lightning can change what the answers were based on.
    let mut struck = false;
    for ((c, from, to), hopeful) in around.into_iter().zip(hopeful) {
        if !quiet && let Some(x) = w.chunks.get_mut(&c) {
            x.inhabited += 1;
        }
        struck |= storm && w.thunder(c);
        for k in &due {
            if (struck || w.thorough() || hopeful >> k & 1 != 0) && room(&census, from, to, *k) {
                spawn_in(w, c, *k, dice(base, c, *k), &players, &around_here(&players, c), &mut census);
            }
        }
    }
}

fn dice(base: i64, c: ChunkPos, k: usize) -> LegacyRandom {
    crate::climate::dice(base.wrapping_add(k as i64 + 1), c)
}

/// The players who matter to mobs that appear in a chunk.
///
/// Somebody is within 128 blocks of the middle of the chunk. Groups of up to ten drift by five blocks for each mob, so they
/// stay within 83 blocks of it. Whoever is closest is thus among these.
fn around_here(players: &[(i32, V3)], c: ChunkPos) -> Vec<V3> {
    let (x, z) = ((c.x * 16 + 8) as f64, (c.z * 16 + 8) as f64);
    players.iter().map(|p| p.1).filter(|p| (p[0] - x).powi(2) + (p[2] - z).powi(2) < 300.0 * 300.0).collect()
}

/// The chunks close enough to a player for mobs to appear, in order, with a range of the second list: the numbers of
/// those players. The last value counts all chunks in the squares around players, close or not.
fn surroundings(players: &[(i32, V3)]) -> (Vec<(ChunkPos, u32, u32)>, Vec<u32>, i32) {
    // Row by row, so that each chunk only meets the players beside it.
    let mut rows: Vec<(i32, i32, u32)> = Vec::with_capacity(players.len() * 17);
    for (i, (_, p)) in players.iter().enumerate() {
        let (x, z) = ((p[0].floor() as i32) >> 4, (p[2].floor() as i32) >> 4);
        rows.extend((x - 8..=x + 8).map(|x| (x, z, i as u32)));
    }
    rows.sort_unstable();
    let (mut found, mut near, mut all) = (Vec::with_capacity(rows.len() * 4), Vec::with_capacity(rows.len() * 14), 0);
    for row in rows.chunk_by(|a, b| a.0 == b.0) {
        // Players from `first` up to `next` have the chunk in their square.
        let (mut first, mut next) = (0, 0);
        let mut z = row[0].1 - 8;
        loop {
            while next < row.len() && row[next].1 - 8 <= z {
                next += 1;
            }
            while first < next && row[first].1 + 8 < z {
                first += 1;
            }
            if first == next {
                match row.get(next) {
                    Some(r) => z = r.1 - 8,
                    None => break,
                }
                continue;
            }
            all += 1;
            let c = ChunkPos::new(row[0].0, z);
            let from = near.len() as u32;
            near.extend(row[first..next].iter().map(|r| r.2).filter(|i| close(players[*i as usize].1, c)));
            if near.len() as u32 > from {
                found.push((c, from, near.len() as u32));
            }
            z += 1;
        }
    }
    (found, near, all)
}

/// Counts mobs and picks the categories that have room for more.
fn due(w: &mut World, players: &[(i32, V3)], spawnable: i32) -> (Vec<usize>, Option<Census>) {
    let mut n = Census { total: [0; 7], near: vec![[0; 7]; players.len()] };
    let mut charges = std::mem::take(&mut w.charges);
    for id in w.entities.ids() {
        let Some(e) = w.entities.get(id) else { continue };
        let Some(m) = mob::of(e) else { continue };
        if m.is(mob::bit::STAYS) || e.vehicle.is_some() || e.name.is_some() {
            continue;
        }
        if let Some(k) = category_of(e.kind) {
            if let Some((charge, _)) = w.climate(e.block()).cost(e.kind) {
                charges.push((e.block(), charge));
            }
            count(&mut n, k, e.chunk(), players);
        }
    }
    w.charges = charges;
    w.crowd = Crowd { mobs: n.total, area: spawnable };
    // Other islands are as they were a tick ago.
    let spawnable = spawnable + w.others.area;
    let elsewhere = w.others.mobs;
    let bend = w.env.bend(w.env.dimension);
    let now = w.env.game_time;
    let monsters = w.env.difficulty > 0 && w.env.rules.spawn_monsters && !bend.no_monsters;
    let list = CATEGORIES.iter().enumerate().filter(|(i, c)| {
        let pace = bend.pace[*i].unwrap_or(if c.lasting { 400 } else { 1 }) as i64;
        (monsters || c.friendly) && !(bend.no_animals && c.friendly) && pace > 0 && now % pace == 0 && n.total[*i] + elsewhere[*i] < bend.most[*i].unwrap_or(c.most) * spawnable / 289
    });
    (list.map(|(i, _)| i).collect(), Some(n))
}

fn count(n: &mut Census, k: usize, c: ChunkPos, players: &[(i32, V3)]) {
    n.total[k] += 1;
    for ((_, p), near) in players.iter().zip(&mut n.near) {
        if close(*p, c) {
            near[k] += 1;
        }
    }
}

/// `NaturalSpawner.spawnCategoryForChunk`, as far as it only looks for places.
struct Search {
    chunk: ChunkPos,
    category: usize,
    start: BlockPos,
    round: i32,
    x: i32,
    z: i32,
    picked: Option<u16>,
    group: mob::Group,
    in_group: i32,
    tries: i32,
    i: i32,
}

/// Where a mob may appear: its kind, the place and the square of the distance to the closest player.
type Place = (u16, BlockPos, f64);

fn middle(p: BlockPos) -> V3 {
    [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5]
}

impl Search {
    fn new(w: &World, c: ChunkPos, category: usize, r: &mut LegacyRandom) -> Option<Self> {
        let (x, z) = (c.x * 16 + r.next_int_bounded(16), c.z * 16 + r.next_int_bounded(16));
        let top = w.height(Height::WorldSurface, BlockPos::new(x, 0, z)) + 1;
        let start = BlockPos::new(x, r.next_int_between_inclusive(w.low(), top), z);
        let ok = start.y > w.low() && !w.get(start).conductor();
        ok.then(|| Self { chunk: c, category, start, round: 0, x, z, picked: None, group: Default::default(), in_group: 0, tries: 0, i: 0 })
    }

    /// The next place where everything fits.
    fn next(&mut self, w: &World, players: &[V3], r: &mut LegacyRandom) -> Option<Place> {
        loop {
            if self.i >= self.tries {
                if self.round == 3 {
                    return None;
                }
                self.round += 1;
                (self.x, self.z, self.i, self.in_group) = (self.start.x, self.start.z, 0, 0);
                (self.picked, self.group) = (None, Default::default());
                self.tries = (r.next_float() * 4.0).ceil() as i32;
                continue;
            }
            self.i += 1;
            self.x += r.next_int_bounded(6) - r.next_int_bounded(6);
            self.z += r.next_int_bounded(6) - r.next_int_bounded(6);
            let p = BlockPos::new(self.x, self.start.y, self.z);
            let at = middle(p);
            let near = players.iter().map(|q| dist2(*q, at)).min_by(f64::total_cmp)?;
            if near <= 576.0 || near_spawn(w, at) || !(p.chunk() == self.chunk || w.chunks.get(&p.chunk()).is_some_and(|c| c.active)) {
                continue;
            }
            let kind = match self.picked {
                Some(k) => k,
                None => {
                    let Some((kind, n)) = choose(w, r, self.category, p) else {
                        self.tries = 0;
                        continue;
                    };
                    self.picked = Some(kind);
                    self.tries = n;
                    kind
                }
            };
            if fits(w, r, kind, self.category, p, near) && has_budget(w, kind, p) {
                return Some((kind, p, near));
            }
        }
    }
}

fn spawn_in(w: &mut World, c: ChunkPos, k: usize, mut r: LegacyRandom, players: &[(i32, V3)], around_here: &[V3], census: &mut Census) {
    if !w.env.border().has_chunk(c) {
        return;
    }
    let Some(mut s) = Search::new(w, c, k, &mut r) else { return };
    let mut made = 0;
    while let Some((kind, p, near)) = s.next(w, around_here, &mut r) {
        let mut e = mob::make(w, kind, middle(p), r.next_float() * 360.0);
        if near > CATEGORIES[k].despawn.powi(2) && e.info().mob.as_ref().is_some_and(|m| m.despawns) || !clear(w, &e) {
            continue;
        }
        mob::settle_in_group(&mut e, w, Why::Natural, &mut s.group);
        let most = e.info().mob.as_ref().map_or(4, |m| m.cluster);
        if let Some((charge, _)) = w.climate(p).cost(kind) {
            w.charges.push((p, charge));
        }
        if mob::enter(e, w) < 0 {
            continue;
        }
        made += 1;
        s.in_group += 1;
        count(census, k, p.chunk(), players);
        if made >= most {
            return;
        }
        if s.in_group >= most {
            s.tries = 0;
        }
    }
}

/// `SpawnState.canSpawn`: whether mobs with a charge are far enough apart.
fn has_budget(w: &World, kind: u16, p: BlockPos) -> bool {
    let Some((charge, budget)) = w.climate(p).cost(kind) else { return true };
    let of = |(q, c): &(BlockPos, f64)| {
        let d = [q.x - p.x, q.y - p.y, q.z - p.z].map(|v| v as f64);
        // On the same spot this is endless, which never fits.
        c / (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    };
    w.charges.iter().chain(&w.far_charges).map(of).sum::<f64>() * charge <= budget
}

fn near_spawn(w: &World, at: V3) -> bool {
    w.env.dimension.kind() == Dimension::Overworld && dist2(w.env.spawn.center(), at) < 576.0
}

/// Picks what comes, and how many.
fn choose(w: &World, r: &mut LegacyRandom, k: usize, p: BlockPos) -> Option<(u16, i32)> {
    if CATEGORIES[k].name == "water_ambient" && data().biome_tag(BiomeTag::ReduceWaterAmbientSpawns, w.biome(p)) && r.next_float() < 0.98 {
        return None;
    }
    let own = in_structure(w, p, k);
    let list = own.as_ref().map_or(&w.climate(p).spawns[k][..], |(all, i)| &all[*i].list);
    let total: i32 = list.iter().map(|s| s.weight).sum();
    if total == 0 {
        return None;
    }
    let mut n = r.next_int_bounded(total);
    let s = list.iter().find(|s| {
        n -= s.weight;
        n < 0
    })?;
    Some((s.kind, s.count.pick(r)))
}

impl World {
    /// Whether a place is inside a piece of a structure with this tag.
    pub fn in_tagged_structure(&self, tag: &str, p: BlockPos) -> bool {
        let Some(all) = &self.structures else { return false };
        let kinds = all.named(&format!("#{tag}"));
        self.chunks.get(&p.chunk()).is_some_and(|c| c.near.iter().any(|s| kinds.contains(&s.kind) && s.has_piece_at(p)))
    }
}

/// The list of a structure that has its own mobs, if this place is in one.
fn in_structure(w: &World, p: BlockPos, k: usize) -> Option<(Arc<[Spawns]>, usize)> {
    let near = &w.chunks.get(&p.chunk())?.near;
    // `isInNetherFortressBounds`: on nether bricks also between the pieces.
    let bricks = k == 0 && w.env.dimension.kind() == Dimension::Nether && w.get(p.rel(Dir::Down)).is(block::NETHER_BRICKS);
    near.iter().find_map(|s| {
        let i = s.spawns.iter().position(|o| o.category == k)?;
        s.has(p, s.spawns[i].whole || bricks && !s.spawns[i].list.is_empty()).then(|| (s.spawns.clone(), i))
    })
}

fn fits(w: &World, dice: &mut LegacyRandom, kind: u16, k: usize, p: BlockPos, near: f64) -> bool {
    let info = &data().entities[kind as usize];
    let far = matches!(kind, entity::PILLAGER | entity::SHULKER);
    if !far && near > CATEGORIES[k].despawn.powi(2) {
        return false;
    }
    // Looks at three blocks, so it goes before the search for the biome.
    if !place_ok(w, kind, p) {
        return false;
    }
    let listed = match in_structure(w, p, k) {
        Some((all, i)) => all[i].list.iter().any(|s| s.kind == kind),
        None => w.climate(p).spawns[k].iter().any(|s| s.kind == kind),
    };
    if !listed || !allowed(w, dice, kind, p, By::Nature) {
        return false;
    }
    let (r, h) = ((info.width / 2.0) as f64, info.height as f64);
    let c = [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5];
    w.is_free(&[c[0] - r, c[1], c[2] - r, c[0] + r, c[1] + h, c[2] + r], Mover3::NOBODY, 0)
}

fn lives_in_water(kind: u16) -> bool {
    use entity::*;
    matches!(kind, AXOLOTL | COD | DOLPHIN | DROWNED | GUARDIAN | ELDER_GUARDIAN | PUFFERFISH | SALMON | SQUID | GLOW_SQUID | TROPICAL_FISH | NAUTILUS | ZOMBIE_NAUTILUS)
}

/// `isValidSpawn` of the block below.
pub fn carries(s: State, kind: u16) -> bool {
    use Kind::*;
    let b = s.block();
    let bird = matches!(kind, entity::OCELOT | entity::PARROT);
    let info = s.block_info();
    match s.kind() {
        StainedGlassBlock | TrapDoorBlock | WeatheringCopperTrapDoorBlock | WeatheringCopperGrateBlock | MovingPistonBlock | BarrierBlock | ChorusFlowerBlock
        | ScaffoldingBlock | TintedGlassBlock => false,
        _ if info.leaves || b == block::FIREFLY_BUSH => bird,
        _ if matches!(b, block::BEDROCK | block::GLASS) || info.name.ends_with("copper_grate") => false,
        _ if matches!(b, block::ICE | block::FROSTED_ICE) => kind == entity::POLAR_BEAR,
        _ if b == block::MAGMA_BLOCK => data().entities[kind as usize].fire_immune,
        _ if matches!(b, block::SOUL_SAND | block::CARVED_PUMPKIN | block::JACK_O_LANTERN | block::REDSTONE_LAMP | block::MUD) => true,
        _ => s.sturdy(Dir::Up as u8, vs_data::Support::Full) && s.info().light < 14,
    }
}

/// `NaturalSpawner.isValidEmptySpawnBlock`.
pub fn is_empty(s: State, kind: u16) -> bool {
    if s.is_air() {
        return true;
    }
    if full_collision(s) || s.signal_source() || s.has_fluid() || s.tag(T::PreventMobSpawningInside) {
        return false;
    }
    let immune = match kind {
        entity::FOX => s.is(block::SWEET_BERRY_BUSH),
        entity::POLAR_BEAR | entity::SNOW_GOLEM | entity::STRAY | entity::FROSTBITE => s.is(block::POWDER_SNOW),
        entity::WITHER | entity::WITHER_SKELETON => s.is(block::WITHER_ROSE),
        _ => false,
    };
    if immune {
        return true;
    }
    let hot = s.tag(T::Fire) || matches!(s.block(), block::LAVA | block::MAGMA_BLOCK | block::LAVA_CAULDRON) || s.kind() == Kind::CampfireBlock && s.on(vs_data::ids::Prop::Lit);
    !(hot && !data().entities[kind as usize].fire_immune || matches!(s.block(), block::WITHER_ROSE | block::SWEET_BERRY_BUSH | block::CACTUS | block::POWDER_SNOW))
}

pub fn place_ok(w: &World, kind: u16, p: BlockPos) -> bool {
    use entity::*;
    let up = p.rel(Dir::Up);
    match kind {
        EVOKER | FOX | ILLUSIONER | PANDA | PHANTOM | SHULKER | TRADER_LLAMA | VEX | VINDICATOR | WARDEN => true,
        _ if !w.env.border().has(p) => false,
        _ if lives_in_water(kind) => w.get(p).is_water() && !w.get(up).conductor(),
        STRIDER => w.get(p).is_lava(),
        _ => carries(w.get(p.rel(Dir::Down)), kind) && is_empty(w.get(p), kind) && is_empty(w.get(up), kind),
    }
}

/// `IronGolem.checkSpawnObstruction`.
pub fn golem_fits(w: &World, e: &Entity, p: BlockPos) -> bool {
    w.get(p.rel(Dir::Down)).sturdy(Dir::Up as u8, vs_data::Support::Full) && (0..3).all(|i| is_empty(w.get(p.add(0, i, 0)), entity::IRON_GOLEM)) && {
        let b = e.aabb();
        w.entities.find(&b, |o| o.living.is_some() && !o.is_dead() && !o.is_spectator()).is_empty()
    }
}

/// `Monster.isDarkEnoughToSpawn`.
fn dim_enough(w: &World, r: &mut LegacyRandom, p: BlockPos) -> bool {
    let d = w.env.dimension.kind();
    if w.light_at(Layer::Sky, p) > r.next_int_bounded(32) || d != Dimension::Nether && w.block_light(p) > 0 {
        return false;
    }
    let darken = if w.env.thundering { 10 } else { w.env.sky_darken() };
    w.raw_brightness(p, darken)
        <= match d {
            Dimension::Overworld => r.next_int_bounded(8),
            Dimension::Nether => 7,
            _ => 15,
        }
}

pub fn dark_enough(w: &mut World, p: BlockPos) -> bool {
    w.with_dice(|w, r| dim_enough(w, r, p))
}

/// What makes a mob appear.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum By {
    Nature,
    Spawner,
    /// Trial spawners do not mind light either.
    Trial,
}

/// `SpawnPlacements.checkSpawnRules`. Spawners care less about where mobs belong.
fn allowed(w: &World, r: &mut LegacyRandom, kind: u16, p: BlockPos, by: By) -> bool {
    use entity::*;
    let below = w.get(p.rel(Dir::Down));
    let peaceful = w.env.difficulty == 0;
    let spawner = by != By::Nature;
    let dark_enough = |r: &mut LegacyRandom| by == By::Trial || dim_enough(w, r, p);
    let bright = |w: &World| by == By::Trial || w.raw_brightness(p, 0) > 8;
    let on = |t: T, w: &World| below.tag(t) && bright(w);
    let stands = spawner || carries(below, kind);
    let biome = |t: BiomeTag, w: &World| data().biome_tag(t, w.biome(p));
    let deep = |w: &World| below.is_water() && w.get(p.rel(Dir::Up)).is(block::WATER);
    let surface = |w: &World| (SEA_LEVEL - 13..=SEA_LEVEL).contains(&p.y) && deep(w);
    match kind {
        COW | SHEEP | PIG | CHICKEN | HORSE | DONKEY | MULE | LLAMA | TRADER_LLAMA | CAT | PANDA | HAPPY_GHAST | SKELETON_HORSE => on(T::AnimalsSpawnableOn, w),
        ARMADILLO => on(T::ArmadilloSpawnableOn, w),
        CAMEL => on(T::CamelsSpawnableOn, w),
        FROG => on(T::FrogsSpawnableOn, w),
        GOAT => on(T::GoatsSpawnableOn, w),
        MOOSHROOM => on(T::MooshroomsSpawnableOn, w),
        PARROT => on(T::ParrotsSpawnableOn, w),
        RABBIT => on(T::RabbitsSpawnableOn, w),
        WOLF => on(T::WolvesSpawnableOn, w),
        FOX => on(T::FoxesSpawnableOn, w),
        POLAR_BEAR if biome(BiomeTag::PolarBearsSpawnOnAlternateBlocks, w) => on(T::PolarBearsSpawnableOnAlternate, w),
        POLAR_BEAR => on(T::AnimalsSpawnableOn, w),
        TURTLE => p.y < SEA_LEVEL + 4 && below.tag(T::Sand) && bright(w),
        OCELOT => r.next_int_bounded(3) != 0 && p.y >= SEA_LEVEL && (below.is(block::GRASS_BLOCK) || below.tag(T::Leaves)),
        AXOLOTL => below.tag(T::AxolotlsSpawnableOn),
        COD | SALMON | PUFFERFISH | SQUID | DOLPHIN => surface(w),
        TROPICAL_FISH => deep(w) && (biome(BiomeTag::AllowsTropicalFishSpawnsAtAnyHeight, w) || surface(w)),
        GLOW_SQUID => p.y <= SEA_LEVEL - 33 && w.raw_brightness(p, 0) == 0 && w.get(p).is(block::WATER),
        NAUTILUS | ZOMBIE_NAUTILUS => (SEA_LEVEL - 25..=SEA_LEVEL - 5).contains(&p.y) && deep(w),
        BAT => {
            if p.y >= w.height(Height::WorldSurface, p) || r.next_bool() {
                return false;
            }
            let bright = w.raw_brightness(p, w.env.sky_darken());
            bright <= r.next_int_bounded(4) && below.tag(T::BatsSpawnableOn) && stands
        }
        DROWNED => {
            if !below.is_water() && !spawner {
                return false;
            }
            let ok = !peaceful && dark_enough(r) && (spawner || w.get(p).is_water());
            if ok && spawner {
                return true;
            }
            if biome(BiomeTag::MoreFrequentDrownedSpawns, w) { r.next_int_bounded(15) == 0 && ok } else { r.next_int_bounded(40) == 0 && p.y < SEA_LEVEL - 5 && ok }
        }
        GUARDIAN | ELDER_GUARDIAN => (r.next_int_bounded(20) == 0 || !w.sees_sky(p)) && !peaceful && (spawner || w.get(p).is_water()) && below.is_water(),
        SLIME => {
            if peaceful || spawner {
                return !peaceful;
            }
            if biome(BiomeTag::AllowsSurfaceSlimeSpawns, w) && p.y > 50 && p.y < 70 {
                const MOON: [f32; 8] = [1.0, 0.75, 0.5, 0.25, 0.0, 0.25, 0.5, 0.75];
                let chance = MOON[(w.env.day_time / 24000).rem_euclid(8) as usize] * 0.5;
                if r.next_float() < chance && w.raw_brightness(p, w.env.sky_darken()) <= r.next_int_bounded(8) {
                    return stands;
                }
            }
            r.next_int_bounded(10) == 0 && slime_chunk(p.chunk(), w.env.seed) && p.y < 40 && stands
        }
        HUSK | PARCHED | CAMEL_HUSK => dark_enough(r) && stands && (spawner || w.sees_sky(p)),
        STRAY | FROSTBITE => {
            if biome(BiomeTag::SpawnsColdVariantsUnderground, w) {
                return dark_enough(r) && stands;
            }
            let mut top = p.rel(Dir::Up);
            while w.get(top).is(block::POWDER_SNOW) {
                top = top.rel(Dir::Up);
            }
            dark_enough(r) && stands && (spawner || w.sees_sky(top.rel(Dir::Down)))
        }
        PILLAGER => w.block_light(p) <= 8 && stands,
        ENDERMITE | SILVERFISH => spawner || stands && !w.entities.players.iter().filter_map(|i| w.entities.get(*i)).any(|e| !e.has_left() && dist2(e.pos, p.center()) < 25.0),
        GHAST => !peaceful && r.next_int_bounded(20) == 0 && stands,
        MAGMA_CUBE => !peaceful,
        SULFUR_CUBE => true,
        BLAZE | BREEZE | ZOGLIN | WANDERING_TRADER | VILLAGER | IRON_GOLEM | SNOW_GOLEM | PHANTOM | SHULKER | ENDER_DRAGON => stands,
        HOGLIN | PIGLIN | ZOMBIFIED_PIGLIN => !below.is(block::NETHER_WART_BLOCK),
        STRIDER => {
            let mut top = p.rel(Dir::Up);
            while w.get(top).is_lava() {
                top = top.rel(Dir::Up);
            }
            w.get(top).is_air()
        }
        _ => dark_enough(r) && stands,
    }
}

pub(crate) fn rules_ok(w: &mut World, kind: u16, p: BlockPos, by: By) -> bool {
    w.with_dice(|w, r| allowed(w, r, kind, p, by))
}

impl World {
    /// Uses the dice of this world while the rest of it holds still.
    fn with_dice<R>(&mut self, f: impl FnOnce(&World, &mut LegacyRandom) -> R) -> R {
        let mut r = std::mem::replace(&mut self.rng, LegacyRandom::new(0));
        let out = f(self, &mut r);
        self.rng = r;
        out
    }
}

/// `WorldgenRandom.seedSlimeChunk`.
fn slime_chunk(c: ChunkPos, seed: i64) -> bool {
    let (x, z) = (c.x, c.z);
    let mix = seed
        .wrapping_add(x.wrapping_mul(x).wrapping_mul(4987142) as i64)
        .wrapping_add(x.wrapping_mul(5947611) as i64)
        .wrapping_add((z.wrapping_mul(z) as i64).wrapping_mul(4392871))
        .wrapping_add(z.wrapping_mul(389711) as i64);
    LegacyRandom::new(mix ^ 987234911).next_int_bounded(10) == 0
}

/// `Mob.checkSpawnObstruction`: neither in a liquid nor in somebody's way.
pub(crate) fn clear(w: &World, e: &Entity) -> bool {
    let b = e.aabb();
    let swims = lives_in_water(e.kind) || e.kind == entity::STRIDER;
    (swims || !w.any_liquid(&b)) && !w.entities.any(&b, Entity::blocks_building)
}

/// `NaturalSpawner.spawnMobsForChunkGeneration`: the animals a new chunk starts with.
pub fn herds(w: &mut World, c: ChunkPos) {
    if !w.env.rules.spawn_mobs {
        return;
    }
    let (cx, cz) = (c.x * 16, c.z * 16);
    let climate = w.climate(BlockPos::new(cx, w.high() - 1, cz));
    let list = &climate.spawns[1];
    let total: i32 = list.iter().map(|s| s.weight).sum();
    if total == 0 {
        return;
    }
    let mut r = LegacyRandom::new(w.env.seed);
    let (a, b) = (r.next_long() | 1, r.next_long() | 1);
    r = LegacyRandom::new((cx as i64).wrapping_mul(a).wrapping_add((cz as i64).wrapping_mul(b)) ^ w.env.seed);
    while r.next_float() < climate.herds {
        let mut n = r.next_int_bounded(total);
        let Some(s) = list.iter().find(|s| {
            n -= s.weight;
            n < 0
        }) else {
            continue;
        };
        let count = s.count.pick(&mut r);
        let mut group = mob::Group::default();
        let (sx, sz) = (cx + r.next_int_bounded(16), cz + r.next_int_bounded(16));
        let (mut x, mut z) = (sx, sz);
        for _ in 0..count {
            for _ in 0..4 {
                if herd_member(w, &mut r, s.kind, c, x, z, &mut group) {
                    step(&mut r, &mut x, &mut z, (sx, sz), c);
                    break;
                }
                step(&mut r, &mut x, &mut z, (sx, sz), c);
            }
        }
    }
}

fn step(r: &mut LegacyRandom, x: &mut i32, z: &mut i32, (sx, sz): (i32, i32), c: ChunkPos) {
    let mut off = || r.next_int_bounded(5) - r.next_int_bounded(5);
    *x += off();
    *z += off();
    while ChunkPos::new(*x >> 4, *z >> 4) != c {
        *x = sx + off();
        *z = sz + off();
    }
}

/// Tries to put one animal of a herd near a column.
fn herd_member(w: &mut World, r: &mut LegacyRandom, kind: u16, c: ChunkPos, x: i32, z: i32, group: &mut mob::Group) -> bool {
    let map = if matches!(kind, entity::OCELOT | entity::PARROT) { Height::MotionBlocking } else { Height::MotionBlockingNoLeaves };
    let mut top = BlockPos::new(x, w.height(map, BlockPos::new(x, 0, z)), z);
    if w.env.dimension.kind() == Dimension::Nether {
        // Under the roof: down to the first gap, then to its floor.
        for air in [false, true] {
            top = top.rel(Dir::Down);
            while w.get(top).is_air() == air && top.y > w.low() {
                top = top.rel(Dir::Down);
            }
        }
    }
    let below = top.rel(Dir::Down);
    let p = if kind != entity::STRIDER && crate::entity::path::passable(w.get(below)) { below } else { top };
    if !place_ok(w, kind, p) {
        return false;
    }
    let info = &data().entities[kind as usize];
    let wide = info.width as f64;
    let inside = |v: i32, c: i32| (v as f64).clamp((c * 16) as f64 + wide, (c * 16 + 16) as f64 - wide);
    let at = [inside(x, c.x), p.y as f64, inside(z, c.z)];
    let half = wide / 2.0;
    let free = w.is_free(&[at[0] - half, at[1], at[2] - half, at[0] + half, at[1] + info.height as f64, at[2] + half], Mover3::NOBODY, 0);
    if !free || !rules_ok(w, kind, BlockPos::new(at[0].floor() as i32, p.y, at[2].floor() as i32), By::Nature) {
        return false;
    }
    let mut e = mob::make(w, kind, at, r.next_float() * 360.0);
    if !clear(w, &e) {
        return false;
    }
    mob::settle_in_group(&mut e, w, Why::Natural, group);
    mob::enter(e, w);
    true
}

/// `PlayerSpawnFinder.getLevelRespawnPos`: where somebody can stand under the open sky.
pub fn standing_place(w: &World, x: i32, z: i32) -> Option<BlockPos> {
    let at = BlockPos::new(x, 0, z);
    let top = w.height(Height::MotionBlocking, at);
    let surface = w.height(Height::WorldSurface, at);
    if surface <= top && surface > w.height(Height::OceanFloor, at) {
        return None;
    }
    for y in (w.low()..=top).rev() {
        let p = BlockPos::new(x, y, z);
        let s = w.get(p);
        if s.has_fluid() {
            return None;
        }
        if crate::blocks::top_full(s) {
            return Some(p.rel(Dir::Up));
        }
    }
    None
}

/// Whether a player fits here without touching a wall or a liquid.
pub fn room_for_player(w: &World, p: BlockPos) -> bool {
    let c = [p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5];
    let b = [c[0] - 0.3, c[1], c[2] - 0.3, c[0] + 0.3, c[1] + 1.8f32 as f64, c[2] + 0.3];
    w.is_free(&b, Mover3::NOBODY, 0) && !w.any_liquid(&b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surroundings_match_the_plain_way() {
        let mut dice = LegacyRandom::new(7);
        for n in [1, 2, 7, 40] {
            for spread in [3, 60, 900] {
                let players: Vec<(i32, V3)> = (0..n).map(|i| (i, [0, 1, 2].map(|_| (dice.next_float() as f64 - 0.5) * spread as f64))).collect();
                let mut plain: Vec<ChunkPos> = Vec::new();
                for (_, p) in &players {
                    let (x, z) = ((p[0].floor() as i32) >> 4, (p[2].floor() as i32) >> 4);
                    plain.extend((0..289).map(|i| ChunkPos::new(x - 8 + i % 17, z - 8 + i / 17)));
                }
                plain.sort_unstable_by_key(|c| (c.x, c.z));
                plain.dedup();
                let all = plain.len() as i32;
                plain.retain(|c| players.iter().any(|(_, p)| close(*p, *c)));
                let (found, near, count) = surroundings(&players);
                assert_eq!((count, found.iter().map(|f| f.0).collect::<Vec<_>>()), (all, plain));
                for (c, a, b) in found {
                    let mut who = near[a as usize..b as usize].to_vec();
                    who.sort_unstable();
                    assert_eq!(who, (0..n as u32).filter(|i| close(players[*i as usize].1, c)).collect::<Vec<_>>());
                }
            }
        }
    }
}
