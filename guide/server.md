# Running the server

[← Guide](README.md)

## Start and stop

- **Start:** `start.bat`. The server opens a window that shows how it is doing, with a console and pages for the [whitelist](friends.md) and the settings. Click a player to send a message, teleport, kick or ban.
- **Stop:** the **Stop** button, or type `stop`. This saves the world.
- **Closing the window** only hides it. The server goes on, as an icon next to the clock: click it to get the window back. You can change that in the settings.
- **Without a window:** `start.bat -nogui`. Closing the console then saves and stops the server.
- **Restart:** `restart`, or `restart 10` for in ten minutes. Players are warned. `restart cancel` calls it off.

In the server window you type commands without `/`.

## Settings

Open **Settings** in the server window, or type `/dashboard` in the game. It works without a mod, needs an operator, and changes take effect at once unless a setting says otherwise. In the server window, `settings` lists everything, and `settings graves true` changes one.

They are kept in `settings.json`. If you edit the file yourself, stop the server first.

<details>
<summary><b>World</b></summary>

| Name | What it does | Default | Possible |
|---|---|---|---|
| `view_distance` | **View distance.** How far players can see, in chunks (1 chunk is 16 blocks). Higher needs more memory and a faster connection. | 16 | 4 to 32 |
| `simulation_distance` | **Simulation distance.** How close a player must be for mobs to move and crops to grow, in chunks. Higher is more work for the server. | 10 | 4 to 16 |
| `spawn_mobs` | **Mobs.** Animals and monsters appear by themselves. | on | on, off |
| `achievements` | **Achievements.** Players can earn Minecraft's advancements. | on | on, off |
| `sleep_percent` | **Players needed in bed.** How many percent of the players must sleep to skip the night. 0: one is enough. 101: nights can't be skipped. | 100 | 0 to 101 |
| `pregenerate` | **Prepare the land around the spawn.** Makes this many chunks in each direction while nobody plays, so exploring runs smoothly later. 0: off. | 64 | 0 to 256 |
| `lag_guard` | **Lag protection.** If the server can't keep up, it lowers the simulation distance by itself until things run well again. | on | on, off |
| `lag_limit` | **Lag protection: too slow from.** Steps in when the average tick takes longer than this, in milliseconds. Above 50 the game runs in slow motion. | 50 | 20 to 200 |
| `lag_seconds` | **Lag protection: wait.** How many seconds the server must be too slow before the protection steps in. | 30 | 5 to 600 |
| `lag_least` | **Lag protection: lowest distance.** It never lowers the simulation distance below this many chunks. | 4 | 2 to 16 |

</details>

<details>
<summary><b>Players</b></summary>

| Name | What it does | Default | Possible |
|---|---|---|---|
| `whitelist` | **Whitelist.** On: only players you have added can join. Off: anybody with a Minecraft account can. | on | on, off |
| `welcome` | **Welcome message.** Tells new players the most important keys and how to claim land. | on | on, off |
| `starter_kit` | **Starter kit.** New players start with a few items. Which ones is set in the file settings.json. | off | on, off |
| `afk_minutes` | **Away after.** Minutes without touching a key or the mouse until a player counts as away (AFK). 0: never. | 5 | 0 to 120 |
| `afk_tab` | **Show who is away.** Marks away players in the player list (Tab key). | on | on, off |
| `afk_sleep` | **Ignore away players at night.** The night can be skipped even if away players are not in bed. | on | on, off |
| `afk_kick` | **Disconnect away players after.** Minutes a player may be away before being disconnected. 0: never. | 0 | 0 to 600 |
| `tab_time` | **Player list: playing time.** Shows in the player list (Tab key) how long everybody has played. | on | on, off |
| `tab_deaths` | **Player list: deaths.** Shows in the player list how often everybody has died. | on | on, off |
| `tab_ping` | **Player list: ping.** Shows in the player list how fast everybody's connection is. | on | on, off |
| `top` | **Rankings.** Players can type /top to see who has played longest, mined most and so on. | on | on, off |
| `graves` | **Graves.** When you die, your items wait at that spot, and only you can take them. Off: they drop on the ground as usual. | off | on, off |
| `grave_hours` | **Graves last.** Hours until a grave drops its items on the ground. 0: it stays forever. | 0 | 0 to 240 |

</details>

<details>
<summary><b>Land</b></summary>

| Name | What it does | Default | Possible |
|---|---|---|---|
| `claim_protection` | **Protect claimed land.** Only the owner and people they trust can build and open chests on claimed land. | on | on, off |
| `claim_loading` | **Always-running land.** Farms on chunks a player has marked as "force-loaded" keep going while nobody is near. | on | on, off |
| `chest_search` | **Search in chests.** Players with Voxspire Suite can search all chests on their own land for an item. | on | on, off |
| `craft_chests` | **Craft from chests.** Players with Voxspire Suite can craft with items from nearby chests on their own land. | on | on, off |
| `craft_reach` | **Craft from chests: distance.** How many blocks away those chests may be. | 16 | 4 to 64 |
| `shops` | **Shops.** Players can turn a chest on their land into a shop with /shop. | on | on, off |

</details>

<details>
<summary><b>Travel</b></summary>

| Name | What it does | Default | Possible |
|---|---|---|---|
| `homes` | **Homes.** Players can save places with /sethome and return with /home. | on | on, off |
| `home_limit` | **Homes per player.** How many places each player can save. | 3 | 1 to 50 |
| `waystones` | **Waystones.** Players can travel between lodestones that have been given a name. | on | on, off |
| `spawn_command` | **/spawn.** Brings players back to the spawn. | on | on, off |
| `back_command` | **/back.** Brings players to where they died or last travelled from. | on | on, off |
| `tpa_command` | **/tpa.** Players can ask to teleport to another player, who has to agree. | on | on, off |
| `travel_wait` | **Stand still before travelling.** Seconds a player must stand still before /home, /spawn and the like take effect. | 3 | 0 to 30 |
| `travel_pause` | **Wait between journeys.** Seconds until a player can travel again. | 30 | 0 to 3600 |

</details>

<details>
<summary><b>Extras</b></summary>

| Name | What it does | Default | Possible |
|---|---|---|---|
| `sorting` | **Sort buttons.** Players with Voxspire Suite can sort chests and their inventory with a click. | on | on, off |
| `appleskin` | **Food details for AppleSkin.** Sends exact hunger values to players who use the mod AppleSkin. | on | on, off |
| `death_info` | **Death details.** Players with Voxspire Suite see on the map what they dropped when they died and how long it still lies there. | on | on, off |
| `trading` | **Trading.** Two players close to each other can swap items safely in a window. | on | on, off |
| `pings` | **Pings.** Players with Voxspire Suite can point out a place to their party with a key. | on | on, off |
| `look_info` | **What's inside.** Voxspire Suite shows how full a chest or furnace is when a player looks at it. | on | on, off |
| `structures` | **Structures on the map.** Villages, temples and the like show up on the map of Voxspire Suite once a player has been there. | on | on, off |
| `tree_felling` | **Fell whole trees.** Hold a key while chopping, and the whole tree comes down. Needs Voxspire Suite. | on | on, off |
| `vein_mining` | **Mine whole veins.** Hold a key while mining, and all connected ore breaks. Needs Voxspire Suite. | on | on, off |
| `vein_limit` | **Trees and veins: most blocks.** How many blocks can break at once that way. | 64 | 2 to 512 |
| `party_chat` | **Party chat.** Players can write to their party only, with /p. | on | on, off |
| `double_doors` | **Double doors.** Both halves open together. Sneak to open just one. | on | on, off |
| `sitting` | **Sit on stairs and slabs.** Click them with an empty hand to sit down. | on | on, off |
| `harvest` | **Easy harvest.** Right-click ripe crops to harvest and replant them. | on | on, off |

</details>

<details>
<summary><b>Server</b></summary>

| Name | What it does | Default | Possible |
|---|---|---|---|
| `cores` | **Processor cores.** How many cores the server may use. 0: all of them. Counts from the next start. | 0 | 0 to 256 |
| `backups` | **Automatic backups.** Saves a copy of the world regularly while somebody plays, and when the server stops. | on | on, off |
| `backup_minutes` | **Time between backups.** In minutes. | 30 | 5 to 240 |
| `history` | **Block history.** Remembers who changed which block or chest, so you can look it up with /history and take it back with /undo. | on | on, off |
| `history_days` | **Block history: days.** How many days it goes back. | 14 | 1 to 90 |
| `restart` | **Daily restart.** Restarts the server once a day. Players are warned before. | off | on, off |
| `restart_hour` | **Daily restart: hour.** The hour of the day, from 0 to 23. | 4 | 0 to 23 |
| `window_hides` | **Closing the window only hides it.** The server keeps running as an icon next to the clock. Off: closing the window stops the server. | on | on, off |
| `discord_chat` | **Discord: chat.** Copies the chat to your Discord channel. All Discord settings need a channel, set up with "discord link". | on | on, off |
| `discord_joins` | **Discord: joining and leaving.** Tells the channel who comes and goes. | on | on, off |
| `discord_deaths` | **Discord: deaths.** Tells the channel when somebody dies. | on | on, off |
| `discord_achievements` | **Discord: achievements.** Tells the channel when somebody earns one. | on | on, off |
| `discord_server` | **Discord: server.** Tells the channel when the server starts and stops. | on | on, off |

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

Backups on the same disk don't help if the disk breaks. Copy the folder somewhere else now and then, or set `backup_folder`. They contain the world, not `settings.json` and `players.json`, so copy those too.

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
4. Start it. If the release is for a newer Minecraft, it gets the new game data first and then brings your world up to date. Before that it keeps a whole copy of the world as it was.
5. Give your players the new `voxspire-suite.jar` if the release says so.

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
| `players.json` | Who may join, and who is an operator |
| `accounts.json`, `accounts.key` | Only with `--login invite`: accounts and the server's secret key. **Never give them away** |
| `plugins` | Your [plugins](plugins.md) and their settings |
| `paper-support` | What Paper plugins need. The part `made` in it can be made again |
| `logs` | What happened. `latest.log` is the newest, and 30 older ones are kept |
| `data` | Game data, made at the first start. Can be made again |

## Options for the start

They go behind `start.bat`. Most people never need them.

| Option | What it does |
|---|---|
| `--seed <number>` | Seed for a new world |
| `--world <folder>` | Uses another world |
| `--flat true` | Makes a new world flat |
| `--backups <folder>`, `--no-backups` | Another place for backups, or none |
| `--log-folder <folder>`, `--no-log` | Another place for logs, or none |
| `--settings-file <file>`, `--accounts-file <file>` | Other files for settings and accounts |
| `--login mojang`, `invite` or `none` | How players show who they are: [with their account](friends.md), with an invite and a password, or not at all (without internet) |
| `--listen <address:port>` | Where the server waits for players, such as `0.0.0.0:25566` for another port |

> [!WARNING]
> With `--login none` nobody is checked, and everybody is an operator. That is only for playing alone without internet, so only this computer can join then. Never combine it with `--listen`.
