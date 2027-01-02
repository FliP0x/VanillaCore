//! Monster spawners.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use crate::block_entity::Data;
use crate::entity::mob::{self, Why};
use crate::entity::physics::Mover3;
use crate::geo::{dist2, inflate, shifted};
use crate::pos::{BlockPos, PosExt, block_at};
use crate::spawn::By;
use crate::world::World;
use vs_data::data;
use vs_data::ids::block;
use vs_math::random::RandomSource;
use vs_net::nbt::Compound;

#[derive(Clone, Debug)]
pub struct Spawner {
    pub kind: Option<u16>,
    pub delay: i32,
    pub min: i32,
    pub max: i32,
    pub count: i32,
    pub most: i32,
    pub near: i32,
    pub range: i32,
}

impl Default for Spawner {
    fn default() -> Self {
        Self { kind: None, delay: 20, min: 200, max: 800, count: 4, most: 6, near: 16, range: 4 }
    }
}

impl Spawner {
    pub fn nbt(&self) -> Compound {
        let mut what = Compound::new();
        if let Some(k) = self.kind {
            what.set("id", format!("minecraft:{}", data().entities[k as usize].name).as_str());
        }
        Compound::new()
            .with("Delay", self.delay as i16)
            .with("MinSpawnDelay", self.min as i16)
            .with("MaxSpawnDelay", self.max as i16)
            .with("SpawnCount", self.count as i16)
            .with("MaxNearbyEntities", self.most as i16)
            .with("RequiredPlayerRange", self.near as i16)
            .with("SpawnRange", self.range as i16)
            .with("SpawnData", Compound::new().with("entity", what))
    }
}

fn of(w: &mut World, p: BlockPos) -> Option<&mut Spawner> {
    match &mut w.block_entity(p)?.data {
        Data::Spawner(s) => Some(s),
        _ => None,
    }
}

/// A spawn egg changes what the spawner makes.
pub fn set(w: &mut World, p: BlockPos, kind: u16) {
    if let Some(s) = of(w, p) {
        s.kind = Some(kind);
        w.show_block_entity(p);
        w.block_entity_changed(p);
    }
}

fn wait(w: &mut World, p: BlockPos) {
    let Some(&mut Spawner { min, max, .. }) = of(w, p) else { return };
    let delay = if max <= min { min } else { min + w.random(max - min) };
    // The one entry of the list of candidates is still drawn.
    w.random(1);
    if let Some(s) = of(w, p) {
        s.delay = delay;
    }
    w.event(p, block::SPAWNER, 1, 0);
}

pub fn tick(w: &mut World, p: BlockPos) {
    let c = p.center();
    let Some(s) = of(w, p) else { return };
    let far = (s.near * s.near) as f64;
    let near = w.entities.players.iter().filter_map(|i| w.entities.get(*i)).any(|e| !e.is_spectator() && !e.is_dead() && dist2(e.pos, c) < far);
    if !near || !w.env.rules.spawner_blocks_work {
        return;
    }
    if of(w, p).is_some_and(|s| s.delay == -1) {
        wait(w, p);
    }
    let Some(s) = of(w, p) else { return };
    if s.delay > 0 {
        s.delay -= 1;
        return;
    }
    let s = s.clone();
    let mut made = false;
    for _ in 0..s.count {
        let Some(kind) = s.kind else { return wait(w, p) };
        let x = p.x as f64 + (w.rng.next_double() - w.rng.next_double()) * s.range as f64 + 0.5;
        let y = p.y as f64 + w.random(3) as f64 - 1.0;
        let z = p.z as f64 + (w.rng.next_double() - w.rng.next_double()) * s.range as f64 + 0.5;
        let info = &data().entities[kind as usize];
        let half = (info.width / 2.0) as f64;
        if !w.is_free(&[x - half, y, z - half, x + half, y + info.height as f64, z + half], Mover3::NOBODY, 0) {
            continue;
        }
        if !crate::spawn::rules_ok(w, kind, block_at([x, y, z]), By::Spawner) {
            continue;
        }
        let area = inflate(shifted([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], p.corner()), [s.range as f64; 3]);
        if w.entities.find(&area, |e| e.kind == kind).len() as i32 >= s.most {
            return wait(w, p);
        }
        if rare::on(Rare::WillSpawn) {
            let ev = Event { screen: info.name.clone(), to: Some(rare::spot(w, [x, y, z])), ..rare::at(w, p) };
            if w.rare(None, Rare::WillSpawn, ev).is_none() {
                continue;
            }
        }
        let yaw = w.rng.next_float() * 360.0;
        let mut e = mob::make(w, kind, [x, y, z], yaw);
        if !crate::spawn::clear(w, &e) {
            continue;
        }
        mob::settle(&mut e, w, Why::Spawner);
        if !w.rare_ok(Some(&mut e), Rare::Spawner, |w, e| Event { block: rare::at(w, p).block, ..e.map_or_else(rare::some, rare::about) }) {
            continue;
        }
        mob::enter(e, w);
        w.level_event(None, 2004, p, 0);
        made = true;
    }
    if made {
        wait(w, p);
    }
}

crate::saved!(Spawner { kind, delay, min, max, count, most, near, range });
