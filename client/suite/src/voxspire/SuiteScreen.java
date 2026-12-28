package voxspire;

import java.util.ArrayList;
import java.util.List;
import java.util.function.BooleanSupplier;
import java.util.function.Consumer;
import java.util.function.Supplier;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.Tooltip;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.network.chat.Component;

/** The parts of the mod, each with its switch. */
public final class SuiteScreen extends Screen {
    private enum Page {
        LAND("Map and party"), HELP("Helpers"), SHOW("On the screen"), GOODS("Items");

        final String name;

        Page(String name) {
            this.name = name;
        }
    }

    /** One line: a switch or a choice, and maybe a button that opens something. */
    private record Row(String name, String what, KeyMapping key, Supplier<Component> now, Runnable next, String more, Supplier<Screen> to, boolean playing) {}

    private static final int ROW = 26, WIDE = 380;
    private static Page page = Page.LAND;
    private final Screen back;
    private final List<Row> rows = new ArrayList<>();
    private int top;

    public SuiteScreen(Screen back) {
        super(Component.literal("Voxspire Suite"));
        this.back = back;
    }

    private void toggle(String name, String what, KeyMapping key, BooleanSupplier now, Consumer<Boolean> set) {
        toggle(name, what, key, now, set, null, null, false);
    }

    private void toggle(String name, String what, KeyMapping key, BooleanSupplier now, Consumer<Boolean> set, String more, Supplier<Screen> to, boolean playing) {
        rows.add(new Row(name, what, key, () -> Component.literal(now.getAsBoolean() ? "On" : "Off").withColor(now.getAsBoolean() ? 0x7BD88F : 0x9AA5B1), () -> set.accept(!now.getAsBoolean()), more, to, playing));
    }

    private void choice(String name, String what, Supplier<String> now, Runnable next) {
        rows.add(new Row(name, what, null, () -> Component.literal(now.get()), next, null, null, false));
    }

    private void fillRows() {
        Settings s = Suite.settings;
        rows.clear();
        switch (page) {
            case LAND -> {
                toggle("Minimap", "The small map in a corner", null, () -> s.minimap, v -> s.minimap = v, "Settings", () -> new MapSettingsScreen(this), false);
                toggle("World map", "Everything you have seen, and claiming", Suite.open, () -> s.worldMap, v -> s.worldMap = v, "Markers", () -> new MarkerList(this), true);
                toggle("Party and land", "Your party, and what your land allows", Suite.party, () -> s.parties, v -> s.parties = v, "Open", () -> new PartyScreen(this), true);
                toggle("Pointing at things", "Shows your party what you look at", Suite.ping, () -> s.pinging, v -> s.pinging = v);
                toggle("Sound when they point", "When somebody shows you a place", null, () -> s.pingSound, v -> s.pingSound = v);
                toggle("Invites", "Servers that need an invite", null, () -> s.login, v -> s.login = v);
            }
            case HELP -> {
                toggle("What you look at", "Its name, health, growth, or what is in it", null, () -> s.looking, v -> s.looking = v);
                toggle("Whole trees and veins", "While the key is held as you dig", Suite.whole, () -> s.felling, v -> s.felling = v);
                toggle("Show what will break", "Lines around the tree or vein while the key is held", null, () -> s.foresight, v -> s.foresight = v);
                toggle("Zoom", "Closer while held, further with the wheel", Suite.zoom, () -> s.zooming, v -> s.zooming = v);
                choice("Before tools break", "Warns when 10 % and when 3 % are left", () -> switch (s.warning) { case BOTH -> "Both"; case TEXT -> "Text"; case SOUND -> "Sound"; case OFF -> "Off"; }, () -> s.warning = Settings.Warning.values()[(s.warning.ordinal() + 1) % 4]);
            }
            case SHOW -> {
                toggle("Effects above the hotbar", "Good left, bad right, with their time", null, () -> s.effects, v -> s.effects = v);
                toggle("Armour", "How much each piece still lasts", null, () -> s.armour, v -> s.armour = v);
                toggle("In your hands", "How much the tool still lasts", null, () -> s.held, v -> s.held = v);
                toggle("Arrows", "How many are left, while you hold a bow", null, () -> s.arrows, v -> s.arrows = v);
                choice("Place", "Where armour, tools and arrows are shown", () -> switch (s.gearPlace) { case LEFT -> "Left"; case LOW_LEFT -> "Low left"; case HOTBAR_LEFT -> "< Hotbar"; case HOTBAR_RIGHT -> "Hotbar >"; case LOW_RIGHT -> "Low right"; case RIGHT -> "Right"; }, () -> s.gearPlace = Settings.Place.values()[(s.gearPlace.ordinal() + 1) % 6]);
            }
            case GOODS -> {
                toggle("Sorting", "Buttons that sort chests and your inventory", null, () -> s.sorting, v -> s.sorting = v);
                toggle("Put away", "Middle click: into the chest what it already holds", null, () -> s.stowing, v -> s.stowing = v);
                toggle("Find in chests", "Search the chests on your own land", Suite.find, () -> s.finding, v -> s.finding = v, "Open", Finder::new, true);
                toggle("Recipes", "All recipes, also for the item under the mouse. With Shift: what it is used for", Suite.recipes, () -> s.recipes, v -> s.recipes = v);
                toggle("Sell button", "On chests, to make a shop of them", null, () -> s.selling, v -> s.selling = v);
                toggle("Look into shulker boxes", "Shows what is in them under the mouse", null, () -> s.peeking, v -> s.peeking = v);
                toggle("Refill your hand", "The next stack or tool from your bag", null, () -> s.refilling, v -> s.refilling = v);
            }
        }
    }

    @Override
    protected void init() {
        fillRows();
        top = Math.max(48, (height - 6 * ROW - 20) / 2);
        int l = (width - WIDE) / 2;
        for (Page p : Page.values()) {
            Button b = addRenderableWidget(Button.builder(Component.literal(p.name), w -> {
                page = p;
                rebuildWidgets();
            }).bounds(l + p.ordinal() * 95, top - 24, 92, 18).build());
            b.active = p != page;
        }
        for (int i = 0; i < rows.size(); i++) {
            Row r = rows.get(i);
            int y = top + i * ROW;
            Button b = addRenderableWidget(Button.builder(r.now.get(), w -> {
                r.next.run();
                Suite.settings.save();
                w.setMessage(r.now.get());
            }).bounds(l + WIDE - 126, y, 56, 20).createNarration(n -> Component.literal(r.name + ": " + r.now.get().getString())).build());
            if (r.name.equals("Invites")) b.setTooltip(Tooltip.create(Component.literal("While this is off, you cannot join servers that need an invite")));
            if (r.more != null) addRenderableWidget(Button.builder(Component.literal(r.more), w -> minecraft.gui.setScreen(r.to.get())).bounds(l + WIDE - 66, y, 62, 20).build()).active = !r.playing || minecraft.level != null;
        }
        addRenderableWidget(Button.builder(Component.literal("Done"), b -> onClose()).bounds(width / 2 - 60, top + 6 * ROW + 2, 120, 20).build());
    }

    @Override
    public void extractBackground(GuiGraphicsExtractor g, int mx, int my, float part) {
        super.extractBackground(g, mx, my, part);
        Canvas.panel(g, (width - WIDE) / 2 - 6, top - 44, (width + WIDE) / 2 + 6, top + 6 * ROW + 26);
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor g, int mx, int my, float part) {
        super.extractRenderState(g, mx, my, part);
        g.centeredText(font, title, width / 2, top - 38, Canvas.TEXT);
        int l = (width - WIDE) / 2;
        for (int i = 0; i < rows.size(); i++) {
            Row r = rows.get(i);
            int y = top + i * ROW;
            g.text(font, r.name + (r.key == null ? "" : Suite.keyOf(r.key)), l + 2, y + 1, Canvas.TEXT, false);
            g.text(font, font.plainSubstrByWidth(r.what, WIDE - 134), l + 2, y + 11, Canvas.FAINT, false);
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
