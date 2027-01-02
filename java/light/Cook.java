package light;

import com.google.gson.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import org.bukkit.*;
import org.bukkit.inventory.*;
import org.bukkit.inventory.recipe.*;

/** Recipes: those of the game, which are only read when a plugin wants them, and those of plugins. */
final class Cook {
    /** What becomes of something over a fire of this kind. */
    static CookingRecipe<?> over(ItemStack from, Class<?> c) { for (var i = Bukkit.recipeIterator(); i.hasNext(); ) if (i.next() instanceof CookingRecipe<?> r && c.isInstance(r) && r.getInputChoice().test(from)) return r; return null; }

    /** Null for one of the game that was not looked at yet. */
    private static Map<NamespacedKey, Object> all;
    private static final Map<NamespacedKey, Recipe> own = new LinkedHashMap<>();
    private static final Set<NamespacedKey> gone = new HashSet<>();

    private static synchronized Map<NamespacedKey, Object> all() {
        if (all != null) return all;
        var m = new LinkedHashMap<NamespacedKey, Object>(); var t = Light.more("recipes", new Tag()).get("text");
        if (t instanceof byte[] b) for (var l : new String(b, StandardCharsets.UTF_8).split("\n")) { int i = l.indexOf('\t'); if (i > 0) m.put(NamespacedKey.minecraft(l.substring(0, i)), l.substring(i + 1)); }
        return all = m;
    }
    private static Recipe read(NamespacedKey k) {
        var o = all().get(k); if (o == null || gone.contains(k)) return null; if (o instanceof Recipe r) return r;
        Recipe r; try { r = read(k, JsonParser.parseString((String) o).getAsJsonObject()); } catch (RuntimeException e) { Light.log.log(java.util.logging.Level.WARNING, "the recipe " + k + " cannot be read", e); r = null; }
        if (r != null) all.put(k, r); return r;
    }
    private static String text(JsonObject j, String k) { return j.has(k) ? j.get(k).getAsString() : ""; }
    private static float num(JsonObject j, String k, float or) { return j.has(k) ? j.get(k).getAsFloat() : or; }
    private static ItemStack result(JsonElement j) { if (j == null) return new Thing(Material.AIR, 0, new Tag()); if (j.isJsonPrimitive()) return Thing.read(new Tag().with("id", j.getAsString())); return Thing.read((Tag) Nbt.parse(j.toString())); }
    private static RecipeChoice choice(JsonElement j) {
        if (j == null) return RecipeChoice.empty(); var l = new LinkedHashSet<Material>();
        for (var e : j.isJsonArray() ? j.getAsJsonArray().asList() : List.of(j)) { var s = e.getAsString(); if (s.startsWith("#")) Tables.tagged("item", s.substring(1)).forEach(n -> l.add(Material.matchMaterial(n))); else l.add(Material.matchMaterial(s)); }
        l.remove(null); return l.isEmpty() ? RecipeChoice.empty() : new RecipeChoice.MaterialChoice(List.copyOf(l));
    }
    private static Recipe read(NamespacedKey k, JsonObject j) {
        var kind = text(j, "type").replace("minecraft:", ""); var group = text(j, "group"); int time = (int) num(j, "cookingtime", kind.equals("smelting") ? 200 : 100); float xp = num(j, "experience", 0);
        if (kind.startsWith("crafting_sh")) {
            var c = CraftingBookCategory.MISC; for (var x : CraftingBookCategory.values()) if (x.name().equalsIgnoreCase(text(j, "category"))) c = x;
            if (kind.equals("crafting_shapeless")) { var r = new ShapelessRecipe(k, result(j.get("result"))); for (var i : j.getAsJsonArray("ingredients")) r.addIngredient(choice(i)); r.setGroup(group); r.setCategory(c); return r; }
            var r = new ShapedRecipe(k, result(j.get("result"))); var rows = new ArrayList<String>(); j.getAsJsonArray("pattern").forEach(x -> rows.add(x.getAsString())); r.shape(rows.toArray(String[]::new)); j.getAsJsonObject("key").entrySet().forEach(e -> r.setIngredient(e.getKey().charAt(0), choice(e.getValue()))); r.setGroup(group); r.setCategory(c); return r;
        }
        CookingRecipe<?> oven = switch (kind) {
            case "smelting" -> new FurnaceRecipe(k, result(j.get("result")), choice(j.get("ingredient")), xp, time); case "blasting" -> new BlastingRecipe(k, result(j.get("result")), choice(j.get("ingredient")), xp, time);
            case "smoking" -> new SmokingRecipe(k, result(j.get("result")), choice(j.get("ingredient")), xp, time); case "campfire_cooking" -> new CampfireRecipe(k, result(j.get("result")), choice(j.get("ingredient")), xp, time); default -> null;
        };
        if (oven != null) { oven.setGroup(group); for (var x : CookingBookCategory.values()) if (x.name().equalsIgnoreCase(text(j, "category"))) oven.setCategory(x); return oven; }
        return switch (kind) {
            case "stonecutting" -> new StonecuttingRecipe(k, result(j.get("result")), choice(j.get("ingredient")));
            case "smithing_transform" -> new SmithingTransformRecipe(k, result(j.get("result")), choice(j.get("template")), choice(j.get("base")), choice(j.get("addition")));
            case "smithing_trim" -> new SmithingTrimRecipe(k, choice(j.get("template")), choice(j.get("base")), choice(j.get("addition")), Names.one(org.bukkit.inventory.meta.trim.TrimPattern.class, text(j, "pattern")));
            case "crafting_transmute" -> { var made = result(j.get("result")); yield new TransmuteRecipe(k, made.isEmpty() ? Material.FILLED_MAP : made.getType(), choice(j.get("input")), choice(j.get("material"))); }
            default -> Light.as(ComplexRecipe.class, new Light.Body() { Object same() { return k; } public NamespacedKey getKey() { return k; } public ItemStack getResult() { return new Thing(Material.AIR, 0, new Tag()); } public String toString() { return k.toString(); } });
        };
    }

    // ---- those of plugins ----
    private static Tag cell(RecipeChoice c) {
        if (c instanceof RecipeChoice.ExactChoice e) return new Tag().with("exact", true).with("items", new ArrayList<Object>(e.getChoices().stream().map(i -> Thing.of(i).tag()).toList()));
        if (c instanceof RecipeChoice.MaterialChoice m) return new Tag().with("items", new ArrayList<Object>(m.getChoices().stream().map(i -> new Tag().with("id", i.getKey().toString()).with("count", 1)).toList()));
        if (c instanceof RecipeChoice.ItemTypeChoice t) return new Tag().with("items", new ArrayList<Object>(t.itemTypes().values().stream().map(i -> new Tag().with("id", i.key().asString()).with("count", 1)).toList()));
        return new Tag();
    }
    private static Tag tag(NamespacedKey k, Recipe r) {
        var t = new Tag().with("key", k.toString()).with("result", Thing.of(r.getResult()).tag()); List<Tag> cells;
        switch (r) {
            case ShapedRecipe s -> { var rows = s.getShape(); int w = rows.length == 0 ? 0 : rows[0].length(); t.with("way", "shaped").with("width", w).with("height", rows.length); cells = new ArrayList<>(); for (var row : rows) for (char c : row.toCharArray()) cells.add(cell(s.getChoiceMap().get(c))); }
            case ShapelessRecipe s -> { t.with("way", "loose"); cells = s.getChoiceList().stream().map(Cook::cell).toList(); }
            case TransmuteRecipe s -> { t.with("way", "loose"); cells = List.of(cell(s.getInput()), cell(s.getMaterial())); }
            case CookingRecipe<?> c -> { t.with("way", c instanceof BlastingRecipe ? "blasting" : c instanceof SmokingRecipe ? "smoking" : c instanceof CampfireRecipe ? "campfire" : "smelting").with("time", c.getCookingTime()).with("xp", c.getExperience()); cells = List.of(cell(c.getInputChoice())); }
            case SmithingTransformRecipe s -> { t.with("way", "forge"); cells = List.of(cell(s.getTemplate()), cell(s.getBase()), cell(s.getAddition())); }
            case SmithingTrimRecipe s -> { t.with("way", "trim").with("pattern", s.getTrimPattern().getKey().toString()).with("result", null); cells = List.of(cell(s.getTemplate()), cell(s.getBase()), cell(s.getAddition())); }
            case StonecuttingRecipe s -> { t.with("way", "cut"); cells = List.of(cell(s.getInputChoice())); }
            default -> { return null; }
        }
        switch (r) { case CraftingRecipe c -> t.with("group", c.getGroup()).with("category", c.getCategory().name().toLowerCase(Locale.ROOT)); case CookingRecipe<?> c -> t.with("group", c.getGroup()).with("category", c.getCategory().name().toLowerCase(Locale.ROOT)); default -> { } }
        return t.with("cells", new ArrayList<Object>(cells));
    }
    static boolean add(Recipe r) {
        if (!(r instanceof Keyed x)) throw new IllegalArgumentException("a recipe needs a key"); var k = x.getKey(); if (has(k)) return false;
        var t = tag(k, r); if (t == null) { Light.log.warning("recipes of the kind " + r.getClass().getSimpleName() + " do nothing yet in light mode: " + k); } else Light.more("add recipe", t);
        own.put(k, r); return true;
    }
    static boolean has(NamespacedKey k) { return own.containsKey(k) || !gone.contains(k) && all().containsKey(k); }
    static Recipe get(NamespacedKey k) { return own.containsKey(k) ? own.get(k) : read(k); }
    static boolean remove(NamespacedKey k) { if (!has(k)) return false; if (own.remove(k) == null) gone.add(k); Light.more("remove recipe", new Tag().with("key", k.toString())); return true; }
    static List<Recipe> list() { var l = new ArrayList<Recipe>(); for (var k : List.copyOf(all().keySet())) { var r = read(k); if (r != null && !own.containsKey(k)) l.add(r); } l.addAll(own.values()); return l; }
    static List<Recipe> of(ItemStack i) { return list().stream().filter(r -> r.getResult().getType() == i.getType()).toList(); }
    static Iterator<Recipe> iterator() { var i = list().iterator(); return new Iterator<>() { Recipe last; public boolean hasNext() { return i.hasNext(); } public Recipe next() { return last = i.next(); } public void remove() { Cook.remove(((Keyed) last).getKey()); } }; }
    static void clear() { all(); gone.addAll(all.keySet()); own.clear(); Light.more("reset recipes", new Tag().with("empty", true)); }
    static void reset() { gone.clear(); own.clear(); Light.more("reset recipes", new Tag()); }

    // ---- crafting ----
    private static Tag made(ItemStack[] grid) { var l = new ArrayList<Object>(); for (var i : grid) l.add(i == null || i.isEmpty() ? new Tag() : Thing.of(i).tag()); return Light.more("craft", new Tag().with("grid", l)); }
    static Recipe by(ItemStack[] grid) { var k = made(grid).str("key"); return k == null ? null : get(k.contains(":") ? NamespacedKey.fromString(k) : NamespacedKey.minecraft(k)); }
    static ItemStack result(ItemStack[] grid) { return Thing.read(made(grid).tag("item")); }
}
