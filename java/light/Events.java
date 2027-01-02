package light;

import io.papermc.paper.event.player.*;
import java.lang.reflect.*;
import java.net.*;
import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.*;
import net.kyori.adventure.text.*;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import org.bukkit.*;
import org.bukkit.block.*;
import org.bukkit.damage.*;
import org.bukkit.entity.*;
import org.bukkit.event.*;
import org.bukkit.event.block.*;
import org.bukkit.event.entity.*;
import org.bukkit.event.inventory.*;
import org.bukkit.event.player.*;
import org.bukkit.event.server.*;
import org.bukkit.event.weather.*;
import org.bukkit.event.world.*;
import org.bukkit.event.vehicle.*;
import org.bukkit.inventory.*;
import org.bukkit.util.Vector;

/** Turns what the server tells into Paper's events, and what plugins made of them back. */
@SuppressWarnings({"unchecked", "rawtypes", "deprecation", "removal"})
final class Events {
    static final int BREAK = 0, PLACE = 1, USE = 2, USE_ITEM = 3, USE_ENTITY = 4, HURT = 5, DROP = 6, PICK_UP = 7, EAT = 8, OPEN = 9, CHAT = 10, COMMAND = 11, SIGN = 12, SLEEP = 13, EXPERIENCE = 14, ENTER = 15, SPAWN = 16, SHOOT = 17, EXPLODE = 18, PISTON = 19, FLOW = 20, BURN = 21, TELEPORT = 22, CLICK = 23, MODE = 24, SERVER_COMMAND = 25, COMPLETE = 26, DISPENSE = 27,
        JOINED = 32, LEFT = 33, RESPAWNED = 34, TRAVELLED = 35, ADVANCEMENT = 36, HELD = 37, SNEAK = 38, MOVED = 39, CLOSED = 40, STARTED = 41, STOPPING = 42, SECOND = 43, MINUTE = 44, TIMER = 45, MESSAGE = 46, DIG = 47, SWING = 48, SWAP = 49, HUNGER = 50, CLIENT = 51, DYING = 52,
        HEAL = 53, WEATHER = 54, FISH = 55, CHANGE = 56, TARGET = 57, IGNITE = 58, HIT = 59, KICK = 60, NAMES = 61, SHEAR = 62, BREED = 63, RIDE = 64, POWER = 65, CARRY = 66, PRIME = 67, BOOK = 68, SAVED = 69, PORTAL = 70, TAME = 71, LET_GO = 72, CHUNK = 73, OTHER = 74, COUNT = 75;
    private static final Class<?> SENT = com.destroystokyo.paper.event.brigadier.AsyncPlayerSendCommandsEvent.class;
    static PlayerTeleportEvent.TeleportCause why;

    // ---- who listens ----
    private static final Map<Class<?>, HandlerList> lists = new ConcurrentHashMap<>();
    static HandlerList list(Class<?> c) {
        return lists.computeIfAbsent(c, k -> { for (Class<?> x = k; x != null && x != Event.class; x = x.getSuperclass()) try { var m = x.getDeclaredMethod("getHandlerList"); m.setAccessible(true); return (HandlerList) m.invoke(null); } catch (NoSuchMethodException e) { } catch (ReflectiveOperationException e) { break; } throw new org.bukkit.plugin.IllegalPluginAccessException("Unable to find handler list for event " + k.getName() + ". Static getHandlerList method required!"); });
    }
    static boolean on(Class<?>... l) { for (var c : l) if (list(c).getRegisteredListeners().length > 0) return true; return false; }
    static void fire(Event e) {
        for (var l : e.getHandlers().getRegisteredListeners()) {
            if (!l.getPlugin().isEnabled()) continue;
            try { l.callEvent(e); } catch (Throwable t) { var c = t instanceof EventException && t.getCause() != null ? t.getCause() : t; l.getPlugin().getLogger().log(java.util.logging.Level.SEVERE, "Could not pass event " + e.getEventName() + " to " + l.getPlugin().getDescription().getFullName(), c); if (!(e instanceof com.destroystokyo.paper.event.server.ServerExceptionEvent) && on(com.destroystokyo.paper.event.server.ServerExceptionEvent.class)) fire(new com.destroystokyo.paper.event.server.ServerExceptionEvent(new com.destroystokyo.paper.exception.ServerEventException(c, l.getPlugin(), l.getListener(), e))); }
        }
    }
    /** Fires it and says whether it may go on. */
    static boolean may(Event e) { fire(e); return !(e instanceof Cancellable c && c.isCancelled()); }

    static final Map<Integer, Class<?>[]> FROM = new HashMap<>();
    private static void from(int on, Class<?>... l) { FROM.put(on, l); }
    static {
        from(BREAK, BlockBreakEvent.class); from(PLACE, BlockPlaceEvent.class, BlockCanBuildEvent.class, BlockMultiPlaceEvent.class, PlayerBucketEmptyEvent.class); from(USE, PlayerInteractEvent.class); from(USE_ITEM, PlayerInteractEvent.class); from(USE_ENTITY, PlayerInteractEntityEvent.class, PlayerInteractAtEntityEvent.class);
        from(HURT, EntityDamageEvent.class); from(DROP, PlayerDropItemEvent.class); from(PICK_UP, EntityPickupItemEvent.class, PlayerPickupItemEvent.class, PlayerAttemptPickupItemEvent.class); from(EAT, PlayerItemConsumeEvent.class); from(OPEN, InventoryOpenEvent.class);
        from(CHAT, AsyncChatDecorateEvent.class, AsyncChatEvent.class, AsyncPlayerChatEvent.class, PlayerChatEvent.class); from(COMMAND, PlayerCommandPreprocessEvent.class); from(SIGN, SignChangeEvent.class); from(SLEEP, PlayerBedEnterEvent.class); from(EXPERIENCE, PlayerExpChangeEvent.class);
        from(SPAWN, com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent.class, CreatureSpawnEvent.class, EntitySpawnEvent.class); from(SHOOT, ProjectileLaunchEvent.class, EntityShootBowEvent.class, com.destroystokyo.paper.event.player.PlayerLaunchProjectileEvent.class); from(EXPLODE, EntityExplodeEvent.class, BlockExplodeEvent.class); from(PISTON, BlockPistonExtendEvent.class, BlockPistonRetractEvent.class); from(FLOW, BlockFromToEvent.class); from(BURN, BlockBurnEvent.class, BlockIgniteEvent.class, BlockSpreadEvent.class);
        from(TELEPORT, PlayerTeleportEvent.class, PlayerPortalEvent.class); from(CLICK, InventoryClickEvent.class, InventoryDragEvent.class, CraftItemEvent.class, SmithItemEvent.class, io.papermc.paper.event.player.CartographyItemEvent.class, InventoryCreativeEvent.class); from(MODE, PlayerGameModeChangeEvent.class, PlayerToggleFlightEvent.class); from(SERVER_COMMAND, ServerCommandEvent.class); from(DISPENSE, BlockDispenseEvent.class, io.papermc.paper.event.block.BlockPreDispenseEvent.class);
        from(RESPAWNED, PlayerRespawnEvent.class, com.destroystokyo.paper.event.player.PlayerPostRespawnEvent.class); from(TRAVELLED, PlayerChangedWorldEvent.class); from(ADVANCEMENT, PlayerAdvancementDoneEvent.class); from(HELD, PlayerItemHeldEvent.class); from(SNEAK, PlayerToggleSneakEvent.class); from(MOVED, PlayerMoveEvent.class); from(DIG, BlockDamageEvent.class, PlayerInteractEvent.class); from(SWING, PlayerAnimationEvent.class, PlayerInteractEvent.class); from(SWAP, PlayerSwapHandItemsEvent.class); from(HUNGER, FoodLevelChangeEvent.class);
        from(DYING, EntityDeathEvent.class, PlayerDeathEvent.class);
        from(HEAL, EntityRegainHealthEvent.class); from(WEATHER, WeatherChangeEvent.class, ThunderChangeEvent.class); from(FISH, PlayerFishEvent.class); from(TARGET, EntityTargetEvent.class); from(IGNITE, EntityCombustEvent.class); from(HIT, com.destroystokyo.paper.event.entity.ProjectileCollideEvent.class, ProjectileHitEvent.class, PotionSplashEvent.class, LingeringPotionSplashEvent.class); from(KICK, PlayerKickEvent.class);
        from(CHANGE, EntityChangeBlockEvent.class, LeavesDecayEvent.class, BlockFadeEvent.class, BlockGrowEvent.class, BlockFormEvent.class, BlockSpreadEvent.class, EntityBlockFormEvent.class, StructureGrowEvent.class); from(NAMES, PlayerCommandSendEvent.class, SENT);
        from(SHEAR, PlayerShearEntityEvent.class); from(BREED, EntityBreedEvent.class); from(RIDE, EntityMountEvent.class, EntityDismountEvent.class, VehicleEnterEvent.class, VehicleExitEvent.class); from(POWER, BlockRedstoneEvent.class); from(CARRY, InventoryMoveItemEvent.class); from(PRIME, ExplosionPrimeEvent.class); from(BOOK, PlayerEditBookEvent.class);
        from(SAVED, EntityResurrectEvent.class); from(PORTAL, PortalCreateEvent.class); from(TAME, EntityTameEvent.class); from(LET_GO, BlockDamageAbortEvent.class); from(CHUNK, org.bukkit.event.world.ChunkPopulateEvent.class, ChunkLoadEvent.class, ChunkUnloadEvent.class, EntitiesLoadEvent.class, EntitiesUnloadEvent.class);
    }
    /** Those that light mode needs itself. */
    private static final Set<Integer> OWN = Set.of(NAMES, ENTER, JOINED, LEFT, STARTED, STOPPING, TIMER, COMPLETE, CLIENT, CLOSED);
    static byte[] first() { return bytes(OWN::contains); }
    private static byte[] bytes(IntPredicate p) { var b = new java.io.ByteArrayOutputStream(); for (int i = 0; i < COUNT; i++) if (p.test(i)) b.write(i); return b.toByteArray(); }
    static byte[] heard() { return bytes(i -> OWN.contains(i) || i == MESSAGE && !Us.messenger.getIncomingChannels().isEmpty() || FROM.containsKey(i) && on(FROM.get(i)) || Light.deep != null && (i == HURT && Light.deep.cares("hurt") || i == USE_ENTITY && Light.deep.cares("touch")) || i == OTHER && !Rare.names().isEmpty() || i == CHAT && Talk.going.get() > 0); }
    private static final Set<String> never = ConcurrentHashMap.newKeySet();
    /** What plugins wait for that never comes is worth a word in the log. */
    static void note(Class<?> c) {
        if (!c.getName().startsWith("org.bukkit.") && !c.getName().startsWith("io.papermc.") && !c.getName().startsWith("com.destroystokyo.")) return;
        var h = list(c); for (var l : FROM.values()) for (var x : l) if (list(x) == h) return; for (var x : Rare.all()) if (list(x) == h) return;
        for (var x : List.of(org.spigotmc.event.player.PlayerSpawnLocationEvent.class, com.destroystokyo.paper.event.server.ServerExceptionEvent.class, org.bukkit.event.server.BroadcastMessageEvent.class, PlayerJoinEvent.class, PlayerQuitEvent.class, PlayerLoginEvent.class, AsyncPlayerPreLoginEvent.class, InventoryCloseEvent.class, ServerLoadEvent.class, PluginEnableEvent.class, PluginDisableEvent.class, TabCompleteEvent.class, com.destroystokyo.paper.event.server.AsyncTabCompleteEvent.class, PlayerLocaleChangeEvent.class, PlayerResourcePackStatusEvent.class, PlayerRegisterChannelEvent.class, org.bukkit.event.world.WorldLoadEvent.class, org.bukkit.event.world.WorldInitEvent.class, com.destroystokyo.paper.event.player.PlayerConnectionCloseEvent.class,
            PlayerHideEntityEvent.class, PlayerShowEntityEvent.class, io.papermc.paper.threadedregions.RegionizedServerInitEvent.class, ARRIVING[0].asSubclass(Event.class), ARRIVING[1].asSubclass(Event.class), WorldUnloadEvent.class, TICK, com.destroystokyo.paper.event.server.ServerTickEndEvent.class, VALID, io.papermc.paper.event.connection.configuration.AsyncPlayerConnectionConfigureEvent.class, io.papermc.paper.event.connection.configuration.PlayerConnectionInitialConfigureEvent.class)) if (list(x) == h) return; // Our worlds are never unloaded.
        if (never.add(c.getName())) Light.log.warning("this event never comes yet in light mode: " + c.getSimpleName());
    }

    private static final Class<?> TICK = com.destroystokyo.paper.event.server.ServerTickStartEvent.class, VALID = io.papermc.paper.event.connection.PlayerConnectionValidateLoginEvent.class; private static boolean ticks;
    /** The end of each tick is where Java gets its turn, so both come there. */
    static void beat() {
        if (ticks || !on(TICK, com.destroystokyo.paper.event.server.ServerTickEndEvent.class)) return; ticks = true;
        Tasks.own(() -> { int n = Bukkit.getCurrentTick(); fire(new com.destroystokyo.paper.event.server.ServerTickEndEvent(n, 1, 45_000_000)); fire(new com.destroystokyo.paper.event.server.ServerTickStartEvent(n + 1)); });
    }
    /** Somebody on the way in, before there is a player. */
    static final class Door extends Light.Body {
        final UUID id; final String name; final InetAddress from; Component no; Door(UUID id, String name, InetAddress from) { this.id = id; this.name = name; this.from = from; }
        public Object getProfile() { return Profiles.make(id, name); } public Object getAudience() { return net.kyori.adventure.audience.Audience.empty(); } public void clearChat() { } public void completeReconfiguration() { } public void disconnect(Component c) { no = c; } public boolean isConnected() { return no == null; } public boolean isTransferred() { return false; } public Object getAddress() { return new InetSocketAddress(from, 0); } public Object getClientAddress() { return getAddress(); } public Object getVirtualHost() { return new InetSocketAddress(from, 25565); } public Object getHAProxyAddress() { return null; } public Object getClientBrandName() { return "vanilla"; } public Object getListeningPluginChannels() { return Set.of(); }
        List<String> set; public Object getClientOption(com.destroystokyo.paper.ClientOption<?> o) { return People.option(o, set.get(0), Integer.parseInt(set.get(1)), Integer.parseInt(set.get(2)), set.get(3).equals("true")); } public void sendPluginMessage(org.bukkit.plugin.Plugin p, String c, byte[] d) { }
    }

    // ---- answering ----
    static final class E {
        int on; Light.Person player; Light.Found target, by; Light.At block; Thing item; Location to; String text; double number; String screen; List<String> list; byte[] data;
        /** What explodes may be gone from the world already, but not from here. */
        Entity bomb() { var x = target.entity(); var b = Light.body(x, Beings.Being.class); if (b != null && b.near == null) b.near = block.block().getLocation().add(0.5, 0, 0.5); return x; }
        static E read(Light.Unpack u) { var e = new E(); e.on = u.u8(); e.player = u.maybe(u::player); e.target = u.maybe(u::being); e.by = u.maybe(u::being); e.block = u.maybe(u::block); e.item = u.maybe(u::item); e.to = u.maybe(u::spot); e.text = u.str(); e.number = u.f64(); e.screen = u.str(); e.list = u.list(u::str); e.data = u.bytes(); return e; }
        void write(Light.Pack p) { p.u8(on).maybe(player, (q, x) -> q.id(x.id()).str(x.name()).bool(x.op())).maybe(target, E::found).maybe(by, E::found).maybe(block, (q, x) -> q.str(x.world()).i32(x.x()).i32(x.y()).i32(x.z()).str(x.name())); p.item(item).maybe(to, Light.Pack::spot).str(text).f64(number).str(screen).list(list, Light.Pack::str).bytes(data); }
        private static void found(Light.Pack q, Light.Found x) { q.id(x.id()).str(x.kind()).str(x.name()); }
        Player who() { return player == null ? null : People.of(player).me(); } People.Someone some() { return People.of(player); }
        EquipmentSlot hand() { return screen.equals("off") ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND; }
    }
    private static final class No extends RuntimeException { No() { super("", null, false, false); } }
    static Light.Pack call(Light.Unpack u) {
        if (u.u8() == 1) { var by = u.maybe(u::player); var n = u.str(); var rest = u.str(); Plugins.command(Plugins.sender(by), rest.isEmpty() ? n : n + " " + rest); Plugins.tell(); return new Light.Pack().bool(true).str("").bool(false); }
        var e = E.read(u); boolean good;
        try { good = handle(e); } catch (No x) { good = false; } catch (UnsupportedOperationException | NullPointerException | IllegalArgumentException | java.nio.BufferUnderflowException | ClassCastException | IndexOutOfBoundsException x) { Light.trouble(null, x); good = true; /* our own fault, which must not stop the game */ } catch (Refused x) { return new Light.Pack().bool(false).str(x.getMessage()); }
        Plugins.tell();
        if (!good) return new Light.Pack().bool(false).str("");
        var p = new Light.Pack().bool(true).str("").bool(true); e.write(p); return p;
    }

    private static String plain(Component c) { return PlainTextComponentSerializer.plainText().serialize(c); }
    private static String shown(Component c) { return c == null || c.equals(Component.empty()) ? "" : Nbt.show(Nbt.text(c)); }
    private static Component text(String s) { try { return s.isEmpty() ? null : Nbt.text(Nbt.parse(s)); } catch (RuntimeException e) { return Component.text(s); } }
    /** Something that is not in the world yet. */
    static <T> T draft(String kind, Location l, Tag t) { var b = new Beings.Being(UUID.randomUUID(), kind, ""); b.draft = t.with("world", Worlds.ours(l.getWorld())).with("Pos", List.of(l.getX(), l.getY(), l.getZ())); b.near = l; return (T) Light.as(Beings.type(kind).getEntityClass(), b); }
    static BlockFace face(String s) { try { return BlockFace.valueOf(s.toUpperCase(Locale.ROOT)); } catch (IllegalArgumentException e) { return BlockFace.UP; } }

    static boolean handle(E e) {
        switch (e.on) {
            case STARTED -> { People.known(); Plugins.start(); fire(new io.papermc.paper.threadedregions.RegionizedServerInitEvent()); }
            case STOPPING -> Plugins.stop();
            case TIMER -> Tasks.ring((long) e.number);
            case ENTER -> { return enter(e); }
            case JOINED -> {
                People.here.add(e.player.id()); var s = e.some(); s.may().recalculatePermissions(); Builds.greet(e.who()); var place = places.remove(s.id); if (place != null) e.who().teleport(place);
                if (on(org.spigotmc.event.player.PlayerSpawnLocationEvent.class)) { var at = e.who().getLocation(); var x = new org.spigotmc.event.player.PlayerSpawnLocationEvent(e.who(), at.clone()); fire(x); if (!at.equals(x.getSpawnLocation())) e.who().teleport(x.getSpawnLocation()); }
                var old = text(e.text); var j = new PlayerJoinEvent(e.who(), old); fire(j); if (!Objects.equals(old, j.joinMessage())) e.text = shown(j.joinMessage());
            }
            case LEFT -> {
                var s = e.some(); if (s.talk.on()) s.talk.end(); var old = text(e.text); if (Light.deep != null) Light.deep.left(s); var q = new PlayerQuitEvent(e.who(), old, PlayerQuitEvent.QuitReason.DISCONNECTED); fire(q); if (!Objects.equals(old, q.quitMessage())) e.text = shown(q.quitMessage());
                fire(new com.destroystokyo.paper.event.player.PlayerConnectionCloseEvent(s.id, s.name_, s.getAddress(), false)); People.here.remove(s.id); s.may().clearPermissions(); Boards.left(s.id); Keep.forget(s.id); People.met(s.id, s.name_);
            }
            case COMPLETE -> {
                var by = Plugins.sender(e.player); var n = e.text.split(" ", 2)[0]; var l = new ArrayList<>(e.list);
                if (Plugins.commands.getCommand(n) != null) l.addAll(Plugins.complete(by, e.text));
                if (on(com.destroystokyo.paper.event.server.AsyncTabCompleteEvent.class)) { var t = new com.destroystokyo.paper.event.server.AsyncTabCompleteEvent(by, new ArrayList<>(l), "/" + e.text, true, null); if (!may(t)) l.clear(); else if (t.isHandled() || !t.getCompletions().equals(l)) l = new ArrayList<>(t.getCompletions()); }
                if (on(TabCompleteEvent.class)) { var t = new TabCompleteEvent(by, "/" + e.text, new ArrayList<>(l)); if (may(t)) l = new ArrayList<>(t.getCompletions()); else l.clear(); }
                e.list = l;
            }
            case BREAK -> {
                var b = e.block.block(); var x = new BlockBreakEvent(b, e.who()); if (!may(x)) return false;
                // Without its things, it goes quietly.
                if (!x.isDropItems()) { b.setType(Material.AIR); return false; }
            }
            case PLACE -> {
                var at = e.block; var w = Worlds.of(at.world()); var b = (Block) Light.as(Block.class, new Blocks.Place(w, at.x(), at.y(), at.z()) { @Override State state() { return State.read(e.screen); } });
                var x = placed(b, at.block().getState(), b.getRelative(face(e.text).getOppositeFace()), e.item == null ? e.who().getInventory().getItemInMainHand() : e.item, e.who(), State.read(e.screen), e.hand()); if (!may(x) || !x.canBuild()) return false;
            }
            case USE -> {
                var b = e.block.block(); boolean plate = e.text.equals("stepped"); var x = new PlayerInteractEvent(e.who(), plate ? Action.PHYSICAL : Action.RIGHT_CLICK_BLOCK, plate ? null : e.item, b, face(e.text), e.hand()); fire(x); if (x.useInteractedBlock() == Event.Result.DENY || x.useItemInHand() == Event.Result.DENY && x.getItem() != null) return false;
            }
            case USE_ITEM -> { var x = new PlayerInteractEvent(e.who(), Action.RIGHT_CLICK_AIR, e.item, null, BlockFace.SELF, e.hand()); fire(x); if (x.useItemInHand() == Event.Result.DENY) return false; }
            case USE_ENTITY -> {
                var t = e.target.entity(); if (on(PlayerInteractAtEntityEvent.class) && !may(new PlayerInteractAtEntityEvent(e.who(), t, new Vector(0, t.getHeight() / 2, 0), e.hand()))) return false;
                if (!may(new PlayerInteractEntityEvent(e.who(), t, e.hand()))) return false; if (Light.deep != null && Light.deep.cares("touch") && Light.deep.touched(e.who(), t, e.hand() == EquipmentSlot.OFF_HAND)) return false;
            }
            case HURT -> { return hurt(e); }
            case DROP -> { var p = e.who(); if (!may(new PlayerDropItemEvent(p, draft("item", p.getEyeLocation(), new Tag().with("Item", e.item.tag()))))) return false; }
            case PICK_UP -> {
                var p = e.who(); Item i = e.target != null ? (Item) e.target.entity() : draft("item", p.getLocation(), new Tag().with("Item", e.item.tag()));
                if (on(PlayerAttemptPickupItemEvent.class) && !may(new PlayerAttemptPickupItemEvent(p, i, 0)) || on(PlayerPickupItemEvent.class) && !may(new PlayerPickupItemEvent(p, i, 0)) || !may(new EntityPickupItemEvent(p, i, 0))) return false;
            }
            case EAT -> { if (!may(new PlayerItemConsumeEvent(e.who(), e.item, e.hand()))) return false; }
            case OPEN -> { return Bags.open.containsKey(e.screen) || open(Bags.view(e.some(), e.screen, e.list).show()); }
            case CHAT -> { return chat(e); }
            case COMMAND -> { var x = new PlayerCommandPreprocessEvent(e.who(), "/" + e.text, new HashSet<>(People.online())); if (!may(x)) return false; e.text = x.getMessage().startsWith("/") ? x.getMessage().substring(1) : x.getMessage(); }
            case SERVER_COMMAND -> { var x = new ServerCommandEvent(People.console(), e.text); if (!may(x)) return false; e.text = x.getCommand(); }
            case SIGN -> {
                var old = new ArrayList<Component>(); for (var s : (e.text + "\n\n\n\n").split("\n", -1)) if (old.size() < 4) old.add(Component.text(s));
                var x = new SignChangeEvent(e.block.block(), e.who(), new ArrayList<>(old), e.screen.equals("back") ? org.bukkit.block.sign.Side.BACK : org.bukkit.block.sign.Side.FRONT); if (!may(x)) return false;
                if (!x.lines().equals(old)) { var l = new StringJoiner("\n"); for (var c : x.lines()) l.add(c instanceof TextComponent t && t.style().isEmpty() && t.children().isEmpty() ? t.content() : "\u0001" + shown(c)); e.text = l.toString(); }
            }
            case SLEEP -> { if (!may(new PlayerBedEnterEvent(e.who(), e.block.block(), PlayerBedEnterEvent.BedEnterResult.OK, Light.as(io.papermc.paper.block.bed.BedEnterAction.class, new Light.Body() { public Object canSleep() { return io.papermc.paper.block.bed.BedRuleResult.ALLOWED; } public Object canSetSpawn() { return io.papermc.paper.block.bed.BedRuleResult.ALLOWED; } public Object problem() { return null; } public Object errorMessage() { return null; } })))) return false; }
            case EXPERIENCE -> { var x = new PlayerExpChangeEvent(e.who(), (int) e.number); fire(x); e.number = Math.max(0, x.getAmount()); }
            case SPAWN -> {
                var why = Beings.reason(e.text); var x = e.target.entity();
                if (on(com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent.class) && !may(new com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent(x == null ? e.block.block().getLocation().add(0.5, 0, 0.5) : x.getLocation(), Beings.type(e.target.kind()), why))) return false;
                if (x instanceof LivingEntity v && !may(new CreatureSpawnEvent(v, why))) return false;
            }
            case SHOOT -> {
                var p = e.who(); var n = e.item == null ? "arrow" : e.item.name(); boolean bow = n.equals("bow") || n.equals("crossbow"); var kind = switch (n) { case "bow", "crossbow" -> "arrow"; case "fishing_rod" -> "fishing_bobber"; case "ender_eye" -> "eye_of_ender"; default -> n; }; if (Beings.type(kind) == EntityType.UNKNOWN) kind = "snowball";
                Entity shot = draft(kind, p.getEyeLocation(), new Tag().with("owner", Nbt.ints(p.getUniqueId())));
                if (shot instanceof Projectile q && !bow && on(com.destroystokyo.paper.event.player.PlayerLaunchProjectileEvent.class) && !may(new com.destroystokyo.paper.event.player.PlayerLaunchProjectileEvent(p, e.item, q))) return false;
                if (bow && !may(new EntityShootBowEvent(p, e.item, new Thing(Material.ARROW, 1, new Tag()), shot, e.hand(), 1, true)) || shot instanceof Projectile && !may(new ProjectileLaunchEvent(shot))) return false;
            }
            case EXPLODE -> {
                var at = e.block.block(); var l = new ArrayList<Block>(); var d = java.nio.ByteBuffer.wrap(e.data).order(java.nio.ByteOrder.LITTLE_ENDIAN); while (d.remaining() >= 12) l.add(Blocks.at(at.getWorld(), d.getInt(), d.getInt(), d.getInt())); int before = l.size(); List<Block> left;
                if (e.target != null) { var x = new EntityExplodeEvent(e.bomb(), at.getLocation(), l, 1, ExplosionResult.DESTROY); if (!may(x)) return false; left = x.blockList(); } else { var x = new BlockExplodeEvent(at, at.getState(), l, 1, ExplosionResult.DESTROY); if (!may(x)) return false; left = x.blockList(); }
                if (left.size() != before) { var p = new Light.Pack(); for (var b : left) p.i32(b.getX()).i32(b.getY()).i32(b.getZ()); e.data = p.all(); }
            }
            case PISTON -> {
                var b = e.block.block(); var d = b.getBlockData(); boolean out = d instanceof org.bukkit.block.data.type.Piston p && !p.isExtended(); var f = d instanceof org.bukkit.block.data.Directional q ? q.getFacing() : BlockFace.UP; var l = new ArrayList<Block>();
                if (out) for (var x = b.getRelative(f); !x.getType().isAir() && l.size() < 12; x = x.getRelative(f)) l.add(x); else if (e.block.name().equals("sticky_piston")) l.add(b.getRelative(f, 2)); if (!may(out ? new BlockPistonExtendEvent(b, l, f) : new BlockPistonRetractEvent(b, l, f))) return false;
            }
            case FLOW -> { var to = e.block.block(); Block src = to.getRelative(BlockFace.UP); if (!src.isLiquid()) for (var f : List.of(BlockFace.NORTH, BlockFace.EAST, BlockFace.SOUTH, BlockFace.WEST)) if (to.getRelative(f).isLiquid()) { src = to.getRelative(f); break; } if (!may(new BlockFromToEvent(src, to))) return false; }
            case BURN -> {
                var b = e.block.block(); if (!b.getType().isAir()) return may(new BlockBurnEvent(b)); Block src = b; for (var f : List.of(BlockFace.DOWN, BlockFace.NORTH, BlockFace.EAST, BlockFace.SOUTH, BlockFace.WEST, BlockFace.UP)) if (b.getRelative(f).getType() == Material.FIRE) { src = b.getRelative(f); break; }
                if (!may(new BlockIgniteEvent(b, BlockIgniteEvent.IgniteCause.SPREAD, src))) return false; if (on(BlockSpreadEvent.class)) { var s = b.getState(); s.setType(Material.FIRE); if (!may(new BlockSpreadEvent(b, src, s))) return false; }
            }
            case TELEPORT -> {
                var p = e.who(); var c = why != null ? why : cause(e.text); var x = c == PlayerTeleportEvent.TeleportCause.NETHER_PORTAL || c == PlayerTeleportEvent.TeleportCause.END_PORTAL ? new PlayerPortalEvent(p, p.getLocation(), e.to, c) : new PlayerTeleportEvent(p, p.getLocation(), e.to, c); if (!may(x)) return false; if (x.getTo() != null) e.to = x.getTo();
            }
            case CLICK -> { return click(e); }
            case MODE -> {
                if (e.text.equals("fly") || e.text.equals("land")) { if (!may(new PlayerToggleFlightEvent(e.who(), e.text.equals("fly")))) return false; }
                else if (!may(new PlayerGameModeChangeEvent(e.who(), GameMode.valueOf(e.text.toUpperCase(Locale.ROOT)), PlayerGameModeChangeEvent.Cause.COMMAND, null))) return false;
            }
            case DISPENSE -> { var b = e.block.block(); if (on(io.papermc.paper.event.block.BlockPreDispenseEvent.class) && !may(new io.papermc.paper.event.block.BlockPreDispenseEvent(b, e.item, 0))) return false; var f = b.getBlockData() instanceof org.bukkit.block.data.Directional d ? d.getFacing().getDirection().multiply(0.2) : new Vector(); if (!may(new BlockDispenseEvent(b, e.item, f))) return false; }
            case DYING -> { return dying(e); }
            case RESPAWNED -> {
                var p = e.who(); var at = p.getLocation(); var kept = Tasks.keeps.remove(p.getUniqueId()); if (kept != null) p.getInventory().addItem(kept.toArray(ItemStack[]::new)); var x = new PlayerRespawnEvent(p, at, false, false, false, PlayerRespawnEvent.RespawnReason.DEATH); fire(x); if (!x.getRespawnLocation().equals(at)) p.teleport(x.getRespawnLocation());
                fire(new com.destroystokyo.paper.event.player.PlayerPostRespawnEvent(p, x.getRespawnLocation(), false, false, false, PlayerRespawnEvent.RespawnReason.DEATH));
            }
            case TRAVELLED -> { e.some().last = null; fire(new PlayerChangedWorldEvent(e.who(), Worlds.of(e.text))); }
            case ADVANCEMENT -> { var a = Us.advancement(NamespacedKey.fromString(e.text)); if (a != null) fire(new PlayerAdvancementDoneEvent(e.who(), a, null)); }
            case HELD -> { var s = e.some(); int old = s.held; s.held = (int) e.number; if (!may(new PlayerItemHeldEvent(e.who(), old, s.held))) { s.held = old; e.who().getInventory().setHeldItemSlot(old); } }
            case SNEAK -> fire(new PlayerToggleSneakEvent(e.who(), e.number != 0));
            case MOVED -> {
                var s = e.some(); var from = s.last == null || s.last.getWorld() != e.to.getWorld() ? e.to : s.last; s.last = e.to; var x = new PlayerMoveEvent(e.who(), from.clone(), e.to.clone()); if (!may(x)) { s.last = from; e.who().teleport(from); } else if (!e.to.equals(x.getTo())) { s.last = x.getTo(); e.who().teleport(x.getTo()); }
            }
            case CLOSED -> {
                var s = e.some(); var v = Bags.view(s, e.screen, e.list); var u = new Light.Unpack(e.data); List<Thing> left = e.data.length < 4 ? List.of() : u.list(() -> u.maybe(u::item)); if (v.top instanceof Bags.Screen t) t.last = new ArrayList<>(left); if (!e.text.isEmpty() && !(v.top instanceof Bags.Own)) v.over = text(e.text); if (v.top instanceof Bags.Own o && !left.isEmpty() && s.id.equals(o.first())) { o.back(left); o.busy = true; }
                try { s.closing = v; if (on(InventoryCloseEvent.class)) fire(new InventoryCloseEvent(v.show(), InventoryCloseEvent.Reason.PLAYER)); } finally { s.closing = null; if (v.top instanceof Bags.Own o) { o.busy = false; o.stamp(); } } Bags.closed(s, e.screen, left); if (s.view == v) s.view = null;
            }
            case MESSAGE -> { var s = e.some(); if (e.text.equals("minecraft:register")) { for (var c : new String(e.data).split("\0")) if (!c.isEmpty() && s.channels.add(c)) fire(new PlayerRegisterChannelEvent(e.who(), c)); } else Us.messenger.dispatchIncomingMessage(e.who(), e.text, e.data); }
            case DIG -> {
                var p = e.who(); var b = e.block.block(); var x = new PlayerInteractEvent(p, Action.LEFT_CLICK_BLOCK, e.item, b, face(e.text), EquipmentSlot.HAND); fire(x); if (x.useInteractedBlock() == Event.Result.DENY) return false;
                if (on(BlockDamageEvent.class) && !may(new BlockDamageEvent(p, b, face(e.text), p.getInventory().getItemInMainHand(), p.getGameMode() == GameMode.CREATIVE))) return false;
            }
            case SWING -> {
                var p = e.who(); if (on(PlayerInteractEvent.class) && p.getTargetBlockExact(5) == null) { var i = p.getInventory().getItemInMainHand(); fire(new PlayerInteractEvent(p, Action.LEFT_CLICK_AIR, i.isEmpty() ? null : i, null, BlockFace.SELF, EquipmentSlot.HAND)); } if (on(PlayerAnimationEvent.class)) fire(new io.papermc.paper.event.player.PlayerArmSwingEvent(p, EquipmentSlot.HAND));
            }
            case SWAP -> { var i = e.who().getInventory(); if (!may(new PlayerSwapHandItemsEvent(e.who(), i.getItemInOffHand().clone(), i.getItemInMainHand().clone()))) return false; }
            case HUNGER -> { if (!may(new FoodLevelChangeEvent(e.who(), (int) e.number))) return false; }
            case CLIENT -> {
                var s = e.some(); var more = e.list.isEmpty() ? "" : e.list.getFirst();
                switch (e.text) {
                    case "settings" -> { if (!more.isEmpty() && !more.equals(s.locale)) { s.locale = more; fire(new PlayerLocaleChangeEvent(e.who(), more)); } }
                    case "loaded" -> { if (on(PlayerClientLoadedWorldEvent.class)) fire(new PlayerClientLoadedWorldEvent(e.who(), false)); }
                    case "pack" -> { var st = switch (more) { case "loaded" -> PlayerResourcePackStatusEvent.Status.SUCCESSFULLY_LOADED; case "declined" -> PlayerResourcePackStatusEvent.Status.DECLINED; case "accepted" -> PlayerResourcePackStatusEvent.Status.ACCEPTED; case "downloaded" -> PlayerResourcePackStatusEvent.Status.DOWNLOADED; default -> PlayerResourcePackStatusEvent.Status.FAILED_DOWNLOAD; }; s.pack = st; fire(new PlayerResourcePackStatusEvent(e.who(), new UUID(0, 0), st)); }
                    case "click" -> { if (Light.deep == null || !Light.deep.clicked(s, more, e.data)) Us.clicked(e.who(), more); }
                    default -> { }
                }
            }
            case HEAL -> { var x = new EntityRegainHealthEvent(e.target.entity(), e.number, switch (e.text) { case "food" -> EntityRegainHealthEvent.RegainReason.SATIATED; case "peaceful" -> EntityRegainHealthEvent.RegainReason.REGEN; case "effect" -> EntityRegainHealthEvent.RegainReason.MAGIC_REGEN; default -> EntityRegainHealthEvent.RegainReason.MAGIC; }); if (!may(x)) return false; e.number = x.getAmount(); }
            case WEATHER -> {
                var w = Worlds.of(e.list.isEmpty() ? "overworld" : e.list.getFirst()); if (w == null) return true; boolean rain = !e.text.equals("clear"), thunder = e.text.equals("thunder");
                if (w.hasStorm() != rain && !may(new WeatherChangeEvent(w, rain, WeatherChangeEvent.Cause.NATURAL)) || w.isThundering() != thunder && !may(new ThunderChangeEvent(w, thunder, ThunderChangeEvent.Cause.NATURAL))) return false;
            }
            case FISH -> {
                var p = e.who(); Entity got = e.target != null ? e.target.entity() : e.item != null ? draft("item", p.getLocation(), new Tag().with("Item", e.item.tag())) : null; var hook = (FishHook) (e.by.id().getLeastSignificantBits() == 0 ? draft("fishing_bobber", p.getEyeLocation(), new Tag()) : e.by.entity());
                var x = new PlayerFishEvent(p, got, hook, EquipmentSlot.HAND, switch (e.text) { case "cast" -> PlayerFishEvent.State.FISHING; case "bite" -> PlayerFishEvent.State.BITE; case "fish" -> PlayerFishEvent.State.CAUGHT_FISH; case "entity" -> PlayerFishEvent.State.CAUGHT_ENTITY; case "ground" -> PlayerFishEvent.State.IN_GROUND; default -> PlayerFishEvent.State.REEL_IN; }); if (!may(x)) return false;
            }
            case CHANGE -> { return change(e); }
            case TARGET -> {
                var to = e.by.entity(); var why = to instanceof Player ? EntityTargetEvent.TargetReason.CLOSEST_PLAYER : EntityTargetEvent.TargetReason.CLOSEST_ENTITY; var x = to instanceof LivingEntity l ? new EntityTargetLivingEntityEvent(e.target.entity(), l, why) : new EntityTargetEvent(e.target.entity(), to, why); if (!may(x) || x.getTarget() == null) return false;
            }
            case IGNITE -> { var v = e.target.entity(); float s = (float) e.number / 20; var x = e.by != null ? new EntityCombustByEntityEvent(e.by.entity(), v, s) : e.text.equals("lava") || e.text.equals("fire") ? new EntityCombustByBlockEvent(v.getLocation().getBlock(), v, s) : new EntityCombustEvent(v, s); if (!may(x)) return false; e.number = x.getDuration() * 20; }
            case HIT -> { return hit(e); }
            case KICK -> { var c = Component.text(e.text); var x = new PlayerKickEvent(e.who(), c, Component.translatable("multiplayer.player.left", net.kyori.adventure.text.format.NamedTextColor.YELLOW, e.who().displayName()), PlayerKickEvent.Cause.KICK_COMMAND); if (!may(x)) return false; e.text = plain(x.reason()); }
            case NAMES -> {
                var p = e.who(); var l = new ArrayList<>(e.list); l.removeIf(n -> { var c = Plugins.commands.getCommand(n); return c != null && !c.testPermissionSilent(p); });
                if (on(SENT)) { var root = new com.mojang.brigadier.tree.RootCommandNode<io.papermc.paper.command.brigadier.CommandSourceStack>(); for (var n : l) { var had = Plugins.tree.getRoot().getChild(n); root.addChild(had != null ? had : com.mojang.brigadier.builder.LiteralArgumentBuilder.<io.papermc.paper.command.brigadier.CommandSourceStack>literal(n).build()); } fire(new com.destroystokyo.paper.event.brigadier.AsyncPlayerSendCommandsEvent<>(p, root, false)); l.removeIf(n -> root.getChild(n) == null); }
                if (on(PlayerCommandSendEvent.class)) fire(new PlayerCommandSendEvent(p, l)); e.list = l;
            }
            case SHEAR -> { var p = e.who(); if (!may(new PlayerShearEntityEvent(p, e.target.entity(), p.getInventory().getItemInMainHand(), EquipmentSlot.HAND, List.of()))) return false; }
            case BREED -> { var a = (LivingEntity) e.target.entity(); LivingEntity young = draft(e.target.kind(), a.getLocation(), new Tag().with("Age", -24000)); if (!may(new EntityBreedEvent(young, a, (LivingEntity) e.by.entity(), null, null, 3))) return false; }
            case RIDE -> {
                var who = e.target.entity(); var on = e.by.entity();
                if (e.text.equals("on")) { if (!may(new EntityMountEvent(who, on)) || on instanceof Vehicle v && !may(new VehicleEnterEvent(v, who))) return false; }
                else { fire(new EntityDismountEvent(who, on, false)); if (on instanceof Vehicle v && who instanceof LivingEntity l) fire(new VehicleExitEvent(v, l, false)); }
            }
            case POWER -> { var x = new BlockRedstoneEvent(e.block.block(), Integer.parseInt(e.text), (int) e.number); fire(x); e.number = x.getNewCurrent(); }
            case CARRY -> {
                if (e.block == null || !(e.block.block().getState() instanceof InventoryHolder a) || !(e.to.getBlock().getState() instanceof InventoryHolder b)) return true; if (!may(new InventoryMoveItemEvent(a.getInventory(), e.item, b.getInventory(), e.text.equals("out")))) return false;
            }
            case PRIME -> { var x = new ExplosionPrimeEvent(e.bomb(), (float) e.number, e.text.equals("fire")); if (!may(x)) return false; e.number = x.getRadius(); }
            case BOOK -> {
                boolean signs = e.screen.equals("signed"); var old = (org.bukkit.inventory.meta.BookMeta) e.item.getItemMeta(); var now = (org.bukkit.inventory.meta.BookMeta) new Thing(signs ? Material.WRITTEN_BOOK : Material.WRITABLE_BOOK, 1, new Tag()).getItemMeta(); now.setPages(e.list); if (signs) { now.setTitle(e.text); now.setAuthor(e.player.name()); }
                var x = new PlayerEditBookEvent(e.who(), (int) e.number == 40 ? -1 : (int) e.number, old, now, signs); if (!may(x)) return false; var m = x.getNewBookMeta(); if (!m.getPages().equals(e.list)) e.list = new ArrayList<>(m.getPages()); if (signs && m.getTitle() != null) e.text = m.getTitle();
            }
            case SAVED -> { if (!may(new EntityResurrectEvent((LivingEntity) e.target.entity(), EquipmentSlot.HAND))) return false; }
            case PORTAL -> { var b = e.block.block(); if (!may(new PortalCreateEvent(new ArrayList<>(List.of(b.getState())), b.getWorld(), null, PortalCreateEvent.CreateReason.FIRE))) return false; }
            case TAME -> { if (!may(new EntityTameEvent((LivingEntity) e.target.entity(), e.who()))) return false; }
            case LET_GO -> fire(new BlockDamageAbortEvent(e.who(), e.block.block(), e.who().getInventory().getItemInMainHand()));
            case CHUNK -> { var c = e.to.getWorld().getChunkAt(e.to.getBlockX() >> 4, e.to.getBlockZ() >> 4); boolean in = e.number != 0; fire(in ? new ChunkLoadEvent(c, e.number > 1) : new ChunkUnloadEvent(c)); if (e.number > 1 && on(org.bukkit.event.world.ChunkPopulateEvent.class)) fire(new org.bukkit.event.world.ChunkPopulateEvent(c)); if (on(in ? EntitiesLoadEvent.class : EntitiesUnloadEvent.class)) { var l = List.of(c.getEntities()); fire(in ? new EntitiesLoadEvent(c, l) : new EntitiesUnloadEvent(c, l)); } }
            case OTHER -> { return Rare.handle(e); }
            default -> { }
        }
        return true;
    }

    /** A block that changes by itself or by a mob. Paper has an event for each way. */
    private static boolean change(E e) {
        var b = e.block.block(); var to = State.read(e.screen); var old = e.block.name(); var now = to.name; var s = b.getState(); s.setBlockData(Bukkit.createBlockData(e.screen));
        if (e.target != null) return e.target.kind().equals("snow_golem") ? may(new EntityBlockFormEvent(e.target.entity(), b, s)) : may(new EntityChangeBlockEvent(e.target.entity(), b, s.getBlockData()));
        if (old.endsWith("_leaves") && !now.equals(old)) return may(new LeavesDecayEvent(b));
        if (old.endsWith("_sapling") || old.endsWith("_propagule") || old.equals("azalea") || old.equals("flowering_azalea")) return old.equals(now) ? may(new BlockGrowEvent(b, s)) : may(new StructureGrowEvent(b.getLocation(), tree(old), false, null, new ArrayList<>(List.of(s))));
        if (old.endsWith("ice") || old.equals("snow") || old.equals("farmland") || old.endsWith("fire") || now.startsWith("dead_") || now.equals("dirt") || now.equals("netherrack")) return may(new BlockFadeEvent(b, s));
        if (now.equals("grass_block") || now.equals("mycelium") || now.endsWith("vine") || now.endsWith("vines") || now.endsWith("mushroom") || now.equals("kelp") || now.startsWith("bamboo") || now.endsWith("_bud") || now.endsWith("cluster") || now.endsWith("fire")) {
            var from = b; for (var f : List.of(BlockFace.DOWN, BlockFace.UP, BlockFace.NORTH, BlockFace.EAST, BlockFace.SOUTH, BlockFace.WEST)) if (b.getRelative(f).getType() == s.getType()) { from = b.getRelative(f); break; } return may(new BlockSpreadEvent(b, from, s));
        }
        if (now.endsWith("ice") || now.equals("snow") || now.contains("copper")) return may(new BlockFormEvent(b, s));
        return may(new BlockGrowEvent(b, s));
    }
    private static TreeType tree(String s) { return switch (s) { case "birch_sapling" -> TreeType.BIRCH; case "spruce_sapling" -> TreeType.REDWOOD; case "jungle_sapling" -> TreeType.SMALL_JUNGLE; case "acacia_sapling" -> TreeType.ACACIA; case "dark_oak_sapling" -> TreeType.DARK_OAK; case "cherry_sapling" -> TreeType.CHERRY; case "azalea", "flowering_azalea" -> TreeType.AZALEA; case "mangrove_propagule" -> TreeType.MANGROVE; default -> TreeType.TREE; }; }
    private static boolean hit(E e) {
        var shot = (Projectile) e.target.entity(); var who = e.by == null ? null : e.by.entity(); var b = e.block == null ? null : e.block.block(); var side = b == null ? null : face(e.text);
        if (who != null && on(com.destroystokyo.paper.event.entity.ProjectileCollideEvent.class) && !may(new com.destroystokyo.paper.event.entity.ProjectileCollideEvent(shot, who))) return false;
        if (on(ProjectileHitEvent.class) && !may(new ProjectileHitEvent(shot, who, b, side))) return false;
        if (shot instanceof ThrownPotion p && e.target.kind().equals("splash_potion") && on(PotionSplashEvent.class)) {
            var at = p.getLocation(); var hurt = new LinkedHashMap<LivingEntity, Double>(); for (var o : at.getWorld().getNearbyEntities(at, 4, 2, 4)) if (o instanceof LivingEntity l) { double d = l.getLocation().distance(at); if (d < 4) hurt.put(l, l.equals(who) ? 1 : 1 - d / 4); }
            if (!may(new PotionSplashEvent(p, who, b, side, hurt))) throw new Refused("spent");
        }
        if (shot instanceof ThrownPotion p && e.target.kind().equals("lingering_potion") && on(LingeringPotionSplashEvent.class) && !may(new LingeringPotionSplashEvent(p, who, b, side, draft("area_effect_cloud", p.getLocation(), new Tag())))) throw new Refused("spent");
        return true;
    }

    /** Those whom plugins have seen before they came in (`DeepDoor`), so that nobody is asked twice. */
    static final Set<UUID> through = ConcurrentHashMap.newKeySet();
    /** The first question of all, for any thread: why somebody may not come in, or nothing. */
    static Component before(UUID id, String n, InetAddress a) {
        var pre = new AsyncPlayerPreLoginEvent(n, a, new InetSocketAddress(a, 0), id, false, Profiles.make(id, n), "localhost", Light.as(io.papermc.paper.connection.PlayerLoginConnection.class, new Light.Body() { public Object getUnsafeProfile() { return Profiles.make(id, n); } public Object getAuthenticatedProfile() { return Profiles.make(id, n); } public boolean isConnected() { return true; } public boolean isTransferred() { return false; } })); fire(pre);
        return pre.getLoginResult() == AsyncPlayerPreLoginEvent.Result.ALLOWED ? null : pre.kickMessage();
    }
    static final Class<?>[] ARRIVING = {io.papermc.paper.event.player.AsyncPlayerSpawnLocationEvent.class, org.bukkit.event.player.PlayerLinksSendEvent.class};
    /** Where plugins want those to be who are about to come in. */
    private static final Map<UUID, Location> places = new ConcurrentHashMap<>();
    /** The last questions before somebody comes in, for any thread. */
    static void arriving(io.papermc.paper.connection.PlayerConfigurationConnection c, UUID id) {
        if (on(org.bukkit.event.player.PlayerLinksSendEvent.class)) { var l = Builds.links.copy(); fire(new org.bukkit.event.player.PlayerLinksSendEvent(c, l)); Builds.theirs.put(id, l); }
        if (!on(io.papermc.paper.event.player.AsyncPlayerSpawnLocationEvent.class)) return;
        boolean known = People.known().containsKey(id) && !Us.fresh.contains(id); var at = known ? Bukkit.getOfflinePlayer(id).getLocation() : null; if (at == null) at = Bukkit.getWorlds().getFirst().getSpawnLocation().add(0.5, 0, 0.5);
        var x = new io.papermc.paper.event.player.AsyncPlayerSpawnLocationEvent(c, at.clone(), !known); fire(x); if (!at.equals(x.getSpawnLocation())) places.put(id, x.getSpawnLocation());
    }
    private static boolean enter(E e) {
        var id = e.player.id(); var n = e.player.name(); if (!People.known().containsKey(id)) Us.fresh.add(id); var a = InetAddress.getLoopbackAddress(); try { if (!e.text.isEmpty()) a = InetAddress.ofLiteral(e.text.split(" ")[0]); } catch (RuntimeException x) { }
        Us.addresses.put(id, a); boolean seen = through.remove(id); if (!seen) { var no = before(id, n, a); if (no != null) throw refuse(no); }
        People.all.remove(id); var l = new PlayerLoginEvent(e.who(), "localhost", a); if (on(PlayerLoginEvent.class)) { fire(l); if (l.getResult() != PlayerLoginEvent.Result.ALLOWED) throw refuse(l.kickMessage()); }
        if (on(ARRIVING) || on(VALID, io.papermc.paper.event.connection.configuration.AsyncPlayerConnectionConfigureEvent.class, io.papermc.paper.event.connection.configuration.PlayerConnectionInitialConfigureEvent.class)) {
            var d = new Door(id, n, a); d.set = e.list; var c = Light.as(io.papermc.paper.connection.PlayerConfigurationConnection.class, d); if (Light.deep != null) Light.deep.connect(c, id, n, new InetSocketAddress(a, 0));
            var v = new io.papermc.paper.event.connection.PlayerConnectionValidateLoginEvent(c, null); fire(v); if (!v.isAllowed()) throw refuse(v.getKickMessage());
            if (!seen) { fire(new io.papermc.paper.event.connection.configuration.PlayerConnectionInitialConfigureEvent(c)); fire(new io.papermc.paper.event.connection.configuration.AsyncPlayerConnectionConfigureEvent(c)); arriving(c, id); } if (d.no != null) throw refuse(d.no);
        }
        People.met(id, n);
        return true;
    }
    static final class Refused extends RuntimeException { Refused(String s) { super(s, null, false, false); } }
    private static RuntimeException refuse(Component c) { return new Refused(plain(c)); }

    /** What a plugin has somebody say. */
    static void says(People.Someone p, String s) { var e = new E(); e.on = CHAT; e.player = new Light.Person(p.id, p.name_, p.op); e.text = s; if (chat(e)) Bukkit.broadcast(io.papermc.paper.chat.ChatRenderer.defaultRenderer().render((Player) p.self, p.displayName(), Component.text(e.text), Bukkit.getConsoleSender())); }
    private static boolean chat(E e) {
        var p = e.who(); if (e.some().talk.on()) { e.some().talk.say(e.text); return false; } Component first = Component.text(e.text); Component said = first; if (on(AsyncChatDecorateEvent.class)) { var x = new AsyncChatDecorateEvent(p, first); if (may(x)) { said = x.result(); if (!said.equals(first)) first = said; } } var to = new HashSet<net.kyori.adventure.audience.Audience>(People.online()); to.add(People.console()); var look = io.papermc.paper.chat.ChatRenderer.defaultRenderer(); var usual = look; int all = to.size();
        if (on(AsyncPlayerChatEvent.class) || on(PlayerChatEvent.class)) {
            var x = new AsyncPlayerChatEvent(false, p, e.text, new HashSet<>(People.online())); boolean ok = may(x); String msg = x.getMessage(), form = x.getFormat(); var who = x.getRecipients();
            if (on(PlayerChatEvent.class)) { var y = new PlayerChatEvent(p, msg, form, who); y.setCancelled(!ok); ok = may(y); msg = y.getMessage(); form = y.getFormat(); who = y.getRecipients(); }
            if (!ok) return false; if (!msg.equals(e.text)) said = Nbt.old(msg); if (who.size() != People.online().size()) { to.clear(); to.addAll(who); to.add(People.console()); }
            if (!form.equals("<%1$s> %2$s")) { var f = form; look = io.papermc.paper.chat.ChatRenderer.viewerUnaware((q, name, m) -> Nbt.old(String.format(f, Nbt.old(name), Nbt.old(m)))); }
        }
        if (on(AsyncChatEvent.class)) { var x = new AsyncChatEvent(false, p, to, look, said, first, net.kyori.adventure.chat.SignedMessage.system(e.text, first)); if (!may(x)) return false; said = x.message(); look = x.renderer(); }
        boolean simple = said instanceof TextComponent t && t.style().isEmpty() && t.children().isEmpty();
        if (look == usual && simple && to.size() == all && e.some().shown == null) { e.text = ((TextComponent) said).content(); return true; }
        for (var a : to) { var c = look.render(p, p.displayName(), said, a); if (a == People.console()) Light.log.info(plain(c)); else a.sendMessage(c); }
        return false;
    }

    // ---- fights ----
    private static EntityDamageEvent.DamageCause harm(String s, boolean foe) {
        return switch (s) {
            case "in_fire" -> EntityDamageEvent.DamageCause.FIRE; case "on_fire", "sulfur_cube_hot" -> EntityDamageEvent.DamageCause.FIRE_TICK; case "campfire" -> EntityDamageEvent.DamageCause.CAMPFIRE; case "lightning_bolt" -> EntityDamageEvent.DamageCause.LIGHTNING; case "lava" -> EntityDamageEvent.DamageCause.LAVA; case "hot_floor" -> EntityDamageEvent.DamageCause.HOT_FLOOR;
            case "in_wall" -> EntityDamageEvent.DamageCause.SUFFOCATION; case "cramming" -> EntityDamageEvent.DamageCause.CRAMMING; case "drown" -> EntityDamageEvent.DamageCause.DROWNING; case "starve" -> EntityDamageEvent.DamageCause.STARVATION; case "cactus", "sweet_berry_bush", "stalagmite" -> EntityDamageEvent.DamageCause.CONTACT; case "fall", "ender_pearl" -> EntityDamageEvent.DamageCause.FALL;
            case "fly_into_wall" -> EntityDamageEvent.DamageCause.FLY_INTO_WALL; case "out_of_world" -> EntityDamageEvent.DamageCause.VOID; case "generic_kill" -> EntityDamageEvent.DamageCause.KILL; case "magic", "indirect_magic" -> EntityDamageEvent.DamageCause.MAGIC; case "wither" -> EntityDamageEvent.DamageCause.WITHER; case "dragon_breath" -> EntityDamageEvent.DamageCause.DRAGON_BREATH; case "dry_out" -> EntityDamageEvent.DamageCause.DRYOUT; case "freeze" -> EntityDamageEvent.DamageCause.FREEZE;
            case "falling_anvil", "falling_block", "falling_stalactite" -> EntityDamageEvent.DamageCause.FALLING_BLOCK; case "arrow", "trident", "mob_projectile", "fireball", "unattributed_fireball", "wither_skull", "thrown", "spit", "wind_charge" -> EntityDamageEvent.DamageCause.PROJECTILE; case "fireworks", "player_explosion" -> EntityDamageEvent.DamageCause.ENTITY_EXPLOSION; case "explosion" -> foe ? EntityDamageEvent.DamageCause.ENTITY_EXPLOSION : EntityDamageEvent.DamageCause.BLOCK_EXPLOSION; case "bad_respawn_point" -> EntityDamageEvent.DamageCause.BLOCK_EXPLOSION;
            case "sonic_boom" -> EntityDamageEvent.DamageCause.SONIC_BOOM; case "thorns" -> EntityDamageEvent.DamageCause.THORNS; case "outside_border" -> EntityDamageEvent.DamageCause.WORLD_BORDER; default -> foe ? EntityDamageEvent.DamageCause.ENTITY_ATTACK : EntityDamageEvent.DamageCause.CUSTOM;
        };
    }
    static final class Source extends Light.Body {
        final DamageType t; final Entity by, with; final Location at; Source(DamageType t, Entity by, Entity with, Location at) { this.t = t; this.by = by; this.with = with; this.at = at; } static DamageSource of(DamageType t, Entity by, Entity with, Location at) { return Light.as(DamageSource.class, new Source(t, by, with, at)); }
        public Object getDamageType() { return t; } public Entity getCausingEntity() { return by; } public Entity getDirectEntity() { return with; } public Location getDamageLocation() { return at; } public Location getSourceLocation() { return at != null ? at : with != null ? with.getLocation() : null; } public boolean isIndirect() { return by != with; } public float getFoodExhaustion() { return 0.1f; } public boolean scalesWithDifficulty() { return by != null && !(by instanceof Player); }
    }
    static DamageType type(String s) { var t = Names.one(DamageType.class, s); return t == null ? Names.one(DamageType.class, "generic") : t; }
    /** What struck, like an arrow, if it was not whoever is behind it. */
    private static Entity direct(E e) { return e.list.size() >= 2 ? Beings.of(UUID.fromString(e.list.get(0)), e.list.get(1), "") : e.by == null ? null : e.by.entity(); }
    /** What does it, when it is no creature. */
    private static final Map<EntityDamageEvent.DamageCause, Set<Material>> WITH = Map.of(EntityDamageEvent.DamageCause.CONTACT, Set.of(Material.CACTUS, Material.SWEET_BERRY_BUSH, Material.POINTED_DRIPSTONE), EntityDamageEvent.DamageCause.LAVA, Set.of(Material.LAVA, Material.LAVA_CAULDRON), EntityDamageEvent.DamageCause.HOT_FLOOR, Set.of(Material.MAGMA_BLOCK),
        EntityDamageEvent.DamageCause.CAMPFIRE, Set.of(Material.CAMPFIRE, Material.SOUL_CAMPFIRE), EntityDamageEvent.DamageCause.FIRE, Set.of(Material.FIRE, Material.SOUL_FIRE), EntityDamageEvent.DamageCause.VOID, Set.of(), EntityDamageEvent.DamageCause.BLOCK_EXPLOSION, Set.of());
    private static EntityDamageEvent touched(Entity t, EntityDamageEvent.DamageCause c, DamageSource src, double n) {
        var b = t.getBoundingBox().expand(0.1); var w = t.getWorld(); Block by = null; var of = WITH.get(c);
        if (!of.isEmpty()) for (int x = (int) Math.floor(b.getMinX()); by == null && x <= b.getMaxX(); x++) for (int y = (int) Math.floor(b.getMinY()); by == null && y <= b.getMaxY(); y++) for (int z = (int) Math.floor(b.getMinZ()); by == null && z <= b.getMaxZ(); z++) { var i = w.getBlockAt(x, y, z); if (of.contains(i.getType())) by = i; }
        return by == null && !of.isEmpty() ? new EntityDamageEvent(t, c, src, n) : new EntityDamageByBlockEvent(by, by == null ? null : by.getState(), t, c, src, n);
    }
    /** Doors, beds and tall flowers are more than one block. */
    private static BlockPlaceEvent placed(Block b, BlockState old, Block on, ItemStack i, Player p, State now, EquipmentSlot h) {
        var d = Blocks.data(now); boolean can = true; if (on(BlockCanBuildEvent.class)) { var x = new BlockCanBuildEvent(old.getBlock(), p, d, true, h); fire(x); can = x.isBuildable(); }
        var more = d instanceof org.bukkit.block.data.type.Bed q ? b.getRelative(q.getFacing()) : d instanceof org.bukkit.block.data.type.Door || d instanceof org.bukkit.block.data.type.PitcherCrop || d instanceof org.bukkit.block.data.Bisected && (Set.of(Material.SUNFLOWER, Material.LILAC, Material.ROSE_BUSH, Material.PEONY, Material.PITCHER_PLANT, Material.TALL_GRASS, Material.LARGE_FERN, Material.TALL_SEAGRASS, Material.SMALL_DRIPLEAF).contains(d.getMaterial())) ? b.getRelative(BlockFace.UP) : null;
        return more == null ? new BlockPlaceEvent(b, old, on, i, p, can, h) : new BlockMultiPlaceEvent(new ArrayList<>(List.of(old, more.getState())), on, i, p, can, h);
    }
    private static boolean hurt(E e) {
        var t = e.target.entity(); var by = e.by == null ? null : e.by.entity(); var with = direct(e); var n = e.text.replace("minecraft:", ""); var c = harm(n, by != null || with != null); var src = Source.of(type(n), by, with, null);
        if (Light.deep != null && Light.deep.cares("hurt")) { double d = Light.deep.hurt(t, src, e.number); if (d < 0) return false; e.number = d; } if (!on(EntityDamageEvent.class)) return true;
        var x = with != null ? new EntityDamageByEntityEvent(with, t, c, src, e.number) : on(EntityDamageByBlockEvent.class) && WITH.containsKey(c) ? touched(t, c, src, e.number) : new EntityDamageEvent(t, c, src, e.number); if (!may(x)) return false; e.number = Math.max(0, x.getDamage()); t.setLastDamageCause(x); return true;
    }
    private static boolean dying(E e) {
        var t = (LivingEntity) e.target.entity(); var by = e.by == null ? null : e.by.entity(); var src = Source.of(type(e.screen.replace("minecraft:", "")), by, direct(e), null); var u = new Light.Unpack(e.data); var all = u.list(() -> u.maybe(u::item)); var drops = new ArrayList<ItemStack>(); for (var i : all) if (i != null) drops.add(i); var before = new ArrayList<ItemStack>(); drops.forEach(i -> before.add(i.clone()));
        EntityDeathEvent x; var flags = new ArrayList<String>();
        if (t instanceof Player p) {
            var old = text(e.text); boolean keeps = e.list.contains("keep"); var d = new PlayerDeathEvent(p, src, drops, (int) e.number, 0, 0, 0, old, true); d.setKeepInventory(keeps); d.setKeepLevel(keeps); x = d; fire(d); if (!Objects.equals(old, d.deathMessage())) e.text = shown(d.deathMessage());
            if (d.getKeepInventory()) flags.add("keep items"); if (d.getKeepLevel()) flags.add("keep level"); if (!d.getItemsToKeep().isEmpty()) d.getItemsToKeep().forEach(i -> Tasks.keeps.computeIfAbsent(p.getUniqueId(), k -> new ArrayList<>()).add(i));
        } else { x = new EntityDeathEvent(t, src, drops, (int) e.number); fire(x); }
        // Whoever cancels it lets them live.
        if (x.isCancelled()) { t.setHealth(Math.max(1, x.getReviveHealth())); return false; }
        if (!x.getDrops().equals(before)) { flags.add("other drops"); var l = new ArrayList<ItemStack>(x.getDrops()); e.data = new Light.Pack().list(l, Light.Pack::item).all(); }
        e.number = Math.max(0, x.getDroppedExp()); e.list = flags; return true;
    }

    // ---- screens ----
    static boolean open(InventoryView v) { return !on(InventoryOpenEvent.class) || may(new InventoryOpenEvent(v)); }
    private static Recipe crafted(InventoryView i, Thing here) { var l = i.getTopInventory().getContents(); return Cook.by(Arrays.copyOfRange(l, 1, l.length)) instanceof CraftingRecipe r ? r : new ShapelessRecipe(here.getType().getKey(), here.clone()); }
    private static boolean click(E e) {
        var s = e.some(); var v = Bags.view(s, e.screen, e.list); if (s.view == null && v.top instanceof Bags.Own) s.view = v; var i = v.show(); int raw = e.number < 0 ? InventoryView.OUTSIDE : (int) e.number; var here = e.item; var p = (Player) s.self;
        var how = switch (e.text) { case "left" -> ClickType.LEFT; case "right" -> ClickType.RIGHT; case "shift left" -> ClickType.SHIFT_LEFT; case "shift right" -> ClickType.SHIFT_RIGHT; case "middle" -> ClickType.MIDDLE; case "drop" -> ClickType.DROP; case "drop all" -> ClickType.CONTROL_DROP; case "double" -> ClickType.DOUBLE_CLICK; case "key f" -> ClickType.SWAP_OFFHAND; case "drag" -> ClickType.UNKNOWN; default -> e.text.startsWith("key ") ? ClickType.NUMBER_KEY : ClickType.UNKNOWN; };
        if (e.text.equals("drag")) { var c = p.getItemOnCursor(); return may(new InventoryDragEvent(i, null, c.isEmpty() ? new Thing(Material.STONE, 1, new Tag()) : c, false, raw < 0 ? Map.of() : Map.of(raw, c.isEmpty() ? new Thing(Material.STONE, 1, new Tag()) : c.asOne()))); }
        int key = how == ClickType.NUMBER_KEY ? e.text.charAt(4) - '1' : -1; boolean full = here != null && !here.isEmpty(); InventoryAction a;
        if (raw == InventoryView.OUTSIDE) a = how == ClickType.RIGHT ? InventoryAction.DROP_ONE_CURSOR : InventoryAction.DROP_ALL_CURSOR;
        else switch (how) {
            case LEFT, RIGHT -> { var c = p.getItemOnCursor(); boolean has = !c.isEmpty(), left = how == ClickType.LEFT; a = !has && !full ? InventoryAction.NOTHING : !has ? left ? InventoryAction.PICKUP_ALL : InventoryAction.PICKUP_HALF : !full ? left ? InventoryAction.PLACE_ALL : InventoryAction.PLACE_ONE : c.isSimilar(here) ? here.getAmount() >= here.getMaxStackSize() ? InventoryAction.NOTHING : left ? here.getAmount() + c.getAmount() <= here.getMaxStackSize() ? InventoryAction.PLACE_ALL : InventoryAction.PLACE_SOME : InventoryAction.PLACE_ONE : InventoryAction.SWAP_WITH_CURSOR; }
            case SHIFT_LEFT, SHIFT_RIGHT -> a = full ? InventoryAction.MOVE_TO_OTHER_INVENTORY : InventoryAction.NOTHING; case NUMBER_KEY, SWAP_OFFHAND -> a = InventoryAction.HOTBAR_SWAP; case MIDDLE -> a = full ? InventoryAction.CLONE_STACK : InventoryAction.NOTHING; case DROP -> a = full ? InventoryAction.DROP_ONE_SLOT : InventoryAction.NOTHING; case CONTROL_DROP -> a = full ? InventoryAction.DROP_ALL_SLOT : InventoryAction.NOTHING; case DOUBLE_CLICK -> a = InventoryAction.COLLECT_TO_CURSOR; default -> a = InventoryAction.UNKNOWN;
        }
        var t = i.getSlotType(raw); boolean craft = raw == 0 && full && (v.top.type() == InventoryType.CRAFTING || v.top.type() == InventoryType.WORKBENCH);
        InventoryClickEvent x = craft ? new CraftItemEvent(crafted(i, here), i, t, raw, how, a, key) : raw == 3 && full && v.top.type() == InventoryType.SMITHING ? new SmithItemEvent(i, t, raw, how, a, key) : raw == 2 && full && v.top.type() == InventoryType.CARTOGRAPHY ? new io.papermc.paper.event.player.CartographyItemEvent(i, t, raw, how, a, key) : new InventoryClickEvent(i, t, raw, how, a, key); x.setCancelled(false); return may(x);
    }
    private static PlayerTeleportEvent.TeleportCause cause(String s) { return switch (s) { case "command" -> PlayerTeleportEvent.TeleportCause.COMMAND; case "pearl", "ender pearl" -> PlayerTeleportEvent.TeleportCause.ENDER_PEARL; case "nether portal", "portal" -> PlayerTeleportEvent.TeleportCause.NETHER_PORTAL; case "end portal" -> PlayerTeleportEvent.TeleportCause.END_PORTAL; case "gateway", "end gateway" -> PlayerTeleportEvent.TeleportCause.END_GATEWAY; case "chorus", "chorus fruit" -> PlayerTeleportEvent.TeleportCause.CONSUMABLE_EFFECT; case "plugin" -> PlayerTeleportEvent.TeleportCause.PLUGIN; case "spectate" -> PlayerTeleportEvent.TeleportCause.SPECTATE; default -> PlayerTeleportEvent.TeleportCause.UNKNOWN; }; }
}
