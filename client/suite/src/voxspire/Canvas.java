package voxspire;

import com.mojang.blaze3d.platform.NativeImage;
import java.util.function.ToIntFunction;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.PlayerFaceExtractor;
import net.minecraft.client.player.AbstractClientPlayer;
import net.minecraft.client.renderer.RenderPipelines;
import net.minecraft.client.renderer.texture.DynamicTexture;
import net.minecraft.resources.Identifier;
import net.minecraft.util.Mth;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.entity.monster.Enemy;
import net.minecraft.world.entity.player.Player;

/** A part of the map on the screen. Both maps are drawn with this. */
final class Canvas {
    static final int INK = 0xFF1B2028, ACCENT = 0xFF3FB8AF, PAPER = 0xF0242A33, TEXT = 0xFFE9EDF2, FAINT = 0xFF9AA5B1;
    private static Identifier dot, arrow, flag, gate, skull;

    final GuiGraphicsExtractor g;
    /** The middle of the picture, on the screen and in the world. */
    final float midX, midY;
    final double x, z;
    final int width, height;
    /** Pixels for each block, and how far the picture is turned. */
    final float zoom, turn;
    private final Minecraft m = Minecraft.getInstance();

    Canvas(GuiGraphicsExtractor g, int left, int top, int width, int height, double x, double z, float zoom, float turn) {
        this.g = g;
        this.width = width;
        this.height = height;
        this.x = x;
        this.z = z;
        this.zoom = zoom;
        this.turn = turn;
        midX = left + width / 2f;
        midY = top + height / 2f;
    }

    /** Where a place is on the screen. */
    float[] at(double bx, double bz) {
        double dx = (bx - x) * zoom, dz = (bz - z) * zoom, c = Math.cos(turn), s = Math.sin(turn);
        return new float[] { (float) (midX + dx * c - dz * s), (float) (midY + dx * s + dz * c) };
    }

    /** How far the corners are away, in blocks. */
    private double reach() {
        return (turn == 0 ? Math.max(width, height) / 2.0 : Math.hypot(width, height) / 2) / zoom + 1;
    }

    /** From now on, one unit is one block and the origin is the block in the middle. */
    private void intoWorld() {
        g.pose().pushMatrix();
        g.pose().translate(midX, midY);
        g.pose().rotate(turn);
        g.pose().scale(zoom, zoom);
        g.pose().translate((float) (Math.floor(x) - x), (float) (Math.floor(z) - z));
    }

    void land(String world, int level, int tint) {
        double r = reach();
        int ox = Mth.floor(x), oz = Mth.floor(z);
        intoWorld();
        for (int sx = Mth.floor(x - r) >> 9; sx <= Mth.floor(x + r) >> 9; sx++) for (int sz = Mth.floor(z - r) >> 9; sz <= Mth.floor(z + r) >> 9; sz++) {
            var s = Suite.atlas.shown(new Atlas.Key(world, level, sx, sz));
            if (s != null) g.blit(RenderPipelines.GUI_TEXTURED, s.id, (sx << 9) - ox, (sz << 9) - oz, 0, 0, 512, 512, 512, 512, tint);
        }
        g.pose().popMatrix();
    }

    void claims(String world) {
        double r = reach();
        int ox = Mth.floor(x), oz = Mth.floor(z);
        // Lines stay as thin as one pixel.
        intoWorld();
        for (int cx = Mth.floor(x - r) >> 4; cx <= Mth.floor(x + r) >> 4; cx++) for (int cz = Mth.floor(z - r) >> 4; cz <= Mth.floor(z + r) >> 4; cz++) {
            Land.Claim c = Land.at(world, cx, cz);
            if (c == null) continue;
            int l = (cx << 4) - ox, t = (cz << 4) - oz, rgb = c.colour() & 0xFFFFFF, edge = 0xD0000000 | rgb, w = Math.max(1, Math.round(1 / zoom));
            g.fill(l, t, l + 16, t + 16, (c.forced() ? 0x70000000 : 0x48000000) | rgb);
            if (other(c, world, cx, cz - 1)) g.fill(l, t, l + 16, t + w, edge);
            if (other(c, world, cx, cz + 1)) g.fill(l, t + 16 - w, l + 16, t + 16, edge);
            if (other(c, world, cx - 1, cz)) g.fill(l, t, l + w, t + 16, edge);
            if (other(c, world, cx + 1, cz)) g.fill(l + 16 - w, t, l + 16, t + 16, edge);
        }
        g.pose().popMatrix();
    }

    private static boolean other(Land.Claim c, String world, int x, int z) {
        Land.Claim o = Land.at(world, x, z);
        return o == null || !o.owner().equals(c.owner());
    }

    void area(int x0, int z0, int x1, int z1, int colour) {
        int ox = Mth.floor(x), oz = Mth.floor(z);
        intoWorld();
        g.fill(x0 - ox, z0 - oz, x1 - ox, z1 - oz, colour);
        g.pose().popMatrix();
    }

    void entities(float part, float size, boolean names) {
        Settings s = Suite.settings;
        boolean faces = s.faces();
        Faces.frame();
        for (Entity e : m.level.entitiesForRendering()) {
            if (e == m.player || e.isInvisible()) continue;
            int c;
            if (e instanceof Player) c = s.players ? 0xFFFFFFFF : 0;
            else if (e instanceof Enemy) c = s.monsters ? 0xFFF0524F : 0;
            else if (e instanceof LivingEntity l && !(e instanceof net.minecraft.world.entity.decoration.ArmorStand)) c = s.animals && l.isAlive() ? 0xFF7BD88F : 0;
            else c = s.items && e instanceof ItemEntity ? 0xFF6CB6FF : 0;
            if (c == 0) continue;
            var p = e.getPosition(part);
            float[] at = at(p.x, p.z);
            if (outside(at, 0)) continue;
            // Those above or below are faint, and those in other caves would only confuse.
            double dy = Math.abs(p.y - m.player.getY());
            if (dy > 32) continue;
            int alpha = dy < 10 ? 255 : (int) Math.max(70, 255 - (dy - 10) * 8);
            float d = e instanceof Player ? size * 1.4f : e instanceof ItemEntity ? size * .6f : size;
            if (!faces || !face(e, at, size * 2, alpha << 24 | 0xFFFFFF)) sprite(dot(), at[0], at[1], d, 0, alpha << 24 | c & 0xFFFFFF);
            else d = size * 2;
            if (names && e instanceof Player) label(e.getName().getString(), at[0], at[1] + d / 2 + 2, TEXT);
        }
    }

    /** Draws who it is, if there is a picture of them. */
    private boolean face(Entity e, float[] at, float size, int tint) {
        if (e instanceof AbstractClientPlayer p) {
            g.pose().pushMatrix();
            g.pose().translate(at[0], at[1]);
            g.pose().scale(size / 10, size / 10);
            g.fill(-5, -5, 5, 5, tint & 0xFF000000 | INK & 0xFFFFFF);
            PlayerFaceExtractor.extractRenderState(g, p.getSkin(), -4, -4, 8, tint);
            g.pose().popMatrix();
            return true;
        }
        if (e instanceof ItemEntity i) {
            g.pose().pushMatrix();
            g.pose().translate(at[0], at[1]);
            g.pose().scale(size / 20, size / 20);
            g.fakeItem(i.getItem(), -8, -8);
            g.pose().popMatrix();
            return true;
        }
        Identifier id = e instanceof LivingEntity l ? Faces.of(l) : null;
        if (id != null) sprite(id, at[0], at[1], size * Faces.ROOM, 0, tint);
        return id != null;
    }

    /** Party members wherever they are, also those too far away to be seen. */
    void party(String world, boolean keepIn) {
        if (!Suite.settings.players || !Suite.settings.parties) return;
        boolean faces = Suite.settings.faces();
        for (Land.Member o : Land.party) {
            if (o.world() == null || !o.world().equals(world) || o.id().equals(m.player.getUUID().toString())) continue;
            var near = m.level.getPlayerByUUID(java.util.UUID.fromString(o.id()));
            float[] at = near == null ? at(o.x(), o.z()) : at(near.getX(), near.getZ());
            if (keepIn) hold(at, 5);
            else if (outside(at, 0)) continue;
            if (near == null || !faces || !face(near, at, 10, 0xFFFFFFFF)) sprite(dot(), at[0], at[1], 8, 0, ACCENT);
            if (!keepIn) label(o.name(), at[0], at[1] + 6, ACCENT);
        }
    }

    void markers(String world, boolean keepIn) {
        for (Markers.Marker k : Suite.markers.shown(world)) {
            float[] at = at(k.x + .5, k.z + .5);
            if (keepIn) hold(at, 5);
            else if (outside(at, 0)) continue;
            if (k.death) {
                // The picture says it all.
                sprite(skull(), at[0], at[1], keepIn ? 11 : 15, 0, k.left != null && k.left.isEmpty() ? 0x80FFFFFF : 0xFFFFFFFF);
                continue;
            }
            sprite(flag(), at[0], at[1], keepIn ? 9 : 12, 0, k.colour);
            // A ring for what comes from others.
            if (k.shared != 0) sprite(dot(), at[0], at[1], keepIn ? 3 : 4, 0, ACCENT);
            if (!keepIn) label(k.by == null ? k.name : k.name + " (" + k.by + ")", at[0], at[1] + 8, TEXT);
        }
    }

    /** Which chunks take the server's time, from green to red. */
    void heat(String world) {
        var hot = Land.heatOf(world);
        if (hot.isEmpty()) return;
        double r = reach();
        int ox = Mth.floor(x), oz = Mth.floor(z);
        intoWorld();
        hot.forEach((c, h) -> {
            int cx = net.minecraft.world.level.ChunkPos.getX(c), cz = net.minecraft.world.level.ChunkPos.getZ(c), l = (cx << 4) - ox, t = (cz << 4) - oz;
            if (h.cost() < 10 || Math.abs(l) > r + 16 || Math.abs(t) > r + 16) return;
            // From a hundredth of a millisecond to ten, each step ten times the one before.
            double v = Math.clamp(Math.log10(h.cost() / 10) / 3, 0, 1);
            int red = (int) (255 * Math.min(1, v * 2)), green = (int) (220 * Math.min(1, 2 - v * 2));
            g.fill(l, t, l + 16, t + 16, (int) (60 + 130 * v) << 24 | red << 16 | green << 8 | 40);
        });
        g.pose().popMatrix();
    }

    /** Chests that were searched for. */
    void found(String world) {
        for (var p : Finder.lit(world)) {
            float[] at = at(p.getX() + .5, p.getZ() + .5);
            if (!outside(at, 0)) sprite(dot(), at[0], at[1], 8, 0, 0xFFFFC83D);
        }
    }

    /** The marker under the mouse, if there is one. */
    Markers.Marker markerAt(String world, double sx, double sy) {
        for (Markers.Marker k : Suite.markers.shown(world)) {
            float[] at = at(k.x + .5, k.z + .5);
            if (Math.hypot(at[0] - sx, at[1] - sy) < 8) return k;
        }
        return null;
    }

    void portals(String world, float size) {
        if (Suite.settings.portals) for (Portals.Portal p : Suite.portals.all) {
            float[] at = at(p.x + .5, p.z + .5);
            if (p.world.equals(world) && !outside(at, 0)) sprite(gate(), at[0], at[1], size, 0, 0xFFFFFFFF);
        }
    }

    /** Waystones, and structures the player has been in. */
    void places(String world, boolean small) {
        if (!Suite.settings.places) return;
        for (Places.Seen s : Places.seen) {
            float[] at = at(s.x() + .5, s.z() + .5);
            if (s.world().equals(world) && !outside(at, 4)) picture(Places.icon(s.kind()), at, small ? .5f : .75f);
        }
        for (Places.Stone s : Places.stones) {
            float[] at = at(s.x() + .5, s.z() + .5);
            if (!s.world().equals(world) || outside(at, 4)) continue;
            sprite(dot(), at[0], at[1], small ? 14 : 20, 0, ACCENT);
            picture(Places.STONE, at, small ? .5f : .75f);
            if (!small) label(s.name(), at[0], at[1] + 11, TEXT);
        }
    }

    private void picture(net.minecraft.world.item.ItemStack s, float[] at, float size) {
        g.pose().pushMatrix();
        g.pose().translate(at[0], at[1]);
        g.pose().scale(size, size);
        g.item(s, -8, -8);
        g.pose().popMatrix();
    }

    Places.Stone stoneAt(String world, double sx, double sy) {
        if (Suite.settings.places) for (Places.Stone s : Places.stones) {
            float[] at = at(s.x() + .5, s.z() + .5);
            if (s.world().equals(world) && Math.hypot(at[0] - sx, at[1] - sy) < 10) return s;
        }
        return null;
    }

    Places.Seen seenAt(String world, double sx, double sy) {
        if (Suite.settings.places) for (Places.Seen s : Places.seen) {
            float[] at = at(s.x() + .5, s.z() + .5);
            if (s.world().equals(world) && Math.hypot(at[0] - sx, at[1] - sy) < 8) return s;
        }
        return null;
    }

    Portals.Portal portalAt(String world, double sx, double sy) {
        if (Suite.settings.portals) for (Portals.Portal p : Suite.portals.all) {
            float[] at = at(p.x + .5, p.z + .5);
            if (p.world.equals(world) && Math.hypot(at[0] - sx, at[1] - sy) < 8) return p;
        }
        return null;
    }

    /** The player under the mouse, also a member of the party far away. */
    String playerAt(String world, double sx, double sy) {
        for (Land.Member o : Land.party) {
            if (o.world() == null || !o.world().equals(world) || o.id().equals(m.player.getUUID().toString())) continue;
            float[] at = at(o.x(), o.z());
            if (Math.hypot(at[0] - sx, at[1] - sy) < 8) return o.name();
        }
        if (world.equals(Suite.worldName(m.level))) for (Player p : m.level.players()) {
            float[] at = at(p.getX(), p.getZ());
            if (p != m.player && Math.hypot(at[0] - sx, at[1] - sy) < 8) return p.getGameProfile().name();
        }
        return null;
    }

    void self(float part) {
        var p = m.player.getPosition(part);
        float[] at = at(p.x, p.z);
        if (!outside(at, 0)) sprite(arrow(), at[0], at[1], 11, (float) Math.toRadians(m.player.getViewYRot(part) + 180) + turn, 0xFFFFFFFF);
    }

    boolean outside(float[] at, float margin) {
        return Math.abs(at[0] - midX) > width / 2f - margin || Math.abs(at[1] - midY) > height / 2f - margin;
    }

    /** Moves something that lies outside to the edge, in its direction. */
    private void hold(float[] at, float margin) {
        float dx = at[0] - midX, dy = at[1] - midY, by = Math.max(Math.abs(dx) / (width / 2f - margin), Math.abs(dy) / (height / 2f - margin));
        if (by <= 1) return;
        at[0] = midX + dx / by;
        at[1] = midY + dy / by;
    }

    /** Behind lists, as grey words are hard to read before a bright sky. */
    static void panel(GuiGraphicsExtractor g, int l, int t, int r, int b) {
        g.fill(l, t, r, b, 0xB0181D24);
        g.outline(l, t, r - l, b - t, 0x603FB8AF);
    }

    void label(String text, float cx, float top, int colour) {
        label(g, text, cx, top, colour);
    }

    static void label(GuiGraphicsExtractor g, String text, float cx, float top, int colour) {
        var font = Minecraft.getInstance().font;
        int w = font.width(text);
        g.pose().pushMatrix();
        g.pose().translate(cx - w / 2f, top);
        g.fill(-2, -1, w + 2, 9, 0x90000000);
        g.text(font, text, 0, 0, colour, false);
        g.pose().popMatrix();
    }

    static void sprite(GuiGraphicsExtractor g, Identifier id, float cx, float cy, float size, float turn, int colour) {
        g.pose().pushMatrix();
        g.pose().translate(cx, cy);
        g.pose().rotate(turn);
        g.pose().scale(size / 32, size / 32);
        g.blit(RenderPipelines.GUI_TEXTURED, id, -16, -16, 0, 0, 32, 32, 32, 32, colour);
        g.pose().popMatrix();
    }

    private void sprite(Identifier id, float cx, float cy, float size, float turn, int colour) {
        sprite(g, id, cx, cy, size, turn, colour);
    }

    static Identifier dot() {
        return dot != null ? dot : (dot = paint("dot", i -> {
            double r = Math.hypot(i % 32 - 15.5, i / 32 - 15.5);
            return r < 11 ? 0xFFFFFFFF : r < 15.5 ? INK : 0;
        }));
    }

    /** Points north. */
    static Identifier arrow() {
        return arrow != null ? arrow : (arrow = paint("arrow", i -> {
            double x = Math.abs(i % 32 - 15.5), y = i / 32;
            boolean in = y > 5 && y < 26 && x < (y - 4) * .5 && y - 26 < -(8 - x * .75), rim = y > 1 && y < 30 && x < (y - 1) * .56 + .8 && y - 30 < -(7 - x * .75);
            return in ? 0xFFFFFFFF : rim ? INK : 0;
        }));
    }

    /** A drop that stands on its place, though it is drawn around its middle. */
    static Identifier flag() {
        return flag != null ? flag : (flag = paint("flag", i -> {
            double x = Math.abs(i % 32 - 15.5), y = Math.abs(i / 32 - 15.5), r = x + y;
            return r < 3.5 ? INK : r < 11.5 ? 0xFFFFFFFF : r < 15.5 ? INK : 0;
        }));
    }

    /** A dark frame with something purple in it. */
    static Identifier gate() {
        return gate != null ? gate : (gate = paint("gate", i -> {
            double x = Math.abs(i % 32 - 15.5), y = Math.abs(i / 32 - 15.5);
            return x < 5.5 && y < 9.5 ? 0xFFA45BF0 : x < 9.5 && y < 13.5 ? 0xFF2A1F3D : x < 11 && y < 15 ? 0xFFD9CCF2 : 0;
        }));
    }

    static Identifier skull() {
        return skull != null ? skull : (skull = paint("skull", i -> {
            double x = Math.abs(i % 32 - 15.5), y = i / 32;
            boolean head = Math.hypot(x / 11.5, (y - 12) / 10.5) < 1 && y < 20, jaw = x < 6.8 && y >= 18 && y < 27;
            boolean eye = Math.hypot(x - 5, y - 13) < 3.4, nose = x < 1.6 && y > 16.5 && y < 20, gap = y > 21.5 && y < 27 && (x < .8 || x > 3 && x < 4.4);
            if ((head || jaw) && !eye && !nose && !gap) return 0xFFF1EFE6;
            boolean rim = Math.hypot(x / 14, (y - 12) / 13) < 1 && y < 23 || x < 9.5 && y >= 18 && y < 30;
            return rim ? INK : 0;
        }));
    }

    private static Identifier paint(String name, ToIntFunction<Integer> f) {
        DynamicTexture t = new DynamicTexture(() -> "Voxspire Suite map " + name, 32, 32, false);
        NativeImage i = t.getPixels();
        for (int n = 0; n < 1024; n++) i.setPixel(n % 32, n / 32, f.applyAsInt(n));
        t.upload();
        Identifier id = Identifier.fromNamespaceAndPath("voxspire", name);
        Minecraft.getInstance().getTextureManager().register(id, t);
        return id;
    }
}
