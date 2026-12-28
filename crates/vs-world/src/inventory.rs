//! What a player carries.

use crate::entity::living::Gear;
use crate::item::Stack;

pub const MAIN: usize = 36;
pub const OFF_HAND: usize = 40;

/// Slots 0 to 8 are the hotbar, 9 to 35 the rest, 36 to 39 armour from feet to head, 40 the off hand,
/// 41 and 42 unused by players.
#[derive(Clone, Debug)]
pub struct Inventory {
    pub slots: [Stack; 43],
    pub selected: usize,
}

impl Default for Inventory {
    fn default() -> Self {
        Self { slots: std::array::from_fn(|_| Stack::EMPTY), selected: 0 }
    }
}

impl Inventory {
    fn slot_of(&self, g: Gear) -> usize {
        match g {
            Gear::Hand => self.selected,
            Gear::OffHand => OFF_HAND,
            Gear::Feet => 36,
            Gear::Legs => 37,
            Gear::Chest => 38,
            Gear::Head => 39,
            Gear::Body => 41,
            Gear::Saddle => 42,
        }
    }

    #[inline]
    pub fn gear(&self, g: Gear) -> &Stack {
        &self.slots[self.slot_of(g)]
    }

    pub fn gear_mut(&mut self, g: Gear) -> Option<&mut Stack> {
        let i = self.slot_of(g);
        Some(&mut self.slots[i])
    }

    /// Armour from feet (0) to head (3).
    pub fn armor(&self, i: usize) -> &Stack {
        &self.slots[36 + i]
    }

    pub fn held(&self) -> &Stack {
        &self.slots[self.selected]
    }

    pub fn hand(&self, off: bool) -> &Stack {
        if off { &self.slots[OFF_HAND] } else { self.held() }
    }

    pub fn hand_mut(&mut self, off: bool) -> &mut Stack {
        let i = if off { OFF_HAND } else { self.selected };
        &mut self.slots[i]
    }

    pub fn free_slot(&self) -> Option<usize> {
        self.slots[..MAIN].iter().position(Stack::is_empty)
    }

    pub fn room_for(&self, s: &Stack) -> Option<usize> {
        let fits = |i: &usize| {
            let t = &self.slots[*i];
            t.same(s) && t.count < t.max_stack()
        };
        [self.selected, OFF_HAND].into_iter().chain(0..MAIN).find(fits)
    }

    /// `Inventory.add`: takes as much of `s` as fits. Returns whether anything was taken.
    pub fn add(&mut self, s: &mut Stack, creative: bool) -> bool {
        if s.is_empty() {
            return false;
        }
        let before = s.count;
        if s.damage() > 0 {
            if let Some(i) = self.free_slot() {
                self.slots[i] = s.take();
            }
        } else {
            while !s.is_empty() {
                let Some(i) = self.room_for(s).or_else(|| self.free_slot()) else { break };
                let limit = s.max_stack();
                if !self.slots[i].absorb(s, limit) {
                    break;
                }
            }
        }
        if s.count == before && creative {
            *s = Stack::EMPTY;
        }
        s.count < before
    }

    pub fn find(&self, s: &Stack) -> Option<usize> {
        self.slots[..MAIN].iter().position(|t| !t.is_empty() && t.same(s))
    }

    pub fn best_hotbar_slot(&self) -> usize {
        let order = (0..9).map(|i| (self.selected + i) % 9);
        let empty = order.clone().find(|i| self.slots[*i].is_empty());
        empty.or_else(|| order.clone().find(|i| self.slots[*i].enchantments().is_empty())).unwrap_or(self.selected)
    }

    pub fn count(&self, item: u16) -> i32 {
        self.slots.iter().filter(|s| s.is(item)).map(|s| s.count).sum()
    }
}
