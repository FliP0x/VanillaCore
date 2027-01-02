package light;

import java.lang.reflect.*;
import java.util.*;
import java.util.function.*;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.*;
import org.bukkit.*;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.inventory.*;

/** What items are made of, in Paper's newer words. Builders and values only keep what they were given, by name. */
@SuppressWarnings({"unchecked", "rawtypes"})
final class Parts {
    static final class Model extends Light.Body {
        final Tag t; Model(Tag t) { this.t = t; }
        public List getFloats() { return t.list("floats").stream().map(o -> ((Number) o).floatValue()).toList(); } public void setFloats(List<Float> l) { t.put("floats", new ArrayList<>(l)); } public List getFlags() { return t.list("flags").stream().map(o -> ((Number) o).intValue() != 0).toList(); } public void setFlags(List<Boolean> l) { t.put("flags", new ArrayList<>(l.stream().map(b -> (Object) (byte) (b ? 1 : 0)).toList())); }
        public List getStrings() { return List.copyOf((List) t.list("strings")); } public void setStrings(List<String> l) { t.put("strings", new ArrayList<>(l)); } public List getColors() { return Things.colours(t.list("colors")); } public void setColors(List<Color> l) { t.put("colors", new ArrayList<>(l.stream().map(Color::asRGB).toList())); } public Map serialize() { return new LinkedHashMap<>(t); }
    }

    static final class Rec extends Light.Body {
        final Map<String, Object> v = new LinkedHashMap<>(); final Class<?> of; final boolean building; Rec(Class<?> of, boolean b) { this.of = of; building = b; }
        /** What things are added to that come without a name. */
        private String main() { return switch (of.getSimpleName()) { case "ItemLore" -> "lines"; case "ItemEnchantments" -> "enchantments"; case "ItemAttributeModifiers" -> "modifiers"; case "ChargedProjectiles" -> "projectiles"; case "Fireworks" -> "effects"; case "BannerPatternLayers" -> "patterns"; case "SuspiciousStewEffects" -> "effects"; case "Consumable" -> "consumeEffects"; case "DeathProtection" -> "deathEffects"; default -> "contents"; }; }
        private static String low(String s) { return s.isEmpty() ? s : Character.toLowerCase(s.charAt(0)) + s.substring(1); }
        @Override Object other(Method m, Object[] a) {
            var n = m.getName(); int c = a == null ? 0 : a.length;
            if (!building) { if (c > 0) return Light.NONE; var x = v.get(n); if (x != null) return x instanceof List l ? Collections.unmodifiableList(l) : x; var r = m.getReturnType(); return r == Set.class ? Set.of() : Collection.class.isAssignableFrom(r) ? List.of() : r == Map.class ? Map.of() : r.isPrimitive() ? null : m.isDefault() ? Light.NONE : null; }
            if (n.equals("build")) { var r = new Rec(of, false); r.v.putAll(v); Codec.usual(of, r.v); return Light.as(of, r); }
            if (n.startsWith("add") && c > 0) {
                var k = low(n.substring(3)); if (k.isEmpty() || k.equals("all")) k = main(); if (!k.endsWith("s")) k += "s"; if (k.equals("effects") || k.equals("lines") || k.equals("patterns")) k = main();
                if (c == 2 && a[0] instanceof Enchantment) ((Map) v.computeIfAbsent(k, x -> new LinkedHashMap<>())).put(a[0], a[1]); else if (a[0] instanceof Map x) ((Map) v.computeIfAbsent(k, y -> new LinkedHashMap<>())).putAll(x);
                else { var l = (Collection) v.computeIfAbsent(k, x -> k(m) ? new LinkedHashSet<>() : new ArrayList<>()); if (c > 1) l.add(List.of(a)); else if (a[0] instanceof Collection x) x.forEach(o -> l.add(plain(o))); else if (a[0] instanceof Object[] x) for (var o : x) l.add(plain(o)); else l.add(plain(a[0])); } return self;
            }
            if (c == 1) { if (n.equals("effects") && of.getSimpleName().equals("Consumable")) n = "consumeEffects"; v.put(n, a[0] instanceof List<?> l ? new ArrayList<>(l.stream().map(Rec::plain).toList()) : plain(a[0])); return self; } return Light.NONE;
        }
        private static boolean k(Method m) { return m.getName().contains("Hidden"); } private static Object plain(Object o) { return o instanceof ComponentLike c ? c.asComponent() : o; }
    }
    /** Answers whatever Paper asks for a builder or a simple value. */
    static final class Makes {
        Object any(Class<?> back, String name, Object[] a) {
            if (back.getSimpleName().equals("Builder")) { var of = back.getDeclaringClass(); var r = new Rec(of, true); if (a != null && a.length > 0) r.v.put(switch (name) { case "equippable" -> "slot"; case "useCooldown" -> "seconds"; case "writtenBookContent" -> "title"; case "itemArmorTrim" -> "armorTrim"; case "jukeboxPlayable" -> "jukeboxSong"; case "seededContainerLoot" -> "lootTable"; default -> "value"; }, a[0]); if (name.equals("writtenBookContent")) r.v.put("author", a[1]); return Light.as(back, r); }
            if (name.equals("kineticWeaponCondition")) return rec(back, "maxDurationTicks", a[0], "minSpeed", a[1], "minRelativeSpeed", a[2]);
            var r = new Rec(back, false); var getters = Arrays.stream(back.getMethods()).filter(m -> m.getParameterCount() == 0 && Modifier.isAbstract(m.getModifiers())).toList(); if (name.equals("resolvableProfile")) { var p = (com.destroystokyo.paper.profile.PlayerProfile) a[0]; r.v.put("uuid", p.getId()); r.v.put("name", p.getName()); r.v.put("properties", new ArrayList<>(p.getProperties())); }
            else for (var g : getters) for (var x : a == null ? new Object[0] : a) if (x != null && (g.getReturnType().isInstance(x) || Light.BOXED.get(g.getReturnType()) == x.getClass()) && !r.v.containsValue(x)) { r.v.putIfAbsent(g.getName(), x); break; }
            return Light.as(back, r);
        }
    }
    private static <T> T rec(Class<T> c, Object... kv) { var r = new Rec(c, false); for (int i = 0; i < kv.length; i += 2) if (kv[i + 1] != null) r.v.put((String) kv[i], kv[i + 1]); return Light.as(c, r); }
    static Map<Enchantment, Integer> enchants(Object o) { var m = new LinkedHashMap<Enchantment, Integer>(); if (o instanceof Tag t) t.forEach((k, v) -> { var e = Names.one(Enchantment.class, k); if (e != null) m.put(e, ((Number) v).intValue()); }); return m; }
    static BiFunction<Object, Boolean, Object> codec(String id) {
        return switch (id) {
            case "lore" -> (o, in) -> in ? new ArrayList<>(((io.papermc.paper.datacomponent.item.ItemLore) o).lines().stream().map(Nbt::text).toList()) : rec(io.papermc.paper.datacomponent.item.ItemLore.class, "lines", Nbt.list(o).stream().map(Nbt::text).toList(), "styledLines", Nbt.list(o).stream().map(Nbt::text).toList());
            case "enchantments", "stored_enchantments" -> (o, in) -> { if (!in) return rec(io.papermc.paper.datacomponent.item.ItemEnchantments.class, "enchantments", enchants(o)); var t = new Tag(); ((io.papermc.paper.datacomponent.item.ItemEnchantments) o).enchantments().forEach((e, n) -> t.put(Names.name(e), n)); return t; };
            case "custom_model_data" -> (o, in) -> { if (!in) { var m = new Model((Tag) o); return rec(io.papermc.paper.datacomponent.item.CustomModelData.class, "floats", m.getFloats(), "flags", m.getFlags(), "strings", m.getStrings(), "colors", m.getColors()); } var d = (io.papermc.paper.datacomponent.item.CustomModelData) o; var m = new Model(new Tag()); m.setFloats(d.floats()); m.setFlags(d.flags()); m.setStrings(d.strings()); m.setColors(d.colors()); return m.t; };
            case "dyed_color" -> (o, in) -> in ? (Object) ((io.papermc.paper.datacomponent.item.DyedItemColor) o).color().asRGB() : rec(io.papermc.paper.datacomponent.item.DyedItemColor.class, "color", Color.fromRGB((o instanceof Tag t ? t.num("rgb", 0) : ((Number) o).intValue()) & 0xffffff));
            case "profile" -> (o, in) -> { if (!in) { var p = Profiles.read(o); return rec(io.papermc.paper.datacomponent.item.ResolvableProfile.class, "uuid", p.getId(), "name", p.getName(), "properties", new ArrayList<>(p.getProperties()), "resolve", java.util.concurrent.CompletableFuture.completedFuture(p)); } var r = (io.papermc.paper.datacomponent.item.ResolvableProfile) o; var p = Profiles.make(r.uuid(), r.name()); p.setProperties(r.properties()); return Profiles.tag(p); };
            case "tooltip_display" -> (o, in) -> { if (!in) { var t = (Tag) o; var s = new LinkedHashSet<>(); t.list("hidden_components").forEach(k -> s.add(Names.one(io.papermc.paper.datacomponent.DataComponentType.class, (String) k))); return rec(io.papermc.paper.datacomponent.item.TooltipDisplay.class, "hideTooltip", t.on("hide_tooltip"), "hiddenComponents", s); } var d = (io.papermc.paper.datacomponent.item.TooltipDisplay) o; return new Tag().with("hide_tooltip", d.hideTooltip()).with("hidden_components", new ArrayList<>(d.hiddenComponents().stream().map(Names::name).toList())); };
            case "food" -> (o, in) -> { if (!in) { var t = (Tag) o; return rec(io.papermc.paper.datacomponent.item.FoodProperties.class, "nutrition", t.num("nutrition", 0), "saturation", (float) t.dec("saturation", 0), "canAlwaysEat", t.on("can_always_eat")); } var f = (io.papermc.paper.datacomponent.item.FoodProperties) o; return new Tag().with("nutrition", f.nutrition()).with("saturation", f.saturation()).with("can_always_eat", f.canAlwaysEat()); };
            case "container", "bundle_contents", "charged_projectiles" -> (o, in) -> { if (!in) return id.equals("container") ? rec(io.papermc.paper.datacomponent.item.ItemContainerContents.class, "contents", Nbt.list(o).stream().map(x -> Thing.read(((Tag) x).tag("item"))).toList()) : rec(id.startsWith("b") ? (Class) io.papermc.paper.datacomponent.item.BundleContents.class : io.papermc.paper.datacomponent.item.ChargedProjectiles.class, id.startsWith("b") ? "contents" : "projectiles", Nbt.list(o).stream().map(x -> Thing.read((Tag) x)).toList());
                var l = new ArrayList<>(); if (o instanceof io.papermc.paper.datacomponent.item.ItemContainerContents c) { int i = 0; for (var s : c.contents()) { if (!s.isEmpty()) l.add(new Tag().with("slot", i).with("item", Thing.of(s).tag())); i++; } } else for (var s : o instanceof io.papermc.paper.datacomponent.item.BundleContents b ? b.contents() : ((io.papermc.paper.datacomponent.item.ChargedProjectiles) o).projectiles()) l.add(Thing.of(s).tag()); return l; };
            case "use_cooldown" -> (o, in) -> { if (!in) { var t = (Tag) o; return rec(io.papermc.paper.datacomponent.item.UseCooldown.class, "seconds", (float) t.dec("seconds", 0), "cooldownGroup", t.str("cooldown_group") == null ? null : Key.key(t.str("cooldown_group"))); } var c = (io.papermc.paper.datacomponent.item.UseCooldown) o; return new Tag().with("seconds", c.seconds()).with("cooldown_group", c.cooldownGroup() == null ? null : c.cooldownGroup().asString()); };
            case "enchantable" -> (o, in) -> in ? (Object) new Tag().with("value", ((io.papermc.paper.datacomponent.item.Enchantable) o).value()) : rec(io.papermc.paper.datacomponent.item.Enchantable.class, "value", o instanceof Tag t ? t.num("value", 1) : ((Number) o).intValue());
            case "ominous_bottle_amplifier" -> (o, in) -> in ? (Object) ((io.papermc.paper.datacomponent.item.OminousBottleAmplifier) o).amplifier() : rec(io.papermc.paper.datacomponent.item.OminousBottleAmplifier.class, "amplifier", ((Number) o).intValue());
            case "map_id" -> (o, in) -> in ? (Object) ((io.papermc.paper.datacomponent.item.MapId) o).id() : rec(io.papermc.paper.datacomponent.item.MapId.class, "id", ((Number) o).intValue());
            default -> Codec.of(id);
        };
    }
}
