package light;

import static light.Events.*;

import io.papermc.paper.event.entity.EntityPushedByEntityAttackEvent;
import io.papermc.paper.event.player.PlayerItemFrameChangeEvent;
import java.util.*;
import org.bukkit.*;
import org.bukkit.block.*;
import org.bukkit.entity.*;
import org.bukkit.event.*;
import org.bukkit.event.block.*;
import org.bukkit.event.entity.*;
import org.bukkit.event.hanging.*;
import org.bukkit.event.player.*;
import org.bukkit.event.vehicle.*;
import org.bukkit.event.weather.LightningStrikeEvent;
import org.bukkit.event.inventory.*;
import org.bukkit.inventory.*;
import org.bukkit.potion.PotionEffect;
import org.bukkit.util.Vector;

/** What few plugins wait for. The server only tells of a kind once somebody does. */
@SuppressWarnings({"unchecked", "deprecation", "removal"})
final class Rare {
    interface Way { boolean go(E e); }
    private record Kind(Class<?>[] from, Way way) {}
    private static final Map<String, Kind> KINDS = new LinkedHashMap<>();
    private static void kind(String n, Way w, Class<?>... from) { KINDS.put(n, new Kind(from, w)); }
    static Collection<Class<?>> all() { var l = new ArrayList<Class<?>>(); KINDS.values().forEach(k -> l.addAll(List.of(k.from))); return l; }
    /** The kinds somebody waits for. */
    static List<String> names() { return KINDS.entrySet().stream().filter(k -> k.getValue().from.length == 0 || on(k.getValue().from) || k.getKey().equals("strike") && Light.deep != null && Light.deep.cares("strike")).map(Map.Entry::getKey).toList(); }
    static boolean handle(E e) { var k = KINDS.get(e.text); return k == null || k.way.go(e); }

    private static <T extends Enum<T>> T one(Class<T> c, String s, T or) { try { return Enum.valueOf(c, s.toUpperCase(Locale.ROOT)); } catch (IllegalArgumentException x) { return or; } }
    private static Entity by(E e) { return e.by == null ? null : e.by.entity(); }
    private static BlockState then(E e) { var s = e.block.block().getState(); s.setBlockData(Bukkit.createBlockData(e.screen)); return s; }
    private static Location turned(Location l, Entity e) { var n = e.getLocation(); n.setWorld(l.getWorld()); n.setX(l.getX()); n.setY(l.getY()); n.setZ(l.getZ()); return n; }
    private static Vector push(E e) { return e.to.toVector(); }
    private static void push(E e, Vector v) { e.to = new Location(e.to.getWorld(), v.getX(), v.getY(), v.getZ()); }

    /** What came along as `data`, with nothing where nothing is. */
    private static List<Thing> things(E e) { var u = new Light.Unpack(e.data); return u.list(() -> u.maybe(u::item)); }
    private static void things(E e, List<? extends ItemStack> l) { var a = new ArrayList<ItemStack>(l); a.replaceAll(i -> i == null || i.isEmpty() ? null : i); e.data = new Light.Pack().list(a, Light.Pack::item).all(); }
    private static Thing full(ItemStack i) { return i == null || i.isEmpty() ? null : Thing.of(i); }
    private static String key(org.bukkit.enchantments.Enchantment n) { return n.getKey().getKey(); }
    private static org.bukkit.enchantments.Enchantment enchantment(String n) { return Names.one(org.bukkit.enchantments.Enchantment.class, n.replace("minecraft:", "")); }

    /** A menu whose result is being worked out. */
    private static boolean prepare(E e) {
        var t = Bags.SCREENS.getOrDefault(e.screen, InventoryType.CRAFTING); boolean craft = t == InventoryType.CRAFTING || t == InventoryType.WORKBENCH; var in = things(e); var all = new ArrayList<Thing>(in); all.add(craft ? 0 : in.size(), e.item);
        var laid = new Bags.Laid(t, all.toArray(Thing[]::new), null); laid.cost = (int) e.number; laid.name = e.list.isEmpty() ? "" : e.list.getFirst(); int out = craft ? 0 : in.size();
        var view = new Bags.View(e.some(), laid) { public int getRepairCost() { return laid.cost; } public void setRepairCost(int n) { laid.cost = n; } public String getRenameText() { return laid.name; } public int getMaximumRepairCost() { return 40; } public int getRepairItemCountCost() { return 1; } }; var v = view.show();
        if (craft) { if (on(PrepareItemCraftEvent.class)) fire(new PrepareItemCraftEvent((CraftingInventory) v.getTopInventory(), v, false)); }
        else { var x = switch (t) { case ANVIL -> new PrepareAnvilEvent((org.bukkit.inventory.view.AnvilView) v, e.item); case SMITHING -> new PrepareSmithingEvent(v, e.item); default -> new PrepareGrindstoneEvent(v, e.item); }; fire(x); laid.put(out, x.getResult()); }
        e.item = full(laid.get(out)); e.number = laid.cost; return true;
    }

    static {
        // ---- menus, ovens and what they make ----
        kind("prepare", Rare::prepare, PrepareItemCraftEvent.class, PrepareInventoryResultEvent.class, com.destroystokyo.paper.event.inventory.PrepareResultEvent.class, PrepareAnvilEvent.class, PrepareSmithingEvent.class, PrepareGrindstoneEvent.class);
        kind("smelt", e -> { var x = new FurnaceSmeltEvent(e.block.block(), things(e).getFirst(), e.item); if (!may(x)) return false; e.item = full(x.getResult()); return true; }, FurnaceSmeltEvent.class);
        kind("cook", e -> { var x = new BlockCookEvent(e.block.block(), things(e).getFirst(), e.item); if (!may(x)) return false; e.item = full(x.getResult()); return true; }, BlockCookEvent.class);
        kind("burn", e -> { var x = new FurnaceBurnEvent(e.block.block(), e.item, (int) e.number); if (!may(x) || !x.isBurning()) return false; e.number = x.getBurnTime(); return true; }, FurnaceBurnEvent.class);
        kind("extract", e -> { var x = new FurnaceExtractEvent(e.who(), e.block.block(), e.item, e.item.getAmount(), (int) e.number); fire(x); e.number = x.getExpToDrop(); return true; }, FurnaceExtractEvent.class);
        kind("brew", e -> { var l = new ArrayList<ItemStack>(things(e)); l.replaceAll(i -> i == null ? new Thing(Material.AIR, 0, new Tag()) : i); var x = new BrewEvent(e.block.block(), (BrewerInventory) ((InventoryHolder) e.block.block().getState(false)).getInventory(), l, (int) e.number); if (!may(x)) return false; things(e, x.getResults()); return true; }, BrewEvent.class);
        kind("crafter", e -> {
            var i = ((InventoryHolder) e.block.block().getState(false)).getInventory(); var r = Cook.by(i.getContents()) instanceof CraftingRecipe c ? c : new ShapelessRecipe(e.item.getType().getKey(), e.item.clone()); var x = new CrafterCraftEvent(e.block.block(), r, e.item); if (!may(x)) return false; e.item = full(x.getResult()); return true;
        }, CrafterCraftEvent.class);
        kind("enchant", e -> {
            var m = new LinkedHashMap<org.bukkit.enchantments.Enchantment, Integer>(); for (var s : e.list.subList(1, e.list.size())) { var w = s.split(" "); m.put(enchantment(w[0]), Integer.parseInt(w[1])); } var first = m.entrySet().iterator().next(); int b = Integer.parseInt(e.list.getFirst());
            var v = new Bags.View(e.some(), new Bags.Laid(InventoryType.ENCHANTING, new Thing[]{e.item, null}, null)).show(); var x = new org.bukkit.event.enchantment.EnchantItemEvent(e.who(), v, e.block == null ? null : e.block.block(), e.item, (int) e.number, m, first.getKey(), first.getValue(), b); if (!may(x)) return false;
            var l = new ArrayList<String>(); l.add(e.list.getFirst()); x.getEnchantsToAdd().forEach((k, n) -> l.add(key(k) + " " + n)); e.list = l; return true;
        }, org.bukkit.event.enchantment.EnchantItemEvent.class);
        kind("offers", e -> {
            var o = new org.bukkit.enchantments.EnchantmentOffer[3]; for (int i = 0; i < 3; i++) { var w = e.list.get(i).split(" "); int c = Integer.parseInt(w[0]); if (c > 0 && w.length > 2 && !w[1].isEmpty()) o[i] = new org.bukkit.enchantments.EnchantmentOffer(enchantment(w[1]), Integer.parseInt(w[2]), c); }
            var v = (org.bukkit.inventory.view.EnchantmentView) new Bags.View(e.some(), new Bags.Laid(InventoryType.ENCHANTING, new Thing[]{e.item, null}, null)).show(); if (!may(new org.bukkit.event.enchantment.PrepareItemEnchantEvent(e.who(), v, e.block.block(), e.item, o, (int) e.number))) return false;
            e.list = new ArrayList<>(Arrays.stream(o).map(x -> x == null ? "0  0" : x.getCost() + " " + key(x.getEnchantment()) + " " + x.getEnchantmentLevel()).toList()); return true;
        }, org.bukkit.event.enchantment.PrepareItemEnchantEvent.class);
        kind("trade", e -> {
            var own = things(e); var r = new MerchantRecipe(e.item, 0, 99, true); for (int i = 0; i < 2 && i < own.size(); i++) if (own.get(i) != null) r.addIngredient(own.get(i)); var t = (AbstractVillager) e.target.entity(); int n = (int) e.number; if (n >= 0 && n < t.getRecipeCount()) r = t.getRecipe(n);
            return may(new io.papermc.paper.event.player.PlayerTradeEvent(e.who(), t, r, true, true));
        }, io.papermc.paper.event.player.PlayerPurchaseEvent.class, io.papermc.paper.event.player.PlayerTradeEvent.class);
        kind("lectern", e -> { var s = (Lectern) e.block.block().getState(); return may(new PlayerTakeLecternBookEvent(e.who(), (LecternInventory) s.getInventory(), s)); }, PlayerTakeLecternBookEvent.class);
        kind("drops", e -> {
            var b = e.block.block(); var at = b.getLocation().add(0.5, 0.5, 0.5); var all = new ArrayList<Item>(); for (var i : things(e)) if (i != null) all.add(draft("item", at, new Tag().with("Item", i.tag())));
            if (!may(new BlockDropItemEvent(b, Blocks.snap(Light.body(b, Blocks.Place.class), State.read(e.screen), new Tag()), e.who(), all))) return false; things(e, all.stream().map(Item::getItemStack).toList()); return true;
        }, BlockDropItemEvent.class);
        kind("block xp", e -> { var x = new BlockExpEvent(e.block.block(), (int) e.number); fire(x); e.number = Math.max(0, x.getExpToDrop()); return true; }, BlockExpEvent.class);
        kind("sponge", e -> {
            var from = e.block.block(); var seen = new LinkedHashSet<Block>(List.of(from)); var all = new ArrayList<BlockState>(); var near = List.of(from);
            for (int far = 0; far < 7 && all.size() < 64 && !near.isEmpty(); far++) { var next = new ArrayList<Block>(); for (var b : near) for (var f : List.of(BlockFace.DOWN, BlockFace.UP, BlockFace.NORTH, BlockFace.SOUTH, BlockFace.WEST, BlockFace.EAST)) { var n = b.getRelative(f); if (all.size() < 64 && seen.add(n) && n.getType() == Material.WATER) { next.add(n); var s = n.getState(); s.setType(Material.AIR); all.add(s); } } near = next; }
            return may(new SpongeAbsorbEvent(from, all));
        }, SpongeAbsorbEvent.class);
        kind("pot", e -> may(new io.papermc.paper.event.player.PlayerFlowerPotManipulateEvent(e.who(), e.block.block(), e.item, e.number != 0)), io.papermc.paper.event.player.PlayerFlowerPotManipulateEvent.class);
        // ---- players and the server ----
        kind("egg", e -> {
            var by = by(e); var egg = (Egg) e.target.entity(); var type = Beings.type(e.list.getFirst()); int n = (int) e.number;
            if (by instanceof Player p && on(PlayerEggThrowEvent.class)) { var x = new PlayerEggThrowEvent(p, egg, n > 0, (byte) n, type); fire(x); n = x.isHatching() ? x.getNumHatches() : 0; type = x.getHatchingType(); }
            var x = new com.destroystokyo.paper.event.entity.ThrownEggHatchEvent(egg, n > 0, (byte) n, type); fire(x); e.number = x.isHatching() ? x.getNumHatches() : 0; e.list = new ArrayList<>(List.of(x.getHatchingType().getKey().getKey())); return true;
        }, PlayerEggThrowEvent.class, com.destroystokyo.paper.event.entity.ThrownEggHatchEvent.class);
        kind("bottle", e -> { var x = new ExpBottleEvent((ThrownExpBottle) e.target.entity(), (int) e.number); fire(x); e.number = x.getExperience(); return true; }, ExpBottleEvent.class);
        kind("firework", e -> may(new FireworkExplodeEvent((Firework) e.target.entity())), FireworkExplodeEvent.class);
        kind("wake", e -> may(new PlayerBedLeaveEvent(e.who(), e.block.block(), true)), PlayerBedLeaveEvent.class);
        kind("criterion", e -> { var a = Us.advancement(NamespacedKey.fromString(e.list.get(0))); return a == null || may(new com.destroystokyo.paper.event.player.PlayerAdvancementCriterionGrantEvent(e.who(), a, e.list.get(1))); }, com.destroystokyo.paper.event.player.PlayerAdvancementCriterionGrantEvent.class);
        kind("level", e -> may(new PlayerLevelChangeEvent(e.who(), (int) e.number, Integer.parseInt(e.screen))), PlayerLevelChangeEvent.class);
        kind("world spawn", e -> may(new org.bukkit.event.world.SpawnChangeEvent(e.to.getWorld(), e.to)), org.bukkit.event.world.SpawnChangeEvent.class);
        kind("rule", e -> { var r = Names.one(GameRule.class, e.screen); if (r == null) return true; var x = new io.papermc.paper.event.world.WorldGameRuleChangeEvent(Bukkit.getWorlds().getFirst(), Plugins.sender(e.player), r, e.list.getFirst()); return may(x); }, io.papermc.paper.event.world.WorldGameRuleChangeEvent.class);
        kind("difficulty", e -> may(new io.papermc.paper.event.world.WorldDifficultyChangeEvent(Bukkit.getWorlds().getFirst(), Plugins.Stack.of(Plugins.sender(e.player)), Difficulty.valueOf(e.screen.toUpperCase(Locale.ROOT)))), io.papermc.paper.event.world.WorldDifficultyChangeEvent.class);
        // Whether the plugins that look after permissions have something to say about a command of the game.
        kind("may use", e -> { var p = e.who(); e.screen = java.util.stream.Stream.of("minecraft.command." + e.screen, "voxspire.command." + e.screen).filter(p::isPermissionSet).findFirst().map(n -> p.hasPermission(n) ? "yes" : "no").orElse(""); return true; });
        kind("unknown command", e -> { var old = net.kyori.adventure.text.Component.text(e.list.getFirst()); var x = new org.bukkit.event.command.UnknownCommandEvent(Plugins.Stack.of(Plugins.sender(e.player)), e.screen, old); fire(x); e.list = new ArrayList<>(List.of(x.message() == null ? "" : net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer.plainText().serialize(x.message()))); return true; }, org.bukkit.event.command.UnknownCommandEvent.class);
        kind("velocity", e -> { var x = new PlayerVelocityEvent(e.who(), e.to.toVector()); if (!may(x)) return false; push(e, x.getVelocity()); return true; }, PlayerVelocityEvent.class);
        kind("recipe", e -> may(new PlayerRecipeDiscoverEvent(e.who(), NamespacedKey.fromString(e.screen), true)), PlayerRecipeDiscoverEvent.class);
        kind("home", e -> {
            var w = e.screen.toUpperCase(Locale.ROOT); var a = new com.destroystokyo.paper.event.player.PlayerSetSpawnEvent(e.who(), com.destroystokyo.paper.event.player.PlayerSetSpawnEvent.Cause.valueOf(w), e.to, e.number != 0, true, net.kyori.adventure.text.Component.translatable("block.minecraft.set_spawn")); if (!may(a)) return false;
            var x = new PlayerSpawnChangeEvent(e.who(), a.getLocation(), a.isForced(), PlayerSpawnChangeEvent.Cause.valueOf(w)); if (!may(x)) return false; e.to = x.getNewSpawn(); e.number = x.isForced() ? 1 : 0; return true;
        }, com.destroystokyo.paper.event.player.PlayerSetSpawnEvent.class, PlayerSpawnChangeEvent.class);
        kind("watch", e -> {
            var t = e.target == null ? null : e.target.entity(); if (e.number == 0) return may(new com.destroystokyo.paper.event.player.PlayerStopSpectatingEntityEvent(e.who(), t));
            return may(new com.destroystokyo.paper.event.player.PlayerStartSpectatingEntityEvent(e.who(), e.by == null ? e.who() : by(e), t));
        }, com.destroystokyo.paper.event.player.PlayerStartSpectatingEntityEvent.class, com.destroystokyo.paper.event.player.PlayerStopSpectatingEntityEvent.class);
        kind("stares", e -> { if (!(e.target.entity() instanceof Enderman m) || !(by(e) instanceof Player p)) return true; var x = new com.destroystokyo.paper.event.entity.EndermanAttackPlayerEvent(m, p); x.setCancelled(e.number == 0); e.number = may(x) ? 1 : 0; return true; }, com.destroystokyo.paper.event.entity.EndermanAttackPlayerEvent.class);
        kind("orb wait", e -> { var x = new PlayerExpCooldownChangeEvent(e.who(), (int) e.number, PlayerExpCooldownChangeEvent.ChangeReason.PICKUP_ORB); fire(x); e.number = x.getNewCooldown(); return true; }, PlayerExpCooldownChangeEvent.class);
        kind("around", e -> may(new com.destroystokyo.paper.event.entity.PlayerNaturallySpawnCreaturesEvent(e.who(), (byte) 8)), com.destroystokyo.paper.event.entity.PlayerNaturallySpawnCreaturesEvent.class);
        kind("crowded", e -> { var x = new io.papermc.paper.event.player.PlayerServerFullCheckEvent(Profiles.make(e.player.id(), e.player.name()), net.kyori.adventure.text.Component.translatable("multiplayer.disconnect.server_full"), e.number == 0); fire(x); e.number = x.isAllowed() ? 1 : 0; e.screen = x.kickMessage() instanceof net.kyori.adventure.text.TranslatableComponent ? "" : net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer.plainText().serialize(x.kickMessage()); return true; }, io.papermc.paper.event.player.PlayerServerFullCheckEvent.class);
        kind("chest", e -> { var x = new io.papermc.paper.event.entity.ItemTransportingEntityValidateTargetEvent(e.target.entity(), e.block.block()); fire(x); return x.isAllowed(); }, io.papermc.paper.event.entity.ItemTransportingEntityValidateTargetEvent.class);
        kind("shows", e -> { var x = new VaultDisplayItemEvent(e.block.block(), full(e.item)); if (!may(x)) return false; e.item = full(x.getDisplayItem()); return true; }, VaultDisplayItemEvent.class);
        kind("resonate", e -> {
            var l = new ArrayList<LivingEntity>(); for (var s : e.list) { var p = s.split(" "); if (Beings.of(new UUID(Long.parseUnsignedLong(p[0].substring(0, 16), 16), Long.parseUnsignedLong(p[0].substring(16), 16)), p[1], "") instanceof LivingEntity x) l.add(x); }
            var x = new BellResonateEvent(e.block.block(), l); fire(x); var left = new ArrayList<String>(); for (var o : x.getResonatedEntities()) if (!(o instanceof Raider r) || may(new io.papermc.paper.event.block.BellRevealRaiderEvent(e.block.block(), r))) left.add(o.getUniqueId().toString().replace("-", "")); e.list = left; return true;
        }, BellResonateEvent.class, io.papermc.paper.event.block.BellRevealRaiderEvent.class);
        kind("border", e -> {
            var w = e.to.getWorld(); var b = w.getWorldBorder(); var n = new double[4]; for (int i = 1; i < e.list.size(); i++) n[i - 1] = Double.parseDouble(e.list.get(i));
            switch (e.list.getFirst()) {
                case "done" -> fire(new io.papermc.paper.event.world.border.WorldBorderBoundsChangeFinishEvent(w, b, n[0], n[1], n[2] * 50));
                case "size" -> { var x = new io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent(w, b, n[2] > 0 ? io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent.Type.STARTED_MOVE : io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent.Type.INSTANT_MOVE, n[0], n[1], (long) n[2]); if (!may(x)) return false; e.list = new ArrayList<>(List.of("size", "" + n[0], "" + x.getNewSize(), "" + x.getDurationTicks())); }
                default -> { var x = new io.papermc.paper.event.world.border.WorldBorderCenterChangeEvent(w, b, new Location(w, n[0], 0, n[1]), new Location(w, n[2], 0, n[3])); if (!may(x)) return false; e.list = new ArrayList<>(List.of("center", "" + n[0], "" + n[1], "" + x.getNewCenter().getX(), "" + x.getNewCenter().getZ())); }
            } return true;
        }, io.papermc.paper.event.world.border.WorldBorderBoundsChangeFinishEvent.class, io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent.class, io.papermc.paper.event.world.border.WorldBorderCenterChangeEvent.class);
        kind("track", e -> may(new io.papermc.paper.event.player.PlayerTrackEntityEvent(e.who(), e.target.entity())), io.papermc.paper.event.player.PlayerTrackEntityEvent.class);
        kind("untrack", e -> may(new io.papermc.paper.event.player.PlayerUntrackEntityEvent(e.who(), e.target.entity())), io.papermc.paper.event.player.PlayerUntrackEntityEvent.class);
        kind("worn", e -> { var l = things(e); var none = new Thing(Material.AIR, 0, new Tag()); return may(new com.destroystokyo.paper.event.player.PlayerArmorChangeEvent(e.who(), com.destroystokyo.paper.event.player.PlayerArmorChangeEvent.SlotType.valueOf(e.screen.toUpperCase(Locale.ROOT)), l.get(0) == null ? none : l.get(0), l.get(1) == null ? none : l.get(1))); }, com.destroystokyo.paper.event.player.PlayerArmorChangeEvent.class);
        kind("ping", e -> {
            java.net.InetAddress a; try { a = java.net.InetAddress.ofLiteral(e.screen); } catch (RuntimeException x) { a = java.net.InetAddress.getLoopbackAddress(); } var from = new java.net.InetSocketAddress(a, 0); var icon = Bukkit.getServerIcon();
            var x = new com.destroystokyo.paper.event.server.PaperServerListPingEvent(Light.as(com.destroystokyo.paper.network.StatusClient.class, new Light.Body() { public Object getAddress() { return from; } public Object getSocketAddress() { return from; } public int getProtocolVersion() { return (int) e.to.getY(); } public Object getVirtualHost() { return null; } }), Nbt.text(Nbt.parse(e.list.get(0))), (int) e.number, (int) e.to.getX(), e.list.get(1), (int) e.to.getY(), icon, "localhost");
            if (!may(x)) return false; var l = new ArrayList<String>(List.of(net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson().serialize(x.motd()), x.getVersion(), x.getServerIcon() == null || x.getServerIcon().getData() == null ? "" : x.getServerIcon().getData()));
            for (var p : x.getListedPlayers()) l.add(p.name()); e.list = l; e.number = x.getNumPlayers(); e.to = new Location(null, x.getMaxPlayers(), x.getProtocolVersion(), x.shouldHidePlayers() ? 1 : 0); return true;
        }, org.bukkit.event.server.ServerListPingEvent.class, com.destroystokyo.paper.event.server.PaperServerListPingEvent.class);
        // ---- what people do ----
        kind("pick arrow", e -> { var a = (AbstractArrow) e.target.entity(); return may(new PlayerPickupArrowEvent(e.who(), draft("item", a.getLocation(), new Tag().with("Item", e.item.tag())), a)); }, PlayerPickupArrowEvent.class);
        kind("pick orb", e -> may(new com.destroystokyo.paper.event.player.PlayerPickupExperienceEvent(e.who(), (ExperienceOrb) e.target.entity())), com.destroystokyo.paper.event.player.PlayerPickupExperienceEvent.class);
        kind("count", e -> {
            var w = e.list.getFirst().split(":"); var s = People.statistic(w[0], w[1]); if (s == null) return true; int old = (int) e.number, now = Integer.parseInt(e.screen); var n = w[1].replace("minecraft.", "");
            fire(s.getType() == Statistic.Type.UNTYPED ? new PlayerStatisticIncrementEvent(e.who(), s, old, now) : s.getType() == Statistic.Type.ENTITY ? new PlayerStatisticIncrementEvent(e.who(), s, old, now, Beings.type(n)) : new PlayerStatisticIncrementEvent(e.who(), s, old, now, Material.matchMaterial(n))); return true;
        }, PlayerStatisticIncrementEvent.class);
        kind("swim", e -> may(new EntityToggleSwimEvent((LivingEntity) (e.target == null ? e.who() : e.target.entity()), e.number != 0)), EntityToggleSwimEvent.class);
        kind("fail move", e -> { var p = e.who(); var x = new io.papermc.paper.event.player.PlayerFailMoveEvent(p, one(io.papermc.paper.event.player.PlayerFailMoveEvent.FailReason.class, e.screen, null), false, true, p.getLocation(), e.to); fire(x); e.number = x.isAllowed() ? 1 : 0; return true; }, io.papermc.paper.event.player.PlayerFailMoveEvent.class);
        kind("keys", e -> { fire(new PlayerInputEvent(e.who(), People.input((int) e.number))); return true; }, PlayerInputEvent.class);
        kind("pick block", e -> may(new io.papermc.paper.event.player.PlayerPickBlockEvent(e.who(), e.block.block(), e.item, false, Integer.parseInt(e.screen), (int) e.number)), io.papermc.paper.event.player.PlayerPickBlockEvent.class);
        kind("pick entity", e -> may(new io.papermc.paper.event.player.PlayerPickEntityEvent(e.who(), e.target.entity(), e.item, false, Integer.parseInt(e.screen), (int) e.number)), io.papermc.paper.event.player.PlayerPickEntityEvent.class);
        kind("let go", e -> { fire(new io.papermc.paper.event.player.PlayerStopUsingItemEvent(e.who(), e.item, (int) e.number)); return true; }, io.papermc.paper.event.player.PlayerStopUsingItemEvent.class);
        kind("cooldown", e -> { var m = e.item.getType(); var x = new io.papermc.paper.event.player.PlayerItemCooldownEvent(e.who(), m, m.getKey(), (int) e.number); if (!may(x)) return false; e.number = x.getCooldown(); return true; }, io.papermc.paper.event.player.PlayerItemGroupCooldownEvent.class, io.papermc.paper.event.player.PlayerItemCooldownEvent.class);
        kind("riptide", e -> may(new PlayerRiptideEvent(e.who(), e.item, push(e))), PlayerRiptideEvent.class);
        kind("boost", e -> { var p = e.who(); var x = new com.destroystokyo.paper.event.player.PlayerElytraBoostEvent(p, e.item, draft("firework_rocket", p.getLocation(), new Tag().with("FireworksItem", e.item.tag())), e.hand()); return may(x); }, com.destroystokyo.paper.event.player.PlayerElytraBoostEvent.class);
        kind("open sign", e -> {
            var s = (Sign) e.block.block().getState(); var side = org.bukkit.block.sign.Side.valueOf(e.screen.toUpperCase(Locale.ROOT)); var why = e.list.getFirst().toUpperCase(Locale.ROOT);
            return may(new io.papermc.paper.event.player.PlayerOpenSignEvent(e.who(), s, side, io.papermc.paper.event.player.PlayerOpenSignEvent.Cause.valueOf(why))) && (!on(PlayerSignOpenEvent.class) || may(new PlayerSignOpenEvent(e.who(), s, side, PlayerSignOpenEvent.Cause.valueOf(why))));
        }, io.papermc.paper.event.player.PlayerOpenSignEvent.class, PlayerSignOpenEvent.class);
        kind("harvest", e -> { var x = new PlayerHarvestBlockEvent(e.who(), e.block.block(), EquipmentSlot.HAND, new ArrayList<>(things(e))); if (!may(x)) return false; things(e, x.getItemsHarvested()); return true; }, PlayerHarvestBlockEvent.class);
        kind("put", e -> may(new EntityPlaceEvent(e.target.entity(), e.who(), e.block.block(), face(e.screen), e.list.getFirst().equals("off") ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND)), EntityPlaceEvent.class);
        kind("stand", e -> { var none = new Thing(Material.AIR, 0, new Tag()); var old = things(e).getFirst(); return may(new PlayerArmorStandManipulateEvent(e.who(), (ArmorStand) e.target.entity(), e.item == null ? none : e.item, old == null ? none : old, switch (e.screen) { case "Hand" -> EquipmentSlot.HAND; case "OffHand" -> EquipmentSlot.OFF_HAND; default -> EquipmentSlot.valueOf(e.screen.toUpperCase(Locale.ROOT)); }, e.list.getFirst().equals("off") ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND)); }, PlayerArmorStandManipulateEvent.class);
        kind("name", e -> { if (!(e.target.entity() instanceof LivingEntity l)) return true; var x = new io.papermc.paper.event.player.PlayerNameEntityEvent(e.who(), l, Nbt.text(Nbt.parse(e.list.getFirst())), true); if (!may(x) || x.getName() == null) return false; e.list = new ArrayList<>(List.of(Nbt.show(Nbt.text(x.getName())))); return true; }, io.papermc.paper.event.player.PlayerNameEntityEvent.class);
        kind("dye", e -> { var x = new SheepDyeWoolEvent((Sheep) e.target.entity(), DyeColor.values()[(int) e.number], e.who()); if (!may(x)) return false; e.number = x.getColor().ordinal(); return true; }, SheepDyeWoolEvent.class);
        kind("love", e -> { if (!(e.target.entity() instanceof Animals a)) return true; var x = new EntityEnterLoveModeEvent(a, by(e) instanceof HumanEntity h ? h : null, (int) e.number); if (!may(x)) return false; e.number = x.getTicksInLove(); return true; }, EntityEnterLoveModeEvent.class);
        kind("scoop", e -> { var t = e.target.entity(); var full = things(e).getFirst(); return may(t instanceof Fish f ? new PlayerBucketFishEvent(e.who(), f, e.item, full, e.hand()) : new PlayerBucketEntityEvent(e.who(), t, e.item, full, e.hand())); }, PlayerBucketEntityEvent.class, PlayerBucketFishEvent.class);
        kind("horse jump", e -> !(e.target.entity() instanceof AbstractHorse h) || may(new HorseJumpEvent(h, 1)), HorseJumpEvent.class);
        kind("air", e -> { var x = new EntityAirChangeEvent(e.target.entity(), (int) e.number); if (!may(x)) return false; e.number = x.getAmount(); return true; }, EntityAirChangeEvent.class);
        kind("walk", e -> { var l = (LivingEntity) e.target.entity(); var now = l.getLocation(); e.to.setYaw(now.getYaw()); e.to.setPitch(now.getPitch()); var x = new io.papermc.paper.event.entity.EntityMoveEvent(l, e.to, now.clone()); if (!may(x)) return false; if (!now.equals(x.getTo())) l.teleport(x.getTo()); return true; }, io.papermc.paper.event.entity.EntityMoveEvent.class);
        kind("mob jump", e -> may(new com.destroystokyo.paper.event.entity.EntityJumpEvent((LivingEntity) e.target.entity())), com.destroystokyo.paper.event.entity.EntityJumpEvent.class);
        kind("will spawn", e -> may(new com.destroystokyo.paper.event.entity.PreSpawnerSpawnEvent(e.to, Beings.type(e.screen), e.block.block().getLocation())), com.destroystokyo.paper.event.entity.PreSpawnerSpawnEvent.class, com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent.class);
        kind("spawner", e -> { var t = e.target.entity(); return switch (e.block.block().getState()) { case CreatureSpawner s -> may(new SpawnerSpawnEvent(t, s)); case TrialSpawner s -> may(new TrialSpawnerSpawnEvent(t, s)); default -> true; }; }, SpawnerSpawnEvent.class, TrialSpawnerSpawnEvent.class);
        kind("shield", e -> { var x = new io.papermc.paper.event.player.PlayerShieldDisableEvent(e.who(), by(e), (int) e.number); if (!may(x)) return false; e.number = x.getCooldown(); return true; }, io.papermc.paper.event.player.PlayerShieldDisableEvent.class);
        kind("hunger", e -> { var x = new EntityExhaustionEvent(e.who(), one(EntityExhaustionEvent.ExhaustionReason.class, e.screen, EntityExhaustionEvent.ExhaustionReason.UNKNOWN), (float) e.number); if (!may(x)) return false; e.number = x.getExhaustion(); return true; }, EntityExhaustionEvent.class);
        kind("slot", e -> {
            var l = things(e); var none = new Thing(Material.AIR, 0, new Tag()); int i = (int) e.number, raw = i < 9 ? i + 36 : i < 36 ? i : i < 40 ? 44 - i : 45;
            fire(new io.papermc.paper.event.player.PlayerInventorySlotChangeEvent(e.who(), raw, l.get(0) == null ? none : l.get(0), l.get(1) == null ? none : l.get(1))); return true;
        }, io.papermc.paper.event.player.PlayerInventorySlotChangeEvent.class);
        kind("pick trade", e -> !(e.who().getOpenInventory() instanceof org.bukkit.inventory.view.MerchantView v) || may(new TradeSelectEvent(v, (int) e.number)), TradeSelectEvent.class);
        kind("book click", e -> {
            var k = NamespacedKey.fromString(e.list.getFirst()); boolean all = e.number != 0; if (on(com.destroystokyo.paper.event.player.PlayerRecipeBookClickEvent.class) && !may(new com.destroystokyo.paper.event.player.PlayerRecipeBookClickEvent(e.who(), k, all))) return false;
            if (on(PlayerRecipeBookClickEvent.class)) { var r = Bukkit.getRecipe(k); if (r != null) fire(new PlayerRecipeBookClickEvent(e.who(), r, all)); } return true;
        }, com.destroystokyo.paper.event.player.PlayerRecipeBookClickEvent.class, PlayerRecipeBookClickEvent.class);
        // ---- villagers, piglins and others ----
        kind("break door", e -> { var b = e.block.block(); return may(new EntityBreakDoorEvent((LivingEntity) e.target.entity(), b, Material.AIR.createBlockData())); }, EntityBreakDoorEvent.class);
        kind("barter", e -> { var x = new PiglinBarterEvent((Piglin) e.target.entity(), e.item, new ArrayList<>(things(e))); if (!may(x)) return false; things(e, x.getOutcome()); return true; }, PiglinBarterEvent.class);
        kind("career", e -> { if (!(e.target.entity() instanceof Villager v)) return true; var p = Names.one(Villager.Profession.class, e.screen); var x = new VillagerCareerChangeEvent(v, p, p == Villager.Profession.NONE ? VillagerCareerChangeEvent.ChangeReason.LOSING_JOB : VillagerCareerChangeEvent.ChangeReason.EMPLOYED); if (!may(x)) return false; e.screen = x.getProfession().getKey().getKey(); return true; }, VillagerCareerChangeEvent.class);
        kind("new trade", e -> { var v = (AbstractVillager) e.target.entity(); int n = (int) e.number; var r = v.getRecipe(n); var x = new VillagerAcquireTradeEvent(v, r); if (!may(x)) return false; if (x.getRecipe() != r) v.setRecipe(n, x.getRecipe()); return true; }, VillagerAcquireTradeEvent.class);
        kind("restock", e -> { var v = (AbstractVillager) e.target.entity(); return may(new VillagerReplenishTradeEvent(v, v.getRecipe((int) e.number))); }, VillagerReplenishTradeEvent.class);
        kind("cloud", e -> {
            var l = new ArrayList<LivingEntity>(); for (var s : e.list) { var w = s.split(" ", 3); if (Beings.of(new UUID(Long.parseUnsignedLong(w[0].substring(0, 16), 16), Long.parseUnsignedLong(w[0].substring(16), 16)), w[1], w[2]) instanceof LivingEntity x) l.add(x); }
            var x = new AreaEffectCloudApplyEvent((AreaEffectCloud) e.target.entity(), l); if (!may(x)) return false; e.list = new ArrayList<>(x.getAffectedEntities().stream().map(o -> o.getUniqueId().toString().replace("-", "")).toList()); return true;
        }, AreaEffectCloudApplyEvent.class);
        kind("regrow", e -> may(new SheepRegrowWoolEvent((Sheep) e.target.entity())), SheepRegrowWoolEvent.class);
        kind("portal", e -> may(new EntityPortalEnterEvent(e.target.entity(), e.block.block().getLocation(), switch (e.screen) { case "Nether" -> PortalType.NETHER; case "End" -> PortalType.ENDER; default -> PortalType.END_GATEWAY; })), EntityPortalEnterEvent.class);
        kind("lets", e -> { var i = by(e); return !(i instanceof Item o) || may(new org.bukkit.event.entity.EntityDropItemEvent(e.target.entity(), o)); }, org.bukkit.event.entity.EntityDropItemEvent.class);
        kind("wall", e -> { if (e.target.entity() instanceof Vehicle v) fire(new org.bukkit.event.vehicle.VehicleBlockCollisionEvent(v, e.block.block(), new org.bukkit.util.Vector(e.to.getX(), e.to.getY(), e.to.getZ()))); return true; }, org.bukkit.event.vehicle.VehicleBlockCollisionEvent.class);
        kind("bump", e -> { var x = new VehicleEntityCollisionEvent((Vehicle) e.target.entity(), by(e)); return may(x) && !x.isCollisionCancelled(); }, VehicleEntityCollisionEvent.class);
        kind("orbs", e -> may(new com.destroystokyo.paper.event.entity.ExperienceOrbMergeEvent((ExperienceOrb) e.target.entity(), (ExperienceOrb) by(e))), com.destroystokyo.paper.event.entity.ExperienceOrbMergeEvent.class);
        kind("strange", e -> { boolean hit = e.list.getFirst().equals("attack"); fire(new com.destroystokyo.paper.event.player.PlayerUseUnknownEntityEvent(e.who(), (int) e.number, hit, !hit && e.list.getFirst().startsWith("off") ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND, e.to == null ? null : e.to.toVector())); return true; }, com.destroystokyo.paper.event.player.PlayerUseUnknownEntityEvent.class);
        kind("gear", e -> {
            var m = new EnumMap<EquipmentSlot, io.papermc.paper.event.entity.EntityEquipmentChangedEvent.EquipmentChange>(EquipmentSlot.class); var l = things(e); var none = new Thing(Material.AIR, 0, new Tag());
            for (int i = 0; i < e.list.size(); i++) { var a = l.get(2 * i) == null ? none : l.get(2 * i); var b = l.get(2 * i + 1) == null ? none : l.get(2 * i + 1); m.put(e.list.get(i).equals("offhand") ? EquipmentSlot.OFF_HAND : one(EquipmentSlot.class, e.list.get(i), EquipmentSlot.HAND), Light.as(io.papermc.paper.event.entity.EntityEquipmentChangedEvent.EquipmentChange.class, new Light.Body() { public ItemStack oldItem() { return a; } public ItemStack newItem() { return b; } })); }
            if (e.target.entity() instanceof LivingEntity x) fire(new io.papermc.paper.event.entity.EntityEquipmentChangedEvent(x, m)); return true;
        }, io.papermc.paper.event.entity.EntityEquipmentChangedEvent.class);
        // ---- the world ----
        kind("physics", e -> may(new BlockPhysicsEvent(e.block.block(), Bukkit.createBlockData(e.screen), e.to.getBlock())), BlockPhysicsEvent.class);
        kind("noise", e -> { var x = new org.bukkit.event.world.GenericGameEvent(Names.one(GameEvent.class, e.screen), e.to, by(e), (int) e.number, !Bukkit.isPrimaryThread()); return may(x); }, org.bukkit.event.world.GenericGameEvent.class);
        kind("notice", e -> may(new BlockReceiveGameEvent(Names.one(GameEvent.class, e.screen), e.block.block(), by(e))), BlockReceiveGameEvent.class);
        kind("loot", e -> {
            var b = e.block.block(); var x = new org.bukkit.event.world.LootGenerateEvent(b.getWorld(), e.target == null ? null : e.target.entity(), b.getState() instanceof InventoryHolder h ? h : null, Bukkit.getLootTable(NamespacedKey.fromString(e.screen)), new org.bukkit.loot.LootContext.Builder(b.getLocation().toCenterLocation()).luck((float) e.number).build(), new ArrayList<>(things(e)), false);
            if (!may(x)) return false; things(e, x.getLoot()); return true;
        }, org.bukkit.event.world.LootGenerateEvent.class);
        kind("raid", e -> {
            var w = e.block.block().getWorld(); var r = (Raid) Light.body(w, Worlds.class).raid(Nbt.read(e.data)); var l = new ArrayList<Entity>(); for (var s : e.list) { var p = s.split(" "); l.add(Beings.of(new UUID(Long.parseUnsignedLong(p[0].substring(0, 16), 16), Long.parseUnsignedLong(p[0].substring(16), 16)), p[1], "")); }
            switch (e.screen) {
                case "trigger" -> { return may(new org.bukkit.event.raid.RaidTriggerEvent(r, w, (Player) by(e))); }
                case "wave" -> { var all = new ArrayList<Raider>(); for (var x : l) if (x instanceof Raider o) all.add(o); fire(new org.bukkit.event.raid.RaidSpawnWaveEvent(r, w, all.stream().filter(Raider::isPatrolLeader).findFirst().orElse(null), all)); }
                case "finish" -> { var all = new ArrayList<Player>(); for (var x : l) if (x instanceof Player p) all.add(p); fire(new org.bukkit.event.raid.RaidFinishEvent(r, w, all)); }
                default -> fire(new org.bukkit.event.raid.RaidStopEvent(r, w, org.bukkit.event.raid.RaidStopEvent.Reason.valueOf(e.screen.substring(5))));
            } return true;
        }, org.bukkit.event.raid.RaidTriggerEvent.class, org.bukkit.event.raid.RaidSpawnWaveEvent.class, org.bukkit.event.raid.RaidFinishEvent.class, org.bukkit.event.raid.RaidStopEvent.class);
        kind("target", e -> { var x = new io.papermc.paper.event.block.TargetHitEvent((Projectile) e.target.entity(), e.block.block(), face(e.screen), (int) e.number); if (!may(x)) return false; e.number = x.getSignalStrength(); return true; }, io.papermc.paper.event.block.TargetHitEvent.class);
        kind("compost", e -> {
            var b = e.block.block(); int n = (int) e.number; if (e.target == null) { var x = new io.papermc.paper.event.block.CompostItemEvent(b, e.item, n); fire(x); e.number = x.willRaiseLevel() ? 1 : 0; return true; }
            var x = new io.papermc.paper.event.entity.EntityCompostItemEvent(e.target.entity(), b, e.item, n); if (!may(x)) return false; e.number = x.willRaiseLevel() ? 1 : 0; return true;
        }, io.papermc.paper.event.block.CompostItemEvent.class, io.papermc.paper.event.entity.EntityCompostItemEvent.class);
        kind("book put", e -> { var x = new io.papermc.paper.event.player.PlayerInsertLecternBookEvent(e.who(), e.block.block(), e.item); if (!may(x)) return false; e.item = full(x.getBook()); return true; }, io.papermc.paper.event.player.PlayerInsertLecternBookEvent.class);
        kind("page", e -> {
            var t = (org.bukkit.block.Lectern) e.block.block().getState(); int was = Integer.parseInt(e.list.getFirst()), now = (int) e.number;
            var x = new io.papermc.paper.event.player.PlayerLecternPageChangeEvent(e.who(), (LecternInventory) t.getInventory(), t, e.item, now > was ? io.papermc.paper.event.player.PlayerLecternPageChangeEvent.PageChangeDirection.RIGHT : io.papermc.paper.event.player.PlayerLecternPageChangeEvent.PageChangeDirection.LEFT, was, now); if (!may(x)) return false; e.number = x.getNewPage(); return true;
        }, io.papermc.paper.event.player.PlayerLecternPageChangeEvent.class);
        kind("cut", e -> {
            var i = e.who().getOpenInventory().getTopInventory(); if (!(i instanceof StonecutterInventory s)) return true; StonecuttingRecipe r = null; for (var l = Bukkit.recipeIterator(); r == null && l.hasNext(); ) if (l.next() instanceof StonecuttingRecipe c && c.getInputChoice().test(s.getInputItem()) && c.getResult().isSimilar(e.item)) r = c;
            return r == null || may(new io.papermc.paper.event.player.PlayerStonecutterRecipeSelectEvent(e.who(), s, r));
        }, io.papermc.paper.event.player.PlayerStonecutterRecipeSelectEvent.class);
        kind("weave", e -> { if (!(e.who().getOpenInventory().getTopInventory() instanceof LoomInventory l)) return true; var x = new io.papermc.paper.event.player.PlayerLoomPatternSelectEvent(e.who(), l, Names.one(org.bukkit.block.banner.PatternType.class, e.screen)); if (!may(x)) return false; e.screen = Names.bare(x.getPatternType()); return true; }, io.papermc.paper.event.player.PlayerLoomPatternSelectEvent.class);
        kind("map", e -> { var x = new io.papermc.paper.event.player.PlayerMapFilledEvent(e.who(), e.item, things(e).getFirst()); fire(x); things(e, List.of(x.getCreatedMap())); return true; }, io.papermc.paper.event.player.PlayerMapFilledEvent.class);
        kind("pick effect", e -> {
            java.util.function.Function<String, org.bukkit.potion.PotionEffectType> f = n -> n.isEmpty() ? null : Names.one(org.bukkit.potion.PotionEffectType.class, n); java.util.function.Function<org.bukkit.potion.PotionEffectType, String> g = t -> t == null ? "" : t.getKey().getKey();
            var x = new io.papermc.paper.event.player.PlayerChangeBeaconEffectEvent(e.who(), f.apply(e.list.get(0)), f.apply(e.list.get(1)), e.block.block()); if (!may(x)) return false; e.list = new ArrayList<>(List.of(g.apply(x.getPrimary()), g.apply(x.getSecondary()))); return true;
        }, io.papermc.paper.event.player.PlayerChangeBeaconEffectEvent.class);
        kind("skip", e -> { io.papermc.paper.world.WorldClock c = null; try { c = io.papermc.paper.world.WorldClocks.OVERWORLD; } catch (LinkageError | RuntimeException no) { } var x = new org.bukkit.event.world.TimeSkipEvent(Bukkit.getWorlds().getFirst(), c, org.bukkit.event.world.ClockTimeSkipEvent.SkipReason.valueOf(e.screen), (long) e.number); if (!may(x)) return false; e.number = x.getSkipAmount(); return true; }, org.bukkit.event.world.TimeSkipEvent.class, org.bukkit.event.world.ClockTimeSkipEvent.class);
        kind("whitelist", e -> { fire(new com.destroystokyo.paper.event.server.WhitelistToggleEvent(e.number != 0)); return true; }, com.destroystokyo.paper.event.server.WhitelistToggleEvent.class);
        kind("save", e -> { for (var w : Bukkit.getWorlds()) fire(new org.bukkit.event.world.WorldSaveEvent(w)); return true; }, org.bukkit.event.world.WorldSaveEvent.class);
        kind("destroy", e -> { var b = e.block.block(); var x = new com.destroystokyo.paper.event.block.BlockDestroyEvent(b, Bukkit.createBlockData(e.screen), b.getBlockData(), 0, e.number != 0); if (!may(x)) return false; e.number = x.willDrop() ? 1 : 0; return true; }, com.destroystokyo.paper.event.block.BlockDestroyEvent.class);
        kind("beacon", e -> may(new com.destroystokyo.paper.event.block.BeaconEffectEvent(e.block.block(), new PotionEffect(Names.one(org.bukkit.potion.PotionEffectType.class, e.screen), (int) e.number, Integer.parseInt(e.list.get(0)), true, true), e.who(), e.list.get(1).equals("true"))), com.destroystokyo.paper.event.block.BeaconEffectEvent.class);
        kind("dress", e -> may(new BlockDispenseArmorEvent(e.block.block(), e.item, (LivingEntity) e.target.entity())), BlockDispenseArmorEvent.class);
        kind("brew fuel", e -> { var x = new BrewingStandFuelEvent(e.block.block(), e.item, (int) e.number); if (!may(x)) return false; e.number = x.getFuelPower(); return true; }, BrewingStandFuelEvent.class);
        kind("begin", e -> {
            var b = e.block.block(); int n = (int) e.number; switch (e.screen) {
                case "brew" -> { var x = new BrewingStartEvent(b, e.item, n); fire(x); e.number = x.getBrewingTime(); }
                case "campfire" -> { if (Cook.over(e.item, CampfireRecipe.class) instanceof CampfireRecipe r) { var x = new CampfireStartEvent(b, e.item, r); x.setTotalCookTime(n); fire(x); e.number = x.getTotalCookTime(); } }
                default -> { var r = Cook.over(e.item, b.getType() == Material.SMOKER ? SmokingRecipe.class : b.getType() == Material.BLAST_FURNACE ? BlastingRecipe.class : FurnaceRecipe.class); if (r != null) { var x = new FurnaceStartSmeltEvent(b, e.item, r, n); fire(x); e.number = x.getTotalCookTime(); } }
            } return true;
        }, BrewingStartEvent.class, CampfireStartEvent.class, FurnaceStartSmeltEvent.class);
        // ---- items ----
        kind("wear item", e -> { var x = new PlayerItemDamageEvent(e.who(), e.item, (int) e.number); if (!may(x)) return false; e.number = x.getDamage(); return true; }, PlayerItemDamageEvent.class);
        kind("break item", e -> may(new PlayerItemBreakEvent(e.who(), e.item)), PlayerItemBreakEvent.class);
        kind("mend", e -> { var x = new PlayerItemMendEvent(e.who(), e.item, draft("experience_orb", e.who().getLocation(), new Tag()), (int) e.number); if (!may(x)) return false; e.number = x.getRepairAmount(); return true; }, PlayerItemMendEvent.class);
        kind("fill bucket", e -> { var b = e.block.block(); return may(new PlayerBucketFillEvent(e.who(), b, b, face(e.screen), Material.BUCKET, e.item, e.hand())); }, PlayerBucketFillEvent.class);
        kind("lies", e -> may(new ItemSpawnEvent((Item) e.target.entity())), ItemSpawnEvent.class);
        kind("despawn", e -> { var i = (Item) e.target.entity(); return may(new ItemDespawnEvent(i, i.getLocation())); }, ItemDespawnEvent.class);
        kind("merge", e -> may(new ItemMergeEvent((Item) e.target.entity(), (Item) by(e))), ItemMergeEvent.class);
        kind("swallow", e -> may(new InventoryPickupItemEvent(((InventoryHolder) e.block.block().getState(false)).getInventory(), (Item) e.target.entity())), InventoryPickupItemEvent.class);
        // ---- what lives ----
        kind("effect", e -> {
            var t = Nbt.read(e.data); PotionEffect old = t.containsKey("old") ? Things.effect(t.get("old")) : null, now = t.containsKey("new") ? Things.effect(t.get("new")) : null; var why = one(EntityPotionEffectEvent.Cause.class, e.screen, EntityPotionEffectEvent.Cause.UNKNOWN);
            var how = old == null ? EntityPotionEffectEvent.Action.ADDED : now != null ? EntityPotionEffectEvent.Action.CHANGED : why == EntityPotionEffectEvent.Cause.EXPIRATION ? EntityPotionEffectEvent.Action.REMOVED : EntityPotionEffectEvent.Action.CLEARED;
            return may(new EntityPotionEffectEvent((LivingEntity) e.target.entity(), old, now, by(e), why, how, now != null));
        }, EntityPotionEffectEvent.class);
        kind("transform", e -> {
            var old = e.target.entity(); var to = e.list.getFirst(); var from = e.target.kind(); Entity n = draft(to, old.getLocation(), new Tag().with("Health", 20f));
            var why = to.equals("zombie_villager") ? EntityTransformEvent.TransformReason.INFECTION : to.equals("drowned") || from.equals("husk") ? EntityTransformEvent.TransformReason.DROWNED : from.equals("zombie_villager") ? EntityTransformEvent.TransformReason.CURED : to.equals("stray") || to.equals("frostbite") ? EntityTransformEvent.TransformReason.FROZEN : from.startsWith("piglin") || from.equals("hoglin") ? EntityTransformEvent.TransformReason.PIGLIN_ZOMBIFIED : from.equals("mooshroom") ? EntityTransformEvent.TransformReason.SHEARED : from.equals("tadpole") ? EntityTransformEvent.TransformReason.METAMORPHOSIS : from.equals("pig") || to.equals("witch") ? EntityTransformEvent.TransformReason.LIGHTNING : EntityTransformEvent.TransformReason.UNKNOWN;
            if (why == EntityTransformEvent.TransformReason.LIGHTNING && on(com.destroystokyo.paper.event.entity.EntityZapEvent.class)) { LightningStrike l = draft("lightning_bolt", old.getLocation(), new Tag()); if (!may(old instanceof Pig p && n instanceof PigZombie z ? new PigZapEvent(p, l, z) : new com.destroystokyo.paper.event.entity.EntityZapEvent(old, l, n))) return false; }
            return may(new EntityTransformEvent(old, List.of(n), why));
        }, EntityTransformEvent.class, com.destroystokyo.paper.event.entity.EntityZapEvent.class, PigZapEvent.class);
        kind("split", e -> { var x = new SlimeSplitEvent((AbstractCubeMob) e.target.entity(), (int) e.number); if (!may(x)) return false; e.number = x.getCount(); return true; }, SlimeSplitEvent.class);
        kind("step", e -> may(new EntityInteractEvent(e.target.entity(), e.block.block())), EntityInteractEvent.class);
        kind("charge", e -> may(new CreeperPowerEvent((Creeper) e.target.entity(), CreeperPowerEvent.PowerCause.LIGHTNING)), CreeperPowerEvent.class);
        kind("glide", e -> may(new EntityToggleGlideEvent((LivingEntity) e.target.entity(), e.number != 0)), EntityToggleGlideEvent.class);
        kind("sprint", e -> may(new PlayerToggleSprintEvent(e.who(), e.number != 0)), PlayerToggleSprintEvent.class);
        kind("jump", e -> may(new com.destroystokyo.paper.event.player.PlayerJumpEvent(e.who(), e.who().getLocation(), e.to)), com.destroystokyo.paper.event.player.PlayerJumpEvent.class);
        kind("lead", e -> { if (e.player == null) return true; var held = by(e); return may(new PlayerLeashEntityEvent(e.target.entity(), held == null ? e.who() : held, e.who(), EquipmentSlot.HAND)); }, PlayerLeashEntityEvent.class);
        kind("unlead", e -> may(e.screen.equals("player_unleash") ? new PlayerUnleashEntityEvent(e.target.entity(), e.who(), EquipmentSlot.HAND, !e.who().getGameMode().equals(GameMode.CREATIVE)) : new EntityUnleashEvent(e.target.entity(), one(EntityUnleashEvent.UnleashReason.class, e.screen, EntityUnleashEvent.UnleashReason.UNKNOWN), e.number != 0)), EntityUnleashEvent.class);
        kind("knock", e -> {
            var t = e.target.entity(); var by = by(e); var v = push(e); var c = by != null ? "ENTITY_ATTACK" : "DAMAGE"; var why = io.papermc.paper.event.entity.EntityKnockbackEvent.Cause.valueOf(c);
            var x = by == null ? new io.papermc.paper.event.entity.EntityKnockbackEvent(t, why, v) : t instanceof LivingEntity l ? new com.destroystokyo.paper.event.entity.EntityKnockbackByEntityEvent(l, by, why, (float) e.number, v) : new EntityPushedByEntityAttackEvent(t, why, by, v); if (!may(x)) return false; v = x.getKnockback();
            if (on(org.bukkit.event.entity.EntityKnockbackEvent.class) && t instanceof LivingEntity l) { var w = org.bukkit.event.entity.EntityKnockbackEvent.KnockbackCause.valueOf(c); var o = by == null ? new org.bukkit.event.entity.EntityKnockbackEvent(l, w, e.number, v.clone(), v.clone()) : new org.bukkit.event.entity.EntityKnockbackByEntityEvent(l, by, w, e.number, v.clone(), v.clone()); if (!may(o)) return false; v = o.getFinalKnockback(); }
            push(e, v); return true;
        }, io.papermc.paper.event.entity.EntityKnockbackEvent.class, EntityPushedByEntityAttackEvent.class, com.destroystokyo.paper.event.entity.EntityKnockbackByEntityEvent.class, org.bukkit.event.entity.EntityKnockbackEvent.class);
        kind("came", e -> { var x = e.target.entity(); return may(new com.destroystokyo.paper.event.entity.EntityAddToWorldEvent(x, x.getWorld())); }, com.destroystokyo.paper.event.entity.EntityAddToWorldEvent.class);
        kind("gone", e -> { var x = e.target.entity(); if (on(EntityRemoveEvent.class)) fire(new EntityRemoveEvent(x, x.isDead() ? EntityRemoveEvent.Cause.DEATH : EntityRemoveEvent.Cause.DISCARD)); return may(new com.destroystokyo.paper.event.entity.EntityRemoveFromWorldEvent(x, x.getWorld())); }, com.destroystokyo.paper.event.entity.EntityRemoveFromWorldEvent.class, EntityRemoveEvent.class);
        kind("mob portal", e -> { var x = e.target.entity(); return may(new EntityPortalEvent(x, x.getLocation(), null)); }, EntityPortalEvent.class);
        kind("lightning", e -> may(new LightningStrikeEvent(e.to.getWorld(), draft("lightning_bolt", e.to, new Tag()), one(LightningStrikeEvent.Cause.class, e.screen, LightningStrikeEvent.Cause.WEATHER))), LightningStrikeEvent.class);
        // ---- what hangs, and what one rides ----
        kind("hang", e -> { var b = e.block.block(); var f = face(e.screen); Entity h = draft(e.target.kind(), b.getRelative(f).getLocation().add(0.5, 0.5, 0.5), new Tag()); return may(new HangingPlaceEvent((Hanging) h, e.player == null ? null : e.who(), b, f, EquipmentSlot.HAND, e.item)); }, HangingPlaceEvent.class);
        kind("unhang", e -> { var h = (Hanging) e.target.entity(); var by = by(e); var why = one(HangingBreakEvent.RemoveCause.class, e.screen, HangingBreakEvent.RemoveCause.DEFAULT);
            if (on(io.papermc.paper.event.entity.EntityBreakEvent.class)) { var c = one(io.papermc.paper.event.entity.EntityBreakEvent.RemoveCause.class, e.screen, io.papermc.paper.event.entity.EntityBreakEvent.RemoveCause.DEFAULT); if (!may(by == null ? new io.papermc.paper.event.entity.EntityBreakEvent(h, c) : new io.papermc.paper.event.entity.EntityBreakByEntityEvent(h, by, Source.of(type(by instanceof Player ? "player_attack" : "mob_attack"), by, by, null), c))) return false; }
            return may(by == null ? new HangingBreakEvent(h, why) : new HangingBreakByEntityEvent(h, by, Source.of(type(by instanceof Player ? "player_attack" : "mob_attack"), by, by, null), why)); }, HangingBreakEvent.class, HangingBreakByEntityEvent.class, io.papermc.paper.event.entity.EntityBreakEvent.class, io.papermc.paper.event.entity.EntityBreakByEntityEvent.class);
        kind("frame", e -> { var p = e.player != null ? e.who() : by(e) instanceof Player q ? q : null; return p == null || may(new PlayerItemFrameChangeEvent(p, (ItemFrame) e.target.entity(), e.item, PlayerItemFrameChangeEvent.ItemFrameChangeAction.valueOf(e.screen.toUpperCase(Locale.ROOT)))); }, PlayerItemFrameChangeEvent.class);
        kind("vehicle", e -> may(new VehicleCreateEvent((Vehicle) e.target.entity())), VehicleCreateEvent.class);
        kind("hurt vehicle", e -> { var by = by(e); var x = new VehicleDamageEvent((Vehicle) e.target.entity(), Source.of(type(e.screen), by, by, null), by, e.number); if (!may(x)) return false; e.number = x.getDamage(); return true; }, VehicleDamageEvent.class);
        kind("break vehicle", e -> { var by = by(e); return may(new VehicleDestroyEvent((Vehicle) e.target.entity(), Source.of(type(by instanceof Player ? "player_attack" : "generic"), by, by, null), by)); }, VehicleDestroyEvent.class);
        kind("move vehicle", e -> { var v = (Vehicle) e.target.entity(); fire(new VehicleUpdateEvent(v)); return may(new VehicleMoveEvent(v, e.to, v.getLocation())); }, VehicleMoveEvent.class, VehicleUpdateEvent.class);
        // ---- blocks ----
        kind("moisture", e -> may(new MoistureChangeEvent(e.block.block(), then(e))), MoistureChangeEvent.class);
        kind("cauldron", e -> may(new CauldronLevelChangeEvent(e.block.block(), e.player == null ? null : e.who(), one(CauldronLevelChangeEvent.ChangeReason.class, e.list.getFirst(), CauldronLevelChangeEvent.ChangeReason.UNKNOWN), then(e))), CauldronLevelChangeEvent.class);
        kind("note", e -> { var b = e.block.block(); var d = (org.bukkit.block.data.type.NoteBlock) b.getBlockData(); return may(new NotePlayEvent(b, d.getInstrument(), d.getNote())); }, NotePlayEvent.class);
        kind("bell", e -> { var b = e.block.block(); return may(new org.bukkit.event.block.BellRingEvent(b, face(e.screen), null)) && may(new io.papermc.paper.event.block.BellRingEvent(b, face(e.screen), null)); }, org.bukkit.event.block.BellRingEvent.class, io.papermc.paper.event.block.BellRingEvent.class);
        kind("light tnt", e -> {
            var b = e.block.block(); var by = by(e); var why = e.screen.isEmpty() ? by != null ? "projectile" : "redstone" : e.screen;
            if (on(org.bukkit.event.block.TNTPrimeEvent.class) && !may(new org.bukkit.event.block.TNTPrimeEvent(b, one(org.bukkit.event.block.TNTPrimeEvent.PrimeCause.class, why, org.bukkit.event.block.TNTPrimeEvent.PrimeCause.REDSTONE), by, null))) return false;
            return may(new com.destroystokyo.paper.event.block.TNTPrimeEvent(b, one(com.destroystokyo.paper.event.block.TNTPrimeEvent.PrimeReason.class, why, com.destroystokyo.paper.event.block.TNTPrimeEvent.PrimeReason.ITEM), by));
        }, org.bukkit.event.block.TNTPrimeEvent.class, com.destroystokyo.paper.event.block.TNTPrimeEvent.class);
        kind("strike", e -> { var t = e.target.entity(); var x = new io.papermc.paper.event.player.PrePlayerAttackEntityEvent(e.who(), t, e.number != 0); if (!may(x)) return false; return Light.deep == null || !Light.deep.cares("strike") || !Light.deep.spared(e.who(), t); }, io.papermc.paper.event.player.PrePlayerAttackEntityEvent.class);
        kind("shear block", e -> { var x = new io.papermc.paper.event.block.PlayerShearBlockEvent(e.who(), e.block.block(), e.item, e.hand(), new ArrayList<>(things(e))); if (!may(x)) return false; things(e, x.getDrops()); return true; }, io.papermc.paper.event.block.PlayerShearBlockEvent.class);
        kind("broken by", e -> { var x = new io.papermc.paper.event.block.BlockBreakBlockEvent(e.block.block(), e.to.getBlock(), new ArrayList<>(things(e))); fire(x); things(e, x.getDrops()); return true; }, io.papermc.paper.event.block.BlockBreakBlockEvent.class);
        kind("gives", e -> { var x = new BlockDispenseLootEvent(e.player == null ? null : e.who(), e.block.block(), new ArrayList<>(things(e)), Bukkit.getLootTable(NamespacedKey.fromString(e.screen))); if (!may(x)) return false; things(e, x.getDispensedLoot()); return true; }, BlockDispenseLootEvent.class);
        kind("shines", e -> { fire(e.number != 0 ? new io.papermc.paper.event.block.BeaconActivatedEvent(e.block.block()) : new io.papermc.paper.event.block.BeaconDeactivatedEvent(e.block.block())); return true; }, io.papermc.paper.event.block.BeaconActivatedEvent.class, io.papermc.paper.event.block.BeaconDeactivatedEvent.class);
        kind("anvil worn", e -> {
            var v = e.who().getOpenInventory(); var x = new com.destroystokyo.paper.event.block.AnvilDamagedEvent(v, e.screen.isEmpty() ? null : Bukkit.createBlockData(e.screen)); if (!may(x)) return false; var was = e.block.block().getBlockData();
            e.screen = switch (x.getDamageState()) { case BROKEN -> ""; case FULL -> "anvil"; case CHIPPED -> "chipped_anvil"; case DAMAGED -> "damaged_anvil"; }; if (!e.screen.isEmpty() && was instanceof org.bukkit.block.data.Directional d) e.screen += "[facing=" + d.getFacing().name().toLowerCase(Locale.ROOT) + "]"; return true;
        }, com.destroystokyo.paper.event.block.AnvilDamagedEvent.class);
        // ---- what creatures and players do ----
        kind("ready", e -> may(new com.destroystokyo.paper.event.player.PlayerReadyArrowEvent(e.who(), e.item, things(e).getFirst())), com.destroystokyo.paper.event.player.PlayerReadyArrowEvent.class);
        kind("load", e -> { var x = new io.papermc.paper.event.entity.EntityLoadCrossbowEvent((LivingEntity) e.target.entity(), e.item, e.hand()); if (!may(x)) return false; e.number = x.shouldConsumeItem() ? 1 : 0; return true; }, io.papermc.paper.event.entity.EntityLoadCrossbowEvent.class);
        kind("bat", e -> may(new BatToggleSleepEvent((Bat) e.target.entity(), e.number != 0)), BatToggleSleepEvent.class);
        kind("deep sleep", e -> may(new io.papermc.paper.event.player.PlayerDeepSleepEvent(e.who())), io.papermc.paper.event.player.PlayerDeepSleepEvent.class);
        kind("inside", e -> may(new io.papermc.paper.event.entity.EntityInsideBlockEvent(e.target.entity(), e.block.block())), io.papermc.paper.event.entity.EntityInsideBlockEvent.class);
        kind("enter", e -> may(new EntityEnterBlockEvent(e.target.entity(), e.block.block())), EntityEnterBlockEvent.class);
        kind("way", e -> may(new com.destroystokyo.paper.event.entity.EntityPathfindEvent(e.target.entity(), e.to, by(e))), com.destroystokyo.paper.event.entity.EntityPathfindEvent.class);
        kind("hop", e -> { var t = e.target.entity(); var x = new EntityTeleportEvent(t, t.getLocation(), turned(e.to, t)); if (!may(x) || x.getTo() == null) return false; e.to = x.getTo(); return true; }, EntityTeleportEvent.class);
        kind("leave portal", e -> {
            var t = e.target.entity(); var v = new Vector(Double.parseDouble(e.list.get(0)), Double.parseDouble(e.list.get(1)), Double.parseDouble(e.list.get(2))); var x = new EntityPortalExitEvent(t, t.getLocation(), turned(e.to, t), t.getVelocity(), v);
            // Whoever cancels it only loses what they have changed, as with Paper.
            if (may(x) && x.getTo() != null) { e.to = x.getTo(); var n = x.getAfter(); e.list = new ArrayList<>(List.of("" + n.getX(), "" + n.getY(), "" + n.getZ())); } return true;
        }, EntityPortalExitEvent.class);
        // ---- the world around ----
        kind("chunk shown", e -> { fire(new io.papermc.paper.event.packet.PlayerChunkLoadEvent(e.to.getWorld().getChunkAt(e.to.getBlockX() >> 4, e.to.getBlockZ() >> 4), e.who())); return true; }, io.papermc.paper.event.packet.PlayerChunkLoadEvent.class);
        kind("seek", e -> {
            var l = new ArrayList<org.bukkit.generator.structure.Structure>(); for (var n : e.list) { var s = Names.one(org.bukkit.generator.structure.Structure.class, n); if (s != null) l.add(s); }
            var x = new io.papermc.paper.event.world.StructuresLocateEvent(e.to.getWorld(), e.to.clone(), l, (int) e.number, e.screen.equals("fresh")); if (!may(x)) return false; var r = x.getResult();
            if (r != null) { e.to = new Location(e.to.getWorld(), r.pos().x(), r.pos().y(), r.pos().z()); e.list = new ArrayList<>(List.of(Names.bare(r.structure()))); e.screen = "found"; return true; }
            e.list = new ArrayList<>(x.getStructures().stream().map(Names::bare).toList()); e.number = x.getRadius(); e.screen = x.shouldFindUnexplored() ? "fresh" : ""; return true;
        }, io.papermc.paper.event.world.StructuresLocateEvent.class);
        // Asked by the threads that make chunks, see `Grounds`.
        kind("build", e -> true, org.bukkit.event.world.AsyncStructureSpawnEvent.class);
        kind("said", e -> { var first = net.kyori.adventure.text.Component.text(e.list.getFirst()); var x = new io.papermc.paper.event.player.AsyncChatCommandDecorateEvent(e.player == null ? null : e.who(), first); if (may(x) && !x.result().equals(first)) e.list = new ArrayList<>(List.of(Nbt.show(Nbt.text(x.result())))); return true; }, io.papermc.paper.event.player.AsyncChatCommandDecorateEvent.class, io.papermc.paper.event.player.AsyncChatDecorateEvent.class);
        kind("fertilize", e -> { var b = e.block.block(); return may(new BlockFertilizeEvent(b, e.player == null ? null : e.who(), new ArrayList<>(List.of(b.getState())))); }, BlockFertilizeEvent.class);
    }
}
