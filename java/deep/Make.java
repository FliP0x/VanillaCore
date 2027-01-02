package light;

import java.io.*;
import java.nio.file.*;
import java.util.*;
import java.util.zip.*;
import org.objectweb.asm.*;

/**
 * Runs once on the computer of whoever uses plugins that need Mojang's and Paper's own classes. Takes the few of them that
 * stand for what lives in a server, and has everything Paper's interface asks of them come to `light.Hollow` first.
 * What is written is made from their files, so it stays on that computer and is never passed on.
 * Make PAPER.jar LIBRARIES-FOLDER OUT.jar
 */
public final class Make {
    static final String[] LIVE = {"org/bukkit/craftbukkit/CraftServer", "org/bukkit/craftbukkit/CraftWorld", "org/bukkit/craftbukkit/CraftRegionAccessor", "org/bukkit/craftbukkit/CraftChunk", "org/bukkit/craftbukkit/block/CraftBlock",
        "io/papermc/paper/connection/ReadablePlayerCookieConnectionImpl", "io/papermc/paper/connection/PaperCommonConnection", "io/papermc/paper/connection/PaperPlayerLoginConnection", "io/papermc/paper/connection/PaperPlayerConfigurationConnection", "io/papermc/paper/connection/PaperPlayerGameConnection"};
    /** Which of ours answer for theirs: class, method, and the method of `light.Patches`, that gets the object first. */
    static final Map<String, String> ours = new HashMap<>();
    /** Classes we extend, whose methods may be ours too. */
    static final Set<String> open = Set.of("net/minecraft/server/MinecraftServer", "net/minecraft/server/dedicated/DedicatedServer", "net/minecraft/server/level/ServerLevel", "net/minecraft/world/level/Level", "net/minecraft/world/level/chunk/LevelChunk", "net/minecraft/world/level/chunk/ChunkAccess",
        "net/minecraft/server/level/ServerChunkCache", "net/minecraft/server/level/ThreadedLevelLightEngine", "net/minecraft/world/level/lighting/LevelLightEngine", "net/minecraft/server/network/ServerGamePacketListenerImpl", "net/minecraft/server/network/ServerCommonPacketListenerImpl", "net/minecraft/network/Connection", "net/minecraft/server/players/PlayerList", "net/minecraft/server/dedicated/DedicatedPlayerList");
    /** What they look up in fields that nothing has filled: name and type of the field, and who has it. */
    static final Map<String, String> lazy = Map.of("inventory Lnet/minecraft/world/Container;", "container", "entity Lnet/minecraft/world/entity/Entity;", "entity", "world Lnet/minecraft/server/level/ServerLevel;", "world", "console Lnet/minecraft/server/dedicated/DedicatedServer;", "server", "level Lnet/minecraft/server/level/ServerLevel;", "chunkWorld", "level Lnet/minecraft/world/level/LevelAccessor;", "blockWorld", "position Lnet/minecraft/core/BlockPos;", "blockPlace");
    static final String HOLLOW = "light/Hollow", REAL = "light/Light$Real";

    static ZipFile paper; static final List<ZipFile> libs = new ArrayList<>();
    static final Map<String, Kind> kinds = new HashMap<>();
    record One(String name, String desc, int how) { String key() { return name + desc.substring(0, desc.indexOf(')') + 1); } }
    record Kind(String name, String up, String[] faces, boolean face, Map<String, One> all) { }
    static byte[] bytes(String c) throws IOException {
        for (var z : libs) { var e = z.getEntry(c + ".class"); if (e != null) return z.getInputStream(e).readAllBytes(); }
        try (var in = ClassLoader.getSystemResourceAsStream(c + ".class")) { return in == null ? null : in.readAllBytes(); }
    }
    static Kind kind(String c) {
        if (c == null) return null; var k = kinds.get(c); if (k != null) return k;
        try {
            var b = bytes(c); if (b == null) return null; var all = new LinkedHashMap<String, One>(); var r = new ClassReader(b);
            r.accept(new ClassVisitor(Opcodes.ASM9) { @Override public MethodVisitor visitMethod(int a, String n, String d, String s, String[] e) { if ((a & (Opcodes.ACC_BRIDGE | Opcodes.ACC_STATIC | Opcodes.ACC_PRIVATE)) == 0 && !n.startsWith("<")) { var o = new One(n, d, a); all.putIfAbsent(o.key(), o); } return null; } }, ClassReader.SKIP_CODE | ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
            k = new Kind(c, r.getSuperName(), r.getInterfaces(), (r.getAccess() & Opcodes.ACC_INTERFACE) != 0, all); kinds.put(c, k); return k;
        } catch (IOException e) { throw new UncheckedIOException(e); }
    }
    /** Whether something is part of the interface that plugins are written for. */
    static boolean said(String c) { return (c.startsWith("org/bukkit/") && !c.startsWith("org/bukkit/craftbukkit/")) || c.startsWith("io/papermc/paper/") || c.startsWith("com/destroystokyo/paper/") || c.startsWith("net/kyori/"); }
    static void faces(Kind k, Set<String> to) { if (k == null) return; if (k.face && said(k.name)) to.add(k.name); for (var f : k.faces) faces(kind(f), to); faces(kind(k.up), to); }
    static boolean live(String c) { return Arrays.asList(LIVE).contains(c) || c.startsWith("org/bukkit/craftbukkit/entity/Craft") && !c.contains("$") && !kind(c).face || c.startsWith("org/bukkit/craftbukkit/inventory/CraftInventory") && !c.contains("$") && !c.endsWith("View"); }

    public static void main(String[] a) throws Exception {
        paper = new ZipFile(a[0]); libs.add(paper); for (var f : new File(a[1]).listFiles((d, n) -> n.endsWith(".jar"))) libs.add(new ZipFile(f));
        if (ClassLoader.getSystemResource("light/Patches.class") != null) for (var m : patches()) ours.put(m[0], m[1]);
        int n = 0; var out = new File(a[2]);
        try (var z = new ZipOutputStream(new BufferedOutputStream(new FileOutputStream(out)))) {
            z.setLevel(1);
            for (var e : Collections.list(paper.entries())) {
                var name = e.getName(); if (e.isDirectory() || name.startsWith("META-INF/") && !name.equals("META-INF/MANIFEST.MF") || name.startsWith("log4j2")) continue; var b = paper.getInputStream(e).readAllBytes();
                if (name.endsWith(".class")) { var c = name.substring(0, name.length() - 6); if (live(c) || open.contains(c) || c.equals("net/minecraft/world/entity/Entity") || ours.keySet().stream().anyMatch(k -> k.startsWith(c + "."))) { b = change(c, b); n++; } }
                z.putNextEntry(new ZipEntry(name)); z.write(b); z.closeEntry();
            }
        }
        System.out.println(n + " classes made ready"); if (!ours.isEmpty() && !unused.isEmpty()) System.out.println("not there: " + unused);
    }
    static final Set<String> unused = new TreeSet<>();
    /** Every method of `Patches` says by `@In` whose it is. */
    static List<String[]> patches() throws IOException {
        var l = new ArrayList<String[]>(); byte[] b; try (var in = ClassLoader.getSystemResourceAsStream("light/Patches.class")) { b = in.readAllBytes(); }
        new ClassReader(b).accept(new ClassVisitor(Opcodes.ASM9) {
            @Override public MethodVisitor visitMethod(int acc, String n, String d, String s, String[] e) {
                return new MethodVisitor(Opcodes.ASM9) { @Override public AnnotationVisitor visitAnnotation(String t, boolean v) { return !t.equals("Llight/In;") ? null : new AnnotationVisitor(Opcodes.ASM9) { String of, m; boolean fixed, maybe; @Override public void visit(String k, Object x) { switch (k) { case "value" -> of = ((Type) x).getInternalName(); case "name" -> { if (!((String) x).isEmpty()) m = (String) x; } case "fixed" -> fixed = (Boolean) x; case "maybe" -> maybe = (Boolean) x; default -> { } } }
                    @Override public void visitEnd() { var p = d.substring(1, d.indexOf(')')); if (!fixed) p = p.substring(p.indexOf(';') + 1); var k = of + "." + (m == null ? n : m) + "(" + p + ")"; l.add(new String[]{k, n + " " + d + (maybe ? " maybe" : "")}); unused.add(k); } }; } };
            }
        }, ClassReader.SKIP_CODE);
        return l;
    }

    static byte[] change(String c, byte[] b) {
        var r = new ClassReader(b); var w = new ClassWriter(r, ClassWriter.COMPUTE_MAXS); boolean live = live(c); var k = kind(c); var up = kind(k.up);
        boolean first = live && !live(k.up); var asked = new HashMap<String, String>(); var direct = new LinkedHashMap<String, String[]>();
        if (live) {
            var fs = new LinkedHashSet<String>(); faces(k, fs); for (var f : fs) for (var m : kind(f).all.values()) if ((m.how & Opcodes.ACC_STATIC) == 0) asked.putIfAbsent(m.key(), f);
            for (var o : new String[]{"equals(Ljava/lang/Object;)", "hashCode()", "toString()"}) asked.put(o, "java/lang/Object");
            // What the interface does by itself and this class does not have: ours goes first there too.
            for (var f : k.faces) { var l = new LinkedHashSet<String>(); faces(kind(f), l); for (var g : l) for (var m : kind(g).all.values()) if ((m.how & Opcodes.ACC_ABSTRACT) == 0 && !has(k, m.key())) direct.putIfAbsent(m.key(), new String[]{f, m.name, back(f, m), g}); }
        }
        r.accept(new ClassVisitor(Opcodes.ASM9, w) {
            @Override public void visit(int v, int a, String n, String s, String u, String[] f) {
                if (first) { f = Arrays.copyOf(f, f.length + 1); f[f.length - 1] = REAL; }
                super.visit(v, a & ~Opcodes.ACC_FINAL, n, s, u, f);
            }
            @Override public FieldVisitor visitField(int a, String n, String d, String s, Object v) { if (c.equals("org/bukkit/craftbukkit/CraftServer") && n.equals("commandMap")) return super.visitField(a, n, "Lorg/bukkit/command/SimpleCommandMap;", s, v); return super.visitField(open.contains(c) ? a & ~Opcodes.ACC_FINAL : a, n, d, s, v); }
            @Override public MethodVisitor visitMethod(int a, String n, String d, String s, String[] e) {
                boolean open_ = open.contains(c) && !n.startsWith("<"); var key = n + d.substring(0, d.indexOf(')') + 1); boolean fixed = (a & Opcodes.ACC_STATIC) != 0;
                if (open_ && (a & Opcodes.ACC_STATIC) == 0) { a &= ~Opcodes.ACC_FINAL; if ((a & Opcodes.ACC_PRIVATE) == 0) a = a & ~Opcodes.ACC_PROTECTED | Opcodes.ACC_PUBLIC; }
                var p = ours.get(c + "." + key);
                if (p != null && (a & (Opcodes.ACC_BRIDGE)) == 0) {
                    unused.remove(c + "." + key); var x = p.split(" "); boolean maybe = x.length > 2;
                    var m = super.visitMethod(a & ~(Opcodes.ACC_NATIVE | Opcodes.ACC_ABSTRACT), n, d, s, e); m.visitCode(); int at = load(m, d, fixed);
                    if (maybe) m.visitInvokeDynamicInsn(n, whole(d, c, fixed), new Handle(Opcodes.H_INVOKESTATIC, HOLLOW, "maybe", "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;Ljava/lang/String;)Ljava/lang/invoke/CallSite;", false), x[0]);
                    else { m.visitMethodInsn(Opcodes.INVOKESTATIC, "light/Patches", x[0], x[1], false); if (!x[1].endsWith(d.substring(d.indexOf(')') + 1))) m.visitTypeInsn(Opcodes.CHECKCAST, Type.getReturnType(d).getInternalName()); }
                    m.visitInsn(Type.getReturnType(d).getOpcode(Opcodes.IRETURN)); m.visitMaxs(0, 0); m.visitEnd();
                    if (!maybe) return null; n += "$paper"; a = a & ~(Opcodes.ACC_PUBLIC | Opcodes.ACC_PROTECTED | Opcodes.ACC_FINAL) | Opcodes.ACC_PRIVATE | Opcodes.ACC_SYNTHETIC;
                } else if (p == null && live && (a & (Opcodes.ACC_STATIC | Opcodes.ACC_ABSTRACT | Opcodes.ACC_PRIVATE)) == 0 && asked.containsKey(key)) {
                    ask(super.visitMethod(a & ~Opcodes.ACC_FINAL, n, d, s, e), n, d, asked.get(key), c); n += "$paper"; a = a & ~(Opcodes.ACC_PUBLIC | Opcodes.ACC_PROTECTED | Opcodes.ACC_FINAL | Opcodes.ACC_BRIDGE) | Opcodes.ACC_PRIVATE | Opcodes.ACC_SYNTHETIC;
                }
                boolean starts = n.startsWith("<"); var to = super.visitMethod(a, n, d, s, e);
                // The ticks of Mojang's creatures are Voxspire's, also below those of plugins.
                if (n.equals("tick") && d.equals("()V") && c.startsWith("net/minecraft/world/entity/") && below(c, "net/minecraft/world/entity/Entity") && (a & Opcodes.ACC_ABSTRACT) == 0) return new MethodVisitor(Opcodes.ASM9, to) {
                    @Override public void visitCode() { super.visitCode(); var on = new Label(); super.visitVarInsn(Opcodes.ALOAD, 0); super.visitMethodInsn(Opcodes.INVOKESTATIC, HOLLOW, "rests", "(Ljava/lang/Object;)Z", false); super.visitJumpInsn(Opcodes.IFEQ, on); super.visitInsn(Opcodes.RETURN); super.visitLabel(on); super.visitFrame(Opcodes.F_SAME, 0, null, 0, null); super.visitInsn(Opcodes.NOP); }
                };
                if (!live) return to;
                return new MethodVisitor(Opcodes.ASM9, to) {
                    @Override public void visitFieldInsn(int op, String o, String f, String t) {
                        if (f.equals("commandMap") && t.equals("Lorg/bukkit/craftbukkit/command/CraftCommandMap;")) { super.visitFieldInsn(op, o, f, "Lorg/bukkit/command/SimpleCommandMap;"); if (op == Opcodes.GETFIELD) super.visitTypeInsn(Opcodes.CHECKCAST, "org/bukkit/craftbukkit/command/CraftCommandMap"); return; }
                        var h = op == Opcodes.GETFIELD && !starts && o.startsWith("org/bukkit/craftbukkit/") && live(o) ? lazy.get(f + " " + t) : null;
                        if (h == null) { super.visitFieldInsn(op, o, f, t); return; }
                        super.visitInsn(Opcodes.DUP); super.visitFieldInsn(op, o, f, t); super.visitMethodInsn(Opcodes.INVOKESTATIC, HOLLOW, h, "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;", false); super.visitTypeInsn(Opcodes.CHECKCAST, Type.getType(t).getInternalName());
                    }
                };
            }
            @Override public void visitEnd() {
                // Who in Voxspire it stands for, if it does.
                if (c.equals("net/minecraft/world/entity/Entity")) super.visitField(Opcodes.ACC_PUBLIC | Opcodes.ACC_TRANSIENT, "voxspire", "Ljava/lang/Object;", null, null);
                if (first) {
                    super.visitField(Opcodes.ACC_PUBLIC | Opcodes.ACC_TRANSIENT, "light$by", "Ljava/lang/Object;", null, null);
                    var g = super.visitMethod(Opcodes.ACC_PUBLIC, "light", "()Ljava/lang/Object;", null, null); g.visitCode(); g.visitVarInsn(Opcodes.ALOAD, 0); g.visitFieldInsn(Opcodes.GETFIELD, c, "light$by", "Ljava/lang/Object;"); g.visitInsn(Opcodes.ARETURN); g.visitMaxs(0, 0); g.visitEnd();
                    g = super.visitMethod(Opcodes.ACC_PUBLIC, "light", "(Ljava/lang/Object;)V", null, null); g.visitCode(); g.visitVarInsn(Opcodes.ALOAD, 0); g.visitVarInsn(Opcodes.ALOAD, 1); g.visitFieldInsn(Opcodes.PUTFIELD, c, "light$by", "Ljava/lang/Object;"); g.visitInsn(Opcodes.RETURN); g.visitMaxs(0, 0); g.visitEnd();
                    for (var m : new String[]{"equals (Ljava/lang/Object;)Z", "hashCode ()I", "toString ()Ljava/lang/String;"}) { var x = m.split(" "); if (!k.all.containsKey(x[0] + x[1].substring(0, x[1].indexOf(')') + 1))) { ask(super.visitMethod(Opcodes.ACC_PUBLIC, x[0], x[1], null, null), x[0], x[1], "java/lang/Object", c); plain(x[0], x[1], "java/lang/Object"); } }
                }
                direct.forEach((key, x) -> { ask(super.visitMethod(Opcodes.ACC_PUBLIC, x[1], x[2], null, null), x[1], x[2], x[3], c); plain(x[1], x[2], x[0]); });
                super.visitEnd();
            }
            /** What it would have done without us. */
            void plain(String n, String d, String of) { var m = super.visitMethod(Opcodes.ACC_PRIVATE | Opcodes.ACC_SYNTHETIC, n + "$paper", d, null, null); m.visitCode(); load(m, d, false); m.visitMethodInsn(Opcodes.INVOKESPECIAL, of, n, d, !of.equals("java/lang/Object")); m.visitInsn(Type.getReturnType(d).getOpcode(Opcodes.IRETURN)); m.visitMaxs(0, 0); m.visitEnd(); }
        }, 0);
        return w.toByteArray();
    }
    /** Of several with the same name and arguments, the one nearest to this interface says what comes back. */
    static String back(String f, One m) { var k = kind(f); if (k == null) return m.desc; var o = k.all.get(m.key()); if (o != null) return o.desc; for (var g : k.faces) { var l = new LinkedHashSet<String>(); faces(kind(g), l); for (var h : l) { o = kind(h).all.get(m.key()); if (o != null) return o.desc; } } return m.desc; }
    static boolean below(String c, String up) { for (var x = kind(c); x != null && x.up != null; x = kind(x.up)) if (x.name.equals(up)) return true; return false; }
    static boolean has(Kind k, String key) {
        for (var x = k; x != null && !x.name.equals("java/lang/Object"); x = kind(x.up)) if (x.all.containsKey(key)) return true;
        // The class it comes from has it from the same interface already.
        for (var x = kind(k.up); x != null && live(x.name); x = kind(x.up)) { var fs = new LinkedHashSet<String>(); faces(x, fs); for (var f : fs) if (kind(f).all.containsKey(key)) return true; }
        return false;
    }
    static int load(MethodVisitor m, String d, boolean fixed) { int at = 0; if (!fixed) m.visitVarInsn(Opcodes.ALOAD, at++); for (var t : Type.getArgumentTypes(d)) { m.visitVarInsn(t.getOpcode(Opcodes.ILOAD), at); at += t.getSize(); } return at; }
    static String whole(String d, String c, boolean fixed) { return fixed ? d : "(L" + c + ";" + d.substring(1); }
    static void ask(MethodVisitor m, String n, String d, String of, String c) {
        m.visitCode(); load(m, d, false);
        m.visitInvokeDynamicInsn(n, whole(d, c, false), new Handle(Opcodes.H_INVOKESTATIC, HOLLOW, "link", "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;Ljava/lang/String;)Ljava/lang/invoke/CallSite;", false), of.replace('/', '.'));
        m.visitInsn(Type.getReturnType(d).getOpcode(Opcodes.IRETURN)); m.visitMaxs(0, 0); m.visitEnd();
    }
}
