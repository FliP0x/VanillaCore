//! What the owner of a server can change while it runs, kept in a file beside the world.

use serde_json::{Map, Value, json};
use std::path::Path;

/// One line of the dashboard.
pub struct Item {
    pub page: &'static str,
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
}

pub enum Kind {
    Switch(fn(&mut Settings) -> &mut bool),
    /// With the least and the most.
    Number(fn(&mut Settings) -> &mut i32, i32, i32),
}

/// Pages of the dashboard, in order.
pub const PAGES: [&str; 6] = ["World", "Players", "Land", "Travel", "Extras", "Server"];

macro_rules! settings {
    (@type switch) => { bool };
    (@type number) => { i32 };
    (@first ($v:expr $(, $more:expr)*)) => { $v };
    (@kind $f:ident switch $v:tt) => { Kind::Switch(|s| &mut s.$f) };
    (@kind $f:ident number ($v:expr, $from:expr, $to:expr)) => { Kind::Number(|s| &mut s.$f, $from, $to) };
    ($($page:literal { $($(#[$doc:meta])* $key:literal $field:ident $kind:ident $args:tt $label:literal;)* })*) => {
        /// The order is the one players see.
        pub const ITEMS: &[Item] = &[$($(Item { page: $page, key: $key, label: $label, kind: settings!(@kind $field $kind $args) },)*)*];

        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Settings {
            $($($(#[$doc])* pub $field: settings!(@type $kind),)*)*
            /// Another place for backups, best on another disk. Only the file can change it.
            pub backup_folder: Option<String>,
            /// The secret address of the channel. Whoever has it can write there, so only the console and the file know it.
            pub discord_webhook: Option<String>,
            /// What new players get, if they get anything. Only the file can change it.
            pub starter_items: Option<String>,
        }

        impl Default for Settings {
            fn default() -> Self {
                Self { $($($field: settings!(@first $args),)*)* backup_folder: None, discord_webhook: None, starter_items: None }
            }
        }
    };
}

settings! {
    "World" {
        "view_distance" view number (16, 4, 32) "Render distance";
        /// Within how many chunks of a player the world moves.
        "simulation_distance" near number (10, 4, 16) "Simulation distance";
        /// A copy of the game rule, which is kept with the world.
        "spawn_mobs" mobs switch (true) "Natural mob spawning";
        "achievements" achievements switch (true) "Achievements";
        /// A copy of a game rule, like `mobs`.
        "sleep_percent" sleep_percent number (100, 0, 101) "Percent of players who must sleep (101: nights stay)";
        /// How many chunks in each direction.
        "pregenerate" pregenerate number (64, 0, 256) "Chunks around the spawn to make ready while nobody plays (0: none)";
        "lag_guard" lag_guard switch (true) "Lag protection: shorter simulation distance while the server is too slow";
        "lag_limit" lag_limit number (50, 20, 200) "Lag protection: average milliseconds per tick that are too many";
        "lag_seconds" lag_seconds number (30, 5, 600) "Lag protection: seconds it has to stay that way";
        "lag_least" lag_least number (4, 2, 16) "Lag protection: shortest simulation distance";
    }
    "Players" {
        "welcome" welcome switch (true) "Tell new players the keys and how to claim land";
        "starter_kit" starter_kit switch (false) "Starter kit for new players";
        "afk_minutes" afk_minutes number (5, 0, 120) "Minutes without a key or mouse until somebody is away (0: never)";
        "afk_tab" afk_tab switch (true) "Mark players who are away in the player list";
        "afk_sleep" afk_sleep switch (true) "The night does not wait for players who are away";
        "afk_kick" afk_kick number (0, 0, 600) "Minutes away until they are disconnected (0: never)";
        "tab_time" tab_time switch (true) "Player list: time played";
        "tab_deaths" tab_deaths switch (true) "Player list: deaths";
        "tab_ping" tab_ping switch (true) "Player list: ping";
        "top" top switch (true) "Rankings with /top";
        "graves" graves switch (false) "Graves: what you had floats where you died, for you only";
        "grave_hours" grave_hours number (0, 0, 240) "Hours until a grave falls apart (0: never)";
    }
    "Land" {
        "claim_protection" claims switch (true) "Protect claimed land";
        "claim_loading" forced switch (true) "Keep force-loaded claims running";
        "chest_search" chest_search switch (true) "Searching the chests on your own land";
        "craft_chests" craft_chests switch (true) "Crafting with what is in the chests on your own land";
        "craft_reach" craft_reach number (16, 4, 64) "Crafting: how many blocks away the chests may be";
        "shops" shops switch (true) "Shops in chests on claimed land";
    }
    "Travel" {
        "homes" homes switch (true) "Travelling with /home";
        "home_limit" home_limit number (3, 1, 50) "Homes for each player";
        "waystones" waystones switch (true) "Travelling between waystones (named lodestones)";
        "spawn_command" spawn_command switch (true) "/spawn";
        "back_command" back_command switch (true) "/back to where you died or came from";
        "tpa_command" tpa_command switch (true) "/tpa to other players, if they agree";
        "travel_wait" travel_wait number (3, 0, 30) "Seconds to stand still before travelling";
        "travel_pause" travel_pause number (30, 0, 3600) "Seconds between two journeys";
    }
    "Extras" {
        "sorting" sorting switch (true) "Sorting buttons (needs Voxspire Suite)";
        "appleskin" appleskin switch (true) "Exact saturation for AppleSkin";
        "death_info" death_info switch (true) "What you dropped where you died, and for how long";
        "trading" trading switch (true) "Trading between players who are close to each other";
        "pings" pings switch (true) "Showing the party a place with a key";
        "look_info" look_info switch (true) "Showing how full furnaces and chests are that you look at";
        "structures" structures switch (true) "Showing structures on the map once you have been there";
        "tree_felling" felling switch (true) "Felling whole trees while a key is held";
        "vein_mining" veins switch (true) "Mining whole veins while a key is held";
        "vein_limit" vein_limit number (64, 2, 512) "Blocks at once when felling and mining";
        "party_chat" party_chat switch (true) "Talking to the party only, with /p";
        "double_doors" double_doors switch (true) "Double doors open together (sneak to open one)";
        "sitting" sitting switch (true) "Sitting on stairs and slabs with a click of the empty hand";
        "harvest" harvest switch (true) "Harvesting and replanting ripe crops with a right-click";
    }
    "Server" {
        "cores" cores number (0, 0, 256) "Processor cores to use (0: all), from the next start on";
        "backups" backups switch (true) "Backups of the world";
        "backup_minutes" backup_minutes number (30, 5, 240) "Minutes between backups";
        "history" history switch (true) "Remember changes to blocks and chests (/history, /undo)";
        "history_days" history_days number (14, 1, 90) "Days to remember them";
        "restart" restart switch (false) "Restart every day";
        "restart_hour" restart_hour number (4, 0, 23) "Hour of the restart";
        "discord_chat" discord_chat switch (true) "Discord: chat";
        "discord_joins" discord_joins switch (true) "Discord: who comes and goes";
        "discord_deaths" discord_deaths switch (true) "Discord: deaths";
        "discord_achievements" discord_achievements switch (true) "Discord: achievements";
        "discord_server" discord_server switch (true) "Discord: server starts and stops";
    }
}

impl Settings {
    /// Sets one of `ITEMS`.
    pub fn set(&mut self, key: &str, v: &str) -> Result<(), String> {
        let i = ITEMS.iter().find(|i| i.key == key).ok_or_else(|| {
            format!("Unknown setting: {key}. Known: {}", ITEMS.iter().map(|i| i.key).collect::<Vec<_>>().join(", "))
        })?;
        match i.kind {
            Kind::Switch(f) => {
                *f(self) = match v {
                    "true" | "on" | "1" => true,
                    "false" | "off" | "0" => false,
                    _ => return Err(format!("{key} is either true or false")),
                }
            }
            Kind::Number(f, from, to) => {
                // Forms send whole numbers with a fraction.
                let n = v.parse::<f64>().ok().filter(|n| n.fract() == 0.0 && (from as f64..=to as f64).contains(n));
                *f(self) = n.ok_or(format!("{key} goes from {from} to {to}"))? as i32;
            }
        }
        Ok(())
    }

    pub fn get(&mut self, i: &Item) -> String {
        match i.kind {
            Kind::Switch(f) => f(self).to_string(),
            Kind::Number(f, ..) => f(self).to_string(),
        }
    }

    /// Without a file everything is as usual. A damaged one is an error, so nobody loses protection by accident.
    pub fn load(file: &Path) -> std::io::Result<Self> {
        let mut s = Self::default();
        let text = match std::fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(s),
            Err(e) => return Err(e),
        };
        let bad = |why: String| std::io::Error::other(format!("{}: {why}", file.display()));
        let all: Map<String, Value> = serde_json::from_str(&text).map_err(|e| bad(e.to_string()))?;
        for (k, v) in &all {
            let text = match k.as_str() {
                "backup_folder" => &mut s.backup_folder,
                "discord_webhook" => &mut s.discord_webhook,
                "starter_items" => &mut s.starter_items,
                _ => {
                    s.set(k, &v.to_string()).map_err(bad)?;
                    continue;
                }
            };
            *text = Some(v.as_str().ok_or_else(|| bad(format!("{k} has to be a text")))?.to_owned());
        }
        Ok(s)
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let mut s = self.clone();
        let mut all = Map::new();
        for i in ITEMS.iter().filter(|i| !["spawn_mobs", "sleep_percent"].contains(&i.key)) {
            let v = match i.kind {
                Kind::Switch(f) => json!(*f(&mut s)),
                Kind::Number(f, ..) => json!(*f(&mut s)),
            };
            all.insert(i.key.into(), v);
        }
        for (k, v) in [("backup_folder", &self.backup_folder), ("discord_webhook", &self.discord_webhook), ("starter_items", &self.starter_items)] {
            if let Some(v) = v {
                all.insert(k.into(), json!(v));
            }
        }
        let part = file.with_extension("new");
        std::fs::write(&part, serde_json::to_string_pretty(&all)?)?;
        std::fs::rename(&part, file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_file() {
        let file = std::env::temp_dir().join(format!("vs-settings-{}.json", std::process::id()));
        assert_eq!(Settings::load(&file).unwrap(), Settings::default());
        let mut s = Settings::default();
        s.set("view_distance", "12.0").unwrap();
        s.set("sorting", "false").unwrap();
        s.backup_folder = Some("E:\\Safe \"place\"".into());
        assert!(s.set("view_distance", "99").is_err() && s.set("view_distance", "NaN").is_err() && s.set("fun", "true").is_err());
        s.save(&file).unwrap();
        assert_eq!(Settings::load(&file).unwrap(), s);
        std::fs::remove_file(file).unwrap();
    }
}
