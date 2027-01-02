package light;

import java.io.*;
import java.lang.reflect.*;
import java.nio.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.concurrent.*;
import java.util.concurrent.locks.*;
import java.util.function.*;
import java.util.logging.*;

/** Runs plugins made for Paper without a Paper server. What they ask for goes to Voxspire over a pipe. */
public final class Light {
    static final Logger log = Logger.getLogger("light");
    static DataOutputStream out;
    static DataInputStream in;
    static Thread main;

    // ---- what goes over the pipe ----
    static final class Pack {
        ByteBuffer b = ByteBuffer.allocate(256).order(ByteOrder.LITTLE_ENDIAN);
        Pack room(int n) { if (b.remaining() < n) { var c = ByteBuffer.allocate(Math.max(b.capacity() * 2, b.position() + n)).order(ByteOrder.LITTLE_ENDIAN); b.flip(); c.put(b); b = c; } return this; }
        Pack u8(int v) { room(1).b.put((byte) v); return this; }
        Pack bool(boolean v) { return u8(v ? 1 : 0); }
        Pack i32(int v) { room(4).b.putInt(v); return this; }
        Pack f64(double v) { room(8).b.putDouble(v); return this; }
        Pack bytes(byte[] v) { i32(v.length).room(v.length).b.put(v); return this; }
        Pack str(String s) { return bytes(s.getBytes(StandardCharsets.UTF_8)); }
        Pack id(UUID u) { room(16).b.putLong(u.getLeastSignificantBits()).putLong(u.getMostSignificantBits()); return this; }
        Pack spot(org.bukkit.Location l) { return str(l.getWorld() == null ? "" : Worlds.ours(l.getWorld())).f64(l.getX()).f64(l.getY()).f64(l.getZ()).f64(l.getYaw()).f64(l.getPitch()); }
        Pack item(org.bukkit.inventory.ItemStack s) { var t = Thing.of(s); if (t == null || t.isEmpty()) return bool(false); return bool(true).str(t.name()).i32(t.amount).bytes(t.data()); }
        <T> Pack maybe(T v, BiConsumer<Pack, T> f) { bool(v != null); if (v != null) f.accept(this, v); return this; }
        <T> Pack list(Collection<T> l, BiConsumer<Pack, T> f) { i32(l.size()); for (T t : l) f.accept(this, t); return this; }
        byte[] all() { return Arrays.copyOf(b.array(), b.position()); }
    }

    record Unpack(ByteBuffer b) {
        Unpack(byte[] d) { this(ByteBuffer.wrap(d).order(ByteOrder.LITTLE_ENDIAN)); }
        int u8() { return b.get() & 255; }
        boolean bool() { return b.get() != 0; }
        int i32() { return b.getInt(); }
        double f64() { return b.getDouble(); }
        byte[] bytes() { byte[] d = new byte[b.getInt()]; b.get(d); return d; }
        String str() { return new String(bytes(), StandardCharsets.UTF_8); }
        UUID id() { long low = b.getLong(); return new UUID(b.getLong(), low); }
        <T> T maybe(Supplier<T> f) { return bool() ? f.get() : null; }
        <T> List<T> list(Supplier<T> f) { int n = i32(); var l = new ArrayList<T>(n); while (n-- > 0) l.add(f.get()); return l; }
        Person player() { return new Person(id(), str(), bool()); }
        org.bukkit.Location spot() { return new org.bukkit.Location(Worlds.of(str()), f64(), f64(), f64(), (float) f64(), (float) f64()); }
        Found being() { return new Found(id(), str(), str()); }
        At block() { return new At(str(), i32(), i32(), i32(), str()); }
        Thing item() { str(); i32(); return Thing.read(bytes()); }
        Tag tag() { return Nbt.read(bytes()); }
    }
    record Person(UUID id, String name, boolean op) {}
    record Found(UUID id, String kind, String name) { org.bukkit.entity.Entity entity() { return Beings.of(id, kind, name); } }
    record At(String world, int x, int y, int z, String name) { org.bukkit.block.Block block() { return Blocks.at(Worlds.of(world), x, y, z); } }

    static final int GET = 0, SET = 1, NAMES = 2, ONLINE = 3, SPOT = 4, HELD = 5, GIVE = 7, TELL = 8, ANNOUNCE = 9, SEND = 10, RUN = 12, AFTER = 13, BLOCKAT = 14, MAKE = 17, MENU = 18, CLOSE = 19, PACKET = 20,
        SEE = 21, BLOCKS = 22, BEINGS = 23, ITEMS = 24, KNOWN = 25, DO = 26, CHANGE = 27, PUT = 28, SETITEM = 29, SPAWN = 30, SHOW = 31, CHEST = 32, LEARN = 33, HEAR = 34, HAVE = 35, HOLD = 36, STAT = 37, READ = 38, LOOK = 39, PEOPLE = 40, MORE = 41;
    static final int BEING = 0, ENDER = 1, SCREEN = 2, CURSOR = 3, BLOCK = 4, WORLD = 5;

    // ---- asking ----
    static final ReentrantLock line = new ReentrantLock();
    static final Condition turn = line.newCondition();
    /** Whether the server waits for us, and whether nothing else goes on in it meanwhile. */
    static volatile boolean called, whole;
    static int waiting;
    /** Goes up whenever something in the world may have changed, so what was looked up before no longer counts. */
    static volatile int stamp;
    /** How often a plugin changed something itself. */
    private static volatile int made; private record Glance(int stamp, int made, long at) {} private static volatile Glance glance = new Glance(-1, -1, 0);
    /** How new something has to be. Threads of plugins may see what is up to a tick old, as they do on Paper, or else they would wait for the server with every question. */
    static int now() {
        if (Thread.currentThread() == main || line.isHeldByCurrentThread()) return stamp;
        var g = glance; long t = System.nanoTime(); if (g.made != made || t - g.at > 50_000_000) glance = g = new Glance(stamp, made, t); return g.stamp;
    }

    static void send(int kind, Pack p) {
        synchronized (out) {
            try {
                int n = p.b.position() + 1; out.write(new byte[]{(byte) n, (byte) (n >> 8), (byte) (n >> 16), (byte) (n >> 24), (byte) kind});
                out.write(p.b.array(), 0, n - 1); out.flush();
            } catch (IOException e) { Runtime.getRuntime().halt(1); }
        }
    }
    static byte[] receive() {
        try { while (true) { var d = in.readNBytes(in.readInt()); if (d[0] != 3) return d; Grounds.asked(d); } }
        catch (IOException e) { Tasks.stop(); if (deep != null) deep.end(); System.exit(0); return null; }
    }

    /** What the main thread has put off until it asks for something else. */
    static Runnable rest;
    static void settle() { var r = Thread.currentThread() == main ? rest : null; if (r != null) { rest = null; r.run(); } }

    static Unpack ask(int what, Consumer<Pack> more) {
        if (Grounds.making()) throw new IllegalStateException("the server cannot be asked while a chunk is made");
        if (rest != null) settle();
        var p = new Pack().u8(what); more.accept(p);
        boolean free = Thread.currentThread() == main || line.isHeldByCurrentThread();
        if (free) { if (!called) throw new IllegalStateException("the server is not ready yet, ask it from onEnable on"); return trade(what, p); }
        // Others ask while the server waits for the main thread anyway, or have it come by.
        line.lock();
        try {
            waiting++; boolean rung = false;
            try { while (!(called && whole)) { if (!rung) { send(2, new Pack()); rung = true; } if (!turn.await(30, TimeUnit.SECONDS)) throw new IllegalStateException("the server does not answer"); } }
            catch (InterruptedException e) { Thread.currentThread().interrupt(); throw new IllegalStateException("stopped while waiting for the server", e); }
            finally { waiting--; turn.signalAll(); }
            return trade(what, p);
        } finally { line.unlock(); }
    }
    /** The main thread waits a little, and lets others ask meanwhile. */
    static void rest() { line.lock(); try { turn.awaitNanos(5_000_000); } catch (InterruptedException e) { Thread.currentThread().interrupt(); } finally { line.unlock(); } }
    private static Unpack trade(int what, Pack p) {
        line.lock();
        try {
            send(1, p);
            byte[] d;
            // What we ask for may lead to events, and those come first.
            while ((d = receive())[0] != 0) serve(d);
            if (what >= DO && what != SHOW || what == SEND || what == CLOSE || what == MENU || what == SET || what == GIVE) { stamp++; if (what != MORE) made++; }
            var r = new Unpack(ByteBuffer.wrap(d, 1, d.length - 1).order(ByteOrder.LITTLE_ENDIAN));
            if (!r.bool()) throw new IllegalStateException("Voxspire: " + r.str());
            return new Unpack(r.bytes());
        } finally { line.unlock(); }
    }

    private static final Set<String> CHANGES = Set.of("open world", "close world", "block", "break", "biome", "explode", "mount", "near", "tick", "many", "add recipe", "remove recipe", "reset recipes");
    /** What is rarely asked: facts, recipes, what a block drops. */
    static Tag more(String what, Tag t) { int before = stamp; var r = ask(MORE, p -> p.str(what).bytes(Nbt.write(t))).tag(); if (CHANGES.contains(what)) made++; else if (stamp == before + 1) stamp = before; return r; }
    static final Map<List<String>, Tag> facts = new ConcurrentHashMap<>();
    /** What never changes, and so is only asked once. */
    static Tag fact(String what, String name) { return facts.computeIfAbsent(List.of(what, name), k -> more(what, new Tag().with("name", name))); }

    /** Answers a call of the server. */
    static void serve(byte[] d) {
        boolean before = called, wide = whole; Pack answer;
        line.lock(); called = true; whole = d[0] == 1; stamp++; if (whole) turn.signalAll(); line.unlock();
        try { answer = Events.call(new Unpack(ByteBuffer.wrap(d, 1, d.length - 1).order(ByteOrder.LITTLE_ENDIAN))); }
        catch (Throwable t) { trouble(null, t); answer = new Pack().bool(false).str("The plugin could not do that. The log says more"); }
        if (deep != null) try { deep.back(); } catch (Throwable t) { trouble(null, t); }
        if (rest != null) try { settle(); } catch (Throwable t) { trouble(null, t); }
        if (whole && !before) try { Keep.flush(); } catch (Throwable t) { trouble(null, t); }
        line.lock();
        try {
            // Whoever waits to ask has a little time to do so.
            long until = System.nanoTime() + 5_000_000;
            if (whole && !before) for (long left; waiting > 0 && (left = until - System.nanoTime()) > 0; ) turn.awaitNanos(left);
        } catch (InterruptedException e) { Thread.interrupted(); }
        finally { called = before; whole = wide; line.unlock(); }
        send(0, answer);
    }

    static Unpack see(int what, Consumer<Pack> more) { return ask(SEE, p -> { p.u8(what); more.accept(p); }); }
    /** Has the server do a command, and says whether it went well. */
    /** One of our own commands, whatever plugins have of the same name. */
    static boolean run(String c) { return run(null, "minecraft:" + c, true).bool(); }
    static Unpack run(UUID who, String c, boolean quiet) { return ask(DO, p -> p.maybe(who, Pack::id).str(c).bool(quiet)); }
    static void change(UUID who, Tag t) { ask(CHANGE, p -> p.u8(BEING).id(who).bytes(Nbt.write(t))); }

    // ---- interfaces, answered by methods with the same name and arguments ----
    static final Object NONE = new Object();
    abstract static class Body {
        Object self;
        /** What two of these have to share to be the same. */
        Object same() { return this; }
        Object other(Method m, Object[] a) throws Throwable { return NONE; }
        @SuppressWarnings("unchecked") <T> T me() { return (T) self; }
    }
    static RuntimeException missing(String what) { return new UnsupportedOperationException("Voxspire's light mode does not have this yet: " + what); }
    static String title(Method m) { var s = new StringJoiner(", ", "(", ")"); for (var c : m.getParameterTypes()) s.add(c.getSimpleName()); return m.getDeclaringClass().getSimpleName() + "." + m.getName() + s; }

    private static final Map<Class<?>, Map<Method, Optional<Method>>> found = new ConcurrentHashMap<>();
    static final Map<Class<?>, Class<?>> BOXED = Map.of(int.class, Integer.class, long.class, Long.class, double.class, Double.class, float.class, Float.class, boolean.class, Boolean.class, byte.class, Byte.class, short.class, Short.class, char.class, Character.class);
    static Method find(Class<?> by, String name, Class<?>[] types) {
        Method loose = null;
        for (Class<?> c = by; c != null && c != Object.class; c = c.getSuperclass())
            next: for (Method n : c.getDeclaredMethods()) {
                if (!n.getName().equals(name) || n.isBridge() || n.isSynthetic()) continue;
                var p = n.getParameterTypes();
                if (Arrays.equals(p, types)) { n.setAccessible(true); return n; }
                if (p.length != types.length || loose != null) continue;
                for (int i = 0; i < p.length; i++) if (!p[i].isAssignableFrom(types[i].isPrimitive() ? BOXED.get(types[i]) : types[i])) continue next;
                loose = n;
            }
        if (loose != null) loose.setAccessible(true);
        return loose;
    }
    static Object fit(Object v, Class<?> to) {
        if (v == null && to.isPrimitive() && to != void.class) return to == boolean.class ? false : fit(0, to);
        if (!(v instanceof Number n) || !to.isPrimitive() || BOXED.get(to).isInstance(v)) return v;
        return to == int.class ? (Object) n.intValue() : to == double.class ? n.doubleValue() : to == float.class ? n.floatValue() : to == long.class ? n.longValue() : to == byte.class ? n.byteValue() : to == short.class ? (Object) n.shortValue() : v;
    }
    private static final Set<String> said = ConcurrentHashMap.newKeySet();

    record By(Body b) implements InvocationHandler {
        /** What this does itself, or that it does nothing. */
        Object alone(Object self, Method m, Object[] a) throws Throwable {
            if (m.getDeclaringClass() == Object.class) return invoke(self, m, a);
            var t = found.computeIfAbsent(b.getClass(), k -> new ConcurrentHashMap<>()).computeIfAbsent(m, k -> Optional.ofNullable(find(b.getClass(), k.getName(), k.getParameterTypes())));
            if (t.isPresent()) try { return t.get().invoke(b, a); } catch (InvocationTargetException e) { throw e.getCause(); }
            return b.other(m, a);
        }
        public Object invoke(Object self, Method m, Object[] a) throws Throwable {
            if (m.getDeclaringClass() == Object.class) return switch (m.getName()) {
                case "hashCode" -> b.same() == b ? System.identityHashCode(b) : b.same().hashCode();
                case "equals" -> a[0] == self || a[0] != null && by(a[0]) instanceof By o && o.b.same().equals(b.same());
                default -> b.toString();
            };
            var t = found.computeIfAbsent(b.getClass(), k -> new ConcurrentHashMap<>()).computeIfAbsent(m, k -> Optional.ofNullable(find(b.getClass(), k.getName(), k.getParameterTypes())));
            if (t.isPresent()) try { return fit(t.get().invoke(b, a), m.getReturnType()); } catch (InvocationTargetException e) { throw e.getCause(); }
            Object r = b.other(m, a);
            if (r != NONE) return fit(r, m.getReturnType());
            if (m.isDefault()) return self instanceof Real ? NONE : InvocationHandler.invokeDefault(self, m, a);
            if (m.getReturnType() != void.class) throw missing(title(m));
            // Without something to give back, the plugin can go on without it.
            if (said.add(title(m))) log.warning("this does nothing yet in light mode: " + title(m));
            return null;
        }
    }
    /** One of ours that has a class of its own, for plugins that look for what is in Paper's. */
    public interface Real { Object light(); void light(Object by); }
    static By by(Object o) { return o == null ? null : (o instanceof Real r ? r.light() : java.lang.reflect.Proxy.isProxyClass(o.getClass()) ? java.lang.reflect.Proxy.getInvocationHandler(o) : null) instanceof By b ? b : null; }
    /** What a real class is asked. */
    public static Object real(Object self, Method m, Object... a) { try { return by(self).invoke(self, m, a); } catch (Throwable t) { Light.<RuntimeException>hurl(t); return null; } }
    public static boolean open(Object o) { return o == NONE; }
    public static Method method(Class<?> c, String n, Class<?>... types) { try { return c.getMethod(n, types); } catch (NoSuchMethodException e) { throw new IllegalStateException(e); } }
    @SuppressWarnings("unchecked") static <T, R extends Real> T real(R r, Body by) { r.light(new By(by)); by.self = r; return (T) r; }

    /** Mojang's and Paper's own classes, if a plugin needs them (`java/deep`). They then are what holds data, and what is alive still asks us. */
    interface Depth {
        /** One of theirs for something of ours, or nothing if they have none. */
        Real make(Class<?> what); org.bukkit.block.data.BlockData data(State s); State state(org.bukkit.block.data.BlockData d);
        org.bukkit.inventory.ItemStack theirs(Thing t); /** The same, and what is changed about it comes back. */ org.bukkit.inventory.ItemStack crafted(Thing t); Thing ours(org.bukkit.inventory.ItemStack s);
        org.bukkit.Registry<?> list(String name); void ready(org.bukkit.Server s);
        /** What a plugin changed in Mojang's objects: of somebody, or all of it. */
        void back(Object who); void back();
        /** Menus made with Mojang's classes: which one somebody sees, opening one, closing it. */
        org.bukkit.inventory.InventoryView view(People.Someone p); org.bukkit.inventory.InventoryView open(People.Someone p, Object what); /** Something else is open now. */ void other(People.Someone p); boolean close(People.Someone p, org.bukkit.event.inventory.InventoryCloseEvent.Reason r); void left(People.Someone p);
        /** A world has come, or is gone. */
        void world(org.bukkit.World w, boolean here);
        /** Somebody has pressed something in a dialog. */
        boolean clicked(People.Someone p, String what, byte[] with);
        /** What the classes of plugins for creatures of their own do about "hurt", "touch" and "strike". */
        boolean cares(String what); double hurt(org.bukkit.entity.Entity t, org.bukkit.damage.DamageSource s, double n); boolean touched(org.bukkit.entity.Player p, org.bukkit.entity.Entity t, boolean off); boolean spared(org.bukkit.entity.Player p, org.bukkit.entity.Entity t);
        void connect(Object c, UUID id, String n, java.net.InetSocketAddress from);
        /** The commands of plugins as Paper shows them. */
        com.mojang.brigadier.CommandDispatcher<io.papermc.paper.command.brigadier.CommandSourceStack> mirror(com.mojang.brigadier.CommandDispatcher<io.papermc.paper.command.brigadier.CommandSourceStack> d);
        /** When all is over. */
        void end();
    }
    static Depth deep;
    static Real blank(Class<?> what, String name) { if (deep != null) return deep.make(what); try { return (Real) Class.forName(name).getDeclaredConstructor().newInstance(); } catch (ReflectiveOperationException e) { throw new IllegalStateException(e); } }
    @SuppressWarnings("unchecked")
    static <T> T as(Class<T> what, Body by) { if (deep != null) { var r = deep.make(what); if (r != null) { r.light(new By(by)); if (by.self == null) by.self = r; return (T) r; } }  var o = (T) java.lang.reflect.Proxy.newProxyInstance(Light.class.getClassLoader(), new Class<?>[]{what}, new By(by)); if (by.self == null) by.self = o; return o; }
    @SuppressWarnings("unchecked")
    static <T extends Body> T body(Object o, Class<T> c) { return by(o) instanceof By b && c.isInstance(b.b) ? (T) b.b : null; }

    /** What Paper's interface asks of the server's own classes. */
    public static Object serve(String who, Class<?> back, String name, Class<?>[] types, Object... a) {
        try {
            var by = Services.all.get(who); var m = by == null ? null : find(by.getClass(), name, types);
            if (m != null) return fit(m.invoke(by, a), back); if (by instanceof Parts.Makes g) return g.any(back, name, a);
        } catch (InvocationTargetException e) { Light.<RuntimeException>hurl(e.getCause()); } catch (IllegalAccessException e) { throw new IllegalStateException(e); }
        throw missing(who + "." + name);
    }
    @SuppressWarnings("unchecked") static <T extends Throwable> void hurl(Throwable t) throws T { throw (T) t; }

    static void trouble(org.bukkit.plugin.Plugin p, Throwable t) { (p == null ? log : p.getLogger()).log(Level.SEVERE, "something in it broke", t); }

    public static void main(String[] a) throws Exception {
        main = Thread.currentThread(); main.setName("Server thread");
        out = new DataOutputStream(new BufferedOutputStream(new FileOutputStream(FileDescriptor.out))); in = new DataInputStream(new BufferedInputStream(new FileInputStream(FileDescriptor.in)));
        var err = new PrintStream(new FileOutputStream(FileDescriptor.err), true, StandardCharsets.UTF_8); System.setErr(err); System.setOut(err);
        for (Handler h : Logger.getLogger("").getHandlers()) { h.setEncoding("UTF-8"); h.setFormatter(new java.util.logging.Formatter() { public String format(LogRecord r) { var w = new StringWriter(); if (r.getThrown() != null) r.getThrown().printStackTrace(new PrintWriter(w)); return "[" + r.getLoggerName() + "] " + (r.getLevel().intValue() > Level.INFO.intValue() ? r.getLevel() + " " : "") + formatMessage(r).replaceAll("\u00a7.", "") + "\n" + w; } }); }
        var first = receive(); Tables.read(new Unpack(Arrays.copyOfRange(first, 1, first.length)));
        // The first start may load many libraries, and a slow or busy computer takes its time. As long as something goes on, the server waits.
        var word = new Thread(() -> { var cpu = java.time.Duration.ZERO; for (int i = 0; i < 90 && !Plugins.on; i++) { try { Thread.sleep(10_000); } catch (InterruptedException e) { return; }
            var now = ProcessHandle.current().info().totalCpuDuration().orElse(java.time.Duration.ZERO); boolean goes = now.minus(cpu).toMillis() > 300; cpu = now;
            for (var s : main.getStackTrace()) goes |= s.getClassName().matches("(sun\\.nio\\.ch|sun\\.net|java\\.net|jdk\\.internal\\.net|org\\.eclipse\\.aether)\\..*"); if (goes) send(5, new Pack()); } }, "loading"); word.setDaemon(true); word.start();
        if (Light.class.getResource("/light/Deep.class") != null) deep = (Depth) Class.forName("light.Deep").getDeclaredConstructor().newInstance();
        com.mojang.brigadier.exceptions.CommandSyntaxException.BUILT_IN_EXCEPTIONS = new Words();
        // Paper hands out its folders as `plugins/...`, and some put that behind another path.
        var at = new File(a[0]).getAbsoluteFile(); var near = new File(at.getName()); var home = near.getAbsoluteFile().equals(at) ? near : at;
        // `Bukkit.setServer` wants to know which build of Paper this is.
        var server = org.bukkit.Bukkit.class.getDeclaredField("server"); server.setAccessible(true); server.set(null, real(blank(org.bukkit.Server.class, "org.bukkit.craftbukkit.CraftServer"), new Us(home)));
        var map = org.bukkit.craftbukkit.CraftServer.class.getDeclaredField("commandMap"); map.setAccessible(true); map.set(org.bukkit.Bukkit.getServer(), Plugins.commands);
        // It may have been made before there was a server to ask for.
        var whose = org.bukkit.command.SimpleCommandMap.class.getDeclaredField("server"); whose.setAccessible(true); if (whose.get(Plugins.commands) == null) whose.set(Plugins.commands, org.bukkit.Bukkit.getServer());
        if (deep != null) deep.ready(org.bukkit.Bukkit.getServer());
        Plugins.load(home);
        send(4, Plugins.about());
        while (true) serve(receive());
    }
}
