//! How commands are written: what clients need to complete and check them while somebody types.

use crate::world::World;
use std::sync::LazyLock;
use vs_net::Writer;
use vs_data::ids::play_out;

/// One line for each way to write a command. Words are taken literally, `a|b` stands for either, and `name:type` is
/// an argument. A star marks where the command may end early. At the end, `>` goes on with any command, and `>name` with that one.
const GRAMMAR: &str = "
accept* from:word
accounts list
accounts remove|op|deop name:word
advancement grant|revoke targets:players everything
advancement grant|revoke targets:players only|from|until|through advancement:deed
attribute target:entity attribute:resource/attribute get* scale:double
attribute target:entity attribute:resource/attribute base get* scale:double
attribute target:entity attribute:resource/attribute base set value:double
attribute target:entity attribute:resource/attribute base reset
clear* targets:players* item:filter* count:int/0
clone begin:block_pos end:block_pos destination:block_pos* strict* replace|masked* force|move|normal
clone begin:block_pos end:block_pos destination:block_pos* replace|masked* force|move|normal
clone begin:block_pos end:block_pos destination:block_pos filtered filter:blocks* force|move|normal
data get block pos:block_pos* path:path
data get entity target:entity* path:path
afk
back
ban who:word* reason:message
banlist
damage target:entity amount:float
decline* from:word
delhome* name:word
deop who:word
dashboard* world|players|land|travel|extras|server
discord* test|unlink
difficulty* peaceful|easy|normal|hard
effect clear* targets:entities
effect give targets:entities effect:resource/mob_effect* seconds:int/1/1000000* amplifier:int/0/255
effect give targets:entities effect:resource/mob_effect infinite* amplifier:int/0/255
enchant targets:entities enchantment:resource/enchantment* level:int/0/255
execute run >
execute as|at targets:entities >execute
execute positioned as targets:entities >execute
execute positioned pos:vec3 >execute
execute rotated as targets:entities >execute
execute rotated rot:rotation >execute
execute facing entity target:entity eyes|feet >execute
execute facing pos:vec3 >execute
execute anchored eyes|feet >execute
execute align axes:axes >execute
execute in dimension:dimension >execute
execute if|unless entity targets:entities* >execute
execute if|unless block pos:block_pos block:blocks* >execute
execute if|unless loaded pos:block_pos* >execute
execute if|unless dimension dimension:dimension* >execute
experience|xp add target:players amount:int* points|levels
experience|xp query target:player points|levels
fill from:block_pos to:block_pos block:block* destroy|hollow|outline|strict
fill from:block_pos to:block_pos block:block keep* destroy|hollow|outline|strict
fill from:block_pos to:block_pos block:block replace* filter:blocks* destroy|hollow|outline|strict
gamemode gamemode:gamemode* target:players
gamerule RULE
give targets:players item:item* count:int/1/6400
help
home* name:word
homes
history* radius:int/1/128 time:word* who:word
invite list
invite address* address:text
invite cancel name:word
invite name:word* op
item replace block pos:block_pos slot:slot with item:item* count:int/1/99
item replace block pos:block_pos slot:slot from block source:block_pos from:slot
item replace block pos:block_pos slot:slot from entity source:entity from:slot
item replace entity targets:entities slot:slot with item:item* count:int/1/99
item replace entity targets:entities slot:slot from block source:block_pos from:slot
item replace entity targets:entities slot:slot from entity source:entity from:slot
kick who:player* reason:message
kill* targets:entities
list
locate structure structure:known/worldgen/structure
loot give players:players loot loot_table:loot
me action:message
msg|tell|w targets:players message:message
op who:word
perf
place feature feature:growth* pos:block_pos
playsound sound:sound* master|music|record|weather|block|hostile|neutral|player|ambient|voice|ui* targets:players* pos:vec3* volume:float* pitch:float* minVolume:float
random value|roll range:range
recipe give|take targets:players *
recipe give|take targets:players recipe:recipe
ride target:entity mount vehicle:entity
ride target:entity dismount
rotate target:entity rotation:rotation
rotate target:entity facing entity facingEntity:entity* eyes|feet
rotate target:entity facing facingLocation:vec3
backup* now
requests* on|off
requests block|unblock who:word
restart* cancel
restart minutes:int/1/1440
say message:message
shop
seed
setblock pos:block_pos block:block* destroy|keep|replace|strict
settings* setting:word value:word
sethome* name:word
setworldspawn* pos:block_pos
spawn
spawnpoint* targets:players* pos:block_pos
spreadplayers center:vec2 spreadDistance:float maxRange:float under maxHeight:int false|true targets:entities
spreadplayers center:vec2 spreadDistance:float maxRange:float false|true targets:entities
stopsound targets:players* *|master|music|record|weather|block|hostile|neutral|player|ambient|voice|ui* sound:sound
summon entity:summonable* pos:vec3* nbt:nbt
tag targets:entities list
tag targets:entities add|remove name:word
tellraw targets:players message:component
tick query
tick sprint stop
tick sprint time:time
time add time:time
time query time|day
time set day|night|noon|midnight
time set time:time
title targets:players clear|reset
title targets:players title|subtitle|actionbar title:component
title targets:players times fadeIn:time stay:time fadeOut:time
top* time|mined|kills|walked|deaths
tpa who:player
trade with:player
tp|teleport location:vec3
tp|teleport destination:entity
tp|teleport targets:entities location:vec3* rotation:rotation
tp|teleport targets:entities location:vec3 facing entity facingEntity:entity* eyes|feet
tp|teleport targets:entities location:vec3 facing facingLocation:vec3
tp|teleport targets:entities destination:entity
unban|pardon who:word
undo confirm* all
undo revert
undo radius:int/1/128 time:word* who:word
version
weather clear|rain|thunder* duration:time/1
";

/// Rules that are on or off, and those with a number.
pub const FLAGS: [&str; 39] = [
    "block_explosion_drop_decay", "ender_pearls_vanish_on_death", "immediate_respawn", "lava_source_conversion", "limited_crafting", "mob_explosion_drop_decay",
    "projectiles_can_break_blocks", "show_advancement_messages", "show_death_messages", "spawn_monsters", "tnt_explosion_drop_decay", "water_source_conversion",
    "advance_time", "advance_weather", "allow_entering_nether_using_portals", "block_drops", "drowning_damage", "entity_drops", "fall_damage", "fire_damage", "forgive_dead_players", "freeze_damage", "global_sound_events",
    "keep_inventory", "locator_bar", "mob_drops", "mob_griefing", "natural_health_regeneration", "pvp", "raids", "spawn_mobs", "spawn_patrols",
    "spawn_phantoms", "spawn_wandering_traders", "spawn_wardens", "spawner_blocks_work", "spread_vines", "tnt_explodes", "universal_anger",
];
pub const NUMBERS: [(&str, &str); 9] = [
    ("max_block_modifications", "int/1"),
    ("fire_spread_radius_around_player", "int/-1"),
    ("max_entity_cramming", "int/0"),
    ("max_snow_accumulation_height", "int/0/8"),
    ("players_nether_portal_creative_delay", "int/0"),
    ("players_nether_portal_default_delay", "int/0"),
    ("players_sleeping_percentage", "int/0"),
    ("random_tick_speed", "int/0"),
    ("respawn_radius", "int/0"),
];

/// Commands for everybody.
pub const OPEN: &[&str] = &["accept", "afk", "back", "decline", "delhome", "home", "homes", "requests", "sethome", "shop", "spawn", "top", "tpa", "tpaccept", "tpdeny", "trade", "trust", "untrust", "help", "list", "me", "msg", "oclaims", "oparties", "opm", "p", "tell", "w"];

#[derive(Default)]
struct Node {
    /// Without a colon a word, otherwise name and type of an argument.
    text: String,
    ends: bool,
    next: Vec<usize>,
    /// What follows is the same as after this node.
    like: Option<usize>,
}

static NODES: LazyLock<Vec<Node>> = LazyLock::new(|| {
    let mut all = vec![Node::default()];
    for line in GRAMMAR.lines().chain(crate::claims::commands::GRAMMAR.lines()).filter(|l| !l.is_empty()) {
        if line.contains("ALLOW") {
            grow(&mut all, &line.replace("ALLOW", &crate::claims::ALLOWANCES.join("|")));
        } else if let Some(start) = line.strip_suffix("RULE") {
            FLAGS.iter().for_each(|f| grow(&mut all, &format!("{start}{f}* value:bool")));
            NUMBERS.iter().for_each(|(n, t)| grow(&mut all, &format!("{start}{n}* value:{t}")));
        } else {
            grow(&mut all, line);
        }
    }
    all
});

fn grow(all: &mut Vec<Node>, line: &str) {
    let mut at = vec![0];
    let mut words: Vec<&str> = line.split(' ').collect();
    let like = words.pop_if(|w| w.starts_with('>')).map(|w| if w == ">" { 0 } else { all[0].next.iter().copied().find(|n| all[*n].text == w[1..]).unwrap_or(0) });
    for (i, word) in words.iter().enumerate() {
        let (word, star) = word.strip_suffix('*').filter(|w| !w.is_empty()).map_or((*word, false), |w| (w, true));
        let last = i + 1 == words.len();
        let ends = star || last && like.is_none();
        let mut then = Vec::new();
        for from in &at {
            for text in word.split('|') {
                let n = all[*from].next.iter().copied().find(|n| all[*n].text == text).unwrap_or_else(|| {
                    all.push(Node { text: text.to_owned(), ..Node::default() });
                    let n = all.len() - 1;
                    all[*from].next.push(n);
                    n
                });
                all[n].ends |= ends;
                if last {
                    all[n].like = all[n].like.or(like);
                }
                then.push(n);
            }
        }
        at = then;
    }
}

/// The commands for the client's chat box.
pub fn tree(operator: bool) -> Writer {
    let mut w = Writer::packet(play_out::COMMANDS);
    w.varint(NODES.len() as i32);
    for (i, n) in NODES.iter().enumerate() {
        let kind = if i == 0 { 0 } else if n.text.contains(':') { 2 } else { 1 };
        let next: Vec<usize> = n.next.iter().copied().filter(|c| i != 0 || operator || OPEN.contains(&NODES[*c].text.as_str())).collect();
        let arg = n.text.split_once(':');
        let helper = arg.and_then(|a| match a.1 {
            "loot" | "deed" | "recipe" | "sound" | "growth" => Some("minecraft:ask_server"),
            "summonable" => Some("minecraft:summonable_entities"),
            _ => None,
        });
        w.u8(kind | (n.ends as u8) << 2 | (helper.is_some() as u8) << 4 | (n.like.is_some() as u8) << 3).varint(next.len() as i32);
        next.iter().for_each(|c| _ = w.varint(*c as i32));
        n.like.iter().for_each(|c| _ = w.varint(*c as i32));
        match arg {
            None if i == 0 => {}
            None => _ = w.str(&n.text),
            Some((name, kind)) => {
                w.str(name);
                write_kind(&mut w, kind);
                helper.iter().for_each(|h| _ = w.str(h));
            }
        }
    }
    w.varint(0);
    w
}

/// Numbers of Mojang's argument types, followed by what each type wants to know.
fn write_kind(w: &mut Writer, kind: &str) {
    let (kind, more) = kind.split_once('/').unwrap_or((kind, ""));
    let limits: Vec<i32> = more.split('/').filter_map(|n| n.parse().ok()).collect();
    match kind {
        "bool" => _ = w.varint(0),
        "float" => _ = w.varint(1).u8(1).f32(0.0),
        "double" => _ = w.varint(2).u8(0),
        "vec2" => _ = w.varint(11),
        "blocks" => _ = w.varint(13),
        "filter" => _ = w.varint(15),
        "component" => _ = w.varint(18),
        "path" => _ = w.varint(23),
        "rotation" => _ = w.varint(29),
        "axes" => _ = w.varint(32),
        "slot" => _ = w.varint(34),
        "range" => _ = w.varint(39),
        "dimension" => _ = w.varint(41),
        "int" => {
            w.varint(3).u8(!limits.is_empty() as u8 | ((limits.len() > 1) as u8) << 1);
            limits.iter().for_each(|n| _ = w.i32(*n));
        }
        "word" => _ = w.varint(5).varint(0),
        "text" => _ = w.varint(5).varint(2),
        "entities" => _ = w.varint(6).u8(0),
        "entity" => _ = w.varint(6).u8(1),
        "players" => _ = w.varint(6).u8(2),
        "player" => _ = w.varint(6).u8(3),
        "block_pos" => _ = w.varint(8),
        "vec3" => _ = w.varint(10),
        "block" => _ = w.varint(12),
        "item" => _ = w.varint(14),
        "message" => _ = w.varint(20),
        "nbt" => _ = w.varint(21),
        "gamemode" => _ = w.varint(42),
        "time" => _ = w.varint(43).i32(limits.first().copied().unwrap_or(0)),
        "known" => _ = w.varint(45).str(&format!("minecraft:{more}")),
        "resource" => _ = w.varint(46).str(&format!("minecraft:{more}")),
        "summonable" => _ = w.varint(46).str("minecraft:entity_type"),
        "loot" | "deed" | "recipe" | "sound" | "growth" => _ = w.varint(36),
        _ => unreachable!("no such argument type: {kind}"),
    }
}

/// All commands in short.
pub fn help() -> String {
    let word = |w: &str| {
        let w = w.trim_end_matches('*');
        w.split_once(':').map_or(w.to_owned(), |(name, _)| format!("<{name}>"))
    };
    let line = |l: &str| format!("/{}", l.replace("RULE", "<rule> <value>").replace("ALLOW", &crate::claims::ALLOWANCES.join("|")).split(' ').map(word).collect::<Vec<_>>().join(" "));
    GRAMMAR.lines().chain(crate::claims::commands::GRAMMAR.lines()).filter(|l| !l.is_empty()).map(line).collect::<Vec<_>>().join("\n")
}

/// The first word after the end of a command, if nothing can stand there.
pub fn beyond(line: &str) -> Option<&str> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let open = |w: &&str| {
        let n = |c: char| w.matches(c).count();
        n('"') % 2 != 0 || n('\'') % 2 != 0 || n('{') != n('}') || n('[') != n(']')
    };
    // Texts and contents with spaces are left to whoever reads them.
    if words.iter().any(open) {
        return None;
    }
    let mut at = vec![(0, 0)];
    let mut end = 0;
    while !at.is_empty() {
        let mut then = Vec::new();
        for (node, i) in at {
            end = end.max(i);
            let Some(word) = words.get(i) else { return None };
            let word = if i == 0 { word.trim_start_matches('/').trim_start_matches("minecraft:") } else { word };
            let n = NODES[node].like.unwrap_or(node);
            // `/tp` also takes a dimension, and what everybody may use reads its own words.
            if n == 0 && (matches!(word, "tp" | "teleport") || OPEN.contains(&word)) {
                return None;
            }
            let next = &NODES[n].next;
            let named = next.iter().find(|n| NODES[**n].text == word);
            if let Some(n) = named {
                then.push((*n, i + 1));
                continue;
            }
            let before = then.len();
            for n in next {
                match NODES[*n].text.split_once(':') {
                    None => {}
                    Some((_, "message" | "component" | "text" | "nbt")) => return None,
                    Some((_, "block_pos" | "vec3")) => then.push((*n, i + 3)),
                    Some((_, "vec2" | "rotation")) => then.push((*n, i + 2)),
                    Some(_) => then.push((*n, i + 1)),
                }
            }
            // Something else was expected here: the command says what.
            if then.len() == before && !next.is_empty() {
                return None;
            }
        }
        at = then;
    }
    words.get(end).copied()
}

#[test]
fn words_after_the_end() {
    for (line, extra) in [
        ("spreadplayers 0 0 100 5 false Bob Admin", Some("Admin")),
        ("spreadplayers 0 0 100 5 false Bob", None),
        ("execute as @a run setblock 1 2 3 stone keep now", Some("now")),
        ("execute as @a run say a b c d", None),
        ("setblock 1 2 3 chest{Items:[{id: \"stone\"}]} keep now", None),
        ("setblock 1 2", None),
        ("kick Bob for being rude", None),
        ("tp Bob 1 2 3 the_nether", None),
        ("time set day 3", Some("3")),
        ("seed 4", Some("4")),
        ("nonsense 4 5", None),
    ] {
        assert_eq!(beyond(line), extra, "{line}");
    }
}

/// Completes the last word for clients that do not know the possibilities themselves.
pub fn suggest(w: &World, id: i32, line: &str) -> Writer {
    let start = line.rfind(' ').map_or(0, |i| i + 1);
    let typed = line[start..].trim_start_matches("minecraft:");
    let mut at = vec![0];
    for word in line[..start].trim_start_matches('/').split_whitespace() {
        let next = |n: &usize| NODES[NODES[*n].like.unwrap_or(*n)].next.clone();
        let all: Vec<usize> = at.iter().flat_map(next).collect();
        let named: Vec<usize> = all.iter().copied().filter(|n| NODES[*n].text == word).collect();
        at = if named.is_empty() { all.into_iter().filter(|n| NODES[*n].text.contains(':')).collect() } else { named };
    }
    let mut found: Vec<String> = Vec::new();
    for n in at.iter().flat_map(|n| &NODES[NODES[*n].like.unwrap_or(*n)].next) {
        match NODES[*n].text.split_once(':') {
            None => found.push(NODES[*n].text.clone()),
            Some((_, "deed")) => found.extend(crate::advance::names().map(|n| format!("minecraft:{n}"))),
            Some((_, "recipe")) => found.extend(crate::book::names().map(|n| format!("minecraft:{n}"))),
            Some((_, "growth")) => found.extend(crate::feature::all_named().iter().map(|n| format!("minecraft:{n}"))),
            Some((_, "sound")) => found.extend(vs_data::data().entries("sound_event").iter().map(|n| format!("minecraft:{}", n.trim_start_matches("minecraft:")))),
            Some((_, "loot")) => found.extend(crate::loot::names().map(|n| format!("minecraft:{n}"))),
            Some((_, "known/worldgen/structure")) => found.extend(w.structures.iter().flat_map(|s| s.names()).map(|n| format!("minecraft:{n}"))),
            _ => {}
        }
    }
    // `SharedSuggestionProvider.matchesSubStr`: words may start after a separator as well.
    let fits = |s: &String| {
        let s = s.trim_start_matches("minecraft:");
        s.starts_with(typed) || s.match_indices(['_', '.', '/']).any(|(i, _)| s[i + 1..].starts_with(typed))
    };
    found.retain(fits);
    found.sort_unstable();
    found.dedup();
    let units = |s: &str| s.encode_utf16().count() as i32;
    let mut p = Writer::packet(play_out::COMMAND_SUGGESTIONS);
    p.varint(id).varint(units(&line[..start])).varint(units(&line[start..])).varint(found.len() as i32);
    found.iter().for_each(|f| _ = p.str(f).bool(false));
    p
}
