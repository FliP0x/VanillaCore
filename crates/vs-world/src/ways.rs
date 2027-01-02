//! Ways to get somewhere without walking: homes, the spawn, back to a death, and to other players who agree.

use crate::game::Game;
use crate::geo::{V3, dist2};
use crate::people::Spot;
use crate::pos::{PosExt, block_at};
use vs_data::Dimension;
use vs_net::nbt::{Compound, Nbt};

type Answer = Result<String, String>;
/// Seconds after which a request is over.
pub const PATIENCE: i64 = 30;

/// Where somebody is about to go.
#[derive(Clone, Debug)]
pub(crate) enum Goal {
    Spot(Spot),
    /// Somebody who may still move until then.
    Player(u128),
}

/// Somebody standing still before they vanish.
#[derive(Clone, Debug)]
pub(crate) struct Trip {
    who: i32,
    from: V3,
    health: f32,
    at: i64,
    goal: Goal,
    what: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// To come to the other one.
    Visit,
    Trade,
}

/// Something one player asks another one.
#[derive(Clone, Debug)]
pub(crate) struct Request {
    pub id: i32,
    pub from: u128,
    pub name: String,
    pub to: u128,
    pub wish: Wish,
    pub until: i64,
}

fn good_name(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= 24 && s.chars().all(|c| c.is_alphanumeric() || "_-".contains(c))
}

impl Game {
    fn spot_of(&self, id: i32) -> Option<Spot> {
        let w = self.islands().find(|w| w.entities.has(id))?;
        let e = w.entities.get(id)?;
        Some(Spot { world: w.env.dimension, at: e.pos, yaw: e.yaw, pitch: e.pitch })
    }

    fn whisper(&mut self, id: i32, text: &str, colour: &str) {
        if let Some(p) = self.home(id).entities.player(id) {
            p.tell(Compound::new().with("text", text).with("color", colour).into());
        }
    }

    pub(crate) fn way_command(&mut self, id: i32, name: &str, words: &[&str]) -> Answer {
        let who = self.guests.get(&id).map(|g| g.who).ok_or("Only players can use this")?;
        let s = self.config.settings.clone();
        let first = words.first().copied().unwrap_or("home").to_lowercase();
        let off = |on: bool| if on { Ok(()) } else { Err(format!("/{name} is switched off on this server")) };
        match name {
            "sethome" => {
                off(s.homes)?;
                if !good_name(&first) {
                    return Err("A home is named with letters and digits, 24 at most".into());
                }
                let here = self.spot_of(id).ok_or("You are nowhere")?;
                let homes = &mut self.person(who).homes;
                if let Some(h) = homes.iter_mut().find(|h| h.0 == first) {
                    h.1 = here;
                    return Ok(format!("{first} is now here"));
                }
                if homes.len() >= s.home_limit as usize {
                    return Err(format!("You have {} homes already, more are not allowed. /delhome <name> gives one up", homes.len()));
                }
                homes.push((first.clone(), here));
                Ok(if first == "home" { "This is your home now. /home takes you here".into() } else { format!("This is {first} now. /home {first} takes you here") })
            }
            "delhome" => {
                let homes = &mut self.person(who).homes;
                let i = homes.iter().position(|h| h.0 == first).ok_or(format!("You have no home named {first}"))?;
                homes.remove(i);
                Ok(format!("{first} is no longer a home"))
            }
            "homes" => {
                let all = &self.person(who).homes;
                let one = |(n, s): &(String, Spot)| format!("{n} ({:.0} {:.0} {:.0} in {})", s.at[0], s.at[1], s.at[2], crate::log::place(s.world));
                Ok(if all.is_empty() { "You have no home yet. /sethome makes one where you stand".into() } else { format!("{} of {}: {}", all.len(), s.home_limit, all.iter().map(one).collect::<Vec<_>>().join(", ")) })
            }
            "home" => {
                off(s.homes)?;
                let homes = &self.person(who).homes;
                let named = homes.iter().find(|h| h.0 == first).or(if words.is_empty() && homes.len() == 1 { homes.first() } else { None });
                let (n, to) = named.cloned().ok_or_else(|| match homes.is_empty() {
                    true => "You have no home yet. /sethome makes one where you stand".into(),
                    false => format!("Your homes: {}", homes.iter().map(|h| h.0.as_str()).collect::<Vec<_>>().join(", ")),
                })?;
                self.set_out(id, Goal::Spot(to), n)
            }
            "spawn" => {
                off(s.spawn_command)?;
                let p = self.world.env.spawn;
                let at = p.corner();
                self.set_out(id, Goal::Spot(Spot { world: Dimension::Overworld, at: [at[0] + 0.5, at[1], at[2] + 0.5], yaw: 0.0, pitch: 0.0 }), "the spawn".into())
            }
            "back" => {
                off(s.back_command)?;
                let to = self.person(who).back.ok_or("There is no place to go back to yet")?;
                self.set_out(id, Goal::Spot(to), "where you were".into())
            }
            "tpa" => {
                off(s.tpa_command)?;
                let other = words.first().ok_or("Missing: player")?;
                self.ask(id, other, Wish::Visit)
            }
            _ => Err(format!("Unknown command: {name}")),
        }
    }

    /// Asks another player for something.
    pub(crate) fn ask(&mut self, id: i32, other: &str, wish: Wish) -> Answer {
        let me = self.guests.get(&id).map(|g| (g.who, g.name.clone())).ok_or("Only players can use this")?;
        let to = self.find_player(other).ok_or(format!("No player was found: {other}"))?;
        let Some(them) = self.guests.get(&to).map(|g| (g.who, g.name.clone())) else { return Err(format!("No player was found: {other}")) };
        if to == id {
            return Err("That is you".into());
        }
        if wish == Wish::Trade {
            self.may_trade(id, to)?;
        }
        let now = self.world.env.game_time;
        self.requests.retain(|r| r.until > now);
        // Both want the same: no need to answer.
        if let Some(i) = self.requests.iter().position(|r| r.from == them.0 && r.to == me.0 && r.wish == wish && wish == Wish::Trade) {
            let r = self.requests.remove(i);
            return self.grant(id, r);
        }
        if self.requests.iter().any(|r| r.from == me.0 && r.to == them.0) {
            return Err(format!("You have already asked {}", them.1));
        }
        if self.requests.iter().filter(|r| r.from == me.0).count() >= 3 {
            return Err("You have asked enough people already. Wait for an answer".into());
        }
        let p = self.person(them.0);
        if p.deaf || p.blocked.iter().any(|b| b.0 == me.0) {
            return Err(format!("{} does not want to be asked", them.1));
        }
        self.request += 1;
        let r = Request { id: self.request, from: me.0, name: me.1.clone(), to: them.0, wish, until: now + PATIENCE * 20 };
        let text = match wish {
            Wish::Visit => format!("{} would like to come to you", me.1),
            Wish::Trade => format!("{} would like to trade", me.1),
        };
        if !self.ask_on_screen(to, r.id, &text) {
            let button = |t: &str, colour: &str, run: String| Nbt::from(Compound::new().with("text", t).with("color", colour).with("click_event", Compound::new().with("action", "run_command").with("command", run)));
            let line = Compound::new().with("text", format!("{text}  ")).with("color", "gold").with("extra", vec![button("[Accept]", "green", format!("/accept {}", me.1)), " ".into(), button("[Decline]", "red", format!("/decline {}", me.1))]);
            if let Some(p) = self.home(to).entities.player(to) {
                p.tell(line.into());
            }
        }
        self.requests.push(r);
        Ok(format!("Asked {}. The answer may take up to {PATIENCE} s", them.1))
    }

    /// `accept` and `decline`, or the keys for them. Without a name it is about the latest request.
    pub(crate) fn reply(&mut self, id: i32, yes: bool, name: Option<&str>, number: Option<i32>) -> Answer {
        let me = self.guests.get(&id).map(|g| g.who).ok_or("Only players can use this")?;
        let now = self.world.env.game_time;
        let fits = |r: &Request| r.to == me && r.until > now && name.is_none_or(|n| r.name.eq_ignore_ascii_case(n)) && number.is_none_or(|n| r.id == n);
        let i = self.requests.iter().rposition(fits).ok_or("Nobody is waiting for an answer")?;
        let r = self.requests.remove(i);
        self.take_question(id, r.id);
        if yes {
            return self.grant(id, r);
        }
        let mine = self.guests.get(&id).map(|g| g.name.clone()).unwrap_or_default();
        if let Some(from) = self.guest(r.from) {
            self.whisper(from, &format!("{mine} declined"), "red");
        }
        Ok(format!("Declined the request of {}", r.name))
    }

    fn grant(&mut self, id: i32, r: Request) -> Answer {
        let from = self.guest(r.from).ok_or(format!("{} is gone", r.name))?;
        self.take_question(from, r.id);
        match r.wish {
            Wish::Visit => {
                if !self.config.settings.tpa_command {
                    return Err("/tpa is switched off on this server".into());
                }
                let mine = self.guests.get(&id).map(|g| g.name.clone()).unwrap_or_default();
                match self.set_out(from, Goal::Player(r.to), mine.clone()) {
                    Ok(t) => self.whisper(from, &if t.is_empty() { format!("{mine} agreed") } else { format!("{mine} agreed. {t}") }, "green"),
                    Err(t) => {
                        self.whisper(from, &t, "red");
                        return Err(format!("{} cannot come right now", r.name));
                    }
                }
                Ok(format!("{} is on the way", r.name))
            }
            Wish::Trade => self.begin_trade(from, id),
        }
    }

    /// `requests`: who may ask.
    pub(crate) fn request_rules(&mut self, id: i32, words: &[&str]) -> Answer {
        let me = self.guests.get(&id).map(|g| g.who).ok_or("Only players can use this")?;
        match words {
            ["off"] => {
                self.person(me).deaf = true;
                Ok("Nobody can ask you to trade or to visit you now. /requests on changes that".into())
            }
            ["on"] => {
                self.person(me).deaf = false;
                Ok("Others can ask you again, except those you blocked".into())
            }
            ["block", name] => {
                let them = self.person_named(name).filter(|t| t.0 != me).ok_or(format!("No player was found: {name}"))?;
                let text = format!("{} can no longer ask you", them.1);
                let all = &mut self.person(me).blocked;
                all.retain(|b| b.0 != them.0);
                all.push(them);
                Ok(text)
            }
            ["unblock", name] => {
                let all = &mut self.person(me).blocked;
                let i = all.iter().position(|b| b.1.eq_ignore_ascii_case(name)).ok_or(format!("{name} is not blocked"))?;
                Ok(format!("{} can ask you again", all.remove(i).1))
            }
            _ => {
                let p = self.person(me);
                let blocked: Vec<&str> = p.blocked.iter().map(|b| b.1.as_str()).collect();
                Ok(format!("Requests are {}. Blocked: {}", if p.deaf { "off" } else { "on" }, if blocked.is_empty() { "nobody".into() } else { blocked.join(", ") }))
            }
        }
    }

    /// Lets somebody travel, after standing still for a while.
    pub(crate) fn set_out(&mut self, id: i32, goal: Goal, what: String) -> Answer {
        self.set_out_as(id, goal, what, false)
    }

    /// `at_once` for what the server itself wants, or a plugin.
    pub(crate) fn set_out_as(&mut self, id: i32, goal: Goal, what: String, at_once: bool) -> Answer {
        let now = self.world.env.game_time;
        let s = &self.config.settings;
        let (wait, pause) = (s.travel_wait as i64, s.travel_pause as i64);
        let e = self.entity(id).filter(|e| !e.is_dead()).ok_or("You cannot travel now")?;
        let free = at_once || e.player().is_some_and(|p| p.mode.invulnerable());
        let (from, health) = (e.pos, e.living.as_ref().map_or(0.0, |l| l.health));
        if self.trips.iter().any(|t| t.who == id) {
            return Err("You are about to travel already".into());
        }
        if let Some(last) = self.guests.get(&id).and_then(|g| g.travelled).filter(|_| !free) {
            let left = pause - (now - last) / 20;
            if left > 0 {
                return Err(format!("You can travel again in {left} s"));
            }
        }
        let wait = if free { 0 } else { wait };
        self.trips.push(Trip { who: id, from, health, at: now + wait * 20, goal, what });
        Ok(if wait > 0 { format!("Stand still for {wait} s") } else { String::new() })
    }

    /// Every tick: whoever has waited long enough goes, as soon as there is land to stand on.
    pub(crate) fn tend_trips(&mut self) {
        if self.trips.is_empty() {
            return;
        }
        let now = self.world.env.game_time;
        for mut t in std::mem::take(&mut self.trips) {
            let Some(e) = self.entity(t.who).filter(|e| !e.is_dead()) else { continue };
            let free = e.player().is_some_and(|p| p.mode.invulnerable());
            if !free && dist2(e.pos, t.from) > 0.25 {
                self.whisper(t.who, "You moved, so you stay here", "red");
                continue;
            }
            if !free && e.living.as_ref().map_or(0.0, |l| l.health) < t.health {
                self.whisper(t.who, "You were hurt, so you stay here", "red");
                continue;
            }
            t.health = e.living.as_ref().map_or(0.0, |l| l.health);
            let goal = match t.goal {
                Goal::Spot(s) => Some(s),
                Goal::Player(who) => self.guest(who).filter(|o| self.entity(*o).is_some_and(|e| !e.is_dead())).and_then(|o| self.spot_of(o)),
            };
            let Some(goal) = goal else {
                self.whisper(t.who, "There is nobody to travel to any more", "red");
                continue;
            };
            // The land is made ready while they wait.
            let ready = self.fetch_soon(goal.world, block_at(goal.at).chunk(), 1);
            if now < t.at || !ready {
                self.trips.push(t);
                continue;
            }
            self.unite();
            let at = self.part_of(goal.world).room_near(goal.at);
            let Some(at) = at else {
                self.whisper(t.who, "There is no safe ground to stand on there", "red");
                continue;
            };
            let who = self.guests.get_mut(&t.who).map(|g| {
                g.travelled = Some(now);
                (g.who, g.name.clone())
            });
            let old = self.spot_of(t.who);
            if let Some((who, name)) = who {
                self.person(who).back = old;
                crate::say!("{name} travelled to {} ({:.0} {:.0} {:.0} in {})", t.what, at[0], at[1], at[2], crate::log::place(goal.world));
            }
            self.home(t.who).with_entity(t.who, |_, e| (e.yaw, e.pitch) = (goal.yaw, goal.pitch));
            self.send_to_world(t.who, goal.world, at);
        }
    }
}
