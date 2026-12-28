//! Screens with item slots: chests, furnaces, crafting tables, and the player's own inventory.
//!
//! While a menu is worked on it is taken out of its player, so that the player and the world stay usable.

use crate::advance::Feat;
use crate::blocks::container::{self, Holder};
use crate::block_entity::{Data, Work};
use crate::enchant;
use crate::entity::Entity;
use crate::entity::living::Gear;
use crate::inventory::MAIN;
use crate::item::{Stack, Value};
use crate::pos::{BlockPos, Dir, PosExt};
use crate::recipe;
use crate::world::World;
use vs_data::ids::{BlockTag, ItemTag, Kind, Prop, component, item, menu as id, play_in, play_out, sound};
use vs_math::random::{LegacyRandom, RandomSource};
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Result, Writer};

/// Where the items of a slot live.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slot {
    /// In the player's inventory.
    Inv(u8),
    /// In a block or cart.
    Held(Holder, u16),
    /// In the menu itself: crafting grids, anvils.
    Own(u8),
    /// The result of what is in the menu. Taking it uses up the ingredients.
    Out(u8),
    Ender(u8),
    /// Only a picture, or a button.
    Shown(u8),
}

/// Screens of this server's own, made of a chest without items.
#[derive(Clone, Debug)]
pub enum Board {
    Trade(crate::trading::Seat),
    /// What a shop sells. Finished offers count at once.
    Shelf(Vec<crate::shops::Deal>),
}

#[derive(Clone, Debug)]
pub struct Menu {
    /// Number of the open screen. Zero for the player's own inventory.
    pub id: u8,
    /// One of `ids::menu`, or `OWN`.
    pub kind: u8,
    pub slots: Vec<Slot>,
    pub(crate) own: Vec<Stack>,
    carried: Stack,
    state: i32,
    /// What the client believes. `None` if unknown.
    remote: Vec<Option<Stack>>,
    remote_carried: Option<Stack>,
    data: Vec<i32>,
    drag: Drag,
    /// The block the menu belongs to.
    pub at: Option<BlockPos>,
    /// Villager the player trades with.
    pub with: Option<i32>,
    choice: i32,
    name: Option<String>,
    cost: i32,
    used: i32,
    renames: bool,
    /// Which item was chosen in the bundle of which slot.
    chosen: Option<(usize, usize)>,
    pub board: Option<Board>,
    /// To be closed.
    over: bool,
    /// Which offers of a shop the client believes in.
    stock: Vec<i32>,
}

#[derive(Clone, Debug, Default)]
struct Drag {
    step: u8,
    kind: u8,
    slots: Vec<usize>,
}

pub const OWN: u8 = 255;
/// Not a menu of its own for clients: animals have a packet instead.
pub const MOUNT: u8 = 254;

/// What kind of slot, by which rules items may enter it.
struct Ctx<'a> {
    m: &'a mut Menu,
    e: &'a mut Entity,
    w: &'a mut World,
}

fn inventory_slots() -> impl Iterator<Item = Slot> {
    (9..36).chain(0..9).map(Slot::Inv)
}

impl Menu {
    /// The client no longer knows what the slots hold, so all of them are sent again.
    pub(crate) fn forget(&mut self) {
        self.remote.iter_mut().for_each(|r| *r = None);
        self.remote_carried = None;
    }

    pub(crate) fn carried_mut(&mut self) -> &mut Stack {
        &mut self.carried
    }

    fn new(kind: u8, slots: Vec<Slot>, own: usize) -> Self {
        Self {
            id: 0,
            kind,
            remote: vec![None; slots.len()],
            slots,
            own: vec![Stack::EMPTY; own],
            carried: Stack::EMPTY,
            state: 0,
            remote_carried: None,
            data: Vec::new(),
            drag: Drag::default(),
            at: None,
            with: None,
            choice: -1,
            name: None,
            cost: 0,
            used: 0,
            renames: false,
            chosen: None,
            board: None,
            over: false,
            stock: Vec::new(),
        }
    }

    pub fn inventory() -> Self {
        let mut s = vec![Slot::Out(4)];
        s.extend((0..4).map(Slot::Own));
        s.extend([39, 38, 37, 36].map(Slot::Inv));
        s.extend(inventory_slots());
        s.push(Slot::Inv(40));
        Self::new(OWN, s, 5)
    }

    /// Menus around blocks that hold no items themselves.
    fn table(kind: u8) -> Self {
        let (inputs, out) = match kind {
            id::CRAFTING => (9, true),
            id::SMITHING | id::LOOM => (3, true),
            id::ANVIL | id::GRINDSTONE | id::CARTOGRAPHY_TABLE => (2, true),
            id::STONECUTTER => (1, true),
            id::BEACON => (1, false),
            _ => (2, false),
        };
        let mut s: Vec<Slot> = (0..inputs).map(Slot::Own).collect();
        if out {
            let at = if kind == id::CRAFTING { 0 } else { inputs as usize };
            s.insert(at, Slot::Out(inputs));
        }
        s.extend(inventory_slots());
        Self::new(kind, s, inputs as usize + out as usize)
    }

    fn holding(kind: u8, h: Holder, n: usize) -> Self {
        let mut s: Vec<Slot> = (0..n as u16).map(|i| Slot::Held(h, i)).collect();
        if kind != id::LECTERN {
            s.extend(inventory_slots());
        }
        if kind == id::CRAFTER_3X3 {
            s.push(Slot::Out(0));
        }
        Self::new(kind, s, (kind == id::CRAFTER_3X3) as usize)
    }

    /// Slots before the player's inventory.
    fn first(&self) -> usize {
        self.slots.iter().position(|s| matches!(s, Slot::Inv(_))).unwrap_or(self.slots.len())
    }

    /// The crafting grid with its width.
    fn grid(&self) -> Option<(usize, usize)> {
        match self.kind {
            OWN => Some((2, 4)),
            id::CRAFTING => Some((3, 9)),
            _ => None,
        }
    }

    fn out(&self) -> usize {
        self.own.len() - 1
    }
}

impl Ctx<'_> {
    fn get(&self, i: usize) -> &Stack {
        static NOTHING: Stack = Stack::EMPTY;
        match self.m.slots[i] {
            Slot::Inv(n) => self.e.player().map_or(&NOTHING, |p| &p.inv.slots[n as usize]),
            Slot::Ender(n) => self.e.player().map_or(&NOTHING, |p| &p.ender[n as usize]),
            Slot::Own(n) | Slot::Out(n) | Slot::Shown(n) => &self.m.own[n as usize],
            Slot::Held(h, n) => self.w.holder_slot(h, n as usize),
        }
    }

    /// `Slot.set`, followed by everything that depends on the slot.
    fn set(&mut self, i: usize, s: Stack) {
        match self.m.slots[i] {
            Slot::Inv(n) => self.e.p().inv.slots[n as usize] = s,
            Slot::Ender(n) => self.e.p().ender[n as usize] = s,
            Slot::Own(n) | Slot::Out(n) | Slot::Shown(n) => self.m.own[n as usize] = s,
            Slot::Held(h, n) => self.w.set_holder_slot(h, n as usize, s),
        }
        self.changed(i);
    }

    fn changed(&mut self, i: usize) {
        match self.m.slots[i] {
            Slot::Held(h, _) => {
                self.w.holder_changed(h);
                if self.m.kind == id::CRAFTER_3X3 {
                    self.update();
                }
            }
            Slot::Own(_) => self.update(),
            _ => {}
        }
    }

    /// Changes the size of a stack in place.
    fn resize(&mut self, i: usize, by: i32) {
        let mut s = self.get(i).clone();
        s.count += by;
        self.set(i, if s.count <= 0 { Stack::EMPTY } else { s });
    }

    fn limit(&self, i: usize, s: &Stack) -> i32 {
        let one = match self.m.slots[i] {
            Slot::Inv(36..=39) => true,
            Slot::Held(..) => {
                self.m.kind == MOUNT && i < 2
                    || self.m.kind == id::BREWING_STAND && i < 3
                    || matches!(self.m.kind, id::FURNACE | id::SMOKER | id::BLAST_FURNACE) && i == 1 && s.is(item::BUCKET)
            }
            Slot::Own(0) => matches!(self.m.kind, id::ENCHANTMENT | id::BEACON),
            _ => false,
        };
        if one { 1 } else { s.max_stack() }
    }

    fn may_place(&self, i: usize, s: &Stack) -> bool {
        match self.m.slots[i] {
            Slot::Inv(n @ 36..=39) => gear_of(s) == Some([Gear::Feet, Gear::Legs, Gear::Chest, Gear::Head][n as usize - 36]),
            Slot::Inv(_) | Slot::Ender(_) => true,
            Slot::Out(_) | Slot::Shown(_) => false,
            Slot::Held(h, n) => match self.m.kind {
                id::FURNACE | id::SMOKER | id::BLAST_FURNACE => match n {
                    0 => true,
                    1 => container::is_fuel(s) || s.is(item::BUCKET),
                    _ => false,
                },
                id::BREWING_STAND => match n {
                    0..=2 => recipe::is_bottle(s),
                    3 => recipe::brews_with(s.item),
                    _ => s.is(item::BLAZE_POWDER),
                },
                id::SHULKER_BOX => container::fits_inside(s),
                MOUNT if n < 2 => {
                    let Holder::Mount(id) = h else { return false };
                    let want = if n == 0 { Gear::Saddle } else { Gear::Body };
                    self.w.entities.get(id).is_some_and(|t| crate::entity::mob::worn_at(t, s) == Some(want))
                }
                id::CRAFTER_3X3 => !crafter_off(self.w, h, n as usize),
                _ => true,
            },
            Slot::Own(n) => match self.m.kind {
                id::GRINDSTONE => s.max_damage() > 0 || !enchant::on(s).is_empty(),
                id::ENCHANTMENT => n == 0 || s.is(item::LAPIS_LAZULI),
                id::BEACON => s.tag(ItemTag::BeaconPaymentItems),
                id::SMITHING => recipe::can_forge(n as usize, s),
                id::LOOM => match n {
                    0 => s.tag(ItemTag::Banners),
                    1 => dye_of(s).is_some(),
                    _ => pattern_item(s),
                },
                id::CARTOGRAPHY_TABLE => {
                    if n == 0 { crate::maps::number(s).is_some() } else { [item::PAPER, item::MAP, item::GLASS_PANE].iter().any(|i| s.is(*i)) }
                }
                _ => true,
            },
        }
    }

    fn may_pick_up(&self, i: usize) -> bool {
        match self.m.slots[i] {
            Slot::Inv(36..=39) | Slot::Held(Holder::Mount(_), 0..2) => {
                self.e.creative() || self.get(i).enchantment(Some(crate::entity::living::ENCHANTS.binding)) == 0
            }
            Slot::Out(_) if self.m.kind == id::ANVIL => {
                let level = self.e.player().map_or(0, |p| p.xp_level);
                (self.e.creative() || level >= self.m.cost) && self.m.cost > 0
            }
            Slot::Shown(_) => false,
            // Somebody else may have bought it since.
            Slot::Out(_) if self.m.kind == id::MERCHANT && self.m.at.is_some() => {
                self.m.at.is_some_and(|p| crate::shops::result(self.w, p, self.m.choice, &self.m.own) == *self.get(i))
            }
            Slot::Out(_) => self.m.kind != id::CRAFTER_3X3,
            _ => true,
        }
    }

    /// `Slot.tryRemove` without the consequences.
    fn try_remove(&mut self, i: usize, n: i32, most: i32) -> Option<Stack> {
        if !self.may_pick_up(i) {
            return None;
        }
        let s = self.get(i).clone();
        if most < s.count && !self.may_place(i, &s) {
            return None;
        }
        let out = matches!(self.m.slots[i], Slot::Out(_));
        let mut taken = if out { s.clone() } else { s.with_count(n.min(most).min(s.count)) };
        if taken.is_empty() {
            return None;
        }
        if out {
            let o = self.m.out();
            self.m.own[o] = Stack::EMPTY;
            crate::maps::finish(self.w, &mut taken);
        } else {
            self.resize(i, -taken.count);
        }
        Some(taken)
    }

    fn safe_take(&mut self, i: usize, n: i32, most: i32) -> Stack {
        let Some(s) = self.try_remove(i, n, most) else { return Stack::EMPTY };
        self.took(i, &s);
        s
    }

    /// `Slot.safeInsert`. What did not fit stays in `s`.
    fn safe_insert(&mut self, i: usize, s: &mut Stack, n: i32) {
        if s.is_empty() || !self.may_place(i, s) {
            return;
        }
        let now = self.get(i).clone();
        let n = n.min(s.count).min(self.limit(i, s) - now.count);
        if n <= 0 || !now.is_empty() && !now.same(s) {
            return;
        }
        let new = s.with_count(now.count + n);
        s.shrink(n);
        self.set(i, new);
    }

    /// `moveItemStackTo`.
    fn move_to(&mut self, s: &mut Stack, from: usize, to: usize, backwards: bool) -> bool {
        let order = |k: usize| if backwards { to - 1 - k } else { from + k };
        let mut any = false;
        if s.max_stack() > 1 {
            for i in (0..to - from).map(order) {
                if s.is_empty() {
                    break;
                }
                let t = self.get(i);
                if t.is_empty() || !t.same(s) {
                    continue;
                }
                let n = s.count.min(self.limit(i, t) - t.count);
                if n > 0 {
                    s.shrink(n);
                    self.resize(i, n);
                    any = true;
                }
            }
        }
        if !s.is_empty() {
            let free = (0..to - from).map(order).find(|i| self.get(*i).is_empty() && self.may_place(*i, s));
            if let Some(i) = free {
                let n = self.limit(i, s).min(s.count);
                let part = s.split(n);
                self.set(i, part);
                any = true;
            }
        }
        any
    }

    /// Which slots a shift-click moves an item to, in the order in which they are tried. `None` ends the
    /// attempt.
    fn quick_targets(&self, i: usize, s: &Stack) -> Option<(usize, usize, bool)> {
        let first = self.m.first();
        let (main, bar, end) = (first, first + 27, first + 36);
        let swap = if i < bar { (bar, end, false) } else { (main, bar, false) };
        Some(match self.m.kind {
            OWN => {
                let gear = gear_of(s);
                let armor = gear.filter(|g| Gear::ARMOR.contains(g)).map(|g| 8 - (g as usize - Gear::Feet as usize));
                match i {
                    0 => (9, 45, true),
                    1..=8 => (9, 45, false),
                    _ if armor.is_some_and(|a| self.get(a).is_empty()) => (armor?, armor? + 1, false),
                    _ if gear == Some(Gear::OffHand) && self.get(45).is_empty() => (45, 46, false),
                    9..=35 => (36, 45, false),
                    36..=44 => (9, 36, false),
                    _ => (9, 45, false),
                }
            }
            id::CRAFTING if i == 0 => (main, end, true),
            id::FURNACE | id::SMOKER | id::BLAST_FURNACE => match i {
                2 => (main, end, true),
                0 | 1 => (main, end, false),
                _ if recipe::can_smelt(oven_kind(self.m.kind), s.item) => (0, 1, false),
                _ if container::is_fuel(s) => (1, 2, false),
                _ => swap,
            },
            id::BREWING_STAND => match i {
                0..=4 => (main, end, true),
                _ if s.is(item::BLAZE_POWDER) => (4, 5, false),
                _ if recipe::brews_with(s.item) => (3, 4, false),
                _ if recipe::is_bottle(s) => (0, 3, false),
                _ => swap,
            },
            id::BEACON => match i {
                0 => (main, end, true),
                _ if self.get(0).is_empty() && s.count == 1 && self.may_place(0, s) => (0, 1, false),
                _ => swap,
            },
            id::STONECUTTER => match i {
                1 => (main, end, true),
                0 => (main, end, false),
                _ if !recipe::cut(s.item).is_empty() => (0, 1, false),
                _ => swap,
            },
            id::GRINDSTONE => match i {
                2 => (main, end, true),
                0 | 1 => (main, end, false),
                _ if !self.get(0).is_empty() && !self.get(1).is_empty() => swap,
                _ => (0, 2, false),
            },
            id::SMITHING => match i {
                3 => (main, end, true),
                0..=2 => (main, end, false),
                _ if (0..3).any(|n| recipe::can_forge(n, s) && self.get(n).is_empty()) => (0, 3, false),
                _ => swap,
            },
            id::ANVIL => match i {
                2 => (main, end, true),
                0 | 1 => (main, end, false),
                _ => (0, 2, false),
            },
            id::CARTOGRAPHY_TABLE | id::LOOM => {
                let out = first - 1;
                match i {
                    _ if i == out => (main, end, true),
                    _ if i < out => (main, end, false),
                    _ => match (0..out).find(|n| self.may_place(*n, s)) {
                        Some(n) => (n, n + 1, false),
                        None => swap,
                    },
                }
            }
            id::ENCHANTMENT => match i {
                0 | 1 => (main, end, true),
                _ if s.is(item::LAPIS_LAZULI) => (1, 2, true),
                _ if self.get(0).is_empty() => (0, 1, false),
                _ => return None,
            },
            id::LECTERN => return None,
            MOUNT if i < first => (first, end, true),
            MOUNT => match [1, 0].into_iter().find(|n| self.may_place(*n, s) && self.get(*n).is_empty()) {
                Some(n) => (n, n + 1, false),
                None if first == 2 => swap,
                None => (2, first, false),
            },
            id::MERCHANT => match i {
                2 => (main, end, true),
                0 | 1 => (main, end, false),
                _ => swap,
            },
            _ if matches!(self.m.board, Some(Board::Trade(_))) && i >= first => (first - crate::trading::SIDE, first, false),
            _ if i < first => (main, end, true),
            _ => (0, first, false),
        })
    }

    /// `quickMoveStack`: returns whether anything moved.
    fn quick_move(&mut self, i: usize) -> bool {
        let before = self.get(i).clone();
        if before.is_empty() {
            return false;
        }
        let Some((from, to, back)) = self.quick_targets(i, &before) else { return false };
        let mut s = before.clone();
        let out = matches!(self.m.slots[i], Slot::Out(_));
        if out {
            crate::maps::finish(self.w, &mut s);
        }
        // The moved items must not merge with those still in the slot.
        let mut moved = self.move_to(&mut s, from, to, back);
        if !moved && matches!(self.m.kind, id::CRAFTING | MOUNT) && i >= self.m.first() {
            let bar = self.m.first() + 27;
            moved = if i < bar { self.move_to(&mut s, bar, bar + 9, false) } else { self.move_to(&mut s, bar - 27, bar, false) };
        }
        if !moved {
            return false;
        }
        if out {
            let o = self.m.out();
            self.m.own[o] = Stack::EMPTY;
            self.took(i, &before);
            if !s.is_empty() {
                self.e.drop_stack(self.w, s, false, false);
            }
        } else {
            self.set(i, s);
            self.took(i, &before);
        }
        true
    }

    /// `Slot.onTake`: what using a result costs.
    fn took(&mut self, i: usize, what: &Stack) {
        if !matches!(self.m.slots[i], Slot::Out(_)) {
            if matches!(self.m.slots[i], Slot::Held(_, 0..3)) && self.m.kind == id::BREWING_STAND && what.potion().is_some() {
                self.w.feat(self.e.id, Feat::Brewed);
            }
            if let (Slot::Held(Holder::Block(p), 2), id::FURNACE | id::SMOKER | id::BLAST_FURNACE) = (self.m.slots[i], self.m.kind)
                && let Some(Work::Oven(o)) = container::work_of(self.w, p)
            {
                let earned = std::mem::take(&mut o.earned);
                container::pay(self.w, self.e.pos, &earned);
            }
            return;
        }
        let at = self.m.at;
        match self.m.kind {
            OWN | id::CRAFTING => {
                let Some((wide, n)) = self.m.grid() else { return };
                let grid = self.m.own[..n].to_vec();
                crate::book::made(self.e, &grid, wide);
                let parts: Vec<u16> = grid.iter().filter(|s| !s.is_empty()).map(|s| s.item).collect();
                self.w.feat(self.e.id, Feat::Crafted(what.info().name.clone(), parts));
                for c in 0..n {
                    let left = recipe::left_of(&self.m.own[c], &what);
                    let had = !self.m.own[c].is_empty();
                    self.m.own[c].shrink(1);
                    if !had || left.is_empty() {
                        continue;
                    }
                    if self.m.own[c].is_empty() {
                        self.m.own[c] = left
                    } else if self.m.own[c].same(&left) {
                        self.m.own[c].count += 1
                    } else { self.e.give(self.w, left) }
                }
            }
            id::STONECUTTER => {
                self.m.own[0].shrink(1);
                if let Some(p) = at {
                    self.w.sound(None, p, sound::UI_STONECUTTER_TAKE_RESULT, 1.0, 1.0);
                }
            }
            id::SMITHING => {
                let name = format!("{}_smithing_trim", self.m.own[0].info().name);
                self.w.feat(self.e.id, Feat::Crafted(name, Vec::new()));
                (0..3).for_each(|n| self.m.own[n].shrink(1));
                if let Some(p) = at {
                    self.w.level_event(None, 1044, p, 0);
                }
            }
            id::CARTOGRAPHY_TABLE | id::LOOM => {
                (0..2).for_each(|n| self.m.own[n].shrink(1));
                if let Some(p) = at {
                    let s = if self.m.kind == id::LOOM { sound::UI_LOOM_TAKE_RESULT } else { sound::UI_CARTOGRAPHY_TABLE_TAKE_RESULT };
                    self.w.sound(None, p, s, 1.0, 1.0);
                }
            }
            id::GRINDSTONE => {
                let sum = enchant::worth(&self.m.own[0]) + enchant::worth(&self.m.own[1]);
                if sum > 0 {
                    let half = (sum as f64 / 2.0).ceil() as i32;
                    let n = half + self.w.random(half);
                    let at = at.map_or(self.e.pos, |p| p.center());
                    self.w.spawn_experience(at, n);
                }
                if let Some(p) = at {
                    self.w.level_event(None, 1042, p, 0);
                }
                self.m.own[0] = Stack::EMPTY;
                self.m.own[1] = Stack::EMPTY;
            }
            id::ANVIL => self.took_from_anvil(),
            id::MERCHANT if at.is_some() => {
                if let Some(p) = at {
                    crate::shops::sold(self.e, self.w, p, self.m.choice, &mut self.m.own);
                    self.tell_stock();
                }
            }
            id::MERCHANT => crate::entity::mob::traded(self.e, self.w, self.m.with, self.m.choice, &mut self.m.own),
            _ => {}
        }
        self.update();
    }

    fn took_from_anvil(&mut self) {
        let creative = self.e.creative();
        if !creative {
            let cost = self.m.cost;
            self.e.add_levels(self.w, -cost);
        }
        if self.m.used > 0 {
            self.m.own[1].shrink(self.m.used);
        } else if !self.m.renames {
            self.m.own[1] = Stack::EMPTY;
        }
        self.m.own[0] = Stack::EMPTY;
        self.m.cost = 0;
        let Some(p) = self.m.at else { return };
        let s = self.w.get(p);
        if !creative && s.tag(BlockTag::Anvil) && self.e.rng.next_float() < 0.12 {
            match crate::entity::falling::worn_anvil(s) {
                Some(n) => {
                    self.w.set(p, n, crate::update::flag::CLIENTS);
                    self.w.level_event(None, 1030, p, 0);
                }
                None => {
                    self.w.remove(p, false);
                    self.w.level_event(None, 1029, p, 0);
                }
            }
        } else {
            self.w.level_event(None, 1030, p, 0);
        }
    }

    /// Works out the result of what lies in the menu.
    fn update(&mut self) {
        let m = &mut *self.m;
        let out = match m.kind {
            OWN | id::CRAFTING => {
                let Some((width, n)) = m.grid() else { return };
                let grid = &m.own[..n];
                let known = |p: &crate::player::Player| crate::book::knows(&p.book, grid, width) || recipe::special(grid, width).is_some();
                let may = !self.w.env.rules.limited_crafting || self.e.player().is_some_and(known);
                recipe::crafted(grid, width).filter(|_| may).and_then(|s| crate::maps::grown(self.w, s)).unwrap_or_default()
            }
            id::CRAFTER_3X3 => {
                let grid: Vec<Stack> = (0..9).map(|i| self.get(i).clone()).collect();
                let s = recipe::crafted(&grid, 3).and_then(|s| crate::maps::grown(self.w, s)).unwrap_or_default();
                self.m.own[0] = s;
                return;
            }
            id::STONECUTTER => {
                let list = if m.own[0].is_empty() { &[] } else { recipe::cut(m.own[0].item) };
                // A different ingredient starts with nothing chosen.
                if m.used != m.own[0].item as i32 {
                    m.used = m.own[0].item as i32;
                    m.choice = -1;
                }
                list.get(m.choice as usize).cloned().unwrap_or_default()
            }
            id::SMITHING => recipe::forged(&m.own[0], &m.own[1], &m.own[2]).unwrap_or_default(),
            id::GRINDSTONE => enchant::ground(&m.own[0], &m.own[1]),
            id::ANVIL => self.anvil(),
            id::ENCHANTMENT => return self.offers(),
            id::LOOM => loom(&m.own, m.choice),
            id::CARTOGRAPHY_TABLE => {
                crate::maps::drawn(self.w, &m.own[0], &m.own[1])
            }
            id::MERCHANT if m.at.is_some() => m.at.map_or(Stack::EMPTY, |p| crate::shops::result(self.w, p, m.choice, &m.own)),
            id::MERCHANT => crate::entity::mob::offer_result(self.w, m.with, m.choice, &m.own),
            _ => return,
        };
        let o = self.m.out();
        self.m.own[o] = out;
    }

    /// `AnvilMenu.createResult`.
    fn anvil(&mut self) -> Stack {
        let creative = self.e.creative();
        let m = &mut *self.m;
        let (input, addition) = (m.own[0].clone(), m.own[1].clone());
        (m.renames, m.cost, m.used) = (false, 0, 0);
        if input.is_empty() {
            return Stack::EMPTY;
        }
        let mut out = input.clone();
        let mut list = enchant::on(&out).to_vec();
        let tax = enchant::repair_cost(&input) as i64 + enchant::repair_cost(&addition) as i64;
        let mut price = 0;
        if !addition.is_empty() {
            let book = addition.is(item::ENCHANTED_BOOK);
            let max = out.max_damage();
            if max > 0 && enchant::repairs(&input, &addition) {
                let mut by = out.damage().min(max / 4);
                if by <= 0 {
                    return Stack::EMPTY;
                }
                let mut n = 0;
                while by > 0 && n < addition.count {
                    out.set_damage(out.damage() - by);
                    price += 1;
                    by = out.damage().min(max / 4);
                    n += 1;
                }
                m.used = n;
            } else {
                if !book && (out.item != addition.item || max == 0) {
                    return Stack::EMPTY;
                }
                if max > 0 && !book {
                    let left = (max - input.damage()) + (max - addition.damage()) + max * 12 / 100;
                    let d = (max - left).max(0);
                    if d < out.damage() {
                        out.set_damage(d);
                        price += 2;
                    }
                }
                let (mut good, mut bad) = (false, false);
                for (e, level) in enchant::on(&addition) {
                    let now = list.iter().find(|x| x.0 == *e).map_or(0, |x| x.1);
                    let level = if now == *level { level + 1 } else { now.max(*level) };
                    let mut fits = creative || input.is(item::ENCHANTED_BOOK) || enchant::fits(*e, &input);
                    for o in list.iter().filter(|o| o.0 != *e) {
                        if !enchant::compatible(*e, o.0) {
                            fits = false;
                            price += 1;
                        }
                    }
                    if !fits {
                        bad = true;
                        continue;
                    }
                    good = true;
                    let Some(info) = enchant::get(*e) else { continue };
                    let level = level.min(info.most);
                    match list.iter_mut().find(|x| x.0 == *e) {
                        Some(x) => x.1 = level,
                        None => list.push((*e, level)),
                    }
                    price += level * if book { (info.anvil_cost / 2).max(1) } else { info.anvil_cost };
                    if input.count > 1 {
                        price = 40;
                    }
                }
                if bad && !good {
                    return Stack::EMPTY;
                }
            }
        }
        let mut naming = 0;
        match m.name.as_deref().filter(|n| !n.trim().is_empty()) {
            Some(n) => {
                if input.custom_name().as_ref().and_then(Nbt::as_str) != Some(n) && !(input.custom_name().is_none() && plain_name(&input) == n) {
                    naming = 1;
                    out.set_name(Some(&Nbt::from(n)));
                }
            }
            None if m.name.is_some() && input.custom_name().is_some() => {
                naming = 1;
                out.set_name(None);
            }
            None => {}
        }
        price += naming;
        if price <= 0 {
            return Stack::EMPTY;
        }
        m.cost = (tax + price as i64).clamp(0, i32::MAX as i64) as i32;
        m.renames = naming == price;
        if m.renames && m.cost >= 40 {
            m.cost = 39;
        }
        if m.cost >= 40 && !creative {
            return Stack::EMPTY;
        }
        let mut base = enchant::repair_cost(&input).max(enchant::repair_cost(&addition));
        if !m.renames {
            base = enchant::dearer(base);
        }
        enchant::set_repair_cost(&mut out, base);
        enchant::put(&mut out, list);
        out
    }

    /// What an enchanting table offers. Data: three costs, the seed, three ids and three levels as hints.
    fn offers(&mut self) {
        let seed = self.e.p().enchant_seed;
        let s = self.m.own[0].clone();
        let mut d = vec![0, 0, 0, seed & -16, -1, -1, -1, -1, -1, -1];
        if let (true, Some(p)) = (enchant::enchantable(&s), self.m.at) {
            let shelves = shelves_around(self.w, p);
            let mut r = LegacyRandom::new(seed as i64);
            for i in 0..3 {
                let c = enchant::table_cost(&mut r, i, shelves, &s);
                d[i as usize] = if c < i + 1 { 0 } else { c };
            }
            for i in 0..3 {
                if d[i] > 0 {
                    let (list, mut r) = enchant::table_offer(seed, i as i32, &s, d[i]);
                    if !list.is_empty() {
                        let e = list[r.next_int_bounded(list.len() as i32) as usize];
                        (d[4 + i], d[7 + i]) = (e.0 as i32, e.1);
                    }
                }
            }
        }
        self.m.data = d;
    }

    // ---- clicks ----

    fn click(&mut self, i: i32, button: u8, input: i32) {
        let n = self.m.slots.len();
        let valid = i == -999 || (0..n as i32).contains(&i);
        if !valid && i != -1 {
            return;
        }
        let slot = i as usize;
        if i >= 0 && self.pressed(slot, button, input) {
            self.m.drag = Drag::default();
            return;
        }
        const DRAG: i32 = 5;
        if input == DRAG {
            return self.drag(i, button);
        }
        if self.m.drag.step != 0 {
            self.m.drag = Drag::default();
            return;
        }
        match input {
            0 | 1 if button <= 1 => {
                if i == -999 {
                    let n = if button == 0 { self.m.carried.count } else { 1 };
                    let s = self.m.carried.split(n);
                    self.e.drop_stack(self.w, s, false, true);
                } else if i < 0 {
                } else if input == 1 {
                    if !self.may_pick_up(slot) {
                        return;
                    }
                    let kind = self.get(slot).item;
                    while self.quick_move(slot) && self.get(slot).is(kind) {}
                } else {
                    self.pick_up(slot, button == 0);
                }
            }
            2 if (button < 9 || button == 40) && i >= 0 => self.swap(slot, button as usize),
            3 if self.e.creative() && self.m.carried.is_empty() && i >= 0 => {
                let s = self.get(slot);
                self.m.carried = s.with_count(if s.is_empty() { 0 } else { s.max_stack() });
            }
            4 if self.m.carried.is_empty() && i >= 0 => {
                let kind = self.get(slot).item;
                loop {
                    let n = if button == 0 { 1 } else { self.get(slot).count };
                    let s = self.safe_take(slot, n, i32::MAX);
                    let empty = s.is_empty();
                    self.e.drop_stack(self.w, s, false, true);
                    if button == 0 || empty || !self.get(slot).is(kind) {
                        break;
                    }
                }
            }
            6 if i >= 0 => self.gather(slot, button == 0),
            _ => {}
        }
    }

    /// The slots that are sorted together: the main part of the inventory without the hotbar, or a whole chest.
    fn part(&self, i: usize) -> Option<Vec<usize>> {
        let chest = |s: &Slot| match s {
            Slot::Held(..) => matches!(self.m.kind, id::GENERIC_9X1..=id::GENERIC_9X6 | id::SHULKER_BOX),
            Slot::Ender(_) => true,
            _ => false,
        };
        let bag = |s: &Slot| matches!(s, Slot::Inv(9..=35));
        let s = self.m.slots.get(i)?;
        let part: &dyn Fn(&Slot) -> bool = if chest(s) { &chest } else if bag(s) { &bag } else { return None };
        Some((0..self.m.slots.len()).filter(|i| part(&self.m.slots[*i])).collect())
    }

    fn sort(&mut self, i: usize) {
        let Some(slots) = self.part(i) else { return };
        let mut all: Vec<Stack> = Vec::new();
        for s in slots.iter().map(|i| self.get(*i)).filter(|s| !s.is_empty()) {
            let mut s = s.clone();
            for o in all.iter_mut() {
                if s.count > 0 && o.count < o.max_stack() && o.same(&s) {
                    let n = (o.max_stack() - o.count).min(s.count);
                    o.count += n;
                    s.count -= n;
                }
            }
            if s.count > 0 {
                all.push(s);
            }
        }
        // The numbers of items follow the game's own list, which keeps families together. Equal ones keep their order.
        all.sort_by_key(|s| (s.item, -s.count));
        all.resize(slots.len(), Stack::EMPTY);
        for (i, s) in slots.into_iter().zip(all) {
            if *self.get(i) != s {
                self.set(i, s);
            }
        }
    }

    /// Moves everything from the main inventory that the chest has some of, as shift-clicks would. The hotbar stays.
    /// Only equal items count, so an enchanted tool does not follow a plain one.
    fn stow(&mut self) {
        let Some(chest) = self.part(0) else { return };
        let first = self.m.first();
        let known: Vec<Stack> = chest.iter().map(|i| self.get(*i)).filter(|s| !s.is_empty()).cloned().collect();
        for i in first..first + 27 {
            if known.iter().any(|k| k.same(self.get(i))) {
                // Each move fills at most one free slot.
                while self.quick_move(i) {}
            }
        }
    }

    /// `tryItemClickBehaviourOverride`: clicks with or on a bundle. Returns whether that was all.
    fn use_bundle(&mut self, i: usize, all: bool) -> bool {
        use crate::bundle::{self, is_bundle};
        let mut here = self.get(i).clone();
        let mut carried = self.m.carried.clone();
        let chosen = self.m.chosen.take().filter(|c| c.0 == i).map(|c| c.1);
        if is_bundle(&carried) && all != here.is_empty() {
            let mut l = bundle::items(&carried).to_vec();
            if all {
                let most = if bundle::fits(&here) { bundle::room(&l, &here) } else { 0 };
                let mut s = if most > 0 { self.safe_take(i, here.count, most) } else { Stack::EMPTY };
                self.insert_sound(bundle::insert(&mut l, &mut s) > 0);
            } else if !l.is_empty() {
                let mut s = l.remove(0);
                let n = s.count;
                self.safe_insert(i, &mut s, n);
                if s.is_empty() { self.remove_sound() } else { _ = bundle::insert(&mut l, &mut s) }
            }
            bundle::fill(&mut carried, l);
            self.m.carried = carried;
            self.changed(i);
            return true;
        }
        if !is_bundle(&here) || all == carried.is_empty() {
            return false;
        }
        let mut l = bundle::items(&here).to_vec();
        let may = self.may_pick_up(i) && self.may_place(i, &here);
        if all {
            let done = may && bundle::insert(&mut l, &mut carried) > 0;
            self.insert_sound(done);
        } else if may && !l.is_empty() {
            carried = l.remove(chosen.filter(|c| *c < l.len()).unwrap_or(0));
            self.remove_sound();
        }
        if may {
            bundle::fill(&mut here, l);
            self.set(i, here);
        }
        self.m.carried = carried;
        self.changed(i);
        true
    }

    fn insert_sound(&mut self, good: bool) {
        let pitch = 0.8 + self.w.rng.next_float() * 0.4;
        let (s, volume, pitch) = if good { (sound::ITEM_BUNDLE_INSERT, 0.8, pitch) } else { (sound::ITEM_BUNDLE_INSERT_FAIL, 1.0, 1.0) };
        self.e.sound(self.w, s, volume, pitch);
    }

    fn remove_sound(&mut self) {
        let pitch = 0.8 + self.w.rng.next_float() * 0.4;
        self.e.sound(self.w, sound::ITEM_BUNDLE_REMOVE_ONE, 0.8, pitch);
    }

    fn pick_up(&mut self, i: usize, all: bool) {
        if self.use_bundle(i, all) {
            return;
        }
        let here = self.get(i).clone();
        let mut carried = self.m.carried.take();
        if here.is_empty() {
            let n = if all { carried.count } else { 1 };
            self.safe_insert(i, &mut carried, n);
        } else if self.may_pick_up(i) {
            if carried.is_empty() {
                let n = if all { here.count } else { (here.count + 1) / 2 };
                if let Some(s) = self.try_remove(i, n, i32::MAX) {
                    self.took(i, &s);
                    carried = s;
                }
            } else if self.may_place(i, &carried) {
                if here.same(&carried) {
                    let n = if all { carried.count } else { 1 };
                    self.safe_insert(i, &mut carried, n);
                } else if carried.count <= self.limit(i, &carried) {
                    self.set(i, carried);
                    carried = here;
                }
            } else if here.same(&carried)
                && let Some(s) = self.try_remove(i, here.count, carried.max_stack() - carried.count)
            {
                carried.count += s.count;
                self.took(i, &s);
            }
        }
        self.m.carried = carried;
        self.changed(i);
    }

    fn drag(&mut self, i: i32, button: u8) {
        let (step, kind) = (button & 3, button >> 2 & 3);
        let expected = self.m.drag.step;
        let ok = expected == step || expected == 1 && step == 2;
        if !ok || self.m.carried.is_empty() {
            self.m.drag = Drag::default();
            return;
        }
        match step {
            0 if kind < 2 || kind == 2 && self.e.creative() => self.m.drag = Drag { step: 1, kind, slots: Vec::new() },
            1 if (0..self.m.slots.len() as i32).contains(&i) => {
                let i = i as usize;
                let c = &self.m.carried;
                let room = self.m.drag.kind == 2 || c.count > self.m.drag.slots.len() as i32;
                if self.accepts_drag(i, c) && room && !self.m.drag.slots.contains(&i) {
                    self.m.drag.slots.push(i);
                }
            }
            2 => {
                let d = std::mem::take(&mut self.m.drag);
                if let [one] = d.slots[..] {
                    return self.click(one as i32, d.kind, 0);
                }
                let source = self.m.carried.clone();
                let mut left = source.count;
                let n = d.slots.len() as i32;
                for i in d.slots {
                    if !self.accepts_drag(i, &source) || d.kind != 2 && source.count < n {
                        continue;
                    }
                    let here = self.get(i).count;
                    let share = match d.kind {
                        0 => source.count / n,
                        1 => 1,
                        _ => source.max_stack(),
                    };
                    let new = (share + here).min(self.limit(i, &source));
                    left -= new - here;
                    self.set(i, source.with_count(new));
                }
                self.m.carried = source.with_count(left);
            }
            _ => self.m.drag = Drag::default(),
        }
    }

    fn accepts_drag(&self, i: usize, s: &Stack) -> bool {
        let t = self.get(i);
        (t.is_empty() || t.same(s) && t.count <= s.max_stack()) && self.may_place(i, s)
    }

    /// Number keys and the key for the other hand.
    fn swap(&mut self, i: usize, with: usize) {
        let mut mine = self.e.p().inv.slots[with].clone();
        let mut here = self.get(i).clone();
        if mine.is_empty() && here.is_empty() {
            return;
        }
        if mine.is_empty() {
            if self.may_pick_up(i) {
                crate::maps::finish(self.w, &mut here);
                self.e.p().inv.slots[with] = here.clone();
                self.set(i, Stack::EMPTY);
                self.took(i, &here);
            }
            return;
        }
        if !self.may_place(i, &mine) || !here.is_empty() && !self.may_pick_up(i) {
            return;
        }
        let limit = self.limit(i, &mine);
        if mine.count > limit {
            let part = mine.split(limit);
            self.e.p().inv.slots[with] = mine;
            self.set(i, part);
            if !here.is_empty() {
                self.took(i, &here);
                self.e.give(self.w, here);
            }
        } else {
            self.e.p().inv.slots[with] = here;
            self.set(i, mine);
        }
    }

    /// Double click: collects items like the carried one.
    fn gather(&mut self, i: usize, forwards: bool) {
        if self.m.carried.is_empty() || !self.get(i).is_empty() && self.may_pick_up(i) {
            return;
        }
        let n = self.m.slots.len();
        let most = self.m.carried.max_stack();
        for pass in 0..2 {
            for k in 0..n {
                let j = if forwards { k } else { n - 1 - k };
                let c = &self.m.carried;
                if c.count >= most {
                    return;
                }
                let s = self.get(j);
                let fits = !s.is_empty() && s.same(c) && !matches!(self.m.slots[j], Slot::Out(_)) && self.may_pick_up(j);
                if fits && (pass != 0 || s.count != s.max_stack()) {
                    let (all, room) = (s.count, most - c.count);
                    let got = self.safe_take(j, all, room);
                    self.m.carried.count += got.count;
                }
            }
        }
    }

    // ---- telling the client ----

    /// Values such as furnace progress.
    fn values(&self) -> Vec<i32> {
        let held = self.m.slots.first().and_then(|s| match s {
            Slot::Held(Holder::Block(p), _) => Some(*p),
            _ => None,
        });
        let work = held.and_then(|p| self.w.block_data(p)).and_then(Data::items).map(|i| &i.work);
        if let Some(Data::Beacon(b)) = self.m.at.filter(|_| self.m.kind == id::BEACON).and_then(|p| self.w.block_data(p)) {
            let code = |e: Option<u8>| e.map_or(0, |e| e as i32 + 1);
            return vec![b.levels, code(b.primary), code(b.secondary)];
        }
        match (self.m.kind, work) {
            (_, Some(Work::Oven(o))) => vec![o.lit, o.lit_total, o.cook, o.cook_total],
            (_, Some(Work::Brew(b))) => vec![b.left, b.fuel, b.total, b.fuel_total],
            (_, Some(Work::Crafter { off, .. })) => {
                let mut v: Vec<i32> = (0..9).map(|i| (off >> i & 1) as i32).collect();
                v.push(held.is_some_and(|p| self.w.get(p).on(Prop::Triggered)) as i32);
                v
            }
            (_, Some(Work::Book { page })) => vec![*page],
            (id::ANVIL, _) => vec![self.m.cost],
            (id::STONECUTTER | id::LOOM, _) => vec![self.m.choice],
            (id::ENCHANTMENT, _) => self.m.data.clone(),
            (id::SMITHING, _) => vec![((0..3).all(|i| !self.m.own[i].is_empty()) && self.m.own[3].is_empty()) as i32],
            _ => Vec::new(),
        }
    }

    fn sync_values(&mut self, all: bool, shown: &mut Vec<i32>) {
        let now = self.values();
        for (i, v) in now.iter().enumerate() {
            if all || shown.get(i) != Some(v) {
                let mut p = Writer::packet(play_out::CONTAINER_SET_DATA);
                p.varint(self.m.id as i32).i16(i as i16).i16(*v as i16);
                self.e.p().send(&p);
            }
        }
        *shown = now;
    }

    fn sync_all(&mut self) {
        self.m.state = self.m.state.wrapping_add(1) & 32767;
        let mut p = Writer::packet(play_out::CONTAINER_SET_CONTENT);
        p.varint(self.m.id as i32).varint(self.m.state).varint(self.m.slots.len() as i32);
        for i in 0..self.m.slots.len() {
            let s = self.get(i).clone();
            s.write(&mut p);
            self.m.remote[i] = Some(s);
        }
        self.m.carried.write(&mut p);
        self.m.remote_carried = Some(self.m.carried.clone());
        self.e.p().send(&p);
        self.sync_values(true, &mut Vec::new());
    }

    /// `broadcastChanges`.
    fn sync(&mut self) {
        for i in 0..self.m.slots.len() {
            let now = self.get(i);
            if self.m.remote[i].as_ref() == Some(now) {
                continue;
            }
            let now = now.clone();
            self.m.state = self.m.state.wrapping_add(1) & 32767;
            let mut p = Writer::packet(play_out::CONTAINER_SET_SLOT);
            p.varint(self.m.id as i32).varint(self.m.state).i16(i as i16);
            now.write(&mut p);
            self.e.p().send(&p);
            self.m.remote[i] = Some(now);
        }
        if self.m.remote_carried.as_ref() != Some(&self.m.carried) {
            let mut p = Writer::packet(play_out::SET_CURSOR_ITEM);
            self.m.carried.write(&mut p);
            self.e.p().send(&p);
            self.m.remote_carried = Some(self.m.carried.clone());
        }
    }

    /// Whether the menu may stay open.
    fn valid(&self) -> bool {
        if self.m.over {
            return false;
        }
        if let (id::MERCHANT, Some(p)) = (self.m.kind, self.m.at) {
            return self.w.shop_runs(p) && self.w.shop_at(p).is_some() && self.e.reaches(p, 4.0);
        }
        if let Some(v) = self.m.with {
            // A new chest on the animal changes the slots.
            if let (MOUNT, Some(Slot::Held(h, _))) = (self.m.kind, self.m.slots.first())
                && self.w.holder_size(*h) != self.m.first()
            {
                return false;
            }
            return self.w.entities.get(v).is_some_and(|v| v.alive() && crate::geo::dist2(v.pos, self.e.pos) < 64.0);
        }
        if let Some(Slot::Held(h, _)) = self.m.slots.first()
            && self.w.holder_size(*h) == 0
        {
            return false;
        }
        let Some(p) = self.m.at else { return true };
        let s = self.w.get(p);
        let kind = match self.m.kind {
            id::CRAFTING => s.kind() == Kind::CraftingTableBlock,
            id::ANVIL => s.tag(BlockTag::Anvil),
            id::GRINDSTONE => s.kind() == Kind::GrindstoneBlock,
            id::SMITHING => s.kind() == Kind::SmithingTableBlock,
            id::STONECUTTER => s.kind() == Kind::StonecutterBlock,
            id::ENCHANTMENT => s.kind() == Kind::EnchantingTableBlock,
            id::LOOM => s.kind() == Kind::LoomBlock,
            id::CARTOGRAPHY_TABLE => s.kind() == Kind::CartographyTableBlock,
            id::BEACON => s.kind() == Kind::BeaconBlock,
            _ => !s.is_air(),
        };
        kind && self.e.reaches(p, 4.0)
    }

    /// `ServerPlaceRecipe`: puts the ingredients of a recipe where they belong.
    fn lay_out(&mut self, shown: i32, most: bool) {
        let Some(r) = self.e.player().and_then(|p| crate::book::wanted(&p.book, self.m, shown)) else { return };
        // Which slots the ingredients go to, and which have to be empty first.
        let (width, slots, clear) = match self.m.grid() {
            Some((w, n)) => (w, (1..=n).collect::<Vec<_>>(), (1..=n).collect()),
            None => (1, vec![0], vec![0, 2]),
        };
        if !self.e.creative() && !self.room_for_all(&slots) {
            return;
        }
        let laid: Vec<Stack> = slots.iter().map(|i| self.get(*i).clone()).collect();
        let have = r.useful(self.e.player().into_iter().flat_map(|p| &p.inv.slots[..MAIN]).chain(&laid));
        let able = r.most(&have);
        if able == 0 {
            self.give_back(&clear);
            if let Some(w) = crate::book::ghost(self.m.id, shown) {
                self.e.p().send(&w);
            }
            return;
        }
        let again = r.matches(&laid, width);
        let filled = || laid.iter().filter(|s| !s.is_empty());
        if again && filled().any(|s| able.min(s.max_stack()) < s.count + 1) {
            return;
        }
        let n = match filled().map(|s| s.count).min() {
            _ if most => able,
            Some(least) if again => least + 1,
            _ => 1,
        };
        let Some((plan, n)) = r.plan(&have, n, width, slots.len() / width) else { return };
        self.give_back(&clear);
        for (cell, item) in plan {
            let to = slots[cell];
            let mut left = n;
            while left > 0 {
                let there = self.get(to).clone();
                let inv = &mut self.e.p().inv.slots[..MAIN];
                let fits = |s: &&mut Stack| s.is(item) && crate::book::usable(s) && (there.is_empty() || there.same(s));
                let Some(from) = inv.iter_mut().find(fits) else { break };
                let taken = from.with_count(left.min(from.count));
                from.shrink(taken.count);
                left -= taken.count;
                self.set(to, taken.with_count(there.count + taken.count));
            }
        }
    }

    fn give_back(&mut self, slots: &[usize]) {
        for i in slots {
            let s = self.get(*i).clone();
            if !s.is_empty() {
                self.set(*i, Stack::EMPTY);
                self.e.give(self.w, s);
            }
        }
    }

    /// `testClearGrid`: whether the inventory could take what is in the grid.
    fn room_for_all(&self, slots: &[usize]) -> bool {
        let Some(p) = self.e.player() else { return false };
        let free = p.inv.slots[..MAIN].iter().filter(|s| s.is_empty()).count();
        let mut new: Vec<Stack> = Vec::new();
        for s in slots.iter().map(|i| self.get(*i)).filter(|s| !s.is_empty()) {
            if p.inv.room_for(s).is_some() {
                continue;
            }
            let full = new.len() >= free;
            match new.iter_mut().find(|n| n.item == s.item && n.count + s.count <= n.max_stack()) {
                Some(n) => n.count += s.count,
                None if full => return false,
                None => new.push(s.clone()),
            }
        }
        true
    }

    fn button(&mut self, b: i32) {
        match self.m.kind {
            id::STONECUTTER | id::LOOM => {
                self.m.choice = b;
                self.update();
            }
            id::ENCHANTMENT if (0..3).contains(&b) => self.enchant(b),
            id::LECTERN => self.turn_page(b),
            _ => {}
        }
    }

    fn enchant(&mut self, b: i32) {
        let creative = self.e.creative();
        let price = b + 1;
        let need = self.m.data.get(b as usize).copied().unwrap_or(0);
        let level = self.e.p().xp_level;
        if need <= 0 || !creative && (self.m.own[1].count < price || level < price || level < need) || self.m.own[0].is_empty() {
            return;
        }
        let seed = self.e.p().enchant_seed;
        let (list, _) = enchant::table_offer(seed, b, &self.m.own[0], need);
        if list.is_empty() {
            return;
        }
        if !creative {
            self.e.add_levels(self.w, -price);
            self.m.own[1].shrink(price);
        }
        self.e.p().enchant_seed = self.e.rng.next_int();
        if self.m.own[0].is(item::BOOK) {
            self.m.own[0] = self.m.own[0].turned_into(item::ENCHANTED_BOOK);
        }
        enchant::put(&mut self.m.own[0], list);
        self.w.feat(self.e.id, Feat::Enchanted);
        self.update();
        if let Some(p) = self.m.at {
            let pitch = self.w.rng.next_float() * 0.1 + 0.9;
            self.w.sound(None, p, sound::BLOCK_ENCHANTMENT_TABLE_USE, 1.0, pitch);
        }
    }

    fn turn_page(&mut self, b: i32) {
        let Some(p) = self.m.at else { return };
        let now = match container::work_of(self.w, p) {
            Some(Work::Book { page }) => *page,
            _ => return,
        };
        let to = match b {
            1 => now - 1,
            2 => now + 1,
            3 => {
                if self.e.p().mode.may_build() {
                    let book = self.w.holder_slot_mut(Holder::Block(p), 0).map_or(Stack::EMPTY, Stack::take);
                    self.e.give(self.w, book);
                    set_book(self.w, p, false);
                }
                return;
            }
            b if b >= 100 => b - 100,
            _ => return,
        };
        let pages = pages(self.w.holder_slot(Holder::Block(p), 0));
        let to = to.clamp(0, (pages - 1).max(0));
        if to != now {
            if let Some(Work::Book { page }) = container::work_of(self.w, p) {
                *page = to;
            }
            let s = self.w.get(p);
            self.w.set_all(p, s.with_bool(Prop::Powered, true));
            self.w.update_around(p.rel(Dir::Down), s.block());
            self.w.schedule(p, s.block(), 2);
            self.w.level_event(None, 1043, p, 0);
            self.w.block_entity_changed(p);
        }
    }
}

/// Shows a lectern with or without its book.
pub fn set_book(w: &mut World, p: BlockPos, full: bool) {
    let s = w.get(p);
    if s.kind() == Kind::LecternBlock {
        w.set_all(p, s.with_bool(Prop::Powered, false).with_bool(Prop::HasBook, full));
        w.notice(vs_data::ids::game_event::BLOCK_CHANGE, p);
        w.update_around(p.rel(Dir::Down), s.block());
        w.block_entity_changed(p);
    }
}

/// Number of pages in a book.
pub fn pages(s: &Stack) -> i32 {
    let read = |b: &[u8], signed: bool| -> Result<i32> {
        let mut r = Reader::new(b);
        if signed {
            r.str(32)?;
            if r.bool()? {
                r.str(32)?;
            }
            r.str(32767)?;
            r.varint()?;
        }
        r.varint()
    };
    match (s.get(component::WRITTEN_BOOK_CONTENT), s.get(component::WRITABLE_BOOK_CONTENT)) {
        (Some(Value::Raw(b)), _) => read(b, true).unwrap_or(0),
        (_, Some(Value::Raw(b))) => read(b, false).unwrap_or(0),
        _ => 0,
    }
}

fn plain_name(s: &Stack) -> String {
    let words = s.info().name.split('_').map(|w| {
        let mut c = w.chars();
        c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
    });
    words.collect::<Vec<String>>().join(" ")
}

fn crafter_off(w: &World, h: Holder, i: usize) -> bool {
    let Holder::Block(p) = h else { return false };
    matches!(w.block_data(p).and_then(Data::items).map(|i| &i.work), Some(Work::Crafter { off, .. }) if off >> i & 1 != 0)
}

fn oven_kind(menu: u8) -> recipe::Oven {
    match menu {
        id::SMOKER => recipe::Oven::Smoker,
        id::BLAST_FURNACE => recipe::Oven::Blast,
        _ => recipe::Oven::Furnace,
    }
}

/// Where an item is worn, if it is.
pub fn gear_of(s: &Stack) -> Option<Gear> {
    Gear::by_name(s.info().slot.as_deref()?).filter(|_| !s.is_empty())
}

fn shelves_around(w: &World, p: BlockPos) -> i32 {
    let mut n = 0;
    for y in 0..=1 {
        for (x, z) in (-2..=2).flat_map(|x| (-2..=2).map(move |z| (x, z))).filter(|(x, z): &(i32, i32)| x.abs() == 2 || z.abs() == 2) {
            let shelf = w.get(p.add(x, y, z)).tag(BlockTag::EnchantmentPowerProvider);
            n += (shelf && w.get(p.add(x / 2, y, z / 2)).tag(BlockTag::EnchantmentPowerTransmitter)) as i32;
        }
    }
    n
}

/// Colour number of a dye.
pub fn dye_of(s: &Stack) -> Option<u8> {
    let c = s.info().name.strip_suffix("_dye")?;
    COLOURS.iter().position(|x| *x == c).map(|i| i as u8)
}

pub const COLOURS: [&str; 16] = [
    "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green",
    "red", "black",
];

fn pattern_item(s: &Stack) -> bool {
    !s.is_empty() && !s.info().components["minecraft:provides_banner_patterns"].is_null()
}

/// The patterns a loom offers, in the order of its buttons.
fn loom_patterns(pattern: &Stack) -> Vec<u16> {
    let d = vs_data::data();
    let tag = if pattern.is_empty() {
        "no_item_required".to_owned()
    } else {
        let t = pattern.info().components["minecraft:provides_banner_patterns"].as_str().unwrap_or_default();
        t.trim_start_matches('#').trim_start_matches("minecraft:").to_owned()
    };
    d.tagged("banner_pattern", &tag)
}

/// `LoomMenu.setupResultSlot`.
fn loom(own: &[Stack], choice: i32) -> Stack {
    let (banner, Some(dye)) = (&own[0], dye_of(&own[1])) else { return Stack::EMPTY };
    let list = loom_patterns(&own[2]);
    let choice = if list.len() == 1 { 0 } else { choice };
    let Some(pattern) = list.get(choice as usize).filter(|_| !banner.is_empty()) else { return Stack::EMPTY };
    let old: &[u8] = match banner.get(component::BANNER_PATTERNS) {
        Some(Value::Raw(b)) => b,
        _ => &[0],
    };
    let mut r = Reader::new(old);
    let n = r.varint().unwrap_or(0);
    if n >= 6 {
        return Stack::EMPTY;
    }
    let mut w = Writer::new();
    w.varint(n + 1).bytes(r.remaining()).varint(*pattern as i32 + 1).varint(dye as i32);
    let mut s = banner.with_count(1);
    s.set(component::BANNER_PATTERNS, Value::Raw(w.0.into()));
    s
}

// ---- entry points ----

/// Runs `f` on the menu the player looks at.
fn with<R>(e: &mut Entity, w: &mut World, own: bool, f: impl FnOnce(&mut Ctx) -> R) -> Option<R> {
    let p = e.p();
    let mut m = if own { std::mem::replace(&mut p.own_menu, Menu::new(OWN, Vec::new(), 0)) } else { p.menu.take()? };
    let held = w.hand.as_ref().and_then(|_| m.slots.iter().find_map(|s| if let Slot::Held(h, _) = s { Some(*h) } else { None }));
    // Customers of a shop change what is in its chest.
    let held = held.or_else(|| m.at.filter(|_| m.kind == id::MERCHANT && w.hand.is_some()).and_then(|p| w.holder_at(p, false)));
    let was = w.before_hands(held);
    let r = f(&mut Ctx { m: &mut m, e, w });
    w.after_hands(was);
    let p = e.p();
    if own { p.own_menu = m } else { p.menu = Some(m) }
    Some(r)
}

/// Closes a menu whose block or partner is gone.
pub fn close_if_invalid(e: &mut Entity, w: &mut World) {
    if e.p().menu.is_some() && with(e, w, false, |c| c.valid()) == Some(false) {
        close(e, w, true);
    }
}

/// Every tick: closes menus that are out of reach and tells the client what changed.
pub fn tick(e: &mut Entity, w: &mut World) {
    if e.p().menu.is_some() {
        if with(e, w, false, |c| c.valid()) == Some(false) || e.is_dead() {
            close(e, w, true);
            return;
        }
        with(e, w, false, |c| {
            if c.m.kind == id::MERCHANT && c.m.at.is_some() && c.w.env.game_time % 10 == 0 {
                c.tell_stock();
                c.update();
            }
            c.sync();
            let mut shown = std::mem::take(&mut c.m.data);
            if c.m.kind == id::ENCHANTMENT {
                c.m.data = shown.clone();
                // Hints change only together with the item, which `click` already announced.
                return;
            }
            c.sync_values(false, &mut shown);
            c.m.data = shown;
        });
    } else {
        with(e, w, true, |c| c.sync());
    }
}

/// Sends everything again, after joining or when the client went astray.
pub fn resend(e: &mut Entity, w: &mut World) {
    let own = e.p().menu.is_none();
    with(e, w, own, |c| c.sync_all());
}

fn open(e: &mut Entity, w: &mut World, mut m: Menu, title: Nbt) {
    close(e, w, true);
    let p = e.p();
    p.menu_id = p.menu_id % 100 + 1;
    m.id = p.menu_id;
    let o = if let (MOUNT, Some(id)) = (m.kind, m.with) {
        let mut o = Writer::packet(play_out::MOUNT_SCREEN_OPEN);
        o.varint(m.id as i32).varint((m.first() as i32 - 2) / 3).i32(id);
        o
    } else {
        let mut o = Writer::packet(play_out::OPEN_SCREEN);
        o.varint(m.id as i32).varint(m.kind as i32);
        title.write(&mut o);
        o
    };
    p.send(&o);
    p.menu = Some(m);
    with(e, w, false, |c| {
        c.update();
        c.sync_all();
    });
}

pub fn text(key: &str) -> Nbt {
    Compound::new().with("translate", key).into()
}

/// Opens the screen of a block, if it has one. Returns whether it does.
pub fn open_block(e: &mut Entity, w: &mut World, p: BlockPos) -> bool {
    use Kind::*;
    let s = w.get(p);
    let table = match s.kind() {
        CraftingTableBlock => Some((id::CRAFTING, "container.crafting")),
        AnvilBlock => Some((id::ANVIL, "container.repair")),
        GrindstoneBlock => Some((id::GRINDSTONE, "container.grindstone_title")),
        SmithingTableBlock => Some((id::SMITHING, "container.upgrade")),
        StonecutterBlock => Some((id::STONECUTTER, "container.stonecutter")),
        EnchantingTableBlock => Some((id::ENCHANTMENT, "container.enchant")),
        LoomBlock => Some((id::LOOM, "container.loom")),
        BeaconBlock => Some((id::BEACON, "container.beacon")),
        CartographyTableBlock => Some((id::CARTOGRAPHY_TABLE, "container.cartography_table")),
        _ => None,
    };
    if let Some((kind, title)) = table {
        let mut m = Menu::table(kind);
        m.at = Some(p);
        open(e, w, m, text(title));
        return true;
    }
    if s.kind() == EnderChestBlock {
        if !w.get(p.rel(Dir::Up)).conductor() {
            let mut slots: Vec<Slot> = (0..27).map(Slot::Ender).collect();
            slots.extend(inventory_slots());
            let mut m = Menu::new(id::GENERIC_9X3, slots, 0);
            m.at = Some(p);
            open(e, w, m, text("container.enderchest"));
            theft(e, w);
            container::watch(w, p, e.id, true);
        }
        return true;
    }
    let (kind, title) = match s.kind() {
        ChestBlock | TrappedChestBlock | CopperChestBlock | WeatheringCopperChestBlock => (id::GENERIC_9X3, "container.chest"),
        BarrelBlock => (id::GENERIC_9X3, "container.barrel"),
        ShulkerBoxBlock => (id::SHULKER_BOX, "container.shulkerBox"),
        FurnaceBlock => (id::FURNACE, "container.furnace"),
        SmokerBlock => (id::SMOKER, "container.smoker"),
        BlastFurnaceBlock => (id::BLAST_FURNACE, "container.blast_furnace"),
        DispenserBlock => (id::GENERIC_3X3, "container.dispenser"),
        DropperBlock => (id::GENERIC_3X3, "container.dropper"),
        HopperBlock => (id::HOPPER, "container.hopper"),
        BrewingStandBlock => (id::BREWING_STAND, "container.brewing"),
        CrafterBlock => (id::CRAFTER_3X3, "container.crafter"),
        LecternBlock => (id::LECTERN, "container.lectern"),
        _ => return false,
    };
    let holder = if s.kind() == LecternBlock { Some(Holder::Block(p)) } else { w.holder_at(p, true) };
    let Some(h) = holder else { return true };
    let closed = |w: &World, p| w.block_data(p).and_then(|d| d.items()).is_some_and(|i| i.loot.is_some());
    let parts = match h {
        Holder::Pair(a, b) => [a, b],
        _ => [p, p],
    };
    if parts.iter().any(|q| closed(w, *q)) {
        if e.is_spectator() {
            return true;
        }
        let luck = e.attr(vs_data::ids::attribute::LUCK) as f32;
        for q in parts {
            if let Some(name) = w.unpack(q, luck) {
                w.feat(e.id, Feat::Opened(name));
            }
        }
    }
    let n = w.holder_size(h);
    let double = matches!(h, Holder::Pair(..));
    let mut m = Menu::holding(if double { id::GENERIC_9X6 } else { kind }, h, n);
    m.at = Some(p);
    let first = match h {
        Holder::Pair(a, _) => a,
        _ => p,
    };
    let name = [Some(first), if let Holder::Pair(_, b) = h { Some(b) } else { None }];
    let name = name.into_iter().flatten().find_map(|p| w.block_data(p)?.items()?.name.clone());
    open(e, w, m, name.unwrap_or_else(|| text(if double { "container.chestDouble" } else { title })));
    if !e.is_spectator() {
        watch(w, h, e.id, true);
    }
    if matches!(s.kind(), ChestBlock | TrappedChestBlock | CopperChestBlock | WeatheringCopperChestBlock | BarrelBlock | ShulkerBoxBlock) {
        theft(e, w);
    }
    true
}

/// Piglins mind if they see somebody open one of these.
fn theft(e: &Entity, w: &mut World) {
    w.upset.push(crate::entity::ai::nether::Upset::Theft(e.id, true));
}

/// The screen of a cart with a chest or hopper, or of a boat with a chest.
pub fn open_cart(e: &mut Entity, w: &mut World, cart: i32) {
    let h = Holder::Cart(cart);
    let n = w.holder_size(h);
    let Some(kind) = w.entities.get(cart).map(|c| &c.info().name) else { return };
    let title = Compound::new().with("translate", format!("entity.minecraft.{kind}").as_str()).into();
    let mut m = Menu::holding(if n == 5 { id::HOPPER } else { id::GENERIC_9X3 }, h, n);
    m.with = Some(cart);
    open(e, w, m, title);
    if n != 5 {
        theft(e, w);
    }
}

/// The screen of a horse, camel, llama or nautilus.
pub fn open_mount(e: &mut Entity, w: &mut World, id: i32) {
    let h = Holder::Mount(id);
    let mut m = Menu::holding(MOUNT, h, w.holder_size(h));
    m.with = Some(id);
    open(e, w, m, Nbt::from(""));
}

/// The screen of a trader.
pub fn open_trader(e: &mut Entity, w: &mut World, who: i32, title: Nbt) {
    let mut m = Menu::table(id::SMITHING);
    // Two items to pay with and the goods.
    m.slots.remove(2);
    m.own.pop();
    m.slots[2] = Slot::Out(2);
    m.remote.pop();
    (m.kind, m.with, m.choice) = (id::MERCHANT, Some(who), 0);
    open(e, w, m, title);
}

/// A picture with a name and a few words.
pub fn sign(item: u16, name: &str, colour: &str, words: &[&str]) -> Stack {
    let line = |t: &str, c: &str| Nbt::from(Compound::new().with("text", t).with("color", c).with("italic", false));
    let mut s = Stack::new(item, 1);
    s.set_name(Some(&line(name, colour)));
    if !words.is_empty() {
        let mut w = Writer::new();
        w.varint(words.len() as i32);
        words.iter().for_each(|t| line(t, "gray").write(&mut w));
        s.set(component::LORE, Value::Raw(w.0.into()));
    }
    s
}

/// The window in which two players trade: what the other one gives, a row of buttons, what this one gives.
pub fn open_trade(e: &mut Entity, w: &mut World, other: i32, partner: &str) {
    let n = crate::trading::SIDE as u8;
    let mut slots: Vec<Slot> = (n..2 * n + 9).map(Slot::Shown).collect();
    slots.extend((0..n).map(Slot::Own));
    slots.extend(inventory_slots());
    let mut m = Menu::new(id::GENERIC_9X5, slots, 2 * n as usize + 9);
    m.with = Some(other);
    let now = w.env.game_time;
    set_trade(&mut m, &crate::trading::Seat { partner: partner.to_owned(), changed: now, ..Default::default() }, now);
    open(e, w, m, Nbt::from(format!("Trade with {partner}").as_str()));
}

pub(crate) fn set_trade(m: &mut Menu, s: &crate::trading::Seat, now: i64) {
    let n = 2 * crate::trading::SIDE;
    m.own[n..n + 9].clone_from_slice(&crate::trading::row(s, now));
    m.board = Some(Board::Trade(s.clone()));
}

/// The window of a shop, as customers see it.
pub fn open_shop(e: &mut Entity, w: &mut World, p: BlockPos) {
    let owner = w.shop_at(p).and_then(|(_, s)| w.land.owners.get(&s.owner)).map_or(String::new(), |o| o.name.clone());
    crate::float::over_shop(w, p);
    let mut m = Menu::table(id::SMITHING);
    m.slots.remove(2);
    m.own.pop();
    m.slots[2] = Slot::Out(2);
    m.remote.pop();
    (m.kind, m.at, m.choice) = (id::MERCHANT, Some(p), 0);
    let title = if owner.is_empty() { "Shop".to_owned() } else { format!("Shop of {owner}") };
    open(e, w, m, Nbt::from(title.as_str()));
    with(e, w, false, |c| c.tell_stock());
}

/// The window in which an owner says what the shop sells.
pub fn open_shelf(e: &mut Entity, w: &mut World, p: BlockPos) {
    let mut slots: Vec<Slot> = (0..54).map(Slot::Shown).collect();
    slots.extend(inventory_slots());
    let mut m = Menu::new(id::GENERIC_9X6, slots, 54);
    m.at = Some(p);
    let mut l = w.shop_at(p).map_or(Vec::new(), |(_, s)| s.offers.clone());
    l.resize(crate::shops::MOST, crate::shops::Deal::default());
    m.board = Some(Board::Shelf(l));
    open(e, w, m, Nbt::from("What this chest sells"));
    with(e, w, false, |c| {
        c.show_shelf();
        c.sync();
    });
}

impl Ctx<'_> {
    /// Tells the customer which offers are sold out, if that has changed.
    fn tell_stock(&mut self) {
        let Some(p) = self.m.at else { return };
        let now = self.w.shop_stock(p);
        if now != self.m.stock {
            crate::shops::show(self.e, self.w, p, self.m.id, &now);
            self.m.stock = now;
        }
    }

    fn show_shelf(&mut self) {
        let Some(Board::Shelf(l)) = &self.m.board else { return };
        let gap = sign(item::GRAY_STAINED_GLASS_PANE, " ", "gray", &[]);
        let mut all = vec![gap; 54];
        for (i, d) in l.iter().enumerate() {
            let at = i / 2 * 9 + i % 2 * 5;
            let or = |s: &Stack, item: u16, name: &str, words: &[&str]| if s.is_empty() { sign(item, name, "yellow", words) } else { s.clone() };
            let how = ["Click with it in your hand,", "or shift-click it in your bag"];
            all[at] = or(&d.goods, item::LIGHT_BLUE_STAINED_GLASS_PANE, "What you sell", &how);
            all[at + 1] = sign(if d.goods.is_empty() || d.price.is_empty() { item::GRAY_STAINED_GLASS_PANE } else { item::LIME_STAINED_GLASS_PANE }, "costs", "gray", &[]);
            all[at + 2] = or(&d.price, item::YELLOW_STAINED_GLASS_PANE, "What it costs", &how);
            all[at + 3] = or(&d.also, item::WHITE_STAINED_GLASS_PANE, "and also (if you like)", &how);
        }
        all[45] = sign(item::BOOK, "How this works", "aqua", &[
            "Put the goods into the chest, and say here", "what they cost. The payment goes into the chest.",
            "Left click: one more. Right click: one less.", "Shift-click: take it off the list.",
            "Your own things stay with you.",
        ]);
        all[49] = sign(item::LIME_CONCRETE, "Done", "green", &["Sneak and click the chest with", "empty hands to see it as a customer"]);
        all[53] = sign(item::BARRIER, "No longer a shop", "red", &["What is in the chest stays there"]);
        self.m.own.clone_from_slice(&all);
    }

    /// A click on a picture, or one that means a picture. Returns whether it was one.
    fn pressed(&mut self, i: usize, button: u8, input: i32) -> bool {
        let shown = match self.m.slots[i] {
            Slot::Shown(n) => Some(n as usize),
            _ => None,
        };
        let now = self.w.env.game_time;
        match self.m.board.take() {
            None => shown.is_some(),
            Some(Board::Trade(mut s)) => {
                let n = crate::trading::SIDE;
                match shown.map(|k| k.wrapping_sub(2 * n)) {
                    Some(4) if s.agreed.is_some() => s.agreed = None,
                    Some(4) if now - s.changed >= crate::trading::LOOK => s.agreed = Some((self.m.own[..n].to_vec(), self.m.own[n..2 * n].to_vec())),
                    Some(8) => self.m.over = true,
                    _ => {}
                }
                set_trade(self.m, &s, now);
                shown.is_some()
            }
            Some(Board::Shelf(mut l)) => {
                let done = self.edit_shelf(&mut l, shown, i, button, input);
                if done && let Some(p) = self.m.at {
                    let owner = self.e.uuid;
                    crate::shops::set_up(self.w, p, owner, l.clone());
                }
                self.m.board = Some(Board::Shelf(l));
                self.show_shelf();
                done
            }
        }
    }

    fn edit_shelf(&mut self, l: &mut [crate::shops::Deal], shown: Option<usize>, i: usize, button: u8, input: i32) -> bool {
        // Prices are plain things, or nobody could tell what is meant.
        fn price(e: &mut Entity, s: Stack) -> Stack {
            if s.components().is_empty() {
                return s;
            }
            e.p().hint(Compound::new().with("text", "Only ordinary items can be a price, nothing named, enchanted or used").with("color", "red").into());
            Stack::EMPTY
        }
        let Some(k) = shown else {
            // Shift-click in the bag: the price of the last goods, or new goods.
            let s = self.get(i).clone();
            if input != 1 || s.is_empty() {
                return false;
            }
            if let Some(d) = l.iter_mut().find(|d| !d.goods.is_empty() && d.price.is_empty()) {
                d.price = price(self.e, s);
            } else if let Some(d) = l.iter_mut().find(|d| d.goods.is_empty()) {
                d.goods = s;
            }
            return true;
        };
        match k {
            49 => self.m.over = true,
            53 => {
                l.iter_mut().for_each(|d| *d = Default::default());
                self.m.over = true;
            }
            _ if k < 45 && k % 9 != 4 && k % 9 % 5 != 1 => {
                let (side, part) = (k % 9 / 5, k % 9 % 5);
                let d = &mut l[k / 9 * 2 + side];
                let held = self.m.carried.clone();
                let cell = match part {
                    0 => &mut d.goods,
                    2 => &mut d.price,
                    _ => &mut d.also,
                };
                if input == 1 || input == 4 {
                    *cell = Stack::EMPTY;
                } else if input == 0 && !held.is_empty() {
                    let one = if button == 0 { held.count } else if cell.same(&held) { (cell.count + 1).min(held.max_stack()) } else { 1 };
                    let new = held.with_count(one);
                    *cell = if part == 0 { new } else { price(self.e, new) };
                } else if input == 0 && !cell.is_empty() {
                    let n = if button == 0 { cell.count + 1 } else { cell.count - 1 };
                    *cell = if n < 1 { Stack::EMPTY } else { cell.with_count(n.min(cell.max_stack())) };
                }
            }
            _ => {}
        }
        true
    }
}

fn watch(w: &mut World, h: Holder, who: i32, on: bool) {
    let both = match h {
        Holder::Block(p) => [Some(p), None],
        Holder::Pair(a, b) => [Some(a), Some(b)],
        _ => return,
    };
    both.into_iter().flatten().for_each(|p| container::watch(w, p, who, on));
}

/// Closes the open screen. Items lying in it go back to the player.
pub fn close(e: &mut Entity, w: &mut World, tell: bool) {
    let id = e.id;
    let mut back: Vec<Stack> = Vec::new();
    let own = &mut e.p().own_menu;
    back.push(own.carried.take());
    back.extend(own.own[..4].iter_mut().map(Stack::take));
    own.own[4] = Stack::EMPTY;
    if let Some(mut m) = e.p().menu.take() {
        back.push(m.carried.take());
        if m.kind != id::CRAFTER_3X3 {
            let outs: Vec<usize> = m.slots.iter().filter_map(|s| if let Slot::Out(o) | Slot::Shown(o) = s { Some(*o as usize) } else { None }).collect();
            back.extend(m.own.into_iter().enumerate().filter(|(i, _)| !outs.contains(i)).map(|(_, s)| s));
        }
        match m.slots.first() {
            Some(Slot::Held(h, _)) => watch(w, *h, id, false),
            Some(Slot::Ender(_)) => {
                if let Some(p) = m.at {
                    container::watch(w, p, id, false);
                }
            }
            _ => {}
        }
        if let (id::MERCHANT, Some(who)) = (m.kind, m.with) {
            crate::entity::trade::left(w, who);
        }
        if tell {
            let mut p = Writer::packet(play_out::CONTAINER_CLOSE);
            p.varint(m.id as i32);
            e.p().send(&p);
        }
        // The client no longer knows for sure what its own slots hold.
        e.p().own_menu.forget();
    }
    let alive = !e.is_dead() && !e.p().gone;
    for s in back.into_iter().filter(|s| !s.is_empty()) {
        if alive { e.give(w, s) } else { _ = e.drop_stack(w, s, false, false) }
    }
}

/// What `close` would give back: things in the hand, in crafting grids and in trades. They belong to the player, but are
/// not in the bag, so whoever saves the player has to keep them as well.
pub fn aside(p: &crate::player::Player) -> Vec<Stack> {
    let mut l = vec![p.own_menu.carried.clone()];
    l.extend_from_slice(&p.own_menu.own[..4]);
    if let Some(m) = &p.menu {
        l.push(m.carried.clone());
        if m.kind != id::CRAFTER_3X3 {
            let shown = |i: usize| m.slots.iter().any(|s| matches!(s, Slot::Out(o) | Slot::Shown(o) if *o as usize == i));
            l.extend(m.own.iter().enumerate().filter(|(i, s)| !s.is_empty() && !shown(*i)).map(|(_, s)| s.clone()));
        }
    }
    l.retain(|s| !s.is_empty());
    l
}

/// `HashedStack`: what the client thinks a slot holds, with hashes instead of components.
fn read_hashed(r: &mut Reader) -> Result<Option<(u16, i32)>> {
    if !r.bool()? {
        return Ok(Some((0, 0)));
    }
    let (item, count) = (r.varint()? as u16, r.varint()?);
    let set = r.count(256)?;
    for _ in 0..set {
        r.varint()?;
        r.i32()?;
    }
    let gone = r.count(256)?;
    for _ in 0..gone {
        r.varint()?;
    }
    // Hashes are not compared. Items with special components are simply sent again.
    Ok((set + gone == 0).then_some((item, count)))
}

fn believes(claim: Option<(u16, i32)>, now: &Stack) -> Option<Stack> {
    let (item, count) = claim?;
    let same = if now.is_empty() { count == 0 } else { now.item == item && now.count == count && now.components().is_empty() };
    same.then(|| now.clone())
}

/// Channels of the sorting in `client/suite`.
pub const SORT: &str = "voxspire:sort";
pub const STOW: &str = "voxspire:stow";

/// The mod asks to sort the part of a screen that a slot is in.
pub fn sort(e: &mut Entity, w: &mut World, r: &mut Reader) -> Result<()> {
    let (menu, slot) = (r.varint()?, r.varint()? as usize);
    let own = e.p().menu.is_none();
    if !w.env.sorting || e.is_spectator() || e.is_dead() {
        return Ok(());
    }
    with(e, w, own, |c| {
        if c.m.id as i32 == menu && c.valid() {
            c.sort(slot);
            c.sync();
        }
    });
    Ok(())
}

/// The mod asks to put away what the open chest already holds.
pub fn stow(e: &mut Entity, w: &mut World, r: &mut Reader) -> Result<()> {
    let menu = r.varint()?;
    if !w.env.sorting || e.is_spectator() || e.is_dead() || e.p().menu.is_none() {
        return Ok(());
    }
    with(e, w, false, |c| {
        if c.m.id as i32 == menu && c.valid() {
            c.stow();
            c.sync();
        }
    });
    Ok(())
}

/// Packets about screens. Unknown packets are ignored.
pub fn packet(e: &mut Entity, w: &mut World, kind: i32, r: &mut Reader) -> Result<()> {
    match kind {
        play_in::CONTAINER_CLICK => {
            let (menu, state) = (r.varint()?, r.varint()?);
            let (slot, button, input) = (r.i16()? as i32, r.u8()?, r.varint()?);
            let mut claims = Vec::new();
            for _ in 0..r.count(128)? {
                let i = r.i16()?;
                claims.push((i as usize, read_hashed(r)?));
            }
            let carried = read_hashed(r)?;
            let own = e.p().menu.is_none();
            if e.is_spectator() || e.is_dead() {
                resend(e, w);
                return Ok(());
            }
            with(e, w, own, |c| {
                if c.m.id as i32 != menu || !c.valid() {
                    return;
                }
                let old = state != c.m.state;
                c.click(slot, button, input);
                for (i, claim) in claims {
                    if i < c.m.slots.len() {
                        c.m.remote[i] = believes(claim, c.get(i));
                    }
                }
                c.m.remote_carried = believes(carried, &c.m.carried);
                if old { c.sync_all() } else { c.sync() }
                if c.m.kind == id::ENCHANTMENT {
                    c.sync_values(true, &mut Vec::new());
                }
            });
        }
        play_in::BUNDLE_ITEM_SELECTED => {
            let (slot, item) = (r.varint()? as usize, r.varint()?);
            let own = e.p().menu.is_none();
            with(e, w, own, |c| {
                let new = usize::try_from(item).ok().map(|i| (slot, i));
                c.m.chosen = new.filter(|n| slot < c.m.slots.len() && c.m.chosen != Some(*n) && n.1 < crate::bundle::items(c.get(slot)).len());
            });
        }
        play_in::CONTAINER_CLOSE => {
            r.varint()?;
            close(e, w, false);
        }
        play_in::PLACE_RECIPE => {
            let (menu, shown, most) = (r.varint()?, r.varint()?, r.bool()?);
            let own = e.p().menu.is_none();
            if !e.is_spectator() && !e.is_dead() {
                with(e, w, own, |c| {
                    if c.m.id as i32 == menu && c.valid() {
                        c.lay_out(shown, most);
                    }
                });
            }
        }
        play_in::CONTAINER_BUTTON_CLICK => {
            let (menu, button) = (r.varint()?, r.varint()?);
            with(e, w, false, |c| {
                if c.m.id as i32 == menu && c.valid() && !c.e.is_spectator() {
                    c.button(button);
                    c.sync();
                    c.sync_values(true, &mut Vec::new());
                }
            });
        }
        play_in::RENAME_ITEM => {
            let name = r.str(32767)?.to_owned();
            with(e, w, false, |c| {
                if c.m.kind == id::ANVIL && name.chars().count() <= 50 {
                    c.m.name = Some(name.chars().filter(|c| *c >= ' ' && *c != '\u{7f}' && *c != '§').collect());
                    c.update();
                }
            });
        }
        play_in::SELECT_TRADE => {
            let n = r.varint()?;
            with(e, w, false, |c| {
                if c.m.kind == id::MERCHANT {
                    c.m.choice = n;
                    c.stock_up();
                    c.update();
                }
            });
        }
        play_in::SET_BEACON => {
            let mut one = || Ok::<_, vs_net::DecodeError>(if r.bool()? { Some(r.varint()? as u8) } else { None });
            let (primary, secondary) = (one()?, one()?);
            with(e, w, false, |c| {
                let Some(p) = c.m.at.filter(|_| c.m.kind == id::BEACON && c.valid() && !c.m.own[0].is_empty()) else { return };
                let Some(b) = crate::blocks::beacon::of(c.w, p) else { return };
                if !b.allows(primary, secondary) {
                    return;
                }
                (b.primary, b.secondary) = (primary, secondary);
                c.m.own[0].shrink(1);
                c.w.sound(None, p, sound::BLOCK_BEACON_POWER_SELECT, 1.0, 1.0);
                c.w.block_entity_changed(p);
                c.w.show_block_entity(p);
                c.sync();
            });
        }
        play_in::CONTAINER_SLOT_STATE_CHANGED => {
            let (slot, menu, on) = (r.varint()?, r.varint()?, r.bool()?);
            with(e, w, false, |c| {
                if c.m.id as i32 != menu || c.m.kind != id::CRAFTER_3X3 || !(0..9).contains(&slot) {
                    return;
                }
                if let Some(Slot::Held(Holder::Block(p), _)) = c.m.slots.first().copied() {
                    let empty = c.get(slot as usize).is_empty();
                    if let Some(Work::Crafter { off, .. }) = container::work_of(c.w, p) {
                        *off = if on || !empty { *off & !(1 << slot) } else { *off | 1 << slot };
                    }
                    c.w.block_entity_changed(p);
                }
            });
        }
        play_in::SET_CREATIVE_MODE_SLOT => {
            let slot = r.i16()?;
            let s = Stack::read_untrusted(r)?;
            if !e.creative() || s.count > s.max_stack() && !s.is_empty() {
                return Ok(());
            }
            if slot < 0 {
                e.drop_stack(w, s, false, true);
            } else if (1..=45).contains(&slot) {
                with(e, w, true, |c| {
                    c.set(slot as usize, s.clone());
                    c.m.remote[slot as usize] = Some(s);
                    c.sync();
                });
            }
        }
        play_in::SIGN_UPDATE => crate::interact::sign_written(e, w, r)?,
        play_in::PICK_ITEM_FROM_ENTITY => {
            let id = r.varint()?;
            crate::interact::pick_entity(e, w, id);
        }
        play_in::EDIT_BOOK => crate::interact::book_written(e, r)?,
        play_in::MOVE_VEHICLE => crate::entity::vehicle::moved(e, w, r)?,
        play_in::PADDLE_BOAT => {
            let (left, right) = (r.bool()?, r.bool()?);
            crate::entity::vehicle::paddled(e, w, left, right);
        }
        _ => {}
    }
    Ok(())
}

impl Ctx<'_> {
    /// Puts the price of the chosen trade into the first two slots.
    fn stock_up(&mut self) {
        for i in 0..2 {
            let mut s = self.m.own[i].take();
            let (from, to) = (self.m.first(), self.m.slots.len());
            self.move_to(&mut s, from, to, true);
            self.m.own[i] = s;
        }
        let prices = match self.m.at {
            Some(p) => crate::shops::prices(self.w, p, self.m.choice),
            None => crate::entity::mob::prices(self.w, self.m.with, self.m.choice),
        };
        for (i, price) in prices.into_iter().enumerate().filter(|(_, p)| !p.is_empty()) {
            if !self.m.own[i].is_empty() {
                continue;
            }
            for slot in self.m.first()..self.m.slots.len() {
                let s = self.get(slot);
                if !s.is(price.item) {
                    continue;
                }
                let mut s = s.clone();
                let limit = s.max_stack();
                self.m.own[i].absorb(&mut s, limit);
                self.set(slot, s);
            }
        }
    }
}

pub const SLOTS_IN_INVENTORY: usize = MAIN;

/// Washing a banner takes its last pattern off.
pub fn without_last_pattern(banner: &Stack) -> Option<Stack> {
    let Some(Value::Raw(old)) = banner.get(component::BANNER_PATTERNS) else { return None };
    let mut r = Reader::new(old);
    let n = r.varint().ok().filter(|n| *n > 0)?;
    let mut w = Writer::new();
    w.varint(n - 1);
    for _ in 1..n {
        w.varint(r.varint().ok()?).varint(r.varint().ok()?);
    }
    let mut s = banner.with_count(1);
    if n == 1 { s.unset(component::BANNER_PATTERNS) } else { s.set(component::BANNER_PATTERNS, Value::Raw(w.0.into())) }
    Some(s)
}
