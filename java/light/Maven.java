package light;

import java.io.*;
import java.net.URI;
import java.nio.file.*;
import java.util.*;
import java.util.logging.Level;
import org.w3c.dom.*;

/** What plugins want from Maven, kept in `libraries`. */
final class Maven {
    private static final String CENTRAL = "https://repo.maven.apache.org/maven2/";
    private static final Map<String, Pom> poms = new HashMap<>();
    private final List<String> from;
    private Maven(List<String> from) { this.from = new ArrayList<>(from); this.from.add(CENTRAL); }

    /** A library that is asked for, and what it must not bring along. */
    private record Want(String group, String name, String version, String extra, Set<String> without, int depth, Map<String, Dep> says) { String key() { return group + ":" + name + extra; } }
    private record Dep(String group, String name, String version, String scope, String extra, boolean optional, Set<String> without) { }
    private record Pom(Map<String, String> values, Map<String, Dep> says, List<Dep> deps) { }

    /** The files of all of them and of what they need. Of two versions that one counts which is asked for closer to the plugin, as with Maven itself. */
    static synchronized List<Path> get(Collection<String> what, List<String> from) {
        var m = new Maven(from); var out = new LinkedHashMap<String, Path>(); var todo = new ArrayDeque<Want>();
        for (var w : what) { var p = w.split(":"); if (p.length < 3) { Light.log.warning(w + " is no library"); continue; } todo.add(new Want(p[0], p[1], p[p.length - 1], p.length > 4 ? "-" + p[3] : "", Set.of(), 0, null)); }
        for (Want w; (w = todo.poll()) != null; ) {
            if (out.containsKey(w.key())) continue;
            try {
                var pom = m.pom(w.group, w.name, w.version, 0); out.put(w.key(), m.file(path(w.group, w.name, w.version, w.extra + ".jar")));
                // What the first one says about versions counts for all below it.
                var says = w.says == null ? pom.says : w.says;
                for (var d : pom.deps) {
                    if (d.optional || d.scope != null && !d.scope.equals("compile") && !d.scope.equals("runtime") || w.without.contains(d.group + ":" + d.name) || w.without.contains(d.group + ":*") || w.without.contains("*:*")) continue;
                    var s = says.get(d.group + ":" + d.name + d.extra); var v = w.depth > 0 && s != null && s.version != null ? s.version : d.version; if (v == null) { Light.log.warning(w.group + ":" + w.name + " does not say which " + d.group + ":" + d.name + " it needs"); continue; }
                    var without = new HashSet<>(w.without); without.addAll(d.without); todo.add(new Want(d.group, d.name, v, d.extra, without, w.depth + 1, says));
                }
            } catch (IOException e) { Light.log.warning("cannot get the library " + w.group + ":" + w.name + ":" + w.version + ": " + e); }
        }
        return List.copyOf(out.values());
    }

    private static String path(String g, String n, String v, String end) { return g.replace('.', '/') + "/" + n + "/" + v + "/" + n + "-" + v + end; }

    private Pom pom(String g, String n, String v, int deep) throws IOException {
        var key = g + ":" + n + ":" + v; var had = poms.get(key); if (had != null) return had; if (deep > 20) throw new IOException(key + " is its own parent");
        Element top;
        try (var in = Files.newInputStream(file(path(g, n, v, ".pom")))) {
            var f = javax.xml.parsers.DocumentBuilderFactory.newInstance(); f.setFeature("http://apache.org/xml/features/nonvalidating/load-external-dtd", false); f.setFeature("http://xml.org/sax/features/external-general-entities", false); f.setFeature(javax.xml.XMLConstants.FEATURE_SECURE_PROCESSING, true); f.setExpandEntityReferences(false);
            top = f.newDocumentBuilder().parse(in).getDocumentElement();
        } catch (javax.xml.parsers.ParserConfigurationException | org.xml.sax.SAXException e) { throw new IOException(key + " cannot be read", e); }
        var values = new HashMap<String, String>(); var says = new HashMap<String, Dep>(); var deps = new LinkedHashMap<String, Dep>(); var up = child(top, "parent");
        if (up != null) { var p = pom(text(up, "groupId"), text(up, "artifactId"), text(up, "version"), deep + 1); values.putAll(p.values); says.putAll(p.says); for (var d : p.deps) deps.put(d.group + ":" + d.name + d.extra, d); values.put("project.parent.version", text(up, "version")); values.put("project.parent.groupId", text(up, "groupId")); }
        var own = child(top, "properties"); if (own != null) for (var c : children(own)) values.put(c.getTagName(), c.getTextContent().strip());
        for (var s : new String[]{"project.", "pom.", ""}) { values.put(s + "groupId", g); values.put(s + "artifactId", n); values.put(s + "version", v); }
        var managed = child(top, "dependencyManagement"); var more = new HashMap<String, Dep>();
        if (managed != null) for (var d : read(child(managed, "dependencies"), values)) {
            if (!"import".equals(d.scope)) { more.put(d.group + ":" + d.name + d.extra, d); continue; }
            try { pom(d.group, d.name, d.version, deep + 1).says.forEach(more::putIfAbsent); } catch (IOException e) { Light.log.log(Level.FINE, "cannot read " + d, e); }
        }
        says.putAll(more);
        for (var d : read(child(top, "dependencies"), values)) deps.put(d.group + ":" + d.name + d.extra, d);
        deps.replaceAll((k, d) -> { var s = says.get(k); if (s == null) return d; var without = new HashSet<>(d.without); without.addAll(s.without); return new Dep(d.group, d.name, d.version == null ? s.version : d.version, d.scope == null ? s.scope : d.scope, d.extra, d.optional, without); });
        var made = new Pom(values, says, List.copyOf(deps.values())); poms.put(key, made); return made;
    }
    private static List<Dep> read(Element l, Map<String, String> values) {
        var out = new ArrayList<Dep>(); if (l == null) return out;
        for (var d : children(l)) {
            var kind = fill(text(d, "type"), values); var extra = fill(text(d, "classifier"), values); if (kind != null && !kind.equals("jar") && !kind.equals("pom") && !kind.equals("bundle")) continue; if ("pom".equals(kind) && !"import".equals(text(d, "scope"))) continue;
            var without = new HashSet<String>(); var x = child(d, "exclusions"); if (x != null) for (var e : children(x)) without.add(fill(text(e, "groupId"), values) + ":" + fill(text(e, "artifactId"), values));
            out.add(new Dep(fill(text(d, "groupId"), values), fill(text(d, "artifactId"), values), exact(fill(text(d, "version"), values)), fill(text(d, "scope"), values), extra == null || extra.isEmpty() ? "" : "-" + extra, "true".equals(fill(text(d, "optional"), values)), without));
        }
        return out;
    }
    /** Of a range like `[1.0,2.0)` the first that is named. */
    private static String exact(String v) { if (v == null || !v.startsWith("[") && !v.startsWith("(")) return v; for (var p : v.replaceAll("[\\[\\]()]", "").split(",")) if (!p.isBlank()) return p.strip(); return null; }
    private static String fill(String s, Map<String, String> values) {
        for (int i = 0; s != null && i < 10 && s.contains("${"); i++) { int a = s.indexOf("${"), b = s.indexOf('}', a); if (b < 0) break; var v = values.get(s.substring(a + 2, b)); if (v == null) break; s = s.substring(0, a) + v + s.substring(b + 1); }
        return s;
    }
    private static List<Element> children(Element e) { var out = new ArrayList<Element>(); for (var n = e.getFirstChild(); n != null; n = n.getNextSibling()) if (n instanceof Element c) out.add(c); return out; }
    private static Element child(Element e, String n) { for (var c : children(e)) if (c.getTagName().equals(n)) return c; return null; }
    private static String text(Element e, String n) { var c = child(e, n); return c == null ? null : c.getTextContent().strip(); }

    private Path file(String n) throws IOException {
        var home = Us.folder.toPath().resolve("libraries").normalize(); var p = home.resolve(n).normalize(); if (!p.startsWith(home)) throw new IOException(n + " leads out of its folder"); if (Files.exists(p)) return p; Files.createDirectories(p.getParent()); IOException no = null;
        for (var r : from) {
            var part = Files.createTempFile(p.getParent(), "part", null);
            try {
                var c = URI.create(r + (r.endsWith("/") ? "" : "/") + n).toURL().openConnection(); c.setConnectTimeout(8000); c.setReadTimeout(20000);
                try (var in = c.getInputStream()) { Files.copy(in, part, StandardCopyOption.REPLACE_EXISTING); } Files.move(part, p, StandardCopyOption.REPLACE_EXISTING); return p;
            } catch (IOException e) { no = e; } finally { Files.deleteIfExists(part); }
        }
        throw no;
    }
}
