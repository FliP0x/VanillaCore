//! The recipe book: which recipes a player knows, and laying one out with a click.

use crate::entity::Entity;
use crate::item::Stack;
use crate::menu::{Menu, OWN};
use vs_plugin::kit::Event;
use crate::rare::{self, Rare};
use rustc_hash::FxHashMap;
use serde_json::Value as Json;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{OnceLock, RwLock};
use vs_data::ids::{component, menu as id, play_out};
use vs_data::{DataError, data};
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Writer};

/// One way a recipe is shown. Clients refer to them by number.
#[derive(Debug)]
struct Shown {
    recipe: u16,
    /// What the book holds about it, and what a preview needs, both ready to send.
    entry: Vec<u8>,
    display: Vec<u8>,
}

#[derive(Debug)]
pub struct Recipe {
    name: String,
    notify: bool,
    /// The kind of screen: 0 crafting, 1 furnace, 2 blast furnace, 3 smoker.
    place: u8,
    /// Zero without a fixed shape.
    width: usize,
    height: usize,
    /// Items that fit, for each ingredient.
    parts: Vec<Vec<u16>>,
    /// For each cell of the shape: the number of its ingredient.
    cells: Vec<Option<u8>>,
    shown: Vec<u16>,
}

#[derive(Debug, Default)]
struct Library {
    shown: Vec<Shown>,
    recipes: Vec<Recipe>,
    names: FxHashMap<String, u16>,
    /// What teaches a recipe.
    by_item: FxHashMap<u16, Vec<u16>>,
    by_water: Vec<u16>,
    by_fullness: Vec<(usize, u16)>,
    at_start: Vec<u16>,
}

static LIBRARY: OnceLock<Library> = OnceLock::new();

fn library() -> &'static Library {
    LIBRARY.get().expect("recipes are loaded at startup")
}

pub fn load(root: &Path) -> Result<(), DataError> {
    let file = root.join("gamedata/recipe_book.bin");
    let raw = vs_data::files::read(&file).map_err(|e| DataError::Io(file.display().to_string(), e))?;
    let mut l = Library::default();
    l.read(&mut Reader::new(&raw)).map_err(|e| DataError::Io(file.display().to_string(), std::io::Error::other(e.to_string())))?;
    let mut folders = vec![root.join("datagen/generated/data/minecraft/advancement/recipes")];
    while let Some(dir) = folders.pop() {
        let io = |e| DataError::Io(dir.display().to_string(), e);
        for (path, folder) in vs_data::files::list(&dir).map_err(io)? {
            if folder {
                folders.push(path);
                continue;
            }
            let json: Json = serde_json::from_slice(&vs_data::files::read(&path).map_err(io)?).map_err(|e| DataError::Json(path.display().to_string(), e))?;
            l.learn(&json);
        }
    }
    for v in l.by_item.values_mut() {
        v.sort_unstable();
        v.dedup();
    }
    _ = LIBRARY.set(l);
    for (name, f) in vs_data::files::all(root, "recipe").unwrap_or_default() {
        if name.contains(':') && let Some(j) = vs_data::files::read(&f).ok().and_then(|d| serde_json::from_slice::<Json>(&d).ok()) {
            New::read(&name, &j).into_iter().for_each(add);
        }
    }
    Ok(())
}

/// Recipes of data packs and plugins, which come behind those of the game and keep their numbers as long as the server runs.
#[derive(Default)]
struct Added {
    recipes: Vec<&'static Recipe>,
    shown: Vec<&'static Shown>,
    names: FxHashMap<String, u16>,
    groups: Vec<String>,
}

static ADDED: RwLock<Option<Added>> = RwLock::new(None);

fn added<R>(f: impl FnOnce(&Added) -> R) -> Option<R> {
    ADDED.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(f)
}

fn recipe(n: u16) -> Option<&'static Recipe> {
    let l = library();
    l.recipes.get(n as usize).or_else(|| added(|a| a.recipes.get(n as usize - l.recipes.len()).copied())?)
}

fn shown(n: usize) -> Option<&'static Shown> {
    let l = library();
    l.shown.get(n).or_else(|| added(|a| a.shown.get(n - l.shown.len()).copied())?)
}

fn find(name: &str) -> Option<u16> {
    library().names.get(name).copied().or_else(|| added(|a| a.names.get(name).copied())?)
}

fn count() -> u16 {
    (library().recipes.len() + added(|a| a.recipes.len()).unwrap_or(0)) as u16
}

/// A recipe that the book does not have yet.
pub struct New<'a> {
    pub name: &'a str,
    /// The screen: 0 crafting, 1 furnace, 2 blast furnace, 3 smoker, and above that those without a book.
    pub place: u8,
    /// Zero without a shape.
    pub size: (usize, usize),
    /// What fits into each cell, and whether any of that kind does.
    pub cells: Vec<Option<(Vec<Stack>, bool)>>,
    pub result: Stack,
    pub group: &'a str,
    pub category: &'a str,
    /// For ovens.
    pub time: i32,
    pub experience: f32,
    pub quiet: bool,
}

impl<'a> New<'a> {
    fn read(name: &'a str, j: &'a Json) -> Option<Self> {
        let cell = |j: &Json| {
            let l: Vec<Stack> = crate::recipe::choice(j).into_iter().map(|i| Stack::new(i, 1)).collect();
            (!l.is_empty()).then_some((l, false))
        };
        let (place, size, cells) = match plain(&j["type"]) {
            "crafting_shaped" => {
                let rows: Vec<Vec<char>> = j["pattern"].as_array()?.iter().map(|r| r.as_str().unwrap_or_default().chars().collect()).collect();
                let width = rows.iter().map(Vec::len).max()?;
                let at = |r: &Vec<char>, x: usize| r.get(x).filter(|c| **c != ' ').and_then(|c| cell(&j["key"][c.to_string()]));
                (0, (width, rows.len()), rows.iter().flat_map(|r| (0..width).map(move |x| at(r, x))).collect())
            }
            "crafting_shapeless" => (0, (0, 0), j["ingredients"].as_array()?.iter().map(cell).collect()),
            "smelting" => (1, (0, 0), vec![cell(&j["ingredient"])]),
            "blasting" => (2, (0, 0), vec![cell(&j["ingredient"])]),
            "smoking" => (3, (0, 0), vec![cell(&j["ingredient"])]),
            "campfire_cooking" | "stonecutting" | "smithing_transform" | "smithing_trim" | "crafting_transmute" => (4, (0, 0), Vec::new()),
            _ => return None,
        };
        let usual = if place == 2 { 100 } else { 200 };
        Some(New {
            name,
            place,
            size,
            cells,
            result: crate::recipe::result(&j["result"]),
            group: j["group"].as_str().unwrap_or_default(),
            category: j["category"].as_str().unwrap_or_default(),
            time: j["cookingtime"].as_i64().unwrap_or(usual) as i32,
            experience: j["experience"].as_f64().unwrap_or(0.0) as f32,
            quiet: j["show_notification"] == false,
        })
    }

    /// `RecipeDisplay` in the words of the network.
    fn display(&self) -> Vec<u8> {
        let kind = |w: &mut Writer, n: &str| _ = w.varint(data().entry("slot_display", n).unwrap_or(0) as i32);
        let stack = |w: &mut Writer, s: &Stack| {
            kind(w, "item_stack");
            crate::item::write_template(s, w);
        };
        let item = |w: &mut Writer, n: u16| {
            kind(w, "item");
            w.varint(n as i32);
        };
        let need = |w: &mut Writer, c: &Option<(Vec<Stack>, bool)>| match c {
            None => kind(w, "empty"),
            Some((l, exact)) => {
                kind(w, "composite");
                w.varint(l.len() as i32);
                l.iter().for_each(|s| if *exact { stack(w, s) } else { item(w, s.item) });
            }
        };
        let mut w = Writer::new();
        match self.place {
            0 => {
                w.varint((self.size.0 > 0) as i32);
                if self.size.0 > 0 {
                    w.varint(self.size.0 as i32).varint(self.size.1 as i32);
                }
                w.varint(self.cells.len() as i32);
                self.cells.iter().for_each(|c| need(&mut w, c));
                stack(&mut w, &self.result);
                item(&mut w, vs_data::ids::item::CRAFTING_TABLE);
            }
            _ => {
                w.varint(2);
                need(&mut w, self.cells.first().unwrap_or(&None));
                kind(&mut w, "any_fuel");
                stack(&mut w, &self.result);
                item(&mut w, [vs_data::ids::item::FURNACE, vs_data::ids::item::BLAST_FURNACE, vs_data::ids::item::SMOKER][(self.place as usize - 1).min(2)]);
                w.varint(self.time).f32(self.experience);
            }
        }
        w.0
    }

    fn category(&self) -> i32 {
        // As Mojang counts them: four for crafting, three for furnaces, two for blast furnaces, one for smokers.
        match (self.place, self.category) {
            (0, "building") => 0,
            (0, "redstone") => 1,
            (0, "equipment") => 2,
            (0, _) => 3,
            (1, "food") => 4,
            (1, "blocks") => 5,
            (1, _) => 6,
            (2, "blocks") => 7,
            (2, _) => 8,
            _ => 9,
        }
    }
}

/// Puts a recipe of a data pack or a plugin into the book. One of the same name is replaced.
pub fn add(new: New) {
    let (l, mut all) = (library(), ADDED.write().unwrap_or_else(|e| e.into_inner()));
    let all = all.get_or_insert_default();
    let n = all.names.get(new.name).copied().unwrap_or((l.recipes.len() + all.recipes.len()) as u16);
    let old = all.recipes.get(n as usize - l.recipes.len()).copied();
    let (mut parts, mut cells): (Vec<Vec<u16>>, _) = (Vec::new(), Vec::new());
    for c in &new.cells {
        cells.push(c.as_ref().map(|c| {
            parts.push(c.0.iter().map(|s| s.item).collect());
            parts.len() as u8 - 1
        }));
    }
    let mut r = Recipe { name: new.name.to_owned(), notify: !new.quiet, place: new.place, width: new.size.0, height: new.size.1, parts, cells, shown: Vec::new() };
    if new.place < 4 {
        let (at, display) = (old.and_then(|o| o.shown.first().copied()).unwrap_or((l.shown.len() + all.shown.len()) as u16), new.display());
        let mut w = Writer::new();
        w.varint(at as i32).bytes(&display);
        let group = (!new.group.is_empty()).then(|| {
            all.groups.iter().position(|g| g == new.group).unwrap_or_else(|| {
                all.groups.push(new.group.to_owned());
                all.groups.len() - 1
            })
        });
        // Far behind the groups of the game.
        w.varint(group.map_or(0, |g| g as i32 + 100_001)).varint(new.category());
        w.bool(true).varint(r.parts.len() as i32);
        for p in &r.parts {
            w.varint(p.len() as i32 + 1);
            p.iter().for_each(|i| _ = w.varint(*i as i32));
        }
        r.shown.push(at);
        let s: &'static Shown = Box::leak(Box::new(Shown { recipe: n, entry: w.0, display }));
        match all.shown.get_mut(at as usize - l.shown.len()) {
            Some(o) => *o = s,
            None => all.shown.push(s),
        }
    }
    // Where more than the kind of an item counts, nobody lays it out with a click.
    if new.cells.iter().flatten().any(|c| c.1) {
        r.parts.clear();
        r.cells.clear();
    }
    let r: &'static Recipe = Box::leak(Box::new(r));
    match all.recipes.get_mut(n as usize - l.recipes.len()) {
        Some(o) => *o = r,
        None => all.recipes.push(r),
    }
    all.names.insert(new.name.to_owned(), n);
}

/// Takes one of those away again.
pub fn forget(name: &str) {
    if let Some(all) = ADDED.write().unwrap_or_else(|e| e.into_inner()).as_mut() {
        all.names.remove(name);
    }
}

fn plain(s: &Json) -> &str {
    s.as_str().unwrap_or_default().trim_start_matches("minecraft:")
}

impl Library {
    fn read(&mut self, r: &mut Reader) -> vs_net::Result<()> {
        while r.u8()? == 1 {
            let name = r.str(1000)?.to_owned();
            let notify = r.bool()?;
            let (place, width, height) = (r.u8()?, r.u8()? as usize, r.u8()? as usize);
            let mut parts = Vec::new();
            for _ in 0..r.count(64)? {
                let n = r.count(4096)?;
                parts.push((0..n).map(|_| Ok(r.varint()? as u16)).collect::<vs_net::Result<Vec<_>>>()?);
            }
            let n = r.count(64)?;
            let cells = (0..n).map(|_| Ok(r.u8()?.checked_sub(1))).collect::<vs_net::Result<Vec<_>>>()?;
            let mut bytes = || {
                let n = r.count(1 << 20)?;
                (0..n).map(|_| r.u8()).collect::<vs_net::Result<Vec<_>>>()
            };
            let (entry, display) = (bytes()?, bytes()?);
            let recipe = *self.names.entry(name.clone()).or_insert_with(|| {
                self.recipes.push(Recipe { name, notify, place, width, height, parts, cells, shown: Vec::new() });
                self.recipes.len() as u16 - 1
            });
            self.recipes[recipe as usize].shown.push(self.shown.len() as u16);
            self.shown.push(Shown { recipe, entry, display });
        }
        Ok(())
    }

    /// Takes the conditions from one of the advancements that teach recipes.
    fn learn(&mut self, j: &Json) {
        for r in j["rewards"]["recipes"].as_array().into_iter().flatten() {
            let Some(r) = self.names.get(plain(r)).copied() else { continue };
            for c in j["criteria"].as_object().into_iter().flat_map(|c| c.values()) {
                let with = &c["conditions"];
                match plain(&c["trigger"]) {
                    "tick" => self.at_start.push(r),
                    "enter_block" => self.by_water.push(r),
                    "inventory_changed" => {
                        if let Some(n) = with["slots"]["occupied"]["min"].as_u64() {
                            self.by_fullness.push((n as usize, r));
                        }
                        for i in with["items"].as_array().into_iter().flatten() {
                            for i in crate::recipe::choice(&i["items"]) {
                                self.by_item.entry(i).or_default().push(r);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// What one player knows.
#[derive(Clone, Debug)]
pub struct Book {
    known: BTreeSet<u16>,
    /// Not looked at yet.
    fresh: BTreeSet<u16>,
    /// Open and filtered, for each kind of screen.
    looks: [(bool, bool); 4],
    /// Items in the inventory a tick ago.
    items: Vec<u16>,
    /// The same with all that is special about them, if an advancement looks at that.
    seen: Vec<Stack>,
    swam: bool,
}

impl Default for Book {
    fn default() -> Self {
        Self { known: BTreeSet::new(), fresh: BTreeSet::new(), looks: [(false, false); 4], items: vec![0; 41], seen: Vec::new(), swam: false }
    }
}

const LOOKS: [(&str, &str); 4] = [
    ("isGuiOpen", "isFilteringCraftable"),
    ("isFurnaceGuiOpen", "isFurnaceFilteringCraftable"),
    ("isBlastingFurnaceGuiOpen", "isBlastingFurnaceFilteringCraftable"),
    ("isSmokerGuiOpen", "isSmokerFilteringCraftable"),
];

impl Book {
    pub fn save(&self) -> Compound {
        let mut c = Compound::new();
        for ((open, filter), (a, b)) in self.looks.iter().zip(LOOKS) {
            c.set(a, *open);
            c.set(b, *filter);
        }
        let names = |s: &BTreeSet<u16>| s.iter().filter_map(|r| Some(Nbt::from(crate::packs::full(&recipe(*r)?.name).as_str()))).collect::<Vec<_>>();
        c.with("recipes", names(&self.known)).with("toBeDisplayed", names(&self.fresh))
    }

    pub fn load(&mut self, c: &Compound) {
        for (l, (a, b)) in self.looks.iter_mut().zip(LOOKS) {
            *l = (c.int(a) == Some(1), c.int(b) == Some(1));
        }
        let read = |k: &str| {
            let mut out = BTreeSet::new();
            for n in c.list(k) {
                let name = n.as_str().unwrap_or_default().trim_start_matches("minecraft:");
                out.extend(find(name));
            }
            out
        };
        self.known = read("recipes");
        self.fresh = read("toBeDisplayed");
    }

    /// Everything a player needs to know when joining.
    pub fn introduce(&self) -> [Writer; 2] {
        let mut a = Writer::packet(play_out::RECIPE_BOOK_SETTINGS);
        self.looks.iter().for_each(|(open, filter)| _ = a.bool(*open).bool(*filter));
        (a, self.add_packet(&self.known, true)).into()
    }

    /// The names of all known ones.
    pub fn names(&self) -> impl Iterator<Item = &'static str> {
        self.known.iter().filter_map(|r| Some(recipe(*r)?.name.as_str()))
    }

    /// Teaches a recipe or all (`*`), or takes them away. How many changed, and what to tell the client.
    pub fn change(&mut self, name: &str, give: bool) -> Option<(usize, Option<Writer>)> {
        let all: BTreeSet<u16> = if name == "*" { (0..count()).collect() } else { [find(name)?].into() };
        let n = self.known.len();
        if give {
            let w = self.teach(all);
            return Some((self.known.len() - n, w));
        }
        let gone: Vec<u16> = all.into_iter().filter(|r| self.known.remove(r)).collect();
        gone.iter().for_each(|r| _ = self.fresh.remove(r));
        let shown: Vec<u16> = gone.iter().filter_map(|r| recipe(*r)).flat_map(|r| r.shown.iter().copied()).collect();
        let mut w = Writer::packet(play_out::RECIPE_BOOK_REMOVE);
        w.varint(shown.len() as i32);
        shown.iter().for_each(|s| _ = w.varint(*s as i32));
        Some((gone.len(), (!gone.is_empty()).then_some(w)))
    }

    fn add_packet(&self, which: &BTreeSet<u16>, all: bool) -> Writer {
        let all_shown: Vec<(u16, &Recipe, &Shown)> = which.iter().filter_map(|r| Some((*r, recipe(*r)?))).flat_map(|(n, r)| r.shown.iter().filter_map(move |s| Some((n, r, shown(*s as usize)?)))).collect();
        let mut w = Writer::packet(play_out::RECIPE_BOOK_ADD);
        w.varint(all_shown.len() as i32);
        for (n, r, s) in all_shown {
            w.bytes(&s.entry).u8((!all && r.notify) as u8 | (self.fresh.contains(&n) as u8) << 1);
        }
        w.bool(all);
        w
    }

    /// Teaches recipes. Returns what to tell the client.
    fn teach(&mut self, list: impl IntoIterator<Item = u16>) -> Option<Writer> {
        let new: BTreeSet<u16> = list.into_iter().filter(|r| self.known.insert(*r)).collect();
        if new.is_empty() {
            return None;
        }
        self.fresh.extend(&new);
        Some(self.add_packet(&new, false))
    }

    pub fn change_looks(&mut self, r: &mut Reader) -> vs_net::Result<()> {
        let kind = r.varint()?;
        if let Some(l) = self.looks.get_mut(kind as usize) {
            *l = (r.bool()?, r.bool()?);
        }
        Ok(())
    }

    pub fn looked_at(&mut self, n: i32) {
        if let Some(s) = shown(n as usize) {
            self.fresh.remove(&s.recipe);
        }
    }
}

/// Teaches a player recipes that plugins do not mind.
fn learned(e: &mut Entity, w: &mut crate::world::World, mut list: Vec<u16>) {
    if rare::on(Rare::Recipe) {
        list.sort_unstable();
        list.dedup();
        list.retain(|r| {
            !e.p().book.known.contains(r) && {
                let ev = Event { screen: recipe(*r).map(|r| r.name.clone()).unwrap_or_default(), ..rare::about(e) };
                w.rare(Some(e), Rare::Recipe, ev).is_some()
            }
        });
    }
    let p = e.p();
    if let Some(w) = p.book.teach(list) {
        p.send(&w);
    }
}

/// Every tick: learns from what is new in the inventory.
pub fn tick(e: &mut Entity, w: &mut crate::world::World) {
    let wet = e.in_water();
    let p = e.p();
    let l = library();
    let mut new: Vec<u16> = Vec::new();
    if p.book.known.is_empty() {
        new.extend(&l.at_start);
    }
    if wet && !p.book.swam {
        new.extend(&l.by_water);
    }
    p.book.swam = wet;
    let mut changed = Vec::new();
    for (old, s) in p.book.items.iter_mut().zip(&p.inv.slots) {
        let now = if s.is_empty() { 0 } else { s.item };
        if *old != now {
            *old = now;
            changed.push(now);
            new.extend(l.by_item.get(&now).into_iter().flatten());
        }
    }
    if crate::advance::by_looks() {
        p.book.seen.resize(41, Stack::EMPTY);
        for (old, s) in p.book.seen.iter_mut().zip(&p.inv.slots) {
            if old != s {
                *old = s.clone();
                changed.push(s.item);
            }
        }
    }
    if !changed.is_empty() {
        let full = p.book.items.iter().filter(|i| **i != 0).count();
        new.extend(l.by_fullness.iter().filter(|f| full >= f.0).map(|f| f.1));
    }
    if !new.is_empty() {
        learned(e, w, new);
    }
    changed.retain(|i| *i != 0);
    if !changed.is_empty() && w.env.achievements {
        let all = e.p().book.items.iter().copied().filter(|i| *i != 0).collect();
        crate::advance::did(e, w, &crate::advance::Feat::Has { new: changed, all });
    }
}

/// Learns a recipe by using it.
pub fn made(e: &mut Entity, w: &mut crate::world::World, grid: &[Stack], width: usize) {
    let p = e.p();
    let fits = |r: &u16| !p.book.known.contains(r) && recipe(*r).is_some_and(|r| r.place == 0 && r.matches(grid, width));
    if let Some(r) = (0..count()).find(fits) {
        learned(e, w, vec![r]);
    }
}

/// The same for a recipe by its name.
pub fn teach_making(e: &mut Entity, w: &mut crate::world::World, name: &str) {
    let p = e.p();
    if let Some(r) = find(name)
        && !p.book.known.contains(&r)
    {
        learned(e, w, vec![r]);
    }
}

pub fn names() -> impl Iterator<Item = &'static str> {
    library().names.keys().map(|n| &**n).chain(added(|a| a.recipes.iter().filter(|r| a.names.contains_key(&r.name)).map(|r| &*r.name).collect::<Vec<_>>()).unwrap_or_default())
}

pub fn knows_making(b: &Book, name: &str) -> bool {
    find(name).is_some_and(|r| b.known.contains(&r))
}

/// Whether the player knows a recipe for what lies in the grid.
pub fn knows(b: &Book, grid: &[Stack], width: usize) -> bool {
    b.known.iter().filter_map(|r| recipe(*r)).any(|r| r.place == 0 && r.matches(grid, width))
}

/// `Inventory.isUsableForCrafting`.
pub fn usable(s: &Stack) -> bool {
    !s.is_empty() && s.damage() == 0 && s.enchantments().is_empty() && s.get(component::CUSTOM_NAME).is_none()
}

/// The preview of a recipe the player lacks something for.
pub fn ghost(menu: u8, n: i32) -> Option<Writer> {
    let mut w = Writer::packet(play_out::PLACE_GHOST_RECIPE);
    w.varint(menu as i32).bytes(&shown(n as usize)?.display);
    Some(w)
}

/// The recipe behind a display, if the player knows it and the screen is right for it.
/// What a recipe on the screen is called, if somebody knows it.
pub fn name_shown(b: &Book, n: i32) -> Option<String> {
    let n = shown(usize::try_from(n).ok()?)?.recipe;
    recipe(n).filter(|_| b.known.contains(&n)).map(|r| r.name.clone())
}

pub fn wanted(b: &Book, m: &Menu, n: i32) -> Option<&'static Recipe> {
    let n = shown(usize::try_from(n).ok()?)?.recipe;
    let r = recipe(n)?;
    let place = match m.kind {
        OWN | id::CRAFTING => 0,
        id::FURNACE => 1,
        id::BLAST_FURNACE => 2,
        id::SMOKER => 3,
        _ => return None,
    };
    (b.known.contains(&n) && r.place == place && !r.parts.is_empty()).then_some(r)
}

/// Finds an item for each ingredient, so that every one can be taken `n` times.
fn assign(parts: &[Vec<u16>], have: &[(u16, i32)], n: i32) -> Option<Vec<usize>> {
    fn find(i: usize, parts: &[Vec<u16>], have: &[(u16, i32)], n: i32, got: &mut Vec<Option<usize>>, tried: &mut u32) -> bool {
        for (k, (item, count)) in have.iter().enumerate() {
            if tried.checked_shr(k as u32).unwrap_or(0) & 1 == 1 || !parts[i].contains(item) {
                continue;
            }
            *tried |= 1u32.checked_shl(k as u32).unwrap_or(0);
            let users: Vec<usize> = (0..parts.len()).filter(|j| got[*j] == Some(k)).collect();
            if (users.len() as i32 + 1) * n <= *count {
                got[i] = Some(k);
                return true;
            }
            // Somebody else may be happy with another item.
            for u in users {
                if find(u, parts, have, n, got, tried) {
                    got[i] = Some(k);
                    return true;
                }
            }
        }
        false
    }
    let mut got = vec![None; parts.len()];
    for i in 0..parts.len() {
        if !find(i, parts, have, n, &mut got, &mut 0) {
            return None;
        }
    }
    got.into_iter().collect()
}

impl Recipe {
    /// Only items that some ingredient accepts, with their number.
    pub fn useful<'a>(&self, stacks: impl Iterator<Item = &'a Stack>) -> Vec<(u16, i32)> {
        let mut out: Vec<(u16, i32)> = Vec::new();
        for s in stacks.filter(|s| usable(s) && self.parts.iter().any(|p| p.contains(&s.item))) {
            match out.iter_mut().find(|h| h.0 == s.item) {
                Some(h) => h.1 += s.count,
                None => out.push((s.item, s.count)),
            }
        }
        out
    }

    /// How often the recipe could be made at once.
    pub fn most(&self, have: &[(u16, i32)]) -> i32 {
        let (mut low, mut high) = (0, have.iter().map(|h| h.1).max().unwrap_or(0));
        while low < high {
            let n = (low + high + 1) / 2;
            if assign(&self.parts, have, n).is_some() { low = n } else { high = n - 1 }
        }
        low
    }

    /// Which item goes into each cell of a grid when made `n` times, and how often that is possible after all.
    pub fn plan(&self, have: &[(u16, i32)], n: i32, width: usize, height: usize) -> Option<(Vec<(usize, u16)>, i32)> {
        let mut n = n;
        let mut got = assign(&self.parts, have, n)?;
        let limit = got.iter().map(|k| data().items[have[*k].0 as usize].max_stack as i32).min().unwrap_or(n);
        if limit < n {
            n = limit;
            got = assign(&self.parts, have, n)?;
        }
        let at = self.spread(width, height)?;
        Some((at.into_iter().zip(&self.cells).filter_map(|(at, c)| Some((at, have[got[(*c)? as usize]].0))).collect(), n))
    }

    /// `PlaceRecipeHelper`: small shapes go to the middle of the grid.
    fn spread(&self, width: usize, height: usize) -> Option<Vec<usize>> {
        let (w, h) = if self.width == 0 { (width, height) } else { (self.width, self.height) };
        if w > width || h > height || self.cells.len() > width * height {
            return None;
        }
        // Only shapes less than half as large leave a margin.
        let margin = |of: usize, all: usize| if 2 * of < all { (all - of) / 2 } else { 0 };
        let (left, top) = (margin(w, width), margin(h, height));
        Some((0..self.cells.len()).map(|i| (top + i / w) * width + left + i % w).collect())
    }

    pub fn matches(&self, grid: &[Stack], width: usize) -> bool {
        let filled = |i: &usize| !grid[*i].is_empty();
        let used: Vec<usize> = (0..grid.len()).filter(filled).collect();
        if used.is_empty() {
            return false;
        }
        if self.width == 0 {
            if used.len() != self.parts.len() {
                return false;
            }
            let mut have: Vec<(u16, i32)> = Vec::new();
            for i in &used {
                match have.iter_mut().find(|h| h.0 == grid[*i].item) {
                    Some(h) => h.1 += 1,
                    None => have.push((grid[*i].item, 1)),
                }
            }
            return assign(&self.parts, &have, 1).is_some();
        }
        let span = |f: fn(usize, usize) -> usize| {
            let all = used.iter().map(|i| f(*i, width));
            (all.clone().min().unwrap_or(0), all.max().unwrap_or(0))
        };
        let ((x0, x1), (y0, y1)) = (span(|i, w| i % w), span(|i, w| i / w));
        if x1 - x0 + 1 != self.width || y1 - y0 + 1 != self.height {
            return false;
        }
        let fits = |turned: bool| {
            (0..self.cells.len()).all(|i| {
                let (x, y) = (i % self.width, i / self.width);
                let s = &grid[(y0 + y) * width + x0 + if turned { self.width - 1 - x } else { x }];
                self.cells[i].map_or(s.is_empty(), |c| !s.is_empty() && self.parts[c as usize].contains(&s.item))
            })
        };
        fits(false) || fits(true)
    }
}
