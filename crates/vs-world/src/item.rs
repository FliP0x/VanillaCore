//! Stacks of items.

use bytes::Bytes;
use vs_data::ids::{COMPONENT_NAMES, ItemTag, component, item};
use vs_data::{ItemInfo, data};
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Result, Writer};

/// Some items of one kind. A count of zero is an empty slot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stack {
    pub item: u16,
    pub count: i32,
    /// Differences from the item's default components, ordered by id. Nearly always empty.
    comps: Option<Box<Vec<(u8, Value)>>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A default component that this stack lacks.
    Removed,
    /// `damage`, `repair_cost`.
    Int(i32),
    /// `enchantments`, `stored_enchantments`: id and level.
    Levels(Vec<(u16, i32)>),
    /// `container`: one entry per slot. `bundle_contents` and `charged_projectiles`: just the items.
    Items(Vec<Stack>),
    /// Everything the server only passes on, as sent over the network.
    Raw(Bytes),
}

impl Stack {
    pub const EMPTY: Stack = Stack { item: 0, count: 0, comps: None };

    pub fn new(item: u16, count: i32) -> Self {
        if item == 0 || count <= 0 { Self::EMPTY } else { Self { item, count, comps: None } }
    }

    pub fn is_empty(&self) -> bool {
        self.count <= 0
    }

    #[inline]
    pub fn is(&self, item: u16) -> bool {
        self.count > 0 && self.item == item
    }

    pub fn tag(&self, t: ItemTag) -> bool {
        self.count > 0 && data().item_tag(t, self.item)
    }

    #[inline]
    pub fn info(&self) -> &'static ItemInfo {
        &data().items[self.item as usize]
    }

    pub fn get(&self, id: u8) -> Option<&Value> {
        self.comps.as_ref()?.iter().find(|c| c.0 == id).map(|c| &c.1)
    }

    pub fn set(&mut self, id: u8, v: Value) {
        let list = self.comps.get_or_insert_default();
        match list.binary_search_by_key(&id, |c| c.0) {
            Ok(i) => list[i].1 = v,
            Err(i) => list.insert(i, (id, v)),
        }
    }

    /// Goes back to the item's default for one component.
    pub fn unset(&mut self, id: u8) {
        if let Some(list) = &mut self.comps {
            list.retain(|c| c.0 != id);
            if list.is_empty() {
                self.comps = None;
            }
        }
    }

    pub fn components(&self) -> &[(u8, Value)] {
        self.comps.as_ref().map_or(&[], |c| c)
    }

    pub fn max_damage(&self) -> i32 {
        if matches!(self.get(component::UNBREAKABLE), Some(Value::Raw(_))) { 0 } else { self.info().max_damage }
    }

    pub fn damage(&self) -> i32 {
        match self.get(component::DAMAGE) {
            Some(Value::Int(d)) => *d,
            _ => 0,
        }
    }

    pub fn set_damage(&mut self, d: i32) {
        if d == 0 { self.unset(component::DAMAGE) } else { self.set(component::DAMAGE, Value::Int(d)) }
    }

    pub fn max_stack(&self) -> i32 {
        // A damaged item, or one that can be, never stacks: such items have a size of one by default.
        self.info().max_stack
    }

    pub fn enchantments(&self) -> &[(u16, i32)] {
        match self.get(component::ENCHANTMENTS) {
            Some(Value::Levels(l)) => l,
            _ => &[],
        }
    }

    pub fn enchantment(&self, id: Option<u16>) -> i32 {
        self.enchantments().iter().find(|e| Some(e.0) == id).map_or(0, |e| e.1)
    }

    pub fn enchantment_named(&self, name: &str) -> i32 {
        if self.comps.is_none() { 0 } else { self.enchantment(data().entry("enchantment", name)) }
    }

    /// `isSameItemSameComponents`.
    pub fn same(&self, o: &Stack) -> bool {
        self.is_empty() && o.is_empty() || !self.is_empty() && !o.is_empty() && self.item == o.item && self.comps == o.comps
    }

    pub fn with_count(&self, count: i32) -> Stack {
        if count <= 0 { Self::EMPTY } else { Stack { count, ..self.clone() } }
    }

    /// One item of another kind with the same components.
    pub fn turned_into(&self, item: u16) -> Stack {
        Stack { item, ..self.with_count(1) }
    }

    /// Takes up to `n` items off this stack.
    pub fn split(&mut self, n: i32) -> Stack {
        let n = n.min(self.count);
        let out = self.with_count(n);
        self.shrink(n);
        out
    }

    pub fn shrink(&mut self, n: i32) {
        self.count -= n;
        if self.count <= 0 {
            *self = Self::EMPTY;
        }
    }

    pub fn take(&mut self) -> Stack {
        std::mem::take(self)
    }

    /// Adds as much of `from` as fits, up to `limit` items in total. Returns whether anything moved.
    pub fn absorb(&mut self, from: &mut Stack, limit: i32) -> bool {
        let limit = limit.min(from.max_stack());
        if from.is_empty() || !self.is_empty() && !self.same(from) {
            return false;
        }
        let n = from.count.min(limit - self.count);
        if n <= 0 {
            return false;
        }
        if self.is_empty() {
            *self = from.with_count(n);
        } else {
            self.count += n;
        }
        from.shrink(n);
        true
    }

    /// The optional item stack of most packets.
    pub fn write(&self, w: &mut Writer) {
        if self.is_empty() {
            w.varint(0);
            return;
        }
        w.varint(self.count).varint(self.item as i32);
        let (gone, set): (Vec<_>, Vec<_>) = self.components().iter().partition(|c| c.1 == Value::Removed);
        w.varint(set.len() as i32).varint(gone.len() as i32);
        for (id, v) in set {
            w.varint(*id as i32);
            v.write(*id, w);
        }
        gone.iter().for_each(|(id, _)| _ = w.varint(*id as i32));
    }

    /// Reads a stack whose components have a length in front, as creative players send them.
    pub fn read_untrusted(r: &mut Reader) -> Result<Stack> {
        let count = r.varint()?;
        if count <= 0 {
            return Ok(Self::EMPTY);
        }
        let id = r.varint()?;
        let known = id > 0 && (id as usize) < data().items.len();
        let mut s = Stack { item: if known { id as u16 } else { 0 }, count: if known { count } else { 0 }, comps: None };
        let (set, gone) = (r.count(4096)?, r.count(4096)?);
        for _ in 0..set {
            let id = r.varint()?;
            let len = r.count(1 << 20)?;
            s.set(id as u8, Value::parse(id as u8, r.bytes(len)?)?);
        }
        for _ in 0..gone {
            s.set(r.varint()? as u8, Value::Removed);
        }
        Ok(s)
    }
}

/// The component of a trimmed piece of armour.
pub fn trim(material: u16, pattern: u16) -> Value {
    let mut w = Writer::new();
    w.varint(material as i32 + 1);
    w.varint(pattern as i32 + 1);
    Value::Raw(w.0.into())
}

/// Before the name of a component whose bytes are only good for this version. Those of 26.3 had no number.
const RAW: &str = "vanillacore:5141:";

/// The bytes of a component as 26.3 had them, for this version.
fn moved(id: u8, raw: Vec<u8>) -> Option<Value> {
    use vs_data::moved;
    let mut r = Reader::new(&raw);
    Some(match id {
        component::POT_DECORATIONS => {
            let mut sides = [0; 4];
            for s in &mut sides {
                if r.bool().ok()? {
                    *s = moved::item(r.varint().ok()?)?;
                    // Its count, and nothing special about it.
                    let (Ok(_), Ok(0), Ok(0)) = (r.varint(), r.varint(), r.varint()) else { return None };
                }
            }
            crate::block_entity::pot_component(&sides)
        }
        component::BUNDLE_CONTENTS | component::CHARGED_PROJECTILES => Value::Items(read_templates(&mut r, 0, true).ok()?),
        component::SULFUR_CUBE_CONTENT => {
            let list = [&[1u8][..], &raw].concat();
            read_templates(&mut Reader::new(&list), 0, true).ok()?.pop()?.as_content()
        }
        component::BEES => Value::Raw(crate::blocks::hive::Hive::from_component(&raw).component().into()),
        component::TOOLTIP_DISPLAY => {
            let mut w = Writer::new();
            w.bool(true).bool(r.bool().ok()?);
            let n = r.count(256).ok()?;
            w.varint(n as i32);
            for _ in 0..n {
                w.varint(moved::component(r.varint().ok()?)? as i32);
            }
            Value::Raw(w.0.into())
        }
        // These hold numbers of sounds, blocks, items or songs. Only commands put them on an item.
        component::EQUIPPABLE
        | component::CONSUMABLE
        | component::BLOCKS_ATTACKS
        | component::KINETIC_WEAPON
        | component::PIERCING_WEAPON
        | component::BREAK_SOUND
        | component::JUKEBOX_PLAYABLE
        | component::TOOL
        | component::REPAIRABLE
        | component::CAN_BREAK
        | component::CAN_PLACE_ON
        | component::USE_REMAINDER
        | component::DEATH_PROTECTION
        | component::ENTITY_DATA => return None,
        _ => Value::Raw(raw.into()),
    })
}

/// Saved form, as Mojang writes it. Components the server does not understand are kept as raw bytes.
impl Stack {
    pub fn nbt(&self) -> Compound {
        let mut c = Compound::new().with("id", format!("minecraft:{}", self.info().name).as_str()).with("count", self.count);
        let mut parts = Compound::new();
        for (id, v) in self.components() {
            let name = format!("minecraft:{}", COMPONENT_NAMES[*id as usize]);
            match v {
                Value::Removed => parts.set(&format!("!{name}"), Compound::new()),
                Value::Int(i) => parts.set(&name, *i),
                Value::Levels(l) => {
                    let names = data().entries("enchantment");
                    let mut e = Compound::new();
                    for (id, n) in l {
                        e.set(&crate::packs::full(&names[*id as usize]), *n);
                    }
                    parts.set(&name, e);
                }
                Value::Items(l) if *id != component::CONTAINER => {
                    parts.set(&name, l.iter().map(|s| s.nbt().into()).collect::<Vec<Nbt>>());
                }
                Value::Items(l) => {
                    let full = l.iter().enumerate().filter(|(_, s)| !s.is_empty());
                    let list: Vec<Nbt> = full.map(|(i, s)| Compound::new().with("slot", i as i32).with("item", s.nbt()).into()).collect();
                    parts.set(&name, list);
                }
                Value::Raw(b) if *id == component::TRIM => {
                    let mut r = Reader::new(b);
                    let mut name = |of: &str| {
                        let i = r.varint().ok()? as usize;
                        Some(crate::packs::full(data().entries(of).get(i.wrapping_sub(1))?))
                    };
                    if let (Some(m), Some(p)) = (name("trim_material"), name("trim_pattern")) {
                        parts.set(&format!("minecraft:{}", COMPONENT_NAMES[*id as usize]), Compound::new().with("material", m.as_str()).with("pattern", p.as_str()));
                    }
                }
                Value::Raw(b) => {
                    let text = matches!(*id, component::CUSTOM_NAME | component::ITEM_NAME);
                    match Nbt::read(&mut Reader::new(b)) {
                        Ok(Some(n)) if text => parts.set(&name, n),
                        _ => parts.set(&format!("{RAW}{}", COMPONENT_NAMES[*id as usize]), b.iter().map(|b| *b as i8).collect::<Vec<_>>()),
                    }
                }
            }
        }
        if !parts.0.is_empty() {
            c.set("components", parts);
        }
        c
    }

    pub fn read_nbt(c: &Compound) -> Stack {
        let id = c.str("id").and_then(|n| data().item_id(n.trim_start_matches("minecraft:"))).unwrap_or(0);
        let mut s = Stack::new(id, c.int("count").unwrap_or(1) as i32);
        if s.is_empty() {
            return s;
        }
        for (k, v) in c.compound("components").into_iter().flat_map(|c| c.entries()) {
            let name = k.trim_start_matches('!').split(':').next_back().unwrap_or_default();
            let Some(id) = COMPONENT_NAMES.iter().position(|n| *n == name).map(|i| i as u8) else { continue };
            let value = match v {
                _ if k.starts_with('!') => Value::Removed,
                Nbt::Int(_) if matches!(id, component::DYED_COLOR | component::OMINOUS_BOTTLE_AMPLIFIER) => match described(id, v) {
                    Some(raw) => Value::Raw(raw.into()),
                    None => continue,
                },
                Nbt::Int(i) => Value::Int(*i),
                Nbt::ByteArray(b) if k.starts_with("vanillacore:") => {
                    let raw: Vec<u8> = b.iter().map(|b| *b as u8).collect();
                    if k.starts_with(RAW) {
                        Value::Raw(raw.into())
                    } else if let Some(v) = moved(id, raw) {
                        v
                    } else {
                        crate::warning!("{} had an unusual {name} that this version cannot read", s.info().name);
                        continue;
                    }
                }
                Nbt::Compound(c) if matches!(id, component::ENCHANTMENTS | component::STORED_ENCHANTMENTS) => Value::Levels(
                    c.entries()
                        .filter_map(|(k, v)| Some((data().entry("enchantment", k.trim_start_matches("minecraft:"))?, v.as_int()? as i32)))
                        .collect(),
                ),
                Nbt::Compound(c) if id == component::TRIM => {
                    let find = |key: &str, of: &str| data().entry(of, c.str(key)?.trim_start_matches("minecraft:"));
                    let (Some(m), Some(p)) = (find("material", "trim_material"), find("pattern", "trim_pattern")) else { continue };
                    trim(m, p)
                }
                Nbt::List(l) if id == component::CONTAINER => {
                    let mut items = Vec::new();
                    for c in l.iter().filter_map(Nbt::as_compound) {
                        let i = c.int("slot").unwrap_or(0).clamp(0, 255) as usize;
                        if items.len() <= i {
                            items.resize(i + 1, Stack::EMPTY);
                        }
                        items[i] = c.compound("item").map_or(Stack::EMPTY, Stack::read_nbt);
                    }
                    Value::Items(items)
                }
                Nbt::List(l) if matches!(id, component::BUNDLE_CONTENTS | component::CHARGED_PROJECTILES) => {
                    Value::Items(l.iter().filter_map(Nbt::as_compound).map(Stack::read_nbt).filter(|s| !s.is_empty()).collect())
                }
                Nbt::String(_) | Nbt::Compound(_) if id == component::POTION_CONTENTS => {
                    if let Some(raw) = v.as_compound().filter(|c| c.0.len() > 1 || c.str("potion").is_none()).and_then(|_| crate::told::write(id, v)) {
                        s.set(id, Value::Raw(raw.into()));
                        continue;
                    }
                    let name = v.as_compound().map_or(v.as_str(), |c| c.str("potion"));
                    let Some(p) = name.and_then(|n| data().entry("potion", n.trim_start_matches("minecraft:"))) else { continue };
                    s = s.with_potion(p);
                    continue;
                }
                other if matches!(id, component::CUSTOM_NAME | component::ITEM_NAME) => {
                    let mut w = Writer::new();
                    other.write(&mut w);
                    Value::Raw(w.0.into())
                }
                other => match described(id, other) {
                    Some(raw) => Value::Raw(raw.into()),
                    None => continue,
                },
            };
            s.set(id, value);
        }
        s
    }

    /// The name given to it in an anvil.
    pub fn custom_name(&self) -> Option<Nbt> {
        match self.get(component::CUSTOM_NAME) {
            Some(Value::Raw(b)) => Nbt::read(&mut Reader::new(b)).ok().flatten(),
            _ => None,
        }
    }

    pub fn set_name(&mut self, name: Option<&Nbt>) {
        match name {
            Some(n) => {
                let mut w = Writer::new();
                n.write(&mut w);
                self.set(component::CUSTOM_NAME, Value::Raw(w.0.into()));
            }
            None => self.unset(component::CUSTOM_NAME),
        }
    }

    /// The kind of potion inside, one of the `potion` registry.
    pub fn potion(&self) -> Option<u16> {
        let Some(Value::Raw(b)) = self.get(component::POTION_CONTENTS) else { return None };
        let mut r = Reader::new(b);
        r.bool().ok()?.then(|| r.varint().ok()).flatten().map(|p| p as u16)
    }

    pub fn with_potion(mut self, p: u16) -> Stack {
        let mut w = Writer::new();
        w.bool(true).varint(p as i32).bool(false).varint(0).bool(false);
        self.set(component::POTION_CONTENTS, Value::Raw(w.0.into()));
        self
    }
}

/// The network form of something that was written down as text, for what players may want to give an item.
fn described(id: u8, v: &Nbt) -> Option<Vec<u8>> {
    let mut w = Writer::new();
    let colour = |n: &str| crate::menu::COLOURS.iter().position(|c| *c == n);
    let find = |of: &str, n: &str| data().entry(of, n.trim_start_matches("minecraft:")).map(i32::from);
    match (id, v) {
        (component::UNBREAKABLE | component::GLIDER, Nbt::Compound(_)) => {}
        (component::ENCHANTMENT_GLINT_OVERRIDE, v) => _ = w.bool(v.as_int()? != 0),
        (component::OMINOUS_BOTTLE_AMPLIFIER, v) => _ = w.varint(v.as_int().filter(|n| (0..=4).contains(n))? as i32),
        (component::DYED_COLOR, v) => _ = w.i32(v.as_int()? as i32),
        (component::BASE_COLOR, Nbt::String(s)) => _ = w.varint(colour(s)? as i32),
        (component::RARITY, Nbt::String(s)) => _ = w.varint(["common", "uncommon", "rare", "epic"].iter().position(|r| *r == s.as_str())? as i32),
        (component::ITEM_MODEL | component::TOOLTIP_STYLE, Nbt::String(s)) => _ = w.str(&if s.contains(':') { s.to_string() } else { format!("minecraft:{s}") }),
        (component::LORE, Nbt::List(l)) => {
            w.varint(l.len() as i32);
            l.iter().for_each(|t| t.write(&mut w));
        }
        (component::SUSPICIOUS_STEW_EFFECTS, Nbt::List(l)) => {
            w.varint(l.len() as i32);
            for c in l {
                let c = c.as_compound()?;
                w.varint(find("mob_effect", c.str("id")?)?).varint(c.int("duration").unwrap_or(160) as i32);
            }
        }
        (component::BANNER_PATTERNS, Nbt::List(l)) => {
            w.varint(l.len() as i32);
            for c in l {
                let c = c.as_compound()?;
                w.varint(find("banner_pattern", c.str("pattern")?)? + 1).varint(colour(c.str("color")?)? as i32);
            }
        }
        (component::INSTRUMENT, Nbt::String(s)) => _ = w.varint(find("instrument", s)? + 1),
        (component::WRITABLE_BOOK_CONTENT, Nbt::Compound(c)) => {
            let l = c.list("pages");
            w.varint(l.len() as i32);
            for p in l {
                w.str(plain(p)?.as_str()?).bool(false);
            }
        }
        (component::WRITTEN_BOOK_CONTENT, Nbt::Compound(c)) => {
            let l = c.list("pages");
            w.str(plain(c.get("title")?)?.as_str().filter(|t| t.chars().count() <= 32)?).bool(false).str(c.str("author")?);
            w.varint(c.int("generation").unwrap_or(0).clamp(0, 3) as i32).varint(l.len() as i32);
            for p in l {
                plain(p)?.write(&mut w);
                w.bool(false);
            }
            w.bool(c.int("resolved").unwrap_or(0) != 0);
        }
        (component::FIREWORK_EXPLOSION, Nbt::Compound(c)) => star(&mut w, c)?,
        (component::FIREWORKS, Nbt::Compound(c)) => {
            let l = c.list("explosions");
            w.varint(c.int("flight_duration").unwrap_or(0) as u8 as i32).varint(l.len() as i32);
            for s in l {
                star(&mut w, s.as_compound()?)?;
            }
        }
        _ => return crate::told::write(id, v),
    }
    Some(w.0)
}

/// A text that may stand next to what a language filter makes of it.
fn plain(v: &Nbt) -> Option<&Nbt> {
    v.as_compound().map_or(Some(v), |c| c.get("raw").or(Some(v)))
}

/// One explosion of a firework.
fn star(w: &mut Writer, c: &Compound) -> Option<()> {
    w.varint(["small_ball", "large_ball", "star", "creeper", "burst"].iter().position(|s| Some(*s) == c.str("shape"))? as i32);
    for k in ["colors", "fade_colors"] {
        let l: Vec<i32> = match c.get(k) {
            Some(Nbt::IntArray(l)) => l.clone(),
            Some(Nbt::List(l)) => l.iter().filter_map(Nbt::as_int).map(|n| n as i32).collect(),
            _ => Vec::new(),
        };
        w.varint(l.len() as i32);
        l.iter().for_each(|n| _ = w.i32(*n));
    }
    let on = |k: &str| c.int(k).unwrap_or(0) != 0;
    w.bool(on("has_trail")).bool(on("has_twinkle"));
    Some(())
}

impl Value {
    fn write(&self, id: u8, w: &mut Writer) {
        match self {
            Value::Removed => {}
            Value::Int(v) => _ = w.varint(*v),
            Value::Levels(l) => {
                w.varint(l.len() as i32);
                l.iter().for_each(|(id, level)| _ = w.varint(*id as i32).varint(*level));
            }
            Value::Items(l) if id != component::CONTAINER => {
                w.varint(l.len() as i32);
                l.iter().for_each(|s| write_template(s, w));
            }
            Value::Items(l) => {
                // Here a slot is an optional stack, and the count comes after the item.
                w.varint(l.len() as i32);
                for s in l {
                    w.bool(!s.is_empty());
                    if !s.is_empty() {
                        write_template(s, w);
                    }
                }
            }
            Value::Raw(b) => _ = w.bytes(b),
        }
    }

    fn parse(id: u8, b: &[u8]) -> Result<Value> {
        let mut r = Reader::new(b);
        Ok(match id {
            component::DAMAGE | component::REPAIR_COST | component::MAP_ID | component::MAP_POST_PROCESSING => Value::Int(r.varint()?),
            component::ENCHANTMENTS | component::STORED_ENCHANTMENTS => {
                let n = r.count(4096)?;
                Value::Levels((0..n).map(|_| Ok((r.varint()? as u16, r.varint()?))).collect::<Result<_>>()?)
            }
            // Items inside items have no lengths, so one with an unusual component makes the whole list unreadable.
            component::BUNDLE_CONTENTS | component::CHARGED_PROJECTILES => match read_templates(&mut r, 0, false) {
                Ok(l) if r.is_empty() => Value::Items(l),
                _ => Value::Raw(Bytes::copy_from_slice(b)),
            },
            _ => Value::Raw(Bytes::copy_from_slice(b)),
        })
    }
}

impl Stack {
    /// This item as the content of another.
    pub fn as_content(&self) -> Value {
        let mut w = Writer::new();
        write_template(self, &mut w);
        Value::Raw(w.0.into())
    }

    /// The block a sulfur cube in a bucket has swallowed.
    pub fn content(&self) -> Option<Stack> {
        let Some(Value::Raw(b)) = self.get(component::SULFUR_CUBE_CONTENT) else { return None };
        // The list reader wants a count first.
        let list = [&[1u8][..], b].concat();
        read_templates(&mut Reader::new(&list), 0, false).ok()?.pop()
    }
}

/// A list of items inside another. Those of 26.3 (`old`) had other numbers.
fn read_templates(r: &mut Reader, depth: u8, old: bool) -> Result<Vec<Stack>> {
    const ODD: vs_net::DecodeError = vs_net::DecodeError("unusual item");
    let n = r.count(1024)?;
    let part = |n: i32| if old { vs_data::moved::component(n).ok_or(ODD) } else { Ok(n as u8) };
    let mut out = Vec::new();
    for _ in 0..n {
        let (id, count) = (r.varint()?, r.varint()?);
        let id = if old { vs_data::moved::item(id).ok_or(ODD)? as i32 } else { id };
        if id <= 0 || id as usize >= data().items.len() || !(1..=99).contains(&count) || depth > 8 {
            return Err(ODD);
        }
        let mut s = Stack::new(id as u16, count);
        let (set, gone) = (r.count(256)?, r.count(256)?);
        for _ in 0..set {
            let v = match part(r.varint()?)? {
                id @ (component::DAMAGE | component::REPAIR_COST | component::MAP_ID | component::MAP_POST_PROCESSING) => (id, Value::Int(r.varint()?)),
                id @ (component::ENCHANTMENTS | component::STORED_ENCHANTMENTS) => {
                    let n = r.count(4096)?;
                    (id, Value::Levels((0..n).map(|_| Ok((r.varint()? as u16, r.varint()?))).collect::<Result<_>>()?))
                }
                id @ (component::BUNDLE_CONTENTS | component::CHARGED_PROJECTILES) => (id, Value::Items(read_templates(r, depth + 1, old)?)),
                _ => return Err(ODD),
            };
            s.set(v.0, v.1);
        }
        for _ in 0..gone {
            s.set(part(r.varint()?)?, Value::Removed);
        }
        out.push(s);
    }
    Ok(out)
}

pub fn write_template(s: &Stack, w: &mut Writer) {
    let mut body = Writer::new();
    s.write(&mut body);
    // `ItemStackTemplate`: item, count, components.
    let mut r = Reader::new(&body.0);
    let (count, id) = (r.varint().unwrap_or(0), r.varint().unwrap_or(0));
    w.varint(id).varint(count).bytes(r.remaining());
}

/// Whether the item is a bucket holding something, for loot and cauldrons.
pub fn is_shears(s: &Stack) -> bool {
    s.is(item::SHEARS)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers of items and components in 26.3 are not those of today.
    #[test]
    fn items_of_26_3() {
        crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
        let old = |name: &str, raw: Vec<u8>, id: &str| {
            let bytes: Vec<i8> = raw.iter().map(|b| *b as i8).collect();
            Stack::read_nbt(&Compound::new().with("id", id).with("count", 1).with("components", Compound::new().with(name, bytes)))
        };
        let mut w = Writer::new();
        for i in [1142, 1598, 1142, 1142] {
            w.bool(true).varint(i).varint(1).varint(0).varint(0);
        }
        let pot = old("vanillacore:pot_decorations", w.0, "minecraft:decorated_pot");
        let names = crate::block_entity::pot_sides(&pot).map(|i| data().items[i as usize].name.as_str());
        assert_eq!(names, ["brick", "angler_pottery_sherd", "brick", "brick"]);
        // What this version wrote is read as it is.
        assert_eq!(Stack::read_nbt(&pot.nbt()), pot);

        let mut w = Writer::new();
        w.bool(false).varint(1).varint(74);
        let banner = old("vanillacore:tooltip_display", w.0, "minecraft:white_banner");
        let Some(Value::Raw(b)) = banner.get(component::TOOLTIP_DISPLAY) else { panic!() };
        assert_eq!(b[..], [1, 0, 1, component::BANNER_PATTERNS]);

        let mut w = Writer::new();
        w.varint(831).varint(1).varint(0).varint(0);
        let cube = old("vanillacore:sulfur_cube_content", w.0, "minecraft:bucket");
        assert_eq!(cube.content().map(|s| s.item), data().item_id("slime_block"));
    }
}
