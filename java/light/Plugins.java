package light;

import java.io.StringReader;
import org.bukkit.command.Command;
import io.papermc.paper.plugin.PermissionManager;
import com.mojang.brigadier.*;
import com.mojang.brigadier.arguments.StringArgumentType;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import com.mojang.brigadier.tree.*;
import io.papermc.paper.command.brigadier.*;
import io.papermc.paper.plugin.bootstrap.*;
import io.papermc.paper.plugin.configuration.PluginMeta;
import io.papermc.paper.plugin.lifecycle.event.*;
import io.papermc.paper.plugin.lifecycle.event.handler.LifecycleEventHandler;
import io.papermc.paper.plugin.lifecycle.event.handler.configuration.*;
import io.papermc.paper.plugin.lifecycle.event.registrar.*;
import io.papermc.paper.plugin.lifecycle.event.types.*;
import io.papermc.paper.plugin.provider.classloader.*;
import java.io.*;
import java.lang.reflect.*;
import java.net.*;
import java.nio.file.*;
import java.util.*;
import java.util.concurrent.*;
import java.util.logging.*;
import java.util.zip.*;
import net.kyori.adventure.text.*;
import org.bukkit.*;
import org.bukkit.command.*;
import org.bukkit.event.*;
import org.bukkit.permissions.*;
import org.bukkit.plugin.*;
import org.bukkit.plugin.java.JavaPlugin;
import org.yaml.snakeyaml.Yaml;

@SuppressWarnings({"unchecked", "rawtypes", "deprecation", "removal"})
final class Plugins {
    static final Map<String, JavaPlugin> all = new LinkedHashMap<>();
    static final List<Jar> jars = new ArrayList<>();
    static File folder; static boolean on, stopping;
    static final SimpleCommandMap commands = new SimpleCommandMap(Bukkit.getServer(), new ConcurrentHashMap<>()) {
        @Override public synchronized void clearCommands() { knownCommands.clear(); }
        @Override public boolean register(String l, String p, Command c) { boolean r = super.register(l, p, c); if (on) later(); return r; }
    };
    static final Managing manager = new Managing();
    static final SimplePluginManager front = new SimplePluginManager(Bukkit.getServer(), commands);
    static { front.paperPluginManager = manager; }

    /** What plugins bring later is fitted as well. */
    abstract static class Fitting extends URLClassLoader {
        Fitting(String n, URL[] u, ClassLoader p) { super(n, u, p); }
        Class<?> added(String n) throws ClassNotFoundException {
            var u = findResource(n.replace('.', '/') + ".class"); if (u == null) throw new ClassNotFoundException(n);
            try {
                byte[] b, c; var from = u.openConnection(); try (var in = from.getInputStream()) { b = in.readAllBytes(); } c = Old.fit(b); if (c == b) return super.findClass(n);
                int dot = n.lastIndexOf('.'); if (dot > 0 && getDefinedPackage(n.substring(0, dot)) == null) try { definePackage(n.substring(0, dot), null, null, null, null, null, null, null); } catch (IllegalArgumentException x) { /* Another thread was first. */ }
                return defineClass(n, c, 0, c.length, new java.security.CodeSource(from instanceof JarURLConnection j ? j.getJarFileURL() : u, (java.security.CodeSigner[]) null));
            } catch (IOException x) { throw new ClassNotFoundException(n, x); }
        }
    }
    static final class More extends Fitting { More(ClassLoader p) { super(null, new URL[0], p); } @Override protected void addURL(URL u) { super.addURL(u); } @Override protected Class<?> findClass(String n) throws ClassNotFoundException { return added(n); } }
    /** The jar of a plugin, and its classes. */
    static final class Jar extends Fitting implements ConfiguredPluginClassLoader {
        final PluginDescriptionFile about; final File file, data; final Map<?, ?> yaml; JavaPlugin plugin; /** Plugins that fetch more of what they need themselves look for it by this name, and put it there. */ final URLClassLoader libraryLoader; final Set<String> before = new LinkedHashSet<>(), needs = new LinkedHashSet<>(); boolean modern;
        Jar(File f, PluginDescriptionFile a, Map<?, ?> y) throws IOException { super(a.getName(), new URL[]{f.toURI().toURL()}, Plugins.class.getClassLoader()); file = f; about = a; yaml = y; data = new File(folder, a.getName()); libraryLoader = new More(getParent()); }
        public PluginMeta getConfiguration() { return about; } public PluginClassLoaderGroup getGroup() { return null; } public JavaPlugin getPlugin() { return plugin; }
        public void init(JavaPlugin p) { if (plugin != null) throw new IllegalArgumentException("Plugin already initialized!"); plugin = p; p.init(Bukkit.getServer(), about, data, file, this, about, log()); }
        Logger log() { return com.destroystokyo.paper.utils.PaperPluginLogger.getLogger((PluginMeta) about); }
        @Override protected Class<?> loadClass(String n, boolean r) throws ClassNotFoundException { return loadClass(n, r, true, true); }
        public Class<?> loadClass(String n, boolean r, boolean global, boolean lib) throws ClassNotFoundException {
            try { return super.loadClass(n, r); } catch (ClassNotFoundException e) { }
            if (lib && libraryLoader.getURLs().length > 0) try { return libraryLoader.loadClass(n); } catch (ClassNotFoundException e) { }
            if (global && !n.startsWith("java.")) for (var j : jars) if (j != this) try { return j.loadClass(n, r, false, false); } catch (ClassNotFoundException e) { }
            throw new ClassNotFoundException(n);
        }
        private java.util.jar.JarFile zip;
        @Override protected Class<?> findClass(String n) throws ClassNotFoundException {
            try {
                java.util.jar.JarEntry e; byte[] b; synchronized (this) { if (zip == null) zip = new java.util.jar.JarFile(file, false, ZipFile.OPEN_READ, Runtime.version()); e = zip.getJarEntry(n.replace('.', '/') + ".class"); if (e != null) try (var in = zip.getInputStream(e)) { b = in.readAllBytes(); } else b = null; }
                // Some plugins add what they have fetched to themselves.
                if (b == null) { if (getURLs().length > 1) return added(n); throw new ClassNotFoundException(n); }
                int dot = n.lastIndexOf('.'); if (dot > 0 && getDefinedPackage(n.substring(0, dot)) == null) try { var m = zip.getManifest(); if (m != null) definePackage(n.substring(0, dot), m, file.toURI().toURL()); else definePackage(n.substring(0, dot), null, null, null, null, null, null, null); } catch (IllegalArgumentException x) { }
                b = Old.fit(b); return defineClass(n, b, 0, b.length, new java.security.CodeSource(file.toURI().toURL(), (java.security.CodeSigner[]) null));
            } catch (IOException x) { throw new ClassNotFoundException(n, x); }
        }
        @Override public void close() throws IOException { super.close(); if (zip != null) zip.close(); }
        @Override public URL getResource(String n) { var u = findResource(n); if (u == null) u = libraryLoader.findResource(n); return u != null ? u : getParent().getResource(n); }
        @Override public Enumeration<URL> getResources(String n) throws IOException { var l = Collections.list(findResources(n)); l.addAll(Collections.list(libraryLoader.findResources(n))); l.addAll(Collections.list(getParent().getResources(n))); return Collections.enumeration(l); }
    }

    // ---- finding and starting them ----
    static void load(File f) {
        folder = f; f.mkdirs(); var found = new ArrayList<Jar>(); var files = f.listFiles((d, n) -> n.endsWith(".jar")); if (files == null) return; Arrays.sort(files);
        for (var x : files) try (var z = new ZipFile(x)) { var j = read(x, z); if (j != null) found.add(j); } catch (Throwable t) { Light.log.log(Level.SEVERE, "cannot read " + x.getName(), t); }
        for (var j : order(found)) jars.add(j);
        for (var j : List.copyOf(jars)) try { make(j); } catch (Throwable t) { jars.remove(j); Light.log.log(Level.SEVERE, j.about.getName() + " does not start", t instanceof InvocationTargetException e ? e.getCause() : t); }
    }
    static Jar read(File f, ZipFile z) throws Exception {
        var e = z.getEntry("paper-plugin.yml"); boolean modern = e != null; if (e == null) e = z.getEntry("plugin.yml"); if (e == null) return null;
        Map<String, Object> y = new Yaml().load(new String(z.getInputStream(e).readAllBytes(), java.nio.charset.StandardCharsets.UTF_8)); var about = new LinkedHashMap<>(y); var before = new LinkedHashSet<String>(); var needs = new LinkedHashSet<String>();
        if (modern) {
            about.remove("dependencies"); about.remove("commands"); about.remove("load-before"); about.remove("load-after"); var soft = new ArrayList<String>(); var hard = new ArrayList<String>(); var first = new ArrayList<String>();
            if (y.get("dependencies") instanceof Map<?, ?> d && d.get("server") instanceof Map<?, ?> s) s.forEach((k, v) -> { var o = v instanceof Map<?, ?> m ? m : Map.of(); var when = String.valueOf(o.get("load")); (Boolean.FALSE.equals(o.get("required")) ? soft : hard).add(k.toString()); if (when.equals("AFTER")) first.add(k.toString()); });
            soft.removeAll(first); about.put("depend", hard); about.put("softdepend", soft); about.put("loadbefore", first);
            if (y.get("api-version") != null) about.put("api-version", y.get("api-version").toString()); about.put("version", String.valueOf(y.get("version")));
        }
        var j = new Jar(f, new PluginDescriptionFile(new StringReader(new Yaml().dump(about))), y); j.modern = modern; j.needs.addAll(j.about.getDepend()); j.before.addAll(j.about.getDepend()); j.before.addAll(j.about.getSoftDepend()); return j;
    }
    private static List<Jar> order(List<Jar> l) {
        var by = new LinkedHashMap<String, Jar>(); for (var j : l) { if (by.putIfAbsent(j.about.getName(), j) != null) Light.log.severe("there are two of " + j.about.getName() + ": " + j.file.getName() + " is left out"); for (var p : j.about.getProvides()) by.putIfAbsent(p, j); }
        for (var j : l) for (var n : j.about.getLoadBefore()) if (by.containsKey(n)) by.get(n).before.add(j.about.getName());
        for (boolean again = true; again; ) { again = false; for (var j : List.copyOf(by.values())) { var no = j.needs.stream().filter(n -> !by.containsKey(n)).toList(); if (!no.isEmpty()) { Light.log.severe(j.about.getName() + " needs other plugins that are not here: " + String.join(", ", no)); by.values().removeIf(x -> x == j); again = true; } } }
        var out = new LinkedHashSet<Jar>(); var on = new HashSet<Jar>(); for (var j : by.values()) visit(j, by, out, on); return List.copyOf(out);
    }
    private static void visit(Jar j, Map<String, Jar> by, Set<Jar> out, Set<Jar> on) { if (out.contains(j) || !on.add(j)) return; for (var n : j.before) if (by.containsKey(n)) visit(by.get(n), by, out, on); out.add(j); }
    private static void make(Jar j) throws Throwable {
        if (j.yaml.get("api-version") != null && !Us.newEnough(j.yaml.get("api-version").toString())) throw new InvalidPluginException("it is for a newer Minecraft: " + j.yaml.get("api-version"));
        var urls = new ArrayList<URL>(); if (j.yaml.get("libraries") instanceof List<?> l) for (var p : Maven.get(l.stream().map(Object::toString).toList(), List.of())) urls.add(p.toUri().toURL());
        var with = new Context(j);
        if (j.yaml.get("loader") != null) { var b = (io.papermc.paper.plugin.loader.PluginLoader) j.loadClass(j.yaml.get("loader").toString()).getDeclaredConstructor().newInstance(); b.classloader(Light.as(io.papermc.paper.plugin.loader.PluginClasspathBuilder.class, new Light.Body() { public Object addLibrary(io.papermc.paper.plugin.loader.library.ClassPathLibrary c) throws Exception { c.register(p -> add(p)); return self; } public Object addToPluginClasspath(Path p) { add(p); return self; } private void add(Path p) { try { urls.add(p.toUri().toURL()); } catch (MalformedURLException e) { throw new UncheckedIOException(e); } } public Object getContext() { return with.shown(); } })); }
        for (var u : urls) ((More) j.libraryLoader).addURL(u);
        if (j.yaml.get("bootstrapper") != null) { var b = (PluginBootstrap) j.loadClass(j.yaml.get("bootstrapper").toString()).getDeclaredConstructor().newInstance(); b.bootstrap(with.shown()); b.createPlugin(with.shown()); if (j.plugin == null) throw new InvalidPluginException("its bootstrapper makes no plugin"); }
        else { var c = j.loadClass(j.about.getMain()).getDeclaredConstructor(); c.setAccessible(true); c.newInstance(); }
        all.put(j.about.getName(), j.plugin);
    }
    static final class Context extends Light.Body {
        final Jar j; Context(Jar j) { this.j = j; } BootstrapContext shown() { return self == null ? Light.as(BootstrapContext.class, this) : (BootstrapContext) self; }
        public PluginMeta getConfiguration() { return j.about; } public PluginMeta getPluginMeta() { return j.about; } public Path getDataDirectory() { return j.data.toPath(); } public Path getPluginSource() { return j.file.toPath(); } public Object getLogger() { return net.kyori.adventure.text.logger.slf4j.ComponentLogger.logger(j.about.getName()); } public LifecycleEventManager getLifecycleManager() { return manager(j.about); }
    }
    static void start() {
        on = false;
        for (var p : List.copyOf(all.values())) try { p.getLogger().info("Loading server plugin " + p.getDescription().getFullName()); p.onLoad(); } catch (Throwable t) { Light.trouble(p, t); }
        for (var p : all.values()) for (var x : p.getDescription().getPermissions()) try { manager.addPermission(x); } catch (IllegalArgumentException e) { }
        for (var o : PluginLoadOrder.values()) {
            for (var p : List.copyOf(all.values())) if (p.getDescription().getLoad() == o) manager.enablePlugin(p);
            if (o == PluginLoadOrder.STARTUP) for (var w : Worlds.all.values()) { Events.fire(new org.bukkit.event.world.WorldInitEvent(w)); Events.fire(new org.bukkit.event.world.WorldLoadEvent(w)); }
        }
        run(LifecycleEvents.COMMANDS, new Registrar_()); on = true; learn();
        Events.fire(new org.bukkit.event.server.ServerLoadEvent(org.bukkit.event.server.ServerLoadEvent.LoadType.STARTUP));
    }
    /** What plugins do when the lists of the game are read again: their commands come anew. */
    static void again() { if (!on) return; run(LifecycleEvents.COMMANDS, new Registrar_()); learn(); }
    static void stop() { stopping = true; Tasks.settle(); var l = new ArrayList<>(all.values()); Collections.reverse(l); l.forEach(manager::disablePlugin); }

    // ---- what the server has to know ----
    static Light.Pack about() { return new Light.Pack().str("paper").str("1").str("Plugins made for Paper: " + String.join(", ", all.keySet())).bytes(Events.first()).i32(0); }
    private static boolean told; private static byte[] heard; private static volatile boolean wanted;
    static void learn() { if (on) later(); }
    static void later() { wanted = true; }
    /** At the end of each call. */
    private static List<String> rarely = List.of();
    static void tell() {
        if (!on || !Light.whole) return;
        var h = Events.heard(); if (!Arrays.equals(h, heard)) { heard = h; Light.ask(Light.HEAR, p -> p.bytes(h)); }
        Events.beat(); var rare = Rare.names(); if (!rare.equals(rarely)) { rarely = rare; Light.more("rare", new Tag().with("names", rare)); }
        if (!wanted) return; wanted = false;
        var l = new ArrayList<String>(); for (var k : commands.getKnownCommands().keySet()) if (k.matches("[a-zA-Z0-9_.+*!?/@#%&~-]+")) l.add(k);
        Light.ask(Light.LEARN, p -> p.list(l, (q, n) -> q.str(n + "* rest:choices").str(Objects.requireNonNullElse(commands.getKnownCommands().get(n).getDescription(), "")).bool(true)));
    }

    // ---- commands ----
    static CommandSender sender(Light.Person p) { return p == null ? People.console() : People.of(p).me(); }
    static void command(CommandSender s, String line) {
        try { if (!commands.dispatch(s, line)) s.sendMessage(Component.text("Unknown command")); }
        catch (Throwable t) { s.sendMessage(Words.failed(t)); Light.trouble(null, t.getCause() != null && t instanceof CommandException ? t.getCause() : t); }
    }
    static boolean dispatch(CommandSender s, String line) {
        if (line.startsWith("/")) line = line.substring(1); var n = line.split(" ", 2)[0].toLowerCase(Locale.ROOT);
        if (commands.getCommand(n) != null) { command(s, line); return true; }
        var b = Light.body(s, People.Someone.class); var c = Light.body(s, People.Console.class); boolean quiet = c != null && s != People.console(); var r = Light.run(b == null ? null : b.id, line, quiet); boolean well = r.bool(); var said = r.str(); if (quiet && !said.isEmpty()) s.sendMessage(Component.text(said)); return well;
    }
    static List<String> complete(CommandSender s, String line) { try { var l = commands.tabComplete(s, line); return l == null ? List.of() : l; } catch (Throwable t) { Light.trouble(null, t.getCause() != null ? t.getCause() : t); return List.of(); } }
    private static void own(JavaPlugin p) {
        for (var e : p.getDescription().getCommands().entrySet()) try {
            if (e.getKey().contains(":")) continue;
            var k = PluginCommand.class.getDeclaredConstructor(String.class, Plugin.class); k.setAccessible(true); var c = k.newInstance(e.getKey(), p); var m = e.getValue();
            if (m.get("description") != null) c.setDescription(m.get("description").toString()); if (m.get("usage") != null) c.setUsage(m.get("usage").toString()); if (m.get("permission") != null) c.setPermission(m.get("permission").toString()); if (m.get("permission-message") != null) c.setPermissionMessage(m.get("permission-message").toString());
            if (m.get("aliases") != null) c.setAliases(new ArrayList<>(m.get("aliases") instanceof List<?> l ? l.stream().map(Object::toString).toList() : List.of(m.get("aliases").toString()))); commands.register(p.getDescription().getName(), c);
        } catch (ReflectiveOperationException x) { throw new IllegalStateException(x); }
    }

    // ---- Brigadier ----
    static final class Stack extends Light.Body {
        final CommandSender s; final org.bukkit.entity.Entity e; final Location l; Stack(CommandSender s, org.bukkit.entity.Entity e, Location l) { this.s = s; this.e = e; this.l = l; }
        static CommandSourceStack of(CommandSender s) { var e = s instanceof org.bukkit.entity.Entity x ? x : null; return Light.as(CommandSourceStack.class, new Stack(s, e, e != null ? e.getLocation() : new Location(Worlds.of("overworld"), 0, 0, 0))); }
        public Location getLocation() { return l.clone(); } public CommandSender getSender() { return s; } public org.bukkit.entity.Entity getExecutor() { return e; } public Object withLocation(Location x) { return Light.as(CommandSourceStack.class, new Stack(s, e, x)); } public Object withExecutor(org.bukkit.entity.Entity x) { return Light.as(CommandSourceStack.class, new Stack(s, x, l)); }
        public Object getPlayerOrThrow() throws CommandSyntaxException { if (e instanceof org.bukkit.entity.Player) return e; throw new com.mojang.brigadier.exceptions.SimpleCommandExceptionType(new LiteralMessage("A player is required to run this command here")).create(); } public Object getEntityOrThrow() throws CommandSyntaxException { if (e != null) return e; throw new com.mojang.brigadier.exceptions.SimpleCommandExceptionType(new LiteralMessage("An entity is required to run this command here")).create(); }
        public void sendReply(ComponentLike c) { s.sendMessage(c); } public void sendSuccess(ComponentLike c, boolean b) { s.sendMessage(c); } public void sendFailure(ComponentLike c) { s.sendMessage(Component.text("", net.kyori.adventure.text.format.NamedTextColor.RED).append(c.asComponent())); }
    }
    static final CommandDispatcher<CommandSourceStack> tree = new CommandDispatcher<>();
    static final class Brig extends Command implements PluginIdentifiableCommand {
        final CommandNode<CommandSourceStack> n; final PluginMeta by; Brig(CommandNode<CommandSourceStack> n, String about, PluginMeta by) { super(n.getName(), about == null ? "" : about, "/" + n.getName(), List.of()); this.n = n; this.by = by; }
        public Plugin getPlugin() { return by == null ? null : all.get(by.getName()); } private String line(String[] a) { return n.getName() + (a.length == 0 ? "" : " " + String.join(" ", a)); }
        @Override public boolean testPermissionSilent(CommandSender s) { return n.canUse(Stack.of(s)); }
        @Override public boolean execute(CommandSender s, String l, String[] a) {
            try { tree.execute(line(a), Stack.of(s)); }
            catch (CommandSyntaxException e) { s.sendMessage(Words.wrong(e, line(a))); }
            return true;
        }
        @Override public List<String> tabComplete(CommandSender s, String l, String[] a) { var t = line(a); var r = tree.getCompletionSuggestions(tree.parse(t, Stack.of(s))).join(); int from = t.lastIndexOf(' ') + 1; return r.getList().stream().map(x -> { var full = x.apply(t); return full.length() >= from ? full.substring(from) : x.getText(); }).toList(); }
    }
    /** What plugins get to register their commands. */
    static final class Registrar_ extends Light.Body implements LifecycleEvent {
        PluginMeta by; final Commands shown = Light.as(Commands.class, this);
        public CommandDispatcher getDispatcher() { return mirror == null ? mirror = Light.deep == null ? tree : Light.deep.mirror(tree) : mirror; } private static CommandDispatcher<CommandSourceStack> mirror;
        public Set<String> register(LiteralCommandNode n, String about, Collection<String> more) { return register(by, n, about, more); }
        public Set<String> register(PluginMeta m, LiteralCommandNode n, String about, Collection<String> more) { return registerWithFlags(m, n, about, more, Set.of()); }
        public Set<String> registerWithFlags(PluginMeta m, LiteralCommandNode n, String about, Collection<String> more, Set flags) {
            var set = new LinkedHashSet<String>(); put(n, about, m, set);
            for (var a : more == null ? List.<String>of() : more) { var b = Commands.literal(a).requires(n.getRequirement()).executes(n.getCommand()); if (n.getChildren().isEmpty()) put((LiteralCommandNode) b.build(), about, m, set); else { b.redirect(n); put((LiteralCommandNode) b.build(), about, m, set); } } return set;
        }
        private void put(LiteralCommandNode n, String about, PluginMeta m, Set<String> set) { tree.getRoot().addChild(n); var c = new Brig(n, about, m); commands.getKnownCommands().put(n.getLiteral(), c); set.add(n.getLiteral()); c.register(commands); if (m != null) commands.getKnownCommands().put(m.namespace() + ":" + n.getLiteral(), c); }
        public Set<String> register(String l, String about, Collection<String> more, BasicCommand c) { return register(by, l, about, more, c); }
        public Set<String> register(PluginMeta m, String l, String about, Collection<String> more, BasicCommand c) {
            var arg = Commands.argument("args", StringArgumentType.greedyString()).suggests((x, b) -> { var in = b.getRemaining(); var a = in.split(" ", -1); int from = in.lastIndexOf(' ') + 1; var o = b.createOffset(b.getStart() + from); c.suggest(x.getSource(), a.length == 1 && a[0].isEmpty() ? new String[0] : a).forEach(o::suggest); return o.buildFuture(); }).executes(x -> { c.execute(x.getSource(), StringArgumentType.getString(x, "args").split(" ")); return 1; });
            return register(m, Commands.literal(l).requires(s -> c.canUse(s.getSender())).executes(x -> { c.execute(x.getSource(), new String[0]); return 1; }).then(arg).build(), about, more);
        }
    }

    // ---- what happens while plugins start ----
    record Kind(String name) {}
    static final class Type extends Light.Body { final String name; Type(String n) { name = n; } public String name() { return name; } public Object newHandler(LifecycleEventHandler h) { return Light.as(PrioritizedLifecycleEventHandlerConfiguration.class, new Handler(this, h)); } }
    static final class Watch extends Light.Body { final String name; Watch(String n) { name = n; } public String name() { return name; } public Object newHandler(LifecycleEventHandler h) { return Light.as(MonitorLifecycleEventHandlerConfiguration.class, new Handler(null, h)); } }
    static final class Handler extends Light.Body { final Type t; final LifecycleEventHandler h; int at; boolean last; PluginMeta by; Handler(Type t, LifecycleEventHandler h) { this.t = t; this.h = h; } public Object priority(int n) { at = n; return self; } public Object monitor() { last = true; return self; } }
    static final Map<String, List<Handler>> handlers = new HashMap<>();
    static LifecycleEventManager manager(PluginMeta m) {
        return Light.as(LifecycleEventManager.class, new Light.Body() {
            public void registerEventHandler(LifecycleEventType t, LifecycleEventHandler h) { registerEventHandler(t.newHandler(h)); }
            public void registerEventHandler(LifecycleEventHandlerConfiguration c) { var h = Light.body(c, Handler.class); h.by = m; if (h.t == null) return; handlers.computeIfAbsent(h.t.name, k -> new ArrayList<>()).add(h); }
        });
    }
    static void run(LifecycleEventType t, Registrar_ r) {
        var l = new ArrayList<>(handlers.getOrDefault(t.name(), List.of())); l.sort(Comparator.<Handler>comparingInt(h -> h.last ? 1 : 0).thenComparingInt(h -> h.at));
        var ev = Light.as(ReloadableRegistrarEvent.class, new Light.Body() { public Object registrar() { return r.shown; } public Object cause() { return ReloadableRegistrarEvent.Cause.INITIAL; } });
        for (var h : l) { r.by = h.by; try { h.h.run(ev); } catch (Throwable x) { Light.trouble(h.by == null ? null : all.get(h.by.getName()), x); } }
    }

    // ---- the plugin manager ----
    static final class Managing implements PluginManager {
        private final Map<String, Permission> perms = new ConcurrentHashMap<>(); private final Map<String, Map<Permissible, Boolean>> subs = new ConcurrentHashMap<>(); private final Map<Boolean, Set<Permission>> defaults = Map.of(true, new LinkedHashSet<>(), false, new LinkedHashSet<>()); private final Map<Boolean, Map<Permissible, Boolean>> defSubs = Map.of(true, Collections.synchronizedMap(new WeakHashMap<>()), false, Collections.synchronizedMap(new WeakHashMap<>())); private PermissionManager other;
        public void registerInterface(Class<? extends PluginLoader> c) { } public Plugin getPlugin(String n) { var p = all.get(n.replace(' ', '_')); if (p == null) for (var j : jars) if (j.plugin != null && (j.about.getProvides().contains(n) || j.about.getName().equalsIgnoreCase(n))) return j.plugin; return p; } public Plugin[] getPlugins() { return all.values().toArray(Plugin[]::new); } public boolean isPluginEnabled(String n) { return isPluginEnabled(getPlugin(n)); } public boolean isPluginEnabled(Plugin p) { return p != null && p.isEnabled(); }
        public Plugin loadPlugin(File f) { throw Light.missing("loading plugins while the server runs"); } public Plugin[] loadPlugins(File f) { throw Light.missing("loading plugins while the server runs"); } public Plugin[] loadPlugins(File[] f) { throw Light.missing("loading plugins while the server runs"); } public void disablePlugins() { stop(); } public void clearPlugins() { }
        public void callEvent(Event e) { Events.fire(e); }
        public void registerEvents(Listener l, Plugin p) {
            if (!p.isEnabled()) throw new IllegalPluginAccessException("Plugin attempted to register " + l + " while not enabled");
            var seen = new LinkedHashSet<Method>(); try { seen.addAll(List.of(l.getClass().getMethods())); for (Class<?> c = l.getClass(); c != null && c != Object.class; c = c.getSuperclass()) seen.addAll(List.of(c.getDeclaredMethods())); } catch (NoClassDefFoundError e) { p.getLogger().severe("Failed to register events for " + l.getClass() + " because " + e.getMessage() + " does not exist."); return; }
            var had = new HashSet<String>();
            for (var m : seen) { var h = m.getAnnotation(EventHandler.class); if (h == null || m.isBridge() || m.isSynthetic() || m.getParameterCount() != 1 || !Event.class.isAssignableFrom(m.getParameterTypes()[0]) || !had.add(m.getName() + m.getParameterTypes()[0].getName() + (Modifier.isPrivate(m.getModifiers()) ? m.getDeclaringClass() : ""))) continue; var c = m.getParameterTypes()[0].asSubclass(Event.class); m.setAccessible(true); registerEvent(c, l, h.priority(), EventExecutor.create(m, c), p, h.ignoreCancelled()); }
        }
        public void registerEvent(Class<? extends Event> c, Listener l, EventPriority o, EventExecutor x, Plugin p) { registerEvent(c, l, o, x, p, false); }
        public void registerEvent(Class<? extends Event> c, Listener l, EventPriority o, EventExecutor x, Plugin p, boolean i) { if (!p.isEnabled()) throw new IllegalPluginAccessException("Plugin attempted to register " + c + " while not enabled"); Events.list(c).register(new RegisteredListener(l, x, o, p, i)); Events.note(c); }
        public void enablePlugin(Plugin p) { if (p.isEnabled()) return; var j = (JavaPlugin) p; own(j); try { p.getLogger().info("Enabling " + p.getDescription().getFullName()); j.setEnabled(true); Events.fire(new org.bukkit.event.server.PluginEnableEvent(p)); } catch (Throwable t) { Light.trouble(p, t); disablePlugin(p); } }
        public void disablePlugin(Plugin p) { if (!p.isEnabled()) return; try { p.getLogger().info("Disabling " + p.getDescription().getFullName()); Events.fire(new org.bukkit.event.server.PluginDisableEvent(p)); ((JavaPlugin) p).setEnabled(false); } catch (Throwable t) { Light.trouble(p, t); } Tasks.cancel(p); Bukkit.getServicesManager().unregisterAll(p); HandlerList.unregisterAll(p); Us.messenger.unregisterIncomingPluginChannel(p); Us.messenger.unregisterOutgoingPluginChannel(p); }
        public Permission getPermission(String n) { return other != null ? other.getPermission(n) : perms.get(n.toLowerCase(Locale.ROOT)); }
        public void addPermission(Permission p) { if (other != null) { other.addPermission(p); return; } if (perms.putIfAbsent(p.getName().toLowerCase(Locale.ROOT), p) != null) throw new IllegalArgumentException("The permission " + p.getName() + " is already defined!"); settle(p); }
        private void settle(Permission p) { for (boolean op : new boolean[]{true, false}) if (p.getDefault().getValue(op)) { synchronized (defaults) { defaults.get(op).add(p); } getDefaultPermSubscriptions(op).forEach(Permissible::recalculatePermissions); } }
        public void removePermission(Permission p) { removePermission(p.getName()); } public void removePermission(String n) { if (other != null) other.removePermission(n); else perms.remove(n.toLowerCase(Locale.ROOT)); }
        public Set<Permission> getDefaultPermissions(boolean op) { if (other != null) return other.getDefaultPermissions(op); synchronized (defaults) { return Set.copyOf(defaults.get(op)); } }
        public void recalculatePermissionDefaults(Permission p) { if (other != null) { other.recalculatePermissionDefaults(p); return; } if (perms.containsKey(p.getName().toLowerCase(Locale.ROOT))) { synchronized (defaults) { defaults.values().forEach(s -> s.remove(p)); } settle(p); } }
        public void subscribeToPermission(String n, Permissible p) { if (other != null) other.subscribeToPermission(n, p); else subs.computeIfAbsent(n.toLowerCase(Locale.ROOT), k -> Collections.synchronizedMap(new WeakHashMap<>())).put(p, true); } public void unsubscribeFromPermission(String n, Permissible p) { if (other != null) { other.unsubscribeFromPermission(n, p); return; } var m = subs.get(n.toLowerCase(Locale.ROOT)); if (m != null) m.remove(p); } public Set<Permissible> getPermissionSubscriptions(String n) { if (other != null) return other.getPermissionSubscriptions(n); var m = subs.get(n.toLowerCase(Locale.ROOT)); if (m == null) return Set.of(); synchronized (m) { return Set.copyOf(m.keySet()); } }
        public void subscribeToDefaultPerms(boolean op, Permissible p) { if (other != null) other.subscribeToDefaultPerms(op, p); else defSubs.get(op).put(p, true); } public void unsubscribeFromDefaultPerms(boolean op, Permissible p) { if (other != null) other.unsubscribeFromDefaultPerms(op, p); else defSubs.get(op).remove(p); } public Set<Permissible> getDefaultPermSubscriptions(boolean op) { if (other != null) return other.getDefaultPermSubscriptions(op); var m = defSubs.get(op); synchronized (m) { return Set.copyOf(m.keySet()); } }
        public Set<Permission> getPermissions() { return other != null ? other.getPermissions() : new HashSet<>(perms.values()); } public void addPermissions(List<Permission> l) { l.forEach(this::addPermission); } public void clearPermissions() { perms.clear(); synchronized (defaults) { defaults.values().forEach(Set::clear); } }
        public boolean useTimings() { return false; } public boolean isTransitiveDependency(PluginMeta a, PluginMeta b) { return a.getPluginDependencies().contains(b.getName()) || a.getPluginSoftDependencies().contains(b.getName()); } public void overridePermissionManager(Plugin p, PermissionManager m) { other = m; }
    }
}
