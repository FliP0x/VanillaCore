package light;

import net.minecraft.core.BlockPos;
import net.minecraft.network.protocol.Packet;
import net.minecraft.server.level.*;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.level.*;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.chunk.status.ChunkStatus;

/** The places of a world that are there. */
public class DeepChunks extends ServerChunkCache {
    DeepLevel l; ThreadedLevelLightEngine light; @Override public ThreadedLevelLightEngine getLightEngine() { return light; } private DeepChunks() { super(null, null, null, null, null, null, 0, 0, false, null, null); }
    @Override public ChunkAccess getChunk(int x, int z, ChunkStatus s, boolean make) { return l.getChunk(x, z, s, make); } @Override public LevelChunk getChunkNow(int x, int z) { return l.getChunkIfLoaded(x, z); } @Override public boolean hasChunk(int x, int z) { return l.there(x, z); } @Override public boolean isChunkLoaded(int x, int z) { return l.there(x, z); } @Override public LevelChunk getChunkAtIfCachedImmediately(int x, int z) { return l.getChunkIfLoaded(x, z); } @Override public LevelChunk getChunkAtIfLoadedImmediately(int x, int z) { return l.getChunkIfLoaded(x, z); } @Override public ChunkAccess getChunkAtImmediately(int x, int z) { return l.getChunkIfLoaded(x, z); }
    @Override public LightChunk getChunkForLighting(int x, int z) { return l.getChunkIfLoaded(x, z); } @Override public Level getLevel() { return l; } @Override public void blockChanged(BlockPos p) { } @Override public int getLoadedChunksCount() { return l.w.getChunkCount(); } @Override public boolean isPositionTicking(long k) { return true; }
    /** Whoever can see it. */
    @Override public void sendToTrackingPlayersFiltered(Entity e, Packet<? super net.minecraft.network.protocol.game.ClientGamePacketListener> k, java.util.function.Predicate<ServerPlayer> f) { if (Deep.quiet()) return; double far = Math.pow(16 * Math.max(2, l.w.getViewDistance()), 2); for (var p : l.players()) if (p != e && p.distanceToSqr(e) < far && f.test(p)) p.connection.send(k); }
    @Override public void sendToTrackingPlayers(Entity e, Packet<? super net.minecraft.network.protocol.game.ClientGamePacketListener> k) { sendToTrackingPlayersFiltered(e, k, p -> true); } @Override public void sendToTrackingPlayersAndSelf(Entity e, Packet<? super net.minecraft.network.protocol.game.ClientGamePacketListener> k) { sendToTrackingPlayers(e, k); if (e instanceof ServerPlayer p && !Deep.quiet()) p.connection.send(k); }
    /** Nobody is followed here, but plugins look. */
    void ready() { var m = Deep.blank(ChunkMap.class); Deep.set(m, "entityMap", new it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap<>()); Deep.set(m, "level", l); Deep.set(m, "worldGenContext", new net.minecraft.world.level.chunk.status.WorldGenContext(l, generator(), null, null, Runnable::run, p -> { })); Deep.set(this, "chunkMap", m); }
    /** Voxspire makes the land itself, and this is how Mojang describes what it does. */
    private net.minecraft.world.level.chunk.ChunkGenerator generator() {
        try { return Deep.all.lookupOrThrow(net.minecraft.core.registries.Registries.WORLD_PRESET).getOrThrow(net.minecraft.world.level.levelgen.presets.WorldPresets.NORMAL).value().createWorldDimensions().dimensions().get(l.getTypeKey()).generator(); } catch (RuntimeException e) { Light.log.log(java.util.logging.Level.WARNING, "there is no description of how the land of " + l + " is made", e); return null; }
    }
    @Override public String toString() { return "chunks of " + l; }
}
