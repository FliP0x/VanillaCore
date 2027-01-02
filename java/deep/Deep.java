package light;

import com.mojang.serialization.DynamicOps;
import io.netty.buffer.Unpooled;
import io.papermc.paper.registry.*;
import java.io.*;
import java.lang.reflect.*;
import java.util.*;
import java.util.concurrent.*;
import net.minecraft.SharedConstants;
import net.minecraft.commands.Commands;
import net.minecraft.core.*;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.*;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.protocol.*;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.*;
import net.minecraft.server.packs.repository.*;
import net.minecraft.server.permissions.LevelBasedPermissionSet;
import net.minecraft.util.*;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.WorldDataConfiguration;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.storage.*;
import org.bukkit.block.data.BlockData;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.craftbukkit.inventory.CraftItemStack;

/**
 * Mojang's and Paper's own classes, for plugins that use them. Items, blocks, lists and packets are theirs entirely. The server, its
 * worlds and who is in them only look like theirs: they have no life here and ask Voxspire.
 */
@SuppressWarnings({"unchecked", "rawtypes", "deprecation"})
public final class Deep implements Light.Depth {
    static ReloadableServerResources managers; static net.minecraft.server.packs.resources.CloseableResourceManager files; static LayeredRegistryAccess<RegistryLayer> layers; static RegistryAccess.Frozen all; static PackRepository packs;
    static DynamicOps<net.minecraft.nbt.Tag> ops; static DeepServer server;

    public Deep() throws Exception {
        long t = System.nanoTime(); var out = System.out; var err = System.err;
        SharedConstants.tryDetectVersion(); Bootstrap.bootStrap(); System.setOut(out); System.setErr(err);
        packs = ServerPacksSource.createVanillaTrustedRepository();
        var config = new WorldLoader.InitConfig(new WorldLoader.PackConfig(packs, WorldDataConfiguration.DEFAULT, false, true), Commands.CommandSelection.DEDICATED, LevelBasedPermissionSet.GAMEMASTER);
        Util.<Object>blockUntilDone(does -> WorldLoader.load(config, c -> new WorldLoader.DataLoadOutput<>(Unit.INSTANCE, c.datapackDimensions()),
            (resources, m, r, cookie) -> { managers = m; set(m.getRecipeManager(), "enabledFlags", net.minecraft.world.flag.FeatureFlags.VANILLA_SET); layers = r; files = resources; return m; }, Util.backgroundExecutor(), does)).get();
        DeepCook.look(); all = layers.compositeAccess(); ops = all.createSerializationContext(NbtOps.INSTANCE); if (CraftRegistry.getMinecraftRegistry() == null) CraftRegistry.setMinecraftRegistry(all);
        Light.log.info(String.format("Mojang's own classes are here, for plugins that use them (%.1f s)", (System.nanoTime() - t) / 1e9));
    }
    private static boolean asked;
    public void ready(org.bukkit.Server s) {
        server = DeepServer.make((org.bukkit.craftbukkit.CraftServer) s); 
    }

    static Deep it() { return (Deep) Light.deep; }
    static <T> T get(Object o, String n) { for (Class<?> c = o.getClass(); c != null; c = c.getSuperclass()) try { var f = c.getDeclaredField(n); f.setAccessible(true); return (T) f.get(o); } catch (NoSuchFieldException e) { } catch (IllegalAccessException e) { throw new IllegalStateException(e); } throw new IllegalStateException(n); }
    /** Files away what plugins gave to be called back on a click, and drops what is over. Paper does it every tick; before a click and now and then is enough. */
    static void clicks() { int n = Tasks.tick(); io.papermc.paper.adventure.providers.ClickCallbackProviderImpl.ADVENTURE_CLICK_MANAGER.handleQueue(n); io.papermc.paper.adventure.providers.ClickCallbackProviderImpl.DIALOG_CLICK_MANAGER.handleQueue(n); }
    public boolean clicked(People.Someone p, String what, byte[] with) {
        var b = io.netty.buffer.Unpooled.buffer(); var w = new net.minecraft.network.FriendlyByteBuf(b); w.writeUtf(what); w.writeBytes(with);
        var k = net.minecraft.network.protocol.common.ServerboundCustomClickActionPacket.STREAM_CODEC.decode(b); clicks(); ((DeepPlayer) entity(p)).connection.handleCustomClickAction(k); return true;
    }
    /** What is behind the connection of somebody who is not in the world yet, or is. */
    public void connect(Object c, UUID id, String n, java.net.InetSocketAddress from) {
        var p = DeepWire.of(id); net.minecraft.network.Connection line = p != null ? p.line : null; if (line == null) { line = blank(DeepPlayer.Line.class); line.address = from; set(line, "receiving", net.minecraft.network.protocol.PacketFlow.SERVERBOUND); } set(c, "connection", line);
        if (c instanceof io.papermc.paper.connection.PaperPlayerConfigurationConnection) {
            var l = blank(net.minecraft.server.network.ServerConfigurationPacketListenerImpl.class); set(l, "server", server); set(l, "cserver", org.bukkit.Bukkit.getServer()); set(l, "connection", line); set(l, "gameProfile", new com.mojang.authlib.GameProfile(id, n)); set(l, "configurationTasks", new java.util.concurrent.ConcurrentLinkedQueue<>());
            set(l, "clientInformation", net.minecraft.server.level.ClientInformation.createDefault()); set(l, "packCallbacks", new HashMap<>()); set(l, "pluginMessagerChannels", ConcurrentHashMap.newKeySet()); set(l, "paperConnection", c); set(c, "packetListener", l);
        }
    }
    public void end() { server.keep(true); }
    public void other(People.Someone p) { var s = seen.get(p.id); if (s != null && s.e != null) entity(p); }
    public void back(Object who) { DeepBack.of(who); } public void back() { DeepBack.end(); }
    public org.bukkit.inventory.InventoryView view(People.Someone p) { return DeepMenus.view(p); } public boolean close(People.Someone p, org.bukkit.event.inventory.InventoryCloseEvent.Reason r) { return DeepMenus.close(p, r); } public boolean cares(String what) { return DeepOwn.cares(what); } public double hurt(org.bukkit.entity.Entity t, org.bukkit.damage.DamageSource s, double n) { return DeepOwn.hurt(t, s, n); } public boolean touched(org.bukkit.entity.Player p, org.bukkit.entity.Entity t, boolean off) { return DeepOwn.touched(p, t, off); } public boolean spared(org.bukkit.entity.Player p, org.bukkit.entity.Entity t) { return DeepOwn.spared(p, t); }
    public void left(People.Someone p) { DeepMenus.left(p); }
    /** The way Paper opens what plugins made themselves. */
    public org.bukkit.inventory.InventoryView open(People.Someone p, Object what) {
        var by = what instanceof org.bukkit.inventory.InventoryView ? org.bukkit.inventory.InventoryView.class : org.bukkit.inventory.Inventory.class; var e = (DeepPlayer) entity(p); var before = e.containerMenu;
        try { var m = org.bukkit.craftbukkit.entity.CraftHumanEntity.class.getDeclaredMethod("openInventory$paper", by); m.setAccessible(true); m.invoke(p.self, what); } catch (InvocationTargetException x) { Light.<RuntimeException>hurl(x.getCause()); } catch (ReflectiveOperationException x) { throw new IllegalStateException(x); }
        DeepMenus.look(e); return e.containerMenu == before ? null : e.containerMenu.getBukkitView();
    }

    // ---- making things without starting them ----
    private static final sun.reflect.ReflectionFactory factory = sun.reflect.ReflectionFactory.getReflectionFactory();
    static <T> T blank(Class<T> c) { try { return (T) factory.newConstructorForSerialization(c, Object.class.getDeclaredConstructor()).newInstance(); } catch (ReflectiveOperationException e) { throw new IllegalStateException(e); } }
    static void set(Object o, String n, Object v) { for (Class<?> c = o instanceof Class k ? k : o.getClass(); c != null; c = c.getSuperclass()) try { var f = c.getDeclaredField(n); f.setAccessible(true); f.set(o instanceof Class ? null : o, v); return; } catch (NoSuchFieldException e) { } catch (IllegalAccessException e) { throw new IllegalStateException(e); } throw new IllegalStateException(o.getClass() + " has no " + n); }
    /** Paper's settings as they are when nobody has written any. */
    static <T> T settings(T o) {
        for (Class<?> c = o.getClass(); c != null && c != Object.class; c = c.getSuperclass()) for (var f : c.getDeclaredFields()) try {
            var t = f.getType(); if (Modifier.isStatic(f.getModifiers()) || t.isEnum() || Modifier.isAbstract(t.getModifiers()) || !t.getName().startsWith("io.papermc.paper.configuration.") || t.getEnclosingClass() == null || t == c) continue;
            f.setAccessible(true); var v = f.get(o); if (v != null) continue; Object made = null;
            for (var k : t.getDeclaredConstructors()) { k.setAccessible(true); if (k.getParameterCount() == 0) made = k.newInstance(); else if (k.getParameterCount() == 1 && k.getParameterTypes()[0].isInstance(o)) made = k.newInstance(o); }
            if (made != null) { f.set(o, made); settings(made); }
        } catch (ReflectiveOperationException e) { Light.log.log(java.util.logging.Level.WARNING, "a setting of Paper is not here: " + f, e); }
        return o;
    }
    private static final Map<Class<?>, Optional<Class<?>>> mine = new ConcurrentHashMap<>();
    public Light.Real make(Class<?> what) {
        if (what.getName().startsWith("io.papermc.paper.connection.Player")) try { return (Light.Real) blank(Class.forName(what.getName().replace(".Player", ".PaperPlayer"))); } catch (ClassNotFoundException e) { return null; }
        if (what == io.papermc.paper.command.brigadier.CommandSourceStack.class) return blank(DeepSource.class);
        var c = mine.computeIfAbsent(what, w -> {
            if (w == Bags.Mine.class) return Optional.of(org.bukkit.craftbukkit.inventory.CraftInventoryPlayer.class); if (!w.getName().startsWith("org.bukkit.")) return Optional.empty(); var n = w.getSimpleName();
            if (org.bukkit.inventory.Inventory.class.isAssignableFrom(w)) try { var k = Class.forName("org.bukkit.craftbukkit.inventory.CraftInventory" + n.replace("Inventory", "")); return w.isAssignableFrom(k) && Light.Real.class.isAssignableFrom(k) ? Optional.of(k) : Optional.empty(); } catch (ClassNotFoundException e) { return Optional.empty(); }
            for (var p : w == org.bukkit.Server.class || w == org.bukkit.World.class || w == org.bukkit.Chunk.class ? List.of("") : w == org.bukkit.block.Block.class ? List.of("block.") : org.bukkit.entity.Entity.class.isAssignableFrom(w) ? List.of("entity.") : List.<String>of())
                try { var k = Class.forName("org.bukkit.craftbukkit." + p + "Craft" + n); if (!Modifier.isAbstract(k.getModifiers()) && w.isAssignableFrom(k) && Light.Real.class.isAssignableFrom(k)) return Optional.of(k); } catch (ClassNotFoundException e) { }
            return Optional.empty();
        });
        return c.isEmpty() ? null : (Light.Real) blank(c.get());
    }

    // ---- blocks ----
    private static final Map<String, BlockState> states = new ConcurrentHashMap<>(); private static final Map<BlockState, String> texts = new ConcurrentHashMap<>();
    static BlockState block(String s) { return states.computeIfAbsent(s, k -> block(State.read(k))); }
    static BlockState block(State s) {
        var b = net.minecraft.core.registries.BuiltInRegistries.BLOCK.getValue(net.minecraft.resources.Identifier.parse(s.name)); var r = b.defaultBlockState();
        for (var e : s.props.entrySet()) { var p = b.getStateDefinition().getProperty(e.getKey()); if (p != null) r = with(r, p, e.getValue()); } return r;
    }
    private static <T extends Comparable<T>> BlockState with(BlockState b, net.minecraft.world.level.block.state.properties.Property<T> p, String v) { return p.getValue(v).map(x -> b.setValue(p, x)).orElse(b); }
    static String text(BlockState b) { return texts.computeIfAbsent(b, k -> { var n = net.minecraft.core.registries.BuiltInRegistries.BLOCK.getKey(k.getBlock()).toString(); var j = new StringJoiner(",", n + "[", "]"); j.setEmptyValue(n); k.getProperties().forEach(p -> j.add(p.getName() + "=" + name(k, p))); return j.toString(); }); }
    private static <T extends Comparable<T>> String name(BlockState b, net.minecraft.world.level.block.state.properties.Property<T> p) { return p.getName(b.getValue(p)); }
    public BlockData data(State s) { return CraftBlockData.createData(s.said == null ? block(s.toString()) : block(s)); }
    public State state(BlockData d) { return State.read(text(((CraftBlockData) d).getState())); }

    // ---- items ----
    static CompoundTag nbt(Tag t) { try { return NbtIo.read(new DataInputStream(new ByteArrayInputStream(Nbt.write(t, true)))); } catch (IOException e) { throw new UncheckedIOException(e); } }
    static Tag nbt(CompoundTag t) { try { var b = new ByteArrayOutputStream(); NbtIo.write(t, new DataOutputStream(b)); return Nbt.readFile(b.toByteArray()); } catch (IOException e) { throw new UncheckedIOException(e); } }
    static ItemStack item(Thing t) { return t == null || t.isEmpty() ? ItemStack.EMPTY : ItemStack.CODEC.parse(ops, nbt(t.tag())).resultOrPartial(m -> Light.log.warning("an item is not what Mojang expects: " + m)).orElse(ItemStack.EMPTY); }
    static Thing item(ItemStack s) { if (s == null || s.isEmpty()) return new Thing(org.bukkit.Material.AIR, 0, new Tag()); int n = s.getCount(); var one = s.copyWithCount(1); var t = Thing.read(nbt((CompoundTag) ItemStack.CODEC.encodeStart(ops, one).getOrThrow())); t.amount = n; return t; }
    public org.bukkit.inventory.ItemStack theirs(Thing t) { return CraftItemStack.asBukkitMirror(item(t)); }
    public org.bukkit.inventory.ItemStack crafted(Thing t) { return DeepBack.Crafted.of(t); }
    public Thing ours(org.bukkit.inventory.ItemStack s) { return s == null ? null : item(CraftItemStack.unwrap(s)); }

    // ---- lists ----
    private static final Map<String, Optional<org.bukkit.Registry<?>>> lists = new ConcurrentHashMap<>();
    public org.bukkit.Registry<?> list(String n) {
        var r = lists.get(n); if (r == null) { RegistryKey k; try { k = Names.RegistryKey(n); } catch (UnsupportedOperationException e) { k = null; } r = Optional.empty(); if (k != null) try { r = Optional.of(io.papermc.paper.registry.RegistryAccess.registryAccess().getRegistry(k)); } catch (NoSuchElementException e) { } lists.put(n, r); }
        return r.orElse(null);
    }

    // ---- who and what is alive ----
    private static final Map<String, DeepLevel> levels = new ConcurrentHashMap<>();
    public void world(org.bukkit.World w, boolean here) { var l = level(w); if (here) server.worlds.put(l.dimension(), l); else { server.worlds.remove(l.dimension()); levels.remove(l.w.ours); } }
    static DeepLevel level(Worlds w) { var l = levels.get(w.ours); if (l != null && l.w == w) return l; l = DeepLevel.make(w); levels.put(w.ours, l); return l; } static DeepLevel level(org.bukkit.World w) { return level(Light.body(w, Worlds.class)); }
    static Collection<DeepLevel> levels() { return Worlds.all.values().stream().map(Deep::level).toList(); }

    static ValueInput read(CompoundTag t) { return TagValueInput.create(ProblemReporter.DISCARDING, all, t); }
    private static final Map<UUID, Seen> seen = new ConcurrentHashMap<>();
    private static final class Seen { volatile Entity e; volatile DeepBack back; volatile int stamp = -1; final java.util.concurrent.atomic.AtomicBoolean busy = new java.util.concurrent.atomic.AtomicBoolean(); }
    /** While this thread brings somebody up to date. What Mojang's classes would tell players about it is no news to them. */
    private static final ThreadLocal<Boolean> quiet = ThreadLocal.withInitial(() -> false);

    /** What stands for somebody or something of ours. It is brought up to date when it is asked for, not in between. */
    static Entity entity(Beings.Being b) {
        if (b.draft != null) return null; if (seen.size() > 5000) seen.clear(); var s = seen.computeIfAbsent(b.id, k -> new Seen()); var had = s.e; if (had != null && (s.busy.get() || s.stamp >= Light.now())) { if (!s.busy.get() && s.back != null) s.back.lend(); return had; } if (s.back != null) s.back.now();
        // All that has to be asked comes first, so that nobody waits for somebody who waits for the server.
        if (!asked) { asked = true; Light.more("with things", new Tag()); b.stamp = -1; }
        int stamp = Light.stamp; var t = b.see(); var at = b.getLocation(); var level = level(at.getWorld()); boolean mine = s.busy.compareAndSet(false, true); if (!mine && s.e != null) return s.e;
        boolean was = quiet.get(); quiet.set(true);
        try {
            if (b instanceof People.Someone p) { if (s.e == null) { var e = DeepPlayer.make(p, level); e.voxspire = b; s.e = e; } DeepPlayer.fresh((DeepPlayer) s.e, p, level, at); s.stamp = stamp; lend(s, b); return s.e; }
            var n = nbt(t); n.putString("id", "minecraft:" + b.kind); var e = s.e;
            if (e == null) { e = EntityType.create(read(n), level, new net.minecraft.world.entity.EntitySpawnRequest(EntitySpawnReason.LOAD, false)).orElse(null); if (e == null) return null; e.voxspire = b; e.valid = true; } else if (DeepOwn.own(e)) { DeepOwn.fresh(e, t, at); s.stamp = stamp; lend(s, b); return e; } else e.load(read(n));
            if (e instanceof net.minecraft.world.entity.LivingEntity l) DeepPlayer.living(l, t);
            e.setUUID(b.id); e.setId(b.getEntityId()); e.setPos(at.getX(), at.getY(), at.getZ()); s.e = e; s.stamp = stamp; lend(s, b); return e;
        } finally { quiet.set(was); if (mine) s.busy.set(false); }
    }
    private static void lend(Seen s, Beings.Being b) { if (s.back == null || s.back.whose() != s.e) s.back = DeepBack.on(b, s.e); s.back.fresh(); s.back.lend(); }
    /** One that a plugin made itself and put into the world. It stays the same. */
    static void adopt(Entity e, Beings.Being b) { e.voxspire = b; e.setId(b.getEntityId()); var s = new Seen(); s.e = e; s.stamp = Light.stamp; seen.put(b.id, s); lend(s, b); }
    static boolean quiet() { return quiet.get(); }
    static Entity entity(org.bukkit.entity.Entity e) { var b = Light.body(e, Beings.Being.class); return b == null ? null : entity(b); }

    // ---- packets ----
    private static ProtocolInfo<ClientGamePacketListener> protocol;
    static byte[] bytes(Packet<?> p) {
        ready(); var b = Unpooled.buffer(); protocol.codec().encode(b, (Packet) p); var d = new byte[b.readableBytes()]; b.readBytes(d); return d;
    }
    static void send(People.Someone to, Packet<?> p) {
        if (p == null || quiet.get()) return;
        try { var all = new ArrayList<byte[]>(); if (p instanceof BundlePacket<?>) { ready(); protocol.bundlerInfo().unbundlePacket((Packet) p, x -> all.add(bytes((Packet<?>) x))); } else all.add(bytes(p)); all.forEach(to::put); }
        catch (io.netty.handler.codec.EncoderException e) { Light.log.log(java.util.logging.Level.WARNING, "a plugin sends something that cannot be sent: " + p, e); throw e; }
    }
    @Override public com.mojang.brigadier.CommandDispatcher<io.papermc.paper.command.brigadier.CommandSourceStack> mirror(com.mojang.brigadier.CommandDispatcher<io.papermc.paper.command.brigadier.CommandSourceStack> d) { return new com.mojang.brigadier.CommandDispatcher<>(new DeepRoot(d)); }
    static ProtocolInfo<ClientGamePacketListener> protocol() { ready(); return protocol; }
    private static void ready() { if (protocol == null) protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(all)); }
}
