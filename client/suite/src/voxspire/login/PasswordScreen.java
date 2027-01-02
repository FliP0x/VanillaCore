package voxspire.login;

import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.network.chat.CommonComponents;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.Style;
import net.minecraft.util.FormattedCharSequence;

/** Asks for the password of a server, once after each start of the game. */
public final class PasswordScreen extends Screen {
    private final Screen last;
    private final Vault.Entry entry;
    private final Runnable then;
    private EditBox password;
    private Button join;

    public PasswordScreen(Screen last, Vault.Entry entry, Runnable then) {
        super(Component.literal("Password for " + entry.name() + " on " + entry.address()));
        this.last = last;
        this.entry = entry;
        this.then = then;
    }

    static EditBox hidden(Screen s, net.minecraft.client.gui.Font font, int y, Component label) {
        EditBox b = new EditBox(font, s.width / 2 - 100, y, 200, 20, label);
        b.setMaxLength(128);
        b.addFormatter((text, offset) -> FormattedCharSequence.forward("*".repeat(text.length()), Style.EMPTY));
        return b;
    }

    @Override
    protected void init() {
        String old = password == null ? "" : password.getValue();
        password = addRenderableWidget(hidden(this, font, height / 2 - 20, Component.literal("Password")));
        password.setValue(old);
        password.setResponder(t -> join.active = !t.isEmpty());
        join = addRenderableWidget(Button.builder(Component.literal("Join"), b -> join()).bounds(width / 2 - 100, height / 2 + 14, 98, 20).build());
        join.active = !old.isEmpty();
        addRenderableWidget(Button.builder(CommonComponents.GUI_CANCEL, b -> onClose()).bounds(width / 2 + 2, height / 2 + 14, 98, 20).build());
    }

    @Override
    protected void setInitialFocus() {
        setInitialFocus(password);
    }

    @Override
    public boolean keyPressed(net.minecraft.client.input.KeyEvent event) {
        if (event.isConfirmation() && password.isFocused() && join.active) {
            join();
            return true;
        }
        return super.keyPressed(event);
    }

    private void join() {
        try {
            Login.type(entry, password.getValue());
        } catch (java.security.GeneralSecurityException e) {
            throw new IllegalStateException(e);
        }
        minecraft.gui.setScreen(last);
        then.run();
    }

    @Override
    public void onClose() {
        minecraft.gui.setScreen(last);
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor g) {
        float a = g.partialTicks();
        super.extractRenderState(g);
        g.centeredText(font, title, width / 2, height / 2 - 50, -1);
        g.centeredText(font, Component.literal("Forgotten? Ask for a new invite."), width / 2, height / 2 + 46, 0xFFA0A0A0);
    }
}
