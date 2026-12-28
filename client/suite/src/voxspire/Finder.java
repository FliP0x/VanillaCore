package voxspire;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonEvent;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.gizmos.GizmoStyle;
import net.minecraft.gizmos.Gizmos;
import net.minecraft.network.chat.Component;
import net.minecraft.world.item.ItemStack;

/** Finds things in the chests on the player's own land, and lights those chests up through walls. */
final class Finder extends Screen {
    /** A container, and how many there are of each item. */
    record Box(String world, BlockPos at, Map<Integer, Integer> items) {}

    /** One line of the list. */
    private record Row(int item, ItemStack stack, String name, int count, List<Box> boxes) {}

    private static final int GOLD = 0xFFFFC83D, ROW = 20;
    private static final List<Box> BOXES = new ArrayList<>();
    private static boolean busy;
    private static String typed = "";
    /** The chests that shine, how many things are in each, and until when. */
    private static final Map<Box, Integer> LIT = new HashMap<>();
    private static long until;
    /** Chests the player has come close to: when they go dark. Those that were close from the start keep shining. */
    private static final Map<Box, Long> REACHED = new HashMap<>();
    private static final double CLOSE = 4;
    private static final long LINGER = 4000;

    private EditBox text;
    private List<Row> rows = List.of();
    private int first;

    Finder() {
        super(Component.literal("Find in your chests"));
    }

    static void forget() {
        BOXES.clear();
        LIT.clear();
        busy = false;
    }

    static void hear(List<Box> more, boolean first, boolean last) {
        if (first) BOXES.clear();
        BOXES.addAll(more);
        busy = !last;
        if (Minecraft.getInstance().gui.screen() instanceof Finder f) f.sift();
    }

    @Override
    protected void init() {
        text = addRenderableWidget(new EditBox(font, width / 2 - 120, 30, 240, 20, Component.literal("What to look for")));
        text.setMaxLength(60);
        text.setHint(Component.literal("Such as: iron").withColor(Canvas.FAINT));
        text.setValue(typed);
        text.setResponder(t -> {
            typed = t;
            first = 0;
            sift();
        });
        setInitialFocus(text);
        addRenderableWidget(Button.builder(Component.literal("Light up all"), b -> all()).bounds(width / 2 - 120, height - 28, 78, 20).build());
        Button off = addRenderableWidget(Button.builder(Component.literal("Lights off"), b -> {
            LIT.clear();
            b.active = false;
        }).bounds(width / 2 - 39, height - 28, 78, 20).build());
        off.active = !LIT.isEmpty();
        addRenderableWidget(Button.builder(Component.literal("Done"), b -> onClose()).bounds(width / 2 + 42, height - 28, 78, 20).build());
        if (Land.finds && !busy) {
            busy = true;
            Land.find();
        }
        sift();
    }

    /** Every word has to be in the name, in the player's language or the game's own. */
    private void sift() {
        String[] words = typed.toLowerCase(Locale.ROOT).trim().split("\\s+");
        Map<Integer, List<Box>> by = new HashMap<>();
        for (Box b : BOXES) for (int i : b.items.keySet()) by.computeIfAbsent(i, k -> new ArrayList<>()).add(b);
        List<Row> l = new ArrayList<>();
        by.forEach((i, boxes) -> {
            var item = BuiltInRegistries.ITEM.byId(i);
            ItemStack s = new ItemStack(item);
            String name = s.getHoverName().getString(), both = name.toLowerCase(Locale.ROOT) + " " + BuiltInRegistries.ITEM.getKey(item).getPath().replace('_', ' ');
            for (String w : words) if (!both.contains(w)) return;
            l.add(new Row(i, s, name, boxes.stream().mapToInt(b -> b.items.get(i)).sum(), boxes));
        });
        l.sort(Comparator.comparingInt((Row r) -> -r.count).thenComparing(Row::name));
        rows = l;
    }

    private int most() {
        return Math.max(1, (height - 96) / ROW);
    }

    private void all() {
        light(rows);
    }

    private void light(List<Row> of) {
        if (of.isEmpty()) return;
        LIT.clear();
        REACHED.clear();
        for (Row r : of) for (Box b : r.boxes) LIT.merge(b, b.items.get(r.item), Integer::sum);
        until = System.currentTimeMillis() + Suite.settings.lightSeconds * 1000L;
        String here = Suite.worldName(minecraft.level);
        var me = minecraft.player.blockPosition();
        int[] far = LIT.keySet().stream().filter(b -> b.world.equals(here)).mapToInt(b -> (int) Math.sqrt(b.at.distSqr(me))).sorted().toArray();
        int others = LIT.size() - far.length;
        for (Box b : LIT.keySet()) if (b.world.equals(here) && close(b)) REACHED.put(b, Long.MAX_VALUE);
        String t = LIT.size() == 1 ? "1 container shines" : LIT.size() + " containers shine";
        if (far.length > 0) t += far.length == 1 ? ", " + far[0] + " m away" : ", the nearest " + far[0] + " m away, the farthest " + far[far.length - 1] + " m";
        if (others > 0) t += far.length == 0 ? ", in another dimension" : ", " + others + " in another dimension";
        onClose();
        Suite.say(Component.literal(t).withColor(GOLD));
    }

    private static boolean close(Box b) {
        return Minecraft.getInstance().player.getEyePosition().distanceToSqr(net.minecraft.world.phys.Vec3.atCenterOf(b.at)) < CLOSE * CLOSE;
    }

    /** Draws the chests again in every tick. They are seen through everything. */
    static void tick(Minecraft m) {
        if (LIT.isEmpty()) return;
        if (System.currentTimeMillis() > until) {
            LIT.clear();
            return;
        }
        String here = Suite.worldName(m.level);
        if (Suite.settings.lightEnds) {
            long now = System.currentTimeMillis();
            for (Box b : LIT.keySet()) if (b.world.equals(here) && close(b)) REACHED.putIfAbsent(b, now + LINGER);
            LIT.keySet().removeIf(b -> REACHED.getOrDefault(b, Long.MAX_VALUE) < now);
        }
        LIT.forEach((b, n) -> {
            if (!b.world.equals(here) || m.player.distanceToSqr(net.minecraft.world.phys.Vec3.atCenterOf(b.at)) > 160 * 160) return;
            Gizmos.cuboid(b.at, GizmoStyle.strokeAndFill(GOLD, 3, 0x50FFC83D)).setAlwaysOnTop();
            Gizmos.billboardTextOverBlock("" + n, b.at, 0, 0xFFFFFFFF, .5f).setAlwaysOnTop();
        });
    }

    /** Places to mark on the maps. */
    static List<BlockPos> lit(String world) {
        return LIT.keySet().stream().filter(b -> b.world.equals(world)).map(Box::at).toList();
    }

    @Override
    public boolean mouseClicked(MouseButtonEvent e, boolean twice) {
        if (super.mouseClicked(e, twice)) return true;
        int i = (int) (e.y() - 58) / ROW;
        if (e.y() < 58 || i >= most() || first + i >= rows.size() || Math.abs(e.x() - width / 2f) > 124) return false;
        light(List.of(rows.get(first + i)));
        return true;
    }

    @Override
    public boolean mouseScrolled(double x, double y, double h, double v) {
        first = Math.clamp(first - (int) Math.signum(v), 0, Math.max(0, rows.size() - most()));
        return true;
    }

    @Override
    public boolean keyPressed(KeyEvent e) {
        if (e.isConfirmation() && !rows.isEmpty()) {
            all();
            return true;
        }
        return super.keyPressed(e);
    }

    @Override
    public void extractBackground(GuiGraphicsExtractor g, int mx, int my, float part) {
        super.extractBackground(g, mx, my, part);
        Canvas.panel(g, width / 2 - 128, 8, width / 2 + 128, height - 4);
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor g, int mx, int my, float part) {
        super.extractRenderState(g, mx, my, part);
        g.centeredText(font, title, width / 2, 16, Canvas.TEXT);
        String none = !Land.finds ? "This server cannot search chests" : Land.claimed == 0 ? "Claim the land around your chests first" : busy ? "Looking ..." : BOXES.isEmpty() ? "There is nothing in containers on your land" : "None of that on your land";
        if (rows.isEmpty()) g.centeredText(font, none, width / 2, 66, Canvas.FAINT);
        for (int i = 0; i < most() && first + i < rows.size(); i++) {
            Row r = rows.get(first + i);
            int y = 58 + i * ROW, l = width / 2 - 122;
            if (my >= y && my < y + ROW && Math.abs(mx - width / 2) <= 124) g.fill(l - 2, y, width / 2 + 124, y + ROW, 0x30FFFFFF);
            g.item(r.stack, l, y + 2);
            g.text(font, font.plainSubstrByWidth(r.name, 130), l + 22, y + 6, Canvas.TEXT);
            String n = r.count + " in " + r.boxes.size() + (r.boxes.size() == 1 ? " place" : " places");
            g.text(font, n, width / 2 + 120 - font.width(n), y + 6, Canvas.FAINT);
        }
        if (rows.size() > most()) g.centeredText(font, "Scroll for " + (rows.size() - most()) + " more", width / 2, height - 38, Canvas.FAINT);
    }

    @Override
    public boolean isPauseScreen() {
        return false;
    }
}
