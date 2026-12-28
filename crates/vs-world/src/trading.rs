//! Two players trade: both put things in, and both have to agree to exactly what lies there.
//!
//! What somebody puts in stays theirs until the deal, in their own menu, and goes back to them however it ends. Each
//! agreement remembers what both sides saw, so it counts for nothing else.

use crate::entity::Entity;
use crate::game::Game;
use crate::geo::dist2;
use crate::item::Stack;
use crate::menu::{self, Board};
use vs_data::ids::{item, sound};
use vs_net::nbt::Compound;

/// Slots of each side.
pub const SIDE: usize = 18;
/// Blocks between the two.
const NEAR: f64 = 8.0;
/// Ticks after a change before anybody can agree, so that nobody agrees to what they have not seen yet.
pub const LOOK: i64 = 30;

/// Two who trade.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Table(i32, i32);

/// One side of it, in the menu.
#[derive(Clone, Debug, Default)]
pub struct Seat {
    pub partner: String,
    /// What lay there when they agreed: their own things and those of the other.
    pub agreed: Option<(Vec<Stack>, Vec<Stack>)>,
    /// When anything last changed.
    pub changed: i64,
    pub theirs_agreed: bool,
}

fn can_trade(e: &Entity) -> bool {
    !e.is_dead() && !e.is_spectator() && !e.away
}

/// Whether everything fits into the bag of somebody.
fn fits(e: &Entity, goods: &[Stack]) -> bool {
    let Some(p) = e.player() else { return false };
    let mut inv = p.inv.clone();
    goods.iter().filter(|s| !s.is_empty()).all(|s| {
        let mut s = s.clone();
        inv.add(&mut s, false);
        s.is_empty()
    })
}

impl Game {
    /// Whether two players stand close enough. There is no trading over a distance.
    pub(crate) fn may_trade(&self, a: i32, b: i32) -> Result<(), String> {
        if !self.config.settings.trading {
            return Err("Trading is switched off on this server".into());
        }
        let world = |id| self.islands().find(|w| w.entities.has(id)).map(|w| w.env.dimension);
        let (Some(x), Some(y)) = (self.entity(a), self.entity(b)) else { return Err("One of you is not here".into()) };
        if !can_trade(x) || !can_trade(y) {
            return Err("One of you cannot trade right now".into());
        }
        if world(a) != world(b) || dist2(x.pos, y.pos) > NEAR * NEAR {
            return Err("You have to stand next to each other to trade".into());
        }
        Ok(())
    }

    pub(crate) fn begin_trade(&mut self, a: i32, b: i32) -> Result<String, String> {
        self.may_trade(a, b)?;
        if self.tables.iter().any(|t| [t.0, t.1].iter().any(|i| *i == a || *i == b)) {
            return Err("One of you is trading already".into());
        }
        self.unite();
        let name = |g: &Game, id| g.guests.get(&id).map(|g| g.name.clone()).unwrap_or_default();
        let names = [name(self, a), name(self, b)];
        for (me, other, partner) in [(a, b, &names[1]), (b, a, &names[0])] {
            self.home(me).with_entity(me, |w, e| menu::open_trade(e, w, other, partner));
        }
        crate::say!("{} and {} trade", names[0], names[1]);
        self.tables.push(Table(a, b));
        Ok(String::new())
    }

    /// Every tick: both see the same, and once both agree to it, the things change hands.
    pub(crate) fn tend_tables(&mut self) {
        if self.tables.is_empty() {
            return;
        }
        let now = self.world.env.game_time;
        for t in std::mem::take(&mut self.tables) {
            let pair = [(t.0, t.1), (t.1, t.0)];
            let side = |g: &Game, (me, other): (i32, i32)| {
                let m = g.entity(me)?.player()?.menu.as_ref()?;
                matches!(&m.board, Some(Board::Trade(_)) if m.with == Some(other)).then(|| m.own[..SIDE].to_vec())
            };
            let (a, b) = (side(self, pair[0]), side(self, pair[1]));
            let (Some(a), Some(b), Ok(())) = (&a, &b, self.may_trade(t.0, t.1)) else {
                // One of them left. The other one's things go back as well.
                for ((me, _), there) in pair.into_iter().zip([a.is_some(), b.is_some()]) {
                    self.home(me).with_entity(me, |w, e| {
                        if there {
                            menu::close(e, w, true);
                        }
                        e.p().hint(Compound::new().with("text", "The trade was called off").with("color", "red").into());
                    });
                }
                continue;
            };
            let sides = [(a, b), (b, a)];
            let agreed: Vec<bool> = pair.iter().zip(sides).map(|((me, _), (mine, theirs))| {
                let m = self.entity(*me).and_then(|e| e.player()?.menu.as_ref());
                matches!(m.map(|m| &m.board), Some(Some(Board::Trade(s))) if s.agreed.as_ref().is_some_and(|(x, y)| x == mine && y == theirs))
            }).collect();
            if agreed == [true, true] {
                let room = [self.entity(t.0).is_some_and(|e| fits(e, b)), self.entity(t.1).is_some_and(|e| fits(e, a))];
                if room == [true, true] {
                    self.swap(t, a.clone(), b.clone());
                    continue;
                }
                for (i, (me, _)) in pair.into_iter().enumerate() {
                    let text = if !room[i] { "You have no room for all of that" } else { "The other one has no room for all of that" };
                    if let Some(p) = self.home(me).entities.player(me) {
                        p.hint(Compound::new().with("text", text).with("color", "red").into());
                        if let Some(Board::Trade(s)) = p.menu.as_mut().and_then(|m| m.board.as_mut()) {
                            s.agreed = None;
                        }
                    }
                }
            }
            for (i, ((me, _), (mine, theirs))) in pair.into_iter().zip(sides).enumerate() {
                let Some(m) = self.home(me).entities.player(me).and_then(|p| p.menu.as_mut()) else { continue };
                let changed = m.own[SIDE..2 * SIDE] != theirs[..];
                m.own[SIDE..2 * SIDE].clone_from_slice(theirs);
                let Some(Board::Trade(s)) = &mut m.board else { continue };
                if changed || s.agreed.as_ref().is_some_and(|(x, _)| x != mine) {
                    s.agreed = None;
                    s.changed = now;
                }
                s.theirs_agreed = agreed[1 - i];
                let s = s.clone();
                menu::set_trade(m, &s, now);
            }
            self.tables.push(t);
        }
    }

    fn swap(&mut self, t: Table, a: Vec<Stack>, b: Vec<Stack>) {
        let list = |l: &[Stack]| {
            let l: Vec<String> = l.iter().filter(|s| !s.is_empty()).map(crate::shops::named).collect();
            if l.is_empty() { "nothing".to_owned() } else { l.join(", ") }
        };
        let name = |g: &Game, id| g.guests.get(&id).map(|g| g.name.clone()).unwrap_or_default();
        crate::say!("{} gave {} and got {} from {}", name(self, t.0), list(&a), list(&b), name(self, t.1));
        // Out of both menus first, then to the new owners, all before anything else happens.
        for me in [t.0, t.1] {
            self.home(me).with_entity(me, |w, e| {
                if let Some(m) = e.p().menu.as_mut() {
                    m.own[..SIDE].iter_mut().for_each(|s| *s = Stack::EMPTY);
                }
                menu::close(e, w, true);
            });
        }
        for (me, goods) in [(t.0, b), (t.1, a)] {
            self.home(me).with_entity(me, |w, e| {
                goods.into_iter().filter(|s| !s.is_empty()).for_each(|s| e.give(w, s));
                let at = e.pos;
                w.sound_at(None, at, sound::ENTITY_PLAYER_LEVELUP, crate::update::Source::Players, 0.4, 1.6);
                e.p().hint(Compound::new().with("text", "You have a deal").with("color", "green").into());
            });
        }
        // Both at once. If only one of them were saved before a crash, the things would be there twice or not at all.
        [t.0, t.1].into_iter().for_each(|id| self.save_player(id));
    }
}

/// The row between both sides.
pub fn row(s: &Seat, now: i64) -> Vec<Stack> {
    let wait = now - s.changed < LOOK;
    let pane = |on: bool, text: &str| menu::sign(if on { item::LIME_STAINED_GLASS_PANE } else { item::GRAY_STAINED_GLASS_PANE }, text, if on { "green" } else { "gray" }, &[]);
    let theirs = pane(s.theirs_agreed, &if s.theirs_agreed { format!("{} agrees", s.partner) } else { format!("Above: what {} gives", s.partner) });
    let mine = pane(s.agreed.is_some(), if s.agreed.is_some() { "You agree" } else { "Below: what you give" });
    let button = if s.agreed.is_some() {
        menu::sign(item::LIME_CONCRETE, "You agree", "green", &["Click to think about it again", "Any change ends the agreement"])
    } else if wait {
        menu::sign(item::YELLOW_CONCRETE, "Something changed: look first", "yellow", &[])
    } else {
        menu::sign(item::LIGHT_BLUE_CONCRETE, "Click to agree", "aqua", &["The things change hands once both agree"])
    };
    let mut l = vec![theirs; 4];
    l.push(button);
    l.extend(vec![mine; 3]);
    l.push(menu::sign(item::BARRIER, "Call it off", "red", &["Everybody keeps their things"]));
    l
}
