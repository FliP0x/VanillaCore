package light;

import java.io.*;
import java.lang.invoke.MethodHandles;
import java.net.*;
import java.nio.file.Files;
import java.util.Collections;
import java.util.jar.JarFile;
import java.util.zip.*;
import org.bukkit.craftbukkit.*;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.entity.CraftEntity;
import org.bukkit.craftbukkit.inventory.CraftInventory;
import org.objectweb.asm.*;

/** Some plugins write classes while they run which take Mojang's objects right out of the fields of Paper's. Those fields are empty here until somebody looks. */
public final class DeepFields {
    private DeepFields() { }
    private static final String THEIRS = "org/bukkit/craftbukkit/";

    public static MethodHandles.Lookup hidden(MethodHandles.Lookup l, byte[] b, boolean start, MethodHandles.Lookup.ClassOption... how) throws IllegalAccessException { return l.defineHiddenClass(fit(b), start, how); }

    /** Jars that are put among our own. What is in them is fitted like the plugin itself. */
    public static void append(java.lang.instrument.Instrumentation i, JarFile j) throws IOException { var f = fitted(new File(j.getName())); i.appendToSystemClassLoaderSearch(f == null ? j : new JarFile(f)); }
    public static URL fitted(URL u) {
        if (!"file".equals(u.getProtocol()) || !u.getPath().endsWith(".jar")) return u;
        try { var f = fitted(new File(u.toURI())); return f == null ? u : f.toURI().toURL(); } catch (IOException | URISyntaxException e) { Light.log.log(java.util.logging.Level.WARNING, "cannot fit " + u, e); return u; }
    }
    private static File fitted(File from) throws IOException {
        var to = Files.createTempFile("voxspire", ".jar"); boolean odd = false;
        try (var j = new JarFile(from); var out = new ZipOutputStream(new BufferedOutputStream(Files.newOutputStream(to)))) {
            out.setLevel(1);
            for (var e : Collections.list(j.entries())) { if (e.isDirectory()) continue; byte[] b, c; try (var in = j.getInputStream(e)) { b = in.readAllBytes(); } c = e.getName().endsWith(".class") ? Old.fit(b) : b; odd |= c != b; out.putNextEntry(new ZipEntry(e.getName())); out.write(c); out.closeEntry(); }
        }
        if (odd) to.toFile().deleteOnExit(); else Files.delete(to); return odd ? to.toFile() : null;
    }

    private static byte[] fit(byte[] b) {
        ClassReader r; try { r = new ClassReader(b); } catch (RuntimeException e) { return b; }
        var buf = new char[r.getMaxStringLength()]; boolean odd = false;
        for (int i = 1; i < r.getItemCount() && !odd; i++) { int at = r.getItem(i); if (at == 0) continue; int tag = b[at - 1]; if (tag == 9) { var c = r.readClass(at, buf); odd = c != null && c.startsWith(THEIRS); } if (tag == 5 || tag == 6) i++; }
        if (!odd) return b;
        var w = new ClassWriter(r, ClassWriter.COMPUTE_MAXS);
        r.accept(new ClassVisitor(Opcodes.ASM9, w) {
            @Override public MethodVisitor visitMethod(int a, String n, String d, String s, String[] e) {
                return new MethodVisitor(Opcodes.ASM9, super.visitMethod(a, n, d, s, e)) {
                    @Override public void visitFieldInsn(int op, String c, String n, String d) {
                        if (op == Opcodes.GETFIELD && c.startsWith(THEIRS)) { super.visitInsn(Opcodes.DUP); super.visitLdcInsn(n); super.visitMethodInsn(Opcodes.INVOKESTATIC, "light/DeepFields", "fill", "(Ljava/lang/Object;Ljava/lang/String;)V", false); }
                        super.visitFieldInsn(op, c, n, d);
                    }
                };
            }
        }, 0);
        return w.toByteArray();
    }

    /** What is about to be read. */
    public static void fill(Object o, String n) {
        if (!(o instanceof Light.Real)) return;
        switch (o) {
            case CraftEntity e -> { if (n.equals("entity")) Deep.set(e, n, e.getHandle()); }
            case CraftChunk c -> { switch (n) { case "level" -> Deep.set(c, n, ((CraftWorld) c.getWorld()).getHandle()); case "x" -> Deep.set(c, n, c.getX()); case "z" -> Deep.set(c, n, c.getZ()); default -> { } } }
            case CraftBlock c -> { switch (n) { case "level" -> Deep.set(c, n, ((CraftWorld) c.getWorld()).getHandle()); case "position" -> Deep.set(c, n, new net.minecraft.core.BlockPos(c.getX(), c.getY(), c.getZ())); default -> { } } }
            case CraftInventory i -> { if (n.equals("inventory")) Deep.set(i, n, i.getInventory()); }
            case CraftServer s -> { switch (n) { case "playerList" -> Deep.set(s, n, Deep.server.getPlayerList()); case "console" -> Deep.set(s, n, Deep.server); default -> { } } }
            default -> { }
        }
    }
}
