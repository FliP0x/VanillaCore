package light;

import java.util.*;
import java.util.concurrent.*;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.common.*;
import net.minecraft.network.protocol.cookie.ServerboundCookieResponsePacket;
import net.minecraft.server.level.ClientInformation;
import net.minecraft.server.network.*;

/**
 * Somebody at the door: known, but not in the world yet. Plugins may show them something and wait for what they answer, as
 * long as they like, on a thread of their own. The server only goes on once the last packet of this time is through.
 */
@SuppressWarnings({"unchecked", "rawtypes"})
final class DeepDoor {
    private static final Class<?>[] EVENTS = {io.papermc.paper.event.connection.configuration.AsyncPlayerConnectionConfigureEvent.class, io.papermc.paper.event.connection.configuration.PlayerConnectionInitialConfigureEvent.class};
    static boolean wanted() { return Events.on(EVENTS) || Events.on(Events.ARRIVING); }
    private static final ConfigurationTask.Type LAST = new ConfigurationTask.Type("voxspire:done");
    final DeepWire.Pipe pipe; final ServerConfigurationPacketListenerImpl ears; final io.papermc.paper.connection.PlayerConfigurationConnection door; volatile boolean open = true; private final CountDownLatch through = new CountDownLatch(1);

    /** What we know better than they do. All the rest is done by Paper's own class, which sends packets. */
    final class Us extends Light.Body {
        public Object getProfile() { return Profiles.make(pipe.id, pipe.name); } public boolean isConnected() { return pipe.isOpen() && open; } public Object getAddress() { return pipe.from; } public Object getClientAddress() { return pipe.from; }
        public void disconnect(net.kyori.adventure.text.Component c) { no(c); } public void completeReconfiguration() { }
    }

    DeepDoor(DeepWire.Pipe p) {
        pipe = p; door = Light.as(io.papermc.paper.connection.PlayerConfigurationConnection.class, new Us()); Deep.it().connect(door, p.id, p.name, p.from); ears = Deep.get(door, "packetListener"); Deep.set(door, "requestedCookies", new ConcurrentHashMap<>()); Deep.set(p.line, "packetListener", ears);
        if (p.info != null) ears.clientInformation = p.info;
    }
    private void no(net.kyori.adventure.text.Component c) { if (!open) return; open = false; pipe.give(new ClientboundDisconnectPacket(io.papermc.paper.adventure.PaperAdventure.asVanilla(c))); through.countDown(); pipe.eventLoop().schedule(() -> pipe.close(), 200, TimeUnit.MILLISECONDS); }

    void start() { Thread.ofVirtual().name("door of " + pipe.name).start(this::run); pipe.eventLoop().schedule(this::alive, 10, TimeUnit.SECONDS); }
    /** The game leaves if it hears nothing for half a minute. */
    private void alive() { if (!open || !pipe.isOpen()) return; pipe.give(new ClientboundKeepAlivePacket(System.nanoTime() / 1_000_000)); pipe.eventLoop().schedule(this::alive, 10, TimeUnit.SECONDS); }
    private void run() {
        try {
            var no = Events.before(pipe.id, pipe.name, pipe.from.getAddress()); if (no != null) { no(no); return; }
            Events.fire(new io.papermc.paper.event.connection.configuration.PlayerConnectionInitialConfigureEvent(door));
            Events.fire(new io.papermc.paper.event.connection.configuration.AsyncPlayerConnectionConfigureEvent(door));
            Events.arriving(door, pipe.id);
            // Steps that plugins have put into Mojang's own list, one after the other.
            Queue<ConfigurationTask> l = Deep.get(ears, "configurationTasks");
            if (open && !l.isEmpty()) {
                l.add(new ConfigurationTask() { public void start(java.util.function.Consumer<Packet<?>> to) { through.countDown(); } public Type type() { return LAST; } });
                var next = ServerConfigurationPacketListenerImpl.class.getDeclaredMethod("startNextTask"); next.setAccessible(true); next.invoke(ears); while (!through.await(1, TimeUnit.SECONDS)) if (!pipe.isOpen()) return;
            }
        } catch (Throwable t) { Light.trouble(null, t); }
        if (!open || !pipe.isOpen()) return; open = false; Events.through.add(pipe.id); pipe.finish();
    }
    /** Something from the player. What Voxspire itself needs of it, it gets as well. */
    void got(Packet<?> k) {
        if (k instanceof ServerboundClientInformationPacket i) { ears.clientInformation = i.information(); return; }
        if (k instanceof ServerboundCookieResponsePacket || k instanceof ServerboundCustomClickActionPacket || k instanceof ServerboundResourcePackPacket || k instanceof ServerboundCustomPayloadPacket) Tasks.soon(() -> { if (!open) return; if (k instanceof ServerboundCustomClickActionPacket) Deep.clicks(); ((Packet) k).handle(ears); });
    }
}
