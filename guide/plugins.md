# Plugins and data packs

[← Guide](README.md)

Voxspire runs three kinds of additions:

| | Where it goes | What it is |
|---|---|---|
| [Paper plugins](#paper-plugins) | `plugins` | The `.jar` files you know from Paper. **Experimental** |
| [Voxspire plugins](#write-a-voxspire-plugin) | `plugins` | `.wasm` files written for Voxspire: small, fast, and shut off from your computer |
| [Data packs](#data-packs) | `world\datapacks` | Folders or `.zip` files, as in Vanilla |

Fabric, Forge and NeoForge mods don't run on the server.

## Paper plugins

Voxspire has no Paper server inside. A small Java program beside it runs the plugins and passes on what they do. Without a Paper plugin, Java doesn't run at all.

### Install one

1. Look it up in the [list of tested plugins](plugin-compatibility.md).
2. Make a [backup](server.md#backups), or try it on a copy of your server folder.
3. Put the `.jar` into the folder `plugins` beside `start.bat`. Make the folder if there is none.
4. Start the server again.

**The first time, this takes a few minutes.** Voxspire gets Paper from [papermc.io](https://papermc.io), and Java from [adoptium.net](https://adoptium.net) if yours is missing or too old. It prepares both on your computer, in the folder `paper-support`. Later starts only take some seconds longer than without plugins.

> [!WARNING]
> A Paper plugin can do everything on your computer that you can, as on any Paper server. Only use plugins from people you trust.

### Commands

Type these in the server window, or as an operator in the game:

| Command | What it does |
|---|---|
| `plugins` | Lists your plugins |
| `plugins check` | Looks into every plugin without running it, and says what should work and what won't |
| `plugins check <file>` | The same for one file |

### Good to know

- Plugins keep their settings in their own folder in `plugins`, as on Paper.
- If a plugin has a command that Voxspire also has, such as `/home`, Voxspire's comes first. Put the plugin's name in front to use the other one, like `/sethome-home` for the plugin SetHome.
- Plugins need memory of their own. How much depends on the plugin.
- If Java stops answering for 10 seconds, Voxspire ends it and goes on without the plugins.
- You may not need a plugin at all: [homes, claims, trading, shops](playing.md) and [undoing griefing](server.md#who-did-that-undo-griefing) are built in.

### When a plugin doesn't work

Look into `logs\latest.log`. Then [tell us](https://github.com/FliP0x/Voxspire/issues) the name and version of the plugin, what you did, and the lines in the log about it. Logs can contain names, places and chat, so look through them first.

## Data packs

Put them into `world\datapacks` and start the server again. Functions, recipes, loot tables, advancements, predicates, tags, dialogs and enchantments work, and so does most of the rest. Dimension types and filters are ignored for now.

## Write a Voxspire plugin

A Voxspire plugin is one WebAssembly file, written in Rust. The same file runs on every system.

- **All or nothing.** What your plugin changes only counts once its function has returned. If it crashes or takes too long, nothing has happened: no item is lost, and none is there twice.
- **No threads to think about.** Voxspire runs your plugin on several cores by itself.
- **Data is saved with the world**, in one piece and in every backup.
- **Fast.** In our measurement, calling an empty plugin took less than a millionth of a second.
- **Shut off.** A plugin can't reach files, the internet or other programs. It only gets what the server gives it.

> [!NOTE]
> This interface is young and will still change.

### A first plugin

You need [Rust](https://rustup.rs), and once: `rustup target add wasm32-unknown-unknown`

Make a project with `cargo new --lib hello`, and put this into `Cargo.toml`:

```toml
[package]
name = "hello"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
voxspire-plugin = { git = "https://github.com/FliP0x/Voxspire" }
```

This into `.cargo/config.toml`, so that the file fits Voxspire:

```toml
[build]
target = "wasm32-unknown-unknown"

[target.wasm32-unknown-unknown]
rustflags = ["-C", "link-arg=--export=__heap_base", "-C", "link-arg=--export=__stack_pointer", "-C", "link-arg=-zstack-size=131072", "-C", "link-arg=--stack-first"]
```

And this into `src/lib.rs`. It counts how often somebody has joined, and doesn't let anybody break diamond blocks:

```rust
use voxspire_plugin::*;

struct Hello;
plugin!(Hello);

impl Plugin for Hello {
    fn about() -> About {
        About {
            name: "hello".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            text: "Says hello".into(),
            on: on(&[On::Joined, On::Break]),
            commands: vec![command("visits", "Says how often you were here")],
        }
    }

    fn event(what: On, e: &mut Event) -> Result<(), String> {
        let Some(player) = &e.player else { return Ok(()) };
        match what {
            On::Joined => {
                let n = player.data().get::<i32>("visits").unwrap_or(0) + 1;
                player.data().set("visits", &n);
                player.tell(&format!("Hello {}! This is visit number {n}.", player.name));
            }
            On::Break if e.block.as_ref().is_some_and(|b| b.name.ends_with("diamond_block")) => {
                return Err("That one stays here".into());
            }
            _ => {}
        }
        Ok(())
    }

    fn command(c: &Command) -> Result<String, String> {
        let me = c.by.as_ref().ok_or("Only players have visits")?;
        Ok(format!("You were here {} times", me.data().get::<i32>("visits").unwrap_or(0)))
    }
}
```

Build it with `cargo build --release`. Put `target/wasm32-unknown-unknown/release/hello.wasm` into `plugins` and start the server again.

### How it works

**Events.** List what you want to hear about in `on`. There are 75 kinds, each explained in [`On`](../crates/voxspire-plugin/src/lib.rs). Many are questions, asked before something happens. To refuse, return `Err` with the reason, which the player sees above the hotbar. Some parts can be changed, such as the damage in `On::Hurt` or the text in `On::Chat`.

| About | Events |
|---|---|
| Blocks | `Break` `Place` `Use` `Dig` `LetGo` `Broke` `Placed` `Change` `Sign` `Piston` `Flow` `Burn` `Explode` `Prime` `Power` `Dispense` `Carry` `Portal` |
| Players | `Enter` `Joined` `Left` `Kick` `Moved` `Teleport` `Travelled` `Respawned` `Mode` `Sneak` `Sleep` `Hunger` `Experience` `Advancement` |
| Items and screens | `UseItem` `Drop` `PickUp` `Eat` `Held` `Swap` `Open` `Click` `Closed` `Book` `Fish` |
| Mobs and fighting | `Hurt` `Died` `Dying` `Killed` `Saved` `Heal` `Ignite` `Shoot` `Hit` `Swing` `Target` `Spawn` `UseEntity` `Shear` `Breed` `Tame` `Ride` |
| Chat and commands | `Chat` `Command` `ServerCommand` `Complete` `Names` |
| The server | `Started` `Stopping` `Second` `Minute` `Timer` `Weather` `Chunk` `Message` `Client` `Other` |

**What you can do.**

| | |
|---|---|
| Players | `online()`, and for each `tell` `hint` `spot` `send` `put` |
| Items | `item("diamond", 3)`, and for each player `held` `take_held` `give` `count` `take` |
| Menus | `player.show(&menu)`: a chest of things to click. Clicks come as `On::Click` |
| The world | `block_at`, and `run("...")` for every command of the game |
| Time | `after(ticks, "name")`, which comes back as `On::Timer` |
| Mods | `player.packet` and `On::Message`, to talk to a mod of the player |
| Data | `player.data()` and `server()`, each with `get` `set` `forget` `names` |

**Three rules.**

1. **Variables don't last.** Each call starts afresh, so keep everything that matters with `set`.
2. **A call may take a tenth of a second and 64 MB at most.** A function that breaks five times in a row is switched off. The rest of the plugin goes on.
3. **Commands from `run` happen after your function**, and only if it ended well.

**Examples:** [warps](../examples/warps/src/lib.rs) (places for everybody) and [deposit](../examples/deposit/src/lib.rs) (a safe box for items).

The kit and the examples have the [MIT licence](../crates/voxspire-plugin/LICENSE). You may copy from them, and your plugin belongs to you: share it or sell it under any licence you like.
