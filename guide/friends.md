# Play with friends

[← Guide](README.md)

Start `start.bat`. Mojang confirms who everybody is, and you decide who may join. As long as you don't open the port in your router, only computers in your home can reach the server.

## 1. Say who may join

In the server window, open **Whitelist**, type a Minecraft name and press **Invite**. Begin with **your own name** and tick **as operator**: operators may use all commands. Mojang is asked whether the name exists.

Whoever tries to join without being on the list shows up there as well, and you let them in with one click.

To let in everybody who has a Minecraft account, switch the whitelist off.

You can also type it in the console:

```
invite Michael
invite Michael op
```

## 2. Tell them your address

- **Friends in your home network:** the address at the top right of the server window, often `192.168.…`.
- **Friends on the internet:** your public address. Search the web for "what is my IP". You also have to open the port, see [below](#friends-on-the-internet).
- **You, on the same computer:** `localhost`.

They open **Multiplayer**, press **Add Server** and type the address, as with every other server.

### Or send a line that does it for them

With [Voxspire Suite](suite.md) your friends don't have to type anything. Fill in your address once, under **Players reach this server at**. From then on, every invite comes with a long line that starts with `voxspire:`, and **Copy the line** copies it. Michael opens **Multiplayer**, presses **Use an invite**, pastes the line and presses **Join**. The line holds no secret: only Michael's account can use the invite.

## Friends on the internet

They reach you only if both of these are done:

1. **Firewall:** allow `voxspire.exe` when Windows asks, or open port 25565 (TCP) yourself.
2. **Router:** forward port 25565 (TCP) to the computer that runs the server. The menu is often called *Port forwarding*.

Some internet providers share one address between several customers. Port forwarding does not work then, so ask your provider.

Your public address may change from time to time. If it does, tell your friends the new one. To avoid that, use a name instead of a number as your address from the start: a *dynamic DNS* service gives you one that always leads to you.

## Managing players

Type these in the server window, or in the game with `/` in front if you are an operator.

| Command | What it does |
|---|---|
| `invite list` | Shows who was invited but has not joined yet |
| `invite cancel Michael` | Withdraws such an invite |
| `accounts list` | Shows everybody who may join |
| `accounts remove Michael` | Takes somebody off the list |
| `accounts op Michael`, `accounts deop Michael` | Makes somebody an operator, or no longer |
| `accounts move OldName NewName` | Gives a player the things of somebody who played here before Mojang accounts were checked |
| `whitelist off`, `whitelist on` | Lets anybody with a Mojang account join, or only those on the list again |
| `kick Michael`, `ban Michael`, `unban Michael` | Throws somebody out, for now or for good |

`whitelist add`, `remove` and `list` work as well, as on other servers.

## When something doesn't work

| Problem | What to do |
|---|---|
| "You are not white-listed on this server yet." | Let them in on the page **Whitelist** of the server window |
| "Failed to verify username!" or "Invalid session" | The player restarts the game and the launcher |
| "Authentication servers are down" | Mojang can't be reached. Check the server's internet connection, or try again later |
| "This invite is for …, but you are playing as …" | Make a new invite with the name the player has in the game |
| "This invite is incomplete" | Copy the whole line, from `voxspire:` to the end. If that doesn't help, update Voxspire Suite |
| "If it checks Microsoft accounts now, ask for a new invite" | The server used passwords before. Send the player a new line with `invite` |
| The game can't connect at all | Check address, firewall and router, and that the server is running |

## Servers from before

Until version 0.1.0-alpha.2, players needed an invite with a password. When you start the new version, everybody who had an account is on the list and keeps their things, land and homes, as long as the name in the game is still the same. If it isn't, use `accounts move`.

To keep the old way, for example without internet, start the server with `start.bat --login invite`. Everybody then needs Voxspire Suite, and an invite works once and for 24 hours.
