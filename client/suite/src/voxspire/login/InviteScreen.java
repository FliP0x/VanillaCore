package voxspire.login;

import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.multiplayer.JoinMultiplayerScreen;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.client.multiplayer.ServerList;
import net.minecraft.network.chat.CommonComponents;
import net.minecraft.network.chat.Component;

/** Takes an invite, and a new password if the server wants one, and joins. */
public final class InviteScreen extends Screen {
    private final JoinMultiplayerScreen last;
    private EditBox line, first, second;
    private Button join;
    private Component hint = Component.empty();
    private Vault.Invite invite;

    public InviteScreen(JoinMultiplayerScreen last) {
        super(Component.literal("Join with an invite"));
        this.last = last;
    }

    @Override
    protected void init() {
        String[] old = line == null ? new String[] {"", "", ""} : new String[] {line.getValue(), first.getValue(), second.getValue()};
        int top = height / 2 - 70;
        line = addRenderableWidget(new EditBox(font, width / 2 - 100, top, 200, 20, Component.literal("Invite")));
        line.setMaxLength(1024);
        line.setValue(old[0]);
        first = addRenderableWidget(PasswordScreen.hidden(this, font, top + 38, Component.literal("New password")));
        first.setValue(old[1]);
        second = addRenderableWidget(PasswordScreen.hidden(this, font, top + 76, Component.literal("Password again")));
        second.setValue(old[2]);
        join = addRenderableWidget(Button.builder(Component.literal("Join"), b -> join()).bounds(width / 2 - 100, top + 120, 98, 20).build());
        addRenderableWidget(Button.builder(CommonComponents.GUI_CANCEL, b -> onClose()).bounds(width / 2 + 2, top + 120, 98, 20).build());
        for (EditBox b : new EditBox[] {line, first, second}) b.setResponder(t -> check());
        check();
    }

    @Override
    protected void setInitialFocus() {
        setInitialFocus(line);
    }

    private void check() {
        invite = null;
        String problem = problem();
        join.active = problem == null;
        boolean asks = invite == null || !invite.mojang();
        first.setVisible(asks);
        second.setVisible(asks);
        hint = problem != null ? Component.literal(problem) : Component.literal("Leads to " + invite.address());
    }

    /** What is still missing, or null. */
    private String problem() {
        if (line.getValue().isBlank()) return "Paste the whole line you were sent";
        try {
            invite = Vault.Invite.read(line.getValue());
        } catch (IllegalArgumentException e) {
            return e.getMessage();
        }
        String me = minecraft.getUser().getName();
        if (!invite.name().equalsIgnoreCase(me)) return "This invite is for " + invite.name() + ", but you are playing as " + me;
        if (invite.mojang()) return null;
        if (first.getValue().length() < Vault.SHORTEST_PASSWORD) return "Choose a password with at least " + Vault.SHORTEST_PASSWORD + " characters";
        return first.getValue().equals(second.getValue()) ? null : "The two passwords differ";
    }

    private void join() {
        ServerData server;
        try {
            if (invite.mojang()) {
                Login.VAULT.retire(invite.address(), invite.name());
            } else {
                Vault.Entry e = Login.VAULT.accept(invite);
                Login.type(e, first.getValue());
            }
            ServerList all = new ServerList(minecraft);
            all.load();
            server = all.get(invite.address());
            if (server == null) {
                server = new ServerData("Voxspire", invite.address(), ServerData.Type.OTHER);
                all.add(server, false);
                all.save();
            }
        } catch (Exception e) {
            Login.LOG.error("Could not use the invite", e);
            hint = Component.literal("Could not use the invite: " + e.getMessage());
            return;
        }
        minecraft.gui.setScreen(last);
        last.join(server);
    }

    @Override
    public void onClose() {
        minecraft.gui.setScreen(last);
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor g) {
        super.extractRenderState(g);
        int left = width / 2 - 100, top = height / 2 - 70;
        g.centeredText(font, title, width / 2, top - 34, -1);
        g.text(font, Component.literal("Invite"), left, top - 11, 0xFFA0A0A0);
        if (first.isVisible()) {
            g.text(font, Component.literal("New password for this server"), left, top + 27, 0xFFA0A0A0);
            g.text(font, Component.literal("Password again"), left, top + 65, 0xFFA0A0A0);
        }
        g.centeredText(font, hint, width / 2, top + 104, join.active ? 0xFF80FF80 : 0xFFFFC060);
    }
}
