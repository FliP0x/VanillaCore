//! What plugins may see and do in the world.
//!
//! Whatever a plugin changes is collected first and only becomes true once it has finished. What happens on an island
//! is told to plugins right there, on its own thread. If one of them needs more than that island, or changes data of
//! the whole server, it is stopped, and called again after the tick with everything in one piece.

use crate::entity::Entity;
use crate::game::Game;
use crate::inventory::Inventory;
use crate::item::Stack;
use crate::people;
use crate::pos::{BlockPos, ChunkPos, PosExt};
use crate::world::{Shout, To, World};
use rustc_hash::FxHashSet;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use vs_data::ids::play_out;
use vs_data::{Dimension, State, data};
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Writer};
use vs_plugin::kit::wire::Wire;
use vs_plugin::kit::{Answer, Ask, Being, Block, Call, Command, Done, Event, Found, Item, On, Owner, Player, Spot, Usage, What};
use vs_plugin::{Fail, Host, Plugin, Stop};

/// Data of the whole server.
pub const FILE: &str = "vs_plugins.dat";
const LONGEST_NAME: usize = 200;
const MOST_DATA: usize = 1 << 20;

/// What one plugin keeps for one owner.
pub type Kept = BTreeMap<String, Arc<[u8]>>;
/// By plugin. Data of plugins that are not there any more stays, as they may come back.
pub type Store = BTreeMap<String, Arc<Kept>>;

/// All plugins.
pub struct Hub {
    all: Vec<Plugin>,
    /// Who listens to what.
    ears: [Vec<usize>; On::ALL.len()],
    /// Events for which a plugin has needed more than an island.
    wide: Vec<[AtomicBool; On::ALL.len()]>,
}

impl Default for Hub {
    fn default() -> Self {
        Self { all: Vec::new(), ears: std::array::from_fn(|_| Vec::new()), wide: Vec::new() }
    }
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} plugins", self.all.len())
    }
}

/// What has to wait until everything is in one piece.
pub enum Waiting {
    /// An event for a plugin that needs more than one island.
    Event(usize, Event),
    Run(String),
    Send(u128, people::Spot, String, bool),
    Menu(u128, String, Nbt, Vec<Stack>, bool),
    /// Something a plugin made for Paper wanted while there was only an island.
    Ask(String, Ask),
    Close(u128),
    Timer(Timer),
}

/// A plugin wants to be called again.
pub struct Timer {
    plugin: String,
    at: i64,
    who: Option<u128>,
    name: String,
}

fn good(name: &str) -> bool {
    !name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

impl Hub {
    /// Opens every plugin in a folder. One that is no good is left out, and the log says why.
    pub fn open(folder: &Path, server: &Compound) -> Self {
        let mut files: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().filter_map(|f| Some(f.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "wasm")).collect();
        files.sort();
        let mut h = Self::default();
        if files.is_empty() {
            h.java(folder, server);
            return h;
        }
        let engine = match vs_plugin::Engine::new() {
            Ok(e) => e,
            Err(e) => {
                crate::warning!("plugins cannot run here: {e}");
                h.java(folder, server);
                return h;
            }
        };
        for f in files {
            let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
            match engine.open(&f).and_then(|p| h.add(p)) {
                Ok(t) => {
                    crate::say!("plugin {t}");
                    if h.all.last().is_some_and(|p| p.about.on.contains(&(On::Other as u8))) {
                        crate::rare::want_all();
                    }
                }
                Err(e) => crate::warning!("the plugin {name} is left out: {e}"),
            }
        }
        h.java(folder, server);
        h
    }

    /// Asks Java for the ground of a chunk, from any thread.
    pub(crate) fn make(&self, d: &[u8]) -> Result<Vec<u8>, String> {
        self.all.iter().find(|p| p.remembers()).ok_or("there is no Java")?.make(d)
    }

    /// Plugins made for Paper. They need a folder with our Java part and what it uses.
    fn java(&mut self, folder: &Path, server: &Compound) {
        let some = std::fs::read_dir(folder).is_ok_and(|d| d.flatten().any(|f| f.path().extension().is_some_and(|e| e == "jar")));
        // Whoever could not get it has already said why.
        let Some(light) = vs_plugin::java().filter(|_| some) else { return };
        let start = std::time::Instant::now();
        // What is known to go wrong is worth a word before somebody looks for it. That takes a second for many of them.
        let place = folder.to_owned();
        std::thread::spawn(move || {
            let all = vs_plugin::check::folder(&place, GAME);
            all.iter().filter(|r| !r.runs() || r.part.is_some()).for_each(|r| crate::warning!("{}", r.text()));
            crate::say!("{}. \"plugins check\" says more", sum(&all));
        });
        match Plugin::java(&light, folder, crate::paper::tables(server.clone())) {
            Err(e) => crate::warning!("plugins made for Paper are left out: {e}"),
            Ok(mut p) => {
                // It says later which it has.
                p.about.commands.clear();
                // Nor which events it waits for: `Plugin::hears` knows.
                p.about.on = (0..On::ALL.len() as u8).collect();
                match self.add(p) {
                    Ok(t) => crate::say!("plugin {t} (Java was ready after {:.2} s)", start.elapsed().as_secs_f32()),
                    Err(e) => crate::warning!("plugins made for Paper are left out: {e}"),
                }
            }
        }
    }

    fn add(&mut self, p: Plugin) -> Result<String, String> {
        let a = &p.about;
        if !good(&a.name) {
            return Err("its name may only have small letters, digits, - and _".into());
        }
        if self.all.iter().any(|o| o.about.name == a.name) {
            return Err(format!("there is another one called {}", a.name));
        }
        if a.on.iter().any(|i| *i as usize >= On::ALL.len()) {
            return Err("it listens to something that this server does not have".into());
        }
        for u in &a.commands {
            crate::syntax::check(&u.line)?;
            let name = first(&u.line);
            if crate::syntax::known(name) || self.command(name).is_some() {
                return Err(format!("there is a command /{name} already"));
            }
        }
        let n = self.all.len();
        a.on.iter().for_each(|i| self.ears[*i as usize].push(n));
        self.ears.iter_mut().for_each(Vec::dedup);
        let said = format!("{} {}: {}", a.name, a.version, a.text);
        let all = p.remembers();
        self.all.push(p);
        self.wide.push(std::array::from_fn(|_| AtomicBool::new(all)));
        Ok(said)
    }

    /// Lines for the grammar of commands, and whether everybody may use them.
    pub fn commands(&self) -> Vec<(String, bool)> {
        self.all.iter().flat_map(|p| p.commands().iter().map(|u| (u.line.clone(), u.everybody)).collect::<Vec<_>>()).collect()
    }

    /// Who wants to know of this.
    fn for_event(&self, on: On) -> impl Iterator<Item = &usize> {
        self.ears[on as usize].iter().filter(move |i| self.all[**i].hears(on))
    }

    /// Whether a plugin made for Paper has a command, which then goes before one of the server.
    pub(crate) fn replaces(&self, name: &str) -> bool {
        self.command(name).is_some_and(|i| self.all[i].remembers())
    }

    fn command(&self, name: &str) -> Option<usize> {
        // `essentials:home`
        let bare = name.split_once(':').map_or(name, |n| n.1);
        self.all.iter().position(|p| p.commands().iter().any(|u| u.name() == name || p.remembers() && u.name() == bare))
    }

    fn list(&self) -> String {
        let one = |p: &Plugin| {
            let (n, t) = p.cost();
            let each = if n == 0 { String::new() } else { format!(", {:.1} us each", t.as_secs_f64() * 1e6 / n as f64) };
            let off = p.parts_off();
            let off = if off.is_empty() { String::new() } else { format!(" (OFF, because it broke too often: {})", off.join(", ")) };
            format!("{} {}{off}: {} ({n} calls{each})", p.about.name, p.about.version, p.about.text)
        };
        if self.all.is_empty() { "There are no plugins. They go into the folder \"plugins\" beside the world".into() } else { self.all.iter().map(one).collect::<Vec<_>>().join("\n") }
    }
}

/// Which Minecraft plugins have to be made for.
const GAME: &str = "26.4.1";

fn sum(all: &[vs_plugin::check::Report]) -> String {
    let (good, some, none) = (all.iter().filter(|r| r.fine()).count(), all.iter().filter(|r| r.runs() && !r.fine()).count(), all.iter().filter(|r| !r.runs()).count());
    let part = |n: usize, t: &str| if n == 0 { String::new() } else { format!(", {n} {t}") };
    format!("{} plugins made for Paper: {good} should work{}{}", all.len(), part(some, "should run, but not everything in them"), part(none, "cannot run"))
}

fn first(line: &str) -> &str {
    line.split(' ').next().unwrap_or_default().trim_end_matches('*')
}

// ---- saving ----

fn save_kept(k: &Kept) -> Nbt {
    let mut c = Compound::new();
    k.iter().for_each(|(k, v)| c.set(k, Nbt::ByteArray(v.iter().map(|b| *b as i8).collect())));
    c.into()
}

pub fn save(s: &Store) -> Compound {
    let mut c = Compound::new();
    s.iter().filter(|p| !p.1.is_empty()).for_each(|(n, k)| c.set(n, save_kept(k)));
    c
}

pub fn load(c: &Compound) -> Store {
    let kept = |n: &Nbt| {
        let one = |(k, v): &(String, Nbt)| match v {
            Nbt::ByteArray(b) => Some((k.clone(), b.iter().map(|b| *b as u8).collect())),
            _ => None,
        };
        Some(Arc::new(n.as_compound()?.0.iter().filter_map(one).collect::<Kept>()))
    };
    c.0.iter().filter_map(|(n, k)| Some((n.clone(), kept(k)?))).collect()
}

// ---- items ----

fn item(s: &Stack) -> Item {
    let mut w = Writer::new();
    Nbt::from(s.nbt()).write_file(&mut w);
    Item { name: s.info().name.clone(), count: s.count, data: w.0.to_vec() }
}

pub(crate) fn stack(data: &[u8]) -> Option<Stack> {
    let Ok(Nbt::Compound(c)) = Nbt::read_file(&mut Reader::new(data)) else { return None };
    Some(Stack::read_nbt(&c)).filter(|s| !s.is_empty() && s.count <= s.max_stack())
}

// ---- one call ----

pub(crate) fn person(e: &Entity) -> Option<Player> {
    let p = e.player()?;
    Some(Player { id: p.profile.uuid, name: p.profile.name.clone(), operator: p.operator })
}

/// How much of the world is there.
enum Reach<'a> {
    Whole(&'a mut Game),
    /// With whoever is acting right now and so is not among the others.
    Island(&'a mut World, Option<&'a mut Entity>),
}

/// The lists of people as they were a moment ago, for plugins that ask while the parts of the world are ticking.
static LISTS: std::sync::Mutex<std::collections::BTreeMap<&str, Vec<vs_plugin::kit::Listed>>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// What a plugin wants to have done.
#[derive(Default)]
struct Work {
    /// Changed data by owner. Nothing for an owner means the server, and nothing for a value that it goes.
    data: BTreeMap<Option<u128>, BTreeMap<String, Option<Arc<[u8]>>>>,
    bags: BTreeMap<u128, Inventory>,
    said: Vec<Said>,
}

enum Said {
    Tell(u128, String),
    Hint(u128, String),
    Packet(u128, String, Vec<u8>),
    All(String),
    Later(Waiting),
}

struct Desk<'a> {
    reach: Reach<'a>,
    plugin: &'a str,
    /// One made for Paper, which keeps things in mind and so may change them at once.
    java: Option<&'a Plugin>,
    work: Work,
}

/// What a plugin says about somebody new, with where they look.
fn turned(to: &vs_plugin::kit::Spot, more: &[u8]) -> Compound {
    let mut more = crate::paper::unpack(more);
    if more.0.is_empty() && (to.yaw != 0.0 || to.pitch != 0.0) {
        more.set("Rotation", vec![Nbt::Float(to.yaw as f32), Nbt::Float(to.pitch as f32)]);
    }
    more
}

/// Puts somebody on something, if both are right here.
fn seated(w: &mut World, mut acting: Option<&mut Entity>, who: u128, on: u128) -> Option<bool> {
    let here = |w: &World, a: &Option<&mut Entity>, u: u128| a.as_ref().is_some_and(|e| e.uuid == u) || w.entities.by_uuid(u).is_some_and(|i| w.entities.get(i).is_some());
    if !here(w, &acting, who) || !here(w, &acting, on) {
        return None;
    }
    let mut below = Some(on);
    while let Some(u) = below {
        if u == who {
            return Some(false);
        }
        let e = acting.as_deref().filter(|e| e.uuid == u).or_else(|| w.entities.get(w.entities.by_uuid(u)?));
        below = e.and_then(|e| w.entities.get(e.vehicle?)).map(|e| e.uuid);
    }
    let take = |w: &mut World, u: u128| w.entities.by_uuid(u).and_then(|i| w.entities.take(i));
    let (mut rider, mut v) = (take(w, who), take(w, on));
    let pair = match (rider.as_deref_mut(), v.as_deref_mut(), acting.as_deref_mut()) {
        (Some(r), Some(v), _) | (Some(r), None, Some(v)) | (None, Some(v), Some(r)) => Some((r, v)),
        _ => None,
    };
    let done = pair.is_some_and(|(r, v)| {
        r.boarding = 0;
        w.mount(r, v)
    });
    for e in [v, rider].into_iter().flatten() {
        w.entities.put(e);
    }
    Some(done)
}

thread_local! {
    /// A plugin is being asked on this part of the world right now, and cannot be asked about what it does meanwhile.
    static ASKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn wrong<T>(t: &str) -> Result<T, Stop> {
    Err(Stop::Wrong(t.into()))
}

impl Reach<'_> {
    /// Does something with a creature that is right here, in the part of the world that is asking. Not with players.
    fn creature<R>(&mut self, who: u128, f: impl FnOnce(&mut World, &mut Entity) -> R) -> Option<R> {
        let Reach::Island(w, acting) = self else { return None };
        if let Some(e) = acting.as_deref_mut().filter(|e| e.uuid == who) {
            return e.player().is_none().then(|| f(w, e));
        }
        if let Some(i) = w.lent.iter().position(|e| e.uuid == who) {
            // It lies in the same place again afterwards.
            let mut e = w.lent.remove(i);
            let done = e.player().is_none().then(|| f(w, &mut e));
            w.lent.insert(i, e);
            return done;
        }
        let id = w.entities.by_uuid(who)?;
        w.entities.get(id).filter(|e| e.player().is_none())?;
        w.with_entity(id, f)
    }

    /// Looks at somebody or something, with the world around it.
    fn being<R>(&self, who: u128, f: impl FnOnce(&World, &Entity) -> R) -> Result<Option<R>, Stop> {
        match self {
            Reach::Whole(g) => Ok(g.islands().find_map(|w| Some((w, w.entities.get(w.entities.by_uuid(who)?)?))).map(|(w, e)| f(w, e))),
            Reach::Island(w, Some(e)) if e.uuid == who => Ok(Some(f(w, e))),
            Reach::Island(w, _) => match w.whoever_is(who) {
                Some(e) => Ok(Some(f(w, e))),
                None => Err(Stop::Later),
            },
        }
    }

    /// The world with a certain block, if it is loaded.
    fn at<R>(&self, world: &str, p: BlockPos, f: impl FnOnce(&World) -> R) -> Result<Option<R>, Stop> {
        let Some(d) = Dimension::named(world) else { return wrong("it asked for a world that does not exist") };
        match self {
            Reach::Island(w, _) if w.env.dimension == d && w.chunks.contains_key(&p.chunk()) => Ok(Some(f(w))),
            Reach::Island(..) => Err(Stop::Later),
            Reach::Whole(g) => Ok(g.islands().find(|w| w.env.dimension == d && w.chunks.contains_key(&p.chunk())).map(f)),
        }
    }

    fn player(&self, who: u128) -> Result<&Entity, Stop> {
        match self {
            Reach::Whole(g) => {
                let all = g.islands().flat_map(|w| w.entities.players.iter().filter_map(|p| w.entities.get(*p)));
                all.into_iter().find(|e| e.uuid == who).ok_or(Stop::Wrong("it asked for a player who is not here".into()))
            }
            Reach::Island(_, Some(e)) if e.uuid == who && e.player().is_some() => Ok(e),
            Reach::Island(w, _) => w.whoever_is(who).filter(|e| e.player().is_some()).ok_or(Stop::Later),
        }
    }

    fn with(&mut self, who: u128, f: impl FnOnce(&mut Entity)) {
        match self {
            Reach::Island(_, Some(e)) if e.uuid == who => f(e),
            Reach::Island(w, _) => {
                if let Some(e) = w.lent.iter_mut().find(|e| e.uuid == who) {
                    return f(e);
                }
                let id = w.entities.players.iter().copied().find(|p| w.entities.get(*p).is_some_and(|e| e.uuid == who));
                if let Some(e) = id.and_then(|i| w.entities.get_mut(i)) {
                    f(e);
                }
            }
            Reach::Whole(g) => {
                let id = g.everybody().into_iter().find(|i| g.entity(*i).is_some_and(|e| e.uuid == who));
                if let Some(e) = id.and_then(|i| g.home(i).entities.get_mut(i)) {
                    f(e);
                }
            }
        }
    }
}

impl Desk<'_> {
    /// What is kept already, without what this call has changed.
    fn kept(&self, o: Option<u128>) -> Result<Option<&Kept>, Stop> {
        let all = match (o, &self.reach) {
            (Some(who), r) => &r.player(who)?.player().ok_or(Stop::Later)?.plugins,
            (None, Reach::Whole(g)) => &g.plugin_data,
            (None, Reach::Island(w, _)) => &w.env.plugin_data,
        };
        Ok(all.get(self.plugin).map(|k| &**k))
    }

    fn bag(&mut self, who: u128) -> Result<&mut Inventory, Stop> {
        if !self.work.bags.contains_key(&who) {
            let e = self.reach.player(who)?;
            let Some(p) = e.player() else { return Err(Stop::Later) };
            self.work.bags.insert(who, p.inv.clone());
        }
        self.work.bags.get_mut(&who).ok_or(Stop::Later)
    }

    /// Makes everything true.
    fn finish(&mut self) {
        let Work { data, bags, said } = std::mem::take(&mut self.work);
        let (reach, plugin) = (&mut self.reach, self.plugin);
        let change = |s: &mut Store, new: BTreeMap<String, Option<Arc<[u8]>>>| {
            let k = Arc::make_mut(s.entry(plugin.to_owned()).or_default());
            for (n, v) in new {
                match v {
                    Some(v) => _ = k.insert(n, v),
                    None => _ = k.remove(&n),
                }
            }
        };
        if let Reach::Whole(g) = reach {
            let touched: FxHashSet<u128> = data.keys().flatten().chain(bags.keys()).copied().collect();
            let server = data.contains_key(&None);
            // Saved one without the other, something could be there twice after a crash.
            if server || touched.len() > 1 {
                g.tied.extend(touched);
            }
            g.plugins_unsaved |= server;
            g.plugins_changed |= server;
        }
        for (o, new) in data {
            match (o, &mut *reach) {
                (Some(who), r) => r.with(who, |e| change(&mut e.p().plugins, new)),
                (None, Reach::Whole(g)) => change(&mut g.plugin_data, new),
                (None, Reach::Island(..)) => {}
            }
        }
        for (who, bag) in bags {
            // Whoever is dead has dropped everything, and gets nothing until they are back.
            reach.with(who, |e| if !e.is_dead() { e.p().inv.slots = bag.slots });
        }
        for s in said {
            match (s, &mut *reach) {
                (Said::Tell(who, t), r) => r.with(who, |e| e.p().tell(Compound::new().with("text", t.as_str()).into())),
                (Said::All(t), Reach::Whole(g)) => g.announce(Compound::new().with("text", t.as_str()).into()),
                (Said::All(t), Reach::Island(w, _)) => {
                    let mut p = Writer::packet(play_out::SYSTEM_CHAT);
                    Nbt::from(Compound::new().with("text", t.as_str())).write(&mut p);
                    p.bool(false);
                    w.shouts.push(Shout { to: To::All, packet: p });
                }
                (Said::Hint(who, t), r) => r.with(who, |e| e.p().hint(Compound::new().with("text", t.as_str()).into())),
                (Said::Packet(who, channel, data), r) => r.with(who, |e| {
                    let mut p = Writer::packet(vs_data::ids::play_out::CUSTOM_PAYLOAD);
                    p.str(&channel);
                    p.0.extend_from_slice(&data);
                    e.p().send(&p);
                }),
                (Said::Later(l), Reach::Whole(g)) => g.world.for_plugins.push(l),
                (Said::Later(l), Reach::Island(w, _)) => w.for_plugins.push(l),
            }
        }
    }
}

fn owner(o: Owner) -> Option<u128> {
    match o {
        Owner::Server => None,
        Owner::Player(p) => Some(p),
    }
}

impl Desk<'_> {
    /// Paper loads what a plugin touches, however long that takes, and so plugins count on it.
    fn fetch(&mut self, a: &Ask) {
        let (Some(_), Reach::Whole(g)) = (self.java, &mut self.reach) else { return };
        let one = |world: &String, x: i32, z: i32| Some((world.clone(), [x, z, x, z]));
        let place = match a {
            Ask::See(What::Block(w, x, _, z)) | Ask::Change(What::Block(w, x, _, z), _) | Ask::SetItem(What::Block(w, x, _, z), ..) | Ask::BlockAt(w, x, _, z) => one(w, *x, *z),
            Ask::Put(b, _) => one(&b.world, b.x, b.z),
            Ask::Spawn(_, to, _) => one(&to.world, to.x.floor() as i32, to.z.floor() as i32),
            Ask::Blocks(a) => Some((a.world.clone(), [a.x, a.z, a.to_x, a.to_z])),
            Ask::More(what, data) if matches!(what.as_str(), "biome" | "drops" | "break") => {
                let c = crate::paper::unpack(data);
                let n = |k: &str| c.int(k).unwrap_or(0) as i32;
                c.str("world").map(|w| (w.to_owned(), [n("x"), n("z"), n("x"), n("z")]))
            }
            _ => None,
        };
        let Some((world, [x, z, to_x, to_z])) = place else { return };
        let Some(d) = Dimension::named(&world) else { return };
        let (a, b) = (BlockPos::new(x.min(to_x), 0, z.min(to_z)).chunk(), BlockPos::new(x.max(to_x), 0, z.max(to_z)).chunk());
        // As far as the world goes, and no more at once than a plugin gets to see.
        if [a.x, a.z, b.x, b.z].iter().any(|v| v.abs() > 1_875_000) || (b.x - a.x + 1) as i64 * (b.z - a.z + 1) as i64 > 1024 {
            return;
        }
        for c in (a.x..=b.x).flat_map(|x| (a.z..=b.z).map(move |z| ChunkPos::new(x, z))) {
            if g.home_of(d, c).is_none() {
                g.fetch(d, c);
            }
        }
    }

    /// What only plugins made for Paper may ask for.
    fn at_once(&mut self, a: Ask) -> Result<Vec<u8>, Stop> {
        let Some(java) = self.java else { return wrong("only plugins made for Paper can ask for this") };
        // The bags of players can be changed anywhere.
        if let Ask::SetItem(What::Being(who), n, it) = &a
            && self.reach.player(*who).is_ok()
        {
            let s = it.as_ref().and_then(|i| stack(&i.data)).unwrap_or(Stack::EMPTY);
            let Some(slot) = self.bag(*who)?.slots.get_mut(*n as usize) else { return wrong("a player has no such slot") };
            *slot = s;
            return Ok(().packed());
        }
        if let Ask::Show(who, data) = a {
            self.finish();
            self.reach.player(who)?;
            self.reach.with(who, |e| e.p().send(&Writer(data)));
            return Ok(().packed());
        }
        // Creatures right here change at once, so that a plugin finds them as it has made them.
        match &a {
            Ask::Change(What::Being(who), data) => {
                let c = crate::paper::unpack(data);
                let looks = c.get("BlockState").is_some();
                let done = self.reach.creature(*who, |w, e| {
                    crate::paper::change_being(e, w, &c);
                    e.id
                });
                if let (Some(id), Reach::Island(w, _)) = (done, &mut self.reach) {
                    if looks {
                        w.show_again(id);
                    }
                    return Ok(true.packed());
                }
            }
            Ask::SetItem(what @ (What::Being(who) | What::Ender(who)), n, it) => {
                let s = it.as_ref().and_then(|i| stack(&i.data)).unwrap_or(Stack::EMPTY);
                let n = (*n).max(0) as usize;
                let done = self.reach.creature(*who, |_, e| match what {
                    What::Ender(_) => crate::orders::pocket(e, n).into_iter().for_each(|to| *to = s.clone()),
                    _ => _ = crate::paper::wear(e, n, s),
                });
                if done.is_some() {
                    return Ok(().packed());
                }
            }
            Ask::More(what, data) if what == "mount" => {
                let c = crate::paper::unpack(data);
                let id = |k: &str| c.get(k).and_then(crate::claims::read_uuid).unwrap_or(0);
                if let Reach::Island(w, acting) = &mut self.reach
                    && let Some(done) = seated(w, acting.as_deref_mut(), id("who"), id("on"))
                {
                    return Ok(crate::paper::pack(Compound::new().with("done", done)).packed());
                }
            }
            Ask::Spawn(kind, to, more) => {
                if let (Some((d, at)), Reach::Island(w, _)) = (place(to), &mut self.reach)
                    && w.env.dimension == d
                    && w.chunks.contains_key(&crate::pos::block_at(at).chunk())
                {
                    return Ok(crate::paper::spawn_in(w, kind, at, &turned(to, more)).packed());
                }
            }
            _ => {}
        }
        if let Reach::Island(..) = self.reach {
            // Nothing can be said about how it goes, so it is taken to go well.
            let answer = match &a {
                Ask::More(what, data) if crate::paper::QUESTIONS.contains(&what.as_str()) => {
                    let Reach::Island(w, e) = &mut self.reach else { return Err(Stop::Later) };
                    let c = crate::paper::answer(w, e.as_deref_mut(), what, &crate::paper::unpack(data)).map_err(Stop::Wrong)?;
                    return Ok(crate::paper::pack(c).packed());
                }
                Ask::Stat(who, kind, name, false, _) => {
                    let Some(s) = crate::stats::Stat::named(&format!("{kind}:{name}")) else { return wrong("there is nothing like that to count") };
                    return Ok(self.reach.player(*who).ok().and_then(Entity::player).map_or(0, |p| p.counts.value(s)).packed());
                }
                Ask::People(what) => return Ok(LISTS.lock().unwrap_or_else(|e| e.into_inner()).get(what.as_str()).cloned().unwrap_or_default().packed()),
                Ask::Have(world, x, z) => {
                    let Reach::Island(w, _) = &self.reach else { return Err(Stop::Later) };
                    return Ok((Dimension::named(world) == Some(w.env.dimension) && w.chunks.contains_key(&ChunkPos::new(*x, *z))).packed());
                }
                Ask::Look(..) => true.packed(),
                Ask::Stat(.., n) => n.packed(),
                Ask::More(..) => crate::paper::pack(Compound::new()).packed(),
                Ask::Do(..) => Done { well: true, text: String::new() }.packed(),
                Ask::Spawn(..) => None::<u128>.packed(),
                Ask::Change(..) | Ask::Put(..) => true.packed(),
                _ => ().packed(),
            };
            self.work.said.push(Said::Later(Waiting::Ask(self.plugin.into(), a)));
            return Ok(answer);
        }
        // What has been collected comes first.
        self.finish();
        let Reach::Whole(g) = &mut self.reach else { return Err(Stop::Later) };
        let find = |g: &Game, who: u128| g.islands().find_map(|w| w.entities.by_uuid(who));
        Ok(match a {
            Ask::Do(who, line, quiet) => {
                let by = match who {
                    Some(who) => Some(find(g, who).ok_or(Stop::Wrong("it wanted a command from somebody who is not here".into()))?),
                    None => None,
                };
                let (well, text) = if quiet { crate::command::quietly(g, by, &line) } else { crate::command::run(g, by, &line) };
                Done { well, text }.packed()
            }
            Ask::Change(What::Being(who), data) => {
                let c = crate::paper::unpack(&data);
                let id = find(g, who);
                let done = id.is_some_and(|id| {
                    let w = g.home(id);
                    let done = w.with_entity(id, |w, e| crate::paper::change_being(e, w, &c)).is_some();
                    if c.get("BlockState").is_some() {
                        // Clients learn the block of a falling one only when it appears.
                        w.show_again(id);
                    }
                    done
                });
                done.packed()
            }
            Ask::Change(What::Block(world, x, y, z), data) => {
                let Some(d) = Dimension::named(&world) else { return wrong("it asked for a world that does not exist") };
                let p = BlockPos::new(x, y, z);
                g.home_of(d, p.chunk()).is_some_and(|w| crate::paper::change_block(w, p, &crate::paper::unpack(&data))).packed()
            }
            Ask::Put(b, physics) => {
                let Some(d) = Dimension::named(&b.world) else { return wrong("it asked for a world that does not exist") };
                let p = BlockPos::new(b.x, b.y, b.z);
                g.home_of(d, p.chunk()).is_some_and(|w| crate::paper::set_block(w, p, &b.name, physics)).packed()
            }
            Ask::SetItem(what, n, it) => {
                let s = it.and_then(|i| stack(&i.data)).unwrap_or(Stack::EMPTY);
                let n = n.max(0) as usize;
                match what {
                    What::Block(world, x, y, z) => {
                        let Some(d) = Dimension::named(&world) else { return wrong("it asked for a world that does not exist") };
                        let p = BlockPos::new(x, y, z);
                        g.home_of(d, p.chunk()).into_iter().for_each(|w| _ = crate::paper::set_block_item(w, p, n, s.clone()));
                    }
                    What::World(_) => {}
                    What::Being(who) | What::Ender(who) | What::Screen(who) | What::Cursor(who) => {
                        let Some(id) = find(g, who) else { return Ok(().packed()) };
                        let set = |w: &mut World, e: &mut Entity| {
                            if e.player().is_none() {
                                match &what {
                                    What::Ender(_) => crate::orders::pocket(e, n).into_iter().for_each(|to| *to = s.clone()),
                                    _ => _ = crate::paper::wear(e, n, s),
                                }
                                return;
                            }
                            if matches!(what, What::Screen(_)) {
                                return crate::menu::put_in(e, w, n, s);
                            }
                            let p = e.p();
                            let slot = match &what {
                                What::Ender(_) => p.ender.get_mut(n),
                                _ => Some(p.menu.as_mut().unwrap_or(&mut p.own_menu).carried_mut()),
                            };
                            slot.into_iter().for_each(|t| *t = s.clone());
                        };
                        g.home(id).with_entity(id, set);
                    }
                }
                ().packed()
            }
            Ask::Spawn(kind, to, more) => {
                let Some((d, at)) = place(&to) else { return wrong("it wanted something at a place that does not exist") };
                crate::paper::spawn(g, &kind, d, at, &turned(&to, &more)).packed()
            }
            Ask::Learn(list) => {
                let hub = g.world.env.plugins.clone();
                let mut good: Vec<Usage> = Vec::new();
                for u in list {
                    let name = u.name().to_owned();
                    let taken = |n: &str| crate::syntax::ours(n) || good.iter().any(|g| g.name() == n) || hub.command(n).is_some_and(|i| !std::ptr::eq(&hub.all[i], java));
                    // Mostly it comes before what the server can do itself, which then has `minecraft:` in front, as in Paper.
                    if taken(&name) {
                        crate::note!("the command /{name} of a plugin cannot be used, as there is one already");
                        continue;
                    }
                    let odd = |c: char| c.is_whitespace() || c == ':' || c == '|';
                    if !name.is_empty() && !name.contains(odd) && !good.iter().any(|g| g.name() == u.name()) {
                        good.push(u);
                    }
                }
                java.learn(good);
                crate::syntax::more(hub.commands());
                // Told anew at the end of the tick: right now, the plugin itself is busy.
                g.commands_stale = true;
                ().packed()
            }
            Ask::Hear(on) => {
                java.hear(&on);
                ().packed()
            }
            Ask::Have(world, x, z) => {
                let Some(d) = Dimension::named(&world) else { return wrong("it asked for a world that does not exist") };
                let c = ChunkPos::new(x, z);
                (g.home_of(d, c).is_some() || g.on_disk(d, c)).packed()
            }
            Ask::Hold(world, x, z, on) => {
                let Some(d) = Dimension::named(&world) else { return wrong("it asked for a world that does not exist") };
                g.hold(d, ChunkPos::new(x, z), on);
                ().packed()
            }
            Ask::Stat(who, kind, name, set, n) => {
                let Some(s) = crate::stats::Stat::named(&format!("{kind}:{name}")) else { return wrong("there is nothing like that to count") };
                let here = find(g, who).and_then(|id| g.home(id).entities.player(id)).map(|p| {
                    let had = p.counts.value(s);
                    if set {
                        p.counts.add(s, n.saturating_sub(had));
                    }
                    p.counts.value(s)
                });
                let gone = || {
                    let mut c = crate::stats::Counts::default();
                    c.load(crate::save::entity::own(&g.file_of(who)?)?.compound("stats")?);
                    Some(c.value(s))
                };
                here.or_else(gone).unwrap_or(0).packed()
            }
            Ask::Read(who, it) => {
                let s = it.and_then(|i| stack(&i.data));
                if let (Some(id), Some(s)) = (find(g, who), s) {
                    let p = g.home(id).entities.player(id);
                    p.into_iter().for_each(|p| crate::menu::show_book(p, &s));
                }
                ().packed()
            }
            Ask::Look(who, world, x, y, z) => {
                let d = Dimension::named(&world);
                find(g, who).is_some_and(|id| {
                    let w = g.home(id);
                    let p = BlockPos::new(x, y, z);
                    d == Some(w.env.dimension) && w.with_entity(id, |w, e| w.chunk(p).is_some() && crate::menu::open_block(e, w, p)) == Some(true)
                })
                .packed()
            }
            Ask::People(what) => g.people_like(&what).packed(),
            Ask::More(what, data) => match crate::paper::more(g, &what, &crate::paper::unpack(&data)) {
                Ok(c) => crate::paper::pack(c).packed(),
                Err(e) => return Err(Stop::Wrong(e)),
            },
            Ask::Chest(who, m) => {
                let Some(id) = find(g, who) else { return Ok(().packed()) };
                let mut l: Vec<Stack> = m.items.iter().map(|i| i.as_ref().and_then(|i| stack(&i.data)).unwrap_or(Stack::EMPTY)).collect();
                l.resize(m.rows.clamp(1, 6) as usize * 9, Stack::EMPTY);
                let title = crate::snbt::parse(&m.title).map_or_else(|_| Nbt::from(m.title.as_str()), |t| t.0);
                g.home(id).with_entity(id, |w, e| crate::menu::open_plugin(e, w, m.name, title, l, true));
                ().packed()
            }
            _ => return wrong("this cannot be done"),
        })
    }
}

impl Host for Desk<'_> {
    fn alone(&self) -> bool {
        matches!(self.reach, Reach::Whole(_))
    }

    fn ask(&mut self, a: Ask) -> Result<Vec<u8>, Stop> {
        self.fetch(&a);
        let island = matches!(self.reach, Reach::Island(..));
        Ok(match a {
            Ask::Get(o, name) => {
                let o = owner(o);
                let kept = self.kept(o)?;
                let found = match self.work.data.get(&o).and_then(|d| d.get(&name)) {
                    Some(new) => new.as_ref(),
                    None => kept.and_then(|k| k.get(&name)),
                };
                found.map(|v| v.to_vec()).packed()
            }
            Ask::Set(o, name, v) => {
                let o = owner(o);
                if name.is_empty() || name.len() > LONGEST_NAME || v.as_ref().is_some_and(|v| v.len() > MOST_DATA) {
                    return wrong("it wanted to keep something with too long a name, or too much at once");
                }
                match o {
                    Some(who) => _ = self.reach.player(who)?,
                    None if island => return Err(Stop::Later),
                    None => {}
                }
                self.work.data.entry(o).or_default().insert(name, v.map(Arc::from));
                ().packed()
            }
            Ask::Names(o, begin) => {
                let o = owner(o);
                let kept = self.kept(o)?;
                let new = self.work.data.get(&o);
                let old = kept.into_iter().flat_map(|k| k.range(begin.clone()..).take_while(|(n, _)| n.starts_with(&begin)).map(|(n, _)| n));
                let mut all: Vec<String> = old.filter(|n| new.is_none_or(|d| !d.contains_key(*n))).cloned().collect();
                all.extend(new.into_iter().flatten().filter(|(n, v)| v.is_some() && n.starts_with(&begin)).map(|(n, _)| n.clone()));
                all.sort_unstable();
                all.packed()
            }
            Ask::Online => match &self.reach {
                Reach::Island(..) => return Err(Stop::Later),
                Reach::Whole(g) => g.everybody().into_iter().filter_map(|i| person(g.entity(i)?)).collect::<Vec<_>>().packed(),
            },
            Ask::Spot(who) => {
                let e = self.reach.player(who)?;
                let world = match &self.reach {
                    Reach::Island(w, _) => w.env.dimension,
                    Reach::Whole(g) => g.islands().find(|w| w.entities.has(e.id)).map_or(Dimension::Overworld, |w| w.env.dimension),
                };
                Spot { world: world.name().into(), x: e.pos[0], y: e.pos[1], z: e.pos[2], yaw: e.yaw as f64, pitch: e.pitch as f64 }.packed()
            }
            Ask::Held(who) => Some(self.bag(who)?.held()).filter(|s| !s.is_empty()).map(item).packed(),
            Ask::TakeHeld(who, n) => {
                let s = self.bag(who)?.hand_mut(false);
                (n > 0 && s.count >= n).then(|| item(&s.split(n))).packed()
            }
            Ask::Give(who, data) => {
                let Some(mut s) = stack(&data) else { return wrong("it wanted to give an item that does not exist") };
                let bag = self.bag(who)?;
                let mut new = bag.clone();
                new.add(&mut s, false);
                let fits = s.is_empty();
                if fits {
                    *bag = new;
                }
                fits.packed()
            }
            Ask::Tell(who, t) => {
                self.reach.player(who)?;
                self.work.said.push(Said::Tell(who, t));
                ().packed()
            }
            Ask::Announce(t) => {
                self.work.said.push(Said::All(t));
                ().packed()
            }
            Ask::Send(who, to, name, now) => {
                self.reach.player(who)?;
                let Some((world, at)) = place(&to) else { return wrong("it wanted to send somebody to a place that does not exist") };
                self.work.said.push(Said::Later(Waiting::Send(who, people::Spot { world, at, yaw: to.yaw as f32, pitch: to.pitch as f32 }, name, now)));
                ().packed()
            }
            Ask::Hint(who, t) => {
                self.reach.player(who)?;
                self.work.said.push(Said::Hint(who, t));
                ().packed()
            }
            Ask::Run(t) => {
                self.work.said.push(Said::Later(Waiting::Run(t)));
                ().packed()
            }
            Ask::After(ticks, who, name) => {
                let now = match &self.reach {
                    Reach::Whole(g) => g.world.env.game_time,
                    Reach::Island(w, _) => w.env.game_time,
                };
                let t = Timer { plugin: self.plugin.into(), at: now + ticks.max(1) as i64, who, name };
                self.work.said.push(Said::Later(Waiting::Timer(t)));
                ().packed()
            }
            Ask::Count(who, name) => {
                let i = item_named(&name)?;
                self.bag(who)?.slots.iter().filter(|s| s.is(i)).map(|s| s.count).sum::<i32>().packed()
            }
            Ask::Take(who, name, n) => {
                let i = item_named(&name)?;
                let bag = self.bag(who)?;
                let enough = n >= 0 && bag.slots.iter().filter(|s| s.is(i)).map(|s| s.count as i64).sum::<i64>() >= n as i64;
                let mut left = if enough { n } else { 0 };
                for s in bag.slots.iter_mut().filter(|s| s.is(i)) {
                    let k = left.min(s.count);
                    s.split(k);
                    left -= k;
                }
                enough.packed()
            }
            Ask::Make(what, n) => {
                let name = what.split('[').next().unwrap_or_default().trim_start_matches("minecraft:").to_owned();
                let one = match what.find('[') {
                    None => Stack::new(item_named(&name)?, 1),
                    Some(i) => crate::snbt::item(&name, &what[i + 1..]).map_err(|why| Stop::Wrong(format!("there is no item {what}: {why}")))?.0,
                };
                if n < 1 || n > one.max_stack() {
                    return wrong("it wanted an impossible number of items");
                }
                item(&one.with_count(n)).packed()
            }
            Ask::Menu(who, m) => {
                self.reach.player(who)?;
                if !(1..=6).contains(&m.rows) || m.items.len() > m.rows as usize * 9 || m.name.is_empty() {
                    return wrong("it wanted to show a menu without a name, or one of an impossible size");
                }
                let mut l = Vec::with_capacity(54);
                for i in &m.items {
                    l.push(match i {
                        None => Stack::EMPTY,
                        Some(i) => match stack(&i.data) {
                            Some(s) => s,
                            None => return wrong("it wanted to show an item that does not exist"),
                        },
                    });
                }
                l.resize(m.rows as usize * 9, Stack::EMPTY);
                self.work.said.push(Said::Later(Waiting::Menu(who, m.name, Nbt::from(m.title), l, false)));
                ().packed()
            }
            Ask::Close(who) => {
                self.reach.player(who)?;
                if self.java.is_some() && !island {
                    // They look at once what is open then.
                    self.finish();
                    if let Reach::Whole(g) = &mut self.reach {
                        let id = g.islands().find_map(|w| w.entities.by_uuid(who));
                        id.into_iter().for_each(|id| _ = g.home(id).with_entity(id, |w, e| crate::menu::close(e, w, true)));
                    }
                    return Ok(().packed());
                }
                self.work.said.push(Said::Later(Waiting::Close(who)));
                ().packed()
            }
            Ask::Packet(who, channel, data) => {
                self.reach.player(who)?;
                if channel.len() > 200 || !channel.contains(':') || data.len() > 1 << 20 {
                    return wrong("it wanted to say too much to a mod, or on a channel without a proper name");
                }
                self.work.said.push(Said::Packet(who, channel, data));
                ().packed()
            }
            Ask::See(what) => match what {
                What::Being(who) => self.reach.being(who, |w, e| crate::paper::pack(crate::paper::see_being(w, e)))?,
                What::Block(world, x, y, z) => {
                    let p = BlockPos::new(x, y, z);
                    self.reach.at(&world, p, |w| crate::paper::see_block(w, p))?.flatten().map(crate::paper::pack)
                }
                What::World(name) => {
                    let Some(d) = Dimension::named(&name) else { return wrong("it asked for a world that does not exist") };
                    match &mut self.reach {
                        Reach::Island(w, _) if w.env.dimension == d => Some(crate::paper::pack(crate::paper::see_world(w))),
                        Reach::Island(..) => return Err(Stop::Later),
                        Reach::Whole(g) => {
                            let mut c = crate::paper::see_world(g.part_of(d));
                            let mean = g.times.iter().sum::<f32>() / g.times.len().max(1) as f32;
                            c.set("mspt", mean as f64);
                            g.pace.show(mean, &mut c);
                            Some(crate::paper::pack(c))
                        }
                    }
                }
                _ => None,
            }
            .packed(),
            Ask::Blocks(area) => {
                let p = BlockPos::new(area.x, area.y, area.z);
                self.reach.at(&area.world, p, |w| crate::paper::blocks(w, &area))?.flatten().packed()
            }
            Ask::Beings(area) => {
                let Some(d) = Dimension::named(&area.world) else { return wrong("it asked for a world that does not exist") };
                let mut found = Vec::new();
                match &self.reach {
                    Reach::Whole(g) => g.islands().filter(|w| w.env.dimension == d).for_each(|w| crate::paper::beings(w, &area, &mut found)),
                    Reach::Island(..) if area.to_x < area.x => return Err(Stop::Later),
                    Reach::Island(w, e) => {
                        if w.env.dimension != d {
                            return Err(Stop::Later);
                        }
                        crate::paper::beings(w, &area, &mut found);
                        // Whoever acts is not among the others right now.
                        if let Some(e) = e.as_deref().filter(|e| (area.x as f64..area.to_x as f64 + 1.0).contains(&e.pos[0]) && (area.z as f64..area.to_z as f64 + 1.0).contains(&e.pos[2])) {
                            found.extend(spot(w, e).map(|at| Found { being: being(e), at }));
                        }
                    }
                }
                found.packed()
            }
            Ask::Items(what) => match what {
                What::Being(who) if self.reach.player(who).is_ok() => Some(self.bag(who)?.slots[..41].iter().map(crate::paper::item).collect::<Vec<_>>()),
                What::Being(who) => self.reach.being(who, |_, e| crate::paper::worn(e))?,
                What::Ender(who) => self.reach.being(who, |_, e| match e.player() {
                    Some(p) => Some(p.ender.iter().map(crate::paper::item).collect()),
                    // Those who are no players have a bag instead.
                    None => Some(crate::orders::bag(e)?.iter().map(crate::paper::item).collect()),
                })?.flatten(),
                What::Screen(who) => self.reach.being(who, |_, e| Some(crate::menu::seen(e)?.iter().map(crate::paper::item).collect()))?.flatten(),
                What::Cursor(who) => self.reach.being(who, |_, e| Some(vec![crate::paper::item(e.player().map(|p| p.menu.as_ref().unwrap_or(&p.own_menu))?.carried())]))?.flatten(),
                What::Block(world, x, y, z) => {
                    let p = BlockPos::new(x, y, z);
                    self.reach.at(&world, p, |w| crate::paper::block_items(w, p))?.flatten()
                }
                What::World(_) => None,
            }
            .packed(),
            Ask::Known => {
                let Reach::Whole(g) = &self.reach else { return Err(Stop::Later) };
                g.known_people().map(|(name, id)| Player { id, name, operator: false }).collect::<Vec<_>>().packed()
            }
            Ask::More(what, data) if crate::paper::FACTS.contains(&what.as_str()) => crate::paper::pack(crate::paper::facts(&what, &crate::paper::unpack(&data))).packed(),
            a @ (Ask::More(..) | Ask::Do(..) | Ask::Change(..) | Ask::Put(..) | Ask::SetItem(..) | Ask::Spawn(..) | Ask::Show(..) | Ask::Learn(_) | Ask::Hear(_) | Ask::Chest(..) | Ask::Have(..) | Ask::Hold(..) | Ask::Stat(..) | Ask::Read(..) | Ask::Look(..) | Ask::People(_)) => return self.at_once(a),
            Ask::BlockAt(world, x, y, z) => {
                let Some(d) = Dimension::named(&world) else { return wrong("it asked for a world that does not exist") };
                let p = BlockPos::new(x, y, z);
                let name = |w: &World| (w.chunks.contains_key(&p.chunk())).then(|| name_of(w.get(p)));
                match &self.reach {
                    Reach::Island(w, _) if w.env.dimension == d && w.chunks.contains_key(&p.chunk()) => name(w),
                    Reach::Island(..) => return Err(Stop::Later),
                    Reach::Whole(g) => g.islands().filter(|w| w.env.dimension == d).find_map(name),
                }
                .packed()
            }
        })
    }
}

fn item_named(name: &str) -> Result<u16, Stop> {
    data().item_id(name.trim_start_matches("minecraft:")).ok_or(Stop::Wrong(format!("there is no item called {name}")))
}

fn name_of(s: State) -> String {
    data().blocks[s.block() as usize].name.clone()
}

/// Calls a plugin. What it wanted is only done if it came to its end, and without an error.
fn call(p: &Plugin, what: &Call, reach: Reach) -> Result<Result<Answer, String>, Fail> {
    if p.off(what) {
        return Err(Fail::Broken(String::new()));
    }
    // Small things just before somebody joins and after they left: nothing can be asked or kept about them.
    if let (Call::Event(Event { on, player: Some(who), .. }), Reach::Whole(g)) = (what, &reach)
        && *on == On::Other as u8
        && !p.remembers()
        && !g.islands().any(|w| w.whoever_is(who.id).is_some())
    {
        return Ok(Ok(Answer { text: String::new(), event: None }));
    }
    let mut d = Desk { reach, plugin: &p.about.name, java: p.remembers().then_some(p), work: Work::default() };
    let before = ASKED.replace(matches!(d.reach, Reach::Island(..)));
    let r = p.call(what, &mut d);
    ASKED.set(before);
    if let Ok(Ok(_)) = r {
        d.finish();
    }
    if let Err(Fail::Broken(why)) = &r {
        let part = match what {
            Call::Event(e) => format!("at On::{:?}", On::ALL[e.on as usize]),
            Call::Command(c) => format!("at /{}", c.name),
        };
        crate::warning!("the plugin {} broke {part}, and nothing it did in this call counts: {why}", p.about.name);
        if p.off(what) {
            crate::warning!("the plugin {} broke too often. Until the server starts again, this part of it is off: {}", p.about.name, p.parts_off().join(", "));
        }
    }
    r
}

// ---- events ----

/// An event with nothing in it yet.
pub fn event(on: On) -> Event {
    Event { on: on as u8, player: None, target: None, by: None, block: None, item: None, to: None, text: String::new(), number: 0.0, screen: String::new(), list: Vec::new(), data: Vec::new() }
}

pub fn being(e: &Entity) -> Being {
    Being { id: e.uuid, kind: data().entities[e.kind as usize].name.clone(), name: e.player().map(|p| p.profile.name.clone()).unwrap_or_default() }
}

/// Whoever is behind a blow. They may be acting right now, and not be found in the world.
pub fn foe(w: &World, f: &crate::entity::Foe) -> Being {
    let name = if f.player { w.env.names.get(&f.uuid).cloned().unwrap_or_default() } else { String::new() };
    Being { id: f.uuid, kind: data().entities[f.who.kind as usize].name.clone(), name }
}

pub fn block(w: &World, p: BlockPos, s: State) -> Option<Block> {
    Some(Block { world: w.env.dimension.name().into(), x: p.x, y: p.y, z: p.z, name: name_of(s) })
}

pub fn an_item(s: &Stack) -> Option<Item> {
    (!s.is_empty()).then(|| item(s))
}

pub fn spot(w: &World, e: &Entity) -> Option<Spot> {
    Some(Spot { world: w.env.dimension.name().into(), x: e.pos[0], y: e.pos[1], z: e.pos[2], yaw: e.yaw as f64, pitch: e.pitch as f64 })
}

/// Where a spot is, if it is anywhere.
fn place(s: &Spot) -> Option<(Dimension, [f64; 3])> {
    let at = [s.x, s.y, s.z];
    Dimension::named(&s.world).filter(|_| at.iter().all(|c| c.abs() < 3e7) && s.yaw.is_finite() && s.pitch.is_finite()).map(|d| (d, at))
}

/// Takes over what a plugin may change of an event, and nothing else.
fn change(e: &mut Event, new: Event) {
    match On::ALL[e.on as usize] {
        On::Hurt | On::Experience | On::Heal | On::Ignite | On::Prime if new.number.is_finite() => e.number = new.number.clamp(0.0, 1e6),
        On::Chat | On::Command | On::Sign | On::ServerCommand | On::Joined | On::Left | On::Kick => e.text = new.text,
        On::Power if new.number.is_finite() => e.number = new.number.clamp(0.0, 15.0),
        On::Names => e.list.retain(|n| new.list.contains(n)),
        On::Book => (e.text, e.list) = (new.text, new.list),
        On::Explode => e.data = new.data,
        On::Dying => {
            (e.text, e.list, e.data) = (new.text, new.list, new.data);
            if new.number.is_finite() {
                e.number = new.number.clamp(0.0, 1e6);
            }
        }
        On::Complete => e.list = new.list,
        On::Other => {
            (e.item, e.list, e.data, e.to, e.screen) = (new.item, new.list, new.data, new.to, new.screen);
            if new.number.is_finite() {
                e.number = new.number.clamp(-1e9, 1e9);
            }
        }
        On::Teleport if new.to.as_ref().is_some_and(|t| place(t).is_some()) => e.to = new.to,
        _ => {}
    }
}

impl World {
    /// Whether any plugin wants to know. Everything else about an event is only worked out if so.
    #[inline]
    pub fn heeds(&self, on: On) -> bool {
        let hub = &self.env.plugins;
        hub.ears[on as usize].iter().any(|i| hub.all[*i].hears(on))
    }
}

/// Puts back who was lent, also if something breaks.
struct Loan<'a>(&'a mut World, &'a mut Entity);

impl Drop for Loan<'_> {
    fn drop(&mut self) {
        if let Some(mut own) = self.0.lent.pop() {
            std::mem::swap(self.1, &mut *own);
            self.0.spare.push(own);
        }
    }
}

impl World {
    /// Whoever strikes, shoots or bursts is out of the world while it hits others, and what it hits is asked about.
    /// Plugins find it all the same. Without any that listen this does nothing.
    pub fn lending<R>(&mut self, e: &mut Entity, f: impl FnOnce(&mut World) -> R) -> R {
        if self.env.plugins.all.is_empty() {
            return f(self);
        }
        let mut other = self.spare.pop().unwrap_or_else(|| Box::new(Entity::new(self, vs_data::ids::entity::MARKER, e.pos, crate::entity::Body::Plain)));
        std::mem::swap(e, &mut *other);
        self.lent.push(other);
        let loan = Loan(self, e);
        f(loan.0)
    }

    /// Somebody, also if they are striking right now.
    pub fn whoever(&self, id: i32) -> Option<&Entity> {
        self.entities.get(id).or_else(|| self.lent.iter().rev().find(|e| e.id == id).map(|e| &**e))
    }

    fn whoever_is(&self, who: u128) -> Option<&Entity> {
        self.entities.by_uuid(who).and_then(|i| self.entities.get(i)).or_else(|| self.lent.iter().rev().find(|e| e.uuid == who).map(|e| &**e))
    }
}

/// Asks all plugins. Each one sees what the ones before it have changed. An error says why it is refused.
pub fn ask(mut e: Option<&mut Entity>, w: &mut World, mut ev: Event) -> Result<Event, String> {
    if ASKED.get() {
        return Ok(ev);
    }
    let hub = w.env.plugins.clone();
    ev.player = ev.player.or_else(|| person(e.as_deref()?));
    for i in hub.for_event(On::ALL[ev.on as usize]) {
        match call(&hub.all[*i], &Call::Event(ev.clone()), Reach::Island(w, e.as_deref_mut())) {
            Ok(Err(why)) => return Err(why),
            Ok(Ok(a)) => a.event.into_iter().for_each(|new| change(&mut ev, new)),
            Err(Fail::Later) => crate::warning!("the plugin {} was not asked: to refuse something, it may only look at what is near and change nothing of the whole server", hub.all[*i].about.name),
            Err(Fail::Broken(_)) => {}
        }
    }
    Ok(ev)
}

/// Whether all plugins agree to something a player wants to do, who is told if not.
pub fn allow(e: &mut Entity, w: &mut World, ev: Event) -> bool {
    match ask(Some(e), w, ev) {
        Ok(_) => true,
        Err(why) => {
            if e.player().is_some() {
                refused(e, &why);
                // The client has gone ahead, and has to hear how it really is.
                crate::menu::resend(e, w);
            }
            false
        }
    }
}

/// Whether somebody may throw this away. For screens, which show by themselves how it really is.
pub fn may_drop(e: &mut Entity, w: &mut World, it: &Stack) -> bool {
    if it.is_empty() || !w.heeds(On::Drop) || e.player().is_none() {
        return true;
    }
    let r = ask(Some(&mut *e), w, Event { item: an_item(it), ..event(On::Drop) });
    if let Err(why) = &r {
        refused(e, why);
    }
    r.is_ok()
}

/// `allow` for what a player does with a block.
pub fn allow_at(e: &mut Entity, w: &mut World, on: On, p: BlockPos) -> bool {
    allow_on(e, w, on, p, "", false)
}

/// The same for a certain side of it, and one of the hands.
pub fn allow_on(e: &mut Entity, w: &mut World, on: On, p: BlockPos, face: &str, off: bool) -> bool {
    if !w.heeds(on) || e.player().is_none() {
        return true;
    }
    let ev = Event { block: block(w, p, w.get(p)), item: an_item(e.p().inv.hand(off)), text: face.into(), screen: hand(off), ..event(on) };
    allow(e, w, ev)
}

/// How events call the other hand.
pub fn hand(off: bool) -> String {
    if off { "off".into() } else { String::new() }
}

/// Whether all plugins agree to something that happens by itself.
pub fn allow_here(w: &mut World, on: On, p: BlockPos) -> bool {
    !w.heeds(on) || ask(None, w, Event { block: block(w, p, w.get(p)), ..event(on) }).is_ok()
}

/// Where somebody goes within their world. Nothing if plugins do not let them.
pub fn way(e: &mut Entity, w: &mut World, at: [f64; 3], why: &str) -> Option<[f64; 3]> {
    if !w.heeds(On::Teleport) || e.player().is_none() {
        return Some(at);
    }
    let to = spot(w, e).map(|s| Spot { x: at[0], y: at[1], z: at[2], ..s });
    match ask(Some(&mut *e), w, Event { to, text: why.into(), ..event(On::Teleport) }) {
        // To another world would need all islands. Then it stays as it was.
        Ok(ev) => Some(ev.to.as_ref().and_then(place).filter(|p| p.0 == w.env.dimension).map_or(at, |p| p.1)),
        Err(why) => {
            refused(e, &why);
            None
        }
    }
}

/// What plugins make of a number about `target`. Nothing if they refuse. Look at `heeds` first.
pub fn number(e: &mut Entity, w: &mut World, on: On, by: Option<Being>, text: &str, number: f64) -> Option<f64> {
    let ev = Event { target: Some(being(e)), by, text: text.into(), number, ..event(on) };
    ask(Some(e), w, ev).ok().map(|e| e.number)
}

/// Whether all plugins agree to something between two that move.
pub fn agreed(e: &mut Entity, w: &mut World, on: On, target: Being, by: Option<Being>, text: &str) -> bool {
    ask(Some(e), w, Event { target: Some(target), by, text: text.into(), ..event(on) }).is_ok()
}

/// How far a change that happens by itself has come with plugins.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Wary {
    #[default]
    No,
    /// The first block to change is asked about.
    Asks,
    /// All further ones of the same turn go along with it.
    Agreed,
    Refused,
}

impl World {
    /// One turn of a block that may grow, melt or fall off.
    #[inline]
    pub fn warily(&mut self, turn: impl FnOnce(&mut Self)) {
        if !self.heeds(On::Change) {
            return turn(self);
        }
        self.wary = Wary::Asks;
        turn(self);
        self.wary = Wary::No;
    }

    /// Whether plugins let the block at `p` become `s`, within `warily`.
    #[cold]
    pub fn agrees(&mut self, p: BlockPos, s: State) -> bool {
        if self.wary == Wary::Asks {
            let old = self.get(p);
            if old.block() == s.block() && !old.random_ticks() || old == s {
                return true;
            }
            self.wary = Wary::No;
            let ev = Event { block: block(self, p, old), screen: crate::paper::state_name(s), ..event(On::Change) };
            self.wary = if ask(None, self, ev).is_ok() { Wary::Agreed } else { Wary::Refused };
        }
        self.wary != Wary::Refused
    }

    /// Whether plugins let `e` turn the block at `p` into `s`.
    pub fn may_change(&mut self, e: &mut Entity, p: BlockPos, s: State) -> bool {
        if !self.heeds(On::Change) {
            return true;
        }
        let ev = Event { block: block(self, p, self.get(p)), screen: crate::paper::state_name(s), target: Some(being(e)), ..event(On::Change) };
        ask(Some(e), self, ev).is_ok()
    }
}

impl Entity {
    /// Heals, if plugins let it. `why` is what they get to know.
    pub fn recover(&mut self, w: &mut World, by: f32, why: &str) {
        let hurt = self.living.as_ref().is_some_and(|l| l.health > 0.0 && l.health < self.attr(vs_data::ids::attribute::MAX_HEALTH) as f32);
        if !hurt || !w.heeds(On::Heal) {
            return self.heal(by);
        }
        if let Some(n) = number(self, w, On::Heal, None, why, by as f64) {
            self.heal(n as f32);
        }
    }

    /// Sets it on fire, if plugins let it.
    pub fn kindle(&mut self, w: &mut World, ticks: i32, why: &str, by: Option<Being>) {
        if self.fire >= ticks || !w.heeds(On::Ignite) {
            return self.ignite(ticks);
        }
        if let Some(n) = number(self, w, On::Ignite, by, why, ticks as f64) {
            self.ignite(n as i32);
        }
    }
}

fn refused(e: &mut Entity, why: &str) {
    if !why.is_empty() {
        e.p().hint(Compound::new().with("text", why).with("color", "red").into());
    }
}

/// Tells plugins what has happened. Look at `heeds` first.
pub fn tell(mut e: Option<&mut Entity>, w: &mut World, mut ev: Event) {
    let hub = w.env.plugins.clone();
    ev.player = ev.player.or_else(|| person(e.as_deref()?));
    for i in hub.for_event(On::ALL[ev.on as usize]) {
        // Once it has needed everything, it will again.
        let wide = &hub.wide[*i][ev.on as usize];
        if !wide.load(Relaxed) && !ASKED.get() {
            match call(&hub.all[*i], &Call::Event(ev.clone()), Reach::Island(w, e.as_deref_mut())) {
                Err(Fail::Later) => wide.store(true, Relaxed),
                _ => continue,
            }
        }
        w.for_plugins.push(Waiting::Event(*i, ev.clone()));
    }
}

/// `tell` about a player, with nothing but a text and a number.
pub fn note(e: &mut Entity, w: &mut World, on: On, text: &str, number: f64) {
    if w.heeds(on) && e.player().is_some() {
        tell(Some(e), w, Event { text: text.into(), number, ..event(on) });
    }
}

// ---- with everything in one piece ----

impl Game {
    /// What plugins made for Paper ask about the server itself.
    fn about_us(&self) -> Compound {
        let (c, s) = (&self.config, &self.config.settings);
        let mut t = Compound::new().with("version", crate::save::VERSION_NAME).with("ours", env!("CARGO_PKG_VERSION")).with("data", crate::save::chunk::VERSION).with("protocol", crate::PROTOCOL);
        t.set("max", c.max_players);
        t.set("view", s.view);
        t.set("simulation", self.near());
        t.set("mojang", c.online);
        t.set("whitelist", s.whitelist);
        t.set("hardcore", false);
        t.set("motd", "Voxspire");
        t.set("packs", crate::packs::library().packs.iter().map(|p| Nbt::from(p.0.as_str())).collect::<Vec<_>>());
        t
    }

    pub(crate) fn open_plugins(&mut self) {
        let hub = self.config.plugins.as_deref().map(|p| Hub::open(p, &self.about_us())).unwrap_or_default();
        crate::syntax::more(hub.commands());
        self.world.env.plugins = Arc::new(hub);
        for s in self.realms.iter().filter_map(|r| r.structures.as_ref()) {
            _ = s.asks.set(self.world.env.plugins.clone());
        }
        self.plugin_data = self.store().and_then(|s| s.read_file(FILE)).map(|c| load(&c)).unwrap_or_default();
        self.world.env.plugin_data = Arc::new(self.plugin_data.clone());
    }

    /// Asks or tells plugins about something. An error says why it is refused.
    pub(crate) fn plugin_event(&mut self, on: On, id: Option<i32>, text: &str) -> Result<Event, String> {
        self.plugins_hear(Event { text: text.into(), ..event(on) }, id)
    }

    pub(crate) fn plugins_hear(&mut self, mut ev: Event, id: Option<i32>) -> Result<Event, String> {
        let hub = self.world.env.plugins.clone();
        let on = On::ALL[ev.on as usize];
        if hub.for_event(on).next().is_none() {
            return Ok(ev);
        }
        self.unite();
        ev.player = ev.player.or_else(|| person(self.entity(id?)?));
        for i in hub.for_event(on) {
            match call(&hub.all[*i], &Call::Event(ev.clone()), Reach::Whole(self)) {
                Ok(Err(why)) if on.asks() => return Err(why),
                Ok(Ok(a)) => a.event.into_iter().for_each(|new| change(&mut ev, new)),
                _ => {}
            }
        }
        Ok(ev)
    }

    /// Where somebody goes, anywhere. Nothing if plugins do not let them.
    pub(crate) fn plugin_way(&mut self, id: i32, to: Dimension, at: [f64; 3], why: &str) -> Option<(Dimension, [f64; 3])> {
        if self.entity(id).is_some_and(|e| e.player().is_none()) {
            // Portals have a word of their own.
            if why == "portal" || !crate::rare::on(crate::rare::Rare::Hop) {
                return Some((to, at));
            }
            let about = self.entity(id).map_or_else(crate::rare::some, crate::rare::about);
            let to_ = Spot { world: to.name().into(), ..crate::rare::vector(at) };
            let ev = self.rare_ok(None, crate::rare::Rare::Hop, |_| Event { to: Some(to_), ..about })?;
            return ev.to.as_ref().and_then(place).or(Some((to, at)));
        }
        if !self.world.heeds(On::Teleport) || self.entity(id).is_none() {
            return Some((to, at));
        }
        let (yaw, pitch) = self.entity(id).map_or((0.0, 0.0), |e| (e.yaw as f64, e.pitch as f64));
        let spot = Spot { world: to.name().into(), x: at[0], y: at[1], z: at[2], yaw, pitch };
        match self.plugins_hear(Event { to: Some(spot), text: why.into(), ..event(On::Teleport) }, Some(id)) {
            Ok(ev) => ev.to.as_ref().and_then(place).or(Some((to, at))),
            Err(why) => {
                self.home(id).with_entity(id, |_, e| refused(e, &why));
                None
            }
        }
    }

    /// Notes for plugins that a piece of the world has come (1), is all new (2) or is gone (0).
    pub(crate) fn chunk_moved(&mut self, d: Dimension, c: ChunkPos, here: u8) {
        let to = Some(Spot { world: d.name().into(), x: c.x as f64 * 16.0, y: 0.0, z: c.z as f64 * 16.0, yaw: 0.0, pitch: 0.0 });
        let ev = Event { to, number: here as f64, ..event(On::Chunk) };
        let hub = self.world.env.plugins.clone();
        hub.for_event(On::Chunk).for_each(|i| self.world.for_plugins.push(Waiting::Event(*i, ev.clone())));
    }

    /// Sends somebody the commands they may use, without what plugins hide.
    pub(crate) fn show_commands(&mut self, id: i32) {
        let Some(on) = self.entity(id).and_then(|e| e.player()).map(|p| p.operator) else { return };
        let mut hidden = Vec::new();
        if self.world.heeds(On::Names) {
            let all = crate::syntax::names(on);
            if let Ok(ev) = self.plugins_hear(Event { list: all.clone(), ..event(On::Names) }, Some(id)) {
                let left: rustc_hash::FxHashSet<String> = ev.list.into_iter().collect();
                hidden = all.into_iter().filter(|n| !left.contains(n)).collect();
            }
        }
        let tree = crate::syntax::tree(on, &hidden);
        self.home(id).entities.player(id).into_iter().for_each(|p| p.send(&tree));
    }

    /// What plugins make of the weather that is about to come: whether it rains, and whether it thunders.
    pub(crate) fn plugin_weather(&mut self, rain: bool, thunder: bool) -> (bool, bool) {
        let old = (self.world.env.raining, self.world.env.thundering);
        if old == (rain, thunder) || !self.world.heeds(On::Weather) {
            return (rain, thunder);
        }
        let text = if !rain { "clear" } else if thunder { "thunder" } else { "rain" };
        let list = vec![self.worn().name().to_owned()];
        if self.plugins_hear(Event { text: text.into(), list, ..event(On::Weather) }, None).is_ok() { (rain, thunder) } else { old }
    }

    /// A line typed into the console.
    pub fn console(&mut self, line: &str) {
        match self.plugin_event(On::ServerCommand, None, line) {
            Ok(ev) => _ = crate::command::run(self, None, &ev.text),
            Err(why) => crate::say!("a plugin does not allow this command. {why}"),
        }
    }

    /// What plugins add to the words that may come next in a command.
    pub fn plugin_words(&mut self, id: Option<i32>, line: &str) -> Vec<String> {
        self.plugins_hear(Event { text: line.trim_start_matches('/').into(), ..event(On::Complete) }, id).map_or(Vec::new(), |e| e.list)
    }

    /// Everything in plugins that comes before the first player. Does nothing if that was already done.
    pub fn start_plugins(&mut self) {
        if !std::mem::replace(&mut self.plugins_started, true) {
            _ = self.plugin_event(On::Started, None, "");
        }
    }

    /// After each tick.
    pub(crate) fn tend_plugins(&mut self) {
        let (now, still) = (self.world.env.game_time, self.world.env.still);
        self.start_plugins();
        if !still {
            for (every, on) in [(20, On::Second), (1200, On::Minute)] {
                if now % every == 0 {
                    _ = self.plugin_event(on, None, "");
                }
            }
        }
        self.answer_looks();
        if now % 20 == 0 && self.world.env.plugins.all.iter().any(Plugin::remembers) {
            for what in ["operators", "whitelist", "banned", "known"] {
                let l = self.people_like(what);
                LISTS.lock().unwrap_or_else(|e| e.into_inner()).insert(what, l);
            }
        }
        let hub = self.world.env.plugins.clone();
        for p in hub.all.iter().filter(|p| p.waits()) {
            self.unite();
            _ = call(p, &Call::Event(Event { number: now as f64, ..event(On::Timer) }), Reach::Whole(self));
        }
        // What plugins do here may lead to more. That waits for the next tick, so it cannot go on forever.
        let list: Vec<Waiting> = self.islands_mut().flat_map(|w| std::mem::take(&mut w.for_plugins)).collect();
        for l in list {
            self.plugin_wish(l);
        }
        if self.plugin_timers.iter().any(|t| t.at <= now) {
            let (due, rest) = std::mem::take(&mut self.plugin_timers).into_iter().partition(|t| t.at <= now);
            self.plugin_timers = rest;
            self.unite();
            for t in due {
                let hub = self.world.env.plugins.clone();
                let Some(p) = hub.all.iter().find(|p| p.about.name == t.plugin) else { continue };
                let player = match t.who {
                    // Whoever has left has no timers any more.
                    Some(who) => match self.everybody().into_iter().filter_map(|i| person(self.entity(i)?)).find(|p| p.id == who) {
                        None => continue,
                        p => p,
                    },
                    None => None,
                };
                _ = call(p, &Call::Event(Event { player, text: t.name, number: now as f64, ..event(On::Timer) }), Reach::Whole(self));
            }
        }
        if std::mem::take(&mut self.commands_stale) {
            self.everybody().into_iter().for_each(|id| self.show_commands(id));
        }
        // Islands see what it was when the tick began.
        if std::mem::take(&mut self.plugins_changed) {
            self.world.env.plugin_data = Arc::new(self.plugin_data.clone());
        }
    }

    fn plugin_wish(&mut self, l: Waiting) {
        self.unite();
        match l {
            Waiting::Event(i, ev) => {
                let hub = self.world.env.plugins.clone();
                _ = call(&hub.all[i], &Call::Event(ev), Reach::Whole(self));
            }
            Waiting::Timer(t) => self.plugin_timers.push(t),
            Waiting::Run(t) => _ = crate::command::run(self, None, t.trim_start_matches('/')),
            Waiting::Ask(plugin, a) => {
                let hub = self.world.env.plugins.clone();
                let Some(p) = hub.all.iter().find(|p| p.about.name == plugin) else { return };
                let mut d = Desk { reach: Reach::Whole(self), plugin: &p.about.name, java: Some(p), work: Work::default() };
                if let Err(Stop::Wrong(t)) = d.ask(a) {
                    crate::warning!("what the plugin {plugin} wanted could not be done: {t}");
                }
                d.finish();
            }
            Waiting::Menu(who, name, title, items, lent) => {
                let Some(id) = self.everybody().into_iter().find(|i| self.entity(*i).is_some_and(|e| e.uuid == who)) else { return };
                self.home(id).with_entity(id, |w, e| crate::menu::open_plugin(e, w, name, title, items, lent));
            }
            Waiting::Close(who) => {
                let Some(id) = self.everybody().into_iter().find(|i| self.entity(*i).is_some_and(|e| e.uuid == who)) else { return };
                self.home(id).with_entity(id, |w, e| crate::menu::close(e, w, true));
            }
            Waiting::Send(who, to, name, now) => {
                let Some(id) = self.everybody().into_iter().find(|i| self.entity(*i).is_some_and(|e| e.uuid == who)) else { return };
                let (t, colour) = match self.set_out_as(id, crate::ways::Goal::Spot(to), name, now) {
                    Ok(t) => (t, "gray"),
                    Err(t) => (t, "red"),
                };
                if !t.is_empty() {
                    self.tell_player(id, Compound::new().with("text", t.as_str()).with("color", colour));
                }
            }
        }
    }

    /// Nothing if no plugin has this command.
    pub(crate) fn plugin_command(&mut self, by: Option<i32>, name: &str, rest: &str) -> Option<Result<String, String>> {
        let hub = self.world.env.plugins.clone();
        let p = &hub.all[hub.command(name)?];
        let by = match by {
            Some(b) => Some(person(self.entity(b)?)?),
            None => None,
        };
        Some(match call(p, &Call::Command(Command { by, name: name.into(), rest: rest.into() }), Reach::Whole(self)) {
            Ok(r) => r.map(|a| a.text),
            Err(_) => Err(format!("The plugin {} does not work right now. Nothing was changed", p.about.name)),
        })
    }

    /// Reads plugins made for Paper without running them, and says in the log what will become of them. That takes a moment,
    /// so nobody waits for it.
    pub(crate) fn check_plugins(&self, file: &str) -> Result<String, String> {
        let folder = self.config.plugins.clone().ok_or("This server has no folder for plugins")?;
        if file.is_empty() {
            std::thread::spawn(move || {
                let all = vs_plugin::check::folder(&folder, GAME);
                all.iter().for_each(|r| crate::say!("{}", r.text()));
                crate::say!("{}", sum(&all));
            });
        } else {
            let path = [folder.join(file), std::path::PathBuf::from(file)].into_iter().find(|p| p.is_file()).ok_or(format!("There is no file {file}, neither in the folder for plugins nor from where the server was started"))?;
            std::thread::spawn(move || crate::say!("{}", vs_plugin::check::one(&path, &folder, GAME).text()));
        }
        Ok("Reading, without running anything. What it finds comes in the log".into())
    }

    pub(crate) fn list_plugins(&self) -> String {
        self.world.env.plugins.list()
    }
}
