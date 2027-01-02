# Load test

Puts the same load on Voxspire, Mojang's server, Fabric with performance mods, and Paper, and compares them. All run Minecraft 26.4.1.

    cargo build --release
    python bench/run.py            # everything, about two hours
    python bench/run.py --quick    # shorter scenes, for a first look
    python bench/run.py --servers vc,paper --scenes mobs,items --repeat 3

## What you need

Runs on Windows with 24 threads: the server gets the first 12, the simulated players the next 12. On a smaller computer, change `SERVER_CPUS` and `PLAYER_CPUS` in `run.py`. The computer must be otherwise idle, or the results mean little.

| Where | What |
|---|---|
| `reference/26.4.1/server.jar` | Mojang's server |
| `reference/tools/jdk25/` | Java 25 |
| `target/bench/jars/paper.jar` | Paper 26.4.1 |
| `target/bench/jars/fabric.jar` | Fabric server launcher for 26.4.1 |
| `target/bench/mods/` | Lithium, FerriteCore, C2ME, Krypton, ScalableLux and Very Many Players, from Modrinth |

`target/bench/versions.txt` lists the versions used. The script writes `eula=true` for the Java servers, so running it means you accept Mojang's EULA.

## Scenes

| Name | What happens |
|---|---|
| `everyday` | 100 players in 20 places walk, build, fight and drop things, with natural spawning |
| `crowd` | 100 players in one place |
| `mobs` | 1200 mobs squeezed into four pens |
| `items` | 3000 stacks on the ground, some carried by water |
| `machines` | 600 pairs of hoppers and 200 redstone clocks with pistons and lamps |
| `explosions` | 800 blocks of TNT in stone, again and again |
| `flying` | 20 players fly in different directions through land that must be made first |
| `together` | Half of `everyday` plus the pens, stacks and machines |

## Reading the results

- `ms/tick` and `P99` come from each server's own `tick query`. Above 50 ms the game runs slow.
- `TPS` and `20 ticks` (the longest second) are measured by the players from the time the server sends them. They also show pauses that a server leaves out of its own figures.
- `cores` and `MB` are the processor time and memory of the server. Java servers get a fixed 6 GB, so their memory says little about what they need.

## What is not equal

- Paper changes some game rules for speed. Voxspire and Fabric with these mods aim to keep Mojang's behaviour.
- Fabric API is left out: with it, the 26.3 server closed every connection. ServerCore needs it and is left out too. Its results may therefore not be the best Fabric can do.
- C2ME, ScalableLux and Very Many Players were alpha versions for 26.3.

## Storm

`python bench/storm.py --minutes 180 --cycle 11` looks for mistakes instead of speed. 100 players do everyday things, among pens and machines, while seven pairs trade, use a shop, craft from chests, die and get their graves back, travel, fell trees, and join and leave. They count their items every round, so anything lost or doubled is noticed. Every few minutes the server is stopped, or killed with `--kill-every`, and carries on with the same world. `--world natural` lets players fly over new land instead. The results are in `storm.txt` in the folder given by `--out`.

`track.py` compares two builds of Voxspire in one scene. The test computer runs it every round to notice when a version has become slower.
