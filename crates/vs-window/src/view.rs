//! What the window shows and how it is laid out. Knows nothing of real windows, so a picture of it can be made without one.

use crate::load::Load;
use crate::pages::*;
use crate::paint::{Area, Canvas, Colour, Face, Fonts, mix};
use std::collections::VecDeque;
use std::time::Instant;

pub(crate) const BACK: Colour = 0x171421;
pub(crate) const CARD: Colour = 0x211C31;
pub(crate) const WELL: Colour = 0x120F1B;
pub(crate) const EDGE: Colour = 0x35245C;
pub(crate) const MARK: Colour = 0x8E66E2;
/// Behind white letters.
pub(crate) const FULL: Colour = 0x6B45BD;
pub(crate) const TEXT: Colour = 0xF3F1F8;
pub(crate) const SOFT: Colour = 0xC5C6D0;
pub(crate) const DIM: Colour = 0x918DA3;
pub(crate) const WARN: Colour = 0xE8B34B;
pub(crate) const BAD: Colour = 0xEE6A7C;
const LOGO: &[u8] = include_bytes!("logo.rgba");
/// Seconds the graph goes back.
pub const PAST: usize = 120;
/// Lines of the console that stay.
const LINES: usize = 3000;
/// The time a tick may take.
const LIMIT: f32 = 50.0;

/// What the game says about itself once a second.
#[derive(Clone, Debug, Default)]
pub struct Glance {
    /// Milliseconds of the last second's ticks: the mean and the longest.
    pub tick: f32,
    pub worst: f32,
    pub per_second: f32,
    /// How many ticks a second there should be.
    pub wanted: f32,
    pub players: Vec<Guest>,
    pub places: i32,
    pub spawn: [i32; 3],
    pub entities: usize,
    pub chunks: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Guest {
    pub name: String,
    pub place: String,
    /// Milliseconds a message takes there and back.
    pub ping: i32,
    pub operator: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Said,
    Warning,
    Typed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Starting,
    Running,
    Saving,
    Broken,
}

/// A place in the console: which line, and before which letter.
type Spot = (usize, usize);

pub struct View {
    pub version: String,
    pub address: String,
    pub state: State,
    pub since: Instant,
    pub glance: Glance,
    pub past: VecDeque<f32>,
    pub load: Load,
    lines: VecDeque<(Kind, String)>,
    /// Lines that were dropped from the front.
    gone: usize,
    /// Rows the console is scrolled up. Zero follows what is new.
    pub up: usize,
    pub typed: Field,
    pub page: Page,
    pub section: usize,
    pub focus: Focus,
    /// How far the list of the page is scrolled, before scaling.
    pub slide: f32,
    /// What can be clicked in the last picture. Later ones lie above earlier ones.
    pub(crate) hits: Vec<(Area, Deed)>,
    pub(crate) menu: Option<(String, (f32, f32))>,
    pub question: Option<Question>,
    /// The command that runs with a second click.
    pub(crate) sure: Option<String>,
    pub(crate) name: Field,
    pub(crate) operator: bool,
    pub(crate) lead: Field,
    /// The number somebody types, and for which setting.
    pub(crate) number: (String, Field),
    /// Numbers that may still change, and when they count. The next one first.
    pub pending: Vec<(String, i32, Instant)>,
    pub people: People,
    /// Whether somebody was shown where to begin.
    pub(crate) greeted: bool,
    pub rows: Vec<Row>,
    pub answer: Option<Answer>,
    pub copied: Option<String>,
    pub hints: Vec<String>,
    pub(crate) hint: Option<usize>,
    before: Vec<String>,
    at: usize,
    pub marked: Option<(Spot, Spot)>,
    pub mouse: (f32, f32),
    pub focused: bool,
    console: Area,
    /// Line and letters of each row that is shown, from the top.
    seen: Vec<(usize, usize, usize)>,
    row: f32,
    step: f32,
}

impl View {
    pub fn new(version: String) -> Self {
        Self {
            version,
            address: String::new(),
            state: State::Starting,
            since: Instant::now(),
            glance: Glance::default(),
            past: VecDeque::new(),
            load: Load::default(),
            lines: VecDeque::new(),
            gone: 0,
            up: 0,
            typed: Field::default(),
            page: Page::Overview,
            section: 0,
            focus: Focus::Console,
            slide: 0.0,
            hits: Vec::new(),
            menu: None,
            question: None,
            sure: None,
            name: Field::default(),
            operator: false,
            lead: Field::default(),
            number: Default::default(),
            pending: Vec::new(),
            greeted: false,
            people: People { open: true, ..People::default() },
            rows: Vec::new(),
            answer: None,
            copied: None,
            hints: Vec::new(),
            hint: None,
            before: Vec::new(),
            at: 0,
            marked: None,
            mouse: (-1.0, -1.0),
            focused: true,
            console: Area::default(),
            seen: Vec::new(),
            row: 1.0,
            step: 1.0,
        }
    }

    pub fn say(&mut self, kind: Kind, text: &str) {
        for l in text.trim_end().split('\n') {
            let clean: String = l.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).collect();
            self.lines.push_back((kind, clean));
            if self.lines.len() > LINES {
                self.lines.pop_front();
                self.gone += 1;
            }
        }
    }

    pub fn glance(&mut self, g: Glance) {
        self.past.push_back(g.tick);
        if self.past.len() > PAST {
            self.past.pop_front();
        }
        self.glance = g;
        if self.state == State::Starting {
            (self.state, self.since) = (State::Running, Instant::now());
        }
    }

    /// Takes the line out of the box.
    pub fn enter(&mut self) -> Option<String> {
        let t = std::mem::take(&mut self.typed).get();
        self.up = 0;
        self.hints.clear();
        if t.is_empty() {
            return None;
        }
        if self.before.last() != Some(&t) {
            self.before.push(t.clone());
        }
        self.at = self.before.len();
        self.say(Kind::Typed, &format!("> {t}"));
        Some(t)
    }

    /// Through what was typed before.
    pub fn earlier(&mut self, back: bool) {
        let to = if back { self.at.saturating_sub(1) } else { (self.at + 1).min(self.before.len()) };
        if to != self.at {
            self.at = to;
            self.typed = self.before.get(to).map_or(Field::default(), |t| Field::new(t));
        }
    }

    pub fn scroll(&mut self, rows: i32) {
        if self.page == Page::Overview {
            self.up = self.up.saturating_add_signed(rows as isize);
        } else {
            self.slide -= rows as f32 * 14.0;
        }
    }

    pub fn page(&self) -> i32 {
        (self.console.h / self.row) as i32 - 1
    }

    /// The place in the console under the mouse.
    pub fn spot(&self) -> Option<Spot> {
        let i = ((self.mouse.1 - self.console.y) / self.row).floor();
        let (line, from, to) = *self.seen.get(i.clamp(0.0, self.seen.len().max(1) as f32 - 1.0) as usize)?;
        let c = ((self.mouse.0 - self.console.x) / self.step).round().max(0.0) as usize;
        Some((line, (from + c).min(to)))
    }

    pub fn over_console(&self) -> bool {
        self.page == Page::Overview && self.console.has(self.mouse) && self.deed().is_none()
    }

    pub fn marked_text(&self) -> Option<String> {
        let (a, b) = self.marked.map(|(a, b)| (a.min(b), a.max(b))).filter(|(a, b)| a != b)?;
        let lines = (a.0..=b.0).filter_map(|n| {
            let t = &self.lines.get(n.checked_sub(self.gone)?)?.1;
            let from = if n == a.0 { a.1 } else { 0 };
            let to = if n == b.0 { b.1 } else { usize::MAX };
            Some(t.chars().take(to).skip(from).collect::<String>())
        });
        Some(lines.collect::<Vec<_>>().join("\n"))
    }

    pub fn draw(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32) {
        let (w, h) = (c.w as f32, c.h as f32);
        self.hits.clear();
        // What lies below a question or a menu does not feel the mouse.
        let mouse = self.mouse;
        if self.question.is_some() || self.menu.is_some() {
            self.mouse = (-1.0, -1.0);
        }
        c.fill(Area::new(0.0, 0.0, w, h), BACK);
        let gap = 12.0 * s;
        let inner = Area::new(gap, gap, w - 2.0 * gap, h - 2.0 * gap);
        self.header(c, f, s, Area::new(inner.x, inner.y, inner.w, 40.0 * s));
        let mut y = inner.y + 40.0 * s + gap;
        self.tiles(c, f, s, Area::new(inner.x, y, inner.w, 78.0 * s), gap);
        y += 78.0 * s + gap;
        let rest = Area::new(inner.x, y, inner.w, inner.y + inner.h - y);
        match self.page {
            Page::Overview => self.overview(c, f, s, rest, gap),
            Page::Whitelist => self.whitelist(c, f, s, rest, gap),
            Page::Settings => self.settings(c, f, s, rest, gap),
        }
        self.mouse = mouse;
        self.above(c, f, s);
    }

    fn overview(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, inner: Area, gap: f32) {
        let (w, mut y) = (c.w as f32, inner.y);
        let charts = Area::new(inner.x, y, inner.w, 118.0 * s);
        let half = (charts.w - gap) / 2.0;
        let (left, right) = (Area::new(charts.x, y, half, charts.h), Area::new(charts.x + half + gap, y, half, charts.h));
        let mut tip = self.graph(c, f, s, left);
        tip = tip.or(self.cores(c, f, s, right));
        y += charts.h + gap;
        let side = 210.0 * s;
        let down = inner.y + inner.h - y;
        self.console(c, f, s, Area::new(inner.x, y, inner.w - side - gap, down));
        self.players(c, f, s, Area::new(inner.x + inner.w - side, y, side, down));
        if let Some(t) = tip {
            let wide = f.width(Face::Text, 12.0 * s, &t) + 16.0 * s;
            let a = Area::new((self.mouse.0 + 12.0 * s).min(w - wide - 4.0), self.mouse.1 - 30.0 * s, wide, 24.0 * s);
            c.round(a, 5.0 * s, EDGE);
            c.text(f, Face::Text, 12.0 * s, (a.x + 8.0 * s, a.y + 16.0 * s), TEXT, &t);
        }
    }

    fn header(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, a: Area) {
        c.picture(LOGO, 64, Area::new(a.x, a.y, a.h, a.h));
        let x = a.x + a.h + 10.0 * s;
        c.text(f, Face::Bold, 18.0 * s, (x, a.y + 18.0 * s), TEXT, "Voxspire");
        c.text(f, Face::Text, 12.0 * s, (x, a.y + 34.0 * s), DIM, &self.version);
        self.tabs(c, f, s, a.x + 300.0 * s, a.y + 6.0 * s);
        let (colour, word) = match self.state {
            State::Starting => (WARN, "Starting".to_owned()),
            State::Running => (MARK, format!("Running for {}", span(self.since.elapsed().as_secs()))),
            State::Saving => (WARN, "Saving the world".to_owned()),
            State::Broken => (BAD, "Stopped by an error, see below".to_owned()),
        };
        let right = self.halt(c, f, s, a.x + a.w, a.y + 8.0 * s);
        let wide = f.width(Face::Bold, 13.0 * s, &word);
        c.text(f, Face::Bold, 13.0 * s, (right - wide, a.y + 17.0 * s), TEXT, &word);
        c.round(Area::new(right - wide - 16.0 * s, a.y + 8.0 * s, 9.0 * s, 9.0 * s), 9.0 * s, colour);
        let wide = f.width(Face::Text, 12.0 * s, &self.address);
        c.text(f, Face::Text, 12.0 * s, (right - wide, a.y + 34.0 * s), DIM, &self.address);
    }

    fn tiles(&self, c: &mut Canvas, f: &mut Fonts, s: f32, a: Area, gap: f32) {
        let (g, l) = (&self.glance, &self.load);
        let on = self.state != State::Starting;
        let slow = if g.tick >= LIMIT { (BAD, "too slow") } else if g.tick >= LIMIT * 0.8 { (WARN, "nearly full") } else { (TEXT, "") };
        let behind = on && g.per_second < g.wanted * 0.95;
        let tight = l.total > 0 && l.used as f64 > l.total as f64 * 0.95;
        let all = [
            ("Tick time", if on { format!("{:.1} ms", g.tick) } else { "-".into() }, format!("of 50 ms, longest {:.1}{}{}", g.worst, if slow.1.is_empty() { "" } else { ", " }, slow.1), slow.0),
            ("Ticks per second", if on { format!("{:.1}", g.per_second) } else { "-".into() }, if behind { format!("should be {}, the world is slow", round(g.wanted)) } else { format!("should be {}", round(g.wanted)) }, if behind { WARN } else { TEXT }),
            ("Memory of the server", size(l.memory), format!("computer: {} of {}{}", size(l.used), size(l.total), if tight { ", nearly full" } else { "" }), if tight { WARN } else { TEXT }),
            ("Processor for the server", format!("{:.0} %", l.own * 100.0), format!("computer: {:.0} %", l.whole() * 100.0), TEXT),
        ];
        let wide = (a.w - 3.0 * gap) / 4.0;
        for (i, (name, value, more, colour)) in all.into_iter().enumerate() {
            let t = Area::new(a.x + i as f32 * (wide + gap), a.y, wide, a.h);
            c.round(t, 8.0 * s, CARD);
            let old = clip(c, t.shrink(4.0 * s, 0.0));
            let x = t.x + 14.0 * s;
            c.text(f, Face::Text, 12.0 * s, (x, t.y + 20.0 * s), SOFT, name);
            c.text(f, Face::Bold, 22.0 * s, (x, t.y + 46.0 * s), colour, &value);
            c.text(f, Face::Text, 11.5 * s, (x, t.y + 65.0 * s), DIM, &more);
            c.clip = old;
        }
    }

    /// Returns what the mouse points at.
    fn graph(&self, c: &mut Canvas, f: &mut Fonts, s: f32, a: Area) -> Option<String> {
        c.round(a, 8.0 * s, CARD);
        c.text(f, Face::Text, 12.0 * s, (a.x + 14.0 * s, a.y + 20.0 * s), SOFT, "Tick time, last two minutes");
        let p = Area::new(a.x + 14.0 * s, a.y + 32.0 * s, a.w - 60.0 * s, a.h - 44.0 * s);
        // The scale keeps the limit in view once it matters.
        let most = self.past.iter().copied().fold(0.0, f32::max);
        let top = [5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 1000.0].into_iter().find(|t| most <= *t).unwrap_or(5000.0);
        for part in [0.0, 0.5, 1.0] {
            let y = p.y + p.h * (1.0 - part);
            c.fill(Area::new(p.x, y.round(), p.w, s.max(1.0).floor()), mix(CARD, DIM, 0.22));
            let label = round(top * part) + if part == 1.0 { " ms" } else { "" };
            c.text(f, Face::Text, 10.5 * s, (p.x + p.w + 6.0 * s, y + 4.0 * s), DIM, &label);
        }
        let step = p.w / (PAST - 1) as f32;
        let from = PAST - self.past.len();
        let at = |i: usize, v: f32| (p.x + (from + i) as f32 * step, p.y + p.h * (1.0 - (v / top).min(1.0)));
        let points: Vec<_> = self.past.iter().enumerate().map(|(i, v)| at(i, *v)).collect();
        c.curve(&points, p.y + p.h, 2.0 * s, MARK, 0.14);
        if !Area::new(p.x, p.y - 8.0 * s, p.w + 1.0, p.h + 16.0 * s).has(self.mouse) {
            return None;
        }
        let i = (((self.mouse.0 - p.x) / step).round() as usize).checked_sub(from)?.min(self.past.len().checked_sub(1)?);
        let (x, y) = points[i];
        c.fill(Area::new(x.round(), p.y, s.max(1.0).floor(), p.h), mix(CARD, SOFT, 0.5));
        c.round(Area::new(x - 6.0 * s, y - 6.0 * s, 12.0 * s, 12.0 * s), 6.0 * s, CARD);
        c.round(Area::new(x - 4.0 * s, y - 4.0 * s, 8.0 * s, 8.0 * s), 4.0 * s, MARK);
        let ago = self.past.len() - 1 - i;
        Some(format!("{:.1} ms, {}", self.past[i], if ago == 0 { "now".into() } else { format!("{ago} s ago") }))
    }

    fn cores(&self, c: &mut Canvas, f: &mut Fonts, s: f32, a: Area) -> Option<String> {
        c.round(a, 8.0 * s, CARD);
        let n = self.load.threads.len();
        c.text(f, Face::Text, 12.0 * s, (a.x + 14.0 * s, a.y + 20.0 * s), SOFT, &format!("Load of each processor thread ({n})"));
        let p = Area::new(a.x + 14.0 * s, a.y + 32.0 * s, a.w - 28.0 * s, a.h - 44.0 * s);
        let step = p.w / n.max(1) as f32;
        let gap = (2.0 * s).min(step * 0.3);
        let mut tip = None;
        for (i, l) in self.load.threads.iter().enumerate() {
            let b = Area::new(p.x + i as f32 * step + gap / 2.0, p.y, (step - gap).min(26.0 * s), p.h);
            let over = Area::new(p.x + i as f32 * step, p.y - 8.0 * s, step, p.h + 16.0 * s).has(self.mouse);
            c.round(b, 3.0 * s, mix(CARD, DIM, if over { 0.35 } else { 0.18 }));
            let high = (p.h * l).max(2.0 * s);
            let old = clip(c, Area::new(b.x, b.y + b.h - high, b.w, high));
            c.round(b, 3.0 * s, MARK);
            c.clip = old;
            if over {
                tip = Some(format!("Thread {}: {:.0} %", i + 1, l * 100.0));
            }
        }
        tip
    }

    fn players(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, a: Area) {
        c.round(a, 8.0 * s, CARD);
        let g = self.glance.clone();
        let x = a.x + 14.0 * s;
        if !self.people.open {
            self.invite_button(c, f, s, a.x + a.w - 8.0 * s, a.y + 6.0 * s);
        }
        c.text(f, Face::Text, 12.0 * s, (x, a.y + 20.0 * s), SOFT, &format!("Players: {} of {}", g.players.len(), g.places));
        let old = clip(c, a.shrink(8.0 * s, 4.0 * s));
        let end = a.y + a.h - 48.0 * s;
        let row = 34.0 * s;
        let fit = ((end - a.y - 34.0 * s) / row).max(0.0) as usize;
        let shown = if g.players.len() > fit { fit.saturating_sub(1) } else { g.players.len() };
        let mut y = a.y + 34.0 * s;
        for p in &g.players[..shown] {
            let place = Area::new(a.x + 6.0 * s, y - 2.0 * s, a.w - 12.0 * s, row);
            self.hits.push((place, Deed::Menu(p.name.clone())));
            if place.has(self.mouse) || self.menu.as_ref().is_some_and(|m| m.0 == p.name) {
                c.round(place, 5.0 * s, mix(CARD, EDGE, 0.7));
            }
            c.text(f, Face::Text, 13.0 * s, (x, y + 14.0 * s), TEXT, &p.name);
            c.text(f, Face::Text, 11.0 * s, (x, y + 28.0 * s), DIM, &format!("{}, {} ms{}", p.place, p.ping, if p.operator { ", operator" } else { "" }));
            y += row;
        }
        if shown < g.players.len() {
            c.text(f, Face::Text, 12.0 * s, (x, y + 14.0 * s), DIM, &format!("and {} more", g.players.len() - shown));
        }
        c.clip = old;
        c.text(f, Face::Text, 11.0 * s, (x, a.y + a.h - 28.0 * s), DIM, &format!("{} chunks loaded", many(g.chunks)));
        c.text(f, Face::Text, 11.0 * s, (x, a.y + a.h - 12.0 * s), DIM, &format!("{} entities", many(g.entities)));
    }

    fn console(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, a: Area) {
        c.round(a, 8.0 * s, CARD);
        let field = Area::new(a.x + 10.0 * s, a.y + a.h - 38.0 * s, a.w - 20.0 * s, 28.0 * s);
        let size = 13.0 * s;
        let row = (18.0 * s).round();
        let step = f.width(Face::Code, size, "0");
        let well = Area::new(a.x + 10.0 * s, a.y + 10.0 * s, a.w - 20.0 * s, a.h - 56.0 * s);
        c.round(well, 5.0 * s, WELL);
        let t = well.shrink(8.0 * s, 5.0 * s);
        (self.console, self.row, self.step) = (t, row, step);
        let wide = ((t.w - 8.0 * s) / step).max(8.0) as usize;
        let fit = (t.h / row).max(0.0) as usize;
        // From the newest line up, as far as is shown.
        self.seen.clear();
        let mut all = 0;
        'lines: for (n, (_, l)) in self.lines.iter().enumerate().rev() {
            for (from, to) in breaks(l, wide).into_iter().rev() {
                all += 1;
                if all > self.up {
                    self.seen.push((n + self.gone, from, to));
                }
                if self.seen.len() == fit {
                    break 'lines;
                }
            }
        }
        if self.seen.len() < fit && self.up > 0 {
            // Scrolled past the oldest line.
            self.up = all.saturating_sub(fit).min(self.up - 1);
            return self.console(c, f, s, a);
        }
        self.seen.reverse();
        let marked = self.marked.map(|(a, b)| (a.min(b), a.max(b)));
        let old = clip(c, well);
        for (i, (n, from, to)) in self.seen.iter().enumerate() {
            let (kind, l) = &self.lines[n - self.gone];
            let y = t.y + i as f32 * row;
            if let Some((a, b)) = marked {
                let one = if *n < a.0 || *n > b.0 { None } else { Some((if *n == a.0 { a.1 } else { 0 }, if *n == b.0 { b.1 } else { usize::MAX })) };
                if let Some((lo, hi)) = one.map(|(lo, hi)| (lo.max(*from), hi.min(*to))).filter(|(lo, hi)| lo < hi) {
                    c.fill(Area::new(t.x + (lo - from) as f32 * step, y, (hi - lo) as f32 * step, row), EDGE);
                }
            }
            let text: String = l.chars().take(*to).skip(*from).collect();
            let colour = match kind {
                Kind::Warning => WARN,
                Kind::Typed => 0xB9A1F0,
                Kind::Said => SOFT,
            };
            let base = y + 13.5 * s;
            // Letters sit on a grid, also those a font without equal widths has to help out with.
            if kind == &Kind::Said && *from == 0 && text.starts_with('[') && text.chars().nth(9) == Some(']') {
                let (time, rest) = text.split_at(text.char_indices().nth(10).map_or(text.len(), |c| c.0));
                c.text(f, Face::Code, size, (t.x, base), mix(WELL, DIM, 0.8), time);
                c.text(f, Face::Code, size, (t.x + 10.0 * step, base), colour, rest);
            } else {
                c.text(f, Face::Code, size, (t.x, base), colour, &text);
            }
        }
        c.clip = old;
        if self.up > 0 {
            let word = "Older lines. Press End for the newest";
            let wide = f.width(Face::Text, 11.0 * s, word) + 16.0 * s;
            let b = Area::new(well.x + well.w - wide - 6.0 * s, well.y + well.h - 26.0 * s, wide, 20.0 * s);
            c.round(b, 5.0 * s, EDGE);
            c.text(f, Face::Text, 11.0 * s, (b.x + 8.0 * s, b.y + 14.0 * s), TEXT, word);
        }
        self.input(c, f, s, field, Focus::Console, "Type a command, for example: list, say hello, stop. Tab completes it");
        self.hint_list(c, f, s, field);
    }
}

/// Where a line is broken to fit into `wide` letters: between words, if there is a gap in the last third.
fn breaks(l: &str, wide: usize) -> Vec<(usize, usize)> {
    if l.len() <= wide {
        return vec![(0, l.chars().count())];
    }
    let l: Vec<char> = l.chars().collect();
    let (mut from, mut all) = (0, Vec::new());
    while l.len() - from > wide {
        let end = from + wide;
        let to = (from + wide * 2 / 3..=end).rev().find(|i| l[*i] == ' ').unwrap_or(end);
        all.push((from, to));
        from = to + (l[to] == ' ') as usize;
    }
    all.push((from, l.len()));
    all
}

pub(crate) fn clip(c: &mut Canvas, a: Area) -> Area {
    std::mem::replace(&mut c.clip, a)
}

fn round(n: f32) -> String {
    format!("{}", (n * 10.0).round() / 10.0)
}

fn many(n: usize) -> String {
    let t = n.to_string();
    let mut out = String::new();
    for (i, c) in t.chars().enumerate() {
        if i > 0 && (t.len() - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

fn size(n: u64) -> String {
    let mb = n as f64 / 1_048_576.0;
    if mb < 1000.0 { format!("{mb:.0} MB") } else { format!("{:.1} GB", mb / 1024.0) }
}

fn span(s: u64) -> String {
    match (s / 86_400, s / 3600 % 24, s / 60 % 60) {
        (0, 0, 0) => format!("{s} s"),
        (0, 0, m) => format!("{m} min"),
        (0, h, m) => format!("{h} h {m} min"),
        (d, h, _) => format!("{d} d {h} h"),
    }
}

/// A picture of the window, for looking at it without opening one.
pub fn picture(v: &mut View, f: &mut Fonts, w: usize, h: usize, scale: f32) -> Vec<u32> {
    let mut dots = vec![0; w * h];
    v.draw(&mut Canvas::new(&mut dots, w, h), f, scale);
    dots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_at_any_size() {
        let Some(mut f) = Fonts::find() else { return };
        let mut v = View::new("test".into());
        (0..500).for_each(|i| v.say(Kind::Said, &format!("[12:00:00] line {i} {}", "x".repeat(i))));
        v.glance(Glance::default());
        for (w, h) in [(1, 1), (90, 40), (300, 200), (1000, 640), (2500, 1300)] {
            for up in [0, 5, 100_000] {
                v.up = up;
                v.mouse = (w as f32 / 3.0, h as f32 / 2.0);
                picture(&mut v, &mut f, w, h, 1.25);
            }
        }
    }

    /// A view with everything in it that can be clicked.
    fn full() -> View {
        let mut v = View::new("test".into());
        let guest = |n: &str, operator| Guest { name: n.into(), place: "End".into(), ping: 5, operator };
        v.glance(Glance { players: vec![guest("Anna", true), guest("Ben", false)], ..Glance::default() });
        let person = |n: &str, waits| Person { name: n.into(), operator: false, waits };
        v.people = People { open: false, address: None, known: vec![person("Anna", false), person("Cleo", true)], knocks: vec!["Dave".into()], banned: vec![("Zed".into(), String::new())] };
        let row = |k: &str, value| Row { page: "World".into(), key: k.into(), label: k.into(), help: "some words ".repeat(20), value };
        v.rows = vec![row("whitelist", Value::Switch(true)), row("view", Value::Number(16, 4, 32)), row("wait", Value::Number(3, 0, 30))];
        v
    }

    fn click(v: &mut View, f: &mut Fonts, d: Deed) -> Option<Act> {
        picture(v, f, 1000, 660, 1.0);
        let a = v.hits.iter().rev().find(|h| h.1 == d).unwrap_or_else(|| panic!("no place to click for {d:?}")).0;
        v.mouse = (a.x + a.w / 2.0, a.y + a.h / 2.0);
        assert_eq!(v.deed(), Some(&d), "something lies above it");
        v.click()
    }

    fn run(l: &str) -> Option<Act> {
        Some(Act::Run(l.into()))
    }

    #[test]
    fn everything_can_be_clicked() {
        let Some(mut f) = Fonts::find() else { return };
        for page in [Page::Overview, Page::Whitelist, Page::Settings] {
            for (w, h, s) in [(880, 520, 1.0), (1000, 660, 1.0), (1500, 900, 1.5)] {
                let mut v = full();
                v.act(Deed::Page(page));
                picture(&mut v, &mut f, w, h, s);
                for (a, d) in v.hits.clone() {
                    assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.w <= w as f32 && a.y + a.h <= h as f32, "{d:?} is outside: {a:?}");
                    let mut v = full();
                    v.act(Deed::Page(page));
                    (v.mouse, v.people.open) = ((a.x + 1.0, a.y + 1.0), false);
                    v.act(d);
                    picture(&mut v, &mut f, w, h, s);
                }
            }
        }
    }

    #[test]
    fn a_player_and_the_stop_button() {
        let Some(mut f) = Fonts::find() else { return };
        let mut v = full();
        assert_eq!(click(&mut v, &mut f, Deed::Menu("Ben".into())), None);
        assert_eq!(click(&mut v, &mut f, Deed::Run("op Ben".into())), run("op Ben"));
        click(&mut v, &mut f, Deed::Menu("Ben".into()));
        click(&mut v, &mut f, Deed::Ask(Ask::Kick, "Ben".into()));
        v.field().unwrap().insert("too loud");
        assert_eq!(click(&mut v, &mut f, Deed::Go), run("kick Ben too loud"));
        assert!(v.question.is_none() && v.focus == Focus::Console);
        click(&mut v, &mut f, Deed::Menu("Ben".into()));
        click(&mut v, &mut f, Deed::Ask(Ask::Teleport, "Ben".into()));
        assert_eq!(v.confirm(), None, "without a place");
        assert_eq!(click(&mut v, &mut f, Deed::Run("tp Ben Anna".into())), run("tp Ben Anna"));
        // Whoever has left has no menu.
        click(&mut v, &mut f, Deed::Menu("Ben".into()));
        v.glance.players.pop();
        picture(&mut v, &mut f, 1000, 660, 1.0);
        assert!(v.menu.is_none());
        assert_eq!(click(&mut v, &mut f, Deed::Ask(Ask::Stop, String::new())), None);
        v.escape();
        assert!(v.question.is_none() && v.state == State::Running);
        assert_eq!((v.stop(), v.stop(), v.stop()), (None, Some(Act::Stop), None));
    }

    #[test]
    fn whitelist_and_settings() {
        let Some(mut f) = Fonts::find() else { return };
        let mut v = full();
        click(&mut v, &mut f, Deed::Page(Page::Whitelist));
        v.field().unwrap().insert("Dora");
        click(&mut v, &mut f, Deed::Operator);
        assert_eq!(click(&mut v, &mut f, Deed::Invite), run("invite Dora op"));
        assert_eq!(click(&mut v, &mut f, Deed::Invite), None);
        v.field().unwrap().insert("cancel Anna");
        assert_eq!(v.confirm(), None, "two words are no name");
        assert_eq!(click(&mut v, &mut f, Deed::Run("invite Dave op".into())), run("invite Dave op"));
        assert_eq!(click(&mut v, &mut f, Deed::Sure("accounts remove Anna".into())), None);
        assert_eq!(click(&mut v, &mut f, Deed::Sure("accounts remove Anna".into())), run("accounts remove Anna"));
        click(&mut v, &mut f, Deed::Focus(Focus::Address));
        v.field().unwrap().insert("play.example");
        assert_eq!(click(&mut v, &mut f, Deed::Address), run("invite address play.example"));
        click(&mut v, &mut f, Deed::Page(Page::Settings));
        assert_eq!(click(&mut v, &mut f, Deed::Switch("whitelist".into())), run("settings whitelist false"));
        // Three clicks are one change, and another setting does not push it out.
        (0..3).for_each(|_| assert_eq!(click(&mut v, &mut f, Deed::Step("view".into(), 1)), None));
        click(&mut v, &mut f, Deed::Type("wait".into()));
        v.field().unwrap().insert("0");
        assert_eq!(v.confirm(), None);
        let later = Instant::now() + std::time::Duration::from_secs(1);
        assert_eq!((v.due(later), v.due(later), v.due(later)), (run("settings wait 30"), run("settings view 19"), None));
        click(&mut v, &mut f, Deed::Type("view".into()));
        *v.field().unwrap() = Field::new("999");
        v.confirm();
        assert_eq!(v.due(later), run("settings view 32"));
    }

    #[test]
    fn the_tab_key() {
        let mut v = View::new("test".into());
        v.typed.insert("ki");
        assert_eq!(v.tab(false), Some(Act::Complete("ki".into())));
        v.hear_hints("ki", vec!["kick".into(), "kill".into()]);
        v.tab(false);
        assert_eq!(v.typed.get(), "kick");
        v.tab(false);
        v.tab(false);
        v.tab(true);
        assert_eq!(v.typed.get(), "kill");
        v.hints.clear();
        v.hear_hints("ka", vec!["kick".into()]);
        assert_eq!(v.typed.get(), "kill", "an old answer");
        v.typed = Field::new("diffi peac");
        v.hear_hints("diffi", vec!["difficulty".into()]);
        assert_eq!((v.typed.get().as_str(), v.typed.cursor), ("difficulty peac", 15));
        v.typed = Field::new("diffipeac");
        v.hear_hints("diffi", vec!["difficulty".into()]);
        assert_eq!((v.typed.get().as_str(), v.typed.cursor), ("difficulty peac", 15));
        v.typed = Field::new("give Bob diamond_");
        v.hear_hints("give Bob diamond_", vec!["diamond_axe".into(), "diamond_armor".into()]);
        assert_eq!(v.typed.get(), "give Bob diamond_a");
        v.typed = Field::new("give B");
        v.hear_hints("give B", vec!["Bob".into()]);
        assert_eq!(v.typed.text.iter().collect::<String>(), "give Bob ");
    }

    #[test]
    fn breaks_between_words() {
        assert_eq!(breaks("short", 10), [(0, 5)]);
        assert_eq!(breaks("one two three", 9), [(0, 7), (8, 13)]);
        assert_eq!(breaks("abcdefghijkl", 5), [(0, 5), (5, 10), (10, 12)]);
    }

    #[test]
    fn typing_and_marking() {
        let mut v = View::new("test".into());
        v.typed.insert("sey");
        v.typed.cursor = 1;
        v.typed.insert("\n");
        assert_eq!(v.enter().as_deref(), Some("sey"));
        assert_eq!(v.enter(), None);
        v.earlier(true);
        assert_eq!(v.typed.get(), "sey");
        v.earlier(false);
        assert!(v.typed.text.is_empty());
        v.say(Kind::Said, "one\ntwo\nthree");
        v.marked = Some(((3, 2), (1, 1)));
        assert_eq!(v.marked_text().as_deref(), Some("ne\ntwo\nth"));
        // Lines keep their numbers when old ones go.
        (0..LINES).for_each(|_| v.say(Kind::Said, "more"));
        assert_eq!(v.marked_text().as_deref(), Some(""));
        assert_eq!(v.lines.len(), LINES);
    }
}
