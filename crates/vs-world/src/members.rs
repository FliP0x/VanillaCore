//! Players with Mojang accounts: who is on the whitelist, who is an operator, and as whom each of them plays.
//!
//! Before, players were known by an id made from their name. Whoever played like that keeps this id, and only this list
//! knows which Mojang account it belongs to. So nothing in the world has to be rewritten when a server changes over.

use crate::accounts::{Gate, Listed, Reply, Roster, base64, hash, write};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

#[derive(Clone, Debug)]
struct Member {
    name: String,
    /// The Mojang account. Unknown until somebody with this name joins.
    id: Option<u128>,
    /// The id they have in this world, if it is another one.
    plays: Option<u128>,
    listed: bool,
    operator: bool,
}

#[derive(Default)]
struct Book {
    address: Option<String>,
    all: Vec<Member>,
    news: Vec<String>,
    knocks: Vec<String>,
    /// Players from before with their ids. Unknown until the world is loaded.
    elders: Option<Vec<(String, u128)>>,
}

pub struct Members {
    file: PathBuf,
    /// Whether only players on the whitelist may join.
    strict: AtomicBool,
    book: Mutex<Book>,
}

/// Somebody who may join.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entrant {
    pub uuid: u128,
    pub operator: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    NotListed,
    Starting,
    Broken(String),
}

/// Whether an id was made from a name rather than given by Mojang.
pub fn from_name(id: u128) -> bool {
    id >> 76 & 0xF == 3
}

fn plain(name: &str) -> Result<&str, String> {
    let good = (1..=16).contains(&name.len()) && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_');
    good.then_some(name).ok_or_else(|| "That is not a Minecraft name".into())
}

impl Book {
    fn at(&self, name: &str) -> Option<usize> {
        self.all.iter().position(|m| m.name.eq_ignore_ascii_case(name))
    }

    /// The player from before with this name, unless an account has them already. The exact name counts most, and if only
    /// similar ones exist, there has to be just one.
    fn elder(&self, name: &str) -> Option<u128> {
        let all: Vec<_> = self.elders.iter().flatten().filter(|e| e.0.eq_ignore_ascii_case(name)).collect();
        let e = all.iter().find(|e| e.0 == name).or(if all.len() == 1 { all.first() } else { None })?;
        (!self.all.iter().any(|m| m.plays == Some(e.1))).then_some(e.1)
    }
}

/// How many of those who knock are remembered.
const KNOCKS: usize = 5;

impl Book {
    fn knock(&mut self, name: &str) -> Refusal {
        self.knocks.retain(|k| k != name);
        self.knocks.push(name.to_owned());
        if self.knocks.len() > KNOCKS {
            self.knocks.remove(0);
        }
        Refusal::NotListed
    }

    /// As its owner spells it, if they have knocked.
    fn spelled(&self, name: &str) -> Result<String, String> {
        let name = plain(name)?;
        Ok(self.knocks.iter().find(|k| k.eq_ignore_ascii_case(name)).map_or(name, |k| k).to_owned())
    }

    fn forget(&mut self, name: &str) {
        self.knocks.retain(|k| !k.eq_ignore_ascii_case(name));
    }
}

impl Members {
    /// Reads the list. If there is none yet, everybody with an account of the kind before is on it.
    pub fn open(file: PathBuf, accounts: &std::path::Path) -> std::io::Result<Self> {
        let bad = |f: &std::path::Path| std::io::Error::other(format!("{} is damaged", f.display()));
        let load = |f: &std::path::Path| match std::fs::read_to_string(f) {
            Ok(t) => serde_json::from_str::<Value>(&t).map(Some).map_err(|_| bad(f)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        };
        let book = match load(&file)? {
            Some(v) => read(&v).ok_or_else(|| bad(&file))?,
            None => {
                let old = load(accounts)?.unwrap_or_default();
                let member = |v: &Value| Some(Member { name: v["name"].as_str()?.into(), id: None, plays: None, listed: !v["locked"].as_bool()?, operator: v["operator"].as_bool()? && !v["locked"].as_bool()? });
                Book { address: old["address"].as_str().map(str::to_owned), all: old["accounts"].as_array().into_iter().flatten().filter_map(member).collect(), ..Book::default() }
            }
        };
        Ok(Self { file, strict: AtomicBool::new(true), book: Mutex::new(book) })
    }

    fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, b: &Book) -> Result<(), String> {
        let id = |i: Option<u128>| i.map(|i| format!("{i:032x}"));
        let all: Vec<Value> = b.all.iter().map(|m| json!({ "name": m.name, "id": id(m.id), "plays_as": id(m.plays), "whitelisted": m.listed, "operator": m.operator })).collect();
        let text = serde_json::to_string_pretty(&json!({ "address": b.address, "players": all })).map_err(|e| e.to_string())?;
        write(&self.file, &text).map_err(|e| format!("Could not write {}: {e}", self.file.display()))
    }

    /// Everybody the world knows, once it is loaded.
    pub fn meet(&self, all: impl Iterator<Item = (String, u128)>) {
        self.book().elders = Some(all.filter(|e| from_name(e.1)).collect());
    }

    /// The id in this world of somebody whose name is all we know.
    pub fn named(&self, name: &str) -> Option<u128> {
        let b = self.book();
        b.all.iter().find(|m| m.name.eq_ignore_ascii_case(name)).and_then(|m| m.plays.or(m.id))
    }

    /// Decides about somebody of whom Mojang says that the account is theirs.
    pub fn admit(&self, id: u128, name: &str) -> Result<Entrant, Refusal> {
        let mut guard = self.book();
        let b = &mut *guard;
        if b.elders.is_none() {
            return Err(Refusal::Starting);
        }
        let strict = self.strict.load(Ordering::Relaxed);
        let mut changed = false;
        let i = match b.all.iter().position(|m| m.id == Some(id)) {
            Some(i) => i,
            // Whoever put the name on the list meant this account, and so the player of that name.
            None => match b.all.iter().position(|m| m.id.is_none() && m.name.eq_ignore_ascii_case(name)) {
                Some(i) => {
                    let elder = b.elder(name);
                    let m = &mut b.all[i];
                    (m.id, m.plays, changed) = (Some(id), m.plays.or(elder), true);
                    i
                }
                None if strict => return Err(b.knock(name)),
                None => {
                    if b.elder(name).is_some() {
                        b.news.push(format!("{name} is new with a Mojang account, but somebody of this name has played here before. If it is the same person: accounts move {name} {name}"));
                    }
                    b.all.push(Member { name: name.into(), id: Some(id), plays: None, listed: false, operator: false });
                    changed = true;
                    b.all.len() - 1
                }
            },
        };
        let m = &mut b.all[i];
        if strict && !m.listed {
            return Err(b.knock(name));
        }
        if m.name != name {
            (m.name, changed) = (name.into(), true);
        }
        let e = Entrant { uuid: m.plays.unwrap_or(id), operator: m.operator };
        if changed {
            self.save(b).map_err(Refusal::Broken)?;
        }
        Ok(e)
    }

    fn list(&self, b: &mut Book, name: &str, operator: bool) -> Result<(), String> {
        let i = b.at(name).unwrap_or_else(|| {
            b.all.push(Member { name: name.into(), id: None, plays: None, listed: false, operator: false });
            b.all.len() - 1
        });
        b.forget(name);
        let m = &mut b.all[i];
        (m.listed, m.operator) = (true, m.operator || operator);
        self.save(b)
    }
}

impl Gate for Members {
    fn roster(&self) -> Roster {
        let b = self.book();
        let all = b.all.iter().filter(|m| m.listed || m.operator).map(|m| Listed { name: m.name.clone(), operator: m.operator, waits: m.id.is_none() });
        Roster { address: b.address.clone(), all: all.collect(), knocks: b.knocks.clone() }
    }

    fn news(&self) -> Vec<String> {
        std::mem::take(&mut self.book().news)
    }

    fn knows(&self, name: &str) -> bool {
        let b = self.book();
        // Whoever knocked has shown that there is such an account.
        b.at(name).is_some() || b.knocks.iter().any(|k| k.eq_ignore_ascii_case(name))
    }

    fn heed(&self, s: &crate::settings::Settings) {
        self.strict.store(s.whitelist, Ordering::Relaxed);
    }

    /// Puts somebody on the whitelist, and makes a line that adds this server to their game. It holds no secret.
    fn invite(&self, text: &str) -> Result<Reply, String> {
        let mut words = text.split_whitespace();
        let (what, more) = (words.next().unwrap_or("list"), words.next());
        let mut b = self.book();
        match what {
            "list" => {
                let all: Vec<&str> = b.all.iter().filter(|m| m.listed && m.id.is_none()).map(|m| m.name.as_str()).collect();
                Ok(format!("Invited, but not here yet: {}", if all.is_empty() { "nobody".into() } else { all.join(", ") }).into())
            }
            "cancel" => {
                let name = more.ok_or("Use: invite cancel <name>")?;
                let i = b.at(name).filter(|i| b.all[*i].id.is_none()).ok_or(format!("There is no open invite for {name}"))?;
                b.all.remove(i);
                self.save(&b)?;
                Ok(format!("Cancelled the invite for {name}").into())
            }
            "address" => {
                let Some(a) = more else {
                    return Ok(format!("Invites lead to {}", b.address.as_deref().unwrap_or("no address yet")).into());
                };
                if a.len() > 128 || !a.is_ascii() || a.bytes().any(|c| c.is_ascii_control()) {
                    return Err("That is not an address".into());
                }
                b.address = Some(a.to_owned());
                self.save(&b)?;
                Ok(format!("New invites lead to {a}").into())
            }
            name => {
                let name = &*b.spelled(name)?;
                self.list(&mut b, name, more == Some("op"))?;
                let role = if b.at(name).is_some_and(|i| b.all[i].operator) { " as an operator" } else { "" };
                let Some(address) = &b.address else {
                    return Ok(format!("{name} may join now{role}. For a line that adds this server to their game, first say how players reach it: invite address <address>").into());
                };
                let mut line = vec![2, name.len() as u8];
                line.extend(name.as_bytes());
                line.extend(address.as_bytes());
                let check = hash(&line);
                line.extend(&check[..4]);
                let text = format!("{name} may join now{role}, at {address}. With Voxspire Suite, this line under \"Use an invite\" adds the server for them:");
                Ok(Reply { text, copy: Some(format!("voxspire:{}", base64(&line))), leaves: None })
            }
        }
    }

    fn command(&self, text: &str) -> Result<Reply, String> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut b = self.book();
        let at = |b: &Book, who: &str| b.at(who).ok_or(format!("{who} is not known here"));
        match words[..] {
            [] | ["list"] => {
                let show = |m: &Member| format!("{}{}", m.name, if m.operator { " (operator)" } else { "" });
                let all: Vec<String> = b.all.iter().filter(|m| m.listed || m.operator).map(show).collect();
                let off = if self.strict.load(Ordering::Relaxed) { "" } else { " (switched off, so anybody with a Mojang account may join)" };
                Ok(format!("Whitelist{off}: {}", if all.is_empty() { "nobody".into() } else { all.join(", ") }).into())
            }
            ["ignore", who] => {
                b.forget(who);
                Ok(format!("{who} stays outside, and may knock again").into())
            }
            ["add", who] => {
                let who = b.spelled(who)?;
                self.list(&mut b, &who, false)?;
                Ok(format!("{who} is on the whitelist").into())
            }
            ["remove", who] => {
                let i = at(&b, who)?;
                let name = b.all[i].name.clone();
                // As whom they played stays known, for the day they come back.
                match b.all[i].id {
                    Some(_) => (b.all[i].listed, b.all[i].operator) = (false, false),
                    None => _ = b.all.remove(i),
                }
                self.save(&b)?;
                let strict = self.strict.load(Ordering::Relaxed);
                let text = if strict { format!("{name} may no longer join") } else { format!("{name} is no longer on the whitelist. It is switched off, so use ban to keep them out") };
                Ok(Reply { text, copy: None, leaves: strict.then_some(name) })
            }
            ["op", who] => {
                let who = b.spelled(who)?;
                self.list(&mut b, &who, true)?;
                Ok(format!("{who} is now an operator").into())
            }
            ["deop", who] => {
                let i = at(&b, who)?;
                b.all[i].operator = false;
                self.save(&b)?;
                Ok(format!("{who} is no longer an operator").into())
            }
            ["move", old, new] => {
                let i = at(&b, new)?;
                let elder = b.elder(old).ok_or(format!("Nobody called {old} played here before Mojang accounts, or an account has their things already"))?;
                b.all[i].plays = Some(elder);
                self.save(&b)?;
                let name = b.all[i].name.clone();
                Ok(Reply { text: format!("{name} has everything that belonged to {old} from the next time they join"), copy: None, leaves: Some(name) })
            }
            _ => Err("Use: accounts list, add <name>, remove <name>, ignore <name>, op <name>, deop <name>, move <old name> <new name>".into()),
        }
    }
}

fn read(v: &Value) -> Option<Book> {
    let id = |v: &Value| if v.is_null() { Some(None) } else { u128::from_str_radix(v.as_str()?, 16).ok().map(Some) };
    let member = |v: &Value| {
        Some(Member { name: v["name"].as_str()?.into(), id: id(&v["id"])?, plays: id(&v["plays_as"])?, listed: v["whitelisted"].as_bool()?, operator: v["operator"].as_bool()? })
    };
    Some(Book { address: v["address"].as_str().map(str::to_owned), all: v["players"].as_array()?.iter().map(member).collect::<Option<_>>()?, ..Book::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: u128 = 0x3 << 76 | 5;
    const NEW: u128 = 0x4 << 76 | 9;

    #[test]
    fn accounts_keep_the_player_they_were() {
        let dir = std::env::temp_dir().join(format!("vs-members-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, before) = (dir.join("players.json"), dir.join("accounts.json"));
        std::fs::write(&before, r#"{"address":"home","accounts":[{"name":"Anna","operator":true,"locked":false}]}"#).unwrap();
        let open = || {
            let m = Members::open(file.clone(), &before).unwrap();
            m.meet([("Anna".to_owned(), OLD), ("Ben".into(), OLD + 1), ("ben".into(), OLD + 2), ("Cleo".into(), OLD + 3), ("Dan".into(), NEW + 50)].into_iter());
            m
        };
        let fresh = Members::open(file.clone(), &before).unwrap();
        assert_eq!(fresh.admit(NEW, "Anna"), Err(Refusal::Starting));
        let m = open();
        // Everybody with an account is on the list, and plays on as before.
        assert_eq!(m.admit(NEW, "Anna"), Ok(Entrant { uuid: OLD, operator: true }));
        assert_eq!(m.admit(NEW + 1, "Ben"), Err(Refusal::NotListed));
        // Another account that takes over an old name gets nothing.
        assert_eq!(m.admit(NEW + 2, "Anna"), Err(Refusal::NotListed));
        let m = open();
        assert_eq!(m.admit(NEW, "Anna2"), Ok(Entrant { uuid: OLD, operator: true }), "a new name changes nothing");
        assert_eq!(m.named("anna2"), Some(OLD));
        // Two similar names: only the exact one counts.
        m.invite("BEN").unwrap();
        assert_eq!(m.admit(NEW + 1, "BEN").unwrap().uuid, NEW + 1);
        m.command("move ben BEN").unwrap();
        assert_eq!(m.admit(NEW + 1, "BEN").unwrap().uuid, OLD + 2);
        assert!(m.command("move ben Anna2").is_err(), "taken");
        // Without the whitelist a stranger does not get the things of somebody with the same name.
        m.strict.store(false, Ordering::Relaxed);
        assert_eq!(m.admit(NEW + 3, "Cleo"), Ok(Entrant { uuid: NEW + 3, operator: false }));
        assert!(m.news()[0].contains("accounts move Cleo Cleo"));
        m.strict.store(true, Ordering::Relaxed);
        assert_eq!(m.admit(NEW + 3, "Cleo"), Err(Refusal::NotListed));
        // Taken off the list and back on it.
        assert_eq!(m.command("remove Anna2").unwrap().leaves.as_deref(), Some("Anna2"));
        assert_eq!(m.admit(NEW, "Anna2"), Err(Refusal::NotListed));
        m.invite("anna2").unwrap();
        assert_eq!(open().admit(NEW, "Anna2"), Ok(Entrant { uuid: OLD, operator: false }));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
