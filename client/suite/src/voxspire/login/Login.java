package voxspire.login;

import io.netty.buffer.Unpooled;
import java.util.Map;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import net.fabricmc.fabric.api.client.networking.v1.ClientLoginNetworking;
import net.minecraft.client.Minecraft;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.resources.Identifier;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import voxspire.Suite;

/** Lets players into Voxspire servers with a key file and a password. */
public final class Login {
    public static final Logger LOG = LoggerFactory.getLogger("Voxspire Suite Login");
    public static final Vault VAULT = new Vault(Vault.home());
    private static final Component FAKE = Component.literal("This is NOT the server you were invited to, so the login was stopped.\nTell whoever runs the server.");

    /** A password typed since the game started. `used` turns true with its first login, and `good` once the server took it. */
    private record Typed(byte[] password, boolean used, boolean good) {}

    private static final Map<String, Typed> TYPED = new ConcurrentHashMap<>();

    private Login() {}

    /** Switched off, the mod keeps out of every login. */
    public static boolean on() {
        return Suite.settings.login;
    }

    public static void start() {
        ClientLoginNetworking.registerGlobalReceiver(Identifier.parse(Vault.CHANNEL), (client, handler, in, listeners) -> {
            if (!on()) return CompletableFuture.completedFuture(null);
            byte[] question = new byte[in.readableBytes()];
            in.readBytes(question);
            byte[] answer = null;
            try {
                answer = answer(client, (Handshake) handler, question);
            } catch (Exception e) {
                // The server then says that the mod did not answer.
                LOG.error("Could not answer the server", e);
            }
            // No answer at all, or the server's reply could hide why we leave.
            if (((Handshake) handler).voxspire$left()) return new CompletableFuture<>();
            return CompletableFuture.completedFuture(answer == null ? null : new FriendlyByteBuf(Unpooled.wrappedBuffer(answer)));
        });
    }

    private static byte[] answer(Minecraft client, Handshake h, byte[] question) throws Exception {
        byte[] token = Vault.token(question);
        if (token != null) {
            Vault.Entry e = h.voxspire$trusted();
            if (e == null) return null;
            e.store(token);
            TYPED.computeIfPresent(e.id(), (id, t) -> new Typed(t.password, true, true));
            return new byte[0];
        }
        if (h.voxspire$lock() == null) {
            h.voxspire$leave(FAKE);
            return null;
        }
        Vault.Greeting g;
        try {
            g = Vault.Greeting.read(question, h.voxspire$lock(), h.voxspire$challenge());
        } catch (java.security.GeneralSecurityException e) {
            LOG.warn("The server could not prove who it is", e);
            h.voxspire$leave(FAKE);
            return null;
        }
        if (g == null) return null;
        String name = client.getUser().getName();
        Vault.Entry expected = h.voxspire$target() == null ? null : VAULT.at(h.voxspire$target().ip, name);
        Vault.Entry e = VAULT.find(g.server, name);
        if (expected != null && (e == null || !e.id().equals(expected.id()))) {
            h.voxspire$leave(FAKE);
            return null;
        }
        if (e == null) return null;
        Typed t = TYPED.get(e.id());
        if (t == null) {
            h.voxspire$leave(Component.literal("This server has a new address. Edit it in your server list to\n" + e.address() + "\nor ask for a new invite."));
            return null;
        }
        TYPED.put(e.id(), new Typed(t.password, true, t.good));
        h.voxspire$trust(e);
        return g.answer(e, t.password, name);
    }

    /** Whether the player has to type the password before joining. One the server refused is asked for again. */
    public static boolean asks(Vault.Entry e) {
        Typed t = TYPED.get(e.id());
        return t == null || t.used && !t.good;
    }

    public static void type(Vault.Entry e, String password) throws java.security.GeneralSecurityException {
        TYPED.put(e.id(), new Typed(e.stretch(password), false, false));
    }
}
