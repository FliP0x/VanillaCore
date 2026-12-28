import io.netty.buffer.Unpooled;
import java.nio.file.*;
import java.util.*;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.crafting.*;
import net.minecraft.world.item.crafting.display.*;

/** Writes every recipe the way Mojang's server shows it in the recipe book, and what it takes to place it. */
public class RecipeBook {
    public static void main(String[] args) throws Exception {
        var loaded = Vanilla.load();
        RecipeManager manager = loaded.managers().getRecipeManager();
        manager.finalizeRecipeLoading(FeatureFlags.DEFAULT_FLAGS);
        RegistryFriendlyByteBuf out = new RegistryFriendlyByteBuf(Unpooled.buffer(), loaded.registries().compositeAccess());
        for (int i = 0; ; i++) {
            RecipeManager.ServerDisplayInfo info = manager.getRecipeFromDisplay(new RecipeDisplayId(i));
            if (info == null) { out.writeByte(0); System.out.println(i + " displays"); break; }
            out.writeByte(1);
            Recipe<?> r = info.parent().value();
            out.writeUtf(info.parent().id().identifier().getPath());
            out.writeBoolean(r.showNotification());
            out.writeByte(r instanceof CraftingRecipe ? 0 : r instanceof SmeltingRecipe ? 1 : r instanceof BlastingRecipe ? 2 : r instanceof SmokingRecipe ? 3 : 4);
            boolean shaped = r instanceof ShapedRecipe;
            out.writeByte(shaped ? ((ShapedRecipe) r).getWidth() : 0).writeByte(shaped ? ((ShapedRecipe) r).getHeight() : 0);
            PlacementInfo p = r.placementInfo();
            List<Ingredient> parts = p.isImpossibleToPlace() ? List.of() : p.ingredients();
            out.writeVarInt(parts.size());
            for (Ingredient in : parts) {
                var items = in.items().toList();
                out.writeVarInt(items.size());
                items.forEach(h -> out.writeVarInt(BuiltInRegistries.ITEM.getId(h.value())));
            }
            var slots = p.isImpossibleToPlace() ? List.<Integer>of() : new ArrayList<>(p.slotsToIngredientIndex());
            out.writeVarInt(slots.size());
            slots.forEach(s -> out.writeByte(s + 1));
            for (int what = 0; what < 2; what++) {
                RegistryFriendlyByteBuf b = new RegistryFriendlyByteBuf(Unpooled.buffer(), loaded.registries().compositeAccess());
                if (what == 0) RecipeDisplayEntry.STREAM_CODEC.encode(b, info.display()); else RecipeDisplay.STREAM_CODEC.encode(b, info.display().display());
                out.writeVarInt(b.readableBytes());
                out.writeBytes(b);
            }
        }
        byte[] all = new byte[out.readableBytes()];
        out.readBytes(all);
        Files.write(Path.of(args[0], "recipe_book.bin"), all);
        System.exit(0);
    }
}
