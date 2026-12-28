import java.io.*;
import java.nio.file.*;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.*;
import net.minecraft.gametest.framework.*;
import net.minecraft.server.*;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.packs.repository.*;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.structure.*;
import net.minecraft.world.level.storage.*;

/**
 * Finds structures of every kind and writes down where they and their pieces are, then decorates single chunks
 * inside of them and writes down the nine chunks around each.
 * Arguments: output file (gets .txt and .bin), seed, reach of the search in chunks, starts to list per kind,
 * chunks to decorate per kind, and optionally the name of a world and the names of the kinds.
 */
public class StructureOracle {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Path world = Files.createTempDirectory(Path.of(args[0]).getParent(), "terrain");
        var storage = LevelStorageSource.createDefault(world).createAccess("oracle");
        PackRepository packs = ServerPacksSource.createPackRepository(storage);
        var options = new WorldOptions(Long.parseLong(args[1]), true, false);
        MinecraftServer server = MinecraftServer.spin(t -> TerrainOracle.create(t, storage, packs, options));
        LiveOracle.field(GameTestServer.class, "testTracker").set(server, new MultipleTestTracker(List.of()) {
            @Override public boolean isDone() { return false; }
        });
        while (!server.isReady()) Thread.sleep(5);
        server.submit(() -> {
            int code = 0;
            try {
                var list = new ArrayList<>(List.of(args));
                boolean other = args.length > 5 && args[5].startsWith("the_");
                var where = other ? net.minecraft.resources.ResourceKey.create(Registries.DIMENSION, net.minecraft.resources.Identifier.withDefaultNamespace(list.remove(5))) : ServerLevel.OVERWORLD;
                run(server.getLevel(where), list.toArray(String[]::new));
            } catch (Throwable t) { Bootstrap.realStdoutPrintln("ERROR " + t); t.printStackTrace(); code = 1; }
            try { storage.close(); LiveOracle.delete(world); } catch (Throwable t) { Bootstrap.realStdoutPrintln("could not clean up: " + t); }
            Runtime.getRuntime().halt(code);
        });
    }

    static String box(BoundingBox b) { return b.minX() + " " + b.minY() + " " + b.minZ() + " " + b.maxX() + " " + b.maxY() + " " + b.maxZ(); }

    static void run(ServerLevel level, String[] args) throws Exception {
        long start = System.nanoTime();
        DecorOracle.look = level.registryAccess();
        int reach = Integer.parseInt(args[2]), most = Integer.parseInt(args[3]), decorate = Integer.parseInt(args[4]);
        var only = new HashSet<>(Arrays.asList(args).subList(5, args.length));
        var names = level.registryAccess().lookupOrThrow(Registries.STRUCTURE);
        var state = level.getChunkSource().getGeneratorState();
        state.ensureStructuresGenerated();
        Map<String, List<StructureStart>> found = new TreeMap<>();
        for (var set : state.possibleStructureSets()) {
            Set<String> own = new HashSet<>();
            set.value().structures().forEach(s -> own.add(s.structure().unwrapKey().get().identifier().getPath()));
            if (!only.isEmpty() && Collections.disjoint(only, own)) continue;
            int tries = 0;
            search:
            for (int r = 0; r <= reach; r++) for (int x = -r; x <= r; x++) for (int z = -r; z <= r; z += Math.abs(x) == r ? 1 : Math.max(1, 2 * r)) {
                if (!set.value().placement().isStructureChunk(state, x, z)) continue;
                if (++tries > 4000) break search;
                for (var e : level.getChunk(x, z, ChunkStatus.STRUCTURE_STARTS).getAllStarts().entrySet()) {
                    String name = names.getKey(e.getKey()).getPath();
                    if (!own.contains(name) || !e.getValue().isValid()) continue;
                    var list = found.computeIfAbsent(name, k -> new ArrayList<>());
                    if (list.size() < most) list.add(e.getValue());
                }
                boolean full = true;
                for (String n : own) full &= found.getOrDefault(n, List.of()).size() >= most;
                if (full) break search;
            }
        }
        Bootstrap.realStdoutPrintln("found " + found.values().stream().mapToInt(List::size).sum() + " after " + (System.nanoTime() - start) / 1000000 + " ms");
        List<Object[]> spots = new ArrayList<>();
        try (var out = new PrintWriter(args[0] + ".txt")) {
            out.println("seed " + args[1]);
            for (var e : found.entrySet()) {
                var random = new Random(e.getKey().hashCode());
                int left = decorate;
                for (StructureStart s : e.getValue()) {
                    ChunkPos c = s.getChunkPos();
                    out.println("start " + e.getKey() + " " + c.x() + " " + c.z() + " " + box(s.getBoundingBox()));
                    for (StructurePiece p : s.getPieces()) {
                        String kind = BuiltInRegistries.STRUCTURE_PIECE.getKey(p.getType()).getPath();
                        out.println("piece " + kind + " " + box(p.getBoundingBox()) + (p instanceof PoolElementStructurePiece q ? " " + q.getGroundLevelDelta() + " " + q.getElement().getProjection().getName() + " " + q.getJunctions().size() : ""));
                    }
                    // Chunks far enough from each other that none knows what another one has placed.
                    var chunks = new LinkedHashSet<ChunkPos>();
                    for (StructurePiece p : s.getPieces()) p.getBoundingBox().intersectingChunks().forEach(chunks::add);
                    var list = new ArrayList<>(chunks);
                    Collections.shuffle(list, random);
                    // Things that depend on which chunk came first need chunks of their own.
                    int here = Math.max(1, (decorate + most - 1) / most);
                    for (ChunkPos q : list) {
                        if (left == 0 || here == 0) break;
                        if (spots.stream().anyMatch(o -> Math.abs(((ChunkPos) o[1]).x() - q.x()) < 3 && Math.abs(((ChunkPos) o[1]).z() - q.z()) < 3)) continue;
                        spots.add(new Object[] {e.getKey(), q});
                        left--; here--;
                    }
                }
            }
        }
        try (var out = new DataOutputStream(new BufferedOutputStream(Files.newOutputStream(Path.of(args[0] + ".bin")), 1 << 20))) {
            out.writeLong(Long.parseLong(args[1]));
            out.writeInt(spots.size());
            for (Object[] s : spots) {
                ChunkPos c = (ChunkPos) s[1];
                level.getChunk(c.x(), c.z(), ChunkStatus.FEATURES);
                out.writeInt(c.x()); out.writeInt(c.z());
                out.writeUTF((String) s[0]);
                for (int z = -1; z <= 1; z++) for (int x = -1; x <= 1; x++) {
                    var chunk = (ProtoChunk) level.getChunk(c.x() + x, c.z() + z, ChunkStatus.TERRAIN);
                    DecorOracle.write(out, chunk);
                    var beings = chunk.getEntities();
                    out.writeInt(beings.size());
                    for (var b : beings) {
                        var pos = b.getListOrEmpty("Pos");
                        out.writeUTF(b.getStringOr("id", "?"));
                        for (int i = 0; i < 3; i++) out.writeDouble(pos.getDoubleOr(i, 0));
                        out.writeUTF(b.toString());
                    }
                }
            }
        }
        Bootstrap.realStdoutPrintln(spots.size() + " spots in " + (System.nanoTime() - start) / 1000000 + " ms");
    }
}
