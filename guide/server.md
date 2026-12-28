# Running the server

[← Guide](README.md)

## Start and stop

- **Start:** `start.bat` for yourself, `start-for-friends.bat` to [play with friends](friends.md).
- **Stop:** type `stop` in the server window. This saves the world. Don't just close the window.
- **Restart:** `restart`, or `restart 10` for in ten minutes. Players are warned. `restart cancel` calls it off.

In the server window you type commands without `/`.

## Settings

Type `/dashboard` in the game. It works without a mod, needs an operator, and changes take effect at once unless a setting says otherwise. In the server window, `settings` lists everything, and `settings graves true` changes one.

They are kept in `settings.json`. If you edit the file yourself, stop the server first.

<details>
<summary><b>World</b></summary>

| Name | What it does | Default | Possible |
|---|---|---|---|
| `view_distance` | Render distance | 16 | 4 to 32 |
| `simulation_distance` | Simulation distance | 10 | 4 to 16 |
| `spawn_mobs` | Natural mob spawning | on | on, off |
| `achievements` | Achievements | on | on, off |
| `sleep_percent` | Percent of players who must sleep (101: nights stay) | 100 | 0 to 101 |
| `pregenerate` | Chunks around the spawn to make ready while nobody plays (0: none) | 64 | 0 to 256 |
| `lag_guard` | Lag protection: shorter simulation distance while the server is too slow | on | on, off |
| `lag_limit` | Lag protection: average milliseconds per tick that are too many | 50 | 20 to 200 |
| `lag_seconds` | Lag protection: seconds it has to stay that way | 30 | 5 to 600 |
| `lag_least` | Lag protection: shortest simulation distance | 4 | 2 to 16 |

</details>

<details>
<summary><b>Players</b></summary>

| Name | What it does | Default | Possible |
|---|---|---|---|
| `welcome` | Tell new players the keys and how to claim land | on | on, off |
| `starter_kit` | Starter kit for new players | off | on, off |
| `afk_minutes` | Minutes without a key or mouse until somebody is away (0: never) | 5 | 0 to 120 |
| `afk_tab` | Mark players who are away in the player list | on | on, off |
| `afk_sleep` | The night does not wait for players who are away | on | on, off |
| `afk_kick` | Minutes away until they are disconnected (0: never) | 0 | 0 to 600 |
| `tab_time` | Player list: time played | on | on, off |
| `tab_deaths` | Player list: deaths | on | on, off |
| `tab_ping` | Player list: ping | on | on, off |
| `top` | Rankings with /top | on | on, off |
| `graves` | Graves: what you had floats where you died, for you only | off | on, off |
| `grave_hours` | Hours until a grave falls apart (0: never) | 0 | 0 to 240 |

</details>

<details>
<summary><b>Land</b></summary>

| Name | What it does | Default | Possible |
|---|---|---|---|
| `claim_protection` | Protect claimed land | on | on, off |
| `claim_loading` | Keep force-loaded claims running | on | on, off |
| `chest_search` | Searching the chests on your own land | on | on, off |
| `craft_chests` | Crafting with what is in the chests on your own land | on | on, off |
| `craft_reach` | Crafting: how many blocks away the chests may be | 16 | 4 to 64 |
| `shops` | Shops in chests on claimed land | on | on, off |

</details>

<details>
<summary><b>Travel</b></summary>

| Name | What it does | Default | Possible |
|---|---|---|---|
| `homes` | Travelling with /home | on | on, off |
| `home_limit` | Homes for each player | 3 | 1 to 50 |
| `waystones` | Travelling between waystones (named lodestones) | on | on, off |
| `spawn_command` | /spawn | on | on, off |
| `back_command` | /back to where you died or came from | on | on, off |
| `tpa_command` | /tpa to other players, if they agree | on | on, off |
| `travel_wait` | Seconds to stand still before travelling | 3 | 0 to 30 |
| `travel_pause` | Seconds between two journeys | 30 | 0 to 3600 |

</details>

<details>
<summary><b>Extras</b></summary>

| Name | What it does | Default | Possible |
|---|---|---|---|
| `sorting` | Sorting buttons (needs Voxspire Suite) | on | on, off |
| `appleskin` | Exact saturation for AppleSkin | on | on, off |
| `death_info` | What you dropped where you died, and for how long | on | on, off |
| `trading` | Trading between players who are close to each other | on | on, off |
| `pings` | Showing the party a place with a key | on | on, off |
| `look_info` | Showing how full furnaces and chests are that you look at | on | on, off |
| `structures` | Showing structures on the map once you have been there | on | on, off |
| `tree_felling` | Felling whole trees while a key is held | on | on, off |
| `vein_mining` | Mining whole veins while a key is held | on | on, off |
| `vein_limit` | Blocks at once when felling and mining | 64 | 2 to 512 |
| `party_chat` | Talking to the party only, with /p | on | on, off |
| `double_doors` | Double doors open together (sneak to open one) | on | on, off |
| `sitting` | Sitting on stairs and slabs with a click of the empty hand | on | on, off |
| `harvest` | Harvesting and replanting ripe crops with a right-click | on | on, off |

</details>

<details>
<summary><b>Server</b></summary>

| Name | What it does | Default | Possible |
|---|---|---|---|
| `cores` | Processor cores to use (0: all), from the next start on | 0 | 0 to 256 |
| `backups` | Backups of the world | on | on, off |
| `backup_minutes` | Minutes between backups | 30 | 5 to 240 |
| `history` | Remember changes to blocks and chests (/history, /undo) | on | on, off |
| `history_days` | Days to remember them | 14 | 1 to 90 |
| `restart` | Restart every day | off | on, off |
| `restart_hour` | Hour of the restart | 4 | 0 to 23 |
| `discord_chat` | Discord: chat | on | on, off |
| `discord_joins` | Discord: who comes and goes | on | on, off |
| `discord_deaths` | Discord: deaths | on | on, off |
| `discord_achievements` | Discord: achievements | on | on, off |
| `discord_server` | Discord: server starts and stops | on | on, off |

</details>

### Only in the file

These are not in the dashboard. Stop the server, add the line to `settings.json`, and start again.

| Name | Example | What it does |
|---|---|---|
| `backup_folder` | `"E:/Backups"` | Keeps backups in another place, best on another disk |
| `starter_items` | `"stone_axe, bread 16, torch 32"` | What the starter kit contains |

## Backups

While somebody plays, the server makes a backup every 30 minutes, and another one when it stops, in the folder `backups`. Each stores only what changed, so they stay small. The server keeps all backups of the last day, then one a day for two weeks, then one a week for three months.

- `backup` shows the last ones, `backup now` makes one at once.
- **Bring one back:** stop the server, double-click `restore.bat` and type the number of a backup. The world of today is not deleted, only renamed.

Backups on the same disk don't help if the disk breaks. Copy the folder somewhere else now and then, or set `backup_folder`. They contain the world, not `settings.json`, `accounts.json` and `accounts.key`, so copy those too.

## Who did that? Undo griefing

The server remembers changes to blocks and chests for 14 days.

| Command | What it does |
|---|---|
| `/history` | What happened to the block or chest you look at |
| `/history 20 2h` | Everything within 20 blocks in the last 2 hours |
| `/history 20 2h Michael` | Only what Michael did |
| `/undo 20 2h Michael` | Shows what an undo would put back. **Nothing changes yet** |
| `/undo confirm` | Does it |
| `/undo revert` | Takes your undo back |

Times are written like `30m`, `2h` or `3d`. The radius goes up to 128 blocks.

An undo doesn't create items out of nothing: what was taken is collected again from where it went. What can't be found is left out. `/undo confirm all` puts it back anyway, so those items may then exist twice.

## When the server is slow

- `/perf` shows the numbers at the side of the screen. Above 50 ms per tick, the game slows down.
- With Voxspire Suite, operators can press **Lag** on the world map to see which chunks take the time.
- **Lag protection** shortens the simulation distance by itself while the server is too slow, and tells the operators.
- You can lower `simulation_distance` and `view_distance` yourself.
- `cores` limits how many processor cores the server uses, for example if you play on the same computer. `0` means all.

## Messages in Discord

The server can write chat, deaths, achievements and who comes and goes to a Discord channel. It doesn't read anything from there.

1. In Discord, open the channel's settings → **Integrations** → **Webhooks** → **New Webhook** → **Copy Webhook URL**.
2. In the **server window**, type `discord link` and paste the address behind it.
3. `discord test` sends a message to try it.

The address is a secret, because whoever has it can write in your channel. `discord unlink` ends the connection.

## A new world, or another seed

The seed is chosen when a world is made and can't be changed later. For a new world, stop the server and rename the folder `world`. The next start makes a new one.

For your own seed, open a command prompt in the server's folder and start it like this. The seed has to be a number:

```
start.bat --seed 12345
```

## Update

1. Type `stop` in the server window.
2. Unpack the new version.
3. Copy everything from it into your old folder and replace the files. Your world, settings and accounts are not part of the download, so they stay.
4. Give your players the new `voxspire-suite.jar` if the release says so.

Make a copy of the whole folder first. This is an early version.

### From VanillaCore

Voxspire is the new name of VanillaCore. Your world, backups, settings and accounts work as before.

1. Update as above, and delete `vc-server.exe` afterwards.
2. Every player has to replace the mod: remove `vanillasuite.jar`, add `voxspire-suite.jar`. Maps, markers, settings, keys and logins are taken over. Nobody needs a new invite.
3. Invites that nobody has used yet stop working. Make new ones.

## Your files

| File or folder | What it is |
|---|---|
| `world` | Your world |
| `backups` | Backups of it |
| `settings.json` | Your settings. **Contains the Discord address, if you have set one** |
| `accounts.json`, `accounts.key` | Players and the server's secret key. **Never give them away** |
| `logs` | What happened. `latest.log` is the newest, and 30 older ones are kept |
| `data` | Game data, made at the first start. Can be made again |

## Options for the start

They go behind `start.bat` or `start-for-friends.bat`. Most people never need them.

| Option | What it does |
|---|---|
| `--seed <number>` | Seed for a new world |
| `--world <folder>` | Uses another world |
| `--flat true` | Makes a new world flat |
| `--backups <folder>`, `--no-backups` | Another place for backups, or none |
| `--log-folder <folder>`, `--no-log` | Another place for logs, or none |
| `--settings-file <file>`, `--accounts-file <file>` | Other files for settings and accounts |
| `--listen <address:port>` | Where the server waits for players, such as `0.0.0.0:25566` for another port |

> [!WARNING]
> Never open the server to others with `--accounts false`. Anybody could join under any name, and everybody would be an operator.
