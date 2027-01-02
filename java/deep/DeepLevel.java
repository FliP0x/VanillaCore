package light;

import java.util.*;
import java.util.function.Predicate;
import net.minecraft.core.*;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.resources.*;
import net.minecraft.server.level.*;
import net.minecraft.util.*;
import net.minecraft.world.entity.*;
import net.minecraft.world.*;
import net.minecraft.world.level.*;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.dimension.*;
import net.minecraft.world.level.entity.*;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.material.FluidState;
import net.minecraft.world.phys.AABB;
import org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason;

/** One of our worlds, as Mojang's classes see it. */
@SuppressWarnings({"unchecked", "rawtypes", "deprecation"})
public class DeepLevel extends ServerLevel {
    Worlds w; DeepChunks chunks; net.minecraft.server.MinecraftServer home;
    private DeepLevel() { super(null, null, null, null, null, null, null, false, null, null, null, null, null, null); }

    /** Paper's own way to those in a world. */
    public static final class Found extends ca.spottedleaf.moonrise.patches.chunk_system.level.entity.EntityLookup {
        private DeepLevel l; private Found() { super(null, null); }
        @Override public Entity get(int i) { return l.getEntity(i); } @Override public Entity get(UUID u) { return l.getEntity(u); } @Override public boolean hasEntity(int i) { return get(i) != null; } @Override public boolean hasEntity(UUID u) { return get(u) != null; }
        @Override public Iterable<Entity> getAll() { return l.found(null); } @Override public Iterable<Entity> getAllMapped() { return l.found(null); } @Override public int getEntityCount() { return l.found(null).size(); } @Override public Entity[] getAllCopy() { return l.found(null).toArray(Entity[]::new); }
        @Override public <U extends Entity> void get(EntityTypeTest<Entity, U> t, AbortableIterationConsumer<U> c) { for (var e : l.found(null)) { var x = t.tryCast(e); if (x != null && c.accept(x).shouldAbort()) return; } }
        @Override public void get(AABB b, java.util.function.Consumer<Entity> c) { l.found(b).stream().filter(e -> e.getBoundingBox().intersects(b)).forEach(c); } @Override public <U extends Entity> void get(EntityTypeTest<Entity, U> t, AABB b, AbortableIterationConsumer<U> c) { for (var e : l.found(b)) { var x = t.tryCast(e); if (x != null && e.getBoundingBox().intersects(b) && c.accept(x).shouldAbort()) return; } }
        @Override public boolean addNewEntity(Entity e) { return l.addFreshEntity(e); } @Override public boolean addNewEntity(Entity e, boolean b) { return l.addFreshEntity(e); }
        @Override protected Boolean blockTicketUpdates() { return null; } @Override protected void setBlockTicketUpdates(Boolean b) { } @Override protected void checkThread(int x, int z, String s) { } @Override protected void checkThread(Entity e, String s) { } @Override protected ca.spottedleaf.moonrise.patches.chunk_system.level.entity.ChunkEntitySlices createEntityChunk(int x, int z, boolean b) { throw new UnsupportedOperationException(); }
        @Override protected void onEmptySlices(int x, int z) { } @Override protected void entitySectionChangeCallback(Entity e, int a, int b, int c, int d, int f, int g) { } @Override protected void addEntityCallback(Entity e) { } @Override protected void removeEntityCallback(Entity e) { } @Override protected void entityStartLoaded(Entity e) { } @Override protected void entityEndLoaded(Entity e) { } @Override protected void entityStartTicking(Entity e) { } @Override protected void entityEndTicking(Entity e) { } @Override protected boolean screenEntity(Entity e, boolean a, boolean b) { return true; }
    }

    static DeepLevel make(Worlds w) {
        var l = Deep.blank(DeepLevel.class); l.w = w; l.held = some(); l.home = Deep.server; l.border = new net.minecraft.world.level.border.WorldBorder(); Deep.set(l, "waypointManager", new Ways(l)); var all = Deep.blank(Found.class); all.l = l; Deep.set(all, "world", l); Deep.set(l, "entityLookup", all); var name = Identifier.parse(w.ours); var stem = Identifier.withDefaultNamespace(switch (w.kind) { case NETHER -> "the_nether"; case THE_END -> "the_end"; default -> "overworld"; }); var type = Deep.all.lookupOrThrow(Registries.DIMENSION_TYPE).getOrThrow(ResourceKey.create(Registries.DIMENSION_TYPE, stem));
        Deep.set(l, "server", Deep.server); Deep.set(l, "dimension", ResourceKey.create(Registries.DIMENSION, name)); Deep.set(l, "typeKey", ResourceKey.create(Registries.LEVEL_STEM, stem)); Deep.set(l, "dimensionTypeRegistration", type); Deep.set(l, "registryAccess", Deep.all);
        var d = type.value(); Deep.set(l, "minY", d.minY()); Deep.set(l, "height", d.height()); Deep.set(l, "maxY", d.minY() + d.height() - 1); Deep.set(l, "minSectionY", d.minY() >> 4); Deep.set(l, "maxSectionY", (d.minY() + d.height() - 1) >> 4); Deep.set(l, "sectionsCount", d.height() >> 4);
        Deep.set(l, "random", RandomSource.create()); Deep.set(l, "soundSeedGenerator", RandomSource.create()); Deep.set(l, "damageSources", new net.minecraft.world.damagesource.DamageSources(Deep.all)); Deep.set(l, "palettedContainerFactory", PalettedContainerFactory.create(Deep.all)); Deep.set(l, "thread", Light.main);
        Deep.set(l, "world", w.self); /* Some take it out of the field. */ Deep.set(w.self, "world", l); Deep.set(w.self, "server", org.bukkit.Bukkit.getServer()); Deep.set(w.self, "environment", ((org.bukkit.World) w.self).getEnvironment()); Deep.set(w.self, "key", ((org.bukkit.World) w.self).getKey()); Deep.set(l, "bukkitName", w.name); Deep.set(l, "uuid", w.getUID()); Deep.set(l, "capturedBlockStates", new LinkedHashMap<>()); Deep.set(l, "capturedBlockEntities", new LinkedHashMap<>()); Deep.set(l, "gameRules", Deep.server.getGameRules()); Deep.set(l, "blockEntityTickers", new ArrayList<>()); Deep.set(l, "players", new ArrayList<>());
        try { var c = io.papermc.paper.configuration.WorldConfiguration.class.getDeclaredConstructor(Identifier.class); c.setAccessible(true); Deep.set(l, "paperConfig", Deep.settings(c.newInstance(name))); } catch (ReflectiveOperationException e) { Light.log.log(java.util.logging.Level.WARNING, "Paper's settings of a world are not here", e); }
        l.chunks = Deep.blank(DeepChunks.class); l.chunks.l = l; l.chunks.ready(); Deep.set(l.chunks, "level", l); Deep.set(l, "chunkSource", l.chunks); var light = Deep.blank(Light_.class); light.l = l; l.chunks.light = light; Deep.set(l.chunks, "lightEngine", light); Deep.set(l, "blockTicks", new Ticks(l, false)); Deep.set(l, "fluidTicks", new Ticks(l, true)); return l;
    }
    private net.minecraft.world.level.storage.SavedDataStorage kept; @Override public net.minecraft.world.level.storage.SavedDataStorage getDataStorage() { if (kept == null) kept = DeepServer.kept(w.ours); return kept; }
    @Override public net.minecraft.world.level.border.WorldBorder getWorldBorder() { var b = w.getWorldBorder(); var c = b.getCenter(); border.setCenter(c.getX(), c.getZ()); border.setSize(b.getSize()); return border; } private net.minecraft.world.level.border.WorldBorder border;
    /** Voxspire shows players the way to each other itself. */
    private static final class Ways extends net.minecraft.server.waypoints.ServerWaypointManager { Ways(ServerLevel l) { super(l); } @Override public void trackWaypoint(net.minecraft.world.waypoints.WaypointTransmitter w) { } @Override public void updateWaypoint(net.minecraft.world.waypoints.WaypointTransmitter w) { } @Override public void untrackWaypoint(net.minecraft.world.waypoints.WaypointTransmitter w) { } @Override public void addPlayer(ServerPlayer p) { } @Override public void updatePlayer(ServerPlayer p) { } @Override public void removePlayer(ServerPlayer p) { } @Override public void remakeConnections(net.minecraft.world.waypoints.WaypointTransmitter w) { } }
    @Override public String toString() { return "ServerLevel[" + w.name + "]"; }
    /** Those that plugins make only for the eyes of players must not be mistaken for others. */
    private static final java.util.concurrent.atomic.AtomicInteger made = new java.util.concurrent.atomic.AtomicInteger(1_500_000_000); @Override public int getNextEntityId() { return made.incrementAndGet(); }

    // blocks. What is known of them stays until something else could have changed them.
    static int known = -1, turn;
    static int turn() { if (steps != null && !harmless) Light.settle(); if (known < Light.now()) { known = Light.stamp; turn++; } return turn; }
    LinkedHashMap<Long, DeepChunk> held; private static LinkedHashMap<Long, DeepChunk> some() { return new LinkedHashMap<>(64, 0.75f, true) { @Override protected boolean removeEldestEntry(Map.Entry<Long, DeepChunk> e) { return size() > 256; } }; }
    DeepChunk chunk(int x, int z) { synchronized (held) { return held.computeIfAbsent(ChunkPos.pack(x, z), k -> new DeepChunk(this, new ChunkPos(x, z))); } }
    boolean there(int x, int z) { return w.isChunkLoaded(x, z); }
    @Override public LevelChunk getChunk(int x, int z) { return chunk(x, z); } @Override public LevelChunk getChunkAt(BlockPos p) { return chunk(p.getX() >> 4, p.getZ() >> 4); } @Override public ChunkAccess getChunk(int x, int z, ChunkStatus s, boolean make) { return make || there(x, z) ? chunk(x, z) : null; }
    @Override public LevelChunk getChunkIfLoaded(int x, int z) { return there(x, z) ? chunk(x, z) : null; } @Override public LevelChunk getChunkIfLoaded(BlockPos p) { return getChunkIfLoaded(p.getX() >> 4, p.getZ() >> 4); } @Override public ChunkAccess getChunkIfLoadedImmediately(int x, int z) { return getChunkIfLoaded(x, z); }
    @Override public LevelChunk moonrise$getFullChunkIfLoaded(int x, int z) { return getChunkIfLoaded(x, z); } @Override public ChunkAccess moonrise$getAnyChunkIfLoaded(int x, int z) { return getChunkIfLoaded(x, z); } @Override public ChunkAccess moonrise$getSpecificChunkIfLoaded(int x, int z, ChunkStatus s) { return getChunkIfLoaded(x, z); }
    @Override public boolean hasChunk(int x, int z) { return there(x, z); } @Override public boolean hasChunkAt(BlockPos p) { return there(p.getX() >> 4, p.getZ() >> 4); } @Override public boolean isLoaded(BlockPos p) { return hasChunkAt(p); } @Override public boolean isLoadedAndInBounds(BlockPos p) { return hasChunkAt(p) && !isOutsideBuildHeight(p); } @Override public boolean areEntitiesLoaded(long k) { return true; }
    @Override public BlockState getBlockState(BlockPos p) { return isOutsideBuildHeight(p) ? net.minecraft.world.level.block.Blocks.VOID_AIR.defaultBlockState() : getChunkAt(p).getBlockState(p); } @Override public BlockState getBlockStateIfLoaded(BlockPos p) { return hasChunkAt(p) ? getBlockState(p) : null; } @Override public BlockState getBlockStateIfLoadedAndInBounds(BlockPos p) { return isLoadedAndInBounds(p) ? getBlockState(p) : null; }
    @Override public FluidState getFluidState(BlockPos p) { return getBlockState(p).getFluidState(); } @Override public FluidState getFluidIfLoaded(BlockPos p) { return hasChunkAt(p) ? getFluidState(p) : null; }
    @Override public boolean setBlock(BlockPos p, BlockState s, int how, int deep) { return !isOutsideBuildHeight(p) && chunk(p.getX() >> 4, p.getZ() >> 4).put(p, s, (how & 1) != 0); }
    @Override public boolean removeBlock(BlockPos p, boolean moved) { return setBlock(p, getFluidState(p).createLegacyBlock(), 3, 512); }
    @Override public boolean destroyBlock(BlockPos p, boolean drops, Entity by, int deep) { if (drops) return w.getBlockAt(p.getX(), p.getY(), p.getZ()).breakNaturally(); return removeBlock(p, false); }
    // Whoever is near is told by the server, light and neighbours are its business too.
    @Override public void sendBlockUpdated(BlockPos p, BlockState a, BlockState b, int how) { } @Override public void setBlocksDirty(BlockPos p, BlockState a, BlockState b) { } @Override public void notifyAndUpdatePhysics(BlockPos p, LevelChunk c, BlockState a, BlockState b, BlockState d, int how, int deep) { near(p, how); } @Override public void updatePOIOnBlockStateChange(BlockPos p, BlockState a, BlockState b) { }
    private void near(BlockPos p, int how) { if ((how & 1) != 0) getChunkAt(p); }
    @Override public BlockEntity getBlockEntity(BlockPos p) { return isOutsideBuildHeight(p) ? null : getChunkAt(p).getBlockEntity(p); } @Override public void setBlockEntity(BlockEntity b) { getChunkAt(b.getBlockPos()).setBlockEntity(b); } @Override public void removeBlockEntity(BlockPos p) { } @Override public void blockEntityChanged(BlockPos p) { chunk(p.getX() >> 4, p.getZ() >> 4).keep(p); } @Override public void onBlockEntityAdded(BlockEntity b) { }
    @Override public int getHeight(Heightmap.Types t, int x, int z) { return chunk(x >> 4, z >> 4).getHeight(t, x & 15, z & 15) + 1; }
    @Override public Holder<Biome> getUncachedBiome(int x, int y, int z) { return biome(x << 2, y << 2, z << 2); } @Override public Holder<Biome> getBiome(int x, int y, int z) { return biome(x << 2, y << 2, z << 2); }
    @Override public Holder<Biome> getBiome(BlockPos p) { return biome(p.getX(), p.getY(), p.getZ()); }
    Holder<Biome> biome(int x, int y, int z) { return Deep.all.lookupOrThrow(Registries.BIOME).getOrThrow(ResourceKey.create(Registries.BIOME, Identifier.parse(w.getBiome(x, y, z).getKey().asString()))); }
    @Override public ServerChunkCache getChunkSource() { return chunks; } @Override public boolean shouldTickBlocksAt(long k) { return true; } @Override public boolean isPositionEntityTicking(BlockPos p) { return hasChunkAt(p); }

    // time, weather and rules
    @Override public net.minecraft.server.MinecraftServer getServer() { return Deep.server; } @Override public long getGameTime() { return w.getGameTime(); } @Override public long getSeed() { return w.getSeed(); } @Override public Difficulty getDifficulty() { return Difficulty.valueOf(w.getDifficulty().name()); } @Override public boolean isRaining() { return w.hasStorm(); } @Override public boolean isThundering() { return w.isThundering(); } @Override public float getRainLevel(float f) { return isRaining() ? 1 : 0; } @Override public float getThunderLevel(float f) { return isThundering() ? 1 : 0; } @Override public long getOverworldClockTime() { return w.getFullTime(); } @Override public long getDefaultClockTime() { return w.getFullTime(); } @Override public boolean isFlat() { return false; } @Override public int getSeaLevel() { return w.getSeaLevel(); }
    @Override public net.minecraft.world.level.gamerules.GameRules getGameRules() { return Deep.server.getGameRules(); } @Override public net.minecraft.world.flag.FeatureFlagSet enabledFeatures() { return net.minecraft.world.flag.FeatureFlags.VANILLA_SET; } @Override public boolean noSave() { return false; } @Override public net.minecraft.world.TickRateManager tickRateManager() { return Deep.server.tickRateManager(); } @Override public DifficultyInstance getCurrentDifficultyAt(BlockPos p) { return new DifficultyInstance(getDifficulty(), w.getFullTime(), 0, 1); }
    @Override public net.minecraft.world.item.crafting.RecipeManager recipeAccess() { return Deep.managers.getRecipeManager(); }

    // who and what is in it
    private List<Entity> found(AABB b) { var l = new ArrayList<Entity>(); for (var e : Worlds.beings(w.me(), b == null ? null : new org.bukkit.util.BoundingBox(b.minX, b.minY, b.minZ, b.maxX, b.maxY, b.maxZ))) { var x = Deep.entity(e); if (x != null) l.add(x); } return l; }
    @Override public List<ServerPlayer> players() { return DeepPlayers.all().stream().filter(p -> p.level() == this).toList(); } @Override public Entity getEntity(int id) { for (var e : w.getEntities()) if (e.getEntityId() == id) return Deep.entity(e); return null; }
    @Override public Entity getEntity(UUID u) { var e = w.getEntity(u); return e == null ? null : Deep.entity(e); } @Override public Entity getEntityInAnyDimension(UUID u) { var e = org.bukkit.Bukkit.getEntity(u); return e == null ? null : Deep.entity(e); } @Override public Iterable<Entity> getAllEntities() { return found(null); }
    @Override public List<Entity> getEntities(Entity not, AABB b, Predicate<? super Entity> f) { return new ArrayList<>(found(b).stream().filter(e -> e != not && e.getBoundingBox().intersects(b) && f.test(e)).toList()); }
    @Override public <T extends Entity> void getEntities(EntityTypeTest<Entity, T> t, AABB b, Predicate<? super T> f, List<? super T> to, int most) { for (var e : found(b)) { var x = t.tryCast(e); if (x != null && e.getBoundingBox().intersects(b) && f.test(x) && to.size() < most) to.add(x); } } @Override public <T extends Entity> void getEntities(EntityTypeTest<Entity, T> t, AABB b, Predicate<? super T> f, List<? super T> to) { getEntities(t, b, f, to, Integer.MAX_VALUE); }
    @Override public <T extends Entity> List<T> getEntities(EntityTypeTest<Entity, T> t, AABB b, Predicate<? super T> f) { var l = new ArrayList<T>(); getEntities(t, b, f, l); return l; } @Override public <T extends Entity> void getEntities(EntityTypeTest<Entity, T> t, Predicate<? super T> f, List<? super T> to, int most) { for (var e : found(null)) { var x = t.tryCast(e); if (x != null && f.test(x) && to.size() < most) to.add(x); } }
    @Override public <T extends Entity> List<T> getEntitiesOfClass(Class<T> c, AABB b, Predicate<? super T> f) { return getEntities(EntityTypeTest.forClass(c), b, f); }
    @Override public LevelEntityGetter<Entity> getEntities() {
        return Deep.get(this, "entityLookup");
    }
    @Override public boolean addFreshEntity(Entity e) { return addFreshEntity(e, SpawnReason.DEFAULT); } @Override public boolean addWithUUID(Entity e) { return addFreshEntity(e); } @Override public boolean addWithUUID(Entity e, SpawnReason r) { return addFreshEntity(e, r); } @Override public boolean tryAddFreshEntityWithPassengers(Entity e) { return tryAddFreshEntityWithPassengers(e, SpawnReason.DEFAULT); } @Override public boolean tryAddFreshEntityWithPassengers(Entity e, SpawnReason r) { List<Entity> on = List.copyOf(Deep.<List<Entity>>get(e, "passengers")); if (!addFreshEntity(e, r)) return false; for (var x : on) if (x.voxspire == null) tryAddFreshEntityWithPassengers(x, r); return true; }
    @Override public boolean addFreshEntity(Entity e, SpawnReason r) {
        if (e.voxspire != null) return false; var o = net.minecraft.world.level.storage.TagValueOutput.createWithContext(ProblemReporter.DISCARDING, Deep.all); e.saveWithoutId(o); var t = Deep.nbt(o.buildResult()); var kind = EntityType.getKey(e.getType()).getPath();
        var b = Worlds.spawn(new org.bukkit.Location(w.me(), e.getX(), e.getY(), e.getZ(), e.getYRot(), e.getXRot()), Beings.type(kind), t); if (b == null) return false; var me = Light.body(b, Beings.Being.class); Deep.adopt(e, me); DeepOwn.came(e, me); return true;
    }

    // What follows from a change. Many small ones go to the server at once, before anything else is asked.
    private static Light.Pack steps; private static DeepLevel where; private static final Map<BlockState, Integer> words = new HashMap<>(); private static final List<Object> texts = new ArrayList<>(); private static boolean harmless, sure;
    /** What a kind of block does when a neighbour changes: 0 nothing, 1 something later, 2 something at once. First for its shape, then for the change itself. */
    private static final ClassValue<int[]> reacts = new ClassValue<>() {
        @Override protected int[] computeValue(Class<?> c) { return new int[]{own(c, "updateShape"), own(c, "neighborChanged")}; }
        private static int own(Class<?> c, String n) {
            for (; c != null && c != net.minecraft.world.level.block.state.BlockBehaviour.class; c = c.getSuperclass()) for (var m : c.getDeclaredMethods()) if (m.getName().equals(n) && !m.isBridge()) return c == net.minecraft.world.level.block.FallingBlock.class || c == net.minecraft.world.level.block.LeavesBlock.class ? 1 : 2;
            return 0;
        }
    };
    private int reacts(BlockPos p, int how) {
        if (isOutsideBuildHeight(p)) return 0; if (!there(p.getX() >> 4, p.getZ() >> 4)) return 2; var s = getBlockState(p); var b = s.getBlock();
        return b == net.minecraft.world.level.block.Blocks.WATER ? 1 : reacts.get(b.getClass())[how];
    }
    void step(int what, BlockPos p, BlockState s, int side) {
        // Most blocks do not care about their neighbours, and nobody has to be asked for that.
        int most = 0; if (what == 1) for (var d : Direction.values()) most = Math.max(most, reacts(p.relative(d), 1)); else if (what != 0) most = reacts(p, what == 3 ? 0 : 1);
        if (what != 0 && most == 0) return;
        if (Thread.currentThread() != Light.main) { Light.more("many", new Tag().with("world", w.ours).with("blocks", new ArrayList<Object>(List.of(Deep.text(s)))).with("steps", one(what, p, side))); return; }
        if (steps != null && (where != this || steps.b.position() > 18 * 8192)) Light.settle();
        if (steps == null) { steps = new Light.Pack(); where = this; harmless = true; sure = known == Light.stamp; if (Light.rest != null) Light.settle(); Light.rest = DeepLevel::go; }
        int n = words.computeIfAbsent(s, k -> { texts.add(Deep.text(k)); return texts.size() - 1; }); steps.u8(what).i32(p.getX()).i32(p.getY()).i32(p.getZ()).i32(n).u8(side); harmless &= most < 2;
    }
    private static byte[] one(int what, BlockPos p, int side) { var s = new Light.Pack(); s.u8(what).i32(p.getX()).i32(p.getY()).i32(p.getZ()).i32(0).u8(side); return Arrays.copyOf(s.b.array(), s.b.position()); }
    private static void go() {
        var p = steps; if (p == null) return; steps = null; var t = new Tag().with("world", where.w.ours).with("blocks", new ArrayList<>(texts)).with("steps", Arrays.copyOf(p.b.array(), p.b.position())); words.clear(); texts.clear(); boolean calm = harmless && sure;
        Light.more("many", t); if (calm) known = Light.stamp;
    }
    @Override public void neighborShapeChanged(Direction d, BlockPos p, BlockPos from, BlockState s, int how, int deep) { if (!isOutsideBuildHeight(p)) step(3, p, s, d.get3DDataValue()); }
    private Tag at(BlockPos p) { return new Tag().with("world", w.ours).with("x", p.getX()).with("y", p.getY()).with("z", p.getZ()); }
    private static String name(net.minecraft.world.level.block.Block b) { return net.minecraft.core.registries.BuiltInRegistries.BLOCK.getKey(b).getPath(); }
    @Override public void updateNeighborsAt(BlockPos p, net.minecraft.world.level.block.Block b) { if (!isOutsideBuildHeight(p)) step(1, p, b.defaultBlockState(), 0); } @Override public void updateNeighborsAt(BlockPos p, net.minecraft.world.level.block.Block b, net.minecraft.world.level.redstone.Orientation o) { updateNeighborsAt(p, b); } @Override public void updateNeighborsAtExceptFromFacing(BlockPos p, net.minecraft.world.level.block.Block b, Direction d, net.minecraft.world.level.redstone.Orientation o) { updateNeighborsAt(p, b); }
    @Override public void neighborChanged(BlockPos p, net.minecraft.world.level.block.Block b, net.minecraft.world.level.redstone.Orientation o) { if (!isOutsideBuildHeight(p)) step(2, p, b.defaultBlockState(), 0); } @Override public void neighborChanged(BlockState s, BlockPos p, net.minecraft.world.level.block.Block b, net.minecraft.world.level.redstone.Orientation o, boolean moved) { neighborChanged(p, b, o); }
    @Override public void updateNeighbourForOutputSignal(BlockPos p, net.minecraft.world.level.block.Block b) { } @Override public void gameEvent(Holder<net.minecraft.world.level.gameevent.GameEvent> e, net.minecraft.world.phys.Vec3 v, net.minecraft.world.level.gameevent.GameEvent.Context c) { }

    /** What blocks want to do later is done by Voxspire. */
    static final class Ticks<T> extends net.minecraft.world.ticks.LevelTicks<T> {
        final DeepLevel l; final boolean fluid; Ticks(DeepLevel l, boolean f) { super(k -> true); this.l = l; fluid = f; }
        @Override public void schedule(net.minecraft.world.ticks.ScheduledTick<T> t) { var n = t.type() instanceof net.minecraft.world.level.block.Block b ? name(b) : net.minecraft.core.registries.BuiltInRegistries.FLUID.getKey((net.minecraft.world.level.material.Fluid) t.type()).getPath(); Light.more("tick", l.at(t.pos()).with("what", n).with("fluid", fluid).with("wait", (int) Math.max(1, t.triggerTick() - l.getGameTime()))); }
        @Override public boolean hasScheduledTick(BlockPos p, T t) { return false; } @Override public boolean willTickThisTick(BlockPos p, T t) { return false; } @Override public int count() { return 0; }
    }
    /** Light goes on by itself with every change. */
    static class Light_ extends ThreadedLevelLightEngine {
        DeepLevel l; private Light_() { super(null, null, false, null, null); }
        @Override public void checkBlock(BlockPos p) { } @Override public int runLightUpdates() { return 0; } @Override public boolean hasLightWork() { return false; } @Override public void updateSectionStatus(SectionPos p, boolean b) { } @Override public void setLightEnabled(ChunkPos p, boolean b) { } @Override public void propagateLightSources(ChunkPos p) { } @Override public void tryScheduleUpdate() { } @Override public boolean lightOnInColumn(long k) { return true; } @Override public void retainData(ChunkPos p, boolean b) { }
        @Override public int starlight$serverRelightChunks(Collection<ChunkPos> l, java.util.function.Consumer<ChunkPos> each, java.util.function.IntConsumer end) { var all = new LinkedHashSet<>(l); if (each != null) all.forEach(each); if (end != null) end.accept(all.size()); return all.size(); }
        private int at(BlockPos p, boolean sky) { var b = l.w.getBlockAt(p.getX(), p.getY(), p.getZ()); return sky ? b.getLightFromSky() : b.getLightFromBlocks(); }
        @Override public int getRawBrightness(BlockPos p, int less) { return Math.max(at(p, true) - less, at(p, false)); }
        @Override public net.minecraft.world.level.lighting.LayerLightEventListener getLayerListener(LightLayer k) { return new net.minecraft.world.level.lighting.LayerLightEventListener() { public net.minecraft.world.level.chunk.DataLayer getDataLayerData(SectionPos p) { return null; } public int getLightValue(BlockPos p) { return at(p, k == LightLayer.SKY); } public void checkBlock(BlockPos p) { } public boolean hasLightWork() { return false; } public int runLightUpdates() { return 0; } public void updateSectionStatus(SectionPos p, boolean b) { } public void setLightEnabled(ChunkPos p, boolean b) { } public void propagateLightSources(ChunkPos p) { } }; }
    }
}
