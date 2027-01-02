<div align="center">

<img src="pictures/banner.png" alt="Voxspire: a cut purple crystal, and the words Built to rise" width="850">

# Voxspire

**Performance first. Everything for a good survival server, in one simple program.**

A Minecraft: Java Edition server written from scratch in Rust, with public source code. It uses all your processor cores and very little memory, and brings land claims, homes, shops, maps and backups along.

<img src="pictures/badge-minecraft.svg" alt="Minecraft 26.4.1"> <img src="pictures/badge-windows.svg" alt="Windows 10 and 11"> <img src="pictures/badge-status.svg" alt="Early version">

### [⬇️ Download](https://github.com/FliP0x/Voxspire/releases) · [📖 Guide](guide/README.md) · [🐞 Report a problem](https://github.com/FliP0x/Voxspire/issues)

<img src="pictures/map.jpg" alt="The world map of Voxspire Suite with a village and a claimed area" width="850">

</div>

> Voxspire was called **VanillaCore** until December 28, 2026.

## 💡 Why Voxspire?

A good survival server usually means a server program, a long list of plugins or mods, a config file for each, and an expensive computer to run it all. Voxspire should make that simple: **unpack it, start it, play with your friends.**

### ⚡ Performance first

Speed isn't an extra here. Voxspire was designed around it from the first line.

- **Made for many cores.** Parts of the world that don't touch each other run at the same time on different cores. Making new land, saving and other heavy work is spread over the cores, too. You decide how many the server may use.
- **Little memory.** 282 MB with 100 simulated players in our test. No gigabytes to set aside for it, and no Java unless you add Paper plugins.
- **Three times as fast** as Fabric and Paper in that same test. [See the numbers](#-speed-and-memory)
- **Smooth when it gets busy.** If the server can't keep up, lag protection steps in, and the world slows down together instead of getting out of step.

### 🟢 Easy to run

One folder and one double-click. What a survival server needs is already inside, works together, and is changed in one menu in the game. No plugins to collect, no config files to learn.

### 🌱 Still Vanilla

The game should play like the original, down to redstone, farms and mobs. Every extra can be switched off.

## ✨ What's inside

| | |
|---|---|
| 🏡 **Land** | Claim land on the map, trust single players, start a party with its own chat |
| 🧭 **Travel** | `/home`, `/spawn`, `/back`, `/tpa`, and waystones |
| 💰 **Trade** | Safe trading between players, and shops in ordinary chests |
| 🪓 **Comfort** | Tree felling, vein mining, harvesting with a click, double doors, sitting, graves |
| 🛡️ **Safety** | Automatic backups that store only what changed, and a block history with `/undo` |
| 🎛️ **Running it** | A server window, all settings in `/dashboard`, lag protection, daily restart, messages to Discord |
| 🧩 **Adding to it** | Paper plugins (experimental), data packs, and [a fast plugin interface of our own](guide/plugins.md#write-a-voxspire-plugin) |

### Paper plugins, without a Paper server

**New and experimental.** Put a Paper plugin into the folder `plugins`, and Voxspire runs it itself. EssentialsX, LuckPerms, WorldEdit, WorldGuard, Skript, FancyNpcs and others did everything we tried as on Paper. We tested 175 plugins: **[see which ones work, and how well](guide/plugin-compatibility.md)**.

### Voxspire Suite, the mod for players

One Fabric mod with a minimap, world map, markers, sorting, chest search, recipes, zoom and more. Every part can be switched off, and the maps also work on other servers.

<div align="center">
<img src="pictures/minimap.jpg" alt="Minimap with claimed land" width="420">
<img src="pictures/recipes.jpg" alt="Recipe browser" width="420">
</div>

## 🚀 Getting started

1. **[Download](https://github.com/FliP0x/Voxspire/releases)** the zip and unpack it.
2. Double-click **`start.bat`**. The first time, it gets the game data from Mojang, which takes a few minutes.
3. In the window that opens, add your own Minecraft name as an operator.
4. Join **`localhost`** with Minecraft 26.4.1.

**With friends:** add their names in the same place. They join with the normal game. For the map and other extras, they add [Fabric](https://fabricmc.net/use/), [Fabric API](https://modrinth.com/mod/fabric-api) and Voxspire Suite, which is in the folder `client`. [Play with friends](guide/friends.md) explains your address and opening the port.

**Everything else**, from claiming land to undoing griefing, is in the **[guide](guide/README.md)**.

> [!NOTE]
> Windows may warn you about an unknown program, because Voxspire isn't signed. Only download it from this page.

## 📊 Speed and memory

Milliseconds per game tick. Lower is better; above 50, the game slows down.

| Scene | Voxspire | Fabric | Paper | Voxspire's memory |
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

- Our own test with simulated players on one computer (Ryzen 9 5900X, 12 threads for the server), December 2026, on a development version shortly before the first release, for Minecraft 26.3.
- Fabric ran with performance mods, some of them alpha versions for 26.3. It can probably do better.
- Paper changes some game rules on purpose to save time.
- Voxspire does not do everything yet that the others do.
</details>

## 🚧 What doesn't work yet

Voxspire is young. The Overworld, Nether, End, mobs, redstone, trading, raids, bosses and advancements are all there, but you will find mistakes. **Please keep backups.**

- **Not every Paper plugin works**, and most have only been tried briefly. [The list](guide/plugin-compatibility.md)
- **No server mods** for Fabric, Forge or NeoForge.
- **Some commands are missing**, such as `/ban-ip`, `/setidletimeout` and `/locate biome`.
- **One very crowded place** still depends mostly on a single core, because its mobs act one after the other.
- **Not tested yet:** Linux, larger groups of real players, and moving worlds from or to other servers.

Something behaves differently from Vanilla? That's a bug, so [tell us](https://github.com/FliP0x/Voxspire/issues). Say what you did, what happened, and which version you have (`/version`). Logs can contain names, places and chat, so look through them before posting, and never post an invite, `accounts.json` or `accounts.key`.

## ❤️ Credits

**Used in Voxspire**
- [Intel's math routines](https://android.googlesource.com/platform/bionic/+/refs/tags/android-7.0.0_r1/libm/x86_64/) from Android, for the same results as Java
- [Wasmtime](https://wasmtime.dev), which runs Voxspire's own plugins
- Many open-source Rust libraries, among them [Tokio](https://tokio.rs), [Serde](https://serde.rs), [RustCrypto](https://github.com/RustCrypto), [rustls](https://github.com/rustls/rustls), [mimalloc](https://github.com/microsoft/mimalloc) and [zlib-rs](https://github.com/trifectatechfoundation/zlib-rs). All of them are listed in `LICENSES-OTHERS.txt` in the download.

**Needed for Paper plugins**
- [Paper](https://papermc.io). It isn't part of Voxspire: your server gets it from PaperMC the first time you use a Paper plugin. Thanks to everybody who made it, and to the authors of the plugins

**Used by Voxspire Suite**
- [Fabric](https://fabricmc.net) and [Mixin](https://github.com/SpongePowered/Mixin)

**Inspired by**
- [Open Parties and Claims](https://github.com/thexaero/open-parties-and-claims), Xaero's Minimap and Xaero's World Map, by Xaero
- [AppleSkin](https://github.com/squeek502/AppleSkin) by squeek502, which also works with Voxspire
- Universal Shops, QuickShop, JEI, EMI, and OptiFine's zoom

**Developed with** the help of AI (Claude).

## 📄 Source and licence

The whole source code is here, so you can check what runs on your server, build it yourself, and [help to improve it](CONTRIBUTING.md).

**Use it and share it for free, but don't publish changed versions.** You may run Voxspire and Voxspire Suite on private and public servers, and pass them on complete and unchanged. Changes are welcome as pull requests. You may not sell it, use its code in other projects, or say that you made it. This makes Voxspire source-available, not open source. The full text is in [LICENSE.txt](LICENSE.txt).

**The kit for writing plugins and the examples have the MIT licence**, so plugins you write belong to you.

<div align="center"><sub>Voxspire is not an official Minecraft product. It is not approved by or associated with Mojang or Microsoft.</sub></div>
