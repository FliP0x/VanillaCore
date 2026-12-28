package voxspire;

import java.util.function.BooleanSupplier;
import java.util.function.Consumer;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.network.chat.Component;

/** What both maps show, and how. */
final class MapSettingsScreen extends Screen {
    private final Screen back;
    private int n;

    MapSettingsScreen(Screen back) {
        super(Component.literal("Map settings"));
        this.back = back;
    }

    @Override
    protected void init() {
        Settings s = Suite.settings;
        n = 0;
        toggle("Turns with you", () -> s.turning, v -> s.turning = v);
        toggle("Coordinates", () -> s.coordinates, v -> s.coordinates = v);
        choice(() -> "Corner: " + s.corner.name().toLowerCase().replace('_', ' '), () -> s.corner = Settings.Corner.values()[(s.corner.ordinal() + 1) % 4]);
        choice(() -> "Size: " + s.size, () -> s.size = s.size >= 200 ? 80 : s.size / 20 * 20 + 20);
        choice(() -> "Zoom: " + (s.zoom < 1 ? "1/" + Math.round(1 / s.zoom) : Math.round(s.zoom)), () -> s.zoom = s.zoom >= 4 ? .25f : s.zoom * 2);
        choice(() -> "Caves: " + switch (s.caves) { case AUTO -> "in the dark"; case NEVER -> "never"; case ALWAYS -> "always"; }, () -> s.caves = Settings.Caves.values()[(s.caves.ordinal() + 1) % 3]);
        toggle("Players", () -> s.players, v -> s.players = v);
        toggle("Monsters", () -> s.monsters, v -> s.monsters = v);
        toggle("Animals", () -> s.animals, v -> s.animals = v);
        toggle("Items", () -> s.items, v -> s.items = v);
        toggle("Claims", () -> s.claims, v -> s.claims = v);
        toggle("Markers in the world", () -> s.markersInWorld, v -> s.markersInWorld = v);
        toggle("Markers of the party", () -> s.partyMarkers, v -> s.partyMarkers = v);
        toggle("Waystones and places", () -> s.places, v -> s.places = v);
        toggle("Portals", () -> s.portals, v -> s.portals = v);
        toggle("Marker where you die", () -> s.deathMarkers, v -> s.deathMarkers = v);
        toggle("What you dropped there", () -> s.deathItems, v -> s.deathItems = v);
        choice(() -> "Found chests shine: " + (s.lightSeconds < 60 ? s.lightSeconds + " s" : s.lightSeconds / 60 + " min"), () -> s.lightSeconds = switch (s.lightSeconds) { case 30 -> 60; case 60 -> 120; case 120 -> 300; case 300 -> 600; default -> 30; });
        toggle("They go dark up close", () -> s.lightEnds, v -> s.lightEnds = v);
        choice(() -> "Faces: " + switch (s.icons) { case SHIFT -> "while holding Shift"; case ALWAYS -> "always"; case NEVER -> "never"; }, () -> s.icons = Settings.Icons.values()[(s.icons.ordinal() + 1) % 3]);
        addRenderableWidget(Button.builder(Component.literal("Done"), b -> onClose()).bounds(width / 2 - 60, height - 26, 120, 20).build());
    }

    private void toggle(String name, BooleanSupplier now, Consumer<Boolean> set) {
        choice(() -> name + ": " + (now.getAsBoolean() ? "on" : "off"), () -> set.accept(!now.getAsBoolean()));
    }

    private void choice(java.util.function.Supplier<String> text, Runnable next) {
        int x = width / 2 - 153 + n % 2 * 156, y = 26 + n / 2 * 18;
        n++;
        addRenderableWidget(Button.builder(Component.literal(text.get()), b -> {
            next.run();
            Suite.settings.save();
            b.setMessage(Component.literal(text.get()));
        }).bounds(x, y, 150, 17).build());
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor g, int mx, int my, float part) {
        super.extractRenderState(g, mx, my, part);
        g.centeredText(font, title, width / 2, 12, Canvas.TEXT);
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
