package voxspire;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import net.fabricmc.loader.api.FabricLoader;
import net.minecraft.client.Minecraft;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.world.item.CreativeModeTabs;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;

/**
 * Every recipe, and where things come from, read from the files of the game that is running. Nothing in here names a
 * single recipe, so it keeps fitting when the game changes.
 */
final class Codex {
    enum Way {
        CRAFT("Crafting", Items.CRAFTING_TABLE), SMELT("Furnace", Items.FURNACE), BLAST("Blast furnace", Items.BLAST_FURNACE), SMOKE("Smoker", Items.SMOKER), CAMPFIRE("Campfire", Items.CAMPFIRE),
        CUT("Stonecutter", Items.STONECUTTER), SMITH("Smithing table", Items.SMITHING_TABLE), BREW("Brewing stand", Items.BREWING_STAND);

        final String title;
        final ItemStack icon;

        Way(String title, Item icon) {
            this.title = title;
            this.icon = new ItemStack(icon);
        }
    }

    /**
     * `cells` has the things that fit for each place, or an empty list. `simple` is what the server can craft from
     * chests: a fixed result out of plain ingredients.
     */
    record Recipe(String id, Way way, int wide, List<List<ItemStack>> cells, ItemStack result, boolean simple, String note) {
        boolean large() {
            return way == Way.CRAFT && (wide > 2 || cells.size() > 4 || cells.size() > wide * 2);
        }
    }

    private static final Map<String, List<Recipe>> MAKES = new HashMap<>(), USES = new HashMap<>();
    private static final Map<String, Set<String>> SOURCES = new HashMap<>();
    private static List<ItemStack> all = List.of();
    private static volatile boolean ready, started;
    static String trouble;

    private final Map<String, List<Item>> tags = new HashMap<>();
    private final Map<String, List<Recipe>> makes = new HashMap<>(), uses = new HashMap<>();
    private final Map<String, Set<String>> sources = new HashMap<>();
    private final Map<String, Set<String>> tables = new HashMap<>();
    private final Path root;

    private Codex(Path root) {
        this.root = root;
    }

    /** Reads everything aside, once. */
    static void open() {
        if (started) return;
        started = true;
        var m = Minecraft.getInstance();
        // The game's own list of items, in the order players know from Creative.
        Map<String, ItemStack> items = new LinkedHashMap<>();
        if (CreativeModeTabs.tryRebuildTabContents(m.level.enabledFeatures(), false, m.level.registryAccess())) {
            // The Creative screen fills its search only when it makes the list itself, which it now no longer has to.
            List<ItemStack> found = List.copyOf(CreativeModeTabs.searchTab().getDisplayItems());
            var search = m.player.connection.searchTrees();
            search.updateCreativeTooltips(m.level.registryAccess(), found);
            search.updateCreativeTags(found);
        }
        for (ItemStack s : CreativeModeTabs.searchTab().getDisplayItems()) items.putIfAbsent(key(s), s.copyWithCount(1));
        all = List.copyOf(items.values());
        Thread t = new Thread(() -> {
            try {
                Path root = FabricLoader.getInstance().getModContainer("minecraft").orElseThrow().findPath("data/minecraft").orElseThrow();
                Codex c = new Codex(root);
                c.read();
                m.execute(() -> {
                    MAKES.putAll(c.makes);
                    USES.putAll(c.uses);
                    SOURCES.putAll(c.sources);
                    ready = true;
                });
            } catch (Exception | LinkageError e) {
                trouble = "The recipes of this game could not be read";
                Suite.LOG.error(trouble, e);
            }
        }, "Voxspire Suite recipes");
        t.setDaemon(true);
        t.setPriority(Thread.MIN_PRIORITY);
        t.start();
    }

    /** The list changes with the language and the server's data, so it is asked for anew in each world. */
    static void forget() {
        if (ready) started = ready = false;
        MAKES.clear();
        USES.clear();
        SOURCES.clear();
    }

    static boolean ready() {
        return ready;
    }

    static List<ItemStack> items() {
        return all;
    }

    static List<Recipe> makes(ItemStack s) {
        return MAKES.getOrDefault(key(s), List.of());
    }

    static List<Recipe> uses(ItemStack s) {
        return USES.getOrDefault(key(s), List.of());
    }

    static Collection<String> sources(ItemStack s) {
        return SOURCES.getOrDefault(key(s), Set.of());
    }

    /** Potions differ by what is in them, everything else only by its kind. */
    static String key(ItemStack s) {
        String id = BuiltInRegistries.ITEM.getKey(s.getItem()).getPath();
        PotionContents p = s.get(DataComponents.POTION_CONTENTS);
        return p == null || p.potion().isEmpty() ? id : id + "/" + p.potion().get().getRegisteredName();
    }

    static String pretty(String path) {
        String n = path.substring(path.lastIndexOf('/') + 1).replace('_', ' ');
        return n.isEmpty() ? n : n.substring(0, 1).toUpperCase(Locale.ROOT) + n.substring(1);
    }

    private static String bare(String id) {
        return id.startsWith("minecraft:") ? id.substring(10) : id;
    }

    private interface Reader {
        void read(String name, JsonObject j);
    }

    private void each(String folder, Reader r) throws IOException {
        Path dir = root.resolve(folder);
        if (!Files.isDirectory(dir)) return;
        List<Path> files;
        try (var walk = Files.walk(dir)) {
            files = walk.filter(p -> p.toString().endsWith(".json")).sorted().toList();
        }
        for (Path p : files) {
            String name = dir.relativize(p).toString().replace('\\', '/');
            try {
                r.read(name.substring(0, name.length() - 5), JsonParser.parseString(Files.readString(p, StandardCharsets.UTF_8)).getAsJsonObject());
            } catch (RuntimeException e) {
                // A single file of a new kind must not hide all the others.
                Suite.LOG.debug("Not understood: {}/{}", folder, name, e);
            }
        }
    }

    private void read() throws IOException {
        Map<String, JsonObject> raw = new HashMap<>();
        each("tags/item", raw::put);
        raw.keySet().forEach(t -> tag(t, raw, 0));
        each("recipe", this::recipe);
        Map<String, JsonObject> loot = new HashMap<>();
        each("loot_table", loot::put);
        loot.keySet().stream().sorted().forEach(n -> {
            String from = origin(n);
            if (from != null) for (String i : yields(n, loot, 0)) if (!n.equals("blocks/" + i)) source(i, from);
        });
        each("villager_trade", (name, j) -> {
            String who = name.contains("/") ? name.substring(0, name.indexOf('/')) : "villager";
            String item = bare(j.getAsJsonObject("gives").get("id").getAsString());
            source(item, "Sold by " + (who.equals("wandering_trader") ? "wandering traders" : who.replace('_', ' ') + "s") + " for " + amount(j.getAsJsonObject("wants")) + (j.has("additional_wants") ? " and " + amount(j.getAsJsonObject("additional_wants")) : ""));
        });
    }

    private static String amount(JsonObject j) {
        int n = j.has("count") && j.get("count").isJsonPrimitive() ? j.get("count").getAsInt() : 1;
        String id = bare(j.get("id").getAsString()).replace('_', ' ');
        return n + " " + id + (n > 1 && id.equals("emerald") ? "s" : "");
    }

    private void source(String item, String from) {
        sources.computeIfAbsent(item, k -> new LinkedHashSet<>()).add(from);
    }

    private List<Item> tag(String name, Map<String, JsonObject> raw, int depth) {
        List<Item> known = tags.get(name);
        if (known != null) return known;
        Set<Item> l = new LinkedHashSet<>();
        JsonObject j = raw.get(name);
        if (j != null && depth < 16) for (JsonElement e : j.getAsJsonArray("values")) {
            String v = e.isJsonObject() ? e.getAsJsonObject().get("id").getAsString() : e.getAsString();
            if (v.startsWith("#")) l.addAll(tag(bare(v.substring(1)), raw, depth + 1));
            else item(v, l);
        }
        List<Item> out = List.copyOf(l);
        tags.put(name, out);
        return out;
    }

    private static void item(String id, Collection<Item> into) {
        Identifier i = Identifier.tryParse(id);
        if (i != null && BuiltInRegistries.ITEM.containsKey(i)) into.add(BuiltInRegistries.ITEM.getValue(i));
    }

    /** One ingredient: a name, a tag, or a list of them. */
    private List<ItemStack> fits(JsonElement e) {
        Set<Item> l = new LinkedHashSet<>();
        if (e instanceof JsonArray a) a.forEach(o -> fits(o).forEach(s -> l.add(s.getItem())));
        else if (e != null && e.isJsonPrimitive()) {
            String v = e.getAsString();
            if (v.startsWith("#")) l.addAll(tags.getOrDefault(bare(v.substring(1)), List.of()));
            else item(v, l);
        }
        return l.stream().map(ItemStack::new).toList();
    }

    private static ItemStack made(JsonObject j) {
        List<Item> l = new ArrayList<>();
        item(j.get("id").getAsString(), l);
        return l.isEmpty() ? ItemStack.EMPTY : new ItemStack(l.getFirst(), j.has("count") ? j.get("count").getAsInt() : 1);
    }

    private static ItemStack potion(JsonElement item, String potion) {
        List<Item> l = new ArrayList<>();
        item(item.getAsString(), l);
        var p = BuiltInRegistries.POTION.get(Identifier.parse(potion));
        return l.isEmpty() || p.isEmpty() ? ItemStack.EMPTY : PotionContents.createItemStack(l.getFirst(), p.get());
    }

    private void recipe(String name, JsonObject j) {
        String type = bare(j.get("type").getAsString());
        switch (type) {
            case "crafting_shaped" -> {
                JsonArray rows = j.getAsJsonArray("pattern");
                JsonObject keys = j.getAsJsonObject("key");
                int wide = 0;
                for (JsonElement r : rows) wide = Math.max(wide, r.getAsString().length());
                List<List<ItemStack>> cells = new ArrayList<>();
                for (JsonElement r : rows) for (int x = 0; x < wide; x++) {
                    String s = r.getAsString();
                    char c = x < s.length() ? s.charAt(x) : ' ';
                    cells.add(c == ' ' ? List.of() : fits(keys.get("" + c)));
                }
                add(new Recipe(name, Way.CRAFT, wide, cells, made(j.getAsJsonObject("result")), true, ""), true);
            }
            case "crafting_shapeless" -> {
                List<List<ItemStack>> cells = new ArrayList<>();
                j.getAsJsonArray("ingredients").forEach(i -> cells.add(fits(i)));
                add(new Recipe(name, Way.CRAFT, cells.size() > 4 ? 3 : Math.min(2, cells.size()), cells, made(j.getAsJsonObject("result")), true, "Any order"), true);
            }
            case "crafting_transmute" -> {
                if (j.getAsJsonObject("result").has("id")) add(new Recipe(name, Way.CRAFT, 2, List.of(fits(j.get("input")), fits(j.get("material"))), made(j.getAsJsonObject("result")), false, "Keeps what is inside"), true);
            }
            // Eight arrows around a potion, for every potion there is.
            case "crafting_imbue" -> {
                List<ItemStack> outside = fits(j.get("material"));
                for (Identifier p : BuiltInRegistries.POTION.keySet().stream().sorted().toList()) {
                    ItemStack in = potion(j.get("source"), p.toString()), out = potion(j.getAsJsonObject("result").get("id"), p.toString());
                    if (in.isEmpty() || out.isEmpty()) continue;
                    out.setCount(j.getAsJsonObject("result").has("count") ? j.getAsJsonObject("result").get("count").getAsInt() : 1);
                    List<List<ItemStack>> cells = new ArrayList<>(java.util.Collections.nCopies(9, outside));
                    cells.set(4, List.of(in));
                    add(new Recipe(name, Way.CRAFT, 3, cells, out, false, ""), true);
                }
            }
            case "crafting_dye" -> add(new Recipe(name, Way.CRAFT, 2, List.of(fits(j.get("target")), fits(j.get("dye"))), made(j.getAsJsonObject("result")), false, "One or more dyes"), false);
            case "smelting", "blasting", "smoking", "campfire_cooking" -> {
                Way w = switch (type) { case "smelting" -> Way.SMELT; case "blasting" -> Way.BLAST; case "smoking" -> Way.SMOKE; default -> Way.CAMPFIRE; };
                int t = j.has("cookingtime") ? j.get("cookingtime").getAsInt() : 200;
                add(new Recipe(name, w, 1, List.of(fits(j.get("ingredient"))), made(j.getAsJsonObject("result")), false, t / 20 + " s"), true);
            }
            case "stonecutting" -> add(new Recipe(name, Way.CUT, 1, List.of(fits(j.get("ingredient"))), made(j.getAsJsonObject("result")), false, ""), true);
            case "smithing_transform" -> add(new Recipe(name, Way.SMITH, 3, List.of(fits(j.get("template")), fits(j.get("base")), fits(j.get("addition"))), made(j.getAsJsonObject("result")), false, "Keeps enchantments"), true);
            case "smithing_trim" -> {
                var base = fits(j.get("base"));
                if (!base.isEmpty()) add(new Recipe(name, Way.SMITH, 3, List.of(fits(j.get("template")), base, fits(j.get("addition"))), base.getFirst(), false, "A trim for armor"), false);
            }
            case "brewing" -> {
                JsonObject in = j.getAsJsonObject("input"), out = j.getAsJsonObject("output");
                if (!in.has("potion_contents") || !in.getAsJsonObject("potion_contents").get("potions").isJsonPrimitive()) return;
                ItemStack from = potion(in.get("item"), in.getAsJsonObject("potion_contents").get("potions").getAsString());
                ItemStack to = potion(out.get("id"), out.getAsJsonObject("components").getAsJsonObject("minecraft:potion_contents").get("potion").getAsString());
                add(new Recipe(name, Way.BREW, 2, List.of(List.of(from), fits(j.getAsJsonObject("reagent").get("item"))), to, false, "Three bottles at once"), true);
            }
            default -> {}
        }
    }

    private void add(Recipe r, boolean makes) {
        if (r.result.isEmpty() || r.cells.stream().allMatch(List::isEmpty)) return;
        if (makes) this.makes.computeIfAbsent(key(r.result), k -> new ArrayList<>()).add(r);
        Set<String> seen = new LinkedHashSet<>();
        r.cells.forEach(c -> c.forEach(s -> seen.add(key(s))));
        seen.forEach(k -> uses.computeIfAbsent(k, i -> new ArrayList<>()).add(r));
    }

    /** Where a table of loot is used, in words, or null if it says nothing to players. */
    private static String origin(String n) {
        String first = n.contains("/") ? n.substring(0, n.indexOf('/')) : n, last = pretty(n);
        String[] parts = n.split("/");
        String group = parts.length > 2 ? pretty(parts[1]) : "";
        return switch (first) {
            case "blocks" -> "Break " + last.toLowerCase(Locale.ROOT);
            case "entities" -> "Dropped by " + (group.isEmpty() ? last : group).toLowerCase(Locale.ROOT);
            case "chests" -> n.startsWith("chests/village/") ? "Chests in villages: " + last.replace("Village ", "") : "Chests: " + (group.isEmpty() ? last : group.toLowerCase(Locale.ROOT)).toLowerCase(Locale.ROOT);
            case "archaeology", "brush" -> "Brushing: " + last.toLowerCase(Locale.ROOT);
            case "shearing", "harvest", "carve" -> pretty(first) + ": " + (group.isEmpty() ? last : group).toLowerCase(Locale.ROOT);
            case "charged_creeper" -> "Mobs killed by a charged creeper";
            case "barrels", "pots", "dispensers", "spawners" -> pretty(first) + ": " + (group.isEmpty() ? last : group).toLowerCase(Locale.ROOT);
            case "gameplay" -> n.startsWith("gameplay/fishing") ? "Fishing" : n.startsWith("gameplay/hero_of_the_village/") ? "Gifts after a raid" : last;
            default -> null;
        };
    }

    /** Everything a table can give, with the tables it refers to. */
    private Set<String> yields(String n, Map<String, JsonObject> loot, int depth) {
        Set<String> known = tables.get(n);
        if (known != null) return known;
        Set<String> l = new LinkedHashSet<>();
        if (loot.get(n) != null && depth < 8) gather(loot.get(n), l, loot, depth);
        tables.put(n, l);
        return l;
    }

    private void gather(JsonElement e, Set<String> into, Map<String, JsonObject> loot, int depth) {
        if (e instanceof JsonArray a) a.forEach(o -> gather(o, into, loot, depth));
        if (!(e instanceof JsonObject o)) return;
        String type = o.has("type") && o.get("type").isJsonPrimitive() ? bare(o.get("type").getAsString()) : "";
        if (type.equals("item") && o.has("name")) into.add(bare(o.get("name").getAsString()));
        else if (type.equals("tag") && o.has("name")) tags.getOrDefault(bare(o.get("name").getAsString()), List.of()).forEach(i -> into.add(BuiltInRegistries.ITEM.getKey(i).getPath()));
        else if (type.equals("loot_table") && o.has("value") && o.get("value").isJsonPrimitive()) into.addAll(yields(bare(o.get("value").getAsString()), loot, depth + 1));
        for (String k : new String[] { "pools", "entries", "children", "value" }) if (o.has(k)) gather(o.get(k), into, loot, depth);
    }
}
