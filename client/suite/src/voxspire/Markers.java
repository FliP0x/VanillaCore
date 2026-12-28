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

/** Places the player wants to find again. */
final class Markers {
    static final int[] COLOURS = { 0xFFE5484D, 0xFFF2994A, 0xFFF2C94C, 0xFF6FCF97, 0xFF3FB8AF, 0xFF56A8F5, 0xFF9B7BEA, 0xFFEB7BC0, 0xFFE8E8E8 };
    private static final int DEATHS = 3;
    private static final Gson GSON = new GsonBuilder().setPrettyPrinting().create();

    static final class Marker {
        String name, world;
        int x, y, z, colour;
        boolean hidden, death;
        /** The arrow on the screen points to it. */
        boolean followed;
        /** For markers of the party: the server's number, who shared it, and whether this player may remove it. */
        transient int shared;
        transient String by;
        transient boolean removable;

        /** Of a death: what still lies there, by the numbers of the items, or null if nobody knows. */
        transient java.util.Map<Integer, Integer> left;
        /** Ticks until it disappears, when that was said, and whether they are running. */
        private transient int ticks;
        private transient long said;
        private transient boolean running;

        /** How long the things there will last, or null. Nothing ages while nobody is near. */
        String time() {
            if (left == null || !Suite.settings.deathItems) return null;
            if (left.isEmpty()) return "nothing left";
            long s = Math.max(0, ticks / 20 - (running ? (System.currentTimeMillis() - said) / 1000 : 0));
            return s / 60 + ":" + (s % 60 < 10 ? "0" : "") + s % 60;
        }

        boolean ages() {
            return running;
        }

        boolean same(Marker o) {
            return x == o.x && y == o.y && z == o.z && world.equals(o.world) && name.equals(o.name);
        }
    }

    final List<Marker> all = new ArrayList<>();
    private final Path file;

    Markers(Path folder) {
        file = folder.resolve("markers.json");
        try {
            if (Files.exists(file)) {
                Marker[] read = GSON.fromJson(Files.readString(file), Marker[].class);
                if (read != null) Arrays.stream(read).filter(m -> m != null && m.name != null && m.world != null).forEach(all::add);
            }
        } catch (IOException | RuntimeException e) {
            Suite.LOG.warn("The markers cannot be read; the file is kept as markers.json.broken", e);
            try {
                Files.move(file, folder.resolve("markers.json.broken"), java.nio.file.StandardCopyOption.REPLACE_EXISTING);
            } catch (IOException e2) {
                Suite.LOG.warn("nor renamed", e2);
            }
        }
    }

    /** What the maps show in a dimension: the player's own markers, and those of the party that are not among them. */
    List<Marker> shown(String world) {
        List<Marker> l = new ArrayList<>();
        for (Marker m : all) if (!m.hidden && m.world.equals(world)) l.add(m);
        if (Suite.settings.partyMarkers && Suite.settings.parties) for (Marker m : Land.marks) if (m.world.equals(world) && all.stream().noneMatch(m::same)) l.add(m);
        return l;
    }

    /** The marker to be guided to, or null. One of the party's lasts until the game is left. */
    private Marker target;

    Marker target() {
        if (target == null) target = all.stream().filter(m -> m.followed).findFirst().orElse(null);
        // It may have been deleted since.
        if (target != null && (target.shared == 0 ? !all.contains(target) : Land.marks.stream().noneMatch(target::same))) target = null;
        return target;
    }

    boolean follows(Marker m) {
        Marker t = target();
        return t != null && t.same(m);
    }

    void follow(Marker m) {
        all.forEach(o -> o.followed = o == m);
        target = m;
        save();
    }

    Marker add(String name, String world, int x, int y, int z, int colour) {
        Marker m = new Marker();
        m.name = name;
        m.world = world;
        m.x = x;
        m.y = y;
        m.z = z;
        m.colour = colour;
        all.add(m);
        save();
        return m;
    }

    void died(String world, int x, int y, int z) {
        add("Death", world, x, y, z, 0xFFE8E8E8).death = true;
        // Only the last few.
        List<Marker> deaths = all.stream().filter(m -> m.death).toList();
        for (int i = 0; i < deaths.size() - DEATHS; i++) all.remove(deaths.get(i));
        save();
    }

    /** News about what a player lost by dying. */
    void dropped(String world, int x, int y, int z, int ticks, boolean running, java.util.Map<Integer, Integer> left) {
        for (int i = all.size() - 1; i >= 0; i--) {
            Marker m = all.get(i);
            if (!m.death || !m.world.equals(world) || Math.abs(m.x - x) + Math.abs(m.y - y) + Math.abs(m.z - z) > 6) continue;
            m.left = left;
            m.ticks = ticks;
            m.running = running;
            m.said = System.currentTimeMillis();
            var p = net.minecraft.client.Minecraft.getInstance().player;
            // Whoever has picked everything up needs no marker any longer.
            if (left.isEmpty() && p != null && Suite.settings.deathItems && p.isAlive() && world.equals(Suite.worldName(net.minecraft.client.Minecraft.getInstance().level)) && p.distanceToSqr(x + .5, y, z + .5) < 24 * 24) {
                all.remove(i);
                save();
            }
            return;
        }
    }

    void save() {
        try {
            Disk.write(file, GSON.toJson(all).getBytes(StandardCharsets.UTF_8));
        } catch (IOException e) {
            Suite.LOG.error("CANNOT SAVE THE MARKERS", e);
        }
    }
}
