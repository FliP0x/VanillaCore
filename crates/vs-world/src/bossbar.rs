//! Bars on top of the screen that `/bossbar` makes.

use crate::game::Game;
use crate::log::plain;
use crate::save::Save;
use std::collections::{BTreeMap, BTreeSet};
use vs_data::ids::play_out;
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

pub const FILE: &str = "vc_bossbars.dat";
pub const COLOURS: [&str; 7] = ["pink", "blue", "red", "green", "yellow", "purple", "white"];
pub const STYLES: [&str; 5] = ["progress", "notched_6", "notched_10", "notched_12", "notched_20"];

pub struct Bar {
    /// What clients know it by.
    id: u128,
    pub name: Nbt,
    pub visible: bool,
    pub value: i32,
    pub max: i32,
    pub colour: u8,
    pub style: u8,
    /// Everybody who is to see it, also those who are not here.
    pub players: BTreeSet<u128>,
    /// Those who are here, by entity.
    pub online: Vec<i32>,
}

/// What clients are told about.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Add,
    Remove,
    Progress,
    Name,
    Style,
}

impl Bar {
    pub fn new(id: u128, name: Nbt) -> Self {
        Self { id, name, visible: true, value: 0, max: 100, colour: 6, style: 0, players: BTreeSet::new(), online: Vec::new() }
    }

    pub fn title(&self) -> String {
        format!("[{}]", plain(&self.name))
    }

    pub fn progress(&self) -> f32 {
        (self.value as f32 / self.max as f32).clamp(0.0, 1.0)
    }

    fn packet(&self, what: What) -> Writer {
        let mut w = Writer::packet(play_out::BOSS_EVENT);
        w.uuid(self.id).varint(what as i32);
        match what {
            What::Add => {
                self.name.write(&mut w);
                w.f32(self.progress()).varint(self.colour as i32).varint(self.style as i32).u8(0);
            }
            What::Remove => {}
            What::Progress => _ = w.f32(self.progress()),
            What::Name => self.name.write(&mut w),
            What::Style => _ = w.varint(self.colour as i32).varint(self.style as i32),
        }
        w
    }

    fn save(&self) -> Nbt {
        Compound::new()
            .with("name", self.name.clone())
            .with("visible", self.visible)
            .with("value", self.value)
            .with("max", self.max)
            .with("colour", self.colour as i32)
            .with("style", self.style as i32)
            .with("players", self.players.iter().map(Save::save).collect::<Vec<Nbt>>())
            .into()
    }

    fn load(id: u128, c: &Compound) -> Self {
        let n = |k: &str, d: i64| c.int(k).unwrap_or(d) as i32;
        let players = c.list("players").iter().map(|n| {
            let mut u = 0u128;
            u.load(n);
            u
        });
        Self {
            visible: n("visible", 1) != 0,
            value: n("value", 0),
            max: n("max", 100).max(1),
            colour: n("colour", 6).clamp(0, 6) as u8,
            style: n("style", 0).clamp(0, 4) as u8,
            players: players.collect(),
            ..Self::new(id, c.get("name").cloned().unwrap_or_else(|| "".into()))
        }
    }
}

#[derive(Default)]
pub struct Bars {
    pub all: BTreeMap<String, Bar>,
    pub unsaved: bool,
}

impl Bars {
    pub fn save(&self) -> Compound {
        let mut c = Compound::new();
        self.all.iter().for_each(|(k, b)| c.set(k, b.save()));
        c
    }

    pub fn load(c: &Compound, mut id: impl FnMut() -> u128) -> Self {
        Self { all: c.entries().filter_map(|(k, b)| Some((k.to_owned(), Bar::load(id(), b.as_compound()?)))).collect(), unsaved: false }
    }
}

impl Game {
    /// Tells everybody who sees the bar.
    pub(crate) fn tell_bar(&mut self, name: &str, what: What) {
        self.bars.unsaved = true;
        let Some(b) = self.bars.all.get(name) else { return };
        if !b.visible && what != What::Remove {
            return;
        }
        let (w, who) = (b.packet(what), b.online.clone());
        self.tell_these(&who, &w);
    }

    fn tell_these(&mut self, who: &[i32], w: &Writer) {
        for id in who {
            if let Some(p) = self.home(*id).entities.player(*id) {
                p.send(w);
            }
        }
    }

    /// Changes who sees a bar, by entity and by name. Returns whether that is any different.
    pub(crate) fn set_bar_players(&mut self, name: &str, who: &[(i32, u128)]) -> bool {
        let Some(b) = self.bars.all.get_mut(name) else { return false };
        let new: BTreeSet<u128> = who.iter().map(|w| w.1).collect();
        if new == b.players {
            return false;
        }
        b.players = new;
        let now: Vec<i32> = who.iter().map(|w| w.0).collect();
        let was = std::mem::replace(&mut b.online, now.clone());
        self.bars.unsaved = true;
        if b.visible {
            let (add, remove) = (b.packet(What::Add), b.packet(What::Remove));
            let gone: Vec<i32> = was.iter().copied().filter(|i| !now.contains(i)).collect();
            let come: Vec<i32> = now.into_iter().filter(|i| !was.contains(i)).collect();
            self.tell_these(&gone, &remove);
            self.tell_these(&come, &add);
        }
        true
    }

    /// Somebody has joined. Returns what to tell them.
    pub(crate) fn bars_for(&mut self, id: i32, uuid: u128) -> Vec<Writer> {
        let mut out = Vec::new();
        for b in self.bars.all.values_mut().filter(|b| b.players.contains(&uuid)) {
            b.online.push(id);
            if b.visible {
                out.push(b.packet(What::Add));
            }
        }
        out
    }

    pub(crate) fn leave_bars(&mut self, id: i32) {
        self.bars.all.values_mut().for_each(|b| b.online.retain(|p| *p != id));
    }
}

#[test]
fn bars_survive_a_restart() {
    let mut b = Bars::default();
    let mut x = Bar::new(7, "Boss".into());
    (x.value, x.max, x.colour, x.style, x.visible) = (30, 40, 2, 3, false);
    x.players.extend([1, u128::MAX - 5]);
    b.all.insert("minecraft:a".into(), x);
    let c = Bars::load(&b.save(), || 9);
    let y = &c.all["minecraft:a"];
    assert_eq!((y.id, y.title().as_str(), y.value, y.max, y.colour, y.style, y.visible, y.progress()), (9, "[Boss]", 30, 40, 2, 3, false, 0.75));
    assert_eq!(y.players, BTreeSet::from([1, u128::MAX - 5]));
}
