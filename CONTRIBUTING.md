# Contributing

Bug reports and pull requests are welcome. By sending in a change, you agree to the part about contributions in the [licence](LICENSE.txt).

## Reporting a bug

[Open an issue](https://github.com/FliP0x/Voxspire/issues) and say what you did, what happened, and which version you have (`/version`). If something differs from Vanilla, say what Mojang's 26.4.1 server does in the same situation. Never post an invite, `accounts.json`, `accounts.key` or `settings.json`.

## Building the server

You need [Rust](https://rustup.rs) and, on Windows, Microsoft's C++ build tools.

```
cargo build --release -p vs-server
```

The program is then `target/release/voxspire.exe`. It needs data that we may not give you: run `start.bat` from a [release](https://github.com/FliP0x/Voxspire/releases) once, and it makes the folder `data` from Mojang's own server. Then start your build with `--data <that folder>`.

Only Windows is tested.

## The parts

| Folder | What it does |
|---|---|
| `crates/vs-server` | The program: connections, login, console |
| `crates/vs-world` | The game: blocks, entities, mobs, commands, saving, all extras |
| `crates/vs-gen` | Terrain and structures |
| `crates/vs-net` | Packets and NBT |
| `crates/vs-data` | Blocks, items and other registries, read from the game data |
| `crates/vs-math` | Arithmetic and random numbers with the same results as Java |
| `crates/vs-sched` | Spreads work over the cores |
| `crates/vs-plugin` | Runs plugins: WebAssembly in the server, Paper plugins in a Java process |
| `crates/voxspire-plugin`, `examples` | The kit for writing plugins, and two plugins made with it (MIT licence) |
| `java/light`, `java/deep` | The Java side of Paper plugins: our own version of Paper's interface, and the part that lets plugins use Minecraft's classes |
| `crates/vs-swarm` | Simulated players for load tests |
| `client/suite` | Voxspire Suite, the mod for players |
| `bench`, `tools` | Speed comparison, tests against Mojang's server, release scripts |

Some tests, the mod and most tools need Mojang's files in a folder `reference`, which is not part of this repository and must never be.

## How it uses many cores

Loaded chunks that touch each other form an **island**. Islands can't influence each other within a tick, so they run at the same time on different cores. Inside an island everything happens in Vanilla's order, on one core. Making land, light, saving and packets run beside that.

The next tick starts when every island is done. So if one place is too slow, the whole world slows down together instead of getting out of step.

## Rules for changes

1. **Same behaviour as Vanilla, quirks included.** Redstone, farms and mobs have to act as in Mojang's 26.4.1 server.
2. **Faster where possible.** Same result, better way. For changes in busy code, measure before and after.
3. **The number of cores must not change results.**
4. **Extras need a switch** in `crates/vs-world/src/settings.rs`.
5. **Nothing of Mojang's goes into the repository:** no code, textures, sounds or data files.
6. **Items must never be lost or doubled,** not even when something goes wrong halfway.

Writing a plugin needs none of this: see [Plugins](guide/plugins.md).

For anything bigger than a fix, please open an issue first, so that no work is wasted.
