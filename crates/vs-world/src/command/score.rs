//! `/scoreboard`, `/team`, `/teammsg` and `/trigger`, and what `execute` does with scores.

use super::{Answer, Call, Pick, range};
use crate::log::plain;
use crate::score::{COLOURS, Format, Goal, Holder, SHOVES, SIGHTS, read_id, slot_name, slot_named};
use vs_net::nbt::{Compound, Nbt};

/// Where the outcome of a command goes that `execute store` started. `next` is the one given before it.
pub(super) struct Store {
    next: Option<u32>,
    to: Target,
    result: bool,
}

enum Target {
    Score(Vec<Holder>, String),
    /// The value of a bossbar, or its maximum.
    Bar(String, bool),
    /// A place in some data, what kind of number belongs there, and how many times the outcome.
    Data(super::pack::Source, crate::path::Path, String, f64),
}

/// `Done 5 times for Bob` or `for 3 entities`.
fn each(who: &[Holder]) -> String {
    match who {
        [one] => one.title(),
        all => format!("{} entities", all.len()),
    }
}

impl<'a> Call<'a> {
    /// `ScoreHolderArgument`: players and entities, all known holders, or just a name.
    fn holders(&mut self) -> Result<Vec<Holder>, String> {
        let s = self.next("name")?;
        if s.starts_with('@') {
            return Ok(self.who(s)?.into_iter().filter_map(|id| self.g.holder(id)).collect());
        }
        if s == "*" {
            let all: Vec<Holder> = self.g.board.holders().iter().map(|n| Holder::named(n)).collect();
            return if all.is_empty() { Err("No relevant score holders could be found".into()) } else { Ok(all) };
        }
        let id = if s.starts_with('#') {
            None
        } else if let Some(u) = read_id(s) {
            self.g.islands().find_map(|w| w.entities.by_uuid(u))
        } else {
            self.g.find_player(s)
        };
        Ok(vec![id.and_then(|id| self.g.holder(id)).unwrap_or_else(|| Holder::named(s))])
    }

    /// The same one after a change of team.
    fn renamed(&self, mut h: Holder, team: Option<&str>) -> Holder {
        let id = read_id(&h.name).map_or_else(|| self.g.find_player(&h.name), |u| self.g.islands().find_map(|w| w.entities.by_uuid(u)));
        if let Some(e) = id.and_then(|id| self.g.entity(id)) {
            let name = crate::player::name_of(e);
            h.shown = Some(match team.and_then(|t| self.g.board.team(t)) {
                Some(t) => t.dress(name),
                None => name,
            });
        }
        h
    }

    /// The same where only one is allowed.
    fn one_holder(&mut self) -> Result<Holder, String> {
        if let Some(t) = self.words.front().and_then(|w| w.strip_prefix('@')) {
            let p = Pick::read(t, self.at())?;
            if p.of != 's' && p.most > 1 {
                return Err("Only one entity is allowed, but the provided selector allows more than one".into());
            }
        }
        self.holders()?.into_iter().next().ok_or("No entity was found".into())
    }

    fn objective(&mut self) -> Result<String, String> {
        let s = self.next("objective")?;
        if self.g.board.objective(s).is_some() { Ok(s.to_owned()) } else { Err(format!("Unknown scoreboard objective '{s}'")) }
    }

    fn open_objective(&mut self) -> Result<String, String> {
        let s = self.objective()?;
        if self.g.board.objective(&s).is_some_and(|o| o.goal.read_only()) { Err(format!("Scoreboard objective '{s}' is read-only")) } else { Ok(s) }
    }

    fn title_of(&self, objective: &str) -> String {
        self.g.board.objective(objective).map_or_else(String::new, |o| o.title())
    }

    /// `blank`, `fixed <text>`, `styled <style>`, or nothing.
    fn format(&mut self) -> Result<Option<Format>, String> {
        let Some(how) = self.words.pop_front() else { return Ok(None) };
        Ok(Some(match how {
            "blank" => Format::Blank,
            "fixed" => Format::Fixed(self.text_here()?),
            "styled" => match self.component()? {
                Nbt::Compound(c) => Format::Styled(c),
                _ => return Err("Expected a style like {color:\"red\"}".into()),
            },
            _ => return Err(format!("Expected blank, fixed or styled: {how}")),
        }))
    }

    /// A text with scores and names filled in, for whoever runs the command.
    pub(super) fn text_here(&mut self) -> Result<Nbt, String> {
        let t = self.component()?;
        self.resolve(&t, self.by)
    }

    /// `ComponentUtils.resolve`: puts scores and the names that selectors find into a text. `for_whom` reads it.
    pub(super) fn resolve(&mut self, t: &Nbt, for_whom: Option<i32>) -> Result<Nbt, String> {
        let mut c = match t {
            Nbt::List(l) => return Ok(l.iter().map(|t| self.resolve(t, for_whom)).collect::<Result<Vec<_>, _>>()?.into()),
            Nbt::Compound(c) => c.clone(),
            t => return Ok(t.clone()),
        };
        if let Some(s) = c.compound("score").cloned() {
            let (name, objective) = (s.str("name").unwrap_or_default(), s.str("objective").unwrap_or_default());
            let who = match name.strip_prefix('@') {
                Some(_) => match self.seek(name)?[..] {
                    [] => Some(name.to_owned()),
                    [id] => self.g.holder(id).map(|h| h.name),
                    _ => return Err("Only one entity is allowed, but the provided selector allows more than one".into()),
                },
                None if name == "*" => for_whom.and_then(|id| self.g.holder(id)).map(|h| h.name),
                None => Some(name.to_owned()),
            };
            let n = who.and_then(|w| self.g.board.score(&w, objective).map(|s| s.value.to_string())).unwrap_or_default();
            c.remove("score");
            c.set("text", n.as_str());
        } else if let Some(s) = c.str("selector").map(str::to_owned) {
            let names: Vec<Nbt> = self.seek(&s)?.into_iter().filter_map(|id| self.g.holder(id)?.shown).collect();
            let between = c.get("separator").cloned().unwrap_or_else(|| Compound::new().with("text", ", ").with("color", "gray").into());
            let between = self.resolve(&between, for_whom)?;
            let mut parts = Vec::new();
            for n in names {
                if !parts.is_empty() {
                    parts.push(between.clone());
                }
                parts.push(n);
            }
            parts.extend(c.list("extra").iter().cloned());
            c.remove("selector");
            c.remove("separator");
            c.set("text", "");
            if !parts.is_empty() {
                c.set("extra", parts);
            }
        }
        for k in ["extra", "with"] {
            if let Some(l) = c.get(k).filter(|l| matches!(l, Nbt::List(_))).cloned() {
                let l = self.resolve(&l, for_whom)?;
                c.set(k, l);
            }
        }
        Ok(c.into())
    }

    pub(super) fn scoreboard(&mut self) -> Answer {
        match (self.next("objectives or players")?, self.next("what to do")?) {
            ("objectives", what) => self.objectives(what),
            ("players", what) => self.scores(what),
            (s, _) => Err(format!("Expected objectives or players: {s}")),
        }
    }

    fn objectives(&mut self, what: &str) -> Answer {
        match what {
            "list" => {
                let all: Vec<String> = self.g.board.objectives().iter().map(|o| o.title()).collect();
                self.worth = all.len() as i32;
                Ok(if all.is_empty() { "There are no objectives".into() } else { format!("There are {} objective(s): {}", all.len(), all.join(", ")) })
            }
            "add" => {
                let name = self.next("name")?.to_owned();
                let s = self.next("criteria")?;
                let goal = Goal::named(s).ok_or(format!("Unknown criterion '{s}'"))?;
                let shown = if self.words.is_empty() { name.as_str().into() } else { self.text_here()? };
                if !self.g.board.add_objective(&name, goal, shown) {
                    return Err("An objective already exists by that name".into());
                }
                self.worth = self.g.board.objectives().len() as i32;
                Ok(format!("Created new objective {}", self.title_of(&name)))
            }
            "remove" => {
                let o = self.objective()?;
                let title = self.title_of(&o);
                self.g.board.remove_objective(&o);
                self.worth = self.g.board.objectives().len() as i32;
                Ok(format!("Removed objective {title}"))
            }
            "setdisplay" => {
                let s = self.next("slot")?;
                let slot = slot_named(s).ok_or(format!("Unknown display slot '{s}'"))?;
                self.worth = 0;
                let now = self.g.board.displayed(slot).map(|o| o.name.clone());
                if self.words.is_empty() {
                    if now.is_none() {
                        return Err("Nothing changed. That display slot is already empty".into());
                    }
                    self.g.board.display(slot, None);
                    return Ok(format!("Cleared any objectives in display slot {}", slot_name(slot)));
                }
                let o = self.objective()?;
                if now.as_ref() == Some(&o) {
                    return Err("Nothing changed. That display slot is already showing that objective".into());
                }
                self.g.board.display(slot, Some(&o));
                Ok(format!("Set display slot {} to show objective {}", slot_name(slot), self.g.board.objective(&o).map_or_else(String::new, |o| plain(&o.shown))))
            }
            "modify" => {
                let o = self.objective()?;
                let what = self.next("what to change")?;
                self.worth = 0;
                let Some(was) = self.g.board.objective(&o).cloned() else { return Err("Nothing changed".into()) };
                match what {
                    "displayname" => {
                        let t = self.text_here()?;
                        if t == was.shown {
                            return Ok(String::new());
                        }
                        self.g.board.modify(&o, |o| o.shown = t);
                        Ok(format!("Changed the display name of {o} to {}", self.title_of(&o)))
                    }
                    "rendertype" => {
                        let hearts = match self.next("hearts or integer")? {
                            "hearts" => true,
                            "integer" => false,
                            s => return Err(format!("Expected hearts or integer: {s}")),
                        };
                        if hearts == was.hearts {
                            return Ok(String::new());
                        }
                        self.g.board.modify(&o, |o| o.hearts = hearts);
                        Ok(format!("Changed the render type of objective {}", self.title_of(&o)))
                    }
                    "displayautoupdate" => {
                        let on = self.flag()?;
                        if on == was.follows {
                            return Ok(String::new());
                        }
                        self.g.board.modify(&o, |o| o.follows = on);
                        Ok(format!("{} display auto-update for objective {o}", if on { "Enabled" } else { "Disabled" }))
                    }
                    "numberformat" => {
                        let f = self.format()?;
                        let how = if f.is_some() { "Changed" } else { "Cleared" };
                        self.g.board.modify(&o, |o| o.format = f);
                        Ok(format!("{how} the default number format of objective {o}"))
                    }
                    s => Err(format!("Expected displayautoupdate, displayname, numberformat or rendertype: {s}")),
                }
            }
            s => Err(format!("Expected add, list, modify, remove or setdisplay: {s}")),
        }
    }

    pub(super) fn flag(&mut self) -> Result<bool, String> {
        match self.next("true or false")? {
            "true" => Ok(true),
            "false" => Ok(false),
            s => Err(format!("Expected true or false: {s}")),
        }
    }

    fn scores(&mut self, what: &str) -> Answer {
        match what {
            "list" if self.words.is_empty() => {
                let all = self.g.board.holders();
                self.worth = all.len() as i32;
                Ok(if all.is_empty() { "There are no tracked entities".into() } else { format!("There are {} tracked entity/entities: {}", all.len(), all.join(", ")) })
            }
            "list" => {
                let who = self.one_holder()?;
                let all: Vec<String> = self.g.board.scores_of(&who.name).iter().map(|(o, n)| format!("{}: {n}", o.title())).collect();
                self.worth = all.len() as i32;
                Ok(if all.is_empty() { format!("{} has no scores to show", who.title()) } else { format!("{} has {} score(s):\n{}", who.title(), all.len(), all.join("\n")) })
            }
            "get" => {
                let who = self.one_holder()?;
                let o = self.objective()?;
                let n = self.g.board.score(&who.name, &o).ok_or(format!("Can't get value of {o} for {}; none is set", who.title()))?.value;
                self.worth = n;
                Ok(format!("{} has {n} {}", who.title(), self.title_of(&o)))
            }
            "set" | "add" | "remove" => {
                let all = self.holders()?;
                let o = self.open_objective()?;
                let n: i32 = self.number("score")?;
                if what != "set" && n < 0 {
                    return Err(format!("Integer must not be less than 0, found {n}"));
                }
                let mut sum = 0i32;
                let mut last = 0;
                for who in &all {
                    let b = &mut self.g.board;
                    let Some(mut a) = b.open(who, &o) else { continue };
                    last = match what {
                        "set" => n,
                        "add" => b.get(&a).wrapping_add(n),
                        _ => b.get(&a).wrapping_sub(n),
                    };
                    b.set(&mut a, last);
                    sum = sum.wrapping_add(last);
                }
                self.worth = sum;
                let (title, whom) = (self.title_of(&o), each(&all));
                let now = if all.len() == 1 { format!(" (now {last})") } else { String::new() };
                Ok(match what {
                    "set" => format!("Set {title} for {whom} to {n}"),
                    "add" => format!("Added {n} to {title} for {whom}{now}"),
                    _ => format!("Removed {n} from {title} for {whom}{now}"),
                })
            }
            "reset" => {
                let all = self.holders()?;
                self.worth = all.len() as i32;
                if self.words.is_empty() {
                    all.iter().for_each(|h| self.g.board.forget(&h.name));
                    return Ok(format!("Reset all scores for {}", each(&all)));
                }
                let o = self.objective()?;
                all.iter().for_each(|h| self.g.board.forget_one(&h.name, &o));
                Ok(format!("Reset {} for {}", self.title_of(&o), each(&all)))
            }
            "enable" => {
                let all = self.holders()?;
                let o = self.objective()?;
                if self.g.board.objective(&o).is_none_or(|o| o.goal != Goal::Trigger) {
                    return Err("Enable only works on trigger-objectives".into());
                }
                let mut done = Vec::new();
                for who in all {
                    let b = &mut self.g.board;
                    let Some(mut a) = b.open(&who, &o) else { continue };
                    if b.score(&who.name, &o).is_some_and(|s| s.locked) {
                        b.lock(&mut a, false);
                        done.push(who);
                    }
                }
                self.worth = done.len() as i32;
                if done.is_empty() {
                    return Err("Nothing changed. That trigger is already enabled".into());
                }
                Ok(format!("Enabled trigger {} for {}", self.title_of(&o), each(&done)))
            }
            "display" => {
                let what = self.next("name or numberformat")?;
                if !matches!(what, "name" | "numberformat") {
                    return Err(format!("Expected name or numberformat: {what}"));
                }
                let all = self.holders()?;
                let o = self.objective()?;
                self.worth = all.len() as i32;
                let b = |s: &mut Self, f: &mut dyn FnMut(&mut crate::score::Board, &mut crate::score::Access)| {
                    for who in &all {
                        if let Some(mut a) = s.g.board.open(who, &o) {
                            f(&mut s.g.board, &mut a);
                        }
                    }
                };
                if what == "name" {
                    let t = if self.words.is_empty() { None } else { Some(self.text_here()?) };
                    b(self, &mut |b, a| b.show(a, t.clone()));
                    let title = self.title_of(&o);
                    return Ok(match t {
                        Some(t) => format!("Changed the display name to {} for {} in {title}", plain(&t), each(&all)),
                        None => format!("Cleared the display name for {} in {title}", each(&all)),
                    });
                }
                let f = self.format()?;
                b(self, &mut |b, a| b.write_as(a, f.clone()));
                Ok(format!("{} the number format for {} in {}", if f.is_some() { "Changed" } else { "Cleared" }, each(&all), self.title_of(&o)))
            }
            "operation" => {
                let all = self.holders()?;
                let o = self.open_objective()?;
                let how = self.next("operation")?;
                let from = self.holders()?;
                let p = self.objective()?;
                if !["=", "+=", "-=", "*=", "/=", "%=", "<", ">", "><"].contains(&how) {
                    return Err("Invalid operation".into());
                }
                if how == "><" && self.g.board.objective(&p).is_some_and(|o| o.goal.read_only()) {
                    return Err(format!("Scoreboard objective '{p}' is read-only"));
                }
                let (mut sum, mut last) = (0i32, 0);
                for who in &all {
                    let b = &mut self.g.board;
                    let Some(mut a) = b.open(who, &o) else { continue };
                    for f in &from {
                        let Some(mut s) = b.open(f, &p) else { continue };
                        let (x, y) = (b.get(&a), b.get(&s));
                        let n = match how {
                            "/=" | "%=" if y == 0 => return Err("Cannot divide by zero".into()),
                            "+=" => x.wrapping_add(y),
                            "-=" => x.wrapping_sub(y),
                            "*=" => x.wrapping_mul(y),
                            // Rounded down, and with the sign of the divisor.
                            "/=" => x.wrapping_div(y) - (x.wrapping_rem(y) != 0 && (x < 0) != (y < 0)) as i32,
                            "%=" => {
                                let r = x.wrapping_rem(y);
                                if r != 0 && (r < 0) != (y < 0) { r + y } else { r }
                            }
                            "<" => x.min(y),
                            ">" => x.max(y),
                            _ => y,
                        };
                        b.set(&mut a, n);
                        if how == "><" {
                            b.set(&mut s, x);
                        }
                    }
                    last = b.get(&a);
                    sum = sum.wrapping_add(last);
                }
                self.worth = sum;
                let title = self.title_of(&o);
                Ok(if all.len() == 1 { format!("Set {title} for {} to {last}", each(&all)) } else { format!("Updated {title} for {}", each(&all)) })
            }
            s => Err(format!("Expected add, display, enable, get, list, operation, remove, reset or set: {s}")),
        }
    }

    pub(super) fn trigger(&mut self) -> Answer {
        let o = self.objective()?;
        let me = self.by.filter(|b| self.g.entity(*b).is_some_and(|e| e.player().is_some())).and_then(|b| self.g.holder(b)).ok_or("A player is required to run this command here")?;
        let how = self.words.pop_front();
        let n: i32 = match how {
            None => 1,
            Some("add" | "set") => self.number("value")?,
            Some(s) => return Err(format!("Expected add or set: {s}")),
        };
        let b = &mut self.g.board;
        if b.objective(&o).is_none_or(|o| o.goal != Goal::Trigger) {
            return Err("You can only trigger objectives that are 'trigger' type".into());
        }
        if b.score(&me.name, &o).is_none_or(|s| s.locked) {
            return Err("You cannot trigger this objective yet".into());
        }
        let Some(mut a) = b.open(&me, &o) else { return Err("Nothing changed".into()) };
        b.lock(&mut a, true);
        let new = if how == Some("set") { n } else { b.get(&a).wrapping_add(n) };
        b.set(&mut a, new);
        self.worth = new;
        let title = self.title_of(&o);
        Ok(match how {
            None => format!("Triggered {title}"),
            Some("add") => format!("Triggered {title} (added {n} to value)"),
            _ => format!("Triggered {title} (set value to {n})"),
        })
    }

    fn team_named(&mut self) -> Result<String, String> {
        let s = self.next("team")?;
        if self.g.board.team(s).is_some() { Ok(s.to_owned()) } else { Err(format!("Unknown team '{s}'")) }
    }

    pub(super) fn team(&mut self) -> Answer {
        let what = self.next("what to do")?;
        let title = |s: &Self, t: &str| s.g.board.team(t).map_or_else(String::new, |t| t.title());
        match what {
            "list" if self.words.is_empty() => {
                let all: Vec<String> = self.g.board.teams().iter().map(|t| t.title()).collect();
                self.worth = all.len() as i32;
                Ok(if all.is_empty() { "There are no teams".into() } else { format!("There are {} team(s): {}", all.len(), all.join(", ")) })
            }
            "list" => {
                let t = self.team_named()?;
                let all: Vec<String> = self.g.board.team(&t).map(|t| t.members.iter().cloned().collect()).unwrap_or_default();
                self.worth = all.len() as i32;
                let t = title(self, &t);
                Ok(if all.is_empty() { format!("There are no members on team {t}") } else { format!("Team {t} has {} member(s): {}", all.len(), all.join(", ")) })
            }
            "add" => {
                let name = self.next("name")?.to_owned();
                let shown = if self.words.is_empty() { None } else { Some(self.text_here()?) };
                if !self.g.board.add_team(&name) {
                    return Err("A team already exists by that name".into());
                }
                let shown = shown.unwrap_or_else(|| name.as_str().into());
                self.g.board.modify_team(&name, |t| t.shown = shown);
                self.worth = self.g.board.teams().len() as i32;
                Ok(format!("Created team {}", title(self, &name)))
            }
            "remove" => {
                let t = self.team_named()?;
                let name = title(self, &t);
                self.g.board.remove_team(&t);
                self.worth = self.g.board.teams().len() as i32;
                Ok(format!("Removed team {name}"))
            }
            "empty" => {
                let t = self.team_named()?;
                let all: Vec<String> = self.g.board.team(&t).map(|t| t.members.iter().cloned().collect()).unwrap_or_default();
                if all.is_empty() {
                    return Err("Nothing changed. That team is already empty".into());
                }
                all.iter().for_each(|m| _ = self.g.board.leave(m));
                self.worth = all.len() as i32;
                Ok(format!("Removed {} member(s) from team {}", all.len(), title(self, &t)))
            }
            "join" => {
                let t = self.team_named()?;
                let all = if self.words.is_empty() { vec![self.me().ok().and_then(|me| self.g.holder(me)).ok_or("An entity is required to run this command here")?] } else { self.holders()? };
                all.iter().for_each(|h| _ = self.g.board.join(&h.name, &t));
                self.worth = all.len() as i32;
                let all: Vec<Holder> = all.into_iter().map(|h| self.renamed(h, Some(&t))).collect();
                let t = title(self, &t);
                Ok(if all.len() == 1 { format!("Added {} to team {t}", each(&all)) } else { format!("Added {} members to team {t}", all.len()) })
            }
            "leave" => {
                let all = self.holders()?;
                let gone: Vec<Holder> = all.into_iter().filter(|h| self.g.board.leave(&h.name)).collect();
                self.worth = gone.len() as i32;
                // Without a team they are back to their plain name.
                let gone: Vec<Holder> = gone.into_iter().map(|h| self.renamed(h, None)).collect();
                Ok(if gone.len() == 1 { format!("Removed {} from any team", each(&gone)) } else { format!("Removed {} members from any team", gone.len()) })
            }
            "modify" => {
                let t = self.team_named()?;
                self.modify_team(&t)
            }
            s => Err(format!("Expected add, empty, join, leave, list, modify or remove: {s}")),
        }
    }

    fn modify_team(&mut self, t: &str) -> Answer {
        let Some(was) = self.g.board.team(t).cloned() else { return Err(format!("Unknown team '{t}'")) };
        let what = self.next("what to change")?;
        let same = |what: &str| Err(format!("Nothing changed. {what}"));
        let pick = |s: &mut Self, of: &[&str; 4]| -> Result<u8, String> {
            let v = s.next("value")?;
            of.iter().position(|x| *x == v).map(|i| i as u8).ok_or(format!("Expected {}: {v}", of.join(", ")))
        };
        const SEEN: [&str; 4] = ["Always", "Never", "Hide for other teams", "Hide for own team"];
        const SHOVED: [&str; 4] = ["Always", "Never", "Push other teams", "Push own team"];
        self.worth = 0;
        let title = was.title();
        match what {
            "displayName" => {
                let v = self.text_here()?;
                if v == was.shown {
                    return same("That team already has that name");
                }
                self.g.board.modify_team(t, |t| t.shown = v);
                Ok(format!("Updated the name of team {}", self.g.board.team(t).map_or_else(String::new, |t| t.title())))
            }
            "color" => {
                let v = self.next("colour")?;
                let new = match v {
                    "reset" => None,
                    v => Some(COLOURS.iter().position(|c| *c == v).ok_or(format!("Unknown color '{v}'"))? as u8),
                };
                if new == was.colour {
                    return same("That team already has that color");
                }
                self.g.board.modify_team(t, |t| t.colour = new);
                Ok(if new.is_some() { format!("Updated the color for team {title} to {v}") } else { format!("Cleared the color for team {title}") })
            }
            "friendlyFire" => {
                let on = self.flag()?;
                if on == was.friendly_fire {
                    return same(&format!("Friendly fire is already {} for that team", if on { "enabled" } else { "disabled" }));
                }
                self.g.board.modify_team(t, |t| t.friendly_fire = on);
                Ok(format!("{} friendly fire for team {title}", if on { "Enabled" } else { "Disabled" }))
            }
            "seeFriendlyInvisibles" => {
                let on = self.flag()?;
                if on == was.sees_hidden {
                    return same(if on { "That team can already see invisible teammates" } else { "That team already can't see invisible teammates" });
                }
                self.g.board.modify_team(t, |t| t.sees_hidden = on);
                Ok(format!("Team {title} can {} see invisible teammates", if on { "now" } else { "no longer" }))
            }
            "nametagVisibility" => {
                let v = pick(self, &SIGHTS)?;
                if v == was.tags {
                    return same("Nametag visibility is already that value");
                }
                self.g.board.modify_team(t, |t| t.tags = v);
                Ok(format!("Nametag visibility for team {title} is now \"{}\"", SEEN[v as usize]))
            }
            "deathMessageVisibility" => {
                let v = pick(self, &SIGHTS)?;
                if v == was.deaths {
                    return same("Death message visibility is already that value");
                }
                self.g.board.modify_team(t, |t| t.deaths = v);
                Ok(format!("Death message visibility for team {title} is now \"{}\"", SEEN[v as usize]))
            }
            "collisionRule" => {
                let v = pick(self, &SHOVES)?;
                if v == was.shoves {
                    return same("Collision rule is already that value");
                }
                self.g.board.modify_team(t, |t| t.shoves = v);
                Ok(format!("Collision rule for team {title} is now \"{}\"", SHOVED[v as usize]))
            }
            "prefix" | "suffix" => {
                let v = self.text_here()?;
                self.worth = 1;
                let read = plain(&v);
                self.g.board.modify_team(t, |t| *(if what == "prefix" { &mut t.prefix } else { &mut t.suffix }) = v);
                Ok(format!("Team {what} set to {read}"))
            }
            s => Err(format!("Expected collisionRule, color, deathMessageVisibility, displayName, friendlyFire, nametagVisibility, prefix, seeFriendlyInvisibles or suffix: {s}")),
        }
    }

    /// `/teammsg`: only for the own team.
    pub(super) fn team_message(&mut self) -> Answer {
        let me = self.by.ok_or("An entity is required to run this command here")?;
        let text = self.text.trim();
        if text.is_empty() {
            return Err("Missing: message".into());
        }
        self.g.show_board();
        let w = self.g.home(me);
        let Some(e) = w.entities.get(me) else { return Err("No entity was found".into()) };
        let team = w.team_of(e).cloned().ok_or("You must be on a team to message your team")?;
        let name = w.title_of(e);
        let mut n = 0;
        for p in self.g.everybody() {
            let w = self.g.home(p);
            if p != me && !w.entities.get(p).is_some_and(|e| w.team_of(e).is_some_and(|t| t.name == team.name)) {
                continue;
            }
            let key = if p == me { "chat.type.team.sent" } else { "chat.type.team.text" };
            if let Some(p) = w.entities.player(p) {
                p.tell(Compound::new().with("translate", key).with("with", vec![team.label(), name.clone(), text.into()]).into());
                n += 1;
            }
        }
        self.worth = n;
        Ok(String::new())
    }

    // ---- execute ----

    /// `if score <holder> <objective> matches <range>`, or compared with another one.
    pub(super) fn score_test(&mut self) -> Result<bool, String> {
        let who = self.one_holder()?;
        let o = self.objective()?;
        let how = self.next("matches or a comparison")?;
        let a = self.g.board.score(&who.name, &o).map(|s| s.value);
        if how == "matches" {
            let s = self.next("range")?;
            let r = range(s).ok_or(format!("Not a range: {s}"))?;
            return Ok(a.is_some_and(|a| (r.0..=r.1).contains(&(a as f64))));
        }
        let who = self.one_holder()?;
        let o = self.objective()?;
        let b = self.g.board.score(&who.name, &o).map(|s| s.value);
        let (Some(a), Some(b)) = (a, b) else { return Ok(false) };
        Ok(match how {
            "=" => a == b,
            "<" => a < b,
            "<=" => a <= b,
            ">" => a > b,
            ">=" => a >= b,
            s => return Err(format!("Expected matches, =, <, <=, > or >=: {s}")),
        })
    }

    /// `store result|success score <holders> <objective>` and `bossbar <id> max|value`. Returns where it is kept.
    pub(super) fn store(&mut self, next: Option<u32>) -> Result<u32, String> {
        let result = match self.next("result or success")? {
            "result" => true,
            "success" => false,
            s => return Err(format!("Expected result or success: {s}")),
        };
        let place = self.next("where")?;
        let to = match place {
            "score" => Target::Score(self.holders()?, self.objective()?),
            "bossbar" => Target::Bar(self.bar_name()?, match self.next("max or value")? {
                "max" => true,
                "value" => false,
                s => return Err(format!("Expected max or value: {s}")),
            }),
            "block" | "entity" | "storage" => {
                self.words.push_front(place);
                let (s, p, kind, by) = self.data_target()?;
                Target::Data(s, p, kind, by)
            }
            s => return Err(format!("Not possible here yet: store {s}")),
        };
        self.stores.push(Store { next, to, result });
        Ok(self.stores.len() as u32 - 1)
    }

    /// Tells all stores of this command how it went.
    pub(super) fn report(&mut self, ok: bool) {
        let mut at = self.store;
        while let Some(s) = at.and_then(|i| self.stores.get(i as usize)) {
            let n = if !ok { 0 } else if s.result { self.worth } else { 1 };
            at = s.next;
            match &s.to {
                Target::Score(who, objective) => {
                    if self.g.board.objective(objective).is_some_and(|o| !o.goal.read_only()) {
                        for who in who {
                            if let Some(mut a) = self.g.board.open(who, objective) {
                                self.g.board.set(&mut a, n);
                            }
                        }
                    }
                }
                Target::Bar(id, max) => {
                    let (id, max) = (id.clone(), *max);
                    self.fill_bar(&id, max, n);
                }
                Target::Data(s, p, kind, by) => {
                    let (s, p, kind, by) = (s.clone(), p.clone(), kind.clone(), *by);
                    self.store_data(&s, &p, &kind, n as f64 * by);
                }
            }
        }
    }
}

/// `NbtUtils.compareNbt`: whether everything in `want` is in `has`, too.
pub(super) fn contains(has: &Nbt, want: &Nbt) -> bool {
    match (want, has) {
        (Nbt::Compound(w), Nbt::Compound(h)) => w.entries().all(|(k, v)| h.get(k).is_some_and(|h| contains(h, v))),
        (Nbt::List(w), Nbt::List(h)) => if w.is_empty() { h.is_empty() } else { w.iter().all(|v| h.iter().any(|h| contains(h, v))) },
        _ => want == has,
    }
}

/// Splits at spaces, but not within the brackets of a selector.
pub(super) fn words(text: &str) -> std::collections::VecDeque<&str> {
    let mut all = std::collections::VecDeque::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let mut end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        if rest.starts_with('@') && rest[..end].contains('[') {
            let (mut depth, mut quote) = (0, None);
            let mut escaped = false;
            for (i, c) in rest.char_indices() {
                match (quote, c) {
                    _ if escaped => escaped = false,
                    (Some(_), '\\') => escaped = true,
                    (Some(q), c) if c == q => quote = None,
                    (Some(_), _) => {}
                    (None, '"' | '\'') => quote = Some(c),
                    (None, '[' | '{') => depth += 1,
                    (None, ']' | '}') => {
                        depth -= 1;
                        if depth == 0 {
                            let from = i + c.len_utf8();
                            end = rest[from..].find(char::is_whitespace).map_or(rest.len(), |n| n + from);
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        all.push_back(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    all
}

/// Splits a list at its commas, but not within brackets or quotes.
pub(super) fn parts(list: &str) -> Vec<&str> {
    let (mut depth, mut quote, mut from, mut escaped) = (0, None, 0, false);
    let mut all = Vec::new();
    for (i, c) in list.char_indices() {
        match (quote, c) {
            _ if escaped => escaped = false,
            (Some(_), '\\') => escaped = true,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '[' | '{') => depth += 1,
            (None, ']' | '}') => depth -= 1,
            (None, ',') if depth == 0 => {
                all.push(&list[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    all.push(&list[from..]);
    all.into_iter().map(str::trim).filter(|p| !p.is_empty()).collect()
}

/// `{a=1..5,b=..3}` or `{story/root=true}`: names and what is asked of them.
pub(super) fn pairs(v: &str) -> Option<Vec<(&str, &str)>> {
    let list = v.trim().strip_prefix('{')?.strip_suffix('}')?;
    parts(list).into_iter().map(|p| p.split_once('=').map(|(k, v)| (k.trim(), v.trim()))).collect()
}

#[test]
fn splitting() {
    let w = |t: &'static str| words(t).into_iter().collect::<Vec<_>>();
    assert_eq!(w("a  @e[nbt={a: 1, b:\"x ] y\"},limit=1] c"), ["a", "@e[nbt={a: 1, b:\"x ] y\"},limit=1]", "c"]);
    assert_eq!(w(" @e[type=cow @a b"), ["@e[type=cow", "@a", "b"]);
    assert_eq!(parts("scores={a=1,b=2},nbt={x:[1,2]},name=\"a,b\""), ["scores={a=1,b=2}", "nbt={x:[1,2]}", "name=\"a,b\""]);
    assert_eq!(pairs("{a=1..5, b=..3}"), Some(vec![("a", "1..5"), ("b", "..3")]));
}
