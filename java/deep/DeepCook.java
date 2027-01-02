package light;

import java.util.*;
import net.minecraft.world.item.crafting.*;
import org.bukkit.NamespacedKey;

/** Recipes that plugins put into Mojang's own list, or take out of it, come to Voxspire as well. */
final class DeepCook {
    private static Map<NamespacedKey, RecipeHolder<?>> known;
    /** Some put all of them in anew, and most are what they were. */
    private static boolean same(RecipeHolder<?> a, RecipeHolder<?> b) {
        if (a.value() == b.value()) return true; if (a.value().getClass() != b.value().getClass()) return false;
        try { var x = Recipe.DIRECT_CODEC.encodeStart(Deep.ops, a.value()).result(); return x.isPresent() && x.equals(Recipe.DIRECT_CODEC.encodeStart(Deep.ops, b.value()).result()); } catch (RuntimeException e) { return false; }
    }
    static void look() { look(Deep.managers.getRecipeManager()); }
    static synchronized void look(RecipeManager m) {
        if (Deep.managers == null || m != Deep.managers.getRecipeManager()) return;
        var now = new LinkedHashMap<NamespacedKey, RecipeHolder<?>>(); for (var r : m.recipes.values()) { var n = r.id().identifier(); now.put(new NamespacedKey(n.getNamespace(), n.getPath()), r); }
        var before = known; known = now; if (before == null) return;
        before.forEach((k, r) -> { var n = now.get(k); if (n != null && (same(r, n) || n.toBukkitRecipe() instanceof org.bukkit.inventory.ComplexRecipe)) now.put(k, r); else if (n != r) Cook.remove(k); });
        now.forEach((k, r) -> { if (before.get(k) != r) try { Cook.add(r.toBukkitRecipe()); } catch (RuntimeException | LinkageError e) { Light.log.log(java.util.logging.Level.WARNING, "the recipe " + k + " of a plugin cannot be used", e); } });
    }
}
