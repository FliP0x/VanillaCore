package voxspire.mixin;

import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.multiplayer.JoinMultiplayerScreen;
import net.minecraft.network.chat.Component;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import voxspire.login.InviteScreen;
import voxspire.login.Login;

/** Adds a button for invites to the server list, next to the one for adding a server. */
@Mixin(JoinMultiplayerScreen.class)
abstract class JoinMultiplayerScreenMixin extends Screen {
    @Shadow
    private Button joinButton;
    @Unique
    private Button voxspire$invite;

    private JoinMultiplayerScreenMixin(Component title) {
        super(title);
    }

    @Inject(method = "init", at = @At("TAIL"))
    private void voxspire$button(CallbackInfo ci) {
        voxspire$invite = null;
        if (!Login.on()) return;
        voxspire$invite = addRenderableWidget(Button.builder(Component.literal("Use an invite"), b -> minecraft.gui.setScreen(new InviteScreen((JoinMultiplayerScreen) (Object) this))).width(100).build());
        voxspire$arrange();
    }

    @Inject(method = "repositionElements", at = @At("TAIL"))
    private void voxspire$moved(CallbackInfo ci) {
        voxspire$arrange();
    }

    /** Makes room for a fourth button in the upper row, narrower ones if the window is small. */
    @Unique
    private void voxspire$arrange() {
        if (voxspire$invite == null || joinButton == null) {
            return;
        }
        var row = new java.util.ArrayList<Button>();
        for (var child : children()) {
            if (child instanceof Button b && b != voxspire$invite && b.getY() == joinButton.getY()) {
                row.add(b);
            }
        }
        row.sort(java.util.Comparator.comparingInt(Button::getX));
        row.add(voxspire$invite);
        int gap = 4, each = Math.min(100, (width - 8 - gap * (row.size() - 1)) / row.size());
        int x = (width - each * row.size() - gap * (row.size() - 1)) / 2;
        for (Button b : row) {
            b.setWidth(each);
            b.setPosition(x, joinButton.getY());
            x += each + gap;
        }
    }
}
