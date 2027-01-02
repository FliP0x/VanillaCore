//! Asks Mojang whether somebody owns the account they claim. Their game tells Mojang which connection it is about to
//! use, and here we ask whether it did, so nobody in between can pass the answer on.

use serde_json::Value;
use std::sync::Mutex;
use std::time::Duration;

/// Mojang's list of where to ask what, which the game reads as well.
pub const LIST: &str = "https://discovery.minecraftservices.com/minecraft/client";
/// What the list said on 2026-12-28, in case only the list is out of reach.
const KNOWN: &str = "https://sessionserver.mojang.com/session/minecraft/hasJoined";
/// Shorter than a client may take to log in, so that players get to read what went wrong.
const PATIENCE: Duration = Duration::from_secs(8);
const LONGEST_ANSWER: u64 = 64 * 1024;

pub struct Sessions {
    list: String,
    /// Where to ask, once the list has been read. Read again after a failure.
    place: Mutex<Option<String>>,
    agent: ureq::Agent,
}

/// An account, as Mojang describes it.
#[derive(Debug, PartialEq, Eq)]
pub struct Owner {
    pub id: u128,
    pub name: String,
    /// The skin, with a signature that players' games check.
    pub properties: Vec<(String, String, Option<String>)>,
}

impl Sessions {
    pub fn new(list: &str) -> Self {
        let agent = ureq::Agent::config_builder().timeout_global(Some(PATIENCE)).http_status_as_error(false).build().into();
        Self { list: list.into(), place: Mutex::new(None), agent }
    }

    /// Takes a while, so not for a thread that others wait for. `None` if the account is not theirs.
    pub fn owner(&self, name: &str, connection: &str) -> Result<Option<Owner>, String> {
        let r = self.ask(&self.place(), name, connection);
        if r.is_err() {
            *self.place.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        r
    }

    /// How the owner of an account spells its name, or `None` if there is no such account. Takes a while as well.
    pub fn account(&self, name: &str) -> Result<Option<String>, String> {
        // Stand-ins only know who logs in, and how they answer this is up to them.
        let place = if self.list == LIST { "https://api.mojang.com/users/profiles/minecraft/".into() } else { format!("{}/name/", self.list.trim_end_matches('/')) };
        let mut r = self.agent.get(format!("{place}{name}")).call().map_err(|e| e.to_string())?;
        match r.status().as_u16() {
            200 => {}
            204 | 404 => return Ok(None),
            s => return Err(format!("answer {s}")),
        }
        let text = r.body_mut().with_config().limit(LONGEST_ANSWER).read_to_string().map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        v["name"].as_str().filter(|n| n.eq_ignore_ascii_case(name)).map(|n| Some(n.to_owned())).ok_or_else(|| "an answer that makes no sense".into())
    }

    fn place(&self) -> String {
        if let Some(p) = &*self.place.lock().unwrap_or_else(|e| e.into_inner()) {
            return p.clone();
        }
        // Only a stand-in may do without encryption.
        let safe = |p: &String| p.starts_with("https://") || self.list != LIST;
        let Some(p) = self.look_up().filter(safe) else { return KNOWN.into() };
        *self.place.lock().unwrap_or_else(|e| e.into_inner()) = Some(p.clone());
        p
    }

    fn look_up(&self) -> Option<String> {
        let text = self.agent.get(&self.list).call().ok()?.body_mut().with_config().limit(LONGEST_ANSWER).read_to_string().ok()?;
        Some(serde_json::from_str::<Value>(&text).ok()?["discovery"]["session"]["endpoints"]["verify"]["uri"].as_str()?.to_owned())
    }

    fn ask(&self, url: &str, name: &str, connection: &str) -> Result<Option<Owner>, String> {
        let mut r = self.agent.get(url).query("username", name).query("serverId", connection).call().map_err(|e| e.to_string())?;
        match r.status().as_u16() {
            200 => {}
            // How Mojang says no.
            204 | 403 => return Ok(None),
            s => return Err(format!("answer {s}")),
        }
        let text = r.body_mut().with_config().limit(LONGEST_ANSWER).read_to_string().map_err(|e| e.to_string())?;
        read(&text, name).map(Some).ok_or_else(|| "an answer that makes no sense".into())
    }
}

/// The game takes the name it asked for. The answer has it too so far, spelled as its owner does.
fn read(text: &str, asked: &str) -> Option<Owner> {
    let v: Value = serde_json::from_str(text).ok()?;
    let name = v["name"].as_str().filter(|n| n.eq_ignore_ascii_case(asked)).unwrap_or(asked);
    let property = |p: &Value| Some((p["name"].as_str()?.to_owned(), p["value"].as_str()?.to_owned(), p["signature"].as_str().map(str::to_owned)));
    let properties = v["properties"].as_array().map_or(Some(Vec::new()), |a| a.iter().map(property).collect())?;
    Some(Owner { id: u128::from_str_radix(&v["id"].as_str()?.replace('-', ""), 16).ok()?, name: name.into(), properties })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_with_the_skin() {
        let o = read(r#"{"id":"11111111222243338444555555555555","name":"Anna","properties":[{"name":"textures","value":"abc","signature":"def"}],"profileActions":[]}"#, "anna").unwrap();
        assert_eq!((o.id, o.name.as_str()), (0x11111111222243338444555555555555, "Anna"));
        assert_eq!(o.properties, [("textures".into(), "abc".into(), Some("def".into()))]);
        assert!(read("{}", "Ben").is_none());
        assert_eq!(read(r#"{"id":"22222222-2222-4222-8222-222222222222"}"#, "Ben").unwrap().name, "Ben");
    }
}
