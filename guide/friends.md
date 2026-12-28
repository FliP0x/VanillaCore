# Play with friends

[← Guide](README.md)

## Which file do I start?

| | `start.bat` | `start-for-friends.bat` |
|---|---|---|
| **Who can join** | Only this computer | Everybody who can reach your computer |
| **Invite** | Not needed | Everybody needs one, you too |
| **Mod** | Not needed | Everybody needs VanillaSuite |
| **Operators** | Everybody who joins | Only those you choose |

Both use the same world and settings. Run only one at a time. To change over, type `stop` in the server window and start the other one.

**Why invites?** VanillaCore doesn't check Microsoft accounts yet. Without invites, anybody could join under your name.

## 1. Find your address

- **Friends in your home network:** the local address of your computer. Open the Windows command prompt, type `ipconfig` and look for *IPv4 Address*, often `192.168.…`.
- **Friends on the internet:** your public address. Search the web for "what is my IP". You also have to open the port, see [below](#friends-on-the-internet).

## 2. Make invites

Start `start-for-friends.bat`. In the server window, type your address once:

```
invite address 203.0.113.25
```

Then make an invite for each player, with their exact Minecraft name, **capital letters included**. The server finds a player's things by that name. This one is for Michael:

```
invite Michael
```

The server answers with a long line that starts with `vanillacore:`. Copy the whole line and send it to Michael **in a private message**. Whoever uses it first gets the account.

To make somebody an operator, who may use all commands, add `op`: `invite Michael op`.

An invite works **once** and for **24 hours**.

## 3. What your friends do

1. Install [Fabric](https://fabricmc.net/use/) for Minecraft 26.3.
2. Put [Fabric API](https://modrinth.com/mod/fabric-api) and `vanillasuite.jar` into the `mods` folder. You find the jar in the folder `client` of the download, and [with the releases](https://github.com/FliP0x/VanillaCore/releases).
3. Start the game, open **Multiplayer** and press **Use an invite**.
4. Paste the whole line, choose a password with at least 8 characters, and press **Join**.

The password is only for this server. **Don't use your Microsoft password.** The server is now in the list. The game asks for the password once each time it is started.

## Your own invite

You need one as well. If you play on the computer that runs the server:

```
invite address localhost
invite YourName op
```

Then set the address for your friends again. An invite keeps the address that was set when it was made.

## Friends on the internet

They reach you only if both of these are done:

1. **Firewall:** allow `vc-server.exe` when Windows asks, or open port 25565 (TCP) yourself.
2. **Router:** forward port 25565 (TCP) to the computer that runs the server. The menu is often called *Port forwarding*.

Some internet providers share one address between several customers. Port forwarding does not work then, so ask your provider.

Your public address may change from time to time. If it does, set the new one with `invite address` and send everybody a new invite. Nothing in the world is lost. To avoid that, use a name instead of a number as your address from the start: a *dynamic DNS* service gives you one that always leads to you.

## Managing players

Type these in the server window, or in the game with `/` in front if you are an operator.

| Command | What it does |
|---|---|
| `invite list` | Shows open invites |
| `invite cancel Michael` | Withdraws an invite that has not been used |
| `accounts list` | Shows everybody who may join |
| `accounts op Michael`, `accounts deop Michael` | Makes somebody an operator, or no longer |
| `accounts remove Michael` | Takes the account away |
| `kick Michael`, `ban Michael`, `unban Michael` | Throws somebody out, for now or for good |

## When something doesn't work

| Problem | What to do |
|---|---|
| "This invite is for …, but you are playing as …" | The name has to be the one in the game. Make a new invite with the right name |
| "This invite is incomplete" | Copy the whole line, from `vanillacore:` to the end |
| "This invite has expired, was cancelled, or is for another name" | Make a new invite |
| Password forgotten, or a new computer | Make a new invite with the same name, capital letters included. Nothing in the world is lost |
| "This account is locked" | Two copies of the player's key were used. If that wasn't the player, somebody else may have key and password. Make a new invite and choose a new password |
| "This server has a new address" | Make a new invite. Changing the address in the server list is not enough |
| Five wrong passwords | Wait 15 minutes |
| "This is NOT the server you were invited to" | Players: don't try again, and ask whoever runs the server |
| The game can't connect at all | Check address, firewall and router, and that `start-for-friends.bat` is running |

**Keep a private copy of `accounts.json` and `accounts.key`.** Without them, everybody needs a new invite. Never give them to anybody.
