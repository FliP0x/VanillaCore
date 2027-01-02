//! Entities and players on disk.

use super::{OWN, Save};
use crate::entity::bolt::Bolt;
use crate::entity::{Body, Entity, mob};
use crate::player::Home;
use crate::pos::{BlockPos, ChunkPos};
use crate::world::World;
use vs_data::{Dimension, data};
use vs_net::nbt::{Compound, Nbt};

/// Ties between entities. They have ids that last only as long as the server runs, so files hold UUIDs.
#[derive(Clone, Copy, Debug)]
pub enum Link {
    Owner,
}

fn numbers(v: &[f64]) -> Nbt {
    v.iter().map(|n| Nbt::Double(*n)).collect::<Vec<_>>().into()
}

fn read_numbers<const N: usize>(c: &Compound, k: &str) -> Option<[f64; N]> {
    let l = c.list(k);
    let v: [f64; N] = std::array::from_fn(|i| l.get(i).and_then(Nbt::as_float).unwrap_or(f64::NAN));
    v.iter().all(|n| n.is_finite()).then_some(v)
}

/// What all entities have in common.
pub fn save_common(e: &Entity) -> Compound {
    let mut c = Compound::new()
        .with("Pos", numbers(&e.pos))
        .with("Motion", numbers(&e.vel))
        .with("Rotation", vec![Nbt::Float(e.yaw), Nbt::Float(e.pitch)])
        .with("fall_distance", e.fall)
        .with("Fire", e.fire.clamp(-32768, 32767) as i16)
        .with("Air", e.air as i16)
        .with("PortalCooldown", e.portal_wait)
        .with("OnGround", e.on_ground)
        .with("Invulnerable", e.flags.invulnerable)
        .with("UUID", e.uuid.save());
    if let Some(n) = &e.name {
        c.set("CustomName", n.clone());
    }
    if !e.tags.is_empty() {
        c.set("Tags", e.tags.iter().map(|t| Nbt::from(t.as_str())).collect::<Vec<_>>());
    }
    if let Some(k) = &e.kept {
        c.set("BukkitValues", (**k).clone());
    }
    let f = &e.flags;
    for (k, on) in [("CustomNameVisible", f.name_shown), ("Silent", f.silent), ("NoGravity", f.no_gravity), ("Glowing", f.glowing)] {
        if on {
            c.set(k, true);
        }
    }
    if e.safe_until > e.ticks {
        c.set("invulnerable_time", e.safe_until - e.ticks);
    }
    if e.frozen > 0 {
        c.set("TicksFrozen", e.frozen);
    }
    if let Some(l) = &e.living {
        c.set("Health", l.health);
        c.set("living", l.save());
    }
    c
}

fn load_common(e: &mut Entity, c: &Compound) {
    if let Some(v) = read_numbers::<3>(c, "Motion") {
        e.vel = v;
    }
    if let Some([yaw, pitch]) = read_numbers::<2>(c, "Rotation") {
        (e.yaw, e.pitch) = (yaw as f32, pitch as f32);
        e.head = e.yaw;
    }
    let int = |k: &str| c.int(k).unwrap_or(0) as i32;
    e.fall = c.float("fall_distance").unwrap_or(0.0);
    e.fire = int("Fire");
    e.air = c.int("Air").map_or(e.air, |a| a as i32);
    e.on_ground = int("OnGround") != 0;
    e.frozen = int("TicksFrozen");
    e.portal_wait = int("PortalCooldown");
    if let Some(u) = c.get("UUID") {
        e.uuid.load(u);
    }
    e.name = c.get("CustomName").cloned();
    e.tags = c.list("Tags").iter().filter_map(Nbt::as_str).map(str::to_owned).collect();
    e.kept = c.compound("BukkitValues").map(|k| Box::new(k.clone()));
    let f = &mut e.flags;
    (f.invulnerable, f.name_shown, f.silent) = (int("Invulnerable") != 0, int("CustomNameVisible") != 0, int("Silent") != 0);
    (f.no_gravity, f.glowing) = (int("NoGravity") != 0, int("Glowing") != 0);
    if let (Some(l), Some(n)) = (&mut e.living, c.get("living")) {
        l.load(n);
        l.body_yaw = e.yaw;
        l.stale = true;
    }
    if let (Some(l), Some(h)) = (&mut e.living, c.float("Health")) {
        l.health = h as f32;
    }
}

/// Position and direction of a saved entity.
pub fn place(c: &Compound) -> Option<[f64; 3]> {
    read_numbers::<3>(c, "Pos")
}

pub fn yaw(c: &Compound) -> f32 {
    read_numbers::<2>(c, "Rotation").map_or(0.0, |r| r[0] as f32)
}

/// An entity with its riders, or `None` if it is not kept.
/// What only this server knows of somebody, in their file.
pub(crate) fn own(c: &Compound) -> Option<&Compound> {
    c.compound(OWN)
}

pub fn save(w: &World, e: &Entity) -> Option<Compound> {
    let (what, body) = match &e.body {
        Body::Player(_) | Body::Bolt(_) | Body::Eye(_) | Body::Fangs(_) => return None,
        Body::Plain => ("plain", Compound::new().into()),
        Body::Item(b) => ("item", b.save()),
        Body::Falling(b) => ("falling", b.save()),
        Body::Tnt(b) => ("tnt", b.save()),
        Body::Xp(b) => ("xp", b.save()),
        Body::Mob(b) => ("mob", b.save()),
        Body::Shot(b) if b.hook.is_some() => return None,
        Body::Shot(b) => ("shot", b.save()),
        // Leads know their fence.
        Body::Vehicle(_) if e.kind == vs_data::ids::entity::LEASH_KNOT => return None,
        Body::Vehicle(b) => ("vehicle", b.save()),
        Body::Cloud(b) => ("cloud", b.save()),
        Body::Drop(b) => ("drop", b.save()),
        Body::Show(b) => ("show", b.save()),
        Body::Display(_) | Body::Touch(_) => ("display", Compound::new().into()),
    };
    if e.removed || e.living.as_ref().is_some_and(|l| l.dead && l.health <= 0.0) {
        return None;
    }
    let mut own = Compound::new().with("what", what).with("body", body).with("ticks", e.ticks);
    let uuid = |id: Option<i32>| id.and_then(|i| w.entities.get(i)).map(|o| o.uuid);
    let link = match &e.body {
        Body::Shot(s) => uuid(s.owner).map(|u| ("owner", u)),
        Body::Tnt(t) => uuid(t.owner).map(|u| ("owner", u)),
        Body::Cloud(c) => uuid(c.owner).map(|u| ("owner", u)),
        _ => None,
    };
    if let Some((k, u)) = link {
        own.set(k, u.save());
    }
    if let Some((k, n)) = crate::entity::lead::save(e) {
        own.set(k, n);
    }
    if !matches!(e.why, "" | "default") {
        own.set("why", e.why);
    }
    if let Some(x) = &e.whim {
        own.set("whim", x.save());
    }
    let mut c = save_common(e);
    c.set("id", format!("minecraft:{}", data().entities[e.kind as usize].name).as_str());
    c.set(OWN, own);
    crate::entity::display::write(e, &mut c);
    let riders: Vec<Nbt> = e.riders.iter().filter_map(|r| w.entities.get(*r)).filter_map(|r| save(w, r)).map(Nbt::from).collect();
    if !riders.is_empty() {
        c.set("Passengers", riders);
    }
    Some(c)
}

impl World {
    /// Everything in a chunk that is kept, without players and what they ride alone. Riders go with what they ride.
    pub fn save_entities(&self, pos: ChunkPos) -> Vec<Nbt> {
        self.entities.in_chunk(pos).into_iter().filter_map(|id| self.entities.get(id)).filter(|e| !e.whim.as_ref().is_some_and(|w| w.unsaved)).filter(|e| e.vehicle.is_none() && (e.riders.is_empty() || matches!(e.body, Body::Show(_)) || self.players_on(e) != 1)).filter_map(|e| save(self, e)).map(Nbt::from).collect()
    }

    pub fn load_entities(&mut self, list: &[Nbt]) {
        for c in list.iter().filter_map(Nbt::as_compound) {
            self.load_entity(c, None);
        }
    }

    /// Loads an entity at another place, for one that comes out of a portal.
    pub(crate) fn load_moved(&mut self, c: &Compound, at: [f64; 3]) -> Option<i32> {
        let mut c = c.clone();
        c.set("Pos", numbers(&at));
        if let Some(mut own) = c.compound(OWN).cloned() {
            own.remove("leash");
            own.remove("knot");
            c.set(OWN, own);
        }
        self.load_entity(&c, None)
    }

    fn load_entity(&mut self, c: &Compound, below: Option<i32>) -> Option<i32> {
        let kind = c.str("id").and_then(|n| data().entity_id(n.trim_start_matches("minecraft:")))?;
        // After a crash the chunk and the thrower may both know of the same pearl.
        if kind == vs_data::ids::entity::ENDER_PEARL && c.get("UUID").is_some_and(|u| {
            let mut known = 0u128;
            known.load(u);
            self.entities.by_uuid(known).is_some()
        }) {
            return None;
        }
        let pos = read_numbers::<3>(c, "Pos")?;
        let empty = Compound::new();
        let own = c.compound(OWN).unwrap_or(&empty);
        let mut e = match own.str("what").unwrap_or(if data().entities[kind as usize].mob.is_some() { "mob" } else { "" }) {
            "mob" => mob::make(self, kind, pos, 0.0),
            what => {
                let body = match what {
                    "item" => Body::Item(Default::default()),
                    "falling" => Body::Falling(Default::default()),
                    "tnt" => Body::Tnt(Default::default()),
                    "xp" => Body::Xp(Default::default()),
                    "shot" => Body::Shot(Default::default()),
                    "vehicle" => Body::Vehicle(Default::default()),
                    "cloud" => Body::Cloud(Default::default()),
                    "drop" => Body::Drop(Default::default()),
                    "show" => Body::Show(Default::default()),
                    "plain" => Body::Plain,
                    "display" => crate::entity::display::body(kind)?,
                    _ => return None,
                };
                Entity::new(self, kind, pos, body)
            }
        };
        if let Some(n) = own.get("body") {
            match &mut e.body {
                Body::Item(b) => b.load(n),
                Body::Falling(b) => b.load(n),
                Body::Tnt(b) => b.load(n),
                Body::Xp(b) => b.load(n),
                Body::Mob(b) => b.load(n),
                Body::Shot(b) => b.load(n),
                Body::Vehicle(b) => b.load(n),
                Body::Cloud(b) => b.load(n),
                Body::Drop(b) => b.load(n),
                Body::Show(b) => b.load(n),
                Body::Plain | Body::Display(_) | Body::Touch(_) | Body::Player(_) | Body::Eye(_) | Body::Fangs(_) | Body::Bolt(Bolt { .. }) => {}
            }
        }
        if let Some(n) = own.get("whim") {
            e.whim().load(n);
            e.no_physics |= e.is_ghost();
        }
        load_common(&mut e, c);
        crate::entity::display::read(&mut e, c);
        e.ticks = own.int("ticks").unwrap_or(0) as i32;
        e.safe_until = e.ticks + c.int("invulnerable_time").unwrap_or(0) as i32;
        e.first_tick = false;
        e.resize();
        if self.entities.by_uuid(e.uuid).is_some() {
            return None;
        }
        crate::entity::ai::village::return_to_places(&e, self);
        e.why = own.str("why").map_or("default", crate::rare::origin);
        let id = self.put_entity(e);
        crate::raid::returned(self, id);
        if let Some(b) = below {
            if let Some(e) = self.entities.get_mut(id) {
                e.vehicle = Some(b);
            }
            if let Some(v) = self.entities.get_mut(b) {
                v.riders.push(id);
            }
        }
        if let Some(n) = own.get("owner") {
            let mut u = 0u128;
            u.load(n);
            self.links.push((id, Link::Owner, u));
        }
        if let Some(e) = self.entities.get_mut(id) {
            e.lead = crate::entity::lead::load(own);
        }
        for r in c.list("Passengers").iter().filter_map(Nbt::as_compound) {
            self.load_entity(r, Some(id));
        }
        Some(id)
    }

    /// The boat or animal with which a player had left.
    pub(crate) fn return_mount(&mut self, rider: i32, known: &Compound) {
        let Some(c) = known.compound("RootVehicle") else { return };
        let mut on = 0u128;
        let (Some(Nbt::Compound(root)), Some(u)) = (c.get("Entity"), c.get("Attach")) else { return };
        on.load(u);
        let Some(root) = self.load_entity(root, None) else { return };
        let seated = self.entities.by_uuid(on).and_then(|v| {
            let mut v = self.entities.take(v)?;
            let sits = self.with_entity(rider, |w, r| {
                r.boarding = 0;
                w.mount(r, &mut v)
            });
            self.entities.put(v);
            sits
        });
        if seated != Some(true) {
            self.remove_tree(root);
        }
    }

    /// Ties loaded entities together once both ends are there.
    pub fn tie(&mut self) {
        let mut links = std::mem::take(&mut self.links);
        links.retain(|(id, link, u)| {
            if self.entities.get(*id).is_none() {
                return false;
            }
            let Some(o) = self.entities.by_uuid(*u) else { return true };
            if let Some(e) = self.entities.get_mut(*id) {
                match (&mut e.body, link) {
                    (Body::Shot(s), Link::Owner) => s.owner = Some(o),
                    (Body::Tnt(t), Link::Owner) => t.owner = Some(o),
                    (Body::Cloud(c), Link::Owner) => c.owner = Some(o),
                    _ => {}
                }
            }
            false
        });
        self.links = links;
    }
}

// ---- players ----

/// What Mojang's files say about a player beyond what they say about everybody.
pub fn of_player(p: &crate::player::Player, c: &mut Compound) {
    c.set("playerGameType", p.mode as i32);
    c.set("XpLevel", p.xp_level);
    c.set("XpP", p.xp_progress);
    c.set("XpTotal", p.xp_total);
    c.set("XpSeed", p.enchant_seed);
    c.set("Score", p.score);
    c.set("SelectedItemSlot", p.inv.selected as i32);
    c.set("foodLevel", p.food.level);
    c.set("foodTickTimer", p.food.timer);
    c.set("foodSaturationLevel", p.food.saturation);
    c.set("foodExhaustionLevel", p.food.exhaustion);
    c.set("Inventory", crate::block_entity::saved_items(&p.inv.slots[..36]));
    c.set("recipeBook", p.book.save());
    c.set("EnderItems", crate::block_entity::saved_items(&p.ender));
}

pub fn save_player(e: &mut Entity) -> Compound {
    let mut c = save_common(e);
    let p = e.p();
    of_player(p, &mut c);
    let mut own = Compound::new().with("worn", p.inv.slots[36..].iter().map(Save::save).collect::<Vec<_>>()).with("flying", p.flying).with("warnings", p.warnings.save());
    let aside = crate::menu::aside(p);
    if !aside.is_empty() {
        own.set("aside", aside.iter().map(Save::save).collect::<Vec<_>>());
    }
    for (k, b) in ["left_shoulder", "right_shoulder"].into_iter().zip(&p.perched) {
        if let Some(b) = b {
            own.set(k, b.clone());
        }
    }
    if let Some(at) = p.omen_at {
        own.set("omen", at.save());
    }
    if let Some(h) = p.respawn {
        own.set("respawn", Compound::new().with("world", h.world.name()).with("at", h.at.save()).with("yaw", h.yaw).with("forced", h.forced));
    }
    if let Some((d, at)) = p.died_at {
        own.set("died", Compound::new().with("world", d.name()).with("at", at.save()));
    }
    if let Some(at) = p.nether_from {
        own.set("nether_from", numbers(&at));
    }
    if !p.plugins.is_empty() {
        own.set("plugins", crate::plugins::save(&p.plugins));
    }
    own.set("advancements", p.feats.save());
    own.set("stats", p.counts.save());
    c.set("seenCredits", p.seen_credits);
    c.set(OWN, own);
    c
}

pub fn load_player(e: &mut Entity, c: &Compound) {
    let uuid = e.uuid;
    load_common(e, c);
    e.uuid = uuid;
    if let Some(at) = read_numbers::<3>(c, "Pos") {
        (e.pos, e.old) = (at, at);
    }
    let int = |k: &str| c.int(k).unwrap_or(0) as i32;
    let num = |k: &str| c.float(k).unwrap_or(0.0) as f32;
    let own = c.compound(OWN);
    let p = e.p();
    p.mode = crate::player::Mode::from_id(int("playerGameType")).unwrap_or(crate::player::Mode::Survival);
    (p.xp_level, p.xp_progress, p.xp_total) = (int("XpLevel"), num("XpP"), int("XpTotal"));
    (p.enchant_seed, p.score) = (int("XpSeed"), int("Score"));
    p.seen_credits = int("seenCredits") != 0;
    p.inv.selected = int("SelectedItemSlot").clamp(0, 8) as usize;
    p.food = crate::player::Food { level: int("foodLevel"), timer: int("foodTickTimer"), saturation: num("foodSaturationLevel"), exhaustion: num("foodExhaustionLevel") };
    crate::block_entity::read_items(c.list("Inventory"), &mut p.inv.slots[..36]);
    crate::block_entity::read_items(c.list("EnderItems"), &mut p.ender);
    if let Some(c) = c.compound("recipeBook") {
        p.book.load(c);
    }
    if let Some(own) = own {
        p.inv.slots[36..].iter_mut().zip(own.list("worn")).for_each(|(s, n)| s.load(n));
        p.aside = own.list("aside").iter().map(|n| {
            let mut s = crate::item::Stack::EMPTY;
            s.load(n);
            s
        }).collect();
        p.plugins = own.compound("plugins").map(crate::plugins::load).unwrap_or_default();
        p.flying = own.int("flying") == Some(1) && p.mode.may_fly();
        match own.compound("stats") {
            Some(c) => p.counts.load(c),
            // Older versions only knew how long somebody had not slept.
            None => p.counts.add(crate::stats::Stat::general(vs_data::ids::custom_stat::TIME_SINCE_REST), own.int("awake").unwrap_or(0) as i32),
        }
        if let Some(c) = own.compound("advancements") {
            p.feats.load(c);
        }
        if let Some(n) = own.get("warnings") {
            p.warnings.load(n);
        }
        p.perched = ["left_shoulder", "right_shoulder"].map(|k| own.compound(k).cloned());
        p.omen_at = own.get("omen").map(|n| {
            let mut at = BlockPos::default();
            at.load(n);
            at
        });
        let place = |r: &Compound| {
            let mut at = BlockPos::default();
            r.get("at").into_iter().for_each(|n| at.load(n));
            (r.str("world").and_then(Dimension::named).unwrap_or_default(), at)
        };
        p.respawn = own.compound("respawn").map(|r| {
            let (world, at) = place(r);
            Home { world, at, yaw: r.float("yaw").unwrap_or(0.0) as f32, forced: r.int("forced") == Some(1) }
        });
        p.died_at = own.compound("died").map(place);
        p.nether_from = read_numbers::<3>(own, "nether_from");
    }
}
