package light;

import com.google.gson.*;
import java.io.*;
import java.util.*;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.kyori.adventure.text.serializer.json.JSONOptions;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;

/** Mojang's binary tags, in the order they were put in. */
final class Tag extends LinkedHashMap<String, Object> {
    Tag with(String k, Object v) { if (v == null) remove(k); else put(k, v); return this; }
    int num(String k, int or) { return get(k) instanceof Number n ? n.intValue() : or; }
    long big(String k) { return get(k) instanceof Number n ? n.longValue() : 0; }
    double dec(String k, double or) { return get(k) instanceof Number n ? n.doubleValue() : or; }
    boolean on(String k) { return num(k, 0) != 0; }
    String str(String k) { return get(k) instanceof String s ? s : null; }
    Tag tag(String k) { return get(k) instanceof Tag t ? t : null; }
    Tag open(String k) { if (!(get(k) instanceof Tag)) put(k, new Tag()); return (Tag) get(k); }
    @SuppressWarnings("unchecked") List<Object> list(String k) { return Nbt.list(get(k)); }
    double[] nums(String k) { return list(k).stream().mapToDouble(o -> o instanceof Number n ? n.doubleValue() : 0).toArray(); }
    Tag copy() { return (Tag) Nbt.copy(this); }
    public String toString() { return Nbt.show(this); }
}

final class Nbt {
    @SuppressWarnings("unchecked") static List<Object> list(Object o) {
        return o instanceof List<?> l ? (List<Object>) l : o instanceof int[] a ? new ArrayList<>(Arrays.stream(a).boxed().toList()) : o instanceof long[] a ? new ArrayList<>(Arrays.stream(a).boxed().toList()) : new ArrayList<>();
    }
    static Object copy(Object o) {
        if (o instanceof Tag t) { var n = new Tag(); t.forEach((k, v) -> n.put(k, copy(v))); return n; }
        if (o instanceof List<?> l) { var n = new ArrayList<>(l.size()); for (var v : l) n.add(copy(v)); return n; }
        return o instanceof int[] a ? a.clone() : o instanceof byte[] b ? b.clone() : o instanceof long[] c ? c.clone() : o;
    }
    static boolean same(Object a, Object b) {
        if (a instanceof Tag x && b instanceof Tag y) return x.size() == y.size() && x.entrySet().stream().allMatch(e -> y.containsKey(e.getKey()) && same(e.getValue(), y.get(e.getKey())));
        if (a instanceof List<?> x && b instanceof List<?> y) { if (x.size() != y.size()) return false; for (int i = 0; i < x.size(); i++) if (!same(x.get(i), y.get(i))) return false; return true; }
        if (a instanceof Boolean x) a = (byte) (x ? 1 : 0); if (b instanceof Boolean x) b = (byte) (x ? 1 : 0);
        return Objects.deepEquals(a, b);
    }

    static Tag read(byte[] d) { try { var in = new DataInputStream(new ByteArrayInputStream(d)); return read(in, in.readByte()) instanceof Tag t ? t : new Tag(); } catch (IOException e) { throw new UncheckedIOException(e); } }
    /** With the empty name that files have. */
    static Tag readFile(byte[] d) { try { var in = new DataInputStream(new ByteArrayInputStream(d)); int k = in.readByte(); in.readUTF(); return read(in, k) instanceof Tag t ? t : new Tag(); } catch (IOException e) { throw new UncheckedIOException(e); } }
    private static Object read(DataInputStream in, int kind) throws IOException {
        return switch (kind) {
            case 0 -> null; case 1 -> in.readByte(); case 2 -> in.readShort(); case 3 -> in.readInt(); case 4 -> in.readLong(); case 5 -> in.readFloat(); case 6 -> in.readDouble();
            case 7 -> in.readNBytes(in.readInt()); case 8 -> in.readUTF();
            case 9 -> { int k = in.readByte(), n = in.readInt(); var l = new ArrayList<>(Math.min(n, 4096)); while (n-- > 0) { var v = read(in, k); l.add(v instanceof Tag t && t.size() == 1 && t.containsKey("") ? t.get("") : v); } yield l; }
            case 10 -> { var t = new Tag(); for (int k; (k = in.readByte()) != 0; ) { var n = in.readUTF(); t.put(n, read(in, k)); } yield t; }
            case 11 -> { var a = new int[in.readInt()]; for (int i = 0; i < a.length; i++) a[i] = in.readInt(); yield a; }
            case 12 -> { var a = new long[in.readInt()]; for (int i = 0; i < a.length; i++) a[i] = in.readLong(); yield a; }
            default -> throw new IOException("no such kind of tag: " + kind);
        };
    }
    static int kind(Object o) { return o instanceof Byte || o instanceof Boolean ? 1 : o instanceof Short ? 2 : o instanceof Integer ? 3 : o instanceof Long ? 4 : o instanceof Float ? 5 : o instanceof Double ? 6 : o instanceof byte[] ? 7 : o instanceof String ? 8 : o instanceof List ? 9 : o instanceof Tag ? 10 : o instanceof int[] ? 11 : o instanceof long[] ? 12 : bad(o); }
    private static int bad(Object o) { throw new IllegalArgumentException("not a tag: " + o); }
    static byte[] write(Object o) { return write(o, false); }
    static byte[] write(Object o, boolean file) { try { var b = new ByteArrayOutputStream(); var out = new DataOutputStream(b); out.writeByte(kind(o)); if (file) out.writeUTF(""); write(out, o); return b.toByteArray(); } catch (IOException e) { throw new UncheckedIOException(e); } }
    private static void write(DataOutputStream out, Object o) throws IOException {
        switch (o) {
            case Boolean v -> out.writeByte(v ? 1 : 0); case Byte v -> out.writeByte(v); case Short v -> out.writeShort(v); case Integer v -> out.writeInt(v); case Long v -> out.writeLong(v); case Float v -> out.writeFloat(v); case Double v -> out.writeDouble(v);
            case byte[] v -> { out.writeInt(v.length); out.write(v); } case String v -> out.writeUTF(v);
            case List<?> l -> {
                int k = l.isEmpty() ? 0 : kind(l.getFirst()); boolean mixed = l.stream().anyMatch(x -> kind(x) != k);
                out.writeByte(mixed ? 10 : k); out.writeInt(l.size());
                for (var x : l) write(out, mixed && !(x instanceof Tag) ? new Tag().with("", x) : x);
            }
            case Tag t -> { for (var e : t.entrySet()) if (e.getValue() != null) { out.writeByte(kind(e.getValue())); out.writeUTF(e.getKey()); write(out, e.getValue()); } out.writeByte(0); }
            case int[] a -> { out.writeInt(a.length); for (int v : a) out.writeInt(v); }
            case long[] a -> { out.writeInt(a.length); for (long v : a) out.writeLong(v); }
            default -> bad(o);
        }
    }

    // ---- as people write them ----
    static String quote(String s) { return '"' + s.replace("\\", "\\\\").replace("\"", "\\\"").replace("\n", "\\n") + '"'; }
    static String show(Object o) {
        return switch (o) {
            case Boolean v -> v ? "1b" : "0b"; case Byte v -> v + "b"; case Short v -> v + "s"; case Long v -> v + "L"; case Float v -> v + "f"; case Double v -> v + "d"; case String v -> quote(v);
            case List<?> l -> { var j = new StringJoiner(",", "[", "]"); for (var x : l) j.add(show(x)); yield j.toString(); }
            case Tag t -> { var j = new StringJoiner(",", "{", "}"); t.forEach((k, v) -> j.add((k.matches("[A-Za-z0-9_.+-]+") ? k : quote(k)) + ":" + show(v))); yield j.toString(); }
            case byte[] a -> { var j = new StringJoiner(",", "[B;", "]"); for (var x : a) j.add(x + "b"); yield j.toString(); }
            case int[] a -> { var j = new StringJoiner(",", "[I;", "]"); for (var x : a) j.add("" + x); yield j.toString(); }
            case long[] a -> { var j = new StringJoiner(",", "[L;", "]"); for (var x : a) j.add(x + "L"); yield j.toString(); }
            default -> String.valueOf(o);
        };
    }
    static Object parse(String s) { var p = new Parser(s); var v = p.value(); p.space(); if (p.i < s.length()) throw new IllegalArgumentException("something is left over at " + p.i + " in " + s); return v; }
    private static final class Parser {
        final String s; int i;
        Parser(String s) { this.s = s; }
        void space() { while (i < s.length() && Character.isWhitespace(s.charAt(i))) i++; }
        char peek() { space(); if (i >= s.length()) throw new IllegalArgumentException("it ends too early: " + s); return s.charAt(i); }
        void eat(char c) { if (peek() != c) throw new IllegalArgumentException("expected " + c + " at " + i + " in " + s); i++; }
        String word() {
            char c = peek();
            if (c == '"' || c == '\'') { var b = new StringBuilder(); for (i++; s.charAt(i) != c; i++) { if (s.charAt(i) == '\\') { i++; b.append(s.charAt(i) == 'n' ? '\n' : s.charAt(i)); } else b.append(s.charAt(i)); } i++; return b.toString(); }
            int from = i; while (i < s.length() && (Character.isLetterOrDigit(s.charAt(i)) || "_-.+".indexOf(s.charAt(i)) >= 0)) i++;
            if (i == from) throw new IllegalArgumentException("nothing at " + i + " in " + s); return s.substring(from, i);
        }
        Object value() {
            char c = peek();
            if (c == '{') { var t = new Tag(); i++; while (peek() != '}') { var k = word(); eat(':'); t.put(k, value()); if (peek() == ',') i++; } i++; return t; }
            if (c == '[') {
                i++; char k = 0; if (i + 1 < s.length() && s.charAt(i + 1) == ';') { k = s.charAt(i); i += 2; }
                var l = new ArrayList<Object>(); while (peek() != ']') { l.add(value()); if (peek() == ',') i++; } i++;
                if (k == 'I') return l.stream().mapToInt(o -> ((Number) o).intValue()).toArray(); if (k == 'L') return l.stream().mapToLong(o -> ((Number) o).longValue()).toArray();
                if (k == 'B') { var b = new byte[l.size()]; for (int n = 0; n < b.length; n++) b[n] = ((Number) l.get(n)).byteValue(); return b; }
                return l;
            }
            if (c == '"' || c == '\'') return word();
            var w = word(); if (w.equals("true")) return (byte) 1; if (w.equals("false")) return (byte) 0;
            try {
                char e = Character.toLowerCase(w.charAt(w.length() - 1)); var n = w.substring(0, w.length() - 1);
                return switch (e) { case 'b' -> Byte.parseByte(n); case 's' -> Short.parseShort(n); case 'l' -> Long.parseLong(n); case 'f' -> Float.parseFloat(n); case 'd' -> Double.parseDouble(n); default -> w.contains(".") ? (Object) Double.parseDouble(w) : (Object) Integer.parseInt(w); };
            } catch (NumberFormatException e) { return w; }
        }
    }

    // ---- texts ----
    static final GsonComponentSerializer gson = GsonComponentSerializer.builder().options(JSONOptions.byDataVersion().at(Integer.MAX_VALUE)).build();
    static final LegacyComponentSerializer codes = LegacyComponentSerializer.builder().flattener(Words.flat).character('\u00a7').hexColors().useUnusualXRepeatedCharacterHexFormat().build();
    /** What a click of a plugin's own carries is written down in Adventure's texts, and is data itself in Mojang's. */
    static Object ofJson(JsonElement e) {
        if (e instanceof JsonObject o) { var t = new Tag(); o.entrySet().forEach(x -> { if (!x.getValue().isJsonNull()) t.put(x.getKey(), ofJson(x.getValue())); }); if (t.get("payload") instanceof String p && "custom".equals(t.get("action"))) try { t.put("payload", parse(p)); } catch (RuntimeException not) { } return t; }
        if (e instanceof JsonArray a) { var l = new ArrayList<>(); a.forEach(x -> l.add(ofJson(x))); return l; }
        var p = e.getAsJsonPrimitive(); if (p.isBoolean()) return (byte) (p.getAsBoolean() ? 1 : 0); if (p.isString()) return p.getAsString();
        double d = p.getAsDouble(); return d == (int) d ? (Object) (int) d : (Object) d;
    }
    static JsonElement json(Object o) {
        return switch (o) {
            case Tag t -> { var j = new JsonObject(); t.forEach((k, v) -> j.add(k, json(v))); if (t.get("payload") != null && "custom".equals(t.get("action"))) j.addProperty("payload", show(t.get("payload"))); yield j; }
            case Byte b -> b == 0 || b == 1 ? new JsonPrimitive(b == 1) : new JsonPrimitive(b);
            case Boolean b -> new JsonPrimitive(b); case Number n -> new JsonPrimitive(n); case String s -> new JsonPrimitive(s);
            case byte[] b -> { var a = new JsonArray(); for (var x : b) a.add(x); yield a; }
            default -> { var a = new JsonArray(); list(o).forEach(x -> a.add(json(x))); yield a; }
        };
    }
    /** Always as a compound, so that lists of them are of one kind. */
    static Tag text(Component c) { return ofJson(gson.serializeToTree(c)) instanceof Tag t ? t : new Tag().with("text", codes.serialize(c)); }
    static Component text(Object o) { return o == null ? null : gson.deserializeFromTree(json(o)); }
    static Component old(String s) { return s == null ? null : codes.deserialize(s); }
    static String old(Component c) { return c == null ? null : codes.serialize(c); }
    static Component old(net.md_5.bungee.api.chat.BaseComponent... c) { return gson.deserialize(net.md_5.bungee.chat.ComponentSerializer.toString(c)); }
    static net.md_5.bungee.api.chat.BaseComponent[] chat(Component c) { return net.md_5.bungee.chat.ComponentSerializer.parse(gson.serialize(c)); }

    static int[] ints(UUID u) { long a = u.getMostSignificantBits(), b = u.getLeastSignificantBits(); return new int[]{(int) (a >> 32), (int) a, (int) (b >> 32), (int) b}; }
    static UUID uuid(Object o) { var l = list(o); if (l.size() != 4) return null; long[] v = l.stream().mapToLong(x -> ((Number) x).longValue() & 0xffffffffL).toArray(); return new UUID(v[0] << 32 | v[1], v[2] << 32 | v[3]); }
}
