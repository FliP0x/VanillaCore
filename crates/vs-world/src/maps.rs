//! Maps: what is drawn on them, who carries them, and those that lead to structures.

use crate::block_entity::Data;
use crate::entity::Entity;
use crate::item::{Stack, Value};
use crate::rare::Search;
use crate::pos::{BlockPos, ChunkPos, Dir};
use crate::world::World;
use crate::chunk::Height;
use rustc_hash::FxHashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use vs_data::ids::{ItemTag, block, component, play_out};
use vs_data::{DataError, Dimension, State, data, default_state};
use vs_math::mth;
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Writer};

const SIZE: i32 = 128;
const PIXELS: usize = 128 * 128;
/// More banners and players than this do not fit.
const CROWDED: usize = 256;

static COLOURS: OnceLock<Vec<u8>> = OnceLock::new();

const NONE: u8 = 0;
const WATER: u8 = 12;
const DIRT: u8 = 10;
const STONE: u8 = 11;
const ORANGE: u8 = 15;
const BROWN: u8 = 26;
const LOW: u8 = 0;
const NORMAL: u8 = 1;
const HIGH: u8 = 2;
const LOWEST: u8 = 3;

/// The registry of signs on maps, in its order.
const SIGNS: [&str; 40] = [
    "player", "frame", "red_marker", "blue_marker", "target_x", "target_point", "player_off_map", "player_off_limits", "mansion", "monument",
    "banner_white", "banner_orange", "banner_magenta", "banner_light_blue", "banner_yellow", "banner_lime", "banner_pink", "banner_gray",
    "banner_light_gray", "banner_cyan", "banner_purple", "banner_blue", "banner_brown", "banner_green", "banner_red", "banner_black", "red_x",
    "village_desert", "village_plains", "village_savanna", "village_snowy", "village_taiga", "jungle_temple", "swamp_hut", "trial_chambers",
    "abandoned_camp", "ancient_city", "desert_pyramid", "mineshaft", "ocean_ruin_warm",
];
const PLAYER: u8 = 0;
const FRAME: u8 = 1;
const OFF_MAP: u8 = 6;
const OFF_LIMITS: u8 = 7;
const BANNER: u8 = 10;

/// Signs that count towards `CROWDED`.
fn counts(kind: u8) -> bool {
    matches!(kind, PLAYER | OFF_MAP | OFF_LIMITS | BANNER..=25) || kind == FRAME
}

pub fn sign(name: &str) -> Option<u8> {
    SIGNS.iter().position(|n| *n == name.trim_start_matches("minecraft:")).map(|i| i as u8)
}

pub fn load(root: &Path) -> Result<(), DataError> {
    let path = root.join("gamedata/map_colors.bin");
    let _ = COLOURS.set(vs_data::files::read(&path).map_err(|e| DataError::Io(path.display().to_string(), e))?.to_vec());
    Ok(())
}

pub fn colour(s: State) -> u8 {
    COLOURS.get().and_then(|c| c.get(s.0 as usize)).copied().unwrap_or(NONE)
}

/// What a sign on a map stands for.
#[derive(Clone, Debug, PartialEq)]
enum Key {
    Player(i32),
    Frame(BlockPos),
    Banner(BlockPos),
    /// From the item, such as the cross on a treasure map.
    Item(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Mark {
    kind: u8,
    x: i8,
    y: i8,
    turn: i8,
    name: Option<Nbt>,
    /// A player who hides from maps and is only shown to themselves.
    hidden: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Banner {
    at: BlockPos,
    colour: u8,
    name: Option<Nbt>,
}

/// Somebody who looks at the map.
#[derive(Clone, Debug)]
struct Viewer {
    id: i32,
    /// When they last carried it or saw it in a frame.
    carried: i64,
    framed: i64,
    /// What changed since they were last told: x and y, first and last.
    fresh: Option<[u8; 4]>,
    signs: bool,
    ticks: u32,
    step: i32,
}

#[derive(Clone, Debug)]
pub struct Map {
    dimension: Dimension,
    /// Which way every sign points at the moment, where nobody can tell north.
    spin: Option<i8>,
    x: i32,
    z: i32,
    scale: u8,
    tracks: bool,
    unlimited: bool,
    locked: bool,
    pixels: Box<[u8]>,
    banners: Vec<Banner>,
    frames: Vec<(BlockPos, i32)>,
    marks: Vec<(Key, Mark)>,
    viewers: Vec<Viewer>,
    dirty: bool,
    /// Whether a plugin draws it, and sends it to those who see it.
    foreign: bool,
}

impl Map {
    fn new(dimension: Dimension, x: f64, z: f64, scale: u8, tracks: bool, unlimited: bool) -> Self {
        let size = SIZE << scale;
        let middle = |v: f64| ((v + 64.0) / size as f64).floor() as i32 * size + size / 2 - 64;
        Self {
            dimension,
            spin: None,
            x: middle(x),
            z: middle(z),
            scale,
            tracks,
            unlimited,
            locked: false,
            pixels: vec![0; PIXELS].into(),
            banners: Vec::new(),
            frames: Vec::new(),
            marks: Vec::new(),
            viewers: Vec::new(),
            dirty: true,
            foreign: false,
        }
    }

    fn put(&mut self, x: i32, y: i32, c: u8) -> bool {
        let old = &mut self.pixels[(x + y * SIZE) as usize];
        if *old == c {
            return false;
        }
        *old = c;
        self.dirty = true;
        let (x, y) = (x as u8, y as u8);
        for v in &mut self.viewers {
            v.fresh = Some(match v.fresh {
                Some([a, b, c, d]) => [a.min(x), b.min(y), c.max(x), d.max(y)],
                None => [x, y, x, y],
            });
        }
        true
    }

    fn news(&mut self) {
        self.viewers.iter_mut().for_each(|v| v.signs = true);
    }

    fn unmark(&mut self, k: &Key) {
        if let Some(i) = self.marks.iter().position(|m| m.0 == *k) {
            self.marks.remove(i);
            self.news();
        }
    }

    /// `addDecoration`: puts a sign on the map, or takes it off if its place is out of reach.
    fn mark(&mut self, k: Key, mut kind: u8, at: (f64, f64), turn: f64, name: Option<Nbt>, hidden: bool) {
        let by = (1 << self.scale) as f32;
        let (dx, dz) = ((at.0 - self.x as f64) as f32 / by, (at.1 - self.z as f64) as f32 / by);
        if !(dx.abs() <= 63.0 && dz.abs() <= 63.0) {
            if kind == PLAYER {
                if dx.abs() < 320.0 && dz.abs() < 320.0 {
                    kind = OFF_MAP;
                } else if self.unlimited {
                    kind = OFF_LIMITS;
                } else {
                    return self.unmark(&k);
                }
            } else if !self.unlimited {
                return self.unmark(&k);
            }
        }
        let place = |d: f32| {
            if d <= -63.0 {
                -128
            } else if d >= 63.0 {
                127
            } else {
                (d as f64 * 2.0 + 0.5) as i32 as i8
            }
        };
        let turn = self.spin.unwrap_or(((if turn < 0.0 { turn - 8.0 } else { turn + 8.0 }) * 16.0 / 360.0) as i32 as i8 & 15);
        let new = Mark { kind, x: place(dx), y: place(dz), turn, name, hidden };
        match self.marks.iter_mut().find(|m| m.0 == k) {
            Some(m) if m.1 == new => return,
            Some(m) => m.1 = new,
            None => self.marks.push((k, new)),
        }
        self.news();
    }

    /// `calculateRotation`: in the Nether signs turn at random.
    fn turn_about(&mut self, now: i64) {
        if self.dimension.kind() == Dimension::Nether {
            let s = (now / 10) as i32;
            self.spin = Some((s.wrapping_mul(s).wrapping_mul(34187121).wrapping_add(s.wrapping_mul(121)) >> 15 & 15) as i8);
        }
    }

    fn viewer(&mut self, id: i32) -> &mut Viewer {
        let i = self.viewers.iter().position(|v| v.id == id).unwrap_or_else(|| {
            let new = Viewer { id, carried: i64::MIN, framed: i64::MIN, fresh: Some([0, 0, 127, 127]), signs: true, ticks: 0, step: 0 };
            self.viewers.push(new);
            self.viewers.len() - 1
        });
        &mut self.viewers[i]
    }

    /// Forgets those who no longer have the map.
    fn prune(&mut self, now: i64) {
        let left = |v: &Viewer| v.carried < now - 1;
        let gone: Vec<i32> = self.viewers.iter().filter(|v| left(v) && self.marks.iter().any(|m| m.0 == Key::Player(v.id))).map(|v| v.id).collect();
        gone.into_iter().for_each(|id| self.unmark(&Key::Player(id)));
        self.viewers.retain(|v| !left(v) || v.framed >= now - 20);
    }

    /// Signs that come with the item.
    fn take_signs(&mut self, it: &Stack) {
        let Some(Value::Raw(b)) = it.get(component::MAP_DECORATIONS) else { return };
        let Ok(Some(Nbt::Compound(c))) = Nbt::read(&mut Reader::new(b)) else { return };
        for (k, v) in c.entries() {
            let key = Key::Item(k.to_owned());
            let Some(v) = v.as_compound().filter(|_| self.marks.iter().all(|m| m.0 != key)) else { continue };
            let Some(kind) = v.str("type").and_then(sign) else { continue };
            let f = |k: &str| v.float(k).unwrap_or(0.0);
            self.mark(key, kind, (f("x"), f("z")), f("rotation"), None, false);
        }
    }

    /// What a viewer does not know yet.
    fn packet(&mut self, number: i32, id: i32) -> Option<Writer> {
        if self.foreign {
            return None;
        }
        let i = self.viewers.iter().position(|v| v.id == id)?;
        let v = &mut self.viewers[i];
        let fresh = v.fresh.take();
        let mut signs = false;
        if v.signs {
            signs = v.ticks % 5 == 0;
            v.ticks = v.ticks.wrapping_add(1);
            v.signs = !signs;
        }
        if fresh.is_none() && !signs {
            return None;
        }
        let mut w = Writer::packet(play_out::MAP_ITEM_DATA);
        w.varint(number).u8(self.scale).bool(self.locked).bool(signs);
        if signs {
            let list = || self.marks.iter().filter(|(k, m)| !m.hidden || *k == Key::Player(id));
            w.varint(list().count() as i32);
            for (_, m) in list() {
                w.varint(m.kind as i32).u8(m.x as u8).u8(m.y as u8).u8(m.turn as u8).bool(m.name.is_some());
                if let Some(n) = &m.name {
                    n.write(&mut w);
                }
            }
        }
        match fresh {
            None => _ = w.u8(0),
            Some([a, b, c, d]) => {
                let (wide, tall) = (c - a + 1, d - b + 1);
                w.u8(wide).u8(tall).u8(a).u8(b).varint(wide as i32 * tall as i32);
                for y in b as usize..=d as usize {
                    w.bytes(&self.pixels[y * 128 + a as usize..=y * 128 + c as usize]);
                }
            }
        }
        Some(w)
    }

    fn crowded(&self) -> bool {
        self.marks.iter().filter(|m| counts(m.1.kind)).count() > CROWDED
    }

    fn save(&self) -> Compound {
        let place = |p: &BlockPos| Nbt::from(vec![p.x, p.y, p.z]);
        let banner = |b: &Banner| {
            let mut c = Compound::new().with("pos", place(&b.at)).with("color", crate::menu::COLOURS[b.colour as usize]);
            if let Some(n) = &b.name {
                c.set("name", n.clone());
            }
            Nbt::from(c)
        };
        let frame = |(p, turn): &(BlockPos, i32)| Compound::new().with("pos", place(p)).with("rotation", *turn).with("entity_id", 0).into();
        let own = Compound::new()
            .with("dimension", self.dimension.full())
            .with("xCenter", self.x)
            .with("zCenter", self.z)
            .with("scale", self.scale as i8)
            .with("colors", self.pixels.iter().map(|b| *b as i8).collect::<Vec<_>>())
            .with("trackingPosition", self.tracks)
            .with("unlimitedTracking", self.unlimited)
            .with("locked", self.locked)
            .with("banners", self.banners.iter().map(banner).collect::<Vec<_>>())
            .with("frames", self.frames.iter().map(frame).collect::<Vec<Nbt>>());
        Compound::new().with("data", own)
    }

    fn load(c: &Compound) -> Option<Self> {
        let c = c.compound("data")?;
        let on = |k: &str, or: bool| c.int(k).map_or(or, |v| v != 0);
        let d = c.str("dimension").and_then(Dimension::named).unwrap_or_default();
        let mut m = Self::new(d, 0.0, 0.0, c.int("scale").unwrap_or(0).clamp(0, 4) as u8, on("trackingPosition", true), on("unlimitedTracking", false));
        (m.x, m.z) = (c.int("xCenter")? as i32, c.int("zCenter")? as i32);
        (m.locked, m.dirty) = (on("locked", false), false);
        if let Some(Nbt::ByteArray(b)) = c.get("colors")
            && b.len() == PIXELS
        {
            m.pixels = b.iter().map(|b| *b as u8).collect();
        }
        let place = |c: &Compound| match c.get("pos") {
            Some(Nbt::IntArray(v)) if v.len() == 3 => Some(BlockPos::new(v[0], v[1], v[2])),
            _ => None,
        };
        for b in c.list("banners").iter().filter_map(Nbt::as_compound) {
            let Some(at) = place(b) else { continue };
            let colour = crate::menu::COLOURS.iter().position(|n| Some(*n) == b.str("color")).unwrap_or(0) as u8;
            m.add_banner(Banner { at, colour, name: b.get("name").cloned() });
        }
        for f in c.list("frames").iter().filter_map(Nbt::as_compound) {
            let Some(at) = place(f) else { continue };
            m.frame(at, f.int("rotation").unwrap_or(0) as i32);
        }
        m.dirty = false;
        Some(m)
    }

    fn add_banner(&mut self, b: Banner) {
        self.mark(Key::Banner(b.at), BANNER + b.colour, (b.at.x as f64, b.at.z as f64), 180.0, b.name.clone(), false);
        self.banners.push(b);
        self.dirty = true;
    }

    fn frame(&mut self, at: BlockPos, turn: i32) {
        self.mark(Key::Frame(at), FRAME, (at.x as f64, at.z as f64), turn as f64, None, false);
        if !self.frames.contains(&(at, turn)) {
            self.frames.retain(|f| f.0 != at);
            self.frames.push((at, turn));
            self.dirty = true;
        }
    }

    /// `MapItem.update`: draws what is around the one who holds the map.
    fn draw(&mut self, w: &World, e: &Entity) {
        let scale = 1 << self.scale;
        let px = (e.pos[0] - self.x as f64).floor() as i32 / scale + 64;
        let py = (e.pos[2] - self.z as f64).floor() as i32 / scale + 64;
        // Under a roof only the surroundings show, as noise.
        let roof = w.env.dimension.kind() == Dimension::Nether;
        let r = 128 / scale / if roof { 2 } else { 1 };
        let v = self.viewer(e.id);
        v.step += 1;
        let step = v.step;
        // Banners are looked after only where there are any.
        let banners = !self.banners.is_empty();
        let mut again = false;
        for ix in (px - r + 1).max(0)..(px + r).min(SIZE) {
            if ix & 15 != step & 15 && !again {
                continue;
            }
            again = false;
            let mut last = 0.0;
            let x0 = (self.x / scale + ix - 64) * scale;
            let mut chunk = None;
            for iy in (py - r - 1).max(-1)..(py + r).min(SIZE) {
                let z0 = (self.z / scale + iy - 64) * scale;
                let c = ChunkPos::new(x0 >> 4, z0 >> 4);
                if chunk.is_none_or(|(p, _)| p != c) {
                    // What is not loaded stays as it is.
                    chunk = w.chunks.get(&c).map(|b| (c, b));
                }
                let Some((_, c)) = chunk else { continue };
                let (mut depth, mut height) = (0, 0.0);
                // Colours in the order they come up, and how often.
                let mut seen: [(u8, u32); 64] = [(0, 0); 64];
                let mut kinds = 0;
                if roof {
                    let n = x0.wrapping_add(z0.wrapping_mul(231871));
                    let n = n.wrapping_mul(n).wrapping_mul(31287121).wrapping_add(n.wrapping_mul(11));
                    seen[0] = (if n >> 20 & 1 == 0 { DIRT } else { STONE }, 1);
                    (kinds, height) = (1, 100.0);
                }
                for dx in 0..if roof { 0 } else { scale } {
                    for dz in 0..scale {
                        let (x, z) = ((x0 + dx) as usize & 15, (z0 + dz) as usize & 15);
                        let mut y = c.height(Height::WorldSurface, x, z);
                        let mut s = default_state(block::BEDROCK);
                        if y > w.low() {
                            loop {
                                y -= 1;
                                s = c.get(x, y, z);
                                if colour(s) != NONE || y <= w.low() {
                                    break;
                                }
                            }
                            if y > w.low() && s.has_fluid() {
                                let mut below = y - 1;
                                loop {
                                    let b = c.get(x, below, z);
                                    below -= 1;
                                    depth += 1;
                                    if below <= w.low() || !b.has_fluid() {
                                        break;
                                    }
                                }
                                if !s.sturdy(Dir::Up as u8, vs_data::Support::Full) {
                                    s = default_state(if s.is_lava() { block::LAVA } else { block::WATER });
                                }
                            }
                        }
                        if banners {
                            self.check_banners(w, x0 + dx, z0 + dz);
                        }
                        height += y as f64 / (scale * scale) as f64;
                        let k = colour(s);
                        match seen[..kinds].iter_mut().find(|e| e.0 == k) {
                            Some(e) => e.1 += 1,
                            None => {
                                seen[kinds] = (k, 1);
                                kinds += 1;
                            }
                        }
                    }
                }
                depth /= scale * scale;
                let mut most = seen[0];
                seen[1..kinds].iter().for_each(|e| if e.1 > most.1 { most = *e });
                let odd = (ix + iy & 1) as f64;
                let light = if most.0 == WATER {
                    let d = depth as f64 * 0.1 + odd * 0.2;
                    if d < 0.5 { HIGH } else if d > 0.9 { LOW } else { NORMAL }
                } else {
                    let d = (height - last) * 4.0 / (scale + 4) as f64 + (odd - 0.5) * 0.4;
                    if d > 0.6 { HIGH } else if d < -0.6 { LOW } else { NORMAL }
                };
                last = height;
                let far = (ix - px).pow(2) + (iy - py).pow(2);
                if iy >= 0 && far < r * r && (far <= (r - 2) * (r - 2) || odd != 0.0) {
                    again |= self.put(ix, iy, most.0 << 2 | light);
                }
            }
        }
    }

    /// Takes off banners that are gone or were replaced.
    fn check_banners(&mut self, w: &World, x: i32, z: i32) {
        let gone: Vec<BlockPos> = self.banners.iter().filter(|b| b.at.x == x && b.at.z == z && banner_at(w, b.at).as_ref() != Some(b)).map(|b| b.at).collect();
        for p in gone {
            self.banners.retain(|b| b.at != p);
            self.unmark(&Key::Banner(p));
            self.dirty = true;
        }
    }

    /// `renderBiomePreviewMap`: outlines of land and sea.
    fn outline(&mut self, wet: &[bool]) {
        let at = |x: i32, z: i32| wet[(z * SIZE + x) as usize];
        for x in 1..127 {
            for z in 1..127 {
                let n = (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (dx, dz))).filter(|d| *d != (0, 0) && at(x + d.0, z + d.1)).count();
                let (c, light) = if at(x, z) {
                    if n > 7 && z % 2 == 0 {
                        match (x + (mth::sin(z as f64) * 7.0) as i32) / 8 % 5 {
                            0 | 4 => (ORANGE, LOW),
                            1 | 3 => (ORANGE, NORMAL),
                            2 => (ORANGE, HIGH),
                            _ => (ORANGE, LOWEST),
                        }
                    } else if n > 7 {
                        continue;
                    } else if n > 5 {
                        (ORANGE, NORMAL)
                    } else if n > 1 {
                        (ORANGE, LOW)
                    } else {
                        (ORANGE, LOWEST)
                    }
                } else if n > 0 {
                    (BROWN, if n > 3 { NORMAL } else { LOWEST })
                } else {
                    continue;
                };
                self.put(x, z, c << 2 | light);
            }
        }
    }
}

fn banner_at(w: &World, p: BlockPos) -> Option<Banner> {
    let s = w.get(p);
    if !s.tag(vs_data::ids::BlockTag::Banners) {
        return None;
    }
    let of = s.block_info().name.trim_end_matches("_wall_banner").trim_end_matches("_banner");
    let colour = crate::menu::COLOURS.iter().position(|n| *n == of)? as u8;
    let name = match w.block_data(p) {
        Some(Data::Other(c)) => c.get("CustomName").cloned(),
        _ => None,
    };
    Some(Banner { at: p, colour, name })
}

// ---- all maps of a world ----

#[derive(Default, Debug)]
pub struct Maps {
    list: FxHashMap<i32, Map>,
    next: i32,
}

pub type Shared = Arc<Mutex<Maps>>;

fn lock(m: &Shared) -> MutexGuard<'_, Maps> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The number of the map an item shows.
pub fn number(s: &Stack) -> Option<i32> {
    match s.get(component::MAP_ID) {
        Some(Value::Int(n)) if !s.is_empty() => Some(*n),
        _ => None,
    }
}

impl Maps {
    fn add(&mut self, m: Map) -> i32 {
        self.next += 1;
        self.list.insert(self.next - 1, m);
        self.next - 1
    }

    /// Maps that changed since they were last saved, by file name.
    pub fn take_changed(m: &Shared) -> Vec<(String, Compound)> {
        let mut m = lock(m);
        let mut out: Vec<_> = m.list.iter_mut().filter_map(|(n, m)| std::mem::take(&mut m.dirty).then(|| (format!("map_{n}.dat"), m.save()))).collect();
        if !out.is_empty() {
            out.push(("vc_maps.dat".into(), Compound::new().with("next", m.next)));
        }
        out
    }

    pub fn load(read: impl Fn(&str) -> Option<Compound>) -> Shared {
        let next = read("vc_maps.dat").and_then(|c| c.int("next")).unwrap_or(0) as i32;
        let list = (0..next).filter_map(|n| Some((n, Map::load(&read(&format!("map_{n}.dat"))?)?))).collect();
        Arc::new(Mutex::new(Maps { list, next }))
    }
}

/// What plugins ask about maps and change in them.
pub fn plugin(w: &World, c: &Compound) -> Compound {
    let mut all = lock(&w.maps);
    let mut out = Compound::new();
    if let Some(d) = c.str("new").and_then(Dimension::named) {
        let n = all.add(Map::new(d, 0.0, 0.0, c.int("scale").unwrap_or(3) as u8, false, false));
        if let Some(m) = all.list.get_mut(&n) {
            (m.x, m.z) = (c.int("x").unwrap_or(0) as i32, c.int("z").unwrap_or(0) as i32);
        }
        return out.with("id", n);
    }
    // Who sees which of the maps that plugins draw.
    if c.get("seen").is_some() {
        let now = w.env.game_time;
        for (n, m) in all.list.iter().filter(|(_, m)| m.foreign) {
            let l: Vec<i32> = m.viewers.iter().filter(|v| v.carried >= now - 2 || v.framed >= now - 20).map(|v| v.id).collect();
            if !l.is_empty() {
                out.set(&n.to_string(), Nbt::IntArray(l));
            }
        }
        return out;
    }
    let Some(m) = c.int("id").and_then(|n| all.list.get_mut(&(n as i32))) else { return out };
    let mut changed = false;
    let mut on = |k: &str, to: &mut bool| {
        if let Some(v) = c.int(k) {
            (*to, changed) = (v != 0, true);
        }
    };
    on("locked", &mut m.locked);
    on("tracks", &mut m.tracks);
    on("unlimited", &mut m.unlimited);
    on("foreign", &mut m.foreign);
    let whole = [c.int("x"), c.int("z"), c.int("scale")];
    if whole.iter().any(Option::is_some) || c.get("world").is_some() {
        changed = true;
        m.x = whole[0].map_or(m.x, |v| v as i32);
        m.z = whole[1].map_or(m.z, |v| v as i32);
        m.scale = whole[2].map_or(m.scale, |v| v.clamp(0, 4) as u8);
        m.dimension = c.str("world").and_then(Dimension::named).unwrap_or(m.dimension);
        m.pixels.fill(0);
    }
    if changed {
        m.dirty = true;
        m.viewers.iter_mut().for_each(|v| (v.fresh, v.signs) = (Some([0, 0, 127, 127]), true));
    }
    out = out.with("x", m.x).with("z", m.z).with("scale", m.scale as i32).with("world", m.dimension.name()).with("tracks", m.tracks).with("unlimited", m.unlimited).with("locked", m.locked);
    if c.get("pixels").is_some() {
        out.set("pixels", Nbt::ByteArray(m.pixels.iter().map(|b| *b as i8).collect()));
        out.set("marks", m.marks.iter().map(|(_, k)| Nbt::from(vec![k.kind as i32, k.x as i32, k.y as i32, k.turn as i32])).collect::<Vec<_>>());
    }
    out
}

/// A new, empty map of the place where somebody stands.
pub fn start(w: &World, at: BlockPos) -> Stack {
    let n = lock(&w.maps).add(Map::new(w.env.dimension, at.x as f64, at.z as f64, 0, true, false));
    let mut s = Stack::new(vs_data::ids::item::FILLED_MAP, 1);
    s.set(component::MAP_ID, Value::Int(n));
    s
}

/// Everything about maps in one tick of a player: `inventoryTick` and `synchronizeSpecialItemUpdates`.
pub fn tick(e: &mut Entity, w: &World) {
    let selected = e.p().inv.selected;
    let found: Vec<(usize, i32)> = e.p().inv.slots.iter().enumerate().filter_map(|(i, s)| Some((i, number(s)?))).collect();
    if found.is_empty() {
        return;
    }
    let now = w.env.game_time;
    let hides = crate::entity::living::Gear::ARMOR.iter().any(|g| e.gear(*g).tag(ItemTag::MapInvisibilityEquipment));
    let mut all = lock(&w.maps);
    for (slot, n) in found {
        let Some(m) = all.list.get_mut(&n) else { continue };
        m.turn_about(now);
        let v = m.viewer(e.id);
        let new = v.carried < now - 1;
        v.carried = now;
        let here = m.dimension == w.env.dimension;
        if m.tracks && here {
            m.mark(Key::Player(e.id), PLAYER, (e.pos[0], e.pos[2]), e.yaw as f64, None, hides);
        }
        m.prune(now);
        if new || now % 20 == 0 {
            m.take_signs(&e.p().inv.slots[slot]);
        }
        if here && !m.locked && (slot == selected || slot == crate::inventory::OFF_HAND) {
            m.draw(w, e);
        }
        if let Some(p) = m.packet(n, e.id) {
            e.p().send(&p);
        }
    }
}

/// A map in a frame, every ten ticks.
pub fn in_frame(w: &mut World, it: &Stack, at: BlockPos, face: Dir, seen_by: &[i32]) {
    let Some(n) = number(it) else { return };
    let now = w.env.game_time;
    let turn = [-90, -90, 180, 0, 90, 270][face as usize];
    let maps = w.maps.clone();
    let mut all = lock(&maps);
    let Some(m) = all.list.get_mut(&n) else { return };
    m.turn_about(now);
    if m.tracks {
        m.frame(at, turn);
    }
    m.take_signs(it);
    for id in seen_by {
        m.viewer(*id).framed = now;
        if let (Some(p), Some(e)) = (m.packet(n, *id), w.entities.player(*id)) {
            e.send(&p);
        }
    }
    m.prune(now);
}

pub fn out_of_frame(w: &World, it: &Stack, at: BlockPos) {
    if let Some(n) = number(it)
        && let Some(m) = lock(&w.maps).list.get_mut(&n)
    {
        m.unmark(&Key::Frame(at));
        m.frames.retain(|f| f.0 != at);
        m.dirty = true;
    }
}

/// Whether a map shows so much that it may not go into a frame.
pub fn crowded(w: &World, it: &Stack) -> bool {
    number(it).is_some_and(|n| lock(&w.maps).list.get(&n).is_some_and(Map::crowded))
}

/// `toggleBanner`: notes a banner on the map or takes it off. `None` without a map.
pub fn toggle_banner(w: &World, it: &Stack, p: BlockPos) -> Option<bool> {
    let n = number(it)?;
    let mut all = lock(&w.maps);
    let m = all.list.get_mut(&n)?;
    m.turn_about(w.env.game_time);
    let by = (1 << m.scale) as f64;
    let (x, z) = ((p.x as f64 + 0.5 - m.x as f64) / by, (p.z as f64 + 0.5 - m.z as f64) / by);
    if x.abs() > 63.0 || z.abs() > 63.0 {
        return Some(false);
    }
    let Some(b) = banner_at(w, p) else { return Some(false) };
    if m.banners.contains(&b) {
        m.banners.retain(|o| *o != b);
        m.unmark(&Key::Banner(p));
        m.dirty = true;
        return Some(true);
    }
    if m.crowded() {
        return Some(false);
    }
    m.banners.retain(|o| o.at != p);
    m.add_banner(b);
    Some(true)
}

// ---- copies ----

/// What still has to happen to a map once it is taken out of a table.
const LOCK: i32 = 0;
const SCALE: i32 = 1;

fn planned(it: &Stack, what: i32) -> Stack {
    let mut s = it.with_count(1);
    s.set(component::MAP_POST_PROCESSING, Value::Int(what));
    s
}

/// What a cartography table makes. `None` leaves the old result.
pub fn drawn(w: &World, map: &Stack, with: &Stack) -> Stack {
    use vs_data::ids::item;
    let Some((scale, locked)) = number(map).and_then(|n| lock(&w.maps).list.get(&n).map(|m| (m.scale, m.locked))) else { return Stack::EMPTY };
    match with.item {
        _ if with.is_empty() => Stack::EMPTY,
        item::PAPER if map.tag(ItemTag::ExtendableMaps) && !locked && scale < 4 => planned(map, SCALE),
        item::GLASS_PANE if !locked => planned(map, LOCK),
        item::MAP => map.with_count(2),
        _ => Stack::EMPTY,
    }
}

/// A larger map out of a crafting grid, if this one can grow.
pub fn grown(w: &World, map: Stack) -> Option<Stack> {
    match map.get(component::MAP_POST_PROCESSING) {
        Some(_) => {
            let n = number(&map)?;
            (lock(&w.maps).list.get(&n)?.scale < 4).then_some(map)
        }
        None => Some(map),
    }
}

pub fn plan_growth(map: &Stack) -> Stack {
    planned(map, SCALE)
}

/// `onCraftedPostProcess`: makes the new map that a result stands for.
pub fn finish(w: &World, it: &mut Stack) {
    let Some(Value::Int(what)) = it.get(component::MAP_POST_PROCESSING).cloned() else { return };
    it.unset(component::MAP_POST_PROCESSING);
    let mut all = lock(&w.maps);
    let Some(old) = number(it).and_then(|n| all.list.get(&n)) else { return };
    let new = if what == LOCK {
        Map { locked: true, dirty: true, viewers: Vec::new(), frames: Vec::new(), ..old.clone() }
    } else {
        Map::new(old.dimension, old.x as f64, old.z as f64, (old.scale + 1).min(4), old.tracks, old.unlimited)
    };
    let n = all.add(new);
    it.set(component::MAP_ID, Value::Int(n));
}

// ---- maps that lead somewhere ----

/// The `exploration_map` step of loot tables and trades.
#[derive(Clone, Debug)]
pub struct Quest {
    to: String,
    sign: u8,
    zoom: u8,
    reach: i32,
    fresh: bool,
}

impl Quest {
    pub fn read(j: &serde_json::Value) -> Self {
        Self {
            to: j["destination"].as_str().unwrap_or_default().to_owned(),
            sign: j["decoration"].as_str().and_then(sign).unwrap_or(8),
            zoom: j["zoom"].as_i64().unwrap_or(2) as u8,
            reach: j["search_radius"].as_i64().unwrap_or(50) as i32,
            fresh: j["skip_existing_chunks"].as_bool().unwrap_or(true),
        }
    }

    /// Turns an item into a map to the nearest place of the kind. Without one it stays as it is.
    pub fn apply(&self, w: &World, it: &mut Stack, from: BlockPos) {
        self.show(w, it, self.search(w, from).and_then(Search::look));
    }

    /// The same, but plugins have a say.
    pub fn ask(&self, w: &mut World, it: &mut Stack, from: BlockPos) {
        let all = w.structures.clone();
        let Some(s) = self.search(w, from) else { return };
        let s = Search { all: all.as_deref().expect("it was there just now"), ..s };
        let found = w.seek(None, s);
        self.show(w, it, found);
    }

    fn search<'a>(&self, w: &'a World, from: BlockPos) -> Option<Search<'a>> {
        let all = w.structures.as_deref()?;
        let kinds = all.named(&self.to);
        if self.fresh {
            all.claim(&kinds, from);
        }
        Some(Search { all, kinds, from, reach: self.reach, fresh: self.fresh })
    }

    fn show(&self, w: &World, it: &mut Stack, found: Option<(BlockPos, usize)>) {
        let (Some((p, _)), Some(all)) = (found, &w.structures) else { return };
        let map = Map::new(w.env.dimension, p.x as f64, p.z as f64, self.zoom, true, true);
        let (scale, x, z) = (1 << self.zoom, map.x, map.z);
        let n = lock(&w.maps).add(map);
        it.set(component::MAP_ID, Value::Int(n));
        let one = Compound::new()
            .with("type", format!("minecraft:{}", SIGNS[self.sign as usize]))
            .with("x", p.x as f64)
            .with("z", p.z as f64)
            .with("rotation", 180.0f32);
        let mut b = Writer::new();
        Nbt::from(Compound::new().with("+", one)).write(&mut b);
        it.set(component::MAP_DECORATIONS, Value::Raw(b.0.into()));
        // The outlines take a while to work out and nothing depends on them, so the world does not wait.
        let (all, maps, zoom) = (all.clone(), w.maps.clone(), w.env.zoom);
        std::thread::spawn(move || {
            let (sx, sz) = ((x / scale - 64) * scale, (z / scale - 64) * scale);
            let low = [(sx - 2) >> 2, (crate::climate::SEA_LEVEL - 2) >> 2, (sz - 2) >> 2];
            let wide = (SIZE * scale / 4 + 2) as usize;
            let cells = all.terrain.biomes_in(low, [wide, 2, wide]);
            let biome = |c: [i32; 3]| cells[(c[1] - low[1]) as usize + 2 * ((c[0] - low[0]) as usize + wide * (c[2] - low[2]) as usize)];
            let wet: Vec<bool> = (0..SIZE * SIZE)
                .map(|i| {
                    let b = vs_gen::terrain::zoomed(zoom, sx + i % SIZE * scale, crate::climate::SEA_LEVEL, sz + i / SIZE * scale, biome);
                    data().biome_tag(vs_data::ids::BiomeTag::WaterOnMapOutlines, b)
                })
                .collect();
            if let Some(m) = lock(&maps).list.get_mut(&n) {
                m.outline(&wet);
            }
        });
    }
}
