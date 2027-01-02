package light;

import com.destroystokyo.paper.profile.*;
import com.google.common.collect.*;
import io.papermc.paper.datacomponent.*;
import java.util.*;
import java.util.function.*;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.*;
import org.bukkit.*;
import org.bukkit.attribute.*;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.inventory.*;
import org.bukkit.inventory.meta.*;
import org.bukkit.potion.*;

/** Items. What is special about one are its components, as Mojang writes them. */
@SuppressWarnings({"unchecked", "rawtypes", "deprecation", "removal"})
final class Thing extends ItemStack {
    Material type; int amount; Tag parts;
    /** Where it lies. What changes about it then changes there too. */
    Bags.Bag home; int slot;
    static final java.lang.reflect.Field inner;
    static { try { inner = ItemStack.class.getDeclaredField("craftDelegate"); inner.setAccessible(true); } catch (NoSuchFieldException e) { throw new Error(e); } }

    Thing(Material m, int n, Tag parts) { type = m; amount = n; this.parts = parts; }
    static Thing of(ItemStack s) { if (s == null || s instanceof Thing) return (Thing) s; try { var i = inner.get(s); return i instanceof Thing t ? t : Light.deep != null ? Light.deep.ours(s) : (Thing) i; } catch (IllegalAccessException e) { throw new IllegalStateException(e); } }
    static Thing read(byte[] d) { return read(Nbt.readFile(d)); }
    static Thing read(Tag t) {
        if (t == null || t.str("id") == null) return new Thing(Material.AIR, 0, new Tag());
        var m = Material.matchMaterial(t.str("id")); var c = new Tag();
        if (t.tag("components") != null) t.tag("components").forEach((k, v) -> c.put(k.contains(":") ? k : "minecraft:" + k, v));
        return new Thing(m == null ? Material.STONE : m, t.num("count", 1), c);
    }
    Tag tag() { var t = new Tag().with("id", "minecraft:" + name()).with("count", amount); return parts.isEmpty() ? t : t.with("components", parts); }
    byte[] data() { return Nbt.write(tag(), true); }
    String name() { return type.getKey().getKey(); }
    Object part(String k) { return parts.get("minecraft:" + k); }
    void part(String k, Object v) { parts.with("minecraft:" + k, v); }
    private void changed() { if (home != null) home.put(slot, this); }
    Tag info() { return Tables.items.getOrDefault(name(), new Tag()); }

    @Override public Material getType() { return isEmpty() ? Material.AIR : type; }
    @Override public void setType(Material m) { type = m; if (amount == 0) amount = 1; changed(); }
    @Override public ItemStack withType(Material m) { return new Thing(m, amount, parts.copy()); }
    @Override public int getAmount() { return type == Material.AIR ? 0 : amount; }
    @Override public void setAmount(int n) { amount = n; changed(); }
    @Override public boolean isEmpty() { return type == null || type == Material.AIR || amount <= 0; }
    @Override public short getDurability() { return part("damage") instanceof Number n ? n.shortValue() : 0; }
    @Override public void setDurability(short d) { part("damage", d <= 0 ? null : (Object) (int) d); changed(); }
    @Override public int getMaxStackSize() { return part("max_stack_size") instanceof Number n ? n.intValue() : info().num("stack", 64); }
    int most() { return part("max_damage") instanceof Number n ? n.intValue() : info().num("damage", 0); }
    @Override public org.bukkit.material.MaterialData getData() { return new org.bukkit.material.MaterialData(type); }
    @Override public ItemStack clone() { return new Thing(type, amount, parts.copy()); }
    @Override public boolean isSimilar(ItemStack o) { var t = of(o); return t != null && t.type == type && Nbt.same(parts, t.parts); }
    @Override public boolean equals(Object o) { return o instanceof ItemStack s && getAmount() == s.getAmount() && isSimilar(s); }
    @Override public int hashCode() { return type.hashCode() * 31 + amount + parts.size(); }
    @Override public String toString() { return "ItemStack{" + type + " x " + amount + (parts.isEmpty() ? "" : ", " + parts) + "}"; }

    @Override public boolean hasItemMeta() { return !parts.isEmpty(); }
    /** With Paper's own classes here, they say what is special about it, and what they change comes back. */
    /** It has become like that one. */
    void become(Thing b) { type = b.type; amount = b.amount; parts = b.parts; changed(); }
    private <T> T there(boolean changes, Function<ItemStack, T> f) { var n = Light.deep.theirs(this); var r = f.apply(n); if (changes) { var b = Light.deep.ours(n); type = b.type; amount = b.amount; parts = b.parts; changed(); } return r; }
    @Override public ItemMeta getItemMeta() { if (Light.deep != null) return there(false, ItemStack::getItemMeta); return isEmpty() && type == Material.AIR ? null : meta(type, parts.copy()); }
    static ItemMeta meta(Material m, Tag parts) { return Light.as(Metas.of(Names.metas.get(m.getKey().getKey())), new Things.Meta(m, parts)); }
    @Override public boolean setItemMeta(ItemMeta m) {
        if (Light.deep != null) return there(true, n -> n.setItemMeta(m));
        if (m == null) parts = new Tag(); else { var b = Light.body(m, Things.Meta.class); b.settle(); parts = b.parts.copy(); }
        changed(); return true;
    }
    @Override public boolean editMeta(Consumer<? super ItemMeta> c) { var m = getItemMeta(); if (m == null) return false; c.accept(m); return setItemMeta(m); }
    @Override public <M extends ItemMeta> boolean editMeta(Class<M> k, Consumer<? super M> c) { var m = getItemMeta(); if (!k.isInstance(m)) return false; c.accept((M) m); return setItemMeta(m); }
    private Things.Meta look() { return new Things.Meta(type, parts); }
    private <T> T edit(Function<Things.Meta, T> f) { var m = look(); var r = f.apply(m); m.settle(); changed(); return r; }

    @Override public boolean containsEnchantment(Enchantment e) { return look().hasEnchant(e); }
    @Override public int getEnchantmentLevel(Enchantment e) { return look().getEnchantLevel(e); }
    @Override public Map<Enchantment, Integer> getEnchantments() { return look().getEnchants(); }
    @Override public void addEnchantment(Enchantment e, int l) { if (l < e.getStartLevel() || l > e.getMaxLevel()) throw new IllegalArgumentException("level " + l + " is not possible for " + e); if (!e.canEnchantItem(this)) throw new IllegalArgumentException(e + " does not go on " + type); addUnsafeEnchantment(e, l); }
    @Override public void addUnsafeEnchantment(Enchantment e, int l) { edit(m -> m.addEnchant(e, l, true)); }
    @Override public int removeEnchantment(Enchantment e) { int l = getEnchantmentLevel(e); edit(m -> m.removeEnchant(e)); return l; }
    @Override public void removeEnchantments() { edit(m -> { m.removeEnchantments(); return 0; }); }
    @Override public List<String> getLore() { return look().getLore(); }
    @Override public List<Component> lore() { return look().lore(); }
    @Override public void setLore(List<String> l) { edit(m -> { m.setLore(l); return 0; }); }
    @Override public void lore(List<? extends Component> l) { edit(m -> { m.lore(l); return 0; }); }
    @Override public void addItemFlags(ItemFlag... f) { edit(m -> { m.addItemFlags(f); return 0; }); }
    @Override public void removeItemFlags(ItemFlag... f) { edit(m -> { m.removeItemFlags(f); return 0; }); }
    @Override public Set<ItemFlag> getItemFlags() { return look().getItemFlags(); }
    @Override public boolean hasItemFlag(ItemFlag f) { return look().hasItemFlag(f); }
    @Override public io.papermc.paper.persistence.PersistentDataContainerView getPersistentDataContainer() { return look().getPersistentDataContainer(); }
    @Override public boolean editPersistentDataContainer(Consumer<org.bukkit.persistence.PersistentDataContainer> c) { edit(m -> { c.accept(m.getPersistentDataContainer()); return 0; }); return true; }
    @Override public String getTranslationKey() { return translationKey(); }
    @Override public String translationKey() { return type.asItemType() == null ? "block.minecraft.air" : type.asItemType().translationKey(); }
    @Override public String getI18NDisplayName() { var s = new StringJoiner(" "); for (var w : name().split("_")) s.add(Character.toUpperCase(w.charAt(0)) + w.substring(1)); return s.toString(); }
    @Override public Component effectiveName() { var m = look(); return m.hasCustomName() ? m.customName().decorationIfAbsent(TextDecoration.ITALIC, TextDecoration.State.TRUE) : m.hasItemName() ? m.itemName() : Component.translatable(translationKey()); }
    @Override public Component displayName() { return Component.text("[").append(effectiveName()).append(Component.text("]")).hoverEvent(asHoverEvent(UnaryOperator.identity())); }
    @Override public net.kyori.adventure.text.event.HoverEvent<net.kyori.adventure.text.event.HoverEvent.ShowItem> asHoverEvent(UnaryOperator<net.kyori.adventure.text.event.HoverEvent.ShowItem> f) { return net.kyori.adventure.text.event.HoverEvent.showItem(f.apply(net.kyori.adventure.text.event.HoverEvent.ShowItem.showItem(type.getKey(), Math.max(1, amount)))); }
    @Override public ItemStack ensureServerConversions() { return this; }
    @Override public io.papermc.paper.inventory.ItemRarity getRarity() { return part("rarity") instanceof String s ? io.papermc.paper.inventory.ItemRarity.valueOf(s.toUpperCase(Locale.ROOT)) : info().str("rarity") != null ? io.papermc.paper.inventory.ItemRarity.valueOf(info().str("rarity").toUpperCase(Locale.ROOT)) : io.papermc.paper.inventory.ItemRarity.COMMON; }
    @Override public ItemStack damage(int n, org.bukkit.entity.LivingEntity e) { if (most() > 0 && part("unbreakable") == null) { int d = getDurability() + n; if (d >= most()) { part("damage", null); setAmount(amount - 1); } else setDurability((short) d); } return this; }
    @Override public ItemStack asQuantity(int n) { var c = clone(); c.setAmount(n); return c; }
    @Override public ItemStack asOne() { return asQuantity(1); }
    @Override public ItemStack add(int n) { setAmount(Math.min(getMaxStackSize(), amount + n)); return this; }
    @Override public ItemStack subtract(int n) { setAmount(Math.max(0, amount - n)); return this; }

    @Override public byte[] serializeAsBytes() { return pack(tag()); }
    static byte[] pack(Tag t) { try { var b = new java.io.ByteArrayOutputStream(); try (var z = new java.util.zip.GZIPOutputStream(b)) { z.write(Nbt.write(t.with("DataVersion", Us.DATA), true)); } return b.toByteArray(); } catch (java.io.IOException e) { throw new java.io.UncheckedIOException(e); } }
    static Thing unpack(byte[] d) { try (var z = new java.util.zip.GZIPInputStream(new java.io.ByteArrayInputStream(d))) { return read(Nbt.readFile(z.readAllBytes())); } catch (java.io.IOException e) { throw new IllegalArgumentException("this is no item", e); } }
    @Override public Map<String, Object> serialize() {
        var m = new LinkedHashMap<String, Object>(); m.put("DataVersion", Us.DATA); m.put("id", "minecraft:" + name()); m.put("count", amount);
        if (!parts.isEmpty()) { var c = new LinkedHashMap<String, Object>(); parts.forEach((k, v) -> c.put(k, Nbt.show(v))); m.put("components", c); }
        m.put("schema_version", 1); return m;
    }
    static Thing ofMap(Map<String, Object> m) {
        var c = new Tag(); if (m.get("components") instanceof Map<?, ?> x) x.forEach((k, v) -> c.put(k.toString(), Nbt.parse(v.toString())));
        return new Thing(Optional.ofNullable(Material.matchMaterial(String.valueOf(m.get("id")))).orElse(Material.AIR), m.get("count") instanceof Number n ? n.intValue() : 1, c);
    }

    // ---- by component ----
    private static final Map<String, BiFunction<Object, Boolean, Object>> CODECS = new HashMap<>();
    static {
        for (var k : List.of("max_stack_size", "max_damage", "damage", "repair_cost")) CODECS.put(k, (o, in) -> in ? o : ((Number) o).intValue());
        for (var k : List.of("custom_name", "item_name")) CODECS.put(k, (o, in) -> in ? Nbt.text((Component) o) : Nbt.text(o));
        for (var k : List.of("item_model", "tooltip_style", "note_block_sound")) CODECS.put(k, (o, in) -> in ? ((Key) o).asString() : Key.key((String) o));
        CODECS.put("enchantment_glint_override", (o, in) -> in ? o : ((Number) o).intValue() != 0);
        CODECS.put("rarity", (o, in) -> in ? o.toString().toLowerCase(Locale.ROOT) : ItemRarity.valueOf(o.toString().toUpperCase(Locale.ROOT)));
    }
    private static String id(DataComponentType t) { return Names.bare(t); }
    private static BiFunction<Object, Boolean, Object> codec(String id) { var c = CODECS.get(id); if (c == null) c = Parts.codec(id); if (c == null) throw Light.missing("the item component " + id); return c; }
    @Override public <T> T getData(DataComponentType.Valued<T> t) { if (Light.deep != null) return there(false, n -> n.getData(t));
        var k = id(t); var v = whole(k); if (v == null) return switch (k) { case "max_stack_size" -> (T) (Integer) getMaxStackSize(); case "max_damage" -> most() > 0 ? (T) (Integer) most() : null; case "damage" -> most() > 0 ? (T) (Integer) 0 : null; case "item_model" -> (T) type.getKey(); case "item_name" -> (T) Component.translatable(translationKey()); default -> null; };
        return (T) codec(k).apply(v, false);
    }
    @Override public <T> T getDataOrDefault(DataComponentType.Valued<? extends T> t, T or) { var v = getData(t); return v == null ? or : v; }
    /** What its kind has from the start. */
    private Tag usual() { return Light.fact("item", type.getKey().getKey()).open("components"); }
    private Object whole(String k) { var v = part(k); return v != null || parts.containsKey("!minecraft:" + k) ? v : usual().get("minecraft:" + k); }
    @Override public boolean hasData(DataComponentType t) { if (Light.deep != null) return there(false, n -> n.hasData(t)); return whole(id(t)) != null || t instanceof DataComponentType.Valued v && Set.of("max_stack_size", "max_damage", "damage").contains(id(t)) && getData(v) != null || id(t).equals("food") && info().on("food"); }
    @Override public boolean isDataOverridden(DataComponentType t) { if (Light.deep != null) return there(false, n -> n.isDataOverridden(t)); return part(id(t)) != null || parts.containsKey("!minecraft:" + id(t)); }
    @Override public Set<DataComponentType> getDataTypes() { if (Light.deep != null) return there(false, ItemStack::getDataTypes); var s = new LinkedHashSet<DataComponentType>(); var l = new TreeSet<>(usual().keySet()); l.addAll(parts.keySet()); l.forEach(k -> { if (!k.startsWith("!") && !parts.containsKey("!" + k)) s.add(Names.one(DataComponentType.class, k)); }); return s; }
    @Override public <T> void setData(DataComponentType.Valued<T> t, T v) { if (Light.deep != null) { there(true, n -> { n.setData(t, v); return null; }); return; } parts.remove("!minecraft:" + id(t)); part(id(t), codec(id(t)).apply(v, true)); changed(); }
    @Override public <T> void setData(DataComponentType.Valued<T> t, DataComponentBuilder<T> b) { setData(t, b.build()); }
    @Override public void setData(DataComponentType.NonValued t) { if (Light.deep != null) { there(true, n -> { n.setData(t); return null; }); return; } parts.remove("!minecraft:" + id(t)); part(id(t), new Tag()); changed(); }
    @Override public void unsetData(DataComponentType t) { if (Light.deep != null) { there(true, n -> { n.unsetData(t); return null; }); return; } part(id(t), null); if (usual().containsKey("minecraft:" + id(t))) parts.put("!minecraft:" + id(t), new Tag()); changed(); }
    @Override public void resetData(DataComponentType t) { if (Light.deep != null) { there(true, n -> { n.resetData(t); return null; }); return; } part(id(t), null); parts.remove("!minecraft:" + id(t)); changed(); }
    @Override public void copyDataFrom(ItemStack o, Predicate<DataComponentType> p) { if (Light.deep != null) { there(true, n -> { n.copyDataFrom(o instanceof Thing x ? Light.deep.theirs(x) : o, p); return null; }); return; } of(o).parts.forEach((k, v) -> { if (p.test(Names.one(DataComponentType.class, k))) parts.put(k, Nbt.copy(v)); }); changed(); }
    @Override public boolean matchesWithoutData(ItemStack o, Set<DataComponentType> not, boolean amount) { if (Light.deep != null) return there(false, n -> n.matchesWithoutData(o instanceof Thing x ? Light.deep.theirs(x) : o, not, amount)); var a = (Thing) clone(); var b = (Thing) of(o).clone(); not.forEach(t -> { a.part(id(t), null); b.part(id(t), null); }); return a.isSimilar(b) && (amount || a.amount == b.amount); }
}

@SuppressWarnings({"unchecked", "rawtypes", "deprecation", "removal"})
final class Things {
    static EquipmentSlot slot(String s) { return s == null ? EquipmentSlot.HAND : switch (s) { case "offhand" -> EquipmentSlot.OFF_HAND; case "feet" -> EquipmentSlot.FEET; case "legs" -> EquipmentSlot.LEGS; case "chest" -> EquipmentSlot.CHEST; case "head" -> EquipmentSlot.HEAD; case "body" -> EquipmentSlot.BODY; case "saddle" -> EquipmentSlot.SADDLE; default -> EquipmentSlot.HAND; }; }
    static String group(EquipmentSlotGroup g) { return g == null ? "any" : g.toString(); }
    static final Map<ItemFlag, List<String>> FLAGS = new EnumMap<>(ItemFlag.class);
    static {
        for (var f : ItemFlag.values()) FLAGS.put(f, switch (f.name()) {
            case "HIDE_ENCHANTS" -> List.of("enchantments"); case "HIDE_ATTRIBUTES" -> List.of("attribute_modifiers"); case "HIDE_UNBREAKABLE" -> List.of("unbreakable"); case "HIDE_DESTROYS" -> List.of("can_break"); case "HIDE_PLACED_ON" -> List.of("can_place_on");
            case "HIDE_DYE" -> List.of("dyed_color"); case "HIDE_ARMOR_TRIM" -> List.of("trim"); case "HIDE_STORED_ENCHANTS" -> List.of("stored_enchantments");
            case "HIDE_ADDITIONAL_TOOLTIP" -> List.of("banner_patterns", "bees", "block_entity_data", "block_state", "bundle_contents", "charged_projectiles", "container", "container_loot", "firework_explosion", "fireworks", "instrument", "map_id", "painting/variant", "pot_decorations", "potion_contents", "tropical_fish/pattern", "written_book_content", "jukebox_playable", "ominous_bottle_amplifier");
            default -> List.of(f.name().toLowerCase(Locale.ROOT).replace("hide_", "")); });
    }

    static PotionEffect effect(Object o) { var t = (Tag) o; int d = t.num("duration", 1); return new PotionEffect(Names.one(PotionEffectType.class, t.str("id")), d, t.num("amplifier", 0), t.on("ambient"), t.num("show_particles", 1) != 0, t.num("show_icon", t.num("show_particles", 1)) != 0); }
    static Tag effect(PotionEffect e) { return new Tag().with("id", Names.name(e.getType())).with("duration", e.getDuration()).with("amplifier", e.getAmplifier()).with("ambient", e.isAmbient()).with("show_particles", e.hasParticles()).with("show_icon", e.hasIcon()); }
    static Tag star(FireworkEffect e) { return new Tag().with("shape", switch (e.getType()) { case BALL -> "small_ball"; case BALL_LARGE -> "large_ball"; case STAR -> "star"; case BURST -> "burst"; case CREEPER -> "creeper"; }).with("colors", e.getColors().stream().mapToInt(Color::asRGB).toArray()).with("fade_colors", e.getFadeColors().stream().mapToInt(Color::asRGB).toArray()).with("has_trail", e.hasTrail()).with("has_twinkle", e.hasFlicker()); }
    static FireworkEffect star(Object o) { var t = (Tag) o; var k = switch (String.valueOf(t.str("shape"))) { case "large_ball" -> FireworkEffect.Type.BALL_LARGE; case "star" -> FireworkEffect.Type.STAR; case "burst" -> FireworkEffect.Type.BURST; case "creeper" -> FireworkEffect.Type.CREEPER; default -> FireworkEffect.Type.BALL; }; return FireworkEffect.builder().with(k).trail(t.on("has_trail")).flicker(t.on("has_twinkle")).withColor(colours(t.list("colors"))).withFade(colours(t.list("fade_colors"))).build(); }
    static List<Color> colours(List<Object> l) { return l.stream().map(c -> Color.fromRGB(((Number) c).intValue() & 0xffffff)).toList(); }
    static Tag modifier(Attribute a, AttributeModifier m) { return new Tag().with("type", Names.name(a)).with("id", m.getKey().toString()).with("amount", m.getAmount()).with("operation", new String[]{"add_value", "add_multiplied_base", "add_multiplied_total"}[m.getOperation().ordinal()]).with("slot", group(m.getSlotGroup())); }
    static AttributeModifier modifier(Tag t) { var g = t.str("slot") == null ? EquipmentSlotGroup.ANY : EquipmentSlotGroup.getByName(t.str("slot")); return new AttributeModifier(NamespacedKey.fromString(t.str("id")), t.dec("amount", 0), switch (String.valueOf(t.str("operation"))) { case "add_multiplied_base" -> AttributeModifier.Operation.ADD_SCALAR; case "add_multiplied_total" -> AttributeModifier.Operation.MULTIPLY_SCALAR_1; default -> AttributeModifier.Operation.ADD_NUMBER; }, g == null ? EquipmentSlotGroup.ANY : g); }
    static final Map<String, org.bukkit.block.banner.PatternType> none = Map.of();
    static Object patterns(List<org.bukkit.block.banner.Pattern> l) { var a = new ArrayList<Object>(); for (var p : l) a.add(new Tag().with("pattern", Names.name(p.getPattern())).with("color", p.getColor().name().toLowerCase(Locale.ROOT))); return a.isEmpty() ? null : a; }
    static List<org.bukkit.block.banner.Pattern> patterns(Object o) { var a = new ArrayList<org.bukkit.block.banner.Pattern>(); for (var p : Nbt.list(o)) a.add(new org.bukkit.block.banner.Pattern(DyeColor.valueOf(((Tag) p).str("color").toUpperCase(Locale.ROOT)), Names.one(org.bukkit.block.banner.PatternType.class, ((Tag) p).str("pattern")))); return a; }

    /** Everything any kind of item can say about itself. A plugin only sees what belongs to its item. */
    static final class Meta extends Light.Body {
        final Material type; Tag parts; private org.bukkit.persistence.PersistentDataContainer keep;
        Meta(Material m, Tag p) { type = m; parts = p; }
        Object same() { return new Object() { final Material t = type; final Tag p = settled(); public boolean equals(Object o) { return o != null && o.getClass() == getClass() && o.hashCode() == hashCode(); } public int hashCode() { return t.hashCode() * 31 + p.toString().hashCode(); } }; }
        Tag settled() { settle(); return parts; }
        void settle() { }
        Object part(String k) { return parts.get("minecraft:" + k); }
        void part(String k, Object v) { parts.with("minecraft:" + k, v instanceof List<?> l && l.isEmpty() || v instanceof Tag t && t.isEmpty() && !Kinds.plain(k) ? null : v); }
        Tag tag(String k) { return part(k) instanceof Tag t ? t : new Tag(); }
        boolean has(String k) { return part(k) != null; }
        public Object clone() { return Thing.meta(type, parts.copy()); }
        public String toString() { return type + " " + parts; }
        public Map serialize() { var m = new LinkedHashMap<String, Object>(); m.put("meta-type", "VOXSPIRE"); m.put("type", type.name()); m.put("components", Nbt.show(parts)); return m; }
        public String getAsString() { return Nbt.show(parts); }
        public String getAsComponentString() { var j = new StringJoiner(",", "[", "]"); parts.forEach((k, v) -> j.add(k + "=" + Nbt.show(v))); return j.toString(); }
        public void setVersion(int v) { }

        // names
        public boolean hasCustomName() { return has("custom_name"); }
        public Component customName() { return Nbt.text(part("custom_name")); }
        public void customName(Component c) { part("custom_name", c == null ? null : Nbt.text(c)); }
        public boolean hasDisplayName() { return hasCustomName(); }
        public Component displayName() { return customName(); }
        public void displayName(Component c) { customName(c); }
        public String getDisplayName() { return hasCustomName() ? Nbt.old(customName()) : ""; }
        /** Names from before are not slanted by themselves. */
        static Component upright(String s) { return s == null ? null : Component.empty().decoration(TextDecoration.ITALIC, s.contains("\u00a7o") ? TextDecoration.State.NOT_SET : TextDecoration.State.FALSE).append(Nbt.old(s)); }
        public void setDisplayName(String s) { customName(s == null || s.isEmpty() ? null : Nbt.old(s)); }
        public void setDisplayNameComponent(net.md_5.bungee.api.chat.BaseComponent[] c) { customName(c == null ? null : Nbt.old(c)); }
        public boolean hasItemName() { return has("item_name"); }
        public Component itemName() { return Nbt.text(part("item_name")); }
        public void itemName(Component c) { part("item_name", c == null ? null : Nbt.text(c)); }
        public String getItemName() { return hasItemName() ? Nbt.old(itemName()) : ""; }
        public void setItemName(String s) { itemName(Nbt.old(s)); }
        public boolean hasLocalizedName() { return false; }
        public String getLocalizedName() { return ""; }
        public void setLocalizedName(String s) { }
        public boolean hasLore() { return has("lore"); }
        public List<Component> lore() { return hasLore() ? new ArrayList<>(Nbt.list(part("lore")).stream().map(Nbt::text).toList()) : null; }
        public void lore(List<? extends Component> l) { part("lore", l == null ? null : new ArrayList<Object>(l.stream().map(Nbt::text).toList())); }
        public List<String> getLore() { return hasLore() ? new ArrayList<>(lore().stream().map(Nbt::old).toList()) : null; }
        public void setLore(List<String> l) { lore(l == null ? null : l.stream().map(s -> Nbt.old(s == null ? "" : s)).toList()); }

        // looks
        Tag model() { return part("custom_model_data") instanceof Tag t ? t : new Tag(); }
        public boolean hasCustomModelData() { return !model().list("floats").isEmpty(); }
        public int getCustomModelData() { var f = model().nums("floats"); if (f.length == 0) throw new IllegalStateException("We don't have CustomModelData! Check hasCustomModelData first!"); return (int) f[0]; }
        public void setCustomModelData(Integer n) { part("custom_model_data", n == null ? null : new Tag().with("floats", new ArrayList<Object>(List.of((float) (int) n)))); }
        public boolean hasCustomModelDataComponent() { return has("custom_model_data"); }
        public Object getCustomModelDataComponent() { return Light.as(org.bukkit.inventory.meta.components.CustomModelDataComponent.class, new Parts.Model(model().copy())); }
        public void setCustomModelDataComponent(org.bukkit.inventory.meta.components.CustomModelDataComponent c) { part("custom_model_data", c == null ? null : Light.body(c, Parts.Model.class).t.copy()); }
        public boolean hasItemModel() { return has("item_model"); }
        public NamespacedKey getItemModel() { return hasItemModel() ? NamespacedKey.fromString((String) part("item_model")) : null; }
        public void setItemModel(NamespacedKey k) { part("item_model", k == null ? null : k.toString()); }
        public boolean hasTooltipStyle() { return has("tooltip_style"); }
        public NamespacedKey getTooltipStyle() { return hasTooltipStyle() ? NamespacedKey.fromString((String) part("tooltip_style")) : null; }
        public void setTooltipStyle(NamespacedKey k) { part("tooltip_style", k == null ? null : k.toString()); }
        public boolean hasEnchantmentGlintOverride() { return has("enchantment_glint_override"); }
        public Boolean getEnchantmentGlintOverride() { if (!has("enchantment_glint_override")) throw new IllegalStateException("We don't have enchantment_glint_override! Check hasEnchantmentGlintOverride first!"); return part("enchantment_glint_override") instanceof Number n ? n.intValue() != 0 : part("enchantment_glint_override") instanceof Boolean b ? b : null; }
        public void setEnchantmentGlintOverride(Boolean b) { part("enchantment_glint_override", b); }
        private Set<String> hidden() { var s = new LinkedHashSet<String>(); tag("tooltip_display").list("hidden_components").forEach(o -> s.add(o.toString().replace("minecraft:", ""))); return s; }
        private void hidden(Set<String> s) { var t = tag("tooltip_display").copy(); t.with("hidden_components", s.isEmpty() ? null : new ArrayList<Object>(s.stream().map(n -> "minecraft:" + n).toList())); part("tooltip_display", t); }
        public void addItemFlags(ItemFlag... f) { var s = hidden(); for (var x : f) s.addAll(FLAGS.get(x)); hidden(s); }
        public void removeItemFlags(ItemFlag... f) { var s = hidden(); for (var x : f) s.removeAll(FLAGS.get(x)); hidden(s); }
        public Set<ItemFlag> getItemFlags() { var s = hidden(); var r = EnumSet.noneOf(ItemFlag.class); FLAGS.forEach((f, n) -> { if (s.containsAll(n)) r.add(f); }); return r; }
        public boolean hasItemFlag(ItemFlag f) { return hidden().containsAll(FLAGS.get(f)); }
        public boolean isHideTooltip() { return tag("tooltip_display").on("hide_tooltip"); }
        public void setHideTooltip(boolean b) { part("tooltip_display", tag("tooltip_display").copy().with("hide_tooltip", b ? true : null)); }

        // enchantments
        public boolean hasEnchants() { return !tag("enchantments").isEmpty(); }
        public boolean hasEnchant(Enchantment e) { return tag("enchantments").containsKey(Names.name(e)); }
        public int getEnchantLevel(Enchantment e) { return tag("enchantments").num(Names.name(e), 0); }
        static Map<Enchantment, Integer> enchants(Tag t) { var m = new LinkedHashMap<Enchantment, Integer>(); t.forEach((k, v) -> { var e = Names.one(Enchantment.class, k); if (e != null) m.put(e, ((Number) v).intValue()); }); return m; }
        public Map<Enchantment, Integer> getEnchants() { return enchants(tag("enchantments")); }
        private boolean enchant(String part, Enchantment e, int l, boolean any) { if (!any && (l < e.getStartLevel() || l > e.getMaxLevel())) return false; var t = tag(part).copy(); boolean r = t.num(Names.name(e), 0) != l; part(part, t.with(Names.name(e), l)); return r; }
        private boolean disenchant(String part, Enchantment e) { var t = tag(part).copy(); boolean r = t.remove(Names.name(e)) != null; part(part, t); return r; }
        public boolean addEnchant(Enchantment e, int l, boolean any) { return enchant("enchantments", e, l, any); }
        public boolean removeEnchant(Enchantment e) { return disenchant("enchantments", e); }
        public void removeEnchantments() { part("enchantments", null); }
        public boolean hasConflictingEnchant(Enchantment e) { return getEnchants().keySet().stream().anyMatch(e::conflictsWith); }
        public boolean hasStoredEnchants() { return !tag("stored_enchantments").isEmpty(); }
        public boolean hasStoredEnchant(Enchantment e) { return tag("stored_enchantments").containsKey(Names.name(e)); }
        public int getStoredEnchantLevel(Enchantment e) { return tag("stored_enchantments").num(Names.name(e), 0); }
        public Map<Enchantment, Integer> getStoredEnchants() { return enchants(tag("stored_enchantments")); }
        public boolean addStoredEnchant(Enchantment e, int l, boolean any) { return enchant("stored_enchantments", e, l, any); }
        public boolean removeStoredEnchant(Enchantment e) { return disenchant("stored_enchantments", e); }
        public boolean hasConflictingStoredEnchant(Enchantment e) { return getStoredEnchants().keySet().stream().anyMatch(e::conflictsWith); }

        // what it can take
        public boolean isUnbreakable() { return has("unbreakable"); }
        public void setUnbreakable(boolean b) { part("unbreakable", b ? new Tag() : null); }
        public boolean hasDamage() { return getDamage() > 0; }
        public boolean hasDamageValue() { return has("damage"); }
        public int getDamage() { return part("damage") instanceof Number n ? n.intValue() : 0; }
        public void setDamage(int n) { part("damage", n == 0 ? null : (Object) n); }
        public void resetDamage() { part("damage", null); }
        public boolean hasMaxDamage() { return has("max_damage"); }
        public int getMaxDamage() { if (!hasMaxDamage()) throw new IllegalStateException("We don't have max_damage! Check hasMaxDamage first!"); return ((Number) part("max_damage")).intValue(); }
        public void setMaxDamage(Integer n) { part("max_damage", n); }
        public boolean hasMaxStackSize() { return has("max_stack_size"); }
        public int getMaxStackSize() { if (!hasMaxStackSize()) throw new IllegalStateException("We don't have max_stack_size! Check hasMaxStackSize first!"); return ((Number) part("max_stack_size")).intValue(); }
        public void setMaxStackSize(Integer n) { part("max_stack_size", n); }
        public boolean hasRepairCost() { return has("repair_cost"); }
        public int getRepairCost() { return part("repair_cost") instanceof Number n ? n.intValue() : 0; }
        public void setRepairCost(int n) { part("repair_cost", n == 0 ? null : (Object) n); }
        public boolean isGlider() { return has("glider"); }
        public void setGlider(boolean b) { part("glider", b ? new Tag() : null); }
        public boolean isFireResistant() { return "#minecraft:is_fire".equals(tag("damage_resistant").str("types")); }
        public void setFireResistant(boolean b) { part("damage_resistant", b ? new Tag().with("types", "#minecraft:is_fire") : null); }
        public boolean hasRarity() { return has("rarity"); }
        public ItemRarity getRarity() { if (!hasRarity()) throw new IllegalStateException("We don't have rarity! Check hasRarity first!"); return hasRarity() ? ItemRarity.valueOf(((String) part("rarity")).toUpperCase(Locale.ROOT)) : null; }
        public void setRarity(ItemRarity r) { part("rarity", r == null ? null : r.name().toLowerCase(Locale.ROOT)); }
        public org.bukkit.inventory.meta.components.FoodComponent getFood() { return Codec.old(org.bukkit.inventory.meta.components.FoodComponent.class, part("food")); } public void setFood(org.bukkit.inventory.meta.components.FoodComponent o) { part("food", o == null ? null : Light.body(o, Codec.Old.class).t.copy()); } public org.bukkit.inventory.meta.components.ToolComponent getTool() { return Codec.old(org.bukkit.inventory.meta.components.ToolComponent.class, part("tool")); } public void setTool(org.bukkit.inventory.meta.components.ToolComponent o) { part("tool", o == null ? null : Light.body(o, Codec.Old.class).t.copy()); } public org.bukkit.inventory.meta.components.EquippableComponent getEquippable() { return Codec.old(org.bukkit.inventory.meta.components.EquippableComponent.class, part("equippable")); } public void setEquippable(org.bukkit.inventory.meta.components.EquippableComponent o) { part("equippable", o == null ? null : Light.body(o, Codec.Old.class).t.copy()); } public org.bukkit.inventory.meta.components.UseCooldownComponent getUseCooldown() { return Codec.old(org.bukkit.inventory.meta.components.UseCooldownComponent.class, part("use_cooldown")); } public void setUseCooldown(org.bukkit.inventory.meta.components.UseCooldownComponent o) { part("use_cooldown", o == null ? null : Light.body(o, Codec.Old.class).t.copy()); } public org.bukkit.inventory.meta.components.JukeboxPlayableComponent getJukeboxPlayable() { return Codec.old(org.bukkit.inventory.meta.components.JukeboxPlayableComponent.class, part("jukebox_playable")); } public void setJukeboxPlayable(org.bukkit.inventory.meta.components.JukeboxPlayableComponent o) { part("jukebox_playable", o == null ? null : Light.body(o, Codec.Old.class).t.get("song")); } 
        public int getEnchantable() { if (!has("enchantable")) throw new IllegalStateException("We don't have enchantable! Check hasEnchantable first!"); return part("enchantable") instanceof Tag t ? t.num("value", 1) : ((Number) part("enchantable")).intValue(); } public void setEnchantable(Integer n) { part("enchantable", n == null ? null : new Tag().with("value", n)); } public io.papermc.paper.registry.set.RegistryKeySet getDamageResistantTypes() { return hasDamageResistant() ? ((io.papermc.paper.datacomponent.item.DamageResistant) Codec.of("damage_resistant").apply(part("damage_resistant"), false)).types() : null; } public void setDamageResistantTypes(io.papermc.paper.registry.set.RegistryKeySet s) { part("damage_resistant", s == null ? null : new Tag().with("types", Codec.write(Object.class, s))); }
        public boolean hasFood() { return has("food"); } public boolean hasTool() { return has("tool"); } public boolean hasEquippable() { return has("equippable"); } public boolean hasJukeboxPlayable() { return has("jukebox_playable"); } public boolean hasUseCooldown() { return has("use_cooldown"); } public boolean hasUseRemainder() { return has("use_remainder"); } public boolean hasEnchantable() { return has("enchantable"); } public boolean hasDamageResistant() { return has("damage_resistant"); }
        public ItemStack getUseRemainder() { return hasUseRemainder() ? Thing.read(tag("use_remainder")) : null; }

        private List<Tag> modifiers() { return (List) Nbt.list(part("attribute_modifiers")); }
        public boolean hasAttributeModifiers() { return has("attribute_modifiers"); }
        public Multimap<Attribute, AttributeModifier> getAttributeModifiers() { if (!hasAttributeModifiers()) return null; var m = LinkedHashMultimap.<Attribute, AttributeModifier>create(); for (var t : modifiers()) m.put(Names.one(Attribute.class, t.str("type")), modifier(t)); return m; }
        public Multimap<Attribute, AttributeModifier> getAttributeModifiers(EquipmentSlot s) { var m = LinkedHashMultimap.<Attribute, AttributeModifier>create(); if (hasAttributeModifiers()) getAttributeModifiers().forEach((a, x) -> { if (x.getSlotGroup().test(s)) m.put(a, x); }); return m; }
        public Collection<AttributeModifier> getAttributeModifiers(Attribute a) { return hasAttributeModifiers() ? getAttributeModifiers().get(a) : null; }
        public boolean addAttributeModifier(Attribute a, AttributeModifier m) { var l = new ArrayList<Object>(modifiers()); l.add(modifier(a, m)); part("attribute_modifiers", l); return true; }
        public void setAttributeModifiers(Multimap<Attribute, AttributeModifier> m) { var l = new ArrayList<Object>(); if (m != null) m.forEach((a, x) -> l.add(modifier(a, x))); parts.with("minecraft:attribute_modifiers", m == null ? null : l); }
        private boolean without(java.util.function.Predicate<Tag> p) { var l = new ArrayList<Object>(modifiers()); boolean r = l.removeIf(t -> p.test((Tag) t)); part("attribute_modifiers", l); return r; }
        public boolean removeAttributeModifier(Attribute a) { return without(t -> t.str("type").equals(Names.name(a))); }
        public boolean removeAttributeModifier(EquipmentSlot s) { return without(t -> modifier(t).getSlotGroup().test(s)); }
        public boolean removeAttributeModifier(Attribute a, AttributeModifier m) { return without(t -> t.str("type").equals(Names.name(a)) && t.str("id").equals(m.getKey().toString())); }

        public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() {
            if (keep == null) keep = Keep.of(tag("custom_data").tag("PublicBukkitValues"), t -> { var c = tag("custom_data").copy(); c.with("PublicBukkitValues", t.isEmpty() ? null : t); part("custom_data", c); });
            return keep;
        }


        // leather
        public boolean isDyed() { return has("dyed_color"); }
        public Color getColor() { return Names.metas.get(type.getKey().getKey()) == LeatherArmorMeta.class || !type.name().contains("POTION") && !type.name().contains("ARROW") && !type.name().contains("MAP") ? part("dyed_color") instanceof Number n ? Color.fromRGB(n.intValue() & 0xffffff) : Bukkit.getItemFactory().getDefaultLeatherColor() : tag(type == Material.FILLED_MAP ? "none" : "potion_contents").get("custom_color") instanceof Number n ? Color.fromARGB(n.intValue()) : null; }
        private boolean brew() { return type.name().contains("POTION") || type == Material.TIPPED_ARROW; }
        public void setColor(Color c) { if (brew()) part("potion_contents", tag("potion_contents").copy().with("custom_color", c == null ? null : c.asRGB())); else part("dyed_color", c == null ? null : (Object) c.asRGB()); }

        // potions
        public boolean hasColor() { return tag("potion_contents").containsKey("custom_color"); }
        public boolean hasBasePotionType() { return tag("potion_contents").containsKey("potion"); }
        public PotionType getBasePotionType() { var k = tag("potion_contents").str("potion"); return k == null ? null : Registry.POTION.get(NamespacedKey.fromString(k)); }
        public void setBasePotionType(PotionType p) { part("potion_contents", tag("potion_contents").copy().with("potion", p == null ? null : p.getKey().toString())); }
        public PotionData getBasePotionData() { var p = getBasePotionType(); if (p == null) return null; var n = p.name(); return n.startsWith("LONG_") ? new PotionData(PotionType.valueOf(n.substring(5)), true, false) : n.startsWith("STRONG_") ? new PotionData(PotionType.valueOf(n.substring(7)), false, true) : new PotionData(p); }
        public void setBasePotionData(PotionData d) { setBasePotionType(d == null ? null : PotionType.valueOf((d.isExtended() ? "LONG_" : d.isUpgraded() ? "STRONG_" : "") + d.getType().name())); }
        public List<PotionEffect> getCustomEffects() { return new ArrayList<>((has("suspicious_stew_effects") ? Nbt.list(part("suspicious_stew_effects")) : tag("potion_contents").list("custom_effects")).stream().map(Things::effect).toList()); }
        public List<PotionEffect> getAllEffects() { var l = new ArrayList<PotionEffect>(); if (getBasePotionType() != null) l.addAll(getBasePotionType().getPotionEffects()); l.addAll(getCustomEffects()); return l; }
        public boolean hasCustomEffects() { return !getCustomEffects().isEmpty(); }
        public boolean hasCustomEffect(PotionEffectType t) { return getCustomEffects().stream().anyMatch(e -> e.getType().equals(t)); }
        private void effects(List<PotionEffect> l) { var a = new ArrayList<Object>(l.stream().map(Things::effect).toList()); if (type == Material.SUSPICIOUS_STEW) part("suspicious_stew_effects", a); else part("potion_contents", tag("potion_contents").copy().with("custom_effects", a.isEmpty() ? null : a)); }
        public boolean addCustomEffect(PotionEffect e, boolean over) { var l = getCustomEffects(); if (hasCustomEffect(e.getType())) { if (!over) return false; l.removeIf(x -> x.getType().equals(e.getType())); } l.add(e); effects(l); return true; }
        public boolean removeCustomEffect(PotionEffectType t) { var l = getCustomEffects(); boolean r = l.removeIf(x -> x.getType().equals(t)); effects(l); return r; }
        public boolean clearCustomEffects() { boolean r = hasCustomEffects(); effects(List.of()); return r; }
        public Color computeEffectiveColor() { return hasColor() ? getColor() : Color.fromRGB(0x385dc6); }
        public boolean hasCustomPotionName() { return tag("potion_contents").containsKey("custom_name"); }

        // heads
        public boolean hasOwner() { return has("profile"); }
        public com.destroystokyo.paper.profile.PlayerProfile getPlayerProfile() { return part("profile") instanceof String s ? Profiles.make(null, s) : hasOwner() ? Profiles.read(tag("profile")) : null; }
        public void setPlayerProfile(com.destroystokyo.paper.profile.PlayerProfile p) { part("profile", p == null ? null : Profiles.tag(p)); }
        public org.bukkit.profile.PlayerProfile getOwnerProfile() { return getPlayerProfile(); }
        public void setOwnerProfile(org.bukkit.profile.PlayerProfile p) { setPlayerProfile((com.destroystokyo.paper.profile.PlayerProfile) p); }
        public String getOwner() { return hasOwner() ? getPlayerProfile().getName() : null; }
        public boolean setOwner(String n) { setPlayerProfile(n == null ? null : Bukkit.getOfflinePlayer(n).getPlayerProfile()); return true; }
        public OfflinePlayer getOwningPlayer() { var p = getPlayerProfile(); return p == null ? null : p.getId() != null ? Bukkit.getOfflinePlayer(p.getId()) : p.getName() != null ? Bukkit.getOfflinePlayer(p.getName()) : null; }
        public boolean setOwningPlayer(OfflinePlayer o) { setPlayerProfile(o == null ? null : (com.destroystokyo.paper.profile.PlayerProfile) o.getPlayerProfile()); return true; }
        public NamespacedKey getNoteBlockSound() { return part("note_block_sound") instanceof String s ? NamespacedKey.fromString(s) : null; }
        public void setNoteBlockSound(NamespacedKey k) { part("note_block_sound", k == null ? null : k.toString()); }

        // books
        private boolean written() { return type == Material.WRITTEN_BOOK; }
        private Tag book() { return tag(written() ? "written_book_content" : "writable_book_content").copy(); }
        private void book(Tag t) { if (written()) { if (t.get("title") == null) t.put("title", ""); if (t.str("author") == null) t.put("author", ""); } part(written() ? "written_book_content" : "writable_book_content", t); }
        private static Object raw(Object o) { return o instanceof Tag t && t.containsKey("raw") ? t.get("raw") : o; }
        public boolean hasTitle() { return getTitle() != null; }
        public String getTitle() { var o = raw(book().get("title")); return o instanceof String s && !s.isEmpty() ? s : null; }
        public boolean setTitle(String s) { if (s != null && s.length() > 65535) return false; book(book().with("title", s)); return true; }
        public Component title() { return hasTitle() ? Nbt.old(getTitle()) : null; }
        public Object title(Component c) { setTitle(Nbt.old(c)); return self; }
        public boolean hasAuthor() { return getAuthor() != null; }
        public String getAuthor() { var s = book().str("author"); return s == null || s.isEmpty() ? null : s; }
        public void setAuthor(String s) { book(book().with("author", s)); }
        public Component author() { return Nbt.old(getAuthor()); }
        public Object author(Component c) { setAuthor(Nbt.old(c)); return self; }
        public boolean hasGeneration() { return book().containsKey("generation"); }
        public BookMeta.Generation getGeneration() { return !book().containsKey("generation") ? null : BookMeta.Generation.values()[book().num("generation", 0)]; }
        public void setGeneration(BookMeta.Generation g) { book(book().with("generation", g == null ? null : g.ordinal())); }
        public boolean hasPages() { return getPageCount() > 0; }
        public int getPageCount() { return book().list("pages").size(); }
        public List<Component> pages() { return new ArrayList<>(book().list("pages").stream().map(o -> written() ? Nbt.text(raw(o)) : Nbt.old(raw(o).toString())).toList()); }
        public Object pages(List<Component> l) { var t = book(); t.put("pages", new ArrayList<Object>(l.stream().map(c -> new Tag().with("raw", written() ? Nbt.text(c) : Nbt.old(c))).toList())); book(t); return self; }
        public Component page(int n) { return pages().get(n - 1); }
        public void page(int n, Component c) { var l = pages(); l.set(n - 1, c); pages(l); }
        public void addPages(Component... c) { var l = pages(); l.addAll(List.of(c)); pages(l); }
        public String getPage(int n) { return getPages().get(n - 1); }
        public void setPage(int n, String s) { page(n, Nbt.old(s)); }
        public List<String> getPages() { return new ArrayList<>(pages().stream().map(Nbt::old).toList()); }
        public void setPages(List<String> l) { pages((List) l.stream().map(Nbt::old).toList()); }
        public void setPages(String... l) { setPages(List.of(l)); }
        public void addPage(String... l) { for (var s : l) addPages(Nbt.old(s)); }
        public Object spigot() {
            return new BookMeta.Spigot() {
                @Override public net.md_5.bungee.api.chat.BaseComponent[] getPage(int n) { return Nbt.chat(page(n)); }
                @Override public void setPage(int n, net.md_5.bungee.api.chat.BaseComponent... c) { page(n, Nbt.old(c)); }
                @Override public List<net.md_5.bungee.api.chat.BaseComponent[]> getPages() { return pages().stream().map(Nbt::chat).toList(); }
                @Override public void setPages(List<net.md_5.bungee.api.chat.BaseComponent[]> l) { pages((List) l.stream().map(Nbt::old).toList()); }
                @Override public void setPages(net.md_5.bungee.api.chat.BaseComponent[]... l) { setPages(List.of(l)); }
                @Override public void addPage(net.md_5.bungee.api.chat.BaseComponent[]... l) { for (var c : l) addPages(Nbt.old(c)); }
            };
        }

        // fireworks
        public List<FireworkEffect> getEffects() { return new ArrayList<>(tag("fireworks").list("explosions").stream().map(Things::star).toList()); }
        private void stars(List<FireworkEffect> l) { part("fireworks", tag("fireworks").copy().with("explosions", new ArrayList<Object>(l.stream().map(Things::star).toList()))); }
        public void addEffect(FireworkEffect e) { var l = getEffects(); l.add(e); stars(l); }
        public void addEffects(FireworkEffect... e) { for (var x : e) addEffect(x); }
        public void addEffects(Iterable<FireworkEffect> e) { e.forEach(this::addEffect); }
        public int getEffectsSize() { return getEffects().size(); }
        public boolean hasEffects() { return getEffectsSize() > 0; }
        public void removeEffect(int i) { var l = getEffects(); l.remove(i); stars(l); }
        public void clearEffects() { stars(List.of()); }
        public boolean hasPower() { return tag("fireworks").containsKey("flight_duration"); }
        public int getPower() { return tag("fireworks").num("flight_duration", 1); }
        public void setPower(int n) { part("fireworks", tag("fireworks").copy().with("flight_duration", (byte) n)); }
        public boolean hasEffect() { return has("firework_explosion"); }
        public FireworkEffect getEffect() { return hasEffect() ? star(part("firework_explosion")) : null; }
        public void setEffect(FireworkEffect e) { part("firework_explosion", e == null ? null : star(e)); }

        // banners
        public List<org.bukkit.block.banner.Pattern> getPatterns() { return patterns(part("banner_patterns")); }
        public void setPatterns(List<org.bukkit.block.banner.Pattern> l) { part("banner_patterns", patterns(l)); }
        public void addPattern(org.bukkit.block.banner.Pattern p) { var l = getPatterns(); l.add(p); setPatterns(l); }
        public org.bukkit.block.banner.Pattern getPattern(int i) { return getPatterns().get(i); }
        public void setPattern(int i, org.bukkit.block.banner.Pattern p) { var l = getPatterns(); l.set(i, p); setPatterns(l); }
        public org.bukkit.block.banner.Pattern removePattern(int i) { var l = getPatterns(); var p = l.remove(i); setPatterns(l); return p; }
        public int numberOfPatterns() { return getPatterns().size(); }

        // trims
        public boolean hasTrim() { return has("trim"); }
        public org.bukkit.inventory.meta.trim.ArmorTrim getTrim() { return hasTrim() ? new org.bukkit.inventory.meta.trim.ArmorTrim(Names.one(org.bukkit.inventory.meta.trim.TrimMaterial.class, tag("trim").str("material")), Names.one(org.bukkit.inventory.meta.trim.TrimPattern.class, tag("trim").str("pattern"))) : null; }
        public void setTrim(org.bukkit.inventory.meta.trim.ArmorTrim t) { part("trim", t == null ? null : new Tag().with("material", Names.name(t.getMaterial())).with("pattern", Names.name(t.getPattern()))); }

        // what is in it
        private List<Thing> held(String k) { return new ArrayList<>(Nbt.list(part(k)).stream().map(o -> Thing.read((Tag) o)).toList()); }
        private String bag() { return type == Material.CROSSBOW ? "charged_projectiles" : "bundle_contents"; }
        private void held(String k, Collection<? extends ItemStack> l) { part(k, l == null ? null : new ArrayList<Object>(l.stream().filter(s -> s != null && !s.isEmpty()).map(s -> Thing.of(s).tag()).toList())); }
        public boolean hasItems() { return has("bundle_contents"); }
        public List getItems() { return held("bundle_contents"); }
        public void setItems(List l) { held("bundle_contents", l); }
        public void addItem(ItemStack s) { var l = held("bundle_contents"); l.add(Thing.of(s)); held("bundle_contents", l); }
        public boolean hasChargedProjectiles() { return has("charged_projectiles"); }
        public List getChargedProjectiles() { return held("charged_projectiles"); }
        public void setChargedProjectiles(List l) { held("charged_projectiles", l); }
        public void addChargedProjectile(ItemStack s) { var l = held("charged_projectiles"); l.add(Thing.of(s)); held("charged_projectiles", l); }
        public boolean hasBlockState() { return has("block_entity_data") || has("container"); }
        public void clearBlockState() { part("block_entity_data", null); part("container", null); }
        public org.bukkit.block.BlockState getBlockState() { return Blocks.inItem(type, parts); }
        public void setBlockState(org.bukkit.block.BlockState s) { Blocks.toItem(s, this); }
        public boolean hasBlockData() { return has("block_state"); }
        public org.bukkit.block.data.BlockData getBlockData(Material m) { var s = State.read(m.getKey().getKey()); tag("block_state").forEach((k, v) -> s.props.put(k, v.toString())); return Blocks.data(s); }
        public void setBlockData(org.bukkit.block.data.BlockData d) { var t = new Tag(); Blocks.state(d).props.forEach(t::put); part("block_state", t); }

        // maps, compasses and the rest
        public boolean hasMapId() { return has("map_id"); }
        public int getMapId() { if (part("map_id") instanceof Number n) return n.intValue(); throw new IllegalStateException("Item does not have map associated - check hasMapView() first!"); }
        public void setMapId(int n) { part("map_id", n); }
        public boolean hasMapView() { return hasMapId(); }
        public org.bukkit.map.MapView getMapView() { return hasMapId() ? Bukkit.getMap(getMapId()) : null; }
        public void setMapView(org.bukkit.map.MapView v) { part("map_id", v == null ? null : (Object) v.getId()); }
        // buckets, eggs, books of recipes, stands, shields
        private int fish() { return part("bucket_entity_data") instanceof Tag t ? t.num("BucketVariantTag", 0) : 0; } private boolean kept(String... l) { for (var k : l) if (has(k)) return true; return false; }
        public boolean hasVariant() { return type == Material.AXOLOTL_BUCKET ? kept("axolotl/variant") || tag("bucket_entity_data").containsKey("Variant") : kept("tropical_fish/pattern", "tropical_fish/base_color", "tropical_fish/pattern_color"); }
        public org.bukkit.entity.Axolotl.Variant getVariant() { var s = part("axolotl/variant"); return s != null ? org.bukkit.entity.Axolotl.Variant.valueOf(s.toString().toUpperCase(Locale.ROOT)) : org.bukkit.entity.Axolotl.Variant.values()[tag("bucket_entity_data").num("Variant", 0)]; } public void setVariant(org.bukkit.entity.Axolotl.Variant v) { part("axolotl/variant", v == null ? null : v.name().toLowerCase(Locale.ROOT)); }
        private DyeColor dye(String k) { return part(k) == null ? null : DyeColor.valueOf(part(k).toString().toUpperCase(Locale.ROOT)); } private void dye(String k, DyeColor c) { part(k, c == null ? null : c.name().toLowerCase(Locale.ROOT)); }
        public DyeColor getBodyColor() { var c = dye("tropical_fish/base_color"); return c == null ? DyeColor.WHITE : c; } public void setBodyColor(DyeColor c) { dye("tropical_fish/base_color", c); } public boolean hasBodyColor() { return has("tropical_fish/base_color"); } public DyeColor getPatternColor() { var c = dye("tropical_fish/pattern_color"); return c == null ? DyeColor.WHITE : c; } public void setPatternColor(DyeColor c) { dye("tropical_fish/pattern_color", c); } public boolean hasPatternColor() { return has("tropical_fish/pattern_color"); }
        public org.bukkit.entity.TropicalFish.Pattern getPattern() { return has("tropical_fish/pattern") ? org.bukkit.entity.TropicalFish.Pattern.valueOf(part("tropical_fish/pattern").toString().toUpperCase(Locale.ROOT)) : org.bukkit.entity.TropicalFish.Pattern.KOB; } public void setPattern(org.bukkit.entity.TropicalFish.Pattern p) { part("tropical_fish/pattern", p == null ? null : p.name().toLowerCase(Locale.ROOT)); } public boolean hasPattern() { return has("tropical_fish/pattern"); }
        public DyeColor getBaseColor() { return dye("base_color"); } public void setBaseColor(DyeColor c) { dye("base_color", c); }
        public org.bukkit.entity.EntityType getCustomSpawnedType() { var s = tag("entity_data").str("id"); return s == null ? null : org.bukkit.entity.EntityType.fromName(s.replace("minecraft:", "")); } public void setCustomSpawnedType(org.bukkit.entity.EntityType t) { part("entity_data", t == null ? null : tag("entity_data").copy().with("id", t.getKey().toString())); } public org.bukkit.entity.EntityType getSpawnedType() { throw new UnsupportedOperationException("Must check item type to get spawned type"); } public void setSpawnedType(org.bukkit.entity.EntityType t) { throw new UnsupportedOperationException("Must change item type to set spawned type"); }
        public org.bukkit.entity.EntitySnapshot getSpawnedEntity() { return tag("entity_data").str("id") == null ? null : Beings.picture(tag("entity_data")); } public void setSpawnedEntity(org.bukkit.entity.EntitySnapshot s) { part("entity_data", s == null ? null : (Tag) Nbt.parse(s.getAsString())); }
        public boolean hasRecipes() { return has("recipes"); } public List<NamespacedKey> getRecipes() { return new ArrayList<>(Nbt.list(part("recipes")).stream().map(o -> NamespacedKey.fromString(o.toString())).toList()); } public void setRecipes(List<NamespacedKey> l) { part("recipes", l == null ? null : new ArrayList<Object>(l.stream().map(NamespacedKey::toString).toList())); } public void addRecipe(NamespacedKey... l) { var all = getRecipes(); all.addAll(List.of(l)); setRecipes(all); }
        private boolean stand(String k) { return tag("entity_data").on(k); } private void stand(String k, boolean b) { var t = tag("entity_data").copy().with(k, b ? (Object) (byte) 1 : null); if (t.str("id") != null && t.size() == 1) t.clear(); else t.with("id", "minecraft:armor_stand"); part("entity_data", t); }
        public boolean isInvisible() { return stand("Invisible"); } public boolean hasNoBasePlate() { return stand("NoBasePlate"); } public boolean shouldShowArms() { return stand("ShowArms"); } public boolean isSmall() { return stand("Small"); } public boolean isMarker() { return stand("Marker"); } public void setInvisible(boolean b) { stand("Invisible", b); } public void setNoBasePlate(boolean b) { stand("NoBasePlate", b); } public void setShowArms(boolean b) { stand("ShowArms", b); } public void setSmall(boolean b) { stand("Small", b); } public void setMarker(boolean b) { stand("Marker", b); }
        public boolean isScaling() { return "scale".equals(part("map_post_processing")); } public void setScaling(boolean b) { part("map_post_processing", b ? "scale" : null); } public void clearLodestone() { part("lodestone_tracker", null); } public boolean isLodestoneCompass() { return has("lodestone_tracker"); }
        public String getCustomPotionName() { return tag("potion_contents").str("custom_name"); } public void setCustomPotionName(String s) { part("potion_contents", tag("potion_contents").copy().with("custom_name", s)); } public boolean setMainEffect(PotionEffectType t) { return false; } public boolean addCustomEffect(io.papermc.paper.potion.SuspiciousEffectEntry e, boolean over) { var l = new ArrayList<Object>(Nbt.list(part("suspicious_stew_effects"))); var id = Names.name(e.effect()); if (l.stream().anyMatch(o -> id.equals(((Tag) o).str("id"))) && !over) return false; l.removeIf(o -> id.equals(((Tag) o).str("id"))); l.add(new Tag().with("id", id).with("duration", e.duration())); part("suspicious_stew_effects", l); return true; }
        public net.md_5.bungee.api.chat.BaseComponent[] getDisplayNameComponent() { return customName() == null ? new net.md_5.bungee.api.chat.BaseComponent[0] : Nbt.chat(customName()); } public List getLoreComponents() { return lore() == null ? null : new ArrayList<Object>(lore().stream().map(c -> (Object) Nbt.chat(c)).toList()); } public void setLoreComponents(List l) { lore(l == null ? null : ((List<Object>) l).stream().map(c -> (Component) Nbt.gson.deserialize(net.md_5.bungee.chat.ComponentSerializer.toString((net.md_5.bungee.api.chat.BaseComponent[]) c))).toList()); }
        public void setUseRemainder(ItemStack i) { part("use_remainder", i == null || i.isEmpty() ? null : Thing.of(i).tag()); } public Object getDamageResistant() { var s = tag("damage_resistant").str("types"); return s == null || !s.startsWith("#") ? null : Bukkit.getTag("damage_types", NamespacedKey.fromString(s.substring(1)), org.bukkit.damage.DamageType.class); } public void setDamageResistant(org.bukkit.Tag t) { part("damage_resistant", t == null ? null : new Tag().with("types", "#" + t.getKey())); }
        private Set<Material> only(String k) { var s = new LinkedHashSet<Material>(); for (var o : part(k) instanceof List<?> l ? l : part(k) instanceof Tag t ? List.of(t) : List.of()) { var b = ((Tag) o).get("blocks"); for (var n : b instanceof List<?> l ? l : b == null ? List.of() : List.of(b)) if (n.toString().startsWith("#")) Tables.tagged("block", n.toString().substring(1).replace("minecraft:", "")).forEach(x -> s.add(Blocks.material(x))); else s.add(Blocks.material(n.toString().replace("minecraft:", ""))); } return s; } private void only(String k, Collection<NamespacedKey> l) { part(k, l == null || l.isEmpty() ? null : new ArrayList<Object>(List.of(new Tag().with("blocks", new ArrayList<Object>(l.stream().map(NamespacedKey::toString).toList()))))); }
        public Set getCanDestroy() { return only("can_break"); } public Set getCanPlaceOn() { return only("can_place_on"); } public Set getDestroyableKeys() { var s = new LinkedHashSet<Object>(); only("can_break").forEach(m -> s.add(m.getKey())); return s; } public Set getPlaceableKeys() { var s = new LinkedHashSet<Object>(); only("can_place_on").forEach(m -> s.add(m.getKey())); return s; } public boolean hasDestroyableKeys() { return has("can_break"); } public boolean hasPlaceableKeys() { return has("can_place_on"); }
        public void setCanDestroy(Set<Material> s) { only("can_break", s.stream().map(Material::getKey).toList()); } public void setCanPlaceOn(Set<Material> s) { only("can_place_on", s.stream().map(Material::getKey).toList()); } public void setDestroyableKeys(Collection s) { only("can_break", s); } public void setPlaceableKeys(Collection s) { only("can_place_on", s); }
        public boolean hasLodestone() { return tag("lodestone_tracker").tag("target") != null; }
        public Location getLodestone() { var t = tag("lodestone_tracker").tag("target"); if (t == null) return null; var p = t.nums("pos"); return new Location(Worlds.of(t.str("dimension").replace("minecraft:", "")), p[0], p[1], p[2]); }
        public void setLodestone(Location l) { var t = tag("lodestone_tracker").copy(); t.with("target", l == null ? null : new Tag().with("dimension", "minecraft:" + Worlds.ours(l.getWorld())).with("pos", new int[]{l.getBlockX(), l.getBlockY(), l.getBlockZ()})); part("lodestone_tracker", t); }
        public boolean isLodestoneTracked() { return tag("lodestone_tracker").num("tracked", 1) != 0; }
        public void setLodestoneTracked(boolean b) { part("lodestone_tracker", tag("lodestone_tracker").copy().with("tracked", b)); }
        public MusicInstrument getInstrument() { return part("instrument") instanceof String s ? Names.one(MusicInstrument.class, s) : null; }
        public void setInstrument(MusicInstrument i) { part("instrument", i == null ? null : Names.name(i)); }
        public boolean hasAmplifier() { return has("ominous_bottle_amplifier"); }
        public int getAmplifier() { if (part("ominous_bottle_amplifier") instanceof Number n) return n.intValue(); throw new IllegalStateException("'ominous_bottle_amplifier' data component is absent. Check hasAmplifier first!"); }
        public void setAmplifier(int n) { part("ominous_bottle_amplifier", n); }
    }
}
