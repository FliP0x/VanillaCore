# Playing on the server

[← Guide](README.md)

The owner of a server can switch each of these off. Without the mod, most of them work through commands; see [Commands](commands.md).

## Your own land

On claimed land nobody else can build or open chests. Land is claimed in chunks, which are 16 × 16 blocks and reach from bottom to top.

- **With Voxspire Suite:** press **M** for the map and right-click a chunk, or drag over several with the right button.
- **Without:** `/oclaims claim` claims the chunk you stand in, `/oclaims claim 1` also those around it. `/oclaims unclaim` gives it up.

You can claim up to 500 chunks. Up to 10 of them can be **force-loaded**: farms and machines there keep running while nobody is near.

**Let somebody use your land:** `/trust Michael chests`. Each level includes the ones before it:

| Level | They may |
|---|---|
| `doors` | Use doors, gates, buttons and levers |
| `chests` | Also open chests. This is what you get without naming a level |
| `shops` | Also run shops |
| `everything` | Do everything |

`/untrust Michael` ends it. `/trust` alone shows whom you trust.

Explosions, damage by mobs, fire and raids are kept off your land. You can allow each one, for example with `/oclaims allow raids true`.

## Parties

Members of a party may use each other's land, see each other on the map and have their own chat.

1. `/oparties create`, or press **U** with Voxspire Suite.
2. `/oparties invite Michael`
3. Michael clicks the message in the chat, or types `/oparties join`.

`/p hello` writes to your party only. `/p` alone switches your chat to the party and back.

Moderators invite and remove members. Admins also rename the party. The owner can hand it over or end it. Allies are only a label and get no rights on your land.

## Getting around

| Command | What it does |
|---|---|
| `/sethome`, `/home` | Remembers a place, and takes you there. Give more homes names: `/sethome mine`, `/home mine` |
| `/homes`, `/delhome mine` | Lists your homes, or removes one |
| `/spawn` | To the start of the world |
| `/back` | To where you died or came from |
| `/tpa Michael` | Asks Michael whether you may come |

You have to stand still for 3 seconds, and wait 30 seconds between two journeys. You have 3 homes. The owner can change these numbers.

`/requests off` stops others from asking you anything. `/requests block Michael` does it for one player.

**Waystones:** right-click a lodestone and give it a name. Whoever has clicked it once can travel to it from any other waystone.

## Trading and shops

**Trade:** stand near somebody and type `/trade Michael`, or sneak and right-click them. Both put in what they offer, and both agree. If anything changes, both have to agree again.

**Shops** work in chests and barrels on claimed land:

1. Look at the chest and type `/shop`, or press **Sell** in the chest with Voxspire Suite.
2. Each column is an offer: on top what you sell, below it one or two prices. There is room for 10 offers.
3. Put the goods into the chest.

Customers right-click the chest and see the window they know from villagers. The payment goes into the same chest, so leave some room. You hear about sales, also about those while you were away. You open the chest as usual, and see it like a customer if you sneak with empty hands.

## Less clicking

- **Harvest:** right-click ripe crops. They are planted again by themselves.
- **Double doors** open together. Sneak to open only one.
- **Sit** on stairs and slabs with a click of the empty hand.
- **Trees and ore veins** come down as a whole while you hold a key. This needs [Voxspire Suite](suite.md).

## When you die

You drop your things as usual. With Voxspire Suite, a skull on the map shows where they are and how long they will still lie there. If the server has **graves** switched on, everything stays in one place that only you can see. Walk over it, and your things go back to their slots.

## Being away

After 5 minutes without a key or the mouse, you count as away. The night doesn't wait for you then. `/afk` does it at once.

`/top` shows rankings: `/top time`, `mined`, `kills`, `walked` or `deaths`.
