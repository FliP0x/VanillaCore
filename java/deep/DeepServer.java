package light;

import java.util.*;
import net.minecraft.core.*;
import net.minecraft.network.protocol.Packet;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.*;
import net.minecraft.server.dedicated.*;
import net.minecraft.server.level.*;
import net.minecraft.world.level.Level;
import org.bukkit.craftbukkit.CraftServer;

/** What stands for the server. None of it was ever started. */
@SuppressWarnings({"unchecked", "rawtypes"})
public class DeepServer extends DedicatedServer {
    private DeepServer() { super(null, null, null, null, null, null, null, null, null, null, null, null); }
    DeepPlayers people; Us us; Map<ResourceKey<Level>, ServerLevel> worlds; GameRulesOf rules; record GameRulesOf(net.minecraft.world.level.gamerules.GameRules r) { }
    static DeepServer make(CraftServer c) {
        var s = Deep.blank(DeepServer.class); s.us = Light.body(c, Us.class); Deep.set(MinecraftServer.class, "SERVER", s); s.server = c; Deep.server = s; Deep.set(s, "registries", Deep.layers); s.worlds = new LinkedHashMap<>();
        Deep.set(c, "console", s); s.people = Deep.blank(DeepPlayers.class); s.people.init(); Deep.set(c, "playerList", s.people); Deep.set(s, "playerList", s.people); Deep.set(s, "serverThread", Light.main); Deep.set(s, "random", net.minecraft.util.RandomSource.create());
        try { var r = Class.forName("net.minecraft.server.MinecraftServer$ReloadableResources").getDeclaredConstructors()[0]; r.setAccessible(true); Deep.set(s, "resources", r.newInstance(Deep.files, Deep.managers)); } catch (ReflectiveOperationException e) { throw new IllegalStateException(e); }
        // Some look for settings where Mojang's server has them. They are ours, in its words.
        try {
            var p = new Properties(); p.setProperty("server-port", "" + (org.bukkit.Bukkit.getPort() & 0xffff)); p.setProperty("max-players", "" + s.us.getMaxPlayers()); p.setProperty("online-mode", "" + s.us.getOnlineMode()); p.setProperty("view-distance", "" + s.us.getViewDistance()); p.setProperty("network-compression-threshold", "256"); p.setProperty("level-name", "world"); p.setProperty("motd", "Voxspire");
            var o = Deep.blank(net.minecraft.server.dedicated.DedicatedServerSettings.class); Deep.set(o, "source", new java.io.File(Us.folder, "server.properties").toPath()); Deep.set(o, "properties", new net.minecraft.server.dedicated.DedicatedServerProperties(p, new joptsimple.OptionParser() {{ allowsUnrecognizedOptions(); }}.parse())); Deep.set(s, "settings", o);
        } catch (RuntimeException e) { Light.log.log(java.util.logging.Level.WARNING, "the settings in Mojang's words are not here", e); }
        Deep.set(s, "scoreboard", new ServerScoreboard(s));
        Deep.set(s, "tickRateManager", new ServerTickRateManager(s)); Deep.set(s, "packRepository", Deep.packs);
        s.rules = new GameRulesOf(new net.minecraft.world.level.gamerules.GameRules(net.minecraft.world.flag.FeatureFlags.VANILLA_SET));
        try { var g = io.papermc.paper.configuration.GlobalConfiguration.class.getDeclaredConstructor().newInstance(); var f = io.papermc.paper.configuration.GlobalConfiguration.class.getDeclaredMethod("set", io.papermc.paper.configuration.GlobalConfiguration.class); f.setAccessible(true); Deep.settings(g); var hide = g.anticheat.obfuscation.items; hide.binding = new io.papermc.paper.util.sanitizer.ItemObfuscationBinding(hide, Deep.all); f.invoke(null, g); } catch (Exception e) { Light.log.log(java.util.logging.Level.WARNING, "Paper's settings are not here", e); }
        Deep.set(org.spigotmc.WatchdogThread.class, "instance", Deep.blank(org.spigotmc.WatchdogThread.class));
        for (var l : Deep.levels()) s.worlds.put(l.dimension(), l); DeepWire.start(s); s.store(); return s;
    }
    /** What Mojang's classes would keep with the world, if a plugin has something of that kind. Our own files have others names. */
    private void store() {
        var source = net.minecraft.world.level.storage.LevelStorageSource.createDefault(Us.folder.toPath()); var a = Deep.blank(net.minecraft.world.level.storage.LevelStorageSource.LevelStorageAccess.class); var dir = new java.io.File(Us.folder, "world").toPath();
        Deep.set(a, "this$0", source); Deep.set(a, "levelId", "world"); Deep.set(a, "resources", new HashMap<>()); Deep.set(a, "levelDirectory", new net.minecraft.world.level.storage.LevelStorageSource.LevelDirectory(dir)); storageSource = a;
        var fix = net.minecraft.util.datafix.DataFixers.getDataFixer(); Deep.set(this, "savedDataStorage", kept("server")); Deep.set(this, "connection", DeepWire.shown); Deep.set(this, "packetProcessor", new net.minecraft.network.PacketProcessor(Light.main) { @Override public <T extends net.minecraft.network.PacketListener & net.minecraft.network.PacketProcessor.Handler> void scheduleIfPossible(T l, Packet<? super T> p) { super.scheduleIfPossible(l, p); Tasks.soon(this::processQueuedPackets); } });
        var t = new java.util.Timer("plugin data", true); t.schedule(new java.util.TimerTask() { @Override public void run() { Tasks.soon(() -> { keep(false); Deep.clicks(); }); } }, 60_000, 60_000);
        // Those who play are kept by Voxspire. All others are what their file says, until they come back.
        playerDataStorage = new net.minecraft.world.level.storage.PlayerDataStorage(a, fix) { @Override public void save(net.minecraft.world.entity.player.Player p) { if (!(p instanceof DeepPlayer) && !p.level().isClientSide() && !People.here.contains(p.getUUID())) super.save(p); } }; Deep.set(people, "playerIo", playerDataStorage);
    }
    private static final List<net.minecraft.world.level.storage.SavedDataStorage> kept = new ArrayList<>();
    static net.minecraft.world.level.storage.SavedDataStorage kept(String n) { var s = new net.minecraft.world.level.storage.SavedDataStorage(new java.io.File(Us.folder, "world/plugin-data/" + n).toPath(), net.minecraft.util.datafix.DataFixers.getDataFixer(), Deep.all); kept.add(s); return s; }
    void keep(boolean last) { for (var s : kept) try { if (last) s.saveAndJoin(); else s.scheduleSave(); } catch (RuntimeException e) { Light.log.log(java.util.logging.Level.SEVERE, "what plugins keep with the world could not be saved", e); } }
    @Override public RegistryAccess.Frozen registryAccess() { return Deep.all; } @Override public LayeredRegistryAccess<RegistryLayer> registries() { return Deep.layers; }
    @Override public ServerLevel overworld() { return worlds.get(Level.OVERWORLD); } @Override public ServerLevel getLevel(ResourceKey<Level> k) { return worlds.get(k); } @Override public Set<ResourceKey<Level>> levelKeys() { return worlds.keySet(); } @Override public Iterable<ServerLevel> getAllLevels() { return worlds.values(); }
    @Override public DedicatedPlayerList getPlayerList() { return people; } @Override public boolean isSameThread() { return Thread.currentThread() == Light.main; } @Override public Thread getRunningThread() { return Light.main; }
    @Override public ReloadableServerRegistries.Holder reloadableRegistries() { return Deep.managers.fullRegistries(); } @Override public net.minecraft.world.item.crafting.RecipeManager getRecipeManager() { return Deep.managers.getRecipeManager(); } @Override public ServerAdvancementManager getAdvancements() { return Deep.managers.getAdvancements(); } @Override public net.minecraft.commands.Commands getCommands() { return Deep.managers.getCommands(); } @Override public ServerFunctionManager getFunctions() { return null; }
    @Override public net.minecraft.world.level.GameType getForcedGameType() { return null; } @Override public net.minecraft.world.level.GameType getDefaultGameType() { return net.minecraft.world.level.GameType.valueOf(us.getDefaultGameMode().name()); }
    @Override public net.minecraft.server.permissions.LevelBasedPermissionSet getProfilePermissions(net.minecraft.server.players.NameAndId n) { return Us.ops().contains(n.id()) ? net.minecraft.server.permissions.LevelBasedPermissionSet.OWNER : net.minecraft.server.permissions.LevelBasedPermissionSet.ALL; }
    @Override public boolean isDedicatedServer() { return true; } @Override public int getTickCount() { return Tasks.tick(); } @Override public boolean isRunning() { return !Plugins.stopping; } @Override public boolean isStopped() { return false; } @Override public boolean isReady() { return true; }
    @Override public int viewDistance() { return us.getViewDistance(); } @Override public int simulationDistance() { return us.getViewDistance(); } @Override public int getMaxPlayers() { return us.getMaxPlayers(); } @Override public int getServerPort() { return us.getPort(); } @Override public String getServerIp() { return ""; } @Override public boolean usesAuthentication() { return us.getOnlineMode(); } @Override public boolean allowFlight() { return true; } @Override public int getCompressionThreshold() { return 256; } @Override public int getPlayerCount() { return People.here.size(); }
    @Override public net.minecraft.world.level.gamerules.GameRules getGameRules() { return rules.r; } @Override public String getMotd() { return ""; } @Override public String getServerModName() { return "Paper"; } @Override public boolean enforceSecureProfile() { return false; } @Override public boolean isUnderSpawnProtection(ServerLevel l, BlockPos p, net.minecraft.world.entity.player.Player w) { return false; }
    @Override public void execute(Runnable r) { if (isSameThread()) r.run(); else Tasks.soon(r); } @Override public void executeIfPossible(Runnable r) { execute(r); } @Override public void executeBlocking(Runnable r) { execute(r); }
    @Override public net.minecraft.server.network.ServerConnectionListener getConnection() { return DeepWire.shown; }
    @Override public String toString() { return "the server"; }
}
