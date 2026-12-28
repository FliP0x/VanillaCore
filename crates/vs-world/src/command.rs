//! Commands. A small set for playing and testing, written for few characters rather than every option.

use crate::entity::{Entity, Harm, mob, vehicle};
use crate::game::Game;
use crate::geo::dist2;
use crate::item::Stack;
use crate::player::Mode;
use crate::world::Rule;
use crate::pos::{BlockPos, Dir, block_at};
use vs_data::ids::{damage, entity, play_out};
use vs_data::{Dimension, data};
use vs_math::random::RandomSource;
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

mod extra;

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
    kinds: Vec<(u16, bool)>,
    names: Vec<(String, bool)>,
    modes: Vec<(String, bool)>,
    /// An empty one stands for having none.
    tags: Vec<(String, bool)>,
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
        let mut p = Pick { of, from, kinds: Vec::new(), names: Vec::new(), modes: Vec::new(), tags: Vec::new(), far: None, levels: None, size: None, placed: false, order, most };
        if rest.is_empty() {
            return Ok(p);
        }
        let Some(list) = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')) else { return Err(format!("Unknown selector: @{text}")) };
        for part in list.split(',').filter(|p| !p.is_empty()) {
            let (key, value) = part.split_once('=').ok_or(format!("A value is missing: {part}"))?;
            let bad = || format!("Not possible here: {part}");
            let (not, name) = value.strip_prefix('!').map_or((false, value), |v| (true, v));
            let name = name.trim_matches('"');
            let axis = |c: &str| ["x", "y", "z"].iter().position(|a| *a == c);
            match key {
                "type" => p.kinds.push((data().entity_id(name.trim_start_matches("minecraft:")).ok_or(format!("Unknown entity: {name}"))?, not)),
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

    fn fits(&self, e: &Entity) -> bool {
        let right = |list: &[(String, bool)], v: &str| list.iter().all(|(n, not)| (n == v) != *not);
        let within = |r: Option<(f64, f64)>, v: f64| r.is_none_or(|r| (r.0..=r.1).contains(&v));
        let name = || match e.player() {
            Some(p) => p.profile.name.clone(),
            None => e.name.as_ref().map_or_else(|| e.info().name.clone(), crate::log::plain),
        };
        // Like Mojang's, "everything" leaves out what is dying, but not dead players.
        (e.player().is_some() || !matches!(self.of, 'e' | 'n') || !e.is_dead())
            && self.kinds.iter().all(|(k, not)| (e.kind == *k) != *not)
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
}

pub fn run(g: &mut Game, by: Option<i32>, text: &str) {
    let islands = g.island_count();
    let said = text;
    g.unite();
    let mut words: std::collections::VecDeque<&str> = text.split_whitespace().collect();
    let name = words.pop_front().unwrap_or_default().trim_start_matches("minecraft:");
    let rest = text.trim_start().split_once(char::is_whitespace).map_or("", |s| s.1);
    let allowed = by.is_none_or(|b| g.entity(b).and_then(|e| e.player()).is_some_and(|p| p.operator));
    let mut c = Call { g, by, words, text: rest, islands, place: None, realm: None, look: None, eyes: false };
    let mut run = || crate::log::caught(|| c.run(name)).unwrap_or_else(|| Err("Something broke. The log says more".into()));
    let answer = if !allowed && !crate::syntax::OPEN.contains(&name) {
        Err("You may not use this command".into())
    } else if let Some(word) = crate::syntax::beyond(text) {
        Err(format!("Too much for this command: {word}"))
    } else {
        run()
    };
    let (text, red) = match answer {
        Ok(t) => (t, false),
        Err(t) => (t, true),
    };
    // Invites and passwords stay out of the file, and so do whispers.
    let told = match name {
        "accounts" | "invite" | "msg" | "tell" | "w" | "opm" | "p" | "discord" => format!("/{name} ..."),
        _ => format!("/{}: {}", said.trim(), text.replace('\n', " / ")),
    };
    let who = by.and_then(|b| g.entity(b)?.player()).map_or("Console", |p| &p.profile.name);
    crate::note!("{who} used {}{told}", if red { "(refused) " } else { "" });
    if text.is_empty() {
        return;
    }
    match by.and_then(|b| g.home(b).entities.player(b)) {
        Some(p) => p.tell(Compound::new().with("text", text.as_str()).with("color", if red { "red" } else { "white" }).into()),
        None => crate::log::line(crate::log::To::Console, text),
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
                let near = |g: &Game, id: i32| !pick.near_by() || g.islands().any(|w| w.env.dimension == here && w.entities.has(id));
                let mut all: Vec<(i32, f64)> = all
                    .into_iter()
                    .filter_map(|id| self.g.entity(id).filter(|e| pick.fits(e)).map(|e| (id, dist2(e.pos, pick.from))))
                    .filter(|(id, _)| near(self.g, *id))
                    .collect();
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
            None => vec![self.g.find_player(s).ok_or(format!("No player was found: {s}"))?],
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
        match name {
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
                        if e.player().is_some() {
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
                for id in who {
                    let mut left = count;
                    self.g.home(id).with_entity(id, |w, e| {
                        while left > 0 && e.player().is_some() {
                            let n = left.min(one.max_stack());
                            e.give(w, one.with_count(n));
                            left -= n;
                        }
                    });
                }
                Ok(format!("Gave {count} [{name}]"))
            }
            "loot" => {
                self.next("give")?;
                let who = self.next("player")?;
                let who = self.who(who)?;
                self.next("loot")?;
                let table = self.next("table")?.trim_start_matches("minecraft:").to_owned();
                let mut n = 0;
                for id in who {
                    self.g.home(id).with_entity(id, |w, e| {
                        let c = crate::loot::Case { pos: e.block(), ..Default::default() };
                        for s in w.loot(&table, &c).into_iter().filter(|s| !s.is_empty()) {
                            n += 1;
                            e.give(w, s);
                        }
                    });
                }
                Ok(format!("Gave {n} stacks from {table}"))
            }
            "clear" => self.clear(),
            "time" => {
                let how = self.next("set or add")?;
                let s = self.next("time")?;
                let now = self.g.world.env.day_time;
                if how == "query" {
                    return Ok(if s == "day" { format!("The day is {}", now / 24000) } else { format!("The time is {now}") });
                }
                let n = match s {
                    "day" => 1000,
                    "noon" => 6000,
                    "night" => 13000,
                    "midnight" => 18000,
                    _ => ticks(s)?,
                };
                let now = match how {
                    "set" => n,
                    "add" => now + n,
                    _ => return Err("Use set or add".into()),
                };
                self.g.world.env.day_time = now;
                let w = self.g.time_packet();
                self.g.broadcast(w);
                Ok(format!("Set the time to {now}"))
            }
            "weather" => {
                let (rain, thunder) = match self.next("weather")? {
                    "clear" => (false, false),
                    "rain" => (true, false),
                    "thunder" => (true, true),
                    s => return Err(format!("Unknown weather: {s}")),
                };
                let time = self.words.pop_front().map_or(Ok(6000), ticks)?.clamp(1, i32::MAX as i64) as i32;
                let env = &mut self.g.world.env;
                (env.raining, env.thundering) = (rain, thunder);
                self.g.weather = crate::game::Weather { clear: if rain { 0 } else { time }, rain: time, thunder: time };
                Ok("Changed the weather".into())
            }
            "tp" | "teleport" => {
                let first = *self.words.front().ok_or("Missing: position")?;
                let is_pos = |s: &str| s.starts_with('~') || s.parse::<f64>().is_ok();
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
                    let t = self.who(next)?[0];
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
                    world = Dimension::named(d.trim_start_matches("minecraft:")).ok_or(format!("Unknown dimension: {d}"))?;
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
                }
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
                let (p, kind) = all.locate(&kinds, from, 100, false).ok_or(format!("Could not find {name} nearby"))?;
                let far = ((p.x - from.x) as f64).hypot((p.z - from.z) as f64) as i32;
                Ok(format!("The nearest {} is at {} ~ {} ({far} blocks away)", all.all[kind].name, p.x, p.z))
            }
            "setblock" => self.setblock(),
            "fill" => self.fill(),
            "summon" => {
                let s = self.next("entity")?;
                let kind = data().entity_id(s.trim_start_matches("minecraft:")).ok_or(format!("Unknown entity: {s}"))?;
                let at = if self.words.is_empty() { self.at() } else { self.pos(true)? };
                let more = match self.text.find('{') {
                    Some(i) => crate::snbt::parse(&self.text[i..])?.0,
                    None => Compound::new().into(),
                };
                let more = more.as_compound().cloned().unwrap_or_default();
                let w = self.here();
                if data().entities[kind as usize].mob.is_some() {
                    let mut e = mob::make(w, kind, at, 0.0);
                    if more.0.is_empty() {
                        mob::settle(&mut e, w, mob::Why::Other);
                    }
                    crate::snbt::apply(&mut e, &more);
                    mob::enter(e, w);
                } else if s.trim_start_matches("minecraft:") == "item" {
                    let it = more.compound("Item").map(Stack::read_nbt).unwrap_or(Stack::EMPTY);
                    let id = w.drop_item(at, [0.0, 0.2, 0.0], it, 0).ok_or("An item needs {Item:{id:…}}")?;
                    if let Some(e) = w.entities.get_mut(id) {
                        crate::snbt::apply(e, &more);
                    }
                } else if s.ends_with("lightning_bolt") {
                    crate::entity::bolt::lightning(w, at, false);
                } else {
                    let name = s.trim_start_matches("minecraft:");
                    let it = data().item_id(name).map_or(Stack::EMPTY, |i| Stack::new(i, 1));
                    let p = block_at(at);
                    let done = match name {
                        "armor_stand" => {
                            let e = mob::make(w, kind, at, 0.0);
                            w.add_entity(e);
                            true
                        }
                        "tnt" => w.light_tnt(p, None) != 0,
                        "arrow" | "spectral_arrow" | "trident" | "snowball" | "egg" | "ender_pearl" | "splash_potion" | "lingering_potion" => {
                            let mut e = crate::entity::shot::make(w, at, &it, None);
                            crate::snbt::apply(&mut e, &more);
                            w.add_entity(e);
                            true
                        }
                        "end_crystal" => {
                            vehicle::place_crystal(w, at, true);
                            true
                        }
                        "experience_orb" => {
                            w.spawn_experience(at, 1);
                            true
                        }
                        "item_frame" | "glow_item_frame" => vehicle::hang(w, p, Dir::Up, &it) == Some(true),
                        "painting" => Dir::ALL.into_iter().filter(|d| d.is_horizontal()).any(|d| vehicle::hang(w, p, d, &it) == Some(true)),
                        n if n.ends_with("minecart") => vehicle::place_cart(w, at, &it).is_some(),
                        n if n.ends_with("boat") || n.ends_with("raft") => vehicle::summon_boat(w, at, kind) != 0,
                        _ => return Err(format!("{s} cannot be summoned yet")),
                    };
                    if !done {
                        return Err(format!("{s} does not fit there"));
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
                        }
                    });
                }
                Ok(format!("Killed {n}"))
            }
            "difficulty" => {
                const LEVELS: [&str; 4] = ["peaceful", "easy", "normal", "hard"];
                let Some(s) = self.words.pop_front() else {
                    return Ok(format!("The difficulty is {}", LEVELS[self.g.world.env.difficulty.clamp(0, 3) as usize]));
                };
                let n = LEVELS.iter().position(|d| *d == s).ok_or(format!("Unknown difficulty: {s}"))?;
                self.g.world.env.difficulty = n as i32;
                let mut w = Writer::packet(play_out::CHANGE_DIFFICULTY);
                w.varint(n as i32).bool(false);
                self.g.broadcast(w);
                Ok(format!("The difficulty is {s}"))
            }
            "effect" => {
                let how = self.next("give or clear")?;
                let s = self.next("target")?;
                let who = self.who(s)?;
                if how == "clear" && let Some(name) = self.words.pop_front() {
                    let kind = vs_data::ids::EFFECT_NAMES.iter().position(|n| *n == name.trim_start_matches("minecraft:"));
                    let kind = kind.ok_or(format!("Unknown effect: {name}"))? as u8;
                    let n = who.iter().filter(|id| self.g.home(**id).with_entity(**id, |_, e| e.remove_effect(kind)) == Some(true)).count();
                    return if n == 0 { Err("No target has that effect".into()) } else { Ok(format!("Removed {name} from {n}")) };
                }
                if how == "clear" {
                    who.iter().for_each(|id| _ = self.g.home(*id).with_entity(*id, |_, e| e.clear_effects()));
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
                who.iter().for_each(|id| _ = self.g.home(*id).with_entity(*id, |w, e| e.add_effect(w, kind as u8, time, level)));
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
                if n == 0 { Err("Nothing changed".into()) } else { Ok(format!("{} {n} advancements", if give { "Granted" } else { "Revoked" })) }
            }
            "enchant" => {
                let s = self.next("target")?;
                let who = self.who(s)?;
                let id = self.entry("enchantment", "enchantment")?;
                let level: i32 = if self.words.is_empty() { 1 } else { self.number("level")? };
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
                    return Ok(if self.words.front() == Some(&"levels") { format!("{} levels", p.xp_level) } else { format!("{} points", p.points()) });
                }
                let n: i32 = self.number("amount")?;
                let levels = self.words.pop_front() == Some("levels");
                for id in who {
                    self.g.home(id).with_entity(id, |w, e| {
                        if e.player().is_some() {
                            if levels { e.add_levels(w, n) } else { e.add_experience(w, n) }
                        }
                    });
                }
                Ok(format!("Gave {n} experience"))
            }
            "gamerule" => {
                let name = self.next("rule")?.trim_start_matches("minecraft:");
                let rule = self.g.world.env.rules.named(name).ok_or(format!("Unknown rule: {name}"))?;
                let Some(v) = self.words.pop_front() else {
                    return Ok(match rule {
                        Rule::Flag(f) => format!("{name} is {f}"),
                        Rule::Number(n) => format!("{name} is {n}"),
                    });
                };
                match rule {
                    Rule::Flag(f) => *f = v.parse().map_err(|_| "Use true or false")?,
                    Rule::Number(n) => *n = v.parse().map_err(|_| format!("Not a number: {v}"))?,
                }
                let w = self.g.time_packet();
                self.g.broadcast(w);
                let kind = match name {
                    "immediate_respawn" => Some(11),
                    "limited_crafting" => Some(12),
                    _ => None,
                };
                if let Some(k) = kind {
                    self.g.broadcast(crate::game::game_event(k, (v == "true") as i32 as f32));
                }
                Ok(format!("{name} is now {v}"))
            }
            "damage" => {
                let who = self.next("target")?;
                let who = self.who(who)?[0];
                let n: f32 = self.number("amount")?;
                let hurt = self.g.home(who).with_entity(who, |w, e| e.hurt(w, crate::entity::Harm::plain(damage::GENERIC), n));
                if hurt == Some(true) { Ok(format!("Applied {n} damage")) } else { Err("The target cannot be hurt that way".into()) }
            }
            "msg" | "tell" | "w" => {
                let who = self.next("player")?;
                let to = self.who(who)?;
                let text = self.words.iter().copied().collect::<Vec<_>>().join(" ");
                let name = |g: &Game, id: Option<i32>| id.and_then(|b| g.entity(b)?.player()).map_or("Server".to_owned(), |p| p.profile.name.clone());
                let me = name(self.g, self.by);
                let line = |key: &str, who: &str| -> Nbt {
                    let with = vec![Nbt::from(who), Nbt::from(text.as_str())];
                    Compound::new().with("translate", key).with("with", with).with("color", "gray").with("italic", true).into()
                };
                for id in to {
                    let them = name(self.g, Some(id));
                    if let Some(p) = self.g.home(id).entities.player(id) {
                        p.tell(line("commands.message.display.incoming", &me));
                    }
                    match self.by.and_then(|b| self.g.home(b).entities.player(b)) {
                        Some(p) => p.tell(line("commands.message.display.outgoing", &them)),
                        None => crate::log::line(crate::log::To::Console, format!("to {them}: {text}")),
                    }
                }
                Ok(String::new())
            }
            "me" => {
                let who = self.by.and_then(|b| self.g.home(b).entities.player(b)).map_or("Server".to_owned(), |p| p.profile.name.clone());
                let with = vec![Nbt::from(who.as_str()), Nbt::from(self.text)];
                self.g.announce(Compound::new().with("translate", "chat.type.emote").with("with", with).into());
                Ok(String::new())
            }
            "spawnpoint" => {
                let who = self.who_or_me()?;
                let p = if self.words.is_empty() { block_at(self.at()) } else { self.block_pos()? };
                let world = self.world();
                for id in who {
                    if let Some(x) = self.g.home(id).entities.player(id) {
                        x.respawn = Some(crate::player::Home { world, at: p, yaw: 0.0, forced: true });
                    }
                }
                Ok(format!("Set the spawn point to {} {} {}", p.x, p.y, p.z))
            }
            "setworldspawn" => {
                let p = if self.words.is_empty() { block_at(self.at()) } else { self.block_pos()? };
                if self.world() != Dimension::Overworld {
                    return Err("The world spawn has to be in the Overworld".into());
                }
                self.g.world.env.spawn = p;
                self.g.broadcast(crate::game::spawn_packet(p));
                Ok(format!("Set the world spawn to {} {} {}", p.x, p.y, p.z))
            }
            "say" => {
                let who = self.by.and_then(|b| self.g.home(b).entities.player(b)).map_or("Server".to_owned(), |p| p.profile.name.clone());
                let with = vec![Nbt::from(who.as_str()), Nbt::from(self.text)];
                self.g.announce(Compound::new().with("translate", "chat.type.announcement").with("with", with).into());
                Ok(String::new())
            }
            "tick" if self.words.front() == Some(&"sprint") => {
                self.words.pop_front();
                let s = self.next("time")?;
                let n = if s == "stop" { 0 } else { ticks(s)? };
                self.g.sprint = n.clamp(0, i32::MAX as i64) as i32;
                Ok(format!("Running {} ticks as fast as possible", self.g.sprint))
            }
            "tick" => {
                let mut t: Vec<f32> = self.g.times.iter().copied().collect();
                if t.is_empty() {
                    return Ok("No ticks yet".into());
                }
                t.sort_by(f32::total_cmp);
                let at = |p: usize| t[(t.len() * p / 100).min(t.len() - 1)];
                let mean = t.iter().sum::<f32>() / t.len() as f32;
                Ok(format!("Average time per tick: {mean:.2}ms (Target: 50.00ms). Percentiles: P50: {:.2}ms P95: {:.2}ms P99: {:.2}ms, sample: {}, islands: {}", at(50), at(95), at(99), t.len(), self.islands))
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
                s.set(key, self.next("value")?)?;
                self.g.change_settings(s)
            }
            "attribute" => self.attribute(),
            "clone" => self.clone_blocks(),
            "data" => self.data_get(),
            "execute" => self.execute(),
            "item" => self.item_command(),
            "place" => self.place(),
            "playsound" => self.playsound(),
            "random" => self.random(),
            "recipe" => self.recipe(),
            "ride" => self.ride(),
            "rotate" => self.rotate(),
            "spreadplayers" => self.spreadplayers(),
            "stopsound" => self.stopsound(),
            "tag" => self.tag(),
            "tellraw" => self.tellraw(),
            "title" => self.title(),
            "version" => Ok(concat!("Voxspire ", env!("CARGO_PKG_VERSION"), " for Minecraft 26.3").to_string()),
            "seed" => Ok(format!("Seed: {}", self.g.world.env.seed)),
            "list" => {
                let names: Vec<_> = self.g.everybody().iter().filter_map(|p| Some(self.g.entity(*p)?.player()?.profile.name.as_str())).collect();
                Ok(format!("{} players online: {}", names.len(), names.join(", ")))
            }
            "accounts" | "invite" => {
                let list = self.g.accounts.clone().ok_or("Anybody may join this server. Start it with --accounts true to change that")?;
                let r = if name == "invite" { list.invite(self.text)? } else { list.command(self.text)? };
                if let Some(line) = r.copy {
                    match self.by.and_then(|b| self.g.home(b).entities.player(b)) {
                        Some(p) => {
                            p.tell(Compound::new().with("text", r.text).into());
                            p.tell(copyable(&line));
                        }
                        None => crate::log::line(crate::log::To::Console, format!("{}\n\n{line}\n", r.text)),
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
            _ => Err(format!("Unknown command: {name}")),
        }
    }
}

#[cfg(test)]
mod selectors {
    use super::*;

    #[test]
    fn nothing_is_ignored() {
        crate::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/26.3")).unwrap();
        let read = |t: &str| Pick::read(t, [1.0, 2.0, 3.0]);
        let p = read("e[type=!player,distance=..60,limit=3,sort=furthest,x=9]").unwrap();
        assert_eq!((p.far, p.most, p.order, p.from, p.kinds[0].1), (Some((f64::MIN, 60.0)), 3, Order::Furthest, [9.0, 2.0, 3.0], true));
        assert_eq!((read("p").unwrap().most, read("a[]").unwrap().most), (1, usize::MAX));
        for bad in ["e[distnce=..5]", "e[distance=five]", "e[distance=9..5]", "e[nbt={}]", "e[type=cows]", "e[limit=0]", "e[type=cow", "x", ""] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
