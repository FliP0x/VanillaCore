package light;

import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Consumer;
import net.kyori.adventure.key.Key;
import org.bukkit.NamespacedKey;
import org.bukkit.metadata.*;
import org.bukkit.persistence.*;

/** What plugins remember about things, saved by the server together with the world. */
@SuppressWarnings({"unchecked", "rawtypes"})
final class Keep implements PersistentDataContainer, PersistentDataAdapterContext, Kept {
    public Keep keep() { return this; }
    final Tag t; private final Consumer<Tag> save;
    private Keep(Tag t, Consumer<Tag> save) { this.t = t == null ? new Tag() : t; this.save = save; }
    static Keep of(Tag t, Consumer<Tag> save) { return new Keep(t, save); }

    // ---- kept by the server ----
    private static final Map<String, Keep> stored = new ConcurrentHashMap<>();
    private static final Map<String, Keep> changed = new ConcurrentHashMap<>();
    private static void owner(Light.Pack p, String k) { if (k.startsWith("player/")) p.u8(1).id(UUID.fromString(k.substring(7))).str("paper"); else p.u8(0).str("paper/" + k); }
    static Keep stored(String k) {
        var s = stored.get(k); if (s != null) return s;
        var r = Light.ask(Light.GET, p -> owner(p, k)); byte[] d = r.maybe(r::bytes);
        var me = new Keep[1]; me[0] = new Keep(d == null ? null : Nbt.read(d), t -> changed.put(k, me[0]));
        var old = stored.putIfAbsent(k, me[0]); return old != null ? old : me[0];
    }
    static Keep of(UUID player) { return stored("player/" + player); }
    static void forget(UUID player) { flush(); stored.remove("player/" + player); }
    static void flush() {
        if (changed.isEmpty()) return;
        for (var k : List.copyOf(changed.keySet())) { var c = changed.remove(k); byte[] d; synchronized (c) { d = c.t.isEmpty() ? null : Nbt.write(c.t); } Light.ask(Light.SET, p -> { owner(p, k); p.maybe(d, Light.Pack::bytes); }); }
        if (stored.size() > 20000) stored.keySet().removeIf(k -> k.startsWith("block/") || k.startsWith("chunk/"));
    }

    // ---- as plugins see it ----
    private static Object tag(Object v, PersistentDataType type) {
        if (v instanceof PersistentDataContainer[] a) { var l = new ArrayList<>(); for (var x : a) l.add(((Kept) x).keep().t.copy()); return l; }
        if (v instanceof Kept k) return k.keep().t.copy();
        if (v instanceof List<?> l) { var n = new ArrayList<>(); for (var x : l) n.add(tag(x, null)); return n; }
        return v;
    }
    private static Object plain(Object v, PersistentDataType type) {
        Class<?> c = type.getPrimitiveType();
        if (type instanceof ListPersistentDataType l) { if (!(v instanceof List<?> a)) { if (v instanceof int[] || v instanceof long[]) return Nbt.list(v); return null; } var n = new ArrayList<>(); for (var x : a) { var y = plain(x, l.elementType()); if (y == null) return null; n.add(y); } return n; }
        if (c == PersistentDataContainer.class) return v instanceof Tag x ? new Keep(x.copy(), null) : null;
        if (c == PersistentDataContainer[].class) return v instanceof List<?> l ? l.stream().filter(Tag.class::isInstance).map(x -> new Keep(((Tag) x).copy(), null)).toArray(PersistentDataContainer[]::new) : null;
        return c.isInstance(v) ? v : null;
    }
    void touched() { if (save != null) save.accept(t); }
    public synchronized void set(NamespacedKey k, PersistentDataType type, Object v) { t.put(k.toString(), tag(type.toPrimitive(Objects.requireNonNull(v, "Value cannot be null"), this), type)); touched(); }
    public synchronized void remove(NamespacedKey k) { if (t.remove(k.toString()) != null) touched(); }
    public synchronized Object get(NamespacedKey k, PersistentDataType type) { var v = t.get(k.toString()); if (v == null) return null; var p = plain(v, type); if (p == null) throw new IllegalArgumentException("The found tag instance cannot store " + type.getPrimitiveType().getSimpleName()); return type.fromPrimitive(p, this); }
    public Object getOrDefault(NamespacedKey k, PersistentDataType type, Object or) { var v = get(k, type); return v == null ? or : v; }
    public synchronized boolean has(NamespacedKey k, PersistentDataType type) { var v = t.get(k.toString()); return v != null && plain(v, type) != null; }
    public synchronized boolean has(NamespacedKey k) { return t.containsKey(k.toString()); }
    public PersistentDataType getPrimitiveStorageType(Key k) { return switch (t.get(k.asString())) { case null -> null; case Byte b -> PersistentDataType.BYTE; case Short b -> PersistentDataType.SHORT; case Integer b -> PersistentDataType.INTEGER; case Long b -> PersistentDataType.LONG; case Float b -> PersistentDataType.FLOAT; case Double b -> PersistentDataType.DOUBLE; case String b -> PersistentDataType.STRING; case byte[] b -> PersistentDataType.BYTE_ARRAY; case int[] b -> PersistentDataType.INTEGER_ARRAY; case long[] b -> PersistentDataType.LONG_ARRAY; default -> PersistentDataType.TAG_CONTAINER; }; }
    public synchronized Set<NamespacedKey> getKeys() { var s = new LinkedHashSet<NamespacedKey>(); for (var k : t.keySet()) { var n = NamespacedKey.fromString(k); if (n != null) s.add(n); } return s; }
    public synchronized boolean isEmpty() { return t.isEmpty(); }
    public int getSize() { return t.size(); }
    public void copyTo(PersistentDataContainer c, boolean over) { var o = ((Kept) c).keep(); synchronized (o) { t.copy().forEach((k, v) -> { if (over) o.t.put(k, v); else o.t.putIfAbsent(k, v); }); o.touched(); } }
    public PersistentDataAdapterContext getAdapterContext() { return this; }
    public PersistentDataContainer newPersistentDataContainer() { return new Keep(null, null); }
    public synchronized byte[] serializeToBytes() { return Nbt.write(t, true); }
    public synchronized void readFromBytes(byte[] d, boolean clear) { if (clear) t.clear(); t.putAll(Nbt.readFile(d)); touched(); }
    @Override public boolean equals(Object o) { return o instanceof Kept k && Nbt.same(t, k.keep().t); }
    @Override public int hashCode() { return t.keySet().hashCode(); }

    /** Notes of plugins that are gone when the server stops. */
    static final class Notes extends MetadataStoreBase<Object> {
        protected String disambiguate(Object o, String k) { return o + ":" + k; }
        void set(Object o, String k, MetadataValue v) { setMetadata(o, k, v); } List<MetadataValue> get(Object o, String k) { return getMetadata(o, k); } void remove(Object o, String k, org.bukkit.plugin.Plugin p) { removeMetadata(o, k, p); }
    }
    static final Notes notes = new Notes();
}

/** One of ours, or what stands for it where Paper's own class is asked for. */
interface Kept { Keep keep(); }
