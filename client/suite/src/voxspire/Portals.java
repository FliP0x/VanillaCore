package voxspire;

import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.core.BlockPos;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.chunk.LevelChunk;

/** Nether portals the player has been near, and where they lead. */
final class Portals {
    private static final int NEAR = 6;
    private static final Gson GSON = new GsonBuilder().setPrettyPrinting().create();

    static final class Portal {
        String world;
        /** The lowest corner. */
        int x, y, z;
        /** The other side as the server last told it, or null. */
        String to;
        int toX, toY, toZ;
        /** Whether there is no portal on the other side yet. */
        boolean builds;
        private transient long asked;

        String text() {
            String there = world.equals("the_nether") ? "the Overworld" : "the Nether";
            if (to == null) {
                boolean up = world.equals("the_nether");
                return "To " + there + ", near " + (up ? x * 8 : Math.floorDiv(x, 8)) + ", " + (up ? z * 8 : Math.floorDiv(z, 8));
            }
            return (builds ? "Would build a portal in " + there + " near " : "To " + there + ": ") + toX + ", " + toY + ", " + toZ;
        }
    }

    final List<Portal> all = new ArrayList<>();
    private final Path file;

    Portals(Path folder) {
        file = folder.resolve("portals.json");
        try {
            if (Files.exists(file)) {
                Portal[] read = GSON.fromJson(Files.readString(file), Portal[].class);
                if (read != null) Arrays.stream(read).filter(p -> p != null && p.world != null).forEach(all::add);
            }
        } catch (IOException | RuntimeException e) {
            // They are found again on the next visit.
            Suite.LOG.warn("The portals cannot be read", e);
        }
    }

    /** Looks for portals around the player, which costs little as chunks know what kinds of blocks they have. */
    void tick(Minecraft m) {
        String world = Suite.worldName(m.level);
        if (m.level.getGameTime() % 40 != 0 || !world.equals("overworld") && !world.equals("the_nether")) return;
        int cx = m.player.chunkPosition().x(), cz = m.player.chunkPosition().z();
        boolean changed = false;
        for (int x = cx - NEAR; x <= cx + NEAR; x++) for (int z = cz - NEAR; z <= cz + NEAR; z++) {
            LevelChunk c = m.level.getChunkSource().getChunkNow(x, z);
            if (c == null || c.isEmpty()) continue;
            List<BlockPos> found = find(m.level, c);
            int fx = x, fz = z;
            changed |= all.removeIf(p -> p.world.equals(world) && p.x >> 4 == fx && p.z >> 4 == fz && !found.contains(new BlockPos(p.x, p.y, p.z)));
            for (BlockPos b : found) {
                if (all.stream().anyMatch(p -> p.world.equals(world) && p.x == b.getX() && p.y == b.getY() && p.z == b.getZ())) continue;
                Portal p = new Portal();
                p.world = world;
                p.x = b.getX();
                p.y = b.getY();
                p.z = b.getZ();
                all.add(p);
                ask(p);
                changed = true;
            }
        }
        if (changed) save();
    }

    private static List<BlockPos> find(ClientLevel l, LevelChunk c) {
        List<BlockPos> out = new ArrayList<>();
        var sections = c.getSections();
        for (int i = 0; i < sections.length; i++) {
            if (sections[i].hasOnlyAir() || !sections[i].maybeHas(s -> s.is(Blocks.NETHER_PORTAL))) continue;
            for (int n = 0; n < 4096; n++) {
                int x = n & 15, y = n >> 8, z = n >> 4 & 15;
                if (!sections[i].getBlockState(x, y, z).is(Blocks.NETHER_PORTAL)) continue;
                BlockPos p = new BlockPos(c.getPos().getMinBlockX() + x, l.getMinY() + i * 16 + y, c.getPos().getMinBlockZ() + z);
                // One block stands for all of a portal.
                if (!portal(l, p.below()) && !portal(l, p.west()) && !portal(l, p.north())) out.add(p);
            }
        }
        return out;
    }

    private static boolean portal(ClientLevel l, BlockPos p) {
        return l.getBlockState(p).is(Blocks.NETHER_PORTAL);
    }

    /** Portals on the other side come and go, so the answer is only good for a while. */
    void ask(Portal p) {
        long now = System.currentTimeMillis();
        if (now - p.asked < 5000) return;
        p.asked = now;
        Land.portal(p.world, p.x, p.y, p.z);
    }

    void answer(String world, int x, int y, int z, String to, int toX, int toY, int toZ, boolean builds) {
        for (Portal p : all) {
            if (!p.world.equals(world) || p.x != x || p.y != y || p.z != z) continue;
            if (to == null) all.remove(p);
            p.to = to;
            p.toX = toX;
            p.toY = toY;
            p.toZ = toZ;
            p.builds = builds;
            save();
            return;
        }
    }

    private void save() {
        try {
            Disk.write(file, GSON.toJson(all).getBytes(StandardCharsets.UTF_8));
        } catch (IOException e) {
            Suite.LOG.error("Cannot save the portals", e);
        }
    }
}
