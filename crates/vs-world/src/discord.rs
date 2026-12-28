//! Tells a Discord channel what happens. One way only, through the address (webhook) that Discord gives to a channel.

use crate::game::Game;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// What a line is about, so that each kind can be switched off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    Chat,
    Joins,
    Deaths,
    Achievements,
    Server,
}

pub struct Link {
    lines: Option<mpsc::SyncSender<String>>,
    done: mpsc::Receiver<()>,
}

/// The longest message Discord takes.
const LONGEST: usize = 2000;

/// Whether an address is a webhook. Everything goes to Discord and nowhere else, except in tests on this computer.
pub fn is_webhook(url: &str) -> bool {
    let known = ["https://discord.com/api/webhooks/", "https://discordapp.com/api/webhooks/", "https://ptb.discord.com/api/webhooks/", "https://canary.discord.com/api/webhooks/", "http://127.0.0.1:"];
    url.len() < 300 && known.iter().any(|k| url.starts_with(k)) && url.bytes().all(|b| b.is_ascii_graphic() && !b"\\\"@".contains(&b))
}

/// Keeps Discord from reading signs in names and chat as formatting.
pub fn plain(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).flat_map(|c| "\\*_~`|>#[]()<".contains(c).then_some('\\').into_iter().chain([c])).collect()
}

impl Link {
    pub fn new(url: String) -> Self {
        let (lines, list) = mpsc::sync_channel(500);
        let (tell, done) = mpsc::channel();
        _ = std::thread::Builder::new().name("discord".into()).spawn(move || {
            work(&url, list);
            _ = tell.send(());
        });
        Self { lines: Some(lines), done }
    }

    /// Never waits. If Discord cannot be reached for long, lines are lost.
    pub fn line(&self, text: String) {
        if let Some(l) = &self.lines {
            _ = l.try_send(text);
        }
    }

    /// Gives the last lines a moment.
    pub fn close(mut self) {
        self.lines = None;
        _ = self.done.recv_timeout(Duration::from_secs(4));
    }
}

fn work(url: &str, list: mpsc::Receiver<String>) {
    let http = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).http_status_as_error(false).max_redirects(0).build());
    let mut next: Option<String> = None;
    let mut told = false;
    loop {
        let Some(mut text) = next.take().or_else(|| list.recv().ok()) else { return };
        // Discord wants few messages, so what comes together goes together.
        let until = Instant::now() + Duration::from_millis(1200);
        while let Ok(more) = list.recv_timeout(until.saturating_duration_since(Instant::now())) {
            if text.encode_utf16().count() + 1 + more.encode_utf16().count() > LONGEST {
                next = Some(more);
                break;
            }
            text.push('\n');
            text.push_str(&more);
        }
        let text = cut(&text);
        // No line may call anybody, whatever a player writes.
        let body = serde_json::json!({ "content": text, "allowed_mentions": { "parse": [] } }).to_string();
        let mut problem = String::new();
        for _ in 0..3 {
            match http.post(url).header("Content-Type", "application/json").header("User-Agent", "Voxspire").send(&body) {
                Ok(r) if r.status().is_success() => {
                    problem.clear();
                    break;
                }
                Ok(r) if r.status() == 429 => {
                    let wait = r.headers().get("Retry-After").and_then(|v| v.to_str().ok()?.parse::<f32>().ok()).unwrap_or(2.0);
                    problem = "Discord wants fewer messages".into();
                    std::thread::sleep(Duration::from_secs_f32(wait.clamp(0.5, 30.0)));
                }
                Ok(r) if r.status().is_client_error() => {
                    problem = format!("Discord does not accept the webhook (error {})", r.status().as_u16());
                    break;
                }
                Ok(r) => problem = format!("Discord has a problem (error {})", r.status().as_u16()),
                Err(e) => {
                    // The address is a secret, and some errors contain it.
                    problem = format!("Discord cannot be reached: {}", e.to_string().replace(url, "(webhook)"));
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        }
        // Once is enough until it works again.
        if !problem.is_empty() && !told {
            crate::warning!("{problem}");
        }
        told = !problem.is_empty();
    }
}

fn cut(text: &str) -> String {
    let mut n = 0;
    text.chars().take_while(|c| {
        n += c.len_utf16();
        n <= LONGEST
    }).collect()
}

impl Game {
    /// Connects, or parts, as the settings say.
    pub(crate) fn link_discord(&mut self) {
        self.discord = self.config.settings.discord_webhook.clone().filter(|u| is_webhook(u)).map(Link::new);
    }

    pub(crate) fn post(&self, about: About, text: impl FnOnce() -> String) {
        let s = &self.config.settings;
        let on = match about {
            About::Chat => s.discord_chat,
            About::Joins => s.discord_joins,
            About::Deaths => s.discord_deaths,
            About::Achievements => s.discord_achievements,
            About::Server => s.discord_server,
        };
        if let Some(d) = self.discord.as_ref().filter(|_| on) {
            d.line(text());
        }
    }

    /// The command `discord`.
    pub(crate) fn discord_command(&mut self, console: bool, words: &[&str]) -> Result<String, String> {
        let state = |on: bool| if on { "Discord is linked. What it hears about is in /dashboard" } else { "Discord is not linked. In the server window, type: discord link <webhook address>" };
        match words {
            [] => return Ok(state(self.discord.is_some()).into()),
            ["test"] => {
                let d = self.discord.as_ref().ok_or(state(false))?;
                d.line("Hello from the Minecraft server".into());
                return Ok("Sent a message to the channel. If it does not arrive, the server window says why".into());
            }
            ["unlink"] => self.config.settings.discord_webhook = None,
            // Chat would show the address to others, and logs would keep it.
            ["link", ..] if !console => return Err("Only the server window may do that, because the address is a secret".into()),
            ["link", url] if is_webhook(url) => self.config.settings.discord_webhook = Some((*url).to_owned()),
            ["link", ..] => return Err("That is no webhook address. In Discord: channel settings, Integrations, Webhooks, New Webhook, Copy Webhook URL".into()),
            _ => return Err("Write discord, discord link <address>, discord unlink or discord test".into()),
        }
        if let Some(f) = &self.config.settings_file {
            self.settings().save(f).map_err(|e| format!("Could not write {}: {e}", f.display()))?;
        }
        self.link_discord();
        Ok(state(self.discord.is_some()).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_signs() {
        assert!(is_webhook("https://discord.com/api/webhooks/12/ab-_c"));
        for bad in ["https://discord.com.evil.org/api/webhooks/1/a", "http://discord.com/api/webhooks/1/a", "https://discord.com/api/webhooks/1 /a", "https://a@discord.com/api/webhooks/"] {
            assert!(!is_webhook(bad), "{bad}");
        }
        assert_eq!(plain("a_b *c*\n@everyone"), "a\\_b \\*c\\*@everyone");
        assert_eq!(cut(&"é".repeat(3000)).chars().count(), 2000);
    }
}
