//! `level.dat`: time, weather, rules.

use super::{OWN, Save};
use crate::game::Weather;
use crate::saved;
use crate::world::{Env, Pace, Rules};
use vs_data::Dimension;
use vs_net::nbt::Compound;

saved!(Rules {
    random_tick_speed, block_drops, entity_drops, mob_drops, spawn_mobs, spawn_wardens, mob_griefing, tnt_explodes, advance_time, advance_weather,
    keep_inventory, natural_regeneration, fall_damage, fire_damage, drowning_damage, freeze_damage, pvp, fire_spread_radius, snow_height,
    sleeping_percentage, spread_vines, spawner_blocks_work, raids, global_sounds, spawn_phantoms, spawn_patrols, spawn_traders,
    portal_delay, portal_delay_creative, enter_nether, universal_anger, forgive_dead_players, max_cramming, max_changes, locator_bar,
    pearls_vanish, immediate_respawn, respawn_radius, limited_crafting, lava_sources, water_sources, block_decay, mob_decay, tnt_decay, shots_break,
    show_deaths, show_advancements, spawn_monsters, max_forks, command_feedback, log_commands, short_info,
});
saved!(Pace { part, rate, paused });
saved!(Weather { clear, rain, thunder });

pub fn save(e: &Env, w: &Weather, flat: bool) -> Compound {
    let own = Compound::new()
        .with("day_time", e.day_time)
        .with("pace", e.pace.save())
        .with("end_time", e.end_time)
        .with("end_pace", e.end_pace.save())
        .with("seed", e.seed)
        .with("flat", flat)
        .with("raining", e.raining)
        .with("thundering", e.thundering)
        .with("rules", e.rules.save())
        .with("borders", Dimension::ALL.iter().fold(Compound::new(), |c, d| c.with(d.name(), e.borders[d.i()].save())))
        .with("worlds", crate::worlds::list())
        .with("weather", w.save());
    let spawn = Compound::new().with("dimension", "minecraft:overworld").with("pos", e.spawn.save()).with("yaw", 0.0f32).with("pitch", 0.0f32);
    let hard = ["peaceful", "easy", "normal", "hard"][e.difficulty.clamp(0, 3) as usize];
    let data = Compound::new()
        .with("DataVersion", super::chunk::VERSION)
        .with("version", 19133)
        .with("LevelName", "world")
        .with("GameType", 0)
        .with("initialized", true)
        .with("allowCommands", true)
        .with("WasModded", true)
        .with("Time", e.game_time)
        .with("spawn", spawn)
        .with("difficulty_settings", Compound::new().with("difficulty", hard).with("hardcore", false).with("locked", false))
        .with("Version", Compound::new().with("Id", super::chunk::VERSION).with("Name", super::VERSION_NAME).with("Series", "main").with("Snapshot", false))
        .with(OWN, own);
    Compound::new().with("Data", data)
}

/// Returns whether the world is flat.
pub fn load(c: &Compound, e: &mut Env, w: &mut Weather) -> Option<bool> {
    let c = c.compound("Data")?;
    e.game_time = c.int("Time").unwrap_or(0);
    if let Some(p) = c.compound("spawn").and_then(|s| s.get("pos")) {
        e.spawn.load(p);
    }
    let hard = c.compound("difficulty_settings").and_then(|d| d.str("difficulty"));
    e.difficulty = hard.and_then(|h| ["peaceful", "easy", "normal", "hard"].iter().position(|n| *n == h)).unwrap_or(2) as i32;
    let own = c.compound(OWN)?;
    e.day_time = own.int("day_time").unwrap_or(0);
    e.end_time = own.int("end_time").unwrap_or(e.game_time);
    own.get("pace").into_iter().for_each(|n| e.pace.load(n));
    own.get("end_pace").into_iter().for_each(|n| e.end_pace.load(n));
    e.seed = own.int("seed").unwrap_or(0);
    (e.raining, e.thundering) = (own.int("raining") == Some(1), own.int("thundering") == Some(1));
    (e.rain, e.thunder) = (e.raining as i32 as f32, e.thundering as i32 as f32);
    own.get("rules").into_iter().for_each(|n| e.rules.load(n));
    for (d, b) in Dimension::ALL.iter().zip(&mut e.borders) {
        if let Some(n) = own.compound("borders").and_then(|c| c.get(d.name())) {
            b.load(n);
            b.resume();
        }
    }
    own.get("weather").into_iter().for_each(|n| w.load(n));
    Some(own.int("flat") != Some(0))
}
