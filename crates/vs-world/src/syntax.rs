//! How commands are written: what clients need to complete and check them while somebody types.

use crate::world::World;
use std::sync::{Arc, RwLock};
use vs_net::Writer;
use vs_data::ids::play_out;

/// One line for each way to write a command. Words are taken literally, `a|b` stands for either, and `name:type` is
/// an argument. A star marks where the command may end early. At the end, `>` goes on with any command, and `>name` with that one.
const GRAMMAR: &str = "
accept* from:word
accounts list
accounts add|remove|ignore|op|deop name:word
accounts move old:word name:word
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
scoreboard objectives add objective:word criteria:criteria* displayName:component
scoreboard objectives list
scoreboard objectives modify objective:objective displayautoupdate value:bool
scoreboard objectives modify objective:objective displayname displayName:component
scoreboard objectives modify objective:objective numberformat* blank
scoreboard objectives modify objective:objective numberformat* fixed contents:component
scoreboard objectives modify objective:objective numberformat* styled style:style
scoreboard objectives modify objective:objective rendertype hearts|integer
scoreboard objectives remove objective:objective
scoreboard objectives setdisplay slot:display* objective:objective
scoreboard players add|remove targets:holders objective:objective score:int/0
scoreboard players set targets:holders objective:objective score:int
scoreboard players display name targets:holders objective:objective* name:component
scoreboard players display numberformat targets:holders objective:objective* blank
scoreboard players display numberformat targets:holders objective:objective* fixed contents:component
scoreboard players display numberformat targets:holders objective:objective* styled style:style
scoreboard players enable targets:holders objective:objective
scoreboard players get target:holder objective:objective
scoreboard players list* target:holder
scoreboard players operation targets:holders targetObjective:objective operation:operation source:holders sourceObjective:objective
scoreboard players reset targets:holders* objective:objective
team add team:word* displayName:component
team empty|remove team:team
team join team:team* members:holders
team leave members:holders
team list* team:team
team modify team:team collisionRule always|never|pushOtherTeams|pushOwnTeam
team modify team:team color reset
team modify team:team color value:colour
team modify team:team deathMessageVisibility|nametagVisibility always|never|hideForOtherTeams|hideForOwnTeam
team modify team:team displayName displayName:component
team modify team:team friendlyFire|seeFriendlyInvisibles allowed:bool
team modify team:team prefix|suffix text:component
teammsg|tm message:message
trigger objective:objective* add|set value:int
data get block target:block_pos* path:path* scale:double
data merge block target:block_pos nbt:nbt
data remove block target:block_pos path:path
data modify block target:block_pos targetPath:path append value value:tag
data modify block target:block_pos targetPath:path append from block source:block_pos* sourcePath:path
data modify block target:block_pos targetPath:path append string block source:block_pos* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path append from entity source:entity* sourcePath:path
data modify block target:block_pos targetPath:path append string entity source:entity* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path append from storage source:id* sourcePath:path
data modify block target:block_pos targetPath:path append string storage source:id* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path prepend value value:tag
data modify block target:block_pos targetPath:path prepend from block source:block_pos* sourcePath:path
data modify block target:block_pos targetPath:path prepend string block source:block_pos* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path prepend from entity source:entity* sourcePath:path
data modify block target:block_pos targetPath:path prepend string entity source:entity* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path prepend from storage source:id* sourcePath:path
data modify block target:block_pos targetPath:path prepend string storage source:id* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path set value value:tag
data modify block target:block_pos targetPath:path set from block source:block_pos* sourcePath:path
data modify block target:block_pos targetPath:path set string block source:block_pos* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path set from entity source:entity* sourcePath:path
data modify block target:block_pos targetPath:path set string entity source:entity* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path set from storage source:id* sourcePath:path
data modify block target:block_pos targetPath:path set string storage source:id* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path merge value value:tag
data modify block target:block_pos targetPath:path merge from block source:block_pos* sourcePath:path
data modify block target:block_pos targetPath:path merge string block source:block_pos* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path merge from entity source:entity* sourcePath:path
data modify block target:block_pos targetPath:path merge string entity source:entity* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path merge from storage source:id* sourcePath:path
data modify block target:block_pos targetPath:path merge string storage source:id* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path insert index:int value value:tag
data modify block target:block_pos targetPath:path insert index:int from block source:block_pos* sourcePath:path
data modify block target:block_pos targetPath:path insert index:int string block source:block_pos* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path insert index:int from entity source:entity* sourcePath:path
data modify block target:block_pos targetPath:path insert index:int string entity source:entity* sourcePath:path* start:int* end:int
data modify block target:block_pos targetPath:path insert index:int from storage source:id* sourcePath:path
data modify block target:block_pos targetPath:path insert index:int string storage source:id* sourcePath:path* start:int* end:int
data get entity target:entity* path:path* scale:double
data merge entity target:entity nbt:nbt
data remove entity target:entity path:path
data modify entity target:entity targetPath:path append value value:tag
data modify entity target:entity targetPath:path append from block source:block_pos* sourcePath:path
data modify entity target:entity targetPath:path append string block source:block_pos* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path append from entity source:entity* sourcePath:path
data modify entity target:entity targetPath:path append string entity source:entity* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path append from storage source:id* sourcePath:path
data modify entity target:entity targetPath:path append string storage source:id* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path prepend value value:tag
data modify entity target:entity targetPath:path prepend from block source:block_pos* sourcePath:path
data modify entity target:entity targetPath:path prepend string block source:block_pos* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path prepend from entity source:entity* sourcePath:path
data modify entity target:entity targetPath:path prepend string entity source:entity* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path prepend from storage source:id* sourcePath:path
data modify entity target:entity targetPath:path prepend string storage source:id* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path set value value:tag
data modify entity target:entity targetPath:path set from block source:block_pos* sourcePath:path
data modify entity target:entity targetPath:path set string block source:block_pos* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path set from entity source:entity* sourcePath:path
data modify entity target:entity targetPath:path set string entity source:entity* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path set from storage source:id* sourcePath:path
data modify entity target:entity targetPath:path set string storage source:id* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path merge value value:tag
data modify entity target:entity targetPath:path merge from block source:block_pos* sourcePath:path
data modify entity target:entity targetPath:path merge string block source:block_pos* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path merge from entity source:entity* sourcePath:path
data modify entity target:entity targetPath:path merge string entity source:entity* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path merge from storage source:id* sourcePath:path
data modify entity target:entity targetPath:path merge string storage source:id* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path insert index:int value value:tag
data modify entity target:entity targetPath:path insert index:int from block source:block_pos* sourcePath:path
data modify entity target:entity targetPath:path insert index:int string block source:block_pos* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path insert index:int from entity source:entity* sourcePath:path
data modify entity target:entity targetPath:path insert index:int string entity source:entity* sourcePath:path* start:int* end:int
data modify entity target:entity targetPath:path insert index:int from storage source:id* sourcePath:path
data modify entity target:entity targetPath:path insert index:int string storage source:id* sourcePath:path* start:int* end:int
data get storage target:id* path:path* scale:double
data merge storage target:id nbt:nbt
data remove storage target:id path:path
data modify storage target:id targetPath:path append value value:tag
data modify storage target:id targetPath:path append from block source:block_pos* sourcePath:path
data modify storage target:id targetPath:path append string block source:block_pos* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path append from entity source:entity* sourcePath:path
data modify storage target:id targetPath:path append string entity source:entity* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path append from storage source:id* sourcePath:path
data modify storage target:id targetPath:path append string storage source:id* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path prepend value value:tag
data modify storage target:id targetPath:path prepend from block source:block_pos* sourcePath:path
data modify storage target:id targetPath:path prepend string block source:block_pos* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path prepend from entity source:entity* sourcePath:path
data modify storage target:id targetPath:path prepend string entity source:entity* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path prepend from storage source:id* sourcePath:path
data modify storage target:id targetPath:path prepend string storage source:id* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path set value value:tag
data modify storage target:id targetPath:path set from block source:block_pos* sourcePath:path
data modify storage target:id targetPath:path set string block source:block_pos* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path set from entity source:entity* sourcePath:path
data modify storage target:id targetPath:path set string entity source:entity* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path set from storage source:id* sourcePath:path
data modify storage target:id targetPath:path set string storage source:id* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path merge value value:tag
data modify storage target:id targetPath:path merge from block source:block_pos* sourcePath:path
data modify storage target:id targetPath:path merge string block source:block_pos* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path merge from entity source:entity* sourcePath:path
data modify storage target:id targetPath:path merge string entity source:entity* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path merge from storage source:id* sourcePath:path
data modify storage target:id targetPath:path merge string storage source:id* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path insert index:int value value:tag
data modify storage target:id targetPath:path insert index:int from block source:block_pos* sourcePath:path
data modify storage target:id targetPath:path insert index:int string block source:block_pos* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path insert index:int from entity source:entity* sourcePath:path
data modify storage target:id targetPath:path insert index:int string entity source:entity* sourcePath:path* start:int* end:int
data modify storage target:id targetPath:path insert index:int from storage source:id* sourcePath:path
data modify storage target:id targetPath:path insert index:int string storage source:id* sourcePath:path* start:int* end:int
datapack list
dialog clear targets:players
dialog show targets:players dialog:dialog
fillbiome from:block_pos to:block_pos biome:id* replace filter:id
forceload add from:vec2* to:vec2
forceload query* pos:vec2
forceload remove all
forceload remove from:vec2* to:vec2
function name:function* arguments:nbt
function name:function with block source:block_pos* path:path
function name:function with entity source:entity* path:path
function name:function with storage source:id* path:path
afk
back
ban who:word* reason:message
bossbar add id:bar_name name:component
bossbar get id:bar max|players|value|visible
bossbar list
bossbar remove id:bar
bossbar set id:bar color blue|green|pink|purple|red|white|yellow
bossbar set id:bar max max:int/1
bossbar set id:bar name name:component
bossbar set id:bar players* targets:players
bossbar set id:bar style notched_10|notched_12|notched_20|notched_6|progress
bossbar set id:bar value value:int/0
bossbar set id:bar visible visible:bool
banlist
plugins
plugins check* file:message
damage target:entity amount:float* damageType:resource/damage_type* at location:vec3
damage target:entity amount:float damageType:resource/damage_type by entity:entity* from cause:entity
decline* from:word
delhome* name:word
deop who:word
dashboard* world|players|land|travel|extras|server
discord* test|unlink
difficulty* peaceful|easy|normal|hard
effect clear* targets:entities* effect:resource/mob_effect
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
execute if|unless blocks start:block_pos end:block_pos destination:block_pos all|masked* >execute
execute if|unless loaded pos:block_pos* >execute
execute if|unless dimension dimension:dimension* >execute
execute if|unless score target:holder targetObjective:objective =|<|<=|>|>= source:holder sourceObjective:objective* >execute
execute if|unless score target:holder targetObjective:objective matches range:range* >execute
execute store result|success block target:block_pos path:path byte|double|float|int|long|short scale:double >execute
execute if|unless data block source:block_pos path:path* >execute
execute store result|success entity target:entity path:path byte|double|float|int|long|short scale:double >execute
execute if|unless data entity source:entity path:path* >execute
execute store result|success storage target:id path:path byte|double|float|int|long|short scale:double >execute
execute if|unless data storage source:id path:path* >execute
execute if|unless biome pos:block_pos biome:id* >execute
execute if|unless function name:function* >execute
execute if|unless items block pos:block_pos slots:slots item:filter* >execute
execute if|unless items entity targets:entities slots:slots item:filter* >execute
execute if|unless predicate predicate:predicate* >execute
execute on attacker|controller|leasher|origin|owner|passengers|target|vehicle >execute
execute positioned over motion_blocking|motion_blocking_no_leaves|ocean_floor|world_surface >execute
execute summon entity:summonable >execute
execute store result|success bossbar id:bar max|value >execute
execute store result|success score targets:holders objective:objective >execute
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
item modify block pos:block_pos slot:slot modifier:modifier
item modify entity targets:entities slot:slot modifier:modifier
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
loot give players:players fish loot_table:loot pos:block_pos* mainhand|offhand
loot give players:players fish loot_table:loot pos:block_pos tool:item
loot give players:players kill target:entity
loot give players:players loot loot_table:loot
loot give players:players mine pos:block_pos* mainhand|offhand
loot give players:players mine pos:block_pos tool:item
loot insert pos:block_pos fish loot_table:loot pos:block_pos* mainhand|offhand
loot insert pos:block_pos fish loot_table:loot pos:block_pos tool:item
loot insert pos:block_pos kill target:entity
loot insert pos:block_pos loot loot_table:loot
loot insert pos:block_pos mine pos:block_pos* mainhand|offhand
loot insert pos:block_pos mine pos:block_pos tool:item
loot spawn pos:vec3 fish loot_table:loot pos:block_pos* mainhand|offhand
loot spawn pos:vec3 fish loot_table:loot pos:block_pos tool:item
loot spawn pos:vec3 kill target:entity
loot spawn pos:vec3 loot loot_table:loot
loot spawn pos:vec3 mine pos:block_pos* mainhand|offhand
loot spawn pos:vec3 mine pos:block_pos tool:item
loot replace block pos:block_pos slot:slot count:int/0 fish loot_table:loot pos:block_pos* mainhand|offhand
loot replace block pos:block_pos slot:slot count:int/0 fish loot_table:loot pos:block_pos tool:item
loot replace block pos:block_pos slot:slot count:int/0 kill target:entity
loot replace block pos:block_pos slot:slot count:int/0 loot loot_table:loot
loot replace block pos:block_pos slot:slot count:int/0 mine pos:block_pos* mainhand|offhand
loot replace block pos:block_pos slot:slot count:int/0 mine pos:block_pos tool:item
loot replace entity targets:entities slot:slot count:int/0 fish loot_table:loot pos:block_pos* mainhand|offhand
loot replace entity targets:entities slot:slot count:int/0 fish loot_table:loot pos:block_pos tool:item
loot replace entity targets:entities slot:slot count:int/0 kill target:entity
loot replace entity targets:entities slot:slot count:int/0 loot loot_table:loot
loot replace entity targets:entities slot:slot count:int/0 mine pos:block_pos* mainhand|offhand
loot replace entity targets:entities slot:slot count:int/0 mine pos:block_pos tool:item
me action:message
msg|tell|w targets:players message:message
op who:word
particle name:particle* pos:vec3
particle name:particle pos:vec3 delta:vec3 speed:float count:int/0* force|normal* viewers:players
perf
place feature feature:growth* pos:block_pos
playsound sound:sound* master|music|record|weather|block|hostile|neutral|player|ambient|voice|ui* targets:players* pos:vec3* volume:float* pitch:float* minVolume:float
random value|roll range:range
recipe give|take targets:players *
recipe give|take targets:players recipe:recipe
ride target:entity mount vehicle:entity
ride target:entity dismount
return fail
return run >
return value:int
rotate target:entity rotation:rotation
rotate target:entity facing entity facingEntity:entity* eyes|feet
rotate target:entity facing facingLocation:vec3
backup* now
reload
requests* on|off
requests block|unblock who:word
restart* cancel
restart minutes:int/1/1440
say message:message
shop
save-all* flush
save-off
save-on
schedule clear function:function
schedule function function:function time:time/1* append|replace
seed
setblock pos:block_pos block:block* destroy|keep|replace|strict
settings* setting:word value:word
sethome* name:word
setworldspawn* pos:block_pos
spawn
spawnpoint* targets:players* pos:block_pos
spectate* target:entity* player:player
spreadplayers center:vec2 spreadDistance:float maxRange:float under maxHeight:int false|true targets:entities
spreadplayers center:vec2 spreadDistance:float maxRange:float false|true targets:entities
stopsound targets:players* *|master|music|record|weather|block|hostile|neutral|player|ambient|voice|ui* sound:sound
summon entity:summonable* pos:vec3* nbt:nbt
tag targets:entities list
tag targets:entities add|remove name:word
tellraw targets:players message:component
transfer hostname:word* port:int/1/65535* players:players
tick query
tick sprint stop
tick sprint time:time
time add time:time/-2147483648
time pause|resume
time query time
time query day|early_game|moon|villager_schedule* repetition
time rate rate:float/0.00001/1000
time set day|midnight|night|noon
time set time:time
time of overworld|the_end add time:time/-2147483648
time of overworld|the_end pause|resume
time of overworld|the_end query time
time of overworld|the_end query day|early_game|moon|villager_schedule* repetition
time of overworld|the_end rate rate:float/0.00001/1000
time of overworld|the_end set day|midnight|night|noon
time of overworld|the_end set time:time
time query gametime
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
whitelist list|on|off
whitelist add|remove name:word
weather clear|rain|thunder* duration:time/1
worldborder add|set distance:double* time:time
worldborder center pos:vec2
worldborder damage amount damagePerBlock:float
worldborder damage buffer distance:float
worldborder get
worldborder warning distance distance:int/0
worldborder warning time time:time
";

/// Rules that are on or off, and those with a number.
pub const FLAGS: [&str; 42] = [
    "log_admin_commands", "reduced_debug_info", "send_command_feedback",
    "block_explosion_drop_decay", "ender_pearls_vanish_on_death", "immediate_respawn", "lava_source_conversion", "limited_crafting", "mob_explosion_drop_decay",
    "projectiles_can_break_blocks", "show_advancement_messages", "show_death_messages", "spawn_monsters", "tnt_explosion_drop_decay", "water_source_conversion",
    "advance_time", "advance_weather", "allow_entering_nether_using_portals", "block_drops", "drowning_damage", "entity_drops", "fall_damage", "fire_damage", "forgive_dead_players", "freeze_damage", "global_sound_events",
    "keep_inventory", "locator_bar", "mob_drops", "mob_griefing", "natural_health_regeneration", "pvp", "raids", "spawn_mobs", "spawn_patrols",
    "spawn_phantoms", "spawn_wandering_traders", "spawn_wardens", "spawner_blocks_work", "spread_vines", "tnt_explodes", "universal_anger",
];
pub const NUMBERS: [(&str, &str); 10] = [
    ("max_command_forks", "int/0"),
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
pub const OPEN: &[&str] = &["accept", "afk", "back", "decline", "delhome", "home", "homes", "requests", "sethome", "shop", "spawn", "top", "tpa", "tpaccept", "tpdeny", "trade", "trust", "untrust", "teammsg", "tm", "trigger", "help", "list", "me", "msg", "oclaims", "oparties", "opm", "p", "tell", "w"];

#[derive(Default)]
struct Node {
    /// Without a colon a word, otherwise name and type of an argument.
    text: String,
    ends: bool,
    next: Vec<usize>,
    /// What follows is the same as after this node.
    like: Option<usize>,
}

type Added = Arc<Vec<(String, bool)>>;

/// Commands of plugins, and whether everybody may use them.
static MORE: RwLock<Option<Added>> = RwLock::new(None);
/// All commands, once somebody has asked for them.
static ALL: RwLock<Option<Arc<Vec<Node>>>> = RwLock::new(None);

/// From now on, plugins have these commands.
pub(crate) fn more(all: Vec<(String, bool)>) {
    *MORE.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(all));
    *ALL.write().unwrap_or_else(|e| e.into_inner()) = None;
}

fn added() -> Added {
    MORE.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

fn nodes() -> Arc<Vec<Node>> {
    if let Some(n) = &*ALL.read().unwrap_or_else(|e| e.into_inner()) {
        return n.clone();
    }
    let n = Arc::new(all_nodes());
    *ALL.write().unwrap_or_else(|e| e.into_inner()) = Some(n.clone());
    n
}

/// Whether everybody may use a command.
pub fn open(name: &str) -> bool {
    OPEN.contains(&name) || added().iter().any(|(l, all)| *all && l.split(' ').next().map(|w| w.trim_end_matches('*')) == Some(name))
}

/// Whether the server itself has this command.
pub(crate) fn known(name: &str) -> bool {
    let has = |l: &str| l.split(' ').next().is_some_and(|w| w.trim_end_matches('*').split('|').any(|w| w == name));
    matches!(name, "stop" | "opm" | "p") || OPEN.contains(&name) || GRAMMAR.lines().chain(crate::claims::commands::GRAMMAR.lines()).any(has)
}

/// Whether no plugin may have a command of this name: those that decide who may do what, and that stop the server.
pub(crate) fn ours(name: &str) -> bool {
    matches!(name, "stop" | "op" | "deop" | "accounts" | "invite" | "whitelist" | "settings")
}

/// Whether a plugin may write a command like this.
pub(crate) fn check(line: &str) -> Result<(), String> {
    let word = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c));
    let limit = |l: &str| l.split('/').skip(1).all(|n| n.parse::<i32>().is_ok());
    let good = |(i, w): (usize, &str)| {
        let w = w.strip_suffix('*').unwrap_or(w);
        match w.split_once(':') {
            _ if i == 0 => word(w) && w == w.to_lowercase(),
            None => w.split('|').all(word),
            Some((n, k)) => word(n) && (matches!(k, "word" | "text" | "message" | "choice" | "choices" | "bool" | "int" | "player" | "players" | "item" | "block" | "block_pos" | "dimension") || k.starts_with("int/") && limit(k)),
        }
    };
    if line.split(' ').enumerate().all(good) { Ok(()) } else { Err(format!("its command \"{line}\" is not written as commands are")) }
}

fn all_nodes() -> Vec<Node> {
    let mut all = vec![Node::default()];
    let more = added();
    // What a plugin has instead of the server's own.
    let new: rustc_hash::FxHashSet<&str> = more.iter().filter_map(|m| Some(m.0.split(' ').next()?.trim_end_matches('*'))).collect();
    let own = GRAMMAR.lines().chain(crate::claims::commands::GRAMMAR.lines()).filter_map(|l| {
        let (name, rest) = l.split_once(' ').map_or((l, ""), |(n, r)| (n, r));
        if !name.trim_end_matches('*').split('|').any(|n| new.contains(n)) {
            return Some(std::borrow::Cow::Borrowed(l));
        }
        let star = if name.ends_with('*') { "*" } else { "" };
        let left: Vec<&str> = name.trim_end_matches('*').split('|').filter(|n| !new.contains(n)).collect();
        (!left.is_empty()).then(|| format!("{}{star} {rest}", left.join("|")).trim_end().to_owned().into())
    });
    let own: Vec<_> = own.collect();
    for line in own.iter().map(|l| &**l).chain(more.iter().map(|m| m.0.as_str())).filter(|l| !l.is_empty()) {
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
}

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

/// The names of all commands that somebody may use.
pub fn names(operator: bool) -> Vec<String> {
    let nodes = nodes();
    nodes[0].next.iter().map(|c| nodes[*c].text.clone()).filter(|n| operator || open(n)).collect()
}

/// The commands for the client's chat box.
pub fn tree(operator: bool, hidden: &[String]) -> Writer {
    let nodes = nodes();
    let mut w = Writer::packet(play_out::COMMANDS);
    w.varint(nodes.len() as i32);
    for (i, n) in nodes.iter().enumerate() {
        let kind = if i == 0 { 0 } else if n.text.contains(':') { 2 } else { 1 };
        let next: Vec<usize> = n.next.iter().copied().filter(|c| i != 0 || (operator || open(&nodes[*c].text)) && !hidden.contains(&nodes[*c].text)).collect();
        let arg = n.text.split_once(':');
        let helper = arg.and_then(|a| match a.1 {
            "loot" | "bar" | "bar_name" | "deed" | "recipe" | "sound" | "growth" | "holder" | "holders" | "function" | "predicate" | "modifier" | "dialog" => Some(0),
            "choice" | "choices" => Some(0),
            "summonable" => Some(2),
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
                helper.iter().for_each(|h| _ = w.varint(*h));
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
        "block_pos" => _ = w.varint(1),
        "blocks" => _ = w.varint(2),
        "block" => _ = w.varint(3),
        "bool" => _ = w.varint(4),
        "component" => _ = w.varint(6),
        "dimension" => _ = w.varint(10),
        "double" => _ = w.varint(11).u8(0),
        "entities" => _ = w.varint(12).u8(0),
        "entity" => _ = w.varint(12).u8(1),
        "players" => _ = w.varint(12).u8(2),
        "player" => _ = w.varint(12).u8(3),
        "float" => _ = w.varint(15).u8(1).f32(more.split('/').next().and_then(|n| n.parse().ok()).unwrap_or(0.0)),
        "gamemode" => _ = w.varint(19),
        "text" | "choices" => _ = w.varint(20),
        "range" => _ = w.varint(23),
        "int" => {
            w.varint(24).u8(!limits.is_empty() as u8 | ((limits.len() > 1) as u8) << 1);
            limits.iter().for_each(|n| _ = w.i32(*n));
        }
        "filter" => _ = w.varint(25),
        "slot" => _ = w.varint(26),
        "item" => _ = w.varint(28),
        "message" => _ = w.varint(33),
        "nbt" => _ = w.varint(34),
        "tag" => _ = w.varint(36),
        "path" => _ = w.varint(35),
        "resource" => _ = w.varint(43).str(&format!("minecraft:{more}")),
        "summonable" => _ = w.varint(43).str("minecraft:entity_type"),
        "loot" | "bar" | "bar_name" | "deed" | "recipe" | "sound" | "growth" | "function" | "predicate" | "modifier" | "dialog" | "id" => _ = w.varint(44),
        "slots" => _ = w.varint(27),
        "particle" => _ = w.varint(40),
        "objective" => _ = w.varint(37),
        "criteria" => _ = w.varint(38),
        "operation" => _ = w.varint(39),
        "holder" => _ = w.varint(48).bool(false),
        "holders" => _ = w.varint(48).bool(true),
        "display" => _ = w.varint(49),
        "style" => _ = w.varint(51),
        "team" => _ = w.varint(54),
        "colour" => _ = w.varint(55),
        "known" => _ = w.varint(45).str(&format!("minecraft:{more}")),
        "rotation" => _ = w.varint(47),
        "axes" => _ = w.varint(53),
        "time" => _ = w.varint(58).u8(1).i32(limits.first().copied().unwrap_or(0)),
        "vec2" => _ = w.varint(60).bool(true),
        "vec3" => _ = w.varint(61).bool(true),
        // For a choice, plugins have proposals.
        "word" | "choice" => _ = w.varint(62),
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
    GRAMMAR.lines().chain(crate::claims::commands::GRAMMAR.lines()).chain(added().iter().map(|m| m.0.as_str())).filter(|l| !l.is_empty()).map(line).collect::<Vec<_>>().join("\n")
}

/// The first word after the end of a command, if nothing can stand there.
pub fn beyond(line: &str) -> Option<&str> {
    let nodes = nodes();
    let words: Vec<&str> = line.split_whitespace().collect();
    let unclosed = |w: &&str| {
        let n = |c: char| w.matches(c).count();
        n('"') % 2 != 0 || n('\'') % 2 != 0 || n('{') != n('}') || n('[') != n(']')
    };
    // Texts and contents with spaces are left to whoever reads them.
    if words.iter().any(unclosed) {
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
            let n = nodes[node].like.unwrap_or(node);
            // `/tp` also takes a dimension, and what everybody may use reads its own words.
            if n == 0 && (matches!(word, "tp" | "teleport") || open(word)) {
                return None;
            }
            let next = &nodes[n].next;
            let named = next.iter().find(|n| nodes[**n].text == word);
            if let Some(n) = named {
                then.push((*n, i + 1));
                continue;
            }
            let before = then.len();
            for n in next {
                match nodes[*n].text.split_once(':') {
                    None => {}
                    Some((_, "message" | "component" | "text" | "choices" | "nbt" | "style")) => return None,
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

/// Whether a plugin knows what may come next here.
pub fn asks_plugins(line: &str, operator: bool) -> bool {
    let name = line.trim_start_matches('/').split(' ').next().unwrap_or_default();
    added().iter().any(|(l, all)| (*all || operator) && l.contains(":choice") && l.split(' ').next().map(|w| w.trim_end_matches('*')) == Some(name))
}

/// Those of some words that go on what is typed, for the client.
pub fn words(id: i32, line: &str, mut all: Vec<String>) -> Writer {
    let start = line.rfind(' ').map_or(0, |i| i + 1);
    let typed = line[start..].to_lowercase();
    all.retain(|w| !w.is_empty() && w.to_lowercase().starts_with(&typed));
    all.truncate(1000);
    let units = |s: &str| s.encode_utf16().count() as i32;
    let mut p = Writer::packet(play_out::COMMAND_SUGGESTIONS);
    p.varint(id).varint(units(&line[..start])).varint(units(&line[start..])).varint(all.len() as i32);
    all.iter().for_each(|f| _ = p.str(f).bool(false));
    p
}

/// Completes the last word for clients that do not know the possibilities themselves.
pub fn suggest(w: &World, by: i32, id: i32, line: &str) -> Writer {
    let (start, found) = find(w, by, line, false);
    let units = |s: &str| s.encode_utf16().count() as i32;
    let mut p = Writer::packet(play_out::COMMAND_SUGGESTIONS);
    p.varint(id).varint(units(&line[..start])).varint(units(&line[start..])).varint(found.len() as i32);
    found.iter().for_each(|f| _ = p.str(f).bool(false));
    p
}

/// What the last word of a line in the console may become. There is no client that knows most of it.
pub fn complete(w: &World, line: &str) -> Vec<String> {
    let mut all = find(w, 0, line, true).1;
    all.iter_mut().for_each(|s| *s = s.trim_start_matches("minecraft:").to_owned());
    // Those that go on what is typed come before those that only have it inside.
    let typed = line.rsplit(' ').next().unwrap_or_default().trim_start_matches('/').trim_start_matches("minecraft:");
    all.sort_by_key(|s| !s.starts_with(typed));
    all
}

/// What clients work out by themselves.
fn common(w: &World, kind: &str, found: &mut Vec<String>) {
    let d = vs_data::data();
    match kind.split_once('/').unwrap_or((kind, "")) {
        ("players" | "player" | "entities" | "entity", _) => found.extend(w.env.board.online.iter().cloned().chain(["@a", "@e", "@n", "@p", "@r"].map(str::to_owned))),
        // Names are asked for wherever any word would do.
        ("word", _) => found.extend(w.env.board.online.iter().cloned()),
        ("item" | "filter", _) => found.extend(d.items.iter().map(|i| i.name.clone())),
        ("block" | "blocks", _) => found.extend(d.blocks.iter().map(|b| b.name.clone())),
        ("bool", _) => found.extend(["true", "false"].map(str::to_owned)),
        ("gamemode", _) => found.extend(["survival", "creative", "adventure", "spectator"].map(str::to_owned)),
        ("dimension", _) => found.extend(["overworld", "the_nether", "the_end"].map(str::to_owned)),
        ("summonable", _) => found.extend(d.entries("entity_type").iter().map(|n| n.to_string())),
        ("resource" | "known", of) => found.extend(d.entries(of).iter().map(|n| n.to_string())),
        _ => {}
    }
}

fn find(w: &World, by: i32, line: &str, console: bool) -> (usize, Vec<String>) {
    let nodes = nodes();
    let start = line.rfind(' ').map_or(0, |i| i + 1);
    let typed = line[start..].trim_start_matches(if console && start == 0 { "/" } else { "" }).trim_start_matches("minecraft:");
    let mut at = vec![0];
    for word in line[..start].trim_start_matches('/').split_whitespace() {
        let next = |n: &usize| nodes[nodes[*n].like.unwrap_or(*n)].next.clone();
        let all: Vec<usize> = at.iter().flat_map(next).collect();
        let named: Vec<usize> = all.iter().copied().filter(|n| nodes[*n].text == word).collect();
        at = if named.is_empty() { all.into_iter().filter(|n| nodes[*n].text.contains(':')).collect() } else { named };
    }
    let mut found: Vec<String> = Vec::new();
    if console && start == 0 {
        found.push("stop".into());
    }
    for n in at.iter().flat_map(|n| &nodes[nodes[*n].like.unwrap_or(*n)].next) {
        if let Some((_, kind)) = nodes[*n].text.split_once(':').filter(|_| console) {
            common(w, kind, &mut found);
        }
        match nodes[*n].text.split_once(':') {
            None => found.push(nodes[*n].text.clone()),
            Some((_, "objective")) if line.trim_start_matches('/').starts_with("trigger") => {
                let me = w.entities.get(by).and_then(|e| e.player()).map(|p| p.profile.uuid);
                found.extend(w.env.board.open.iter().filter(|o| Some(o.1) == me).map(|o| o.0.clone()));
            }
            Some((_, "objective")) => found.extend(w.env.board.objectives.iter().cloned()),
            Some((_, "criteria")) => found.extend(crate::score::Goal::all_names()),
            Some((_, "bar")) => found.extend(w.env.board.bars.iter().cloned()),
            Some((_, "team")) => found.extend(w.env.board.team_names().map(str::to_owned)),
            Some((_, "holder" | "holders")) => found.extend(w.env.board.online.iter().cloned().chain(["@a", "@e", "@n", "@p", "@r", "@s"].map(str::to_owned))),
            Some((_, "deed")) => found.extend(crate::advance::names().map(crate::packs::full)),
            Some((_, "recipe")) => found.extend(crate::book::names().map(crate::packs::full)),
            Some((_, "growth")) => found.extend(crate::feature::all_named().iter().map(|n| format!("minecraft:{n}"))),
            Some((_, "sound")) => found.extend(vs_data::data().entries("sound_event").iter().map(|n| format!("minecraft:{}", n.trim_start_matches("minecraft:")))),
            Some((_, "function")) => found.extend(crate::packs::library().names()),
            Some((_, "predicate")) => found.extend(crate::pred::names().map(str::to_owned)),
            Some((_, "modifier")) => found.extend(crate::loot::modifiers().map(crate::packs::full)),
            Some((_, "dialog")) => found.extend(vs_data::data().entries("dialog").iter().map(|n| crate::packs::full(n))),
            Some((_, "loot")) => found.extend(crate::loot::names().map(crate::packs::full)),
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
    (start, found)
}
