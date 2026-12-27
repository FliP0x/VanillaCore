<div align="center">

<img src="pictures/logo.png" alt="VanillaCore logo: a cube with a glowing core and a vanilla flower" width="240">

# VanillaCore

**Everything for a good survival server, in one simple program.**

A fast Minecraft: Java Edition server, written from scratch in Rust, with land claims, homes, shops, maps and backups already built in.

![Minecraft 26.3](https://img.shields.io/badge/Minecraft-26.3-3FB8AF?style=for-the-badge)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-242A33?style=for-the-badge)
![Early version](https://img.shields.io/badge/status-early%20version-F5A623?style=for-the-badge)

### [⬇️ Download](https://github.com/FliP0x/VanillaCore/releases) · [🐞 Report a problem](https://github.com/FliP0x/VanillaCore/issues)

<img src="pictures/map.jpg" alt="The world map of VanillaSuite with a village and a claimed area" width="850">

</div>

## 💡 Why VanillaCore?

A good survival server usually means a server program, a long list of plugins or mods, a config file for each, and hoping that all of them still fit together after the next update.

VanillaCore should make that simple: **unpack it, start it, play with your friends.** What a survival server needs is already inside, works together, and is changed in one menu in the game.

- 🟢 **Easy.** One folder and one double-click. No plugins to collect, no config files to learn.
- 🌱 **Still Vanilla.** The game should play like the original, down to redstone, farms and mobs. Every extra can be switched off.
- ⚡ **Fast.** It uses many processor cores and little memory, so it doesn't need an expensive computer.

## ✨ What's inside

| | |
|---|---|
| 🏡 **Land** | Claim land on the map, trust single players, start a party with its own chat |
| 🧭 **Travel** | `/home`, `/spawn`, `/back`, `/tpa`, and waystones |
| 💰 **Trade** | Safe trading between players, and shops in ordinary chests |
| 🪓 **Comfort** | Tree felling, vein mining, harvesting with a click, double doors, sitting, graves |
| 🛡️ **Safety** | Automatic backups that store only what changed, and a block history with `/undo` |
| 🎛️ **Running it** | All settings in `/dashboard`, lag protection, daily restart, messages to Discord |

### VanillaSuite, the mod for players

One Fabric mod with a minimap, world map, markers, sorting, chest search, recipes, zoom and more. Every part can be switched off, and the maps also work on other servers.

<div align="center">
<img src="pictures/minimap.jpg" alt="Minimap with claimed land" width="420">
<img src="pictures/recipes.jpg" alt="Recipe browser" width="420">
</div>

## 🚀 Getting started

1. **[Download](https://github.com/FliP0x/VanillaCore/releases)** the zip and unpack it.
2. Double-click **`start.bat`**. The first time, it gets the game data from Mojang, which takes a few minutes.
3. Join **`localhost`** with Minecraft 26.3.

**With friends:** use `start-for-friends.bat` instead, and send each player an invite. They need [Fabric](https://fabricmc.net/use/), [Fabric API](https://modrinth.com/mod/fabric-api) and VanillaSuite, which is in the folder `client`. `README.txt` in the download explains every step.

> [!NOTE]
> Windows may warn you about an unknown program, because VanillaCore isn't signed. Only download it from this page.

## 📊 Speed and memory

Milliseconds per game tick. Lower is better; above 50, the game slows down.

| Scene | VanillaCore | Fabric | Paper | VanillaCore's memory |
|---|---:|---:|---:|---:|
| 100 players in 20 places | **25.2** | 83.7 | 78.4 | 282 MB |
| 100 players in one place | **2.3** | 8.3 | 6.9 | 87 MB |
| 1,200 mobs in tight pens | **10.9** | 22.6 | 23.3 | 62 MB |
| 3,000 item stacks on the ground | **3.8** | 7.5 | 3.8 | 53 MB |
| 600 hopper pairs, 200 redstone clocks | **7.0** | 10.4 | 13.3 | 44 MB |
| 20 players flying over new land | **11.0** | 16.7 | 26.1 | 869 MB |

Fabric and Paper were given a fixed 6 GB each and used about 6.7 GB in total. They can run with less, so that is not what they need at least.

<details>
<summary>How this was measured</summary>

- Our own test with simulated players on one computer (Ryzen 9 5900X, 12 threads for the server), December 2026, on a development version shortly before the first release.
- Fabric ran with performance mods, some of them alpha versions for 26.3. It can probably do better.
- Paper changes some game rules on purpose to save time.
- VanillaCore does not do everything yet that the others do.
</details>

## 🚧 What doesn't work yet

VanillaCore is young. The Overworld, Nether, End, mobs, redstone, trading, raids, bosses and advancements are all there, but you will find mistakes. **Please keep backups.**

- **Joining from another computer needs an invite and VanillaSuite.** Microsoft accounts are not checked yet.
- **No plugins, server mods or data packs.**
- **Some commands are missing**, such as `/scoreboard`, `/team`, `/worldborder`, `/function` and `/whitelist`.
- **Some mob details are missing**, for example how rabbits hop.
- **Not tested yet:** Linux, larger groups of real players, and moving worlds from or to other servers.

Something behaves differently from Vanilla? That's a bug, so [tell us](https://github.com/FliP0x/VanillaCore/issues). Say what you did, what happened, and which version you have (`/version`). Logs can contain names, places and chat, so look through them before posting, and never post an invite, `accounts.json` or `accounts.key`.

## ❤️ Credits

**Used in VanillaCore**
- [Intel's math routines](https://android.googlesource.com/platform/bionic/+/refs/tags/android-7.0.0_r1/libm/x86_64/) from Android, for the same results as Java
- Many open-source Rust libraries, among them [Tokio](https://tokio.rs), [Serde](https://serde.rs), [RustCrypto](https://github.com/RustCrypto), [rustls](https://github.com/rustls/rustls), [mimalloc](https://github.com/microsoft/mimalloc) and [zlib-rs](https://github.com/trifectatechfoundation/zlib-rs). All of them are listed in `LICENSES-OTHERS.txt` in the download.

**Used by VanillaSuite**
- [Fabric](https://fabricmc.net) and [Mixin](https://github.com/SpongePowered/Mixin)

**Inspired by**
- [Open Parties and Claims](https://github.com/thexaero/open-parties-and-claims), Xaero's Minimap and Xaero's World Map, by Xaero
- [AppleSkin](https://github.com/squeek502/AppleSkin) by squeek502, which also works with VanillaCore
- Universal Shops, QuickShop, JEI, EMI, and OptiFine's zoom

**Developed with** the help of AI (Claude).

## 📄 Licence

**Use it and share it for free, but don't change it.** You may run VanillaCore and VanillaSuite on private and public servers, and pass them on complete and unchanged. You may not modify them, sell them, or say that you made them. The full text is in [LICENSE.txt](LICENSE.txt).

<div align="center"><sub>VanillaCore is not an official Minecraft product. It is not approved by or associated with Mojang or Microsoft.</sub></div>
