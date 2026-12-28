package voxspire;

import java.util.Comparator;
import java.util.List;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.network.chat.Component;

/** All markers of this dimension, the nearest first. */
final class MarkerList extends Screen {
    private static final int ROW = 22;
    private final Screen back;
    private int page;
    private List<Markers.Marker> party = Land.marks;
    private List<Markers.Marker> shown = List.of();
    /** Deleting takes two clicks. */
    private Markers.Marker sure;

    MarkerList(Screen back) {
        super(Component.literal("Markers"));
        this.back = back;
    }

    private int rows() {
        return Math.max(1, (height - 80) / ROW);
    }

    @Override
    protected void init() {
        String world = Suite.worldName(minecraft.level);
        var p = minecraft.player.blockPosition();
        // Hidden ones are only found here.
        List<Markers.Marker> known = new java.util.ArrayList<>(Suite.markers.shown(world));
        Suite.markers.all.stream().filter(m -> m.hidden && m.world.equals(world)).forEach(known::add);
        List<Markers.Marker> all = known.stream().sorted(Comparator.comparingDouble(m -> Math.hypot(m.x - p.getX(), m.z - p.getZ()))).toList();
        int pages = Math.max(1, (all.size() + rows() - 1) / rows());
        page = Math.clamp(page, 0, pages - 1);
        shown = all.subList(page * rows(), Math.min(all.size(), (page + 1) * rows()));
        int r = width / 2 + side(), y = 34;
        for (Markers.Marker m : shown) {
            boolean on = Suite.markers.follows(m);
            put(on ? "Stop" : "Guide", r - 210, y, 36, b -> {
                Suite.markers.follow(on ? null : m);
                rebuildWidgets();
            });
            put("Show", r - 172, y, 38, b -> minecraft.gui.setScreen(new MapScreen(m.x, m.z)));
            if (m.shared != 0) {
                if (m.removable) put(sure == m ? "Sure?" : "Remove", r - 50, y, 50, b -> {
                    if (sure == m) Land.takeBack(m);
                    else sure = m;
                    rebuildWidgets();
                });
                y += ROW;
                continue;
            }
            put("Edit", r - 132, y, 34, b -> minecraft.gui.setScreen(new MarkerScreen(this, m, m.world, m.x, m.y, m.z)));
            put(m.hidden ? "Hidden" : "Visible", r - 96, y, 44, b -> {
                m.hidden = !m.hidden;
                Suite.markers.save();
                rebuildWidgets();
            });
            put(sure == m ? "Sure?" : "Delete", r - 50, y, 50, b -> {
                if (sure == m) {
                    Suite.markers.all.remove(m);
                    Suite.markers.save();
                } else sure = m;
                rebuildWidgets();
            });
            y += ROW;
        }
        put("New marker here", width / 2 - side(), height - 30, 100, b -> minecraft.gui.setScreen(new MarkerScreen(this, null, world, p.getX(), p.getY(), p.getZ())));
        put("Back", r - 60, height - 30, 60, b -> onClose());
        if (pages > 1) {
            put("<", width / 2 - 30, height - 30, 20, b -> { page--; rebuildWidgets(); });
            put(">", width / 2 + 10, height - 30, 20, b -> { page++; rebuildWidgets(); });
        }
    }

    private int side() {
        return Math.min(180, width / 2 - 8);
    }

    /** The party may have removed or added some. */
    @Override
    public void tick() {
        if (Land.marks != party) {
            party = Land.marks;
            rebuildWidgets();
        }
    }

    private void put(String text, int x, int y, int w, Button.OnPress f) {
        addRenderableWidget(Button.builder(Component.literal(text), f).bounds(x, y, w, 18).build());
    }

    @Override
    public void extractBackground(GuiGraphicsExtractor g, int mx, int my, float part) {
        super.extractBackground(g, mx, my, part);
        Canvas.panel(g, width / 2 - side() - 6, 6, width / 2 + side() + 6, height - 4);
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor g, int mx, int my, float part) {
        super.extractRenderState(g, mx, my, part);
        g.centeredText(font, title, width / 2, 14, Canvas.TEXT);
        if (shown.isEmpty()) g.centeredText(font, "There are no markers in this dimension yet", width / 2, 50, Canvas.FAINT);
        int y = 34, l = width / 2 - side();
        for (Markers.Marker m : shown) {
            Canvas.sprite(g, m.death ? Canvas.skull() : Canvas.flag(), l + 6, y + 9, m.death ? 13 : 11, 0, m.death ? 0xFFFFFFFF : m.colour);
            g.text(font, font.plainSubstrByWidth(m.name, 2 * side() - 232), l + 16, y, Canvas.TEXT);
            g.text(font, font.plainSubstrByWidth(m.x + ", " + m.y + ", " + m.z + (m.by == null ? "" : ", " + m.by) + (m.time() == null ? "" : ", " + m.time()), 2 * side() - 232), l + 16, y + 10, Canvas.FAINT);
            y += ROW;
        }
    }

    @Override
    public void onClose() {
        minecraft.gui.setScreen(back);
    }

    @Override
    public boolean isPauseScreen() {
        return false;
    }
}
