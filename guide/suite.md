# Voxspire Suite

[← Guide](README.md)

One Fabric mod for Minecraft 26.4.1 with everything players want on a Voxspire server: minimap, world map, claims, parties, sorting, and joining with an invite. It needs Fabric API. It works on Windows, Linux and macOS.

**Install it:** put `voxspire-suite.jar` and [Fabric API](https://modrinth.com/mod/fabric-api) into the `mods` folder of [Fabric](https://fabricmc.net/use/) for Minecraft 26.4.1.

Every part has its own switch: **Options → Voxspire Suite**, also from the title screen, or **Settings** on the world map.

## Keys

| Key | What it does |
|---|---|
| **M** | World map |
| **K** | Sets a marker where you stand |
| **U** | Party and land |
| **J** | Finds things in your chests |
| **R** | Recipes |
| **C** | Zoom |
| **B** | Shows your party a place |
| **\`** (left of 1) | Hold it to fell whole trees and mine whole veins |
| **Y**, **N** | Accepts or declines a request |

You can change them under **Options → Controls**.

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

How it works is explained in [Play with friends](friends.md). The rest of this part is only about servers that use passwords (`--login invite`), which show it when you use the invite.

- Your key lies outside the game folder, so a new profile or mod pack keeps it: `%APPDATA%\Voxspire` on Windows, `~/.local/share/voxspire` on Linux, and `Voxspire` in Application Support on macOS. Nobody needs it but you.
- A new computer or a forgotten password needs a new invite.

### What it protects against

- The connection is encrypted, and the server proves who it is before the game answers. A false server learns neither key nor password.
- Joining takes the key file and the password. The server never sees the password itself.
- After five wrong passwords an account has to wait 15 minutes.
- The key file changes with every login. If a copied one is used later with the right password, the account is locked.

It cannot help against somebody who takes over a player's computer, or against a player who hands over both file and password.
