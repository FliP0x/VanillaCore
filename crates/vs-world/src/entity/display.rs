//! Displays of blocks, items and texts, and interactions: invisible boxes that notice clicks.
//!
//! Nothing in the world moves or hurts them, so they cost next to nothing. All they do is look like something.

use super::track::Val;
use super::{Body, Entity};
use crate::block_entity::{read_state, state_nbt};
use crate::item::Stack;
use crate::save::Save as _;
use crate::world::World;
use vs_data::{AIR, State};
use vs_data::ids::entity;
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

type Quat = [f32; 4];
/// Columns of rows.
type Mat = [[f32; 3]; 3];

const STILL: Quat = [0.0, 0.0, 0.0, 1.0];
const TURNS: [&str; 4] = ["fixed", "vertical", "horizontal", "center"];
const PLACES: [&str; 10] =
    ["none", "thirdperson_lefthand", "thirdperson_righthand", "firstperson_lefthand", "firstperson_righthand", "head", "gui", "ground", "fixed", "on_shelf"];
/// Bits of the style of a text.
const STYLES: [(&str, u8); 3] = [("shadow", 1), ("see_through", 2), ("default_background", 4)];
const LEFT: u8 = 8;
const RIGHT: u8 = 16;

#[derive(Clone, Debug)]
enum What {
    Block(State),
    Item(Stack, u8),
    Text { text: Nbt, wide: i32, back: i32, opacity: u8, style: u8 },
}

#[derive(Clone, Debug)]
pub struct Display {
    what: What,
    moved: [f32; 3],
    left: Quat,
    scale: [f32; 3],
    right: Quat,
    delay: i32,
    duration: i32,
    teleport: i32,
    turns: u8,
    /// Light of blocks and of the sky, if not that of the place.
    light: Option<(u8, u8)>,
    view: f32,
    shadow: [f32; 2],
    size: [f32; 2],
    glow: i32,
    /// Clients are to start moving it, even if the delay stayed the same.
    pub starts: bool,
}

#[derive(Clone, Debug)]
pub struct Touch {
    size: [f32; 2],
    response: bool,
    /// Who hit it and who used it last, and when.
    attack: Option<(u128, i64)>,
    used: Option<(u128, i64)>,
}

impl Default for Touch {
    fn default() -> Self {
        Self { size: [1.0; 2], response: false, attack: None, used: None }
    }
}

/// `NumericTag.intValue`.
fn whole(c: &Compound, k: &str) -> Option<i32> {
    let v = c.get(k)?;
    v.as_int().map(|n| n as i32).or_else(|| v.as_float().map(|n| n.floor() as i32))
}

fn on(c: &Compound, k: &str) -> bool {
    whole(c, k).is_some_and(|n| n as i8 != 0)
}

fn floats<const N: usize>(v: Option<&Nbt>) -> Option<[f32; N]> {
    let Nbt::List(l) = v? else { return None };
    let all: Vec<f32> = l.iter().map(|n| n.as_float().map(|n| n as f32)).collect::<Option<_>>()?;
    all.try_into().ok()
}

fn list(v: &[f32]) -> Nbt {
    v.iter().map(|n| Nbt::Float(*n)).collect::<Vec<_>>().into()
}

impl Display {
    /// What there is before anything is said about it. `None` for other kinds.
    fn of(kind: u16) -> Option<Self> {
        let what = match kind {
            entity::BLOCK_DISPLAY => What::Block(AIR),
            entity::ITEM_DISPLAY => What::Item(Stack::EMPTY, 0),
            entity::TEXT_DISPLAY => What::Text { text: "".into(), wide: 200, back: 0x4000_0000, opacity: 255, style: 0 },
            _ => return None,
        };
        Some(Self {
            what,
            moved: [0.0; 3],
            left: STILL,
            scale: [1.0; 3],
            right: STILL,
            delay: 0,
            duration: 0,
            teleport: 0,
            turns: 0,
            light: None,
            view: 1.0,
            shadow: [0.0, 1.0],
            size: [0.0; 2],
            glow: -1,
            starts: false,
        })
    }

    /// Whatever is not mentioned goes back to normal.
    fn read(&mut self, kind: u16, c: &Compound) {
        let Some(new) = Self::of(kind) else { return };
        *self = new;
        if let Some((moved, left, scale, right)) = c.get("transformation").and_then(transformation) {
            (self.moved, self.left, self.scale, self.right) = (moved, left, scale, right);
        }
        let num = |k: &str, or: f32| c.float(k).map_or(or, |v| v as f32);
        self.duration = whole(c, "interpolation_duration").unwrap_or(0);
        self.delay = whole(c, "start_interpolation").unwrap_or(0);
        self.teleport = whole(c, "teleport_duration").unwrap_or(0).clamp(0, 59);
        self.turns = c.str("billboard").and_then(|s| TURNS.iter().position(|t| *t == s)).unwrap_or(0) as u8;
        self.view = num("view_range", 1.0);
        self.shadow = [num("shadow_radius", 0.0), num("shadow_strength", 1.0)];
        self.size = [num("width", 0.0), num("height", 0.0)];
        self.glow = whole(c, "glow_color_override").unwrap_or(-1);
        self.light = c.compound("brightness").and_then(|b| {
            let one = |k: &str| whole(b, k).filter(|n| (0..16).contains(n)).map(|n| n as u8);
            Some((one("block")?, one("sky")?))
        });
        self.starts = true;
        match &mut self.what {
            What::Block(s) => *s = c.compound("block_state").and_then(read_state).unwrap_or(AIR),
            What::Item(s, place) => {
                *s = c.compound("item").map_or(Stack::EMPTY, Stack::read_nbt);
                *place = c.str("item_display").and_then(|s| PLACES.iter().position(|p| *p == s)).unwrap_or(0) as u8;
            }
            What::Text { text, wide, back, opacity, style } => {
                if let Some(t) = c.get("text").filter(|t| matches!(t, Nbt::String(_) | Nbt::Compound(_) | Nbt::List(_))) {
                    *text = short(t.clone());
                }
                *wide = whole(c, "line_width").unwrap_or(200);
                *back = whole(c, "background").unwrap_or(0x4000_0000);
                *opacity = whole(c, "text_opacity").unwrap_or(-1) as u8;
                *style = STYLES.iter().filter(|(k, _)| on(c, k)).fold(0, |s, (_, b)| s | b);
                *style |= match c.str("alignment") {
                    Some("left") => LEFT,
                    Some("right") => RIGHT,
                    _ => 0,
                };
            }
        }
    }

    fn write(&self, c: &mut Compound) {
        let t = Compound::new().with("translation", list(&self.moved)).with("left_rotation", list(&self.left)).with("scale", list(&self.scale)).with("right_rotation", list(&self.right));
        c.set("transformation", t);
        c.set("billboard", TURNS[self.turns as usize]);
        c.set("interpolation_duration", self.duration);
        c.set("teleport_duration", self.teleport);
        for (k, v) in [("view_range", self.view), ("shadow_radius", self.shadow[0]), ("shadow_strength", self.shadow[1]), ("width", self.size[0]), ("height", self.size[1])] {
            c.set(k, v);
        }
        c.set("glow_color_override", self.glow);
        if let Some((block, sky)) = self.light {
            c.set("brightness", Compound::new().with("block", block as i32).with("sky", sky as i32));
        }
        match &self.what {
            What::Block(s) => c.set("block_state", state_nbt(*s)),
            What::Item(s, place) => {
                if !s.is_empty() {
                    c.set("item", s.nbt());
                }
                c.set("item_display", PLACES[*place as usize]);
            }
            What::Text { text, wide, back, opacity, style } => {
                c.set("text", text.clone());
                c.set("line_width", *wide);
                c.set("background", *back);
                c.set("text_opacity", *opacity as i8);
                STYLES.iter().for_each(|(k, b)| c.set(k, style & b != 0));
                c.set("alignment", if style & LEFT != 0 { "left" } else if style & RIGHT != 0 { "right" } else { "center" });
            }
        }
    }

    pub fn values(&self, out: &mut Vec<(u8, Val)>) {
        let raw = |kind: u8, v: &[f32]| {
            let mut w = Writer::new();
            v.iter().for_each(|n| _ = w.f32(*n));
            Val::Raw(kind, w.0)
        };
        out.extend([
            (8, Val::Int(self.delay)),
            (9, Val::Int(self.duration)),
            (10, Val::Int(self.teleport)),
            (11, raw(39, &self.moved)),
            (12, raw(39, &self.scale)),
            (13, raw(40, &self.left)),
            (14, raw(40, &self.right)),
            (15, Val::Byte(self.turns)),
            (16, Val::Int(self.light.map_or(-1, |(block, sky)| (block as i32) << 4 | (sky as i32) << 20))),
            (17, Val::Float(self.view)),
            (18, Val::Float(self.shadow[0])),
            (19, Val::Float(self.shadow[1])),
            (20, Val::Float(self.size[0])),
            (21, Val::Float(self.size[1])),
            (22, Val::Int(self.glow)),
        ]);
        match &self.what {
            What::Block(s) => out.push((23, Val::State(*s))),
            What::Item(s, place) => out.extend([(23, Val::Item(s.clone())), (24, Val::Byte(*place))]),
            What::Text { text, wide, back, opacity, style } => {
                let mut w = Writer::new();
                text.write(&mut w);
                out.extend([(23, Val::Raw(5, w.0)), (24, Val::Int(*wide)), (25, Val::Int(*back)), (26, Val::Byte(*opacity)), (27, Val::Byte(*style))]);
            }
        }
    }
}

/// A text without anything special about it is written as just that.
fn short(t: Nbt) -> Nbt {
    match t {
        Nbt::Compound(c) if c.0.len() == 1 && c.str("text").is_some() => c.str("text").unwrap_or_default().into(),
        // The others in a list hang on the first.
        Nbt::List(mut l) if !l.is_empty() => {
            let first = match l.remove(0) {
                Nbt::String(s) => Compound::new().with("text", s.as_str()),
                Nbt::Compound(c) => c,
                t => return t,
            };
            let mut all = first.list("extra").to_vec();
            all.extend(l.into_iter().map(short));
            if all.is_empty() { short(first.into()) } else { first.with("extra", all).into() }
        }
        t => t,
    }
}

impl Touch {
    fn read(&mut self, c: &Compound) {
        let num = |k: &str| c.float(k).map_or(1.0, |v| v as f32);
        let who = |k: &str| {
            let c = c.compound(k)?;
            let mut u = 0u128;
            u.load(c.get("player")?);
            Some((u, c.int("timestamp")?))
        };
        *self = Self { size: [num("width"), num("height")], response: on(c, "response"), attack: who("attack"), used: who("interaction") };
    }

    fn write(&self, c: &mut Compound) {
        c.set("width", self.size[0]);
        c.set("height", self.size[1]);
        for (k, who) in [("attack", self.attack), ("interaction", self.used)] {
            if let Some((u, at)) = who {
                c.set(k, Compound::new().with("player", u.save()).with("timestamp", at));
            }
        }
        c.set("response", self.response);
    }

    pub fn values(&self, out: &mut Vec<(u8, Val)>) {
        out.extend([(8, Val::Float(self.size[0])), (9, Val::Float(self.size[1])), (10, Val::Bool(self.response))]);
    }

    pub fn size(&self) -> (f32, f32) {
        (self.size[0], self.size[1])
    }
}

/// The body of one of these, if the kind is one.
pub fn body(kind: u16) -> Option<Body> {
    if kind == entity::INTERACTION { Some(Body::Touch(Box::default())) } else { Display::of(kind).map(|d| Body::Display(Box::new(d))) }
}

/// Reads what is special about them. Does nothing with others.
pub fn describe(e: &Entity, c: &mut Compound) {
    if let Body::Display(d) = &e.body {
        c.set("start_interpolation", d.delay);
    }
}

pub fn read(e: &mut Entity, c: &Compound) {
    let kind = e.kind;
    match &mut e.body {
        Body::Display(d) => d.read(kind, c),
        Body::Touch(t) => {
            t.read(c);
            e.resize();
        }
        _ => {}
    }
}

/// Adds what is special about them.
pub fn write(e: &Entity, c: &mut Compound) {
    match &e.body {
        Body::Display(d) => d.write(c),
        Body::Touch(t) => t.write(c),
        _ => {}
    }
}

/// `skipAttackInteraction`. Returns whether that was all.
pub fn hit(e: &mut Entity, by: &Entity, w: &World) -> bool {
    let Body::Touch(t) = &mut e.body else { return false };
    t.attack = Some((by.uuid, w.env.game_time));
    !t.response
}

pub fn used(e: &mut Entity, by: &Entity, w: &World) {
    if let Body::Touch(t) = &mut e.body {
        t.used = Some((by.uuid, w.env.game_time));
    }
}

// ---- transformations ----

type Parts = ([f32; 3], Quat, [f32; 3], Quat);

fn transformation(v: &Nbt) -> Option<Parts> {
    if let Some(m) = floats::<16>(Some(v)) {
        return Some(take_apart(&m));
    }
    let c = v.as_compound()?;
    let turn = |k: &str| {
        let v = c.get(k)?;
        if let Some(q) = floats::<4>(Some(v)) {
            return Some(normal(q));
        }
        let a = v.as_compound()?;
        let [x, y, z] = floats::<3>(a.get("axis"))?;
        let half = a.float("angle")? as f32 * 0.5;
        Some([x * half.sin(), y * half.sin(), z * half.sin(), half.cos()])
    };
    Some((floats(c.get("translation"))?, turn("left_rotation")?, floats(c.get("scale"))?, turn("right_rotation")?))
}

fn normal(q: Quat) -> Quat {
    let by = 1.0 / q.iter().map(|n| n * n).sum::<f32>().sqrt();
    q.map(|n| n * by)
}

fn times([ax, ay, az, aw]: Quat, [bx, by, bz, bw]: Quat) -> Quat {
    [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx, aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
}

fn mul(a: &Mat, b: &Mat) -> Mat {
    std::array::from_fn(|c| std::array::from_fn(|r| (0..3).map(|k| a[k][r] * b[c][k]).sum()))
}

fn flip(a: &Mat) -> Mat {
    std::array::from_fn(|c| std::array::from_fn(|r| a[r][c]))
}

fn turned([x, y, z, w]: Quat) -> Mat {
    [
        [w * w + x * x - z * z - y * y, 2.0 * (x * y + z * w), 2.0 * (x * z - y * w)],
        [2.0 * (x * y - z * w), y * y - z * z + w * w - x * x, 2.0 * (y * z + x * w)],
        [2.0 * (y * w + x * z), 2.0 * (y * z - x * w), z * z - y * y - x * x + w * w],
    ]
}

/// A turn about one axis, by the sine and cosine of half of it.
#[derive(Clone, Copy)]
struct Turn {
    sin: f32,
    cos: f32,
}

impl Turn {
    fn new(sin: f32, cos: f32) -> Self {
        let by = 1.0 / (sin * sin + cos * cos).sqrt();
        Self { sin: by * sin, cos: by * cos }
    }

    fn back(self) -> Self {
        Self { sin: -self.sin, cos: self.cos }
    }

    fn about(self, axis: usize) -> (Quat, Mat) {
        let mut q = [0.0, 0.0, 0.0, self.cos];
        q[axis] = self.sin;
        let (c, s) = (self.cos * self.cos - self.sin * self.sin, 2.0 * self.sin * self.cos);
        let m = match axis {
            0 => [[1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c]],
            1 => [[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c]],
            _ => [[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]],
        };
        (q, m)
    }

    /// `approxGivensQuat`
    fn rough(a: f32, b: f32, c: f32) -> Self {
        let (cos, sin) = (2.0 * (a - c), b);
        let g = 3.0 + 2.0 * 2f32.sqrt();
        if g * sin * sin < cos * cos {
            return Self::new(sin, cos);
        }
        let half = std::f32::consts::FRAC_PI_8;
        Self { sin: half.sin(), cos: half.cos() }
    }

    /// `qrGivensQuat`
    fn exact(a: f32, b: f32) -> Self {
        let p = (a as f64).hypot(b as f64) as f32;
        let sin = if p > 1e-6 { b } else { 0.0 };
        let cos = a.abs() + p.max(1e-6);
        if a < 0.0 { Self::new(cos, sin) } else { Self::new(sin, cos) }
    }
}

/// `MatrixUtil.svdDecompose`: a move, a turn, a stretch and another turn that together do what the matrix does.
/// There are many ways to split it. Clients blend these parts, so they have to be the same as in Mojang's game.
fn take_apart(rows: &[f32; 16]) -> Parts {
    let by = 1.0 / rows[15];
    let input: Mat = std::array::from_fn(|c| std::array::from_fn(|r| rows[r * 4 + c] * by));
    let moved = [rows[3] * by, rows[7] * by, rows[11] * by];
    let mut a = mul(&flip(&input), &input);
    let mut v = STILL;
    let around = |a: &mut Mat, v: &mut Quat, t: Turn, axis: usize| {
        let (q, m) = t.about(axis);
        *v = times(*v, q);
        *a = mul(&flip(&m), &mul(a, &m));
    };
    for _ in 0..5 {
        if a[0][1] * a[0][1] + a[1][0] * a[1][0] > 1e-6 {
            let t = Turn::rough(a[0][0], 0.5 * (a[0][1] + a[1][0]), a[1][1]);
            around(&mut a, &mut v, t, 2);
        }
        if a[0][2] * a[0][2] + a[2][0] * a[2][0] > 1e-6 {
            let t = Turn::rough(a[0][0], 0.5 * (a[0][2] + a[2][0]), a[2][2]).back();
            around(&mut a, &mut v, t, 1);
        }
        if a[1][2] * a[1][2] + a[2][1] * a[2][1] > 1e-6 {
            let t = Turn::rough(a[1][1], 0.5 * (a[1][2] + a[2][1]), a[2][2]);
            around(&mut a, &mut v, t, 0);
        }
    }
    let v = normal(v);
    let (flat0, flat1) = ((a[0][0] as f64) < 1e-6, (a[1][1] as f64) < 1e-6);
    let mut u = STILL;
    let mut left = mul(&input, &turned(v));
    let mut step = |left: &mut Mat, t: Turn, axis: usize| {
        let (q, m) = t.about(axis);
        u = times(u, q);
        *left = mul(&flip(&m), left);
    };
    let t = if flat0 { Turn::exact(left[1][1], -left[1][0]) } else { Turn::exact(left[0][0], left[0][1]) };
    step(&mut left, t, 2);
    let t = if flat0 { Turn::exact(left[2][2], -left[2][0]) } else { Turn::exact(left[0][0], left[0][2]) };
    step(&mut left, t.back(), 1);
    let t = if flat1 { Turn::exact(left[2][2], -left[2][1]) } else { Turn::exact(left[1][1], left[1][2]) };
    step(&mut left, t, 0);
    (moved, u, [left[0][0], left[1][1], left[2][2]], [-v[0], -v[1], -v[2], v[3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turned, stretched, mirrored, sheared and flat ones do the same after being taken apart.
    #[test]
    fn parts_make_the_whole() {
        let all: [[f32; 16]; 5] = [
            [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            [0.0, -2.0, 0.0, 0.5, 1.0, 0.0, 0.0, -3.0, 0.0, 0.0, 0.25, 7.0, 0.0, 0.0, 0.0, 1.0],
            [0.3, 1.2, -0.4, 1.0, 0.9, -0.2, 0.7, 2.0, -1.1, 0.5, 0.6, 3.0, 0.0, 0.0, 0.0, 1.0],
            [-1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            [1.0, 0.4, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        ];
        for m in all {
            let (moved, u, s, v) = take_apart(&m);
            assert_eq!(moved, [m[3], m[7], m[11]]);
            let stretch: Mat = std::array::from_fn(|c| std::array::from_fn(|r| if c == r { s[c] } else { 0.0 }));
            let back = mul(&mul(&turned(u), &stretch), &turned(v));
            for c in 0..3 {
                for r in 0..3 {
                    assert!((back[c][r] - m[r * 4 + c]).abs() < 2e-3, "{m:?} came back as {back:?}");
                }
            }
        }
    }
}
