//! Claimed land and parties. The idea of both comes from Open Parties and Claims by Xaero.
//!
//! `Land` is what everyone reads. Islands share one copy without locks: it only changes between ticks, when the
//! game takes it back, changes it and hands it out again.

pub mod commands;
pub mod guard;
pub mod maps;
pub mod play;

use crate::pos::ChunkPos;
use vs_data::Dimension;
use rustc_hash::{FxHashMap, FxHashSet};
use vs_net::nbt::{Compound, Nbt};

/// The owner of claims that belong to the server.
pub const SERVER: u128 = 0;
/// Claims and force-loaded chunks a player may have.
pub const MOST_CLAIMS: u32 = 500;
pub const MOST_FORCED: u32 = 10;
/// How far from a player, in chunks, they may claim, and how many chunks at a time.
pub const REACH: i32 = 5;
pub const AT_ONCE: usize = 121;
pub const MOST_MEMBERS: usize = 64;
pub const MOST_ALLIES: usize = 64;
pub const MOST_INVITES: usize = 16;
pub const MOST_MARKS: usize = 100;

/// What owners may allow on their land although it is dangerous. Everything is off at first.
pub const ALLOWANCES: [&str; 5] = ["explosions", "mob_griefing", "fire_spread", "fire_damage", "raids"];
pub const EXPLOSIONS: u8 = 1;
pub const MOB_GRIEFING: u8 = 2;
pub const FIRE_SPREAD: u8 = 4;
pub const FIRE_DAMAGE: u8 = 8;
pub const RAIDS: u8 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Claim {
    pub owner: u128,
    /// Whether the chunk stays active while the owner is online.
    pub forced: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Owner {
    /// The player's name.
    pub name: String,
    /// What the land is called.
    pub title: String,
    pub colour: Option<i32>,
    pub allows: u8,
    pub chunks: u32,
    pub forced: Vec<Place>,
    /// Who may do some things there without being in the party.
    pub friends: Vec<Friend>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Friend {
    pub id: u128,
    pub name: String,
    pub trust: Trust,
}

/// What a friend may do on somebody's land. Each includes everything before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trust {
    Doors,
    Chests,
    /// Running shops in chests.
    Shops,
    Everything,
}

impl Trust {
    pub const ALL: [(Trust, &'static str); 4] = [(Trust::Doors, "doors"), (Trust::Chests, "chests"), (Trust::Shops, "shops"), (Trust::Everything, "everything")];

    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    pub fn named(s: &str) -> Option<Self> {
        Self::ALL.iter().find(|r| r.1.eq_ignore_ascii_case(s)).map(|r| r.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    Member,
    Claimer,
    Moderator,
    Admin,
}

impl Rank {
    pub const ALL: [(Rank, &'static str); 4] = [(Rank::Member, "MEMBER"), (Rank::Claimer, "CLAIMER"), (Rank::Moderator, "MODERATOR"), (Rank::Admin, "ADMIN")];

    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    pub fn named(s: &str) -> Option<Self> {
        Self::ALL.iter().find(|r| r.1.eq_ignore_ascii_case(s)).map(|r| r.0)
    }
}

#[derive(Clone, Debug)]
pub struct Member {
    pub id: u128,
    pub name: String,
    pub rank: Rank,
}

/// A place that somebody shows to their party.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub id: i32,
    pub name: String,
    pub by: u128,
    /// The name of whoever shared it, who may have left since.
    pub author: String,
    pub world: Dimension,
    pub at: [i32; 3],
    pub colour: i32,
}

#[derive(Clone, Debug)]
pub struct Party {
    pub id: u128,
    pub name: Option<String>,
    /// The owner comes first.
    pub members: Vec<Member>,
    pub invites: Vec<(u128, String)>,
    pub allies: Vec<u128>,
    pub marks: Vec<Mark>,
}

impl Party {
    pub fn owner(&self) -> &Member {
        &self.members[0]
    }

    pub fn default_name(&self) -> String {
        format!("{}'s Party", self.owner().name)
    }

    pub fn title(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.default_name())
    }

    pub fn member(&self, id: u128) -> Option<&Member> {
        self.members.iter().find(|m| m.id == id)
    }
}

/// A chunk of one of the dimensions.
pub type Place = (Dimension, ChunkPos);

/// The claims of 32 by 32 chunks: 0 for wilderness, otherwise the number of a state plus one.
type Region = Box<[u16; 1024]>;

#[derive(Clone, Debug, Default)]
pub struct Land {
    pub regions: FxHashMap<(Dimension, i32, i32), Region>,
    /// Every kind of claim there has been since the start. Clients know them by their place in the list.
    pub states: Vec<Claim>,
    pub owners: FxHashMap<u128, Owner>,
    pub parties: FxHashMap<u128, Party>,
    party_of: FxHashMap<u128, u128>,
    /// Operators who ignore all protection for now.
    pub admins: FxHashSet<u128>,
    /// Entity and account of everyone online.
    pub online: Vec<(i32, u128)>,
    /// Force-loaded chunks of owners who are online.
    pub loaded: Vec<Place>,
    /// Set while claims protect nothing, or load nothing. Both are switched in the dashboard.
    pub off: bool,
    pub idle: bool,
    /// Claimed chunks in total.
    count: u32,
    pub unsaved: bool,
}

fn place((d, c): Place) -> ((Dimension, i32, i32), usize) {
    ((d, c.x >> 5, c.z >> 5), ((c.x & 31) << 5 | c.z & 31) as usize)
}

/// Letters, digits and a few signs, as the mod accepts them.
pub fn good_name(s: &str, most: usize) -> bool {
    s.chars().count() <= most && s.chars().all(|c| c.is_alphanumeric() || "'_\"!?,-&%*:() ".contains(c))
}

impl Land {
    /// Whether nothing is claimed, so that most checks can stop at once.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    #[inline]
    pub fn state(&self, c: Place) -> Option<usize> {
        if self.count == 0 {
            return None;
        }
        let (r, i) = place(c);
        (self.regions.get(&r)?[i] as usize).checked_sub(1)
    }

    #[inline]
    pub fn at(&self, c: Place) -> Option<Claim> {
        self.state(c).map(|i| self.states[i])
    }

    /// The number of a kind of claim. It is new if it equals the number of states before.
    pub fn number(&mut self, c: Claim) -> usize {
        self.states.iter().position(|s| *s == c).unwrap_or_else(|| {
            self.states.push(c);
            self.states.len() - 1
        })
    }

    pub fn set(&mut self, c: Place, new: Option<Claim>) {
        if let Some(old) = self.at(c)
            && let Some(o) = self.owners.get_mut(&old.owner)
        {
            o.chunks -= 1;
            self.count -= 1;
            if old.forced {
                o.forced.retain(|f| *f != c);
            }
        }
        let n = match new {
            Some(n) => {
                let o = self.owners.entry(n.owner).or_default();
                o.chunks += 1;
                self.count += 1;
                if n.forced {
                    o.forced.push(c);
                }
                self.number(n) as u16 + 1
            }
            None => 0,
        };
        let (r, i) = place(c);
        let region = self.regions.entry(r).or_insert_with(|| Box::new([0; 1024]));
        region[i] = n;
        if n == 0 && region.iter().all(|v| *v == 0) {
            self.regions.remove(&r);
        }
        self.unsaved = true;
        self.refresh();
    }

    /// Notes which chunks have to stay active.
    pub fn refresh(&mut self) {
        let mut all: Vec<Place> = self.owners.iter().filter(|o| *o.0 == SERVER || self.online.iter().any(|p| p.1 == *o.0)).flat_map(|o| o.1.forced.iter().copied()).collect();
        if self.idle {
            all.clear();
        }
        all.sort_unstable_by_key(|(d, c)| (*d, c.x, c.z));
        self.loaded = all;
    }

    pub fn party_of(&self, who: u128) -> Option<&Party> {
        self.parties.get(self.party_of.get(&who)?)
    }

    pub fn party_mut(&mut self, who: u128) -> Option<&mut Party> {
        self.unsaved = true;
        self.parties.get_mut(self.party_of.get(&who)?)
    }

    /// Whether somebody may do what they like on the owner's land.
    pub fn trusts(&self, owner: u128, who: u128) -> bool {
        owner == who
            || self.admins.contains(&who)
            || !self.party_of.is_empty() && self.party_of.get(&owner).is_some_and(|p| self.party_of.get(&who) == Some(p))
            || self.trust(owner, who) == Some(Trust::Everything)
    }

    /// What the owner lets a friend do.
    pub fn trust(&self, owner: u128, who: u128) -> Option<Trust> {
        self.owners.get(&owner)?.friends.iter().find(|f| f.id == who).map(|f| f.trust)
    }

    /// Whether the chunk is claimed and the claim forbids one of the dangerous things.
    #[inline]
    pub fn forbids(&self, c: Place, what: u8) -> bool {
        !self.off && self.at(c).is_some_and(|c| self.owners.get(&c.owner).is_none_or(|o| o.allows & what == 0))
    }

    pub fn is_online(&self, who: u128) -> bool {
        self.online.iter().any(|o| o.1 == who)
    }

    /// Every claimed chunk of an owner.
    pub fn chunks_of(&self, owner: u128) -> Vec<Place> {
        let mut all = Vec::new();
        for ((d, x, z), r) in &self.regions {
            for (i, n) in r.iter().enumerate() {
                if *n != 0 && self.states[*n as usize - 1].owner == owner {
                    all.push((*d, ChunkPos::new((x << 5) + (i as i32 >> 5), (z << 5) + (i as i32 & 31))));
                }
            }
        }
        all.sort_unstable_by_key(|(d, c)| (*d, c.x, c.z));
        all
    }

    // ---- parties ----

    pub fn create_party(&mut self, id: u128, who: u128, name: String) -> bool {
        if self.party_of.contains_key(&who) {
            return false;
        }
        let owner = Member { id: who, name, rank: Rank::Admin };
        self.parties.insert(id, Party { id, name: None, members: vec![owner], invites: Vec::new(), allies: Vec::new(), marks: Vec::new() });
        self.party_of.insert(who, id);
        self.unsaved = true;
        true
    }

    /// Ends a party. Returns who was in it.
    pub fn end_party(&mut self, id: u128) -> Vec<Member> {
        let Some(p) = self.parties.remove(&id) else { return Vec::new() };
        self.party_of.retain(|_, v| *v != id);
        self.parties.values_mut().for_each(|o| o.allies.retain(|a| *a != id));
        self.unsaved = true;
        p.members
    }

    pub fn enter(&mut self, id: u128, who: u128, name: String) {
        if let Some(p) = self.parties.get_mut(&id) {
            p.invites.retain(|i| i.0 != who);
            p.members.push(Member { id: who, name, rank: Rank::Member });
            self.party_of.insert(who, id);
            self.unsaved = true;
        }
    }

    pub fn exit(&mut self, who: u128) {
        if let Some(p) = self.party_mut(who) {
            p.members.retain(|m| m.id != who);
        }
        self.party_of.remove(&who);
    }

    /// Notes the current name of a player wherever it is kept.
    pub fn meet(&mut self, who: u128, name: &str) {
        if let Some(o) = self.owners.get_mut(&who) {
            o.name = name.to_owned();
        }
        self.owners.values_mut().flat_map(|o| &mut o.friends).filter(|f| f.id == who).for_each(|f| f.name = name.to_owned());
        if let Some(m) = self.party_mut(who).and_then(|p| p.members.iter_mut().find(|m| m.id == who)) {
            m.name = name.to_owned();
        }
    }

    // ---- files ----

    pub fn save(&self) -> Compound {
        let pack = |all: &[Place], of: Dimension| {
            let here = all.iter().filter(|(d, _)| *d == of).map(|(_, c)| (c.x as i64) << 32 | c.z as u32 as i64);
            Nbt::LongArray(here.collect())
        };
        let owners: Vec<Nbt> = self
            .owners
            .iter()
            .map(|(id, o)| {
                let mut c = Compound::new().with("id", uuid(*id)).with("name", o.name.as_str()).with("title", o.title.as_str());
                c.set("allows", o.allows as i8);
                if let Some(v) = o.colour {
                    c.set("colour", v);
                }
                c.set("friends", o.friends.iter().map(|f| Compound::new().with("id", uuid(f.id)).with("name", f.name.as_str()).with("trust", f.trust.name()).into()).collect::<Vec<Nbt>>());
                let chunks = self.chunks_of(*id);
                for d in Dimension::all() {
                    let [k, f] = keys(d);
                    c.set(&k, pack(&chunks, d));
                    c.set(&f, pack(&o.forced, d));
                }
                c.into()
            })
            .collect();
        let person = |id: u128, name: &str| Compound::new().with("id", uuid(id)).with("name", name);
        let parties: Vec<Nbt> = self
            .parties
            .values()
            .map(|p| {
                let mut c = Compound::new().with("id", uuid(p.id));
                if let Some(n) = &p.name {
                    c.set("name", n.as_str());
                }
                c.set("members", p.members.iter().map(|m| person(m.id, &m.name).with("rank", m.rank.name()).into()).collect::<Vec<Nbt>>());
                c.set("invites", p.invites.iter().map(|i| person(i.0, &i.1).into()).collect::<Vec<Nbt>>());
                c.set("allies", p.allies.iter().map(|a| uuid(*a)).collect::<Vec<Nbt>>());
                let mark = |m: &Mark| person(m.by, &m.author).with("n", m.id).with("mark", m.name.as_str()).with("world", m.world.name()).with("at", Nbt::IntArray(m.at.to_vec())).with("colour", m.colour).into();
                c.set("marks", p.marks.iter().map(mark).collect::<Vec<Nbt>>());
                c.into()
            })
            .collect();
        Compound::new().with("owners", owners).with("parties", parties)
    }

    pub fn load(c: &Compound) -> Self {
        let mut l = Self::default();
        for o in c.list("owners").iter().filter_map(Nbt::as_compound) {
            let Some(id) = o.get("id").and_then(read_uuid) else { continue };
            let text = |k| o.str(k).unwrap_or_default().to_owned();
            let colour = o.int("colour").map(|v| v as i32);
            let friend = |n: &Nbt| {
                let c = n.as_compound()?;
                Some(Friend { id: c.get("id").and_then(read_uuid)?, name: c.str("name")?.to_owned(), trust: Trust::named(c.str("trust")?)? })
            };
            let friends = o.list("friends").iter().filter_map(friend).collect();
            l.owners.insert(id, Owner { friends, name: text("name"), title: text("title"), colour, allows: o.int("allows").unwrap_or(0) as u8, ..Owner::default() });
            for d in Dimension::all() {
                let [k, f] = keys(d);
                let forced = o.longs(&f).unwrap_or_default();
                for v in o.longs(&k).unwrap_or_default() {
                    l.set((d, ChunkPos::new((v >> 32) as i32, *v as i32)), Some(Claim { owner: id, forced: forced.contains(v) }));
                }
            }
        }
        let person = |n: &Nbt| {
            let c = n.as_compound()?;
            Some((c.get("id").and_then(read_uuid)?, c.str("name").unwrap_or_default().to_owned(), c.str("rank").and_then(Rank::named).unwrap_or(Rank::Member)))
        };
        for p in c.list("parties").iter().filter_map(Nbt::as_compound) {
            let Some(id) = p.get("id").and_then(read_uuid) else { continue };
            let members: Vec<Member> = p.list("members").iter().filter_map(person).map(|(id, name, rank)| Member { id, name, rank }).collect();
            if members.is_empty() {
                continue;
            }
            members.iter().for_each(|m| _ = l.party_of.insert(m.id, id));
            let invites = p.list("invites").iter().filter_map(person).map(|i| (i.0, i.1)).collect();
            let allies = p.list("allies").iter().filter_map(read_uuid).collect();
            let mark = |n: &Nbt| {
                let (by, author, _) = person(n)?;
                let c = n.as_compound()?;
                let at = match c.get("at")? {
                    Nbt::IntArray(v) => v.as_slice().try_into().ok()?,
                    _ => return None,
                };
                Some(Mark { id: c.int("n")? as i32, name: c.str("mark")?.to_owned(), by, author, world: Dimension::named(c.str("world")?)?, at, colour: c.int("colour")? as i32 })
            };
            let marks = p.list("marks").iter().filter_map(mark).collect();
            l.parties.insert(id, Party { id, name: p.str("name").map(str::to_owned), members, invites, allies, marks });
        }
        l.unsaved = false;
        l
    }
}

/// Names of the lists of chunks and of force-loaded chunks. Those of the Overworld are older than the others.
fn keys(d: Dimension) -> [String; 2] {
    ["chunks", "forced"].map(|k| if d == Dimension::Overworld { k.to_owned() } else { format!("{k} {}", d.name()) })
}

/// Minecraft writes ids as four numbers.
pub fn uuid(u: u128) -> Nbt {
    Nbt::IntArray([96, 64, 32, 0].map(|s| (u >> s) as i32).to_vec())
}

pub fn read_uuid(n: &Nbt) -> Option<u128> {
    match n {
        Nbt::IntArray(v) if v.len() == 4 => Some(v.iter().fold(0, |a, p| a << 32 | *p as u32 as u128)),
        Nbt::LongArray(v) if v.len() == 2 => Some((v[0] as u64 as u128) << 64 | v[1] as u64 as u128),
        _ => None,
    }
}

/// The colour of somebody's land on the map: their own choice, or one made of their id.
pub fn colour(id: u128, o: Option<&Owner>) -> i32 {
    if let Some(c) = o.and_then(|o| o.colour) {
        return c;
    }
    if id == SERVER {
        return 0xAA0000;
    }
    let half = (id >> 64) as u64 ^ id as u64;
    let hash = (half >> 32) as u32 ^ half as u32;
    let rgb = [hash >> 16 & 255, hash >> 8 & 255, hash & 255];
    match rgb.iter().max() {
        Some(0) | None => 0x010101,
        Some(most) => rgb.iter().fold(0, |a, c| a << 8 | (*c as f32 / *most as f32 * 255.0) as i32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims_survive_a_file() {
        let mut l = Land::default();
        let claim = |owner, forced| Some(Claim { owner, forced });
        for (x, z, o, f) in [(0, 0, 7, false), (-1, -1, 7, true), (-33, 40, 9, false), (31, 31, 9, true), (0, 0, 9, false)] {
            l.set((Dimension::Overworld, ChunkPos::new(x, z)), claim(o, f));
        }
        l.set((Dimension::Overworld, ChunkPos::new(31, 31)), None);
        assert!(l.create_party(1, 7, "A".into()));
        l.enter(1, 9, "B".into());
        let mark = Mark { id: 3, name: "Home".into(), by: 9, author: "B".into(), world: Dimension::Nether, at: [-5, 70, 9], colour: -7 };
        l.parties.get_mut(&1).unwrap().marks.push(mark.clone());
        let friend = |id, trust| Friend { id, name: "C".into(), trust };
        l.owners.get_mut(&7).unwrap().friends = vec![friend(8, Trust::Chests), friend(3, Trust::Everything)];
        let l = Land::load(&l.save());
        assert_eq!(l.at((Dimension::Overworld, ChunkPos::new(0, 0))), claim(9, false));
        assert_eq!(l.at((Dimension::Overworld, ChunkPos::new(-1, -1))), claim(7, true));
        assert_eq!(l.at((Dimension::Overworld, ChunkPos::new(-33, 40))), claim(9, false));
        assert_eq!(l.at((Dimension::Overworld, ChunkPos::new(31, 31))), None);
        assert_eq!((l.owners[&7].chunks, l.owners[&9].chunks, l.owners[&7].forced.len(), l.count), (1, 2, 1, 3));
        assert_eq!(l.parties[&1].marks, [mark]);
        assert!(l.trusts(7, 9) && !l.trusts(7, 8) && l.trusts(7, 3) && !l.trusts(3, 7));
        assert_eq!(l.trust(7, 8), Some(Trust::Chests));
        assert_eq!(l.chunks_of(9), [ChunkPos::new(-33, 40), ChunkPos::new(0, 0)].map(|c| (Dimension::Overworld, c)));
    }
}
