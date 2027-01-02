//! Scores and teams.
//!
//! There is one board for the whole server, and it belongs to the game, not to an island. Islands read a small
//! picture of it (`View`) and note down what happens (`News`). The game works that off after each tick. Where
//! nobody uses scores or teams, all this costs a few comparisons.

use crate::entity::{Entity, mob};
use crate::game::Game;
use crate::log::plain;
use crate::stats::Stat;
use crate::world::World;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeSet;
use std::sync::Arc;
use vs_data::ids::{EntityTag, entity, play_out};
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

pub const FILE: &str = "vc_scores.dat";

pub const COLOURS: [&str; 16] = [
    "black", "dark_blue", "dark_green", "dark_aqua", "dark_red", "dark_purple", "gold", "gray", "dark_gray", "blue", "green", "aqua", "red", "light_purple", "yellow", "white",
];
const RGB: [i32; 16] = [
    0x000000, 0x0000AA, 0x00AA00, 0x00AAAA, 0xAA0000, 0xAA00AA, 0xFFAA00, 0xAAAAAA, 0x555555, 0x5555FF, 0x55FF55, 0x55FFFF, 0xFF5555, 0xFF55FF, 0xFFFF55, 0xFFFFFF,
];
/// Who sees names and messages of a team's members.
pub const SIGHTS: [&str; 4] = ["always", "never", "hideForOtherTeams", "hideForOwnTeam"];
/// Whom the members push.
pub const SHOVES: [&str; 4] = ["always", "never", "pushOtherTeams", "pushOwnTeam"];
const SLOTS: usize = 19;

/// The places on the screen: list, sidebar, below the name, and one sidebar for each team colour.
pub fn slot_name(i: usize) -> String {
    match i {
        0 => "list".into(),
        1 => "sidebar".into(),
        2 => "below_name".into(),
        n => format!("sidebar.team.{}", COLOURS[n - 3]),
    }
}

pub fn slot_named(name: &str) -> Option<usize> {
    (0..SLOTS).find(|i| slot_name(*i) == name)
}

/// What an objective counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Goal {
    Dummy,
    Trigger,
    Deaths,
    PlayerKills,
    AllKills,
    Health,
    Food,
    Air,
    Armor,
    Xp,
    Level,
    /// Killing somebody from a team of this colour, and being killed by one.
    TeamKill(u8),
    KilledByTeam(u8),
    Stat(Stat),
}

const GOALS: [(&str, Goal); 11] = [
    ("dummy", Goal::Dummy),
    ("trigger", Goal::Trigger),
    ("deathCount", Goal::Deaths),
    ("playerKillCount", Goal::PlayerKills),
    ("totalKillCount", Goal::AllKills),
    ("health", Goal::Health),
    ("food", Goal::Food),
    ("air", Goal::Air),
    ("armor", Goal::Armor),
    ("xp", Goal::Xp),
    ("level", Goal::Level),
];

impl Goal {
    pub fn named(name: &str) -> Option<Self> {
        if let Some(g) = GOALS.iter().find(|g| g.0 == name) {
            return Some(g.1);
        }
        let colour = |c: &str| COLOURS.iter().position(|x| *x == c).map(|i| i as u8);
        if let Some(c) = name.strip_prefix("teamkill.") {
            return colour(c).map(Self::TeamKill);
        }
        if let Some(c) = name.strip_prefix("killedByTeam.") {
            return colour(c).map(Self::KilledByTeam);
        }
        Stat::named(name).map(Self::Stat)
    }

    pub fn name(self) -> String {
        match self {
            Self::TeamKill(c) => format!("teamkill.{}", COLOURS[c as usize]),
            Self::KilledByTeam(c) => format!("killedByTeam.{}", COLOURS[c as usize]),
            Self::Stat(s) => s.name(),
            _ => GOALS.iter().find(|g| g.1 == self).map_or("dummy", |g| g.0).into(),
        }
    }

    pub fn all_names() -> impl Iterator<Item = String> {
        let coloured = COLOURS.iter().flat_map(|c| [format!("teamkill.{c}"), format!("killedByTeam.{c}")]);
        GOALS.iter().map(|g| g.0.to_owned()).chain(coloured).chain(Stat::all_names())
    }

    /// Only the game itself may change these.
    pub fn read_only(self) -> bool {
        matches!(self, Self::Health | Self::Food | Self::Air | Self::Armor | Self::Xp | Self::Level)
    }
}

/// How the number is written.
#[derive(Clone, Debug, PartialEq)]
pub enum Format {
    Blank,
    Styled(Compound),
    Fixed(Nbt),
}

impl Format {
    fn write(this: &Option<Self>, w: &mut Writer) {
        w.bool(this.is_some());
        match this {
            None => {}
            Some(Self::Blank) => _ = w.varint(0),
            Some(Self::Styled(s)) => {
                w.varint(1);
                Nbt::from(s.clone()).write(w);
            }
            Some(Self::Fixed(t)) => {
                w.varint(2);
                t.write(w);
            }
        }
    }

    fn save(&self) -> Compound {
        match self {
            Self::Blank => Compound::new().with("type", "minecraft:blank"),
            Self::Styled(s) => s.clone().with("type", "minecraft:styled"),
            Self::Fixed(t) => Compound::new().with("type", "minecraft:fixed").with("value", t.clone()),
        }
    }

    fn load(c: &Compound) -> Option<Self> {
        Some(match c.str("type")?.trim_start_matches("minecraft:") {
            "blank" => Self::Blank,
            "styled" => {
                let mut c = c.clone();
                c.remove("type");
                Self::Styled(c)
            }
            "fixed" => Self::Fixed(c.get("value")?.clone()),
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Objective {
    id: u32,
    pub name: String,
    pub goal: Goal,
    pub shown: Nbt,
    pub hearts: bool,
    /// Whether scores take over the name of their holder each time they are set.
    pub follows: bool,
    pub format: Option<Format>,
}

impl Objective {
    /// As it is named in messages.
    pub fn title(&self) -> String {
        format!("[{}]", plain(&self.shown))
    }

    fn packet(&self, how: u8) -> Writer {
        let mut w = Writer::packet(play_out::SET_OBJECTIVE);
        w.str(&self.name).u8(how);
        if how != 1 {
            self.shown.write(&mut w);
            w.varint(self.hearts as i32);
            Format::write(&self.format, &mut w);
        }
        w
    }
}

#[derive(Clone, Debug)]
pub struct Score {
    pub value: i32,
    /// `/trigger` works only while it is open.
    pub locked: bool,
    shown: Option<Nbt>,
    format: Option<Format>,
}

/// Somebody or something with scores. It may be any name, also one that belongs to nobody.
#[derive(Clone, Debug)]
pub struct Holder {
    pub name: String,
    pub shown: Option<Nbt>,
}

impl Holder {
    pub fn named(name: &str) -> Self {
        Self { name: name.to_owned(), shown: None }
    }

    pub fn title(&self) -> String {
        self.shown.as_ref().map_or_else(|| self.name.clone(), plain)
    }
}

/// `ScoreAccess`: a score about to be changed. A new one is told to clients with the first change.
pub struct Access {
    who: Holder,
    o: u32,
    fresh: bool,
}

#[derive(Clone, Debug)]
pub struct Team {
    id: u32,
    pub name: String,
    pub shown: Nbt,
    pub prefix: Nbt,
    pub suffix: Nbt,
    pub colour: Option<u8>,
    pub friendly_fire: bool,
    pub sees_hidden: bool,
    /// Positions in `SIGHTS` and `SHOVES`.
    pub tags: u8,
    pub deaths: u8,
    pub shoves: u8,
    pub members: BTreeSet<String>,
}

impl Team {
    pub fn title(&self) -> String {
        format!("[{}]", plain(&self.shown))
    }

    /// `getFormattedDisplayName`.
    pub fn label(&self) -> Nbt {
        let hover = Compound::new().with("action", "show_text").with("value", self.name.as_str());
        let name = Compound::new().with("text", "").with("extra", vec![self.shown.clone()]).with("insertion", self.name.as_str()).with("hover_event", hover);
        self.paint(Compound::new().with("translate", "chat.square_brackets").with("with", vec![Nbt::from(name)]))
    }

    fn paint(&self, c: Compound) -> Nbt {
        match self.colour {
            Some(n) => c.with("color", COLOURS[n as usize]),
            None => c,
        }
        .into()
    }

    /// `getFormattedName`: the name of a member between prefix and suffix.
    pub fn dress(&self, name: Nbt) -> Nbt {
        let parts: Vec<Nbt> = [&self.prefix, &name, &self.suffix].into_iter().filter(|t| t.as_str() != Some("")).cloned().collect();
        self.paint(Compound::new().with("text", "").with("extra", parts))
    }

    /// The colour of a member on the locator bar.
    pub fn dot(&self) -> Option<i32> {
        self.colour.map(|c| if c == 0 { -13_619_152 } else { RGB[c as usize] })
    }

    fn packet(&self, how: u8, players: &[&str]) -> Writer {
        let mut w = Writer::packet(play_out::SET_PLAYER_TEAM);
        w.str(&self.name).u8(how);
        if matches!(how, 0 | 2) {
            self.shown.write(&mut w);
            self.prefix.write(&mut w);
            self.suffix.write(&mut w);
            w.varint(self.tags as i32).varint(self.shoves as i32).bool(self.colour.is_some());
            self.colour.iter().for_each(|c| _ = w.varint(*c as i32));
            w.u8(self.friendly_fire as u8 | (self.sees_hidden as u8) << 1);
        }
        if matches!(how, 0 | 3 | 4) {
            w.varint(players.len() as i32);
            players.iter().for_each(|p| _ = w.str(p));
        }
        w
    }
}

/// What islands know of the board while they tick.
#[derive(Debug, Default)]
pub struct View {
    /// Names of bossbars, for completing commands.
    pub bars: Vec<String>,
    goals: FxHashSet<Goal>,
    stats: Option<Arc<FxHashSet<Stat>>>,
    /// Names for completing commands: objectives, triggers that are open for somebody, and players.
    pub objectives: Vec<String>,
    pub open: Vec<(String, u128)>,
    pub online: Vec<String>,
    teams: Vec<Arc<Team>>,
    /// Members of teams, and creatures with scores.
    members: FxHashMap<u128, u16>,
    scored: FxHashSet<u128>,
}

impl View {
    #[inline]
    pub fn team(&self, who: u128) -> Option<&Arc<Team>> {
        if self.members.is_empty() {
            return None;
        }
        self.members.get(&who).map(|i| &self.teams[*i as usize])
    }

    pub fn team_names(&self) -> impl Iterator<Item = &str> {
        self.teams.iter().map(|t| t.name.as_str())
    }

    pub fn wants(&self, g: Goal) -> bool {
        self.goals.contains(&g)
    }

    /// Whether something has to be done when this creature is gone for good.
    pub fn knows(&self, who: u128) -> bool {
        self.scored.contains(&who) || self.members.contains_key(&who)
    }

    /// Both are on a team that does not hurt its own.
    pub fn spares(&self, a: u128, b: u128) -> bool {
        match (self.team(a), self.team(b)) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) && !a.friendly_fire,
            _ => false,
        }
    }
}

/// What an island noted down for the board.
#[derive(Debug)]
pub enum News {
    /// A number about a player has changed.
    Is(Goal, i32, i32),
    Died(i32),
    Killed { by: i32, who: String, player: bool, colour: Option<u8> },
    Joins(u128, String),
    Leaves(u128),
    Gone(u128),
    /// How a player died, for part of the others.
    Obituary(i32, Nbt),
}

/// An id as it is written in lists of members.
pub fn written(u: u128) -> String {
    let h = format!("{u:032x}");
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

pub fn read_id(s: &str) -> Option<u128> {
    let parts: Vec<&str> = s.split('-').collect();
    let [a, b, c, d, e] = parts[..] else { return None };
    let part = |s: &str, bits: u32| u128::from_str_radix(s, 16).ok().filter(|_| !s.starts_with('+')).map(|n| n & ((1 << bits) - 1));
    Some(part(a, 32)? << 96 | part(b, 16)? << 80 | part(c, 16)? << 64 | part(d, 16)? << 48 | part(e, 48)?)
}

#[derive(Default)]
pub struct Board {
    next: u32,
    objectives: Vec<Objective>,
    /// Few objectives have a score for the same holder, so a list is enough.
    scores: FxHashMap<String, Vec<(u32, Score)>>,
    slots: [Option<u32>; SLOTS],
    teams: Vec<Arc<Team>>,
    members: FxHashMap<String, u32>,
    /// For all players.
    pub out: Vec<Writer>,
    pub unsaved: bool,
    /// Whether the picture that islands have is out of date.
    pub stale: bool,
    /// Whether that concerns teams, and with them names.
    pub dressed: bool,
}

impl Board {
    fn touch(&mut self) {
        self.unsaved = true;
    }

    // ---- objectives ----

    pub fn objectives(&self) -> &[Objective] {
        &self.objectives
    }

    pub fn objective(&self, name: &str) -> Option<&Objective> {
        self.objectives.iter().find(|o| o.name == name)
    }

    fn by_id(&self, id: u32) -> Option<&Objective> {
        self.objectives.iter().find(|o| o.id == id)
    }

    pub fn add_objective(&mut self, name: &str, goal: Goal, shown: Nbt) -> bool {
        if self.objective(name).is_some() {
            return false;
        }
        self.next += 1;
        self.objectives.push(Objective { id: self.next, name: name.to_owned(), goal, shown, hearts: goal == Goal::Health, follows: false, format: None });
        self.touch();
        self.stale = true;
        true
    }

    pub fn remove_objective(&mut self, name: &str) {
        let Some(i) = self.objectives.iter().position(|o| o.name == name) else { return };
        let o = self.objectives.remove(i);
        crate::pred::gone(&o.name);
        let shown = self.slots.contains(&Some(o.id));
        self.slots.iter_mut().filter(|s| **s == Some(o.id)).for_each(|s| *s = None);
        if shown {
            self.out.push(o.packet(1));
        }
        // Whoever loses the last score this way is still listed.
        self.scores.values_mut().for_each(|s| s.retain(|s| s.0 != o.id));
        self.touch();
        self.stale = true;
    }

    /// Changes an objective and tells clients that see it.
    pub fn modify(&mut self, name: &str, f: impl FnOnce(&mut Objective)) {
        let Some(o) = self.objectives.iter_mut().find(|o| o.name == name) else { return };
        f(o);
        if self.slots.contains(&Some(o.id)) {
            self.out.push(o.packet(2));
        }
        self.touch();
    }

    pub fn displayed(&self, slot: usize) -> Option<&Objective> {
        self.slots[slot].and_then(|id| self.by_id(id))
    }

    pub fn display(&mut self, slot: usize, name: Option<&str>) {
        let new = name.and_then(|n| self.objective(n)).map(|o| o.id);
        let seen = new.is_some() && self.slots.contains(&new);
        let old = std::mem::replace(&mut self.slots[slot], new);
        let place = |b: &Self| {
            let mut w = Writer::packet(play_out::SET_DISPLAY_OBJECTIVE);
            w.varint(slot as i32).str(new.and_then(|n| b.by_id(n)).map_or("", |o| &o.name));
            w
        };
        if old != new && let Some(o) = old {
            let w = if self.slots.contains(&old) { Some(place(self)) } else { self.by_id(o).map(|o| o.packet(1)) };
            self.out.extend(w);
        }
        if let Some(n) = new {
            let all = if seen { vec![place(self)] } else { self.introduce(n) };
            self.out.extend(all);
        }
        self.touch();
    }

    fn score_packet(o: &Objective, who: &str, s: &Score) -> Writer {
        let mut w = Writer::packet(play_out::SET_SCORE);
        w.str(who).str(&o.name).varint(s.value).bool(s.shown.is_some());
        s.shown.iter().for_each(|t| t.write(&mut w));
        Format::write(&s.format, &mut w);
        w
    }

    /// `getStartTrackingPackets`.
    fn introduce(&self, id: u32) -> Vec<Writer> {
        let Some(o) = self.by_id(id) else { return Vec::new() };
        let mut all = vec![o.packet(0)];
        for slot in (0..SLOTS).filter(|s| self.slots[*s] == Some(id)) {
            let mut w = Writer::packet(play_out::SET_DISPLAY_OBJECTIVE);
            w.varint(slot as i32).str(&o.name);
            all.push(w);
        }
        all.extend(self.scores.iter().filter_map(|(who, s)| Some(Self::score_packet(o, who, &s.iter().find(|s| s.0 == id)?.1))));
        all
    }

    /// What somebody has to know who has just joined.
    pub fn welcome(&self) -> Vec<Writer> {
        let mut all: Vec<Writer> = self.teams.iter().map(|t| t.packet(0, &t.members.iter().map(String::as_str).collect::<Vec<_>>())).collect();
        let mut told = Vec::new();
        for id in self.slots.iter().flatten() {
            if !told.contains(id) {
                told.push(*id);
                all.extend(self.introduce(*id));
            }
        }
        all
    }

    // ---- scores ----

    pub fn holders(&self) -> Vec<String> {
        let mut all: Vec<String> = self.scores.keys().cloned().collect();
        all.sort_unstable();
        all
    }

    pub fn score(&self, who: &str, objective: &str) -> Option<&Score> {
        let id = self.objective(objective)?.id;
        self.scores.get(who)?.iter().find(|s| s.0 == id).map(|s| &s.1)
    }

    /// All scores of somebody, by objective.
    pub fn scores_of(&self, who: &str) -> Vec<(&Objective, i32)> {
        self.scores.get(who).into_iter().flatten().filter_map(|(id, s)| Some((self.by_id(*id)?, s.value))).collect()
    }

    fn entry(&mut self, a: &Access) -> &mut Score {
        let all = self.scores.entry(a.who.name.clone()).or_default();
        let i = all.iter().position(|s| s.0 == a.o).unwrap_or_else(|| {
            all.push((a.o, Score { value: 0, locked: true, shown: None, format: None }));
            all.len() - 1
        });
        &mut all[i].1
    }

    /// `getOrCreatePlayerScore`. The objective has to exist.
    pub fn open(&mut self, who: &Holder, objective: &str) -> Option<Access> {
        let o = self.objective(objective)?.id;
        Some(self.open_id(who, o))
    }

    fn open_id(&mut self, who: &Holder, o: u32) -> Access {
        let known = self.scores.get(&who.name);
        self.stale |= known.is_none() && read_id(&who.name).is_some();
        let fresh = known.is_none_or(|s| s.iter().all(|s| s.0 != o));
        let a = Access { who: who.clone(), o, fresh };
        self.entry(&a);
        self.touch();
        a
    }

    pub fn get(&mut self, a: &Access) -> i32 {
        self.entry(a).value
    }

    fn tell(&mut self, a: &mut Access) {
        a.fresh = false;
        if crate::pred::anything_asked()
            && let Some(o) = self.by_id(a.o).filter(|o| crate::pred::asked(&o.name)).map(|o| o.name.clone())
        {
            let n = self.entry(a).value;
            crate::pred::score_is(&o, &a.who.name, Some(n));
        }
        self.touch();
        if self.slots.contains(&Some(a.o)) {
            let s = self.entry(a).clone();
            let w = self.by_id(a.o).map(|o| Self::score_packet(o, &a.who.name, &s));
            self.out.extend(w);
        }
    }

    pub fn set(&mut self, a: &mut Access, value: i32) {
        let name = a.who.shown.clone().filter(|_| self.by_id(a.o).is_some_and(|o| o.follows));
        let mut changed = a.fresh;
        let s = self.entry(a);
        if name.is_some() && s.shown != name {
            s.shown = name;
            changed = true;
        }
        changed |= std::mem::replace(&mut s.value, value) != value;
        if changed {
            self.tell(a);
        }
    }

    pub fn show(&mut self, a: &mut Access, name: Option<Nbt>) {
        let old = std::mem::replace(&mut self.entry(a).shown, name.clone());
        if a.fresh || old != name {
            self.tell(a);
        }
    }

    pub fn write_as(&mut self, a: &mut Access, format: Option<Format>) {
        self.entry(a).format = format;
        self.tell(a);
    }

    pub fn lock(&mut self, a: &mut Access, locked: bool) {
        self.entry(a).locked = locked;
        self.stale = true;
        if a.fresh {
            self.tell(a);
        }
        self.touch();
    }

    fn reset_packet(who: &str, objective: Option<&str>) -> Writer {
        let mut w = Writer::packet(play_out::RESET_SCORE);
        w.str(who).bool(objective.is_some());
        objective.iter().for_each(|o| _ = w.str(o));
        w
    }

    pub fn forget(&mut self, who: &str) {
        if self.scores.remove(who).is_some() {
            crate::pred::forget(who, None);
            if self.slots.iter().any(Option::is_some) {
                self.out.push(Self::reset_packet(who, None));
            }
            self.touch();
        }
    }

    pub fn forget_one(&mut self, who: &str, objective: &str) {
        let Some(id) = self.objective(objective).map(|o| o.id) else { return };
        let Some(all) = self.scores.get_mut(who) else { return };
        let n = all.len();
        all.retain(|s| s.0 != id);
        if all.is_empty() {
            self.forget(who);
        } else if all.len() < n {
            crate::pred::forget(who, Some(objective));
            if self.slots.contains(&Some(id)) {
                self.out.push(Self::reset_packet(who, Some(objective)));
            }
            self.touch();
        }
    }

    /// `forAllObjectives`.
    pub fn count(&mut self, goal: Goal, who: &Holder, change: impl Fn(i32) -> i32) {
        for i in 0..self.objectives.len() {
            if self.objectives[i].goal == goal {
                let mut a = self.open_id(who, self.objectives[i].id);
                let n = change(self.get(&a));
                self.set(&mut a, n);
            }
        }
    }

    // ---- teams ----

    pub fn teams(&self) -> &[Arc<Team>] {
        &self.teams
    }

    pub fn team(&self, name: &str) -> Option<&Arc<Team>> {
        self.teams.iter().find(|t| t.name == name)
    }

    pub fn team_of(&self, member: &str) -> Option<&Arc<Team>> {
        let id = self.members.get(member)?;
        self.teams.iter().find(|t| t.id == *id)
    }

    pub fn add_team(&mut self, name: &str) -> bool {
        if self.team(name).is_some() {
            return false;
        }
        self.next += 1;
        let empty = || Nbt::from("");
        let t = Team {
            id: self.next,
            name: name.to_owned(),
            shown: name.into(),
            prefix: empty(),
            suffix: empty(),
            colour: None,
            friendly_fire: true,
            sees_hidden: true,
            tags: 0,
            deaths: 0,
            shoves: 0,
            members: BTreeSet::new(),
        };
        self.out.push(t.packet(0, &[]));
        self.teams.push(Arc::new(t));
        (self.stale, self.dressed) = (true, true);
        self.touch();
        true
    }

    pub fn remove_team(&mut self, name: &str) {
        let Some(i) = self.teams.iter().position(|t| t.name == name) else { return };
        let t = self.teams.remove(i);
        t.members.iter().for_each(|m| _ = self.members.remove(m));
        self.out.push(t.packet(1, &[]));
        (self.stale, self.dressed) = (true, true);
        self.touch();
    }

    pub fn modify_team(&mut self, name: &str, f: impl FnOnce(&mut Team)) {
        let Some(t) = self.teams.iter_mut().find(|t| t.name == name) else { return };
        let t = Arc::make_mut(t);
        f(t);
        self.out.push(t.packet(2, &[]));
        (self.stale, self.dressed) = (true, true);
        self.touch();
    }

    pub fn join(&mut self, member: &str, team: &str) -> bool {
        let Some(i) = self.teams.iter().position(|t| t.name == team) else { return false };
        self.leave(member);
        let t = Arc::make_mut(&mut self.teams[i]);
        t.members.insert(member.to_owned());
        self.members.insert(member.to_owned(), t.id);
        self.out.push(t.packet(3, &[member]));
        (self.stale, self.dressed) = (true, true);
        self.touch();
        true
    }

    pub fn leave(&mut self, member: &str) -> bool {
        let Some(id) = self.members.remove(member) else { return false };
        if let Some(t) = self.teams.iter_mut().find(|t| t.id == id) {
            let t = Arc::make_mut(t);
            t.members.remove(member);
            self.out.push(t.packet(4, &[member]));
        }
        (self.stale, self.dressed) = (true, true);
        self.touch();
        true
    }

    // ---- for the islands ----

    fn view(&self, online: &[(String, u128)]) -> View {
        let goals: FxHashSet<Goal> = self.objectives.iter().map(|o| o.goal).collect();
        let stats: FxHashSet<Stat> = goals.iter().filter_map(|g| if let Goal::Stat(s) = g { Some(*s) } else { None }).collect();
        let place: FxHashMap<u32, u16> = self.teams.iter().enumerate().map(|(i, t)| (t.id, i as u16)).collect();
        let mut members: FxHashMap<u128, u16> = self.members.iter().filter_map(|(m, t)| Some((read_id(m)?, *place.get(t)?))).collect();
        if !self.members.is_empty() {
            members.extend(online.iter().filter_map(|(name, id)| Some((*id, *place.get(self.members.get(name)?)?))));
        }
        View {
            bars: Vec::new(),
            objectives: self.objectives.iter().map(|o| o.name.clone()).collect(),
            open: self
                .objectives
                .iter()
                .filter(|o| o.goal == Goal::Trigger)
                .flat_map(|o| online.iter().filter(|p| self.score(&p.0, &o.name).is_some_and(|s| !s.locked)).map(|p| (o.name.clone(), p.1)))
                .collect(),
            online: online.iter().map(|p| p.0.clone()).collect(),
            goals,
            stats: Some(Arc::new(stats)).filter(|s| !s.is_empty()),
            teams: self.teams.clone(),
            members,
            scored: self.scores.keys().filter_map(|k| read_id(k)).collect(),
        }
    }

    // ---- the file ----

    pub fn save(&self) -> Compound {
        let objectives: Vec<Nbt> = self
            .objectives
            .iter()
            .map(|o| {
                let mut c = Compound::new()
                    .with("Name", o.name.as_str())
                    .with("CriteriaName", o.goal.name())
                    .with("DisplayName", o.shown.clone())
                    .with("RenderType", if o.hearts { "hearts" } else { "integer" })
                    .with("display_auto_update", o.follows);
                o.format.iter().for_each(|f| c.set("format", f.save()));
                c.into()
            })
            .collect();
        let mut scores: Vec<Nbt> = Vec::new();
        for (who, all) in &self.scores {
            for (id, s) in all {
                let Some(o) = self.by_id(*id) else { continue };
                let mut c = Compound::new().with("Name", who.as_str()).with("Objective", o.name.as_str()).with("Score", s.value).with("Locked", s.locked);
                s.shown.iter().for_each(|t| c.set("display", t.clone()));
                s.format.iter().for_each(|f| c.set("format", f.save()));
                scores.push(c.into());
            }
        }
        let mut slots = Compound::new();
        for i in 0..SLOTS {
            self.displayed(i).iter().for_each(|o| slots.set(&slot_name(i), o.name.as_str()));
        }
        let teams: Vec<Nbt> = self
            .teams
            .iter()
            .map(|t| {
                let mut c = Compound::new()
                    .with("Name", t.name.as_str())
                    .with("DisplayName", t.shown.clone())
                    .with("AllowFriendlyFire", t.friendly_fire)
                    .with("SeeFriendlyInvisibles", t.sees_hidden)
                    .with("MemberNamePrefix", t.prefix.clone())
                    .with("MemberNameSuffix", t.suffix.clone())
                    .with("NameTagVisibility", SIGHTS[t.tags as usize])
                    .with("DeathMessageVisibility", SIGHTS[t.deaths as usize])
                    .with("CollisionRule", SHOVES[t.shoves as usize])
                    .with("Players", t.members.iter().map(|m| Nbt::from(m.as_str())).collect::<Vec<_>>());
                t.colour.iter().for_each(|n| c.set("TeamColor", COLOURS[*n as usize]));
                c.into()
            })
            .collect();
        Compound::new().with("Objectives", objectives).with("PlayerScores", scores).with("DisplaySlots", slots).with("Teams", teams)
    }

    pub fn load(c: &Compound) -> Self {
        let mut b = Self::default();
        let format = |c: &Compound| c.compound("format").and_then(Format::load);
        let on = |c: &Compound, k: &str, none: bool| c.int(k).map_or(none, |v| v != 0);
        for c in c.list("Objectives").iter().filter_map(Nbt::as_compound) {
            let (Some(name), Some(goal)) = (c.str("Name"), c.str("CriteriaName").and_then(Goal::named)) else { continue };
            b.add_objective(name, goal, c.get("DisplayName").cloned().unwrap_or_else(|| name.into()));
            let (hearts, follows, format) = (c.str("RenderType") == Some("hearts"), on(c, "display_auto_update", false), format(c));
            b.modify(name, |o| (o.hearts, o.follows, o.format) = (hearts, follows, format));
        }
        for c in c.list("PlayerScores").iter().filter_map(Nbt::as_compound) {
            let (Some(who), Some(o)) = (c.str("Name"), c.str("Objective")) else { continue };
            let Some(a) = b.open(&Holder::named(who), o) else { continue };
            *b.entry(&a) = Score { value: c.int("Score").unwrap_or(0) as i32, locked: on(c, "Locked", false), shown: c.get("display").cloned(), format: format(c) };
        }
        for (slot, name) in c.compound("DisplaySlots").into_iter().flat_map(Compound::entries) {
            if let (Some(i), Some(_)) = (slot_named(slot), name.as_str().and_then(|n| b.objective(n))) {
                b.display(i, name.as_str());
            }
        }
        for c in c.list("Teams").iter().filter_map(Nbt::as_compound) {
            let Some(name) = c.str("Name") else { continue };
            b.add_team(name);
            let pick = |k: &str, of: &[&str]| c.str(k).and_then(|v| of.iter().position(|x| *x == v)).unwrap_or(0) as u8;
            let text = |k: &str| c.get(k).cloned().unwrap_or_else(|| "".into());
            b.modify_team(name, |t| {
                t.shown = c.get("DisplayName").cloned().unwrap_or_else(|| name.into());
                (t.prefix, t.suffix) = (text("MemberNamePrefix"), text("MemberNameSuffix"));
                (t.friendly_fire, t.sees_hidden) = (on(c, "AllowFriendlyFire", true), on(c, "SeeFriendlyInvisibles", true));
                (t.tags, t.deaths, t.shoves) = (pick("NameTagVisibility", &SIGHTS), pick("DeathMessageVisibility", &SIGHTS), pick("CollisionRule", &SHOVES));
                t.colour = c.str("TeamColor").and_then(|v| COLOURS.iter().position(|x| *x == v)).map(|i| i as u8);
            });
            c.list("Players").iter().filter_map(Nbt::as_str).for_each(|p| _ = b.join(p, name));
        }
        if crate::pred::anything_asked() {
            let all = b.scores.iter().flat_map(|(who, l)| l.iter().map(move |s| (who, s)));
            crate::pred::scores_are(all.filter_map(|(who, s)| Some(((b.by_id(s.0)?.name.clone(), who.to_string()), s.1.value))).collect());
        }
        b.out.clear();
        b.unsaved = false;
        b.stale = true;
        b
    }
}

/// How scores and teams call somebody: players by name, everything else by id.
pub fn holder_name(e: &Entity) -> String {
    e.player().map_or_else(|| written(e.uuid), |p| p.profile.name.clone())
}

// ---- during the tick ----

/// Whether it can belong to somebody and then takes the side of its owner.
fn tamable(kind: u16) -> bool {
    matches!(kind, entity::WOLF | entity::CAT | entity::PARROT | entity::NAUTILUS | entity::ZOMBIE_NAUTILUS)
}

fn master(e: &Entity) -> Option<u128> {
    mob::of(e).filter(|_| tamable(e.kind) && e.has_bit(mob::bit::TAME)).and_then(|m| m.owner)
}

impl World {
    /// `getTeam`: tame animals are on the team of their owner.
    #[inline]
    pub fn team_of(&self, e: &Entity) -> Option<&Arc<Team>> {
        let v = &self.env.board;
        if v.members.is_empty() {
            return None;
        }
        v.team(e.uuid).or_else(|| v.team(master(e)?))
    }

    fn same_team(&self, a: &Entity, b: &Entity) -> bool {
        !self.env.board.members.is_empty() && matches!((self.team_of(a), self.team_of(b)), (Some(a), Some(b)) if Arc::ptr_eq(a, b))
    }

    /// The opposite of `doTeamsAllowDamage`.
    pub fn spares(&self, a: &Entity, b: &Entity) -> bool {
        self.same_team(a, b) && self.team_of(a).is_some_and(|t| !t.friendly_fire)
    }

    /// `isAlliedTo`.
    pub fn allied(&self, a: &Entity, b: &Entity) -> bool {
        a.id == b.id || self.same_team(a, b) || self.sides_with(a, b) || self.sides_with(b, a)
    }

    /// Bonds other than teams.
    fn sides_with(&self, a: &Entity, b: &Entity) -> bool {
        if crate::raid::is_illager(a.kind) {
            let friend = |b: &Entity| b.tag(EntityTag::IllagerFriends) && self.team_of(a).is_none() && self.team_of(b).is_none();
            let caller = || mob::of(b).and_then(|m| m.owner).filter(|_| a.kind == entity::EVOKER && b.kind == entity::VEX);
            return friend(b) || caller().is_some_and(|o| o == a.uuid || self.entities.by_uuid(o).and_then(|o| self.entities.get(o)).is_some_and(|o| self.same_team(a, o) || friend(o)));
        }
        match a.kind {
            entity::ALLAY => mob::of(a).is_some_and(|m| m.owner == Some(b.uuid)) && b.player().is_some(),
            _ => master(a) == Some(b.uuid),
        }
    }

    /// `EntitySelector.pushableBy`, as far as teams have a say.
    pub fn may_shove(&self, a: &Entity, b: &Entity) -> bool {
        if self.env.board.members.is_empty() {
            return true;
        }
        let rule = |e: &Entity| self.team_of(e).map_or(0, |t| t.shoves);
        let (mine, theirs) = (rule(a), rule(b));
        if mine == 1 || theirs == 1 {
            return false;
        }
        let same = self.same_team(a, b);
        !(same && (mine == 3 || theirs == 3)) && (same || mine != 2 && theirs != 2)
    }

    /// The name of somebody as others read it, with what the team adds.
    pub fn title_of(&self, e: &Entity) -> Nbt {
        let name = crate::player::name_of(e);
        self.team_of(e).map_or_else(|| name.clone(), |t| t.dress(name.clone()))
    }

    /// Puts something new on the team of `like`.
    pub fn enlist(&mut self, who: u128, like: &Entity) {
        if let Some(t) = self.team_of(like).map(|t| t.name.clone()) {
            self.score_news.push(News::Joins(who, t));
        }
    }

    /// `awardKillScore` and what else scores make of a death.
    pub fn score_death(&mut self, e: &Entity, by: Option<i32>) {
        let v = &self.env.board;
        if v.goals.is_empty() {
            return;
        }
        if e.player().is_some() && v.wants(Goal::Deaths) {
            self.score_news.push(News::Died(e.id));
        }
        if let Some(by) = by.filter(|b| *b != e.id) {
            let colour = self.env.board.team(e.uuid).and_then(|t| t.colour);
            self.score_news.push(News::Killed { by, who: holder_name(e), player: e.player().is_some(), colour });
        }
    }
}

/// What the numbers of a player were when scores last looked. Mojang's server looks at each new body for the first time.
#[derive(Clone, Debug)]
pub struct Seen(f32, [i32; 5]);

impl Default for Seen {
    fn default() -> Self {
        Self(f32::NAN, [i32::MIN; 5])
    }
}

/// `ServerPlayer.doTick`: notes every number that has changed.
pub fn look(e: &mut Entity, w: &mut World) {
    let health = e.living.as_ref().map_or(0.0, |l| l.health + l.absorption);
    let armor = e.attr(vs_data::ids::attribute::ARMOR).floor() as i32;
    let (id, air) = (e.id, e.air);
    let p = e.p();
    let now = Seen(health, [p.food.level, air, armor, p.xp_total, p.xp_level]);
    if now.0 == p.seen.0 && now.1 == p.seen.1 {
        return;
    }
    let was = std::mem::replace(&mut p.seen, now.clone());
    let v = &w.env.board;
    if v.goals.is_empty() {
        return;
    }
    if now.0 != was.0 && v.wants(Goal::Health) {
        w.score_news.push(News::Is(Goal::Health, id, health.ceil() as i32));
    }
    for (i, g) in [Goal::Food, Goal::Air, Goal::Armor, Goal::Xp, Goal::Level].into_iter().enumerate() {
        if now.1[i] != was.1[i] && w.env.board.wants(g) {
            w.score_news.push(News::Is(g, id, now.1[i]));
        }
    }
}

impl Game {
    /// Somebody as a holder of scores.
    pub fn holder(&self, id: i32) -> Option<Holder> {
        let w = self.islands().find(|w| w.entities.has(id))?;
        let e = w.entities.get(id)?;
        Some(Holder { name: holder_name(e), shown: Some(w.title_of(e)) })
    }

    /// Gives islands a new picture of the board, if it has changed in a way that concerns them.
    pub fn show_board(&mut self) {
        if !std::mem::take(&mut self.board.stale) {
            return;
        }
        self.board.dressed = false;
        let online: Vec<(String, u128)> = self.everybody().iter().filter_map(|p| self.entity(*p)?.player()).map(|p| (p.profile.name.clone(), p.profile.uuid)).collect();
        let mut v = self.board.view(&online);
        v.bars = self.bars.all.keys().cloned().collect();
        let v = Arc::new(v);
        for w in self.islands_mut() {
            w.env.board = v.clone();
            for id in w.entities.players.clone() {
                if let Some(p) = w.entities.player(id) {
                    p.counts.watched = v.stats.clone();
                }
            }
        }
    }

    /// Enters what has happened on the islands, and tells players.
    pub fn tend_scores(&mut self) {
        self.hear_scores();
        for w in std::mem::take(&mut self.board.out) {
            self.broadcast(w);
        }
        self.show_board();
    }

    pub fn hear_scores(&mut self) {
        let news: Vec<News> = self.islands_mut().flat_map(|w| std::mem::take(&mut w.score_news)).collect();
        for n in news {
            match n {
                News::Is(g, id, v) => {
                    let Some(who) = self.holder(id) else { continue };
                    self.board.count(g, &who, |_| v);
                }
                News::Died(id) => {
                    let Some(who) = self.holder(id) else { continue };
                    self.board.count(Goal::Deaths, &who, |n| n.wrapping_add(1));
                }
                News::Killed { by, who, player, colour } => {
                    if self.entity(by).is_none_or(|e| e.player().is_none()) {
                        continue;
                    }
                    let Some(killer) = self.holder(by) else { continue };
                    let theirs = self.board.team_of(&killer.name).and_then(|t| t.colour);
                    self.board.count(Goal::AllKills, &killer, |n| n.wrapping_add(1));
                    if player {
                        self.board.count(Goal::PlayerKills, &killer, |n| n.wrapping_add(1));
                    }
                    if let Some(c) = colour {
                        self.board.count(Goal::TeamKill(c), &killer, |n| n.wrapping_add(1));
                    }
                    if let Some(c) = theirs {
                        self.board.count(Goal::KilledByTeam(c), &Holder::named(&who), |n| n.wrapping_add(1));
                    }
                }
                News::Joins(who, team) => _ = self.board.join(&written(who), &team),
                News::Leaves(who) => _ = self.board.leave(&written(who)),
                News::Gone(who) => {
                    let name = written(who);
                    self.board.forget(&name);
                    self.board.leave(&name);
                }
                News::Obituary(id, text) => self.mourn(id, &text),
            }
        }
        if self.world.env.board.stats.is_some() {
            for id in self.everybody() {
                let Some(p) = self.home(id).entities.player(id).filter(|p| !p.counts.steps.is_empty()) else { continue };
                let steps = std::mem::take(&mut p.counts.steps);
                let Some(who) = self.holder(id) else { continue };
                for (s, n) in steps {
                    self.board.count(Goal::Stat(s), &who, |v| n.map_or(0, |n| v.wrapping_add(n)));
                }
            }
        }
    }

    /// Tells only the team of the dead, or everybody else.
    fn mourn(&mut self, id: i32, text: &Nbt) {
        let Some(who) = self.holder(id).map(|h| h.name) else { return };
        let Some(team) = self.board.team_of(&who).cloned() else { return };
        for p in self.everybody() {
            if let Some(p) = self.home(p).entities.player(p) {
                let own = team.members.contains(&p.profile.name);
                if if team.deaths == 2 { own && p.profile.name != who } else { !own } {
                    p.tell(text.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        let u = 0x0123_4567_89ab_cdef_0011_2233_4455_6677;
        assert_eq!(written(u), "01234567-89ab-cdef-0011-223344556677");
        assert_eq!(read_id(&written(u)), Some(u));
        assert_eq!(read_id("Bob"), None);
        assert_eq!(read_id("a-b-c-d-x"), None);
    }

    #[test]
    fn board_survives_the_file() {
        let mut b = Board::default();
        assert!(b.add_objective("a", Goal::Dummy, "A".into()));
        assert!(!b.add_objective("a", Goal::Dummy, "A".into()));
        assert!(b.add_objective("jumps", Goal::named("health").unwrap(), "J".into()));
        b.modify("a", |o| o.format = Some(Format::Styled(Compound::new().with("color", "red"))));
        b.display(1, Some("a"));
        b.display(4, Some("jumps"));
        let mut s = b.open(&Holder::named("Bob"), "a").unwrap();
        b.set(&mut s, 7);
        b.lock(&mut s, false);
        b.add_team("red");
        b.modify_team("red", |t| (t.colour, t.shoves, t.friendly_fire) = (Some(12), 3, false));
        b.join("Bob", "red");
        let c = b.save();
        let n = Board::load(&c);
        assert_eq!(n.save(), c);
        assert_eq!(n.score("Bob", "a").map(|s| (s.value, s.locked)), Some((7, false)));
        assert_eq!(n.team_of("Bob").map(|t| t.name.as_str()), Some("red"));
        assert_eq!(n.displayed(4).map(|o| o.name.as_str()), Some("jumps"));
    }

    /// Which packets clients get, by their numbers.
    #[test]
    fn only_what_is_shown_is_told() {
        let mut b = Board::default();
        let sent = |b: &mut Board| std::mem::take(&mut b.out).len();
        b.add_objective("a", Goal::Dummy, "A".into());
        let mut s = b.open(&Holder::named("Bob"), "a").unwrap();
        b.set(&mut s, 7);
        assert_eq!(sent(&mut b), 0);
        b.display(1, Some("a"));
        assert_eq!(sent(&mut b), 3);
        b.set(&mut s, 7);
        assert_eq!(sent(&mut b), 0);
        b.display(0, Some("a"));
        assert_eq!(sent(&mut b), 1);
        b.set(&mut s, 8);
        assert_eq!(sent(&mut b), 1);
        b.display(1, None);
        assert_eq!(sent(&mut b), 1);
        b.forget_one("Bob", "a");
        assert_eq!(sent(&mut b), 1);
        assert!(b.holders().is_empty());
        b.remove_objective("a");
        assert_eq!(sent(&mut b), 1);
    }
}
