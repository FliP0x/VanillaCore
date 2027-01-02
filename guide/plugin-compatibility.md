# Plugin compatibility

[← Guide](README.md)

Which Paper plugins run on Voxspire, and how well. We tested **175 plugins** from Modrinth, most of them chosen because many servers use them.

**Tested on** January 2, 2027, with the version that became Voxspire 0.1.0-alpha.3 and Minecraft 26.4.1, and compared with a real Paper server (26.4.1, build 94).

| | Plugins | What it means |
|---|---:|---|
| ✅ **Flawless** | 32 | We used what the plugin is made for, and everything we tried came out as on Paper |
| 🟢 **Good** | 109 | It starts and keeps running, its commands answer, and it shows no errors. We didn't try everything it does |
| 🟡 **OK** | 5 | It runs, but something is missing or it complains |
| ❌ **Doesn't work** | 7 | 6 of these 7 don't work on Paper 26.4.1 either |
| ⚪ **Not known** | 22 | It needs something that our test didn't have |

> [!IMPORTANT]
> "Good" doesn't promise that every feature works. Support for plugins is new and experimental, so **try a plugin on a copy of your world first**. If you use one, [tell us how it went](https://github.com/FliP0x/Voxspire/issues): the name and version of the plugin, and what worked or didn't.

Plugins were tested one at a time, with a simulated player. Plugins that aren't listed may work as well. `plugins check` in the server window looks into a plugin and says what to expect, without running it. [How to install plugins](plugins.md)

## ✅ Flawless

| Plugin | Version | What we tried |
|---|---|---|
| [5555ff-lib](https://modrinth.com/plugin/lib-5555ff) | 1.4.2 | Data pack inside a plugin; does the same as on Paper |
| [Armor Stand Arms](https://modrinth.com/plugin/armor-stand-arms) | 2.7.3 | Data pack inside a plugin; does the same as on Paper |
| [AuraSkills](https://modrinth.com/plugin/auraskills) | 2.4.2 | Skills menu, experience, levels (3 checks) |
| [Bigger Stack Size](https://modrinth.com/plugin/bigger-stack-size) | 2.8.0 | Data pack inside a plugin; does the same as on Paper |
| [Call Your Dog](https://modrinth.com/plugin/call-your-dog) | 2.2.2 | Data pack inside a plugin; does the same as on Paper |
| [Call Your Happy Ghast](https://modrinth.com/plugin/call-your-happy-ghast) | 2.2.3 | Data pack inside a plugin; does the same as on Paper |
| [Call Your Horse](https://modrinth.com/plugin/call-your-horse) | 2.2.4 | Data pack inside a plugin; does the same as on Paper |
| [Chunky](https://modrinth.com/plugin/chunky) | 1.5.123 | Makes land ahead of time and finishes (2 checks) |
| [Craft Enchanted Golden Apple](https://modrinth.com/plugin/craft-enchanted-golden-apple) | 1.1.3 | Data pack inside a plugin; does the same as on Paper |
| [Easy Sit](https://modrinth.com/plugin/easy-sit) | 2.1.3 | Sit down, get up (5 checks) |
| [EssentialsX](https://modrinth.com/plugin/essentialsx) | 2.22.1 | Homes, warps, money, messages, teleport requests, kits, mail, nicknames, god mode, mute, ban (23 checks) |
| [FancyHolograms](https://modrinth.com/plugin/fancyholograms) | 2.13.1 | Make, change and remove holograms (4 checks) |
| [FancyNpcs](https://modrinth.com/plugin/fancynpcs) | 2.13.1 | Make an NPC, change what it looks like (4 checks) |
| [GSit](https://modrinth.com/plugin/gsit) | 3.9.0 | Sit on blocks and stairs, get up (6 checks) |
| [InvSee++](https://modrinth.com/plugin/invsee-plus-plus) | 0.31.25 | Inventory and ender chest of others, also of players who are offline (4 checks) |
| [LifeStealZ](https://modrinth.com/plugin/lifestealz) | 2.21.1 | Losing, winning and withdrawing hearts (5 checks) |
| [LuckPerms](https://modrinth.com/plugin/luckperms) | 5.5.95 | Groups, rights for a time, rights for the game's own commands (11 checks) |
| [Maintenance](https://modrinth.com/plugin/maintenance) | 5.1.1 | On, off, who may join (3 checks) |
| [Mineable Spawner](https://modrinth.com/plugin/mineable-spawner) | 2.4.4 | Data pack inside a plugin; does the same as on Paper |
| [Multiverse-Core](https://modrinth.com/plugin/multiverse-core) | 5.9.0 | Make a world, list, go there (3 checks) |
| [No Creeper Grief](https://modrinth.com/plugin/no-creeper-grief) | 1.4.0 | Data pack inside a plugin; does the same as on Paper |
| [No Enderman Grief](https://modrinth.com/plugin/no-enderman-grief) | 3.1.2 | Data pack inside a plugin; does the same as on Paper |
| [No Phantoms](https://modrinth.com/plugin/bat-membrane) | 3.2.3 | Data pack inside a plugin; does the same as on Paper |
| [Player Drops Head](https://modrinth.com/plugin/player-drops-head) | 3.7.3.1 | Data pack inside a plugin; does the same as on Paper |
| [SetHome](https://modrinth.com/plugin/sethome) | 6.3 | Set a home and go there |
| [Shulkers Drop Two Shells](https://modrinth.com/plugin/two-shulker-shells-drop) | 2.4.2.1 | Data pack inside a plugin; does the same as on Paper |
| [Skript](https://modrinth.com/plugin/skript) | 2.17.2 | Scripts with commands, items, mobs, blocks, events (6 checks) |
| [Sleep](https://modrinth.com/plugin/sleep) | 4.5.2.1 | Data pack inside a plugin; does the same as on Paper |
| [Too Expensive Removed](https://modrinth.com/plugin/too-expensive-removed) | 2.0.2 | Data pack inside a plugin; does the same as on Paper |
| [VeinMiner](https://modrinth.com/plugin/veinminer) | 2.14.1 | Mines whole veins |
| [WorldEdit](https://modrinth.com/plugin/worldedit) | 7.4.7-beta-01+113916974 | Select, set, replace, undo, copy, paste, signs, up to 73,728 blocks at once (20 checks) |
| [WorldGuard](https://modrinth.com/plugin/worldguard) | 7.0.22+2435-44efcc1 | Regions, members, greetings, no explosions (9 checks) |

## 🟡 OK

| Plugin | Version | What to know |
|---|---|---|
| [CraftEngine](https://modrinth.com/plugin/craftengine) | 26.12.3 | Its own items work. Its own **blocks don't** yet; they stay air |
| [Geyser](https://modrinth.com/plugin/geyser) | 2.13.0-SNAPSHOT | Starts, with the same complaint about command suggestions as on Paper. Nobody has joined from Bedrock yet |
| [Grim Anticheat](https://modrinth.com/plugin/grimac) | 2.3.76-ebfb1b5 | Runs, with the same complaint about command suggestions as on Paper. Catching cheaters was not tried |
| [PacketEvents](https://modrinth.com/plugin/packetevents) | 2.15.1 | Says that it only knows 26.4.0, on Paper too; packets arrive |
| [TPS HUD](https://modrinth.com/plugin/tps-hud) | 2.0.0+26.2 | Shows the same error about its channel as on Paper |

## ❌ Doesn't work

| Plugin | Version | Where | Why |
|---|---|---|---|
| [CoreProtect](https://modrinth.com/plugin/coreprotect) | 25.0 | Paper too | Refuses Minecraft 26.4.1 |
| [DecentHolograms](https://modrinth.com/plugin/decentholograms) | 2.10.2 | Paper too | Refuses Minecraft 26.4.1. FancyHolograms works |
| [DeluxeHub](https://modrinth.com/plugin/deluxehub) | 3.8.7 | Paper too | Looks for something that Paper 26.4.1 no longer has, and switches itself off |
| [FastAsyncWorldEdit](https://modrinth.com/plugin/fastasyncworldedit) | 2.16.3+44adc13 | Paper too | Crashes a real Paper 26.4.1. WorldEdit works |
| [LagFixer](https://modrinth.com/plugin/lagfixer) | 1.7.2 [build 152] | Voxspire only | It starts, but tunes the inside of a Paper server, which isn't there. You don't need it |
| [TabTPS](https://modrinth.com/plugin/tabtps) | 1.4.3 | Paper too | Switches itself off |
| [Terra](https://modrinth.com/plugin/terra) | 6.6.6-BETA+451683aff | Paper too | Refuses Minecraft 26.4.1 |

Newer versions of these plugins may work. We test them again when there are some.

## ⚪ Not known

| Plugin | Version | Why we can't say |
|---|---|---|
| [AuthMe ReReloaded(Fork)](https://modrinth.com/plugin/authmerereloaded) | 5.7.0-FORK-b53 | Threw out our test player for typing too fast |
| [AuthMeReloaded](https://modrinth.com/plugin/authmereloaded) | 6.1.0-b2795 | Threw out our test player for logging in too late |
| [AxAFKZone](https://modrinth.com/plugin/axafkzone) | 1.15.0 | Downloads parts of itself, which our test blocks |
| [AxGraves](https://modrinth.com/plugin/axgraves) | 1.34.0 | Downloads parts of itself, which our test blocks |
| [AxInventoryRestore](https://modrinth.com/plugin/axinventoryrestore) | 3.21.0 | Downloads parts of itself, which our test blocks |
| [AxTrade](https://modrinth.com/plugin/axtrade) | 1.30.0 | Downloads parts of itself, which our test blocks |
| [AxVaults](https://modrinth.com/plugin/axvaults) | 2.18.0 | Downloads parts of itself, which our test blocks |
| [Better Boat Movement](https://modrinth.com/plugin/better-boat-movement) | 3.2.1-26.1+paper | Downloads parts of itself, which our test blocks |
| [CustomDiscs SVC](https://modrinth.com/plugin/customdiscs-svc) | 2.7.1 | Downloads parts of itself, which our test blocks |
| [DiscordSRV](https://modrinth.com/plugin/discordsrv) | 1.30.6 | Needs a Discord bot, which we didn't give it |
| [ExecutableItems](https://modrinth.com/plugin/executableitems) | 7.26.12.25 | Needs the plugin SCore |
| [FlectonePulse](https://modrinth.com/plugin/flectonepulse) | 1.16.0 | Downloads parts of itself, which our test blocks |
| [InteractiveChat](https://modrinth.com/plugin/interactivechat) | 2026.1.4.0 | Needs ProtocolLib or the add-on for PacketEvents |
| [JourneyMap Teams](https://modrinth.com/plugin/journeymap-teams) | 26.4.1-1.3.1 | Needs JourneyMap beside it, which was missing in the test |
| [LoginTo](https://modrinth.com/plugin/login-to) | 4.2.2 | Downloads parts of itself, which our test blocks |
| [magnetic](https://modrinth.com/plugin/magnetic) | 3.17.0-26.4+paper | Downloads parts of itself, which our test blocks |
| [MonkeyLib538](https://modrinth.com/plugin/monkeylib538) | 6.0.0+paper+26.4 | Needs another plugin, and only helps others |
| [MyFurniture](https://modrinth.com/plugin/myfurniture) | 1.26.12.25 | Needs ExecutableItems, which needs SCore |
| [pv-addon-discs](https://modrinth.com/plugin/pv-addon-discs) | 1.3.1 | Downloads parts of itself, which our test blocks |
| [QuickShop-Hikari](https://modrinth.com/plugin/quickshop-hikari) | 6.3.0.6 | Needs Vault and a plugin for money |
| [Simple Voice Chat Discord Bridge](https://modrinth.com/plugin/simple-voice-chat-discord-bridge) | 3.2.2 | Needs a Discord bot, which we didn't give it |
| [Sonar](https://modrinth.com/plugin/sonar) | 2.1.55 | Downloads parts of itself, which our test blocks |

## 🟢 Good

| Plugin | Version | What to know |
|---|---|---|
| [Advanced Backups](https://modrinth.com/plugin/advanced-backups) | 3.7.1 |  |
| [AdvancedServerList](https://modrinth.com/plugin/advancedserverlist) | 6.0.0-b4 | Its check for updates could not be tried |
| [Anti Xray](https://modrinth.com/plugin/anti_xray) | 5.0 |  |
| [Armor Hider](https://modrinth.com/plugin/zannaghs-armor-hider) | 0.17.0+paper |  |
| [Auction House Plugin](https://modrinth.com/plugin/auction-house-plugin) | 1.5.9 |  |
| [Axiom Paper Plugin](https://modrinth.com/plugin/axiom-paper-plugin) | 6.0.1+26.4 |  |
| [AxShulkers](https://modrinth.com/plugin/axshulkers) | 1.25.0 |  |
| [Backpack Plus](https://modrinth.com/plugin/backpack-plus) | 3.3.0 | Its check for updates could not be tried |
| [Bedrock Skin Restorer (GeyserMC/Floodgate)](https://modrinth.com/plugin/bedrock-skin-restorer) | 2.0.0 |  |
| [BentoBox](https://modrinth.com/plugin/bentobox) | 3.27.0 |  |
| [BetterModel](https://modrinth.com/plugin/bettermodel) | 3.10.0-SNAPSHOT-566 | Its check for updates could not be tried |
| [BlueMap](https://modrinth.com/plugin/bluemap) | 5.31 | Starts; the map itself was not looked at |
| [BuildPaste - Instant Structures](https://modrinth.com/plugin/buildpaste) | 2.1.0 |  |
| [CalcMod](https://modrinth.com/plugin/calcmod) | 1.6.0+paper.26.3 |  |
| [Chunksmith](https://modrinth.com/plugin/chunksmith) | 5.1.0 |  |
| [Chunky Border](https://modrinth.com/plugin/chunkyborder) | 1.2.89 |  |
| [ClearLag++](https://modrinth.com/plugin/clearlag-plus-plus) | 2.0.4 |  |
| [Click Mobs](https://modrinth.com/plugin/clickmobs) | 1.3.1 |  |
| [Click Villagers](https://modrinth.com/plugin/clickvillagers) | 1.6.4 |  |
| [ClientID](https://modrinth.com/plugin/client-id) | 1.1.9 |  |
| [Common Network](https://modrinth.com/plugin/common-network) | 26.4.1-1.1.1 |  |
| [ConditionalEvents](https://modrinth.com/plugin/conditionalevents) | 4.81.2 | Its check for updates could not be tried |
| [Craft Spawn Eggs](https://modrinth.com/plugin/craft-spawn-eggs) | 2.5.1 | Its recipes are there; could not be compared with Paper |
| [CrazyCrates](https://modrinth.com/plugin/crazycrates) | 26.1.2-03ae250 | Gives keys, crates can be placed; opening was not compared |
| [Customizable Player Models](https://modrinth.com/plugin/custom-player-models) | 0.6.28a |  |
| [Discord Statusbot](https://modrinth.com/plugin/discord-statusbot) | 24.0 |  |
| [Dream Displays](https://modrinth.com/plugin/dreamdisplays) | 1.10.13 | Its check for updates could not be tried |
| [Dynmap®](https://modrinth.com/plugin/dynmap) | 3.11.0+8ee59a5 | Starts; the map itself was not looked at |
| [Elytra Vaults](https://modrinth.com/plugin/elytra-vaults-atlasplays) | 2.0.0 |  |
| [Emotecraft](https://modrinth.com/plugin/emotecraft) | 3.6.0-b.build.182 |  |
| [EssentialsC (1.20.6-26.3+ / Folia Support )](https://modrinth.com/plugin/essentialsc) | 4.3.8 |  |
| [EssentialsX Chat](https://modrinth.com/plugin/essentialsx-chat-module) | 2.22.1 | Its check for updates could not be tried |
| [EssentialsX Spawn](https://modrinth.com/plugin/essentialsx-spawn) | 2.22.1 | Its check for updates could not be tried |
| [EssentialsX-GUI](https://modrinth.com/plugin/essentialsx-gui) | 2.0.0 | Its check for updates could not be tried |
| [Freecam (Fair Play)](https://modrinth.com/plugin/legacyfreecam) | 2.0.0 |  |
| [FreedomChat](https://modrinth.com/plugin/freedomchat) | 1.7.12 |  |
| [HuskHomes](https://modrinth.com/plugin/huskhomes) | 4.11.2-deda09a | Homes and warps work. Said once under heavy load that its database was busy |
| [ImageFrame](https://modrinth.com/plugin/imageframe) | 2026.1.7.0 | Its check for updates could not be tried |
| [Infinite Villager Trading](https://modrinth.com/plugin/infinite-villager-trading) | 2.6.8 |  |
| [InstaRestock](https://modrinth.com/plugin/instarestock) | 3.0.0 |  |
| [InteractionVisualizer](https://modrinth.com/plugin/interactionvisualizer) | 2026.1.6.0 |  |
| [ItemEdit](https://modrinth.com/plugin/itemedit) | 4.0.2 | Renaming items works, the rest was not tried |
| [ItemSwapper](https://modrinth.com/plugin/itemswapper) | 0.2.1 |  |
| [ItemTag](https://modrinth.com/plugin/itemtag) | 4.0.1 |  |
| [Jodek's Mob Heads](https://modrinth.com/plugin/mob-heads) | 5.5.1 | Mobs drop their heads |
| [JourneyMap](https://modrinth.com/plugin/journeymap) | 26.4.1-6.0.12 |  |
| [Lag Protection](https://modrinth.com/plugin/lag-protection) | 1.2 |  |
| [Let Me Despawn](https://modrinth.com/plugin/lmd) | 1.26.10.3 |  |
| [LevelledMobs](https://modrinth.com/plugin/levelledmobs) | 4.5.3.2 b159 |  |
| [LifeWars (LifeSteal)](https://modrinth.com/plugin/lifewars) | 0.2.0 |  |
| [LOD Server Support](https://modrinth.com/plugin/lod-server-support) | 0.26.0-beta.1 |  |
| [LPC Minimessage - Chat Formatter](https://modrinth.com/plugin/lpc-chat) | 4.5.0 |  |
| [mclo.gs](https://modrinth.com/plugin/mclogs) | 3.4.0 |  |
| [MinerTrack Anti XRay](https://modrinth.com/plugin/minertrack) | 2.1.2.0 |  |
| [MiniMOTD](https://modrinth.com/plugin/minimotd) | 2.4.0 | Its check for updates could not be tried |
| [Multiverse-Inventories](https://modrinth.com/plugin/multiverse-inventories) | 5.3.7 | Starts; separate inventories were not tried |
| [Music HUD](https://modrinth.com/plugin/music-hud) | 1.4.0-beta-1 |  |
| [NBT-API](https://modrinth.com/plugin/nbtapi) | 2.16.2 |  |
| [NightCore](https://modrinth.com/plugin/nightcore) | 2.17.2 |  |
| [No Build Limit](https://modrinth.com/plugin/no-build-limit) | 3.1.3 |  |
| [NPC Plugin](https://modrinth.com/plugin/npc-plugin) | 3.7.2 |  |
| [OneBlock](https://modrinth.com/plugin/oneblock_bukkit) | 1.6.4 |  |
| [Orbital Strike Cannon](https://modrinth.com/plugin/osc-dp) | 7.0 |  |
| [Orbitalstrike Cannon](https://modrinth.com/plugin/orbitalstrike-plugin) | 1.7.5 |  |
| [PatPat (Mod & Plugin)](https://modrinth.com/plugin/patpat) | 1.2.5+0268419 |  |
| [Phoenix Crates (Free)](https://modrinth.com/plugin/phoenix-crates-lite) | 6.16.2 |  |
| [PlaceholderAPI](https://modrinth.com/plugin/placeholderapi) | 2.12.3 | Its placeholders are read by other plugins |
| [Plan / Player Analytics](https://modrinth.com/plugin/plan) | 5.9 build 3986 | Its check for updates could not be tried |
| [Plasmo Voice](https://modrinth.com/plugin/plasmo-voice) | 2.2.2 | The server part runs. Nobody has talked with it yet |
| [PlayerKits 2](https://modrinth.com/plugin/playerkits-2) | 1.25.2 | Its check for updates could not be tried |
| [pv-addon-broadcast](https://modrinth.com/plugin/pv-addon-broadcast) | 1.1.1 |  |
| [pv-addon-groups](https://modrinth.com/plugin/pv-addon-groups) | 2.0.0-beta.2 |  |
| [pv-addon-priority](https://modrinth.com/plugin/pv-addon-priority) | 1.1.0 |  |
| [pv-addon-sculk](https://modrinth.com/plugin/pv-addon-sculk) | 1.1.0 |  |
| [pv-addon-whisper](https://modrinth.com/plugin/pv-addon-whisper) | 1.1.0 |  |
| [SCore](https://modrinth.com/plugin/score) | 5.26.12.24 |  |
| [SeeU](https://modrinth.com/plugin/seeu) | 0.9.8 |  |
| [Server Redirect](https://modrinth.com/plugin/server-redirect) | Plugin-1.4.3 |  |
| [Server Waypoint](https://modrinth.com/plugin/server_waypoint) | 4.1.1 |  |
| [Simple Login](https://modrinth.com/plugin/simple-login) | 1.16.8 |  |
| [Simple Revive](https://modrinth.com/plugin/player-revive) | 1.5.0.0 |  |
| [Simple Voice Chat](https://modrinth.com/plugin/simple-voice-chat) | 2.6.28 | The server part runs. Nobody has talked with it yet |
| [SimpleClaimSystem](https://modrinth.com/plugin/simpleclaimsystem) | 1.14.2 | Its check for updates could not be tried |
| [SkinsRestorer](https://modrinth.com/plugin/skinsrestorer) | 15.12.7 |  |
| [Skippy Pearls](https://modrinth.com/plugin/skippy-pearls) | 1.1.0.0 |  |
| [Stand On The Letter !](https://modrinth.com/plugin/sotl) | 1.6.0 |  |
| [String Dupers Return](https://modrinth.com/plugin/string-dupers-return) | 1.0.15 |  |
| [Superenchants](https://modrinth.com/plugin/superenchants) | 5.1.0 |  |
| [Swinging Lanterns & More](https://modrinth.com/plugin/swinging-lanterns) | 1.0.1 |  |
| [TAB](https://modrinth.com/plugin/tab-was-taken) | 6.3.0 | Starts; the player list was not compared |
| [TabListPing](https://modrinth.com/plugin/tablistping) | 2.03 |  |
| [TerraformGenerator](https://modrinth.com/plugin/terraformgenerator) | 29.0.0 |  |
| [TreeTimber](https://modrinth.com/plugin/treetimber) | 1.8.6 | Its check for updates could not be tried |
| [UltimateShop](https://modrinth.com/plugin/ultimateshop) | 5.5.1 |  |
| [Universal Cutter](https://modrinth.com/plugin/cutter) | 3.2.0 | The stonecutter has its recipes. `/recipe give *` counts 2300 recipes here, 2307 on Paper |
| [URL Custom Discs](https://modrinth.com/plugin/url-custom-discs) | 3.2.1 |  |
| [VaultUnlocked](https://modrinth.com/plugin/vaultunlocked) | 2.21.1 |  |
| [VeinMiner Enchantment](https://modrinth.com/plugin/veinminer-enchantment) | 2.14.1 |  |
| [VexBot](https://modrinth.com/plugin/vexbot) | 3.4.12+paper-mc26.4 |  |
| [ViaBackwards](https://modrinth.com/plugin/viabackwards) | 5.13.3-SNAPSHOT | Loads; older versions of Minecraft were not tried |
| [ViaRewind](https://modrinth.com/plugin/viarewind) | 5.0.1-SNAPSHOT | Loads; older versions of Minecraft were not tried |
| [ViaVersion](https://modrinth.com/plugin/viaversion) | 5.13.3-SNAPSHOT | Loads. Tried only with Minecraft 26.4.1 itself, not with other versions |
| [ViaVersionStatus](https://modrinth.com/plugin/viaversionstatus) | 4.01 |  |
| [Villager In A Bucket](https://modrinth.com/plugin/villager-in-a-bucket) | 1.6.4 |  |
| [Voice Messages](https://modrinth.com/plugin/voicemessages) | 1.0.14 |  |
| [VoxelMap-Updated](https://modrinth.com/plugin/voxelmap-updated) | 26.3-1.17.0 |  |
| [Voxy Server Side](https://modrinth.com/plugin/voxy-server-side) | 0.25.0 |  |
| [Webcam](https://modrinth.com/plugin/webcam-mod) | 4.4.0 |  |
| [WildRTP](https://modrinth.com/plugin/wildrtp) | 4.2 |  |

## Known limits

- **Blocks of their own** that a plugin adds to Minecraft's list stay air. Plugins that dress up note blocks or mushroom blocks are not affected.
- **Plugins that tune the server**, such as lag removers, find no Paper server to tune.
- **Goals** that a plugin gives to Minecraft's own mobs are not followed yet.
- **Mods** for Fabric, Forge or NeoForge don't run on the server. They change Minecraft's own server, which isn't there.
