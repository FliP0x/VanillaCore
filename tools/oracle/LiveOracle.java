import java.io.*;
import java.lang.reflect.*;
import java.nio.file.*;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.*;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.gametest.framework.GameTestServer;
import net.minecraft.server.*;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.packs.repository.*;
import net.minecraft.util.*;
import net.minecraft.world.entity.*;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.level.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.gamerules.*;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import net.minecraft.world.level.levelgen.structure.BoundingBox;
import net.minecraft.world.level.storage.LevelStorageSource;

/**
 * Runs random scenes in Mojang's real server, tick by tick, and writes down what every block became.
 * Arguments: output file, theme, scenes, ticks per scene, seed.
 */
public class LiveOracle {
    /** Inside of the stone box, and its size with walls. */
    static final int W = 12, H = 10, FW = W + 2, FH = H + 2;

    static Map<String, List<Block>> themes() { return Map.of(
        "redstone", List.of(Blocks.REDSTONE_WIRE, Blocks.REDSTONE_WIRE, Blocks.REDSTONE_WIRE, Blocks.REDSTONE_WIRE, Blocks.REPEATER, Blocks.REPEATER, Blocks.COMPARATOR,
            Blocks.REDSTONE_TORCH, Blocks.REDSTONE_WALL_TORCH, Blocks.LEVER, Blocks.STONE_BUTTON, Blocks.OAK_BUTTON, Blocks.REDSTONE_LAMP, Blocks.REDSTONE_BLOCK, Blocks.OBSERVER,
            Blocks.OBSERVER, Blocks.TARGET, Blocks.NOTE_BLOCK, Blocks.OAK_DOOR, Blocks.OAK_TRAPDOOR, Blocks.OAK_FENCE_GATE, Blocks.STONE, Blocks.STONE, Blocks.GLASS, Blocks.STONE_SLAB,
            Blocks.COPPER_BULB.asList().getFirst(), Blocks.TRIPWIRE_HOOK, Blocks.TRIPWIRE, Blocks.IRON_DOOR, Blocks.POWERED_RAIL, Blocks.OAK_STAIRS),
        "pistons", List.of(Blocks.REDSTONE_WIRE, Blocks.REDSTONE_WIRE, Blocks.REPEATER, Blocks.REDSTONE_TORCH, Blocks.LEVER, Blocks.REDSTONE_BLOCK, Blocks.OBSERVER, Blocks.OBSERVER,
            Blocks.PISTON, Blocks.PISTON, Blocks.STICKY_PISTON, Blocks.STICKY_PISTON, Blocks.STICKY_PISTON, Blocks.SLIME_BLOCK, Blocks.HONEY_BLOCK, Blocks.STONE, Blocks.STONE,
            Blocks.OBSIDIAN, block("white_glazed_terracotta"), Blocks.OAK_LEAVES, Blocks.REDSTONE_LAMP, Blocks.OAK_FENCE, Blocks.GLASS),
        "fluids", List.of(Blocks.WATER, Blocks.WATER, Blocks.WATER, Blocks.LAVA, Blocks.LAVA, Blocks.STONE, Blocks.STONE, Blocks.OAK_SLAB, Blocks.OAK_STAIRS, Blocks.OAK_FENCE, Blocks.TORCH,
            Blocks.REDSTONE_WIRE, Blocks.SOUL_SAND, Blocks.MAGMA_BLOCK, Blocks.BLUE_ICE, Blocks.SOUL_SOIL, Blocks.KELP, Blocks.SEAGRASS, Blocks.OAK_TRAPDOOR, Blocks.OAK_SIGN, Blocks.IRON_BARS,
            Blocks.COBBLESTONE_WALL, Blocks.OAK_LEAVES, Blocks.CAMPFIRE, Blocks.LADDER, Blocks.SHORT_GRASS, Blocks.GLASS_PANE, Blocks.CAULDRON),
        "rails", List.of(Blocks.RAIL, Blocks.RAIL, Blocks.RAIL, Blocks.POWERED_RAIL, Blocks.POWERED_RAIL, Blocks.DETECTOR_RAIL, Blocks.ACTIVATOR_RAIL, Blocks.STONE, Blocks.STONE, Blocks.STONE,
            Blocks.REDSTONE_BLOCK, Blocks.REDSTONE_TORCH, Blocks.LEVER, Blocks.REDSTONE_WIRE),
        "plants", List.of(Blocks.CACTUS, Blocks.SUGAR_CANE, Blocks.BAMBOO, Blocks.BAMBOO_SAPLING, Blocks.KELP, Blocks.KELP_PLANT, Blocks.CHORUS_PLANT, Blocks.CHORUS_FLOWER, Blocks.VINE,
            Blocks.BIG_DRIPLEAF, Blocks.BIG_DRIPLEAF_STEM, Blocks.OAK_LEAVES, Blocks.OAK_LOG, Blocks.TALL_GRASS, Blocks.SUNFLOWER, Blocks.WEEPING_VINES, Blocks.WEEPING_VINES_PLANT, Blocks.CACTUS,
            Blocks.TWISTING_VINES, Blocks.CAVE_VINES, Blocks.CAVE_VINES_PLANT, Blocks.DIRT, Blocks.DIRT, Blocks.WATER, Blocks.FARMLAND, Blocks.WHEAT, Blocks.MOSS_CARPET, Blocks.END_STONE,
            Blocks.HANGING_ROOTS, Blocks.GLOW_LICHEN, Blocks.PALE_MOSS_CARPET, Blocks.PALE_HANGING_MOSS, Blocks.PITCHER_CROP, Blocks.DIRT_PATH, Blocks.TUBE_CORAL, Blocks.TUBE_CORAL_BLOCK),
        "fire", List.of(Blocks.FIRE, Blocks.FIRE, Blocks.OAK_PLANKS, Blocks.OAK_PLANKS, Blocks.OAK_LOG, Blocks.OAK_LEAVES, Blocks.NETHERRACK, block("white_wool"), Blocks.VINE, Blocks.STONE,
            Blocks.HAY_BLOCK, Blocks.SOUL_SAND, Blocks.SOUL_FIRE, Blocks.BOOKSHELF)); }

    static Block block(String name) { return BuiltInRegistries.BLOCK.getValue(net.minecraft.resources.Identifier.withDefaultNamespace(name)); }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Path world = Files.createTempDirectory(Path.of(args[0]).getParent(), "live");
        var storage = LevelStorageSource.createDefault(world).createAccess("oracle");
        PackRepository packs = ServerPacksSource.createPackRepository(storage);
        MinecraftServer server = MinecraftServer.spin(t -> GameTestServer.create(t, storage, packs, Optional.of("minecraft:always_pass"), false, 1));
        // The test server would stop once its tests are done, so it is told that they never are.
        field(GameTestServer.class, "testTracker").set(server, new net.minecraft.gametest.framework.MultipleTestTracker(List.of()) {
            @Override public boolean isDone() { return false; }
        });
        while (!server.isReady()) Thread.sleep(5);
        server.submit(() -> {
            for (int x = -1; x < 5; x++) for (int z = -1; z < 5; z++) server.overworld().setChunkForced(x, z, true);
        }).get();
        // Chunks only become ready while the server runs its own loop.
        while (!server.submit(() -> {
            for (int x = 0; x < 4; x++) for (int z = 0; z < 4; z++) {
                if (!server.overworld().isPositionEntityTicking(new BlockPos(x * 16, 0, z * 16)) || !server.overworld().isPositionTickingWithEntitiesLoaded(ChunkPos.pack(x, z))) return false;
            }
            return true;
        }).get()) Thread.sleep(20);
        server.submit(() -> {
            int code = 0;
            try { run(server, args); } catch (Throwable t) { Bootstrap.realStdoutPrintln("ERROR " + t); t.printStackTrace(); code = 1; }
            try { storage.close(); delete(world); } catch (Throwable t) { Bootstrap.realStdoutPrintln("could not clean up: " + t); }
            Runtime.getRuntime().halt(code);
        });
    }

    static void delete(Path p) throws IOException {
        try (var all = Files.walk(p)) { for (Path f : all.sorted(Comparator.reverseOrder()).toList()) Files.deleteIfExists(f); }
    }

    static Field field(Class<?> c, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }

    static void run(MinecraftServer server, String[] args) throws Exception {
        ServerLevel level = server.overworld();
        GameRules rules = level.getGameRules();
        rules.set(GameRules.RANDOM_TICK_SPEED, 0, server);
        rules.set(GameRules.SPAWN_MOBS, false, server);
        rules.set(GameRules.BLOCK_DROPS, false, server);
        rules.set(GameRules.ADVANCE_TIME, false, server);
        rules.set(GameRules.ADVANCE_WEATHER, false, server);
        rules.set(GameRules.FIRE_SPREAD_RADIUS_AROUND_PLAYER, -1, server);
        AtomicSeed seedOf = new AtomicSeed(level.getRandom());
        var events = (Collection<?>) field(ServerLevel.class, "blockEvents").get(level);

        List<BlockState> pool = new ArrayList<>();
        for (Block b : themes().get(args[1])) {
            var all = b.getStateDefinition().getPossibleStates();
            // Every block equally often, whatever its number of states.
            for (int i = 0; i < 64; i++) pool.add(all.get(i * 7919 % all.size()));
        }
        int scenes = Integer.parseInt(args[2]), ticks = Integer.parseInt(args[3]);
        Random r = new Random(Long.parseLong(args[4]));
        // Pistons in the walls reach outside, where the scenes expect nothing.
        for (BlockPos p : BlockPos.betweenClosed(0, -36, 0, 63, 48, 63)) level.setBlock(p, Blocks.AIR.defaultBlockState(), Block.UPDATE_CLIENTS | Block.UPDATE_KNOWN_SHAPE | Block.UPDATE_SUPPRESS_DROPS);
        long spent = 0;
        try (var out = new DataOutputStream(new BufferedOutputStream(Files.newOutputStream(Path.of(args[0])), 1 << 20))) {
            out.writeInt(scenes);
            out.writeInt(ticks);
            for (int scene = 0; scene < scenes; scene++) {
                BlockPos base = new BlockPos(16 + r.nextInt(18), r.nextInt(40) - 20, 16 + r.nextInt(18));
                BoundingBox box = BoundingBox.fromCorners(base, base.offset(FW - 1, FH - 1, FW - 1));
                int quiet = Block.UPDATE_CLIENTS | Block.UPDATE_KNOWN_SHAPE | Block.UPDATE_SKIP_ON_PLACE | Block.UPDATE_SUPPRESS_DROPS | Block.UPDATE_SKIP_BLOCK_ENTITY_SIDEEFFECTS;
                for (int i = 0; i < FW * FH * FW; i++) {
                    BlockPos p = at(base, i);
                    boolean wall = p.getX() == base.getX() || p.getY() == base.getY() || p.getZ() == base.getZ()
                        || p.getX() == base.getX() + FW - 1 || p.getY() == base.getY() + FH - 1 || p.getZ() == base.getZ() + FW - 1;
                    level.setBlock(p, wall ? Blocks.STONE.defaultBlockState() : Blocks.AIR.defaultBlockState(), quiet);
                }
                level.getBlockTicks().clearArea(box);
                level.getFluidTicks().clearArea(box);
                events.clear();
                server.getRandomSequences().clear();
                long seed = r.nextLong();
                int[] mirror = new int[FW * FH * FW];
                for (int i = 0; i < mirror.length; i++) mirror[i] = Block.BLOCK_STATE_REGISTRY.getId(level.getBlockState(at(base, i)));
                level.getRandom().setSeed(seed);
                light(level, base);
                out.writeInt(base.getX()); out.writeInt(base.getY()); out.writeInt(base.getZ());
                out.writeLong(seed); out.writeLong(level.getGameTime());
                int filled = new int[]{40, 150, 400, 700}[scene % 4];
                for (int t = 0; t < ticks; t++) {
                    int ops = t == 0 ? filled : t < ticks * 2 / 3 && r.nextInt(3) == 0 ? 1 + r.nextInt(4) : 0;
                    out.writeShort(ops);
                    long before = System.nanoTime();
                    for (int i = 0; i < ops; i++) {
                        int at = ((1 + r.nextInt(H)) * FW + 1 + r.nextInt(W)) * FW + 1 + r.nextInt(W);
                        BlockState s = t > 0 && r.nextInt(3) == 0 ? Blocks.AIR.defaultBlockState() : pool.get(r.nextInt(pool.size()));
                        out.writeShort(at);
                        out.writeShort(Block.BLOCK_STATE_REGISTRY.getId(s));
                        level.setBlock(at(base, at), s, Block.UPDATE_ALL);
                        light(level, base);
                        changes(out, level, base, mirror, seedOf);
                    }
                    light(level, base);
                    level.tick(() -> true);
                    spent += System.nanoTime() - before;
                    changes(out, level, base, mirror, seedOf);
                    int count = 0;
                    for (Entity e : level.getAllEntities()) if (!(e instanceof Player)) count++;
                    out.writeShort(count);
                }
                // Nothing of this scene may go on ticking next to the following one.
                for (int i = 0; i < FW * FH * FW; i++) level.setBlock(at(base, i), Blocks.AIR.defaultBlockState(), quiet);
                level.getBlockTicks().clearArea(box);
                level.getFluidTicks().clearArea(box);
                List<Entity> all = new ArrayList<>();
                level.getAllEntities().forEach(all::add);
                all.forEach(Entity::discard);
            }
        }
        Bootstrap.realStdoutPrintln(args[1] + ": " + scenes + " scenes of " + ticks + " ticks, " + spent / 1000 / scenes / ticks + " us per tick");
    }

    /** Waits until the light thread has caught up. When it runs is a matter of chance otherwise. */
    static void light(ServerLevel level, BlockPos base) {
        var engine = level.getChunkSource().getLightEngine();
        for (int x = base.getX() >> 4; x <= base.getX() + FW - 1 >> 4; x++)
            for (int z = base.getZ() >> 4; z <= base.getZ() + FW - 1 >> 4; z++) {
                var done = engine.waitForPendingTasks(x, z);
                while (!done.isDone()) { engine.tryScheduleUpdate(); Thread.onSpinWait(); }
            }
    }

    /** Writes the state of the random numbers and every block that is no longer what it was. */
    static void changes(DataOutputStream out, ServerLevel level, BlockPos base, int[] mirror, AtomicSeed seed) throws IOException {
        out.writeLong(seed.get());
        for (int i = 0; i < mirror.length; i++) {
            int now = Block.BLOCK_STATE_REGISTRY.getId(level.getBlockState(at(base, i)));
            if (now != mirror[i]) { mirror[i] = now; out.writeShort(i); out.writeShort(now); }
        }
        out.writeShort(-1);
    }

    static BlockPos at(BlockPos base, int i) { return base.offset(i % FW, i / FW / FW, i / FW % FW); }

    static class AtomicSeed {
        final java.util.concurrent.atomic.AtomicLong seed;
        AtomicSeed(RandomSource r) throws Exception { seed = (java.util.concurrent.atomic.AtomicLong) field(LegacyRandomSource.class, "seed").get(r); }
        long get() { return seed.get(); }
    }
}
