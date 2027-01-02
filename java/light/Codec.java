package light;

import io.papermc.paper.datacomponent.item.*;
import io.papermc.paper.datacomponent.item.consumable.ConsumeEffect;
import io.papermc.paper.registry.set.RegistryKeySet;
import java.lang.reflect.*;
import java.util.*;
import java.util.function.BiFunction;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.util.TriState;
import org.bukkit.*;
import org.bukkit.attribute.*;
import org.bukkit.block.banner.*;
import org.bukkit.inventory.*;
import org.bukkit.inventory.meta.trim.*;
import org.bukkit.potion.*;

/** Turns what items are made of into Paper's values and back. The names and types of a value's getters say how, so nothing is written out for each kind. */
@SuppressWarnings({"unchecked", "rawtypes", "deprecation", "removal"})
final class Codec {
    private static final Map<String, Type> TYPES = new HashMap<>();
    static { for (var f : io.papermc.paper.datacomponent.DataComponentTypes.class.getFields()) if (f.getGenericType() instanceof ParameterizedType p) TYPES.put(f.getName().toLowerCase(Locale.ROOT), p.getActualTypeArguments()[0]); }
    static BiFunction<Object, Boolean, Object> of(String id) { var t = TYPES.get(id); if (t == null) throw Light.missing("the item component " + id); return (o, in) -> in ? write(t, o) : read(t, o); }

    /** Where Mojang's name isn't the getter's. */
    private static final Map<String, String> NAMES = Map.of("Equippable.shearSound", "shearing_sound", "Consumable.consumeEffects", "on_consume_effects", "BlocksAttacks.disableSound", "disabled_sound", "Repairable.types", "items", "Fireworks.effects", "explosions", "SignText.lines", "messages", "RemoveStatusEffects.removeEffects", "effects");
    /** What holds nothing but one value, and is written as just that. */
    private static final Map<Class<?>, String> BARE = Map.of(UseRemainder.class, "transformInto", SulfurCubeContent.class, "absorbedItem", BannerPatternLayers.class, "patterns", SuspiciousStewEffects.class, "effects", JukeboxPlayable.class, "jukeboxSong", ItemArmorTrim.class, "armorTrim", MapDecorations.class, "decorations", ItemAttributeModifiers.class, "modifiers");
    /** What Mojang takes when nothing is said. */
    private static final Map<String, Map<String, Object>> USUAL = Map.ofEntries(
        Map.entry("Equippable", Map.of("equipSound", "item.armor.equip_generic", "shearSound", "item.shears.snip", "dispensable", true, "swappable", true, "damageOnHurt", true)),
        Map.entry("Consumable", Map.of("consumeSeconds", 1.6f, "animation", io.papermc.paper.datacomponent.item.consumable.ItemUseAnimation.EAT, "sound", "entity.generic.eat", "hasConsumeParticles", true)),
        Map.entry("Tool", Map.of("defaultMiningSpeed", 1f, "damagePerBlock", 1, "canDestroyBlocksInCreative", true)), Map.entry("Weapon", Map.of("itemDamagePerAttack", 1)), Map.entry("UseEffects", Map.of("interactVibrations", true, "speedMultiplier", 0.2f)),
        Map.entry("BlocksAttacks", Map.of("disableCooldownScale", 1f)), Map.entry("DamageReduction", Map.of("horizontalBlockingAngle", 90f)), Map.entry("KineticWeapon", Map.of("contactCooldownTicks", 10, "damageMultiplier", 1f)), Map.entry("PiercingWeapon", Map.of("dealsKnockback", true)),
        Map.entry("AttackRange", Map.of("maxReach", 3f, "maxCreativeReach", 5f, "hitboxMargin", 0.3f, "mobFactor", 1f)), Map.entry("SwingAnimation", Map.of("type", SwingAnimation.Animation.WHACK, "duration", 6)), Map.entry("LodestoneTracker", Map.of("tracked", true)), Map.entry("SignText", Map.of("color", DyeColor.BLACK)), Map.entry("TeleportRandomly", Map.of("diameter", 16f)), Map.entry("ApplyStatusEffects", Map.of("probability", 1f)));
    static void usual(Class<?> c, Map<String, Object> v) { USUAL.getOrDefault(c.getSimpleName(), Map.of()).forEach((k, x) -> { if (v.get(k) == null) v.put(k, x instanceof String s ? Names.one(Sound.class, s) : x); }); }

    private static String snake(Class<?> c, String n) { var s = NAMES.get(c.getSimpleName() + "." + n); return s != null ? s : n.replaceAll("([A-Z])", "_$1").toLowerCase(Locale.ROOT); }
    private static List<Method> getters(Class<?> c) { return Arrays.stream(c.getMethods()).filter(m -> m.getParameterCount() == 0 && Modifier.isAbstract(m.getModifiers()) && !Set.of("allEffects", "computeEffectiveColor", "toBuilder").contains(m.getName())).toList(); }
    private static Class<?> raw(Type t) { return t instanceof Class<?> c ? c : t instanceof ParameterizedType p ? (Class<?>) p.getRawType() : t instanceof WildcardType w ? raw(w.getUpperBounds()[0]) : Object.class; }
    private static Type arg(Type t, int i) { return t instanceof ParameterizedType p ? p.getActualTypeArguments()[i] : Object.class; }
    private static boolean made(Class<?> c) { return c.isInterface() && c.getName().startsWith("io.papermc.paper.datacomponent."); }
    private static Class<?> effect(String s) { return switch (s) { case "apply_effects" -> ConsumeEffect.ApplyStatusEffects.class; case "remove_effects" -> ConsumeEffect.RemoveStatusEffects.class; case "clear_all_effects" -> ConsumeEffect.ClearAllStatusEffects.class; case "play_sound" -> ConsumeEffect.PlaySound.class; default -> ConsumeEffect.TeleportRandomly.class; }; }

    static Object read(Type t, Object o) {
        if (o == null) return null; var c = raw(t); if (c == Object.class) return o;
        if (o instanceof Number n) { if (c == int.class || c == Integer.class) return n.intValue(); if (c == long.class) return n.longValue(); if (c == float.class || c == Float.class) return n.floatValue(); if (c == double.class) return n.doubleValue(); if (c == boolean.class || c == Boolean.class) return n.intValue() != 0; if (c == TriState.class) return TriState.byBoolean(n.intValue() != 0); if (c == Color.class) return Color.fromRGB(n.intValue() & 0xffffff); }
        if (o instanceof Boolean b) return c == TriState.class ? TriState.byBoolean(b) : b;
        if (c == String.class) return o.toString(); if (c == Key.class) return Key.key(o.toString()); if (c == Component.class) return Nbt.text(o);
        if (c == ItemStack.class) return Thing.read((Tag) o); if (c == ItemType.class && o instanceof Tag x) return Names.one(ItemType.class, x.str("id")); if (c == FireworkEffect.class) return Things.star(o); if (c == PotionEffect.class) return Things.effect(o);
        if (c == ArmorTrim.class) return new ArmorTrim(Names.one(TrimMaterial.class, ((Tag) o).str("material")), Names.one(TrimPattern.class, ((Tag) o).str("pattern")));
        if (c == Pattern.class) return new Pattern((DyeColor) read(DyeColor.class, ((Tag) o).get("color")), Names.one(PatternType.class, ((Tag) o).str("pattern")));
        if (c == io.papermc.paper.potion.SuspiciousEffectEntry.class) return io.papermc.paper.potion.SuspiciousEffectEntry.create(Names.one(PotionEffectType.class, ((Tag) o).str("id")), ((Tag) o).num("duration", 160));
        if (c == io.papermc.paper.text.Filtered.class) { var x = o instanceof Tag y && y.get("raw") != null ? y : new Tag().with("raw", o); return io.papermc.paper.text.Filtered.of(read(arg(t, 0), x.get("raw")), read(arg(t, 0), x.get("filtered"))); }
        if (c == RegistryKeySet.class) { var list = Names.kinds.get(raw(arg(t, 0))); return o instanceof String s ? s.startsWith("#") ? Names.set(list, Tables.tagged(list, s.substring(1)), io.papermc.paper.registry.tag.TagKey.create(Names.RegistryKey(list), Key.key(s.substring(1)))) : Names.set(list, List.of(s.replace("minecraft:", "")), null) : Names.set(list, Nbt.list(o).stream().map(x -> x.toString().replace("minecraft:", "")).toList(), null); }
        if (c == List.class || c == Collection.class) return Collections.unmodifiableList(new ArrayList<>(Nbt.list(o).stream().map(x -> read(arg(t, 0), x)).toList())); if (c == Map.class) { var m = new LinkedHashMap<Object, Object>(); ((Tag) o).forEach((k, v) -> m.put(k, read(arg(t, 1), v))); return m; }
        if (c == ItemAttributeModifiers.Entry.class) { var x = (Tag) o; var slot = EquipmentSlotGroup.getByName(x.str("slot") == null ? "any" : x.str("slot")); var r = value(c, Map.of("attribute", Names.one(Attribute.class, x.str("type")), "modifier", new AttributeModifier(NamespacedKey.fromString(x.str("id")), x.dec("amount", 0), operation(x.str("operation")), slot))); return r; }
        if (Names.kinds.containsKey(c)) return o instanceof String s ? Names.one(c, s) : Names.one(c, ((Tag) o).str("sound_id")); if (c.isEnum()) { for (var e : c.getEnumConstants()) if (((Enum) e).name().equalsIgnoreCase(o.toString().replace("minecraft:", ""))) return e; return null; }
        if (c == ConsumeEffect.class) return read(effect(((Tag) o).str("type").replace("minecraft:", "")), o);
        if (made(c)) {
            if (BARE.containsKey(c)) { var g = getters(c).stream().filter(m -> m.getName().equals(BARE.get(c))).findFirst().orElseThrow(); return value(c, Map.of(g.getName(), read(g.getGenericReturnType(), o))); }
            if (c == LodestoneTracker.class) { var at = ((Tag) o).tag("target"); var m = new HashMap<String, Object>(Map.of("tracked", ((Tag) o).num("tracked", 1) != 0)); if (at != null) { var p = at.nums("pos"); m.put("location", new Location(Worlds.of(at.str("dimension").replace("minecraft:", "")), p[0], p[1], p[2])); } return value(c, m); }
            if (!(o instanceof Tag x)) { var g = getters(c); return g.size() == 1 ? value(c, Map.of(g.getFirst().getName(), read(g.getFirst().getGenericReturnType(), o))) : null; }
            var m = new LinkedHashMap<String, Object>(); for (var g : getters(c)) { var v = read(g.getGenericReturnType(), x.get(snake(c, g.getName()))); if (v != null) m.put(g.getName(), v); else if (g.getReturnType() == TriState.class) m.put(g.getName(), TriState.NOT_SET); } return value(c, m);
        }
        throw Light.missing("reading a " + c.getSimpleName() + " of an item");
    }
    private static AttributeModifier.Operation operation(String s) { return switch (String.valueOf(s)) { case "add_multiplied_base" -> AttributeModifier.Operation.ADD_SCALAR; case "add_multiplied_total" -> AttributeModifier.Operation.MULTIPLY_SCALAR_1; default -> AttributeModifier.Operation.ADD_NUMBER; }; }
    private static Object value(Class<?> c, Map<String, Object> v) { var r = new Parts.Rec(c, false); r.v.putAll(v); usual(c, r.v); return Light.as((Class) c, r); }

    /** The older way to say the same, each a view of one part that changes with it. */
    static final class Old extends Light.Body {
        final Class<?> c; final Tag t; Old(Class<?> c, Tag t) { this.c = c; this.t = t; } Object same() { return t.toString(); } public Map serialize() { return new LinkedHashMap<>(t); }
        private static final Map<String, String> AS = Map.of("model", "asset_id", "cooldown_seconds", "seconds", "damage_on_hurt", "damage_on_hurt", "song", "song", "song_key", "song");
        private static String key(String n) { var s = n.replaceAll("^(get|is|set)(?=[A-Z])", ""); if (s.startsWith("Can")) s = "c" + s.substring(1); s = snake(Object.class, Character.toLowerCase(s.charAt(0)) + s.substring(1)); return AS.getOrDefault(s, s); }
        @Override Object other(Method m, Object[] a) {
            var n = m.getName(); int k = a == null ? 0 : a.length; var r = m.getReturnType();
            if (n.equals("addRule")) { var rule = new Tag().with("blocks", names(a[0])).with("speed", a[1]).with("correct_for_drops", a[2]); var l = new ArrayList<>(t.list("rules")); l.add(rule); t.put("rules", l); return Light.as(org.bukkit.inventory.meta.components.ToolComponent.ToolRule.class, new Old(org.bukkit.inventory.meta.components.ToolComponent.ToolRule.class, rule)); }
            if (n.equals("removeRule")) { var l = new ArrayList<>(t.list("rules")); boolean b = l.remove(Light.body(a[0], Old.class).t); t.put("rules", l); return b; }
            if (n.equals("setRules")) { t.put("rules", new ArrayList<Object>(((List<?>) a[0]).stream().map(x -> Light.body(x, Old.class).t).toList())); return null; }
            if (n.equals("getRules")) return t.list("rules").stream().map(x -> Light.as(org.bukkit.inventory.meta.components.ToolComponent.ToolRule.class, new Old(org.bukkit.inventory.meta.components.ToolComponent.ToolRule.class, (Tag) x))).toList();
            if (n.startsWith("set") && k == 1) { t.with(key(n), a[0] == null ? null : a[0] instanceof Collection || a[0] instanceof org.bukkit.Tag || a[0] instanceof Material || a[0] instanceof org.bukkit.entity.EntityType ? names(a[0]) : write(Object.class, a[0])); return null; }
            if (k > 0 || m.isDefault()) return Light.NONE; var v = t.get(key(n));
            if (r == Collection.class) { boolean blocks = n.equals("getBlocks"); if (v == null) return blocks ? List.of() : null; var list = blocks ? "block" : "entity_type"; var l = v instanceof String s ? s.startsWith("#") ? Tables.tagged(list, s.substring(1)) : List.of(s) : Nbt.list(v).stream().map(Object::toString).toList(); return l.stream().map(x -> blocks ? (Object) Material.matchMaterial(x) : Beings.type(x)).toList(); }
            if (v == null) return switch (key(n)) { case "default_mining_speed" -> 1f; case "damage_per_block" -> 1; case "dispensable", "swappable", "damage_on_hurt" -> true; case "equip_sound" -> Names.one(Sound.class, "item.armor.equip_generic"); case "shearing_sound" -> Names.one(Sound.class, "item.shears.snip"); default -> r == float.class ? (Object) 0f : r == int.class ? (Object) 0 : r == boolean.class ? (Object) false : r == EquipmentSlot.class ? EquipmentSlot.HAND : null; };
            return r == NamespacedKey.class ? NamespacedKey.fromString(v.toString()) : r == EquipmentSlot.class ? Things.slot(v.toString()) : read(r, v);
        }
        private static Object names(Object o) { if (o instanceof org.bukkit.Tag g) return "#" + g.getKey(); if (o instanceof Collection<?> l) return new ArrayList<Object>(l.stream().map(Names::name).toList()); return Names.name(o); }
    }
    static <T> T old(Class<T> c, Object t) { return Light.as(c, new Old(c, t instanceof Tag x ? x.copy() : t == null ? new Tag() : new Tag().with("song", t))); }

    static Object write(Type t, Object o) {
        if (o == null || o == TriState.NOT_SET) return null; if (o instanceof TriState s) return s == TriState.TRUE; if (o instanceof Number || o instanceof Boolean || o instanceof String) return o;
        if (o instanceof RegistryKeySet s) { if (s instanceof io.papermc.paper.registry.tag.Tag g) return "#" + g.tagKey().key().asString(); var l = new ArrayList<Object>(); s.values().forEach(k -> l.add(((io.papermc.paper.registry.TypedKey) k).key().asString())); return l; }
        if (o instanceof ItemStack s) return Thing.of(s).tag(); if (o instanceof ItemType i) return new Tag().with("id", Names.name(i)).with("count", 1); if (o instanceof Component x) return Nbt.text(x); if (o instanceof Color x) return x.asRGB(); if (o instanceof FireworkEffect x) return Things.star(x); if (o instanceof PotionEffect x) return Things.effect(x);
        if (o instanceof ArmorTrim x) return new Tag().with("material", Names.name(x.getMaterial())).with("pattern", Names.name(x.getPattern())); if (o instanceof Pattern x) return new Tag().with("pattern", Names.name(x.getPattern())).with("color", x.getColor().name().toLowerCase(Locale.ROOT));
        if (o instanceof io.papermc.paper.potion.SuspiciousEffectEntry x) return new Tag().with("id", Names.name(x.effect())).with("duration", x.duration()); if (o instanceof io.papermc.paper.text.Filtered f) return new Tag().with("raw", write(Object.class, f.raw())).with("filtered", write(Object.class, f.filtered()));
        if (o instanceof ItemAttributeModifiers.Entry e) { var m = e.modifier(); return new Tag().with("type", Names.name(e.attribute())).with("id", m.getKey().toString()).with("amount", m.getAmount()).with("operation", switch (m.getOperation()) { case ADD_NUMBER -> "add_value"; case ADD_SCALAR -> "add_multiplied_base"; case MULTIPLY_SCALAR_1 -> "add_multiplied_total"; }).with("slot", Things.group(m.getSlotGroup())); }
        if (o instanceof Collection<?> l) return new ArrayList<>(l.stream().map(x -> write(arg(t, 0), x)).toList()); if (o instanceof Map<?, ?> m) { var r = new Tag(); m.forEach((k, v) -> r.put(k.toString(), write(Object.class, v))); return r; }
        if (o instanceof LodestoneTracker l) return new Tag().with("tracked", l.tracked()).with("target", l.location() == null ? null : new Tag().with("dimension", "minecraft:" + Worlds.ours(l.location().getWorld())).with("pos", new int[]{l.location().getBlockX(), l.location().getBlockY(), l.location().getBlockZ()}));
        if (Light.body(o, Parts.Rec.class) instanceof Parts.Rec r) {
            if (BARE.containsKey(r.of)) return write(Object.class, r.v.get(BARE.get(r.of))); var out = new Tag(); for (var g : getters(r.of)) { var v = write(g.getGenericReturnType(), r.v.get(g.getName())); if (v != null) out.put(snake(r.of, g.getName()), v); }
            if (o instanceof ConsumeEffect) out.put("type", "minecraft:" + switch (r.of.getSimpleName()) { case "ApplyStatusEffects" -> "apply_effects"; case "RemoveStatusEffects" -> "remove_effects"; case "ClearAllStatusEffects" -> "clear_all_effects"; case "PlaySound" -> "play_sound"; default -> "teleport_randomly"; }); return out;
        }
        if (o instanceof Enum e && !(o instanceof Keyed)) return e.name().toLowerCase(Locale.ROOT); if (o instanceof Key k) return k.asString(); if (o instanceof Keyed || o instanceof net.kyori.adventure.key.Keyed) return Names.name(o);
        throw Light.missing("writing a " + o.getClass().getSimpleName() + " into an item");
    }
}
