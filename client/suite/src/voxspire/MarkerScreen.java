package voxspire;

import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.network.chat.Component;

/** Makes a marker or changes one. */
final class MarkerScreen extends Screen {
    private final Screen back;
    private final Markers.Marker old;
    private final String world;
    private final int[] at;
    private String name;
    private int colour;
    private EditBox text;
    private final EditBox[] numbers = new EditBox[3];
    private Button save;
    private boolean share;

    MarkerScreen(Screen back, Markers.Marker old, String world, int x, int y, int z) {
        super(Component.literal(old == null ? "New marker" : "Change marker"));
        this.back = back;
        this.old = old;
        this.world = world;
        at = new int[] { x, y, z };
        name = old == null ? "" : old.name;
        colour = old == null ? Markers.COLOURS[Suite.markers.all.size() % Markers.COLOURS.length] : old.colour;
    }

    @Override
    protected void init() {
        int l = width / 2 - 100, t = height / 2 - 60;
        text = addRenderableWidget(new EditBox(font, l, t + 14, 200, 18, Component.literal("Name")));
        text.setMaxLength(48);
        text.setHint(Component.literal("Name"));
        text.setValue(name);
        text.setResponder(s -> name = s);
        for (int i = 0; i < 3; i++) {
            numbers[i] = addRenderableWidget(new EditBox(font, l + i * 68, t + 50, 64, 18, Component.literal("XYZ".substring(i, i + 1))));
            numbers[i].setMaxLength(9);
            numbers[i].setValue("" + at[i]);
            numbers[i].setResponder(s -> check());
        }
        for (int i = 0; i < Markers.COLOURS.length; i++) {
            int c = Markers.COLOURS[i];
            addRenderableWidget(Button.builder(Component.literal("\u25C6").withColor(c & 0xFFFFFF), b -> colour = c).bounds(l + i * 22, t + 78, 20, 18).build());
        }
        save = addRenderableWidget(Button.builder(Component.literal("Save"), b -> save()).bounds(l, t + 106, 98, 20).build());
        addRenderableWidget(Button.builder(Component.literal("Cancel"), b -> onClose()).bounds(l + 102, t + 106, 98, 20).build());
        if (old == null && Land.canShare()) addRenderableWidget(Button.builder(sharing(), b -> {
            share = !share;
            b.setMessage(sharing());
        }).bounds(l, t + 130, 200, 20).build());
        setInitialFocus(text);
        check();
    }

    private Component sharing() {
        return Component.literal("Share with party: " + (share ? "yes" : "no"));
    }

    private void check() {
        boolean good = true;
        for (int i = 0; i < 3; i++) try {
            if (numbers[i] != null) at[i] = Integer.parseInt(numbers[i].getValue().trim());
        } catch (NumberFormatException e) {
            good = false;
        }
        if (save != null) save.active = good;
    }

    private void save() {
        if (Suite.markers == null || !save.active) return;
        String n = name.isBlank() ? "Marker" : name.strip();
        if (old == null) {
            var m = Suite.markers.add(n, world, at[0], at[1], at[2], colour);
            if (share) Land.share(m);
        } else {
            old.name = n;
            old.x = at[0];
            old.y = at[1];
            old.z = at[2];
            old.colour = colour;
            old.death = false;
            Suite.markers.save();
        }
        onClose();
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor g, int mx, int my, float part) {
        super.extractRenderState(g, mx, my, part);
        int l = width / 2 - 100, t = height / 2 - 60;
        Canvas.sprite(g, Canvas.flag(), l + 6, t + 4, 12, 0, colour);
        g.text(font, title, l + 16, t, Canvas.TEXT);
        g.text(font, "X, Y, Z in " + world.replace('_', ' '), l, t + 38, Canvas.FAINT);
    }

    @Override
    public boolean keyPressed(KeyEvent e) {
        if (!e.isConfirmation() || getFocused() instanceof Button) return super.keyPressed(e);
        save();
        return true;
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
