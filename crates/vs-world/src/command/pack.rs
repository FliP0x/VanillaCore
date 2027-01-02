//! What data packs live on: functions, their schedule, and commands about data.

use super::extra::Frame;
use super::{Answer, Call, score, ticks};
use crate::entity::Entity;
use crate::entity::living::Gear;
use crate::game::Game;
use crate::item::Stack;
use crate::packs::{self, Function};
use crate::path::Path;
use crate::pos::{BlockPos, ChunkPos, PosExt, block_at};
use crate::pred::{self, KEPT, Scene};
use crate::world::World;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use vs_data::ids::play_out;
use vs_data::{Dimension, data};
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

pub const FILE: &str = "vc_packs.dat";
/// Mojang's default for `max_command_sequence_length`.
const MOST: usize = 65536;
/// So many functions may wait for each other's outcome.
const DEEP: usize = 60;

/// A function that is about to run, and where.
pub struct Job {
    lines: Vec<Arc<str>>,
    next: usize,
    from: Frame,
    /// Whoever called it ends with it and passes its outcome on.
    tail: bool,
    /// The function that comes to be the outcome of this one.
    waits: bool,
}

/// What of this lasts longer than one command.
#[derive(Default)]
pub struct Later {
    /// When, by the time of the game, and what.
    calls: Vec<(i64, String)>,
    /// Functions that came with advancements.
    pub due: Vec<(i32, String)>,
    started: bool,
    pub(crate) unsaved: bool,
    /// Complaints that were already made.
    told: rustc_hash::FxHashSet<String>,
}

static STORED: AtomicBool = AtomicBool::new(false);
/// Whether an advancement asked for a function since this was last looked at.
pub(crate) static CALLED: AtomicBool = AtomicBool::new(false);

impl Later {
    pub fn load(c: &Compound) -> Self {
        let kept = c.compound("storage").into_iter().flat_map(Compound::entries).filter_map(|(k, v)| Some((k.to_owned(), v.as_compound()?.clone().into()))).collect();
        *KEPT.write().unwrap_or_else(|e| e.into_inner()) = kept;
        let calls = c.list("later").iter().filter_map(Nbt::as_compound).filter_map(|c| Some((c.int("at")?, c.str("what")?.to_owned()))).collect();
        Self { calls, ..Self::default() }
    }

    /// What is to be saved, if anything changed.
    pub fn save(&mut self) -> Option<Compound> {
        if !(std::mem::take(&mut self.unsaved) | STORED.swap(false, Relaxed)) {
            return None;
        }
        let kept = KEPT.read().unwrap_or_else(|e| e.into_inner());
        let all = Compound(kept.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
        let later: Vec<Nbt> = self.calls.iter().map(|(at, what)| Compound::new().with("at", *at).with("what", what.as_str()).into()).collect();
        Some(Compound::new().with("storage", all).with("later", later))
    }
}

/// What commands about data are about.
#[derive(Clone)]
pub(super) enum Source {
    Block(Dimension, BlockPos),
    Entity(i32),
    Storage(String),
}

/// Runs functions one after the other, each with those that it calls. Returns what the first one that has an outcome came to.
pub(super) fn play(g: &mut Game, jobs: Vec<Job>, left: &mut usize, deep: usize) -> Option<(bool, i32)> {
    let mut stack: Vec<Job> = jobs;
    stack.reverse();
    let mut first = None;
    while let Some(job) = stack.last_mut() {
        let mut out = None;
        if job.waits {
            // None of those it waited for had an outcome.
            out = Some((false, 0));
        } else if let Some(line) = job.lines.get(job.next).cloned() {
            job.next += 1;
            let from = job.from;
            if *left == 0 {
                crate::warning!("a function ran too long and was stopped. Its last command was: {line}");
                return first;
            }
            *left -= 1;
            let (end, waits, more) = one(g, &line, from, left, deep);
            if waits {
                stack.last_mut().into_iter().for_each(|j| j.waits = true);
            }
            stack.extend(more.into_iter().rev().map(|j| Job { tail: waits, ..j }));
            out = end;
            if out.is_none() {
                continue;
            }
        }
        let Some(done) = stack.pop() else { break };
        // The outcome goes up to everyone who waits for it, and ends them.
        let mut tail = done.tail;
        while let (Some(_), true) = (out, tail) {
            while stack.last().is_some_and(|j| !j.waits) {
                stack.pop();
            }
            tail = stack.pop().is_some_and(|j| j.tail);
        }
        if stack.is_empty() {
            first = out;
        }
    }
    first
}

/// One line of a function: its outcome if it ends the function, whether the outcome is that of what it calls, and what it calls.
fn one(g: &mut Game, line: &str, f: Frame, left: &mut usize, deep: usize) -> (Option<(bool, i32)>, bool, Vec<Job>) {
    let mut words = score::words(line);
    let name = words.pop_front().unwrap_or_default().trim_start_matches("minecraft:");
    let text = line.split_once(char::is_whitespace).map_or("", |s| s.1);
    let budget = std::mem::take(left);
    let mut c = Call { words, text, budget, deep, ..Call::new(g, f.by) };
    c.enter(f);
    let r = crate::log::caught(|| c.run(name)).unwrap_or_else(|| Err("Something broke. The log says more".into()));
    let (end, waits, mut more) = (c.ends, c.waits, std::mem::take(&mut c.pending));
    *left = c.budget;
    // What an advancement brings that this line led to comes right behind it.
    if CALLED.swap(false, Relaxed) {
        let due: Vec<(i32, String)> = g.islands_mut().flat_map(|w| std::mem::take(&mut w.calls)).collect();
        let (lines, due): (Vec<_>, Vec<_>) = due.into_iter().partition(|d| d.1.starts_with('/'));
        g.later.due.extend(lines);
        for (id, name) in due.into_iter().filter(|d| g.entity(d.0).is_some()).collect::<Vec<_>>() {
            let mut c = Call::new(g, Some(id));
            let from = c.here_now();
            more.extend(packs::library().find(&name).iter().filter_map(|f| c.job(f, None, from).ok()));
        }
    }
    if let Err(why) = r
        && end.is_none()
        && ["Not possible", "Unknown", "Missing", "Expected", "Only", "Something broke", "Not a", "The function"].iter().any(|w| why.starts_with(w))
        && g.later.told.len() < 100
        && g.later.told.insert(format!("{name} {why}"))
    {
        crate::note!("in a function: {why} ({})", line.chars().take(200).collect::<String>());
    }
    (end, waits, more)
}

impl Game {
    fn play(&mut self, by: Option<i32>, name: &str) {
        if let Some(line) = name.strip_prefix('/') {
            self.unite();
            let from = Call::new(self, by).here_now();
            let (_, _, more) = one(self, line, from, &mut { MOST }, 0);
            play(self, more, &mut { MOST }, 0);
            return;
        }
        let all = packs::library().find(name);
        if all.is_empty() {
            return;
        }
        self.unite();
        let mut c = Call::new(self, by);
        let from = c.here_now();
        let jobs: Vec<Job> = all.iter().filter_map(|f| c.job(f, None, from).ok()).collect();
        play(self, jobs, &mut { MOST }, 0);
    }

    /// Functions that run in every tick, or when the packs were read.
    pub(crate) fn begin_packs(&mut self) {
        let l = packs::library();
        if l.is_empty() {
            return;
        }
        if !std::mem::replace(&mut self.later.started, true) {
            self.play(None, "#load");
        }
        self.play(None, "#tick");
    }

    /// What was put off until now.
    pub(crate) fn tend_packs(&mut self) {
        if self.later.calls.is_empty() {
            return;
        }
        let now = self.world.env.game_time;
        let mut due: Vec<(i64, String)> = Vec::new();
        self.later.calls.retain(|c| {
            let wait = c.0 > now;
            if !wait {
                due.push(c.clone());
            }
            wait
        });
        if due.is_empty() {
            return;
        }
        self.later.unsaved = true;
        due.sort_by_key(|d| d.0);
        for (_, f) in due {
            self.play(None, &f);
        }
        self.tend_scores();
    }

    /// Functions that advancements bring.
    pub(crate) fn reward(&mut self) {
        let mut due: Vec<(i32, String)> = self.islands_mut().flat_map(|w| std::mem::take(&mut w.calls)).collect();
        due.append(&mut self.later.due);
        if due.is_empty() {
            return;
        }
        for (id, f) in due {
            // What an enchantment does where a shot landed also happens if that is gone.
            let by = Some(id).filter(|id| self.entity(*id).is_some());
            if by.is_some() || f.starts_with('/') {
                self.play(by, &f);
            }
        }
        self.tend_scores();
    }
}

fn whose(n: &Nbt) -> Option<u128> {
    match n {
        Nbt::IntArray(l) if l.len() == 4 => Some(l.iter().fold(0, |a, i| a << 32 | *i as u32 as u128)),
        n => crate::paper::uuid(n.as_str()?),
    }
}

/// Everything known about an entity, with what a player holds.
pub(super) fn about(w: &World, id: i32) -> Option<Nbt> {
    let mut all = w.entities.get(id).map(|e| pred::all_of(w, e))?;
    readable(&mut all);
    Some(all)
}

/// Items whose parts are kept as bytes, in Mojang's words.
fn readable(n: &mut Nbt) {
    match n {
        Nbt::List(l) => l.iter_mut().for_each(readable),
        Nbt::Compound(c) => {
            if c.str("id").is_some() && c.compound("components").is_some_and(|p| p.entries().any(|(k, _)| k.starts_with("vanillacore:"))) {
                for (k, v) in crate::told::nbt(&Stack::read_nbt(c)).entries() {
                    c.set(k, v.clone());
                }
            }
            if c.str("id").is_some()
                && let Some(Nbt::Compound(p)) = c.0.iter_mut().find(|(k, _)| k == "components").map(|(_, v)| v)
            {
                crate::told::lean(p);
            } else {
                c.0.iter_mut().for_each(|(_, v)| readable(v));
            }
        }
        _ => {}
    }
}

/// The stacks in slots such as `hotbar.*`.
pub fn in_slots<'e>(e: &'e Entity, name: &str) -> Vec<&'e Stack> {
    let (kind, n) = name.split_once('.').unwrap_or((name, ""));
    let gear = |l: &[(&str, Gear)]| l.iter().filter(|g| n == "*" || n == g.0 || n.is_empty()).map(|g| e.gear(g.1)).collect();
    let part = |l: &'e [Stack]| match n {
        "*" => l.iter().collect(),
        n => n.parse::<usize>().ok().and_then(|i| l.get(i)).into_iter().collect::<Vec<_>>(),
    };
    let own = e.player().map(|p| (&p.inv.slots[..36.min(p.inv.slots.len())], &p.ender[..]));
    match (kind, own) {
        ("weapon" | "armor" | "saddle", _) if e.living.is_none() => Vec::new(),
        ("weapon", _) if n.is_empty() => vec![e.gear(Gear::Hand)],
        ("weapon", _) => gear(&[("mainhand", Gear::Hand), ("offhand", Gear::OffHand)]),
        ("armor", _) => gear(&[("head", Gear::Head), ("chest", Gear::Chest), ("legs", Gear::Legs), ("feet", Gear::Feet), ("body", Gear::Body)]),
        ("saddle", _) => vec![e.gear(Gear::Saddle)],
        ("hotbar", Some((o, _))) => part(&o[..9]),
        ("inventory", Some((o, _))) => part(&o[9..]),
        ("container", Some((o, _))) => part(o),
        ("enderchest", Some((_, o))) => part(o),
        ("contents", _) => match &e.body {
            crate::entity::Body::Item(i) => vec![&i.stack],
            _ => Vec::new(),
        },
        ("container", _) => crate::blocks::container::cart_items(e).map(|l| part(l)).unwrap_or_default(),
        ("horse" | "villager" | "mob", _) => crate::entity::mob::of(e).and_then(|m| m.items.as_ref()).map(|l| part(l)).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// A number as the kind of data that was asked for.
fn as_kind(kind: &str, n: f64) -> Result<Nbt, String> {
    let whole = n.floor() as i64;
    Ok(match kind {
        "byte" => Nbt::Byte(whole as i32 as i8),
        "short" => Nbt::Short(whole as i32 as i16),
        "int" => Nbt::Int(n as i32),
        "long" => Nbt::Long(whole),
        "float" => Nbt::Float(n as f32),
        "double" => Nbt::Double(n),
        k => return Err(format!("Expected byte, short, int, long, float or double: {k}")),
    })
}

/// A part of a text. Negative ends count from behind.
fn cut(s: &str, from: i32, to: Option<i32>) -> Option<String> {
    let all: Vec<u16> = s.encode_utf16().collect();
    let n = all.len() as i32;
    let at = |i: i32| if i < 0 { n + i } else { i };
    let (a, b) = (at(from), to.map_or(n, at));
    (0 <= a && a <= b && b <= n).then(|| String::from_utf16_lossy(&all[a as usize..b as usize]))
}

impl<'a> Call<'a> {
    pub(super) fn new(g: &'a mut Game, by: Option<i32>) -> Self {
        Call {
            g,
            by,
            words: Default::default(),
            text: "",
            islands: 1,
            place: None,
            realm: None,
            look: None,
            eyes: false,
            worth: 0,
            stores: Vec::new(),
            store: None,
            pending: Vec::new(),
            ends: None,
            waits: false,
            returns: false,
            silent: false,
            budget: MOST,
            deep: 0,
        }
    }

    /// Where the command runs right now, for good.
    fn here_now(&mut self) -> Frame {
        Frame { by: self.by, at: Some(self.at()), world: Some(self.world()), look: Some(self.look()), eyes: self.eyes, store: None }
    }

    fn job(&self, f: &Function, with: Option<&Compound>, from: Frame) -> Result<Job, String> {
        Ok(Job { lines: f.filled(with)?, next: 0, from, tail: false, waits: false })
    }

    /// Runs what was called, once the command itself is done.
    pub(super) fn settle(&mut self) {
        let jobs = std::mem::take(&mut self.pending);
        if !jobs.is_empty() {
            play(self.g, jobs, &mut self.budget, self.deep);
        }
    }

    /// Runs functions at once, for whoever needs to know what came of it.
    fn outcome(&mut self, jobs: Vec<Job>) -> Result<Vec<(bool, i32)>, String> {
        if self.deep >= DEEP {
            return Err("Too many functions wait for each other".into());
        }
        Ok(jobs.into_iter().filter_map(|j| play(self.g, vec![j], &mut self.budget, self.deep + 1)).collect())
    }

    fn jobs(&mut self) -> Result<Vec<Job>, String> {
        let name = self.next("name")?;
        // What is to be put in may stand right behind it, too.
        let all = packs::library().find(name);
        if all.is_empty() {
            return Err(format!("Unknown function: {name}"));
        }
        let rest = self.rest();
        let with = if rest.starts_with('{') {
            let (n, rest) = crate::snbt::parse(rest)?;
            self.words = score::words(rest);
            Some(n)
        } else if self.words.front() == Some(&"with") {
            self.words.pop_front();
            let s = self.source()?;
            let n = if self.words.is_empty() || matches!(self.words.front(), Some(&("run" | "if" | "unless"))) {
                self.look_into(&s, Nbt::clone)?
            } else {
                let p = self.path()?;
                self.look_into(&s, |n| p.get(n))?.into_iter().next().ok_or("Nothing was found there")?
            };
            Some(n)
        } else {
            None
        };
        let with = match &with {
            None => None,
            Some(Nbt::Compound(c)) => Some(c),
            Some(n) => return Err(format!("Expected {{…}}, got: {}", crate::snbt::show(n))),
        };
        let from = self.here_now();
        all.iter().map(|f| self.job(f, with, from)).collect()
    }

    pub(super) fn function(&mut self) -> Answer {
        let jobs = self.jobs()?;
        let n = jobs.len();
        if self.store.is_none() {
            self.pending.extend(jobs);
            return Ok(if n == 1 { "Running the function".into() } else { format!("Running {n} functions") });
        }
        let all = self.outcome(jobs)?;
        // Without an outcome there is nothing to be stored.
        if all.is_empty() {
            self.silent = true;
            return Ok(String::new());
        }
        self.worth = all.iter().map(|r| r.1).fold(0, i32::wrapping_add);
        if all.iter().any(|r| r.0) { Ok(format!("The function returned {}", self.worth)) } else { Err("The function failed".into()) }
    }

    /// For `execute if function`.
    pub(super) fn function_test(&mut self) -> Result<bool, String> {
        let jobs = self.jobs()?;
        Ok(self.outcome(jobs)?.iter().any(|r| r.0 && r.1 != 0))
    }

    pub(super) fn give_back(&mut self) -> Answer {
        match self.next("a number, fail or run")? {
            "fail" => {
                self.ends = Some((false, 0));
                self.worth = 0;
                Err("The function failed".into())
            }
            "run" => {
                let name = self.next("command")?.trim_start_matches("minecraft:");
                let had = self.pending.len();
                self.text = self.rest();
                self.returns = true;
                let r = self.run(name);
                self.returns = false;
                if self.pending.len() > had {
                    self.waits = true;
                } else if self.ends.is_none() {
                    self.ends = Some((r.is_ok(), if r.is_ok() { self.worth } else { 0 }));
                }
                r
            }
            n => {
                self.worth = n.parse().map_err(|_| format!("Not a valid number: {n}"))?;
                self.ends = Some((true, self.worth));
                Ok(format!("Returned {n}"))
            }
        }
    }

    pub(super) fn schedule(&mut self) -> Answer {
        let how = self.next("function or clear")?;
        let name = self.next("name")?;
        let full = match name.strip_prefix('#') {
            Some(t) => format!("#{}", packs::full(t)),
            None => packs::full(name),
        };
        if how == "clear" {
            let was = self.g.later.calls.len();
            self.g.later.calls.retain(|c| c.1 != full);
            self.worth = (was - self.g.later.calls.len()) as i32;
            self.g.later.unsaved |= self.worth > 0;
            return if self.worth == 0 { Err(format!("Nothing is scheduled with the name {name}")) } else { Ok(format!("Removed {} schedules of {name}", self.worth)) };
        }
        if how != "function" {
            return Err(format!("Expected function or clear: {how}"));
        }
        if packs::library().find(name).is_empty() {
            return Err(format!("Unknown function: {name}"));
        }
        let s = self.next("time")?;
        let n = ticks(s)?;
        if n < 1 {
            return Err("Cannot schedule for the current tick".into());
        }
        let at = self.g.world.env.game_time + n;
        if self.words.pop_front() != Some("append") {
            self.g.later.calls.retain(|c| c.1 != full);
        }
        if !self.g.later.calls.iter().any(|c| c.0 == at && c.1 == full) {
            self.g.later.calls.push((at, full));
        }
        self.g.later.unsaved = true;
        self.worth = (at % i32::MAX as i64) as i32;
        Ok(format!("{name} will run in {n} ticks"))
    }

    pub(super) fn datapack(&mut self) -> Answer {
        if self.next("list")? != "list" {
            return Err("Data packs are read from the folder \"datapacks\" of the world when the server starts. /datapack list shows them".into());
        }
        let l = packs::library();
        self.worth = l.packs.len() as i32;
        Ok(match l.packs.len() {
            0 => "There are no data packs".into(),
            n => format!("There are {n} data packs: {}", l.packs.iter().map(|p| format!("[{}]", p.0)).collect::<Vec<_>>().join(", ")),
        })
    }

    pub(super) fn reload(&mut self) -> Answer {
        let c = &self.g.config;
        let n = packs::renew(packs::find(c.folder.as_deref(), c.plugins.as_deref()));
        let jobs = packs::library().find("#load");
        let from = Frame::default();
        let jobs: Vec<Job> = jobs.iter().filter_map(|f| self.job(f, None, from).ok()).collect();
        self.pending.extend(jobs);
        self.g.later.told.clear();
        Ok(format!("Read {n} functions anew. Recipes, loot and advancements are only read when the server starts"))
    }

    // ---- data ----

    pub(super) fn source(&mut self) -> Result<Source, String> {
        match self.next("block, entity or storage")? {
            "block" => Ok(Source::Block(self.world(), self.block_pos()?)),
            "entity" => {
                let s = self.next("target")?;
                match self.who(s)?[..] {
                    [id] => Ok(Source::Entity(id)),
                    _ => Err("Only one entity is allowed, but the selector finds more".into()),
                }
            }
            "storage" => Ok(Source::Storage(packs::full(self.next("name")?))),
            s => Err(format!("Expected block, entity or storage: {s}")),
        }
    }

    pub(super) fn path(&mut self) -> Result<Path, String> {
        let (p, rest) = Path::read(self.rest())?;
        self.words = score::words(rest);
        Ok(p)
    }

    pub(super) fn look_into<R>(&mut self, s: &Source, f: impl FnOnce(&Nbt) -> R) -> Result<R, String> {
        match s {
            Source::Block(d, p) => {
                let w = self.g.part_of(*d);
                let e = w.block_entity(*p).ok_or("The target block has no data")?;
                let mut all = crate::save::chunk::save_block_entity(e, *p).into();
                readable(&mut all);
                Ok(f(&all))
            }
            Source::Entity(id) => Ok(f(&about(self.g.home(*id), *id).ok_or("Nothing is known about the target")?)),
            Source::Storage(n) => {
                let all = KEPT.read().unwrap_or_else(|e| e.into_inner());
                Ok(match all.get(n) {
                    Some(n) => f(n),
                    None => f(&Compound::new().into()),
                })
            }
        }
    }

    /// Changes data in place. The function says how much it changed.
    pub(super) fn change_data(&mut self, s: &Source, f: impl FnOnce(&mut Nbt) -> Result<i32, String>) -> Result<i32, String> {
        match s {
            Source::Storage(name) => {
                let mut all = KEPT.write().unwrap_or_else(|e| e.into_inner());
                let n = f(all.entry(name.clone()).or_insert_with(|| Compound::new().into()));
                STORED.store(true, Relaxed);
                n
            }
            Source::Block(d, p) => {
                let mut all = self.look_into(s, Nbt::clone)?;
                let n = f(&mut all)?;
                if n > 0 {
                    let w = self.g.part_of(*d);
                    let state = w.get(*p);
                    let new = crate::save::chunk::load_block_entity(state, all.as_compound().ok_or("Expected {…}")?);
                    w.set_block_entity(*p, state, new);
                    w.block_entity_changed(*p);
                    w.show_block_entity(*p);
                    crate::blocks::container::content_changed(w, *p);
                }
                Ok(n)
            }
            Source::Entity(id) => {
                if self.g.entity(*id).is_some_and(|e| e.player().is_some()) {
                    return Err("Data of players cannot be changed".into());
                }
                let old = self.look_into(s, Nbt::clone)?;
                let mut all = old.clone();
                let n = f(&mut all)?;
                if n > 0 && let (Nbt::Compound(old), Nbt::Compound(all)) = (old, all) {
                    let mut new = Compound(all.entries().filter(|(k, v)| old.get(k) != Some(*v)).map(|(k, v)| (k.to_owned(), v.clone())).collect());
                    // What is gone goes back to what it is without it.
                    for (k, v) in old.entries().filter(|e| all.get(e.0).is_none()) {
                        new.set(k, match v {
                            Nbt::Compound(_) => Compound::new().into(),
                            Nbt::List(_) => Nbt::List(Vec::new()),
                            Nbt::String(_) => "".into(),
                            _ => Nbt::Byte(0),
                        });
                    }
                    self.tell_entity(*id, &new, &all)?;
                }
                Ok(n)
            }
        }
    }

    pub(super) fn data(&mut self) -> Answer {
        let how = self.next("get, merge, modify or remove")?;
        let s = self.source()?;
        match how {
            "get" => self.data_get(&s),
            "merge" => {
                let Nbt::Compound(new) = crate::snbt::parse(self.rest())?.0 else { return Err("Expected {…}".into()) };
                let n = self.change_data(&s, |n| {
                    let Nbt::Compound(c) = n else { return Err("Expected {…}".into()) };
                    let old = c.clone();
                    crate::snbt::merge(c, &new);
                    Ok((*c != old) as i32)
                })?;
                if n == 0 { Err("Nothing changed. That is how it was before".into()) } else { Ok("Changed the data".into()) }
            }
            "remove" => {
                let p = self.path()?;
                self.worth = self.change_data(&s, |n| Ok(p.remove(n)))?;
                if self.worth == 0 { Err("Nothing changed. There was nothing to remove".into()) } else { Ok("Changed the data".into()) }
            }
            "modify" => {
                let to = self.path()?;
                let how = self.next("append, insert, merge, prepend or set")?;
                let at = if how == "insert" { self.number::<i32>("index")? } else { 0 };
                let new = self.given()?;
                let n = self.change_data(&s, |n| match how {
                    "set" => new.last().map_or(Ok(0), |v| to.set(n, v).ok_or("Nothing was found there".into())),
                    "append" => to.insert(n, -1, &new),
                    "prepend" => to.insert(n, 0, &new),
                    "insert" => to.insert(n, at, &new),
                    "merge" => {
                        let Some(new) = new.iter().map(Nbt::as_compound).collect::<Option<Vec<_>>>() else { return Err("Expected {…}".into()) };
                        let (mut done, mut wrong) = (0, false);
                        to.each(n, || Compound::new().into(), |n| {
                            let Nbt::Compound(c) = n else { return wrong = true };
                            let old = c.clone();
                            new.iter().for_each(|v| crate::snbt::merge(c, v));
                            done += (*c != old) as i32;
                        });
                        if wrong { Err("Expected {…}".into()) } else { Ok(done) }
                    }
                    s => Err(format!("Expected append, insert, merge, prepend or set: {s}")),
                })?;
                self.worth = n;
                if n == 0 { Err("Nothing changed. That is how it was before".into()) } else { Ok("Changed the data".into()) }
            }
            s => Err(format!("Expected get, merge, modify or remove: {s}")),
        }
    }

    /// The values that `data modify` is given.
    fn given(&mut self) -> Result<Vec<Nbt>, String> {
        match self.next("compute, from, string or value")? {
            "value" => {
                let (v, rest) = crate::snbt::parse(self.rest())?;
                if !rest.trim().is_empty() {
                    return Err(format!("Too much for this command: {rest}"));
                }
                Ok(vec![v])
            }
            how @ ("from" | "string") => {
                let s = self.source()?;
                let all = if self.words.is_empty() {
                    vec![self.look_into(&s, Nbt::clone)?]
                } else {
                    let p = self.path()?;
                    self.look_into(&s, |n| p.get(n))?
                };
                if all.is_empty() {
                    return Err("Nothing was found there".into());
                }
                if how == "from" {
                    return Ok(all);
                }
                let from = if self.words.is_empty() { None } else { Some(self.number::<i32>("start")?) };
                let to = if self.words.is_empty() { None } else { Some(self.number::<i32>("end")?) };
                all.iter()
                    .map(|n| match n {
                        Nbt::Compound(_) | Nbt::List(_) | Nbt::ByteArray(_) | Nbt::IntArray(_) | Nbt::LongArray(_) => Err(format!("Expected a value, got: {}", crate::snbt::show(n))),
                        n => {
                            let t = packs::written(n);
                            match from {
                                None => Ok(t.as_str().into()),
                                Some(a) => cut(&t, a, to).map(|t| t.as_str().into()).ok_or_else(|| "Not a part of that text".into()),
                            }
                        }
                    })
                    .collect()
            }
            s => Err(format!("Not possible here yet: {s}")),
        }
    }

    fn data_get(&mut self, s: &Source) -> Answer {
        let v = if self.words.is_empty() {
            self.look_into(s, Nbt::clone)?
        } else {
            let p = self.path()?;
            let mut all = self.look_into(s, |n| p.get(n))?;
            match all.len() {
                0 => return Err("Nothing was found there".into()),
                1 => all.remove(0),
                _ => return Err("Only one value is allowed, but the path leads to more".into()),
            }
        };
        let number = v.as_float().or(v.as_int().map(|n| n as f64));
        if let Some(by) = self.words.pop_front() {
            let by: f64 = by.parse().map_err(|_| format!("Not a number: {by}"))?;
            self.worth = (number.ok_or("The target path is not a number")? * by).floor() as i32;
            return Ok(self.worth.to_string());
        }
        self.worth = match &v {
            Nbt::Compound(c) => c.entries().count() as i32,
            Nbt::List(l) => l.len() as i32,
            Nbt::ByteArray(l) => l.len() as i32,
            Nbt::IntArray(l) => l.len() as i32,
            Nbt::LongArray(l) => l.len() as i32,
            Nbt::String(s) => s.encode_utf16().count() as i32,
            _ => number.unwrap_or(0.0).floor() as i32,
        };
        Ok(crate::snbt::show(&v))
    }

    /// `if data …`: how many things are there.
    pub(super) fn data_test(&mut self) -> Result<i32, String> {
        let s = self.source()?;
        let p = self.path()?;
        // A block without data has nothing.
        Ok(self.look_into(&s, |n| p.count(n)).unwrap_or(0))
    }

    /// Where `execute store` puts a number.
    pub(super) fn data_target(&mut self) -> Result<(Source, Path, String, f64), String> {
        let s = self.source()?;
        let p = self.path()?;
        let kind = self.next("kind of number")?.to_owned();
        as_kind(&kind, 0.0)?;
        Ok((s, p, kind, self.number("scale")?))
    }

    pub(super) fn store_data(&mut self, s: &Source, p: &Path, kind: &str, n: f64) {
        if let Ok(v) = as_kind(kind, n) {
            _ = self.change_data(s, |n| Ok(p.set(n, &v).unwrap_or(0)));
        }
    }

    // ---- conditions ----

    /// A condition by its name, or written out.
    pub(super) fn predicate_test(&mut self) -> Result<bool, String> {
        let rest = self.rest();
        let own;
        let c = if rest.starts_with('{') || rest.starts_with('[') {
            let (n, rest) = crate::snbt::parse(rest)?;
            self.words = score::words(rest);
            own = pred::cond(&crate::told::as_json(&n));
            &own
        } else {
            let name = self.next("condition")?;
            pred::named(name).ok_or(format!("Unknown condition: {name}"))?
        };
        let (at, d, by) = (self.at(), self.world(), self.by);
        let w = by.map_or(d, |b| self.g.home(b).env.dimension);
        // Who it is about may be in another world than the place.
        let w = if w == d { &*self.g.part_of(d) } else { &*self.g.part_of(w) };
        let e = by.and_then(|b| w.entities.get(b));
        Ok(c.fits(&Scene { who: [e, None, None], ..Scene::at(w, at) }, &mut pred::dice))
    }

    /// `if items block|entity … <slots> <item>`: how many there are.
    pub(super) fn items_test(&mut self) -> Result<i32, String> {
        match self.next("block or entity")? {
            "block" => {
                let (p, slots) = (self.block_pos()?, self.next("slots")?);
                let is = self.wanted()?;
                let w = self.here();
                let h = crate::blocks::container::Holder::Block(p);
                let all = 0..w.holder_size(h);
                let n = slots.strip_prefix("container.").ok_or("A block has no such slots")?;
                Ok(all.filter(|i| n == "*" || n.parse() == Ok(*i)).map(|i| w.holder_slot(h, i)).filter(|s| is.is(s)).map(|s| s.count).sum())
            }
            "entity" => {
                let who = self.next("targets")?;
                let who = self.seek(who)?;
                let slots = self.next("slots")?;
                let is = self.wanted()?;
                Ok(who.into_iter().filter_map(|id| self.g.entity(id)).map(|e| in_slots(e, slots).into_iter().filter(|s| is.is(s)).map(|s| s.count).sum::<i32>()).sum())
            }
            s => Err(format!("Expected block or entity: {s}")),
        }
    }

    fn wanted(&mut self) -> Result<pred::Wanted, String> {
        let (is, rest) = pred::Wanted::read(self.rest())?;
        self.words = score::words(rest);
        Ok(is)
    }

    /// `execute on <relation>`.
    pub(super) fn related(&mut self) -> Result<Vec<i32>, String> {
        let how = self.next("relation")?;
        let id = self.me()?;
        let w = &*self.g.home(id);
        let Some(e) = w.entities.get(id) else { return Ok(Vec::new()) };
        let named = |k: &str| {
            let c = crate::paper::in_full(w, e)?;
            match c.get(k)? {
                Nbt::Compound(c) => whose(c.get("UUID")?),
                n => whose(n),
            }
        };
        let uuid = match how {
            "attacker" => return Ok(e.living.as_ref().and_then(|l| l.attacker).into_iter().collect()),
            "controller" => return Ok(crate::entity::vehicle::driver(e, w).into_iter().collect()),
            "passengers" => return Ok(e.riders.to_vec()),
            "vehicle" => return Ok(e.vehicle.into_iter().collect()),
            "target" => return Ok(crate::entity::mob::of(e).and_then(|m| m.target).into_iter().collect()),
            "owner" => named("Owner"),
            "leasher" => named("leash"),
            "origin" => named("Owner").or_else(|| named("Thrower")).or_else(|| named("owner")),
            s => return Err(format!("Unknown relation: {s}")),
        };
        Ok(uuid.and_then(|u| self.g.islands().find_map(|w| w.entities.by_uuid(u))).into_iter().collect())
    }

    // ---- more commands ----

    pub(super) fn forceload(&mut self) -> Answer {
        let how = self.next("add, query or remove")?;
        let d = self.world();
        if self.words.is_empty() {
            let r = &mut self.g.realms[d.i()];
            let all: Vec<ChunkPos> = r.kept().collect();
            if how == "remove" {
                return Err("Say which chunk, or all".into());
            }
            self.worth = all.len() as i32;
            return if all.is_empty() { Err("No chunks are kept loaded here".into()) } else { Ok(format!("{} chunks are kept loaded: {}", all.len(), all.iter().map(|c| format!("[{}, {}]", c.x, c.z)).collect::<Vec<_>>().join(", "))) };
        }
        if how == "remove" && self.words.front() == Some(&"all") {
            self.g.keep_loaded(d, None, false);
            return Ok("No chunks are kept loaded here any more".into());
        }
        let at = |p: [f64; 2]| block_at([p[0], 0.0, p[1]]).chunk();
        let a = at(self.flat_pos()?);
        if how == "query" {
            let is = self.g.realms[d.i()].kept().any(|c| c == a);
            return if is { Ok(format!("The chunk [{}, {}] is kept loaded", a.x, a.z)) } else { Err(format!("The chunk [{}, {}] is not kept loaded", a.x, a.z)) };
        }
        let b = if self.words.is_empty() { a } else { at(self.flat_pos()?) };
        let ((x, z), (tx, tz)) = ((a.x.min(b.x), a.z.min(b.z)), (a.x.max(b.x), a.z.max(b.z)));
        if (tx - x + 1) as i64 * (tz - z + 1) as i64 > 256 {
            return Err("Too many chunks at once: at most 256".into());
        }
        let all: Vec<ChunkPos> = (x..=tx).flat_map(|x| (z..=tz).map(move |z| ChunkPos::new(x, z))).collect();
        let n = match how {
            "add" => self.g.keep_loaded(d, Some(&all), true),
            "remove" => self.g.keep_loaded(d, Some(&all), false),
            s => return Err(format!("Expected add, query or remove: {s}")),
        };
        self.worth = n as i32;
        if n == 0 { Err("Nothing changed".into()) } else { Ok(format!("{} {n} chunks", if how == "add" { "Now keeps loaded" } else { "No longer keeps loaded" })) }
    }

    pub(super) fn particle(&mut self) -> Answer {
        let s = self.next("name")?;
        let end = s.find('{').unwrap_or(s.len());
        let name = s[..end].trim_start_matches("minecraft:");
        let kind = data().entry("particle_type", name).ok_or(format!("Unknown particle: {name}"))?;
        let mut more = Compound::new();
        if end < s.len() {
            let (n, rest) = crate::snbt::parse(&self.text_from(s)[end..])?;
            self.words = score::words(rest);
            more = n.as_compound().cloned().unwrap_or_default();
        }
        let extra = particle_data(name, &more).ok_or(format!("Not possible here: the options of {name}"))?;
        let at = if self.words.is_empty() { self.at() } else { self.pos(true)? };
        let (mut spread, mut speed, mut count, mut force) = ([0.0f64; 3], 0.0f64, 0, false);
        if !self.words.is_empty() {
            for v in &mut spread {
                *v = self.number("spread")?;
            }
            speed = self.number("speed")?;
            count = self.number("count")?;
            force = self.words.front() == Some(&"force");
            self.words.pop_front();
        }
        let whom = match self.words.pop_front() {
            Some(s) => self.who(s)?,
            None => self.g.everybody(),
        };
        let mut w = Writer::packet(play_out::LEVEL_PARTICLES);
        w.varint(kind as i32).bytes(&extra).bool(force).bool(force);
        at.iter().for_each(|c| _ = w.f64(*c));
        spread.iter().for_each(|c| _ = w.f32(*c as f32));
        (0..3).for_each(|_| _ = w.f32(speed as f32));
        w.varint(count).varint(0);
        let (d, far) = (self.world(), if force { 512.0 } else { 32.0f64 });
        let whom: Vec<i32> = whom.into_iter().filter(|id| self.g.home(*id).env.dimension == d && self.g.entity(*id).is_some_and(|e| crate::geo::dist2(e.pos, at) < far * far)).collect();
        self.worth = self.send_all(&whom, &w) as i32;
        if self.worth == 0 { Err("The particle was not visible for anybody".into()) } else { Ok(format!("Displaying particle {name}")) }
    }

    pub(super) fn dialog(&mut self) -> Answer {
        let how = self.next("show or clear")?;
        let who = self.next("targets")?;
        let who = self.who(who)?;
        let w = match how {
            "clear" => Writer::packet(play_out::CLEAR_DIALOG),
            "show" => {
                let mut w = Writer::packet(play_out::SHOW_DIALOG);
                if self.rest().starts_with('{') {
                    let n = crate::snbt::parse(self.rest())?.0;
                    w.varint(0);
                    n.write(&mut w);
                } else {
                    let s = self.next("dialog")?;
                    let id = data().entry("dialog", s.trim_start_matches("minecraft:")).ok_or(format!("Unknown dialog: {s}"))?;
                    w.varint(id as i32 + 1);
                }
                w
            }
            s => return Err(format!("Expected show or clear: {s}")),
        };
        self.worth = self.send_all(&who, &w) as i32;
        Ok(format!("{} the dialog for {}", if how == "show" { "Displayed" } else { "Cleared" }, self.worth))
    }

    /// What `/loot … <source>` gives.
    fn goods(&mut self) -> Result<Vec<Stack>, String> {
        let d = self.world();
        let how = self.next("source")?;
        let tool = |c: &mut Self| -> Result<Stack, String> {
            Ok(match c.words.front() {
                None => Stack::EMPTY,
                Some(&s) if matches!(s, "mainhand" | "offhand") => {
                    c.words.pop_front();
                    c.by.and_then(|b| c.g.entity(b)).filter(|e| e.living.is_some()).map_or(Stack::EMPTY, |e| e.gear(if s == "offhand" { Gear::OffHand } else { Gear::Hand }).clone())
                }
                Some(_) => c.item()?.0,
            })
        };
        let by = self.by;
        Ok(match how {
            "loot" => {
                let own = if self.rest().starts_with('{') {
                    let (n, rest) = crate::snbt::parse(self.rest())?;
                    self.words = score::words(rest);
                    Err(crate::loot::made(&crate::told::as_json(&n)))
                } else {
                    let s = self.next("table")?;
                    Ok(crate::loot::table_named(s).ok_or(format!("Unknown loot table: {s}"))?)
                };
                let at = self.at();
                let w = self.g.part_of(d);
                let c = crate::loot::Case { pos: block_at(at), others: [by, None, None], ..Default::default() };
                match &own {
                    Ok(t) => w.roll_table(t, &c),
                    Err(t) => w.roll_table(t, &c),
                }
            }
            "kill" => {
                let s = self.next("target")?;
                let id = self.who(s)?[0];
                let w = self.g.home(id);
                let (name, at) = w.entities.get(id).map(|e| (e.whim.as_ref().and_then(|w| w.loot.clone()).unwrap_or_else(|| format!("entities/{}", e.info().name)), e.block())).ok_or("No entity was found")?;
                let seen = |w: &World, id: Option<i32>| id.and_then(|i| w.entities.get(i)).map(|e| e.describe(w));
                let c = crate::loot::Case { pos: at, this: seen(w, Some(id)), attacker: seen(w, by), direct: seen(w, by), others: [Some(id), by, by], by_player: by.and_then(|b| w.entities.get(b)).is_some_and(|e| e.player().is_some()), damage: Some(vs_data::ids::damage::MAGIC), ..Default::default() };
                w.loot(&name, &c)
            }
            "mine" => {
                let p = self.block_pos()?;
                let t = tool(self)?;
                let w = self.g.part_of(d);
                w.block_loot(&crate::loot::Case { state: w.get(p), pos: p, tool: Some(&t), others: [by, None, None], ..Default::default() })
            }
            "fish" => {
                let table = self.next("table")?;
                let p = self.block_pos()?;
                let t = tool(self)?;
                self.g.part_of(d).loot(table.trim_start_matches("minecraft:"), &crate::loot::Case { pos: p, tool: Some(&t), others: [by, None, None], ..Default::default() })
            }
            s => return Err(format!("Expected fish, kill, loot or mine: {s}")),
        }
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect())
    }

    pub(super) fn loot(&mut self) -> Answer {
        let d = self.world();
        let how = self.next("give, insert, replace or spawn")?;
        let n = match how {
            "give" => {
                let s = self.next("player")?;
                let who = self.who(s)?;
                let all = self.goods()?;
                for id in who {
                    let all = all.clone();
                    self.g.home(id).with_entity(id, |w, e| {
                        if e.player().is_some() {
                            all.into_iter().for_each(|s| e.give(w, s));
                            crate::book::tick(e, w);
                        }
                    });
                }
                all.len()
            }
            "spawn" => {
                let at = self.pos(true)?;
                let all = self.goods()?;
                let n = all.len();
                let w = self.g.part_of(d);
                all.into_iter().for_each(|s| w.spawn_item(at, s));
                n
            }
            "insert" => {
                let p = self.block_pos()?;
                let all = self.goods()?;
                let w = self.g.part_of(d);
                let h = crate::blocks::container::Holder::Block(p);
                let size = w.holder_size(h);
                if size == 0 {
                    return Err("The target is not a container".into());
                }
                let mut n = 0;
                for mut s in all {
                    for i in 0..size {
                        let there = w.holder_slot(h, i).clone();
                        if there.is_empty() {
                            w.set_holder_slot(h, i, s.split(s.max_stack()));
                        } else if there.same(&s) && there.count < there.max_stack() {
                            let part = s.split(there.max_stack() - there.count);
                            w.set_holder_slot(h, i, there.with_count(there.count + part.count));
                        }
                        if s.is_empty() {
                            n += 1;
                            break;
                        }
                    }
                }
                w.holder_changed(h);
                n
            }
            "replace" => {
                let on_block = self.next("block or entity")? == "block";
                let (p, who) = if on_block { (self.block_pos()?, Vec::new()) } else { (BlockPos::new(0, 0, 0), { let s = self.next("targets")?; self.who(s)? }) };
                let name = self.next("slot")?;
                let count = self.words.front().and_then(|w| w.parse::<usize>().ok());
                count.is_some().then(|| self.words.pop_front());
                let all = self.goods()?;
                let (kind, first) = name.rsplit_once('.').map_or((name, None), |(k, n)| (k, n.parse::<usize>().ok()));
                let mut n = 0;
                for i in 0..count.unwrap_or(all.len()) {
                    let s = all.get(i).cloned().unwrap_or(Stack::EMPTY);
                    let slot = match first {
                        Some(f) => format!("{kind}.{}", f + i),
                        None if i == 0 => name.to_owned(),
                        None => break,
                    };
                    n += self.put_slot(on_block.then_some(p), &who, &slot, |_, _| s.clone())? as usize;
                }
                n
            }
            s => return Err(format!("Expected give, insert, replace or spawn: {s}")),
        };
        self.worth = n as i32;
        Ok(format!("Dropped {n} items"))
    }

    /// `item modify`.
    pub(super) fn item_modify(&mut self) -> Answer {
        let on_block = match self.next("block or entity")? {
            "block" => true,
            "entity" => false,
            s => return Err(format!("Expected block or entity: {s}")),
        };
        let (p, who) = if on_block { (Some(self.block_pos()?), Vec::new()) } else { (None, { let s = self.next("targets")?; self.who(s)? }) };
        let slot = self.next("slot")?;
        let own;
        let how = if self.rest().starts_with(['{', '[']) {
            own = crate::loot::changes(&crate::told::as_json(&crate::snbt::parse(self.rest())?.0));
            &own
        } else {
            let s = self.next("modifier")?;
            crate::loot::modifier(s).ok_or(format!("Unknown item modifier: {s}"))?
        };
        let by = self.by;
        self.worth = self.put_slot(p, &who, slot, |w, (s, at)| w.modified(s, how, block_at(at), by))?;
        if self.worth == 0 { Err(format!("The target has no slot {slot}, or it is empty")) } else { Ok(format!("Modified {} slots", self.worth)) }
    }
}

/// What particles know besides their place.
fn particle_data(name: &str, c: &Compound) -> Option<Vec<u8>> {
    let mut w = Writer::new();
    let colour = |k: &str| -> Option<i32> {
        match c.get(k)? {
            Nbt::List(l) => Some(l.iter().filter_map(|v| v.as_float().or(v.as_int().map(|i| i as f64))).fold(0, |a, v| a << 8 | (v.clamp(0.0, 1.0) * 255.0) as i32)),
            n => n.as_int().map(|i| i as i32),
        }
    };
    match name {
        "block" | "block_marker" | "dust_pillar" | "falling_dust" | "block_crumble" => {
            let s = match c.get("block_state")? {
                Nbt::String(s) => vs_data::default_state(data().block_id(s.trim_start_matches("minecraft:"))?),
                Nbt::Compound(c) => crate::block_entity::read_state(c)?,
                _ => return None,
            };
            w.varint(s.0 as i32);
        }
        "dust" => _ = w.i32(colour("color")?).f32(c.float("scale").unwrap_or(1.0) as f32),
        "dust_color_transition" => _ = w.i32(colour("from_color")?).i32(colour("to_color")?).f32(c.float("scale").unwrap_or(1.0) as f32),
        "entity_effect" | "tinted_leaves" | "flash" => _ = w.i32(colour("color").unwrap_or(-1)),
        "effect" | "instant_effect" => _ = w.i32(colour("color").unwrap_or(-1)).f32(c.float("power").unwrap_or(1.0) as f32),
        "dragon_breath" => _ = w.f32(c.float("power").unwrap_or(1.0) as f32),
        "sculk_charge" => _ = w.f32(c.float("roll").unwrap_or(0.0) as f32),
        "shriek" => _ = w.varint(c.int("delay").unwrap_or(0) as i32),
        "item" => {
            let id = match c.get("item")? {
                Nbt::String(s) => s.as_str(),
                Nbt::Compound(c) => c.str("id")?,
                _ => return None,
            };
            w.varint(data().item_id(id.trim_start_matches("minecraft:"))? as i32).varint(1).varint(0).varint(0);
        }
        "vibration" | "trail" => return None,
        _ => {}
    }
    Some(w.0)
}

#[test]
fn parts_of_texts() {
    assert_eq!(cut("hello", 1, None).as_deref(), Some("ello"));
    assert_eq!(cut("hello", -2, None).as_deref(), Some("lo"));
    assert_eq!(cut("hello", 0, Some(-1)).as_deref(), Some("hell"));
    assert_eq!(cut("hello", 3, Some(2)), None);
    assert_eq!(cut("hello", 0, Some(6)), None);
}
