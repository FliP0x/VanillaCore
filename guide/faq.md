# Questions and answers

[← Guide](README.md)

## Before you start

**What do I need?**
Windows 10 or 11 with 64 bits, and the internet for the first start. You don't have to install Java. Players need Minecraft: Java Edition 26.4.1.

**Does it cost anything?**
No. You may use and share it for free, but not sell it or publish changed versions.

**Is it open source?**
The source code is [public](https://github.com/FliP0x/Voxspire): you can read it, build it and send in improvements. You may not publish changed versions, so it is called *source-available* rather than open source.

**Was AI used?**
Yes, Voxspire is developed with the help of AI (Claude).

**Windows warns me about an unknown program. Why?**
The program isn't signed. Only download it from [the official page](https://github.com/FliP0x/Voxspire/releases).

**What does the first start download?**
The official server from Mojang and, if you don't have it, Java. The setup reads the game data out of Mojang's server on your computer and removes both downloads afterwards. We may not give you this data ourselves.

**Does it run on Linux or macOS?**
Not yet. The mod for players is made for Windows, Linux and macOS.

**I have VanillaCore. How do I change to Voxspire?**
It's the same project with a new name. See [Update](server.md#from-vanillacore).

## Joining

**Do my friends need the mod?**
No, the normal game is enough. Voxspire Suite adds a map and more.

**How do I invite somebody?**
Step by step in [Play with friends](friends.md).

**Can players on Bedrock, consoles or phones join?**
Only Java Edition. The plugin Geyser starts on Voxspire, but nobody has joined through it yet.

**Can players with other versions join?**
Only 26.4.1. The plugins ViaVersion and ViaBackwards start on Voxspire, but other versions haven't been tried yet.

**Which mods can players use?**
Mods that only change something for the player, such as minimaps or performance mods, should work. Mods that also have to be on the server don't.

**How do I become an operator?**
In the server window, open **Whitelist** and press **Make operator** next to your name, or type `invite <your name> op`.

## The world

**Can I use plugins, server mods or data packs?**
Many Paper plugins run, which is new and experimental, and so do data packs. See [Plugins and data packs](plugins.md) and the [list of tested plugins](plugin-compatibility.md). Mods for Fabric, Forge or NeoForge don't run on the server. Much of what a survival server needs is built in anyway.

**Can I bring my old world, or take this one to another server?**
We haven't tested that yet. If you try it, only use a copy.

**Do farms and redstone work as usual?**
They should. If something behaves differently from Vanilla, that's a bug, so please [report it](https://github.com/FliP0x/Voxspire/issues).

**Can I play pure Vanilla?**
Yes. Every extra can be switched off in `/dashboard`.

**Can I play without internet?**
Yes, with `start.bat --login none`. Only this computer can join then, and nobody is checked. You keep your things only if you play under the same name as when you started this world.

**I changed my Minecraft name. What now?**
Yes. The server knows your account, not only your name.

**Somebody destroyed my house. Can I get it back?**
Usually, with [`/undo`](server.md#who-did-that-undo-griefing), or with a [backup](server.md#backups).

## Trouble

**The server doesn't start.**
Read the last lines in the server window, or in `logs\latest.log`. If another Minecraft server runs on the computer, stop that one first.

**The first start stopped halfway.**
Start it again. It needs the internet, and you have to type `yes` to agree to Minecraft's EULA.

**My friend can't connect.**
See [When something doesn't work](friends.md#when-something-doesnt-work).

**How do I report a bug?**
[Open an issue](https://github.com/FliP0x/Voxspire/issues) and say what you did, what happened, and which version you have (`/version`). Logs can contain names, places and chat, so look through them first. Never post an invite, `accounts.json`, `accounts.key` or `settings.json`.
