//! Shops: a chest whose owner says what it sells, and for how much.
//!
//! Customers see the window they know from villagers. Goods come out of the chest and the payment goes into it, in
//! one step, so nothing can be bought that is not there or that cannot be paid for.

use crate::blocks::container::Holder;
use crate::entity::Entity;
use crate::game::Game;
use crate::item::Stack;
use crate::pos::{BlockPos, PosExt};
use crate::world::World;
use vs_data::ids::{Kind, play_out, sound};
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

/// Offers in one chest.
pub const MOST: usize = 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Deal {
    pub goods: Stack,
    pub price: Stack,
    pub also: Stack,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shop {
    pub owner: u128,
    pub offers: Vec<Deal>,
}

crate::saved!(Deal { goods, price, also });
crate::saved!(Shop { owner, offers });
crate::saved!(Sale { owner, buyer, goods, price, also });

/// What somebody has bought, for the owner to hear.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sale {
    pub owner: u128,
    pub buyer: String,
    pub goods: Stack,
    pub price: Stack,
    pub also: Stack,
}

pub fn named(s: &Stack) -> String {
    let n = s.info().name.replace('_', " ");
    format!("{} {n}", s.count)
}

impl Sale {
    pub fn text(&self) -> String {
        let also = if self.also.is_empty() { String::new() } else { format!(" and {}", named(&self.also)) };
        format!("{} bought {} for {}{also}", self.buyer, named(&self.goods), named(&self.price))
    }

    /// Adds another sale of the same kind.
    pub fn absorb(&mut self, o: &Sale) -> bool {
        let same = self.owner == o.owner && self.buyer == o.buyer && self.goods.same(&o.goods) && self.price.same(&o.price) && (self.also.is_empty() && o.also.is_empty() || self.also.same(&o.also));
        if same {
            self.goods.count += o.goods.count;
            self.price.count += o.price.count;
            self.also.count += o.also.count;
        }
        same
    }
}

fn put(slots: &mut [Stack], mut s: Stack) -> bool {
    for t in slots.iter_mut() {
        if t.is_empty() || !t.same(&s) {
            continue;
        }
        let n = (t.max_stack() - t.count).min(s.count).max(0);
        t.count += n;
        s.shrink(n);
        if s.is_empty() {
            return true;
        }
    }
    for t in slots.iter_mut().filter(|t| t.is_empty()) {
        let most = s.max_stack();
        *t = s.split(most);
        if s.is_empty() {
            return true;
        }
    }
    s.is_empty()
}

fn take(slots: &mut [Stack], s: &Stack) -> bool {
    let mut n = s.count;
    for t in slots.iter_mut().filter(|t| t.same(s) && !t.is_empty()) {
        n -= t.split(n).count;
        if n <= 0 {
            return true;
        }
    }
    false
}

/// What the chest holds after the deal, if it is possible.
fn after(slots: &[Stack], d: &Deal) -> Option<Vec<Stack>> {
    let mut l = slots.to_vec();
    let ok = !d.goods.is_empty() && !d.price.is_empty() && take(&mut l, &d.goods) && put(&mut l, d.price.clone()) && (d.also.is_empty() || put(&mut l, d.also.clone()));
    ok.then_some(l)
}

impl Deal {
    fn paid_by(&self, a: &Stack, b: &Stack) -> bool {
        let covers = |s: &Stack, p: &Stack| if p.is_empty() { s.is_empty() } else { s.same(p) && s.count >= p.count };
        covers(a, &self.price) && covers(b, &self.also)
    }
}

impl World {
    /// The shop in a chest, and the blocks the chest consists of.
    pub fn shop_at(&self, p: BlockPos) -> Option<(Vec<BlockPos>, &Shop)> {
        let parts = match self.holder_at(p, false)? {
            Holder::Block(a) => vec![a],
            Holder::Pair(a, b) => vec![a, b],
            _ => return None,
        };
        let shop = parts.iter().find_map(|q| self.block_data(*q)?.items()?.shop.as_deref())?;
        Some((parts, shop))
    }

    /// Whether shops work here: only on claimed land, where nobody can empty the chest.
    pub fn shop_runs(&self, p: BlockPos) -> bool {
        self.env.set.shops && !self.land.off && self.land.at((self.env.dimension, p.chunk())).is_some()
    }

    /// Whether a click on this block is meant for the shop. Whoever may use the chest itself reaches the other one by
    /// sneaking.
    pub fn is_customer(&self, p: BlockPos, e: &Entity) -> bool {
        let Some((_, s)) = self.shop_at(p).filter(|(_, s)| !s.offers.is_empty() && self.shop_runs(p)) else { return false };
        let allowed = !self.protected(p, e.uuid) || self.may_open(p, e.uuid);
        let sneaks = e.flags.sneaking && e.player().is_some_and(|p| p.inv.hand(false).is_empty() && p.inv.hand(true).is_empty());
        !e.is_spectator() && if s.owner == e.uuid { sneaks } else { !allowed || !e.flags.sneaking }
    }

    fn shelf(&self, p: BlockPos) -> Vec<Stack> {
        self.holder_at(p, false).map_or(Vec::new(), |h| (0..self.holder_size(h)).map(|i| self.holder_slot(h, i).clone()).collect())
    }

    /// Which offers can be bought right now.
    pub fn shop_stock(&self, p: BlockPos) -> Vec<i32> {
        let Some((_, s)) = self.shop_at(p).filter(|_| self.shop_runs(p)) else { return Vec::new() };
        let shelf = self.shelf(p);
        s.offers.iter().map(|d| after(&shelf, d).is_some() as i32).collect()
    }
}

/// The offer that this payment is for. Zero is what clients choose before anybody has.
fn wanted(s: &Shop, choice: i32, own: &[Stack]) -> Option<usize> {
    let pays = |d: &Deal| d.paid_by(&own[0], &own[1]);
    let chosen = choice.max(0) as usize;
    if choice > 0 && s.offers.get(chosen).is_some_and(pays) {
        return Some(chosen);
    }
    s.offers.iter().position(pays)
}

pub fn result(w: &World, p: BlockPos, choice: i32, own: &[Stack]) -> Stack {
    let Some((_, s)) = w.shop_at(p).filter(|_| w.shop_runs(p)) else { return Stack::EMPTY };
    let Some(d) = wanted(s, choice, own).map(|i| &s.offers[i]) else { return Stack::EMPTY };
    after(&w.shelf(p), d).map_or(Stack::EMPTY, |_| d.goods.clone())
}

pub fn prices(w: &World, p: BlockPos, choice: i32) -> [Stack; 2] {
    let d = w.shop_at(p).and_then(|(_, s)| s.offers.get(choice.max(0) as usize));
    d.map_or([Stack::EMPTY, Stack::EMPTY], |d| [d.price.clone(), d.also.clone()])
}

/// The customer takes the goods: they leave the chest, and the payment goes in.
pub fn sold(e: &mut Entity, w: &mut World, p: BlockPos, choice: i32, own: &mut [Stack]) {
    let Some((owner, d)) = w.shop_at(p).and_then(|(_, s)| Some((s.owner, s.offers[wanted(s, choice, own)?].clone()))) else { return };
    let (Some(h), shelf) = (w.holder_at(p, false), w.shelf(p)) else { return };
    let Some(new) = after(&shelf, &d) else { return };
    own[0].shrink(d.price.count);
    own[1].shrink(d.also.count);
    for (i, (old, new)) in shelf.into_iter().zip(new).enumerate() {
        if old != new {
            w.set_holder_slot(h, i, new);
        }
    }
    w.holder_changed(h);
    w.sound(None, p, sound::ENTITY_VILLAGER_YES, 0.5, 1.2);
    let buyer = e.player().map(|p| p.profile.name.clone()).unwrap_or_default();
    let new = Sale { owner, buyer, goods: d.goods, price: d.price, also: d.also };
    if !w.sales.iter_mut().any(|s| s.absorb(&new)) {
        w.sales.push(new);
    }
}

/// Tells the client what there is, sold out or not.
pub fn show(e: &mut Entity, w: &World, p: BlockPos, menu: u8, stock: &[i32]) {
    let Some((_, s)) = w.shop_at(p) else { return };
    let mut o = Writer::packet(play_out::MERCHANT_OFFERS);
    o.varint(menu as i32).varint(s.offers.len() as i32);
    for (i, d) in s.offers.iter().enumerate() {
        let there = stock.get(i) == Some(&1);
        o.varint(d.price.item as i32).varint(d.price.count).varint(0);
        d.goods.write(&mut o);
        o.bool(!d.also.is_empty());
        if !d.also.is_empty() {
            o.varint(d.also.item as i32).varint(d.also.count).varint(0);
        }
        // Used up or not, how often, how often at most, experience, extra price, its factor, demand.
        o.bool(!there).i32(!there as i32).i32(1).i32(0).i32(0).f32(0.0).i32(0);
    }
    o.varint(1).varint(0).bool(false).bool(false);
    e.p().send(&o);
}

/// Puts new offers into a chest, or takes the shop away if there are none.
pub fn set_up(w: &mut World, p: BlockPos, owner: u128, offers: Vec<Deal>) {
    let offers: Vec<Deal> = offers.into_iter().filter(|d| !d.goods.is_empty() && !d.price.is_empty()).collect();
    let (parts, owner) = match w.shop_at(p) {
        Some((parts, s)) => (parts, s.owner),
        None => (vec![p], owner),
    };
    for (i, q) in parts.iter().enumerate() {
        if let Some(items) = w.block_entity(*q).and_then(|d| d.data.items_mut()) {
            items.shop = (i == 0 && !offers.is_empty()).then(|| Box::new(Shop { owner, offers: offers.clone() }));
        }
        w.block_entity_changed(*q);
    }
    crate::float::over_shop(w, parts[0]);
}

impl Game {
    /// `/shop`: for the chest that is open or in front of the player.
    pub(crate) fn shop_command(&mut self, id: i32) -> Result<String, String> {
        if !self.config.settings.shops {
            return Err("Shops are switched off on this server".into());
        }
        let land = self.land.clone();
        let w = self.home(id);
        let e = w.entities.get(id).ok_or("Only players can use this")?;
        let who = e.uuid;
        let open = e.player().and_then(|p| p.menu.as_ref()).and_then(|m| m.at);
        let (from, way) = (e.eyes(), e.look());
        let to = [from[0] + way[0] * 5.0, from[1] + way[1] * 5.0, from[2] + way[2] * 5.0];
        let seen = || w.trace(from, to, crate::entity::physics::Aim::Outline, crate::entity::physics::Mover3::NOBODY).map(|h| h.block);
        let p = open.or_else(seen).ok_or("Look at a chest first")?;
        let good = matches!(w.get(p).kind(), Kind::ChestBlock | Kind::TrappedChestBlock | Kind::CopperChestBlock | Kind::WeatheringCopperChestBlock | Kind::BarrelBlock);
        if !good || w.holder_at(p, false).is_none() || !e.reaches(p, 1.0) {
            return Err("Look at a chest or barrel, or open it, and type /shop".into());
        }
        let Some(c) = land.at((w.env.dimension, p.chunk())).filter(|_| !land.off) else {
            return Err("Shops only work on claimed land, or anybody could empty the chest. Claim this place on the map first".into());
        };
        if w.protected(p, who) && !w.trusted(p, who, crate::claims::Trust::Shops) {
            return Err("The owner of this land has to trust you with shops: /trust <your name> shops".into());
        }
        let operator = e.player().is_some_and(|p| p.operator);
        if let Some((_, s)) = w.shop_at(p) && s.owner != who && c.owner != who && !operator {
            return Err("This shop belongs to somebody else".into());
        }
        if w.block_data(p).and_then(|d| d.items()).is_some_and(|i| i.loot.is_some()) {
            return Err("Nobody has looked into this chest yet. Open it first".into());
        }
        w.with_entity(id, |w, e| crate::menu::open_shelf(e, w, p));
        Ok(String::new())
    }

    /// Once a second: owners hear what was sold.
    pub(crate) fn tend_sales(&mut self) {
        let sales: Vec<Sale> = self.islands_mut().flat_map(|w| std::mem::take(&mut w.sales)).collect();
        for s in sales {
            crate::say!("{} in a shop", s.text());
            match self.guest(s.owner) {
                Some(id) => {
                    if let Some(p) = self.home(id).entities.player(id) {
                        p.tell(told(&s));
                    }
                }
                None => {
                    let all = &mut self.person(s.owner).sales;
                    if !all.iter_mut().any(|o| o.absorb(&s)) && all.len() < 50 {
                        all.push(s);
                    }
                }
            }
        }
    }
}

pub fn told(s: &Sale) -> Nbt {
    Compound::new().with("text", s.text()).with("color", "gold").into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use vs_data::ids::item;

    #[test]
    fn deals_need_goods_and_room() {
        crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
        let d = Deal { goods: Stack::new(item::DIAMOND, 3), price: Stack::new(item::EMERALD, 5), also: Stack::EMPTY };
        let full = |n| Stack::new(item::DIAMOND, n);
        assert!(after(&[full(2), Stack::EMPTY], &d).is_none());
        // No room for the payment, until the goods leave a slot free.
        assert!(after(&[full(64)], &d).is_none());
        let new = after(&[full(3)], &d).unwrap();
        assert!(new[0].is(item::EMERALD) && new[0].count == 5);
        let new = after(&[full(2), full(2)], &d).unwrap();
        assert_eq!(new.iter().map(|s| s.count).sum::<i32>(), 6);
        // Somebody who pays less or with something else gets nothing.
        assert!(!d.paid_by(&Stack::new(item::EMERALD, 4), &Stack::EMPTY));
        assert!(!d.paid_by(&Stack::new(item::EMERALD, 5), &Stack::new(item::STONE, 1)));
        assert!(d.paid_by(&Stack::new(item::EMERALD, 6), &Stack::EMPTY));
    }
}
