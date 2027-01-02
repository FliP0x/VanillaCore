package light;

import io.netty.bootstrap.ServerBootstrap;
import io.netty.buffer.*;
import io.netty.channel.*;
import java.io.IOException;
import java.net.*;
import java.nio.*;
import java.nio.channels.SocketChannel;
import java.util.*;
import java.util.concurrent.*;
import net.minecraft.network.*;
import net.minecraft.network.protocol.*;
import net.minecraft.network.protocol.configuration.ConfigurationProtocols;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.server.network.ServerConnectionListener;

/**
 * The connections of players, for plugins that put something of theirs into them. Voxspire keeps the network itself, with
 * its encryption and compression. A packet only comes through here if a plugin wants to see it, or to change it.
 */
@SuppressWarnings({"unchecked", "rawtypes", "deprecation"})
final class DeepWire {
    // What Voxspire says, and what it is told.
    private static final int OPEN = 0, IN = 1, OUT = 2, IN_ASK = 3, OUT_ASK = 4, STATE = 5, WHO = 6, CLOSE = 7;
    private static final int EARLY = 0, BACK_IN = 1, BACK_OUT = 2, DONE = 3, TAP = 4, BACK_CLOSE = 5;
    private static SocketChannel line; private static final Map<Long, Pipe> pipes = new ConcurrentHashMap<>(); private static final Map<UUID, Pipe> whose = new ConcurrentHashMap<>();
    static final List<Connection> connections = Collections.synchronizedList(new ArrayList<>()); static final List<ChannelFuture> gates = Collections.synchronizedList(new ArrayList<>());
    private static Gate gate; private static List<String> plain; /** Whether connections come through here from their first packet on: 0 no, 1 yes, 2 only until somebody is in the world. */ private static int early; static ServerConnectionListener shown;

    static void start(net.minecraft.server.MinecraftServer s) {
        shown = Deep.blank(ServerConnectionListener.class); Deep.set(shown, "server", s); Deep.set(shown, "channels", gates); Deep.set(shown, "connections", connections); Deep.set(shown, "pendingConnections", new ConcurrentLinkedQueue<>()); shown.running = true;
        var where = System.getenv("VOXSPIRE_WIRE"); if (where == null) return; var w = where.split(" ");
        try {
            line = SocketChannel.open(new InetSocketAddress(InetAddress.getLoopbackAddress(), Integer.parseInt(w[0]))); line.setOption(StandardSocketOptions.TCP_NODELAY, true); whole(ByteBuffer.wrap(w[1].getBytes(java.nio.charset.StandardCharsets.US_ASCII)));
            ThreadFactory f = r -> { var t = new Thread(r, "Netty Server IO"); t.setDaemon(true); return t; };
            var one = new DefaultEventLoopGroup(1, f); var more = new DefaultEventLoopGroup(Math.max(1, Math.min(4, Runtime.getRuntime().availableProcessors() / 4)), f);
            var b = new ServerBootstrap().group(one, more).channelFactory(Gate::new).childHandler(new ChannelInitializer<Channel>() { @Override protected void initChannel(Channel c) { if (c instanceof Pipe p) p.fill(); else through(c); } });
            var bound = b.bind(new InetSocketAddress(InetAddress.getLoopbackAddress(), org.bukkit.Bukkit.getPort() & 0xffff)).syncUninterruptibly(); gate = (Gate) bound.channel(); gate.eventLoop().submit(() -> { }).syncUninterruptibly(); plain = gate.pipeline().names(); gates.add(bound);
            var t = new Thread(DeepWire::listen, "connections"); t.setDaemon(true); t.start(); one.scheduleWithFixedDelay(DeepWire::look, 50, 50, TimeUnit.MILLISECONDS);
        } catch (IOException | RuntimeException e) { line = null; Light.log.log(java.util.logging.Level.WARNING, "plugins cannot reach the connections of players", e); }
    }
    /** A plugin like Geyser brings players of its own without a network. Voxspire hears them like all others. */
    private static void through(Channel c) {
        c.pipeline().addLast("packet_handler", new ChannelInboundHandlerAdapter() {
            private Socket s; private java.io.OutputStream out;
            private boolean open(ChannelHandlerContext x) {
                if (s != null) return true;
                try {
                    s = new Socket(InetAddress.getLoopbackAddress(), org.bukkit.Bukkit.getPort() & 0xffff); s.setTcpNoDelay(true); out = s.getOutputStream(); var in = s.getInputStream();
                    Thread.ofVirtual().start(() -> { var b = new byte[1 << 16]; try { for (int n; (n = in.read(b)) >= 0; ) x.writeAndFlush(x.alloc().buffer(n).writeBytes(b, 0, n)).syncUninterruptibly(); } catch (Exception e) { /* One side has left. */ } x.close(); }); return true;
                } catch (IOException e) { Light.log.log(java.util.logging.Level.WARNING, "a player of a plugin cannot get in", e); x.close(); return false; }
            }
            @Override public void channelActive(ChannelHandlerContext x) { open(x); x.fireChannelActive(); }
            @Override public void channelRead(ChannelHandlerContext x, Object o) { if (!(o instanceof ByteBuf b)) { x.fireChannelRead(o); return; } try { if (open(x)) b.readBytes(out, b.readableBytes()); } catch (IOException e) { x.close(); } finally { b.release(); } }
            @Override public void channelInactive(ChannelHandlerContext x) { try { if (s != null) s.close(); } catch (IOException e) { /* It is gone. */ } x.fireChannelInactive(); }
        });
    }
    private static final int LEAVE = Ids.of("CONFIGURATION_FINISH");
    static Pipe of(UUID id) { return whose.get(id); }

    /** Whether somebody wants to see more than before. */
    static void look() {
        try {
            int now = !io.papermc.paper.network.ChannelInitializeListenerHolder.getListeners().isEmpty() || !gate.pipeline().names().equals(plain) ? 1 : DeepDoor.wanted() ? 2 : 0;
            if (now != early) { early = now; say(EARLY, 0, new byte[]{(byte) now}); }
            for (var p : pipes.values()) p.look();
        } catch (Throwable t) { Light.trouble(null, t); }
    }

    // ---- to and from Voxspire ----
    private static void whole(ByteBuffer b) throws IOException { while (b.hasRemaining()) line.write(b); }
    private static void say(int kind, long who, byte[] d) { say(kind, who, Unpooled.wrappedBuffer(d)); }
    private static void say(int kind, long who, ByteBuf d) {
        int n = d.readableBytes(); var b = ByteBuffer.allocate(13 + n).order(ByteOrder.LITTLE_ENDIAN); b.putInt(9 + n).put((byte) kind).putLong(who); d.getBytes(d.readerIndex(), b.duplicate().limit(13 + n)); b.position(0);
        synchronized (gates) { try { whole(b); } catch (IOException e) { /* The server is gone, and so are we in a moment. */ } }
    }
    private static void listen() {
        try {
            var in = new java.io.DataInputStream(new java.io.BufferedInputStream(java.nio.channels.Channels.newInputStream(line), 1 << 16));
            while (true) {
                int n = Integer.reverseBytes(in.readInt()); int kind = in.readByte(); long who = Long.reverseBytes(in.readLong()); var d = in.readNBytes(n - 9);
                if (kind == OPEN) {
                    var from = new InetSocketAddress(new String(d, 1, d.length - 1, java.nio.charset.StandardCharsets.UTF_8), 1024 + (int) (who % 60000)); var p = new Pipe(gate, who, from); p.tapped = d[0] != 0; if (d[0] == 0) p.state = 4; pipes.put(who, p);
                    gate.eventLoop().execute(() -> { gate.pipeline().fireChannelRead(p); gate.pipeline().fireChannelReadComplete(); }); continue;
                }
                var p = pipes.get(who); if (p == null) { if (kind == IN_ASK || kind == OUT_ASK) say(DONE, who, new byte[0]); continue; }
                switch (kind) {
                    case WHO -> { var b = ByteBuffer.wrap(d); p.id = new UUID(b.getLong(), b.getLong()); if (b.hasRemaining()) p.name = java.nio.charset.StandardCharsets.UTF_8.decode(b).toString(); whose.put(p.id, p); }
                    case CLOSE -> { pipes.remove(who); if (p.id != null) whose.remove(p.id, p); p.run(() -> { p.gone = true; p.close(); }); }
                    case STATE -> p.run(() -> { p.state = d[0]; if (d[0] >= 4 && early != 1 && p.size == p.pipeline().names().size()) p.tapped = false; });
                    case IN, IN_ASK -> p.run(() -> { p.pipeline().fireChannelRead(p.alloc().buffer(Math.max(64, d.length)).writeBytes(d)); p.pipeline().fireChannelReadComplete(); if (kind == IN_ASK) say(DONE, who, new byte[0]); });
                    case OUT, OUT_ASK -> p.run(() -> { if (d.length > 0 && !p.holds(d)) p.last.writeAndFlush(seen(p, p.alloc().buffer(Math.max(64, d.length)).writeBytes(d))); if (kind == OUT_ASK) say(DONE, who, new byte[0]); });
                }
            }
        } catch (IOException e) { /* The server is gone, and so are we in a moment. */ }
    }

    // ---- what plugins find ----
    /** Where connections come from. */
    static final class Gate extends AbstractServerChannel {
        private final ChannelConfig config = new DefaultChannelConfig(this); private volatile SocketAddress at; private volatile boolean closed;
        @Override protected boolean isCompatible(EventLoop l) { return true; } @Override protected SocketAddress localAddress0() { return at; } @Override protected void doBind(SocketAddress a) { at = a; } @Override protected void doClose() { closed = true; } @Override protected void doBeginRead() { }
        @Override public ChannelConfig config() { return config; } @Override public boolean isOpen() { return !closed; } @Override public boolean isActive() { return at != null && !closed; }
    }

    /** The connection of one player. */
    static final class Pipe extends AbstractChannel {
        final long who; final InetSocketAddress from; volatile UUID id; volatile String name = ""; volatile net.minecraft.server.level.ClientInformation info; volatile DeepDoor door; private byte[] kept; final DeepPlayer.Line line = Deep.blank(DeepPlayer.Line.class); ChannelHandlerContext last; volatile boolean tapped, gone, objects; volatile int state;
        private final ChannelConfig config = new DefaultChannelConfig(this); private volatile boolean closed, there; private List<Runnable> before = new ArrayList<>(); private int size;
        Pipe(Channel up, long who, InetSocketAddress from) { super(up); this.who = who; this.from = from; line.channel = this; line.address = from; net.minecraft.network.Connection up_ = line; up_.channel = this; up_.address = from; Deep.set(line, "receiving", PacketFlow.SERVERBOUND); }

        /** What comes before it is ready waits. */
        void run(Runnable r) { synchronized (this) { if (before != null) { before.add(r); return; } } eventLoop().execute(r); }
        void fill() {
            var p = pipeline(); p.addLast("timeout", new ChannelInboundHandlerAdapter()); p.addLast("splitter", new ChannelInboundHandlerAdapter()); p.addLast("decoder", new Reads(this)); p.addLast("prepender", new ChannelOutboundHandlerAdapter()); p.addLast("encoder", new Writes(this)); p.addLast("packet_handler", line);
            last = p.context("packet_handler"); size = p.names().size(); connections.add(line); io.papermc.paper.network.ChannelInitializeListenerHolder.callListeners(this);
            eventLoop().execute(() -> { look(); synchronized (this) { var l = before; before = null; l.forEach(eventLoop()::execute); } });
        }
        /** From now on this one comes through here. */
        void tap() { if (!tapped) { tapped = true; say(TAP, who, new byte[0]); } }
        void look() {
            var n = pipeline().names(); if (n.size() == size || last == null) return; size = n.size(); objects = n.indexOf("packet_handler") > n.indexOf("encoder") + 1;
            tap();
        }
        @Override protected AbstractUnsafe newUnsafe() { return new AbstractUnsafe() { @Override public void connect(SocketAddress a, SocketAddress b, ChannelPromise p) { p.setFailure(new UnsupportedOperationException()); } }; }
        @Override protected boolean isCompatible(EventLoop l) { return true; } @Override protected SocketAddress localAddress0() { return gate.at; } @Override protected SocketAddress remoteAddress0() { return from; } @Override protected void doBind(SocketAddress a) { } @Override protected void doDisconnect() { doClose(); } @Override protected void doBeginRead() { }
        @Override protected void doClose() { if (closed) return; closed = true; connections.remove(line); if (!gone) say(BACK_CLOSE, who, new byte[0]); }
        @Override protected void doWrite(ChannelOutboundBuffer l) { for (Object o; (o = l.current()) != null; l.remove()) if (o instanceof ByteBuf b && b.isReadable()) say(BACK_OUT, who, b); }
        @Override public ChannelConfig config() { return config; } @Override public boolean isOpen() { return !closed; } @Override public boolean isActive() { return !closed; } @Override public ChannelMetadata metadata() { return META; }
        void in(Object o) { if (state == 3 && o instanceof ByteBuf b) hears(b); if (o instanceof ByteBuf b && state >= 4 && id != null && DeepMenus.has(id)) { int at = b.readerIndex(); try { o = reads().codec().decode(b); b.release(); } catch (RuntimeException e) { b.readerIndex(at); } } if (o instanceof Packet<?> k && DeepMenus.took(this, k)) return; if (o instanceof ByteBuf b) { if (b.isReadable()) say(BACK_IN, who, b); /* Some look at a packet, pass it on and pass on again what is left of it. */ b.skipBytes(b.readableBytes()); b.release(); } else if (o instanceof Packet<?> k) { var b = alloc().buffer(); try { reads().codec().encode(b, (Packet) k); say(BACK_IN, who, b); } finally { b.release(); } } }
        /** The last packet before the world waits here until plugins are done with whoever comes. */
        boolean holds(byte[] d) {
            if (state != 3 || door != null || d[0] != LEAVE || id == null || !DeepDoor.wanted()) return false; kept = d; try { door = new DeepDoor(this); door.start(); return true; } catch (RuntimeException | LinkageError e) { Light.trouble(null, e); return false; }
        }
        void finish() { eventLoop().execute(() -> { door = null; last.writeAndFlush(seen(this, alloc().buffer().writeBytes(kept))); }); }
        /** Something that a plugin sends to somebody who is not in the world. */
        void give(Packet<?> k) { eventLoop().execute(() -> last.writeAndFlush(k)); }
        /** What comes in before the world does. */
        private void hears(ByteBuf b) {
            if (!DeepDoor.wanted()) return; int at = b.readerIndex(); try { var k = (Packet<?>) ConfigurationProtocols.SERVERBOUND.codec().decode(b); if (k instanceof net.minecraft.network.protocol.common.ServerboundClientInformationPacket i) info = i.information(); var o = door; if (o != null) o.got(k); } catch (RuntimeException e) { /* Voxspire says what is wrong with it. */ } finally { b.readerIndex(at); }
        }
        ProtocolInfo reads() { return state >= 4 ? play : ConfigurationProtocols.SERVERBOUND; } ProtocolInfo writes() { return state >= 4 ? Deep.protocol() : ConfigurationProtocols.CLIENTBOUND; }
    }
    private static final ChannelMetadata META = new ChannelMetadata(false);
    private static final ProtocolInfo<?> play = GameProtocols.SERVERBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(Deep.all), new GameProtocols.Context() { public boolean hasInfiniteMaterials() { return true; } public boolean canUseCommandBlocks() { return true; } });

    /** Makes one of Mojang's packets out of bytes, if a plugin that comes later wants to see those. */
    static final class Reads extends ChannelInboundHandlerAdapter {
        private final Pipe p; Reads(Pipe p) { this.p = p; }
        @Override public void channelRead(ChannelHandlerContext c, Object o) {
            if (o instanceof ByteBuf b && p.objects && p.state >= 3) { int at = b.readerIndex(); Object k; try { k = p.reads().codec().decode(b); } catch (RuntimeException e) { b.readerIndex(at); c.fireChannelRead(b); return; } b.release(); o = k; }
            c.fireChannelRead(o);
        }
    }
    /** And the other way round. What Voxspire sends goes by as it is, unless somebody wants to see it as a packet. */
    static final class Writes extends ChannelOutboundHandlerAdapter {
        private final Pipe p; Writes(Pipe p) { this.p = p; }
        @Override public void write(ChannelHandlerContext c, Object o, ChannelPromise done) {
            if (!(o instanceof Packet<?> k)) { c.write(o, done); return; }
            var l = new ArrayList<Packet<?>>(); if (k instanceof BundlePacket<?>) Deep.protocol().bundlerInfo().unbundlePacket((Packet) k, x -> l.add((Packet<?>) x)); else l.add(k);
            for (int i = 0; i < l.size(); i++) { var b = c.alloc().buffer(); p.writes().codec().encode(b, l.get(i)); c.write(b, i == l.size() - 1 ? done : c.newPromise()); }
        }
    }
    /** For those between it and the end. */
    static Object seen(Pipe p, ByteBuf b) { if (!p.objects || p.state < 3) return b; int at = b.readerIndex(); try { var k = p.writes().codec().decode(b); b.release(); return k; } catch (RuntimeException e) { b.readerIndex(at); return b; } }
}
