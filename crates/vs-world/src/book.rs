//! The recipe book: which recipes a player knows, and laying one out with a click.

use crate::entity::Entity;
use crate::item::Stack;
use crate::menu::{Menu, OWN};
use rustc_hash::FxHashMap;
use serde_json::Value as Json;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::OnceLock;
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
    let raw = std::fs::read(&file).map_err(|e| DataError::Io(file.display().to_string(), e))?;
    let mut l = Library::default();
    l.read(&mut Reader::new(&raw)).map_err(|e| DataError::Io(file.display().to_string(), std::io::Error::other(e.to_string())))?;
    let mut folders = vec![root.join("datagen/generated/data/minecraft/advancement/recipes")];
    while let Some(dir) = folders.pop() {
        let io = |e| DataError::Io(dir.display().to_string(), e);
        for f in std::fs::read_dir(&dir).map_err(io)? {
            let path = f.map_err(io)?.path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let json: Json = serde_json::from_slice(&std::fs::read(&path).map_err(io)?).map_err(|e| DataError::Json(path.display().to_string(), e))?;
            l.learn(&json);
        }
    }
    for v in l.by_item.values_mut() {
        v.sort_unstable();
        v.dedup();
    }
    _ = LIBRARY.set(l);
    Ok(())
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
    swam: bool,
}

impl Default for Book {
    fn default() -> Self {
        Self { known: BTreeSet::new(), fresh: BTreeSet::new(), looks: [(false, false); 4], items: vec![0; 41], swam: false }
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
        let names = |s: &BTreeSet<u16>| s.iter().map(|r| Nbt::from(format!("minecraft:{}", library().recipes[*r as usize].name).as_str())).collect::<Vec<_>>();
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
                out.extend(library().names.get(name).copied());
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

    /// Teaches a recipe or all (`*`), or takes them away. How many changed, and what to tell the client.
    pub fn change(&mut self, name: &str, give: bool) -> Option<(usize, Option<Writer>)> {
        let l = library();
        let all: BTreeSet<u16> = if name == "*" { (0..l.recipes.len() as u16).collect() } else { [*l.names.get(name)?].into() };
        let n = self.known.len();
        if give {
            let w = self.teach(all);
            return Some((self.known.len() - n, w));
        }
        let gone: Vec<u16> = all.into_iter().filter(|r| self.known.remove(r)).collect();
        gone.iter().for_each(|r| _ = self.fresh.remove(r));
        let shown: Vec<u16> = gone.iter().flat_map(|r| l.recipes[*r as usize].shown.iter().copied()).collect();
        let mut w = Writer::packet(play_out::RECIPE_BOOK_REMOVE);
        w.varint(shown.len() as i32);
        shown.iter().for_each(|s| _ = w.varint(*s as i32));
        Some((gone.len(), (!gone.is_empty()).then_some(w)))
    }

    fn add_packet(&self, which: &BTreeSet<u16>, all: bool) -> Writer {
        let l = library();
        let shown: Vec<(u16, u16)> = which.iter().flat_map(|r| l.recipes[*r as usize].shown.iter().map(|s| (*r, *s))).collect();
        let mut w = Writer::packet(play_out::RECIPE_BOOK_ADD);
        w.varint(shown.len() as i32);
        for (r, s) in shown {
            let notify = !all && l.recipes[r as usize].notify;
            w.bytes(&l.shown[s as usize].entry).u8(notify as u8 | (self.fresh.contains(&r) as u8) << 1);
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

    pub fn looked_at(&mut self, shown: i32) {
        if let Some(s) = library().shown.get(shown as usize) {
            self.fresh.remove(&s.recipe);
        }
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
    if !changed.is_empty() {
        let full = p.book.items.iter().filter(|i| **i != 0).count();
        new.extend(l.by_fullness.iter().filter(|f| full >= f.0).map(|f| f.1));
    }
    if !new.is_empty()
        && let Some(w) = p.book.teach(new)
    {
        p.send(&w);
    }
    changed.retain(|i| *i != 0);
    if !changed.is_empty() && w.env.achievements {
        let all = p.book.items.iter().copied().filter(|i| *i != 0).collect();
        crate::advance::did(e, w, &crate::advance::Feat::Has { new: changed, all });
    }
}

/// Learns a recipe by using it.
pub fn made(e: &mut Entity, grid: &[Stack], width: usize) {
    let p = e.p();
    let l = library();
    let fits = |r: &u16| l.recipes[*r as usize].place == 0 && !p.book.known.contains(r) && l.recipes[*r as usize].matches(grid, width);
    if let Some(r) = (0..l.recipes.len() as u16).find(fits)
        && let Some(w) = p.book.teach([r])
    {
        p.send(&w);
    }
}

/// The same for a recipe by its name.
pub fn teach_making(e: &mut Entity, name: &str) {
    let l = library();
    let p = e.p();
    if let Some(r) = l.names.get(name).copied()
        && !p.book.known.contains(&r)
        && let Some(w) = p.book.teach([r])
    {
        p.send(&w);
    }
}

pub fn names() -> impl Iterator<Item = &'static str> {
    library().names.keys().map(|n| &**n)
}

pub fn knows_making(b: &Book, name: &str) -> bool {
    library().names.get(name).is_some_and(|r| b.known.contains(r))
}

/// Whether the player knows a recipe for what lies in the grid.
pub fn knows(b: &Book, grid: &[Stack], width: usize) -> bool {
    b.known.iter().map(|r| &library().recipes[*r as usize]).any(|r| r.place == 0 && r.matches(grid, width))
}

/// `Inventory.isUsableForCrafting`.
pub fn usable(s: &Stack) -> bool {
    !s.is_empty() && s.damage() == 0 && s.enchantments().is_empty() && s.get(component::CUSTOM_NAME).is_none()
}

/// The preview of a recipe the player lacks something for.
pub fn ghost(menu: u8, shown: i32) -> Option<Writer> {
    let mut w = Writer::packet(play_out::PLACE_GHOST_RECIPE);
    w.varint(menu as i32).bytes(&library().shown.get(shown as usize)?.display);
    Some(w)
}

/// The recipe behind a display, if the player knows it and the screen is right for it.
pub fn wanted(b: &Book, m: &Menu, shown: i32) -> Option<&'static Recipe> {
    let l = library();
    let n = l.shown.get(usize::try_from(shown).ok()?)?.recipe;
    let r = &l.recipes[n as usize];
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
