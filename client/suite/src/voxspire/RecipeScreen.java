package voxspire;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.List;
import java.util.Locale;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.components.Tooltip;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.inventory.AbstractContainerScreen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonEvent;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.chat.Component;
import net.minecraft.world.item.ItemStack;

/** All items on the left; on the right how to make one, what it is good for and where it comes from. */
public final class RecipeScreen extends Screen {
    private enum Tab { MAKE, USE, FIND }

    private record Step(ItemStack item, Tab tab, int page) {}

    /** What the server says a recipe costs. */
    record Bill(String recipe, int times, boolean done, String why, int most, List<Part> parts) {}

    record Part(int item, int own, int chests, int places, int stays) {}

    private static final int CELL = 18, TOP = 32;
    private static String typed = "", amount = "1";
    private static int first;
    private static Bill bill;

    private final Screen back;
    private final Deque<Step> past = new ArrayDeque<>();
    private ItemStack item = ItemStack.EMPTY;
    private Tab tab = Tab.MAKE;
    private int page, times, clock, scroll;
    private List<ItemStack> shown = List.of();
    private EditBox text, number;
    private Button craft;
    private boolean loaded;
    private String news = "";
    private long newsEnd;

    RecipeScreen(Screen back, ItemStack about, boolean uses) {
        super(Component.literal("Recipes"));
        this.back = back instanceof AbstractContainerScreen ? back : null;
        times = whole(amount);
        if (!about.isEmpty()) {
            item = about.copyWithCount(1);
            tab = uses ? Tab.USE : Tab.MAKE;
        }
    }

    /** Opens it over a chest or crafting table, which stays open underneath. */
    public static void open(Screen over, ItemStack about, boolean uses) {
        Minecraft.getInstance().gui.setScreen(new RecipeScreen(over, about, uses));
    }

    static void hear(Bill b) {
        if (b.done && Minecraft.getInstance().gui.screen() instanceof RecipeScreen s) {
            s.news = "Done";
            s.newsEnd = System.currentTimeMillis() + 1500;
            s.clock = 0;
            Minecraft.getInstance().getSoundManager().play(net.minecraft.client.resources.sounds.SimpleSoundInstance.forUI(net.minecraft.core.registries.BuiltInRegistries.SOUND_EVENT.wrapAsHolder(net.minecraft.sounds.SoundEvents.ITEM_PICKUP), 1.2f, .4f));
        } else bill = b;
    }

    static void forget() {
        bill = null;
    }

    private static int whole(String t) {
        try {
            return Math.clamp(Integer.parseInt(t.trim()), 1, 2304);
        } catch (NumberFormatException e) {
            return 1;
        }
    }

    private int split() {
        return Math.min(width / 2 - 10, 16 + CELL * 10);
    }

    private int across() {
        return Math.max(3, (split() - 14) / CELL);
    }

    private int down() {
        return Math.max(2, (height - TOP - 36) / CELL);
    }

    private List<Codex.Recipe> recipes() {
        return tab == Tab.MAKE ? Codex.makes(item) : tab == Tab.USE ? Codex.uses(item) : List.of();
    }

    private Codex.Recipe recipe() {
        var l = recipes();
        return l.isEmpty() ? null : l.get(Math.clamp(page, 0, l.size() - 1));
    }

    private boolean offers() {
        var r = recipe();
        return r != null && r.simple() && Land.has(Land.CRAFTS);
    }

    @Override
    protected void init() {
        Codex.open();
        loaded = Codex.ready();
        // Straight to what there is to say.
        if (loaded && !item.isEmpty() && tab == Tab.MAKE && Codex.makes(item).isEmpty()) tab = Codex.sources(item).isEmpty() && !Codex.uses(item).isEmpty() ? Tab.USE : Tab.FIND;
        text = addRenderableWidget(new EditBox(font, 8, 8, split() - 12, 18, Component.literal("Search")));
        text.setMaxLength(60);
        text.setHint(Component.literal("Search all items").withColor(Canvas.FAINT));
        text.setValue(typed);
        text.setResponder(t -> {
            typed = t;
            first = 0;
            sift();
        });
        sift();
        int l = split() + 8, r = width - 8;
        if (!past.isEmpty()) put("<", l, 8, 16, true, "Back", () -> {
            Step s = past.pop();
            item = s.item;
            tab = s.tab;
            page = s.page;
            rebuildWidgets();
        });
        put("Done", r - 44, 8, 44, true, "", this::onClose);
        number = null;
        craft = null;
        if (item.isEmpty() || !loaded) return;
        int w = Math.min(78, (r - l - 4) / 3);
        tab("How to make", Tab.MAKE, l, w, !Codex.makes(item).isEmpty());
        tab("Used for", Tab.USE, l + w + 2, w, !Codex.uses(item).isEmpty());
        tab("Found", Tab.FIND, l + 2 * w + 4, w, !Codex.sources(item).isEmpty());
        var all = recipes();
        page = Math.clamp(page, 0, Math.max(0, all.size() - 1));
        if (all.size() > 1) {
            put("<", r - 74, TOP + 44, 16, true, "", () -> turn(-1));
            put(">", r - 16, TOP + 44, 16, true, "", () -> turn(1));
        }
        if (offers()) {
            int y = height - 30, x = l;
            for (int n : new int[] { 1, 16, 64 }) {
                put("" + n, x, y, 22, times != n, "", () -> {
                    amount = "" + n;
                    times = n;
                    rebuildWidgets();
                });
                x += 24;
            }
            number = addRenderableWidget(new EditBox(font, x, y, 34, 18, Component.literal("How often")));
            number.setMaxLength(4);
            number.setValue(amount);
            number.setResponder(t -> {
                amount = t;
                times = whole(t);
                clock = 0;
            });
            craft = put("Craft", x + 38, y, Math.max(60, r - x - 38), false, "", () -> Land.craft(true, recipe().id(), times));
        }
        clock = 0;
    }

    private void turn(int by) {
        int n = recipes().size();
        page = Math.floorMod(page + by, Math.max(1, n));
        rebuildWidgets();
    }

    private void tab(String name, Tab t, int x, int w, boolean any) {
        put(name, x, TOP + 22, w, any && tab != t, any ? "" : "Nothing known", () -> {
            tab = t;
            page = scroll = 0;
            rebuildWidgets();
        });
    }

    private Button put(String t, int x, int y, int w, boolean on, String tip, Runnable what) {
        Button b = addRenderableWidget(Button.builder(Component.literal(t), o -> what.run()).bounds(x, y, w, 18).build());
        b.active = on;
        if (!tip.isEmpty()) b.setTooltip(Tooltip.create(Component.literal(tip)));
        return b;
    }

    private void sift() {
        String[] words = typed.toLowerCase(Locale.ROOT).trim().split("\\s+");
        List<ItemStack> l = new ArrayList<>();
        for (ItemStack s : Codex.items()) {
            String both = s.getHoverName().getString().toLowerCase(Locale.ROOT) + " " + BuiltInRegistries.ITEM.getKey(s.getItem()).getPath().replace('_', ' ');
            boolean fits = true;
            for (String w : words) fits &= both.contains(w);
            if (fits) l.add(s);
        }
        shown = l;
        first = Math.clamp(first, 0, last());
    }

    /** The furthest the list scrolls, in rows. */
    private int last() {
        return Math.max(0, (shown.size() + across() - 1) / across() - down());
    }

    private void go(ItemStack s, boolean uses) {
        if (s.isEmpty()) return;
        if (!item.isEmpty()) past.push(new Step(item, tab, page));
        item = s.copyWithCount(1);
        tab = uses ? Tab.USE : Tab.MAKE;
        page = scroll = 0;
        rebuildWidgets();
    }

    @Override
    public void tick() {
        if (!loaded && Codex.ready()) rebuildWidgets();
        if (!offers()) return;
        var r = recipe();
        if (clock-- <= 0) {
            clock = 10;
            Land.craft(false, r.id(), times);
        }
        Bill b = fitting(r);
        craft.active = b != null && b.why.isEmpty();
        craft.setMessage(Component.literal("Craft " + r.result().getCount() * times));
    }

    private Bill fitting(Codex.Recipe r) {
        return bill != null && bill.recipe.equals(r.id()) && bill.times == times ? bill : null;
    }

    /** One of several things that fit, a different one each second. */
    private static ItemStack turning(List<ItemStack> l) {
        return l.isEmpty() ? ItemStack.EMPTY : l.get((int) (System.currentTimeMillis() / 1000 % l.size()));
    }

    /** Left and top of a place in the picture of a recipe. */
    private int[] cell(Codex.Recipe r, int i) {
        return new int[] { split() + 12 + i % r.wide() * (CELL + 1), TOP + 66 + i / r.wide() * (CELL + 1) };
    }

    private int[] result(Codex.Recipe r) {
        int rows = (r.cells().size() + r.wide() - 1) / r.wide();
        return new int[] { split() + 12 + Math.max(r.wide(), 2) * (CELL + 1) + 28, TOP + 66 + (rows - 1) * (CELL + 1) / 2 };
    }

    private ItemStack under(double mx, double my) {
        if (mx < split() && my >= TOP) {
            int x = (int) (mx - 8) / CELL, y = (int) (my - TOP) / CELL, i = (first + y) * across() + x;
            return mx >= 8 && x < across() && y < down() && i < shown.size() ? shown.get(i) : ItemStack.EMPTY;
        }
        var r = recipe();
        if (r == null) return ItemStack.EMPTY;
        for (int i = 0; i < r.cells().size(); i++) {
            int[] at = cell(r, i);
            if (mx >= at[0] && mx < at[0] + CELL && my >= at[1] && my < at[1] + CELL) return turning(r.cells().get(i));
        }
        int[] at = result(r);
        return mx >= at[0] && mx < at[0] + CELL && my >= at[1] && my < at[1] + CELL ? r.result() : ItemStack.EMPTY;
    }

    @Override
    public boolean mouseClicked(MouseButtonEvent e, boolean twice) {
        if (super.mouseClicked(e, twice)) return true;
        setFocused(null);
        ItemStack s = under(e.x(), e.y());
        if (s.isEmpty()) return false;
        go(s, e.button() == com.mojang.blaze3d.platform.InputConstants.MOUSE_BUTTON_RIGHT);
        return true;
    }

    @Override
    public boolean mouseScrolled(double x, double y, double h, double v) {
        int by = -(int) Math.signum(v);
        if (x < split()) first = Math.clamp(first + by, 0, last());
        else if (tab == Tab.FIND) scroll = Math.max(0, scroll + by);
        else if (recipes().size() > 1) turn(by);
        return true;
    }

    @Override
    public boolean keyPressed(KeyEvent e) {
        boolean typing = text != null && text.isFocused() || number != null && number.isFocused();
        if (!typing && Suite.recipeKey(e)) {
            var at = minecraft.mouseHandler;
            ItemStack s = under(at.getScaledXPos(minecraft.getWindow()), at.getScaledYPos(minecraft.getWindow()));
            if (s.isEmpty()) onClose();
            else go(s, e.hasShiftDown());
            return true;
        }
        if (!typing && minecraft.options.keyInventory.matches(e)) {
            onClose();
            return true;
        }
        return super.keyPressed(e);
    }

    @Override
    public void onClose() {
        // The chest or table underneath is still open for the server.
        boolean still = back instanceof AbstractContainerScreen<?> s && minecraft.player.containerMenu == s.getMenu();
        minecraft.gui.setScreen(still ? back : null);
    }

    @Override
    public void extractBackground(GuiGraphicsExtractor g) {
        super.extractBackground(g);
        Canvas.panel(g, 4, 4, split(), height - 6);
        Canvas.panel(g, split() + 4, 4, width - 4, height - 6);
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor g) {
        int mx = g.mouseX(), my = g.mouseY();
        super.extractRenderState(g);
        for (int i = 0; i < across() * down() && first * across() + i < shown.size(); i++) {
            int x = 8 + i % across() * CELL, y = TOP + i / across() * CELL;
            ItemStack s = shown.get(first * across() + i);
            if (!item.isEmpty() && Codex.key(s).equals(Codex.key(item))) g.fill(x, y, x + CELL, y + CELL, 0x603FB8AF);
            g.item(s, x + 1, y + 1);
        }
        g.text(font, shown.isEmpty() ? "Nothing has that name" : shown.size() + (shown.size() == 1 ? " item" : " items") + (last() > 0 ? ", scroll for more" : ""), 9, height - 20, Canvas.FAINT, false);
        int l = split() + 12, r = width - 12;
        if (item.isEmpty() || !loaded) {
            String t = Codex.trouble != null ? Codex.trouble : loaded ? "Click an item to see how to make it. Right-click: what it is used for" : "Reading the recipes ...";
            lines(g, t, l, TOP + 26, r - l, Canvas.FAINT);
        } else {
            g.item(item, l, TOP - 1);
            g.text(font, font.plainSubstrByWidth(item.getHoverName().getString(), r - l - 24), l + 22, TOP + 4, Canvas.TEXT);
            if (tab == Tab.FIND) sources(g, l, r);
            else if (recipe() != null) picture(g, recipe(), l, r);
            else g.text(font, tab == Tab.MAKE ? "It cannot be made" : "It is not part of any recipe", l, TOP + 50, Canvas.FAINT);
        }
        ItemStack s = under(mx, my);
        if (!s.isEmpty()) g.setTooltipForNextFrame(font, s, mx, my);
    }

    private int lines(GuiGraphicsExtractor g, String t, int x, int y, int w, int colour) {
        for (var line : font.split(Component.literal(t), w)) {
            g.text(font, line, x, y, colour);
            y += 10;
        }
        return y;
    }

    private void sources(GuiGraphicsExtractor g, int l, int r) {
        var all = Codex.sources(item).stream().flatMap(s -> font.split(Component.literal(s), r - l).stream()).toList();
        int most = Math.max(1, (height - TOP - 70) / 11);
        scroll = Math.clamp(scroll, 0, Math.max(0, all.size() - most));
        for (int i = 0; i < most && scroll + i < all.size(); i++) g.text(font, all.get(scroll + i), l, TOP + 50 + i * 11, Canvas.TEXT);
        if (all.isEmpty()) lines(g, Codex.makes(item).isEmpty() ? "Nothing in the game's lists of loot and trades. It may grow, generate or be placed in the world" : "Only made by players", l, TOP + 50, r - l, Canvas.FAINT);
        else if (all.size() > most) g.text(font, "Scroll for " + (all.size() - most) + " more", l, height - 20, Canvas.FAINT);
    }

    private void picture(GuiGraphicsExtractor g, Codex.Recipe r, int l, int right) {
        var way = r.way();
        g.item(way.icon, l, TOP + 45);
        g.text(font, way.title, l + 20, TOP + 49, Canvas.TEXT);
        int n = recipes().size();
        if (n > 1) g.centeredText(font, page + 1 + "/" + n, right - 33, TOP + 49, Canvas.FAINT);
        for (int i = 0; i < r.cells().size(); i++) {
            int[] at = cell(r, i);
            slot(g, at);
            ItemStack s = turning(r.cells().get(i));
            if (!s.isEmpty()) g.item(s, at[0] + 1, at[1] + 1);
        }
        int[] at = result(r);
        g.text(font, "\u2192", at[0] - 17, at[1] + 5, Canvas.TEXT);
        slot(g, at);
        g.item(r.result(), at[0] + 1, at[1] + 1);
        g.itemDecorations(font, r.result(), at[0] + 1, at[1] + 1);
        if (!r.note().isEmpty()) g.text(font, font.plainSubstrByWidth(r.note(), right - at[0] - 24), at[0] + 24, at[1] + 5, Canvas.FAINT);
        int y = TOP + 66 + (r.cells().size() + r.wide() - 1) / r.wide() * (CELL + 1) + 6;
        if (!offers()) return;
        Bill b = fitting(r);
        int low = height - 44;
        if (System.currentTimeMillis() < newsEnd) g.text(font, news, l, low, 0xFF7BD88F);
        else if (b != null && !b.why.isEmpty()) g.text(font, font.plainSubstrByWidth(b.why, right - l), l, low, 0xFFF2994A);
        else if (b != null) g.text(font, "Possible: up to " + b.most + " times", l, low, Canvas.FAINT);
        if (b == null) return;
        for (Part p : b.parts) {
            if (y > low - 10) break;
            ItemStack s = new ItemStack(BuiltInRegistries.ITEM.byId(p.item));
            g.item(s, l, y);
            // Such as: 4 from you, 12 from 2 chests, 324 stay
            String t = p.own > 0 ? p.own + " from you" : "";
            if (p.chests > 0) t += (t.isEmpty() ? "" : ", ") + p.chests + " from " + p.places + (p.places == 1 ? " chest, " : " chests, ") + p.stays + " stay";
            g.text(font, font.plainSubstrByWidth(t, right - l - 20), l + 20, y + 4, Canvas.TEXT);
            y += 18;
        }
        if (b.parts.isEmpty() && b.most > 0 && y < low - 10) g.text(font, "Enough for " + b.most + (b.most == 1 ? " time" : " times"), l, y, Canvas.FAINT);
    }

    private static void slot(GuiGraphicsExtractor g, int[] at) {
        g.fill(at[0], at[1], at[0] + CELL, at[1] + CELL, 0x38FFFFFF);
    }

    @Override
    public boolean isPauseScreen() {
        return false;
    }
}
