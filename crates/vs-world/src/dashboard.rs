//! What operators see of the server's work: numbers at the side of the screen, and a form to switch features on and
//! off. Both use what the plain game offers, so nobody needs a mod.

use crate::game::Game;
use crate::settings::{ITEMS, Kind, PAGES, Settings};
use std::collections::VecDeque;
use std::time::Instant;
use vs_data::ids::play_out;
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

/// The button that sends the form back.
pub const SAVE: &str = "voxspire:save";
/// Followed by the page to open.
pub const PAGE: &str = "voxspire:page/";
/// Behind the name of a page for what is on it in words.
const HELP: &str = "-help";
const BOARD: &str = "vs_perf";
/// Ticks that are looked back on.
const SPAN: usize = 100;

/// Times of the last ticks.
#[derive(Default)]
pub struct Stats {
    beats: VecDeque<Instant>,
    /// Milliseconds spent on the world itself.
    world: VecDeque<f32>,
    /// Islands in the last tick. Commands join them for a moment, so they cannot be counted then.
    islands: usize,
}

impl Stats {
    pub fn note(&mut self, start: Instant, world: f32, islands: usize) {
        self.islands = islands;
        if self.beats.len() == SPAN {
            self.beats.pop_front();
            self.world.pop_front();
        }
        self.beats.push_back(start);
        self.world.push_back(world);
    }

    fn per_second(&self) -> f32 {
        let (Some(a), Some(b)) = (self.beats.front(), self.beats.back()) else { return 20.0 };
        let t = b.duration_since(*a).as_secs_f32();
        if t > 0.0 { ((self.beats.len() - 1) as f32 / t).min(20.0) } else { 20.0 }
    }
}

fn mean(l: &VecDeque<f32>) -> f32 {
    l.iter().sum::<f32>() / l.len().max(1) as f32
}

/// Green, yellow or red.
fn mark(v: f32, fine: f32, bad: f32) -> &'static str {
    if (v <= fine) == (fine < bad) { "green" } else if (v <= bad) == (fine < bad) { "yellow" } else { "red" }
}

/// Name, value and its colour.
type Line = (&'static str, String, &'static str);

fn text(l: &Line) -> Compound {
    let value = Compound::new().with("text", l.1.as_str()).with("color", l.2);
    Compound::new().with("text", format!("{} ", l.0)).with("color", "gray").with("extra", vec![Nbt::from(value)])
}

impl Game {
    /// One line for the log.
    pub(crate) fn state(&self) -> String {
        let all: Vec<_> = self.lines().iter().map(|l| format!("{} {}", l.0.to_lowercase(), l.1)).collect();
        format!("players {}, {}", self.player_count(), all.join(", "))
    }

    fn lines(&self) -> Vec<Line> {
        let islands = || std::iter::once(&*self.world).chain(self.others.iter().map(|w| &**w));
        let sum = |f: fn(&crate::world::World) -> usize| islands().map(f).sum::<usize>().to_string();
        let tps = self.stats.per_second();
        let (all, world) = (mean(&self.times), mean(&self.stats.world));
        let most = self.times.iter().copied().fold(0.0, f32::max);
        let mut l = vec![
            ("Ticks per second", format!("{tps:.1} of 20"), mark(tps, 19.5, 15.0)),
            ("Tick", format!("{all:.1} ms of 50"), mark(all, 25.0, 50.0)),
            ("Slowest tick", format!("{most:.1} ms"), mark(most, 50.0, 100.0)),
            ("World / rest", format!("{world:.1} / {:.1} ms", (all - world).max(0.0)), "white"),
            ("Islands", self.stats.islands.to_string(), "white"),
            ("Chunks", sum(|w| w.chunks.len()), "white"),
            ("Mobs", sum(|w| w.entities.iter().filter(|e| matches!(e.body, crate::entity::Body::Mob(_))).count()), "white"),
            ("Items and others", sum(|w| w.entities.iter().filter(|e| !matches!(e.body, crate::entity::Body::Mob(_) | crate::entity::Body::Player(_))).count()), "white"),
        ];
        if let Some(m) = memory_stats::memory_stats() {
            // Windows counts only what was touched lately as physical.
            let used = if cfg!(windows) { m.virtual_mem } else { m.physical_mem };
            l.push(("Memory", format!("{} MB", used >> 20), "white"));
        }
        if self.works_ahead() && self.ahead_percent() < 100 {
            l.push(("Land made ready", format!("{}%", self.ahead_percent()), "white"));
        }
        if let Some((d, w)) = self.heat.list.first() {
            let (x, z) = (w.at.x * 16 + 8, w.at.z * 16 + 8);
            l.push(("Costliest chunk", format!("{:.2} ms at {x} {z} in {}{}{}", w.cost / 1000.0, crate::log::place(*d), if w.why.is_empty() { "" } else { ": " }, w.why), mark(w.cost, 2000.0, 8000.0)));
        }
        // The island that took longest, named after somebody there.
        if self.others.is_empty() {
            return l;
        }
        if let Some(w) = islands().max_by_key(|w| w.took) {
            let who = w.entities.players.first().and_then(|p| w.entities.get(*p)).and_then(|e| Some(e.player()?.profile.name.clone()));
            l.push(("Busiest", format!("{:.1} ms, {}", w.took.as_secs_f32() * 1000.0, who.map_or("nobody there".into(), |n| format!("near {n}"))), "white"));
        }
        l
    }

    /// Brings the numbers up to date, once a second.
    pub(crate) fn show_stats(&mut self) {
        let watched = self.islands_mut().any(|w| w.entities.players.clone().into_iter().any(|p| w.entities.player(p).is_some_and(|p| p.overlay.is_some())));
        if !watched {
            return;
        }
        let shared: Vec<Compound> = self.lines().iter().map(text).collect();
        for w in self.islands_mut() {
            for id in w.entities.players.clone() {
                let Some(p) = w.entities.player(id) else { continue };
                let Some(old) = p.overlay.take() else { continue };
                let mut now = shared.clone();
                now.push(text(&("Your ping", format!("{} ms", p.latency), mark(p.latency as f32, 100.0, 250.0))));
                for (i, l) in now.iter().enumerate().filter(|(i, l)| old.get(*i) != Some(l)) {
                    let mut s = Writer::packet(play_out::SET_SCORE);
                    s.str(&i.to_string()).str(BOARD).varint(-(i as i32)).bool(true);
                    Nbt::from(l.clone()).write(&mut s);
                    s.bool(false);
                    p.send(&s);
                }
                for i in now.len()..old.len() {
                    let mut s = Writer::packet(play_out::RESET_SCORE);
                    s.str(&i.to_string()).bool(true).str(BOARD);
                    p.send(&s);
                }
                p.overlay = Some(now);
            }
        }
    }

    /// `perf`: shows or hides the numbers.
    pub(crate) fn toggle_stats(&mut self, id: i32) -> &'static str {
        let Some(p) = self.home(id).entities.player(id) else { return "" };
        let mut w = Writer::packet(play_out::SET_OBJECTIVE);
        if p.overlay.take().is_some() {
            w.str(BOARD).u8(1);
            p.send(&w);
            return "Hid the performance overlay";
        }
        w.str(BOARD).u8(0);
        Nbt::from(Compound::new().with("text", "Voxspire").with("color", "gold").with("bold", true)).write(&mut w);
        // Drawn as numbers, which the blank format then hides.
        w.varint(0).bool(true).varint(0);
        p.send(&w);
        let mut w = Writer::packet(play_out::SET_DISPLAY_OBJECTIVE);
        w.varint(1).str(BOARD);
        p.send(&w);
        p.overlay = Some(Vec::new());
        self.show_stats();
        "Shows the performance overlay. Type /perf again to hide it"
    }

    pub(crate) fn stats_text(&self) -> String {
        self.lines().iter().map(|l| format!("{}: {}", l.0, l.1)).collect::<Vec<_>>().join("\n")
    }

    /// `dashboard`: opens the form, or one of its pages.
    pub(crate) fn open_dashboard(&mut self, id: i32, page: &str) {
        let label = |t: &str| Compound::new().with("text", t);
        let action = |id: &str| Compound::new().with("type", "minecraft:dynamic/custom").with("id", id);
        let button = |t: &str, id: &str| Nbt::from(Compound::new().with("label", label(t)).with("width", 150).with("action", action(id)));
        // Forms have no room for explanations next to what they ask, so these have a page of their own.
        let (page, explains) = page.strip_suffix(HELP).map_or((page, false), |p| (p, true));
        let page = PAGES.iter().find(|p| p.eq_ignore_ascii_case(page));
        let mut body = label("");
        let (mut inputs, mut actions) = (Vec::<Nbt>::new(), Vec::new());
        if let Some(page) = page.filter(|_| explains) {
            let lines = ITEMS.iter().filter(|i| i.page == *page).flat_map(|i| [Nbt::from(label(&format!("{}\n", i.label)).with("color", "white")), label(&format!("{}\n\n", i.help)).with("color", "gray").into()]);
            body.set("extra", lines.collect::<Vec<_>>());
            actions = vec![button("Back", &format!("{PAGE}{}", page.to_lowercase()))];
        } else if let Some(page) = page {
            let mut now = self.settings();
            inputs.extend(ITEMS.iter().filter(|i| i.page == *page).map(|i| {
                let c = Compound::new().with("key", i.key).with("label", label(i.label));
                match i.kind {
                    Kind::Switch(f) => c.with("type", "minecraft:boolean").with("initial", *f(&mut now)),
                    Kind::Number(f, from, to) => {
                        c.with("type", "minecraft:number_range").with("start", from as f32).with("end", to as f32).with("step", 1.0f32).with("initial", *f(&mut now) as f32).with("width", 300)
                    }
                }.into()
            }));
            body = label("Nothing changes before you press Save.").with("color", "gray");
            actions = vec![button("Save", SAVE), button("What do these mean?", &format!("{PAGE}{}{HELP}", page.to_lowercase())), button("Back", PAGE)];
        } else {
            let lines: Vec<Nbt> = self.lines().iter().enumerate().flat_map(|(i, l)| {
                // Two on a line, so that the buttons are in sight.
                let gap = (i > 0).then(|| Nbt::from(label(if i % 2 == 0 { "\n" } else { "     " })));
                gap.into_iter().chain([text(l).into()])
            }).collect();
            body.set("extra", lines);
            actions.extend(PAGES.iter().map(|p| button(p, &format!("{PAGE}{}", p.to_lowercase()))));
            actions.push(button("Refresh", PAGE));
        }
        let title = page.map_or("Voxspire Dashboard".into(), |p| format!("Voxspire Dashboard: {p}"));
        let mut form = Compound::new()
            .with("type", "minecraft:multi_action")
            .with("title", label(&title))
            .with("body", vec![Nbt::from(Compound::new().with("type", "minecraft:plain_message").with("contents", body).with("width", 300))])
            .with("actions", actions)
            .with("exit_action", Compound::new().with("label", label("Close")));
        if !inputs.is_empty() {
            form.set("inputs", inputs);
        }
        let mut w = Writer::packet(play_out::SHOW_DIALOG);
        w.varint(0);
        Nbt::from(form).write(&mut w);
        if let Some(p) = self.home(id).entities.player(id) {
            p.send(&w);
        }
    }

    pub fn settings(&self) -> Settings {
        Settings { mobs: self.world.env.rules.spawn_mobs, sleep_percent: self.world.env.rules.sleeping_percentage.clamp(0, 101), ..self.config.settings.clone() }
    }

    /// The form came back.
    pub(crate) fn hear_dashboard(&mut self, form: &Compound) -> Result<String, String> {
        let mut new = self.settings();
        for i in ITEMS {
            if let Some(v) = form.get(i.key) {
                let v = v.as_int().map(|n| n.to_string()).or_else(|| v.as_float().map(|n| n.to_string()));
                new.set(i.key, &v.ok_or("The form is damaged")?)?;
            }
        }
        self.change_settings(new)
    }

    /// Puts new settings to work, and says what changed.
    pub fn change_settings(&mut self, mut new: Settings) -> Result<String, String> {
        let mut old = self.settings();
        let changed: Vec<String> = ITEMS.iter().filter_map(|i| {
            let v = new.get(i);
            (v != old.get(i)).then(|| format!("{}: {}", i.label, match v.as_str() { "true" => "on", "false" => "off", n => n }))
        }).collect();
        if changed.is_empty() {
            return Ok("Nothing changed".into());
        }
        if let Some(f) = &self.config.settings_file {
            new.save(f).map_err(|e| format!("Could not write {}: {e}", f.display()))?;
        }
        self.config.settings = new;
        self.apply_settings();
        if self.config.settings.history_days != old.history_days
            && let Some(k) = &self.history.keeper
        {
            k.days(self.config.settings.history_days);
        }
        if self.config.settings.sorting != old.sorting {
            let w = channels(self.config.settings.sorting);
            self.broadcast(w);
        }
        if self.config.settings.achievements != old.achievements {
            for id in self.everybody() {
                if let Some(p) = self.home(id).entities.player(id) {
                    p.feats.forget_shown();
                    if old.achievements {
                        p.send(&crate::advance::nothing());
                    }
                }
            }
        }
        let now = &self.config.settings;
        let columns = |s: &Settings| (s.tab_time, s.tab_deaths, s.tab_ping);
        let (lists, near, view) = (columns(&old) != columns(now), old.near != now.near, now.view);
        if lists {
            self.list_changed(columns(&old) != (false, false, false));
        }
        if near {
            self.tell_near();
        }
        if old.view != view {
            let mut w = Writer::packet(play_out::SET_CHUNK_CACHE_RADIUS);
            w.varint(view);
            self.broadcast(w);
        }
        Ok(format!("Changed {}", changed.join(", ")))
    }

    /// Hands the settings to the parts of the server that look at them.
    pub fn apply_settings(&mut self) {
        let s = self.config.settings.clone();
        let env = &mut self.world.env;
        env.set = std::sync::Arc::new(s.clone());
        env.rules.sleeping_percentage = s.sleep_percent;
        (env.history, env.death_info) = (s.history, s.death_info);
        (env.sorting, env.appleskin, env.rules.spawn_mobs, env.achievements) = (s.sorting, s.appleskin, s.mobs, s.achievements);
        self.change_land(|l| {
            (l.off, l.idle) = (!s.claims, !s.forced);
            l.refresh();
        });
    }
}

/// Tells Fabric clients that this server understands the sorting mod, or no longer does.
pub fn channels(sorting: bool) -> Writer {
    let mut w = Writer::packet(play_out::CUSTOM_PAYLOAD);
    w.str(if sorting { "minecraft:register" } else { "minecraft:unregister" }).bytes([crate::menu::SORT, crate::menu::STOW].join("\0").as_bytes());
    w
}

/// AppleSkin's own messages: what the plain game keeps to itself about hunger. Only sent when something changed.
pub fn feed_appleskin(p: &mut crate::player::Player, regenerates: bool) {
    let Some((saturation, exhaustion, heals)) = p.appleskin else { return };
    let start = |what: &str| {
        let mut w = Writer::packet(play_out::CUSTOM_PAYLOAD);
        w.str(what);
        w
    };
    let (s, e) = (p.food.saturation, p.food.exhaustion);
    if s != saturation {
        p.send(start("appleskin:saturation").f32(s));
    }
    let moved = (e - exhaustion).abs() >= 0.01 || exhaustion.is_nan();
    if moved {
        p.send(start("appleskin:exhaustion").f32(e));
    }
    if regenerates != heals {
        p.send(start("appleskin:natural_regeneration").bool(regenerates));
    }
    p.appleskin = Some((s, if moved { e } else { exhaustion }, regenerates));
}
