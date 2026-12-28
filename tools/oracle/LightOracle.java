import java.io.*;
import java.nio.file.*;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.lighting.*;
import net.minecraft.world.level.material.FluidState;

/** Random scenes of 3x3 chunks with the light levels Mojang's engine computes, before and after edits. */
public class LightOracle {
    static final int MIN = -64, TOP = 64;

    static class Column implements LightChunk {
        final BlockState[] states = new BlockState[256 * 384];
        final ChunkSkyLightSources sources;
        final int cx, cz;
        Column(int cx, int cz) {
            this.cx = cx; this.cz = cz;
            Arrays.fill(states, Blocks.AIR.defaultBlockState());
            sources = new ChunkSkyLightSources(this);
        }
        int at(BlockPos p) { return (p.getY() - MIN) << 8 | (p.getZ() & 15) << 4 | p.getX() & 15; }
        public BlockState getBlockState(BlockPos p) { return isOutsideBuildHeight(p.getY()) ? Blocks.VOID_AIR.defaultBlockState() : states[at(p)]; }
        public FluidState getFluidState(BlockPos p) { return getBlockState(p).getFluidState(); }
        public net.minecraft.world.level.block.entity.BlockEntity getBlockEntity(BlockPos p) { return null; }
        public int getHeight() { return 384; }
        public int getMinY() { return MIN; }
        public ChunkSkyLightSources getSkyLightSources() { return sources; }
        public void findBlockLightSources(java.util.function.BiConsumer<BlockPos, BlockState> out) {
            for (int i = 0; i < states.length; i++) if (states[i].getLightEmission() > 0)
                out.accept(new BlockPos(cx * 16 + (i & 15), (i >> 8) + MIN, cz * 16 + (i >> 4 & 15)), states[i]);
        }
        boolean empty(int section) {
            for (int i = section * 4096; i < (section + 1) * 4096; i++) if (!states[i].isAir()) return false;
            return true;
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        List<BlockState> pool = new ArrayList<>();
        for (Block b : List.of(Blocks.STONE, Blocks.STONE, Blocks.STONE, Blocks.GLASS, Blocks.WATER, Blocks.OAK_LEAVES, Blocks.STONE_SLAB, Blocks.OAK_STAIRS,
                Blocks.TORCH, Blocks.GLOWSTONE, Blocks.SNOW, Blocks.FARMLAND, Blocks.PISTON, Blocks.TINTED_GLASS, Blocks.COBWEB, Blocks.SHULKER_BOX, Blocks.LAVA,
                Blocks.LECTERN, Blocks.DAYLIGHT_DETECTOR, Blocks.OAK_TRAPDOOR))
            pool.addAll(b.getStateDefinition().getPossibleStates());
        Random r = new Random(4);
        try (var out = new DataOutputStream(new BufferedOutputStream(Files.newOutputStream(Path.of(args[0]))))) {
            int scenes = 8;
            out.writeInt(scenes);
            for (int scene = 0; scene < scenes; scene++) {
                Column[] cols = new Column[9];
                for (int i = 0; i < 9; i++) cols[i] = new Column(i % 3, i / 3);
                List<int[]> blocks = new ArrayList<>();
                int amount = new int[]{300, 3000, 20000, 60000}[scene % 4];
                List<Block> kinds = new ArrayList<>(new HashSet<>(pool.stream().map(BlockState::getBlock).toList()));
                for (int i = 0; i < amount; i++) {
                    int x = r.nextInt(48), z = r.nextInt(48), y = MIN + r.nextInt(TOP - MIN);
                    // Plates and pillars make caves and overhangs, single blocks make noise.
                    int w = i % 50 == 0 ? 1 + r.nextInt(12) : 1, h = i % 90 == 0 ? r.nextInt(20) + 1 : 1;
                    BlockState s;
                    if (w > 1 || h > 1) s = Blocks.STONE.defaultBlockState();
                    else { var all = pool; Block b = all.get(r.nextInt(all.size())).getBlock(); if (r.nextInt(3) > 0) b = List.of(Blocks.STONE, Blocks.STONE_SLAB, Blocks.OAK_STAIRS, Blocks.WATER, Blocks.TORCH, Blocks.OAK_LEAVES).get(r.nextInt(6)); var ps = b.getStateDefinition().getPossibleStates(); s = ps.get(r.nextInt(ps.size())); }
                    for (int dx = 0; dx < w; dx++) for (int dz = 0; dz < w; dz++) for (int dy = 0; dy < h; dy++)
                        if (x + dx < 48 && z + dz < 48 && y + dy < TOP) blocks.add(new int[]{x + dx, y + dy, z + dz, Block.getId(s)});
                }
                out.writeInt(blocks.size());
                for (int[] b : blocks) {
                    BlockPos p = new BlockPos(b[0], b[1], b[2]);
                    Column c = cols[(b[2] >> 4) * 3 + (b[0] >> 4)];
                    c.states[c.at(p)] = Block.stateById(b[3]);
                    for (int v : b) out.writeInt(v);
                }
                LightChunkGetter getter = new LightChunkGetter() {
                    public LightChunk getChunkForLighting(int x, int z) { return x < 0 || z < 0 || x > 2 || z > 2 ? null : cols[z * 3 + x]; }
                    public BlockGetter getLevel() { return cols[0]; }
                };
                LevelLightEngine engine = new LevelLightEngine(getter, true, true);
                for (Column c : cols) {
                    for (int x = 0; x < 16; x++) for (int z = 0; z < 16; z++) {
                        // Columns start out as open sky, so report every block from the bottom up.
                        for (int y = MIN; y < 320; y++) if (!c.states[(y - MIN) << 8 | z << 4 | x].isAir()) c.sources.update(c, x, y, z);
                    }
                    for (int s = 0; s < 24; s++) engine.updateSectionStatus(SectionPos.of(c.cx, s - 4, c.cz), c.empty(s));
                }
                for (Column c : cols) engine.propagateLightSources(new ChunkPos(c.cx, c.cz));
                engine.runLightUpdates();
                dump(engine, out);
                for (int round = 0; round < 3; round++) {
                    int edits = new int[]{1, 20, 400}[round];
                    out.writeInt(edits);
                    for (int i = 0; i < edits; i++) {
                        int x = 16 + r.nextInt(16), z = 16 + r.nextInt(16), y = MIN + 1 + r.nextInt(TOP - MIN - 2);
                        BlockPos p = new BlockPos(x, y, z);
                        Column c = cols[4];
                        BlockState s = r.nextInt(3) == 0 ? Blocks.AIR.defaultBlockState() : pool.get(r.nextInt(pool.size()));
                        BlockState old = c.states[c.at(p)];
                        int section = (y - MIN) >> 4;
                        boolean was = c.empty(section);
                        c.states[c.at(p)] = s;
                        if (was != c.empty(section)) engine.updateSectionStatus(p, !was);
                        if (LightEngine.hasDifferentLightProperties(old, s)) {
                            c.sources.update(c, x & 15, y, z & 15);
                            engine.checkBlock(p);
                        }
                        out.writeInt(x); out.writeInt(y); out.writeInt(z); out.writeInt(Block.getId(s));
                    }
                    engine.runLightUpdates();
                    dump(engine, out);
                }
            }
        }
        System.exit(0);
    }

    static void dump(LevelLightEngine e, DataOutputStream out) throws IOException {
        BlockPos.MutableBlockPos p = new BlockPos.MutableBlockPos();
        for (int y = MIN - 1; y < TOP + 16; y++) for (int z = 0; z < 48; z++) for (int x = 0; x < 48; x++) {
            p.set(x, y, z);
            out.writeByte(e.getLayerListener(LightLayer.SKY).getLightValue(p) << 4 | e.getLayerListener(LightLayer.BLOCK).getLightValue(p));
        }
    }
}
