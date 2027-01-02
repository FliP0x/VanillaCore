package light;

import org.bukkit.event.inventory.InventoryType;
import org.bukkit.entity.HumanEntity;
import net.kyori.adventure.text.Component;
import com.google.common.collect.*;
import java.util.*;
import java.util.function.*;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import org.bukkit.*;
import org.bukkit.attribute.*;
import org.bukkit.block.*;
import org.bukkit.block.data.BlockData;
import org.bukkit.enchantments.*;
import org.bukkit.inventory.*;
import org.bukkit.inventory.meta.ItemMeta;
import org.bukkit.potion.*;

/** Kinds of things that say more about themselves than their name. */
@SuppressWarnings({"unchecked", "rawtypes", "deprecation", "removal"})
final class Kinds {
    static NamespacedKey key(Key k) { return new NamespacedKey(k.namespace(), k.value()); }
    private static final Set<String> PLAIN = new HashSet<>();
    static { for (var f : io.papermc.paper.datacomponent.DataComponentTypes.class.getFields()) if (f.getType() == io.papermc.paper.datacomponent.DataComponentType.NonValued.class) PLAIN.add(f.getName().toLowerCase(Locale.ROOT)); }
    /** Whether a component says everything by being there. */
    static boolean plain(String component) { return PLAIN.contains(component); }

    /** Most, what may have it, weight, anvil cost, and what it does not go with. */
    static final Map<String, Object[]> ENCHANTS = new HashMap<>();
    static {
        for (var l : """
            protection 4 enchantable/armor 10 1 exclusive_set/armor|fire_protection 4 enchantable/armor 5 2 exclusive_set/armor|feather_falling 4 enchantable/foot_armor 5 2 -|blast_protection 4 enchantable/armor 2 4 exclusive_set/armor|projectile_protection 4 enchantable/armor 5 2 exclusive_set/armor
            respiration 3 enchantable/head_armor 2 4 -|aqua_affinity 1 enchantable/head_armor 2 4 -|thorns 3 enchantable/armor 1 8 -|depth_strider 3 enchantable/foot_armor 2 4 exclusive_set/boots|frost_walker 2 enchantable/foot_armor 2 4 exclusive_set/boots|binding_curse 1 enchantable/equippable 1 8 -|soul_speed 3 enchantable/foot_armor 1 8 -|swift_sneak 3 enchantable/leg_armor 1 8 -
            sharpness 5 enchantable/sharp_weapon 10 1 exclusive_set/damage|smite 5 enchantable/weapon 5 2 exclusive_set/damage|bane_of_arthropods 5 enchantable/weapon 5 2 exclusive_set/damage|knockback 2 enchantable/melee_weapon 5 2 -|fire_aspect 2 enchantable/fire_aspect 2 4 -|looting 3 enchantable/melee_weapon 2 4 -|sweeping_edge 3 enchantable/sweeping 2 4 -
            efficiency 5 enchantable/mining 10 1 -|silk_touch 1 enchantable/mining_loot 1 8 exclusive_set/mining|unbreaking 3 enchantable/durability 5 2 -|fortune 3 enchantable/mining_loot 2 4 exclusive_set/mining|power 5 enchantable/bow 10 1 -|punch 2 enchantable/bow 2 4 -|flame 1 enchantable/bow 2 4 -|infinity 1 enchantable/bow 1 8 exclusive_set/bow
            luck_of_the_sea 3 enchantable/fishing 2 4 -|lure 3 enchantable/fishing 2 4 -|loyalty 3 enchantable/trident 5 2 -|impaling 5 enchantable/trident 2 4 exclusive_set/damage|riptide 3 enchantable/trident 2 4 exclusive_set/riptide|channeling 1 enchantable/trident 1 8 -|multishot 1 enchantable/crossbow 2 4 exclusive_set/crossbow|quick_charge 3 enchantable/crossbow 5 2 -|piercing 4 enchantable/crossbow 10 1 exclusive_set/crossbow
            density 5 enchantable/mace 5 2 exclusive_set/damage|breach 4 enchantable/mace 2 4 exclusive_set/damage|wind_burst 3 enchantable/mace 2 4 -|lunge 3 enchantable/lunge 5 2 -|mending 1 enchantable/durability 2 4 exclusive_set/bow|vanishing_curse 1 enchantable/vanishing 1 8 -
            """.split("[|\n]")) { var w = l.trim().split(" "); if (w.length == 5) ENCHANTS.put(w[0], new Object[]{Integer.parseInt(w[1]), w[2], Integer.parseInt(w[3]), Integer.parseInt(w[4]), w[4]}); else if (w.length == 6) ENCHANTS.put(w[0], new Object[]{Integer.parseInt(w[1]), w[2], Integer.parseInt(w[3]), Integer.parseInt(w[4]), w[5]}); }
    }
    static final Map<String, String> OLD_ENCHANTS = Map.ofEntries(Map.entry("protection", "PROTECTION_ENVIRONMENTAL"), Map.entry("fire_protection", "PROTECTION_FIRE"), Map.entry("feather_falling", "PROTECTION_FALL"), Map.entry("blast_protection", "PROTECTION_EXPLOSIONS"), Map.entry("projectile_protection", "PROTECTION_PROJECTILE"), Map.entry("respiration", "OXYGEN"), Map.entry("aqua_affinity", "WATER_WORKER"), Map.entry("sharpness", "DAMAGE_ALL"), Map.entry("smite", "DAMAGE_UNDEAD"), Map.entry("bane_of_arthropods", "DAMAGE_ARTHROPODS"), Map.entry("looting", "LOOT_BONUS_MOBS"), Map.entry("efficiency", "DIG_SPEED"), Map.entry("unbreaking", "DURABILITY"), Map.entry("fortune", "LOOT_BONUS_BLOCKS"), Map.entry("power", "ARROW_DAMAGE"), Map.entry("punch", "ARROW_KNOCKBACK"), Map.entry("flame", "ARROW_FIRE"), Map.entry("infinity", "ARROW_INFINITE"), Map.entry("luck_of_the_sea", "LUCK"));

    static final class Enchant extends BaseEnchantment {
        final Key key; final Object[] k;
        Enchant(Key k) { key = k; this.k = ENCHANTS.getOrDefault(k.value(), new Object[]{1, "", 1, 1, "-"}); }
        public NamespacedKey getKey() { return Kinds.key(key); }
        public String getName() { return OLD_ENCHANTS.getOrDefault(key.value(), key.value().toUpperCase(Locale.ROOT)); }
        public int getMaxLevel() { return (int) k[0]; }
        public int getStartLevel() { return 1; }
        public int getWeight() { return (int) k[2]; }
        public int getAnvilCost() { return (int) k[3]; }
        public boolean isTreasure() { return Tables.tagged("enchantment", "treasure").contains(key.value()); }
        public boolean isCursed() { return key.value().endsWith("_curse"); }
        public boolean isTradeable() { return Tables.tagged("enchantment", "tradeable").contains(key.value()); }
        public boolean isDiscoverable() { return Tables.tagged("enchantment", "in_enchanting_table").contains(key.value()); }
        public boolean conflictsWith(Enchantment o) { return o != this && !"-".equals(k[4]) && k[4].equals(((Enchant) o).k[4]) || o != this && Set.of(key.value(), Names.bare(o)).equals(Set.of("riptide", "loyalty")) || o != this && Set.of(key.value(), Names.bare(o)).equals(Set.of("riptide", "channeling")); }
        public boolean canEnchantItem(ItemStack s) { return Tables.tagged("item", (String) k[1]).contains(Thing.of(s).name()); }
        public String translationKey() { return "enchantment." + key.namespace() + "." + key.value(); }
        public String getTranslationKey() { return translationKey(); }
        public Component description() { var c = Component.translatable(translationKey()); return isCursed() ? c.color(net.kyori.adventure.text.format.NamedTextColor.RED) : c; }
        public Component displayName(int l) { return getMaxLevel() == 1 && l == 1 ? description() : description().append(Component.text(" ")).append(Component.translatable("enchantment.level." + l)); }
        public io.papermc.paper.registry.set.RegistryKeySet getSupportedItems() { return Names.set("item", Tables.tagged("item", (String) k[1]), null); }
        public EnchantmentTarget getItemTarget() { for (var t : EnchantmentTarget.values()) if (t != EnchantmentTarget.ALL && Tables.tagged("item", (String) k[1]).stream().map(Material::matchMaterial).allMatch(m -> m != null && t.includes(m))) return t; return EnchantmentTarget.BREAKABLE; }
        public io.papermc.paper.registry.set.RegistryKeySet getPrimaryItems() { return null; } public io.papermc.paper.registry.set.RegistryKeySet getExclusiveWith() { return Names.set("enchantment", "-".equals(k[4]) ? List.of() : Tables.tagged("enchantment", (String) k[4]), null); }
        public Set getActiveSlotGroups() { return Set.of(EquipmentSlotGroup.ANY); }
        public int hashCode() { return key.hashCode(); }
        public boolean equals(Object o) { return o instanceof Enchant e && e.key.equals(key); }
        public String toString() { return "Enchantment[" + key.asString() + ", " + getName() + "]"; }
    }
    static final class Effect extends BasePotionEffectType {
        final Key key; Effect(Key k) { key = k; }
        static final Map<String, String> OLD = Map.of("slowness", "SLOW", "haste", "FAST_DIGGING", "mining_fatigue", "SLOW_DIGGING", "strength", "INCREASE_DAMAGE", "instant_health", "HEAL", "instant_damage", "HARM", "jump_boost", "JUMP", "nausea", "CONFUSION", "resistance", "DAMAGE_RESISTANCE");
        public NamespacedKey getKey() { return Kinds.key(key); }
        public String getName() { return OLD.getOrDefault(key.value(), key.value().toUpperCase(Locale.ROOT)); }
        public int getId() { return Tables.number("mob_effect", key.value()) + 1; }
        public PotionEffect createEffect(int t, int a) { return new PotionEffect(this, t, a); }
        public boolean isInstant() { return Set.of("instant_health", "instant_damage", "saturation").contains(key.value()); }
        public double getDurationModifier() { return 1; }
        static final Map<String, String[]> ABOUT = new HashMap<>();
        static { for (var l : "speed BENEFICIAL 3402751 movement_speed effect.speed 0.2 MULTIPLY_SCALAR_1|slowness HARMFUL 9154528 movement_speed effect.slowness -0.15 MULTIPLY_SCALAR_1|haste BENEFICIAL 14270531 attack_speed effect.haste 0.1 MULTIPLY_SCALAR_1|mining_fatigue HARMFUL 4866583 attack_speed effect.mining_fatigue -0.1 MULTIPLY_SCALAR_1|strength BENEFICIAL 16762624 attack_damage effect.strength 3.0 ADD_NUMBER|instant_health BENEFICIAL 16262179|instant_damage HARMFUL 11101546|jump_boost BENEFICIAL 16646020 safe_fall_distance effect.jump_boost 1.0 ADD_NUMBER|nausea HARMFUL 5578058|regeneration BENEFICIAL 13458603|resistance BENEFICIAL 9520880|fire_resistance BENEFICIAL 16750848|water_breathing BENEFICIAL 10017472|invisibility BENEFICIAL 16185078 waypoint_transmit_range effect.waypoint_transmit_range_hide -1.0 MULTIPLY_SCALAR_1|blindness HARMFUL 2039587|night_vision BENEFICIAL 12779366|hunger HARMFUL 5797459|weakness HARMFUL 4738376 attack_damage effect.weakness -4.0 ADD_NUMBER|poison HARMFUL 8889187|wither HARMFUL 7561558|health_boost BENEFICIAL 16284963 max_health effect.health_boost 4.0 ADD_NUMBER|absorption BENEFICIAL 2445989 max_absorption effect.absorption 4.0 ADD_NUMBER|saturation BENEFICIAL 16262179|glowing NEUTRAL 9740385|levitation HARMFUL 13565951|luck BENEFICIAL 5882118 luck effect.luck 1.0 ADD_NUMBER|unluck HARMFUL 12624973 luck effect.unluck -1.0 ADD_NUMBER|slow_falling BENEFICIAL 15978425|conduit_power BENEFICIAL 1950417|dolphins_grace BENEFICIAL 8954814|bad_omen NEUTRAL 745784|hero_of_the_village BENEFICIAL 4521796|darkness HARMFUL 2696993|trial_omen NEUTRAL 1484454|raid_omen NEUTRAL 14565464|wind_charged HARMFUL 12438015|weaving HARMFUL 7891290|oozing HARMFUL 10092451|infested HARMFUL 9214860|breath_of_the_nautilus BENEFICIAL 65518|freezing HARMFUL 10415854".split("[|]")) { var w = l.split(" "); ABOUT.put(w[0], w); } }
        private String[] about() { return ABOUT.getOrDefault(key.value(), new String[]{"", "NEUTRAL", "8421504"}); }
        public Color getColor() { return Color.fromRGB(Integer.parseInt(about()[2])); }
        public Map getEffectAttributes() { var a = about(); if (a.length < 7) return Map.of(); var b = (org.bukkit.attribute.Attribute) Names.one(org.bukkit.attribute.Attribute.class, a[3]); return Map.of(b, new org.bukkit.attribute.AttributeModifier(NamespacedKey.minecraft(a[4]), Double.parseDouble(a[5]), org.bukkit.attribute.AttributeModifier.Operation.valueOf(a[6]), EquipmentSlotGroup.ANY)); } public double getAttributeModifierAmount(org.bukkit.attribute.Attribute x, int l) { var m = (org.bukkit.attribute.AttributeModifier) getEffectAttributes().get(x); if (m == null) throw new IllegalArgumentException(x + " is not present on " + key); return m.getAmount() * (l + 1); }
        public boolean bad() { return Set.of("slowness", "mining_fatigue", "instant_damage", "nausea", "blindness", "hunger", "weakness", "poison", "wither", "levitation", "unluck", "darkness", "wind_charged", "weaving", "oozing", "infested").contains(key.value()); }
        public Category getEffectCategory() { return Category.valueOf(about()[1]); }
        public String translationKey() { return "effect.minecraft." + key.value(); }
        public String getTranslationKey() { return translationKey(); }
        public int hashCode() { return key.hashCode(); }
        public boolean equals(Object o) { return o instanceof Effect e && e.key.equals(key); }
        public String toString() { return "PotionEffectType[" + key.asString() + "]"; }
    }
    static final class Rule extends BaseGameRule {
        final Key key; Rule(Key k) { key = k; }
        boolean flag() { return Tables.rules.get(key.value()) instanceof Byte; }
        public NamespacedKey getKey() { return Kinds.key(key); }
        public String getName() { return key.asString(); }
        public Class getType() { return flag() ? Boolean.class : Integer.class; }
        public String translationKey() { return "gamerule." + key.value(); }
        public String toString() { return "GameRule[" + key.value() + "]"; }
    }
    /** One with its name from before, which may say the opposite. */
    static final class OldRule extends BaseGameRule {
        final GameRule now; final Function there, back; final Class type;
        OldRule(GameRule now, Function there, Function back, Class type) { this.now = now; this.there = there; this.back = back; this.type = type; }
        public NamespacedKey getKey() { return now.getKey(); }
        public String getName() { return now.getName(); }
        public Class getType() { return type; }
        public String translationKey() { return now.translationKey(); }
    }
    static final class Happening extends BaseGameEvent { final Key key; Happening(Key k) { key = k; } public NamespacedKey getKey() { return Kinds.key(key); } public int getRange() { return 16; } public int getVibrationLevel() { return 0; } }
    static final class Building extends BaseStructure { final Key key; Building(Key k) { key = k; } public NamespacedKey getKey() { return Kinds.key(key); } }
    /** Of which kind a structure is. */
    static String sort(String n) { return n.startsWith("village") || Set.of("pillager_outpost", "bastion_remnant", "ancient_city", "trail_ruins", "trial_chambers", "abandoned_camp").contains(n) ? "jigsaw" : n.startsWith("ruined_portal") ? "ruined_portal" : n.startsWith("mineshaft") ? "mineshaft" : n.startsWith("ocean_ruin") ? "ocean_ruin" : n.startsWith("shipwreck") ? "shipwreck" : switch (n) { case "mansion" -> "woodland_mansion"; case "monument" -> "ocean_monument"; case "desert_pyramid", "jungle_pyramid" -> n.replace("jungle_pyramid", "jungle_temple"); default -> n; }; }
    static final class BuildingKind extends BaseStructureType { final Key key; BuildingKind(Key k) { key = k; } public NamespacedKey getKey() { return Kinds.key(key); } }
    static final class Horn extends BaseMusicInstrument { final Key key; Horn(Key k) { key = k; } public NamespacedKey getKey() { return Kinds.key(key); } }

    /** Damage, discs, paintings and sounds: what the lists of the data pack say about them. */
    static final class Listed extends Names.Named {
        final String list; Listed(Key k, String l) { super(k); list = l; } private Tag t() { return Light.facts.computeIfAbsent(List.of(list, key.value()), x -> Light.more("listed", new Tag().with("list", list).with("name", key.value()))); } private String word(String k, String or) { var s = t().str(k); return (s == null ? or : s).toUpperCase(Locale.ROOT); }
        public String getTranslationKey() { return list.equals("damage_type") ? "death.attack." + t().str("message_id") : list.replace("_event", "") + "." + key.namespace() + "." + key.value(); }
        public Object getDamageScaling() { return org.bukkit.damage.DamageScaling.valueOf(word("scaling", "never")); } public Object getDeathMessageType() { return org.bukkit.damage.DeathMessageType.valueOf(word("death_message_type", "default")); } public float getExhaustion() { return (float) t().dec("exhaustion", 0); } public Object getDamageEffect() { return org.bukkit.damage.DamageEffect.class.cast(effect(word("effects", "hurt"))); }
        static final Map<String, Object> effects = new java.util.concurrent.ConcurrentHashMap<>(); static Object effect(String n) { return effects.computeIfAbsent(n.toLowerCase(Locale.ROOT), k -> Light.as(org.bukkit.damage.DamageEffect.class, new Light.Body() { public Sound getSound() { return Names.one(Sound.class, switch (k) { case "thorns" -> "enchant.thorns.hit"; case "drowning" -> "entity.player.hurt_drown"; case "burning" -> "entity.player.hurt_on_fire"; case "poking" -> "entity.player.hurt_sweet_berry_bush"; case "freezing" -> "entity.player.hurt_freeze"; default -> "entity.player.hurt"; }); } public String toString() { return k; } })); }
        public Object getSound() { var s = t().get("sound_event"); return s == null ? null : Names.one(Sound.class, s instanceof Tag x ? x.str("sound_id") : s.toString()); } public Component getDescription() { return Nbt.text(t().get("description")); } public float getLengthInSeconds() { return (float) t().dec("length_in_seconds", 0); } public int getComparatorOutput() { return t().num("comparator_output", 0); }
        public int getBlockWidth() { return t().num("width", 1); } public int getBlockHeight() { return t().num("height", 1); } public int getId() { return Tables.lists.get(list).indexOf(key.value()); } public Component title() { return Nbt.text(t().get("title")); } public Component author() { return Nbt.text(t().get("author")); } public Key assetId() { return Key.key(t().str("asset_id") == null ? key.asString() : t().str("asset_id")); }
        public Key location() { return key; } public Float getFixedRange() { return null; }
    }
    static final class Attr extends Names.Named {
        Attr(Key k) { super(k); }
        static final Map<String, Double> USUAL = Map.ofEntries(Map.entry("max_health", 20.0), Map.entry("movement_speed", 0.7), Map.entry("attack_damage", 2.0), Map.entry("attack_speed", 4.0), Map.entry("follow_range", 32.0), Map.entry("jump_strength", 0.42), Map.entry("flying_speed", 0.4), Map.entry("block_break_speed", 1.0), Map.entry("block_interaction_range", 4.5), Map.entry("entity_interaction_range", 3.0), Map.entry("camera_distance", 4.0), Map.entry("gravity", 0.08), Map.entry("safe_fall_distance", 3.0), Map.entry("fall_damage_multiplier", 1.0), Map.entry("scale", 1.0), Map.entry("step_height", 0.6), Map.entry("burning_time", 1.0), Map.entry("sneaking_speed", 0.3), Map.entry("submerged_mining_speed", 0.2));
        public double getDefaultValue() { return USUAL.getOrDefault(key.value(), 0.0); }
        public String translationKey() { return "attribute.name." + key.value(); }
    }

    static final class Mark extends Names.Named {
        Mark(Key k) { super(k); }
        public byte getValue() { int i = 0; for (var t : org.bukkit.Registry.MAP_DECORATION_TYPE) { if (t.getKey().getKey().equals(key.value())) return (byte) i; i++; } return -1; }
    }

    static final class OfItem extends Names.Named {
        final Tag t; OfItem(Key k) { super(k); t = Tables.items.get(k.value()); }
        public Material asMaterial() { return Material.matchMaterial(key.value()); }
        public Object typed() { return self; } public Object typed(Class c) { return self; }
        public ItemStack createItemStack() { return createItemStack(1); }
        public ItemStack createItemStack(int n) { return new Thing(asMaterial(), n, new Tag()); }
        public ItemStack createItemStack(Consumer c) { return createItemStack(1, c); }
        public ItemStack createItemStack(int n, Consumer c) { var s = createItemStack(n); if (c != null) { var m = s.getItemMeta(); c.accept(m); s.setItemMeta(m); } return s; }
        public Class getItemMetaClass() { return Names.metas.getOrDefault(key.value(), ItemMeta.class); }
        public boolean hasBlockType() { return t.str("block") != null; }
        public Object getBlockType() { if (!hasBlockType()) throw new IllegalStateException(key.value() + " is no block"); return Names.one(BlockType.class, t.str("block")); }
        public int getMaxStackSize() { return t.num("stack", 64); }
        public short getMaxDurability() { return (short) t.num("damage", 0); }
        public boolean isEdible() { return t.on("food"); }
        public boolean isRecord() { return key.value().startsWith("music_disc_"); }
        public boolean isFuel() { return t.num("fuel", 0) > 0; } public int getBurnDuration() { return t.num("fuel", 0); }
        public boolean isCompostable() { return t.num("compost", 0) > 0; } public float getCompostChance() { if (!isCompostable()) throw new IllegalArgumentException("The item type " + key + " is not compostable"); return t.num("compost", 0) / 100f; }
        private Tag parts() { return Light.fact("item", key.value()).open("components"); }
        public Set getDefaultDataTypes() { var s = new LinkedHashSet<Object>(); parts().keySet().forEach(k -> { var o = Names.one(io.papermc.paper.datacomponent.DataComponentType.class, k); if (o != null) s.add(o); }); return s; } public boolean hasDefaultData(io.papermc.paper.datacomponent.DataComponentType c) { return parts().containsKey(Names.name(c)); }
        public Object getDefaultData(io.papermc.paper.datacomponent.DataComponentType.Valued c) { return new Thing(asMaterial(), 1, parts().copy()).getData(c); } public EquipmentSlot getEquipmentSlot() { var s = slot(); return s == null ? EquipmentSlot.HAND : s; }
        static Multimap modifiers(Object l, EquipmentSlot at) { var r = ImmutableListMultimap.builder(); for (var o : Nbt.list(l)) if (o instanceof Tag x) { var g = EquipmentSlotGroup.getByName(x.str("slot") == null ? "any" : x.str("slot")); if (at != null && !g.test(at)) continue; r.put(Names.one(org.bukkit.attribute.Attribute.class, x.str("type")), new org.bukkit.attribute.AttributeModifier(NamespacedKey.fromString(x.str("id")), x.dec("amount", 0), switch (String.valueOf(x.str("operation"))) { case "add_multiplied_base" -> org.bukkit.attribute.AttributeModifier.Operation.ADD_SCALAR; case "add_multiplied_total" -> org.bukkit.attribute.AttributeModifier.Operation.MULTIPLY_SCALAR_1; default -> org.bukkit.attribute.AttributeModifier.Operation.ADD_NUMBER; }, g)); } return r.build(); }
        public Object getCraftingRemainingItem() { return Names.one(ItemType.class, t.str("left")); }
        public Multimap getDefaultAttributeModifiers() { return modifiers(parts().get("minecraft:attribute_modifiers"), null); }
        public Multimap getDefaultAttributeModifiers(EquipmentSlot s) { return modifiers(parts().get("minecraft:attribute_modifiers"), s); }
        public boolean isEnabledByFeature(World w) { return true; }
        public ItemRarity getItemRarity() { return t.str("rarity") == null ? ItemRarity.COMMON : ItemRarity.valueOf(t.str("rarity").toUpperCase(Locale.ROOT)); }
        @Override public String translationKey() { return t.str("called") != null ? t.str("called") : (t.str("block") != null ? "block" : "item") + ".minecraft." + key.value(); }
        public EquipmentSlot slot() { return Things.slot(t.str("slot")); }
    }
    static final class OfBlock extends Names.Named {
        final Tables.Block b; OfBlock(Key k) { super(k); b = Tables.blocks.get(k.value()); }
        public Material asMaterial() { return Material.matchMaterial(key.value()); }
        public Object typed() { return self; } public Object typed(Class c) { return self; }
        public boolean hasItemType() { var i = b.t().str("item"); return i != null && !i.equals("air") || key.value().equals("air"); }
        public Object getItemType() { if (!hasItemType()) throw new IllegalStateException(key.value() + " is no item"); return Names.one(ItemType.class, b.t().str("item")); }
        public Class getBlockDataClass() { return Names.datas.getOrDefault(key.value(), BlockData.class); }
        public BlockData createBlockData() { return Blocks.data(b.first()); }
        public BlockData createBlockData(Consumer c) { var d = createBlockData(); if (c != null) c.accept(d); return d; }
        public BlockData createBlockData(String s) { return Blocks.data(State.strict(key.value() + (s == null ? "" : s))); }
        public Collection createBlockDataStates() {
            var all = new ArrayList<State>(); all.add(b.first());
            b.props().forEach((k, vs) -> { var next = new ArrayList<State>(); for (var s : all) for (var v : vs) { var c = s.copy(); c.props.put(k, v); next.add(c); } all.clear(); all.addAll(next); });
            return all.stream().map(Blocks::data).toList();
        }
        public boolean isSolid() { return b.bit(Tables.SOLID) && !key.value().matches("cobweb|bamboo_sapling|(?!.*hanging).*_sign"); }
        public boolean isFlammable() { return b.bit(Tables.BURNS); }
        public boolean isBurnable() { return b.bit(Tables.IGNITES); }
        public boolean isOccluding() { return b.is(Tables.S_CONDUCTS); }
        public boolean hasGravity() { return b.bit(Tables.FALLS) || Set.of("icicle", "pointed_dripstone", "sulfur_spike", "suspicious_gravel", "suspicious_sand").contains(key.value()); }
        public boolean hasCollision() { return b.bit(Tables.COLLIDES) || key.value().endsWith("_wall_hanging_sign") || Set.of("light", "moving_piston", "pitcher_crop", "powder_snow", "scaffolding", "snow").contains(key.value()); }
        public boolean isInteractable() { return key.value().matches(".*(chest|_door|trapdoor|fence_gate|button|lever|_bed|shulker_box|anvil|_sign|candle|cake|_shelf|furnace)|barrel|smoker|crafting_table|enchanting_table|brewing_stand|beacon|hopper|dropper|dispenser|loom|cartography_table|grindstone|smithing_table|stonecutter|jukebox|note_block|repeater|comparator|daylight_detector|bell|lectern|composter|respawn_anchor|crafter|flower_pot|potted_.*|decorated_pot|sweet_berry_bush|cave_vines.*|beehive|bee_nest|dragon_egg|command_block|.*_command_block|structure_block|jigsaw|redstone_ore|deepslate_redstone_ore|light|iron_door|iron_trapdoor|moving_piston|chiseled_bookshelf|vault|water_cauldron|cauldron|lava_cauldron|powder_snow_cauldron") && !key.value().equals("bookshelf"); }
        public float getHardness() { return (float) b.t().dec("hard", 0); }
        public float getBlastResistance() { return (float) b.t().dec("blast", 0); }
        public float getSlipperiness() { return (float) b.t().dec("slip", 0.6); }
        public boolean isAir() { return key.value().endsWith("air") && key.value().matches("air|cave_air|void_air"); }
        public boolean isEnabledByFeature(World w) { return true; }
        @Override public String translationKey() { return "block.minecraft." + key.value().replaceFirst("(^|_)wall_(?!.*wall_)", "$1"); }
    }

    /** What a potion does: effect, ticks, strength. */
    static final Map<String, String> BREWS = new HashMap<>();
    static {
        for (var l : """
            night_vision night_vision 3600 9600 -|invisibility invisibility 3600 9600 -|leaping jump_boost 3600 9600 1800:1|fire_resistance fire_resistance 3600 9600 -|swiftness speed 3600 9600 1800:1|slowness slowness 1800 4800 400:3|water_breathing water_breathing 3600 9600 -|healing instant_health 1 - 1:1|harming instant_damage 1 - 1:1
            poison poison 900 1800 432:1|regeneration regeneration 900 1800 450:1|strength strength 3600 9600 1800:1|weakness weakness 1800 4800 -|luck luck 6000 - -|slow_falling slow_falling 1800 4800 -|wind_charged wind_charged 3600 - -|weaving weaving 3600 - -|oozing oozing 3600 - -|infested infested 3600 - -|freezing freezing 900 1800 -
            """.split("[|\n]")) { var w = l.trim().split(" "); if (w.length < 5) continue; BREWS.put(w[0], w[1] + ":" + w[2] + ":0"); if (!w[3].equals("-")) BREWS.put("long_" + w[0], w[1] + ":" + w[3] + ":0"); if (!w[4].equals("-")) BREWS.put("strong_" + w[0], w[1] + ":" + w[4]); }
        BREWS.put("turtle_master", "slowness:400:3 resistance:400:2"); BREWS.put("long_turtle_master", "slowness:800:3 resistance:800:2"); BREWS.put("strong_turtle_master", "slowness:400:5 resistance:400:3");
    }
    /** A kind of screen. */
    static final class OfMenu extends Names.Named {
        OfMenu(net.kyori.adventure.key.Key k) { super(k); }
        private String bare() { return getKey().getKey(); }
        public Class getInventoryViewClass() { return Bags.VIEWS.getOrDefault(Bags.SCREENS.getOrDefault(bare(), InventoryType.CHEST), InventoryView.class); }
        public Object typed() { return self; } public Object typed(Class c) { if (!c.isAssignableFrom(getInventoryViewClass())) throw new IllegalArgumentException("Cannot type " + this + " with " + c); return self; }
        public InventoryView create(HumanEntity p) { return create(p, (Component) null); } public InventoryView create(HumanEntity p, String t) { return create(p, t == null ? null : Nbt.old(t)); }
        public InventoryView create(HumanEntity p, Component t) { var s = bare(); var type = s.startsWith("generic_9x") ? InventoryType.CHEST : s.equals("generic_3x3") ? InventoryType.DISPENSER : Bags.SCREENS.getOrDefault(s, InventoryType.CHEST); return new Bags.View(Light.body(p, People.Someone.class), new Bags.Own(null, type, type == InventoryType.CHEST ? 9 * (s.startsWith("generic_9x") ? s.charAt(s.length() - 1) - '0' : 3) : type.getDefaultSize(), t)).show(); }
        public Object builder() { return building(null); }
        private Object building(Component t) { return Light.as((Class) (bare().equals("merchant") ? org.bukkit.inventory.view.builder.MerchantInventoryViewBuilder.class : org.bukkit.inventory.view.builder.LocationInventoryViewBuilder.class), new Light.Body() { Component title = t; public Object copy() { return building(title); } public Object title(Component c) { title = c; return self; } public Object validator(java.util.function.Predicate p) { return self; } public Object checkReachable(boolean b) { return self; } public Object location(Location l) { return self; } public Object merchant(Merchant m) { return self; } public Object build(HumanEntity p) { return create(p, title); } }); }
    }
    record Brew(String name) implements PotionType.InternalPotionData {
        public List<PotionEffect> getPotionEffects() { var l = new ArrayList<PotionEffect>(); if (BREWS.containsKey(name)) for (var e : BREWS.get(name).split(" ")) { var w = e.split(":"); l.add(new PotionEffect((PotionEffectType) Names.one(PotionEffectType.class, w[0]), Integer.parseInt(w[1]), Integer.parseInt(w[2]))); } return l; }
        public PotionEffectType getEffectType() { var l = getPotionEffects(); return l.isEmpty() ? null : l.getFirst().getType(); } public boolean isInstant() { return name.endsWith("healing") || name.endsWith("harming"); } public boolean isUpgradeable() { return BREWS.containsKey("strong_" + name); } public boolean isExtendable() { return BREWS.containsKey("long_" + name); } public int getMaxLevel() { return isUpgradeable() ? 2 : 1; }
    }
}
