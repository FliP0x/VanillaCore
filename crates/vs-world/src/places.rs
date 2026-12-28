//! Places players remember: waystones, which are lodestones with a name, and structures they have been in.

use crate::game::Game;
use crate::geo::dist2;
use crate::pos::{BlockPos, PosExt};
use crate::save::Save;
use crate::ways::Goal;
use vs_data::Dimension;
use vs_data::ids::{block, play_out};
use vs_net::Writer;
use vs_net::nbt::{Compound, Nbt};

pub(crate) const FILE: &str = "vc_waystones.dat";
/// Clicks in the dialogs of waystones.
pub const GO: &str = "voxspire:stone/";
pub const NAME: &str = "voxspire:name_stone";
pub const RENAME: &str = "voxspire:rename_stone";
/// How near to a waystone somebody has to stand to leave from there.
const NEAR: f64 = 8.0;
/// Structures remembered for each player. The oldest go first.
const MOST_SEEN: usize = 2000;

#[derive(Clone, Debug, PartialEq)]
pub struct Waystone {
    pub id: i32,
    pub world: Dimension,
    pub at: BlockPos,
    pub name: String,
    pub owner: u128,
}

/// A structure somebody has been in.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub kind: String,
    pub world: Dimension,
    /// Its middle.
    pub x: i32,
    pub z: i32,
}

impl Seen {
    pub fn save(&self) -> Compound {
        Compound::new().with("kind", self.kind.as_str()).with("world", self.world.name()).with("x", self.x).with("z", self.z)
    }

    pub fn load(c: &Compound) -> Option<Self> {
        Some(Self { kind: c.str("kind")?.to_owned(), world: Dimension::named(c.str("world")?)?, x: c.int("x")? as i32, z: c.int("z")? as i32 })
    }
}

pub(crate) fn save(all: &[Waystone]) -> Compound {
    let one = |s: &Waystone| Nbt::from(Compound::new().with("id", s.id).with("world", s.world.name()).with("at", s.at.save()).with("name", s.name.as_str()).with("owner", crate::claims::uuid(s.owner)));
    Compound::new().with("waystones", all.iter().map(one).collect::<Vec<_>>())
}

pub(crate) fn load(c: &Compound) -> Vec<Waystone> {
    let one = |n: &Nbt| {
        let c = n.as_compound()?;
        let mut at = BlockPos::default();
        at.load(c.get("at")?);
        Some(Waystone { id: c.int("id")? as i32, world: Dimension::named(c.str("world")?)?, at, name: c.str("name")?.to_owned(), owner: crate::claims::read_uuid(c.get("owner")?)? })
    };
    c.list("waystones").iter().filter_map(one).collect()
}

fn text(t: &str) -> Compound {
    Compound::new().with("text", t)
}

fn button(t: &str, id: &str) -> Nbt {
    Compound::new().with("label", text(t)).with("width", 200).with("action", Compound::new().with("type", "minecraft:dynamic/custom").with("id", id)).into()
}

fn dialog(title: &str, body: &str, inputs: Vec<Nbt>, actions: Vec<Nbt>) -> Writer {
    let mut form = Compound::new()
        .with("type", "minecraft:multi_action")
        .with("title", text(title))
        .with("body", vec![Nbt::from(Compound::new().with("type", "minecraft:plain_message").with("contents", text(body).with("color", "gray")).with("width", 300))])
        .with("columns", 1)
        .with("actions", actions)
        .with("exit_action", Compound::new().with("label", text("Close")));
    if !inputs.is_empty() {
        form.set("inputs", inputs);
    }
    let mut w = Writer::packet(play_out::SHOW_DIALOG);
    w.varint(0);
    Nbt::from(form).write(&mut w);
    w
}

fn ask_name(now: &str) -> Writer {
    let input = Compound::new().with("type", "minecraft:text").with("key", "name").with("label", text("Name")).with("initial", now).with("max_length", 24).with("width", 200);
    dialog("Waystone", "A lodestone with a name is a waystone. Everybody who has clicked it once can travel to it from any other.", vec![input.into()], vec![button("Save", NAME)])
}

impl Game {
    /// Somebody clicked a lodestone.
    pub(crate) fn use_waystone(&mut self, id: i32, p: BlockPos) {
        let Some(who) = self.guests.get(&id).map(|g| g.who) else { return };
        let home = self.home(id);
        let (world, foreign) = (home.env.dimension, home.protected(p, who));
        if !home.loaded(p) || !home.get(p).is(block::LODESTONE) {
            return;
        }
        let Some(s) = self.waystones.iter().find(|s| s.world == world && s.at == p).cloned() else {
            if foreign {
                return self.hint(id, "Only the owner of this land can make this a waystone", "red");
            }
            self.naming.insert(id, p);
            self.send_to(id, &[ask_name("")]);
            return;
        };
        let me = self.person(who);
        let first = !me.stones.contains(&s.id);
        if first {
            me.stones.push(s.id);
        }
        let known = me.stones.clone();
        let far = |o: &Waystone| if o.world == world { format!("{:.0} m", dist2(o.at.center(), p.center()).sqrt()) } else { crate::log::place(o.world).to_string() };
        let mut to: Vec<&Waystone> = self.waystones.iter().filter(|o| known.contains(&o.id) && o.id != s.id).collect();
        to.sort_by_key(|o| (o.world != world, o.name.to_lowercase()));
        let mut l: Vec<Nbt> = to.iter().map(|o| button(&format!("{}  ({})", o.name, far(o)), &format!("{GO}{}", o.id))).collect();
        let body = match (first, l.is_empty()) {
            (_, true) => "You know this waystone now. Find or build another one, then you can travel between them.",
            (true, _) => "You know this waystone now. Where to?",
            _ => "Where to?",
        };
        let operator = self.home(id).entities.player(id).is_some_and(|p| p.operator);
        if s.owner == who || operator {
            self.naming.insert(id, p);
            l.push(button("Change the name", RENAME));
        }
        if l.is_empty() {
            return self.hint(id, body, "green");
        }
        self.send_to(id, &[dialog(&s.name, body, Vec::new(), l)]);
    }

    fn hint(&mut self, id: i32, t: &str, colour: &str) {
        if let Some(p) = self.home(id).entities.player(id) {
            p.hint(text(t).with("color", colour).into());
        }
    }

    /// A button of these dialogs.
    pub(crate) fn hear_waystone(&mut self, id: i32, what: &str, form: Option<&Compound>) {
        let done = if let Some(n) = what.strip_prefix(GO).and_then(|n| n.parse().ok()) {
            self.go_to_waystone(id, n)
        } else if what == RENAME {
            let world = self.home(id).env.dimension;
            let now = self.naming.get(&id).and_then(|p| self.waystones.iter().find(|s| s.world == world && s.at == *p)).map_or(String::new(), |s| s.name.clone());
            self.send_to(id, &[ask_name(&now)]);
            return;
        } else if what == NAME {
            self.name_waystone(id, form.and_then(|f| f.str("name")).unwrap_or_default())
        } else {
            return;
        };
        match done {
            Ok(t) if t.is_empty() => {}
            Ok(t) => self.hint(id, &t, "green"),
            Err(t) => self.hint(id, &t, "red"),
        }
    }

    fn name_waystone(&mut self, id: i32, name: &str) -> Result<String, String> {
        if !self.config.settings.waystones {
            return Err("Waystones are switched off on this server".into());
        }
        let p = self.naming.remove(&id).ok_or("Click the lodestone again")?;
        let who = self.guests.get(&id).map(|g| g.who).ok_or("You are not here")?;
        let name = name.trim();
        if !crate::claims::good_name(name, 24) {
            return Err("A name has 1 to 24 characters".into());
        }
        let home = self.home(id);
        let world = home.env.dimension;
        let near = home.entities.get(id).is_some_and(|e| e.reaches(p, 3.0));
        if !near || !home.loaded(p) || !home.get(p).is(block::LODESTONE) || home.protected(p, who) {
            return Err("Click the lodestone again".into());
        }
        let operator = home.entities.player(id).is_some_and(|p| p.operator);
        if self.waystones.iter().any(|s| s.name.eq_ignore_ascii_case(name) && (s.world, s.at) != (world, p)) {
            return Err(format!("There is a waystone named {name} already"));
        }
        if let Some(s) = self.waystones.iter_mut().find(|s| s.world == world && s.at == p) {
            if s.owner != who && !operator {
                return Err("This waystone belongs to somebody else".into());
            }
            s.name = name.into();
            return Ok(format!("This is {name} now"));
        }
        let n = self.waystones.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        self.waystones.push(Waystone { id: n, world, at: p, name: name.into(), owner: who });
        self.person(who).stones.push(n);
        crate::say!("New waystone: {name} ({} {} {} in {})", p.x, p.y, p.z, crate::log::place(world));
        Ok(format!("{name} is a waystone now"))
    }

    /// From one waystone to another one that the player knows.
    pub(crate) fn go_to_waystone(&mut self, id: i32, n: i32) -> Result<String, String> {
        if !self.config.settings.waystones {
            return Err("Waystones are switched off on this server".into());
        }
        let who = self.guests.get(&id).map(|g| g.who).ok_or("You are not here")?;
        let e = self.entity(id).ok_or("You are not here")?;
        let (pos, world) = (e.pos, self.islands().find(|w| w.entities.has(id)).map(|w| w.env.dimension));
        let knows = self.person(who).stones.clone();
        let to = self.waystones.iter().find(|s| s.id == n && knows.contains(&n)).cloned().ok_or("You do not know this waystone")?;
        if !self.waystones.iter().any(|s| Some(s.world) == world && s.id != n && knows.contains(&s.id) && dist2(s.at.center(), pos) <= NEAR * NEAR) {
            return Err("Stand next to a waystone you know to travel to another one".into());
        }
        let c = to.at.center();
        let spot = crate::people::Spot { world: to.world, at: [c[0], to.at.y as f64 + 1.0, c[2]], yaw: 0.0, pitch: 0.0 };
        self.set_out(id, Goal::Spot(spot), to.name)
    }

    /// Once a second: forgets waystones that somebody has broken, and remembers the structures players are in.
    pub(crate) fn tend_places(&mut self) {
        let mut gone = Vec::new();
        for s in std::mem::take(&mut self.waystones) {
            let there = self.home_of(s.world, s.at.chunk()).is_none_or(|w| !w.loaded(s.at) || w.get(s.at).is(block::LODESTONE));
            if there { self.waystones.push(s) } else { gone.push(s.id) }
        }
        if !gone.is_empty() {
            self.people.values_mut().for_each(|p| p.stones.retain(|s| !gone.contains(s)));
        }
        if !self.config.settings.structures || self.world.env.game_time % 40 != 0 {
            return;
        }
        let mut new = Vec::new();
        for w in self.islands() {
            let Some(all) = &w.structures else { continue };
            for e in w.entities.players.iter().filter_map(|i| w.entities.get(*i)).filter(|e| !e.is_spectator()) {
                let p = e.block();
                let Some(c) = w.chunks.get(&p.chunk()) else { continue };
                for s in c.near.iter().filter(|s| s.has_piece_at(p)) {
                    let name = all.all[s.kind].name.as_str();
                    if name != "nether_fossil" {
                        let (x, z) = ((s.area.low[0] + s.area.high[0]) / 2, (s.area.low[2] + s.area.high[2]) / 2);
                        new.push((e.uuid, Seen { kind: name.to_owned(), world: w.env.dimension, x, z }));
                    }
                }
            }
        }
        for (who, s) in new {
            let all = &mut self.person(who).seen;
            if !all.contains(&s) {
                all.push(s);
                if all.len() > MOST_SEEN {
                    all.remove(0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waystones_survive_a_file() {
        let l = vec![Waystone { id: 4, world: Dimension::End, at: BlockPos::new(-5, 70, 1_000_000), name: "Hill top".into(), owner: u128::MAX - 9 }];
        assert_eq!(load(&save(&l)), l);
        let s = Seen { kind: "village_plains".into(), world: Dimension::Overworld, x: -30, z: 7 };
        assert_eq!(Seen::load(&s.save()), Some(s));
    }
}
