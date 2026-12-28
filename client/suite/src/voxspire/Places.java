package voxspire;

import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;

/** What the server remembers for the player: waystones they know, and structures they have been in. */
final class Places {
    record Stone(int id, String name, String world, int x, int y, int z, boolean mine) {}

    record Seen(String kind, String world, int x, int z) {
        String name() {
            String n = kind.replace('_', ' ');
            for (String p : new String[] { "village ", "ocean ruin ", "ruined portal ", "shipwreck ", "mineshaft " }) if (n.startsWith(p)) n = p.strip();
            return n.substring(0, 1).toUpperCase(Locale.ROOT) + n.substring(1);
        }
    }

    static List<Stone> stones = List.of();
    static List<Seen> seen = List.of();
    private static final Map<String, ItemStack> ICONS = new HashMap<>();
    static final ItemStack STONE = new ItemStack(Items.LODESTONE);

    private Places() {}

    static void forget() {
        stones = List.of();
        seen = List.of();
    }

    static ItemStack icon(String kind) {
        return ICONS.computeIfAbsent(kind, k -> new ItemStack(item(k)));
    }

    private static Item item(String k) {
        if (k.startsWith("village")) return Items.BELL;
        if (k.startsWith("ruined_portal")) return Items.CRYING_OBSIDIAN;
        if (k.startsWith("mineshaft")) return Items.RAIL;
        if (k.startsWith("shipwreck")) return Items.OAK_BOAT;
        if (k.startsWith("ocean_ruin")) return Items.MOSSY_STONE_BRICKS;
        return switch (k) {
            case "stronghold" -> Items.ENDER_EYE;
            case "monument" -> Items.PRISMARINE_BRICKS;
            case "mansion" -> Items.DARK_OAK_LOG;
            case "pillager_outpost" -> Items.CROSSBOW;
            case "desert_pyramid" -> Items.CHISELED_SANDSTONE;
            case "jungle_pyramid" -> Items.MOSSY_COBBLESTONE;
            case "igloo" -> Items.SNOW_BLOCK;
            case "swamp_hut" -> Items.CAULDRON;
            case "buried_treasure" -> Items.HEART_OF_THE_SEA;
            case "ancient_city" -> Items.SCULK_SHRIEKER;
            case "trail_ruins" -> Items.BRUSH;
            case "trial_chambers" -> Items.TRIAL_KEY;
            case "fortress" -> Items.NETHER_BRICKS;
            case "bastion_remnant" -> Items.GILDED_BLACKSTONE;
            case "end_city" -> Items.PURPUR_BLOCK;
            default -> Items.FILLED_MAP;
        };
    }
}
