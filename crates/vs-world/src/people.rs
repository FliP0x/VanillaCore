//! What the server remembers about everybody who has ever joined: homes, numbers for the rankings, who is banned.

use vs_plugin::kit::On;
use crate::game::Game;
use crate::geo::V3;
use crate::item::Stack;
use crate::player::Player;
use rustc_hash::FxHashMap;
use vs_data::ids::play_out;
use vs_data::{Dimension, data};
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

pub(crate) const FILE: &str = "vc_people.dat";
const BOARD: &str = "vs_tab";
/// Seconds between two looks at the player list.
const LIST_EVERY: i64 = 5;
const STARTER: &str = "stone_sword, stone_pickaxe, stone_axe, stone_shovel, bread 16, torch 16";

/// Somewhere to go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub world: Dimension,
    pub at: V3,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ban {
    pub why: String,
    pub by: String,
    /// Seconds since 1970.
    pub when: i64,
}

/// What a player did since it was last added up.
#[derive(Clone, Debug, Default)]
pub struct Tally {
    pub deaths: i64,
    pub mined: i64,
    pub walked: f64,
    /// Where they died.
    pub back: Option<Spot>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub name: String,
    /// In seconds.
    pub played: i64,
    pub deaths: i64,
    pub mined: i64,
    pub kills: i64,
    /// In blocks.
    pub walked: f64,
    pub homes: Vec<(String, Spot)>,
    pub back: Option<Spot>,
    /// Whose requests they do not want to see, or nobody's.
    pub blocked: Vec<(u128, String)>,
    pub deaf: bool,
    pub ban: Option<Ban>,
    /// Told at the next login.
    pub news: Vec<String>,
    pub sales: Vec<crate::shops::Sale>,
    /// Waystones they know, by number.
    pub stones: Vec<i32>,
    pub seen: Vec<crate::places::Seen>,
}

/// What `/top` can rank by: name, title and how to show it.
type Ranking = (&'static str, &'static str, fn(&Person) -> f64, fn(f64) -> String);
const RANKINGS: [Ranking; 5] = [
    ("time", "Time played", |p| p.played as f64, |v| span(v as i64)),
    ("mined", "Blocks mined", |p| p.mined as f64, |v| format!("{v:.0}")),
    ("kills", "Creatures killed", |p| p.kills as f64, |v| format!("{v:.0}")),
    ("walked", "Distance", |p| p.walked, |v| if v < 1000.0 { format!("{v:.0} m") } else { format!("{:.1} km", v / 1000.0) }),
    ("deaths", "Deaths", |p| p.deaths as f64, |v| format!("{v:.0}")),
];

fn span(s: i64) -> String {
    match s {
        0..3600 => format!("{} min", s / 60),
        3600..36000 => format!("{}.{} h", s / 3600, s % 3600 / 360),
        _ => format!("{} h", s / 3600),
    }
}

impl Spot {
    pub fn save(&self) -> Compound {
        Compound::new().with("world", self.world.name()).with("x", self.at[0]).with("y", self.at[1]).with("z", self.at[2]).with("yaw", self.yaw).with("pitch", self.pitch)
    }

    pub fn load(c: &Compound) -> Option<Self> {
        let n = |k| c.float(k);
        Some(Self { world: Dimension::named(c.str("world")?)?, at: [n("x")?, n("y")?, n("z")?], yaw: n("yaw")? as f32, pitch: n("pitch")? as f32 })
    }
}

impl Person {
    fn save(&self, id: u128) -> Compound {
        let mut c = Compound::new().with("id", crate::claims::uuid(id)).with("name", self.name.as_str()).with("played", self.played).with("deaths", self.deaths);
        c.set("mined", self.mined);
        c.set("kills", self.kills);
        c.set("walked", self.walked);
        c.set("deaf", self.deaf);
        c.set("homes", self.homes.iter().map(|(n, s)| Nbt::from(s.save().with("name", n.as_str()))).collect::<Vec<_>>());
        c.set("blocked", self.blocked.iter().map(|(id, n)| Nbt::from(Compound::new().with("id", crate::claims::uuid(*id)).with("name", n.as_str()))).collect::<Vec<_>>());
        c.set("news", self.news.iter().map(|n| Nbt::from(n.as_str())).collect::<Vec<_>>());
        c.set("stones", self.stones.clone());
        c.set("seen", self.seen.iter().map(|s| Nbt::from(s.save())).collect::<Vec<_>>());
        if !self.sales.is_empty() {
            c.set("sales", crate::save::Save::save(&self.sales));
        }
        if let Some(s) = &self.back {
            c.set("back", s.save());
        }
        if let Some(b) = &self.ban {
            c.set("ban", Compound::new().with("why", b.why.as_str()).with("by", b.by.as_str()).with("when", b.when));
        }
        c
    }

    fn load(c: &Compound) -> Option<(u128, Self)> {
        let int = |k| c.int(k).unwrap_or(0);
        let text = |c: &Compound, k| c.str(k).unwrap_or_default().to_owned();
        let home = |n: &Nbt| n.as_compound().and_then(|c| Some((c.str("name")?.to_owned(), Spot::load(c)?)));
        let other = |n: &Nbt| n.as_compound().and_then(|c| Some((crate::claims::read_uuid(c.get("id")?)?, c.str("name")?.to_owned())));
        let mut sales = Vec::new();
        if let Some(n) = c.get("sales") {
            crate::save::Save::load(&mut sales, n);
        }
        let p = Self {
            sales,
            stones: if let Some(Nbt::IntArray(l)) = c.get("stones") { l.clone() } else { Vec::new() },
            seen: c.list("seen").iter().filter_map(|n| crate::places::Seen::load(n.as_compound()?)).collect(),
            name: text(c, "name"),
            played: int("played"),
            deaths: int("deaths"),
            mined: int("mined"),
            kills: int("kills"),
            walked: c.float("walked").unwrap_or(0.0),
            homes: c.list("homes").iter().filter_map(home).collect(),
            back: c.compound("back").and_then(Spot::load),
            blocked: c.list("blocked").iter().filter_map(other).collect(),
            deaf: int("deaf") != 0,
            ban: c.compound("ban").map(|b| Ban { why: text(b, "why"), by: text(b, "by"), when: b.int("when").unwrap_or(0) }),
            news: c.list("news").iter().filter_map(|n| n.as_str().map(str::to_owned)).collect(),
        };
        Some((crate::claims::read_uuid(c.get("id")?)?, p))
    }
}

pub(crate) fn save(all: &FxHashMap<u128, Person>) -> Compound {
    Compound::new().with("people", all.iter().map(|(id, p)| p.save(*id).into()).collect::<Vec<Nbt>>())
}

pub(crate) fn load(c: &Compound) -> FxHashMap<u128, Person> {
    c.list("people").iter().filter_map(|n| Person::load(n.as_compound()?)).collect()
}

/// `bread 16, torch 16`
fn items(list: &str) -> Vec<Stack> {
    let one = |s: &str| {
        let mut w = s.split_whitespace();
        let item = data().item_id(w.next()?.trim_start_matches("minecraft:"))?;
        let one = Stack::new(item, 1);
        Some(one.with_count(w.next().and_then(|n| n.parse().ok()).unwrap_or(1).clamp(1, one.max_stack())))
    };
    list.split(',').filter_map(one).collect()
}

fn coloured(text: &str, colour: &str) -> Compound {
    Compound::new().with("text", text).with("color", colour)
}

impl Game {
    /// Everybody who has ever joined, by name.
    pub fn known_people(&self) -> impl Iterator<Item = (String, u128)> + '_ {
        self.people.iter().map(|(id, p)| (p.name.clone(), *id))
    }

    /// Lists of people for plugins.
    pub(crate) fn people_like(&self, what: &str) -> Vec<vs_plugin::kit::Listed> {
        use vs_plugin::kit::{Listed, Player};
        let one = |id: u128, name: &str, text: &str, number: f64| Listed { who: Player { id, name: name.into(), operator: what == "operators" }, text: text.into(), number };
        let online = || self.islands().flat_map(|w| w.entities.players.iter().filter_map(|p| w.entities.get(*p)?.player()));
        match what {
            "operators" | "whitelist" => {
                let ops = what == "operators";
                let roster = self.accounts.as_ref().map(|a| a.roster().all).unwrap_or_default();
                let id = |n: &str| self.people.iter().find(|p| p.1.name.eq_ignore_ascii_case(n)).map(|p| *p.0);
                let mut l: Vec<Listed> = roster.iter().filter(|m| m.operator || !ops).filter_map(|m| Some(one(id(&m.name)?, &m.name, "", 0.0))).collect();
                if ops {
                    for p in online() {
                        let had = l.iter().position(|o| o.who.id == p.profile.uuid);
                        match (had, p.operator) {
                            (None, true) => l.push(one(p.profile.uuid, &p.profile.name, "", 0.0)),
                            (Some(i), false) => _ = l.remove(i),
                            _ => {}
                        }
                    }
                }
                l
            }
            "banned" => self.people.iter().filter_map(|(id, p)| p.ban.as_ref().map(|b| one(*id, &p.name, &b.why, b.when as f64 * 1000.0))).collect(),
            _ => self.people.iter().map(|(id, p)| one(*id, &p.name, "", 0.0)).collect(),
        }
    }

    pub(crate) fn person(&mut self, who: u128) -> &mut Person {
        self.people.entry(who).or_default()
    }

    /// Writes the list now rather than at the next round of saving.
    pub(crate) fn save_people(&self) {
        if let Some(d) = self.disk() {
            d.send(crate::save::writer::Job::File { name: FILE.into(), data: save(&self.people) });
        }
    }

    /// Somebody by name, even if they are not here.
    pub(crate) fn person_named(&self, name: &str) -> Option<(u128, String)> {
        let here = self.guests.values().find(|g| g.name.eq_ignore_ascii_case(name)).map(|g| (g.who, g.name.clone()));
        here.or_else(|| self.people.iter().find(|p| p.1.name.eq_ignore_ascii_case(name)).map(|(id, p)| (*id, p.name.clone())))
    }

    /// Why somebody may not join, if they may not.
    pub(crate) fn banned(&self, who: u128, name: &str) -> Option<Nbt> {
        let b = self.people.iter().find(|(id, p)| p.ban.is_some() && (**id == who || crate::members::from_name(**id) && p.name.eq_ignore_ascii_case(name)))?.1.ban.as_ref()?;
        let why = if b.why.is_empty() { String::new() } else { format!("\n{}", b.why) };
        Some(coloured(&format!("You are banned from this server{why}"), "red").into())
    }

    /// After somebody has joined.
    pub(crate) fn receive(&mut self, id: i32, new: bool) {
        let Some(g) = self.guests.get(&id) else { return };
        let (who, name) = (g.who, g.name.clone());
        let p = self.person(who);
        p.name = name;
        let news = std::mem::take(&mut p.news);
        let sales = std::mem::take(&mut p.sales);
        let s = self.config.settings.clone();
        if new && s.starter_kit {
            let kit = items(s.starter_items.as_deref().unwrap_or(STARTER));
            self.home(id).with_entity(id, |w, e| kit.into_iter().for_each(|i| e.give(w, i)));
        }
        let shows = s.tab_time || s.tab_deaths || s.tab_ping;
        let Some(p) = self.home(id).entities.player(id) else { return };
        if new && s.welcome {
            let line = |parts: &[(&str, &str)]| {
                let parts: Vec<Nbt> = parts.iter().map(|(t, c)| coloured(t, c).into()).collect();
                Nbt::from(Compound::new().with("text", "").with("extra", parts))
            };
            p.tell(line(&[("Welcome! ", "gold"), ("With Voxspire Suite these keys help you:", "white")]));
            p.tell(line(&[("  M", "yellow"), (" map   ", "white"), ("K", "yellow"), (" marker   ", "white"), ("U", "yellow"), (" party   ", "white"), ("J", "yellow"), (" find things in your chests   ", "white"), ("R", "yellow"), (" recipes", "white")]));
            p.tell(line(&[("  Your own land: ", "yellow"), ("right-click the map, or type ", "white"), ("/oclaims claim", "aqua"), (". Nobody else can build or open chests there.", "white")]));
            if s.homes {
                p.tell(line(&[("  /sethome", "aqua"), (" remembers a place, ", "white"), ("/home", "aqua"), (" takes you back.", "white")]));
            }
        }
        if !sales.is_empty() {
            p.tell(coloured("While you were away:", "gold").into());
            sales.iter().for_each(|s| p.tell(crate::shops::told(s)));
        }
        news.iter().for_each(|n| p.tell(coloured(n, "gold").into()));
        if shows {
            show_list(p, &s);
        }
        p.listed = None;
    }

    /// Once a second: adds up what everybody did, and keeps the player list up to date.
    pub(crate) fn tend_people(&mut self) {
        let time = self.world.env.game_time;
        let s = &self.config.settings;
        let columns = (s.tab_time, s.tab_deaths, s.tab_ping);
        let list = time / 20 % LIST_EVERY == 0 && (s.tab_time || s.tab_deaths || s.tab_ping);
        let mut people = std::mem::take(&mut self.people);
        let mut rows: Vec<(String, Vec<Nbt>)> = Vec::new();
        for w in self.islands_mut() {
            let slain = std::mem::take(&mut w.slain);
            for id in w.entities.players.clone() {
                let Some(p) = w.entities.player(id) else { continue };
                let t = std::mem::take(&mut p.tally);
                let o = people.entry(p.profile.uuid).or_default();
                if !p.idle {
                    o.played += 1;
                }
                o.deaths += t.deaths;
                o.mined += t.mined;
                o.walked += t.walked;
                o.kills += slain.iter().filter(|k| **k == id).count() as i64;
                o.back = t.back.or(o.back);
                if list {
                    let ping = p.latency;
                    let colour = if ping <= 100 { "green" } else if ping <= 250 { "yellow" } else { "red" };
                    let mut row: Vec<Nbt> = Vec::new();
                    if columns.0 {
                        row.push(coloured(&format!("  {}", span(o.played)), "gray").into());
                    }
                    if columns.1 {
                        row.push(coloured(&format!("  {} \u{2620}", o.deaths), "gray").into());
                    }
                    if columns.2 {
                        row.push(coloured(&format!("  {ping} ms"), colour).into());
                    }
                    rows.push((p.profile.name.clone(), row));
                }
            }
        }
        self.people = people;
        if !list {
            return;
        }
        let rows: Vec<(String, Nbt)> = rows.into_iter().map(|(n, r)| (n, Compound::new().with("text", "").with("extra", r).into())).collect();
        for w in self.islands_mut() {
            for id in w.entities.players.clone() {
                let Some(p) = w.entities.player(id) else { continue };
                let old = p.listed.take().unwrap_or_default();
                for (name, row) in rows.iter().filter(|r| !old.contains(r)) {
                    let mut o = Writer::packet(play_out::SET_SCORE);
                    o.str(name).str(BOARD).varint(0).bool(false).bool(true).varint(2);
                    row.write(&mut o);
                    p.send(&o);
                }
                for (name, _) in old.iter().filter(|o| !rows.iter().any(|r| r.0 == o.0)) {
                    let mut o = Writer::packet(play_out::RESET_SCORE);
                    o.str(name).bool(true).str(BOARD);
                    p.send(&o);
                }
                p.listed = Some(rows.clone());
            }
        }
    }

    /// The columns have been switched on or off.
    pub(crate) fn list_changed(&mut self, before: bool) {
        let s = self.config.settings.clone();
        for w in self.islands_mut() {
            for id in w.entities.players.clone() {
                let Some(p) = w.entities.player(id) else { continue };
                p.listed = None;
                if before {
                    let mut o = Writer::packet(play_out::SET_OBJECTIVE);
                    o.str(BOARD).u8(1);
                    p.send(&o);
                }
                show_list(p, &s);
            }
        }
    }

    /// `top`: who did most of something.
    pub(crate) fn rankings(&self, by: &str) -> Result<String, String> {
        if !self.config.settings.top {
            return Err("Rankings are switched off on this server".into());
        }
        let (_, title, value, show) = RANKINGS.iter().find(|r| r.0 == by).ok_or(format!("Choose one of: {}", RANKINGS.map(|r| r.0).join(", ")))?;
        let mut all: Vec<(&str, f64)> = self.people.values().filter(|p| p.ban.is_none()).map(|p| (p.name.as_str(), value(p))).filter(|p| p.1 > 0.0).collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
        let lines: Vec<String> = all.iter().take(10).enumerate().map(|(i, (n, v))| format!("{}. {n}: {}", i + 1, show(*v))).collect();
        Ok(if lines.is_empty() { format!("{title}: nobody yet") } else { format!("{title}\n{}", lines.join("\n")) })
    }

    /// `kick`
    pub(crate) fn kick(&mut self, name: &str, why: &str, by: &str) -> Result<String, String> {
        let id = self.find_player(name).ok_or(format!("No player was found: {name}"))?;
        let p = self.home(id).entities.player(id).ok_or("No player was found")?;
        let name = p.profile.name.clone();
        let why = if why.is_empty() { "You were kicked from the server" } else { why };
        let why = &self.plugin_event(On::Kick, Some(id), why).map_err(|w| format!("A plugin does not allow this. {w}"))?.text;
        let p = self.home(id).entities.player(id).ok_or("No player was found")?;
        p.kick_with(Compound::new().with("text", why.as_str()).into());
        crate::say!("{by} kicked {name}: {why}");
        Ok(format!("Kicked {name}"))
    }

    /// `ban`
    pub(crate) fn ban(&mut self, name: &str, why: &str, by: &str) -> Result<String, String> {
        if name.is_empty() || name.len() > 16 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err("That is not the name of a player".into());
        }
        if name.eq_ignore_ascii_case(by) {
            return Err("You cannot ban yourself".into());
        }
        // Somebody who has never been here can be banned, too.
        let (who, name) = self.person_named(name).unwrap_or_else(|| (crate::repay::id_of(name), name.to_owned()));
        let p = self.person(who);
        p.name = name.clone();
        p.ban = Some(Ban { why: why.into(), by: by.into(), when: crate::save::backup::now() });
        self.save_people();
        if self.find_player(&name).is_some() {
            let text = if why.is_empty() { "You are banned from this server".into() } else { format!("You are banned from this server\n{why}") };
            self.kick(&name, &text, by)?;
        }
        Ok(format!("Banned {name}. /unban {name} takes it back"))
    }

    pub(crate) fn unban(&mut self, name: &str) -> Result<String, String> {
        let p = self.people.values_mut().find(|p| p.ban.is_some() && p.name.eq_ignore_ascii_case(name)).ok_or(format!("{name} is not banned"))?;
        p.ban = None;
        let name = p.name.clone();
        self.save_people();
        Ok(format!("{name} may join again"))
    }

    /// Who is banned, and why.
    pub fn banned_names(&self) -> Vec<(String, String)> {
        let mut all: Vec<_> = self.people.values().filter_map(|p| p.ban.as_ref().map(|b| (p.name.clone(), b.why.clone()))).collect();
        all.sort_unstable();
        all
    }

    pub(crate) fn bans(&self) -> String {
        let all: Vec<String> = self.people.values().filter_map(|p| p.ban.as_ref().map(|b| format!("{} (by {}{}{})", p.name, b.by, if b.why.is_empty() { "" } else { ": " }, b.why))).collect();
        if all.is_empty() { "Nobody is banned".into() } else { format!("Banned: {}", all.join(", ")) }
    }

    /// `op` and `deop`, which count at once and, where there are accounts, for good.
    pub(crate) fn promote(&mut self, name: &str, on: bool) -> Result<String, String> {
        let known = match self.accounts.clone() {
            Some(a) => {
                a.command(&format!("{} {name}", if on { "op" } else { "deop" }))?;
                true
            }
            None => false,
        };
        let Some(id) = self.find_player(name) else {
            return if known { Ok(format!("{name} is {} an operator", if on { "now" } else { "no longer" })) } else { Err(format!("No player was found: {name}")) };
        };
        self.set_rank(id, on);
        let text = format!("{name} is {} an operator", if on { "now" } else { "no longer" });
        Ok(if known { text } else { format!("{text}, until they join again: on a server without accounts everybody is one") })
    }

    pub(crate) fn set_rank(&mut self, id: i32, on: bool) {
        if !on {
            self.set_modes(id, Some(false), Some(false));
        }
        let Some(p) = self.home(id).entities.player(id) else { return };
        if p.operator == on {
            return;
        }
        (p.operator, p.profile.operator) = (on, on);
        let mut w = Writer::packet(play_out::ENTITY_EVENT);
        w.i32(id).u8(if on { 28 } else { 24 });
        p.send(&w);
        p.tell(coloured(if on { "You are now an operator" } else { "You are no longer an operator" }, "gold").into());
        if !on && p.overlay.is_some() {
            self.toggle_stats(id);
        }
        self.show_commands(id);
    }
}

/// Adds the columns to somebody's player list.
fn show_list(p: &mut Player, s: &crate::settings::Settings) {
    let names: Vec<&str> = [(s.tab_time, "time played"), (s.tab_deaths, "deaths"), (s.tab_ping, "ping")].iter().filter(|n| n.0).map(|n| n.1).collect();
    let mut o = Writer::packet(play_out::TAB_LIST);
    Nbt::from("").write(&mut o);
    Nbt::from(coloured(&names.join("  \u{b7}  "), "gray")).write(&mut o);
    p.send(&o);
    if names.is_empty() {
        return;
    }
    let mut o = Writer::packet(play_out::SET_OBJECTIVE);
    o.str(BOARD).u8(0);
    Nbt::from("").write(&mut o);
    o.varint(0).bool(false);
    p.send(&o);
    let mut o = Writer::packet(play_out::SET_DISPLAY_OBJECTIVE);
    o.varint(0).str(BOARD);
    p.send(&o);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_survive_a_file() {
        let at = Spot { world: Dimension::Nether, at: [1.5, -3.0, 1e6], yaw: 90.0, pitch: -10.0 };
        let p = Person {
            name: "Anna".into(), played: 5, deaths: 2, mined: 3, kills: 4, walked: 1.5, homes: vec![("base".into(), at)], back: Some(at),
            blocked: vec![(7, "Bob".into())], deaf: true, ban: Some(Ban { why: "x".into(), by: "y".into(), when: 9 }), news: vec!["sold".into()], sales: Vec::new(), stones: vec![3], seen: Vec::new(),
        };
        let mut all = FxHashMap::default();
        all.insert(u128::MAX - 5, p);
        assert_eq!(load(&save(&all)), all);
    }
}
