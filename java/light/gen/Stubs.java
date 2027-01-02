import java.io.PrintWriter;
import java.lang.reflect.*;
import java.nio.file.*;
import java.util.*;

/** Writes the classes that Paper finds by itself, each of whose methods goes to `light.Light.serve`, and bases for its abstract ones. */
public class Stubs {
    static String t(Class<?> c) { return c.getCanonicalName(); }
    public static void main(String[] a) throws Exception {
        Path to = Path.of(a[0]), services = Path.of(a[1]); Files.createDirectories(services);
        for (int i = 2; i < a.length; i++) {
            if (a[i].startsWith("=")) { real(to, a[i].substring(1).split("=")); continue; }
            boolean base = a[i].startsWith("+"); var c = Class.forName(base ? a[i].substring(1) : a[i], false, Stubs.class.getClassLoader());
            String pack = base ? "light" : c.getPackageName(), name = (base ? "Base" : "Our") + c.getSimpleName();
            Path dir = to.resolve(pack.replace('.', '/')); Files.createDirectories(dir);
            try (var w = new PrintWriter(Files.newBufferedWriter(dir.resolve(name + ".java")))) {
                w.println("package " + pack + ";\n@SuppressWarnings({\"unchecked\", \"rawtypes\", \"deprecation\", \"removal\"})\npublic " + (base ? "abstract " : "") + "class " + name + (c.isInterface() ? " implements " : " extends ") + t(c) + " {");
                var seen = new HashSet<String>();
                var all = new ArrayList<>(List.of(c.getMethods())); for (var x = c; x != null; x = x.getSuperclass()) all.addAll(List.of(x.getDeclaredMethods()));
                for (Method m : all) {
                    int k = m.getModifiers();
                    if (!Modifier.isAbstract(k) || !seen.add(m.getName() + Arrays.toString(m.getParameterTypes()))) continue;
                    var p = new StringJoiner(", "); var types = new StringJoiner(", "); var args = new StringJoiner(", "); int n = 0;
                    for (var x : m.getParameterTypes()) { p.add(t(x) + " a" + n); types.add(t(x) + ".class"); args.add("a" + n++); }
                    String r = t(m.getReturnType()), body = base ? "throw light.Light.missing(\"" + c.getSimpleName() + "." + m.getName() + "\");" : (r.equals("void") ? "" : "return (" + r + ") ") + "light.Light.serve(\"" + c.getSimpleName() + "\", " + r + ".class, \"" + m.getName() + "\", new Class[]{" + types + "}" + (n == 0 ? "" : ", new Object[]{" + args + "}") + ");";
                    w.println("    " + (Modifier.isProtected(k) ? "protected " : "public ") + r + " " + m.getName() + "(" + p + ") { " + body + " }");
                }
                w.println("}");
            }
            if (!base) Files.writeString(services.resolve(c.getName()), pack + "." + name + "\n");
        }
    }

    /** A class with a name of its own, whose methods all go to `light.Light.real`: INTERFACE=NAME=EXTENDS=FIELDS */
    static void real(Path to, String[] a) throws Exception {
        var c = Class.forName(a[0], false, Stubs.class.getClassLoader()); int dot = a[1].lastIndexOf('.'); String pack = a[1].substring(0, dot), name = a[1].substring(dot + 1);
        Path dir = to.resolve(pack.replace('.', '/')); Files.createDirectories(dir);
        try (var w = new PrintWriter(Files.newBufferedWriter(dir.resolve(name + ".java")))) {
            w.println("package " + pack + ";\n@SuppressWarnings({\"unchecked\", \"rawtypes\", \"deprecation\", \"removal\"})\npublic class " + name + (a.length > 2 && !a[2].isEmpty() ? " extends " + a[2] : "") + " implements " + t(c) + ", light.Light.Real {\n    private Object by_; public Object light() { return by_; } public void light(Object b) { by_ = b; }");
            if (a.length > 3) w.println("    " + a[3].replace('~', ' '));
            // Of those that only differ in what they give back, the one that says most is the one.
            var best = new LinkedHashMap<String, Method>(); for (var m : c.getMethods()) if (!Modifier.isStatic(m.getModifiers()) && !m.isBridge()) best.merge(m.getName() + Arrays.toString(m.getParameterTypes()), m, (x, y) -> x.getReturnType() == y.getReturnType() ? x.getDeclaringClass().isAssignableFrom(y.getDeclaringClass()) ? y : x : x.getReturnType().isAssignableFrom(y.getReturnType()) ? y : x);
            int i = 0;
            for (var m : best.values()) {
                if (m.getName().matches("equals|hashCode|toString")) continue;
                var p = new StringJoiner(", "); var types = new StringBuilder(); var args = new StringBuilder(); var bare = new StringJoiner(", "); int n = 0;
                for (var x : m.getParameterTypes()) { p.add(t(x) + " a" + n); types.append(", ").append(t(x)).append(".class"); args.append(", ").append(x.isArray() ? "(Object) a" : "a").append(n); bare.add("a" + n++); }
                String r = t(m.getReturnType()), g = "";
                if (m.getTypeParameters().length > 0 && m.getReturnType() == Object.class) { }
                w.println("    private static final java.lang.reflect.Method M" + i + " = light.Light.method(" + t(c) + ".class, \"" + m.getName() + "\"" + types + ");");
                w.println("    public " + r + " " + m.getName() + "(" + p + ") { Object o = light.Light.real(this, M" + i + args + ");" + (m.isDefault() ? " if (light.Light.open(o)) " + (r.equals("void") ? "{ " + t(c) + ".super." + m.getName() + "(" + bare + "); return; }" : "return " + t(c) + ".super." + m.getName() + "(" + bare + ");") : "") + (r.equals("void") ? "" : " return (" + r + ") o;") + " }");
                i++;
            }
            w.println("    private static final java.lang.reflect.Method E = light.Light.method(Object.class, \"equals\", Object.class), H = light.Light.method(Object.class, \"hashCode\"), T = light.Light.method(Object.class, \"toString\");");
            w.println("    @Override public boolean equals(Object o) { return (Boolean) light.Light.real(this, E, o); } @Override public int hashCode() { return (Integer) light.Light.real(this, H); } @Override public String toString() { return (String) light.Light.real(this, T); }\n}");
        }
    }
}
