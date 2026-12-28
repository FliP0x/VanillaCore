import com.mojang.serialization.Lifecycle;
import java.io.*;
import java.lang.reflect.*;
import java.nio.file.*;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.commands.Commands;
import net.minecraft.core.*;
import net.minecraft.core.registries.*;
import net.minecraft.gametest.framework.*;
import net.minecraft.server.*;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.packs.repository.*;
import net.minecraft.server.permissions.LevelBasedPermissionSet;
import net.minecraft.util.*;
import net.minecraft.world.flag.*;
import net.minecraft.world.level.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.dimension.LevelStem;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.presets.WorldPresets;
import net.minecraft.world.level.storage.*;

/**
 * Lets Mojang's server make chunks of a normal world and writes down their blocks and biomes.
 * Arguments: output file, seed, chunk status (with @the_nether or @the_end for another world), whether there are structures, then groups of: chunk x, chunk z, size.
 */
public class TerrainOracle {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Path folder = Files.createTempDirectory(Path.of(args[0]).getParent(), "terrain");
        var storage = LevelStorageSource.createDefault(folder).createAccess("oracle");
        PackRepository packs = ServerPacksSource.createPackRepository(storage);
        var options = new WorldOptions(Long.parseLong(args[1]), Boolean.parseBoolean(args[3]), false);
        MinecraftServer server = MinecraftServer.spin(t -> create(t, storage, packs, options));
        LiveOracle.field(GameTestServer.class, "testTracker").set(server, new MultipleTestTracker(List.of()) {
            @Override public boolean isDone() { return false; }
        });
        while (!server.isReady()) Thread.sleep(5);
        server.submit(() -> {
            int code = 0;
            try {
                // The status may name another world: surface@the_nether.
                String[] what = args[2].split("@");
                args[2] = what[0];
                var world = what.length < 2 ? Level.OVERWORLD : net.minecraft.resources.ResourceKey.create(Registries.DIMENSION, net.minecraft.resources.Identifier.withDefaultNamespace(what[1]));
                run(server.getLevel(world), args);
            } catch (Throwable t) { Bootstrap.realStdoutPrintln("ERROR " + t); t.printStackTrace(); code = 1; }
            try { storage.close(); LiveOracle.delete(folder); } catch (Throwable t) { Bootstrap.realStdoutPrintln("could not clean up: " + t); }
            Runtime.getRuntime().halt(code);
        });
    }

    /** The test server with a normal world in place of its flat one. */
    static GameTestServer create(Thread thread, LevelStorageSource.LevelStorageAccess storage, PackRepository packs, WorldOptions options) {
        try {
            packs.reload();
            var config = new WorldDataConfiguration(new DataPackConfig(List.of("vanilla"), List.of()), FeatureFlags.DEFAULT_FLAGS);
            var settings = new LevelSettings("Test", GameType.CREATIVE, LevelSettings.DifficultySettings.DEFAULT, true, config);
            var init = new WorldLoader.InitConfig(new WorldLoader.PackConfig(packs, config, false, true), Commands.CommandSelection.DEDICATED, LevelBasedPermissionSet.OWNER);
            WorldStem stem = Util.<WorldStem>blockUntilDone(executor -> WorldLoader.load(init, context -> {
                Registry<LevelStem> none = new MappedRegistry<>(Registries.LEVEL_STEM, Lifecycle.stable()).freeze();
                WorldDimensions made = context.datapackWorldRegistries().lookupOrThrow(Registries.WORLD_PRESET).getOrThrow(WorldPresets.NORMAL).value().createWorldDimensions();
                WorldDimensions.Complete all = made.bake(none);
                var data = new PrimaryLevelData(settings, all.specialWorldProperty(), all.lifecycle());
                return new WorldLoader.DataLoadOutput<>(new LevelDataAndDimensions.WorldDataAndGenSettings(data, new WorldGenSettings(options, made)), all.dimensionsRegistryAccess());
            }, WorldStem::new, Util.backgroundExecutor(), executor)).get();
            Constructor<?> c = GameTestServer.class.getDeclaredConstructors()[0];
            c.setAccessible(true);
            return (GameTestServer) c.newInstance(thread, storage, packs, stem, Optional.of("minecraft:always_pass"), false, 1);
        } catch (Exception e) { throw new RuntimeException(e); }
    }

    static void run(ServerLevel level, String[] args) throws Exception {
        ChunkStatus status = ChunkStatus.byName(args[2]);
        var biomes = level.registryAccess().lookupOrThrow(Registries.BIOME);
        long start = System.nanoTime();
        int n = 0;
        try (var out = new DataOutputStream(new BufferedOutputStream(Files.newOutputStream(Path.of(args[0])), 1 << 20))) {
            out.writeLong(Long.parseLong(args[1]));
            out.writeInt(biomes.size());
            for (var b : biomes) out.writeUTF(biomes.getKey(b).getPath());
            for (int g = 4; g < args.length; g += 3) n += (int) Math.pow(Integer.parseInt(args[g + 2]), 2);
            out.writeInt(n);
            for (int g = 4; g < args.length; g += 3) {
                int cx = Integer.parseInt(args[g]), cz = Integer.parseInt(args[g + 1]), size = Integer.parseInt(args[g + 2]);
                List<ChunkAccess> made = new ArrayList<>();
                for (int x = cx; x < cx + size; x++) for (int z = cz; z < cz + size; z++) made.add(level.getChunk(x, z, status));
                for (ChunkAccess c : made) {
                    out.writeInt(c.getPos().x()); out.writeInt(c.getPos().z());
                    for (LevelChunkSection s : c.getSections()) {
                        for (int i = 0; i < 4096; i++) out.writeShort(Block.BLOCK_STATE_REGISTRY.getId(s.getBlockState(i & 15, i >> 8, i >> 4 & 15)));
                        for (int i = 0; i < 64; i++) out.writeByte(biomes.getId(s.getNoiseBiome(i & 3, i >> 4, i >> 2 & 3).value()));
                    }
                    var marks = c.getPostProcessing();
                    for (var m : marks) { out.writeInt(m == null ? 0 : m.size()); if (m != null) for (short v : m) out.writeShort(v); }
                }
            }
        }
        Bootstrap.realStdoutPrintln(n + " chunks in " + (System.nanoTime() - start) / 1000000 + " ms, spawn " + level.getChunkSource().getGenerator().getOrigin(level.getChunkSource().randomState()));
    }
}
