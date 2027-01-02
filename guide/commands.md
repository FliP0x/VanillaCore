# Commands

[← Guide](README.md)

In the game, commands start with `/`. In the server window, leave it out. `<…>` is something you fill in, `[…]` can be left out.

## For everybody

| Command | What it does |
|---|---|
| `/help`, `/list` | All commands; who is online |
| `/sethome [name]`, `/home [name]` | Remembers a place, and takes you there |
| `/homes`, `/delhome [name]` | Lists your homes, or removes one |
| `/spawn`, `/back` | To the start of the world; to where you died or came from |
| `/tpa <player>` | Asks whether you may come |
| `/trade <player>` | Asks somebody near you to trade |
| `/accept`, `/decline` | Answers the latest request |
| `/requests on`, `off`, `block <player>`, `unblock <player>` | Who may ask you |
| `/shop` | Makes or changes a shop in the chest you look at |
| `/trust <player> [level]`, `/untrust <player>` | Who may use your land. Levels: `doors`, `chests`, `shops`, `everything` |
| `/msg <player> <text>`, `/me <text>` | Whispers (also `/tell` and `/w`); says what you do |
| `/p [text]` | Writes to your party. Without text, it switches your chat to the party and back |
| `/afk` | Marks you as away |
| `/top [time, mined, kills, walked or deaths]` | Rankings |

### Land: `/oclaims`

| Command | What it does |
|---|---|
| `/oclaims about [player]` | How much land somebody has |
| `/oclaims claim [radius]`, `/oclaims unclaim [radius]` | Claims the chunk you stand in, or gives it up. A radius from 0 to 5 takes those around it too |
| `/oclaims forceload`, `/oclaims unforceload` | Keeps this chunk running while nobody is near, or no longer |
| `/oclaims name <text>`, `/oclaims colour <33AAFF>` | Name and colour on the map |
| `/oclaims allow <what> <true or false>` | Allows `explosions`, `mob_griefing`, `fire_spread`, `fire_damage` or `raids` on your land |
| `/oclaims clear confirm` | Gives up **all** your land |

### Parties: `/oparties`

| Command | What it does |
|---|---|
| `/oparties about` | Shows your party |
| `/oparties create`, `/oparties name <text>` | Starts a party; renames it |
| `/oparties invite <player>`, `/oparties join` | Invites somebody; accepts an invite |
| `/oparties leave`, `/oparties kick <player>` | Leaves; removes somebody |
| `/oparties rank <rank> <player>` | Ranks: `member`, `claimer`, `moderator`, `admin` |
| `/oparties ally add <player>`, `/oparties ally remove <player>` | Adds or removes the party of that player as an ally |
| `/oparties transfer <player> confirm`, `/oparties destroy confirm` | Hands the party over; ends it |

## For operators

### Running the server

| Command | What it does |
|---|---|
| `/dashboard [page]` | [All settings](server.md#settings) |
| `/settings [name value]` | The same as text, also in the server window |
| `/perf` | Shows how much the server has to do |
| `/backup`, `/backup now` | Shows the last backups; makes one |
| `/history`, `/undo` | [Who did what, and undoing it](server.md#who-did-that-undo-griefing) |
| `/restart [minutes]`, `/restart cancel` | Restarts the server, or calls it off |
| `/invite …`, `/accounts …` | [Who may join](friends.md#managing-players) |
| `/kick <player> [reason]`, `/ban <player> [reason]`, `/unban <player>`, `/banlist` | Throws players out and lets them back in |
| `/discord`, `/discord test`, `/discord unlink` | [Messages in Discord](server.md#messages-in-discord) |
| `/oclaims server-claim-mode`, `/oclaims player-claim-mode` | Claims for the server, or for yourself again |
| `/oclaims admin-mode` | Ignores all claims, until you type it again |
| `/plugins`, `/plugins check [file]` | [Lists plugins](plugins.md); says what will work in them, without running them |
| `/version` | Which version is running |

`stop` and `discord link` only work in the server window.

### From Vanilla

These work as you know them:

`advancement`, `attribute`, `bossbar`, `clear`, `clone`, `damage`, `data`, `datapack`, `deop`, `dialog`, `difficulty`, `effect`, `enchant`, `execute`, `experience` (`xp`), `fill`, `fillbiome`, `forceload`, `function`, `gamemode`, `gamerule`, `give`, `item`, `kill`, `loot`, `op`, `particle`, `playsound`, `random`, `recipe`, `return`, `ride`, `rotate`, `save-all`, `save-off`, `save-on`, `say`, `schedule`, `scoreboard`, `seed`, `setblock`, `setworldspawn`, `spawnpoint`, `spectate`, `spreadplayers`, `stopsound`, `summon`, `tag`, `team`, `teammsg` (`tm`), `tellraw`, `tick`, `time`, `title`, `tp` (`teleport`), `transfer`, `trigger`, `weather`, `whitelist`, `worldborder`

These can't do everything yet:

| Command | What is missing |
|---|---|
| `locate` | Finds structures, but no biomes |
| `place` | Only `feature` |
| `datapack` | Only `list` |

These don't exist yet: `ban-ip`, `compute`, `defaultgamemode`, `fetchprofile`, `pardon-ip`, `posteffect`, `publish`, `setidletimeout`, `stopwatch`, `swing`, `waypoint`.
