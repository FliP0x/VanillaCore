//! What our own map mod hears about land and parties: a small protocol of our own, on one channel.
//!
//! Twice as simple as keeping a history: everybody remembers the land they were told about, and only gets
//! the regions that differ from it now.

use super::play::spelled;
use super::*;
use crate::game::Game;
use std::sync::Arc;
use vs_data::ids::play_out;
use vs_net::{Reader, Writer};

pub const CHANNEL: &str = "voxspire:map";
/// Version 2 added what the party screen needs, version 3 shared markers and portals, version 4
/// what became of things dropped by dying, which chunks take time, and what is in chests, version 5 places shown to the
/// party, questions, what is in a block, friends, and what is switched on. Both sides use the lower one of theirs.
const VERSION: i32 = 5;

/// To the client.
const HELLO: u8 = 0;
const REGION: u8 = 1;
const LIMITS: u8 = 2;
const PARTY: u8 = 3;
const ANSWER: u8 = 4;
const SOCIAL: u8 = 5;
const WORDS: u8 = 6;
const MARKS: u8 = 7;
const EXIT: u8 = 8;
const DEATHS: u8 = 9;
const HEAT: u8 = 10;
const FOUND: u8 = 11;
const PINGED: u8 = 12;
const ASKED: u8 = 13;
const ANSWERED: u8 = 14;
const LOOKED: u8 = 15;
const FRIENDS: u8 = 16;
const FEATURES: u8 = 17;
const STONES: u8 = 18;
const SEEN: u8 = 19;
const BILL: u8 = 20;
const KEPT: u8 = 21;
/// The answer to `PLAN`: the block, and all that would break, as distances from it.
const PLANNED: u8 = 22;
/// Containers in one packet.
const SHARE_OF_FOUND: usize = 200;

/// From the client, besides claiming: a command, an operator who goes somewhere, a marker for the party, one that is
/// taken back, where a portal leads, whether an operator wants to see which chunks take time, and what is in the
/// chests on somebody's land.
const ORDER: u8 = 5;
const GO: u8 = 6;
const SHARE: u8 = 7;
const TAKE_BACK: u8 = 8;
const PORTAL: u8 = 9;
const SHOW_HEAT: u8 = 10;
const FIND: u8 = 11;
/// Later: a place for the party, the answer to a question, and a block somebody looks at.
const PING: u8 = 12;
const REPLY: u8 = 13;
const LOOK: u8 = 14;
/// Whether the key for whole trees and veins is held.
const HOLD: u8 = 15;
/// The number of a waystone to go to.
const GO_STONE: u8 = 16;
/// Whether to do it or only to ask, a recipe, and how often.
const CRAFT: u8 = 17;
/// Whether the open chest takes part in that; true to change it.
const KEEP: u8 = 18;
/// A block: what else would break with it while the key is held.
const PLAN: u8 = 19;

/// Somebody whose game has the mod.
#[derive(Debug, Default)]
pub struct Told {
    version: i32,
    land: Option<Arc<Land>>,
    limits: Vec<u8>,
    party: Vec<u8>,
    social: Vec<u8>,
    marks: Vec<u8>,
    /// The deaths it knows, and in which tick it thinks they are over.
    deaths: Vec<(crate::losses::Death, i64)>,
    heat: bool,
    /// Chests that are being read from the disk, and when it last asked.
    search: Option<std::sync::mpsc::Receiver<Vec<crate::search::Found>>>,
    searched: i64,
    friends: Vec<u8>,
    features: Vec<u8>,
    stones: Vec<u8>,
    seen: Vec<u8>,
    pinged: i64,
    planned: i64,
}

fn packet(kind: u8) -> Writer {
    let mut w = Writer::packet(play_out::CUSTOM_PAYLOAD);
    w.str(CHANNEL).u8(kind);
    w
}

/// Tells a client that the server understands the mod.
pub fn offer() -> Writer {
    let mut w = Writer::packet(play_out::CUSTOM_PAYLOAD);
    w.str("minecraft:register").bytes(CHANNEL.as_bytes());
    w
}

/// 32 by 32 chunks: whose land there is, how it looks, and which of it each chunk is.
fn region(l: &Land, (d, x, z): (Dimension, i32, i32)) -> Writer {
    let mut w = packet(REGION);
    w.str(d.name()).i32(x).i32(z);
    let Some(cells) = l.regions.get(&(d, x, z)) else {
        w.varint(0);
        return w;
    };
    let mut kinds: Vec<u16> = cells.iter().copied().filter(|n| *n > 0).collect();
    kinds.sort_unstable();
    kinds.dedup();
    w.varint(kinds.len() as i32);
    for k in &kinds {
        let c = l.states[*k as usize - 1];
        let o = l.owners.get(&c.owner);
        let name = if c.owner == SERVER { "Server" } else { o.map_or("", |o| &o.name) };
        w.uuid(c.owner).str(name).str(o.map_or("", |o| &o.title)).i32(colour(c.owner, o)).bool(c.forced);
    }
    if !kinds.is_empty() {
        for c in cells.iter() {
            w.varint(kinds.binary_search(c).map_or(0, |i| i as i32 + 1));
        }
    }
    w
}

fn limits(l: &Land, who: u128) -> Writer {
    let o = l.owners.get(&who);
    let mut w = packet(LIMITS);
    w.varint(o.map_or(0, |o| o.chunks as i32)).varint(MOST_CLAIMS as i32).varint(o.map_or(0, |o| o.forced.len() as i32)).varint(MOST_FORCED as i32).varint(REACH);
    w
}

/// The markers of the party, and whether this member may remove them.
fn marks(l: &Land, who: u128) -> Writer {
    let mut w = packet(MARKS);
    let p = l.party_of(who);
    let all = p.map_or(&[][..], |p| &p.marks);
    let may = p.and_then(|p| p.member(who)).is_some_and(|m| m.rank >= Rank::Moderator);
    w.varint(all.len() as i32);
    for m in all {
        w.i32(m.id).str(&m.name).str(&m.author).str(m.world.name());
        m.at.iter().for_each(|v| _ = w.i32(*v));
        w.i32(m.colour).bool(may || m.by == who);
    }
    w
}

/// Containers with what is in them. After the last of them comes nothing more.
fn found(list: &[crate::search::Found], first: bool, last: bool) -> Vec<Writer> {
    let mut parts: Vec<&[crate::search::Found]> = list.chunks(SHARE_OF_FOUND).collect();
    if parts.is_empty() {
        parts.push(&[]);
    }
    let n = parts.len();
    parts.into_iter().enumerate().map(|(i, part)| {
        let mut w = packet(FOUND);
        w.bool(first && i == 0).bool(last && i + 1 == n).varint(part.len() as i32);
        for f in part {
            w.str(f.world.name()).i32(f.at.x).i32(f.at.y).i32(f.at.z).str(&f.kind).varint(f.items.len() as i32);
            f.items.iter().for_each(|(id, n)| _ = w.varint(*id as i32).varint(*n));
        }
        w
    }).collect()
}

/// Regions that somebody who knows `old` has to hear about.
fn changes(old: Option<&Land>, new: &Land) -> Vec<(Dimension, i32, i32)> {
    let Some(old) = old else { return new.regions.keys().copied().collect() };
    let looks = |a: &Owner, b: &Owner| a.name == b.name && a.title == b.title && a.colour == b.colour;
    let repainted = new.owners.iter().any(|(id, o)| old.owners.get(id).is_some_and(|b| !looks(o, b)));
    let mut out: Vec<_> = new.regions.iter().filter(|(k, r)| repainted || old.regions.get(k) != Some(r)).map(|(k, _)| *k).collect();
    out.extend(old.regions.keys().filter(|k| !new.regions.contains_key(k)));
    out
}

impl Game {
    /// A packet of our map mod.
    pub(crate) fn hear_map(&mut self, id: i32, data: &[u8]) {
        let mut r = Reader::new(data);
        let Ok(kind) = r.u8() else { return };
        let Some(g) = self.guests.get_mut(&id) else { return };
        if kind == HELLO {
            let version = r.varint().unwrap_or(0).min(VERSION);
            if g.map.is_none() && version > 0 {
                g.map = Some(Told { version, ..Told::default() });
                crate::say!("{} uses our map", g.name);
                let mut w = packet(HELLO);
                w.varint(version);
                self.send_to(id, &[w]);
            }
            return;
        }
        if g.map.is_none() {
            return;
        }
        if kind == ORDER {
            let Ok(line) = r.str(200) else { return };
            // Only what the screen is for. All other commands have their own way with its own checks.
            let Some((name @ ("oparties" | "oclaims" | "trade"), rest)) = line.split_once(' ') else { return };
            let who = g.name.clone();
            crate::note!("{who}: {line:?}");
            self.unite();
            let done = if name == "trade" { self.ask(id, rest, crate::ways::Wish::Trade) } else { commands::run(self, Some(id), name, rest) };
            let (good, text) = match done {
                Ok(t) => (true, t),
                Err(t) => (false, t),
            };
            self.answer_map(id, good, &text);
            return;
        }
        if kind == PING {
            let (Ok(x), Ok(y), Ok(z), Ok(what)) = (r.f64(), r.f64(), r.f64(), r.str(64)) else { return };
            let (who, name, what, now) = (g.who, g.name.clone(), what.to_owned(), self.world.env.game_time);
            let Some(t) = g.map.as_mut().filter(|t| now - t.pinged >= 5) else { return };
            t.pinged = now;
            self.ping(id, who, &name, [x, y, z], &what);
            return;
        }
        if kind == REPLY {
            let (Ok(n), Ok(yes)) = (r.i32(), r.bool()) else { return };
            let (good, text) = match self.reply(id, yes, None, Some(n)) {
                Ok(t) => (true, t),
                Err(t) => (false, t),
            };
            if !text.is_empty() {
                self.answer_map(id, good, &text);
            }
            return;
        }
        if kind == LOOK {
            let (Ok(x), Ok(y), Ok(z)) = (r.i32(), r.i32(), r.i32()) else { return };
            self.look_into(id, crate::pos::BlockPos::new(x, y, z));
            return;
        }
        if kind == GO_STONE {
            let Ok(n) = r.i32() else { return };
            let (good, text) = match self.go_to_waystone(id, n) {
                Ok(t) => (true, t),
                Err(t) => (false, t),
            };
            if !text.is_empty() {
                self.answer_map(id, good, &text);
            }
            return;
        }
        if kind == CRAFT {
            let (Ok(really), Ok(name), Ok(times)) = (r.bool(), r.str(100), r.varint()) else { return };
            let name = name.to_owned();
            let w = self.home(id);
            let Some(b) = w.with_entity(id, |w, e| (!e.is_dead()).then(|| crate::stock::craft(e, w, &name, times, really))).flatten() else { return };
            let mut o = packet(BILL);
            o.str(&name).varint(times).bool(really && b.why.is_none()).str(b.why.as_deref().unwrap_or_default()).varint(b.most).varint(b.parts.len() as i32);
            b.parts.iter().for_each(|p| [p.item as i32, p.own, p.chests, p.places, p.stays].iter().for_each(|n| _ = o.varint(*n)));
            self.send_to(id, &[o]);
            return;
        }
        if kind == KEEP {
            let change = r.bool().unwrap_or(false);
            let state = self.home(id).with_entity(id, |w, e| crate::stock::keep(e, w, change)).flatten();
            let mut o = packet(KEPT);
            o.u8(state.map_or(0, |on| if on { 1 } else { 2 }));
            self.send_to(id, &[o]);
            return;
        }
        if kind == PLAN {
            let (Ok(x), Ok(y), Ok(z)) = (r.i32(), r.i32(), r.i32()) else { return };
            let (p, now) = (crate::pos::BlockPos::new(x, y, z), self.world.env.game_time);
            let Some(t) = g.map.as_mut().filter(|t| now - t.planned >= 2) else { return };
            t.planned = now;
            let w = self.home(id);
            let mut l = w.entities.get(id).map_or(Vec::new(), |e| crate::gather::preview(e, w, p));
            l.retain(|q| [q.x - x, q.y - y, q.z - z].iter().all(|n| n.abs() < 128));
            let mut o = packet(PLANNED);
            o.i32(x).i32(y).i32(z).varint(l.len() as i32);
            l.iter().for_each(|q| _ = o.u8((q.x - x) as i8 as u8).u8((q.y - y) as i8 as u8).u8((q.z - z) as i8 as u8));
            self.send_to(id, &[o]);
            return;
        }
        if kind == HOLD {
            let on = r.bool().unwrap_or(false);
            if let Some(p) = self.home(id).entities.player(id) {
                p.eager = on;
            }
            return;
        }
        if kind == SHARE {
            let who = g.who;
            let mut read = || Some((r.str(48).ok()?.trim().to_owned(), Dimension::named(r.str(32).ok()?)?, [r.i32().ok()?, r.i32().ok()?, r.i32().ok()?], r.i32().ok()?));
            let Some((name, world, at, colour)) = read() else { return };
            let (good, text) = self.share(who, name, world, at, colour);
            self.answer_map(id, good, &text);
            return;
        }
        if kind == TAKE_BACK {
            let (who, Ok(n)) = (g.who, r.i32()) else { return };
            self.change_land(|l| {
                let Some(p) = l.party_mut(who) else { return };
                let may = p.member(who).is_some_and(|m| m.rank >= Rank::Moderator);
                p.marks.retain(|m| m.id != n || !may && m.by != who);
            });
            return;
        }
        if kind == PORTAL {
            let Some(d) = r.str(32).ok().and_then(Dimension::named) else { return };
            let (Ok(x), Ok(y), Ok(z)) = (r.i32(), r.i32(), r.i32()) else { return };
            // Only for portals there are, or it would be a way to look for those of others.
            let exit = self.portal_exit(d, crate::pos::BlockPos::new(x, y, z));
            let mut w = packet(EXIT);
            w.str(d.name()).i32(x).i32(y).i32(z);
            match exit {
                None => _ = w.u8(0),
                Some((to, p, there)) => _ = w.u8(if there { 1 } else { 2 }).str(to.name()).i32(p.x).i32(p.y).i32(p.z),
            }
            self.send_to(id, &[w]);
            return;
        }
        if kind == SHOW_HEAT {
            let on = r.bool().unwrap_or(false);
            let may = self.home(id).entities.player(id).is_some_and(|p| p.operator);
            if let Some(t) = self.guests.get_mut(&id).and_then(|g| g.map.as_mut()) {
                t.heat = on && may;
            }
            return;
        }
        if kind == FIND {
            let (who, now) = (g.who, self.world.env.game_time);
            let Some(t) = g.map.as_mut() else { return };
            // Reading many chunks takes a while, so only one search at a time.
            if t.search.is_some() || t.searched != 0 && now - t.searched < 10 {
                return;
            }
            t.searched = now;
            if !self.config.settings.chest_search {
                self.send_to(id, &found(&[], true, true));
                self.answer_map(id, false, "Searching chests is switched off on this server");
                return;
            }
            let (near, rest) = self.search_land(who);
            self.send_to(id, &found(&near, true, rest.is_none()));
            if let Some(t) = self.guests.get_mut(&id).and_then(|g| g.map.as_mut()) {
                t.search = rest;
            }
            return;
        }
        if kind == GO {
            let Some(to) = r.str(32).ok().and_then(Dimension::named) else { return };
            let (Ok(x), Ok(z), Ok(low), Ok(high)) = (r.i32(), r.i32(), r.i32(), r.i32()) else { return };
            if self.home(id).entities.player(id).is_some_and(|p| p.operator) {
                self.leaps.retain(|l| l.who != id);
                self.leaps.push(crate::travel::Leap { who: id, to, x, z, low, high });
            }
            return;
        }
        // Claiming: what to do, then the corners in chunks.
        let mut numbers = || Some([r.i32().ok()?, r.i32().ok()?, r.i32().ok()?, r.i32().ok()?]);
        let Some(area) = numbers().filter(|a| kind <= 4 && a[0] <= a[2] && a[1] <= a[3]) else { return };
        for n in self.claim_area(id, kind - 1, area) {
            let mut w = packet(ANSWER);
            w.bool(n.is_good()).str(n.text());
            self.send_to(id, &[w]);
        }
    }

    /// Whether some operator has the map of costly chunks open.
    pub(crate) fn map_wants_heat(&self) -> bool {
        self.guests.values().any(|g| g.map.as_ref().is_some_and(|m| m.heat))
    }

    /// Deaths, chests and costly chunks.
    fn tend_extras(&mut self, id: i32, who: u128) -> Vec<Writer> {
        let now = self.world.env.game_time;
        let deaths: Vec<crate::losses::Death> = self.deaths.iter().filter(|d| d.who == who).cloned().collect();
        let operator = self.home(id).entities.player(id).is_some_and(|p| p.operator);
        let Some(told) = self.guests.get_mut(&id).and_then(|g| g.map.as_mut()).filter(|t| t.version >= 4) else { return Vec::new() };
        let mut out = Vec::new();
        if now % 20 == 0 {
            let same = |d: &crate::losses::Death, (o, end): &(crate::losses::Death, i64)| {
                (d.at, d.world, d.running, &d.left) == (o.at, o.world, o.running, &o.left) && (!d.running || (now + d.ticks as i64 - end).abs() <= 20)
            };
            if deaths.len() != told.deaths.len() || !deaths.iter().zip(&told.deaths).all(|(d, o)| same(d, o)) {
                let mut w = packet(DEATHS);
                w.varint(deaths.len() as i32);
                for d in &deaths {
                    w.str(d.world.name()).i32(d.at.x).i32(d.at.y).i32(d.at.z).i32(d.ticks).bool(d.running).varint(d.left.len() as i32);
                    d.left.iter().for_each(|(i, n)| _ = w.varint(*i as i32).varint(*n));
                }
                out.push(w);
                told.deaths = deaths.into_iter().map(|d| (now + d.ticks as i64, d)).map(|(e, d)| (d, e)).collect();
            }
        }
        if let Some(s) = &told.search {
            match s.try_recv() {
                Ok(l) => {
                    out.extend(found(&l, false, true));
                    told.search = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    out.extend(found(&[], false, true));
                    told.search = None;
                }
                Err(_) => {}
            }
        }
        told.heat &= operator;
        if told.heat && now % 20 == 0 {
            for d in Dimension::all() {
                let mut w = packet(HEAT);
                let here = || self.heat.list.iter().filter(|h| h.0 == d);
                w.str(d.name()).varint(here().count() as i32);
                here().for_each(|(_, h)| _ = w.i32(h.at.x).i32(h.at.z).f32(h.cost).str(&h.why));
                out.push(w);
            }
        }
        out
    }

    /// Whether somebody's mod knows about a part of the protocol that came with a version.
    fn hears(&self, id: i32, version: i32) -> bool {
        self.guests.get(&id).and_then(|g| g.map.as_ref()).is_some_and(|t| t.version >= version)
    }

    /// Shows a question with keys to answer it. Without the mod it has to be asked in the chat.
    pub(crate) fn ask_on_screen(&mut self, id: i32, n: i32, text: &str) -> bool {
        if !self.hears(id, 5) {
            return false;
        }
        let mut w = packet(ASKED);
        w.i32(n).str(text).varint(crate::ways::PATIENCE as i32);
        self.send_to(id, &[w]);
        true
    }

    pub(crate) fn take_question(&mut self, id: i32, n: i32) {
        if self.hears(id, 5) {
            let mut w = packet(ANSWERED);
            w.i32(n);
            self.send_to(id, &[w]);
        }
    }

    /// Shows a place to everybody in the party for a moment.
    fn ping(&mut self, id: i32, who: u128, name: &str, at: [f64; 3], what: &str) {
        if !self.config.settings.pings {
            return self.answer_map(id, false, "Showing places is switched off on this server");
        }
        let Some(e) = self.entity(id) else { return };
        if !at.iter().all(|c| c.is_finite()) || crate::geo::dist2(e.pos, at) > 512.0 * 512.0 || what.chars().any(char::is_control) {
            return;
        }
        let land = self.land.clone();
        let Some(p) = land.party_of(who) else { return self.answer_map(id, false, "Only your party would see this, and you are in none. U opens the party screen") };
        let mut w = packet(PINGED);
        let world = self.home(id).env.dimension;
        w.str(name).str(world.name()).f64(at[0]).f64(at[1]).f64(at[2]).str(what).i32(colour(who, land.owners.get(&who)));
        for m in &p.members {
            if let Some(to) = self.guest(m.id).filter(|to| self.hears(*to, 5)) {
                self.send_to(to, std::slice::from_ref(&w));
            }
        }
    }

    /// Tells somebody what is in the block in front of them, unless it is none of their business.
    fn look_into(&mut self, id: i32, p: crate::pos::BlockPos) {
        use crate::block_entity::Work;
        use crate::pos::PosExt;
        if !self.config.settings.look_info || !self.hears(id, 5) {
            return;
        }
        let home = self.home(id);
        let Some(e) = home.entities.get(id).filter(|e| !e.is_dead() && crate::geo::dist2(e.pos, p.center()) < 256.0) else { return };
        let who = e.uuid;
        let mut w = packet(LOOKED);
        w.i32(p.x).i32(p.y).i32(p.z);
        // What a shop sells is meant to be seen.
        if home.loaded(p) && home.shop_runs(p) && let Some((_, s)) = home.shop_at(p) {
            let (stock, owner) = (home.shop_stock(p), home.land.owners.get(&s.owner).map_or(String::new(), |o| o.name.clone()));
            w.u8(3).str(&owner).bool(s.owner == who).varint(s.offers.len() as i32);
            for (i, d) in s.offers.iter().enumerate() {
                [&d.goods, &d.price, &d.also].into_iter().for_each(|s| _ = w.varint(s.item as i32).varint(s.count));
                w.bool(stock.get(i) == Some(&1));
            }
            self.send_to(id, &[w]);
            return;
        }
        let closed = !home.loaded(p) || home.protected(p, who) && !home.may_open(p, who);
        let holder = if closed { None } else { home.holder_at(p, false) };
        let data = home.block_data(p).and_then(|d| d.items());
        match (holder, data) {
            (Some(_), Some(i)) if matches!(i.work, Work::Oven(_)) => {
                let Work::Oven(o) = &i.work else { return };
                w.u8(1);
                i.slots.iter().take(3).for_each(|s| _ = w.varint(s.item as i32).varint(s.count));
                // Seconds left for this item, and for the fire.
                w.varint(if o.lit > 0 { (o.cook_total - o.cook).max(0) } else { -1 }).varint(o.lit);
            }
            // What nobody has opened yet stays a surprise.
            (Some(_), Some(i)) if i.loot.is_some() => _ = w.u8(0),
            (Some(h), Some(_)) => {
                let n = home.holder_size(h);
                let full = (0..n).filter(|i| !home.holder_slot(h, *i).is_empty()).count();
                w.u8(2).varint(full as i32).varint(n as i32);
            }
            _ => _ = w.u8(0),
        }
        self.send_to(id, &[w]);
    }

    /// Who may use somebody's land, and what this server has switched on.
    fn standing(&self, l: &Land, who: u128) -> (Writer, Writer) {
        let mut f = packet(FRIENDS);
        let all = l.owners.get(&who).map_or(&[][..], |o| &o.friends);
        f.varint(all.len() as i32);
        all.iter().for_each(|o| _ = f.str(&o.name).u8(o.trust as u8));
        let s = &self.config.settings;
        let on = [s.pings, s.look_info, s.trading, s.shops, s.craft_chests, s.felling, s.veins, s.waystones, s.structures, s.homes, s.chest_search, s.felling || s.veins];
        let mut w = packet(FEATURES);
        w.i32(on.iter().enumerate().fold(0, |a, (i, on)| a | (*on as i32) << i)).varint(s.craft_reach);
        (f, w)
    }

    /// Waystones that somebody knows, and structures they have been in.
    fn places_on_map(&self, who: u128) -> (Writer, Writer) {
        let (mut w, mut s) = (packet(STONES), packet(SEEN));
        let set = &self.config.settings;
        let me = self.people.get(&who);
        let known: Vec<_> = self.waystones.iter().filter(|s| set.waystones && me.is_some_and(|p| p.stones.contains(&s.id))).collect();
        w.varint(known.len() as i32);
        known.iter().for_each(|o| _ = w.i32(o.id).str(&o.name).str(o.world.name()).i32(o.at.x).i32(o.at.y).i32(o.at.z).bool(o.owner == who));
        let seen = me.filter(|_| set.structures).map_or(&[][..], |p| &p.seen);
        s.varint(seen.len() as i32);
        seen.iter().for_each(|o| _ = s.str(&o.kind).str(o.world.name()).i32(o.x).i32(o.z));
        (w, s)
    }

    pub(super) fn answer_map(&mut self, id: i32, good: bool, text: &str) {
        let mut w = packet(WORDS);
        w.bool(good).str(text);
        self.send_to(id, &[w]);
    }

    /// Shows a place to the whole party.
    fn share(&mut self, who: u128, name: String, world: Dimension, at: [i32; 3], colour: i32) -> (bool, String) {
        let Some(p) = self.land.party_of(who) else { return (false, "You are not in a party".into()) };
        let author = p.member(who).map(|m| m.name.clone()).unwrap_or_default();
        if name.is_empty() || name.chars().any(|c| c.is_control() || c == '\u{a7}') {
            return (false, "That is not a possible name".into());
        }
        if p.marks.iter().any(|m| (m.world, m.at, &m.name) == (world, at, &name)) {
            return (false, "The party has this marker already".into());
        }
        if p.marks.len() >= MOST_MARKS {
            return (false, "The party has too many markers already".into());
        }
        let (party, id) = (p.id, p.marks.iter().map(|m| m.id).max().unwrap_or(0) + 1);
        let text = format!("{author} shared the marker {name}");
        self.change_land(|l| _ = l.party_mut(who).map(|p| p.marks.push(Mark { id, name, by: who, author, world, at, colour })));
        self.tell_party(party, &text);
        (true, "Shared with your party".into())
    }

    /// Everything the map of one player does not know yet.
    pub(super) fn tend_map(&mut self, id: i32) {
        let Some(g) = self.guests.get(&id) else { return };
        let Some(told) = &g.map else { return };
        let (who, land) = (g.who, self.land.clone());
        let mut out = Vec::new();
        let news = told.land.as_ref().is_none_or(|l| !Arc::ptr_eq(l, &land));
        if news {
            out.extend(changes(told.land.as_deref(), &land).into_iter().map(|k| region(&land, k)));
        }
        let limits = limits(&land, who);
        let party = self.party_on_map(&land, who);
        let (new_limits, new_party) = (limits.0 != told.limits, party.0 != told.party);
        let (version, old_social) = (told.version, told.social.clone());
        let marks = (version >= 3).then(|| marks(&land, who)).filter(|m| m.0 != told.marks);
        out.extend(marks.clone());
        if new_limits {
            out.push(limits.clone());
        }
        if new_party {
            out.push(party.clone());
        }
        let social = (version >= 2).then(|| self.social_on_map(&land, id, who)).filter(|s| s.0 != old_social);
        out.extend(social.clone());
        if let Some(told) = self.guests.get_mut(&id).and_then(|g| g.map.as_mut()) {
            if let Some(s) = social {
                told.social = s.0.to_vec();
            }
            if let Some(m) = marks {
                told.marks = m.0.to_vec();
            }
            told.land = Some(land);
            if new_limits {
                told.limits = limits.0.to_vec();
            }
            if new_party {
                told.party = party.0.to_vec();
            }
        }
        if version >= 5 {
            let (friends, features) = self.standing(&self.land, who);
            let (stones, seen) = self.places_on_map(who);
            if let Some(t) = self.guests.get_mut(&id).and_then(|g| g.map.as_mut()) {
                for (new, old) in [(friends, &mut t.friends), (features, &mut t.features), (stones, &mut t.stones), (seen, &mut t.seen)] {
                    if new.0 != *old {
                        *old = new.0.to_vec();
                        out.push(new);
                    }
                }
            }
        }
        out.extend(self.tend_extras(id, who));
        if !out.is_empty() {
            self.send_to(id, &out);
        }
    }

    /// What the party screen shows besides: invitations, allies, and the player's own land.
    fn social_on_map(&mut self, l: &Land, id: i32, who: u128) -> Writer {
        let mut w = packet(SOCIAL);
        let p = l.party_of(who);
        w.str(p.and_then(|p| p.name.as_deref()).unwrap_or(""));
        let invites = p.map_or(&[][..], |p| &p.invites);
        w.varint(invites.len() as i32);
        invites.iter().for_each(|(id, name)| _ = w.str(&spelled(*id)).str(name));
        // Allies go by their owner, whom the command to part with them takes.
        let allies: Vec<&Party> = p.iter().flat_map(|p| &p.allies).filter_map(|a| l.parties.get(a)).collect();
        w.varint(allies.len() as i32);
        allies.iter().for_each(|a| _ = w.str(&a.owner().name).str(&a.title()));
        let mut callers: Vec<&Party> = l.parties.values().filter(|p| p.invites.iter().any(|i| i.0 == who)).collect();
        callers.sort_unstable_by_key(|p| p.id);
        w.varint(callers.len() as i32);
        callers.iter().for_each(|c| _ = w.str(&spelled(c.id)).str(&c.title()));
        let o = l.owners.get(&who);
        w.str(o.map_or("", |o| &o.title)).i32(colour(who, o)).u8(o.map_or(0, |o| o.allows));
        let server = self.guests.get(&id).is_some_and(|g| g.for_server);
        w.bool(server).bool(l.admins.contains(&who)).bool(self.home(id).entities.player(id).is_some_and(|p| p.operator));
        w
    }

    /// The party's name and its members, with their places if they are online.
    fn party_on_map(&self, l: &Land, who: u128) -> Writer {
        let mut w = packet(PARTY);
        let Some(p) = l.party_of(who) else {
            w.str("").varint(0);
            return w;
        };
        w.str(&p.title()).varint(p.members.len() as i32);
        for m in &p.members {
            w.str(&spelled(m.id)).str(&m.name).u8(m.rank as u8);
            let at = l.online.iter().find(|o| o.1 == m.id).and_then(|o| self.islands().find_map(|w| Some((w.env.dimension, w.entities.get(o.0)?.pos))));
            w.bool(at.is_some());
            if let Some((d, [x, y, z])) = at {
                // Half blocks are fine enough, and spare those who stand still a packet.
                let half = |v: f64| (v * 2.0).round() / 2.0;
                w.str(d.name()).f64(half(x)).f64(half(y)).f64(half(z));
            }
        }
        w
    }
}
