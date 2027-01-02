package light;

import io.papermc.paper.registry.*;
import io.papermc.paper.registry.set.*;
import io.papermc.paper.registry.tag.TagKey;
import java.lang.reflect.*;
import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.*;
import java.util.stream.Stream;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import org.bukkit.*;
import org.bukkit.block.BlockType;
import org.bukkit.block.data.BlockData;
import org.bukkit.inventory.*;
import org.bukkit.inventory.meta.ItemMeta;

/** What the server said about blocks, items and all other lists before anything else. */
final class Tables {
    /** Four things about each state: light and how much of it is swallowed, what holds for it, what a piston does, its colour on a map. */
    static byte[] states = {};
    static final int S_SOLID = 0, S_OCCLUDES = 1, S_BURNS = 2, S_CONDUCTS = 3, S_STIFLES = 4, S_TICKS = 5, S_TOOL = 6, S_COLLIDES = 7;
    static final int[] COLOURS = {0, 8368696, 16247203, 13092807, 16711680, 10526975, 10987431, 31744, 16777215, 10791096, 9923917, 7368816, 4210943, 9402184, 16776437, 14188339, 11685080, 6724056, 15066419, 8375321, 15892389, 5000268, 10066329, 5013401, 8339378, 3361970, 6704179, 6717235, 10040115, 1644825, 16445005, 6085589, 4882687, 55610, 8476209, 7340544, 13742497, 10441252, 9787244, 7367818, 12223780, 6780213, 10505550, 3746083, 8874850, 5725276, 8014168, 4996700, 4993571, 5001770, 9321518, 2430480, 12398641, 9715553, 6035741, 1474182, 3837580, 5647422, 1356933, 6579300, 14200723, 8365974};
    record Block(String name, Tag t, State first, LinkedHashMap<String, List<String>> props) {
        int state(State s, int what) { int i = id(s) * 4 + what; return i < states.length ? states[i] & 255 : 0; }
        boolean is(State s, int bit) { return (state(s, 1) >> bit & 1) != 0; } boolean is(int bit) { return is(first, bit); }
        boolean bit(int n) { return (t.num("bits", 0) >> n & 1) != 0; }
        int id(State s) { int i = 0; for (var e : props.entrySet()) i = i * e.getValue().size() + Math.max(0, e.getValue().indexOf(s.props.get(e.getKey()))); return t.num("first", 0) + i; }
    }
    static final int SOLID = 0, OCCLUDES = 1, BURNS = 2, FALLS = 3, COLLIDES = 4, ENTITY = 5, REPLACEABLE = 6, IGNITES = 7;
    static final Map<String, Block> blocks = new LinkedHashMap<>();
    static final Map<String, Tag> items = new LinkedHashMap<>();
    static final Map<String, List<String>> lists = new HashMap<>();
    static Tag rules, tags, server; static byte[] words;
    static void read(Light.Unpack r) {
        var b = new byte[r.b().remaining()]; r.b().get(b); var t = Nbt.read(b);
        for (var o : t.list("blocks")) {
            var c = (Tag) o; var props = new LinkedHashMap<String, List<String>>();
            for (var p : c.list("props")) { var kv = p.toString().split("=", 2); props.put(kv[0], List.of(kv[1].split(","))); }
            var s = State.read(c.str("name")); blocks.put(s.name, new Block(s.name, c, s, props));
        }
        for (var o : t.list("items")) items.put(((Tag) o).str("name"), (Tag) o);
        t.tag("lists").forEach((k, v) -> lists.put(k, Nbt.list(v).stream().map(x -> x.toString().replace("minecraft:", "")).toList()));
        lists.put("block", List.copyOf(blocks.keySet())); lists.put("item", List.copyOf(items.keySet()));
        states = t.get("states") instanceof byte[] x ? x : states; words = t.get("words") instanceof byte[] w ? w : new byte[0]; rules = t.open("rules"); for (var x : List.of("command_blocks_work", "command_block_output", "elytra_movement_check", "player_movement_check", "spectators_generate_chunks")) rules.putIfAbsent(x, (byte) 1); rules.putIfAbsent("max_command_sequence_length", 65536); rules.putIfAbsent("max_minecart_speed", 8); lists.put("game_rule", List.copyOf(rules.keySet())); tags = t.open("tags"); server = t.open("server");
    }
    static int number(String list, String name) { return lists.getOrDefault(list, List.of()).indexOf(name.replace("minecraft:", "")); }
    static List<String> tagged(String list, String tag) { return tags.open(list).list(tag.replace("minecraft:", "")).stream().map(Object::toString).toList(); }
    static String snake(String s) { return s.replaceAll("([a-z0-9])([A-Z])", "$1_$2").toLowerCase(Locale.ROOT); }
}

/** A block as `name[key=value]`. */
final class State {
    final String name; final TreeMap<String, String> props = new TreeMap<>(); /** What was written out, if it was read from a text. */ Set<String> said;
    State(String name) { this.name = name; }
    State copy() { var s = new State(name); s.props.putAll(props); s.said = said; return s; }
    /** The same, but what does not exist is a mistake. */
    static State strict(String t) {
        State s; try { s = read(t); } catch (RuntimeException e) { throw new IllegalArgumentException("Could not parse data: " + t, e); } var b = Tables.blocks.get(s.name); if (b == null) throw new IllegalArgumentException("Could not parse data: " + t + ": there is no such block");
        s.props.forEach((k, v) -> { var l = b.props().get(k); if (l == null || !l.contains(v)) throw new IllegalArgumentException("Could not parse data: " + t + ": " + k + " cannot be " + v); });
        s.said = new HashSet<>(); int i = t.indexOf('['); if (i >= 0) for (var p : t.substring(i + 1, t.lastIndexOf(']')).split(",")) if (!p.isBlank()) s.said.add(p.split("=", 2)[0].trim()); return s;
    }
    static State read(String t) {
        int i = t.indexOf('['); var s = new State((i < 0 ? t : t.substring(0, i)).replace("minecraft:", "").trim());
        var known = Tables.blocks.get(s.name); if (known != null) s.props.putAll(known.first().props);
        if (i >= 0) for (var p : t.substring(i + 1, t.indexOf(']')).split(",")) if (!p.isBlank()) { var kv = p.split("=", 2); s.props.put(kv[0].trim(), kv.length < 2 ? "" : kv[1].trim()); }
        return s;
    }
    public String toString() { if (props.isEmpty()) return name; var j = new StringJoiner(",", name + "[", "]"); props.forEach((k, v) -> j.add(k + "=" + v)); return j.toString(); }
    public boolean equals(Object o) { return o instanceof State s && s.name.equals(name) && s.props.equals(props); }
    public int hashCode() { return name.hashCode() * 31 + props.hashCode(); }
}

/** Sounds, enchantments and the like. Each is made when it is first asked for. */
@SuppressWarnings({"unchecked", "rawtypes", "deprecation", "removal"})
final class Names {
    static final Map<String, List_> all = new ConcurrentHashMap<>();
    static final Map<Class<?>, String> kinds = new HashMap<>();
    static final Map<String, Class<?>> classes = new HashMap<>();
    /** What the items and blocks of Paper are more exactly. */
    static final Map<String, Class<?>> metas = new HashMap<>(), datas = new HashMap<>();
    static {
        for (Field f : RegistryKey.class.getFields())
            if (f.getGenericType() instanceof ParameterizedType t) try {
                var a = t.getActualTypeArguments()[0]; var c = (Class<?>) (a instanceof ParameterizedType p ? p.getRawType() : a); var n = ((RegistryKey<?>) f.get(null)).key().value();
                kinds.put(c, n); classes.put(n, c);
            } catch (IllegalAccessException e) { throw new ExceptionInInitializerError(e); }
        typed(ItemType.class, metas); typed(BlockType.class, datas);
    }
    private static void typed(Class<?> c, Map<String, Class<?>> to) { for (Field f : c.getFields()) if (f.getGenericType() instanceof ParameterizedType t) to.put(f.getName().toLowerCase(Locale.ROOT), (Class<?>) t.getActualTypeArguments()[0]); }
    static List_ of(String n) { return all.computeIfAbsent(n, k -> new List_(k, classes.getOrDefault(k, Keyed.class))); }
    static Registry registry(Class<?> c) { var n = kinds.get(c); if (n == null) for (var e : kinds.entrySet()) if (e.getKey().isAssignableFrom(c)) n = e.getValue(); if (n == null) throw Light.missing("a list of " + c.getName()); return of(n).reg(); }
    static <T> T one(Class<T> c, String name) { return name == null ? null : (T) of(kinds.get(c)).one(Key.key(name)); }
    static String name(Object o) { return o instanceof Keyed k ? k.getKey().toString() : o instanceof net.kyori.adventure.key.Keyed k ? k.key().asString() : String.valueOf(o); }
    static String bare(Object o) { return name(o).replace("minecraft:", ""); }

    static final class List_ extends Light.Body {
        final String name; final Class<?> what; final Map<Key, Object> made = new ConcurrentHashMap<>(); final List<String> known; boolean full;
        List_(String name, Class<?> what) { this.name = name; this.what = what; known = Tables.lists.getOrDefault(name, Tables.lists.get("worldgen/" + name)); }
        synchronized Registry reg() { if (Light.deep != null) { var r = Light.deep.list(name); if (r != null) return r; } return self == null ? Light.as(Registry.class, this) : (Registry) self; }
        Object same() { return name; }
        Object one(Key k) {
            if (Light.deep != null) { var r = Light.deep.list(name); if (r != null) return r.get(k); }
            var o = made.get(k); if (o != null) return o;
            // One class may need another one of the same list while it is made.
            if (known != null && !known.contains(k.namespace().equals("minecraft") ? k.value() : k.asString()) && !what.isEnum()) return null;
            if (what.isEnum()) o = Stream.of(what.getEnumConstants()).filter(e -> { try { return ((Keyed) e).getKey().asString().equals(k.asString()); } catch (RuntimeException x) { return false; } }).findFirst().orElse(null);
            else o = make(k);
            if (o == null) return null;
            var old = made.putIfAbsent(k, o); return old != null ? old : o;
        }
        private Object make(Key k) {
            return switch (name) {
                case "enchantment" -> new Kinds.Enchant(k); case "mob_effect" -> new Kinds.Effect(k); case "game_rule" -> new Kinds.Rule(k); case "game_event" -> new Kinds.Happening(k);
                case "worldgen/structure" -> new Kinds.Building(k); case "worldgen/structure_type" -> new Kinds.BuildingKind(k); case "instrument" -> new Kinds.Horn(k);
                case "item" -> Light.as((Class) (metas.containsKey(k.value()) ? ItemType.Typed.class : ItemType.class), new Kinds.OfItem(k)); case "block" -> Light.as((Class) (datas.containsKey(k.value()) ? BlockType.Typed.class : BlockType.class), new Kinds.OfBlock(k));
                case "attribute" -> Light.as(what, new Kinds.Attr(k)); case "map_decoration_type" -> Light.as(what, new Kinds.Mark(k));
                case "menu" -> Light.as(MenuType.Typed.class, new Kinds.OfMenu(k)); case "data_component_type" -> Light.as((Class) (Kinds.plain(k.value()) ? io.papermc.paper.datacomponent.DataComponentType.NonValued.class : io.papermc.paper.datacomponent.DataComponentType.Valued.class), new Named(k));
                case "damage_type", "jukebox_song", "painting_variant", "sound_event" -> Light.as(what, new Kinds.Listed(k, name));
                default -> what.isInterface() ? Light.as(what, new Named(k)) : null;
            };
        }
        List<Object> everything() { if (!full) { if (what.isEnum()) for (var e : what.getEnumConstants()) try { made.putIfAbsent(((Keyed) e).getKey(), e); } catch (RuntimeException x) { } else if (known != null) known.forEach(n -> one(Key.key(n))); full = true; } return known == null ? List.copyOf(made.values()) : known.stream().map(n -> one(Key.key(n))).filter(Objects::nonNull).toList(); }
        public Object get(NamespacedKey k) { return one(k); }
        public Object get(Key k) { return one(k); }
        public Object get(TypedKey k) { return one(k.key()); }
        public Object getOrThrow(NamespacedKey k) { return getOrThrow((Key) k); }
        public Object getOrThrow(Key k) { var o = one(k); if (o == null) throw new NoSuchElementException("there is no " + name + " " + k); return o; }
        public Object getOrThrow(TypedKey k) { return getOrThrow(k.key()); }
        public NamespacedKey getKey(Object v) { return v instanceof Keyed k ? k.getKey() : null; }
        public NamespacedKey getKeyOrThrow(Object v) { return getKey(v); }
        public Object match(String s) { return one(Key.key(s.toLowerCase(Locale.ROOT).replace(' ', '_').replaceAll("[^a-z0-9/._:-]", ""))); }
        public Iterator iterator() { return everything().iterator(); }
        public Stream stream() { return everything().stream(); }
        public Stream keyStream() { return everything().stream().map(o -> ((Keyed) o).getKey()); }
        public int size() { return everything().size(); }
        public boolean hasTag(TagKey k) { return Tables.tags.open(name).containsKey(k.key().value()); }
        public Object getTag(TagKey k) { return set(name, Tables.tagged(name, k.key().value()), k); }
        public Collection getTagValues(TagKey k) { return Tables.tagged(name, k.key().value()).stream().map(n -> one(Key.key(n))).toList(); }
        public Collection getTags() { return Tables.tags.open(name).keySet().stream().map(n -> getTag(TagKey.create(RegistryKey(name), Key.key(n)))).toList(); }
        public String toString() { return "Registry of " + name; }
    }
    static RegistryKey RegistryKey(String n) { for (Field f : RegistryKey.class.getFields()) try { if (f.get(null) instanceof RegistryKey k && k.key().value().equals(n)) return k; } catch (IllegalAccessException e) { } throw Light.missing("the list " + n); }

    /** Some of a list, like all swords. */
    static RegistryKeySet set(String list, Collection<String> names, TagKey tag) { return tag != null ? Light.as(io.papermc.paper.registry.tag.Tag.class, new Some(list, List.copyOf(names), tag)) : Light.as(RegistryKeySet.class, new Some(list, List.copyOf(names), null)); }
    static final class Some extends Light.Body {
        final String list; final List<String> names; final TagKey tag;
        Some(String l, List<String> n, TagKey t) { list = l; names = n; tag = t; }
        public TagKey tagKey() { return tag; }
        public RegistryKey registryKey() { return RegistryKey(list); }
        public Collection values() { return names.stream().map(n -> TypedKey.create(registryKey(), Key.key(n))).toList(); }
        public Collection resolve(Registry r) { return names.stream().map(n -> of(list).one(Key.key(n))).toList(); }
        public boolean contains(TypedKey k) { return names.contains(bare(k.key())); }
        public Iterator iterator() { return values().iterator(); }
        public int size() { return names.size(); }
        public boolean isEmpty() { return names.isEmpty(); }
    }
    static final class OldTag extends Light.Body {
        final NamespacedKey key; final Set values;
        OldTag(NamespacedKey k, Set v) { key = k; values = v; }
        public NamespacedKey getKey() { return key; }
        public boolean isTagged(Object o) { return values.contains(o); }
        public Set getValues() { return values; }
    }
    static org.bukkit.Tag tag(String list, NamespacedKey k, Class<?> c) {
        var l = switch (list) { case "blocks" -> "block"; case "items" -> "item"; case "entity_types" -> "entity_type"; case "fluids" -> "fluid"; case "game_events" -> "game_event"; default -> list; };
        if (!Tables.tags.open(l).containsKey(k.getKey())) return null;
        var v = new LinkedHashSet<>(); for (var n : Tables.tagged(l, k.getKey())) { Object o = c == Material.class ? Material.matchMaterial(n) : of(l).one(Key.key(n)); if (o != null) v.add(o); }
        return Light.as(org.bukkit.Tag.class, new OldTag(k, v));
    }

    static class Named extends Light.Body {
        final Key key; Named(Key k) { key = k; }
        Object same() { return key; }
        public NamespacedKey getKey() { return new NamespacedKey(key.namespace(), key.value()); }
        public Key key() { return key; }
        public NamespacedKey getKeyOrThrow() { return getKey(); }
        public NamespacedKey getKeyOrNull() { return getKey(); }
        public NamespacedKey getRegistryKeyOrThrow() { return getKey(); }
        private String list() { for (var c = self.getClass(); c != null; c = null) for (var e : Names.kinds.entrySet()) if (e.getKey().isInstance(self)) return e.getValue(); return ""; }
        public boolean is(Key k) { return key.asString().equals(k.asString()); } public boolean is(TypedKey k) { return is(k.key()); } public boolean is(TagKey k) { return Tables.tagged(list(), k.key().value()).contains(key.value()); } public boolean isPersistent() { return !Set.of("creative_slot_lock", "map_post_processing", "additional_trade_cost").contains(key.value()); }
        public boolean isRegistered() { return true; }
        public String name() { return key.value().toUpperCase(Locale.ROOT).replace('.', '_'); }
        public int ordinal() { return key.hashCode() & 0x7fffffff; }
        public int compareTo(Object o) { return name().compareTo(((org.bukkit.util.OldEnum) o).name()); }
        public String getIdentifier() { return key.value(); }
        public String translationKey() { return key.namespace() + "." + key.value(); }
        public String getTranslationKey() { return translationKey(); }
        public Component description() { return Component.translatable(translationKey()); }
        public String toString() { return key.asString(); }
    }
}
