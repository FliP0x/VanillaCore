//! Blocks that hold items.

use crate::rare::{self, Rare};
use vs_plugin::kit::{Event, On, Spot};
use super::connect;
use crate::block_entity::{BrewWork, Data, Items, OvenWork, Sign, Work};
use crate::entity::{Body, Entity};
use crate::geo::{V3, inflate, overlap};
use crate::item::{Stack, Value};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::recipe::{self, Oven};
use crate::update::flag;
use crate::world::World;
use serde_json::Value as Json;
use vs_data::ids::{BlockTag as T, ItemTag, Kind, Prop, component, game_event, item, particle, sound, val};
use vs_data::{State, data};
use vs_math::random::RandomSource;
use vs_net::nbt::Compound;

/// Something a hopper can take from or give to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    Block(BlockPos),
    /// Two chests side by side, first half first.
    Pair(BlockPos, BlockPos),
    Cart(i32),
    /// An animal: its saddle, its armour, then what its chest holds.
    Mount(i32),
    Composter(BlockPos),
}

/// Players looking into a chest.
pub fn viewers(w: &World, p: BlockPos) -> i32 {
    w.block_data(p).and_then(Data::items).map_or(0, |i| i.viewers.len() as i32)
}

pub fn jukebox_plays(w: &World, p: BlockPos) -> bool {
    match w.block_data(p).and_then(Data::items).map(|i| &i.work) {
        Some(Work::Disc { since, length, .. }) => *length > 0 && w.env.game_time - since < *length,
        _ => false,
    }
}

/// Signal of the single item frame in a block, facing away from the comparator.
pub fn frame_signal(w: &World, p: BlockPos, d: Dir) -> Option<i32> {
    let c = p.corner();
    let b = [c[0], c[1], c[2], c[0] + 1.0, c[1] + 1.0, c[2] + 1.0];
    let mut found = None;
    let mut n = 0;
    w.entities.visit(&b, |e| {
        if let Body::Vehicle(v) = &e.body
            && let Some(s) = v.frame_signal(d)
        {
            found = Some(s);
            n += 1;
        }
        true
    });
    found.filter(|_| n == 1)
}

pub fn new_data(s: State) -> Data {
    use Kind::*;
    match s.kind() {
        ComparatorBlock => return Data::Comparator(0),
        BeaconBlock => return Data::Beacon(Box::default()),
        BeehiveBlock => return Data::Hive(Box::default()),
        EndGatewayBlock => return Data::Gateway(Box::default()),
        CreakingHeartBlock => return Data::Heart(Box::default()),
        SculkSensorBlock | CalibratedSculkSensorBlock | SculkShriekerBlock => return Data::Listener(Box::default()),
        SculkCatalystBlock => return Data::Spreader(Box::default()),
        SpawnerBlock => return Data::Spawner(Box::default()),
        TrialSpawnerBlock => return Data::Trial(Box::default()),
        VaultBlock => return Data::Vault(Box::default()),
        BrushableBlock => return Data::Brushed(Box::default()),
        DaylightDetectorBlock => return Data::Daylight,
        ConduitBlock => return Data::Conduit(Box::default()),
        PotentSulfurBlock => return Data::Geyser(-1),
        EnderChestBlock => return Data::Lid(Vec::new()),
        CommandBlock | StructureBlock | JigsawBlock => return Data::Other(Box::new(Compound::new())),
        StandingSignBlock | WallSignBlock | CeilingHangingSignBlock | WallHangingSignBlock => return Data::Sign(Box::new(Sign::default())),
        BannerBlock | WallBannerBlock | SkullBlock | WallSkullBlock | PlayerHeadBlock | PlayerWallHeadBlock | CopperGolemStatueBlock | WeatheringCopperGolemStatueBlock => {
            return Data::Other(Box::new(Compound::new()));
        }
        _ => {}
    }
    match slots(s) {
        0 => Data::Plain,
        n => Data::Items(Box::new(Items { slots: vec![Stack::EMPTY; n], work: work(s), ..Items::default() })),
    }
}

fn work(s: State) -> Work {
    use Kind::*;
    match s.kind() {
        FurnaceBlock | SmokerBlock | BlastFurnaceBlock => Work::Oven(OvenWork::default()),
        HopperBlock => Work::Hopper { wait: -1, ticked: 0 },
        BrewingStandBlock => Work::Brew(BrewWork::default()),
        CampfireBlock => Work::Campfire { done: [0; 4], total: [0; 4] },
        CrafterBlock => Work::Crafter { off: 0, flash: 0 },
        LecternBlock => Work::Book { page: 0 },
        ChiseledBookShelfBlock => Work::Book { page: -1 },
        DecoratedPotBlock => Work::Pot { sides: [0; 4] },
        JukeboxBlock => Work::Disc { since: 0, length: 0, slot: None },
        _ => Work::None,
    }
}

/// How many items the block holds.
fn slots(s: State) -> usize {
    use Kind::*;
    match s.kind() {
        ChestBlock | TrappedChestBlock | CopperChestBlock | WeatheringCopperChestBlock | BarrelBlock | ShulkerBoxBlock => 27,
        DispenserBlock | DropperBlock | CrafterBlock => 9,
        ChiseledBookShelfBlock => 6,
        HopperBlock | BrewingStandBlock => 5,
        CampfireBlock => 4,
        FurnaceBlock | SmokerBlock | BlastFurnaceBlock | ShelfBlock => 3,
        DecoratedPotBlock | JukeboxBlock | LecternBlock => 1,
        _ => 0,
    }
}

/// Lets a loot table fill the container once it is opened.
pub fn set_loot(w: &mut World, r: &mut impl RandomSource, p: BlockPos, table: &str) {
    if let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) {
        i.loot = Some((table.to_owned(), r.next_long()));
    }
}

/// Drops what is inside a block that is being removed.
pub fn spill(w: &mut World, p: BlockPos, s: State) {
    // Shulker boxes keep their contents.
    if s.kind() == Kind::ShulkerBoxBlock {
        return;
    }
    w.unpack(p, 0.0, None);
    let Some(Data::Items(items)) = w.block_entity(p).map(|e| &mut e.data) else { return };
    let earned = match &mut items.work {
        Work::Oven(o) => std::mem::take(&mut o.earned),
        _ => Vec::new(),
    };
    let all = std::mem::take(&mut items.slots);
    w.remember_goods(p, true, &all);
    match s.kind() {
        Kind::JukeboxBlock => {
            items_restore(w, p, all);
            eject_disc(w, p);
            if matches!(work_of(w, p), Some(Work::Disc { length, .. }) if *length > 0) {
                silence(w, p);
            }
            return;
        }
        Kind::LecternBlock => {
            if let Some(book) = all.into_iter().find(|b| !b.is_empty()) {
                let f = Dir::from_id(s.val(Prop::Facing)).offset();
                let c = p.center();
                w.spawn_item([c[0] + f.0 as f64 * 0.25, p.y as f64 + 1.0, c[2] + f.2 as f64 * 0.25], book);
            }
            return;
        }
        _ => {}
    }
    for stack in all {
        w.scatter(p, stack);
    }
    pay(w, p.center(), &earned);
}

fn items_restore(w: &mut World, p: BlockPos, all: Vec<Stack>) {
    if let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) {
        i.slots = all;
    }
}

/// Experience for cooked items.
pub fn pay(w: &mut World, at: V3, earned: &[(f32, i32)]) {
    for (each, n) in earned {
        let all = *n as f32 * each;
        let mut whole = all.floor() as i32;
        let rest = all - all.floor();
        if rest != 0.0 && w.rng.next_float() < rest {
            whole += 1;
        }
        w.spawn_experience(at, whole);
    }
}

/// Components a block entity hands to its item.
pub fn kept(w: &World, p: BlockPos) -> Vec<(u8, Value)> {
    let Some(d) = w.block_data(p) else { return Vec::new() };
    let mut out = Vec::new();
    if let Data::Hive(h) = d
        && !h.bees.is_empty()
    {
        out.push((component::BEES, Value::Raw(h.component().into())));
    }
    if let Data::Items(i) = d {
        if w.get(p).kind() == Kind::ShulkerBoxBlock && i.slots.iter().any(|s| !s.is_empty()) {
            let n = i.slots.iter().rposition(|s| !s.is_empty()).map_or(0, |n| n + 1);
            out.push((component::CONTAINER, Value::Items(i.slots[..n].to_vec())));
        }
        if let Work::Pot { sides } = &i.work {
            out.push((component::POT_DECORATIONS, crate::block_entity::pot_component(sides)));
        }
        if let Some(n) = &i.name {
            let mut w = vs_net::Writer::new();
            n.write(&mut w);
            out.push((component::CUSTOM_NAME, Value::Raw(w.0.into())));
        }
    }
    out
}

impl World {
    /// `Containers.dropItemStack`: throws a stack out in several parts.
    pub fn scatter(&mut self, p: BlockPos, stack: Stack) {
        self.scatter_at(p.corner(), stack);
    }

    pub fn scatter_at(&mut self, c: V3, mut stack: Stack) {
        // Mojang draws the position for empty slots as well.
        let [x, y, z] = [(); 3].map(|()| self.rng.next_double() * 0.75);
        let at = [c[0] + x + 0.125, c[1] + y, c[2] + z + 0.125];
        while !stack.is_empty() {
            let part = stack.split(self.random(21) + 10);
            let mut push = |mean: f64| mean + 0.11485000171139836 * (self.rng.next_double() - self.rng.next_double());
            let speed = [push(0.0), push(0.2), push(0.0)];
            self.throw_item(at, speed, part);
        }
    }

    pub fn holder_size(&self, h: Holder) -> usize {
        let n = |p| self.block_data(p).and_then(Data::items).map_or(0, |i| i.slots.len());
        match h {
            Holder::Block(p) => n(p),
            Holder::Pair(a, b) => n(a) + n(b),
            Holder::Cart(id) => self.entities.get(id).and_then(cart_items).map_or(0, |i| i.len()),
            Holder::Mount(id) => self.entities.get(id).and_then(crate::entity::mob::of).map_or(0, |m| 2 + m.items.as_ref().map_or(0, Vec::len)),
            Holder::Composter(_) => 1,
        }
    }

    pub fn holder_slot(&self, h: Holder, i: usize) -> &Stack {
        static NOTHING: Stack = Stack::EMPTY;
        let block = |p, i: usize| self.block_data(p).and_then(Data::items).and_then(|x| x.slots.get(i)).unwrap_or(&NOTHING);
        match h {
            Holder::Block(p) => block(p, i),
            Holder::Pair(a, _) if i < 27 => block(a, i),
            Holder::Pair(_, b) => block(b, i - 27),
            Holder::Cart(id) => self.entities.get(id).and_then(cart_items).and_then(|x| x.get(i)).unwrap_or(&NOTHING),
            Holder::Mount(id) => match (self.entities.get(id), i) {
                (None, _) => &NOTHING,
                (Some(e), 0) => e.gear(crate::entity::living::Gear::Saddle),
                (Some(e), 1) => e.gear(crate::entity::living::Gear::Body),
                (Some(e), _) => crate::entity::mob::of(e).and_then(|m| m.items.as_ref()).and_then(|x| x.get(i - 2)).unwrap_or(&NOTHING),
            },
            Holder::Composter(_) => &NOTHING,
        }
    }

    pub fn holder_slot_mut(&mut self, h: Holder, i: usize) -> Option<&mut Stack> {
        let (p, i) = match h {
            Holder::Block(p) => (p, i),
            Holder::Pair(a, _) if i < 27 => (a, i),
            Holder::Pair(_, b) => (b, i - 27),
            Holder::Cart(id) => return self.entities.get_mut(id).and_then(cart_items_mut).and_then(|x| x.get_mut(i)),
            Holder::Mount(id) => {
                let e = self.entities.get_mut(id)?;
                return match i {
                    0 => e.gear_mut(crate::entity::living::Gear::Saddle),
                    1 => e.gear_mut(crate::entity::living::Gear::Body),
                    _ => crate::entity::mob::of_mut(e)?.items.as_mut()?.get_mut(i - 2),
                };
            }
            Holder::Composter(_) => return None,
        };
        self.block_entity(p)?.data.items_mut()?.slots.get_mut(i)
    }

    /// `Container.setItem`, which restarts cooking when the ingredient changes.
    pub fn set_holder_slot(&mut self, h: Holder, i: usize, s: Stack) {
        let oven = i == 0 && matches!(h, Holder::Block(p) if oven_of(self.get(p)).is_some());
        if let (Holder::Mount(id), 0..2, false) = (h, i, s.is_empty()) {
            crate::entity::mob::saddled(self, id);
        }
        let restart = oven && !(!s.is_empty() && self.holder_slot(h, 0).same(&s));
        if let Some(x) = self.holder_slot_mut(h, i) {
            *x = s;
        }
        if let Holder::Block(p) = h {
            if restart {
                restart_oven(self, p);
            }
            if matches!(self.get(p).kind(), Kind::JukeboxBlock | Kind::ChiseledBookShelfBlock) {
                content_changed(self, p);
            }
        }
    }

    /// `Container.setChanged`.
    pub fn holder_changed(&mut self, h: Holder) {
        let both = match h {
            Holder::Block(p) => [Some(p), None],
            Holder::Pair(a, b) => [Some(a), Some(b)],
            _ => [None, None],
        };
        for p in both.into_iter().flatten() {
            self.block_entity_changed(p);
        }
    }

    pub fn block_entity_changed(&mut self, p: BlockPos) {
        let Some(c) = self.chunks.get_mut(&p.chunk()) else { return };
        c.unsaved = true;
        let s = self.get(p);
        if s.has_analog() {
            self.update_comparators(p, s.block());
        }
    }

    /// Items in the block at `p`, both halves of a double chest together. `blocked` asks whether something
    /// keeps the lid down.
    pub fn holder_at(&self, p: BlockPos, blocked: bool) -> Option<Holder> {
        let s = self.get(p);
        if s.kind() == Kind::ComposterBlock {
            return Some(Holder::Composter(p));
        }
        self.block_data(p)?.items()?;
        if matches!(s.kind(), Kind::CampfireBlock | Kind::LecternBlock) {
            return None;
        }
        if !connect::is_chest(s) {
            return Some(Holder::Block(p));
        }
        if blocked && self.lid_blocked(p) {
            return None;
        }
        if s.val(Prop::Type) == val::SINGLE {
            return Some(Holder::Block(p));
        }
        let q = p.rel(connect::chest_other(s));
        let other = self.get(q);
        if !connect::chest_joins(s, other) || self.block_data(q).and_then(Data::items).is_none() {
            return Some(Holder::Block(p));
        }
        if blocked && self.lid_blocked(q) {
            return None;
        }
        // The right half comes first.
        Some(if s.val(Prop::Type) == val::RIGHT { Holder::Pair(p, q) } else { Holder::Pair(q, p) })
    }

    pub fn lid_blocked(&self, p: BlockPos) -> bool {
        self.get(p.rel(Dir::Up)).conductor()
            || {
                let c = p.corner();
                let b = [c[0], c[1] + 1.0, c[2], c[0] + 1.0, c[1] + 2.0, c[2] + 1.0];
                self.entities.any(&b, |e| e.kind == vs_data::ids::entity::CAT && matches!(&e.body, Body::Mob(m) if m.sitting))
            }
    }

    /// Containers in the block or in a cart standing there.
    pub fn any_holder_at(&mut self, p: BlockPos, at: V3) -> Option<Holder> {
        self.unpack(p, 0.0, None);
        if let Some(h) = self.holder_at(p, false) {
            if let Holder::Pair(a, b) = h {
                self.unpack(a, 0.0, None);
                self.unpack(b, 0.0, None);
            }
            return Some(h);
        }
        let b = [at[0] - 0.5, at[1] - 0.5, at[2] - 0.5, at[0] + 0.5, at[1] + 0.5, at[2] + 0.5];
        let carts = self.entities.find(&b, |e| !e.removed && cart_items(e).is_some());
        if carts.is_empty() {
            return None;
        }
        let i = self.random(carts.len() as i32) as usize;
        Some(Holder::Cart(carts[i]))
    }
}

pub(crate) fn cart_items(e: &Entity) -> Option<&Vec<Stack>> {
    match &e.body {
        Body::Vehicle(v) => v.items.as_ref(),
        _ => None,
    }
}

fn cart_items_mut(e: &mut Entity) -> Option<&mut Vec<Stack>> {
    match &mut e.body {
        Body::Vehicle(v) => v.items.as_mut(),
        _ => None,
    }
}

/// `getRedstoneSignalFromContainer`.
pub fn fullness(w: &World, h: Holder) -> i32 {
    let n = w.holder_size(h);
    let mut sum = 0.0f32;
    let mut any = false;
    for i in 0..n {
        let s = w.holder_slot(h, i);
        if !s.is_empty() {
            sum += s.count as f32 / s.max_stack() as f32;
            any = true;
        }
    }
    ((sum / n as f32) * 14.0).floor() as i32 + any as i32
}

// ---- which items go where ----

fn faces(s: State, d: Dir, n: usize) -> std::ops::Range<usize> {
    use Kind::*;
    match (s.kind(), d) {
        (FurnaceBlock | SmokerBlock | BlastFurnaceBlock, Dir::Up) => 0..1,
        (FurnaceBlock | SmokerBlock | BlastFurnaceBlock, Dir::Down) => 1..3,
        (FurnaceBlock | SmokerBlock | BlastFurnaceBlock, _) => 1..2,
        (BrewingStandBlock, Dir::Up) => 3..4,
        (BrewingStandBlock, _) => 0..4,
        _ => 0..n,
    }
}

/// The slots reachable from one side, in Mojang's order.
fn reachable(w: &World, h: Holder, d: Dir) -> Vec<usize> {
    let n = w.holder_size(h);
    let Holder::Block(p) = h else { return (0..n).collect() };
    let s = w.get(p);
    let mut v: Vec<usize> = faces(s, d, n).collect();
    match s.kind() {
        Kind::FurnaceBlock | Kind::SmokerBlock | Kind::BlastFurnaceBlock if d == Dir::Down => v.reverse(),
        Kind::BrewingStandBlock if d.is_horizontal() => v[3] = 4,
        _ => {}
    }
    v
}

pub fn is_fuel(s: &Stack) -> bool {
    !s.is_empty() && !s.info().components["minecraft:cooking_fuel"].is_null()
}

/// `canPlaceItem`.
pub fn accepts(w: &World, h: Holder, i: usize, s: &Stack) -> bool {
    use Kind::*;
    let Holder::Block(p) = h else { return true };
    let block = w.get(p);
    let now = w.holder_slot(h, i);
    match block.kind() {
        FurnaceBlock | SmokerBlock | BlastFurnaceBlock => match i {
            0 => true,
            1 => is_fuel(s) || s.is(item::BUCKET) && !now.is(item::BUCKET),
            _ => false,
        },
        BrewingStandBlock => match i {
            4 => s.is(item::BLAZE_POWDER),
            3 => recipe::brews_with(s.item),
            _ => recipe::is_bottle(s) && now.is_empty(),
        },
        ShulkerBoxBlock => fits_inside(s),
        CrafterBlock => {
            let Some(Work::Crafter { off, .. }) = w.block_data(p).and_then(Data::items).map(|i| &i.work) else { return false };
            if off >> i & 1 != 0 || now.count >= now.max_stack().max(1) && !now.is_empty() {
                return false;
            }
            let smaller = |j: usize| {
                let o = w.holder_slot(h, j);
                off >> j & 1 == 0 && (o.is_empty() || o.count < now.count && o.same(now))
            };
            now.is_empty() || !(i + 1..9).any(smaller)
        }
        ChiseledBookShelfBlock => s.tag(ItemTag::BookshelfBooks) && now.is_empty(),
        JukeboxBlock => !s.info().components["minecraft:jukebox_playable"].is_null() && now.is_empty(),
        LecternBlock | CampfireBlock => false,
        _ => true,
    }
}

/// Shulker boxes do not fit into each other.
pub fn fits_inside(s: &Stack) -> bool {
    s.info().block.is_none_or(|b| data().blocks[b as usize].kind != Kind::ShulkerBoxBlock)
}

/// Whether a hopper below, or one at another side, may take from this slot.
fn gives(w: &World, h: Holder, i: usize, d: Dir) -> bool {
    use Kind::*;
    let Holder::Block(p) = h else { return true };
    let s = w.holder_slot(h, i);
    match w.get(p).kind() {
        FurnaceBlock | SmokerBlock | BlastFurnaceBlock if d == Dir::Down && i == 1 => s.is(item::BUCKET) || s.is(item::WATER_BUCKET),
        BrewingStandBlock if i == 3 => s.is(item::GLASS_BOTTLE),
        LecternBlock => false,
        _ => true,
    }
}

// ---- hoppers ----

/// `HopperBlockEntity.addItem`: returns what did not fit.
pub fn insert(w: &mut World, from: Option<BlockPos>, h: Holder, mut s: Stack, d: Option<Dir>) -> Stack {
    if let Holder::Composter(p) = h {
        let state = w.get(p);
        if d == Some(Dir::Up) && state.val(Prop::Level) < 7 && compostable(&s).is_some() {
            compost(None, w, state, p, &s, true);
            s.shrink(1);
        }
        return s;
    }
    let order = match d {
        Some(d) => reachable(w, h, d),
        None => (0..w.holder_size(h)).collect(),
    };
    for i in order {
        if s.is_empty() {
            break;
        }
        if !accepts(w, h, i, &s) {
            continue;
        }
        let now = w.holder_slot(h, i);
        let room = if now.is_empty() { s.max_stack() } else if now.same(&s) { s.max_stack() - now.count } else { 0 };
        if room <= 0 {
            continue;
        }
        let was_empty = is_hopper(w, h).is_some() && (0..5).all(|i| w.holder_slot(h, i).is_empty());
        if now.is_empty() {
            let all = s.take();
            w.set_holder_slot(h, i, all);
        } else if let Some(x) = w.holder_slot_mut(h, i) {
            let limit = x.max_stack();
            x.absorb(&mut s, limit);
        }
        if was_empty && let Holder::Block(p) = h {
            let source = from.and_then(|f| ticked(w, f));
            if let Some(Work::Hopper { wait, ticked }) = work_of(w, p)
                && *wait <= 8
            {
                *wait = 8 - source.is_some_and(|t| *ticked >= t) as i32;
            }
        }
        if let Holder::Block(p) = h {
            content_changed(w, p);
        }
        w.holder_changed(h);
    }
    s
}

fn is_hopper(w: &World, h: Holder) -> Option<BlockPos> {
    match h {
        Holder::Block(p) if w.get(p).kind() == Kind::HopperBlock => Some(p),
        _ => None,
    }
}

fn ticked(w: &World, p: BlockPos) -> Option<i64> {
    match w.block_data(p)?.items()?.work {
        Work::Hopper { ticked, .. } => Some(ticked),
        _ => None,
    }
}

pub fn work_of(w: &mut World, p: BlockPos) -> Option<&mut Work> {
    Some(&mut w.block_entity(p)?.data.items_mut()?.work)
}

pub fn hopper_tick(w: &mut World, p: BlockPos) {
    let now = w.env.game_time;
    let Some(Work::Hopper { wait, ticked }) = work_of(w, p) else { return };
    *wait -= 1;
    *ticked = now;
    if *wait <= 0 {
        *wait = 0;
        move_items(w, p, |w| suck(w, Holder::Block(p), Some(p), [p.x as f64 + 0.5, p.y as f64 + 0.5, p.z as f64 + 0.5]));
    }
}

/// An item falls into a hopper.
pub fn hopper_swallow(w: &mut World, _s: State, p: BlockPos, e: &mut Entity) {
    if !matches!(&e.body, Body::Item(i) if !i.stack.is_empty()) {
        return;
    }
    let c = p.corner();
    let inside = [c[0], c[1] + 11.0 / 16.0, c[2], c[0] + 1.0, c[1] + 2.0, c[2] + 1.0];
    if !overlap(&e.aabb(), &inside) {
        return;
    }
    move_items(w, p, |w| swallow(w, Holder::Block(p), e));
}

pub fn swallow(w: &mut World, h: Holder, e: &mut Entity) -> bool {
    if let Holder::Block(p) = h
        && !w.rare_ok(Some(&mut *e), Rare::Swallow, |w, e| Event { block: rare::at(w, p).block, ..e.map_or_else(rare::some, rare::about) })
    {
        return false;
    }
    let Body::Item(i) = &mut e.body else { return false };
    let left = insert(w, None, h, i.stack.take(), None);
    let Body::Item(i) = &mut e.body else { return false };
    i.stack = left;
    e.removed |= i.stack.is_empty();
    e.removed
}

fn move_items(w: &mut World, p: BlockPos, take: impl FnOnce(&mut World) -> bool) {
    let s = w.get(p);
    if s.kind() != Kind::HopperBlock || !s.on(Prop::Enabled) || !matches!(work_of(w, p), Some(Work::Hopper { wait, .. }) if *wait <= 0) {
        return;
    }
    let h = Holder::Block(p);
    let mut changed = false;
    if (0..5).any(|i| !w.holder_slot(h, i).is_empty()) {
        changed = eject(w, p, Dir::from_id(s.val(Prop::Facing)));
    }
    let full = (0..5).all(|i| {
        let s = w.holder_slot(h, i);
        !s.is_empty() && s.count == s.max_stack()
    });
    if !full {
        changed |= take(w);
    }
    if changed {
        if let Some(Work::Hopper { wait, .. }) = work_of(w, p) {
            *wait = 8;
        }
        w.holder_changed(h);
    }
}

/// Whether plugins let a hopper move this.
fn carries(w: &mut World, from: Option<BlockPos>, it: &Stack, to: BlockPos, hopper: BlockPos) -> bool {
    if !w.heeds(On::Carry) {
        return true;
    }
    let spot = Spot { world: w.env.dimension.name().into(), x: to.x as f64, y: to.y as f64, z: to.z as f64, yaw: 0.0, pitch: 0.0 };
    let text = if from == Some(hopper) { "out" } else { "in" };
    let ev = Event { block: from.and_then(|p| crate::plugins::block(w, p, w.get(p))), item: crate::plugins::an_item(it), to: Some(spot), text: text.into(), ..crate::plugins::event(On::Carry) };
    crate::plugins::ask(None, w, ev).is_ok()
}

fn eject(w: &mut World, p: BlockPos, d: Dir) -> bool {
    let q = p.rel(d);
    let Some(to) = w.any_holder_at(q, q.center()) else { return false };
    let from = d.opposite();
    if !matches!(to, Holder::Composter(_)) {
        let full = reachable(w, to, from).into_iter().all(|i| {
            let s = w.holder_slot(to, i);
            !s.is_empty() && s.count >= s.max_stack()
        });
        if full {
            return false;
        }
    }
    let h = Holder::Block(p);
    for i in 0..5 {
        if w.holder_slot(h, i).is_empty() {
            continue;
        }
        let one = w.holder_slot(h, i).with_count(1);
        if !carries(w, Some(p), &one, q, p) {
            return false;
        }
        // Mojang takes the item out first, which matters to nobody but comparators looking at nothing.
        if insert(w, Some(p), to, one, Some(from)).is_empty() {
            if let Some(x) = w.holder_slot_mut(h, i) {
                x.shrink(1);
            }
            w.holder_changed(to);
            return true;
        }
    }
    false
}

/// `suckInItems`: takes one item from above. `at` is the middle of the hopper.
pub fn suck(w: &mut World, into: Holder, hopper: Option<BlockPos>, at: V3) -> bool {
    let above = crate::pos::block_at([at[0], at[1] + 1.0, at[2]]);
    if let Some(from) = w.any_holder_at(above, [at[0], at[1] + 1.0, at[2]]) {
        if let Holder::Composter(p) = from {
            if w.get(p).val(Prop::Level) == 8 && insert(w, None, into, Stack::new(item::BONE_MEAL, 1), None).is_empty() {
                empty_composter(w, p);
                return true;
            }
            return false;
        }
        for i in reachable(w, from, Dir::Down) {
            let s = w.holder_slot(from, i);
            if s.is_empty() || !gives(w, from, i, Dir::Down) {
                continue;
            }
            let one = s.with_count(1);
            if let Some(p) = hopper && !carries(w, Some(above), &one, p, p) {
                return false;
            }
            let source = is_hopper(w, from);
            if insert(w, source, into, one, None).is_empty() {
                if let Some(x) = w.holder_slot_mut(from, i) {
                    x.shrink(1);
                }
                if let Holder::Block(p) = from {
                    content_changed(w, p);
                }
                w.holder_changed(from);
                return true;
            }
        }
        return false;
    }
    let s = w.get(above);
    if hopper.is_some() && super::full_collision(s) && !s.tag(T::DoesNotBlockHoppers) {
        return false;
    }
    let area = [at[0] - 0.5, at[1] + 0.1875, at[2] - 0.5, at[0] + 0.5, at[1] + 1.5, at[2] + 0.5];
    let near = w.entities.find(&area, |e| !e.removed && matches!(e.body, Body::Item(_)));
    for id in near {
        if w.with_entity(id, |w, e| swallow(w, into, e)) == Some(true) {
            return true;
        }
    }
    false
}

/// Keeps the look of a block in step with its contents.
pub fn content_changed(w: &mut World, p: BlockPos) {
    let s = w.get(p);
    let first_full = w.block_data(p).and_then(Data::items).is_some_and(|i| i.slots.first().is_some_and(|s| !s.is_empty()));
    match s.kind() {
        Kind::ChiseledBookShelfBlock => {
            let Some(i) = w.block_data(p).and_then(Data::items) else { return };
            let props = [Prop::Slot0Occupied, Prop::Slot1Occupied, Prop::Slot2Occupied, Prop::Slot3Occupied, Prop::Slot4Occupied, Prop::Slot5Occupied];
            let new = props.iter().zip(&i.slots).fold(s, |s, (p, x)| s.with_bool(*p, !x.is_empty()));
            w.set_all(p, new);
        }
        Kind::JukeboxBlock => disc_changed(w, s, p, first_full),
        Kind::ShelfBlock | Kind::DecoratedPotBlock | Kind::CampfireBlock => w.show_block_entity(p),
        _ => {}
    }
}

// ---- jukebox ----

/// Length of a music disc in ticks, and its signal.
pub fn disc(s: &Stack) -> Option<(u16, i64, i32)> {
    let name = s.info().components["minecraft:jukebox_playable"].as_str()?;
    recipe::song(name.trim_start_matches("minecraft:"))
}

/// Whether the jukebox plays the discs of the container above it one after the other.
fn has_playlist(w: &World, p: BlockPos) -> bool {
    let above = p.rel(Dir::Up);
    let s = w.get(above);
    s.tag(T::JukeboxContainers)
        && w.block_data(above).is_some_and(|d| d.items().is_some_and(|i| !i.slots.is_empty()))
        && (!super::connect::is_chest(s) || s.val(Prop::Type) == val::SINGLE)
}

pub fn jukebox_mode(w: &World, s: State, p: BlockPos) -> State {
    s.with_bool(Prop::PlaylistMode, has_playlist(w, p))
}

/// The slot with the next disc of a playlist, after slot `last`.
pub fn next_disc(slots: &[Stack], last: Option<i32>) -> Option<i32> {
    let n = slots.len() as i32;
    let last = last.unwrap_or(-1).clamp(-1, n);
    (1..=n).map(|i| (last + i) % n).find(|i| disc(&slots[*i as usize]).is_some())
}

/// `setTheItem`, after the disc was put in or taken out.
fn disc_changed(w: &mut World, s: State, p: BlockPos, full: bool) {
    w.set(p, s.with_bool(Prop::HasRecord, full), flag::CLIENTS);
    if !full || !has_playlist(w, p) {
        w.notice(game_event::BLOCK_CHANGE, p);
    }
    let song = w.block_data(p).and_then(Data::items).and_then(|i| disc(&i.slots[0]));
    let now = w.env.game_time;
    let Some((id, ticks, _)) = song.filter(|_| full) else { return stop_music(w, p) };
    if let Some(Work::Disc { since, length, .. }) = work_of(w, p) {
        (*since, *length) = (now, ticks + 20);
    }
    w.level_event(None, 1010, p, id as i32);
    crate::entity::ai::wild::record(w, p, true);
    music_changed(w, p);
}

/// Everybody hears that the jukebox at `p` stopped, also when it just went away.
pub fn silence(w: &mut World, p: BlockPos) {
    w.notice(game_event::JUKEBOX_STOP_PLAY, p);
    w.level_event(None, 1011, p, 0);
    crate::entity::ai::wild::record(w, p, false);
}

fn stop_music(w: &mut World, p: BlockPos) {
    match work_of(w, p) {
        Some(Work::Disc { length, .. }) if *length > 0 => *length = 0,
        _ => return,
    }
    silence(w, p);
    if disc_inside(w, p) && has_playlist(w, p) {
        next_song(w, p, true);
    }
    music_changed(w, p);
}

fn music_changed(w: &mut World, p: BlockPos) {
    let b = w.get(p).block();
    w.update_around(p, b);
    w.block_entity_changed(p);
}

fn disc_inside(w: &World, p: BlockPos) -> bool {
    disc(w.holder_slot(Holder::Block(p), 0)).is_some()
}

/// Exchanges the disc for the next one in the container above. Without another disc, the same one may play again.
fn next_song(w: &mut World, p: BlockPos, again: bool) {
    let above = p.rel(Dir::Up);
    w.unpack(above, 0.0, None);
    let Some(i) = w.block_data(above).and_then(Data::items) else { return };
    let last = match w.block_data(p).and_then(Data::items).map(|i| &i.work) {
        Some(Work::Disc { slot, .. }) => *slot,
        _ => return,
    };
    let next = next_disc(&i.slots, last);
    if let Some(Work::Disc { slot, .. }) = work_of(w, p) {
        *slot = next;
    }
    let (here, chest) = (Holder::Block(p), Holder::Block(above));
    let old = w.holder_slot(here, 0).clone();
    if let Some(n) = next {
        let new = w.holder_slot(chest, n as usize).clone();
        if let Some(x) = w.holder_slot_mut(chest, n as usize) {
            *x = old;
        }
        w.holder_changed(chest);
        w.set_holder_slot(here, 0, new);
    } else if again {
        w.set_holder_slot(here, 0, old);
    }
}

pub fn jukebox_tick(w: &mut World, p: BlockPos) {
    let s = w.get(p);
    if !s.on(Prop::HasRecord) {
        if s.on(Prop::PlaylistMode) {
            next_song(w, p, false);
        }
        return;
    }
    let Some(Work::Disc { since, length, .. }) = work_of(w, p) else { return };
    let (since, length) = (*since, *length);
    let played = w.env.game_time - since;
    if length == 0 {
        if disc_inside(w, p) && has_playlist(w, p) {
            next_song(w, p, true);
        }
    } else if played >= length {
        stop_music(w, p);
    } else if played % 20 == 0 {
        w.notice(game_event::JUKEBOX_PLAY, p);
        let high = if disc_inside(w, p) && has_playlist(w, p) { 1.0 } else { 0.0 };
        let color = w.random(4) as f32 / 24.0;
        let at = [p.x as f64 + 0.5, p.y as f64 + (1.2f32 + high) as f64, p.z as f64 + 0.5];
        w.particles(particle::NOTE, at, 0, [color as f64, 0.0, 0.0], 1.0);
    }
}

pub fn eject_disc(w: &mut World, p: BlockPos) {
    let Some(x) = w.holder_slot_mut(Holder::Block(p), 0) else { return };
    let d = x.take();
    if d.is_empty() {
        return;
    }
    content_changed(w, p);
    let at = if has_playlist(w, p) {
        [p.x as f64 + 0.5, p.y as f64 + 2.2f32 as f64, p.z as f64 + 0.5]
    } else {
        let mut near = |c: f64| c + (w.rng.next_float() as f64 - 0.5) * 0.7f32 as f64;
        [near(p.x as f64 + 0.5), p.y as f64 + 1.01, near(p.z as f64 + 0.5)]
    };
    w.spawn_item(at, d);
    music_changed(w, p);
}

// ---- furnaces ----

pub fn oven_of(s: State) -> Option<Oven> {
    match s.kind() {
        Kind::FurnaceBlock => Some(Oven::Furnace),
        Kind::BlastFurnaceBlock => Some(Oven::Blast),
        Kind::SmokerBlock => Some(Oven::Smoker),
        _ => None,
    }
}

fn restart_oven(w: &mut World, p: BlockPos) {
    let Some(kind) = oven_of(w.get(p)) else { return };
    let time = recipe::cooked(kind, w.holder_slot(Holder::Block(p), 0)).map(|c| c.time);
    if let Some(Work::Oven(o)) = work_of(w, p) {
        o.cook = 0;
        o.cook_total = time.map_or(200, |t| cook_time(t, o.speed));
    }
}

fn cook_time(t: i32, speed: f32) -> i32 {
    if speed > 0.0 { (t as f32 / speed).ceil() as i32 } else { t }
}

/// Burning time of one item in an ordinary furnace.
pub fn burn_time(s: &Stack) -> i32 {
    match &s.info().components["minecraft:cooking_fuel"]["burn_time"] {
        Json::String(n) => recipe::fuel_time(n),
        Json::Number(n) => n.as_i64().unwrap_or(0) as i32,
        _ => 0,
    }
}

/// What plugins say to the next tick of a furnace.
#[derive(Default)]
struct Asked {
    burns: Option<i32>,
    makes: Option<Stack>,
    no: bool,
}

#[cold]
fn ask_oven(w: &mut World, p: BlockPos, kind: Oven) -> Asked {
    let mut a = Asked::default();
    let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) else { return a };
    let Work::Oven(o) = &i.work else { return a };
    let (from, fuel) = (i.slots[0].clone(), i.slots[1].clone());
    let Some(r) = (!from.is_empty()).then(|| recipe::cooked(kind, &from)).flatten() else { return a };
    let room = i.slots[2].is_empty() || i.slots[2].same(&r.result) && i.slots[2].count + r.result.count <= r.result.max_stack();
    let (lights, ready) = (o.lit <= 1, o.cook + 1 >= o.cook_total);
    if !room {
        return a;
    }
    if lights {
        let time = burn_time(&fuel);
        if time <= 0 {
            return a;
        }
        if rare::on(Rare::Burn) {
            let ev = rare::with_item(Event { number: time as f64, ..rare::at(w, p) }, &fuel);
            let time = w.rare(None, Rare::Burn, ev).map_or(0, |ev| ev.number as i32);
            a.burns = Some(time);
            if time <= 0 {
                return a;
            }
        }
    }
    if ready && rare::on(Rare::Smelt) {
        let ev = rare::with_item(Event { data: rare::pack(&[from]), ..rare::at(w, p) }, &r.result);
        match w.rare(None, Rare::Smelt, ev) {
            Some(ev) => a.makes = Some(rare::item_of(&ev)),
            None => a.no = true,
        }
    }
    a
}

pub fn oven_tick(w: &mut World, p: BlockPos) {
    let state = w.get(p);
    let Some(kind) = oven_of(state) else { return };
    if rare::on(Rare::Begin)
        && let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut())
        && let Work::Oven(o) = &i.work
        && o.cook == 0
        && (o.lit > 1 || burn_time(&i.slots[1]) > 0)
        && let Some(r) = (!i.slots[0].is_empty()).then(|| recipe::cooked(kind, &i.slots[0])).flatten()
        && (i.slots[2].is_empty() || i.slots[2].same(&r.result) && i.slots[2].count + r.result.count <= r.result.max_stack())
    {
        let (from, total) = (i.slots[0].clone(), cook_time(r.time, if kind == Oven::Furnace { 1.0 } else { 2.0 }));
        let long = begins(w, p, "oven", &from, total);
        if let Some(Work::Oven(o)) = work_of(w, p) {
            o.cook_total = long;
        }
    }
    let asked = if rare::on(Rare::Smelt) || rare::on(Rare::Burn) { ask_oven(w, p, kind) } else { Asked::default() };
    let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) else { return };
    let Work::Oven(o) = &mut i.work else { return };
    let was_lit = o.lit > 0;
    if was_lit {
        o.lit -= 1;
    }
    let mut lit = o.lit > 0;
    let mut changed = false;
    let mut spare = Stack::EMPTY;
    if lit || !i.slots[1].is_empty() && !i.slots[0].is_empty() {
        let recipe = if i.slots[0].is_empty() { None } else { recipe::cooked(kind, &i.slots[0]) };
        let room = |r: &Stack| i.slots[2].is_empty() || i.slots[2].same(r) && i.slots[2].count + r.count <= r.max_stack();
        match recipe {
            Some(r) if room(&r.result) => {
                if !lit {
                    let fast = if kind == Oven::Furnace { 1 } else { 2 };
                    let time = asked.burns.unwrap_or_else(|| burn_time(&i.slots[1])) / fast;
                    (o.lit, o.lit_total, o.speed) = (time, time, fast as f32);
                    if o.cook_total > 0 && o.cook < o.cook_total {
                        let part = o.cook as f32 / o.cook_total as f32;
                        o.cook_total = cook_time(r.time, o.speed);
                        o.cook = (part * o.cook_total as f32).ceil() as i32;
                    }
                    if time > 0 {
                        let left = recipe::remainder(i.slots[1].item);
                        i.slots[1].shrink(1);
                        if i.slots[1].is_empty() { i.slots[1] = left } else { spare = left }
                        lit = true;
                        changed = true;
                    }
                }
                if lit {
                    o.cook += 1;
                    if o.cook >= o.cook_total && asked.no {
                        o.cook = 0;
                        o.cook_total = cook_time(r.time, o.speed);
                    } else if o.cook >= o.cook_total {
                        o.cook = 0;
                        o.cook_total = cook_time(r.time, o.speed);
                        let made = asked.makes.as_ref().unwrap_or(&r.result);
                        if i.slots[2].is_empty() {
                            i.slots[2] = made.clone();
                        } else if i.slots[2].same(made) {
                            i.slots[2].count += made.count;
                        }
                        if i.slots[0].is(item::WET_SPONGE) && i.slots[1].is(item::BUCKET) {
                            i.slots[1] = Stack::new(item::WATER_BUCKET, 1);
                        }
                        i.slots[0].shrink(1);
                        match o.earned.iter_mut().find(|e| e.0 == r.experience) {
                            Some(e) => e.1 += 1,
                            None => o.earned.push((r.experience, 1)),
                        }
                        changed = true;
                    }
                } else {
                    o.cook = 0;
                }
            }
            _ => o.cook = 0,
        }
    } else if o.cook > 0 {
        o.cook = (o.cook - 2).clamp(0, o.cook_total);
    }
    if !spare.is_empty() {
        w.scatter(p, spare);
    }
    if was_lit != lit {
        changed = true;
        w.set_all(p, state.with_bool(Prop::Lit, lit));
    }
    if changed {
        w.block_entity_changed(p);
    }
}

// ---- brewing, campfires, crafters ----

/// Something is about to be made here. Gives for how long, as plugins may change that.
fn begins(w: &mut World, p: BlockPos, by: &str, from: &Stack, ticks: i32) -> i32 {
    if !rare::on(Rare::Begin) {
        return ticks;
    }
    let ev = rare::with_item(Event { screen: by.into(), number: ticks as f64, ..rare::at(w, p) }, from);
    w.rare(None, Rare::Begin, ev).map_or(ticks, |ev| ev.number as i32)
}

pub fn brew_tick(w: &mut World, p: BlockPos) {
    let state = w.get(p);
    let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) else { return };
    let Work::Brew(b) = &mut i.work else { return };
    let mut changed = false;
    if b.fuel <= 0 && i.slots[4].is(item::BLAZE_POWDER) {
        let mut good = 20;
        if rare::on(Rare::BrewFuel) {
            let fuel = i.slots[4].clone();
            let ev = rare::with_item(Event { number: good as f64, ..rare::at(w, p) }, &fuel);
            good = w.rare(None, Rare::BrewFuel, ev).map_or(0, |ev| ev.number as i32);
            if good <= 0 {
                return;
            }
        }
        let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) else { return };
        let Work::Brew(b) = &mut i.work else { return };
        (b.fuel, b.fuel_total) = (good, good);
        i.slots[4].shrink(1);
        changed = true;
    }
    let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) else { return };
    let Work::Brew(b) = &mut i.work else { return };
    let ingredient = i.slots[3].clone();
    let works = !ingredient.is_empty() && i.slots[..3].iter().any(|s| recipe::brewed(s, ingredient.item).is_some());
    let mut spare = None;
    let mut brewed: Option<Vec<Stack>> = None;
    if rare::on(Rare::Brew) && works && b.left == 1 {
        let all: Vec<Stack> = i.slots[..3].iter().map(|s| recipe::brewed(s, ingredient.item).unwrap_or_else(|| s.clone())).collect();
        let fuel = b.fuel as f64;
        let ev = Event { data: rare::pack(&all), number: fuel, ..rare::at(w, p) };
        let got = w.rare(None, Rare::Brew, ev).map(|ev| crate::paper::unpack_slots(&ev.data));
        let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) else { return };
        let Work::Brew(b) = &mut i.work else { return };
        if got.is_none() {
            b.left = 0;
            w.block_entity_changed(p);
            return;
        }
        brewed = got;
    }
    let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) else { return };
    let Work::Brew(b) = &mut i.work else { return };
    if b.left > 0 {
        b.left -= 1;
        changed = true;
        if b.left == 0 && works {
            for (n, s) in i.slots[..3].iter_mut().enumerate() {
                if let Some(all) = &brewed {
                    *s = all.get(n).cloned().unwrap_or(Stack::EMPTY);
                } else if let Some(n) = recipe::brewed(s, ingredient.item) {
                    *s = n;
                }
            }
            let left = recipe::remainder(ingredient.item);
            i.slots[3].shrink(1);
            spare = Some(if i.slots[3].is_empty() {
                i.slots[3] = left;
                Stack::EMPTY
            } else {
                left
            });
        } else if !works || ingredient.item != b.ingredient {
            b.left = 0;
        }
    } else if works && b.fuel > 0 {
        let long = begins(w, p, "brew", &ingredient, 400);
        let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) else { return };
        let Work::Brew(b) = &mut i.work else { return };
        b.fuel -= 1;
        (b.left, b.total, b.ingredient) = (long, long, ingredient.item);
        changed = true;
    }
    let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) else { return };
    let Work::Brew(b) = &mut i.work else { return };
    let bottles = (0..3).fold(0, |a, n| a | (!i.slots[n].is_empty() as u8) << n);
    let shown = std::mem::replace(&mut b.bottles, bottles);
    if let Some(s) = spare {
        if !s.is_empty() {
            w.scatter(p, s);
        }
        w.level_event(None, 1035, p, 0);
    }
    if changed {
        w.block_entity_changed(p);
    }
    if shown != bottles {
        let props = [Prop::HasBottle0, Prop::HasBottle1, Prop::HasBottle2];
        let new = (0..3).fold(state, |s, n| s.with_bool(props[n], bottles >> n & 1 != 0));
        w.set(p, new, flag::CLIENTS);
    }
}

pub fn campfire_tick(w: &mut World, p: BlockPos) {
    let lit = w.get(p).on(Prop::Lit);
    let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) else { return };
    let Work::Campfire { done, total } = &mut i.work else { return };
    let mut ready = Vec::new();
    for n in 0..4 {
        if !lit {
            done[n] = (done[n] - 2).clamp(0, total[n].max(0));
        } else if !i.slots[n].is_empty() {
            done[n] += 1;
            if done[n] >= total[n] {
                let s = i.slots[n].take();
                ready.push((recipe::cooked(Oven::Campfire, &s).map_or_else(|| s.clone(), |c| c.result.clone()), s));
            }
        }
    }
    for (mut s, from) in ready {
        if rare::on(Rare::Cook) {
            let ev = rare::with_item(Event { data: rare::pack(&[from]), ..rare::at(w, p) }, &s);
            // Whoever does not want it gets it back as it was.
            s = w.rare(None, Rare::Cook, ev.clone()).map_or_else(|| crate::paper::unpack_slots(&ev.data).pop().unwrap_or(Stack::EMPTY), |ev| rare::item_of(&ev));
        }
        w.scatter(p, s);
        w.show_block_entity(p);
        w.block_entity_changed(p);
        w.notice(game_event::BLOCK_CHANGE, p);
    }
}

pub fn crafter_tick(w: &mut World, p: BlockPos) {
    let Some(Work::Crafter { flash, .. }) = work_of(w, p) else { return };
    if *flash > 0 {
        *flash -= 1;
        if *flash == 0 {
            let s = w.get(p);
            w.set_all(p, s.with_bool(Prop::Crafting, false));
        }
    }
}

/// A crafter gets a pulse.
pub fn craft(w: &mut World, s: State, p: BlockPos) {
    let h = Holder::Block(p);
    let grid: Vec<Stack> = (0..9).map(|i| w.holder_slot(h, i).clone()).collect();
    let result = recipe::crafted(&grid, 3).and_then(|s| crate::maps::grown(w, s)).filter(|r| !r.is_empty());
    let result = match result {
        Some(r) if rare::on(Rare::Crafter) => {
            let ev = rare::with_item(rare::at(w, p), &r);
            w.rare(None, Rare::Crafter, ev).map(|ev| rare::item_of(&ev)).filter(|r| !r.is_empty())
        }
        r => r,
    };
    let Some(result) = result else {
        w.level_event(None, 1050, p, 0);
        return;
    };
    if let Some(Work::Crafter { flash, .. }) = work_of(w, p) {
        *flash = 6;
    }
    w.set(p, s.with_bool(Prop::Crafting, true), flag::CLIENTS);
    let d = super::place::orientation_front(s);
    let mut out = vec![result];
    crate::maps::finish(w, &mut out[0]);
    let made = out[0].info().name.clone();
    let made_of = out[0].clone();
    out.extend(grid.iter().filter(|s| !s.is_empty()).map(|s| recipe::left_of(s, &made_of)).filter(|s| !s.is_empty()));
    for s in out {
        let thrown = hand_out(w, p, d, s);
        if thrown && w.env.achievements {
            let c = p.center();
            let near = w.entities.find(&[c[0] - 8.5, c[1] - 8.5, c[2] - 8.5, c[0] + 8.5, c[1] + 8.5, c[2] + 8.5], |o| o.player().is_some());
            for id in near {
                w.feat(id, crate::advance::Feat::CrafterMade(made.clone()));
            }
        }
    }
    for i in 0..9 {
        if let Some(x) = w.holder_slot_mut(h, i) {
            x.shrink(1);
        }
    }
    w.block_entity_changed(p);
}

/// Pushes a stack into the container in front, or throws it out.
/// True if something was thrown out because nothing took it.
fn hand_out(w: &mut World, p: BlockPos, d: Dir, mut s: Stack) -> bool {
    let q = p.rel(d);
    if let Some(to) = w.any_holder_at(q, q.center()) {
        let crafter = matches!(to, Holder::Block(q) if w.get(q).kind() == Kind::CrafterBlock);
        if crafter || s.count > s.max_stack() {
            while !s.is_empty() {
                if !insert(w, None, to, s.with_count(1), Some(d.opposite())).is_empty() {
                    break;
                }
                s.shrink(1);
            }
        } else {
            loop {
                let before = s.count;
                s = insert(w, None, to, s, Some(d.opposite()));
                if s.is_empty() || s.count == before {
                    break;
                }
            }
        }
    }
    let left = !s.is_empty();
    if left {
        super::dispense::shoot_out(w, s, 6, d, super::dispense::muzzle(p, d, 0.7));
        w.level_event(None, 1049, p, 0);
        w.level_event(None, 2010, p, d.id() as i32);
    }
    left
}

// ---- composters ----

/// Chance in percent that an item adds a layer.
pub fn compostable(s: &Stack) -> Option<i32> {
    let n = s.info().components["minecraft:compostable"]["layers"].as_str()?;
    Some(match n.rsplit('/').next()? {
        "low" => 30,
        "low_medium" => 50,
        "medium" => 65,
        "medium_high" => 85,
        _ => 100,
    })
}

/// Adds an item. Returns whether the level rose.
pub fn compost(by: Option<&mut Entity>, w: &mut World, s: State, p: BlockPos, it: &Stack, by_hopper: bool) -> bool {
    let Some(chance) = compostable(it) else { return false };
    let level = s.val(Prop::Level);
    let mut adds = chance == 100 || level == 0 || w.random(100) < chance;
    if rare::on(Rare::Compost) {
        let ev = by.as_deref().map_or_else(rare::some, rare::about);
        let one = it.with_count(1);
        let ev = rare::with_item(Event { number: adds as i32 as f64, block: rare::at(w, p).block, ..ev }, if by_hopper { &one } else { it });
        adds = w.rare(by, Rare::Compost, ev).is_some_and(|ev| ev.number != 0.0);
    }
    if adds {
        w.set_all(p, s.with(Prop::Level, level + 1));
        w.notice(game_event::BLOCK_CHANGE, p);
        if level + 1 == 7 {
            w.schedule(p, s.block(), 20);
        }
    }
    if by_hopper {
        w.level_event(None, 1500, p, adds as i32);
    }
    adds
}

pub fn empty_composter(w: &mut World, p: BlockPos) {
    let s = w.get(p);
    w.set_all(p, s.with(Prop::Level, 0));
    w.notice(game_event::BLOCK_CHANGE, p);
}

pub fn harvest_composter(w: &mut World, p: BlockPos) {
    let mut near = |c: i32| c as f64 + 0.5 + (w.rng.next_float() as f64 - 0.5) * 0.7f32 as f64;
    let at = [near(p.x), p.y as f64 + 1.01, near(p.z)];
    w.spawn_item(at, Stack::new(item::BONE_MEAL, 1));
    empty_composter(w, p);
    w.sound(None, p, sound::BLOCK_COMPOSTER_EMPTY, 1.0, 1.0);
}

// ---- lids ----

/// Someone looks inside, or stops doing so.
pub fn watch(w: &mut World, p: BlockPos, who: i32, on: bool) {
    let s = w.get(p);
    let viewers = match w.block_entity(p).map(|e| &mut e.data) {
        Some(Data::Items(i)) => &mut i.viewers,
        Some(Data::Lid(v)) => v,
        _ => return,
    };
    let before = viewers.len();
    viewers.retain(|v| *v != who);
    if on {
        viewers.push(who);
    }
    let now = viewers.len();
    if before == now {
        return;
    }
    let (opened, closed) = (before == 0, now == 0);
    lid_changed(w, s, p, opened, closed, now as u8);
}

pub fn lid_changed(w: &mut World, s: State, p: BlockPos, opened: bool, closed: bool, now: u8) {
    use Kind::*;
    let mut noise = None;
    match s.kind() {
        ChestBlock | TrappedChestBlock | CopperChestBlock | WeatheringCopperChestBlock => {
            let copper = matches!(s.kind(), CopperChestBlock | WeatheringCopperChestBlock);
            // The left half of a double chest stays silent.
            if s.val(Prop::Type) != val::LEFT {
                let name = &s.block_info().name;
                let [open, close] = if !copper {
                    [sound::BLOCK_CHEST_OPEN, sound::BLOCK_CHEST_CLOSE]
                } else if name.contains("weathered_") {
                    [sound::BLOCK_COPPER_CHEST_WEATHERED_OPEN, sound::BLOCK_COPPER_CHEST_WEATHERED_CLOSE]
                } else if name.contains("oxidized_") {
                    [sound::BLOCK_COPPER_CHEST_OXIDIZED_OPEN, sound::BLOCK_COPPER_CHEST_OXIDIZED_CLOSE]
                } else {
                    [sound::BLOCK_COPPER_CHEST_OPEN, sound::BLOCK_COPPER_CHEST_CLOSE]
                };
                noise = Some(if opened { open } else { close });
            }
            w.event(p, s.block(), 1, now);
            if s.kind() == TrappedChestBlock {
                w.update_around(p, s.block());
                w.update_around(p.rel(Dir::Down), s.block());
            }
        }
        EnderChestBlock => {
            noise = Some(if opened { sound::BLOCK_ENDER_CHEST_OPEN } else { sound::BLOCK_ENDER_CHEST_CLOSE });
            w.event(p, s.block(), 1, now);
        }
        ShulkerBoxBlock => {
            noise = Some(if opened { sound::BLOCK_SHULKER_BOX_OPEN } else { sound::BLOCK_SHULKER_BOX_CLOSE });
            w.event(p, s.block(), 1, now);
        }
        BarrelBlock if opened || closed => {
            noise = Some(if opened { sound::BLOCK_BARREL_OPEN } else { sound::BLOCK_BARREL_CLOSE });
            w.set_all(p, s.with_bool(Prop::Open, opened));
        }
        _ => {}
    }
    if let Some(n) = noise
        && (opened || closed)
    {
        let pitch = w.rng.next_float() * 0.1 + 0.9;
        let mut at = p.center();
        if connect::is_chest(s) && s.val(Prop::Type) == val::RIGHT {
            let (x, _, z) = connect::chest_other(s).offset();
            at = [at[0] + x as f64 * 0.5, at[1], at[2] + z as f64 * 0.5];
        }
        w.sound_at(None, at, n, crate::update::Source::Blocks, 0.5, pitch);
        w.notice(if opened { game_event::CONTAINER_OPEN } else { game_event::CONTAINER_CLOSE }, p);
    }
}

/// Bounding box of the space items are sucked from, for hopper carts.
pub fn cart_mouth(e: &Entity) -> crate::geo::Aabb {
    inflate(e.aabb(), [0.25, 0.0, 0.25])
}

// ---- campfires and shelves ----

/// A shovel or water puts the fire out: what lies on it falls off.
pub fn spill_campfire(w: &mut World, p: BlockPos) {
    let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) else { return };
    let all = i.slots.iter_mut().map(Stack::take).collect::<Vec<_>>();
    for s in all {
        w.scatter(p, s);
    }
    w.show_block_entity(p);
    w.block_entity_changed(p);
}

/// Puts one item on the campfire. Returns whether it cooks there and found room.
pub fn campfire_put(w: &mut World, p: BlockPos, stack: Stack) -> bool {
    let Some(c) = recipe::cooked(Oven::Campfire, &stack) else { return false };
    let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) else { return false };
    let Some(n) = i.slots.iter().position(Stack::is_empty) else { return false };
    let long = begins(w, p, "campfire", &stack, c.time);
    let Some(i) = w.block_entity(p).and_then(|e| e.data.items_mut()) else { return false };
    let Work::Campfire { done, total } = &mut i.work else { return false };
    (done[n], total[n]) = (0, long);
    i.slots[n] = stack;
    w.show_block_entity(p);
    w.block_entity_changed(p);
    w.notice(game_event::BLOCK_CHANGE, p);
    true
}

/// A book went into or came out of a chiseled bookshelf.
pub fn shelf_changed(w: &mut World, p: BlockPos, slot: usize) {
    if let Some(Work::Book { page }) = work_of(w, p) {
        *page = slot as i32;
    }
    w.holder_changed(Holder::Block(p));
    w.notice(game_event::BLOCK_CHANGE, p);
}
