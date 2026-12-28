package voxspire;

import com.mojang.blaze3d.platform.NativeImage;
import com.mojang.blaze3d.vertex.PoseStack;
import java.io.IOException;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.client.Minecraft;
import net.minecraft.client.model.Model;
import net.minecraft.client.renderer.SubmitNodeCollector;
import net.minecraft.client.renderer.entity.LivingEntityRenderer;
import net.minecraft.client.renderer.entity.state.LivingEntityRenderState;
import net.minecraft.client.renderer.state.level.CameraRenderState;
import net.minecraft.client.renderer.texture.DynamicTexture;
import net.minecraft.resources.Identifier;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.LivingEntity;
import org.joml.Vector3f;

/** Small pictures of mobs' faces, drawn from the models and textures the game has loaded. */
final class Faces {
    /** The head itself is drawn HEAD wide, which leaves room for horns and ears around it. */
    private static final int SIZE = 48, RIM = 2, HEAD = 28;
    /** How much larger than the head the picture is. */
    static final float ROOM = SIZE / (HEAD + 2f * RIM);

    private record Look(EntityType<?> type, boolean baby, Identifier texture) {}

    /** One side of a box as seen from the front: corners on the picture, their depth, and their places in the texture. */
    private record Side(Vector3f[] at, float[] u, float[] v) {}

    /** null for those that have no picture. */
    private static final Map<Look, Identifier> PICTURES = new HashMap<>();
    /** Finding out how a mob looks takes a moment, so it is remembered for a while. */
    private static final Map<Entity, Look> SEEN = new HashMap<>();
    private static int made;

    private Faces() {}

    /** Mobs can change their looks. */
    static void forget() {
        SEEN.clear();
    }

    static void frame() {
        made = 0;
    }

    /** The face of a mob, or null if there is none, or none yet. */
    static Identifier of(LivingEntity e) {
        Look l = SEEN.get(e);
        if (l != null && PICTURES.containsKey(l)) return PICTURES.get(l);
        // A crowd may take a few pictures to be drawn.
        if (made > 1000) return null;
        try {
            if (!(Minecraft.getInstance().getEntityRenderDispatcher().getRenderer(e) instanceof LivingEntityRenderer<?, ?, ?> r)) return null;
            return of(e, r);
        } catch (RuntimeException | IOException x) {
            Suite.LOG.warn("No picture of {}", e.getType(), x);
            // Once is enough to say so.
            Look bad = SEEN.computeIfAbsent(e, k -> new Look(e.getType(), false, null));
            PICTURES.put(bad, null);
            return null;
        }
    }

    @SuppressWarnings({ "unchecked", "rawtypes" })
    private static Identifier of(LivingEntity e, LivingEntityRenderer r) throws IOException {
        made++;
        var state = (LivingEntityRenderState) r.createRenderState(e, 1);
        Look l = new Look(e.getType(), state.isBaby, r.getTextureLocation(state));
        SEEN.put(e, l);
        if (PICTURES.containsKey(l)) return PICTURES.get(l);
        made += 500;
        // The renderer chooses the model while it draws, so it draws once into nothing.
        Model<?>[] model = new Model<?>[1];
        var nothing = new SubmitNodeCollector[1];
        nothing[0] = (SubmitNodeCollector) Proxy.newProxyInstance(Faces.class.getClassLoader(), new Class<?>[] { SubmitNodeCollector.class }, (p, m, a) -> {
            if (m.getName().equals("submitModel") && model[0] == null) model[0] = (Model<?>) a[0];
            return m.getName().equals("order") ? nothing[0] : null;
        });
        r.submit(state, new PoseStack(), nothing[0], new CameraRenderState());
        Identifier id = model[0] == null ? null : picture(model[0], l.texture);
        PICTURES.put(l, id);
        return id;
    }

    private static Identifier picture(Model<?> model, Identifier texture) throws IOException {
        List<Side> head = new ArrayList<>(), all = new ArrayList<>();
        model.resetPose();
        model.root().visit(new PoseStack(), (pose, path, n, cube) -> {
            boolean in = Arrays.stream(path.split("/")).anyMatch(s -> s.equals("head") || s.equals("head_parts") || s.equals("center_head"));
            for (var p : cube.polygons) {
                var c = p.vertices();
                if (c.length != 4) continue;
                Vector3f[] at = new Vector3f[4];
                float[] u = new float[4], v = new float[4];
                for (int i = 0; i < 4; i++) {
                    at[i] = pose.pose().transformPosition(c[i].worldX(), c[i].worldY(), c[i].worldZ(), new Vector3f());
                    u[i] = c[i].u();
                    v[i] = c[i].v();
                }
                Side s = new Side(at, u, v);
                all.add(s);
                if (in) head.add(s);
            }
        });
        var files = Minecraft.getInstance().getResourceManager();
        var file = files.getResource(texture);
        if (file.isEmpty() || all.isEmpty()) return null;
        int[] out;
        float[] fit = new float[3];
        try (var in = file.get().open(); NativeImage skin = NativeImage.read(in)) {
            out = draw(head.isEmpty() ? all : head, skin, fit);
            if (out == null) return null;
        }
        var eyes = files.getResource(texture.withPath(p -> p.replace(".png", "_eyes.png")));
        if (eyes.isPresent()) try (var in = eyes.get().open(); NativeImage skin = NativeImage.read(in)) {
            int[] o = draw(head.isEmpty() ? all : head, skin, fit[0], fit[1], fit[2], new float[4]);
            for (int i = 0; o != null && i < o.length; i++) if (o[i] != 0) out[i] = o[i];
        }
        var t = new DynamicTexture(() -> "Voxspire Suite map face", SIZE, SIZE, false);
        for (int i = 0; i < out.length; i++) t.getPixels().setPixel(i % SIZE, i / SIZE, out[i] != 0 ? out[i] : rim(out, i) ? Canvas.INK : 0);
        t.upload();
        Identifier id = Identifier.fromNamespaceAndPath("voxspire", "face/" + PICTURES.size());
        Minecraft.getInstance().getTextureManager().register(id, t);
        return id;
    }

    private static boolean rim(int[] a, int i) {
        int x = i % SIZE, y = i / SIZE;
        for (int dy = -RIM; dy <= RIM; dy++) for (int dx = -RIM; dx <= RIM; dx++) {
            int nx = x + dx, ny = y + dy;
            if (nx >= 0 && ny >= 0 && nx < SIZE && ny < SIZE && a[ny * SIZE + nx] != 0) return true;
        }
        return false;
    }

    /**
     * Models look towards smaller z, and their y grows downwards, as on a picture.
     * `fit` receives the middle of what can be seen and the scale.
     */
    private static int[] draw(List<Side> sides, NativeImage skin, float[] fit) {
        float l = Float.MAX_VALUE, t = l, r = -l, b = -l, main = 0;
        for (Side s : sides) {
            for (Vector3f p : s.at) {
                l = Math.min(l, p.x);
                r = Math.max(r, p.x);
                t = Math.min(t, p.y);
                b = Math.max(b, p.y);
            }
            float area = Math.abs((s.at[1].x - s.at[0].x) * (s.at[3].y - s.at[0].y) - (s.at[1].y - s.at[0].y) * (s.at[3].x - s.at[0].x));
            if (area > main && solid(s, skin)) main = area;
        }
        // Hats and wings can be mostly transparent, so what can be seen decides.
        float[] seen = new float[4];
        if (draw(sides, skin, (l + r) / 2, (t + b) / 2, (SIZE - 2 * RIM) / Math.max(r - l, b - t), seen) == null) return null;
        float all = (SIZE - 2 * RIM) / Math.max(seen[2] - seen[0], seen[3] - seen[1]);
        // Magma cubes are made of slices around a small core, none of which is a head.
        float whole = (seen[2] - seen[0]) * (seen[3] - seen[1]);
        if (main < whole / 3) main = whole;
        fit[0] = (seen[0] + seen[2]) / 2;
        fit[1] = (seen[1] + seen[3]) / 2;
        // Heads are equally large whatever sticks out of them, as long as that fits.
        fit[2] = main > 0 ? Math.min(all, HEAD / (float) Math.sqrt(main)) : all;
        return draw(sides, skin, fit[0], fit[1], fit[2], new float[4]);
    }

    private static int texel(NativeImage skin, float u, float v) {
        return skin.getPixel(Math.floorMod((int) (u * skin.getWidth()), skin.getWidth()), Math.floorMod((int) (v * skin.getHeight()), skin.getHeight()));
    }

    /** Whether most of a side can be seen. */
    private static boolean solid(Side s, NativeImage skin) {
        int n = 0;
        for (int i = 0; i < 64; i++) {
            float m = (i % 8 + .5f) / 8, k = (i / 8 + .5f) / 8;
            if (texel(skin, s.u[0] + m * (s.u[1] - s.u[0]) + k * (s.u[3] - s.u[0]), s.v[0] + m * (s.v[1] - s.v[0]) + k * (s.v[3] - s.v[0])) >>> 24 >= 30) n++;
        }
        return n > 32;
    }

    /** Draws with the given point in the middle. `seen` receives left, top, right and bottom of what is not transparent. */
    private static int[] draw(List<Side> sides, NativeImage skin, float midX, float midY, float scale, float[] seen) {
        float left = SIZE / 2f - midX * scale, top = SIZE / 2f - midY * scale;
        if (!Float.isFinite(scale)) return null;
        int[] out = new int[SIZE * SIZE];
        float[] depth = new float[out.length];
        Arrays.fill(depth, Float.MAX_VALUE);
        int x0 = SIZE, y0 = SIZE, x1 = -1, y1 = -1;
        for (Side s : sides) {
            Vector3f o = s.at[0], a = new Vector3f(s.at[1]).sub(o), c = new Vector3f(s.at[3]).sub(o);
            float det = (a.x * c.y - a.y * c.x) * scale * scale;
            // Seen from its edge.
            if (Math.abs(det) < .01f) continue;
            for (int i = 0; i < out.length; i++) {
                float x = (i % SIZE + .5f - left) / scale - o.x, y = (i / SIZE + .5f - top) / scale - o.y, d = a.x * c.y - a.y * c.x;
                float m = (x * c.y - y * c.x) / d, n = (a.x * y - a.y * x) / d;
                if (m < 0 || n < 0 || m > 1 || n > 1) continue;
                float z = o.z + m * a.z + n * c.z;
                if (z >= depth[i]) continue;
                float u = s.u[0] + m * (s.u[1] - s.u[0]) + n * (s.u[3] - s.u[0]), v = s.v[0] + m * (s.v[1] - s.v[0]) + n * (s.v[3] - s.v[0]);
                int colour = texel(skin, u, v);
                if (colour >>> 24 < 30) continue;
                out[i] = colour | 0xFF000000;
                depth[i] = z;
                x0 = Math.min(x0, i % SIZE);
                x1 = Math.max(x1, i % SIZE);
                y0 = Math.min(y0, i / SIZE);
                y1 = Math.max(y1, i / SIZE);
            }
        }
        if (x1 < 0) return null;
        seen[0] = (x0 - left) / scale;
        seen[1] = (y0 - top) / scale;
        seen[2] = (x1 + 1 - left) / scale;
        seen[3] = (y1 + 1 - top) / scale;
        return out;
    }
}
