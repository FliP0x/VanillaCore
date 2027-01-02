package light;

import java.util.*;
import net.minecraft.core.*;
import net.minecraft.server.level.FullChunkStatus;
import net.minecraft.world.level.*;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.material.FluidState;

/** Sixteen by sixteen blocks of a world of ours. Few of them are asked for one by one, and all of them at once if there are more. */
public class DeepChunk extends LevelChunk {
    final DeepLevel l; private int turn = -1, asked; private boolean full; private final Map<BlockPos, BlockEntity> bodies = new HashMap<>(); private final Map<BlockPos, BlockState> fresh = new HashMap<>();
    DeepChunk(DeepLevel l, ChunkPos p) { super(l, p); this.l = l; }
    private void look() { int t = DeepLevel.turn(); if (t != turn) { turn = t; full = false; asked = 0; bodies.clear(); fresh.clear(); } }
    private void fill() {
        look(); if (full) return; Light.settle(); look(); int before = Light.stamp; int x = getPos().getMinBlockX(), z = getPos().getMinBlockZ(), low = l.getMinY(); var c = Worlds.cells(l.w.me(), x, low, z, x + 15, l.getMaxY(), z + 15); full = true; if (Light.stamp == before + 1) DeepLevel.known = Light.stamp; fresh.clear();
        var names = c == null ? null : c.names().stream().map(Deep::block).toArray(BlockState[]::new);
        for (int s = 0; s < sections.length; s++) {
            var made = new LevelChunkSection(l.palettedContainerFactory()); sections[s] = made; if (c == null) continue;
            for (int i = 0; i < 4096; i++) { var b = names[c.at()[s * 4096 + i] & 0xffff]; if (!b.isAir()) made.setBlockState(i & 15, i >> 8, i >> 4 & 15, b, false); }
        }
    }
    /** For those who want it as a whole. */
    @Override public LevelChunkSection[] getSections() { fill(); return super.getSections(); } @Override public LevelChunkSection getSection(int i) { fill(); return super.getSection(i); }
    @Override public BlockState getBlockState(int x, int y, int z) {
        if (l.isOutsideBuildHeight(y)) return net.minecraft.world.level.block.Blocks.VOID_AIR.defaultBlockState(); look();
        if (!full && !fresh.isEmpty()) { var b = fresh.get(new BlockPos(getPos().getMinBlockX() + (x & 15), y, getPos().getMinBlockZ() + (z & 15))); if (b != null) return b; }
        if (!full && asked++ < 8) return Deep.block(new Blocks.Place(l.w.me(), getPos().getMinBlockX() + (x & 15), y, getPos().getMinBlockZ() + (z & 15)).state().toString());
        fill(); return sections[y - l.getMinY() >> 4].getBlockState(x & 15, y & 15, z & 15);
    }
    @Override public BlockState getBlockStateFinal(int x, int y, int z) { return getBlockState(x, y, z); } @Override public BlockState getBlockState(BlockPos p) { return getBlockState(p.getX(), p.getY(), p.getZ()); } @Override public BlockState getBlockStateIfLoaded(BlockPos p) { return getBlockState(p); } @Override public BlockState moonrise$getBlock(int x, int y, int z) { return getBlockState(x, y, z); }
    @Override public FluidState getFluidState(int x, int y, int z) { return getBlockState(x, y, z).getFluidState(); } @Override public FluidState getFluidState(BlockPos p) { return getBlockState(p).getFluidState(); } @Override public FluidState getFluidIfLoaded(BlockPos p) { return getFluidState(p); } @Override public FluidState moonrise$getFluid(int x, int y, int z) { return getFluidState(x, y, z); }
    boolean put(BlockPos p, BlockState s, boolean near) {
        look(); bodies.remove(p); if (near) return new Blocks.Place(l.w.me(), p.getX(), p.getY(), p.getZ()).put(Deep.text(s), true); l.step(0, p, s, 0);
        // Without neighbours that react, nothing else has changed. What was not known before must not be asked before this is there.
        { if (full) sections[p.getY() - l.getMinY() >> 4].setBlockState(p.getX() & 15, p.getY() & 15, p.getZ() & 15, s, false); else fresh.put(p, s); }
        return true;
    }
    @Override public BlockState setBlockState(BlockPos p, BlockState s, int how) { if (l.isOutsideBuildHeight(p)) return null; var old = getBlockState(p); if (old == s) return null; put(p.immutable(), s, false); return old; }

    // ---- those with something in them ----
    @Override public BlockEntity getBlockEntity(BlockPos p) { return getBlockEntity(p, EntityCreationType.CHECK); }
    @Override public BlockEntity getBlockEntity(BlockPos p, EntityCreationType how) {
        look(); var b = bodies.get(p); if (b != null) return b; var s = getBlockState(p); if (!s.hasBlockEntity()) return null; p = p.immutable();
        b = ((net.minecraft.world.level.block.EntityBlock) s.getBlock()).newBlockEntity(p, s); if (b == null) return null; var t = new Blocks.Place(l.w.me(), p.getX(), p.getY(), p.getZ()).see().copy(); List.of("state", "biome", "sky", "light", "power", "boxes").forEach(t::remove);
        b.loadWithComponents(Deep.read(Deep.nbt(t))); b.setLevel(l); bodies.put(p, b); return b;
    }
    @Override public void setBlockEntity(BlockEntity b) { look(); b.setLevel(l); bodies.put(b.getBlockPos().immutable(), b); keep(b.getBlockPos()); } @Override public void addAndRegisterBlockEntity(BlockEntity b) { setBlockEntity(b); } @Override public void removeBlockEntity(BlockPos p) { bodies.remove(p); }
    @Override public Map<BlockPos, BlockEntity> getBlockEntities() { fill(); for (int s = 0; s < sections.length; s++) if (sections[s].maybeHas(BlockState::hasBlockEntity)) for (int i = 0; i < 4096; i++) if (sections[s].getBlockState(i & 15, i >> 8, i >> 4 & 15).hasBlockEntity()) getBlockEntity(new BlockPos(getPos().getMinBlockX() + (i & 15), l.getMinY() + s * 16 + (i >> 8), getPos().getMinBlockZ() + (i >> 4 & 15))); return bodies; }
    /** What was changed in one goes to the server. */
    void keep(BlockPos p) {
        var b = bodies.get(p); if (b == null) return; var t = Deep.nbt(b.saveWithoutMetadata(Deep.all)); var known = DeepLevel.known;
        Light.ask(Light.CHANGE, q -> q.u8(Light.BLOCK).str(l.w.ours).i32(p.getX()).i32(p.getY()).i32(p.getZ()).bytes(Nbt.write(t))); DeepLevel.known = Light.stamp;
    }
    @Override public net.minecraft.nbt.CompoundTag getBlockEntityNbtForSaving(BlockPos p, HolderLookup.Provider r) { var b = getBlockEntity(p); return b == null ? null : b.saveWithFullMetadata(r); }
    @Override public int getHeight(Heightmap.Types t, int x, int z) { fill(); for (int y = l.getMaxY(); y >= l.getMinY(); y--) if (t.isOpaque().test(getBlockState(x, y, z))) return y; return l.getMinY() - 1; }
    @Override public Holder<net.minecraft.world.level.biome.Biome> getBiome(int x, int y, int z) { return l.biome(x << 2, y << 2, z << 2); }
    @Override public Level getLevel() { return l; } @Override public void markUnsaved() { } @Override public boolean isUnsaved() { return false; } @Override public FullChunkStatus getFullStatus() { return FullChunkStatus.ENTITY_TICKING; } private enum None { }
}
