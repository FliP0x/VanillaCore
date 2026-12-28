//! More of Mojang's commands: those that change blocks, items and entities, and `execute`.

use super::{Answer, Call, range, ticks};
use crate::entity::Entity;
use crate::entity::living::Gear;
use crate::geo::{V3, add, dist2, sub};
use crate::item::Stack;
use crate::pos::{BlockPos, ChunkPos, PosExt, block_at};
use crate::update::flag;
use crate::world::World;
use vs_data::ids::{ATTRIBUTE_NAMES, BlockTag, Prop, play_out};
use vs_data::{Dimension, State, data};
use vs_math::random::RandomSource;
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

/// Where and as whom a command runs, if `execute` changed it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Frame {
    pub by: Option<i32>,
    pub at: Option<V3>,
    pub world: Option<Dimension>,
    pub look: Option<(f32, f32)>,
    pub eyes: bool,
}

/// What a block has to be, such as `#logs[axis=x]`.
struct Filter {
    blocks: Vec<u16>,
    props: Vec<(String, String)>,
}

impl Filter {
    fn has(&self, s: State) -> bool {
        self.blocks.contains(&s.block())
            && self.props.iter().all(|(k, v)| {
                let info = s.block_info();
                info.parse(k, v).is_some_and(|(p, v)| s.get(p) == Some(v))
            })
    }
}

/// `offset` of local coordinates such as `^ ^ ^3`: left, up and forward of a view.
pub(super) fn along((yaw, pitch): (f32, f32), by: V3) -> V3 {
    let cos = |d: f32| (d.to_radians()).cos() as f64;
    let sin = |d: f32| (d.to_radians()).sin() as f64;
    let (f, g) = (cos(yaw + 90.0), sin(yaw + 90.0));
    let (h, i) = (cos(-pitch), sin(-pitch));
    let (j, k) = (cos(-pitch + 90.0), sin(-pitch + 90.0));
    let ahead = [f * h, i, g * h];
    let up = [f * j, k, g * j];
    let left = [ahead[2] * up[1] - ahead[1] * up[2], ahead[0] * up[2] - ahead[2] * up[0], ahead[1] * up[0] - ahead[0] * up[1]];
    std::array::from_fn(|n| ahead[n] * by[2] + up[n] * by[1] + left[n] * by[0])
}

/// Where a slot such as `hotbar.3` is.
enum Slot {
    Gear(Gear),
    Own(usize),
    Ender(usize),
    Block(usize),
}

fn slot(name: &str) -> Result<Slot, String> {
    let no = || format!("Unknown slot: {name}");
    let gear = match name {
        "weapon" | "weapon.mainhand" => Gear::Hand,
        "weapon.offhand" => Gear::OffHand,
        "armor.head" => Gear::Head,
        "armor.chest" => Gear::Chest,
        "armor.legs" => Gear::Legs,
        "armor.feet" => Gear::Feet,
        "armor.body" => Gear::Body,
        "saddle" => Gear::Saddle,
        "contents" => return Ok(Slot::Block(0)),
        _ => {
            let (kind, n) = name.split_once('.').ok_or_else(no)?;
            let n: usize = n.parse().map_err(|_| no())?;
            return match kind {
                "container" if n < 54 => Ok(Slot::Block(n)),
                "hotbar" if n < 9 => Ok(Slot::Own(n)),
                "inventory" if n < 27 => Ok(Slot::Own(n + 9)),
                "enderchest" if n < 27 => Ok(Slot::Ender(n)),
                _ => Err(no()),
            };
        }
    };
    Ok(Slot::Gear(gear))
}

/// The place of an entity's slot. `container.N` counts through a player's inventory.
fn slot_of<'e>(e: &'e mut Entity, s: &Slot) -> Option<&'e mut Stack> {
    match (s, e.player().is_some()) {
        (Slot::Gear(g), _) => {
            e.living.as_ref()?;
            e.gear_mut(*g)
        }
        (Slot::Own(n) | Slot::Block(n), true) => e.p().inv.slots.get_mut(*n).filter(|_| *n < 36),
        (Slot::Ender(n), true) => e.p().ender.get_mut(*n),
        _ => None,
    }
}

/// A block to be placed: `chest[facing=east]{Items:[…]}`.
pub(super) struct Put {
    state: State,
    given: Vec<(Prop, u8)>,
    contents: Option<Compound>,
}

impl World {
    /// `BlockInput.place`: the block joins its neighbours, except where the command says otherwise.
    fn put_block(&mut self, p: BlockPos, b: &Put, flags: u32) -> bool {
        let mut s = b.state;
        if flags & flag::NO_SHAPES == 0 {
            s = self.fit(b.state, p);
            if s.is_air() {
                s = b.state;
            }
            s = b.given.iter().fold(s, |s, (k, v)| s.with(*k, *v));
        }
        let mut done = self.set(p, s, flags);
        if let (Some(c), true) = (&b.contents, s.has_block_entity()) {
            let new = crate::save::chunk::load_block_entity(s, c);
            let nbt = |w: &mut World| w.block_entity(p).map(|e| crate::save::chunk::save_block_entity(e, p));
            let old = nbt(self);
            self.set_block_entity(p, s, new);
            if nbt(self) != old {
                self.block_entity_changed(p);
                self.show(p);
                self.show_block_entity(p);
                done = true;
            }
        }
        done
    }

    /// `updateNeighboursOnBlockSet`, for blocks that all stand by now.
    fn after_changes(&mut self, done: &[(BlockPos, State)]) {
        for &(p, old) in done {
            let now = self.get(p);
            if !old.is(now.block()) {
                crate::blocks::removed(self, old, p, false);
            }
            self.update_around(p, now.block());
            if now.has_analog() {
                self.update_comparators(p, now.block());
            }
        }
    }
}

impl<'a> Call<'a> {
    /// The text of the command from this word on.
    pub(super) fn text_from(&self, word: &'a str) -> &'a str {
        let i = word.as_ptr() as usize - self.text.as_ptr() as usize;
        &self.text[i..]
    }

    /// What is left of the text.
    fn rest(&self) -> &'a str {
        self.words.front().map_or("", |w| self.text_from(w))
    }

    /// An item with its components.
    pub(super) fn item(&mut self) -> Result<(Stack, &'a str), String> {
        let s = self.next("item")?;
        let name = s.split('[').next().unwrap_or(s).trim_start_matches("minecraft:");
        let id = data().item_id(name).ok_or(format!("Unknown item: {name}"))?;
        let Some(i) = s.find('[') else { return Ok((Stack::new(id, 1), name)) };
        let (it, rest) = crate::snbt::item(name, &self.text_from(s)[i + 1..])?;
        self.words = rest.split_whitespace().collect();
        Ok((it, name))
    }

    /// A text, as in `{"text":"Hello","color":"red"}` or just `"Hello"`.
    fn component(&mut self) -> Result<Nbt, String> {
        let s = self.rest();
        if s.is_empty() {
            return Err("Missing: text".into());
        }
        Ok(crate::snbt::parse(s)?.0)
    }

    fn put(&mut self) -> Result<Put, String> {
        let s = self.next("block")?;
        let end = s.find(['[', '{']).unwrap_or(s.len());
        let name = &s[..end];
        let id = data().block_id(name.trim_start_matches("minecraft:")).ok_or(format!("Unknown block: {name}"))?;
        let info = &data().blocks[id as usize];
        let (mut state, mut given) = (vs_data::default_state(id), Vec::new());
        let mut rest = &self.text_from(s)[end..];
        if let Some(r) = rest.strip_prefix('[') {
            let (list, r) = r.split_once(']').ok_or("Missing ]")?;
            for part in list.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                let (k, v) = part.split_once('=').ok_or(format!("A value is missing: {part}"))?;
                let (p, v) = info.parse(k.trim(), v.trim()).ok_or(format!("{name} cannot have {part}"))?;
                state = state.with(p, v);
                given.push((p, v));
            }
            rest = r;
        }
        let mut contents = None;
        if rest.starts_with('{') {
            let (c, r) = crate::snbt::parse(rest)?;
            (contents, rest) = (c.as_compound().cloned(), r);
        }
        self.words = rest.split_whitespace().collect();
        Ok(Put { state, given, contents })
    }

    fn filter(&mut self) -> Result<Filter, String> {
        let s = self.next("block")?;
        let (name, props) = s.split_once('[').map_or((s, ""), |(n, p)| (n, p.trim_end_matches(']')));
        let blocks = match name.strip_prefix('#') {
            Some(t) => data().tagged("block", t.trim_start_matches("minecraft:")),
            None => data().block_id(name.trim_start_matches("minecraft:")).into_iter().collect(),
        };
        if blocks.is_empty() {
            return Err(format!("Unknown block: {name}"));
        }
        let props = props.split(',').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
        Ok(Filter { blocks, props })
    }

    /// Two corners, sorted, all of it loaded and not too large.
    fn area(&mut self) -> Result<(BlockPos, BlockPos), String> {
        let (a, b) = (self.block_pos()?, self.block_pos()?);
        let lo = BlockPos::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z));
        let hi = BlockPos::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z));
        let size = [(lo.x, hi.x), (lo.y, hi.y), (lo.z, hi.z)].iter().map(|(a, b)| (b - a) as i64 + 1).product::<i64>();
        let most = self.g.world.env.rules.max_changes;
        if size > most as i64 {
            return Err(format!("Too many blocks in the area: {size}, at most {most} (gamerule max_block_modifications)"));
        }
        Ok((lo, hi))
    }

    fn all_loaded(w: &World, a: BlockPos, b: BlockPos) -> Result<(), String> {
        let (from, to) = (a.chunk(), b.chunk());
        let there = (from.x..=to.x).all(|x| (from.z..=to.z).all(|z| w.chunks.contains_key(&ChunkPos::new(x, z))));
        if there && w.inside(a.y) && w.inside(b.y) { Ok(()) } else { Err("That position is not loaded".into()) }
    }

    /// Lets the changes be undone again with `/undo`.
    fn by_hand<R>(&mut self, d: Dimension, f: impl FnOnce(&mut World) -> R) -> R {
        let hand = crate::history::hand_of(self.g, self.by);
        let w = self.g.part_of(d);
        w.hand = hand;
        let out = f(w);
        w.hand = None;
        out
    }

    pub(super) fn setblock(&mut self) -> Answer {
        let (p, b) = (self.block_pos()?, self.put()?);
        let d = self.world();
        Self::all_loaded(self.g.part_of(d), p, p)?;
        let how = self.words.pop_front().unwrap_or("replace");
        let done = self.by_hand(d, |w| {
            match how {
                "keep" if !w.get(p).is_air() => return Ok(false),
                "destroy" => {
                    w.destroy(p, true);
                    if b.state.is_air() && w.get(p).is_air() {
                        return Ok(true);
                    }
                }
                "replace" | "keep" => {}
                "strict" => return Ok(w.put_block(p, &b, STRICT)),
                _ => return Err(format!("Expected destroy, keep, replace or strict: {how}")),
            }
            let old = w.get(p);
            let done = w.put_block(p, &b, QUIET);
            if done {
                w.after_changes(&[(p, old)]);
            }
            Ok(done)
        })?;
        if done { Ok(format!("Changed the block at {} {} {}", p.x, p.y, p.z)) } else { Err("Could not set the block".into()) }
    }

    pub(super) fn fill(&mut self) -> Answer {
        let (a, b) = self.area()?;
        let block = self.put()?;
        let core = Put { state: State(0), given: Vec::new(), contents: None };
        let d = self.world();
        Self::all_loaded(self.g.part_of(d), a, b)?;
        let mut how = self.words.pop_front().unwrap_or("replace");
        let mut only = None;
        let keep = how == "keep";
        if how == "replace" && !self.words.is_empty() {
            only = Some(self.filter()?);
        }
        if matches!(how, "replace" | "keep") {
            how = self.words.pop_front().unwrap_or("replace");
        }
        if !matches!(how, "replace" | "outline" | "hollow" | "destroy" | "strict") {
            return Err(format!("Expected destroy, hollow, keep, outline, replace or strict: {how}"));
        }
        let strict = how == "strict";
        let n = self.by_hand(d, |w| {
            let (mut n, mut done) = (0, Vec::new());
            for z in a.z..=b.z {
                for y in a.y..=b.y {
                    for x in a.x..=b.x {
                        let p = BlockPos::new(x, y, z);
                        let old = w.get(p);
                        if keep && !old.is_air() || only.as_ref().is_some_and(|f| !f.has(old)) {
                            continue;
                        }
                        let edge = x == a.x || x == b.x || y == a.y || y == b.y || z == a.z || z == b.z;
                        let broke = how == "destroy" && w.destroy(p, true);
                        let new = match how {
                            "outline" if !edge => None,
                            "hollow" if !edge => Some(&core),
                            _ => Some(&block),
                        };
                        let placed = new.is_some_and(|b| w.put_block(p, b, if strict { STRICT } else { QUIET }));
                        if placed && !strict {
                            done.push((p, old));
                        }
                        n += (broke || placed) as i32;
                    }
                }
            }
            w.after_changes(&done);
            n
        });
        if n == 0 { Err("No blocks were filled".into()) } else { Ok(format!("Filled {n} blocks")) }
    }

    fn dimension(&mut self) -> Result<Dimension, String> {
        let s = self.next("dimension")?;
        Dimension::named(s.trim_start_matches("minecraft:")).ok_or(format!("Unknown dimension: {s}"))
    }

    pub(super) fn clone_blocks(&mut self) -> Answer {
        let (mut from, mut to) = (self.world(), self.world());
        if self.words.front() == Some(&"from") {
            self.words.pop_front();
            from = self.dimension()?;
        }
        let (a, b) = self.area()?;
        if self.words.front() == Some(&"to") {
            self.words.pop_front();
            to = self.dimension()?;
        }
        let c = self.block_pos()?;
        let by = [c.x - a.x, c.y - a.y, c.z - a.z];
        let end = BlockPos::new(b.x + by[0], b.y + by[1], b.z + by[2]);
        Self::all_loaded(self.g.part_of(from), a, b)?;
        Self::all_loaded(self.g.part_of(to), c, end)?;
        let strict = self.words.front() == Some(&"strict");
        if strict {
            self.words.pop_front();
        }
        let (mut only, mut solid) = (None, false);
        match self.words.pop_front() {
            None | Some("replace") => {}
            Some("masked") => solid = true,
            Some("filtered") => only = Some(self.filter()?),
            Some(s) => return Err(format!("Expected replace, masked or filtered: {s}")),
        }
        let (over, moves) = match self.words.pop_front() {
            None | Some("normal") => (false, false),
            Some("force") => (true, false),
            Some("move") => (true, true),
            Some(s) => return Err(format!("Expected force, move or normal: {s}")),
        };
        let meets = (0..3).all(|i| {
            let (a, b, c, e) = ([a.x, a.y, a.z][i], [b.x, b.y, b.z][i], [c.x, c.y, c.z][i], [end.x, end.y, end.z][i]);
            c <= b && e >= a
        });
        if !over && from == to && meets {
            return Err("The two areas overlap. Use force or move".into());
        }
        // Full blocks first, then those with contents, and what may need a support last.
        let mut parts: [Vec<(BlockPos, State, Option<crate::block_entity::Data>)>; 3] = Default::default();
        let mut gone = std::collections::VecDeque::new();
        let w = self.g.part_of(from);
        for z in a.z..=b.z {
            for y in a.y..=b.y {
                for x in a.x..=b.x {
                    let p = BlockPos::new(x, y, z);
                    let s = w.get(p);
                    if solid && s.is_air() || only.as_ref().is_some_and(|f| !f.has(s)) {
                        continue;
                    }
                    let q = BlockPos::new(x + by[0], y + by[1], z + by[2]);
                    let held = w.block_data(p).cloned();
                    let full = s.solid_render() || s.collision().len() == 1 && s.collision()[0] == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
                    let (kind, first) = if held.is_some() { (1, false) } else if full { (0, false) } else { (2, true) };
                    parts[kind].push((q, s, held));
                    if first { gone.push_front(p) } else { gone.push_back(p) }
                }
            }
        }
        let waiting = area_ticks(w, a, b);
        let all: Vec<_> = parts.into_iter().flatten().collect();
        let barrier = data().block_id("barrier").map(vs_data::default_state).unwrap_or(State(0));
        let flags = if strict { STRICT } else { flag::CLIENTS };
        if moves {
            self.by_hand(from, |w| {
                gone.iter().for_each(|p| _ = w.set(*p, barrier, STRICT));
                gone.iter().for_each(|p| _ = w.set(*p, State(0), if strict { STRICT } else { flag::ALL }));
            });
        }
        let n = self.by_hand(to, |w| {
            let old: Vec<_> = all.iter().map(|c| (c.0, w.get(c.0))).collect();
            all.iter().rev().for_each(|c| _ = w.set(c.0, barrier, STRICT));
            let mut n = 0;
            for (p, s, held) in &all {
                n += w.set(*p, *s, flags) as i32;
                if let Some(d) = held {
                    w.set_block_entity(*p, *s, d.clone());
                    w.block_entity_changed(*p);
                    w.show_block_entity(*p);
                }
            }
            if !strict {
                w.after_changes(&old.into_iter().rev().collect::<Vec<_>>());
            }
            for (p, b, left, priority) in waiting {
                w.schedule_with(BlockPos::new(p.x + by[0], p.y + by[1], p.z + by[2]), b, left, priority);
            }
            n
        });
        if n == 0 { Err("No blocks were cloned".into()) } else { Ok(format!("Cloned {n} blocks")) }
    }

    pub(super) fn item_command(&mut self) -> Answer {
        if self.next("replace")? != "replace" {
            return Err("Only /item replace is possible so far".into());
        }
        let block = |s: &str| match s {
            "block" => Ok(true),
            "entity" => Ok(false),
            s => Err(format!("Expected block or entity: {s}")),
        };
        let on_block = block(self.next("block or entity")?)?;
        let (place, who) = if on_block { (Some(self.block_pos()?), vec![]) } else { (None, { let s = self.next("targets")?; self.who(s)? }) };
        let name = self.next("slot")?;
        let to = slot(name)?;
        let d = self.world();
        let it = match self.next("with or from")? {
            "with" => {
                let (it, _) = self.item()?;
                let n: i32 = if self.words.is_empty() { 1 } else { self.number("count")? };
                if !(1..=99).contains(&n) {
                    return Err(format!("Not a valid count: {n}"));
                }
                if n > it.max_stack() {
                    return Err(format!("{} can only stack up to {}", it.info().name, it.max_stack()));
                }
                it.with_count(n)
            }
            "from" => {
                if block(self.next("block or entity")?)? {
                    let p = self.block_pos()?;
                    let Slot::Block(i) = slot(self.next("slot")?)? else { return Err("A block has no such slot".into()) };
                    let w = self.g.part_of(d);
                    let h = crate::blocks::container::Holder::Block(p);
                    if i >= w.holder_size(h) {
                        return Err("The source has no such slot".into());
                    }
                    w.holder_slot(h, i).clone()
                } else {
                    let s = self.next("source")?;
                    let id = self.who(s)?[0];
                    let from = slot(self.next("slot")?)?;
                    self.g.home(id).with_entity(id, |_, e| slot_of(e, &from).map(|s| s.clone())).flatten().ok_or("The source has no such slot")?
                }
            }
            s => return Err(format!("Expected with or from: {s}")),
        };
        if let Some(p) = place {
            let Slot::Block(i) = to else { return Err(format!("A block has no slot {name}")) };
            return self.by_hand(d, |w| {
                let h = crate::blocks::container::Holder::Block(p);
                if i >= w.holder_size(h) {
                    return Err(format!("The block has no slot {name}"));
                }
                let was = w.before_hands(Some(h));
                w.set_holder_slot(h, i, it.clone());
                w.holder_changed(h);
                w.after_hands(was);
                Ok(format!("Replaced a slot at {} {} {}", p.x, p.y, p.z))
            });
        }
        let mut n = 0;
        for id in who {
            let done = self.g.home(id).with_entity(id, |_, e| slot_of(e, &to).map(|s| *s = it.clone()).is_some());
            n += (done == Some(true)) as i32;
        }
        if n == 0 { Err(format!("The target has no slot {name}")) } else { Ok(format!("Replaced a slot on {n} entities")) }
    }

    pub(super) fn clear(&mut self) -> Answer {
        let who = self.who_or_me()?;
        let kinds = match self.words.front() {
            None => None,
            Some(s) if s.starts_with('#') || *s == "*" => {
                let s = self.words.pop_front().unwrap_or_default();
                Some((data().tagged("item", s.trim_start_matches('#').trim_start_matches("minecraft:")), None)).filter(|_| s != "*")
            }
            Some(_) => {
                let (it, _) = self.item()?;
                Some((vec![it.item], (!it.components().is_empty()).then_some(it)))
            }
        };
        let most: i32 = if self.words.is_empty() { -1 } else { self.number("count")? };
        let mut n = 0;
        for id in who {
            self.g.home(id).with_entity(id, |_, e| {
                let Some(p) = e.player_mut() else { return };
                let mut left = if most < 0 { i32::MAX } else { most };
                let fits = |s: &Stack| !s.is_empty() && kinds.as_ref().is_none_or(|(k, like)| k.contains(&s.item) && like.as_ref().is_none_or(|l| l.components().iter().all(|(c, v)| s.get(*c) == Some(v))));
                for s in p.inv.slots.iter_mut().filter(|s| fits(s)) {
                    if most == 0 {
                        n += s.count;
                    } else {
                        let k = s.count.min(left);
                        s.shrink(k);
                        (left, n) = (left - k, n + k);
                    }
                }
            });
        }
        match (n, most) {
            (0, _) => Err("No items were found".into()),
            (n, 0) => Ok(format!("Found {n} matching items")),
            _ => Ok(format!("Removed {n} items")),
        }
    }

    pub(super) fn playsound(&mut self) -> Answer {
        let name = self.next("sound")?;
        let full = if name.contains(':') { name.to_owned() } else { format!("minecraft:{name}") };
        let source = match self.words.pop_front() {
            None => 0,
            Some(s) => SOURCES.iter().position(|x| *x == s).ok_or(format!("Unknown source: {s}"))?,
        };
        let who = self.who_or_me()?;
        let at = if self.words.is_empty() { self.at() } else { self.pos(true)? };
        let mut next = |or: f32| if self.words.is_empty() { Ok(or) } else { self.number("number") };
        let (volume, pitch, least) = (next(1.0)?.max(0.0), next(1.0)?.clamp(0.0, 2.0), next(0.0)?.clamp(0.0, 1.0));
        let d = self.world();
        let seed = self.g.world.rng.next_long();
        let far = if volume > 1.0 { 16.0 * volume as f64 } else { 16.0 };
        let mut n = 0;
        for id in who {
            let w = self.g.home(id);
            if w.env.dimension != d {
                continue;
            }
            w.with_entity(id, |_, e| {
                let (mut from, mut loud) = (at, volume);
                let away = dist2(e.pos, at);
                if away > far * far {
                    if least <= 0.0 {
                        return;
                    }
                    let by = sub(at, e.pos).map(|c| c / away.sqrt() * 2.0);
                    (from, loud) = (add(e.pos, by), least);
                }
                let Some(p) = e.player_mut() else { return };
                let mut w = Writer::packet(play_out::SOUND);
                // A name instead of a number, so that sounds from resource packs work too.
                w.varint(0).str(&full).bool(false).varint(source as i32);
                from.iter().for_each(|c| _ = w.i32((c * 8.0) as i32));
                w.f32(loud).f32(pitch).i64(seed);
                p.send(&w);
                n += 1;
            });
        }
        if n == 0 { Err("The sound is too far away to be heard".into()) } else { Ok(format!("Played {full} to {n} players")) }
    }

    /// Sends the same to all targets.
    fn send_all(&mut self, who: &[i32], w: &Writer) -> usize {
        who.iter().filter(|id| self.g.home(**id).entities.player(**id).map(|p| p.send(w)).is_some()).count()
    }

    pub(super) fn stopsound(&mut self) -> Answer {
        let s = self.next("targets")?;
        let who = self.who(s)?;
        let source = match self.words.pop_front() {
            None | Some("*") => None,
            Some(s) => Some(SOURCES.iter().position(|x| *x == s).ok_or(format!("Unknown source: {s}"))? as i32),
        };
        let name = self.words.pop_front();
        let mut w = Writer::packet(play_out::STOP_SOUND);
        w.u8(source.is_some() as u8 | (name.is_some() as u8) << 1);
        source.iter().for_each(|s| _ = w.varint(*s));
        name.iter().for_each(|n| _ = w.str(&if n.contains(':') { (*n).to_owned() } else { format!("minecraft:{n}") }));
        self.send_all(&who, &w);
        Ok("Stopped the sound".into())
    }

    pub(super) fn title(&mut self) -> Answer {
        let s = self.next("targets")?;
        let who = self.who(s)?;
        let how = self.next("what")?;
        let mut w = match how {
            "title" => Writer::packet(play_out::SET_TITLE_TEXT),
            "subtitle" => Writer::packet(play_out::SET_SUBTITLE_TEXT),
            "actionbar" => Writer::packet(play_out::SET_ACTION_BAR_TEXT),
            "clear" | "reset" => Writer::packet(play_out::CLEAR_TITLES),
            "times" => Writer::packet(play_out::SET_TITLES_ANIMATION),
            _ => return Err("Expected title, subtitle, actionbar, clear, reset or times".into()),
        };
        match how {
            "clear" | "reset" => _ = w.bool(how == "reset"),
            "times" => {
                for what in ["fade in", "stay", "fade out"] {
                    w.i32(ticks(self.next(what)?)?.clamp(0, i32::MAX as i64) as i32);
                }
            }
            _ => self.component()?.write(&mut w),
        }
        let n = self.send_all(&who, &w);
        Ok(format!("Done for {n} players"))
    }

    pub(super) fn tellraw(&mut self) -> Answer {
        let s = self.next("targets")?;
        let who = self.who(s)?;
        let text = self.component()?;
        for id in who {
            if let Some(p) = self.g.home(id).entities.player(id) {
                p.tell(text.clone());
            }
        }
        Ok(String::new())
    }

    pub(super) fn tag(&mut self) -> Answer {
        let s = self.next("targets")?;
        let who = self.who(s)?;
        let how = self.next("add, remove or list")?;
        if how == "list" {
            let mut all: Vec<String> = who.iter().filter_map(|id| self.g.entity(*id)).flat_map(|e| e.tags.iter().cloned()).collect();
            all.sort_unstable();
            all.dedup();
            return Ok(if all.is_empty() { "There are no tags".into() } else { format!("{} tags: {}", all.len(), all.join(", ")) });
        }
        let name = self.next("name")?.to_owned();
        let mut n = 0;
        for id in who {
            self.g.home(id).with_entity(id, |_, e| {
                let known = e.tags.contains(&name);
                match how {
                    "add" if !known && e.tags.len() < 1024 => e.tags.push(name.clone()),
                    "remove" if known => e.tags.retain(|t| *t != name),
                    _ => return,
                }
                n += 1;
            });
        }
        match (how, n) {
            ("add" | "remove", 0) => Err("Nothing changed".into()),
            ("add", n) => Ok(format!("Added the tag {name} to {n} entities")),
            ("remove", n) => Ok(format!("Removed the tag {name} from {n} entities")),
            _ => Err("Expected add, remove or list".into()),
        }
    }

    pub(super) fn ride(&mut self) -> Answer {
        let s = self.next("target")?;
        let id = self.who(s)?[0];
        let on = self.g.entity(id).and_then(|e| e.vehicle);
        match self.next("mount or dismount")? {
            "dismount" => {
                on.ok_or("The target rides nothing")?;
                self.g.home(id).with_entity(id, |w, e| w.dismount(e));
                Ok("The target got off".into())
            }
            "mount" => {
                let s = self.next("vehicle")?;
                let v = self.who(s)?[0];
                if on.is_some() {
                    return Err("The target rides something already".into());
                }
                let w = self.g.home(id);
                let Some(e) = w.entities.get(v) else { return Err("The two are in different dimensions".into()) };
                if e.player().is_some() {
                    return Err("Players cannot be ridden".into());
                }
                let mut below = Some(v);
                while let Some(b) = below {
                    if b == id {
                        return Err("Nobody can ride themselves or their own riders".into());
                    }
                    below = w.entities.get(b).and_then(|e| e.vehicle);
                }
                let mut v = w.entities.take(v).ok_or("The vehicle is gone")?;
                let sits = w.with_entity(id, |w, e| {
                    e.boarding = 0;
                    w.mount(e, &mut v)
                });
                w.entities.put(v);
                if sits == Some(true) { Ok("The target got on".into()) } else { Err("The target cannot get on that".into()) }
            }
            _ => Err("Expected mount or dismount".into()),
        }
    }

    /// Turns `~` and `~5` into a number.
    fn angle(&mut self, base: f32) -> Result<f32, String> {
        let s = self.next("angle")?;
        let n = |t: &str| if t.is_empty() { Ok(0.0) } else { t.parse::<f32>().map_err(|_| format!("Not an angle: {s}")) };
        match s.strip_prefix('~') {
            Some(r) => Ok(base + n(r)?),
            None => n(s),
        }
    }

    pub(super) fn view(&mut self) -> Result<(f32, f32), String> {
        let (yaw, pitch) = self.look();
        Ok((self.angle(yaw)?, self.angle(pitch)?))
    }

    /// What to look at: a place, or `entity` with a target.
    pub(super) fn goal(&mut self) -> Result<V3, String> {
        if self.words.front() != Some(&"entity") {
            return self.pos(true);
        }
        self.words.pop_front();
        let s = self.next("target")?;
        let id = self.who(s)?[0];
        let up = self.words.pop_front() == Some("eyes");
        Ok(self.g.entity(id).map(|t| if up { t.eyes() } else { t.pos }).ok_or("No entity was found")?)
    }

    pub(super) fn rotate(&mut self) -> Answer {
        let s = self.next("target")?;
        let id = self.who(s)?[0];
        let e = self.g.entity(id).ok_or("No entity was found")?;
        let from = if self.eyes { e.eyes() } else { e.pos };
        let (yaw, pitch) = if self.words.front() == Some(&"facing") {
            self.words.pop_front();
            toward(from, self.goal()?)
        } else {
            self.view()?
        };
        self.g.home(id).with_entity(id, |_, e| {
            (e.yaw, e.pitch) = (crate::player::wrap_degrees(yaw), pitch.clamp(-90.0, 90.0));
            (e.head, e.needs_sync) = (e.yaw, true);
            let (yaw, pitch) = (e.yaw, e.pitch);
            if let Some(p) = e.player_mut() {
                let mut w = Writer::packet(play_out::PLAYER_ROTATION);
                w.f32(yaw).bool(false).f32(pitch).bool(false);
                p.send(&w);
            }
        });
        Ok("Turned the target".into())
    }

    pub(super) fn attribute(&mut self) -> Answer {
        let s = self.next("target")?;
        let id = self.who(s)?[0];
        let name = self.next("attribute")?.trim_start_matches("minecraft:");
        let a = ATTRIBUTE_NAMES.iter().position(|n| *n == name).ok_or(format!("Unknown attribute: {name}"))? as u8;
        let kind = self.g.entity(id).filter(|e| e.living.is_some() && e.info().has_attribute(a)).map(|e| e.kind).ok_or("The target has no such attribute")?;
        let words: Vec<&str> = std::iter::from_fn(|| self.words.pop_front()).collect();
        let e = self.g.entity(id).ok_or("No entity was found")?;
        let base = e.living.as_ref().map_or(0.0, |l| l.base(a));
        let by = |s: &str| s.parse::<f64>().map_err(|_| format!("Not a number: {s}"));
        let new = match words[..] {
            ["get"] => return Ok(format!("{name} is {:?}", e.attr(a))),
            ["get", s] => return Ok(format!("{name} is {:?}", e.attr(a) * by(s)?)),
            ["base", "get"] => return Ok(format!("The base of {name} is {base:?}")),
            ["base", "get", s] => return Ok(format!("The base of {name} is {:?}", base * by(s)?)),
            ["base", "set", s] => by(s)?,
            ["base", "reset"] => data().entities[kind as usize].attributes[a as usize],
            _ => return Err("Expected get, base get, base set <value> or base reset".into()),
        };
        self.g.home(id).with_entity(id, |_, e| e.living.iter_mut().for_each(|l| l.set_base(&[(a, new)])));
        Ok(format!("The base of {name} is now {new:?}"))
    }

    pub(super) fn random(&mut self) -> Answer {
        let how = self.next("value or roll")?;
        if !matches!(how, "value" | "roll") {
            return Err("Expected value or roll".into());
        }
        let s = self.next("range")?;
        let (a, b) = range(s).filter(|r| r.0.fract() == 0.0 && r.1.fract() == 0.0).ok_or(format!("Not a range: {s}"))?;
        let (a, b) = (a.max(i32::MIN as f64) as i64, b.min(i32::MAX as f64) as i64);
        if b == a {
            return Err("The range is too small, there is nothing to choose from".into());
        } else if b - a >= i32::MAX as i64 {
            return Err("The range is too large".into());
        }
        let n = a + self.g.world.rng.next_int_bounded((b - a + 1) as i32) as i64;
        if how == "value" {
            return Ok(format!("Random value: {n}"));
        }
        let who = self.by.and_then(|b| self.g.entity(b)?.player()).map_or("Server".to_owned(), |p| p.profile.name.clone());
        let with = [who, n.to_string(), a.to_string(), b.to_string()].iter().map(|s| Nbt::from(s.as_str())).collect::<Vec<_>>();
        self.g.announce(Compound::new().with("translate", "commands.random.roll").with("with", with).into());
        Ok(String::new())
    }

    pub(super) fn recipe(&mut self) -> Answer {
        let give = match self.next("give or take")? {
            "give" => true,
            "take" => false,
            _ => return Err("Expected give or take".into()),
        };
        let s = self.next("targets")?;
        let who = self.who(s)?;
        let name = self.next("recipe")?.trim_start_matches("minecraft:");
        let mut n = 0;
        for id in who {
            if let Some(p) = self.g.home(id).entities.player(id) {
                let (k, w) = p.book.change(name, give).ok_or(format!("Unknown recipe: {name}"))?;
                w.iter().for_each(|w| p.send(w));
                n += k;
            }
        }
        match (n, give) {
            (0, _) => Err("Nothing changed".into()),
            (n, true) => Ok(format!("Unlocked {n} recipes")),
            (n, false) => Ok(format!("Took {n} recipes")),
        }
    }

    pub(super) fn spreadplayers(&mut self) -> Answer {
        let base = self.at();
        let mut axis = |i: usize| -> Result<f64, String> {
            let s = self.next("position")?;
            let n = |t: &str| t.parse::<f64>().map_err(|_| format!("Not a position: {s}"));
            match s.strip_prefix('~') {
                Some("") => Ok(base[i]),
                Some(r) => Ok(base[i] + n(r)?),
                None => Ok(n(s)? + if s.contains('.') { 0.0 } else { 0.5 }),
            }
        };
        let (x, z) = (axis(0)?, axis(2)?);
        let (apart, reach): (f64, f64) = (self.number("distance")?, self.number("range")?);
        if apart < 0.0 || reach < 1.0 {
            return Err("The distance has to be at least 0, and the range at least 1".into());
        }
        let d = self.world();
        let mut top = self.g.part_of(d).high() - 1;
        if self.words.front() == Some(&"under") {
            self.words.pop_front();
            top = self.number("height")?;
        }
        if !matches!(self.next("true or false")?, "true" | "false") {
            return Err("Say whether teams stay together: true or false".into());
        }
        let s = self.next("targets")?;
        let who = self.who(s)?;
        let w = self.g.part_of(d);
        if top < w.low() {
            return Err(format!("Below the world, which starts at {}", w.low()));
        }
        let (lo, hi) = ([x - reach, z - reach], [x + reach, z + reach]);
        let all_there = Self::all_loaded(w, block_at([lo[0], w.low() as f64, lo[1]]), block_at([hi[0], w.low() as f64, hi[1]]));
        all_there.map_err(|_| "Not all of the area is loaded")?;
        let ground = |w: &World, x: f64, z: f64| {
            let (x, z) = (x.floor() as i32, z.floor() as i32);
            let air = |y: i32| w.get(BlockPos::new(x, y, z)).is_air();
            let (mut two, mut one, mut y) = (air(top + 1), air(top), top);
            while y > w.low() {
                y -= 1;
                let now = air(y);
                if !now && one && two {
                    return y + 1;
                }
                (two, one) = (one, now);
            }
            top + 1
        };
        let safe = |w: &World, p: [f64; 2]| {
            let y = ground(w, p[0], p[1]) - 1;
            let s = w.get(BlockPos::new(p[0].floor() as i32, y, p[1].floor() as i32));
            y < top && !s.is_liquid_block() && s.tag(BlockTag::EntitiesCanTeleportTo)
        };
        let any = |r: &mut vs_math::random::LegacyRandom| [lo[0] + r.next_double() * (hi[0] - lo[0]), lo[1] + r.next_double() * (hi[1] - lo[1])];
        let mut r = vs_math::random::LegacyRandom::new(w.rng.next_long());
        let mut spots: Vec<[f64; 2]> = who.iter().map(|_| any(&mut r)).collect();
        let mut again = true;
        let mut tries = 0;
        while again && tries < 10_000 {
            (again, tries) = (false, tries + 1);
            for i in 0..spots.len() {
                let me = spots[i];
                let near: Vec<[f64; 2]> = spots.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| [o[0] - me[0], o[1] - me[1]]).filter(|v| v[0].hypot(v[1]) < apart).collect();
                if !near.is_empty() {
                    let v = [0, 1].map(|k| near.iter().map(|v| v[k]).sum::<f64>() / near.len() as f64);
                    let l = v[0].hypot(v[1]);
                    spots[i] = if l > 0.0 { [me[0] - v[0] / l, me[1] - v[1] / l] } else { any(&mut r) };
                    again = true;
                }
                let kept = [0, 1].map(|k| spots[i][k].clamp(lo[k], hi[k]));
                again |= kept != spots[i];
                spots[i] = kept;
            }
            if !again {
                for p in &mut spots {
                    if !safe(w, *p) {
                        *p = any(&mut r);
                        again = true;
                    }
                }
            }
        }
        if again {
            return Err(format!("Could not find room for {} entities around {x:.1} {z:.1}. Try a smaller distance", who.len()));
        }
        let to: Vec<V3> = spots.iter().map(|p| [p[0].floor() + 0.5, ground(w, p[0], p[1]) as f64, p[1].floor() + 0.5]).collect();
        let n = who.len();
        who.into_iter().zip(to).for_each(|(id, at)| self.g.send_to_world(id, d, at));
        Ok(format!("Spread {n} entities around {x:.1} {z:.1}"))
    }

    pub(super) fn place(&mut self) -> Answer {
        if self.next("feature")? != "feature" {
            return Err("Only features can be placed so far: /place feature <name> [position]".into());
        }
        let name = self.next("feature")?.trim_start_matches("minecraft:");
        let f = crate::feature::read(name, self.world()).ok_or(format!("Unknown feature: {name}"))?;
        let p = if self.words.is_empty() { block_at(self.at()) } else { self.block_pos()? };
        let d = self.world();
        let (c, w) = (p.chunk(), self.g.part_of(d));
        let near = (-1..=1).all(|x| (-1..=1).all(|z| w.chunks.contains_key(&ChunkPos::new(c.x + x, c.z + z))));
        if !near || !w.inside(p.y) {
            return Err("That position is not loaded".into());
        }
        let done = self.by_hand(d, |w| crate::feature::with_world_random(w, |w, r| f.place(w, r, p)));
        if done { Ok(format!("Placed {name} at {} {} {}", p.x, p.y, p.z)) } else { Err("Could not place the feature there".into()) }
    }

    pub(super) fn data_get(&mut self) -> Answer {
        if self.next("get")? != "get" {
            return Err("Only /data get is possible so far".into());
        }
        let d = self.world();
        let c = match self.next("block or entity")? {
            "block" => {
                let p = self.block_pos()?;
                let w = self.g.part_of(d);
                let e = w.block_entity(p).ok_or("The target block has no data")?;
                crate::save::chunk::save_block_entity(e, p)
            }
            "entity" => {
                let s = self.next("target")?;
                let id = self.who(s)?[0];
                let w = self.g.home(id);
                match w.entities.get_mut(id) {
                    Some(e) if e.player().is_some() => crate::save::entity::save_player(e),
                    _ => w.entities.get(id).and_then(|e| crate::save::entity::save(w, e)).ok_or("Nothing is known about the target")?,
                }
            }
            s => return Err(format!("Expected block or entity: {s}")),
        };
        let mut v = Nbt::from(c);
        if let Some(path) = self.words.pop_front() {
            for part in path.split('.') {
                let (name, list) = part.split_once('[').map_or((part, None), |(n, i)| (n, i.strip_suffix(']')));
                if !name.is_empty() {
                    v = v.as_compound().and_then(|c| c.get(name.trim_matches('"'))).cloned().ok_or(format!("Nothing found at {path}"))?;
                }
                if let Some(i) = list {
                    let i: i32 = i.parse().map_err(|_| format!("Not possible here: {part}"))?;
                    v = match &v {
                        Nbt::List(l) => l.get(if i < 0 { l.len() as i32 + i } else { i } as usize).cloned(),
                        _ => None,
                    }
                    .ok_or(format!("Nothing found at {path}"))?;
                }
            }
        }
        Ok(crate::snbt::show(&v))
    }

    // ---- execute ----

    /// The way whoever runs this looks.
    pub(super) fn look(&self) -> (f32, f32) {
        self.look.or_else(|| self.by.and_then(|b| self.g.entity(b)).map(|e| (e.yaw, e.pitch))).unwrap_or_default()
    }

    /// The place from which `^` and `facing` count.
    pub(super) fn anchor(&self, at: V3) -> V3 {
        let high = self.by.filter(|_| self.eyes).and_then(|b| self.g.entity(b)).map_or(0.0, |e| e.eye as f64);
        [at[0], at[1] + high, at[2]]
    }

    fn enter(&mut self, f: Frame) {
        (self.by, self.place, self.realm, self.look, self.eyes) = (f.by, f.at, f.world, f.look, f.eyes);
    }

    pub(super) fn execute(&mut self) -> Answer {
        let was = Frame { by: self.by, at: self.place, world: self.realm, look: self.look, eyes: self.eyes };
        let out = self.execute_all(was);
        self.enter(was);
        out
    }

    fn execute_all(&mut self, start: Frame) -> Answer {
        let mut all = vec![start];
        // Every step reads the same words again for each of those it runs for.
        loop {
            let Some(what) = self.words.pop_front() else {
                return if all.is_empty() { Err("Test failed".into()) } else { Ok(format!("Test passed, count: {}", all.len())) };
            };
            if what == "run" {
                break;
            }
            let from = self.words.clone();
            let (mut next, mut left) = (Vec::new(), None);
            for f in all {
                self.enter(f);
                self.words = from.clone();
                next.extend(self.step(what, f)?);
                left = Some(self.words.clone());
                if next.len() > 65_536 {
                    return Err("Too many at once".into());
                }
            }
            if next.is_empty() {
                return Err(if matches!(what, "if" | "unless") { "Test failed" } else { "No entity was found" }.into());
            }
            self.words = left.unwrap_or_default();
            all = next;
        }
        let name = self.next("command")?;
        let (words, text) = (self.words.clone(), self.rest());
        let whole = self.text;
        let name = name.trim_start_matches("minecraft:");
        let many = all.len();
        let (mut good, mut last) = (0, Err("Nothing happened".to_owned()));
        for f in all {
            // Those that died on the way do nothing any more.
            if f.by.is_some_and(|b| self.g.entity(b).is_none()) {
                continue;
            }
            self.enter(f);
            (self.words, self.text) = (words.clone(), if text.is_empty() { &whole[whole.len()..] } else { text });
            let r = self.run(name);
            self.text = whole;
            good += r.is_ok() as i32;
            if r.is_ok() || good == 0 {
                last = r;
            }
        }
        match last {
            Ok(t) if many > 1 => Ok(format!("{t}{}(ran {good} times)", if t.is_empty() { "" } else { " " })),
            r => r,
        }
    }

    /// One step of `execute`: who goes on, and from where.
    fn step(&mut self, what: &str, f: Frame) -> Result<Vec<Frame>, String> {
        let place = |g: &crate::game::Game, id: i32, f: Frame| {
            g.entity(id).map(|e| Frame { at: Some(e.pos), look: Some((e.yaw, e.pitch)), world: g.islands().find(|w| w.entities.has(id)).map(|w| w.env.dimension), ..f })
        };
        Ok(match what {
            "as" => {
                let s = self.next("targets")?;
                // Only who runs it changes, not the place.
                let (at, world, look) = (self.at(), self.world(), self.look());
                self.seek(s)?.into_iter().map(|id| Frame { by: Some(id), at: Some(at), world: Some(world), look: Some(look), eyes: f.eyes }).collect()
            }
            "at" => {
                let s = self.next("targets")?;
                self.seek(s)?.into_iter().filter_map(|id| place(self.g, id, f)).collect()
            }
            "positioned" if self.words.front() == Some(&"as") => {
                self.words.pop_front();
                let s = self.next("targets")?;
                self.seek(s)?.into_iter().filter_map(|id| Some(Frame { at: place(self.g, id, f)?.at, ..f })).collect()
            }
            "positioned" => vec![Frame { at: Some(self.pos(true)?), eyes: false, ..f }],
            "rotated" if self.words.front() == Some(&"as") => {
                self.words.pop_front();
                let s = self.next("targets")?;
                self.seek(s)?.into_iter().filter_map(|id| Some(Frame { look: place(self.g, id, f)?.look, ..f })).collect()
            }
            "rotated" => vec![Frame { look: Some(self.view()?), ..f }],
            "facing" => {
                let at = self.anchor(self.at());
                let to = self.goal()?;
                vec![Frame { look: Some(toward(at, to)), ..f }]
            }
            "anchored" => match self.next("eyes or feet")? {
                "eyes" => vec![Frame { eyes: true, ..f }],
                "feet" => vec![Frame { eyes: false, ..f }],
                s => return Err(format!("Expected eyes or feet: {s}")),
            },
            "align" => {
                let s = self.next("axes")?;
                if s.is_empty() || !s.chars().all(|c| "xyz".contains(c)) {
                    return Err(format!("Not axes: {s}"));
                }
                let mut at = self.at();
                s.chars().for_each(|c| at[c as usize - 'x' as usize] = at[c as usize - 'x' as usize].floor());
                vec![Frame { at: Some(at), ..f }]
            }
            "in" => {
                let d = self.dimension()?;
                let (from, mut at) = (self.world(), self.at());
                // Eight blocks here are one there.
                let by = match (from, d) {
                    (Dimension::Nether, t) if t != Dimension::Nether => 8.0,
                    (s, Dimension::Nether) if s != Dimension::Nether => 0.125,
                    _ => 1.0,
                };
                (at[0], at[2]) = (at[0] * by, at[2] * by);
                vec![Frame { world: Some(d), at: Some(at), ..f }]
            }
            "if" | "unless" => {
                let yes = match self.next("condition")? {
                    "entity" => {
                        let s = self.next("targets")?;
                        !self.seek(s)?.is_empty()
                    }
                    "block" => {
                        let (p, d) = (self.block_pos()?, self.world());
                        let is = self.filter()?;
                        let w = self.g.part_of(d);
                        Self::all_loaded(w, p, p)?;
                        is.has(w.get(p))
                    }
                    "loaded" => {
                        let (p, d) = (self.block_pos()?, self.world());
                        self.g.part_of(d).loaded(p)
                    }
                    "dimension" => self.dimension()? == self.world(),
                    s => return Err(format!("Not possible here yet: {what} {s}")),
                };
                if yes == (what == "if") { vec![f] } else { vec![] }
            }
            s => return Err(format!("Not possible here yet: {s}")),
        })
    }
}

/// Containers spill nothing, and neighbours hear of the changes once all blocks stand.
const QUIET: u32 = flag::CLIENTS | flag::KEEP_CONTENTS;
/// Changes nothing but the block itself.
const STRICT: u32 = flag::CLIENTS | flag::NO_SHAPES | flag::NO_DROPS | flag::KEEP_CONTENTS | flag::NO_ON_PLACE;

const SOURCES: [&str; 11] = ["master", "music", "record", "weather", "block", "hostile", "neutral", "player", "ambient", "voice", "ui"];

/// Yaw and pitch from one place to another.
pub(super) fn toward(from: V3, to: V3) -> (f32, f32) {
    let d = sub(to, from);
    let flat = d[0].hypot(d[2]);
    let pitch = -(d[1].atan2(flat).to_degrees()) as f32;
    let yaw = d[2].atan2(d[0]).to_degrees() as f32 - 90.0;
    (crate::player::wrap_degrees(yaw), crate::player::wrap_degrees(pitch))
}

/// What waits to happen in an area: block, time left and priority.
fn area_ticks(w: &World, a: BlockPos, b: BlockPos) -> Vec<(BlockPos, u16, i32, i8)> {
    let (from, to) = (a.chunk(), b.chunk());
    let mut all = Vec::new();
    for c in (from.x..=to.x).flat_map(|x| (from.z..=to.z).map(move |z| ChunkPos::new(x, z))).filter_map(|c| w.chunks.get(&c)) {
        let here = c.block_ticks.iter().map(|t| (t.order, c.unkey(t.key), t.what, (t.time - w.env.game_time) as i32, t.priority));
        all.extend(here.filter(|t| (a.x..=b.x).contains(&t.1.x) && (a.y..=b.y).contains(&t.1.y) && (a.z..=b.z).contains(&t.1.z)));
    }
    all.sort_unstable_by_key(|t| t.0);
    all.into_iter().map(|t| (t.1, t.2, t.3, t.4)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_coordinates() {
        let near = |a: V3, b: V3| assert!(dist2(a, b) < 1e-9, "{a:?} {b:?}");
        // South, level: forward is +z, left is +x.
        near(along((0.0, 0.0), [0.0, 0.0, 3.0]), [0.0, 0.0, 3.0]);
        near(along((0.0, 0.0), [2.0, 0.0, 0.0]), [2.0, 0.0, 0.0]);
        near(along((0.0, 0.0), [0.0, 1.0, 0.0]), [0.0, 1.0, 0.0]);
        // Straight down.
        near(along((0.0, 90.0), [0.0, 0.0, 1.0]), [0.0, -1.0, 0.0]);
        near([toward([0.0; 3], [0.0, 0.0, 5.0]).0 as f64, 0.0, 0.0], [0.0; 3]);
        assert_eq!(toward([0.0; 3], [5.0, 0.0, 0.0]).0, -90.0);
    }
}
