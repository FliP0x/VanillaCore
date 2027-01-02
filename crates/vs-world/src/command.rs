//! Commands. A small set for playing and testing, written for few characters rather than every option.

use crate::rare::{self, Rare};
use vs_plugin::kit::Event;
use crate::entity::{Entity, Harm};
use crate::game::Game;
use crate::geo::dist2;
use crate::player::Mode;
use crate::world::Rule;
use crate::pos::{BlockPos, block_at};
use vs_data::ids::{damage, entity, play_out};
use vs_data::{Dimension, data};
use vs_math::random::RandomSource;
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

mod bars;
mod extra;
pub mod pack;
mod score;

pub use pack::in_slots;
pub(crate) use pack::CALLED;

type Answer = Result<String, String>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    Any,
    Nearest,
    Furthest,
    Random,
}

/// What a selector like `@e[type=cow,distance=..9]` asks for.
#[derive(Debug)]
struct Pick {
    of: char,
    from: [f64; 3],
    /// Everything a value may be, or with `true` may not be.
    kinds: Vec<(Vec<u16>, bool)>,
    names: Vec<(String, bool)>,
    modes: Vec<(String, bool)>,
    /// An empty one stands for having none.
    tags: Vec<(String, bool)>,
    /// Names of teams. An empty one stands for having none.
    teams: Vec<(String, bool)>,
    scores: Vec<(String, (f64, f64))>,
    /// Up and down, and around, between these angles.
    turns: [Option<(f32, f32)>; 2],
    contents: Vec<(Nbt, bool)>,
    /// Advancements, or single steps of them, and whether they have to be done.
    deeds: Vec<(u16, Option<String>, bool)>,
    /// Asks for something that no entity can fulfil.
    never: bool,
    /// Conditions by their names.
    asks: Vec<(String, bool)>,
    far: Option<(f64, f64)>,
    levels: Option<(f64, f64)>,
    size: Option<[f64; 3]>,
    /// Whether the place was given.
    placed: bool,
    order: Order,
    most: usize,
}

/// `5`, `..5`, `5..` or `1..5`.
fn range(v: &str) -> Option<(f64, f64)> {
    let number = |t: &str, none: f64| if t.is_empty() { Some(none) } else { t.parse::<f64>().ok() };
    match v.split_once("..") {
        Some(("", "")) => None,
        Some((a, b)) => Some((number(a, f64::MIN)?, number(b, f64::MAX)?)).filter(|r| r.0 <= r.1),
        None => v.parse().ok().map(|n| (n, n)),
    }
}

impl Pick {
    fn read(text: &str, from: [f64; 3]) -> Result<Pick, String> {
        let (of, rest) = (text.chars().next().unwrap_or(' '), text.get(1..).unwrap_or_default());
        let (order, most) = match of {
            'p' | 'n' => (Order::Nearest, 1),
            'r' => (Order::Random, 1),
            'a' | 'e' | 's' => (Order::Any, usize::MAX),
            _ => return Err(format!("Unknown selector: @{text}")),
        };
        let mut p = Pick { of, from, kinds: Vec::new(), names: Vec::new(), modes: Vec::new(), tags: Vec::new(), teams: Vec::new(), scores: Vec::new(), turns: [None; 2], contents: Vec::new(), deeds: Vec::new(), never: false, asks: Vec::new(), far: None, levels: None, size: None, placed: false, order, most };
        if rest.is_empty() {
            return Ok(p);
        }
        let Some(list) = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')) else { return Err(format!("Unknown selector: @{text}")) };
        for part in score::parts(list) {
            let (key, value) = part.split_once('=').ok_or(format!("A value is missing: {part}"))?;
            let bad = || format!("Not possible here: {part}");
            let (not, name) = value.strip_prefix('!').map_or((false, value), |v| (true, v));
            let (key, value) = (key.trim_end(), value.trim_start());
            let name = name.trim().trim_matches('"');
            let axis = |c: &str| ["x", "y", "z"].iter().position(|a| *a == c);
            match key {
                "type" => p.kinds.push(match name.strip_prefix('#') {
                    Some(t) => (data().tagged("entity_type", t.trim_start_matches("minecraft:")), not),
                    None => (vec![data().entity_id(name.trim_start_matches("minecraft:")).ok_or(format!("Unknown entity: {name}"))?], not),
                }),
                "team" => p.teams.push((name.to_owned(), not)),
                "scores" => {
                    for (k, v) in score::pairs(value).ok_or_else(bad)? {
                        p.scores.push((k.to_owned(), range(v).ok_or_else(bad)?));
                    }
                }
                "x_rotation" | "y_rotation" => {
                    // They may go over the end of the circle.
                    let end = |v: &str, none: f32| if v.is_empty() { Some(none) } else { v.parse::<f32>().ok() };
                    let (a, b) = value.split_once("..").unwrap_or((value, value));
                    let r = end(a, 0.0).zip(end(b, 359.0)).filter(|_| value != "..").ok_or_else(bad)?;
                    p.turns[(key == "y_rotation") as usize] = Some((crate::player::wrap_degrees(r.0), crate::player::wrap_degrees(r.1)));
                }
                "nbt" => match crate::snbt::parse(value.strip_prefix('!').unwrap_or(value))? {
                    (v @ Nbt::Compound(_), _) => p.contents.push((v, not)),
                    _ => return Err(bad()),
                },
                "advancements" => {
                    for (k, v) in score::pairs(value).ok_or_else(bad)? {
                        let Some(deed) = crate::advance::find(k) else {
                            p.never = true;
                            continue;
                        };
                        let steps = if v.starts_with('{') { score::pairs(v).ok_or_else(bad)?.into_iter().map(|(k, v)| (Some(k.to_owned()), v)).collect() } else { vec![(None, v)] };
                        for (step, v) in steps {
                            p.deeds.push((deed, step, v.parse().map_err(|_| bad())?));
                        }
                    }
                }
                "predicate" => p.asks.push((name.to_owned(), not)),
                "name" => p.names.push((name.to_owned(), not)),
                "tag" => p.tags.push((name.to_owned(), not)),
                "gamemode" => p.modes.push((name.to_owned(), not)),
                "distance" => p.far = Some(range(value).filter(|r| r.1 >= 0.0).ok_or_else(bad)?),
                "level" => p.levels = Some(range(value).ok_or_else(bad)?),
                "limit" => p.most = value.parse().ok().filter(|n| *n > 0).ok_or_else(bad)?,
                "sort" => {
                    p.order = match value {
                        "nearest" => Order::Nearest,
                        "furthest" => Order::Furthest,
                        "random" => Order::Random,
                        "arbitrary" => Order::Any,
                        _ => return Err(bad()),
                    }
                }
                _ => {
                    let v: f64 = value.parse().map_err(|_| format!("Unknown option: {key}"))?;
                    if let Some(i) = axis(key) {
                        (p.from[i], p.placed) = (v, true);
                    } else if let Some(i) = key.strip_prefix('d').and_then(axis) {
                        p.size.get_or_insert([0.0; 3])[i] = v;
                    } else {
                        // Better nothing at all than more than was meant.
                        return Err(format!("Unknown option: {key}"));
                    }
                }
            }
        }
        Ok(p)
    }

    fn near_by(&self) -> bool {
        self.placed || self.far.is_some() || self.size.is_some()
    }

    /// What it takes the board and the world of the entity to know.
    fn fits_there(&self, g: &mut Game, id: i32) -> bool {
        if self.never {
            return false;
        }
        if !self.scores.is_empty() {
            let Some(name) = g.entity(id).map(crate::score::holder_name) else { return false };
            if !self.scores.iter().all(|(o, r)| g.board.score(&name, o).is_some_and(|s| (r.0..=r.1).contains(&(s.value as f64)))) {
                return false;
            }
        }
        if self.teams.is_empty() && self.contents.is_empty() && self.asks.is_empty() {
            return true;
        }
        let w = g.home(id);
        if let Some(e) = w.entities.get(id)
            && !self.asks.iter().all(|(n, not)| crate::pred::named(n).is_some_and(|c| c.fits(&crate::pred::Scene::of(w, e), &mut crate::pred::dice) != *not))
        {
            return false;
        }
        let Some(e) = w.entities.get(id) else { return false };
        let team = w.team_of(e).map_or("", |t| &t.name);
        if !self.teams.iter().all(|(t, not)| (t == team) != *not) {
            return false;
        }
        self.contents.is_empty() || {
            let c = pack::about(w, id);
            let c = c.unwrap_or_else(|| Compound::new().into());
            self.contents.iter().all(|(want, not)| score::contains(&c, want) != *not)
        }
    }

    fn fits(&self, e: &Entity) -> bool {
        let turned = |r: Option<(f32, f32)>, v: f32| {
            let v = crate::player::wrap_degrees(v);
            r.is_none_or(|(a, b)| if a > b { v >= a || v <= b } else { v >= a && v <= b })
        };
        let right = |list: &[(String, bool)], v: &str| list.iter().all(|(n, not)| (n == v) != *not);
        let within = |r: Option<(f64, f64)>, v: f64| r.is_none_or(|r| (r.0..=r.1).contains(&v));
        let name = || match e.player() {
            Some(p) => p.profile.name.clone(),
            None => e.name.as_ref().map_or_else(|| e.info().name.clone(), crate::log::plain),
        };
        // Like Mojang's, "everything" leaves out what is dying, but not dead players.
        (e.player().is_some() || !matches!(self.of, 'e' | 'n') || !e.is_dead())
            && self.kinds.iter().all(|(k, not)| k.contains(&e.kind) != *not)
            && turned(self.turns[0], e.pitch)
            && turned(self.turns[1], e.yaw)
            && (self.deeds.is_empty() || e.player().is_some_and(|p| self.deeds.iter().all(|(a, step, yes)| p.feats.stands(*a, step.as_deref()) == Some(*yes))))
            && self.tags.iter().all(|(t, not)| (if t.is_empty() { e.tags.is_empty() } else { e.tags.contains(t) }) != *not)
            && within(self.far, dist2(e.pos, self.from).sqrt())
            && self.size.is_none_or(|d| {
                let b = e.aabb();
                (0..3).all(|i| b[i] < self.from[i] + d[i].max(0.0) + 1.0 && b[i + 3] > self.from[i] + d[i].min(0.0))
            })
            && (self.levels.is_none() || e.player().is_some_and(|p| within(self.levels, p.xp_level as f64)))
            && (self.modes.is_empty() || e.player().is_some_and(|p| right(&self.modes, &format!("{:?}", p.mode).to_lowercase())))
            && (self.names.is_empty() || right(&self.names, &name()))
    }
}

struct Call<'a> {
    g: &'a mut Game,
    by: Option<i32>,
    words: std::collections::VecDeque<&'a str>,
    text: &'a str,
    /// How many parts the world was in.
    islands: usize,
    /// Where `execute` put it.
    place: Option<[f64; 3]>,
    realm: Option<Dimension>,
    look: Option<(f32, f32)>,
    /// Whether `^` and `facing` count from the eyes instead of the feet.
    eyes: bool,
    /// The number a command comes to, for `execute store`.
    worth: i32,
    stores: Vec<score::Store>,
    /// Where the outcome goes.
    store: Option<u32>,
    /// Functions to run when this command is done.
    pending: Vec<pack::Job>,
    /// The function that this command is in ends with this.
    ends: Option<(bool, i32)>,
    /// Or with whatever comes of the functions it calls.
    waits: bool,
    returns: bool,
    /// Whether there is nothing to say about how it went.
    silent: bool,
    /// How many commands may still run.
    budget: usize,
    deep: usize,
}

pub fn run(g: &mut Game, by: Option<i32>, text: &str) -> (bool, String) {
    perform(g, by, text, false)
}

/// Does a command without anybody hearing of it, and says what came of it.
pub fn quietly(g: &mut Game, by: Option<i32>, text: &str) -> (bool, String) {
    perform(g, by, text, true)
}

fn perform(g: &mut Game, by: Option<i32>, text: &str, quiet: bool) -> (bool, String) {
    let islands = g.island_count();
    let said = text;
    g.unite();
    let mut words: std::collections::VecDeque<&str> = score::words(text);
    let name = words.pop_front().unwrap_or_default().trim_start_matches("minecraft:");
    let rest = text.trim_start().split_once(char::is_whitespace).map_or("", |s| s.1);
    let allowed = by.is_none_or(|b| g.entity(b).and_then(|e| e.player()).is_some_and(|p| p.operator));
    // Plugins made for Paper may have commands instead of ours, which are still there with `minecraft:` in front.
    let instead = !said.trim_start().starts_with("minecraft:") && g.world.env.plugins.replaces(name);
    // Plugins that look after permissions have the last word, if they have one.
    let word = by.filter(|_| !instead && rare::on(Rare::MayUse)).and_then(|_| g.rare_ok(by, Rare::MayUse, |_| Event { screen: name.into(), ..rare::some() }));
    let may = match word.as_ref().map(|e| e.screen.as_str()) {
        Some("yes") => true,
        Some("no") => false,
        _ => allowed || crate::syntax::open(name),
    };
    let mut c = Call { words, text: rest, islands, ..Call::new(g, by) };
    let mut run = || crate::log::caught(|| if instead { c.g.plugin_command(by, name, rest).unwrap_or_else(|| Err(String::new())) } else { c.run(name) }).unwrap_or_else(|| Err("Something broke. The log says more".into()));
    let answer = if !may {
        Err("You may not use this command".into())
    } else if let Some(word) = crate::syntax::beyond(text).filter(|_| !instead) {
        Err(format!("Too much for this command: {word}"))
    } else {
        run()
    };
    crate::log::caught(|| c.settle());
    c.g.tend_scores();
    let (text, red) = match answer {
        Ok(t) => (t, false),
        Err(t) => (t, true),
    };
    if quiet {
        return (!red, text);
    }
    let out = (!red, text.clone());
    let rules = &g.world.env.rules;
    let (hears, keeps, most) = (rules.command_feedback, rules.log_commands, red || !aloud(said));
    // Invites and passwords stay out of the file, and so do whispers.
    let told = match name {
        "accounts" | "invite" | "msg" | "tell" | "w" | "opm" | "p" | "discord" => format!("/{name} ..."),
        _ => format!("/{}: {}", said.trim(), text.replace('\n', " / ")),
    };
    let who = by.and_then(|b| g.entity(b)?.player()).map_or("Console", |p| &p.profile.name);
    if keeps || by.is_none() {
        crate::note!("{who} used {}{told}", if red { "(refused) " } else { "" });
    }
    if text.is_empty() {
        return out;
    }
    if hears && !most {
        let who = by.and_then(|b| g.holder(b)?.shown).unwrap_or_else(|| "Server".into());
        let with: Vec<Nbt> = vec![who, text.as_str().into()];
        let line: Nbt = Compound::new().with("translate", "chat.type.admin").with("with", with).with("color", "gray").with("italic", true).into();
        for p in g.everybody().into_iter().filter(|p| Some(*p) != by) {
            if let Some(p) = g.home(p).entities.player(p).filter(|p| p.operator) {
                p.tell(line.clone());
            }
        }
    }
    if !hears && !red && by.is_some() && known(name) {
        return out;
    }
    match by.and_then(|b| g.home(b).entities.player(b)) {
        Some(p) => p.tell(Compound::new().with("text", text.as_str()).with("color", if red { "red" } else { "white" }).into()),
        None => g.tell_console(text, red, None),
    }
    out
}

/// A command that waits until Mojang has said whether there is such an account.
pub struct Asked {
    by: Option<i32>,
    line: String,
    name: String,
    answer: std::sync::mpsc::Receiver<Result<Option<String>, String>>,
}

/// Whom a command puts on the whitelist.
fn named<'a>(command: &str, text: &'a str) -> Option<&'a str> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let name = match (command, &words[..]) {
        ("invite", ["list" | "cancel" | "address", ..]) => return None,
        ("invite", [n, ..]) => n,
        ("accounts" | "whitelist", ["add" | "op", n]) => n,
        _ => return None,
    };
    let good = (1..=16).contains(&name.len()) && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_');
    good.then_some(name)
}

/// Goes on with the commands that Mojang has given an answer to.
pub fn answered(g: &mut Game) {
    use std::sync::mpsc::TryRecvError;
    for i in (0..g.asked.len()).rev() {
        let answer = match g.asked[i].answer.try_recv() {
            Ok(a) => a,
            Err(TryRecvError::Empty) => continue,
            Err(TryRecvError::Disconnected) => Err("no answer".into()),
        };
        let a = g.asked.remove(i);
        let tell = |g: &mut Game, text: String| match a.by.and_then(|b| g.home(b).entities.player(b)) {
            Some(p) => p.tell(Compound::new().with("text", text).with("color", "red").into()),
            None => g.tell_console(text, true, None),
        };
        let line = match answer {
            // As its owner spells it.
            Ok(Some(n)) => a.line.split_whitespace().map(|w| if w == a.name { n.as_str() } else { w }).collect::<Vec<_>>().join(" "),
            Ok(None) => {
                tell(g, format!("There is no Minecraft account called {}, so nobody was added", a.name));
                continue;
            }
            Err(e) => {
                tell(g, format!("Mojang cannot be asked right now ({e}). {} is added all the same; look at the spelling", a.name));
                a.line
            }
        };
        // Whoever asked may have left, and is no operator then.
        if a.by.is_some_and(|b| g.entity(b).is_none()) {
            continue;
        }
        g.sure = true;
        run(g, a.by, &line);
        g.sure = false;
    }
}

#[test]
fn whom_it_is_about() {
    assert_eq!(named("invite", " Bob op"), Some("Bob"));
    assert_eq!(named("whitelist", "add Bob"), Some("Bob"));
    assert_eq!([named("invite", "cancel Bob"), named("invite", ""), named("whitelist", "remove Bob"), named("invite", "a-b")], [None; 4]);
}

/// The commands of Mojang's game that tell other operators what was done.
const LOUD: &[&str] = &[
    "advancement", "attribute", "ban", "bossbar", "clear", "clone", "damage", "data", "deop", "difficulty", "effect", "enchant", "experience", "xp", "fill", "fillbiome", "gamemode",
    "gamerule", "give", "item", "kick", "kill", "op", "pardon", "place", "playsound", "recipe", "ride", "rotate", "save-all", "save-off", "save-on", "scoreboard", "setblock", "setworldspawn",
    "spawnpoint", "spectate", "spreadplayers", "stopsound", "summon", "tag", "team", "teleport", "tp", "tick", "time", "title", "transfer", "trigger", "weather", "whitelist", "worldborder",
];

/// Whether the game rule about answers concerns this command; those of our own always answer.
fn known(name: &str) -> bool {
    LOUD.contains(&name) || matches!(name, "execute" | "list" | "seed" | "locate" | "loot" | "random" | "banlist" | "version")
}

/// Whether other operators hear of a command: when it changes something, and does not just ask.
fn aloud(text: &str) -> bool {
    let words = score::words(text);
    // Behind `execute` counts what is run in the end.
    let from = if words.front() == Some(&"execute") { words.iter().rposition(|w| *w == "run").map_or(words.len(), |n| n + 1) } else { 0 };
    let word = |n: usize| words.get(from + n).copied().unwrap_or_default();
    let name = word(0).trim_start_matches("minecraft:");
    let asks = match name {
        "attribute" => word(3) == "get" || word(4) == "get" || word(5) == "value",
        "data" => word(1) == "get",
        "bossbar" => word(1) == "list",
        "worldborder" => word(1) == "get",
        "difficulty" => word(1).is_empty(),
        "experience" | "xp" | "tick" | "time" => word(1) == "query",
        "gamerule" => word(2).is_empty(),
        "scoreboard" => matches!(word(2), "list" | "get"),
        "tag" => word(2) == "list",
        "team" | "whitelist" => word(1) == "list",
        _ => false,
    };
    LOUD.contains(&name) && !asks
}

#[test]
fn who_hears_of_commands() {
    for (t, is) in [("give @a stone", true), ("time query day", false), ("invite new", false), ("execute as @a run tp ~ ~ ~", true), ("execute if entity @a", false), ("execute as @a run seed", false), ("xp set @s 1", true), ("scoreboard players get a b", false)] {
        assert_eq!(aloud(t), is, "{t}");
    }
}

/// A text that is copied when clicked.
fn copyable(line: &str) -> Nbt {
    let click = Compound::new().with("action", "copy_to_clipboard").with("value", line);
    Compound::new().with("text", "[Click here to copy the invite]").with("color", "green").with("click_event", click).into()
}

/// A length of time: ticks, or `s` for seconds and `d` for days.
fn ticks(s: &str) -> Result<i64, String> {
    let (n, by) = match s.as_bytes().last() {
        Some(b'd') => (&s[..s.len() - 1], 24000.0),
        Some(b's') => (&s[..s.len() - 1], 20.0),
        Some(b't') => (&s[..s.len() - 1], 1.0),
        _ => (s, 1.0),
    };
    Ok((n.parse::<f64>().map_err(|_| format!("Not a time: {s}"))? * by) as i64)
}

impl<'a> Call<'a> {
    fn next(&mut self, what: &str) -> Result<&'a str, String> {
        self.words.pop_front().ok_or(format!("Missing: {what}"))
    }

    fn number<T: std::str::FromStr>(&mut self, what: &str) -> Result<T, String> {
        let s = self.next(what)?;
        s.parse().map_err(|_| format!("Not a valid {what}: {s}"))
    }

    fn me(&self) -> Result<i32, String> {
        self.by.ok_or("Name a player".into())
    }

    fn at(&self) -> [f64; 3] {
        if let Some(at) = self.place {
            return at;
        }
        let s = self.g.world.env.spawn;
        self.by.and_then(|b| self.g.entity(b)).map_or([s.x as f64, s.y as f64, s.z as f64], |e| e.pos)
    }

    /// The dimension the command was given in.
    fn world(&self) -> Dimension {
        if let Some(d) = self.realm {
            return d;
        }
        self.by.and_then(|b| self.g.islands().find(|w| w.entities.has(b))).map_or(Dimension::Overworld, |w| w.env.dimension)
    }

    fn here(&mut self) -> &mut crate::world::World {
        let d = self.world();
        self.g.part_of(d)
    }

    /// Entities by name or selector.
    fn who(&mut self, s: &str) -> Result<Vec<i32>, String> {
        let list = self.seek(s)?;
        if list.is_empty() { Err("No entity was found".into()) } else { Ok(list) }
    }

    /// The same, but there may be none.
    fn seek(&mut self, s: &str) -> Result<Vec<i32>, String> {
        Ok(match s.strip_prefix('@') {
            Some(t) => {
                let pick = Pick::read(t, self.at())?;
                let here = self.world();
                let all: Vec<i32> = match pick.of {
                    's' => vec![self.me()?],
                    'e' | 'n' => self.g.islands().flat_map(|w| w.entities.ids()).collect(),
                    _ => self.g.everybody(),
                };
                // Whoever asks for a distance means the dimension they are in.
                if !pick.teams.is_empty() {
                    self.g.show_board();
                }
                let near = |g: &Game, id: i32| !pick.near_by() || g.islands().any(|w| w.env.dimension == here && w.entities.has(id));
                let mut all: Vec<(i32, f64)> = all
                    .into_iter()
                    .filter_map(|id| self.g.entity(id).filter(|e| pick.fits(e)).map(|e| (id, dist2(e.pos, pick.from))))
                    .filter(|(id, _)| near(self.g, *id))
                    .collect();
                all.retain(|(id, _)| pick.fits_there(self.g, *id));
                match pick.order {
                    Order::Any => {}
                    Order::Nearest => all.sort_by(|a, b| a.1.total_cmp(&b.1)),
                    Order::Furthest => all.sort_by(|a, b| b.1.total_cmp(&a.1)),
                    Order::Random => {
                        for i in (1..all.len()).rev() {
                            let j = self.g.world.rng.next_int_bounded(i as i32 + 1) as usize;
                            all.swap(i, j);
                        }
                    }
                }
                all.truncate(pick.most);
                all.into_iter().map(|a| a.0).collect()
            }
            None => {
                let known = crate::paper::uuid(s).and_then(|u| self.g.islands().find_map(|w| w.entities.by_uuid(u)));
                vec![known.or_else(|| self.g.find_player(s)).ok_or(format!("No player was found: {s}"))?]
            }
        })
    }

    fn who_or_me(&mut self) -> Result<Vec<i32>, String> {
        match self.words.pop_front() {
            Some(s) => self.who(s),
            None => Ok(vec![self.me()?]),
        }
    }

    fn pos(&mut self, middle: bool) -> Result<[f64; 3], String> {
        let base = self.at();
        let mut out = [0.0; 3];
        if self.words.front().is_some_and(|w| w.starts_with('^')) {
            for v in &mut out {
                let s = self.next("position")?;
                let n = s.strip_prefix('^').ok_or("Use ^ for all three or for none")?;
                *v = if n.is_empty() { 0.0 } else { n.parse().map_err(|_| format!("Not a position: {s}"))? };
            }
            return Ok(crate::geo::add(self.anchor(base), extra::along(self.look(), out)));
        }
        for (i, v) in out.iter_mut().enumerate() {
            let s = self.next("position")?;
            let bad = |_| format!("Not a position: {s}");
            *v = match s.strip_prefix('~') {
                Some("") => base[i],
                Some(r) => base[i] + r.parse::<f64>().map_err(bad)?,
                None => s.parse::<f64>().map_err(bad)? + if middle && i != 1 && !s.contains('.') { 0.5 } else { 0.0 },
            };
        }
        Ok(out)
    }

    fn block_pos(&mut self) -> Result<BlockPos, String> {
        Ok(block_at(self.pos(false)?))
    }

    fn entry(&mut self, registry: &str, what: &str) -> Result<u16, String> {
        let s = self.next(what)?;
        data().entry(registry, s.trim_start_matches("minecraft:")).ok_or(format!("Unknown {what}: {s}"))
    }

    fn run(&mut self, name: &str) -> Answer {
        // Whoever looks at teams has to see what the last command made of them.
        if match name {
            "team" | "execute" | "trigger" => false,
            "scoreboard" => self.g.board.dressed,
            _ => true,
        } {
            self.g.show_board();
        }
        self.worth = 1;
        let d = self.world();
        let own = d.is_extra() && matches!(name, "time" | "weather" | "gamerule" | "difficulty" | "setworldspawn" | "seed" | "worldborder");
        let r = if own && self.g.dress(d) {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.act(name)));
            self.g.undress(d);
            r.unwrap_or_else(|e| std::panic::resume_unwind(e))
        } else {
            self.act(name)
        };
        self.g.hear_scores();
        r
    }

    fn act(&mut self, name: &str) -> Answer {
        match name {
            "scoreboard" => self.scoreboard(),
            "team" => self.team(),
            "bossbar" => self.bossbar(),
            "worldborder" => self.worldborder(),
            "teammsg" | "tm" => self.team_message(),
            "trigger" => self.trigger(),
            "kick" | "ban" | "unban" | "pardon" | "op" | "deop" => {
                let who = self.next("player")?;
                let why = self.words.iter().copied().collect::<Vec<_>>().join(" ");
                let by = self.by.and_then(|b| self.g.entity(b)?.player()).map_or("Console".to_owned(), |p| p.profile.name.clone());
                match name {
                    "kick" => self.g.kick(who, &why, &by),
                    "ban" => self.g.ban(who, &why, &by),
                    "unban" | "pardon" => self.g.unban(who),
                    _ => self.g.promote(who, name == "op"),
                }
            }
            "banlist" => Ok(self.g.bans()),
            "plugins" if self.words.front() == Some(&"check") => {
                self.words.pop_front();
                let file = self.words.make_contiguous().join(" ");
                self.g.check_plugins(file.trim())
            }
            "plugins" => Ok(self.g.list_plugins()),
            "top" => {
                let by = self.words.pop_front().unwrap_or("time");
                self.g.rankings(by)
            }
            "afk" => {
                let id = self.me()?;
                self.g.go_idle(id)
            }
            "home" | "sethome" | "delhome" | "homes" | "spawn" | "back" | "tpa" => {
                let (id, words) = (self.me()?, self.words.make_contiguous().to_vec());
                self.g.way_command(id, name, &words)
            }
            "trade" => {
                let id = self.me()?;
                let other = self.words.pop_front().ok_or("Say with whom: /trade <player>")?;
                self.g.ask(id, other, crate::ways::Wish::Trade)
            }
            "shop" => {
                let id = self.me()?;
                self.g.unite();
                self.g.shop_command(id)
            }
            "accept" | "tpaccept" | "decline" | "tpdeny" => {
                let id = self.me()?;
                let from = self.words.pop_front();
                self.g.reply(id, name.ends_with("accept"), from, None)
            }
            "requests" => {
                let (id, words) = (self.me()?, self.words.make_contiguous().to_vec());
                self.g.request_rules(id, &words)
            }
            "gamemode" => {
                let m = match self.next("game mode")? {
                    "survival" | "s" | "0" => Mode::Survival,
                    "creative" | "c" | "1" => Mode::Creative,
                    "adventure" | "a" | "2" => Mode::Adventure,
                    "spectator" | "sp" | "3" => Mode::Spectator,
                    s => return Err(format!("Unknown game mode: {s}")),
                };
                for id in self.who_or_me()? {
                    self.g.home(id).with_entity(id, |w, e| {
                        if e.player().is_some() && crate::player::may_mode(e, w, m.name()) {
                            e.set_mode(m);
                            if m == Mode::Spectator {
                                w.dismount(e);
                            }
                        }
                    });
                    if let Some(p) = self.g.entity(id).and_then(|e| e.player()) {
                        let info = crate::game::player_info(std::iter::once(p));
                        self.g.broadcast(info);
                    }
                }
                Ok(format!("Set game mode to {m:?}"))
            }
            "give" => {
                let s = self.next("player")?;
                let who = self.who(s)?;
                let (one, name) = self.item()?;
                let count: i32 = if self.words.is_empty() { 1 } else { self.number("count")? };
                if count < 1 || count > one.max_stack() * 100 {
                    return Err(format!("Give between 1 and {} of {name}", one.max_stack() * 100));
                }
                self.worth = who.len() as i32;
                for id in who {
                    let mut left = count;
                    self.g.home(id).with_entity(id, |w, e| {
                        while left > 0 && e.player().is_some() {
                            let n = left.min(one.max_stack());
                            e.give(w, one.with_count(n));
                            left -= n;
                        }
                        if e.player().is_some() {
                            crate::book::tick(e, w);
                        }
                    });
                }
                Ok(format!("Gave {count} [{name}]"))
            }
            "loot" => self.loot(),
            "function" => self.function(),
            "schedule" => self.schedule(),
            "return" => self.give_back(),
            "datapack" => self.datapack(),
            "reload" => self.reload(),
            "forceload" => self.forceload(),
            "save-all" => self.g.save_now(),
            "save-off" | "save-on" => self.g.pause_saving(name == "save-off"),
            "transfer" => self.transfer(),
            "fillbiome" => self.fillbiome(),
            "particle" => self.particle(),
            "dialog" => self.dialog(),
            "clear" => self.clear(),
            "time" => self.time(),
            "weather" => {
                let (rain, thunder) = match self.next("weather")? {
                    "clear" => (false, false),
                    "rain" => (true, false),
                    "thunder" => (true, true),
                    s => return Err(format!("Unknown weather: {s}")),
                };
                let time = self.words.pop_front().map_or(Ok(6000), ticks)?.clamp(1, i32::MAX as i64) as i32;
                let (rain, thunder) = self.g.plugin_weather(rain, thunder);
                let env = &mut self.g.world.env;
                (env.raining, env.thundering) = (rain, thunder);
                self.g.weather = crate::game::Weather { clear: if rain { 0 } else { time }, rain: time, thunder: time };
                self.worth = time;
                Ok("Changed the weather".into())
            }
            "tp" | "teleport" => {
                let first = *self.words.front().ok_or("Missing: position")?;
                let is_pos = |s: &str| s.starts_with(['~', '^']) || s.parse::<f64>().is_ok();
                let who = if self.words.len() == 1 || is_pos(first) {
                    vec![self.me()?]
                } else {
                    self.words.pop_front();
                    self.who(first)?
                };
                let next = *self.words.front().ok_or("Missing: position")?;
                let mut world = self.world();
                let mut look = None;
                let to = if is_pos(next) {
                    self.pos(true)?
                } else {
                    self.words.pop_front();
                    let [t] = self.who(next)?[..] else { return Err("Only one entity is allowed, but the provided selector allows more than one".into()) };
                    world = self.g.home(t).env.dimension;
                    self.g.entity(t).map_or([0.0; 3], |t| {
                        look = Some((t.yaw, t.pitch));
                        t.pos
                    })
                };
                let turned = self.words.front().is_some_and(|s| s.starts_with('~') || s.parse::<f32>().is_ok());
                let mut facing = None;
                if turned {
                    look = Some(self.view()?);
                } else if self.words.front() == Some(&"facing") {
                    self.words.pop_front();
                    facing = Some(self.goal()?);
                }
                // Not Mojang's: a dimension after the position, instead of `/execute in`.
                if let Some(d) = self.words.pop_front() {
                    world = Dimension::named(d.trim_start_matches("minecraft:")).filter(|d| self.g.is_open(*d)).ok_or(format!("Unknown dimension: {d}"))?;
                }
                let b = block_at(to);
                if !((-20_000_000..20_000_000).contains(&b.y) && [b.x, b.z].iter().all(|n| (-30_000_000..30_000_000).contains(n))) {
                    return Err("Invalid position for teleport".into());
                }
                let n = who.len();
                let high = self.eyes;
                for id in who {
                    self.g.home(id).with_entity(id, |_, e| {
                        let from = crate::geo::add(to, [0.0, if high { e.eye as f64 } else { 0.0 }, 0.0]);
                        if let Some((yaw, pitch)) = facing.map(|f| extra::toward(from, f)).or(look) {
                            (e.yaw, e.pitch, e.head) = (crate::player::wrap_degrees(yaw), pitch.clamp(-90.0, 90.0), yaw);
                        }
                    });
                    self.g.send_to_world(id, world, to);
                    self.g.home(id).with_entity(id, |_, e| {
                        if !e.flags.gliding {
                            e.vel[1] = 0.0;
                            e.on_ground = true;
                        }
                    });
                }
                self.worth = n as i32;
                Ok(format!("Teleported {n} to {:.1} {:.1} {:.1}", to[0], to[1], to[2]))
            }
            "locate" => {
                if self.next("structure")? != "structure" {
                    return Err("Only structures can be located so far".into());
                }
                let name = self.next("name")?;
                let all = self.here().structures.clone().ok_or("There are no structures in this world")?;
                let kinds = all.named(name);
                if kinds.is_empty() {
                    return Err(format!("Unknown structure: {name}"));
                }
                let from = block_at(self.at());
                let look = rare::Search { all: &all, kinds, from, reach: 100, fresh: false };
                let found = if rare::on(Rare::Seek) {
                    let ev = look.event(self.world().name());
                    look.finish(self.g.rare_ok(self.by, Rare::Seek, |_| ev))
                } else {
                    look.look()
                };
                let (p, kind) = found.ok_or(format!("Could not find {name} nearby"))?;
                let far = ((p.x - from.x) as f64).hypot((p.z - from.z) as f64) as i32;
                self.worth = far;
                Ok(format!("The nearest {} is at {} ~ {} ({far} blocks away)", all.all[kind].name, p.x, p.z))
            }
            "setblock" => self.setblock(),
            "fill" => self.fill(),
            "summon" => {
                let s = self.next("entity")?;
                let kind = data().entity_id(s.trim_start_matches("minecraft:")).ok_or(format!("Unknown entity: {s}"))?;
                let at = if self.words.is_empty() { self.at() } else { self.pos(true)? };
                if self.g.world.env.difficulty == 0 && data().entities[kind as usize].mob.as_ref().is_some_and(|m| !m.peaceful) {
                    return Err("Monsters cannot be summoned in Peaceful difficulty".into());
                }
                let more = match self.text.find('{') {
                    Some(i) => crate::snbt::parse(&self.text[i..])?.0,
                    None => Compound::new().into(),
                };
                let more = more.as_compound().cloned().unwrap_or_default();
                let _why = crate::rare::at_least("command");
                let w = self.here();
                crate::entity::born::bring(w, kind, at, &more)?;
                // The newest one is the vehicle or the last passenger; a team is given to what was asked for.
                if let Some(t) = more.str("Team") {
                    let w = self.here();
                    let id = w.entities.ids().into_iter().filter_map(|i| w.entities.get(i)).filter(|e| e.kind == kind).max_by_key(|e| e.id).map(|e| crate::score::written(e.uuid));
                    if id.is_some_and(|id| !self.g.board.join(&id, t)) {
                        crate::warning!("there is no team \"{t}\" for what was summoned");
                    }
                }
                Ok(format!("Summoned {s}"))
            }
            "kill" => {
                let who = self.who_or_me()?;
                let n = who.len();
                for id in who {
                    self.g.home(id).with_entity(id, |w, e| {
                        if e.kind == entity::ENDER_DRAGON {
                            return crate::entity::ai::dragon::gone(e, w);
                        } else if e.kind == entity::END_CRYSTAL {
                            crate::fight::crystal_gone(w, e, &Harm::plain(damage::GENERIC));
                        }
                        if e.living.is_none() || !e.hurt(w, Harm::plain(damage::GENERIC_KILL), f32::MAX) && e.player().is_none() {
                            e.removed = true;
                            crate::entity::lead::release(e, w, true);
                        }
                    });
                }
                self.worth = n as i32;
                Ok(format!("Killed {n}"))
            }
            "difficulty" => {
                const LEVELS: [&str; 4] = ["peaceful", "easy", "normal", "hard"];
                let Some(s) = self.words.pop_front() else {
                    self.worth = self.g.world.env.difficulty;
                    return Ok(format!("The difficulty is {}", LEVELS[self.g.world.env.difficulty.clamp(0, 3) as usize]));
                };
                let n = LEVELS.iter().position(|d| *d == s).ok_or(format!("Unknown difficulty: {s}"))?;
                self.g.world.env.difficulty = n as i32;
                self.g.rare_ok(self.by, Rare::Difficulty, |_| Event { screen: s.into(), ..rare::some() });
                let mut w = Writer::packet(play_out::CHANGE_DIFFICULTY);
                w.varint(n as i32).bool(false);
                self.g.tell_followers(w);
                self.worth = 0;
                Ok(format!("The difficulty is {s}"))
            }
            "effect" => {
                let how = self.next("give or clear")?;
                let s = if how == "clear" { self.words.pop_front().unwrap_or("@s") } else { self.next("target")? };
                let who = self.who(s)?;
                if how == "clear" && let Some(name) = self.words.pop_front() {
                    let kind = vs_data::ids::EFFECT_NAMES.iter().position(|n| *n == name.trim_start_matches("minecraft:"));
                    let kind = kind.ok_or(format!("Unknown effect: {name}"))? as u8;
                    let n = who.iter().filter(|id| self.g.home(**id).with_entity(**id, |w, e| rare::because("command", || e.lose_effect(w, kind))) == Some(true)).count();
                    self.worth = n as i32;
                    return if n == 0 { Err("No target has that effect".into()) } else { Ok(format!("Removed {name} from {n}")) };
                }
                if how == "clear" {
                    who.iter().for_each(|id| _ = self.g.home(*id).with_entity(*id, |w, e| rare::because("command", || e.clear_effects(w))));
                    self.worth = who.len() as i32;
                    return Ok("Removed all effects".into());
                }
                let name = self.next("effect")?;
                let kind = vs_data::ids::EFFECT_NAMES.iter().position(|n| *n == name.trim_start_matches("minecraft:"));
                let kind = kind.ok_or(format!("Unknown effect: {name}"))?;
                let time: i32 = match self.words.pop_front() {
                    None => 600,
                    Some("infinite") => -1,
                    Some(s) => s.parse::<i32>().map_err(|_| format!("Not a number: {s}"))? * 20,
                };
                let level: i32 = if self.words.is_empty() { 0 } else { self.number("level")? };
                who.iter().for_each(|id| _ = self.g.home(*id).with_entity(*id, |w, e| rare::because("command", || e.add_effect(w, kind as u8, time, level))));
                self.worth = who.len() as i32;
                Ok("Applied the effect".into())
            }
            "advancement" => {
                let give = match self.next("grant or revoke")? {
                    "grant" => true,
                    "revoke" => false,
                    _ => return Err("Expected grant or revoke".into()),
                };
                let s = self.next("target")?;
                let who = self.who(s)?;
                let how = self.next("which")?;
                let list: Vec<u16> = if how == "everything" {
                    (0..crate::advance::names().count() as u16).collect()
                } else {
                    let name = self.next("advancement")?;
                    let a = crate::advance::find(name).ok_or(format!("Unknown advancement: {name}"))?;
                    match how {
                        "only" => vec![a],
                        "from" => crate::advance::family(a, false, true),
                        "until" => crate::advance::family(a, true, false),
                        "through" => crate::advance::family(a, true, true),
                        _ => return Err("Expected everything, only, from, until or through".into()),
                    }
                };
                let mut n = 0;
                for id in who {
                    self.g.home(id).with_entity(id, |w, e| n += list.iter().filter(|a| crate::advance::change(e, w, **a, give)).count());
                }
                self.worth = n as i32;
                if n == 0 { Err("Nothing changed".into()) } else { Ok(format!("{} {n} advancements", if give { "Granted" } else { "Revoked" })) }
            }
            "enchant" => {
                let s = self.next("target")?;
                let who = self.who(s)?;
                let id = self.entry("enchantment", "enchantment")?;
                let level: i32 = if self.words.is_empty() { 1 } else { self.number("level")? };
                self.worth = who.len() as i32;
                for e in who {
                    if let Some(p) = self.g.home(e).entities.player(e) {
                        let s = p.inv.hand_mut(false);
                        let mut all = s.enchantments().to_vec();
                        all.retain(|x| x.0 != id);
                        if level > 0 {
                            all.push((id, level));
                        }
                        crate::enchant::put(s, all);
                    }
                }
                Ok("Enchanted the item".into())
            }
            "experience" | "xp" => {
                let how = self.next("add or query")?;
                let s = self.next("target")?;
                let who = self.who(s)?;
                if how == "query" {
                    let p = self.g.home(who[0]).entities.player(who[0]).ok_or("Name a player")?;
                    let (n, what) = if self.words.front() == Some(&"levels") { (p.xp_level, "levels") } else { (p.points(), "points") };
                    let text = format!("{} has {n} experience {what}", p.profile.name);
                    self.worth = n;
                    return Ok(text);
                }
                let n: i32 = self.number("amount")?;
                let levels = self.words.pop_front() == Some("levels");
                let set = how == "set";
                if set && n < 0 {
                    return Err("The amount must not be below 0".into());
                }
                let mut done = 0;
                for id in who {
                    self.g.home(id).with_entity(id, |w, e| {
                        let Some(p) = e.player_mut() else { return };
                        match (set, levels) {
                            (true, true) => (p.xp_level, p.shown_xp) = (n, -1),
                            (true, false) => {
                                let most = p.next_level();
                                if n >= most {
                                    return;
                                }
                                (p.xp_progress, p.shown_xp) = (n as f32 / most as f32, -1);
                            }
                            (_, true) => e.add_levels(w, n),
                            _ => e.add_experience(w, n),
                        }
                        done += 1;
                    });
                }
                if done == 0 {
                    return Err("Cannot set experience points above the maximum points for the player's current level".into());
                }
                let (did, on, what) = (if set { "Set" } else { "Gave" }, if set { "on" } else { "to" }, if levels { "levels" } else { "points" });
                self.worth = done;
                Ok(format!("{did} {n} experience {what} {on} {done} players"))
            }
            "gamerule" => {
                let name = self.next("rule")?.trim_start_matches("minecraft:");
                let rule = self.g.world.env.rules.named(name).ok_or(format!("Unknown rule: {name}"))?;
                let Some(v) = self.words.pop_front() else {
                    let (n, text) = match rule {
                        Rule::Flag(f) => (*f as i32, format!("{name} is {f}")),
                        Rule::Number(n) => (*n, format!("{name} is {n}")),
                    };
                    self.worth = n;
                    return Ok(text);
                };
                let same = match &rule {
                    Rule::Flag(f) => v == f.to_string(),
                    Rule::Number(n) => v.parse() == Ok(**n),
                };
                if same {
                    return Err(format!("{name} is already {v}"));
                }
                if rare::on(Rare::Rule) && self.g.rare_ok(self.by, Rare::Rule, |_| Event { screen: name.into(), list: vec![v.into()], ..rare::some() }).is_none() {
                    return Err(format!("A plugin does not want {name} to change"));
                }
                let rule = self.g.world.env.rules.named(name).ok_or(format!("Unknown rule: {name}"))?;
                match rule {
                    Rule::Flag(f) => *f = v.parse().map_err(|_| "Use true or false")?,
                    Rule::Number(n) => *n = v.parse().map_err(|_| format!("Not a number: {v}"))?,
                }
                let w = self.g.time_packet();
                self.g.tell_followers(w);
                let kind = match name {
                    "immediate_respawn" => Some(11),
                    "limited_crafting" => Some(12),
                    _ => None,
                };
                if name == "reduced_debug_info" {
                    let short = v == "true";
                    for id in self.g.everybody() {
                        self.g.home(id).entities.player(id).into_iter().for_each(|p| p.send(&crate::game::short_info(id, short)));
                    }
                }
                if let Some(k) = kind {
                    self.g.tell_followers(crate::game::game_event(k, (v == "true") as i32 as f32));
                }
                self.worth = v.parse().unwrap_or((v == "true") as i32);
                Ok(format!("{name} is now {v}"))
            }
            "damage" => {
                let who = self.next("target")?;
                let who = self.who(who)?[0];
                let n: f32 = self.number("amount")?;
                let mut harm = crate::entity::Harm::plain(damage::GENERIC);
                if !self.words.is_empty() {
                    harm.kind = self.entry("damage_type", "damage type")? as u8;
                    match self.words.pop_front() {
                        None => {}
                        Some("at") => harm.at = Some(self.pos(true)?),
                        Some("by") => {
                            let s = self.next("entity")?;
                            let by = self.who(s)?[0];
                            (harm.direct, harm.by) = (Some(by), Some(by));
                            if self.words.pop_front() == Some("from") {
                                let s = self.next("cause")?;
                                harm.by = Some(self.who(s)?[0]);
                            }
                            harm.foe = harm.by.and_then(|b| self.g.entity(b)).map(crate::entity::Foe::of);
                        }
                        Some(s) => return Err(format!("Too much for this command: {s}")),
                    }
                }
                let hurt = self.g.home(who).with_entity(who, |w, e| e.hurt(w, harm, n));
                if hurt == Some(true) { Ok(format!("Applied {n} damage")) } else { Err("The target cannot be hurt that way".into()) }
            }
            "msg" | "tell" | "w" => {
                let who = self.next("player")?;
                let to = self.who(who)?;
                let text = self.words.iter().copied().collect::<Vec<_>>().join(" ");
                let said = self.said(&text);
                let name = |g: &Game, id: Option<i32>| id.and_then(|b| g.holder(b)?.shown).unwrap_or_else(|| "Server".into());
                let me = name(self.g, self.by);
                let line = |key: &str, who: &Nbt| -> Nbt {
                    let with = vec![who.clone(), said.clone()];
                    Compound::new().with("translate", key).with("with", with).with("color", "gray").with("italic", true).into()
                };
                for id in to {
                    let them = name(self.g, Some(id));
                    if let Some(p) = self.g.home(id).entities.player(id) {
                        p.tell(line("commands.message.display.incoming", &me));
                    }
                    match self.by.and_then(|b| self.g.home(b).entities.player(b)) {
                        Some(p) => p.tell(line("commands.message.display.outgoing", &them)),
                        None => crate::log::line(crate::log::To::Console, format!("to {}: {text}", crate::log::plain(&them))),
                    }
                }
                Ok(String::new())
            }
            "me" => {
                let who = self.by.and_then(|b| self.g.holder(b)?.shown).unwrap_or_else(|| "Server".into());
                let with = vec![who, self.said(self.text)];
                self.g.announce(Compound::new().with("translate", "chat.type.emote").with("with", with).into());
                Ok(String::new())
            }
            "spawnpoint" => {
                let who = self.who_or_me()?;
                let p = if self.words.is_empty() { block_at(self.at()) } else { self.block_pos()? };
                let world = self.world();
                for id in who {
                    self.g.home(id).with_entity(id, |w, e| {
                        let new = crate::player::Home { world, at: p, yaw: 0.0, forced: true };
                        if e.player().is_some_and(|x| x.respawn != Some(new)) && let Some(new) = crate::blocks::click::may_live(e, w, new, "command") {
                            e.p().respawn = Some(new);
                        }
                    });
                }
                Ok(format!("Set the spawn point to {} {} {}", p.x, p.y, p.z))
            }
            "setworldspawn" => {
                let p = if self.words.is_empty() { block_at(self.at()) } else { self.block_pos()? };
                if !self.g.follows(self.world()) || !self.world().is_extra() && self.world() != Dimension::Overworld {
                    return Err("The world spawn has to be in the Overworld".into());
                }
                let old = std::mem::replace(&mut self.g.world.env.spawn, p);
                self.g.rare_ok(self.by, Rare::WorldSpawn, |g| Event { to: Some(rare::spot(&g.world, [old.x as f64, old.y as f64, old.z as f64])), ..rare::some() });
                self.g.tell_followers(crate::game::spawn_packet(self.world(), p));
                Ok(format!("Set the world spawn to {} {} {}", p.x, p.y, p.z))
            }
            "say" => {
                let who = self.by.and_then(|b| self.g.holder(b)?.shown).unwrap_or_else(|| "Server".into());
                let with = vec![who, self.said(self.text)];
                self.g.announce(Compound::new().with("translate", "chat.type.announcement").with("with", with).into());
                Ok(String::new())
            }
            "tick" if self.words.front().is_some_and(|w| *w != "query") => {
                let what = self.next("what")?;
                let arg = self.words.pop_front();
                let text = self.g.pace.command(what, arg, |s| ticks(s).map(|n| n.clamp(1, i32::MAX as i64) as i32))?;
                self.g.tell_pace();
                Ok(text)
            }
            "tick" => {
                let mut t: Vec<f32> = self.g.times.iter().copied().collect();
                if t.is_empty() {
                    return Ok("No ticks yet".into());
                }
                t.sort_by(f32::total_cmp);
                let at = |p: usize| t[(t.len() * p / 100).min(t.len() - 1)];
                let mean = t.iter().sum::<f32>() / t.len() as f32;
                let (state, length) = (self.g.pace.state(mean), self.g.pace.length().as_secs_f32() * 1000.0);
                Ok(format!("{state}. Average time per tick: {mean:.2}ms (Target: {length:.2}ms). Percentiles: P50: {:.2}ms P95: {:.2}ms P99: {:.2}ms, sample: {}, islands: {}", at(50), at(95), at(99), t.len(), self.islands))
            }
            "perf" => match self.by {
                Some(id) => Ok(self.g.toggle_stats(id).into()),
                None => Ok(self.g.stats_text()),
            },
            "dashboard" => {
                let id = self.by.ok_or("The dashboard opens in the game. Here, use settings and perf")?;
                let page = self.words.pop_front().unwrap_or_default();
                self.g.open_dashboard(id, page);
                Ok(String::new())
            }
            "backup" => {
                let now = self.words.pop_front() == Some("now");
                if now { self.g.ask_for_backup() } else { self.g.tell_backups() }
            }
            "history" | "undo" => {
                let words: Vec<&str> = self.words.iter().copied().collect();
                self.g.history_command(self.by, name == "undo", &words)
            }
            "restart" => {
                let words: Vec<&str> = self.words.iter().copied().collect();
                self.g.restart_command(&words)
            }
            "discord" => {
                let words: Vec<&str> = self.words.iter().copied().collect();
                self.g.discord_command(self.by.is_none(), &words)
            }
            "settings" => {
                let mut s = self.g.settings();
                let Some(key) = self.words.pop_front() else {
                    return Ok(crate::settings::ITEMS.iter().map(|i| format!("{} = {} ({})", i.key, s.get(i), i.label)).collect::<Vec<_>>().join("\n"));
                };
                let Some(value) = self.words.pop_front() else {
                    let i = crate::settings::ITEMS.iter().find(|i| i.key == key).ok_or_else(|| s.set(key, "").unwrap_err())?;
                    return Ok(format!("{key} = {} ({})\n{}", s.get(i), i.label, i.help));
                };
                s.set(key, value)?;
                self.g.change_settings(s)
            }
            "attribute" => self.attribute(),
            "clone" => self.clone_blocks(),
            "data" => self.data(),
            "execute" => self.execute(),
            "item" => self.item_command(),
            "place" => self.place(),
            "playsound" => self.playsound(),
            "random" => self.random(),
            "recipe" => self.recipe(),
            "ride" => self.ride(),
            "spectate" => self.spectate(),
            "rotate" => self.rotate(),
            "spreadplayers" => self.spreadplayers(),
            "stopsound" => self.stopsound(),
            "tag" => self.tag(),
            "tellraw" => self.tellraw(),
            "title" => self.title(),
            "version" => Ok(concat!("Voxspire ", env!("CARGO_PKG_VERSION"), " for Minecraft 26.4.1").to_string()),
            "seed" => {
                self.worth = self.g.world.env.seed as i32;
                Ok(format!("Seed: {}", self.g.world.env.seed))
            }
            "list" => {
                let names: Vec<_> = self.g.everybody().iter().filter_map(|p| Some(self.g.entity(*p)?.player()?.profile.name.as_str())).collect();
                let text = format!("{} players online: {}", names.len(), names.join(", "));
                self.worth = names.len() as i32;
                Ok(text)
            }
            "whitelist" if matches!(self.text.trim(), "on" | "off") => {
                let on = self.text.trim() == "on";
                if on != self.g.settings().whitelist {
                    self.g.world.rarely(None, crate::rare::Rare::Whitelist, |_, _| vs_plugin::kit::Event { number: on as i32 as f64, ..crate::rare::some() });
                }
                let mut s = self.g.settings();
                s.whitelist = on;
                self.g.change_settings(s)?;
                Ok(format!("The whitelist is {}", if on { "on: only players who were invited may join" } else { "off" }))
            }
            "accounts" | "invite" | "whitelist" => {
                let list = self.g.accounts.clone().ok_or("Anybody may join this server, as it was started with --login none")?;
                if let Some(who) = named(name, self.text).filter(|n| !list.knows(n))
                    && let Some(ask) = self.g.who_is.clone()
                    && !std::mem::take(&mut self.g.sure)
                {
                    let (to, answer) = std::sync::mpsc::channel();
                    let n = who.to_owned();
                    std::thread::spawn(move || to.send(ask(&n)));
                    self.g.asked.push(Asked { by: self.by, line: format!("{name} {}", self.text.trim()), name: who.to_owned(), answer });
                    return Ok(format!("Asking Mojang whether there is an account called {who} ..."));
                }
                let r = if name == "invite" { list.invite(self.text)? } else { list.command(self.text)? };
                if let Some(line) = r.copy {
                    match self.by.and_then(|b| self.g.home(b).entities.player(b)) {
                        Some(p) => {
                            p.tell(Compound::new().with("text", r.text).into());
                            p.tell(copyable(&line));
                        }
                        None => self.g.tell_console(r.text, false, Some(line)),
                    }
                    return Ok(String::new());
                }
                if let ["op" | "deop", who] = self.text.split_whitespace().collect::<Vec<_>>()[..]
                    && let Some(id) = self.g.find_player(who)
                {
                    self.g.set_rank(id, self.text.trim_start().starts_with("op"));
                }
                if let Some(id) = r.leaves.and_then(|n| self.g.find_player(&n))
                    && let Some(p) = self.g.home(id).entities.player(id)
                {
                    p.gone = true;
                }
                Ok(r.text)
            }
            "oclaims" | "oparties" | "opm" | "p" | "trust" | "untrust" => crate::claims::commands::run(self.g, self.by, name, self.text),
            "help" | "" => Ok(crate::syntax::help()),
            _ => self.g.plugin_command(self.by, name, self.text).unwrap_or_else(|| {
                let why = format!("Unknown command: {name}");
                let typed = format!("{name} {}", self.text).trim().to_owned();
                let ev = self.g.rare_ok(self.by, Rare::UnknownCommand, |_| Event { screen: typed, list: vec![why.clone()], ..rare::some() });
                Err(ev.and_then(|ev| ev.list.into_iter().next()).unwrap_or(why))
            }),
        }
    }
}

#[cfg(test)]
mod selectors {
    use super::*;

    #[test]
    fn nothing_is_ignored() {
        crate::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.4.1")).unwrap();
        let read = |t: &str| Pick::read(t, [1.0, 2.0, 3.0]);
        let p = read("e[type=!player,distance=..60,limit=3,sort=furthest,x=9]").unwrap();
        assert_eq!((p.far, p.most, p.order, p.from, p.kinds[0].1), (Some((f64::MIN, 60.0)), 3, Order::Furthest, [9.0, 2.0, 3.0], true));
        let p = read("e[scores={a=1..5,b=..3},team=!,x_rotation=..10,type=#skeletons,nbt={Tags:[\"a\"]}]").unwrap();
        assert_eq!((p.scores.len(), p.teams[0].clone(), p.turns[0], p.kinds[0].0.len() > 2, p.contents.len()), (2, (String::new(), true), Some((0.0, 10.0)), true, 1));
        assert_eq!((read("p").unwrap().most, read("a[]").unwrap().most), (1, usize::MAX));
        for bad in ["e[distnce=..5]", "e[distance=five]", "e[distance=9..5]", "e[nbt=5]", "e[scores=3]", "e[advancements={story/root=5}]", "e[type=cows]", "e[limit=0]", "e[type=cow", "x", ""] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
