//! Items as plugins see them: everything about them in Mojang's words, where a saved item keeps some of it as bytes.

use crate::item::{Stack, Value};
use crate::pos::{BlockPos, PosExt};
use vs_data::ids::{ATTRIBUTE_NAMES, COMPONENT_NAMES, component as c};
use vs_data::data;
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Writer};

const SHAPES: [&str; 5] = ["small_ball", "large_ball", "star", "creeper", "burst"];
const GROUPS: [&str; 11] = ["any", "mainhand", "offhand", "hand", "feet", "legs", "chest", "head", "armor", "body", "saddle"];
const SUMS: [&str; 3] = ["add_value", "add_multiplied_base", "add_multiplied_total"];

fn full(n: &str) -> String {
    crate::packs::full(n)
}

fn named(of: &str, i: i32) -> Option<Nbt> {
    Some(full(data().entries(of).get(i as usize)?).into())
}

fn number(of: &str, n: &str) -> Option<i32> {
    data().entry(of, n.trim_start_matches("minecraft:")).map(i32::from)
}

fn some<T>(r: &mut Reader, f: impl FnOnce(&mut Reader) -> Option<T>) -> Option<Option<T>> {
    Some(if r.bool().ok()? { Some(f(r)?) } else { None })
}

fn many<T>(r: &mut Reader, f: impl Fn(&mut Reader) -> Option<T>) -> Option<Vec<T>> {
    (0..r.count(4096).ok()?).map(|_| f(r)).collect()
}

fn effect(r: &mut Reader, kind: bool) -> Option<Compound> {
    let mut e = Compound::new();
    if kind {
        e.set("id", named("mob_effect", r.varint().ok()?)?);
    }
    e.set("amplifier", r.varint().ok()?);
    e.set("duration", r.varint().ok()?);
    for k in ["ambient", "show_particles", "show_icon"] {
        e.set(k, r.bool().ok()?);
    }
    // One that comes back after this one is over.
    some(r, |r| effect(r, false))?;
    Some(e)
}

fn properties(r: &mut Reader) -> Option<Nbt> {
    let all = many(r, |r| {
        let mut p = Compound::new().with("name", r.str(32767).ok()?).with("value", r.str(32767).ok()?);
        if let Some(s) = some(r, |r| Some(r.str(32767).ok()?.to_owned()))? {
            p.set("signature", s);
        }
        Some(Nbt::from(p))
    })?;
    Some(all.into())
}

fn star(r: &mut Reader) -> Option<Nbt> {
    let shape = *SHAPES.get(r.varint().ok()? as usize)?;
    let mut s = Compound::new().with("shape", shape);
    for k in ["colors", "fade_colors"] {
        s.set(k, many(r, |r| r.i32().ok())?);
    }
    for k in ["has_trail", "has_twinkle"] {
        s.set(k, r.bool().ok()?);
    }
    Some(s.into())
}

/// How a component is laid out, for those whose bytes follow what is written about them.
enum Is {
    Bool,
    Int,
    Float,
    Id,
    /// One of these words, by its number.
    Word(&'static [&'static str]),
    /// An entry of a list that both sides know, or else described right there.
    Entry(&'static str),
    /// The number of an entry.
    Plain(&'static str),
    /// The number of an entry, and then what else is known about such a thing.
    Typed(&'static str),
    /// Words by other words.
    Words,
    Pos,
    /// The number of an entry, plus one, in a list that has no others.
    Only(&'static str),
    /// A tag or some entries.
    Some(&'static str),
    Many(&'static Is),
    Of(&'static [(&'static str, How, Is)]),
    Effect,
    Consumed,
}

enum How {
    Must,
    /// A sign in front says whether it is there.
    May,
    Else(f64),
}
use How::*;

const SLOTS: [&str; 8] = ["mainhand", "feet", "legs", "chest", "head", "offhand", "body", "saddle"];
const USES: [&str; 12] = ["none", "eat", "drink", "block", "bow", "trident", "crossbow", "spyglass", "toot_horn", "brush", "bundle", "spear"];
const CONSUMED: [(&str, Is); 5] = [
    ("apply_effects", Is::Of(&[("effects", Must, Is::Many(&Is::Effect)), ("probability", Else(1.0), Is::Float)])),
    ("remove_effects", Is::Of(&[("effects", Must, Is::Some("mob_effect"))])),
    ("clear_all_effects", Is::Of(&[])),
    ("teleport_randomly", Is::Of(&[("diameter", Else(16.0), Is::Float), ("directional_particles", Else(1.0), Is::Bool)])),
    ("play_sound", Is::Of(&[("sound", Must, Is::Entry("sound_event"))])),
];

fn layout(id: u8) -> Option<&'static Is> {
    Some(match id {
        c::FOOD => &Is::Of(&[("nutrition", Must, Is::Int), ("saturation", Must, Is::Float), ("can_always_eat", Else(0.0), Is::Bool)]),
        c::CONSUMABLE => &Is::Of(&[
            ("consume_seconds", Else(1.6), Is::Float),
            ("animation", Else(1.0), Is::Word(&USES)),
            ("sound", May, Is::Entry("sound_event")),
            ("has_consume_particles", Else(1.0), Is::Bool),
            ("on_consume_effects", Else(0.0), Is::Many(&Is::Consumed)),
        ]),
        c::DEATH_PROTECTION => &Is::Of(&[("death_effects", Else(0.0), Is::Many(&Is::Consumed))]),
        c::USE_COOLDOWN => &Is::Of(&[("seconds", Must, Is::Float), ("cooldown_group", May, Is::Id)]),
        c::USE_EFFECTS => &Is::Of(&[("can_sprint", Else(0.0), Is::Bool), ("interact_vibrations", Else(1.0), Is::Bool), ("speed_multiplier", Else(0.2), Is::Float)]),
        c::DAMAGE_RESISTANT => &Is::Of(&[("types", Must, Is::Some("damage_type"))]),
        c::TOOL => &Is::Of(&[
            ("rules", Must, Is::Many(&Is::Of(&[("blocks", Must, Is::Some("block")), ("speed", May, Is::Float), ("correct_for_drops", May, Is::Bool)]))),
            ("default_mining_speed", Else(1.0), Is::Float),
            ("damage_per_block", Else(1.0), Is::Int),
            ("can_destroy_blocks_in_creative", Else(1.0), Is::Bool),
        ]),
        c::WEAPON => &Is::Of(&[("item_damage_per_attack", Else(1.0), Is::Int), ("disable_blocking_for_seconds", Else(0.0), Is::Float)]),
        c::ENCHANTABLE => &Is::Of(&[("value", Must, Is::Int)]),
        c::REPAIRABLE => &Is::Of(&[("items", Must, Is::Some("item"))]),
        c::EQUIPPABLE => &Is::Of(&[
            ("slot", Must, Is::Word(&SLOTS)),
            ("equip_sound", May, Is::Entry("sound_event")),
            ("asset_id", May, Is::Id),
            ("camera_overlay", May, Is::Id),
            ("allowed_entities", May, Is::Some("entity_type")),
            ("dispensable", Else(1.0), Is::Bool),
            ("swappable", Else(1.0), Is::Bool),
            ("damage_on_hurt", Else(1.0), Is::Bool),
            ("equip_on_interact", Else(0.0), Is::Bool),
            ("can_be_sheared", Else(0.0), Is::Bool),
            ("shearing_sound", May, Is::Entry("sound_event")),
        ]),
        c::LODESTONE_TRACKER => &Is::Of(&[("target", May, Is::Of(&[("dimension", Must, Is::Id), ("pos", Must, Is::Pos)])), ("tracked", Else(1.0), Is::Bool)]),
        c::BLOCK_ENTITY_DATA => &Is::Typed("block_entity_type"),
        c::ENTITY_DATA => &Is::Typed("entity_type"),
        c::BLOCK_STATE => &Is::Words,
        c::SUSPICIOUS_STEW_EFFECTS => &Is::Many(&Is::Of(&[("id", Must, Is::Plain("mob_effect")), ("duration", Else(160.0), Is::Int)])),
        c::INSTRUMENT => &Is::Only("instrument"),
        c::JUKEBOX_PLAYABLE => &Is::Only("jukebox_song"),
        c::NOTE_BLOCK_SOUND => &Is::Id,
        c::BREAK_SOUND => &Is::Entry("sound_event"),
        c::MINIMUM_ATTACK_CHARGE => &Is::Float,
        _ => return None,
    })
}

fn any_name(of: &str, i: i32) -> Option<Nbt> {
    let i = usize::try_from(i).ok()?;
    let n = match of {
        "item" => &data().items.get(i)?.name,
        "block" => &data().blocks.get(i)?.name,
        "entity_type" => &data().entities.get(i)?.name,
        _ => return named(of, i as i32),
    };
    Some(full(n).into())
}

fn any_number(of: &str, n: &str) -> Option<i32> {
    let short = n.trim_start_matches("minecraft:");
    match of {
        "item" => data().item_id(short).map(i32::from),
        "block" => data().block_id(short).map(i32::from),
        "entity_type" => data().entities.iter().position(|e| e.name == short).map(|i| i as i32),
        _ => number(of, short),
    }
}

impl Is {
    fn read(&self, r: &mut Reader) -> Option<Nbt> {
        Some(match self {
            Is::Bool => r.bool().ok()?.into(),
            Is::Int => r.varint().ok()?.into(),
            Is::Float => Nbt::Float(r.f32().ok()?),
            Is::Id => r.str(32767).ok()?.into(),
            Is::Word(l) => (*l.get(r.varint().ok()? as usize)?).into(),
            Is::Entry(of) => match r.varint().ok()? {
                0 => {
                    let mut o = Compound::new().with("sound_id", r.str(32767).ok()?);
                    some(r, |r| r.f32().ok())?.into_iter().for_each(|f| o.set("range", Nbt::Float(f)));
                    o.into()
                }
                n => any_name(of, n - 1)?,
            },
            Is::Only(of) => any_name(of, r.varint().ok()? - 1)?,
            Is::Plain(of) => any_name(of, r.varint().ok()?)?,
            Is::Typed(of) => {
                let mut o = Compound::new().with("id", any_name(of, r.varint().ok()?)?);
                let Ok(Some(Nbt::Compound(rest))) = Nbt::read(r) else { return None };
                rest.entries().for_each(|(k, v)| o.set(k, v.clone()));
                o.into()
            }
            Is::Words => {
                let mut o = Compound::new();
                for _ in 0..r.count(4096).ok()? {
                    let k = r.str(32767).ok()?.to_owned();
                    o.set(&k, r.str(32767).ok()?);
                }
                o.into()
            }
            Is::Pos => {
                let n = r.i64().ok()?;
                Nbt::IntArray(vec![(n >> 38) as i32, (n << 52 >> 52) as i32, (n << 26 >> 38) as i32])
            }
            Is::Some(of) => match r.varint().ok()? {
                0 => format!("#{}", r.str(32767).ok()?).into(),
                n if n <= 65536 => (1..n).map(|_| any_name(of, r.varint().ok()?)).collect::<Option<Vec<_>>>()?.into(),
                _ => return None,
            },
            Is::Many(of) => many(r, |r| of.read(r))?.into(),
            Is::Of(l) => {
                let mut o = Compound::new();
                for (k, how, is) in *l {
                    let v = if matches!(how, May) { some(r, |r| is.read(r))? } else { Some(is.read(r)?) };
                    v.into_iter().for_each(|v| o.set(k, v));
                }
                o.into()
            }
            Is::Effect => effect(r, true)?.into(),
            Is::Consumed => {
                let (name, is) = CONSUMED.get(r.varint().ok()? as usize)?;
                let Nbt::Compound(rest) = is.read(r)? else { return None };
                let mut o = Compound::new().with("type", full(name));
                rest.entries().for_each(|(k, v)| o.set(k, v.clone()));
                o.into()
            }
        })
    }

    fn write(&self, w: &mut Writer, v: &Nbt) -> Option<()> {
        match self {
            Is::Bool => _ = w.bool(v.as_int()? != 0),
            Is::Int => _ = w.varint(v.as_int()? as i32),
            Is::Float => _ = w.f32(v.as_float()? as f32),
            Is::Id => {
                let n = v.as_str()?;
                w.str(&if n.contains(':') { n.to_owned() } else { full(n) });
            }
            Is::Word(l) => _ = w.varint(l.iter().position(|n| Some(*n) == v.as_str())? as i32),
            Is::Entry(of) => match v {
                Nbt::Compound(o) => {
                    let range = o.float("range");
                    w.varint(0).str(o.str("sound_id")?).bool(range.is_some());
                    range.into_iter().for_each(|f| _ = w.f32(f as f32));
                }
                _ => _ = w.varint(any_number(of, v.as_str()?)? + 1),
            },
            Is::Only(of) => _ = w.varint(any_number(of, v.as_str()?)? + 1),
            Is::Plain(of) => _ = w.varint(any_number(of, v.as_str()?)?),
            Is::Typed(of) => {
                let mut o = v.as_compound()?.clone();
                w.varint(any_number(of, o.str("id")?)?);
                o.remove("id");
                Nbt::from(o).write(w);
            }
            Is::Words => {
                let all: Vec<_> = v.as_compound()?.entries().filter_map(|(k, v)| Some((k, v.as_str()?))).collect();
                w.varint(all.len() as i32);
                all.iter().for_each(|(k, v)| _ = w.str(k).str(v));
            }
            Is::Pos => {
                let Nbt::IntArray(p) = v else { return None };
                let [x, y, z] = p[..] else { return None };
                w.i64(BlockPos::new(x, y, z).pack());
            }
            Is::Some(of) => match v {
                Nbt::String(s) if s.starts_with('#') => {
                    let n = &s[1..];
                    w.varint(0).str(&if n.contains(':') { n.to_owned() } else { full(n) });
                }
                Nbt::String(s) => _ = w.varint(2).varint(any_number(of, s)?),
                Nbt::List(l) => {
                    let l = l.iter().map(|n| any_number(of, n.as_str()?)).collect::<Option<Vec<_>>>()?;
                    w.varint(l.len() as i32 + 1);
                    l.iter().for_each(|n| _ = w.varint(*n));
                }
                _ => return None,
            },
            Is::Many(of) => {
                let Nbt::List(l) = v else { return None };
                w.varint(l.len() as i32);
                l.iter().try_for_each(|v| of.write(w, v))?;
            }
            Is::Of(l) => {
                let o = v.as_compound()?;
                for (k, how, is) in *l {
                    match (o.get(k), how) {
                        (Some(v), How::May) => is.write(w.bool(true), v)?,
                        (None, How::May) => _ = w.bool(false),
                        (Some(v), _) => is.write(w, v)?,
                        (None, How::Else(n)) => _ = if matches!(is, Is::Float) { w.f32(*n as f32) } else { w.varint(*n as i32) },
                        (None, How::Must) => return None,
                    }
                }
            }
            Is::Effect => write_effect(w, v.as_compound()?)?,
            Is::Consumed => {
                let name = v.as_compound()?.str("type")?.trim_start_matches("minecraft:");
                let i = CONSUMED.iter().position(|(n, _)| *n == name)?;
                CONSUMED[i].1.write(w.varint(i as i32), v)?;
            }
        }
        Some(())
    }
}

/// What the bytes of a component say.
fn read(id: u8, raw: &[u8]) -> Option<Nbt> {
    let r = &mut Reader::new(raw);
    if let Some(is) = layout(id) {
        return is.read(r);
    }
    let text = |r: &mut Reader| Nbt::read(r).ok().flatten();
    let page = |r: &mut Reader| {
        let t = text(r)?;
        some(r, text)?;
        Some(t)
    };
    Some(match id {
        c::UNBREAKABLE | c::GLIDER => Compound::new().into(),
        c::ENCHANTMENT_GLINT_OVERRIDE => r.bool().ok()?.into(),
        c::OMINOUS_BOTTLE_AMPLIFIER | c::MAX_STACK_SIZE | c::MAX_DAMAGE => r.varint().ok()?.into(),
        c::DYED_COLOR => r.i32().ok()?.into(),
        c::BASE_COLOR => (*crate::menu::COLOURS.get(r.varint().ok()? as usize)?).into(),
        c::RARITY => (*["common", "uncommon", "rare", "epic"].get(r.varint().ok()? as usize)?).into(),
        c::ITEM_MODEL | c::TOOLTIP_STYLE => r.str(32767).ok()?.into(),
        c::LORE => many(r, text)?.into(),
        c::CUSTOM_DATA | c::BUCKET_ENTITY_DATA => text(r)?,
        c::CUSTOM_MODEL_DATA => {
            let mut o = Compound::new().with("floats", many(r, |r| Some(Nbt::Float(r.f32().ok()?)))?);
            o.set("flags", many(r, |r| Some(Nbt::from(r.bool().ok()?)))?);
            o.set("strings", many(r, |r| Some(Nbt::from(r.str(32767).ok()?)))?);
            o.set("colors", many(r, |r| Some(Nbt::Int(r.i32().ok()?)))?);
            o.0.retain(|(_, v)| !matches!(v, Nbt::List(l) if l.is_empty()));
            o.into()
        }
        c::TOOLTIP_DISPLAY => {
            let o = Compound::new().with("split_lines", r.bool().ok()?).with("hide_tooltip", r.bool().ok()?);
            o.with("hidden_components", many(r, |r| Some(Nbt::from(full(COMPONENT_NAMES.get(r.varint().ok()? as usize)?))))?).into()
        }
        c::PROFILE => {
            let mut o = Compound::new();
            let whole = r.bool().ok()?;
            let id = |r: &mut Reader| Some(crate::save::Save::save(&r.uuid().ok()?));
            let name = |r: &mut Reader| Some(Nbt::from(r.str(64).ok()?));
            let (n, i) = if whole {
                let i = id(r)?;
                (Some(name(r)?), Some(i))
            } else {
                (some(r, name)?, some(r, id)?)
            };
            n.into_iter().for_each(|n| o.set("name", n));
            i.into_iter().for_each(|i| o.set("id", i));
            o.set("properties", properties(r)?);
            // A look of its own is left as it is.
            if (0..4).any(|_| r.bool() != Ok(false)) {
                return None;
            }
            o.into()
        }
        c::POTION_CONTENTS => {
            let mut o = Compound::new();
            some(r, |r| named("potion", r.varint().ok()?))?.into_iter().for_each(|p| o.set("potion", p));
            some(r, |r| r.i32().ok())?.into_iter().for_each(|p| o.set("custom_color", p));
            o.set("custom_effects", many(r, |r| Some(Nbt::from(effect(r, true)?)))?);
            some(r, |r| Some(r.str(32767).ok()?.to_owned()))?.into_iter().for_each(|p| o.set("custom_name", p));
            o.into()
        }
        c::ATTRIBUTE_MODIFIERS => many(r, |r| {
            let mut o = Compound::new().with("type", full(ATTRIBUTE_NAMES.get(r.varint().ok()? as usize)?));
            o.set("id", r.str(32767).ok()?);
            o.set("amount", r.f64().ok()?);
            o.set("operation", *SUMS.get(r.varint().ok()? as usize)?);
            o.set("slot", *GROUPS.get(r.varint().ok()? as usize)?);
            match r.varint().ok()? {
                0 => {}
                1 => o.set("display", Compound::new().with("type", "hidden")),
                _ => o.set("display", Compound::new().with("type", "override").with("value", text(r)?)),
            }
            Some(Nbt::from(o))
        })?
        .into(),
        c::BANNER_PATTERNS => many(r, |r| {
            let p = named("banner_pattern", r.varint().ok()? - 1)?;
            Some(Nbt::from(Compound::new().with("pattern", p).with("color", *crate::menu::COLOURS.get(r.varint().ok()? as usize)?)))
        })?
        .into(),
        c::FIREWORK_EXPLOSION => star(r)?,
        c::FIREWORKS => {
            let n = r.varint().ok()?;
            Compound::new().with("flight_duration", n).with("explosions", many(r, star)?).into()
        }
        c::WRITABLE_BOOK_CONTENT => {
            let pages = many(r, |r| {
                let t = r.str(32767).ok()?.to_owned();
                some(r, |r| Some(_ = r.str(32767).ok()?))?;
                Some(Nbt::from(t))
            })?;
            Compound::new().with("pages", pages).into()
        }
        c::WRITTEN_BOOK_CONTENT => {
            let title = r.str(32767).ok()?.to_owned();
            some(r, |r| Some(_ = r.str(32767).ok()?))?;
            let o = Compound::new().with("title", title).with("author", r.str(32767).ok()?).with("generation", r.varint().ok()?);
            o.with("pages", many(r, page)?).with("resolved", r.bool().ok()?).into()
        }
        _ => return None,
    })
}

/// Like `Stack::nbt`, but readable.
pub fn nbt(s: &Stack) -> Compound {
    let mut all = s.nbt();
    let Some(Nbt::Compound(parts)) = all.0.iter_mut().find(|(k, _)| k == "components").map(|(_, v)| v) else { return all };
    for (id, v) in s.components() {
        let name = COMPONENT_NAMES[*id as usize];
        let new = match v {
            Value::Raw(b) => read(*id, b),
            Value::Items(l) if *id == c::CONTAINER => {
                let one = |(i, s): (usize, &Stack)| Nbt::from(Compound::new().with("slot", i as i32).with("item", nbt(s)));
                Some(l.iter().enumerate().filter(|(_, s)| !s.is_empty()).map(one).collect::<Vec<_>>().into())
            }
            Value::Items(l) => Some(l.iter().map(|s| Nbt::from(nbt(s))).collect::<Vec<_>>().into()),
            _ => None,
        };
        if let Some(new) = new
            && let Some(old) = parts.0.iter_mut().find(|(k, _)| k.rsplit(':').next() == Some(name))
        {
            *old = (full(name), new);
        }
    }
    all
}

fn write_effect(w: &mut Writer, e: &Compound) -> Option<()> {
    let on = |k: &str, or: bool| e.int(k).map_or(or, |v| v != 0);
    w.varint(number("mob_effect", e.str("id")?)?).varint(e.int("amplifier").unwrap_or(0) as i32).varint(e.int("duration").unwrap_or(0) as i32);
    let seen = on("show_particles", true);
    w.bool(on("ambient", false)).bool(seen).bool(on("show_icon", seen)).bool(false);
    Some(())
}

/// A component as it would come back from an item that has it: what was left out is filled in, and numbers have their kind.
pub fn settled(name: &str, v: Nbt) -> Nbt {
    let name = full(name);
    let s = Stack::read_nbt(&Compound::new().with("id", "minecraft:stone").with("count", 1).with("components", Compound::new().with(&name, v.clone())));
    nbt(&s).compound("components").and_then(|c| c.get(&name).cloned()).unwrap_or(v)
}

/// Leaves out of an item's components what Mojang's game does not write because it goes without saying, and words the rest
/// the same way.
pub fn lean(parts: &mut Compound) {
    parts.0.iter_mut().for_each(|(k, v)| lean_one(k.trim_start_matches("minecraft:"), v));
}

/// Takes away what has the value it would have anyway.
fn without(v: &mut Nbt, usual: &[(&str, f64)]) {
    if let Nbt::Compound(c) = v {
        c.0.retain(|(k, v)| match v {
            Nbt::List(l) if l.is_empty() => k == "rules" || k == "effects",
            Nbt::IntArray(l) if l.is_empty() => false,
            v => !usual.iter().any(|(u, n)| u == k && v.as_float().or(v.as_int().map(|i| i as f64)).is_some_and(|v| (v - n).abs() < 1e-6)),
        });
    }
}

fn lean_one(name: &str, v: &mut Nbt) {
    fn each(v: Option<&mut Nbt>, f: impl FnMut(&mut Nbt)) {
        if let Some(Nbt::List(l)) = v {
            l.iter_mut().for_each(f);
        }
    }
    fn at<'n>(v: &'n mut Nbt, k: &str) -> Option<&'n mut Nbt> {
        let Nbt::Compound(c) = v else { return None };
        c.0.iter_mut().find(|e| e.0 == k).map(|e| &mut e.1)
    }
    let single = |v: Option<&mut Nbt>| {
        if let Some(v) = v
            && let Nbt::List(l) = &mut *v
            && l.len() == 1
        {
            *v = l.remove(0);
        }
    };
    let effect = |v: &mut Nbt| without(v, &[("ambient", 0.0), ("amplifier", 0.0), ("duration", 0.0), ("show_particles", 1.0)]);
    let raw = |v: &mut Nbt| *v = Compound::new().with("raw", std::mem::replace(v, Nbt::Byte(0))).into();
    let star = |v: &mut Nbt| {
        without(v, &[("has_trail", 0.0), ("has_twinkle", 0.0)]);
        for k in ["colors", "fade_colors"] {
            if let Some(v) = at(v, k)
                && let Nbt::IntArray(l) = &*v
            {
                *v = l.iter().map(|n| Nbt::Int(*n)).collect::<Vec<_>>().into();
            }
        }
    };
    let word = |v: &mut Nbt, k: &str, usual: &str| {
        if let Nbt::Compound(c) = v
            && c.str(k) == Some(usual)
        {
            c.remove(k);
        }
    };
    // Items inside of items are written without a count of one.
    let inner = |v: &mut Nbt| {
        without(v, &[("count", 1.0)]);
        if let Some(Nbt::Compound(c)) = at(v, "components") {
            lean(c);
        }
    };
    match name {
        "tooltip_display" => without(v, &[("hide_tooltip", 0.0), ("split_lines", 1.0)]),
        "potion_contents" => {
            without(v, &[]);
            each(at(v, "custom_effects"), effect);
        }
        "fireworks" => {
            without(v, &[("flight_duration", 0.0)]);
            if let Some(n) = at(v, "flight_duration") {
                *n = Nbt::Byte(n.as_int().unwrap_or(0) as i8);
            }
            each(at(v, "explosions"), star);
        }
        "firework_explosion" => star(v),
        "profile" => without(v, &[]),
        "attribute_modifiers" => each(Some(v), |v| word(v, "slot", "any")),
        "food" => without(v, &[("can_always_eat", 0.0)]),
        "consumable" | "death_protection" => {
            without(v, &[("consume_seconds", 1.6), ("has_consume_particles", 1.0)]);
            word(v, "animation", "eat");
            word(v, "sound", "minecraft:entity.generic.eat");
            each(at(v, if name == "consumable" { "on_consume_effects" } else { "death_effects" }), |v| {
                without(v, &[("probability", 1.0), ("diameter", 16.0), ("directional_particles", 1.0)]);
                if let Some(e) = at(v, "effects") {
                    match e {
                        Nbt::List(l) if matches!(l.first(), Some(Nbt::Compound(_))) => l.iter_mut().for_each(effect),
                        e => single(Some(e)),
                    }
                }
            });
        }
        "equippable" => {
            without(v, &[("can_be_sheared", 0.0), ("damage_on_hurt", 1.0), ("dispensable", 1.0), ("equip_on_interact", 0.0), ("swappable", 1.0)]);
            word(v, "equip_sound", "minecraft:item.armor.equip_generic");
            word(v, "shearing_sound", "minecraft:item.shears.snip");
            single(at(v, "allowed_entities"));
        }
        "use_effects" => without(v, &[("can_sprint", 0.0), ("interact_vibrations", 1.0), ("speed_multiplier", 0.2)]),
        "tool" => {
            without(v, &[("can_destroy_blocks_in_creative", 1.0), ("damage_per_block", 1.0), ("default_mining_speed", 1.0)]);
            each(at(v, "rules"), |r| single(at(r, "blocks")));
        }
        "weapon" => without(v, &[("disable_blocking_for_seconds", 0.0), ("item_damage_per_attack", 1.0)]),
        "repairable" => single(at(v, "items")),
        "damage_resistant" => single(at(v, "types")),
        "suspicious_stew_effects" => each(Some(v), |v| without(v, &[("duration", 160.0)])),
        "lodestone_tracker" => without(v, &[("tracked", 1.0)]),
        "container" => each(Some(v), |v| _ = at(v, "item").map(inner)),
        "bundle_contents" | "charged_projectiles" => each(Some(v), inner),
        "use_remainder" => inner(v),
        "writable_book_content" => each(at(v, "pages"), raw),
        "written_book_content" => {
            without(v, &[("generation", 0.0), ("resolved", 0.0)]);
            _ = at(v, "title").map(raw);
            each(at(v, "pages"), raw);
        }
        _ => {}
    }
}

/// The bytes of a component, from Mojang's words for it.
pub fn write(id: u8, v: &Nbt) -> Option<Vec<u8>> {
    let mut w = Writer::new();
    if let Some(is) = layout(id) {
        return is.write(&mut w, v).map(|()| w.0);
    }
    match (id, v) {
        (c::CUSTOM_DATA | c::BUCKET_ENTITY_DATA, Nbt::Compound(_)) => v.write(&mut w),
        (c::MAX_STACK_SIZE, v) => _ = w.varint(v.as_int().filter(|n| (1..=99).contains(n))? as i32),
        (c::MAX_DAMAGE, v) => _ = w.varint(v.as_int().filter(|n| *n > 0)? as i32),
        (c::CUSTOM_MODEL_DATA, Nbt::Compound(o)) => {
            w.varint(o.list("floats").len() as i32);
            o.list("floats").iter().for_each(|f| _ = w.f32(f.as_float().unwrap_or(0.0) as f32));
            w.varint(o.list("flags").len() as i32);
            o.list("flags").iter().for_each(|f| _ = w.bool(f.as_int().unwrap_or(0) != 0));
            w.varint(o.list("strings").len() as i32);
            o.list("strings").iter().for_each(|f| _ = w.str(f.as_str().unwrap_or_default()));
            let colours: Vec<i32> = match o.get("colors") {
                Some(Nbt::IntArray(l)) => l.clone(),
                _ => o.list("colors").iter().filter_map(Nbt::as_int).map(|n| n as i32).collect(),
            };
            w.varint(colours.len() as i32);
            colours.iter().for_each(|n| _ = w.i32(*n));
        }
        (c::TOOLTIP_DISPLAY, Nbt::Compound(o)) => {
            let hidden: Vec<usize> = o.list("hidden_components").iter().filter_map(Nbt::as_str).filter_map(|n| COMPONENT_NAMES.iter().position(|c| *c == n.trim_start_matches("minecraft:"))).collect();
            w.bool(o.int("split_lines").unwrap_or(1) != 0).bool(o.int("hide_tooltip").unwrap_or(0) != 0).varint(hidden.len() as i32);
            hidden.iter().for_each(|n| _ = w.varint(*n as i32));
        }
        (c::PROFILE, Nbt::String(name)) => _ = w.bool(false).bool(true).str(name).bool(false).varint(0).u8(0).u8(0).u8(0).u8(0),
        (c::PROFILE, Nbt::Compound(o)) => {
            let id = o.get("id").map(|n| {
                let mut u = 0u128;
                crate::save::Save::load(&mut u, n);
                u
            });
            match (o.str("name"), id) {
                // With both it is all there is to know, and nobody looks it up at Mojang.
                (Some(n), Some(i)) => _ = w.bool(true).uuid(i).str(n),
                (n, i) => {
                    w.bool(false).bool(n.is_some());
                    n.into_iter().for_each(|n| _ = w.str(n));
                    w.bool(i.is_some());
                    i.into_iter().for_each(|i| _ = w.uuid(i));
                }
            }
            let l = o.list("properties");
            w.varint(l.len() as i32);
            for p in l {
                let p = p.as_compound()?;
                w.str(p.str("name")?).str(p.str("value")?).bool(p.str("signature").is_some());
                p.str("signature").into_iter().for_each(|s| _ = w.str(s));
            }
            w.u8(0).u8(0).u8(0).u8(0);
        }
        (c::POTION_CONTENTS, Nbt::Compound(o)) => {
            let p = match o.str("potion") {
                Some(p) => Some(number("potion", p)?),
                None => None,
            };
            w.bool(p.is_some());
            p.into_iter().for_each(|p| _ = w.varint(p));
            let colour = o.int("custom_color");
            w.bool(colour.is_some());
            colour.into_iter().for_each(|n| _ = w.i32(n as i32));
            let l = o.list("custom_effects");
            w.varint(l.len() as i32);
            for e in l {
                write_effect(&mut w, e.as_compound()?)?;
            }
            w.bool(o.str("custom_name").is_some());
            o.str("custom_name").into_iter().for_each(|n| _ = w.str(n));
        }
        (c::ATTRIBUTE_MODIFIERS, Nbt::List(l)) => {
            w.varint(l.len() as i32);
            for o in l {
                let o = o.as_compound()?;
                let at = |of: &[&str], k: &str, or: &str| of.iter().position(|n| *n == o.str(k).unwrap_or(or).trim_start_matches("minecraft:")).map(|n| n as i32);
                w.varint(at(&ATTRIBUTE_NAMES, "type", "")?).str(o.str("id")?).f64(o.float("amount")?);
                w.varint(at(&SUMS, "operation", "add_value")?).varint(at(&GROUPS, "slot", "any")?);
                match o.compound("display").map(|d| (d.str("type"), d.get("value"))) {
                    Some((Some("hidden" | "minecraft:hidden"), _)) => _ = w.varint(1),
                    Some((_, Some(t))) => t.write(w.varint(2)),
                    _ => _ = w.varint(0),
                }
            }
        }
        _ => return None,
    }
    Some(w.0)
}

#[test]
fn there_and_back() {
    crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
    let text = |s: &str| crate::snbt::parse(s).unwrap().0;
    for (id, t) in [
        (c::CUSTOM_DATA, "{a:{b:1b,c:\"x\"}}"),
        (c::CUSTOM_MODEL_DATA, "{floats:[1.5f],flags:[1b],strings:[\"a\"],colors:[5]}"),
        (c::TOOLTIP_DISPLAY, "{split_lines:1b,hide_tooltip:1b,hidden_components:[\"minecraft:enchantments\"]}"),
        (c::PROFILE, "{name:\"Bob\",id:[I;1,2,3,4],properties:[{name:\"textures\",value:\"abc\"}]}"),
        (c::POTION_CONTENTS, "{potion:\"minecraft:swiftness\",custom_color:255,custom_effects:[{id:\"minecraft:speed\",amplifier:1,duration:200,ambient:0b,show_particles:1b,show_icon:1b}]}"),
        (c::ATTRIBUTE_MODIFIERS, "[{type:\"minecraft:armor\",id:\"a:b\",amount:2.0d,operation:\"add_value\",slot:\"head\"}]"),
        (c::MAX_STACK_SIZE, "16"),
    ] {
        assert_eq!(read(id, &write(id, &text(t)).expect(t)), Some(text(t)), "{t}");
    }
    let s = Stack::read_nbt(text("{id:\"minecraft:diamond_sword\",count:1,components:{\"minecraft:lore\":[\"a\",{text:\"b\"}],\"minecraft:enchantments\":{\"minecraft:sharpness\":3},\"minecraft:custom_data\":{a:1}}}").as_compound().unwrap());
    assert_eq!(Stack::read_nbt(&nbt(&s)), s);
    assert!(!crate::snbt::show(&nbt(&s).into()).contains("vanillacore"));
}

/// `tools/oracle/Told.java` compares these bytes with Mojang's: cargo test -p vs-world told::for_the_oracle -- --ignored
#[test]
#[ignore]
fn for_the_oracle() {
    crate::load(std::path::Path::new("../../reference/26.4.1")).unwrap();
    let file = std::env::var("TOLD").expect("a file of components, one in each line: NAME TEXT");
    let out: Vec<String> = std::fs::read_to_string(&file).unwrap().lines().map(|l| {
        let (name, t) = l.split_once(' ').unwrap();
        let v = crate::snbt::parse(t).unwrap().0;
        let s = Stack::read_nbt(&Compound::new().with("id", "minecraft:stone").with("count", 1).with("components", Compound::new().with(&full(name), v)));
        let id = COMPONENT_NAMES.iter().position(|n| *n == name).unwrap() as u8;
        let mut w = Writer::new();
        s.write(&mut w);
        let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
        // What follows the count, the item, and how much was added and taken.
        let bytes = if s.get(id).is_some() { hex(&w.0) } else { "-".into() };
        let again = nbt(&s).compound("components").and_then(|c| c.0.first().map(|(k, v)| format!("{k} {}", crate::snbt::show(v)))).unwrap_or_default();
        format!("{name}\t{t}\t{bytes}\t{again}")
    }).collect();
    std::fs::write(file + ".out", out.join("\n")).unwrap();
}

/// What a file says, as data.
pub fn json(j: &serde_json::Value) -> Nbt {
    use serde_json::Value as Json;
    match j {
        Json::Object(o) => Compound(o.iter().map(|(k, v)| (k.clone(), json(v))).collect()).into(),
        Json::Array(a) => a.iter().map(json).collect::<Vec<_>>().into(),
        Json::String(s) => s.as_str().into(),
        Json::Bool(b) => (*b).into(),
        Json::Number(n) => match n.as_i64() {
            Some(i) => i32::try_from(i).map_or(Nbt::Long(i), Nbt::Int),
            None => n.as_f64().unwrap_or(0.0).into(),
        },
        Json::Null => Compound::new().into(),
    }
}

/// And back.
pub fn as_json(n: &Nbt) -> serde_json::Value {
    use serde_json::json;
    match n {
        Nbt::Compound(c) => c.entries().map(|(k, v)| (k.to_owned(), as_json(v))).collect::<serde_json::Map<_, _>>().into(),
        Nbt::List(l) => l.iter().map(as_json).collect::<Vec<_>>().into(),
        Nbt::String(s) => s.as_str().into(),
        Nbt::ByteArray(l) => json!(l),
        Nbt::IntArray(l) => json!(l),
        Nbt::LongArray(l) => json!(l),
        Nbt::Float(f) => json!(f),
        Nbt::Double(f) => json!(f),
        // What is written as `true` in a command is kept as a byte.
        Nbt::Byte(n @ 0..=1) => json!(*n == 1),
        n => n.as_int().into(),
    }
}
