package voxspire;

import com.mojang.blaze3d.platform.InputConstants;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.Tooltip;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonEvent;
import net.minecraft.network.chat.Component;
import net.minecraft.util.Mth;

/** The world map. Drag to move, the wheel zooms, and a right click or drag chooses land. */
final class MapScreen extends Screen {
    private static final int BAR = 24;
    private static final float CLOSEST = 8, FURTHEST = .2f;
    private static float zoom = 1;

    private double x, z;
    /** What was chosen with the right button: two corners in blocks. */
    private double[] from, to;
    private boolean choosing;
    /** null as long as the map shows what the player sees: the surface or the caves around them. */
    private Integer level;
    /** The dimension shown, or null for the one the player is in. */
    private String elsewhere;
    private final List<Button> menu = new ArrayList<>();
    private Button caves, lag;
    /** The latest answer of the server, and until when it is shown. */
    private Component news;
    private long newsEnd;

    MapScreen() {
        super(Component.literal("World map"));
        x = net.minecraft.client.Minecraft.getInstance().player.getX();
        z = net.minecraft.client.Minecraft.getInstance().player.getZ();
    }

    /** Looks at a place. */
    MapScreen(double x, double z) {
        this();
        this.x = x;
        this.z = z;
    }

    void tell(Component c) {
        news = c;
        newsEnd = System.currentTimeMillis() + 4000;
    }

    private String world() {
        return elsewhere != null ? elsewhere : Suite.worldName(minecraft.level);
    }

    private int level() {
        // Seen from above, the Nether is all bedrock.
        return level != null ? level : elsewhere == null ? Suite.level(minecraft) : elsewhere.equals("the_nether") ? 4 : Atlas.SURFACE;
    }

    /** Overworld, Nether, End, and back. Places in the Nether are eight times closer together. */
    private void travel() {
        String old = world(), here = Suite.worldName(minecraft.level);
        String next = switch (old) { case "overworld" -> "the_nether"; case "the_nether" -> "the_end"; default -> "overworld"; };
        if (next.equals("the_nether") && old.equals("overworld")) {
            x /= 8;
            z /= 8;
        } else if (old.equals("the_nether")) {
            x = z = 0;
        }
        level = null;
        elsewhere = next.equals(here) ? null : next;
        if (elsewhere == null) toMe();
        closeMenu();
        rebuildWidgets();
    }

    private void toMe() {
        x = minecraft.player.getX();
        z = minecraft.player.getZ();
    }

    static String nice(String world) {
        return switch (world) { case "overworld" -> "Overworld"; case "the_nether" -> "Nether"; case "the_end" -> "End"; default -> world; };
    }

    @Override
    protected void init() {
        menu.clear();
        int y = height - BAR + 3, l = 4;
        button("Me", l, y, 24, "Back to where you are", b -> {
            elsewhere = null;
            level = null;
            toMe();
            rebuildWidgets();
        });
        button(nice(world()), l += 26, y, 58, "Look at another dimension", b -> travel());
        caves = button("", l += 60, y, 84, "The surface, or the caves", b -> {
            level = level() == Atlas.SURFACE ? (Integer) Math.floorDiv(minecraft.player.blockPosition().getY() + 1, 16) : (Integer) Atlas.SURFACE;
            name();
        });
        button("-", l += 86, y, 14, "Deeper caves", b -> step(-1));
        button("+", l += 15, y, 14, "Higher caves", b -> step(1));
        name();
        button("Markers", l += 17, y, 46, "All your markers", b -> minecraft.gui.setScreen(new MarkerList(this)));
        if (Suite.settings.parties) button("Party", l += 48, y, 36, "Your party and your land", b -> minecraft.gui.setScreen(new PartyScreen(this)));
        l += Suite.settings.parties ? 38 : 48;
        if (Land.finds && Suite.operator()) lag = button("", l + 50, y, 48, "Which chunks take the server's time. Only operators see this", b -> {
            Land.showHeat(!Land.heat);
            nameLag();
        });
        nameLag();
        button("Settings", l, y, 48, "Every part of Voxspire Suite", b -> minecraft.gui.setScreen(new SuiteScreen(this)));
    }

    private void nameLag() {
        if (lag != null) lag.setMessage(Component.literal("Lag: " + (Land.heat ? "on" : "off")).withColor(Land.heat ? 0xFFC83D : 0xFFFFFF));
    }

    private void step(int by) {
        int n = level();
        level = Math.clamp(n == Atlas.SURFACE ? Math.floorDiv(minecraft.player.blockPosition().getY() + 1, 16) : n + by, -4, 19);
        name();
    }

    private void name() {
        int n = level();
        caves.setMessage(Component.literal(n == Atlas.SURFACE ? "Surface" : "Caves " + n * 16 + " \u2013 " + (n * 16 + 15)));
    }

    private Button button(String text, int x, int y, int w, String hint, Button.OnPress f) {
        return addRenderableWidget(Button.builder(Component.literal(text), f).bounds(x, y, w, 18).tooltip(Tooltip.create(Component.literal(hint))).build());
    }

    private Canvas canvas(GuiGraphicsExtractor g) {
        return new Canvas(g, 0, 0, width, height - BAR, x, z, zoom, 0);
    }

    private double blockX(double sx) {
        return x + (sx - width / 2f) / zoom;
    }

    private double blockZ(double sy) {
        return z + (sy - (height - BAR) / 2f) / zoom;
    }

    /** The map is the background, so there is no other. */
    @Override
    public void extractBackground(GuiGraphicsExtractor g) {
        int mouseX = g.mouseX(), mouseY = g.mouseY();
        if (Suite.atlas == null) return;
        Suite.atlas.frame();
        String world = world();
        int n = level(), bottom = height - BAR;
        Canvas c = canvas(g);
        g.fill(0, 0, width, height, Canvas.INK);
        g.enableScissor(0, 0, width, bottom);
        // Below the caves the surface stays visible, so that the map never looks empty.
        if (n != Atlas.SURFACE && !world.equals("the_nether")) c.land(world, Atlas.SURFACE, 0xFF4A4F58);
        c.land(world, n, n == Atlas.SURFACE ? 0xFFFFFFFF : 0xE8FFFFFF);
        if (Suite.settings.claims) c.claims(world);
        c.heat(world);
        if (from != null) {
            int[] a = chosen();
            c.area(a[0] << 4, a[1] << 4, a[2] + 1 << 4, a[3] + 1 << 4, 0x50FFFFFF);
        }
        if (elsewhere == null) c.entities(1, 6, true);
        c.places(world, false);
        c.portals(world, 12);
        c.markers(world, false);
        c.found(world);
        c.party(world, false);
        if (elsewhere == null) c.self(1);
        Portals.Portal gate = menu.isEmpty() ? c.portalAt(world, mouseX, mouseY) : null;
        if (gate != null) {
            Suite.portals.ask(gate);
            String t = gate.text();
            c.label(t, Math.clamp(mouseX, font.width(t) / 2f + 4, width - font.width(t) / 2f - 4), mouseY - 14, Canvas.TEXT);
        }
        Places.Seen place = menu.isEmpty() && gate == null ? c.seenAt(world, mouseX, mouseY) : null;
        if (place != null) c.label(place.name(), Math.clamp(mouseX, font.width(place.name()) / 2f + 4, width - font.width(place.name()) / 2f - 4), mouseY - 14, Canvas.TEXT);
        Markers.Marker death = menu.isEmpty() ? c.markerAt(world, mouseX, mouseY) : null;
        if (death != null && death.death) lost(g, death, mouseX, mouseY);
        g.disableScissor();
        g.fill(0, bottom, width, height, Canvas.PAPER);
        g.fill(0, bottom, width, bottom + 1, Canvas.ACCENT);
        int bx = Mth.floor(blockX(mouseX)), bz = Mth.floor(blockZ(mouseY));
        Land.Claim claim = Land.at(world, bx >> 4, bz >> 4);
        if (mouseY < bottom) corner(g, bx + ", " + bz, 5, Canvas.TEXT);
        if (claim != null && mouseY < bottom) corner(g, claim.text(), 17, claim.colour());
        else if (Land.ready) corner(g, "Claims " + Land.claimed + "/" + Land.mostClaimed + ", loaded " + Land.forced + "/" + Land.mostForced, 17, Canvas.FAINT);
        var hot = mouseY < bottom ? Land.heatOf(world).get(net.minecraft.world.level.ChunkPos.pack(bx >> 4, bz >> 4)) : null;
        if (hot != null) corner(g, String.format(java.util.Locale.ROOT, "%.2f ms of 50 in each tick", hot.cost() / 1000) + (hot.why().isEmpty() ? "" : ": " + hot.why()), 29, 0xFFFFC83D);
        if (news != null && System.currentTimeMillis() < newsEnd) {
            int w = font.width(news) / 2 + 4, nx = width / 2;
            g.fill(nx - w, bottom - 18, nx + w, bottom - 4, Canvas.PAPER);
            g.text(font, news, nx - w + 4, bottom - 15, 0xFFFFFFFF, false);
        }
        if (!Land.partyName.isEmpty() && Suite.settings.parties) {
            String t = Land.partyName + ": " + Land.party.stream().filter(p -> p.world() != null).count() + " of " + Land.party.size() + " online";
            Canvas.label(g, t, font.width(t) / 2f + 6, 5, Canvas.ACCENT);
        }
    }

    /** What lies where the player died. */
    private void lost(GuiGraphicsExtractor g, Markers.Marker k, int mx, int my) {
        String t = k.time() == null ? "You died here" : k.time().contains(":") ? "Disappears in " + k.time() + (k.ages() ? "" : ", waits until you are near") : "Nothing is left here";
        var left = k.time() == null ? java.util.Map.<Integer, Integer>of() : k.left;
        int across = Math.min(9, Math.max(1, left.size())), down = (left.size() + 8) / 9, w = Math.max(font.width(t), across * 18) + 8, h = 14 + down * 18;
        int x = Math.clamp(mx - w / 2, 2, Math.max(2, width - w - 2)), y = my - h - 10 < 2 ? my + 12 : my - h - 10, i = 0;
        g.fill(x, y, x + w, y + h, Canvas.PAPER);
        g.text(font, t, x + 4, y + 3, Canvas.TEXT, false);
        for (var e : left.entrySet()) {
            var s = new net.minecraft.world.item.ItemStack(net.minecraft.core.registries.BuiltInRegistries.ITEM.byId(e.getKey()));
            int ix = x + 4 + i % 9 * 18, iy = y + 13 + i / 9 * 18;
            g.item(s, ix, iy);
            g.itemDecorations(font, s, ix, iy, e.getValue() > 1 ? "" + e.getValue() : null);
            i++;
        }
    }

    private void corner(GuiGraphicsExtractor g, String t, int y, int colour) {
        Canvas.label(g, t, width - font.width(t) / 2f - 6, y, colour);
    }

    /** Left, top, right and bottom of the choice, in chunks. */
    private int[] chosen() {
        int ax = Mth.floor(from[0]) >> 4, az = Mth.floor(from[1]) >> 4, bx = Mth.floor(to[0]) >> 4, bz = Mth.floor(to[1]) >> 4;
        return new int[] { Math.min(ax, bx), Math.min(az, bz), Math.max(ax, bx), Math.max(az, bz) };
    }

    private void closeMenu() {
        menu.forEach(this::removeWidget);
        menu.clear();
        from = to = null;
    }

    private void openMenu(double sx, double sy) {
        int[] a = chosen();
        int bx = Mth.floor(to[0]), bz = Mth.floor(to[1]), n = (a[2] - a[0] + 1) * (a[3] - a[1] + 1);
        String what = n == 1 ? "this chunk" : n + " chunks";
        List<Object[]> l = new ArrayList<>();
        String world = world();
        if (n == 1) {
            Canvas c = new Canvas(null, 0, 0, width, height - BAR, x, z, zoom, 0);
            Markers.Marker k = c.markerAt(world, sx, sy);
            String who = c.playerAt(world, sx, sy);
            boolean may = Suite.operator() && (elsewhere == null || Land.social);
            if (k != null) {
                String name = font.plainSubstrByWidth(k.name, 80);
                if (may) l.add(new Object[] { "Teleport to " + name, (Runnable) () -> go(k.x, k.z, k.y, true) });
                boolean on = Suite.markers.follows(k);
                l.add(new Object[] { on ? "Stop guiding" : "Guide me to " + name, (Runnable) () -> Suite.markers.follow(on ? null : k) });
                if (k.shared == 0) {
                    l.add(new Object[] { "Edit " + name, (Runnable) () -> minecraft.gui.setScreen(new MarkerScreen(this, k, k.world, k.x, k.y, k.z)) });
                    if (Land.canShare() && Land.marks.stream().noneMatch(k::same)) l.add(new Object[] { "Share with party", (Runnable) () -> Land.share(k) });
                    l.add(new Object[] { "Hide " + name, (Runnable) () -> {
                        k.hidden = true;
                        Suite.markers.save();
                    } });
                }
                Land.marks.stream().filter(o -> o.same(k) && o.removable).findFirst().ifPresent(o -> l.add(new Object[] { "Remove for the party", (Runnable) () -> Land.takeBack(o) }));
            }
            Places.Stone stone = c.stoneAt(world, sx, sy);
            if (stone != null) l.add(new Object[] { "Travel to " + stone.name(), (Runnable) () -> {
                Land.travel(stone);
                onClose();
            } });
            Portals.Portal gate = c.portalAt(world, sx, sy);
            if (gate != null) {
                l.add(new Object[] { "Look at the other side", (Runnable) () -> through(gate) });
            }
            if (who != null && Suite.operator()) l.add(new Object[] { "Teleport to " + who, (Runnable) () -> {
                minecraft.player.connection.sendCommand("tp " + who);
                onClose();
            } });
            if (may && k == null) l.add(new Object[] { "Teleport here", (Runnable) () -> go(bx, bz, 0, false) });
            l.add(new Object[] { "New marker", (Runnable) () -> minecraft.gui.setScreen(new MarkerScreen(this, null, world, bx, elsewhere == null ? minecraft.player.getBlockY() : 64, bz)) });
        }
        if (elsewhere != null) {
            // The server only lets players claim where they are.
        } else if (Land.ready) {
            Land.Claim c = Land.at(world(), a[0], a[1]);
            if (n > 1 || c == null) l.add(new Object[] { "Claim " + what, (Runnable) () -> Land.change(Land.CLAIM, a[0], a[1], a[2], a[3]) });
            if (n > 1 || c != null) l.add(new Object[] { "Free " + what, (Runnable) () -> Land.change(Land.FREE, a[0], a[1], a[2], a[3]) });
            if (n > 1 || c != null && !c.forced()) l.add(new Object[] { "Always load " + what, (Runnable) () -> Land.change(Land.FORCE, a[0], a[1], a[2], a[3]) });
            if (n > 1 || c != null && c.forced()) l.add(new Object[] { "Stop loading " + what, (Runnable) () -> Land.change(Land.UNFORCE, a[0], a[1], a[2], a[3]) });
        } else l.add(new Object[] { "No claims: the server program is too old", null });
        int w = l.stream().mapToInt(o -> font.width((String) o[0])).max().orElse(40) + 14;
        int px = (int) Math.min(sx + 4, width - w - 2), py = (int) Math.min(sy + 4, height - BAR - l.size() * 17 - 2);
        for (Object[] o : l) {
            Button b0 = addRenderableWidget(Button.builder(Component.literal((String) o[0]), b -> {
                closeMenu();
                ((Runnable) o[1]).run();
            }).bounds(px, py, w, 16).build());
            b0.active = o[1] != null;
            menu.add(b0);
            py += 17;
        }
    }

    /** Shows where a portal leads. */
    private void through(Portals.Portal p) {
        boolean up = p.world.equals("the_nether");
        String to = up ? "overworld" : "the_nether";
        x = p.to != null ? p.toX : up ? p.x * 8 : p.x / 8.0;
        z = p.to != null ? p.toZ : up ? p.z * 8 : p.z / 8.0;
        elsewhere = to.equals(Suite.worldName(minecraft.level)) ? null : to;
        level = up ? null : (Integer) Math.floorDiv(p.to != null ? p.toY : p.y, 16);
        rebuildWidgets();
    }

    /** To the highest ground there is in the picture, or to an exact height. */
    private void go(int bx, int bz, int y, boolean exact) {
        int n = level();
        if (Land.social) {
            boolean caves = n != Atlas.SURFACE;
            Land.go(world(), bx, bz, exact ? y - 2 : caves ? n * 16 : -4096, exact ? y + 1 : caves ? n * 16 + 15 : 4096);
        } else {
            // On other servers the game's own command has to do, which knows no heights.
            var at = new net.minecraft.core.BlockPos(bx, 0, bz);
            boolean seen = minecraft.level.isLoaded(at) && n == Atlas.SURFACE;
            String high = exact ? "" + y : seen ? "" + minecraft.level.getHeight(net.minecraft.world.level.levelgen.Heightmap.Types.MOTION_BLOCKING, bx, bz) : "~";
            minecraft.player.connection.sendCommand("tp " + bx + " " + high + " " + bz);
        }
        onClose();
    }

    @Override
    public boolean mouseClicked(MouseButtonEvent e, boolean twice) {
        if (super.mouseClicked(e, twice)) return true;
        closeMenu();
        if (e.y() >= height - BAR) return false;
        if (e.button() == InputConstants.MOUSE_BUTTON_RIGHT) {
            choosing = true;
            from = new double[] { blockX(e.x()), blockZ(e.y()) };
            to = from.clone();
        }
        return true;
    }

    @Override
    public boolean mouseDragged(MouseButtonEvent e, double dx, double dy) {
        if (choosing) to = new double[] { blockX(e.x()), blockZ(e.y()) };
        else if (e.button() == InputConstants.MOUSE_BUTTON_LEFT && menu.isEmpty() && !super.mouseDragged(e, dx, dy)) {
            x -= dx / zoom;
            z -= dy / zoom;
        }
        return true;
    }

    @Override
    public boolean mouseReleased(MouseButtonEvent e) {
        if (choosing) {
            choosing = false;
            openMenu(e.x(), e.y());
            return true;
        }
        return super.mouseReleased(e);
    }

    /** What is under the mouse stays there. */
    @Override
    public boolean mouseScrolled(double sx, double sy, double h, double v) {
        double bx = blockX(sx), bz = blockZ(sy);
        zoom = Math.clamp(zoom * (float) Math.pow(1.25, v), FURTHEST, CLOSEST);
        x += bx - blockX(sx);
        z += bz - blockZ(sy);
        return true;
    }

    /** The key that opens the map closes it, too. */
    @Override
    public boolean keyPressed(KeyEvent e) {
        if (!Suite.opens(e)) return super.keyPressed(e);
        onClose();
        return true;
    }

    @Override
    public boolean isPauseScreen() {
        return false;
    }
}
