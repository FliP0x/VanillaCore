# Voxspire Suite

One Fabric mod for Minecraft 26.3 with everything players want on a Voxspire server: minimap, world map, claims, parties, sorting, and joining with an invite. It needs Fabric API. It works on Windows, Linux and macOS.

It replaces VanillaSuite, as this mod was called before. Remove `vanillasuite.jar` first; the game does not start with both. Maps, markers, settings and logins are taken over.

Every part has its own switch: **Options → Voxspire Suite**, also from the title screen, or **Settings** on the world map.

## Maps

- **M** opens the world map. Drag it to move, turn the wheel to zoom.
- **K** sets a marker where you stand. Markers show on both maps and, with their distance, in the world. The places of your last three deaths are marked with a skull.
- Right-click a chunk, or drag over several with the right button, to claim or free land and to keep it loaded.
- Right-click a marker to edit or hide it, or to be guided there: an arrow shows the way and the distance until you arrive.
- On Voxspire servers the skull also shows how long your things will still lie there. The time stands still while nobody is near. Point at the skull on the world map to see what is left. Once you have picked up everything, the skull disappears.
- Markers can be shared with the party, when they are made or later with a right-click. They show a ring and the name of whoever shared them. The one who shared a marker, moderators and the owner can remove it for everybody.
- Nether portals you have been near are on the map. Point at one to see where it leads, or whether it would build a new portal; right-click it to look at the other side. On other servers only the calculated place is shown.
- Operators can right-click any place, marker or player and teleport there. On Voxspire servers this finds safe ground to stand on and does not stop the world while the land loads.
- **Lag** at the bottom of the world map colours the chunks that take the server's time, from green to red. Point at one to see how much and why. Only operators have this button.
- The buttons at the bottom show another dimension, or caves at another height. In a dimension you are not in, you can look and teleport but not claim.
- Members of your party show wherever they are in your dimension.
- Players, monsters, animals and items can be shown or hidden one by one. Those above or below you are faint. Hold **Shift** to see their faces instead of dots; the settings can make that always or never.
- Underground, the maps show the caves around your height. The Nether is always shown this way.

The maps work on every server. Everything stays on your computer: in `voxspire` and `config/voxspire.json` in the game folder.

## Party and land

**U** opens it, and so does **Party** on the world map.

- Start a party, invite players who are online, or join one that has invited you. Members may use each other's land.
- Moderators also invite and remove members and add allies. Admins also rename the party. Only the owner can hand it over or end it.
- **My land** has the name and colour of your land and what is allowed there: explosions, mob griefing, fire and raids. All of it is off at first.
- Operators can claim for the server, or ignore claims for a while.

The commands `/oparties` and `/oclaims` do the same without the mod.

## Sorting

- One button sorts your inventory, without the hotbar, armour and offhand. In chests, barrels, ender chests and shulker boxes a second one sorts the container.
- With a chest open, a middle click anywhere puts everything from your inventory into it that it already holds. The hotbar stays, and so do items that differ, such as an enchanted sword beside a plain one. In Creative, a middle click on an item still copies it.
- The server moves the items, so none can get lost or be copied. Operators can switch sorting off for everybody in `/dashboard`.

## Finding things in chests

**J** lists everything in the containers on your own claimed land, in all dimensions. Type part of a name, then click a line, or press Enter for everything in the list. The containers shine through walls and floors, with the number of things in each, and are dots on the maps. A container goes dark a few seconds after you have walked up to it, which you can switch off in the map settings. All of them go dark after a minute, or the time you set there.

Things inside shulker boxes and bundles count too. Land of your party is not searched. This needs a Voxspire server.

## Recipes, and crafting from chests

**R** opens a list of all items, in a chest or crafting table for the item under the mouse. Click an item to see how to make it, right-click it for what it is used for, and see **Found** for where it comes from: loot, mobs, fishing and trades. Everything is read from the files of the game, so new versions bring their recipes along.

On Voxspire servers the same window crafts with what lies in the chests on your own land, 16 blocks around you:

- Choose how often: 1, 16, 64, or a number of your own. Before you click, it shows what will be taken from you and from the chests, and what stays there. Your own things go first.
- Recipes with three rows or columns need an open crafting table. The table itself works as always.
- The **Craft** button in a chest keeps that chest out of it. Shops are never used.

## Trading and shops

- **Trade:** stand next to somebody, sneak and right-click them. Or use **Trade** in the party window, or `/trade <name>`. They accept with **Y** or decline with **N**. Both put in what they offer and both agree. Any change ends the agreement, and nobody can agree to something that has just changed.
- **Shops:** press **Sell** in a chest on claimed land, or look at the chest and type `/shop`. Each column is an offer: what you sell on top, below it one or two prices. What is for sale floats above the chest. Customers right-click it and see the window they know from villagers. The payment goes into the same chest, and you hear about sales, also those while you were away. The owner opens the chest as usual, and sneaks with empty hands to see it as a customer.

## Digging, graves and travelling

Each server decides which of these it offers.

- Hold **\`** (left of 1) while you dig: a natural tree comes down as a whole, and so does a vein of ore. The tool wears as usual and is never used up by it.
- Right-click ripe crops to harvest and replant them.
- A server with graves keeps everything you carried in one place where you died. Walk over it to get it back into its old slots.
- **Waystones:** right-click a lodestone and give it a name. Whoever has clicked it once can travel to it from any other waystone, by right-click or from the world map.
- Villages, temples and other structures you have been in are on the maps.

## Small helpers

- What you look at, at the top: its name, the right tool, what is in a furnace or chest, what a shop sells.
- **C** zooms, the wheel zooms further. **B** points something out to your party.
- Effects with their time above the hotbar, a warning before a tool breaks, the next stack or tool when one is used up, and a look into shulker boxes in tooltips.

## Joining with an invite

1. Install Fabric Loader (0.19 or newer) for Minecraft 26.3.
2. Put Fabric API and `voxspire-suite.jar` into the `mods` folder.
3. Copy the invite you were sent. In the game, open Multiplayer and press **Use an invite**.
4. Paste the invite, choose a password of your own for this server, and join. The server is now in your list.

After that you join from the server list. The game asks for the password once each time you start it.

- An invite works once and for 24 hours. Whoever uses it first gets the account, so don't pass it on.
- Your key lies outside the game folder, so a new profile or mod pack keeps it: `%APPDATA%\Voxspire` on Windows, `~/.local/share/voxspire` on Linux, and `Voxspire` in Application Support on macOS. Nobody needs it but you.
- A new computer or a forgotten password needs a new invite.
- If the game says "This is NOT the server you were invited to", don't try again. Ask whoever runs the server.

### For the server owner

Start the server with `start-for-friends.bat`, then type in its window:

| Command | Effect |
|---|---|
| `invite address <address>` | Sets the address that invites lead to. Do this first |
| `invite <name>` | Makes an invite for a player |
| `invite <name> op` | The same for an operator |
| `invite list`, `invite cancel <name>` | Shows or withdraws open invites |
| `accounts list` | Shows the accounts |
| `accounts op <name>`, `accounts deop <name>` | Changes who is an operator |
| `accounts remove <name>` | Kicks a player and forgets the account |

Send each invite privately. Players outside your network also need the port opened in the firewall and forwarded in the router. With a tunnel program, players seem to come from this computer, which is why `start-for-friends.bat` always asks for accounts.

Keep a private copy of `accounts.json` and `accounts.key`. Without the key file, everybody needs a new invite. Somebody who has it can pretend to be your server.

### What it protects against

- The connection is encrypted, and the server proves who it is before the game answers. A false server learns neither key nor password.
- Joining takes the key file and the password. The server never sees the password itself.
- After five wrong passwords an account has to wait 15 minutes.
- The key file changes with every login. If a copied one is used later with the right password, the account is locked.

It cannot help against somebody who takes over a player's computer, or against a player who hands over both file and password.

## Credits

The idea of claims and parties comes from [Open Parties and Claims](https://github.com/thexaero/open-parties-and-claims) by Xaero, the ideas for the maps from Xaero's Minimap and World Map. No code, pictures or file formats come from them or from any other map mod.

The source code is at https://github.com/FliP0x/Voxspire. Voxspire Suite may be used and shared free of charge, unchanged. It is not an official Minecraft product.
