package voxspire;

import net.minecraft.client.DeltaTracker;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.world.phys.Vec3;

/** The small map in a corner, and the markers in the world. */
final class Minimap {
    private Minimap() {}

    static void draw(GuiGraphicsExtractor g, DeltaTracker time) {
        Minecraft m = Minecraft.getInstance();
        if (m.player == null || m.level == null || Suite.atlas == null) return;
        // The world map has a picture of its own.
        if (m.gui.screen() instanceof MapScreen || m.debugEntries.isOverlayVisible()) return;
        Suite.atlas.frame();
        float part = time.getGameTimeDeltaPartialTick(true);
        if (Suite.settings.markersInWorld) markers(g, m, part);
        if (Suite.settings.minimap) map(g, m, part);
        guide(g, m, part);
    }

    private static void map(GuiGraphicsExtractor g, Minecraft m, float part) {
        Settings s = Suite.settings;
        int size = Math.min(s.size, Math.min(g.guiWidth(), g.guiHeight()) - 20), gap = 5;
        boolean right = s.corner == Settings.Corner.TOP_RIGHT || s.corner == Settings.Corner.BOTTOM_RIGHT, low = s.corner == Settings.Corner.BOTTOM_LEFT || s.corner == Settings.Corner.BOTTOM_RIGHT;
        int left = right ? g.guiWidth() - size - gap : gap, top = low ? g.guiHeight() - size - gap - (s.coordinates ? 12 : 0) : gap;
        // The symbols of potions are up there, too.
        if (right && !low && !Status.effects() && !m.player.getActiveEffects().isEmpty()) top += 50;
        String world = Suite.worldName(m.level);
        Vec3 p = m.player.getPosition(part);
        float turn = s.turning ? (float) Math.toRadians(180 - m.player.getViewYRot(part)) : 0;
        g.fill(left - 2, top - 2, left + size + 2, top + size + 2, Canvas.INK);
        g.outline(left - 1, top - 1, size + 2, size + 2, Canvas.ACCENT);
        Canvas c = new Canvas(g, left, top, size, size, p.x, p.z, s.zoom, turn);
        g.enableScissor(left, top, left + size, top + size);
        c.land(world, Suite.level(m), 0xFFFFFFFF);
        if (s.claims) c.claims(world);
        c.heat(world);
        c.entities(part, 5, false);
        c.places(world, true);
        c.portals(world, 9);
        c.markers(world, true);
        c.found(world);
        c.party(world, true);
        c.self(part);
        g.disableScissor();
        String[] names = { "N", "E", "S", "W" };
        for (int i = 0; i < 4; i++) {
            double a = Math.toRadians(i * 90) + turn, dx = Math.sin(a), dy = -Math.cos(a), by = Math.max(Math.abs(dx), Math.abs(dy));
            float x = (float) (left + size / 2f + dx / by * size / 2), y = (float) (top + size / 2f + dy / by * size / 2);
            g.pose().pushMatrix();
            g.pose().translate(x, y);
            g.pose().scale(.75f, .75f);
            g.fill(-5, -5, 5, 5, Canvas.INK);
            g.text(m.font, names[i], -m.font.width(names[i]) / 2, -4, i == 0 ? Canvas.ACCENT : Canvas.TEXT, false);
            g.pose().popMatrix();
        }
        if (s.coordinates) {
            var b = m.player.blockPosition();
            Canvas.label(g, b.getX() + "  " + b.getY() + "  " + b.getZ(), left + size / 2f, top + size + 6, Canvas.TEXT);
        }
    }

    /** Where the chosen marker is: an arrow, how far, and how much higher or lower. */
    private static void guide(GuiGraphicsExtractor g, Minecraft m, float part) {
        Markers.Marker k = Suite.markers.target();
        if (k == null) return;
        Settings s = Suite.settings;
        boolean right = s.minimap && (s.corner == Settings.Corner.TOP_RIGHT || s.corner == Settings.Corner.BOTTOM_RIGHT), low = s.minimap && (s.corner == Settings.Corner.BOTTOM_LEFT || s.corner == Settings.Corner.BOTTOM_RIGHT);
        int size = Math.min(s.size, Math.min(g.guiWidth(), g.guiHeight()) - 20), under = s.coordinates ? 12 : 0;
        float y = !s.minimap ? 6 : low ? g.guiHeight() - size - 5 - under - 16 : 5 + size + 6 + under + (right && !Status.effects() && !m.player.getActiveEffects().isEmpty() ? 50 : 0);
        String t = m.font.plainSubstrByWidth(k.name, 90);
        boolean here = k.world.equals(Suite.worldName(m.level));
        Vec3 d = new Vec3(k.x + .5, k.y, k.z + .5).subtract(m.player.getPosition(part));
        if (here) {
            double far = Math.hypot(d.x, d.z);
            t += "  " + (far < 1000 ? Math.round(far) + " m" : String.format(java.util.Locale.ROOT, "%.1f km", far / 1000));
            if (Math.abs(d.y) > 4) t += ", " + Math.round(Math.abs(d.y)) + (d.y > 0 ? " up" : " down");
            if (k.time() != null) t += "  " + k.time();
            if (d.length() < 4) {
                Suite.markers.follow(null);
                Suite.say(net.minecraft.network.chat.Component.literal("You have reached " + k.name));
                return;
            }
        } else t += ", in " + MapScreen.nice(k.world);
        int w = m.font.width(t) + (here ? 16 : 0);
        float x = right ? g.guiWidth() - w - 8 : 8;
        if (here) {
            float turn = (float) (Math.atan2(d.x, -d.z) - Math.toRadians(m.player.getViewYRot(part) + 180));
            Canvas.sprite(g, Canvas.arrow(), x + 6, y + 4, 12, turn, k.colour);
        }
        Canvas.label(g, t, x + (here ? 16 : 0) + (w - (here ? 16 : 0)) / 2f, y, Canvas.TEXT);
    }

    /** Markers where they are in the world, seen through everything. */
    private static void markers(GuiGraphicsExtractor g, Minecraft m, float part) {
        var camera = m.gameRenderer.mainCamera();
        Vec3 eye = camera.position();
        String world = Suite.worldName(m.level);
        var ahead = camera.forwardVector();
        for (Markers.Marker k : Suite.markers.shown(world)) {
            Vec3 to = new Vec3(k.x + .5, k.y + 1.5, k.z + .5), d = to.subtract(eye);
            double far = d.length();
            // On the spot it would only be in the way.
            if (far < 4 || d.x * ahead.x() + d.y * ahead.y() + d.z * ahead.z() <= 0) continue;
            Vec3 on = m.gameRenderer.projectPointToScreen(to);
            float x = (float) (on.x + 1) / 2 * g.guiWidth(), y = (float) (1 - on.y) / 2 * g.guiHeight();
            if (x < 0 || y < 0 || x > g.guiWidth() || y > g.guiHeight()) continue;
            if (k.death) Canvas.sprite(g, Canvas.skull(), x, y, 12, 0, 0xD0FFFFFF);
            else Canvas.sprite(g, Canvas.flag(), x, y, 9, 0, 0xC0000000 | k.colour & 0xFFFFFF);
            // Words only for what somebody looks at.
            if (Math.hypot(x - g.guiWidth() / 2f, y - g.guiHeight() / 2f) < 30) {
                String t = (k.death ? "" : k.name + "  ") + (far < 1000 ? Math.round(far) + " m" : String.format(java.util.Locale.ROOT, "%.1f km", far / 1000));
                if (k.time() != null) t += "  " + k.time();
                Canvas.label(g, t, x, y + 8, Canvas.TEXT);
            }
        }
    }
}
