package voxspire.mixin;

import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientHandshakePacketListenerImpl;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.network.Connection;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.login.ClientboundKeyPacket;
import net.minecraft.network.protocol.login.ClientboundLoginFinishedPacket;
import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import voxspire.login.Handshake;
import voxspire.login.Login;
import voxspire.login.Vault;

/** Keeps what the server's signature has to cover, and refuses servers that skip the proof. */
@Mixin(ClientHandshakePacketListenerImpl.class)
abstract class HandshakeMixin implements Handshake {
    @Shadow @Final private Connection connection;
    @Shadow @Final private Minecraft minecraft;
    @Shadow @Final private ServerData serverData;
    @Unique private volatile byte[] voxspire$lock;
    @Unique private volatile byte[] voxspire$challenge;
    @Unique private volatile Vault.Entry voxspire$trusted;
    @Unique private volatile boolean voxspire$left;

    @Inject(method = "handleKey", at = @At("HEAD"))
    private void voxspire$keep(ClientboundKeyPacket packet, CallbackInfo ci) {
        // Exactly the key that the game uses, whatever else the packet may hold.
        voxspire$lock = packet.serverKey().getEncoded();
        voxspire$challenge = java.nio.ByteBuffer.allocate(8).putLong(packet.salt()).array();
    }

    @Inject(method = "handleLoginFinished", at = @At("HEAD"), cancellable = true)
    private void voxspire$guard(ClientboundLoginFinishedPacket packet, CallbackInfo ci) {
        if (!Login.on() || voxspire$trusted != null || serverData == null) return;
        try {
            if (Login.VAULT.at(serverData.ip, minecraft.getUser().getName()) == null) return;
        } catch (java.io.IOException e) {
            Login.LOG.error("Could not read the keys", e);
        }
        ci.cancel();
        voxspire$leave(Component.literal("This server did not prove that it is the one you were invited to.\nIf it checks Microsoft accounts now, ask for a new invite."));
    }

    @Override public byte[] voxspire$lock() { return voxspire$lock; }
    @Override public byte[] voxspire$challenge() { return voxspire$challenge; }
    @Override public ServerData voxspire$target() { return serverData; }
    @Override public boolean voxspire$left() { return voxspire$left; }

    /** On the game's own thread, as the game closes a connection before it notes the reason, and could show none. */
    @Override public void voxspire$leave(Component why) {
        voxspire$left = true;
        minecraft.execute(() -> connection.disconnect(why));
    }
    @Override public void voxspire$trust(Vault.Entry entry) { voxspire$trusted = entry; }
    @Override public Vault.Entry voxspire$trusted() { return voxspire$trusted; }
}
