import java.io.*;
import java.nio.file.*;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.*;
import net.minecraft.gametest.framework.*;
import net.minecraft.server.*;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.packs.repository.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.storage.*;

/**
 * Decorates single chunks far apart from each other and writes down the nine chunks around each.
 * Arguments: output file, seed, maybe the name of a world, then groups of: chunk x, chunk z, count per side, distance.
 * Blocks are written as runs of (state, length) per section.
 */
public class DecorOracle {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Path world = Files.createTempDirectory(Path.of(args[0]).getParent(), "terrain");
        var storage = LevelStorageSource.createDefault(world).createAccess("oracle");
        PackRepository packs = ServerPacksSource.createPackRepository(storage);
        var options = new WorldOptions(Long.parseLong(args[1]), false, false);
        MinecraftServer server = MinecraftServer.spin(t -> TerrainOracle.create(t, storage, packs, options));
        LiveOracle.field(GameTestServer.class, "testTracker").set(server, new MultipleTestTracker(List.of()) {
            @Override public boolean isDone() { return false; }
        });
        while (!server.isReady()) Thread.sleep(5);
        server.submit(() -> {
            int code = 0;
            try {
                    var list = new ArrayList<>(List.of(args));
                    boolean other = args.length > 2 && args[2].startsWith("the_");
                    var where = other ? net.minecraft.resources.ResourceKey.create(Registries.DIMENSION, net.minecraft.resources.Identifier.withDefaultNamespace(list.remove(2))) : ServerLevel.OVERWORLD;
                    run(server.getLevel(where), list.toArray(String[]::new));
                } catch (Throwable t) { Bootstrap.realStdoutPrintln("ERROR " + t); t.printStackTrace(); code = 1; }
            try { storage.close(); LiveOracle.delete(world); } catch (Throwable t) { Bootstrap.realStdoutPrintln("could not clean up: " + t); }
            Runtime.getRuntime().halt(code);
        });
    }

    static void run(ServerLevel level, String[] args) throws Exception {
        look = level.registryAccess();
        if (args.length == 2) {
            var gen = level.getChunkSource().getGenerator();
            var f = net.minecraft.world.level.chunk.ChunkGenerator.class.getDeclaredField("featuresPerStep");
            f.setAccessible(true);
            var names = level.registryAccess().lookupOrThrow(Registries.PLACED_FEATURE);
            try (var out = new PrintWriter(args[0])) {
                for (var step : ((java.util.function.Supplier<List<net.minecraft.world.level.biome.FeatureSorter.StepFeatureData>>) f.get(gen)).get())
                    out.println(String.join(" ", step.features().stream().map(x -> names.getKey(x).getPath()).toList()));
            }
            return;
        }
        long start = System.nanoTime();
        List<int[]> spots = new ArrayList<>();
        for (int g = 2; g < args.length; g += 4) {
            int cx = Integer.parseInt(args[g]), cz = Integer.parseInt(args[g + 1]), n = Integer.parseInt(args[g + 2]), d = Integer.parseInt(args[g + 3]);
            for (int x = 0; x < n; x++) for (int z = 0; z < n; z++) spots.add(new int[] {cx + x * d, cz + z * d});
        }
        try (var out = new DataOutputStream(new BufferedOutputStream(Files.newOutputStream(Path.of(args[0])), 1 << 20))) {
            out.writeLong(Long.parseLong(args[1]));
            out.writeInt(spots.size());
            for (int[] s : spots) level.getChunkSource().getChunkFuture(s[0], s[1], ChunkStatus.FEATURES, true);
            for (int[] s : spots) {
                level.getChunk(s[0], s[1], ChunkStatus.FEATURES);
                out.writeInt(s[0]); out.writeInt(s[1]);
                for (int z = -1; z <= 1; z++) for (int x = -1; x <= 1; x++) write(out, level.getChunk(s[0] + x, s[1] + z, ChunkStatus.TERRAIN));
            }
        }
        Bootstrap.realStdoutPrintln(spots.size() + " spots in " + (System.nanoTime() - start) / 1000000 + " ms");
    }

    static net.minecraft.core.HolderLookup.Provider look;

    static void write(DataOutputStream out, ChunkAccess c) throws IOException {
        for (LevelChunkSection s : c.getSections()) {
            int last = -1, n = 0;
            for (int i = 0; i < 4096; i++) {
                int id = Block.BLOCK_STATE_REGISTRY.getId(s.getBlockState(i & 15, i >> 8, i >> 4 & 15));
                if (id != last && n > 0) { out.writeShort(last); out.writeShort(n); n = 0; }
                last = id; n++;
            }
            out.writeShort(last); out.writeShort(n);
        }
        for (var m : c.getPostProcessing()) { out.writeInt(m == null ? 0 : m.size()); if (m != null) for (short v : m) out.writeShort(v); }
        var places = new TreeSet<>(c.getBlockEntitiesPos());
        out.writeInt(places.size());
        for (BlockPos p : places) {
            out.writeInt(p.getX()); out.writeInt(p.getY()); out.writeInt(p.getZ());
            var tag = c.getBlockEntityNbtForSaving(p, look);
            out.writeUTF(tag == null ? "" : tag.getStringOr("LootTable", ""));
            out.writeLong(tag == null ? 0 : tag.getLongOr("LootTableSeed", 0));
            out.writeUTF(tag == null ? "" : tag.toString());
        }
    }
}
