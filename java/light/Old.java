package light;

import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import org.objectweb.asm.*;

/** Plugins made for older versions of the interface: names that have changed since, and classes that are interfaces now. */
final class Old {
    private static final Map<String, Map<String, String>> NAMES = new HashMap<>();
    static {
        add("enchantments/Enchantment", "PROTECTION_ENVIRONMENTAL>PROTECTION PROTECTION_FIRE>FIRE_PROTECTION PROTECTION_FALL>FEATHER_FALLING PROTECTION_EXPLOSIONS>BLAST_PROTECTION PROTECTION_PROJECTILE>PROJECTILE_PROTECTION OXYGEN>RESPIRATION WATER_WORKER>AQUA_AFFINITY DAMAGE_ALL>SHARPNESS DAMAGE_UNDEAD>SMITE DAMAGE_ARTHROPODS>BANE_OF_ARTHROPODS LOOT_BONUS_MOBS>LOOTING DIG_SPEED>EFFICIENCY DURABILITY>UNBREAKING LOOT_BONUS_BLOCKS>FORTUNE ARROW_DAMAGE>POWER ARROW_KNOCKBACK>PUNCH ARROW_FIRE>FLAME ARROW_INFINITE>INFINITY LUCK>LUCK_OF_THE_SEA");
        add("potion/PotionEffectType", "SLOW>SLOWNESS FAST_DIGGING>HASTE SLOW_DIGGING>MINING_FATIGUE INCREASE_DAMAGE>STRENGTH HEAL>INSTANT_HEALTH HARM>INSTANT_DAMAGE JUMP>JUMP_BOOST CONFUSION>NAUSEA DAMAGE_RESISTANCE>RESISTANCE");
        add("potion/PotionType", "UNCRAFTABLE>MUNDANE JUMP>LEAPING SPEED>SWIFTNESS INSTANT_HEAL>HEALING INSTANT_DAMAGE>HARMING REGEN>REGENERATION");
        add("Particle", "EXPLOSION_NORMAL>POOF EXPLOSION_LARGE>EXPLOSION EXPLOSION_HUGE>EXPLOSION_EMITTER FIREWORKS_SPARK>FIREWORK WATER_BUBBLE>BUBBLE WATER_SPLASH>SPLASH WATER_WAKE>FISHING SUSPENDED>UNDERWATER SUSPENDED_DEPTH>UNDERWATER CRIT_MAGIC>ENCHANTED_HIT SMOKE_NORMAL>SMOKE SMOKE_LARGE>LARGE_SMOKE SPELL>EFFECT SPELL_INSTANT>INSTANT_EFFECT SPELL_MOB>ENTITY_EFFECT SPELL_MOB_AMBIENT>ENTITY_EFFECT SPELL_WITCH>WITCH DRIP_WATER>DRIPPING_WATER DRIP_LAVA>DRIPPING_LAVA VILLAGER_ANGRY>ANGRY_VILLAGER VILLAGER_HAPPY>HAPPY_VILLAGER TOWN_AURA>MYCELIUM ENCHANTMENT_TABLE>ENCHANT REDSTONE>DUST SNOWBALL>SNOWFLAKE SNOW_SHOVEL>SNOWFLAKE ITEM_SNOWBALL>SNOWFLAKE SLIME>ITEM_SLIME ITEM_CRACK>ITEM BLOCK_CRACK>BLOCK BLOCK_DUST>BLOCK WATER_DROP>RAIN MOB_APPEARANCE>ELDER_GUARDIAN TOTEM>TOTEM_OF_UNDYING GUST_EMITTER>GUST_EMITTER_LARGE GUST_DUST>SMALL_GUST LEGACY_BLOCK_CRACK>BLOCK LEGACY_BLOCK_DUST>BLOCK LEGACY_FALLING_DUST>FALLING_DUST");
        add("attribute/Attribute", "HORSE_JUMP_STRENGTH>JUMP_STRENGTH ZOMBIE_SPAWN_REINFORCEMENTS>SPAWN_REINFORCEMENTS");
        for (var a : "MAX_HEALTH FOLLOW_RANGE KNOCKBACK_RESISTANCE MOVEMENT_SPEED FLYING_SPEED ATTACK_DAMAGE ATTACK_KNOCKBACK ATTACK_SPEED ARMOR ARMOR_TOUGHNESS FALL_DAMAGE_MULTIPLIER LUCK MAX_ABSORPTION SAFE_FALL_DISTANCE SCALE STEP_HEIGHT GRAVITY JUMP_STRENGTH BURNING_TIME EXPLOSION_KNOCKBACK_RESISTANCE MOVEMENT_EFFICIENCY OXYGEN_BONUS WATER_MOVEMENT_EFFICIENCY".split(" ")) add("attribute/Attribute", "GENERIC_" + a + ">" + a);
        for (var a : "BLOCK_INTERACTION_RANGE ENTITY_INTERACTION_RANGE BLOCK_BREAK_SPEED MINING_EFFICIENCY SNEAKING_SPEED SUBMERGED_MINING_SPEED SWEEPING_DAMAGE_RATIO".split(" ")) add("attribute/Attribute", "PLAYER_" + a + ">" + a);
        add("entity/EntityType", "DROPPED_ITEM>ITEM LEASH_HITCH>LEASH_KNOT ENDER_SIGNAL>EYE_OF_ENDER THROWN_EXP_BOTTLE>EXPERIENCE_BOTTLE PRIMED_TNT>TNT FIREWORK>FIREWORK_ROCKET MINECART_COMMAND>COMMAND_BLOCK_MINECART MINECART_CHEST>CHEST_MINECART MINECART_FURNACE>FURNACE_MINECART MINECART_TNT>TNT_MINECART MINECART_HOPPER>HOPPER_MINECART MINECART_MOB_SPAWNER>SPAWNER_MINECART MUSHROOM_COW>MOOSHROOM SNOWMAN>SNOW_GOLEM ENDER_CRYSTAL>END_CRYSTAL FISHING_HOOK>FISHING_BOBBER LIGHTNING>LIGHTNING_BOLT BOAT>OAK_BOAT CHEST_BOAT>OAK_CHEST_BOAT POTION>SPLASH_POTION PIG_ZOMBIE>ZOMBIFIED_PIGLIN");
        add("inventory/ItemFlag", "HIDE_POTION_EFFECTS>HIDE_ADDITIONAL_TOOLTIP HIDE_ITEM_SPECIFICS>HIDE_ADDITIONAL_TOOLTIP");
        add("map/MapCursor$Type", "WHITE_POINTER>PLAYER GREEN_POINTER>FRAME RED_POINTER>RED_MARKER BLUE_POINTER>BLUE_MARKER WHITE_CROSS>TARGET_X RED_MARKER>TARGET_POINT WHITE_CIRCLE>PLAYER_OFF_MAP SMALL_WHITE_CIRCLE>PLAYER_OFF_LIMITS TEMPLE>MONUMENT");
        add("Material", "GRASS>SHORT_GRASS SCUTE>TURTLE_SCUTE CHAIN>IRON_CHAIN");
        add("block/Biome", "THE_VOID>THE_VOID NETHER>NETHER_WASTES MOUNTAINS>WINDSWEPT_HILLS SNOWY_TUNDRA>SNOWY_PLAINS JUNGLE_EDGE>SPARSE_JUNGLE STONE_SHORE>STONY_SHORE GIANT_TREE_TAIGA>OLD_GROWTH_PINE_TAIGA GIANT_SPRUCE_TAIGA>OLD_GROWTH_SPRUCE_TAIGA TALL_BIRCH_FOREST>OLD_GROWTH_BIRCH_FOREST WOODED_MOUNTAINS>WINDSWEPT_FOREST GRAVELLY_MOUNTAINS>WINDSWEPT_GRAVELLY_HILLS SHATTERED_SAVANNA>WINDSWEPT_SAVANNA WOODED_BADLANDS_PLATEAU>WOODED_BADLANDS");
    }
    private static void add(String of, String all) { var m = NAMES.computeIfAbsent("org/bukkit/" + of, k -> new HashMap<>()); for (var p : all.split(" ")) { var kv = p.split(">"); m.putIfAbsent(kv[0], kv[1]); } }

    private static final Map<String, Optional<Class<?>>> known = new ConcurrentHashMap<>();
    private static Class<?> known(String c) { return known.computeIfAbsent(c, k -> { try { return Optional.of(Class.forName(k.replace('/', '.'), false, Old.class.getClassLoader())); } catch (Throwable t) { return Optional.empty(); } }).orElse(null); }
    private static boolean theirs(String c) { return c.startsWith("org/bukkit/") || c.startsWith("io/papermc/paper/") || c.startsWith("com/destroystokyo/paper/") || c.startsWith("net/kyori/adventure/"); }
    private static final Map<String, String> fields = new ConcurrentHashMap<>();
    /** What a field is called now. */
    private static String field(String c, String n) {
        if (!theirs(c)) return n;
        return fields.computeIfAbsent(c + " " + n, k -> {
            var k2 = known(c); if (k2 == null) return n; try { k2.getField(n); return n; } catch (NoSuchFieldException | LinkageError e) { }
            var now = NAMES.getOrDefault(c, Map.of()).get(n); if (now == null && c.equals("org/bukkit/Material")) now = "LEGACY_" + n; if (now == null) return n;
            try { k2.getField(now); return now; } catch (NoSuchFieldException | LinkageError e) { return n; }
        });
    }
    static String now(String c, String n) { return n == null ? null : NAMES.getOrDefault(c, Map.of()).containsKey(n.toUpperCase(Locale.ROOT)) ? field(c, n.toUpperCase(Locale.ROOT)) : n; }
    private static boolean named(String c, String m, String d) { return NAMES.containsKey(c) && d.startsWith("(Ljava/lang/String;)") && (m.equals("valueOf") || m.equals("getByName") || m.equals("getMaterial") || m.equals("matchMaterial") || m.equals("fromName")); }

    /** What loads a plugin with Paper, which some ask for by name. */
    private static final String LOADER = "io.papermc.paper.plugin.entrypoint.classloader.PaperPluginClassLoader";
    private static final String CRAFTED = "org/bukkit/craftbukkit/inventory/CraftItemStack";
    private static final String AGENT = "java/lang/instrument/Instrumentation", APPEND = "appendToSystemClassLoaderSearch", LOOKUP = "java/lang/invoke/MethodHandles$Lookup";
    static byte[] fit(byte[] b) {
        ClassReader r; try { r = new ClassReader(b); } catch (IllegalArgumentException e) { return b; }
        var buf = new char[r.getMaxStringLength()]; boolean odd = false, digs = false;
        for (int i = 1; i < r.getItemCount() && !odd; i++) {
            int at = r.getItem(i); if (at == 0) continue; int tag = b[at - 1]; if (tag == 7 && Light.deep != null && CRAFTED.equals(r.readUTF8(at, buf))) { odd = true; break; } if (tag == 8) { var t = r.readUTF8(at, buf); if (LOADER.equals(t)) { odd = true; break; } if (Light.deep != null && t.equals("ucp")) { odd = digs = true; break; } } if (tag < 9 || tag > 11) continue;
            var c = r.readClass(at, buf); if (Light.deep != null && (LOOKUP.equals(c) && r.readUTF8(r.getItem(r.readUnsignedShort(at + 2)), buf).equals("defineHiddenClass") || AGENT.equals(c) && r.readUTF8(r.getItem(r.readUnsignedShort(at + 2)), buf).equals(APPEND))) { odd = true; break; } if (c == null || !theirs(c)) continue; int nt = r.getItem(r.readUnsignedShort(at + 2)); var n = r.readUTF8(nt, buf);
            if (tag == 9) odd = !field(c, n).equals(n); else { var k = known(c); odd = k != null && k.isInterface() != (tag == 11) || named(c, n, r.readUTF8(nt + 2, buf)); }
        }
        if (!odd) return b;
        var w = new ClassWriter(0); boolean dug = digs;
        r.accept(new ClassVisitor(Opcodes.ASM9, w) {
            @Override public MethodVisitor visitMethod(int a, String n, String d, String s, String[] e) {
                return new MethodVisitor(Opcodes.ASM9, super.visitMethod(a, n, d, s, e)) {
                    boolean more;
                    @Override public void visitLdcInsn(Object o) { super.visitLdcInsn(LOADER.equals(o) ? Plugins.Jar.class.getName() : o); }
                    // What we hand out as an item becomes one of Paper's own where a plugin insists on it.
                    @Override public void visitTypeInsn(int op, String t) { if (Light.deep != null && t.equals(CRAFTED) && (op == Opcodes.CHECKCAST || op == Opcodes.INSTANCEOF)) super.visitMethodInsn(Opcodes.INVOKESTATIC, "light/Shared", "crafted", "(Ljava/lang/Object;)Ljava/lang/Object;", false); super.visitTypeInsn(op, t); }
                    @Override public void visitFieldInsn(int op, String c, String n, String d) { super.visitFieldInsn(op, c, field(c, n), d); }
                    @Override public void visitMethodInsn(int op, String c, String n, String d, boolean itf) {
                        // It is about to put a jar where Java itself keeps its own.
                        if (dug && c.equals("java/net/URI") && n.equals("toURL")) { super.visitMethodInsn(op, c, n, d, itf); super.visitMethodInsn(Opcodes.INVOKESTATIC, "light/DeepFields", "fitted", "(Ljava/net/URL;)Ljava/net/URL;", false); return; }
                        if (c.equals(AGENT) && n.equals(APPEND) && Light.deep != null) { super.visitMethodInsn(Opcodes.INVOKESTATIC, "light/DeepFields", "append", "(L" + AGENT + ";" + d.substring(1), false); return; }
                        if (c.equals(LOOKUP) && n.equals("defineHiddenClass") && Light.deep != null) { super.visitMethodInsn(Opcodes.INVOKESTATIC, "light/DeepFields", "hidden", "(L" + LOOKUP + ";" + d.substring(1), false); return; }
                        if (theirs(c)) {
                            var k = known(c); if (k != null && k.isInterface() != itf) { itf = k.isInterface(); if (itf && op == Opcodes.INVOKEVIRTUAL) op = Opcodes.INVOKEINTERFACE; else if (!itf && op == Opcodes.INVOKEINTERFACE) op = Opcodes.INVOKEVIRTUAL; }
                            if (op == Opcodes.INVOKESTATIC && named(c, n, d) && d.indexOf(')') == "(Ljava/lang/String;".length()) { more = true; super.visitLdcInsn(c); super.visitMethodInsn(Opcodes.INVOKESTATIC, "light/Shared", "now", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", false); }
                        }
                        super.visitMethodInsn(op, c, n, d, itf);
                    }
                    @Override public void visitInvokeDynamicInsn(String n, String d, Handle h, Object... a) { for (int i = 0; i < a.length; i++) if (a[i] instanceof Handle x) a[i] = fit(x); super.visitInvokeDynamicInsn(n, d, h, a); }
                    @Override public void visitMaxs(int s, int l) { super.visitMaxs(more ? s + 1 : s, l); }
                };
            }
        }, 0);
        return w.toByteArray();
    }
    /** `Player::getName` and the like. */
    private static Handle fit(Handle h) {
        if (!theirs(h.getOwner())) return h; int t = h.getTag(); if (t <= Opcodes.H_PUTSTATIC) return new Handle(t, h.getOwner(), field(h.getOwner(), h.getName()), h.getDesc(), h.isInterface());
        var k = known(h.getOwner()); if (k == null || k.isInterface() == h.isInterface()) return h; return new Handle(k.isInterface() && t == Opcodes.H_INVOKEVIRTUAL ? Opcodes.H_INVOKEINTERFACE : !k.isInterface() && t == Opcodes.H_INVOKEINTERFACE ? Opcodes.H_INVOKEVIRTUAL : t, h.getOwner(), h.getName(), h.getDesc(), k.isInterface());
    }
}
