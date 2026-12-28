//! `/oclaims`, `/oparties` and `/opm`. The mod's screens do the same.

use super::play::Social;
use super::{ALLOWANCES, Friend, MOST_ALLIES, Trust, MOST_CLAIMS, MOST_FORCED, Rank, SERVER, good_name};
use crate::game::Game;

type Reply = Result<String, String>;

/// For the command tree. The words are explained in `syntax.rs`.
pub const GRAMMAR: &str = "
oclaims about* player:player
oclaims claim* radius:int/0/5
oclaims unclaim* radius:int/0/5
oclaims forceload
oclaims unforceload
oclaims name title:text
oclaims colour colour:word
oclaims allow ALLOW value:bool
oclaims clear confirm
oclaims trust* player:player* doors|chests|shops|everything
oclaims untrust player:word
oclaims player-claim-mode
oclaims server-claim-mode
oclaims admin-mode
oparties about
oparties create
oparties destroy confirm
oparties invite player:player
oparties join id:word
oparties leave
oparties kick member:word
oparties rank member|claimer|moderator|admin player:word
oparties transfer player:word confirm
oparties ally add|remove player:word
oparties name name:text
opm message:text
p* message:text
trust* player:player* doors|chests|shops|everything
untrust player:word
";

pub fn run(g: &mut Game, by: Option<i32>, name: &str, text: &str) -> Reply {
    let id = by.ok_or("Only players can use this")?;
    let who = g.guests.get(&id).map(|g| g.who).ok_or("Only players can use this")?;
    let (what, rest) = text.trim().split_once(' ').unwrap_or((text.trim(), ""));
    let rest = rest.trim();
    match name {
        "opm" if text.trim().is_empty() => Err("Missing: message".into()),
        "opm" | "p" if !g.config.settings.party_chat => Err("The party chat is switched off here".into()),
        "p" if text.trim().is_empty() => g.talk_to_party(id, who),
        "opm" | "p" => if g.party_chat(who, text.trim()) { Ok(String::new()) } else { Err("You are not in a party".into()) },
        "trust" | "untrust" => claims(g, id, who, name, text.trim()),
        "oclaims" => claims(g, id, who, what, rest),
        _ => parties(g, who, what, rest),
    }
}

fn claims(g: &mut Game, id: i32, who: u128, what: &str, rest: &str) -> Reply {
    let name = g.guests.get(&id).map(|g| g.name.clone()).unwrap_or_default();
    let operator = g.home(id).entities.player(id).is_some_and(|p| p.operator);
    let action = ["claim", "unclaim", "forceload", "unforceload"].iter().position(|a| *a == what);
    if let Some(a) = action {
        let r = rest.split(' ').next().and_then(|r| r.parse::<i32>().ok()).unwrap_or(0).clamp(0, 5);
        let c = g.entity(id).ok_or("You are nowhere")?.chunk();
        let results = g.claim_area(id, a as u8, [c.x - r, c.z - r, c.x + r, c.z + r]);
        let good = results.iter().any(|r| r.is_good());
        let subject = if r == 0 { "This chunk" } else { "Here at least one chunk" };
        let text = results.iter().map(|r| format!("{subject} {}", r.text())).collect::<Vec<_>>().join("\n");
        return if good { Ok(text) } else { Err(text) };
    }
    match what {
        "about" | "" => {
            let (who, name) = match rest {
                "" => (who, name),
                n => {
                    let found = g.land.owners.iter().find(|o| o.1.name.eq_ignore_ascii_case(n)).map(|o| (*o.0, o.1.name.clone()));
                    found.ok_or(format!("{n} has no land"))?
                }
            };
            let o = g.land.owners.get(&who).cloned().unwrap_or_default();
            let allowed: Vec<&str> = ALLOWANCES.iter().enumerate().filter(|(i, _)| o.allows >> i & 1 != 0).map(|a| *a.1).collect();
            let mut t = format!("{name}: {} of {MOST_CLAIMS} chunks claimed, {} of {MOST_FORCED} force-loaded", o.chunks, o.forced.len());
            if !o.title.is_empty() {
                t += &format!("\nName: {}", o.title);
            }
            t += &format!("\nAllowed there: {}", if allowed.is_empty() { "nothing dangerous".into() } else { allowed.join(", ") });
            Ok(t)
        }
        "name" => {
            if !good_name(rest, 100) {
                return Err("That is not a possible name".into());
            }
            g.edit_owner(who, &name, |o| o.title = rest.to_owned());
            Ok(if rest.is_empty() { "Your land now goes by your own name".into() } else { format!("Your land is now called {rest}") })
        }
        "colour" | "color" => {
            let c = i32::from_str_radix(rest.trim_start_matches('#'), 16).ok().filter(|c| (0..0x100_0000).contains(c) && rest.len() >= 6);
            let c = c.ok_or("A colour has six digits, such as 33AAFF")?;
            g.edit_owner(who, &name, |o| o.colour = Some(c));
            Ok(format!("Your land is now shown in #{c:06X}"))
        }
        "allow" => {
            let (thing, value) = rest.split_once(' ').unwrap_or((rest, ""));
            let i = ALLOWANCES.iter().position(|a| *a == thing).ok_or(format!("Can be allowed: {}", ALLOWANCES.join(", ")))?;
            let on = value.trim().parse::<bool>().map_err(|_| "Say true or false")?;
            g.edit_owner(who, &name, |o| o.allows = o.allows & !(1 << i) | (on as u8) << i);
            Ok(format!("{thing} on your land: {}", if on { "allowed" } else { "not allowed" }))
        }
        "trust" if rest.is_empty() => {
            let all: Vec<String> = g.land.owners.get(&who).iter().flat_map(|o| &o.friends).map(|f| format!("{} ({})", f.name, f.trust.name())).collect();
            Ok(format!("Trusted on your land: {}\n/trust <player> doors, chests, shops or everything. Each includes the ones before it", if all.is_empty() { "nobody besides your party".into() } else { all.join(", ") }))
        }
        "trust" => {
            let (friend, with) = rest.split_once(' ').unwrap_or((rest, "chests"));
            let trust = Trust::named(with.trim()).ok_or("Say doors, chests, shops or everything")?;
            let (id, them) = g.person_named(friend).filter(|f| f.0 != who).ok_or(format!("No player was found: {friend}"))?;
            if g.land.owners.get(&who).is_some_and(|o| o.friends.len() >= MOST_ALLIES && !o.friends.iter().any(|f| f.id == id)) {
                return Err("You trust too many players already".into());
            }
            g.edit_owner(who, &name, |o| {
                o.friends.retain(|f| f.id != id);
                o.friends.push(Friend { id, name: them.clone(), trust });
            });
            let may = match trust {
                Trust::Doors => "use doors, gates, buttons and levers",
                Trust::Chests => "use doors and chests",
                Trust::Shops => "use doors and chests, and run shops",
                Trust::Everything => "do everything",
            };
            Ok(format!("{them} may {may} on your land now"))
        }
        "untrust" => {
            let f = g.land.owners.get(&who).and_then(|o| o.friends.iter().find(|f| f.name.eq_ignore_ascii_case(rest))).cloned().ok_or(format!("{rest} is not among those you trust"))?;
            g.edit_owner(who, &name, |o| o.friends.retain(|o| o.id != f.id));
            Ok(format!("{} may no longer use anything on your land", f.name))
        }
        "clear" if rest == "confirm" => Ok(format!("Gave up {} chunks", g.free_all(who))),
        "clear" => Err("This gives up all your land. If you are sure: /oclaims clear confirm".into()),
        "player-claim-mode" => {
            g.set_modes(id, Some(false), None);
            Ok("You now claim for yourself".into())
        }
        "server-claim-mode" | "admin-mode" if !operator => Err("You may not do that".into()),
        "server-claim-mode" => {
            g.set_modes(id, Some(true), None);
            Ok("You now claim for the server".into())
        }
        "admin-mode" => {
            let on = !g.land.admins.contains(&who);
            g.set_modes(id, None, Some(on));
            Ok(if on { "You now ignore all claims" } else { "Claims apply to you again" }.into())
        }
        "party-claim-mode" => Err("Land belongs to players here. Your party may use it anyway".into()),
        "anchor" | "unanchor" => Err("Anchors are not needed here".into()),
        _ => Err(format!("Unknown: {what}")),
    }
}

fn parties(g: &mut Game, who: u128, what: &str, rest: &str) -> Reply {
    // Somebody in the party, invited to it, or online.
    let find = |g: &Game, name: &str| {
        let p = g.land.party_of(who);
        let member = p.and_then(|p| p.members.iter().find(|m| m.name.eq_ignore_ascii_case(name)).map(|m| m.id));
        let invited = || p.and_then(|p| p.invites.iter().find(|i| i.1.eq_ignore_ascii_case(name)).map(|i| i.0));
        let online = || g.guests.values().find(|g| g.name.eq_ignore_ascii_case(name)).map(|g| g.who);
        let away = || g.land.parties.values().flat_map(|p| &p.members).find(|m| m.name.eq_ignore_ascii_case(name)).map(|m| m.id);
        member.or_else(invited).or_else(online).or_else(away).filter(|w| *w != SERVER).ok_or(format!("No player was found: {name}"))
    };
    let (first, second) = rest.split_once(' ').unwrap_or((rest, ""));
    let sure = |what: &str| Err(format!("If you are sure: /oparties {what} confirm"));
    let social = match what {
        "create" => Social::Create,
        "destroy" if rest == "confirm" => Social::Destroy,
        "destroy" => return sure("destroy"),
        "leave" => Social::Leave,
        "join" => {
            let id = u128::from_str_radix(&rest.replace('-', ""), 16).ok();
            // Without the number any party that has invited the player will do.
            let any = || g.land.parties.values().find(|p| p.invites.iter().any(|i| i.0 == who)).map(|p| p.id);
            Social::Join(id.or_else(any).ok_or("Nobody has invited you")?)
        }
        "invite" => Social::Invite(find(g, rest)?),
        "kick" => Social::Kick(find(g, rest)?),
        "rank" => Social::Rank(find(g, second)?, Rank::named(first).ok_or("Ranks: member, claimer, moderator, admin")?),
        "transfer" if second == "confirm" => Social::Transfer(find(g, first)?),
        "transfer" => return sure(&format!("transfer {first}")),
        "ally" if first == "add" => Social::Ally(find(g, second)?),
        "ally" => Social::Unally(find(g, second)?),
        "name" => Social::Rename(rest.to_owned()),
        "about" | "" => {
            let p = g.land.party_of(who).ok_or("You are not in a party. Start one with /oparties create")?;
            let members: Vec<String> = p.members.iter().enumerate().map(|(i, m)| format!("{} ({}{})", m.name, if i == 0 { "owner".into() } else { m.rank.name().to_lowercase() }, if g.land.is_online(m.id) { ", online" } else { "" })).collect();
            let mut t = format!("{}\nMembers: {}", p.title(), members.join(", "));
            if !p.invites.is_empty() {
                t += &format!("\nInvited: {}", p.invites.iter().map(|i| i.1.as_str()).collect::<Vec<_>>().join(", "));
            }
            let allies: Vec<String> = p.allies.iter().filter_map(|a| g.land.parties.get(a)).map(super::Party::title).collect();
            if !allies.is_empty() {
                t += &format!("\nAllies: {}", allies.join(", "));
            }
            return Ok(t);
        }
        _ => return Err(format!("Unknown: {what}")),
    };
    g.social_in_words(who, social)
}
