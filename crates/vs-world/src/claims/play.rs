//! Claiming, parties and telling the players' maps about both.

use super::*;
use crate::game::Game;
use std::sync::Arc;
use vs_math::random::RandomSource;
use vs_net::Writer;

/// What the server knows about somebody online besides the player itself.
#[derive(Debug, Default)]
pub struct Guest {
    pub who: u128,
    pub name: String,
    /// Whether they claim for the server.
    pub for_server: bool,
    /// When they last travelled by command.
    pub(crate) travelled: Option<i64>,
    /// Whose land they were on last.
    on: Option<u128>,
    /// What our own map mod knows, if they have it.
    pub(super) map: Option<maps::Told>,
}

/// What came of claiming a chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Claimed,
    Unclaimed,
    Forced,
    Unforced,
    AlreadyClaimed,
    NotClaimed,
    AlreadyForced,
    AlreadyUnforced,
    NotYours,
    ClaimLimit,
    ForceLimit,
    TooFar,
    TooManyChunks,
    OnlyOperators,
    Unknown,
}

impl Answer {
    pub fn text(self) -> &'static str {
        use Answer::*;
        match self {
            Claimed => "is now claimed",
            Unclaimed => "is no longer claimed",
            Forced => "is now force-loaded",
            Unforced => "is no longer force-loaded",
            AlreadyClaimed => "is already claimed",
            NotClaimed => "is not claimed",
            AlreadyForced => "is already force-loaded",
            AlreadyUnforced => "is not force-loaded",
            NotYours => "belongs to somebody else",
            ClaimLimit => "would be above your limit of claimed chunks",
            ForceLimit => "would be above your limit of force-loaded chunks",
            TooFar => "is too far away",
            TooManyChunks => "is part of too large an area",
            OnlyOperators => "cannot be claimed for the server by you",
            Unknown => "cannot be changed",
        }
    }

    pub fn is_good(self) -> bool {
        matches!(self, Answer::Claimed | Answer::Unclaimed | Answer::Forced | Answer::Unforced)
    }
}

/// What somebody does about a party.
#[derive(Debug)]
pub enum Social {
    Create,
    Destroy,
    Leave,
    Join(u128),
    Invite(u128),
    Kick(u128),
    Rank(u128, Rank),
    Transfer(u128),
    Ally(u128),
    Unally(u128),
    Rename(String),
}

fn note(text: &str, colour: &str) -> Compound {
    Compound::new().with("text", text).with("color", colour)
}

/// `Uuid` as people write it.
pub fn spelled(u: u128) -> String {
    let h = format!("{u:032x}");
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

impl Game {
    /// Changes the land. Between ticks only, as every island gets the new state.
    pub fn change_land<R>(&mut self, f: impl FnOnce(&mut Land) -> R) -> R {
        let mut land = std::mem::take(&mut self.land);
        self.islands_mut().for_each(|w| w.land = Arc::default());
        // Nobody else holds it any more, so nothing is copied.
        let l = Arc::make_mut(&mut land);
        let loaded = std::mem::take(&mut l.loaded);
        l.loaded = loaded.clone();
        let r = f(l);
        let moved = l.loaded != loaded;
        for w in self.islands_mut() {
            w.land = land.clone();
            if moved {
                w.centers = None;
                w.want = true;
            }
        }
        self.land = land;
        r
    }

    pub(crate) fn guest(&self, who: u128) -> Option<i32> {
        self.land.online.iter().find(|o| o.1 == who).map(|o| o.0)
    }

    pub(crate) fn send_to(&mut self, id: i32, packets: &[Writer]) {
        if let Some(p) = self.home(id).entities.player(id) {
            packets.iter().for_each(|w| p.send(w));
        }
    }

    pub(crate) fn tell_player(&mut self, id: i32, text: Compound) {
        if let Some(p) = self.home(id).entities.player(id) {
            p.tell(text.into());
        }
    }

    /// Somebody has joined. Our mod answers the first packet, everybody else ignores it.
    pub(crate) fn greet(&mut self, id: i32) {
        let Some(p) = self.home(id).entities.player(id) else { return };
        let (who, name) = (p.profile.uuid, p.profile.name.clone());
        self.change_land(|l| {
            l.online.retain(|o| o.1 != who);
            l.online.push((id, who));
            l.meet(who, &name);
            l.refresh();
        });
        self.guests.insert(id, Guest { who, name, ..Guest::default() });
        self.send_to(id, &[maps::offer()]);
    }

    pub(crate) fn farewell(&mut self, id: i32) {
        let Some(g) = self.guests.remove(&id) else { return };
        self.change_land(|l| {
            l.online.retain(|o| o.0 != id);
            l.admins.remove(&g.who);
            l.refresh();
        });
    }

    /// Claims, frees, force-loads or stops force-loading chunks from left, top to right, bottom. Gives the answers.
    pub fn claim_area(&mut self, id: i32, action: u8, area: [i32; 4]) -> Vec<Answer> {
        let Some(mid) = self.home(id).entities.get(id).map(|e| e.chunk()) else { return Vec::new() };
        let operator = self.home(id).entities.player(id).is_some_and(|p| p.operator);
        let world = self.home(id).env.dimension;
        let Some(g) = self.guests.get(&id) else { return Vec::new() };
        let (who, name) = (g.who, g.name.clone());
        let admin = self.land.admins.contains(&who);
        let owner = if g.for_server { SERVER } else { who };
        if owner == SERVER && !operator {
            return vec![Answer::OnlyOperators];
        }
        let mut results = Vec::new();
        let mut add = |r: Answer| if !results.contains(&r) { results.push(r) };
        let [mut l, mut t, mut r, mut b] = area;
        if !admin {
            let (x, z) = (mid.x, mid.z);
            if l < x - REACH || r > x + REACH || t < z - REACH || b > z + REACH {
                add(Answer::TooFar);
            }
            (l, t, r, b) = (l.max(x - REACH), t.max(z - REACH), r.min(x + REACH), b.min(z + REACH));
        }
        let long = |a: i32, b: i32| (b as i128 - a as i128 + 1).max(0);
        if long(l, r) * long(t, b) > AT_ONCE as i128 {
            return vec![Answer::TooManyChunks];
        }
        self.change_land(|land| {
            if owner != SERVER {
                land.owners.entry(owner).or_default().name = name;
            }
            'all: for x in l..=r {
                for z in t..=b {
                    let c = (world, ChunkPos::new(x, z));
                    let old = land.at(c);
                    let mine = old.is_some_and(|c| c.owner == owner);
                    let (chunks, forced) = land.owners.get(&owner).map_or((0, 0), |o| (o.chunks, o.forced.len() as u32));
                    let (result, new) = match (action, old) {
                        (0, Some(_)) => (Answer::AlreadyClaimed, None),
                        (0, None) if owner != SERVER && chunks >= MOST_CLAIMS => (Answer::ClaimLimit, None),
                        (0, None) => (Answer::Claimed, Some(Some(Claim { owner, forced: false }))),
                        (1..=3, None) => (Answer::NotClaimed, None),
                        (1, Some(_)) if mine || admin => (Answer::Unclaimed, Some(None)),
                        (1, Some(_)) => (Answer::NotYours, None),
                        (2 | 3, Some(_)) if !mine && !admin => (Answer::NotYours, None),
                        (2, Some(c)) if c.forced => (Answer::AlreadyForced, None),
                        (2, Some(_)) if mine && owner != SERVER && forced >= MOST_FORCED => (Answer::ForceLimit, None),
                        (2, Some(c)) => (Answer::Forced, Some(Some(Claim { forced: true, ..c }))),
                        (3, Some(c)) if !c.forced => (Answer::AlreadyUnforced, None),
                        (3, Some(c)) => (Answer::Unforced, Some(Some(Claim { forced: false, ..c }))),
                        _ => (Answer::Unknown, None),
                    };
                    add(result);
                    if let Some(new) = new {
                        land.set(c, new);
                    } else if matches!(result, Answer::ForceLimit | Answer::Unknown) {
                        break 'all;
                    }
                }
            }
        });
        results
    }

    /// Frees all land of an owner.
    pub fn free_all(&mut self, owner: u128) -> usize {
        let all = self.land.chunks_of(owner);
        self.change_land(|l| all.iter().for_each(|c| l.set(*c, None)));
        all.len()
    }

    /// Changes how somebody's land is called, looks or behaves.
    pub fn edit_owner(&mut self, who: u128, name: &str, f: impl FnOnce(&mut Owner)) {
        self.change_land(|l| {
            let o = l.owners.entry(who).or_default();
            o.name = name.to_owned();
            f(o);
            l.unsaved = true;
        });
    }

    /// Switches between claiming for oneself and for the server, and obeying or ignoring protection.
    pub fn set_modes(&mut self, id: i32, for_server: Option<bool>, admin: Option<bool>) {
        let Some(g) = self.guests.get_mut(&id) else { return };
        g.for_server = for_server.unwrap_or(g.for_server);
        let who = g.who;
        if let Some(a) = admin {
            self.change_land(|l| if a { l.admins.insert(who) } else { l.admins.remove(&who) });
        }
    }

    fn name_of(&self, who: u128) -> Option<String> {
        self.guest(who).and_then(|id| self.guests.get(&id)).map(|g| g.name.clone())
    }

    pub(super) fn tell_party(&mut self, party: u128, text: &str) {
        let Some(p) = self.land.parties.get(&party) else { return };
        let ids: Vec<i32> = p.members.iter().filter_map(|m| self.guest(m.id)).collect();
        ids.into_iter().for_each(|id| self.tell_player(id, note(text, "gray")));
    }

    /// Does something about a party, or says why not.
    pub fn social(&mut self, who: u128, what: Social) -> Result<(), String> {
        let me = self.name_of(who).unwrap_or_default();
        let party = self.land.party_of(who).cloned();
        match what {
            Social::Create => {
                if party.is_some() {
                    return Err("You are already in a party".into());
                }
                let r = &mut self.world.rng;
                let id = (r.next_long() as u64 as u128) << 64 | r.next_long() as u64 as u128;
                let id = id & !(0xF << 76 | 0b11 << 62) | 4 << 76 | 2 << 62;
                self.change_land(|l| l.create_party(id, who, me));
                return Ok(());
            }
            Social::Join(id) => {
                if party.is_some() {
                    return Err("You are already in a party".into());
                }
                match self.land.parties.get(&id) {
                    Some(p) if !p.invites.iter().any(|i| i.0 == who) => return Err("You are not in a party, or not invited to that one".into()),
                    Some(p) if p.members.len() >= MOST_MEMBERS => return Err("The party is full".into()),
                    None => return Err("You are not in a party, or not invited to that one".into()),
                    _ => {}
                }
                self.change_land(|l| l.enter(id, who, me.clone()));
                self.tell_party(id, &format!("{me} joined the party"));
                return Ok(());
            }
            _ => {}
        }
        let Some(p) = party else { return Err("You are not in a party, or not invited to that one".into()) };
        let id = p.id;
        let mine = p.member(who).map_or(Rank::Member, |m| m.rank);
        let owns = p.owner().id == who;
        let party_name = |who: u128| self.name_of(who).or_else(|| self.land.party_of(who).and_then(|p| Some(p.member(who)?.name.clone()))).unwrap_or_default();
        match what {
            Social::Destroy => {
                if !owns {
                    return Err("Only the owner of a party can do that".into());
                }
                self.tell_party(id, &format!("{me} ended the party"));
                self.change_land(|l| l.end_party(id));
                return Ok(());
            }
            Social::Leave => {
                if owns {
                    return Err("You cannot leave your own party. Hand it over with /oparties transfer, or destroy it".into());
                }
                self.tell_party(id, &format!("{me} left the party"));
                self.change_land(|l| l.exit(who));
            }
            Social::Kick(them) => {
                if mine < Rank::Moderator {
                    return Err("Your rank in the party is too low for that".into());
                }
                if let Some(i) = p.invites.iter().position(|i| i.0 == them) {
                    self.change_land(|l| _ = l.party_mut(who).map(|p| p.invites.remove(i)));
                } else {
                    let Some(m) = p.member(them) else { return Err(format!("{} is not a member of your party", party_name(them))) };
                    if them == p.owner().id {
                        return Err("The owner cannot be kicked".into());
                    }
                    if !owns && m.rank > mine {
                        return Err("They have to be of a lower rank than you".into());
                    }
                    self.tell_party(id, &format!("{me} removed {} from the party", m.name));
                    self.change_land(|l| l.exit(them));
                }
            }
            Social::Invite(them) => {
                if mine < Rank::Moderator {
                    return Err("Your rank in the party is too low for that".into());
                }
                let (Some(entity), Some(name)) = (self.guest(them), self.name_of(them)) else { return Err("That player is not online".into()) };
                if p.member(them).is_some() {
                    return Err(format!("{name} is already in your party"));
                }
                if self.land.party_of(them).is_some() {
                    return Err(format!("{name} is already in a party"));
                }
                let again = p.invites.iter().any(|i| i.0 == them);
                if p.invites.len() >= MOST_INVITES && !again {
                    return Err("There are too many invitations already".into());
                }
                if p.members.len() >= MOST_MEMBERS {
                    return Err("The party is full".into());
                }
                if !again {
                    self.change_land(|l| _ = l.party_mut(who).map(|p| p.invites.push((them, name.clone()))));
                }
                let click = Compound::new().with("action", "run_command").with("command", format!("/oparties join {}", spelled(id)).as_str());
                let hover = Compound::new().with("action", "show_text").with("value", note("Accept and join the party", "white"));
                let accept = note("[ACCEPT]", "green").with("click_event", click).with("hover_event", hover);
                let text = note(&format!("{me} invited you to {}! ", p.title()), "white").with("extra", vec![Nbt::from(accept)]);
                self.tell_player(entity, text);
                self.tell_party(id, &format!("{me} invited {name} to the party"));
            }
            Social::Rank(them, rank) => {
                let Some(m) = p.member(them) else { return Err(format!("{} is not a member of your party", party_name(them))) };
                if them == p.owner().id || !owns && m.rank >= mine {
                    return Err("They have to be of a lower rank than you".into());
                }
                if !owns && rank >= mine {
                    return Err("The new rank has to be lower than yours".into());
                }
                self.change_land(|l| _ = l.party_mut(who).and_then(|p| p.members.iter_mut().find(|m| m.id == them)).map(|m| m.rank = rank));
                self.tell_party(id, &format!("{me} made {} a {}", m.name, rank.name().to_lowercase()));
            }
            Social::Transfer(them) => {
                if !owns {
                    return Err("Only the owner of a party can do that".into());
                }
                let Some(i) = p.members.iter().position(|m| m.id == them) else { return Err(format!("{} is not a member of your party", party_name(them))) };
                self.change_land(|l| {
                    if let Some(p) = l.party_mut(who) {
                        p.members.swap(0, i);
                        p.members[0].rank = Rank::Admin;
                    }
                });
                self.tell_party(id, &format!("{me} handed the party over to {}", p.members[i].name));
            }
            Social::Ally(them) => {
                if mine < Rank::Moderator {
                    return Err("Your rank in the party is too low for that".into());
                }
                let other = self.land.party_of(them).or_else(|| self.land.parties.get(&them)).map(|o| (o.id, o.title()));
                let Some((other, title)) = other else { return Err(format!("{} is not in a party", party_name(them))) };
                if other == id {
                    return Err(format!("{} is already in your party", party_name(them)));
                }
                if p.allies.contains(&other) {
                    return Err("That party is already an ally".into());
                }
                if p.allies.len() >= MOST_ALLIES {
                    return Err("There are too many allies already".into());
                }
                self.change_land(|l| _ = l.party_mut(who).map(|p| p.allies.push(other)));
                self.tell_party(id, &format!("{me} made {title} an ally"));
                self.tell_party(other, &format!("{} now sees you as allies", p.title()));
            }
            Social::Unally(them) => {
                if mine < Rank::Moderator {
                    return Err("Your rank in the party is too low for that".into());
                }
                let other = self.land.party_of(them).map_or(them, |o| o.id);
                if !p.allies.contains(&other) {
                    return Err("That party is not an ally".into());
                }
                self.change_land(|l| _ = l.party_mut(who).map(|p| p.allies.retain(|a| *a != other)));
            }
            Social::Rename(name) => {
                if mine < Rank::Admin {
                    return Err("Your rank in the party is too low for that".into());
                }
                let name = name.trim().to_owned();
                if !good_name(&name, 45) {
                    return Err("That is not a possible name".into());
                }
                self.change_land(|l| _ = l.party_mut(who).map(|p| p.name = Some(name).filter(|n| !n.is_empty())));
            }
            Social::Create | Social::Join(_) => {}
        }
        Ok(())
    }

    /// The same for commands, which answer in words.
    pub fn social_in_words(&mut self, who: u128, what: Social) -> Result<String, String> {
        self.social(who, what).map(|()| "Done".into())
    }

    /// A line of the party's own chat.
    pub fn party_chat(&mut self, who: u128, text: &str) -> bool {
        let Some(p) = self.land.party_of(who) else { return false };
        let ids: Vec<i32> = p.members.iter().filter_map(|m| self.guest(m.id)).collect();
        let name = self.name_of(who).unwrap_or_default();
        for id in ids {
            self.tell_player(id, note("[Party] ", "aqua").with("extra", vec![Nbt::from(note(&format!("<{name}> {text}"), "white"))]));
        }
        true
    }

    /// Whether what somebody says goes to the party from now on, or to everybody again.
    pub(crate) fn talk_to_party(&mut self, id: i32, who: u128) -> Result<String, String> {
        if self.land.party_of(who).is_none() {
            return Err("You are not in a party".into());
        }
        let p = self.home(id).entities.player(id).ok_or("Only players can use this")?;
        p.to_party = !p.to_party;
        Ok(if p.to_party { "What you write now goes to your party only. /p again to talk to everybody" } else { "Everybody can read what you write again" }.into())
    }

    /// Greets players on claimed land and shows party members to each other.
    pub(crate) fn tend_claims(&mut self) {
        let ids: Vec<i32> = self.guests.keys().copied().collect();
        let time = self.world.env.game_time;
        for id in ids {
            let world = self.home(id).env.dimension;
            let Some(chunk) = self.entity(id).map(|e| e.chunk()) else { continue };
            let land = self.land.clone();
            let Some(g) = self.guests.get_mut(&id) else { continue };
            let who = g.who;
            let owner = land.at((world, chunk)).map(|c| c.owner);
            if g.on != owner {
                g.on = owner;
                let text = welcome(&land, owner, who);
                if let Some(p) = self.home(id).entities.player(id) {
                    p.hint(text.into());
                }
            }
            // Five times a second is smooth enough on a map.
            if time % 4 == 0 {
                self.tend_map(id);
            }
        }
        if self.land.unsaved && time % 100 == 0 {
            self.save_claims();
        }
    }
}

fn welcome(l: &Land, owner: Option<u128>, who: u128) -> Compound {
    let (text, shade, square) = match owner {
        None => ("Wilderness".to_owned(), "gray", 0xFFFFFF),
        Some(id) => {
            let o = l.owners.get(&id);
            let name = if id == SERVER { "Server".to_owned() } else { o.map_or(String::new(), |o| o.name.clone()) };
            let title = o.map_or("", |o| o.title.as_str());
            let text = if title.is_empty() { format!("{name}'s land") } else { format!("{title} ({name})") };
            let shade = if id == who { "dark_green" } else if l.trusts(id, who) { "gold" } else { "dark_red" };
            (text, shade, colour(id, o))
        }
    };
    let square = note("□", &format!("#{square:06X}"));
    let middle = note(&format!(" {text} "), shade);
    Compound::new().with("text", "").with("extra", vec![Nbt::from(square.clone()), Nbt::from(middle), Nbt::from(square)])
}
