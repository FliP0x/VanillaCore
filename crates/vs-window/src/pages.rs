//! What can be clicked: the pages for the whitelist and the settings, the menu of a player, and questions.
//!
//! Every button does what a command of the console does, so there is one way to do things and the console shows it.

use crate::paint::{Area, Canvas, Colour, Face, Fonts, mix};
use crate::view::*;
use std::time::{Duration, Instant};

/// A line somebody types into.
#[derive(Clone, Debug, Default)]
pub struct Field {
    pub text: Vec<char>,
    pub cursor: usize,
}

impl Field {
    pub fn new(t: &str) -> Self {
        let text: Vec<char> = t.chars().collect();
        Self { cursor: text.len(), text }
    }

    pub fn get(&self) -> String {
        self.text.iter().collect::<String>().trim().to_owned()
    }

    pub fn insert(&mut self, text: &str) {
        for c in text.chars().filter(|c| !c.is_control()) {
            if self.text.len() < 1000 {
                self.text.insert(self.cursor, c);
                self.cursor += 1;
            }
        }
    }

    pub fn delete(&mut self, back: bool) {
        if back && self.cursor > 0 {
            self.cursor -= 1;
        } else if back {
            return;
        }
        if self.cursor < self.text.len() {
            self.text.remove(self.cursor);
        }
    }

    pub fn step(&mut self, right: bool) {
        self.cursor = if right { (self.cursor + 1).min(self.text.len()) } else { self.cursor.saturating_sub(1) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Overview,
    Whitelist,
    Settings,
}

/// Where typed letters go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Focus {
    Nothing,
    Console,
    Name,
    Address,
    Number,
    Question,
}

/// Something that wants an answer first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Message,
    Teleport,
    Kick,
    Ban,
    Stop,
}

/// What a click does.
#[derive(Clone, Debug, PartialEq)]
pub enum Deed {
    Page(Page),
    Section(usize),
    Focus(Focus),
    Menu(String),
    Ask(Ask, String),
    /// Closes the menu or the question.
    Shut,
    /// Nothing, for places where a click must not reach what is below.
    Rest,
    /// The button of the question.
    Go,
    Run(String),
    /// Runs the command after a second click.
    Sure(String),
    Copy(String),
    Invite,
    Operator,
    Address,
    Switch(String),
    Step(String, i32),
    Type(String),
    Hint(usize),
}

/// What the window has to do for the view.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Run(String),
    Copy(String),
    Complete(String),
    Stop,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub name: String,
    pub operator: bool,
    /// Invited, but not here yet.
    pub waits: bool,
}

/// Who may join.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct People {
    /// Nobody checks who joins.
    pub open: bool,
    pub address: Option<String>,
    pub known: Vec<Person>,
    /// Those who wanted to join and are not on the list.
    pub knocks: Vec<String>,
    /// With the reason.
    pub banned: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Switch(bool),
    /// With the least and the most.
    Number(i32, i32, i32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub page: String,
    pub key: String,
    pub label: String,
    /// What it means.
    pub help: String,
    pub value: Value,
}

/// What a command was answered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub text: String,
    pub refused: bool,
    pub copy: Option<String>,
}

pub struct Question {
    pub ask: Ask,
    pub who: String,
    pub field: Field,
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Plain,
    Strong,
    Bad,
}

/// How long a number may still change before it is sent.
const PAUSE: Duration = Duration::from_millis(600);

impl View {
    pub fn field(&mut self) -> Option<&mut Field> {
        match self.focus {
            Focus::Nothing => None,
            Focus::Console => Some(&mut self.typed),
            Focus::Name => Some(&mut self.name),
            Focus::Address => Some(&mut self.lead),
            Focus::Number => Some(&mut self.number.1),
            Focus::Question => self.question.as_mut().map(|q| &mut q.field),
        }
    }

    /// The setting of the X, as far as it is known.
    pub fn setting(&self, key: &str) -> Option<Value> {
        self.rows.iter().find(|r| r.key == key).map(|r| r.value)
    }

    pub fn hear_people(&mut self, p: People) {
        // What somebody is typing stays.
        if self.focus != Focus::Address {
            self.lead = Field::new(p.address.as_deref().unwrap_or_default());
        }
        if !p.open && p.known.is_empty() && !std::mem::replace(&mut self.greeted, true) {
            // Whoever runs a new server is not on its list yet either.
            self.act(Deed::Page(Page::Whitelist));
            self.focus = Focus::Name;
            self.operator = true;
        }
        self.people = p;
    }

    fn order(&mut self, line: String) -> Option<Act> {
        self.answer = None;
        self.sure = None;
        self.say(Kind::Typed, &format!("> {line}"));
        Some(Act::Run(line))
    }

    /// Asks first if there are players.
    pub fn stop(&mut self) -> Option<Act> {
        if matches!(self.state, State::Saving | State::Broken) {
            return None;
        }
        if self.glance.players.is_empty() || self.question.as_ref().is_some_and(|q| q.ask == Ask::Stop) {
            (self.question, self.state) = (None, State::Saving);
            return Some(Act::Stop);
        }
        self.ask(Ask::Stop, String::new());
        None
    }

    fn ask(&mut self, ask: Ask, who: String) {
        self.menu = None;
        self.question = Some(Question { ask, who, field: Field::default() });
        self.focus = Focus::Question;
    }

    fn rest(&mut self) {
        (self.menu, self.question) = (None, None);
        self.focus = match self.page {
            Page::Overview => Focus::Console,
            Page::Whitelist if !self.people.open => Focus::Name,
            _ => Focus::Nothing,
        };
    }

    /// What the mouse is over, if a click there does something.
    pub fn deed(&self) -> Option<&Deed> {
        self.hits.iter().rev().find(|h| h.0.has(self.mouse)).map(|h| &h.1)
    }

    pub fn click(&mut self) -> Option<Act> {
        let deed = self.deed().cloned();
        // A number counts once somebody clicks elsewhere.
        if self.focus == Focus::Number {
            self.take_number();
        }
        if !matches!(deed, Some(Deed::Sure(_))) {
            self.sure = None;
        }
        deed.and_then(|d| self.act(d))
    }

    pub fn act(&mut self, d: Deed) -> Option<Act> {
        match d {
            Deed::Page(p) => {
                self.page = p;
                (self.slide, self.answer) = (0.0, None);
                self.rest();
            }
            Deed::Section(n) => (self.section, self.slide, self.answer) = (n, 0.0, None),
            Deed::Focus(f) => self.focus = f,
            Deed::Menu(who) => self.menu = Some((who, self.mouse)),
            Deed::Ask(ask, who) => self.ask(ask, who),
            Deed::Shut => self.rest(),
            Deed::Rest => {}
            Deed::Go => return self.go(),
            Deed::Run(line) => {
                if self.question.is_some() || self.menu.is_some() {
                    self.rest();
                }
                return self.order(line);
            }
            Deed::Sure(line) => {
                if self.sure.as_ref() == Some(&line) {
                    return self.order(line);
                }
                self.sure = Some(line);
            }
            Deed::Copy(t) => return Some(Act::Copy(t)),
            Deed::Operator => self.operator = !self.operator,
            Deed::Invite => {
                let name = self.name.get();
                self.focus = Focus::Name;
                // One word, so that nothing of it is taken for something else.
                if name.is_empty() || name.contains(char::is_whitespace) || ["list", "cancel", "address"].contains(&name.as_str()) {
                    self.answer = Some(Answer { text: "Type the Minecraft name of the player".into(), refused: true, copy: None });
                    return None;
                }
                let line = format!("invite {name}{}", if self.operator { " op" } else { "" });
                (self.name, self.operator) = (Field::default(), false);
                return self.order(line);
            }
            Deed::Address => {
                let a = self.lead.get();
                self.focus = Focus::Name;
                if !a.is_empty() {
                    return self.order(format!("invite address {a}"));
                }
            }
            Deed::Switch(key) => {
                let row = self.rows.iter_mut().find(|r| r.key == key)?;
                let Value::Switch(on) = &mut row.value else { return None };
                *on = !*on;
                let line = format!("settings {key} {on}");
                return self.order(line);
            }
            Deed::Step(key, by) => {
                let Some(Value::Number(n, least, most)) = self.setting(&key) else { return None };
                let to = self.waiting(&key).unwrap_or(n).saturating_add(by).clamp(least, most);
                self.wait_with(key, to, PAUSE);
            }
            Deed::Type(key) => {
                let Some(Value::Number(n, ..)) = self.setting(&key) else { return None };
                let n = self.waiting(&key).unwrap_or(n);
                self.number = (key, Field::new(&n.to_string()));
                self.focus = Focus::Number;
            }
            Deed::Hint(i) => self.pick(i),
        }
        None
    }

    fn take_number(&mut self) {
        self.focus = Focus::Nothing;
        let (key, field) = std::mem::take(&mut self.number);
        let Some(Value::Number(_, least, most)) = self.setting(&key) else { return };
        match field.get().parse::<i64>() {
            Ok(n) => {
                let n = n.clamp(least as i64, most as i64) as i32;
                self.wait_with(key, n, Duration::ZERO);
            }
            Err(_) => {
                self.answer = Some(Answer { text: format!("That is no number between {least} and {most}"), refused: true, copy: None });
            }
        }
    }

    /// The number a setting is about to get.
    fn waiting(&self, key: &str) -> Option<i32> {
        self.pending.iter().find(|p| p.0 == key).map(|p| p.1)
    }

    fn wait_with(&mut self, key: String, to: i32, pause: Duration) {
        self.pending.retain(|p| p.0 != key);
        self.pending.push((key, to, Instant::now() + pause));
        self.pending.sort_by_key(|p| p.2);
    }

    fn send_number(&mut self, key: String, to: i32) -> Option<Act> {
        let row = self.rows.iter_mut().find(|r| r.key == key)?;
        let Value::Number(n, ..) = &mut row.value else { return None };
        if *n == to {
            return None;
        }
        *n = to;
        self.order(format!("settings {key} {to}"))
    }

    /// Sends a number that has not changed for a moment.
    pub fn due(&mut self, now: Instant) -> Option<Act> {
        while self.pending.first().is_some_and(|p| p.2 <= now) {
            let p = self.pending.remove(0);
            if let Some(a) = self.send_number(p.0, p.1) {
                return Some(a);
            }
        }
        None
    }

    fn go(&mut self) -> Option<Act> {
        let q = self.question.as_ref()?;
        let (text, who) = (q.field.get(), q.who.clone());
        let line = match q.ask {
            Ask::Stop => return self.stop(),
            Ask::Message | Ask::Teleport if text.is_empty() => return None,
            Ask::Message => format!("msg {who} {text}"),
            Ask::Teleport => format!("tp {who} {text}"),
            Ask::Kick => format!("kick {who} {text}"),
            Ask::Ban => format!("ban {who} {text}"),
        };
        self.rest();
        self.order(line.trim_end().to_owned())
    }

    /// The Enter key.
    pub fn confirm(&mut self) -> Option<Act> {
        match self.focus {
            Focus::Nothing => None,
            Focus::Console => self.enter().map(Act::Run),
            Focus::Name => self.act(Deed::Invite),
            Focus::Address => self.act(Deed::Address),
            Focus::Number => {
                self.take_number();
                None
            }
            Focus::Question => self.go(),
        }
    }

    pub fn escape(&mut self) {
        if self.menu.is_some() || self.question.is_some() || self.focus == Focus::Number {
            self.rest();
        } else if !self.hints.is_empty() {
            self.hints.clear();
        } else if let Some(f) = self.field() {
            *f = Field::default();
            self.marked = None;
        }
    }

    /// The Tab key completes what stands before the cursor.
    pub fn tab(&mut self, back: bool) -> Option<Act> {
        if self.focus != Focus::Console || self.menu.is_some() {
            return None;
        }
        if self.hints.is_empty() {
            return Some(Act::Complete(self.typed.text[..self.typed.cursor].iter().collect()));
        }
        let n = self.hints.len();
        self.pick(match self.hint {
            None => 0,
            Some(i) if back => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
        });
        None
    }

    /// Puts one of the possibilities in the place of the last word.
    fn pick(&mut self, i: usize) {
        let Some(word) = self.hints.get(i).cloned() else { return };
        self.hint = Some(i);
        self.replace(&word);
    }

    fn replace(&mut self, word: &str) {
        let f = &mut self.typed;
        let start = f.text[..f.cursor].iter().rposition(|c| *c == ' ').map_or(0, |i| i + 1);
        f.text.drain(start..f.cursor);
        f.cursor = start;
        f.insert(word);
    }

    /// What `line` may go on with.
    pub fn hear_hints(&mut self, line: &str, mut words: Vec<String>) {
        words.dedup();
        let before = line.chars().count();
        let later = self.typed.cursor.checked_sub(before).filter(|_| self.typed.text[..before].iter().collect::<String>() == line);
        match later {
            Some(0) => {}
            // Somebody has typed on, so the word gets its end behind their back.
            Some(n) if words.len() == 1 => {
                self.typed.cursor = before;
                self.replace(&format!("{} ", words[0]));
                if self.typed.text.get(self.typed.cursor) == Some(&' ') {
                    self.typed.text.remove(self.typed.cursor);
                    self.typed.cursor -= 1;
                }
                self.typed.cursor += n;
                return;
            }
            _ => return,
        }
        (self.hints, self.hint) = (Vec::new(), None);
        match &words[..] {
            [] => {}
            [one] => self.replace(&format!("{one} ")),
            _ => {
                // As far as all of them agree.
                let typed = line.rsplit(' ').next().unwrap_or_default().trim_start_matches('/');
                let same = words.iter().skip(1).fold(words[0].clone(), |s, w| s.chars().zip(w.chars()).take_while(|(a, b)| a == b).map(|c| c.0).collect());
                if same.len() > typed.len() && same.starts_with(typed) {
                    self.replace(&same);
                }
                self.hints = words;
            }
        }
    }

    // From here on: how it looks.

    fn hit(&mut self, a: Area, d: Deed) -> bool {
        self.hits.push((a, d));
        a.has(self.mouse)
    }

    fn button(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, a: Area, word: &str, look: Look, d: Deed) {
        let over = self.hit(a, d);
        let back = match look {
            Look::Plain => EDGE,
            Look::Strong => FULL,
            Look::Bad => mix(CARD, BAD, 0.45),
        };
        c.round(a, 5.0 * s, if over { mix(back, TEXT, 0.16) } else { back });
        let wide = f.width(Face::Text, 12.0 * s, word);
        c.text(f, Face::Text, 12.0 * s, (a.x + (a.w - wide) / 2.0, a.y + a.h / 2.0 + 4.3 * s), TEXT, word);
    }

    /// Buttons from the right end of a line to the left. Returns where they begin.
    fn buttons(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, right: f32, y: f32, all: Vec<(String, Look, Deed)>) -> f32 {
        let mut x = right;
        for (word, look, d) in all.into_iter().rev() {
            let wide = f.width(Face::Text, 12.0 * s, &word) + 20.0 * s;
            x -= wide;
            self.button(c, f, s, Area::new(x, y, wide, 24.0 * s), &word, look, d);
            x -= 6.0 * s;
        }
        x
    }

    /// A box to type into.
    pub(crate) fn input(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, a: Area, which: Focus, hint: &str) {
        self.hits.push((a, Deed::Focus(which)));
        let on = self.focused && self.focus == which;
        c.round(a, 5.0 * s, if on { MARK } else { EDGE });
        c.round(a.shrink(s, s), 4.0 * s, WELL);
        let old = clip(c, a.shrink(8.0 * s, 0.0));
        let (base, size) = (a.y + a.h / 2.0 + 4.5 * s, 13.0 * s);
        let step = f.width(Face::Code, size, "0");
        let room = ((a.w - 24.0 * s) / step).max(1.0) as usize;
        let field = match which {
            Focus::Name => &self.name,
            Focus::Address => &self.lead,
            Focus::Number => &self.number.1,
            Focus::Question => self.question.as_ref().map_or(&self.name, |q| &q.field),
            _ => &self.typed,
        };
        if field.text.is_empty() {
            c.text(f, Face::Text, 12.5 * s, (a.x + 12.0 * s, base), DIM, hint);
        }
        let first = field.cursor.saturating_sub(room);
        let shown: String = field.text[first..].iter().collect();
        c.text(f, Face::Code, size, (a.x + 10.0 * s, base), TEXT, &shown);
        if on {
            c.fill(Area::new((a.x + 10.0 * s + (field.cursor - first) as f32 * step).round(), a.y + 6.0 * s, (1.5 * s).max(1.0), a.h - 12.0 * s), TEXT);
        }
        c.clip = old;
    }

    fn toggle(&mut self, c: &mut Canvas, s: f32, a: Area, on: bool, d: Deed) {
        let over = self.hit(a, d);
        let back = if on { FULL } else { mix(CARD, DIM, 0.35) };
        c.round(a, a.h / 2.0, if over { mix(back, TEXT, 0.16) } else { back });
        let k = a.h - 6.0 * s;
        c.round(Area::new(if on { a.x + a.w - k - 3.0 * s } else { a.x + 3.0 * s }, a.y + 3.0 * s, k, k), k / 2.0, if on { TEXT } else { SOFT });
    }

    pub(crate) fn tabs(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, mut x: f32, y: f32) {
        for (p, word) in [(Page::Overview, "Overview"), (Page::Whitelist, "Whitelist"), (Page::Settings, "Settings")] {
            let knocks = if p == Page::Whitelist { self.people.knocks.len() } else { 0 };
            let more = if knocks > 0 { format!("{knocks}") } else { String::new() };
            let extra = if knocks > 0 { f.width(Face::Bold, 11.0 * s, &more) + 20.0 * s } else { 0.0 };
            let wide = f.width(Face::Text, 13.0 * s, word) + 24.0 * s + extra;
            let a = Area::new(x, y, wide, 28.0 * s);
            let over = self.hit(a, Deed::Page(p));
            let on = self.page == p;
            if on || over {
                c.round(a, 6.0 * s, if on { EDGE } else { CARD });
            }
            c.text(f, Face::Text, 13.0 * s, (x + 12.0 * s, y + 18.5 * s), if on { TEXT } else { SOFT }, word);
            if knocks > 0 {
                let b = Area::new(x + wide - extra - 4.0 * s, y + 5.0 * s, extra - 6.0 * s, 18.0 * s);
                c.round(b, 9.0 * s, WARN);
                c.text(f, Face::Bold, 11.0 * s, (b.x + 7.0 * s, b.y + 13.0 * s), BACK, &more);
            }
            x += wide + 4.0 * s;
        }
    }

    /// The buttons at the right end of the header. Returns where they begin.
    pub(crate) fn halt(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, right: f32, y: f32) -> f32 {
        if !matches!(self.state, State::Running) {
            return right;
        }
        self.buttons(c, f, s, right, y, vec![("Stop".into(), Look::Plain, Deed::Ask(Ask::Stop, String::new()))]) - 8.0 * s
    }

    pub(crate) fn invite_button(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, right: f32, y: f32) {
        self.buttons(c, f, s, right, y, vec![("Invite".into(), Look::Plain, Deed::Page(Page::Whitelist))]);
    }

    /// Text in as many rows as it needs, but at most `most`. Returns how many it took.
    fn write(&self, c: &mut Canvas, f: &mut Fonts, s: f32, at: (f32, f32), wide: f32, colour: Colour, text: &str, most: usize) -> usize {
        let mut rows = wrap(f, 12.0 * s, text, wide);
        rows.truncate(most);
        for (i, r) in rows.iter().enumerate() {
            c.text(f, Face::Text, 12.0 * s, (at.0, at.1 + i as f32 * 17.0 * s), colour, r);
        }
        rows.len()
    }

    /// Clips to a list that can be scrolled. Returns where its first row is.
    fn list(&mut self, c: &mut Canvas, s: f32, a: Area, high: f32) -> f32 {
        let most = (high - a.h).max(0.0);
        self.slide = (self.slide).clamp(0.0, most / s);
        if most > 0.0 {
            let part = a.h / high;
            let bar = Area::new(a.x + a.w - 4.0 * s, a.y + self.slide * s * part, 4.0 * s, a.h * part);
            c.round(bar, 2.0 * s, mix(CARD, DIM, 0.5));
        }
        c.clip = a;
        a.y - self.slide * s
    }

    pub(crate) fn whitelist(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, a: Area, gap: f32) {
        let part = ((a.w - gap) * 0.66).round();
        let (left, right) = (Area::new(a.x, a.y, part, a.h), Area::new(a.x + part + gap, a.y, a.w - part - gap, a.h));
        c.round(left, 8.0 * s, CARD);
        c.round(right, 8.0 * s, CARD);
        self.bans(c, f, s, right);
        let (x, end) = (left.x + 14.0 * s, left.x + left.w - 14.0 * s);
        c.text(f, Face::Text, 12.0 * s, (x, left.y + 22.0 * s), SOFT, "Who may join");
        if self.people.open {
            let text = "Anybody who reaches this server may join under any name, and is an operator. That is because it was started with --login none. Without that, Mojang checks who somebody is, and you decide here who may join.";
            self.write(c, f, s, (x, left.y + 50.0 * s), end - x, DIM, text, 6);
            return;
        }
        let strict = self.setting("whitelist") == Some(Value::Switch(true));
        self.toggle(c, s, Area::new(end - 38.0 * s, left.y + 9.0 * s, 38.0 * s, 20.0 * s), strict, Deed::Switch("whitelist".into()));
        let word = if strict { "Only these players" } else { "Everybody with an account" };
        let wide = f.width(Face::Text, 12.0 * s, word);
        c.text(f, Face::Text, 12.0 * s, (end - 46.0 * s - wide, left.y + 23.0 * s), DIM, word);
        let mut y = left.y + 40.0 * s;
        self.input(c, f, s, Area::new(x, y, 220.0 * s, 28.0 * s), Focus::Name, "Minecraft name");
        let tick = Area::new(x + 232.0 * s, y + 6.0 * s, 16.0 * s, 16.0 * s);
        self.hits.push((Area::new(tick.x, y, 104.0 * s, 28.0 * s), Deed::Operator));
        c.round(tick, 4.0 * s, if self.operator { FULL } else { DIM });
        if !self.operator {
            c.round(tick.shrink(s, s), 3.0 * s, WELL);
        } else {
            c.round(tick.shrink(5.0 * s, 5.0 * s), 3.0 * s, TEXT);
        }
        c.text(f, Face::Text, 12.5 * s, (tick.x + 22.0 * s, y + 18.5 * s), SOFT, "as operator");
        self.button(c, f, s, Area::new(x + 340.0 * s, y, 76.0 * s, 28.0 * s), "Invite", Look::Strong, Deed::Invite);
        y += 48.0 * s;
        match self.answer.clone() {
            Some(a) => {
                let rows = self.write(c, f, s, (x, y), end - x - if a.copy.is_some() { 110.0 * s } else { 0.0 }, if a.refused { WARN } else { TEXT }, &a.text, 3);
                if let Some(line) = a.copy {
                    let done = self.copied.as_ref() == Some(&line);
                    self.buttons(c, f, s, end, y - 14.0 * s, vec![(if done { "Copied" } else { "Copy the line" }.into(), Look::Strong, Deed::Copy(line))]);
                }
                y += (rows.max(1) as f32 * 17.0 + 4.0) * s;
            }
            None => {
                c.text(f, Face::Text, 12.0 * s, (x, y), DIM, "Mojang is asked whether the name exists before anybody is added.");
                y += 21.0 * s;
            }
        }
        c.text(f, Face::Text, 12.0 * s, (x, y + 12.0 * s), SOFT, "Players reach this server at");
        self.input(c, f, s, Area::new(x + 170.0 * s, y - 5.0 * s, 230.0 * s, 26.0 * s), Focus::Address, "play.example.com");
        if self.lead.get() != self.people.address.as_deref().unwrap_or_default() {
            self.button(c, f, s, Area::new(x + 408.0 * s, y - 5.0 * s, 56.0 * s, 26.0 * s), "Save", Look::Strong, Deed::Address);
        }
        y += 32.0 * s;
        let row = 32.0 * s;
        let area = Area::new(left.x + 8.0 * s, y, left.w - 16.0 * s, left.y + left.h - y - 8.0 * s);
        if self.people.known.is_empty() && self.people.knocks.is_empty() {
            let text = "Nobody yet, not even you. Add your own name first, as an operator. Whoever tries to join before that shows up here, and you can let them in with a click. If anybody may join, switch the whitelist off above.";
            self.write(c, f, s, (x, y + 18.0 * s), end - x, DIM, text, 3);
        }
        let mut knocks = self.people.knocks.clone();
        knocks.reverse();
        let people = self.people.known.clone();
        let old = c.clip;
        let mut top = self.list(c, s, area, (knocks.len() + people.len()) as f32 * row);
        for name in &knocks {
            let y = top;
            top += row;
            if y + row < area.y || y > area.y + area.h {
                continue;
            }
            c.round(Area::new(area.x, y + s, area.w - 8.0 * s, row - 2.0 * s), 5.0 * s, mix(CARD, WARN, 0.16));
            let from = self.hits.len();
            let all = vec![
                ("Let in".to_owned(), Look::Strong, Deed::Run(format!("invite {name}"))),
                ("As operator".into(), Look::Plain, Deed::Run(format!("invite {name} op"))),
                ("No".into(), Look::Plain, Deed::Run(format!("accounts ignore {name}"))),
            ];
            self.buttons(c, f, s, end - 4.0 * s, y + 4.0 * s, all);
            self.trim(from, area);
            let to = c.text(f, Face::Text, 13.0 * s, (x, y + 20.5 * s), TEXT, name);
            c.text(f, Face::Text, 11.5 * s, (to + 10.0 * s, y + 20.5 * s), WARN, "wants to join");
        }
        for (i, p) in people.iter().enumerate() {
            let y = top + i as f32 * row;
            if y + row < area.y || y > area.y + area.h {
                continue;
            }
            let name = &p.name;
            let mut all = Vec::new();
            if p.waits {
                all.push(("Invite line".to_owned(), Look::Plain, Deed::Run(format!("invite {name}"))));
            }
            let (word, what) = if p.operator { ("Remove operator", "deop") } else { ("Make operator", "op") };
            all.push((word.into(), Look::Plain, Deed::Run(format!("accounts {what} {name}"))));
            let off = if p.waits { format!("invite cancel {name}") } else { format!("accounts remove {name}") };
            let sure = self.sure.as_ref() == Some(&off);
            all.push((if sure { "Really?" } else { "Remove" }.into(), if sure { Look::Bad } else { Look::Plain }, Deed::Sure(off)));
            let from = self.hits.len();
            self.buttons(c, f, s, end - 4.0 * s, y + 4.0 * s, all);
            self.trim(from, area);
            let to = c.text(f, Face::Text, 13.0 * s, (x, y + 20.5 * s), TEXT, name);
            let more = match (p.operator, p.waits) {
                (true, true) => "operator, not here yet",
                (true, false) => "operator",
                (false, true) => "not here yet",
                _ => "",
            };
            c.text(f, Face::Text, 11.5 * s, (to + 10.0 * s, y + 20.5 * s), DIM, more);
        }
        c.clip = old;
    }

    /// Keeps the places to click inside of what can be seen.
    fn trim(&mut self, from: usize, a: Area) {
        for h in &mut self.hits[from..] {
            h.0 = h.0.within(a);
        }
    }

    fn bans(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, a: Area) {
        let x = a.x + 14.0 * s;
        c.text(f, Face::Text, 12.0 * s, (x, a.y + 22.0 * s), SOFT, "Banned");
        if self.people.banned.is_empty() {
            c.text(f, Face::Text, 12.0 * s, (x, a.y + 50.0 * s), DIM, "Nobody.");
        }
        let old = clip(c, a.shrink(8.0 * s, 8.0 * s));
        let row = 38.0 * s;
        let fit = ((a.h - 40.0 * s) / row).max(0.0) as usize;
        let all = self.people.banned.clone();
        for (i, (name, why)) in all.iter().take(fit).enumerate() {
            let y = a.y + 34.0 * s + i as f32 * row;
            let word = "Unban";
            let wide = f.width(Face::Text, 12.0 * s, word) + 20.0 * s;
            c.clip = Area::new(a.x + 8.0 * s, a.y, a.w - 30.0 * s - wide, a.h);
            c.text(f, Face::Text, 13.0 * s, (x, y + 14.0 * s), TEXT, name);
            c.text(f, Face::Text, 11.0 * s, (x, y + 28.0 * s), DIM, if why.is_empty() { "no reason given" } else { why });
            c.clip = a.shrink(8.0 * s, 8.0 * s);
            self.buttons(c, f, s, a.x + a.w - 14.0 * s, y + 4.0 * s, vec![(word.into(), Look::Plain, Deed::Run(format!("unban {name}")))]);
        }
        if all.len() > fit {
            c.text(f, Face::Text, 11.0 * s, (x, a.y + a.h - 10.0 * s), DIM, &format!("and {} more, see: banlist", all.len() - fit));
        }
        c.clip = old;
    }

    pub(crate) fn settings(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, a: Area, gap: f32) {
        let side = 150.0 * s;
        let (left, right) = (Area::new(a.x, a.y, side, a.h), Area::new(a.x + side + gap, a.y, a.w - side - gap, a.h));
        c.round(left, 8.0 * s, CARD);
        c.round(right, 8.0 * s, CARD);
        let mut pages: Vec<String> = Vec::new();
        for r in &self.rows {
            if pages.last() != Some(&r.page) {
                pages.push(r.page.clone());
            }
        }
        for (i, p) in pages.iter().enumerate() {
            let b = Area::new(left.x + 8.0 * s, left.y + (8.0 + i as f32 * 32.0) * s, left.w - 16.0 * s, 28.0 * s);
            let over = self.hit(b, Deed::Section(i));
            let on = self.section == i;
            if on || over {
                c.round(b, 5.0 * s, if on { EDGE } else { mix(CARD, EDGE, 0.5) });
            }
            c.text(f, Face::Text, 13.0 * s, (b.x + 10.0 * s, b.y + 18.5 * s), if on { TEXT } else { SOFT }, p);
        }
        let Some(page) = pages.get(self.section) else {
            c.text(f, Face::Text, 12.0 * s, (right.x + 14.0 * s, right.y + 24.0 * s), DIM, "The server is still starting.");
            return;
        };
        let rows: Vec<Row> = self.rows.iter().filter(|r| r.page == *page).cloned().collect();
        let foot = 30.0 * s;
        let (word, colour) = match self.answer.as_ref().filter(|a| a.refused) {
            Some(a) => (a.text.clone(), WARN),
            None => ("Changes count at once and are kept in settings.json.".to_owned(), DIM),
        };
        c.text(f, Face::Text, 11.5 * s, (right.x + 14.0 * s, right.y + right.h - 12.0 * s), colour, &word);
        let area = Area::new(right.x + 6.0 * s, right.y + 8.0 * s, right.w - 12.0 * s, right.h - foot - 8.0 * s);
        // Explanations take one or two lines, depending on the width.
        let room = |r: &Row| right.w - if matches!(r.value, Value::Switch(_)) { 100.0 * s } else { 238.0 * s };
        let lines: Vec<Vec<String>> = rows.iter().map(|r| wrap(f, 11.5 * s, &r.help, room(r))).collect();
        let highs: Vec<f32> = lines.iter().map(|l| (30.0 + 15.0 * l.len() as f32) * s).collect();
        let old = c.clip;
        let mut below = self.list(c, s, area, highs.iter().sum());
        let end = right.x + right.w - 18.0 * s;
        let from = self.hits.len();
        for (i, r) in rows.iter().enumerate() {
            let (y, high) = (below, highs[i]);
            below += high;
            if y + high < area.y || y > area.y + area.h {
                continue;
            }
            if i > 0 {
                c.fill(Area::new(right.x + 14.0 * s, y.round(), right.w - 32.0 * s, s.max(1.0).floor()), mix(CARD, DIM, 0.15));
            }
            c.text(f, Face::Text, 13.0 * s, (right.x + 14.0 * s, y + 18.5 * s), TEXT, &r.label);
            for (n, l) in lines[i].iter().enumerate() {
                c.text(f, Face::Text, 11.5 * s, (right.x + 14.0 * s, y + (34.5 + 15.0 * n as f32) * s), DIM, l);
            }
            let y = y + (high - 34.0 * s) / 2.0;
            match r.value {
                Value::Switch(on) => self.toggle(c, s, Area::new(end - 38.0 * s, y + 7.0 * s, 38.0 * s, 20.0 * s), on, Deed::Switch(r.key.clone())),
                Value::Number(n, least, most) => {
                    let n = self.waiting(&r.key).unwrap_or(n);
                    let (b, w) = (24.0 * s, 56.0 * s);
                    self.button(c, f, s, Area::new(end - b, y + 5.0 * s, b, b), "+", Look::Plain, Deed::Step(r.key.clone(), 1));
                    self.button(c, f, s, Area::new(end - 2.0 * b - w - 8.0 * s, y + 5.0 * s, b, b), "-", Look::Plain, Deed::Step(r.key.clone(), -1));
                    let v = Area::new(end - b - w - 4.0 * s, y + 5.0 * s, w, b);
                    if self.focus == Focus::Number && self.number.0 == r.key {
                        self.input(c, f, s, v, Focus::Number, "");
                    } else {
                        c.round(v, 5.0 * s, WELL);
                        let t = n.to_string();
                        let wide = f.width(Face::Text, 13.0 * s, &t);
                        c.text(f, Face::Text, 13.0 * s, (v.x + (v.w - wide) / 2.0, v.y + 16.5 * s), TEXT, &t);
                        self.hits.push((v, Deed::Type(r.key.clone())));
                    }
                    let range = format!("{least} to {most}");
                    let wide = f.width(Face::Text, 11.0 * s, &range);
                    c.text(f, Face::Text, 11.0 * s, (end - 2.0 * b - w - 16.0 * s - wide, y + 21.0 * s), DIM, &range);
                }
            }
        }
        self.trim(from, area);
        c.clip = old;
    }

    /// The possibilities for the word before the cursor, above the box.
    pub(crate) fn hint_list(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32, field: Area) {
        if self.hints.is_empty() || self.focus != Focus::Console {
            return;
        }
        const MOST: usize = 9;
        let n = self.hints.len();
        let first = self.hint.unwrap_or(0).saturating_sub(MOST / 2).min(n.saturating_sub(MOST));
        let shown: Vec<(usize, String)> = self.hints.iter().cloned().enumerate().skip(first).take(MOST).collect();
        let row = 20.0 * s;
        let more = if n > MOST { format!("{n} possibilities, Tab for the next") } else { "Tab for the next".into() };
        let least = f.width(Face::Text, 11.0 * s, &more);
        let wide = shown.iter().map(|h| f.width(Face::Code, 12.5 * s, &h.1)).fold(least, f32::max) + 24.0 * s;
        let high = row * (shown.len() + 1) as f32 + 8.0 * s;
        let a = Area::new(field.x, field.y - high - 4.0 * s, wide, high);
        c.round(a, 6.0 * s, EDGE);
        self.hits.push((a, Deed::Rest));
        for (i, (n, word)) in shown.iter().enumerate() {
            let r = Area::new(a.x + 4.0 * s, a.y + 4.0 * s + i as f32 * row, a.w - 8.0 * s, row);
            let over = self.hit(r, Deed::Hint(*n));
            if self.hint == Some(*n) || over {
                c.round(r, 4.0 * s, FULL);
            }
            c.text(f, Face::Code, 12.5 * s, (r.x + 8.0 * s, r.y + 14.0 * s), TEXT, word);
        }
        c.text(f, Face::Text, 11.0 * s, (a.x + 12.0 * s, a.y + a.h - 8.0 * s), SOFT, &more);
    }

    /// What lies above the page.
    pub(crate) fn above(&mut self, c: &mut Canvas, f: &mut Fonts, s: f32) {
        let all = Area::new(0.0, 0.0, c.w as f32, c.h as f32);
        if let Some((who, at)) = self.menu.clone() {
            // They may have left meanwhile.
            let Some(p) = self.glance.players.iter().find(|p| p.name == who).cloned() else {
                self.menu = None;
                return;
            };
            self.hits.push((all, Deed::Shut));
            let turn = if p.operator { ("Remove operator", Deed::Run(format!("deop {who}"))) } else { ("Make operator", Deed::Run(format!("op {who}"))) };
            let items = [
                ("Send a message", Deed::Ask(Ask::Message, who.clone())),
                ("Teleport", Deed::Ask(Ask::Teleport, who.clone())),
                turn,
                ("Kick", Deed::Ask(Ask::Kick, who.clone())),
                ("Ban", Deed::Ask(Ask::Ban, who.clone())),
            ];
            let (w, row) = (160.0 * s, 28.0 * s);
            let h = 34.0 * s + items.len() as f32 * row;
            let a = Area::new(at.0.min(all.w - w - 6.0 * s).max(0.0), at.1.min(all.h - h - 6.0 * s).max(0.0), w, h);
            c.round(Area::new(a.x - s, a.y - s, a.w + 2.0 * s, a.h + 2.0 * s), 8.0 * s, FULL);
            c.round(a, 7.0 * s, CARD);
            self.hits.push((a, Deed::Rest));
            let old = clip(c, a.shrink(8.0 * s, 0.0));
            c.text(f, Face::Bold, 12.5 * s, (a.x + 12.0 * s, a.y + 19.0 * s), TEXT, &who);
            c.clip = old;
            for (i, (word, d)) in items.into_iter().enumerate() {
                let r = Area::new(a.x + 5.0 * s, a.y + 29.0 * s + i as f32 * row, a.w - 10.0 * s, row);
                if self.hit(r, d) {
                    c.round(r, 5.0 * s, EDGE);
                }
                c.text(f, Face::Text, 12.5 * s, (r.x + 7.0 * s, r.y + 18.5 * s), if i > 2 { BAD } else { TEXT }, word);
            }
        }
        let Some(q) = &self.question else { return };
        let (ask, who) = (q.ask, q.who.clone());
        c.shade(0.55);
        self.hits.push((all, Deed::Shut));
        let n = self.glance.players.len();
        let (title, hint, word) = match ask {
            Ask::Message => (format!("Message to {who}"), "Only they see it", "Send"),
            Ask::Teleport => (format!("Teleport {who} to"), "a player, or three coordinates: 100 70 -200", "Teleport"),
            Ask::Kick => (format!("Kick {who}?"), "Reason, if you want to give one", "Kick"),
            Ask::Ban => (format!("Ban {who}?"), "Reason, if you want to give one", "Ban"),
            Ask::Stop => ("Stop the server?".into(), "", "Save and stop"),
        };
        let mut chips = Vec::new();
        if ask == Ask::Teleport {
            let [x, y, z] = self.glance.spawn;
            chips.push(("The spawn".to_owned(), format!("execute in overworld run tp {who} {x} {y} {z}")));
            chips.extend(self.glance.players.iter().filter(|p| p.name != who).map(|p| (p.name.clone(), format!("tp {who} {}", p.name))));
        }
        // As many as fit into three rows.
        let w = 420.0 * s;
        let (mut at, mut row, mut placed) = (0.0, 0, Vec::new());
        for (name, line) in chips {
            let wide = f.width(Face::Text, 12.0 * s, &name) + 20.0 * s;
            if at + wide > w - 32.0 * s {
                (at, row) = (0.0, row + 1);
            }
            if row == 3 {
                break;
            }
            placed.push((at, row, wide, name, line));
            at += wide + 6.0 * s;
        }
        let rows = placed.last().map_or(0, |p| p.1 + 1);
        let h = (if ask == Ask::Stop { 116.0 } else { 134.0 } + rows as f32 * 30.0) * s;
        let a = Area::new(((all.w - w) / 2.0).max(0.0).round(), ((all.h - h) / 2.0).max(0.0).round(), w, h);
        c.round(Area::new(a.x - s, a.y - s, a.w + 2.0 * s, a.h + 2.0 * s), 10.0 * s, FULL);
        c.round(a, 9.0 * s, CARD);
        self.hits.push((a, Deed::Rest));
        let x = a.x + 16.0 * s;
        c.text(f, Face::Bold, 15.0 * s, (x, a.y + 27.0 * s), TEXT, &title);
        let mut y = a.y + 44.0 * s;
        if ask == Ask::Stop {
            let text = match n {
                0 => "Nobody is playing. The world is saved first.".to_owned(),
                1 => "One player is online. The world is saved first.".to_owned(),
                n => format!("{n} players are online. The world is saved first."),
            };
            c.text(f, Face::Text, 12.5 * s, (x, y + 8.0 * s), SOFT, &text);
        } else {
            for (at, row, wide, name, line) in placed {
                self.button(c, f, s, Area::new(x + at, y + row as f32 * 30.0 * s, wide, 24.0 * s), &name, Look::Plain, Deed::Run(line));
            }
            y += rows as f32 * 30.0 * s;
            self.input(c, f, s, Area::new(x, y, w - 32.0 * s, 28.0 * s), Focus::Question, hint);
        }
        let look = if matches!(ask, Ask::Kick | Ask::Ban | Ask::Stop) { Look::Bad } else { Look::Strong };
        self.buttons(c, f, s, a.x + a.w - 16.0 * s, a.y + a.h - 38.0 * s, vec![("Cancel".into(), Look::Plain, Deed::Shut), (word.into(), look, Deed::Go)]);
    }
}

/// Breaks a text between words into rows that are not wider than `wide`.
fn wrap(f: &mut Fonts, size: f32, text: &str, wide: f32) -> Vec<String> {
    let mut rows = vec![String::new()];
    for word in text.split_whitespace() {
        let last = rows.last_mut().expect("one at least");
        let new = if last.is_empty() { word.to_owned() } else { format!("{last} {word}") };
        if !last.is_empty() && f.width(Face::Text, size, &new) > wide {
            rows.push(word.to_owned());
        } else {
            *last = new;
        }
    }
    rows
}
