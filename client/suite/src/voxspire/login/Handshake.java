package voxspire.login;

import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.network.chat.Component;

/** What the login mod adds to the game's own login. */
public interface Handshake {
    /** The key that locked the encryption secret, or null while the connection is open to everybody. */
    byte[] voxspire$lock();
    byte[] voxspire$challenge();
    ServerData voxspire$target();
    void voxspire$leave(Component why);
    /** Whether this login is being given up. */
    boolean voxspire$left();
    /** The key in use, once the server has proved itself. */
    void voxspire$trust(Vault.Entry entry);
    Vault.Entry voxspire$trusted();
}
