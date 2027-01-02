//! Who may join. An account starts with an invite, a line of text with a secret that works once. From then on it takes
//! the key made on the player's computer, their password, and a token that changes with every login. If two copies of
//! a key are in use, one of them soon shows an old token, and the account is locked.
//!
//! Voxspire Suite (`client/suite`) is the other side. Signatures are checked by the server program, before anything here.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub type Bytes32 = [u8; 32];

const INVITE_TIME: u64 = 24 * 60 * 60;
/// Wrong passwords before the account has to wait, and for how long.
const TRIES: u32 = 5;
const WAIT: Duration = Duration::from_secs(15 * 60);

/// What the player shows, after their signature turned out right.
#[derive(Clone, Copy, Debug)]
pub enum Proof {
    Invite([u8; 16]),
    Token(Bytes32),
}

#[derive(Clone, Debug)]
struct Account {
    name: String,
    operator: bool,
    key: Bytes32,
    /// Hash of what the mod makes from the password. That took 600,000 rounds of PBKDF2, so guessing stays slow.
    password: Bytes32,
    /// Hashes of the tokens: the one in use, and the one handed out but not confirmed yet.
    token: Option<Bytes32>,
    next: Option<Bytes32>,
    locked: bool,
    wrong: u32,
    wait_until: u64,
}

#[derive(Clone, Debug)]
struct Invite {
    name: String,
    operator: bool,
    code: Bytes32,
    until: u64,
    /// The key that used it. The same key may come again until its first login is confirmed.
    used_by: Option<Bytes32>,
}

#[derive(Default)]
struct Book {
    address: Option<String>,
    known: Vec<Account>,
    invites: Vec<Invite>,
    news: Vec<String>,
}

pub struct Accounts {
    file: PathBuf,
    /// Proves to players that this is the server they were invited to.
    pub secret: Bytes32,
    /// The other half of `secret`. Set by the server program.
    pub public: Bytes32,
    book: Mutex<Book>,
}

/// Somebody who may join.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Welcome {
    pub name: String,
    pub operator: bool,
    /// To be stored by the mod before the login counts.
    pub token: Bytes32,
}

/// The answer to a command.
#[derive(Debug, Default)]
pub struct Reply {
    pub text: String,
    /// Something to copy.
    pub copy: Option<String>,
    /// Somebody who has to leave now.
    pub leaves: Option<String>,
}

/// Who may join, for the window of the server.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roster {
    pub address: Option<String>,
    pub all: Vec<Listed>,
    /// Those who were turned away because they are not on the list. The last one comes last.
    pub knocks: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub name: String,
    pub operator: bool,
    /// Invited, but not here yet.
    pub waits: bool,
}

/// Asks Mojang how the owner of an account spells its name, if there is such an account.
pub type WhoIs = std::sync::Arc<dyn Fn(&str) -> Result<Option<String>, String> + Send + Sync>;

/// Who may join is decided in one of two ways: here, or by Mojang and a whitelist (`members`).
pub trait Gate: Send + Sync {
    fn roster(&self) -> Roster;
    /// Things operators should hear about.
    fn news(&self) -> Vec<String>;
    /// Takes over what concerns it.
    fn heed(&self, _: &crate::settings::Settings) {}
    /// Whether somebody is on the list already, or has been here.
    fn knows(&self, _: &str) -> bool {
        true
    }
    /// `invite ...` from the console or an operator.
    fn invite(&self, text: &str) -> Result<Reply, String>;
    /// `accounts ...` from the console or an operator.
    fn command(&self, text: &str) -> Result<Reply, String>;
}

impl From<String> for Reply {
    fn from(text: String) -> Self {
        Self { text, ..Self::default() }
    }
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::fill(&mut b).expect("the system gives no random numbers");
    b
}

pub(crate) fn hash(b: &[u8]) -> Bytes32 {
    Sha256::digest(b).into()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Bytes32> {
    let v: Option<Vec<u8>> = (0..s.len() / 2).map(|i| u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
    v?.try_into().ok()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Letters and digits for bytes, as in links.
pub(crate) fn base64(b: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for c in b.chunks(3) {
        let v = c.iter().enumerate().fold(0u32, |v, (i, b)| v | (*b as u32) << (16 - 8 * i));
        (0..=c.len()).for_each(|i| out.push(SIGNS[(v >> (18 - 6 * i)) as usize & 63] as char));
    }
    out
}

pub(crate) fn write(file: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let part = file.with_extension("new");
    let mut f = std::fs::File::create(&part)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&part, file)
}

impl Accounts {
    /// Reads the list. One that cannot be read is an error, as starting without it would lock everybody out.
    pub fn open(file: PathBuf) -> std::io::Result<Self> {
        let bad = |f: &Path| std::io::Error::other(format!("{} is damaged", f.display()));
        let missing = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
        let key_file = file.with_extension("key");
        let secret = match std::fs::read_to_string(&key_file) {
            Ok(t) => t.lines().find(|l| !l.starts_with('#')).and_then(unhex).ok_or_else(|| bad(&key_file))?,
            Err(e) if missing(&e) => {
                let new = random();
                write(&key_file, &format!("# This server's secret key. Keep a copy: without it, every player needs a new invite.\n{}\n", hex(&new)))?;
                new
            }
            Err(e) => return Err(e),
        };
        let book = match std::fs::read_to_string(&file) {
            Ok(text) => serde_json::from_str(&text).ok().and_then(|v| read(&v)).ok_or_else(|| bad(&file))?,
            Err(e) if missing(&e) => Book::default(),
            Err(e) => return Err(e),
        };
        Ok(Self { file, secret, public: [0; 32], book: Mutex::new(book) })
    }

    fn book(&self) -> MutexGuard<'_, Book> {
        let mut b = self.book.lock().unwrap_or_else(|e| e.into_inner());
        b.invites.retain(|i| i.until > now());
        b
    }

    fn save(&self, b: &Book) -> Result<(), String> {
        let maybe = |h: &Option<Bytes32>| h.map(|h| hex(&h));
        let known: Vec<Value> = b.known.iter().map(|a| json!({
            "name": a.name, "operator": a.operator, "key": hex(&a.key), "password": hex(&a.password), "token": maybe(&a.token),
            "next": maybe(&a.next), "locked": a.locked, "wrong": a.wrong, "wait_until": a.wait_until,
        })).collect();
        let invites: Vec<Value> = b.invites.iter().map(|i| json!({
            "name": i.name, "operator": i.operator, "code": hex(&i.code), "until": i.until, "used_by": maybe(&i.used_by),
        })).collect();
        let all = json!({ "address": b.address, "accounts": known, "invites": invites });
        let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
        write(&self.file, &text).map_err(|e| format!("Could not write {}: {e}", self.file.display()))
    }

    /// Decides about somebody who proved to have `key`. Refusals are texts for the player.
    pub fn judge(&self, name: &str, key: &Bytes32, password: &Bytes32, proof: Proof) -> Result<Welcome, String> {
        let mut guard = self.book();
        let b = &mut *guard;
        let password = hash(password);
        let token: Bytes32 = random();
        let at = b.known.iter().position(|a| a.name.eq_ignore_ascii_case(name));
        let i = match proof {
            Proof::Invite(code) => {
                let code = hash(&code);
                let i = b.invites.iter_mut().find(|i| i.code == code && i.name.eq_ignore_ascii_case(name));
                let i = i.ok_or("This invite has expired, was cancelled, or is for another name.\nAsk for a new one.")?;
                if i.used_by.is_some_and(|k| k != *key) {
                    let t = format!("Somebody tried to use the invite of {} a second time, with another key. If {} cannot join, someone else took the invite: use accounts remove {}", i.name, i.name, i.name);
                    b.news.push(t);
                    return Err("Somebody has already used this invite.\nTell whoever runs the server, unless it was you.".into());
                }
                i.used_by = Some(*key);
                let new = Account { name: i.name.clone(), operator: i.operator, key: *key, password, token: None, next: None, locked: false, wrong: 0, wait_until: 0 };
                match at {
                    Some(at) => {
                        b.known[at] = new;
                        at
                    }
                    None => {
                        b.known.push(new);
                        b.known.len() - 1
                    }
                }
            }
            Proof::Token(shown) => {
                let i = at.filter(|i| b.known[*i].key == *key).ok_or("This server does not know your key for this name.\nAsk for a new invite.")?;
                let a = &mut b.known[i];
                if a.locked {
                    return Err("This account is locked, because two copies of its key were used.\nAsk for a new invite.".into());
                }
                if a.wait_until > now() {
                    return Err(format!("Too many wrong passwords. Try again in {} minutes.", (a.wait_until - now()).div_ceil(60)));
                }
                let shown = Some(hash(&shown));
                let old = shown != a.token && shown != a.next;
                if password != a.password {
                    a.wrong += 1;
                    let mut news = Vec::new();
                    if old {
                        news.push(format!("Somebody has an old copy of the key of {}, but not the password", a.name));
                    }
                    if a.wrong >= TRIES {
                        (a.wrong, a.wait_until) = (0, now() + WAIT.as_secs());
                        news.push(format!("{} wrong passwords for {}; the account has to wait 15 minutes", TRIES, a.name));
                    }
                    b.news.extend(news);
                    self.save(b)?;
                    return Err("Wrong password.".into());
                }
                if old {
                    a.locked = true;
                    let t = format!("Two copies of the key of {0} were used, so the account is locked. If {0} did not restore an old backup, somebody else has key and password. To let {0} back in: invite {0}", a.name);
                    b.news.push(t);
                    self.save(b)?;
                    return Err("Two copies of your key were used, so this account is now locked.\nAsk for a new invite.".into());
                }
                a.wrong = 0;
                // Whoever comes with the newer token has stored it, even if the confirmation got lost.
                a.token = shown;
                i
            }
        };
        b.known[i].next = Some(hash(&token));
        let a = &b.known[i];
        let w = Welcome { name: a.name.clone(), operator: a.operator, token };
        self.save(b)?;
        Ok(w)
    }

    /// The mod has stored its new token, so the old one and the invite are used up.
    pub fn confirm(&self, w: &Welcome) -> Result<(), String> {
        let mut b = self.book();
        let new = hash(&w.token);
        let a = b.known.iter_mut().find(|a| a.name == w.name && a.next == Some(new) && !a.locked).ok_or("Somebody else logged in with this account at the same moment. Join again.")?;
        (a.token, a.next) = (a.next, None);
        let key = a.key;
        b.invites.retain(|i| i.used_by != Some(key));
        self.save(&b)
    }

}

impl Gate for Accounts {
    fn roster(&self) -> Roster {
        let b = self.book();
        let known = b.known.iter().map(|a| Listed { name: a.name.clone(), operator: a.operator, waits: false });
        let invited = b.invites.iter().filter(|i| i.used_by.is_none()).map(|i| Listed { name: i.name.clone(), operator: i.operator, waits: true });
        Roster { address: b.address.clone(), all: known.chain(invited).collect(), knocks: Vec::new() }
    }

    fn news(&self) -> Vec<String> {
        std::mem::take(&mut self.book().news)
    }

    fn invite(&self, text: &str) -> Result<Reply, String> {
        let mut words = text.split_whitespace();
        let (what, more) = (words.next().unwrap_or("list"), words.next());
        let mut b = self.book();
        let pending = |b: &Book, n: &str| b.invites.iter().position(|i| i.name.eq_ignore_ascii_case(n));
        match what {
            "list" => {
                let all: Vec<String> = b.invites.iter().map(|i| format!("{} ({} hours left)", i.name, (i.until - now()).div_ceil(3600))).collect();
                Ok(format!("Open invites: {}", if all.is_empty() { "none".into() } else { all.join(", ") }).into())
            }
            "cancel" => {
                let name = more.ok_or("Use: invite cancel <name>")?;
                let i = pending(&b, name).ok_or(format!("There is no open invite for {name}"))?;
                b.invites.remove(i);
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
                if name.len() > 16 || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
                    return Err("That is not a Minecraft name".into());
                }
                let address = b.address.clone().ok_or("First say under which address players reach this server: invite address <address>")?;
                let code: [u8; 16] = random();
                if let Some(i) = pending(&b, name) {
                    b.invites.remove(i);
                }
                let known = b.known.iter().find(|a| a.name.eq_ignore_ascii_case(name));
                let operator = known.is_some_and(|a| a.operator) || more == Some("op");
                let again = known.is_some();
                b.invites.push(Invite { name: name.into(), operator, code: hash(&code), until: now() + INVITE_TIME, used_by: None });
                self.save(&b)?;
                let mut line = vec![1];
                line.extend(self.public);
                line.extend(code);
                line.push(name.len() as u8);
                line.extend(name.as_bytes());
                line.extend(address.as_bytes());
                let check = hash(&line);
                line.extend(&check[..4]);
                let role = if operator { " as an operator" } else { "" };
                let old = if again { " Once it is used, their old key stops working." } else { "" };
                let text = format!("Invite for {name}{role}, good for one use within 24 hours.{old} Send it privately, since whoever uses it first gets the account:");
                Ok(Reply { text, copy: Some(format!("voxspire:{}", base64(&line))), leaves: None })
            }
        }
    }

    fn command(&self, text: &str) -> Result<Reply, String> {
        let mut words = text.split_whitespace();
        let (what, who) = (words.next().unwrap_or("list"), words.next().unwrap_or_default());
        let mut b = self.book();
        let at = |b: &Book| b.known.iter().position(|a| a.name.eq_ignore_ascii_case(who)).ok_or(format!("{who} has no account"));
        match what {
            "list" => {
                let show = |a: &Account| format!("{}{}{}", a.name, if a.operator { " (operator)" } else { "" }, if a.locked { " (locked)" } else { "" });
                let known: Vec<String> = b.known.iter().map(show).collect();
                Ok(format!("Accounts: {}", if known.is_empty() { "none".into() } else { known.join(", ") }).into())
            }
            "remove" => {
                let i = at(&b)?;
                let a = b.known.remove(i);
                b.invites.retain(|i| !i.name.eq_ignore_ascii_case(&a.name));
                self.save(&b)?;
                Ok(Reply { text: format!("{} may no longer join", a.name), copy: None, leaves: Some(a.name) })
            }
            "op" | "deop" => {
                let i = at(&b)?;
                b.known[i].operator = what == "op";
                self.save(&b)?;
                let name = b.known[i].name.clone();
                let text = format!("{name} is {} an operator", if what == "op" { "now" } else { "no longer" });
                Ok(text.into())
            }
            _ => Err("Use: accounts list, remove <name>, op <name>, deop <name>. New players come in with: invite <name>".into()),
        }
    }
}

fn read(v: &Value) -> Option<Book> {
    let maybe = |v: &Value| if v.is_null() { Some(None) } else { unhex(v.as_str()?).map(Some) };
    let account = |v: &Value| {
        Some(Account {
            name: v["name"].as_str()?.to_owned(),
            operator: v["operator"].as_bool()?,
            key: unhex(v["key"].as_str()?)?,
            password: unhex(v["password"].as_str()?)?,
            token: maybe(&v["token"])?,
            next: maybe(&v["next"])?,
            locked: v["locked"].as_bool()?,
            wrong: v["wrong"].as_u64()? as u32,
            wait_until: v["wait_until"].as_u64()?,
        })
    };
    let invite = |v: &Value| {
        Some(Invite {
            name: v["name"].as_str()?.to_owned(),
            operator: v["operator"].as_bool()?,
            code: unhex(v["code"].as_str()?)?,
            until: v["until"].as_u64()?,
            used_by: maybe(&v["used_by"])?,
        })
    };
    Some(Book {
        address: v["address"].as_str().map(str::to_owned),
        known: v["accounts"].as_array()?.iter().map(account).collect::<Option<_>>()?,
        invites: v["invites"].as_array()?.iter().map(invite).collect::<Option<_>>()?,
        news: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_need_key_password_and_token() {
        let file = std::env::temp_dir().join(format!("vs-accounts-{}.json", std::process::id()));
        let open = || Accounts::open(file.clone()).unwrap();
        let mut a = open();
        assert!(a.invite("Anna").is_err(), "no address yet");
        a.invite("address home").unwrap();
        a.invite("Anna op").unwrap();
        // The code itself is only in the line that is handed out, so the test sets its own.
        a.book().invites[0].code = hash(&[7; 16]);
        let (key, thief, pass) = ([1; 32], [2; 32], [3; 32]);
        assert!(a.judge("Anna", &key, &pass, Proof::Invite([8; 16])).is_err());
        assert!(a.judge("Ben", &key, &pass, Proof::Invite([7; 16])).is_err());
        // Losing the connection before the confirmation does no harm.
        a.judge("anna", &key, &pass, Proof::Invite([7; 16])).unwrap();
        let w = a.judge("anna", &key, &pass, Proof::Invite([7; 16])).unwrap();
        assert_eq!((w.name.as_str(), w.operator), ("Anna", true));
        assert!(a.judge("Anna", &thief, &pass, Proof::Invite([7; 16])).is_err());
        a.confirm(&w).unwrap();
        assert!(a.judge("Anna", &key, &pass, Proof::Invite([7; 16])).is_err(), "used up");
        a = open();
        assert!(a.judge("Anna", &thief, &pass, Proof::Token(w.token)).is_err());
        let w2 = a.judge("Anna", &key, &pass, Proof::Token(w.token)).unwrap();
        // Neither side can know whether the other got the last message, so both tokens work until one is confirmed.
        let w3 = a.judge("Anna", &key, &pass, Proof::Token(w2.token)).unwrap();
        assert!(a.confirm(&w2).is_err());
        a.confirm(&w3).unwrap();
        // A copy of the key with an old token.
        assert!(a.judge("Anna", &key, &[9; 32], Proof::Token(w.token)).unwrap_err().contains("Wrong"));
        assert!(a.judge("Anna", &key, &pass, Proof::Token(w.token)).unwrap_err().contains("locked"));
        a = open();
        assert!(a.judge("Anna", &key, &pass, Proof::Token(w3.token)).unwrap_err().contains("locked"));
        // A new invite unlocks it for the new key only.
        a.invite("Anna").unwrap();
        a.book().invites[0].code = hash(&[6; 16]);
        let w = a.judge("Anna", &thief, &pass, Proof::Invite([6; 16])).unwrap();
        a.confirm(&w).unwrap();
        assert!(w.operator && a.judge("Anna", &key, &pass, Proof::Token(w3.token)).is_err());
        for _ in 0..TRIES {
            assert!(a.judge("Anna", &thief, &key, Proof::Token(w.token)).unwrap_err().contains("Wrong"));
        }
        assert!(a.judge("Anna", &thief, &pass, Proof::Token(w.token)).unwrap_err().contains("minutes"));
        std::fs::remove_file(file.with_extension("key")).unwrap();
        std::fs::remove_file(file).unwrap();
    }
}
