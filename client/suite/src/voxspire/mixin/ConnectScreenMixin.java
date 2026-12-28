package voxspire.mixin;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.ConnectScreen;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.client.multiplayer.TransferState;
import net.minecraft.client.multiplayer.resolver.ServerAddress;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import voxspire.login.Login;
import voxspire.login.PasswordScreen;
import voxspire.login.Vault;

/** Asks for the password before connecting, since a server does not wait long. */
@Mixin(ConnectScreen.class)
abstract class ConnectScreenMixin {
    @Inject(method = "startConnecting", at = @At("HEAD"), cancellable = true)
    private static void voxspire$ask(Screen parent, Minecraft game, ServerAddress where, ServerData data, boolean quick, TransferState transfer, CallbackInfo ci) {
        if (!Login.on()) return;
        try {
            Vault.Entry e = Login.VAULT.at(data.ip, game.getUser().getName());
            if (e == null || !Login.asks(e)) return;
            ci.cancel();
            game.gui.setScreen(new PasswordScreen(parent, e, () -> ConnectScreen.startConnecting(parent, game, where, data, quick, transfer)));
        } catch (java.io.IOException e) {
            Login.LOG.error("Could not read the keys", e);
        }
    }
}
