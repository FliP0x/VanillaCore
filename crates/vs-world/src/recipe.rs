//! Crafting, cooking and the other ways to turn items into items.

use crate::item::{Stack, Value};
use rustc_hash::FxHashMap;
use serde_json::Value as Json;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, OnceLock, RwLock};
use vs_data::ids::{ItemTag, POTION_NAMES, component, item};
use vs_net::{Reader, Writer};
use vs_data::{DataError, data};

/// Items that fit one ingredient.
type Choice = Vec<u16>;

#[derive(Debug)]
struct Shaped {
    name: Arc<str>,
    width: usize,
    height: usize,
    cells: Vec<Option<Choice>>,
    result: Stack,
}

#[derive(Debug)]
enum Loose {
    /// Any order.
    Shapeless(Arc<str>, Vec<Choice>, Stack),
    /// One item changes its kind but keeps its components, such as a dyed shulker box.
    /// If `adds`, several of the material make as many more of the result.
    Transmute { name: Arc<str>, input: Choice, material: Choice, result: Option<u16>, most: usize, adds: bool },
}

#[derive(Clone, Debug)]
pub struct Cooking {
    pub name: Arc<str>,
    pub result: Stack,
    pub time: i32,
    pub experience: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Oven {
    Furnace,
    Blast,
    Smoker,
    Campfire,
}

#[derive(Debug)]
struct Smithing {
    name: Arc<str>,
    template: Choice,
    base: Choice,
    addition: Choice,
    makes: Forged,
}

#[derive(Debug, Clone, Copy)]
enum Forged {
    Item(u16),
    /// A trim with this pattern.
    Trim(u16),
}

/// What one round of a crafting recipe takes, wherever it comes from.
#[derive(Debug)]
pub struct Plan {
    /// Items that fit, and how many. The choosiest come first.
    pub needs: Vec<(Choice, i32)>,
    pub result: Stack,
    /// Whether it needs a crafting table.
    pub large: bool,
}

impl Plan {
    fn new(cells: impl Iterator<Item = Choice>, result: Stack, large: bool) -> Self {
        let mut needs: Vec<(Choice, i32)> = Vec::new();
        for c in cells {
            match needs.iter_mut().find(|n| n.0 == c) {
                Some(n) => n.1 += 1,
                None => needs.push((c, 1)),
            }
        }
        needs.sort_by_key(|n| n.0.len());
        Self { needs, result, large }
    }
}

#[derive(Debug, Default)]
struct Recipes {
    /// By the name of the recipe.
    plans: FxHashMap<String, Plan>,
    /// By one item of the recipe, so that a grid is only compared with recipes it could match.
    shaped: FxHashMap<u16, Vec<Shaped>>,
    loose: FxHashMap<u16, Vec<Loose>>,
    cooking: FxHashMap<(Oven, u16), Cooking>,
    cutting: FxHashMap<u16, Vec<(Arc<str>, Stack)>>,
    smithing: Vec<Smithing>,
    /// By reagent: bottle, potion inside, resulting bottle and potion.
    brewing: FxHashMap<u16, Vec<(u16, u16, Stack)>>,
    /// Burning time in ordinary furnaces, by the name used in items.
    fuel: FxHashMap<String, i32>,
    /// Number of a music disc's song, its length in ticks and its comparator signal.
    songs: FxHashMap<String, (u16, i64, i32)>,
    /// What stonecutters make, in the order clients are told, and whether data packs had a say in it.
    cuts: Vec<(Arc<str>, Choice, Stack)>,
    more_cuts: bool,
    /// What may go into ovens and onto smithing tables because of data packs, by the names that clients know.
    fits: FxHashMap<&'static str, Vec<u16>>,
}

static RECIPES: OnceLock<Recipes> = OnceLock::new();

fn all() -> &'static Recipes {
    RECIPES.get().expect("recipes are loaded at startup")
}

pub fn choice(j: &Json) -> Choice {
    match j {
        Json::Array(a) => a.iter().flat_map(choice).collect(),
        Json::String(s) => match s.strip_prefix('#') {
            Some(t) => data().tagged("item", t.strip_prefix("minecraft:").unwrap_or(t)),
            None => data().item_id(s.strip_prefix("minecraft:").unwrap_or(s)).into_iter().collect(),
        },
        _ => Vec::new(),
    }
}

pub(crate) fn result(j: &Json) -> Stack {
    if j["components"].is_object() && j["components"]["minecraft:suspicious_stew_effects"].is_null() && j["components"]["minecraft:potion_contents"].is_null()
        && let vs_net::nbt::Nbt::Compound(c) = crate::told::json(j)
    {
        return Stack::read_nbt(&c);
    }
    let id = choice(&j["id"]).first().copied().unwrap_or(0);
    let mut s = Stack::new(id, j["count"].as_i64().unwrap_or(1) as i32);
    if let Some(l) = j["components"]["minecraft:suspicious_stew_effects"].as_array() {
        let mut w = vs_net::Writer::new();
        w.varint(l.len() as i32);
        for e in l {
            let kind = data().entry("mob_effect", e["id"].as_str().unwrap_or_default().trim_start_matches("minecraft:")).unwrap_or(0);
            w.varint(kind as i32).varint(e["duration"].as_i64().unwrap_or(160) as i32);
        }
        s.set(component::SUSPICIOUS_STEW_EFFECTS, Value::Raw(w.0.into()));
    }
    s
}

/// The suspicious stew that a flower makes.
pub fn stew_of(flower: u16) -> Option<Stack> {
    all().loose.get(&item::BOWL)?.iter().find_map(|r| match r {
        Loose::Shapeless(_, parts, stew) if stew.is(item::SUSPICIOUS_STEW) && parts.iter().any(|p| p.contains(&flower)) => Some(stew.clone()),
        _ => None,
    }).filter(|_| flower != item::BOWL && !data().item_tag(vs_data::ids::ItemTag::Mushrooms, flower))
}

pub fn load(root: &Path) -> Result<(), DataError> {
    let base = root.join("datagen/generated/data/minecraft/recipe");
    let io = |e| DataError::Io(base.display().to_string(), e);
    let _ = HOME.set(base.clone());
    let mut files = vs_data::files::all(root, "recipe").map_err(io)?;
    // Those of packs come after Mojang's.
    files.sort_by(|a, b| (a.0.contains(':'), &a.0).cmp(&(b.0.contains(':'), &b.0)));
    let mut r = Recipes::default();
    for (name, f) in files {
        match serde_json::from_slice::<Json>(&vs_data::files::read(&f).map_err(io)?) {
            Ok(json) => r.add(&name, &json),
            Err(e) if name.contains(':') => crate::warning!("the recipe {name} cannot be read: {e}"),
            Err(e) => return Err(DataError::Json(name, e)),
        }
    }
    let read = |folder: &str| -> Result<Vec<(String, Json)>, DataError> {
        let dir = root.join("datagen/generated/data/minecraft").join(folder);
        let io = |e| DataError::Io(dir.display().to_string(), e);
        let mut out = Vec::new();
        for (path, _) in vs_data::files::list(&dir).map_err(io)? {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let json = serde_json::from_slice(&vs_data::files::read(&path).map_err(io)?).map_err(|e| DataError::Json(name.clone(), e))?;
            out.push((name, json));
        }
        Ok(out)
    };
    for (name, j) in read("context_int_provider/cooking")? {
        if let Some(t) = j["left"].as_i64() {
            r.fuel.insert(name, t as i32);
        }
    }
    for (name, j) in read("jukebox_song")? {
        let ticks = (j["length_in_seconds"].as_f64().unwrap_or(0.0) * 20.0).ceil() as i64;
        let id = data().entry("jukebox_song", &name).unwrap_or(0);
        r.songs.insert(name, (id, ticks, j["comparator_output"].as_i64().unwrap_or(0) as i32));
    }
    let _ = RECIPES.set(r);
    Ok(())
}

impl Recipes {
    fn add(&mut self, name: &str, j: &Json) {
        let called: Arc<str> = name.into();
        let kind = j["type"].as_str().unwrap_or_default().trim_start_matches("minecraft:");
        let oven = match kind {
            "smelting" => Some(Oven::Furnace),
            "blasting" => Some(Oven::Blast),
            "smoking" => Some(Oven::Smoker),
            "campfire_cooking" => Some(Oven::Campfire),
            _ => None,
        };
        if let Some(oven) = oven {
            let c = Cooking {
                name: called,
                result: result(&j["result"]),
                time: j["cookingtime"].as_i64().unwrap_or(200) as i32,
                experience: j["experience"].as_f64().unwrap_or(0.0) as f32,
            };
            if name.contains(':') {
                self.fits.entry(set_of(oven)).or_default().extend(choice(&j["ingredient"]));
            }
            for i in choice(&j["ingredient"]) {
                self.cooking.insert((oven, i), c.clone());
            }
            return;
        }
        if name.contains(':') && kind.starts_with("smithing") {
            for (n, k) in FORGE.iter().zip(["template", "base", "addition"]) {
                self.fits.entry(n).or_default().extend(choice(&j[k]));
            }
        }
        match kind {
            "crafting_shaped" => {
                let rows: Vec<Vec<char>> = j["pattern"].as_array().into_iter().flatten().map(|r| r.as_str().unwrap_or_default().chars().collect()).collect();
                let width = rows.iter().map(Vec::len).max().unwrap_or(0);
                let cell = |r: &Vec<char>, x: usize| match r.get(x) {
                    None | Some(' ') => None,
                    Some(c) => Some(choice(&j["key"][c.to_string()])),
                };
                let cells: Vec<_> = rows.iter().flat_map(|r| (0..width).map(move |x| cell(r, x))).collect();
                self.plans.insert(name.to_owned(), Plan::new(cells.iter().flatten().cloned(), result(&j["result"]), width > 2 || rows.len() > 2));
                // The rarest ingredient leaves the fewest recipes to compare.
                let key = cells.iter().flatten().min_by_key(|c| c.len()).cloned().unwrap_or_default();
                for k in key {
                    let same = Shaped { name: called.clone(), width, height: rows.len(), cells: cells.clone(), result: result(&j["result"]) };
                    self.shaped.entry(k).or_default().push(same);
                }
            }
            "crafting_shapeless" => {
                let parts: Vec<_> = j["ingredients"].as_array().into_iter().flatten().map(choice).collect();
                self.plans.insert(name.to_owned(), Plan::new(parts.iter().cloned(), result(&j["result"]), parts.len() > 4));
                let key = parts.iter().min_by_key(|c| c.len()).cloned().unwrap_or_default();
                for k in key {
                    self.loose.entry(k).or_default().push(Loose::Shapeless(called.clone(), parts.clone(), result(&j["result"])));
                }
            }
            "crafting_transmute" => {
                let (input, material) = (choice(&j["input"]), choice(&j["material"]));
                let most = j["material_count"]["max"].as_u64().or(j["material_count"].as_u64()).unwrap_or(1) as usize;
                let adds = j["add_material_count_to_result"] == true;
                for k in &material {
                    let result = choice(&j["result"]["id"]).first().copied();
                    self.loose.entry(*k).or_default().push(Loose::Transmute { name: called.clone(), input: input.clone(), material: material.clone(), result, most, adds });
                }
            }
            "stonecutting" => {
                self.more_cuts |= name.contains(':');
                self.cuts.push((called.clone(), choice(&j["ingredient"]), result(&j["result"])));
                for i in choice(&j["ingredient"]) {
                    self.cutting.entry(i).or_default().push((called.clone(), result(&j["result"])));
                }
            }
            "brewing" => {
                let potion = |j: &Json| {
                    let name = j.as_str().unwrap_or_default().trim_start_matches("minecraft:");
                    POTION_NAMES.iter().position(|n| *n == name).map(|i| i as u16)
                };
                let (input, out) = (&j["input"], &j["output"]);
                let Some(from) = potion(&input["potion_contents"]["potions"]) else { return };
                let made = result(out);
                let made = match potion(&out["components"]["minecraft:potion_contents"]["potion"]) {
                    Some(p) => made.with_potion(p),
                    None => made,
                };
                for reagent in choice(&j["reagent"]["item"]) {
                    let list = self.brewing.entry(reagent).or_default();
                    list.extend(choice(&input["item"]).into_iter().map(|i| (i, from, made.clone())));
                }
            }
            "smithing_transform" => self.smithing.push(Smithing {
                name: called,
                template: choice(&j["template"]),
                base: choice(&j["base"]),
                addition: choice(&j["addition"]),
                makes: Forged::Item(result(&j["result"]).item),
            }),
            "smithing_trim" => {
                let name = j["pattern"].as_str().unwrap_or_default().trim_start_matches("minecraft:");
                let Some(pattern) = data().entry("trim_pattern", name) else { return };
                self.smithing.push(Smithing {
                    name: called,
                    template: choice(&j["template"]),
                    base: choice(&j["base"]),
                    addition: choice(&j["addition"]),
                    makes: Forged::Trim(pattern),
                });
            }
            _ => {}
        }
    }
}

pub fn plan(name: &str) -> Option<&'static Plan> {
    all().plans.get(name)
}

pub fn cooked(oven: Oven, s: &Stack) -> Option<&'static Cooking> {
    if ANY.load(Relaxed)
        && let Some(o) = extra().list.iter().find(|o| o.way == Way::Oven(oven) && o.cells[0].as_ref().is_some_and(|n| n.fits(s)))
    {
        return Some(&o.cooking);
    }
    all().cooking.get(&(oven, s.item)).filter(|c| !gone(&c.name))
}

pub fn smelted(s: &Stack) -> Option<&'static Stack> {
    cooked(Oven::Furnace, s).map(|c| &c.result)
}

/// Adds what packs and plugins bring to the recipes that clients are told: what may go into ovens and onto smithing tables, and
/// what stonecutters make.
pub fn tell(packet: &[u8]) -> Vec<u8> {
    told(packet, false)
}

fn told(packet: &[u8], anew: bool) -> Vec<u8> {
    let more = extra();
    let mut sets: FxHashMap<&str, Vec<u16>> = all().fits.clone();
    for o in &more.list {
        let names: &[&'static str] = match &o.way {
            Way::Oven(o) => &[set_of(*o)],
            Way::Forge | Way::Trim(_) => &FORGE,
            _ => continue,
        };
        for (n, c) in names.iter().zip(&o.cells) {
            sets.entry(n).or_default().extend(c.iter().flat_map(|c| &c.items).map(|i| i.item));
        }
    }
    let cuts = anew || all().more_cuts || !more.gone.is_empty() || more.list.iter().any(|o| o.way == Way::Cut);
    if !cuts && sets.is_empty() {
        return packet.to_vec();
    }
    let go = || -> vs_net::Result<Vec<u8>> {
        let mut r = Reader::new(packet);
        let mut w = Writer::new();
        w.varint(r.varint()?);
        let n = r.count(1000)?;
        w.varint(n as i32);
        for _ in 0..n {
            let name = r.str(1000)?;
            let mut items = Vec::new();
            for _ in 0..r.count(1 << 16)? {
                items.push(r.varint()?);
            }
            for i in sets.get(name.trim_start_matches("minecraft:")).into_iter().flatten().map(|i| *i as i32) {
                if !items.contains(&i) {
                    items.push(i);
                }
            }
            w.str(name).varint(items.len() as i32);
            items.iter().for_each(|i| _ = w.varint(*i));
        }
        if !cuts {
            w.bytes(r.remaining());
            return Ok(w.0);
        }
        let own = more.list.iter().filter(|o| o.way == Way::Cut).map(|o| (o.cells[0].iter().flat_map(|c| &c.items).map(|i| i.item).collect(), &o.cooking.result));
        let list: Vec<(Choice, &Stack)> = all().cuts.iter().filter(|c| !more.gone.contains(&*c.0)).map(|c| (c.1.clone(), &c.2)).chain(own).collect();
        w.varint(list.len() as i32);
        for (from, to) in list {
            w.varint(from.len() as i32 + 1);
            from.iter().for_each(|i| _ = w.varint(*i as i32));
            w.varint(data().entry("slot_display", "item_stack").unwrap_or(5) as i32);
            crate::item::write_template(to, &mut w);
        }
        Ok(w.0)
    };
    go().unwrap_or_else(|_| packet.to_vec())
}

const FORGE: [&str; 3] = ["smithing_template", "smithing_base", "smithing_addition"];

/// The name of the list of what may go into an oven.
fn set_of(o: Oven) -> &'static str {
    match o {
        Oven::Furnace => "furnace_input",
        Oven::Blast => "blast_furnace_input",
        Oven::Smoker => "smoker_input",
        Oven::Campfire => "campfire_input",
    }
}

/// What a stonecutter makes of something, in the order the client shows it.
pub fn cut(item: u16) -> Vec<&'static Stack> {
    let mut out: Vec<_> = all().cutting.get(&item).into_iter().flatten().filter(|c| !gone(&c.0)).map(|c| &c.1).collect();
    if ANY.load(Relaxed) {
        out.extend(extra().list.iter().filter(|o| o.way == Way::Cut && o.cells[0].as_ref().is_some_and(|n| n.items.iter().any(|i| i.item == item))).map(|o| &o.cooking.result));
    }
    out
}

pub fn forged(template: &Stack, base: &Stack, addition: &Stack) -> Option<Stack> {
    let fits = |s: &Stack, c: &Choice| !s.is_empty() && c.contains(&s.item);
    if ANY.load(Relaxed)
        && let Some(o) = extra().list.iter().find(|o| o.way == Way::Forge && o.cells.iter().zip([template, base, addition]).all(|(n, s)| n.as_ref().map_or(s.is_empty(), |n| n.fits(s))))
    {
        // What was on the old one stays, and what the new one brings along comes on top.
        let mut out = base.turned_into(o.cooking.result.item);
        out.count = o.cooking.result.count;
        o.cooking.result.components().iter().for_each(|(k, v)| out.set(*k, v.clone()));
        return Some(out);
    }
    let trims = |o: &&&'static Own| matches!(o.way, Way::Trim(_)) && o.cells.iter().zip([template, base, addition]).all(|(n, s)| n.as_ref().map_or(s.is_empty(), |n| n.fits(s)));
    let makes = match ANY.load(Relaxed).then(extra).and_then(|e| e.list.iter().find(trims).map(|o| &o.way)) {
        Some(Way::Trim(p)) => Forged::Trim(*p),
        _ => all().smithing.iter().filter(|r| !gone(&r.name)).find(|r| fits(template, &r.template) && fits(base, &r.base) && fits(addition, &r.addition))?.makes,
    };
    match makes {
        Forged::Item(i) => Some(base.turned_into(i)),
        Forged::Trim(pattern) => {
            let trim = crate::item::trim(trim_material(addition)?, pattern);
            (base.get(component::TRIM) != Some(&trim)).then(|| {
                let mut s = base.with_count(1);
                s.set(component::TRIM, trim);
                s
            })
        }
    }
}

/// The material an ingot or gem trims armour with: `gold_ingot` gives `gold`.
fn trim_material(s: &Stack) -> Option<u16> {
    let name = &s.info().name;
    let fits = |m: &String| name.strip_prefix(m.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('_'));
    data().entries("trim_material").iter().position(fits).map(|i| i as u16)
}

/// What a crafting grid of the given width makes.
pub fn crafted(grid: &[Stack], width: usize) -> Option<Stack> {
    named(grid, width).map(|r| r.1)
}

/// The same, with the name of the recipe if it has one.
pub fn named(grid: &[Stack], width: usize) -> Option<(Option<Arc<str>>, Stack)> {
    let height = grid.len() / width;
    let used = |x: usize, y: usize| !grid[y * width + x].is_empty();
    let columns: Vec<_> = (0..width).filter(|x| (0..height).any(|y| used(*x, y))).collect();
    let rows: Vec<_> = (0..height).filter(|y| (0..width).any(|x| used(x, *y))).collect();
    let (left, right) = (*columns.first()?, *columns.last()?);
    let (top, bottom) = (*rows.first()?, *rows.last()?);
    let (w, h) = (right - left + 1, bottom - top + 1);
    let at = |x: usize, y: usize| &grid[(top + y) * width + left + x];
    let items: Vec<&Stack> = grid.iter().filter(|s| !s.is_empty()).collect();

    if ANY.load(Relaxed) {
        // The one that was added last comes first, as in Paper.
        for o in extra().list.iter().rev() {
            let fits = match o.way {
                Way::Shaped if (o.width, o.height) == (w, h) => {
                    let all = |mirrored: bool| (0..h).all(|y| (0..w).all(|x| o.cells[y * w + if mirrored { w - 1 - x } else { x }].as_ref().map_or(at(x, y).is_empty(), |n| n.fits(at(x, y)))));
                    all(false) || all(true)
                }
                Way::Loose if o.cells.len() == items.len() => all_placed(&o.cells, &items, 0),
                _ => false,
            };
            if fits {
                return Some((Some(o.cooking.name.clone()), o.cooking.result.clone()));
            }
        }
    }
    for s in &items {
        for r in all().shaped.get(&s.item).into_iter().flatten().filter(|r| r.width == w && r.height == h && !gone(&r.name)) {
            let fits = |mirrored: bool| {
                (0..h).all(|y| {
                    (0..w).all(|x| {
                        let want = &r.cells[y * w + if mirrored { w - 1 - x } else { x }];
                        let have = at(x, y);
                        want.as_ref().map_or(have.is_empty(), |c| !have.is_empty() && c.contains(&have.item))
                    })
                })
            };
            if fits(false) || fits(true) {
                return Some((Some(r.name.clone()), r.result.clone()));
            }
        }
    }
    for s in &items {
        for r in all().loose.get(&s.item).into_iter().flatten() {
            match r {
                Loose::Shapeless(name, parts, result) if parts.len() == items.len() && !gone(name) && matches(parts, &items) => return Some((Some(name.clone()), result.clone())),
                Loose::Transmute { name, input, material, result, most, adds } if !gone(name) && (2..=most + 1).contains(&items.len()) => {
                    let Some(n) = items.iter().position(|i| input.contains(&i.item)) else { continue };
                    if items.iter().enumerate().any(|(i, m)| i != n && !material.contains(&m.item)) {
                        continue;
                    }
                    let from = items[n];
                    if *adds {
                        // Maps without anything on them cannot be copied.
                        return from.get(component::MAP_ID).map(|_| (Some(name.clone()), from.with_count(items.len() as i32)));
                    }
                    // Without a new kind, or when nothing would change, the recipe is of no use.
                    if let Some(result) = result.filter(|r| *r != from.item) {
                        return Some((Some(name.clone()), from.turned_into(result)));
                    }
                }
                _ => {}
            }
        }
    }
    dyed(&items).or_else(|| if (w, h) == (3, 3) { imbued(&items) } else { None }).or_else(|| special(grid, width)).map(|s| (None, s))
}

/// Dyes and the one other item among them.
fn with_dyes<'a>(items: &[&'a Stack]) -> Option<(&'a Stack, Vec<usize>)> {
    let mut rest = items.iter().filter(|s| crate::menu::dye_of(s).is_none());
    let (one, None) = (*rest.next()?, rest.next()) else { return None };
    let dyes: Vec<usize> = items.iter().filter_map(|s| crate::menu::dye_of(s)).map(|d| d as usize).collect();
    (!dyes.is_empty()).then_some((one, dyes))
}

/// `DyedItemColor.applyDyes`: leather takes on the mean colour, as bright as the dyes are on average.
fn dyed(items: &[&Stack]) -> Option<Stack> {
    const RGB: [i32; 16] = [
        16383998, 16351261, 13061821, 3847130, 16701501, 8439583, 15961002, 4673362, 10329495, 1481884, 8991416, 3949738, 8606770, 6192150,
        11546150, 1908001,
    ];
    let (on, dyes) = with_dyes(items)?;
    if !matches!(
        on.item,
        item::LEATHER_HELMET | item::LEATHER_CHESTPLATE | item::LEATHER_LEGGINGS | item::LEATHER_BOOTS | item::LEATHER_HORSE_ARMOR | item::WOLF_ARMOR
    ) {
        return None;
    }
    let old = match on.get(component::DYED_COLOR) {
        Some(Value::Raw(b)) if b.len() == 4 => Some(i32::from_be_bytes([b[0], b[1], b[2], b[3]])),
        _ => None,
    };
    let (mut sum, mut bright, mut n) = ([0; 3], 0, 0);
    for c in old.into_iter().chain(dyes.iter().map(|d| RGB[*d])) {
        let part = [c >> 16 & 255, c >> 8 & 255, c & 255];
        bright += part.into_iter().max().unwrap_or(0);
        sum = std::array::from_fn(|i| sum[i] + part[i]);
        n += 1;
    }
    let mean = sum.map(|s| s / n);
    let (want, have) = (bright as f32 / n as f32, mean.into_iter().max().unwrap_or(0) as f32);
    let rgb = mean.into_iter().fold(0, |a, c| a << 8 | (c as f32 * want / have) as i32 & 255);
    let mut out = on.with_count(1);
    out.set(component::DYED_COLOR, Value::Raw(rgb.to_be_bytes().to_vec().into()));
    Some(out)
}

/// Eight arrows around a lingering potion.
fn imbued(items: &[&Stack]) -> Option<Stack> {
    let [a, b, c, d, potion, e, f, g, h] = items else { return None };
    if !potion.is(item::LINGERING_POTION) || ![a, b, c, d, e, f, g, h].iter().all(|s| s.is(item::ARROW)) {
        return None;
    }
    let mut out = Stack::new(item::TIPPED_ARROW, 8);
    if let Some(p) = potion.get(component::POTION_CONTENTS) {
        out.set(component::POTION_CONTENTS, p.clone());
    }
    Some(out)
}

/// Recipes that no recipe book shows (`Recipe.isSpecial`).
pub fn special(grid: &[Stack], width: usize) -> Option<Stack> {
    let items: Vec<&Stack> = grid.iter().filter(|s| !s.is_empty()).collect();
    match items.len() {
        0 | 1 => return None,
        2 => {
            if let Some(s) = repaired(&items).or_else(|| banner_copy(&items)).or_else(|| shield(&items)) {
                return Some(s);
            }
        }
        4 if width == 3 => {
            if let Some(s) = pot(grid) {
                return Some(s);
            }
        }
        9 if items[4].tag(ItemTag::ExtendableMaps) && items.iter().enumerate().all(|(i, s)| i == 4 || s.is(item::PAPER)) => {
            return Some(crate::maps::plan_growth(items[4]));
        }
        _ => {}
    }
    book_copy(&items).or_else(|| rocket(&items)).or_else(|| star(&items)).or_else(|| faded(&items))
}

/// How many patterns a banner or shield has.
fn patterns(s: &Stack) -> i32 {
    match s.get(component::BANNER_PATTERNS) {
        Some(Value::Raw(b)) => Reader::new(b).varint().unwrap_or(0),
        _ => 0,
    }
}

fn banner_copy(items: &[&Stack]) -> Option<Stack> {
    let [a, b] = items else { return None };
    if a.item != b.item || !a.tag(ItemTag::Banners) || patterns(a).max(patterns(b)) > 6 {
        return None;
    }
    match (patterns(a) > 0, patterns(b) > 0) {
        (true, false) => Some(a.with_count(1)),
        (false, true) => Some(b.with_count(1)),
        _ => None,
    }
}

fn shield(items: &[&Stack]) -> Option<Stack> {
    let [a, b] = items else { return None };
    let (shield, banner) = if a.is(item::SHIELD) { (a, b) } else { (b, a) };
    if !shield.is(item::SHIELD) || !banner.tag(ItemTag::Banners) || patterns(shield) > 0 {
        return None;
    }
    let colour = banner.info().name.strip_suffix("_banner").and_then(|c| crate::menu::COLOURS.iter().position(|x| *x == c))?;
    let mut out = shield.with_count(1);
    match banner.get(component::BANNER_PATTERNS) {
        Some(p) => out.set(component::BANNER_PATTERNS, p.clone()),
        None => out.unset(component::BANNER_PATTERNS),
    }
    let mut w = Writer::new();
    w.varint(colour as i32);
    out.set(component::BASE_COLOR, Value::Raw(w.0.into()));
    Some(out)
}

/// Sherds or bricks behind, left, right and in front.
fn pot(grid: &[Stack]) -> Option<Stack> {
    let sides = [1, 3, 5, 7].map(|i| &grid[i]);
    if grid.len() != 9 || !sides.iter().all(|s| s.tag(ItemTag::DecoratedPotIngredients)) {
        return None;
    }
    let mut out = Stack::new(item::DECORATED_POT, 1);
    out.set(component::POT_DECORATIONS, crate::block_entity::pot_component(&sides.map(|s| s.item)));
    Some(out)
}

/// Where in a written book its generation stands, and what it is.
fn generation(book: &[u8]) -> Option<(usize, i32)> {
    let mut r = Reader::new(book);
    let mut before = Writer::new();
    before.str(r.str(32).ok()?);
    let filtered = r.bool().ok()?;
    before.bool(filtered);
    if filtered {
        before.str(r.str(32).ok()?);
    }
    before.str(r.str(32767).ok()?);
    Some((before.0.len(), r.varint().ok()?))
}

fn book_copy(items: &[&Stack]) -> Option<Stack> {
    let mut books = items.iter().filter(|s| s.is(item::WRITTEN_BOOK));
    let (book, None) = (books.next()?, books.next()) else { return None };
    if items.iter().any(|s| !s.is(item::WRITTEN_BOOK) && !s.tag(ItemTag::BookCloningTarget)) {
        return None;
    }
    let Some(Value::Raw(b)) = book.get(component::WRITTEN_BOOK_CONTENT) else { return None };
    let (at, age) = generation(b).filter(|g| (0..=1).contains(&g.1))?;
    let mut text = b.to_vec();
    text[at] = age as u8 + 1;
    let mut out = book.with_count(items.len() as i32 - 1);
    out.set(component::WRITTEN_BOOK_CONTENT, Value::Raw(text.into()));
    Some(out)
}

const FIREWORK_RGB: [i32; 16] = [
    15790320, 15435844, 12801229, 6719955, 14602026, 4312372, 14188952, 4408131, 11250603, 2651799, 8073150, 2437522, 5320730, 3887386, 11743532,
    1973019,
];

fn rocket(items: &[&Stack]) -> Option<Stack> {
    let (mut paper, mut powder, mut stars) = (0, 0, Vec::new());
    for s in items {
        match s.item {
            item::PAPER => paper += 1,
            item::GUNPOWDER => powder += 1,
            item::FIREWORK_STAR => stars.push(match s.get(component::FIREWORK_EXPLOSION) {
                Some(Value::Raw(b)) => b.to_vec(),
                _ => vec![0; 5],
            }),
            _ => return None,
        }
    }
    if paper != 1 || !(1..=3).contains(&powder) {
        return None;
    }
    let mut w = Writer::new();
    w.varint(powder).varint(stars.len() as i32);
    stars.iter().for_each(|s| _ = w.bytes(s));
    let mut out = Stack::new(item::FIREWORK_ROCKET, 3);
    out.set(component::FIREWORKS, Value::Raw(w.0.into()));
    Some(out)
}

fn star(items: &[&Stack]) -> Option<Stack> {
    let (mut powder, mut trail, mut twinkle, mut shape, mut dyes) = (0, 0, 0, None, Vec::new());
    for s in items {
        let form = match s.item {
            item::GUNPOWDER => {
                powder += 1;
                continue;
            }
            item::DIAMOND => {
                trail += 1;
                continue;
            }
            item::GLOWSTONE_DUST => {
                twinkle += 1;
                continue;
            }
            item::FIRE_CHARGE => 1,
            item::GOLD_NUGGET => 2,
            item::FEATHER => 4,
            _ if s.tag(ItemTag::Skulls) => 3,
            _ => {
                dyes.push(crate::menu::dye_of(s)?);
                continue;
            }
        };
        if shape.replace(form).is_some() {
            return None;
        }
    }
    if powder != 1 || trail > 1 || twinkle > 1 || dyes.is_empty() {
        return None;
    }
    let mut w = Writer::new();
    w.varint(shape.unwrap_or(0)).varint(dyes.len() as i32);
    dyes.iter().for_each(|d| _ = w.i32(FIREWORK_RGB[*d as usize]));
    w.varint(0).bool(trail > 0).bool(twinkle > 0);
    let mut out = Stack::new(item::FIREWORK_STAR, 1);
    out.set(component::FIREWORK_EXPLOSION, Value::Raw(w.0.into()));
    Some(out)
}

fn faded(items: &[&Stack]) -> Option<Stack> {
    let (star, dyes) = with_dyes(items)?;
    if !star.is(item::FIREWORK_STAR) {
        return None;
    }
    let old = match star.get(component::FIREWORK_EXPLOSION) {
        Some(Value::Raw(b)) => b.to_vec(),
        _ => vec![0; 5],
    };
    let mut r = Reader::new(&old);
    let shape = r.varint().ok()?;
    let mut list = || -> Option<Vec<i32>> { (0..r.count(1024).ok()?).map(|_| r.i32().ok()).collect() };
    let colours = list()?;
    list()?;
    let (trail, twinkle) = (r.bool().ok()?, r.bool().ok()?);
    let mut w = Writer::new();
    w.varint(shape).varint(colours.len() as i32);
    colours.iter().for_each(|c| _ = w.i32(*c));
    w.varint(dyes.len() as i32);
    dyes.iter().for_each(|d| _ = w.i32(FIREWORK_RGB[*d]));
    w.bool(trail).bool(twinkle);
    let mut out = star.with_count(1);
    out.set(component::FIREWORK_EXPLOSION, Value::Raw(w.0.into()));
    Some(out)
}

/// Whether every part finds an item of its own.
fn matches(parts: &[Choice], items: &[&Stack]) -> bool {
    fn place(parts: &[Choice], items: &[&Stack], taken: u16) -> bool {
        let Some((first, rest)) = parts.split_first() else { return true };
        (0..items.len()).any(|i| taken >> i & 1 == 0 && first.contains(&items[i].item) && place(rest, items, taken | 1 << i))
    }
    place(parts, items, 0)
}

fn repaired(items: &[&Stack]) -> Option<Stack> {
    let [a, b] = items else { return None };
    if a.item != b.item || a.count != 1 || b.count != 1 || a.max_damage() == 0 {
        return None;
    }
    let max = a.max_damage();
    let left = (max - a.damage()) + (max - b.damage()) + max * 5 / 100;
    let mut out = Stack::new(a.item, 1);
    out.set_damage((max - left).max(0));
    // Only curses survive.
    let curse = |e: &(u16, i32)| data().entries("enchantment").get(e.0 as usize).is_some_and(|n| n.ends_with("_curse"));
    let mut kept: Vec<(u16, i32)> = Vec::new();
    for e in a.enchantments().iter().chain(b.enchantments()).filter(|e| curse(e)) {
        match kept.iter_mut().find(|k| k.0 == e.0) {
            Some(k) => k.1 = k.1.max(e.1),
            None => kept.push(*e),
        }
    }
    if !kept.is_empty() {
        out.set(component::ENCHANTMENTS, Value::Levels(kept));
    }
    Some(out)
}

/// What stays in the grid after an item was used up, such as an empty bucket.
/// What stays behind of one item that went into crafting `made` (`Recipe.getRemainingItems`).
pub fn left_of(s: &Stack, made: &Stack) -> Stack {
    let copied = made.tag(ItemTag::Banners) && patterns(s) > 0 || made.is(item::WRITTEN_BOOK) && s.is(item::WRITTEN_BOOK);
    if copied { s.with_count(1) } else { remainder(s.item) }
}

pub fn remainder(item: u16) -> Stack {
    data().items[item as usize].remainder.map_or(Stack::EMPTY, |i| Stack::new(i, 1))
}

pub fn brews_with(reagent: u16) -> bool {
    all().brewing.contains_key(&reagent)
}

pub fn is_bottle(s: &Stack) -> bool {
    !s.is_empty() && matches!(s.item, item::POTION | item::SPLASH_POTION | item::LINGERING_POTION | item::GLASS_BOTTLE)
}

/// What a bottle becomes when brewed with a reagent.
pub fn brewed(s: &Stack, reagent: u16) -> Option<Stack> {
    let potion = s.potion()?;
    let list = all().brewing.get(&reagent)?;
    list.iter().find(|r| s.is(r.0) && r.1 == potion).map(|r| r.2.clone())
}

pub fn fuel_time(name: &str) -> i32 {
    let name = name.rsplit(['/', ':']).next().unwrap_or(name);
    all().fuel.get(name).copied().unwrap_or(0)
}

pub fn song(name: &str) -> Option<(u16, i64, i32)> {
    all().songs.get(name).copied()
}

pub fn can_smelt(kind: Oven, s: &Stack) -> bool {
    cooked(kind, s).is_some()
}

pub fn can_forge(place: usize, s: &Stack) -> bool {
    ANY.load(Relaxed) && extra().list.iter().any(|o| o.way == Way::Forge && o.cells[place].as_ref().is_some_and(|n| n.fits(s)))
        || all().smithing.iter().any(|r| [&r.template, &r.base, &r.addition][place].contains(&s.item))
}

// ---- those of plugins ----

/// Where Mojang's recipes are, for plugins that want to read them all.
static HOME: OnceLock<std::path::PathBuf> = OnceLock::new();
/// Whether a plugin has changed anything. Mostly none has, and then nothing below costs anything.
static ANY: AtomicBool = AtomicBool::new(false);
static EXTRA: RwLock<Option<Arc<Extra>>> = RwLock::new(None);

#[derive(Clone, Default)]
struct Extra {
    /// They stay for as long as the server runs, because the rest of the game holds on to recipes without counting.
    list: Vec<&'static Own>,
    gone: rustc_hash::FxHashSet<String>,
}

#[derive(Debug, PartialEq)]
enum Way {
    Shaped,
    Loose,
    Oven(Oven),
    Forge,
    /// Puts this pattern on armor.
    Trim(u16),
    Cut,
}

#[derive(Debug)]
struct Own {
    way: Way,
    width: usize,
    height: usize,
    cells: Vec<Option<Need>>,
    /// The name, the result, and time and experience for ovens.
    cooking: Cooking,
}

#[derive(Debug)]
struct Need {
    items: Vec<Stack>,
    /// Whether everything about the item counts, and not just its kind.
    exact: bool,
}

impl Need {
    fn fits(&self, s: &Stack) -> bool {
        !s.is_empty() && self.items.iter().any(|i| if self.exact { i.same(s) } else { i.item == s.item })
    }
}

fn all_placed(cells: &[Option<Need>], items: &[&Stack], taken: u16) -> bool {
    let Some((first, rest)) = cells.split_first() else { return true };
    (0..items.len()).any(|i| taken >> i & 1 == 0 && first.as_ref().is_some_and(|n| n.fits(items[i])) && all_placed(rest, items, taken | 1 << i))
}

fn extra() -> Arc<Extra> {
    EXTRA.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

fn gone(name: &str) -> bool {
    ANY.load(Relaxed) && extra().gone.contains(name)
}

fn change(f: impl FnOnce(&mut Extra)) {
    let mut now = EXTRA.write().unwrap_or_else(|e| e.into_inner());
    let mut new = now.as_deref().cloned().unwrap_or_default();
    f(&mut new);
    ANY.store(!new.list.is_empty() || !new.gone.is_empty(), Relaxed);
    *now = Some(Arc::new(new));
}

/// Adds the recipe of a plugin. One of the same name is replaced.
pub fn add(c: &vs_net::nbt::Compound) -> Result<(), String> {
    let name = c.str("key").ok_or("a recipe needs a name")?;
    let result = c.compound("result").map_or(Stack::EMPTY, Stack::read_nbt);
    let way = match c.str("way").unwrap_or_default() {
        "trim" => Way::Trim(data().entry("trim_pattern", c.str("pattern").unwrap_or_default().trim_start_matches("minecraft:")).ok_or("there is no such pattern")?),
        _ if result.is_empty() => return Err("a recipe needs a result".into()),
        "shaped" => Way::Shaped,
        "loose" => Way::Loose,
        "smelting" => Way::Oven(Oven::Furnace),
        "blasting" => Way::Oven(Oven::Blast),
        "smoking" => Way::Oven(Oven::Smoker),
        "campfire" => Way::Oven(Oven::Campfire),
        "forge" => Way::Forge,
        "cut" => Way::Cut,
        o => return Err(format!("there are no recipes of the kind {o}")),
    };
    let cells: Vec<_> = c
        .list("cells")
        .iter()
        .map(|n| {
            let n = n.as_compound()?;
            let items: Vec<Stack> = n.list("items").iter().filter_map(|i| i.as_compound()).map(Stack::read_nbt).collect();
            (!items.is_empty()).then(|| Need { items, exact: n.int("exact") == Some(1) })
        })
        .collect();
    let (width, height) = (c.int("width").unwrap_or(1) as usize, c.int("height").unwrap_or(1) as usize);
    let right = match way {
        Way::Shaped => width * height == cells.len() && (1..=9).contains(&cells.len()),
        Way::Loose => (1..=9).contains(&cells.len()),
        Way::Oven(_) | Way::Cut => cells.len() == 1,
        Way::Forge | Way::Trim(_) => cells.len() == 3,
    };
    if !right {
        return Err("the recipe has the wrong size".into());
    }
    let cooking = Cooking { name: name.into(), result, time: c.int("time").unwrap_or(200).max(1) as i32, experience: c.float("xp").unwrap_or(0.0) as f32 };
    {
        crate::book::add(crate::book::New {
            name,
            place: match way {
                Way::Oven(Oven::Furnace) => 1,
                Way::Oven(Oven::Blast) => 2,
                Way::Oven(Oven::Smoker) => 3,
                Way::Oven(_) | Way::Forge | Way::Trim(_) | Way::Cut => 4,
                _ => 0,
            },
            size: if way == Way::Shaped { (width, height) } else { (0, 0) },
            cells: cells.iter().map(|c| c.as_ref().map(|n| (n.items.clone(), n.exact))).collect(),
            result: cooking.result.clone(),
            group: c.str("group").unwrap_or_default(),
            category: c.str("category").unwrap_or_default(),
            time: cooking.time,
            experience: cooking.experience,
            quiet: false,
        });
    }
    let own: &'static Own = Box::leak(Box::new(Own { way, width, height, cells, cooking }));
    change(|e| {
        e.list.retain(|o| &*o.cooking.name != name);
        e.list.push(own);
    });
    Ok(())
}

/// Takes a recipe away: one of a plugin, or one of Mojang's until the server stops.
pub fn remove(name: &str) {
    change(|e| {
        let before = e.list.len();
        e.list.retain(|o| &*o.cooking.name != name);
        crate::book::forget(name);
        if e.list.len() == before {
            e.gone.insert(name.trim_start_matches("minecraft:").to_owned());
        }
    });
}

/// Everything as Mojang made it again, or nothing left at all.
pub fn reset(empty: bool) {
    change(|e| {
        *e = Extra::default();
        if empty {
            e.gone = written().into_iter().map(|w| w.0).collect();
        }
    });
}

/// Mojang's recipes as they are written, with their names.
pub fn written() -> Vec<(String, Arc<[u8]>)> {
    let Some(base) = HOME.get() else { return Vec::new() };
    let mut out = Vec::new();
    let mut folders = vec![base.clone()];
    while let Some(dir) = folders.pop() {
        for (path, folder) in vs_data::files::list(&dir).unwrap_or_default() {
            if folder {
                folders.push(path);
            } else if let Ok(d) = vs_data::files::read(&path) {
                out.push((path.file_stem().unwrap_or_default().to_string_lossy().into_owned(), d));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[test]
fn recipes_of_plugins() {
    crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
    let s = |n: &str| Stack::new(data().item_id(n).unwrap(), 1);
    let cell = |n: &str| Compound::new().with("items", vec![Nbt::from(crate::told::nbt(&s(n)))]);
    use vs_net::nbt::{Compound, Nbt};
    let c = Compound::new().with("key", "test:a").with("way", "loose").with("cells", vec![Nbt::from(cell("bedrock")), Nbt::from(cell("barrier"))]).with("result", crate::told::nbt(&s("elytra")));
    add(&c).unwrap();
    let grid = [s("barrier"), Stack::EMPTY, Stack::EMPTY, s("bedrock")];
    assert_eq!(crafted(&grid, 2).map(|r| r.item), data().item_id("elytra"));
    remove("test:a");
    assert!(crafted(&grid, 2).is_none());
    let (stone, before) = (data().item_id("stone").unwrap(), cut(data().item_id("stone").unwrap()).len());
    add(&Compound::new().with("key", "test:b").with("way", "cut").with("cells", vec![Nbt::from(cell("stone"))]).with("result", crate::told::nbt(&s("elytra")))).unwrap();
    assert_eq!((cut(stone).len(), cut(stone).last().map(|s| s.item)), (before + 1, data().item_id("elytra")));
    // A trim that a plugin puts in the place of Mojang's.
    let on = || forged(&s("vex_armor_trim_smithing_template"), &s("iron_helmet"), &s("gold_ingot"));
    let theirs = on().unwrap();
    remove("minecraft:vex_armor_trim_smithing_template_smithing_trim");
    assert!(on().is_none());
    let three = vec![Nbt::from(cell("vex_armor_trim_smithing_template")), Nbt::from(cell("iron_helmet")), Nbt::from(cell("gold_ingot"))];
    add(&Compound::new().with("key", "minecraft:vex_armor_trim_smithing_template_smithing_trim").with("way", "trim").with("pattern", "minecraft:vex").with("cells", three)).unwrap();
    assert!(on().unwrap().same(&theirs));
    reset(false);
}

/// What stonecutters make has to come in the order in which Mojang's server tells it, or a click makes something else.
#[test]
fn cuts_in_order() {
    crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
    let all = std::fs::read("../../reference/26.4.1/gamedata/packets.bin").unwrap();
    let (mut rest, mut packets) = (&all[..], Vec::new());
    while let Some((n, tail)) = rest.split_first_chunk::<4>() {
        let (p, tail) = tail.split_at(u32::from_be_bytes(*n) as usize);
        packets.push(p);
        rest = tail;
    }
    // Only how a kind of item is written may differ: as a list instead of a tag.
    let results = |p: &[u8]| {
        let mut r = Reader::new(p);
        r.varint().unwrap();
        for _ in 0..r.count(1000).unwrap() {
            r.str(1000).unwrap();
            for _ in 0..r.count(1 << 16).unwrap() {
                r.varint().unwrap();
            }
        }
        let n = r.count(1 << 20).unwrap();
        (n, r.remaining().to_vec())
    };
    let (theirs, ours) = (results(packets[2]), results(&told(packets[2], true)));
    assert_eq!(theirs.0, ours.0);
    let at = theirs.1.iter().zip(&ours.1).position(|(a, b)| a != b);
    assert_eq!(at, None, "{:?} {:?}", at.map(|i| &theirs.1[i.saturating_sub(12)..i + 12]), at.map(|i| &ours.1[i.saturating_sub(12)..i + 12]));
}
