//! `/bossbar` and `/worldborder`.

use super::{Answer, Call};
use crate::border::{Border, WIDEST};
use crate::bossbar::{Bar, COLOURS, STYLES, What};
use vs_net::Writer;

/// A name with its namespace.
pub(super) fn full_name(s: &str) -> Result<String, String> {
    let (space, name) = s.split_once(':').unwrap_or(("minecraft", s));
    let good = |t: &str, more: &str| t.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-.".contains(c) || more.contains(c));
    if name.is_empty() || !good(space, "") || !good(name, "/") {
        return Err(format!("Not a valid name: {s}"));
    }
    Ok(format!("{}:{name}", if space.is_empty() { "minecraft" } else { space }))
}

impl Call<'_> {
    pub(super) fn bar_name(&mut self) -> Result<String, String> {
        let id = full_name(self.next("name of a bossbar")?)?;
        if self.g.bars.all.contains_key(&id) { Ok(id) } else { Err(format!("No bossbar exists with the ID '{id}'")) }
    }

    fn bar(&mut self, id: &str) -> &mut Bar {
        self.g.bars.all.get_mut(id).expect("looked up before")
    }

    /// `setValue` and `setMax`.
    pub(super) fn fill_bar(&mut self, id: &str, max: bool, n: i32) {
        let Some(b) = self.g.bars.all.get_mut(id) else { return };
        let old = b.progress();
        *(if max { &mut b.max } else { &mut b.value }) = n;
        let told = b.progress() != old;
        self.g.bars.unsaved = true;
        if told {
            self.g.tell_bar(id, What::Progress);
        }
    }

    pub(super) fn bossbar(&mut self) -> Answer {
        match self.next("add, get, list, remove or set")? {
            "list" => {
                let all: Vec<String> = self.g.bars.all.values().map(Bar::title).collect();
                self.worth = all.len() as i32;
                Ok(if all.is_empty() { "There are no custom bossbars active".into() } else { format!("There are {} custom bossbar(s) active: {}", all.len(), all.join(", ")) })
            }
            "add" => {
                let id = full_name(self.next("name")?)?;
                let name = self.text_here()?;
                if self.g.bars.all.contains_key(&id) {
                    return Err(format!("A bossbar already exists with the ID '{id}'"));
                }
                let number = self.g.world.new_uuid();
                let b = Bar::new(number, name);
                let title = b.title();
                self.g.bars.all.insert(id, b);
                self.g.board.stale = true;
                self.g.bars.unsaved = true;
                self.worth = self.g.bars.all.len() as i32;
                Ok(format!("Created custom bossbar {title}"))
            }
            "remove" => {
                let id = self.bar_name()?;
                let title = self.bar(&id).title();
                self.g.set_bar_players(&id, &[]);
                self.g.bars.all.remove(&id);
                self.g.board.stale = true;
                self.g.bars.unsaved = true;
                self.worth = self.g.bars.all.len() as i32;
                Ok(format!("Removed custom bossbar {title}"))
            }
            "get" => {
                let id = self.bar_name()?;
                let what = self.next("max, players, value or visible")?;
                let b = &self.g.bars.all[&id];
                let t = b.title();
                let (worth, told) = match what {
                    "max" => (b.max, format!("Custom bossbar {t} has a maximum of {}", b.max)),
                    "value" => (b.value, format!("Custom bossbar {t} has a value of {}", b.value)),
                    "visible" => (b.visible as i32, format!("Custom bossbar {t} is currently {}", if b.visible { "visible" } else { "hidden" })),
                    "players" if b.online.is_empty() => (0, format!("Custom bossbar {t} has no players currently online")),
                    "players" => (b.online.len() as i32, format!("Custom bossbar {t} has {} player(s) currently online: {}", b.online.len(), self.titles(&b.online))),
                    s => return Err(format!("Expected max, players, value or visible: {s}")),
                };
                self.worth = worth;
                Ok(told)
            }
            "set" => {
                let id = self.bar_name()?;
                self.set_bar(&id)
            }
            s => Err(format!("Expected add, get, list, remove or set: {s}")),
        }
    }

    pub(super) fn titles(&self, who: &[i32]) -> String {
        who.iter().filter_map(|i| Some(self.g.holder(*i)?.title())).collect::<Vec<_>>().join(", ")
    }

    fn set_bar(&mut self, id: &str) -> Answer {
        let same = |what: &str| Err(format!("Nothing changed. {what}"));
        self.worth = 0;
        let what = self.next("color, max, name, players, style, value or visible")?;
        let told = match what {
            "name" => {
                let v = self.text_here()?;
                let b = self.bar(id);
                if b.name == v {
                    return same("That's already the name of this bossbar");
                }
                b.name = v;
                self.g.tell_bar(id, What::Name);
                "has been renamed".into()
            }
            "color" | "style" => {
                let colour = what == "color";
                let list: &[&str] = if colour { &COLOURS } else { &STYLES };
                let v = self.next(what)?;
                let v = list.iter().position(|c| *c == v).ok_or(format!("Expected {}: {v}", list.join(", ")))? as u8;
                let b = self.bar(id);
                let old = if colour { &mut b.colour } else { &mut b.style };
                if std::mem::replace(old, v) == v {
                    return same(&format!("That's already the {what} of this bossbar"));
                }
                self.g.tell_bar(id, What::Style);
                format!("has changed {what}")
            }
            "value" | "max" => {
                let max = what == "max";
                let n: i32 = self.number(what)?;
                if n < max as i32 {
                    return Err(format!("The {what} must not be less than {}", max as i32));
                }
                let b = self.bar(id);
                let long = if max { "maximum" } else { "value" };
                if n == if max { b.max } else { b.value } {
                    return same(&format!("That's already the {long} of this bossbar"));
                }
                self.fill_bar(id, max, n);
                self.worth = n;
                format!("has changed {long} to {n}")
            }
            "visible" => {
                let on = self.flag()?;
                let how = if on { "visible" } else { "hidden" };
                let b = self.bar(id);
                if b.visible == on {
                    return same(&format!("The bossbar is already {how}"));
                }
                b.visible = on;
                self.g.tell_bar(id, if on { What::Add } else { What::Remove });
                format!("is now {how}")
            }
            "players" => {
                let who = match self.words.pop_front() {
                    Some(s) => self.seek(s)?,
                    None => Vec::new(),
                };
                let who: Vec<(i32, u128)> = who.into_iter().filter_map(|i| Some((i, self.g.entity(i)?.player()?.profile.uuid))).collect();
                if !self.g.set_bar_players(id, &who) {
                    return same("Those players are already on the bossbar with nobody to add or remove");
                }
                self.worth = who.len() as i32;
                let who: Vec<i32> = who.into_iter().map(|w| w.0).collect();
                if who.is_empty() { "no longer has any players".into() } else { format!("now has {} player(s): {}", who.len(), self.titles(&who)) }
            }
            s => return Err(format!("Expected color, max, name, players, style, value or visible: {s}")),
        };
        Ok(format!("Custom bossbar {} {told}", self.bar(id).title()))
    }

    // ---- the world border ----

    fn border(&mut self) -> &mut Border {
        let d = self.world();
        &mut self.g.world.env.borders[d.kind().i()]
    }

    /// Tells everybody in this dimension.
    fn tell_border(&mut self, w: Writer) {
        let d = self.world();
        let who: Vec<i32> = self.g.islands().filter(|w| w.env.dimension == d).flat_map(|w| w.entities.players.iter().copied()).collect();
        self.send_all(&who, &w);
    }

    pub(super) fn worldborder(&mut self) -> Answer {
        let old = *self.border();
        let same = |what: &str| Err(format!("Nothing changed. The world border {what}"));
        let float = |s: &mut Self, what: &str| -> Result<f32, String> {
            let n: f32 = s.number(what)?;
            if n >= 0.0 { Ok(n) } else { Err(format!("The {what} must not be less than 0")) }
        };
        match self.next("add, center, damage, get, set or warning")? {
            "get" => {
                self.worth = (old.size() + 0.5).floor() as i32;
                Ok(format!("The world border is currently {:.0} block(s) wide", old.size()))
            }
            how @ ("set" | "add") => {
                let add = how == "add";
                let n: f64 = self.number("distance")?;
                if !(-WIDEST..=WIDEST).contains(&n) {
                    return Err(format!("The distance goes from -{WIDEST:.0} to {WIDEST:.0}"));
                }
                let to = if add { old.size() + n } else { n };
                let ticks = match self.words.pop_front() {
                    Some(t) => Some(super::ticks(t)?).filter(|t| *t >= 0).ok_or("The time must not be less than 0")? + if add { old.left() } else { 0 },
                    None => 0,
                };
                if to == old.size() {
                    return same("is already that size");
                }
                if to < 1.0 {
                    return Err("World border cannot be smaller than 1 block wide".into());
                }
                if to > WIDEST {
                    return Err(format!("World border cannot be bigger than {WIDEST:.1} blocks wide"));
                }
                let d = self.world();
                let told = self.g.border_changes(d, "size", vec![old.size().to_string(), to.to_string(), ticks.to_string()]).ok_or("A plugin does not want that")?;
                let (to, ticks) = (told.get(1).map_or(to, |v| v.clamp(1.0, WIDEST)), told.get(2).map_or(ticks, |v| *v as i64));
                self.border().resize(to, ticks);
                let w = self.border().told_size();
                self.tell_border(w);
                self.worth = (to - old.size()) as i32;
                let seconds = ticks as f64 / 20.0;
                Ok(match () {
                    _ if ticks <= 0 => format!("Set the world border to {to:.1} block(s) wide"),
                    _ if to > old.size() => format!("Growing the world border to {to:.1} block(s) wide over {seconds:.2} second(s)"),
                    _ => format!("Shrinking the world border to {to:.1} block(s) wide over {seconds:.2} second(s)"),
                })
            }
            "center" => {
                // Mojang reads these as smaller numbers, so far out they are not exact.
                let [x, z] = self.flat_pos()?.map(|v| v as f32 as f64);
                if [x, z] == old.center() {
                    return same("is already centered there");
                }
                if x.abs() > 2.9999984e7 || z.abs() > 2.9999984e7 {
                    return Err("World border cannot be further out than 29999984.0 blocks".into());
                }
                let (d, [a, b]) = (self.world(), old.center());
                let told = self.g.border_changes(d, "center", [a, b, x, z].map(|v| v.to_string()).to_vec()).ok_or("A plugin does not want that")?;
                let (x, z) = (told.get(2).copied().unwrap_or(x), told.get(3).copied().unwrap_or(z));
                self.border().set_center(x, z);
                let w = self.border().told_center();
                self.tell_border(w);
                self.worth = 0;
                Ok(format!("Set the center of the world border to {x:.2}, {z:.2}"))
            }
            "damage" => {
                let what = self.next("amount or buffer")?;
                let n = float(self, what)?;
                let b = self.border();
                let (now, long) = match what {
                    "amount" => (&mut b.damage, "damage is already that amount"),
                    "buffer" => (&mut b.safe, "damage buffer is already that distance"),
                    s => return Err(format!("Expected amount or buffer: {s}")),
                };
                if std::mem::replace(now, n as f64) == n as f64 {
                    return same(long);
                }
                self.worth = n as i32;
                Ok(if what == "amount" { format!("Set the world border damage to {n:.2} per block each second") } else { format!("Set the world border damage buffer to {n:.2} block(s)") })
            }
            "warning" => {
                let what = self.next("distance or time")?;
                let time = match what {
                    "time" => true,
                    "distance" => false,
                    s => return Err(format!("Expected distance or time: {s}")),
                };
                let n = if time { super::ticks(self.next("time")?)?.min(i32::MAX as i64) as i32 } else { self.number(what)? };
                if n < 0 {
                    return Err(format!("The {what} must not be less than 0"));
                }
                let b = self.border();
                if std::mem::replace(if time { &mut b.warn_time } else { &mut b.warn_blocks }, n) == n {
                    return same(if time { "warning is already that amount of time" } else { "warning is already that distance" });
                }
                let w = self.border().told_warning(time);
                self.tell_border(w);
                self.worth = n;
                Ok(if time { format!("Set the world border warning time to {:.2} second(s)", n as f64 / 20.0) } else { format!("Set the world border warning distance to {n} block(s)") })
            }
            s => Err(format!("Expected add, center, damage, get, set or warning: {s}")),
        }
    }
}

#[test]
fn names_get_their_space() {
    assert_eq!(full_name("a/b"), Ok("minecraft:a/b".into()));
    assert_eq!(full_name("x:y"), Ok("x:y".into()));
    assert!(full_name("X").is_err() && full_name("a:").is_err() && full_name("a/b:c").is_err());
}
