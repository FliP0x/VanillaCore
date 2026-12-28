package voxspire;

import it.unimi.dsi.fastutil.longs.Long2LongOpenHashMap;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.core.BlockPos;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.material.Fluids;

/** Looks at the land around the player and draws it, a little in each tick. */
final class Surveyor {
    /** Nanoseconds in each tick. A frame at 60 pictures a second has 16 million. */
    private static final long BUDGET = 1_500_000;
    private static final int ROCK = 0xFF16181C;

    private final Colours colours = new Colours();
    private final Long2LongOpenHashMap seen = new Long2LongOpenHashMap();
    private List<int[]> order = List.of();
    private int radius = -1, at, level = Atlas.SURFACE;
    private ClientLevel world;
    private final BlockPos.MutableBlockPos p = new BlockPos.MutableBlockPos();

    void tick(Minecraft m, Atlas atlas, int level) {
        if (m.level != world || level != this.level) {
            world = m.level;
            this.level = level;
            seen.clear();
            at = 0;
        }
        int r = m.options.getEffectiveRenderDistance();
        if (r != radius) {
            radius = r;
            order = new ArrayList<>();
            for (int x = -r; x <= r; x++) for (int z = -r; z <= r; z++) if (x * x + z * z <= (r + 1) * (r + 1)) order.add(new int[] { x, z });
            order.sort(Comparator.comparingInt(c -> c[0] * c[0] + c[1] * c[1]));
        }
        if (seen.size() > 20_000) seen.clear();
        long end = System.nanoTime() + BUDGET, now = world.getGameTime();
        int cx = m.player.chunkPosition().x(), cz = m.player.chunkPosition().z();
        // The nearest ones come first until everything around has been seen once; then it goes round and round.
        for (int n = 0; n < order.size() && System.nanoTime() < end; n++) {
            if (at >= order.size()) at = 0;
            int[] c = order.get(at++);
            long key = ChunkPos.pack(cx + c[0], cz + c[1]);
            long wait = c[0] * c[0] + c[1] * c[1] <= 16 ? 40 : 400;
            if (seen.containsKey(key) && now - seen.get(key) < wait) continue;
            LevelChunk chunk = world.getChunkSource().getChunkNow(cx + c[0], cz + c[1]);
            if (chunk == null || chunk.isEmpty()) continue;
            seen.put(key, now);
            draw(m, atlas, chunk);
        }
    }

    /** Somebody has moved: what is near matters most again. */
    void moved() {
        at = 0;
    }

    private void draw(Minecraft m, Atlas atlas, LevelChunk c) {
        ChunkPos pos = c.getPos();
        var square = atlas.get(new Atlas.Key(Suite.worldName(world), level, pos.getMinBlockX() >> 9, pos.getMinBlockZ() >> 9));
        LevelChunk north = world.getChunkSource().getChunkNow(pos.x(), pos.z() - 1);
        int[] above = new int[16];
        for (int x = 0; x < 16; x++) above[x] = north == null ? Integer.MIN_VALUE : ground(north, pos.getMinBlockX() + x, pos.getMinBlockZ() - 1);
        for (int z = 0; z < 16; z++) for (int x = 0; x < 16; x++) {
            int bx = pos.getMinBlockX() + x, bz = pos.getMinBlockZ() + z, y = ground(c, bx, bz);
            square.set(bx, bz, y == Integer.MIN_VALUE ? level == Atlas.SURFACE ? 0 : ROCK : colour(m, c, bx, y, bz, above[x]));
            above[x] = y;
        }
    }

    /** What counts as ground: no grass, flowers or torches, but snow and water. */
    private boolean counts(BlockState s) {
        if (s.isAir()) return false;
        return !s.getFluidState().isEmpty() || s.is(Blocks.SNOW) || !s.getCollisionShape(world, p).isEmpty() && s.getMapColor(world, p).col != 0;
    }

    private int ground(LevelChunk c, int x, int z) {
        int low = world.getMinY(), y = c.getHeight(Heightmap.Types.WORLD_SURFACE, x & 15, z & 15);
        if (level != Atlas.SURFACE) {
            // The first floor below open space, from the top of this level down to one level below it.
            int top = level * 16 + 15;
            // In the Nether, the top of the highest level is the roof itself.
            if (y > top || y == top && world.dimensionType().hasCeiling()) {
                y = top;
                low = Math.max(low, top - 40);
                while (y >= low && counts(c.getBlockState(p.set(x, y, z)))) y--;
            }
        }
        for (; y >= low; y--) if (counts(c.getBlockState(p.set(x, y, z)))) return y;
        return Integer.MIN_VALUE;
    }

    private int colour(Minecraft m, LevelChunk c, int x, int y, int z, int north) {
        BlockState s = c.getBlockState(p.set(x, y, z));
        int col = colours.of(m, s, p);
        float light = north == Integer.MIN_VALUE || north == y ? 1 : north < y ? 1.13f : .84f;
        if (s.getFluidState().is(Fluids.WATER) || s.getFluidState().is(Fluids.FLOWING_WATER)) {
            int water = colours.of(m, Blocks.WATER.defaultBlockState(), p), depth = 1;
            while (depth < 24 && !c.getBlockState(p.set(x, y - depth, z)).getFluidState().isEmpty()) depth++;
            int floor = colours.of(m, c.getBlockState(p.set(x, y - depth, z)), p);
            col = Colours.mix(water, floor, Math.min(.93f, .5f + depth * .05f));
            light = 1;
        }
        // Higher land is a little lighter, which shows mountains from afar.
        return Colours.lit(col, light * (level == Atlas.SURFACE ? .94f + Math.clamp((y - 62) / 900f, -.1f, .16f) : 1));
    }
}
