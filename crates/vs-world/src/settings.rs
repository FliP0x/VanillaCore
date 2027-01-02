//! What the owner of a server can change while it runs, kept in a file beside the world.

use serde_json::{Map, Value, json};
use std::path::Path;

/// One line of the dashboard.
pub struct Item {
    pub page: &'static str,
    pub key: &'static str,
    /// A short name.
    pub label: &'static str,
    /// What it means, for somebody who has never heard of it.
    pub help: &'static str,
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
    ($($page:literal { $($(#[$doc:meta])* $key:literal $field:ident $kind:ident $args:tt $label:literal, $help:literal;)* })*) => {
        /// The order is the one players see.
        pub const ITEMS: &[Item] = &[$($(Item { page: $page, key: $key, label: $label, help: $help, kind: settings!(@kind $field $kind $args) },)*)*];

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
        "view_distance" view number (16, 4, 32) "View distance",
            "How far players can see, in chunks (1 chunk is 16 blocks). Higher needs more memory and a faster connection.";
        /// Within how many chunks of a player the world moves.
        "simulation_distance" near number (10, 4, 16) "Simulation distance",
            "How close a player must be for mobs to move and crops to grow, in chunks. Higher is more work for the server.";
        /// A copy of the game rule, which is kept with the world.
        "spawn_mobs" mobs switch (true) "Mobs",
            "Animals and monsters appear by themselves.";
        "achievements" achievements switch (true) "Achievements",
            "Players can earn Minecraft's advancements.";
        /// A copy of a game rule, like `mobs`.
        "sleep_percent" sleep_percent number (100, 0, 101) "Players needed in bed",
            "How many percent of the players must sleep to skip the night. 0: one is enough. 101: nights can't be skipped.";
        /// How many chunks in each direction.
        "pregenerate" pregenerate number (64, 0, 256) "Prepare the land around the spawn",
            "Makes this many chunks in each direction while nobody plays, so exploring runs smoothly later. 0: off.";
        "lag_guard" lag_guard switch (true) "Lag protection",
            "If the server can't keep up, it lowers the simulation distance by itself until things run well again.";
        "lag_limit" lag_limit number (50, 20, 200) "Lag protection: too slow from",
            "Steps in when the average tick takes longer than this, in milliseconds. Above 50 the game runs in slow motion.";
        "lag_seconds" lag_seconds number (30, 5, 600) "Lag protection: wait",
            "How many seconds the server must be too slow before the protection steps in.";
        "lag_least" lag_least number (4, 2, 16) "Lag protection: lowest distance",
            "It never lowers the simulation distance below this many chunks.";
    }
    "Players" {
        /// Asked for only if the server lets Mojang check who somebody is.
        "whitelist" whitelist switch (true) "Whitelist",
            "On: only players you have added can join. Off: anybody with a Minecraft account can.";
        "welcome" welcome switch (true) "Welcome message",
            "Tells new players the most important keys and how to claim land.";
        "starter_kit" starter_kit switch (false) "Starter kit",
            "New players start with a few items. Which ones is set in the file settings.json.";
        "afk_minutes" afk_minutes number (5, 0, 120) "Away after",
            "Minutes without touching a key or the mouse until a player counts as away (AFK). 0: never.";
        "afk_tab" afk_tab switch (true) "Show who is away",
            "Marks away players in the player list (Tab key).";
        "afk_sleep" afk_sleep switch (true) "Ignore away players at night",
            "The night can be skipped even if away players are not in bed.";
        "afk_kick" afk_kick number (0, 0, 600) "Disconnect away players after",
            "Minutes a player may be away before being disconnected. 0: never.";
        "tab_time" tab_time switch (true) "Player list: playing time",
            "Shows in the player list (Tab key) how long everybody has played.";
        "tab_deaths" tab_deaths switch (true) "Player list: deaths",
            "Shows in the player list how often everybody has died.";
        "tab_ping" tab_ping switch (true) "Player list: ping",
            "Shows in the player list how fast everybody's connection is.";
        "top" top switch (true) "Rankings",
            "Players can type /top to see who has played longest, mined most and so on.";
        "graves" graves switch (false) "Graves",
            "When you die, your items wait at that spot, and only you can take them. Off: they drop on the ground as usual.";
        "grave_hours" grave_hours number (0, 0, 240) "Graves last",
            "Hours until a grave drops its items on the ground. 0: it stays forever.";
    }
    "Land" {
        "claim_protection" claims switch (true) "Protect claimed land",
            "Only the owner and people they trust can build and open chests on claimed land.";
        "claim_loading" forced switch (true) "Always-running land",
            "Farms on chunks a player has marked as \"force-loaded\" keep going while nobody is near.";
        "chest_search" chest_search switch (true) "Search in chests",
            "Players with Voxspire Suite can search all chests on their own land for an item.";
        "craft_chests" craft_chests switch (true) "Craft from chests",
            "Players with Voxspire Suite can craft with items from nearby chests on their own land.";
        "craft_reach" craft_reach number (16, 4, 64) "Craft from chests: distance",
            "How many blocks away those chests may be.";
        "shops" shops switch (true) "Shops",
            "Players can turn a chest on their land into a shop with /shop.";
    }
    "Travel" {
        "homes" homes switch (true) "Homes",
            "Players can save places with /sethome and return with /home.";
        "home_limit" home_limit number (3, 1, 50) "Homes per player",
            "How many places each player can save.";
        "waystones" waystones switch (true) "Waystones",
            "Players can travel between lodestones that have been given a name.";
        "spawn_command" spawn_command switch (true) "/spawn",
            "Brings players back to the spawn.";
        "back_command" back_command switch (true) "/back",
            "Brings players to where they died or last travelled from.";
        "tpa_command" tpa_command switch (true) "/tpa",
            "Players can ask to teleport to another player, who has to agree.";
        "travel_wait" travel_wait number (3, 0, 30) "Stand still before travelling",
            "Seconds a player must stand still before /home, /spawn and the like take effect.";
        "travel_pause" travel_pause number (30, 0, 3600) "Wait between journeys",
            "Seconds until a player can travel again.";
    }
    "Extras" {
        "sorting" sorting switch (true) "Sort buttons",
            "Players with Voxspire Suite can sort chests and their inventory with a click.";
        "appleskin" appleskin switch (true) "Food details for AppleSkin",
            "Sends exact hunger values to players who use the mod AppleSkin.";
        "death_info" death_info switch (true) "Death details",
            "Players with Voxspire Suite see on the map what they dropped when they died and how long it still lies there.";
        "trading" trading switch (true) "Trading",
            "Two players close to each other can swap items safely in a window.";
        "pings" pings switch (true) "Pings",
            "Players with Voxspire Suite can point out a place to their party with a key.";
        "look_info" look_info switch (true) "What's inside",
            "Voxspire Suite shows how full a chest or furnace is when a player looks at it.";
        "structures" structures switch (true) "Structures on the map",
            "Villages, temples and the like show up on the map of Voxspire Suite once a player has been there.";
        "tree_felling" felling switch (true) "Fell whole trees",
            "Hold a key while chopping, and the whole tree comes down. Needs Voxspire Suite.";
        "vein_mining" veins switch (true) "Mine whole veins",
            "Hold a key while mining, and all connected ore breaks. Needs Voxspire Suite.";
        "vein_limit" vein_limit number (64, 2, 512) "Trees and veins: most blocks",
            "How many blocks can break at once that way.";
        "party_chat" party_chat switch (true) "Party chat",
            "Players can write to their party only, with /p.";
        "double_doors" double_doors switch (true) "Double doors",
            "Both halves open together. Sneak to open just one.";
        "sitting" sitting switch (true) "Sit on stairs and slabs",
            "Click them with an empty hand to sit down.";
        "harvest" harvest switch (true) "Easy harvest",
            "Right-click ripe crops to harvest and replant them.";
    }
    "Server" {
        "cores" cores number (0, 0, 256) "Processor cores",
            "How many cores the server may use. 0: all of them. Counts from the next start.";
        "backups" backups switch (true) "Automatic backups",
            "Saves a copy of the world regularly while somebody plays, and when the server stops.";
        "backup_minutes" backup_minutes number (30, 5, 240) "Time between backups",
            "In minutes.";
        "history" history switch (true) "Block history",
            "Remembers who changed which block or chest, so you can look it up with /history and take it back with /undo.";
        "history_days" history_days number (14, 1, 90) "Block history: days",
            "How many days it goes back.";
        "restart" restart switch (false) "Daily restart",
            "Restarts the server once a day. Players are warned before.";
        "restart_hour" restart_hour number (4, 0, 23) "Daily restart: hour",
            "The hour of the day, from 0 to 23.";
        /// Only where there is such a place, which is on Windows.
        "window_hides" window_hides switch (true) "Closing the window only hides it",
            "The server keeps running as an icon next to the clock. Off: closing the window stops the server.";
        "discord_chat" discord_chat switch (true) "Discord: chat",
            "Copies the chat to your Discord channel. All Discord settings need a channel, set up with \"discord link\".";
        "discord_joins" discord_joins switch (true) "Discord: joining and leaving",
            "Tells the channel who comes and goes.";
        "discord_deaths" discord_deaths switch (true) "Discord: deaths",
            "Tells the channel when somebody dies.";
        "discord_achievements" discord_achievements switch (true) "Discord: achievements",
            "Tells the channel when somebody earns one.";
        "discord_server" discord_server switch (true) "Discord: server",
            "Tells the channel when the server starts and stops.";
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
