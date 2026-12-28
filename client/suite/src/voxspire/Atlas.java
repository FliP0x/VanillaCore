package voxspire;

import com.mojang.blaze3d.platform.NativeImage;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;
import java.util.zip.DeflaterOutputStream;
import java.util.zip.InflaterInputStream;
import net.minecraft.client.Minecraft;
import net.minecraft.client.renderer.texture.DynamicTexture;
import net.minecraft.resources.Identifier;

/** Everything seen so far in one world: squares of 512 by 512 blocks, for each dimension and each level of caves. */
final class Atlas {
    static final int SIZE = 512, SURFACE = Integer.MAX_VALUE;
    /** Squares kept in memory. Those out of use for longest leave first. */
    private static final int MOST = 160;
    private static final int MAGIC = 0x56434D31;

    /** A dimension, and the height in sections of the caves or SURFACE. */
    record Key(String world, int level, int x, int z) {}

    static final class Square {
        final int[] px = new int[SIZE * SIZE];
        final Identifier id;
        private DynamicTexture texture;
        private CompletableFuture<int[]> file;
        private boolean changed, unsaved;
        private long used;

        private Square(Identifier id) {
            this.id = id;
        }

        void set(int x, int z, int colour) {
            int i = (z & SIZE - 1) * SIZE + (x & SIZE - 1);
            if (px[i] == colour) return;
            px[i] = colour;
            changed = unsaved = true;
        }
    }

    private static final ExecutorService DISK = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "Voxspire Suite map Files");
        t.setDaemon(true);
        return t;
    });
    private static int next;

    private final Path folder;
    private final Map<Key, Square> squares = new HashMap<>();
    private long time;
    private int uploads;

    Atlas(Path folder) {
        this.folder = folder;
    }

    private Path file(Key k) {
        String level = k.level == SURFACE ? "surface" : "caves" + k.level;
        return folder.resolve(Disk.safe(k.world)).resolve(level).resolve(k.x + "_" + k.z + ".map");
    }

    /** The square, which may still be on its way from the disk. */
    Square get(Key k) {
        Square s = squares.get(k);
        if (s == null) {
            squares.put(k, s = new Square(Identifier.fromNamespaceAndPath("voxspire", "square/" + next++)));
            Path f = file(k);
            s.file = CompletableFuture.supplyAsync(() -> read(f), DISK);
        }
        s.used = time;
        return s;
    }

    /** A square to draw, or null as long as there is nothing to see. */
    Square shown(Key k) {
        Square s = get(k);
        if (s.file != null && s.file.isDone()) {
            arrive(s);
        }
        // A few in each frame, so that nothing stutters.
        if (s.changed && uploads < 3) {
            uploads++;
            s.changed = false;
            if (s.texture == null) {
                s.texture = new DynamicTexture(() -> "Voxspire Suite map", SIZE, SIZE, false);
                Minecraft.getInstance().getTextureManager().register(s.id, s.texture);
            }
            NativeImage i = s.texture.getPixels();
            for (int z = 0; z < SIZE; z++) for (int x = 0; x < SIZE; x++) i.setPixel(x, z, s.px[z * SIZE + x]);
            s.texture.upload();
        }
        return s.texture == null ? null : s;
    }

    /** Once in each frame. */
    void frame() {
        uploads = 0;
    }

    /** Once in each tick. */
    void tick() {
        time++;
        if (time % 600 == 0) save();
        while (squares.size() > MOST) {
            var oldest = squares.entrySet().stream().filter(e -> e.getValue().used < time - 40 && e.getValue().file == null)
                    .min(java.util.Comparator.comparingLong(e -> e.getValue().used)).orElse(null);
            if (oldest == null) return;
            store(oldest.getKey(), oldest.getValue());
            drop(oldest.getValue());
            squares.remove(oldest.getKey());
        }
    }

    private void store(Key k, Square s) {
        // Without what the disk has, saving would lose it.
        if (s.file != null) arrive(s);
        if (!s.unsaved) return;
        s.unsaved = false;
        int[] px = s.px.clone();
        Path f = file(k);
        DISK.execute(() -> write(f, px));
    }

    /** Adds what the disk has. What was seen since then is newer. */
    private static void arrive(Square s) {
        int[] old = s.file.join();
        s.file = null;
        if (old != null) for (int i = 0; i < old.length; i++) if (s.px[i] == 0) s.px[i] = old[i];
        s.changed = true;
    }

    void save() {
        squares.forEach(this::store);
    }

    /** Saves everything and waits for it. */
    void close() {
        save();
        squares.values().forEach(Atlas::drop);
        squares.clear();
        try {
            CompletableFuture.runAsync(() -> {}, DISK).get(20, TimeUnit.SECONDS);
        } catch (Exception e) {
            Suite.LOG.warn("The map may not be saved completely", e);
        }
    }

    private static void drop(Square s) {
        // This closes the texture, too.
        if (s.texture != null) Minecraft.getInstance().getTextureManager().release(s.id);
        s.texture = null;
    }

    private static int[] read(Path f) {
        if (!Files.exists(f)) return null;
        try (var in = new DataInputStream(new ByteArrayInputStream(Files.readAllBytes(f)))) {
            if (in.readInt() != MAGIC) throw new IOException("not a map");
            byte[] all = new InflaterInputStream(in).readNBytes(SIZE * SIZE * 4);
            if (all.length != SIZE * SIZE * 4) throw new IOException("cut off");
            int[] px = new int[SIZE * SIZE];
            ByteBuffer.wrap(all).asIntBuffer().get(px);
            return px;
        } catch (IOException e) {
            Suite.LOG.warn("{} cannot be read; this part of the map starts anew, and the file is kept as .broken", f, e);
            try {
                Files.move(f, f.resolveSibling(f.getFileName() + ".broken"), java.nio.file.StandardCopyOption.REPLACE_EXISTING);
            } catch (IOException e2) {
                Suite.LOG.warn("nor renamed", e2);
            }
            return null;
        }
    }

    private static void write(Path f, int[] px) {
        try {
            var out = new ByteArrayOutputStream(1 << 18);
            new DataOutputStream(out).writeInt(MAGIC);
            ByteBuffer all = ByteBuffer.allocate(px.length * 4);
            all.asIntBuffer().put(px);
            try (var z = new DeflaterOutputStream(out)) {
                z.write(all.array());
            }
            Disk.write(f, out.toByteArray());
        } catch (IOException e) {
            Suite.LOG.error("CANNOT SAVE THE MAP {}", f, e);
        }
    }
}
