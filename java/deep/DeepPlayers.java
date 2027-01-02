package light;

import java.util.*;
import net.minecraft.network.protocol.Packet;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.dedicated.*;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.level.Level;

/** Everybody who is here. */
public class DeepPlayers extends DedicatedPlayerList {
    private DeepPlayers() { super(null, null, null); }
    void init() {
        Deep.set(this, "cserver", org.bukkit.Bukkit.getServer()); Deep.set(this, "server", Deep.server); Deep.set(this, "registries", Deep.layers);
        Deep.set(this, "players", new AbstractList<ServerPlayer>() { @Override public ServerPlayer get(int i) { return all().get(i); } @Override public int size() { return People.here.size(); } });
        Deep.set(this, "playersByUUID", new AbstractMap<UUID, ServerPlayer>() { @Override public ServerPlayer get(Object k) { return k instanceof UUID u ? getPlayer(u) : null; } @Override public boolean containsKey(Object k) { return People.here.contains(k); } @Override public Set<Entry<UUID, ServerPlayer>> entrySet() { var s = new LinkedHashSet<Entry<UUID, ServerPlayer>>(); all().forEach(p -> s.add(Map.entry(p.getUUID(), p))); return s; } });
    }
    /** Voxspire tells players about recipes itself. */
    @Override public void reloadResources() { DeepCook.look(); org.bukkit.Bukkit.updateRecipes(); reloadTagData(); }
    static List<ServerPlayer> all() { return People.online().stream().map(p -> (ServerPlayer) Deep.entity(p)).toList(); }
    @Override public ServerPlayer getPlayer(UUID u) { return People.here.contains(u) ? (ServerPlayer) Deep.entity(People.all.get(u)) : null; }
    @Override public ServerPlayer getPlayerByName(String n) { for (var p : People.online()) if (p.getName().equalsIgnoreCase(n)) return (ServerPlayer) Deep.entity(p); return null; }
    @Override public List<ServerPlayer> getPlayers() { return all(); } @Override public int getPlayerCount() { return People.here.size(); } @Override public int getMaxPlayers() { return Deep.server.getMaxPlayers(); } @Override public int getViewDistance() { return Deep.server.viewDistance(); } @Override public int getSimulationDistance() { return getViewDistance(); }
    @Override public void broadcastAll(Packet<?> p) { all().forEach(x -> x.connection.send(p)); } @Override public void broadcastAll(Packet<?> p, ResourceKey<Level> k) { all().forEach(x -> { if (x.level().dimension() == k) x.connection.send(p); }); }
    @Override public boolean isOp(net.minecraft.server.players.NameAndId n) { return Us.ops().contains(n.id()); } @Override public DedicatedServer getServer() { return Deep.server; }
    @Override public net.minecraft.server.PlayerAdvancements getPlayerAdvancements(ServerPlayer p) { return Deep.blank(Deeds.class); }
    /** Voxspire knows itself what somebody has achieved. */
    static class Deeds extends net.minecraft.server.PlayerAdvancements { private Deeds() { super(null, null, null, null, null); } @Override public <T extends net.minecraft.advancements.CriterionTriggerInstance> Map<TriggerInstanceKey, T> getTriggerMapForType(net.minecraft.advancements.triggers.CriterionTrigger<T> t) { return null; } @Override public void save() { } @Override public void flushDirty(ServerPlayer p, boolean b) { } }
    @Override public net.minecraft.stats.ServerStatsCounter getPlayerStats(ServerPlayer p) { return null; }
}
