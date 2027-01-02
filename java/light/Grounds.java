package light;

import java.util.*;
import java.util.concurrent.*;
import org.bukkit.*;
import org.bukkit.block.*;
import org.bukkit.block.data.BlockData;
import org.bukkit.entity.*;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.generator.*;
import org.bukkit.util.Vector;

/** Worlds that plugins open, and the ground they make for them. Voxspire's threads ask for each chunk, whatever the main thread does meanwhile. */
@SuppressWarnings({"unchecked", "rawtypes", "deprecation", "removal"})
final class Grounds {
    /** One of the threads on which chunks are made. The server waits for them, so they cannot ask it for anything. */
    static final class Maker extends Thread { Maker(Runnable r) { super(r, "Voxspire chunks"); setDaemon(true); } }
    private static final ExecutorService pool = Executors.newFixedThreadPool(Math.max(2, Math.min(6, Runtime.getRuntime().availableProcessors() / 2)), Maker::new);
    static boolean making() { return Thread.currentThread() instanceof Maker; }

    static void asked(byte[] d) {
        pool.execute(() -> {
            var u = new Light.Unpack(Arrays.copyOfRange(d, 1, d.length)); int n = u.i32(); var p = new Light.Pack().i32(n);
            try { int kind = u.u8(); var w = Light.body(Worlds.of(u.str()), Worlds.class); if (w == null) throw new IllegalStateException("there is no such world"); int x = u.i32(), z = u.i32(); p.u8(1); if (kind == 0) ground(w, x, z, u, p); else if (kind == 1) furnish(w, x, z, u, p); else p.bool(builds(w, x, z, u)); }
            catch (Throwable t) { Light.trouble(null, t); p = new Light.Pack().i32(n).u8(0); p.room(200).b.put(String.valueOf(t.getMessage()).substring(0, Math.min(100, String.valueOf(t.getMessage()).length())).getBytes(java.nio.charset.StandardCharsets.UTF_8)); }
            Light.send(6, p);
        });
    }

    private static boolean builds(Worlds w, int x, int z, Light.Unpack u) {
        var s = Names.one(org.bukkit.generator.structure.Structure.class, u.str()); var b = new org.bukkit.util.BoundingBox(u.i32(), u.i32(), u.i32(), u.i32(), u.i32(), u.i32()); return s == null || Events.may(new org.bukkit.event.world.AsyncStructureSpawnEvent((World) w.self, s, b, x, z));
    }

    // ---- one chunk ----
    /** Blocks from the bottom up, row by row. */
    static final class Cells {
        final int low, high; final short[] at; final List<State> names = new ArrayList<>(); private final Map<State, Short> where = new HashMap<>(); private final Map<BlockData, Short> known = new HashMap<>(); private final Map<Material, Short> plain = new EnumMap<>(Material.class);
        final List<Biome> biomes = new ArrayList<>(); final byte[] biome;
        Cells(Worlds w) { low = w.getMinHeight(); high = w.getMaxHeight(); at = new short[(high - low) * 256]; biome = new byte[(high - low) * 4]; number(new State("air")); }
        Cells(Worlds w, Light.Unpack u) {
            low = w.getMinHeight(); high = w.getMaxHeight(); for (var n : u.list(u::str)) { var s = State.read(n); where.putIfAbsent(s, (short) names.size()); names.add(s); }
            at = new short[(high - low) * 256]; java.nio.ByteBuffer.wrap(u.bytes()).order(java.nio.ByteOrder.LITTLE_ENDIAN).asShortBuffer().get(at); for (var b : u.list(u::str)) biomes.add(Names.one(Biome.class, b)); biome = u.bytes();
        }
        short number(State s) { return where.computeIfAbsent(s, k -> { names.add(k); return (short) (names.size() - 1); }); }
        short number(BlockData d) { var n = known.get(d); if (n == null) known.put(d.clone(), n = number(Blocks.state(d).copy())); return n; }
        short number(Material m) { return plain.computeIfAbsent(m, k -> number(State.read(k.getKey().getKey()))); }
        boolean in(int x, int y, int z) { return y >= low && y < high && x >= 0 && x < 16 && z >= 0 && z < 16; }
        State get(int x, int y, int z) { return in(x, y, z) ? names.get(at[(y - low) << 8 | z << 4 | x] & 0xffff) : AIR; }
        void set(int x, int y, int z, short n) { if (in(x, y, z)) at[(y - low) << 8 | z << 4 | x] = n; }
        Biome biome(int x, int y, int z) { return biomes.isEmpty() ? Biome.PLAINS : biomes.get(biome[(Math.clamp(y, low, high - 1) - low >> 2) * 16 + (z >> 2 & 3) * 4 + (x >> 2 & 3)] & 0xff); }
        void biome(int x, int y, int z, Biome b) { if (y < low || y >= high) return; int n = biomes.indexOf(b); if (n < 0) { n = biomes.size(); biomes.add(b); } biome[(y - low >> 2) * 16 + (z >> 2 & 3) * 4 + (x >> 2 & 3)] = (byte) n; }
        void write(Light.Pack p) {
            p.list(names, (q, s) -> q.str(s.toString())); var d = new byte[at.length * 2]; java.nio.ByteBuffer.wrap(d).order(java.nio.ByteOrder.LITTLE_ENDIAN).asShortBuffer().put(at); p.bytes(d);
            if (biomes.isEmpty()) biomes.add(Biome.PLAINS); p.list(biomes, (q, b) -> q.str(Names.bare(b))); p.bytes(biome);
        }
        int height(HeightMap h, int x, int z) { for (int y = high - 1; y >= low; y--) if (counts(get(x, y, z), h)) return y; return low - 1; }
    }
    private static final State AIR = new State("air");
    static boolean counts(State s, HeightMap h) {
        if (s.name.endsWith("air") && s.name.matches("(cave_|void_)?air")) return false; if (h.name().startsWith("WORLD")) return true;
        boolean solid = Tables.blocks.get(s.name).bit(Tables.COLLIDES), wet = s.name.equals("water") || s.name.equals("lava") || "true".equals(s.props.get("waterlogged")); if (h.name().endsWith("NO_LEAVES") && s.name.endsWith("_leaves")) return false; return solid || wet && !h.name().startsWith("OCEAN");
    }

    static final class Data extends Light.Body {
        final Cells c; Data(Cells c) { this.c = c; } ChunkGenerator.ChunkData show() { return Light.as(ChunkGenerator.ChunkData.class, this); }
        public int getMinHeight() { return c.low; } public int getMaxHeight() { return c.high; } public Biome getBiome(int x, int y, int z) { return c.biome(x, y, z); }
        public void setBlock(int x, int y, int z, Material m) { c.set(x, y, z, c.number(m)); } public void setBlock(int x, int y, int z, BlockData d) { c.set(x, y, z, c.number(d)); } public void setBlock(int x, int y, int z, org.bukkit.material.MaterialData d) { setBlock(x, y, z, d.getItemType()); }
        private void fill(int a, int b, int d, int e, int f, int g, short n) { for (int y = Math.max(b, c.low); y < Math.min(f, c.high); y++) for (int z = Math.max(d, 0); z < Math.min(g, 16); z++) for (int x = Math.max(a, 0); x < Math.min(e, 16); x++) c.set(x, y, z, n); }
        public void setRegion(int a, int b, int d, int e, int f, int g, Material m) { fill(a, b, d, e, f, g, c.number(m)); } public void setRegion(int a, int b, int d, int e, int f, int g, BlockData m) { fill(a, b, d, e, f, g, c.number(m)); } public void setRegion(int a, int b, int d, int e, int f, int g, org.bukkit.material.MaterialData m) { fill(a, b, d, e, f, g, c.number(m.getItemType())); }
        public Material getType(int x, int y, int z) { return Blocks.material(c.get(x, y, z).name); } public BlockData getBlockData(int x, int y, int z) { return Blocks.data(c.get(x, y, z).copy()); } public org.bukkit.material.MaterialData getTypeAndData(int x, int y, int z) { return new org.bukkit.material.MaterialData(getType(x, y, z)); } public byte getData(int x, int y, int z) { return 0; }
        public int getHeight(HeightMap h, int x, int z) { return c.height(h, x, z); }
    }
    static ChunkGenerator.ChunkData data(World w) { return new Data(new Cells(Light.body(w, Worlds.class))).show(); }
    private static Random random(long seed) { return new Random(seed); }

    private static void ground(Worlds w, int x, int z, Light.Unpack u, Light.Pack p) {
        var g = w.maker; var c = u.bool() ? new Cells(w, u) : new Cells(w); var me = (World) w.self;
        if (w.climate != null) for (int y = c.low; y < c.high; y += 4) for (int i = 0; i < 16; i++) c.biome((i & 3) << 2, y, (i >> 2) << 2, w.climate.getBiome(me, (x << 4) + ((i & 3) << 2), y, (z << 4) + ((i >> 2) << 2)));
        if (g != null) { Runnable r = () -> make(g, me, x, z, c); if (g.isParallelCapable()) r.run(); else synchronized (g) { r.run(); } }
        c.write(p);
    }
    private static void make(ChunkGenerator g, World w, int x, int z, Cells c) {
        long seed = x * 341873128712L + z * 132897987541L; var d = new Data(c); var data = d.show();
        g.generateNoise(w, random(seed), x, z, data); g.generateSurface(w, random(seed), x, z, data); g.generateBedrock(w, random(seed), x, z, data);
        // The way of doing it before 1.17 makes everything at once.
        var grid = Light.as(ChunkGenerator.BiomeGrid.class, new Light.Body() { public Biome getBiome(int a, int b) { return c.biome(a, c.low, b); } public Biome getBiome(int a, int y, int b) { return c.biome(a, y, b); } public void setBiome(int a, int b, Biome n) { for (int y = c.low; y < c.high; y += 4) c.biome(a, y, b, n); } public void setBiome(int a, int y, int b, Biome n) { c.biome(a, y, b, n); } });
        try { var old = g.generateChunkData(w, random(seed), x, z, grid); if (old != null) { var o = Light.body(old, Data.class).c; for (int i = 0; i < c.at.length; i++) c.at[i] = c.number(o.names.get(o.at[i] & 0xffff)); } } catch (UnsupportedOperationException e) { }
        var r = random(w.getSeed()); long a = r.nextLong() | 1, b = r.nextLong() | 1; g.generateCaves(w, random((0 * a + 0 * b) ^ w.getSeed()), x, z, data);
    }

    // ---- what comes afterwards ----
    record Put(int x, int y, int z) { }
    static final class Region extends Light.Body {
        final Worlds w; final int x, z; final Cells[] all = new Cells[9]; final Map<Put, State> puts = new LinkedHashMap<>(); final Map<Put, Tag> tiles = new HashMap<>(); final List<Entity> beings = new ArrayList<>();
        Region(Worlds w, int x, int z, Light.Unpack u) { this.w = w; this.x = x; this.z = z; for (int i = 0; i < 9; i++) all[i] = new Cells(w, u); }
        Cells of(int a, int b) { int i = (a >> 4) - x + 1, k = (b >> 4) - z + 1; if (i < 0 || i > 2 || k < 0 || k > 2) throw new IllegalArgumentException("Coordinates " + a + ", " + b + " are not in the region"); return all[k * 3 + i]; }
        void put(int a, int y, int b, State s) { var c = of(a, b); if (y < c.low || y >= c.high) return; c.set(a & 15, y, b & 15, c.number(s)); var p = new Put(a, y, b); puts.remove(p); puts.put(p, s); tiles.remove(p); }
        public int getBuffer() { return 16; } public boolean isInRegion(int a, int y, int b) { return Math.abs((a >> 4) - x) <= 1 && Math.abs((b >> 4) - z) <= 1; } public boolean isInRegion(Location l) { return isInRegion(l.getBlockX(), l.getBlockY(), l.getBlockZ()); }
        public World getWorld() { return (World) w.self; } public int getCenterChunkX() { return x; } public int getCenterChunkZ() { return z; } public int getCenterBlockX() { return (x << 4) + 8; } public int getCenterBlockZ() { return (z << 4) + 8; }
        public Biome getBiome(int a, int y, int b) { return of(a, b).biome(a & 15, y, b & 15); } public Biome getComputedBiome(int a, int y, int b) { return getBiome(a, y, b); } public void setBiome(int a, int y, int b, Biome n) { throw new UnsupportedOperationException("the biomes are settled by now"); }
        public BlockData getBlockData(int a, int y, int b) { return Blocks.data(of(a, b).get(a & 15, y, b & 15).copy()); } public Material getType(int a, int y, int b) { return Blocks.material(of(a, b).get(a & 15, y, b & 15).name); }
        public BlockState getBlockState(int a, int y, int b) { var t = tiles.get(new Put(a, y, b)); return Blocks.snap(new Spot(this, a, y, b), of(a, b).get(a & 15, y, b & 15).copy(), t == null ? new Tag() : t.copy()); }
        public void setBlockState(int a, int y, int b, BlockState s) { var o = Light.body(s, Blocks.Snap.class); keep(a, y, b, o.s, o.whole()); }
        void keep(int a, int y, int b, State s, Tag t) { put(a, y, b, s.copy()); if (Tables.blocks.get(s.name).bit(Tables.ENTITY)) { var c = t.copy(); List.of("state", "biome", "sky", "light", "power", "boxes", "x", "y", "z", "id").forEach(c::remove); if (!c.isEmpty()) tiles.put(new Put(a, y, b), c); } }
        public void setBlockData(int a, int y, int b, BlockData d) { put(a, y, b, Blocks.state(d).copy()); } public void setType(int a, int y, int b, Material m) { put(a, y, b, State.read(m.getKey().getKey())); }
        public List<BlockState> getTileEntities() { var l = new ArrayList<BlockState>(); tiles.keySet().forEach(p -> l.add(getBlockState(p.x, p.y, p.z))); return l; } public void scheduleBlockUpdate(int a, int y, int b) { } public void scheduleFluidUpdate(int a, int y, int b) { }
        public int getHighestBlockYAt(int a, int b, HeightMap h) { return of(a, b).height(h, a & 15, b & 15); } public int getHighestBlockYAt(int a, int b) { return getHighestBlockYAt(a, b, HeightMap.WORLD_SURFACE); } public int getHighestBlockYAt(Location l) { return getHighestBlockYAt(l.getBlockX(), l.getBlockZ()); } public int getHighestBlockYAt(Location l, HeightMap h) { return getHighestBlockYAt(l.getBlockX(), l.getBlockZ(), h); }
        public List<Entity> getEntities() { return new ArrayList<>(beings); } public List<LivingEntity> getLivingEntities() { return (List) beings.stream().filter(e -> e instanceof LivingEntity).toList(); } public Collection getEntitiesByClass(Class c) { return beings.stream().filter(c::isInstance).toList(); } public Collection getEntitiesByClasses(Class<?>... c) { return beings.stream().filter(e -> Arrays.stream(c).anyMatch(k -> k.isInstance(e))).toList(); }
        public Entity createEntity(Location l, Class c) { return w.createEntity(l, c); } public Entity addEntity(Entity e) { beings.add(e); return e; } public Entity spawnEntity(Location l, EntityType t, boolean random) { return addEntity(createEntity(l, t.getEntityClass())); } public Entity spawnEntity(Location l, EntityType t) { return spawnEntity(l, t, true); }
        private Entity spawn_(Location l, Class c, java.util.function.Consumer f) { var e = createEntity(l, c); if (f != null) f.accept(e); return addEntity(e); } public Entity spawn(Location l, Class c) { return spawn_(l, c, null); } public Entity spawn(Location l, Class c, java.util.function.Consumer f) { return spawn_(l, c, f); } public Entity spawn(Location l, Class c, CreatureSpawnEvent.SpawnReason r) { return spawn_(l, c, null); } public Entity spawn(Location l, Class c, java.util.function.Consumer f, CreatureSpawnEvent.SpawnReason r) { return spawn_(l, c, f); } public Entity spawn(Location l, Class c, boolean random, java.util.function.Consumer f) { return spawn_(l, c, f); }
        public Object getKey() { return w.getKey(); } public Set getFeatureFlags() { return w.getFeatureFlags(); }
        /** A few logs and leaves, as Minecraft's own trees need its own world. */
        public boolean generateTree(Location l, Random r, TreeType t) {
            var n = switch (t) { case BIRCH, TALL_BIRCH -> "birch"; case REDWOOD, TALL_REDWOOD, MEGA_REDWOOD, MEGA_PINE -> "spruce"; case JUNGLE, SMALL_JUNGLE, COCOA_TREE, JUNGLE_BUSH -> "jungle"; case ACACIA -> "acacia"; case DARK_OAK -> "dark_oak"; case CHERRY -> "cherry"; case TREE, BIG_TREE, SWAMP -> "oak"; default -> throw Light.missing("the tree " + t + " while a chunk is made"); };
            int a = l.getBlockX(), y = l.getBlockY(), b = l.getBlockZ(), high = 4 + r.nextInt(3); var leaves = State.read(n + "_leaves"); leaves.props.put("persistent", "false"); leaves.props.put("distance", "1");
            for (int i = high - 3; i <= high; i++) { int wide = i > high - 2 ? 1 : 2; for (int c = -wide; c <= wide; c++) for (int d = -wide; d <= wide; d++) if ((Math.abs(c) != wide || Math.abs(d) != wide || r.nextInt(2) != 0 && i != high) && of(a + c, b + d).get(a + c & 15, y + i, b + d & 15).name.endsWith("air")) put(a + c, y + i, b + d, leaves); }
            for (int i = 0; i < high; i++) put(a, y + i, b, State.read(n + "_log")); return true;
        }
        public boolean generateTree(Location l, Random r, TreeType t, java.util.function.Consumer f) { return generateTree(l, r, t); } public boolean generateTree(Location l, Random r, TreeType t, java.util.function.Predicate f) { return generateTree(l, r, t); }
        public io.papermc.paper.world.MoonPhase getMoonPhase() { return io.papermc.paper.world.MoonPhase.FULL_MOON; } public boolean lineOfSightExists(Location a, Location b) { return true; } public boolean hasCollisionsIn(org.bukkit.util.BoundingBox b) { return false; }
    }
    /** A block of such a region. */
    static final class Spot extends Blocks.Place {
        final Region r; Spot(Region r, int x, int y, int z) { super((World) r.w.self, x, y, z); this.r = r; } @Override State state() { return r.of(x, z).get(x & 15, y, z & 15); }
        @Override boolean keep(State s, Tag t) { r.keep(x, y, z, s, t); return true; }
    }
    private static void furnish(Worlds w, int x, int z, Light.Unpack u, Light.Pack p) {
        var r = new Region(w, x, z, u); var shown = Light.as(LimitedRegion.class, r); var me = (World) w.self;
        for (var o : List.copyOf(w.populators)) {
            long seed = me.getSeed(); var d = random(seed); long a = d.nextLong() | 1, b = d.nextLong() | 1; d.setSeed((x * a + z * b) ^ seed);
            try { ((BlockPopulator) o).populate(me, d, x, z, shown); } catch (Throwable t) { Light.trouble(null, t); }
        }
        var names = new ArrayList<State>(); var where = new HashMap<State, Integer>(); for (var s : r.puts.values()) where.computeIfAbsent(s, k -> { names.add(k); return names.size() - 1; });
        p.list(names, (q, s) -> q.str(s.toString())); p.list(r.puts.entrySet(), (q, e) -> q.i32(e.getKey().x).i32(e.getKey().y).i32(e.getKey().z).i32(where.get(e.getValue())));
        p.list(r.tiles.entrySet(), (q, e) -> q.i32(e.getKey().x).i32(e.getKey().y).i32(e.getKey().z).bytes(Nbt.write(e.getValue(), true)));
        p.list(r.beings, (q, e) -> { var b = Light.body(e, Beings.Being.class); var t = b.draft.copy(); t.remove("why"); if (e instanceof LivingEntity) t.putIfAbsent("settle", true); var l = b.near; q.bytes(Nbt.write(t.with("id", e.getType().getKey().toString()).with("Pos", new ArrayList<Object>(List.of(l.getX(), l.getY(), l.getZ()))).with("Rotation", new ArrayList<Object>(List.of(l.getYaw(), l.getPitch()))), true)); });
    }

    // ---- opening and closing ----
    static World open(WorldCreator c) {
        if (Thread.currentThread() != Light.main) throw new IllegalStateException("Asynchronous world creation!");
        var name = c.name(); var key = c.key(); var had = Bukkit.getWorld(name); var other = Bukkit.getWorld(key); if (had != null || other != null) { if (had == other) return had; throw new IllegalArgumentException("Cannot create a world with key " + key + " and name " + name + " one (or both) already match a world that exists"); }
        var g = c.generator(); var climate = c.biomeProvider(); if (c.environment() == World.Environment.CUSTOM) throw new IllegalArgumentException("Illegal dimension (CUSTOM)");
        var kind = switch (c.environment()) { case NETHER -> "the_nether"; case THE_END -> "the_end"; default -> "overworld"; };
        var w = new Worlds(key.getNamespace().equals("minecraft") ? key.getKey() : key.toString(), name, c.environment()); w.seed = c.seed(); w.maker = g; w.flat = c.type() == WorldType.FLAT; w.builds = c.generateStructures();
        // Until it is there, it can only say what is known of it.
        w.early = new Tag().with("seed", w.seed).with("spawn", new int[]{0, 64, 0}).with("hard", 2).with("chunks", new int[0]).with("rules", new Tag()).with("border", new ArrayList<Object>(List.of(0.0, 0.0, 5.9999968E7, 0.2, 5.0, 5.0, 300.0)));
        var me = Light.as(World.class, w); if (climate == null && g != null) climate = g.getDefaultBiomeProvider(me); w.climate = climate; if (g != null) w.populators.addAll(g.getDefaultPopulators(me));
        Worlds.add(w.ours, me); if (Light.deep != null) Light.deep.world(me, true);
        try {
            Events.fire(new org.bukkit.event.world.WorldInitEvent(me));
            var t = new Tag().with("name", w.ours).with("kind", kind).with("seed", w.seed).with("structures", w.builds).with("style", c.type() == WorldType.AMPLIFIED ? "amplified" : c.type() == WorldType.LARGE_BIOMES ? "large_biomes" : ""); if (w.flat) t.put("flat", flat(c.generatorSettings()));
            if (g != null || climate != null || !w.populators.isEmpty()) { var r = new Random(0); boolean hills = g == null || g.shouldGenerateNoise(me, r, 0, 0) || g.shouldGenerateSurface(me, r, 0, 0); t.put("ground", new Tag().with("make", g != null || climate != null).with("hills", hills).with("decorate", g == null ? !w.flat : g.shouldGenerateDecorations(me, r, 0, 0)).with("populate", !w.populators.isEmpty())); if (g != null) t.put("structures", w.builds && g.shouldGenerateStructures(me, r, 0, 0)); }
            var a = Light.more("open world", t); w.where = a.str("folder"); w.early = null; w.seed = a.big("seed");
        } catch (RuntimeException e) { if (Light.deep != null) Light.deep.world(me, false); Worlds.drop(w.ours); throw e; }
        var at = g == null ? null : g.getFixedSpawnLocation(me, new Random(w.seed)); if (c.forcedSpawnPosition() != null) at = new Location(me, c.forcedSpawnPosition().x(), c.forcedSpawnPosition().y(), c.forcedSpawnPosition().z()); if (at != null) w.setSpawnLocation(at.getBlockX(), at.getBlockY(), at.getBlockZ());
        Events.fire(new org.bukkit.event.world.WorldLoadEvent(me)); return me;
    }
    static boolean close(World me, boolean save) {
        var w = Light.body(me, Worlds.class); if (w == null || Worlds.all.get(w.ours) != me || w.vanilla() || !me.getPlayers().isEmpty()) return false; var e = new org.bukkit.event.world.WorldUnloadEvent(me); Events.fire(e); if (e.isCancelled()) return false;
        try { Light.more("close world", new Tag().with("name", w.ours).with("save", save)); } catch (RuntimeException x) { Light.log.warning(x.getMessage()); return false; }
        if (Light.deep != null) Light.deep.world(me, false); Worlds.drop(w.ours); return true;
    }
    /** Layers of a flat world, as Voxspire takes them, from Minecraft's or the older way of writing them. */
    private static String flat(String s) {
        if (s == null || s.isBlank()) return "bedrock 1,dirt 2,grass_block 1;plains"; var b = new StringJoiner(",");
        if (!s.trim().startsWith("{")) { var p = s.split(";"); var l = p[p.length > 1 && p[0].matches("\\d+") ? 1 : 0]; for (var x : l.split(",")) { var m = java.util.regex.Pattern.compile("(?:(\\d+)[*x])?(.+)").matcher(x.trim()); if (m.matches()) b.add(m.group(2).replace("minecraft:", "") + " " + (m.group(1) == null ? 1 : m.group(1))); } int i = p[0].matches("\\d+") ? 2 : 1; return b + ";" + (p.length > i ? p[i].replace("minecraft:", "") : "plains"); }
        var j = com.google.gson.JsonParser.parseString(s).getAsJsonObject(); if (j.has("layers")) for (var x : j.getAsJsonArray("layers")) { var o = x.getAsJsonObject(); b.add(o.get("block").getAsString().replace("minecraft:", "") + " " + (o.has("height") ? o.get("height").getAsInt() : 1)); } return b + ";" + (j.has("biome") ? j.get("biome").getAsString().replace("minecraft:", "") : "plains");
    }
}
