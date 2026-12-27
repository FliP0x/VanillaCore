# VanillaCore

A Minecraft: Java Edition server written from scratch in Rust, for Minecraft **26.3**. It aims to play exactly like the original server, but with much less work for the computer.

> **Status: early development, no download yet.** The first release is being prepared. Until then, this page shows what the project is and how far it has come.

## Goals

1. **Plays like Vanilla.** Redstone, farms and mobs should behave as on Mojang's server, including the quirks that contraptions depend on.
2. **Fast.** Areas of the world that don't touch each other run at the same time on different processor cores. If the server can't keep up, the whole world slows down together instead of getting out of step.
3. **Ready for playing with friends.** Land claims, parties, homes, shops, backups and more are built in, and each can be switched off.

It is not a version of Paper, Spigot or Fabric. **Plugins, server mods and data packs do not work.**

## What works

**The game**

- Overworld, Nether and End with their structures
- Building, redstone, pistons, fluids, hoppers and other machines
- Mobs and their behaviour, breeding, villagers and trading, raids and bosses
- Crafting, enchanting, brewing, combat, elytra and vehicles
- Advancements and most commands

"Works" means built and tested, not flawless. Many situations are played on this server and Mojang's side by side and compared, but far from all. Differences are bugs, so please report them.

**Built-in extras**

| | |
|---|---|
| Land | Claims, trust for single players, parties, party chat |
| Travel | `/home`, `/spawn`, `/back`, `/tpa`, waystones |
| Trade | Safe trading between players, shops in chests |
| Comfort | Tree felling, vein mining, harvesting with a right-click, double doors, sitting, graves (off at first) |
| Running a server | Settings inside the game (`/dashboard`), backups that store only changes, block history with `/undo`, lag protection, daily restart, messages to Discord |

**VanillaSuite, the client mod**

One Fabric mod with a minimap, world map, claiming on the map, sorting, chest search, recipes, zoom and more. Every part can be switched off. Its maps also work on other servers.

## What doesn't work yet

- **Joining with a Microsoft account.** Accounts are not checked with Mojang. When a server is open to other computers, players join with an invite and a password instead, and that **needs VanillaSuite**. An unmodified game can only join a server on the same computer.
- **Some commands**, among them `/scoreboard`, `/team`, `/worldborder`, `/bossbar`, `/function`, `/schedule`, `/particle`, `/forceload`, `/whitelist`, `/tick freeze` and `/tick rate`. A few others lack rare options.
- **Some mob details**, for example how happy ghasts follow players and how rabbits hop.
- **One very busy area** still depends mostly on a single core, because its mobs act one after the other.
- **Other Minecraft versions.** Only 26.3 can join.

**Not tested yet**

- Linux. Only Windows is used so far.
- Playing over the internet, and more than one real player at a time. Larger groups have only been simulated.
- Moving worlds from or to another server. VanillaCore stores worlds in Vanilla's file format, with extra data of its own.

**Known problem:** in overnight stress tests the server crashed or froze three times. The cause is not proven. The test computer has reported processor errors, so it may be the hardware, but it could also be a bug. **Keep backups, and don't use this for a world you can't afford to lose.**

## Speed

Average time per game tick in milliseconds. Lower is better, and above 50 the game runs slower than it should.

| Scene | VanillaCore | Fabric | Paper |
|---|---:|---:|---:|
| 100 players in 20 places | **25.2** | 83.7 | 78.4 |
| 100 players in one place | **2.3** | 8.3 | 6.9 |
| 1,200 mobs in tight pens | **10.9** | 22.6 | 23.3 |
| 3,000 item stacks on the ground | **3.8** | 7.5 | 3.8 |
| 600 pairs of hoppers, 200 redstone clocks | **7.0** | 10.4 | 13.3 |
| 20 players flying over new land | **11.0** | 16.7 | 26.1 |

Please read these with care:

- They are our own measurements, with simulated players, on one computer (Ryzen 9 5900X, 12 threads for the server), in December 2026.
- VanillaCore was still being changed, so newer versions may be faster or slower.
- Fabric ran with performance mods, some of them alpha versions for 26.3. It can probably do better.
- Paper changes some game rules on purpose to save time.
- VanillaCore does not yet do everything the others do.

## Reporting a problem

Open an issue and tell us:

1. What you did, what happened, and what Vanilla does instead
2. The version, from `/version` or the first line of the log
3. The part of `logs/latest.log` around that time
4. For crashes: your processor and Windows version

One problem per issue, please. **Check logs before posting:** they contain player names, places and chat. Never post `accounts.json`, `accounts.key`, an invite or your Discord webhook address. If you find a way to break into a server or to copy items, please don't describe it in a public issue. Open one that only asks for a private contact.

## Credits

- Claims and parties follow [Open Parties and Claims](https://github.com/thexaero/open-parties-and-claims) by Xaero (LGPL-3.0).
- Java's exact arithmetic comes from [OpenJDK](https://github.com/openjdk/jdk25u), by Intel, Tencent, Oracle and contributors (GPL-2.0).
- VanillaSuite runs on [Fabric](https://fabricmc.net) and [Mixin](https://github.com/SpongePowered/Mixin).
- The server uses many open-source libraries. [THIRD_PARTY.md](THIRD_PARTY.md) names all of them, with their licences, and the projects that inspired us.
- The project is developed with the help of AI (Claude).

VanillaCore is not an official Minecraft product. It is not approved by or associated with Mojang or Microsoft. Minecraft is a trademark of Microsoft.
