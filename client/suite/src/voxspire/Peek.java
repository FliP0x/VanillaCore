package voxspire;

import java.util.List;
import java.util.Optional;
import net.fabricmc.fabric.api.client.rendering.v1.ClientTooltipComponentCallback;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.screens.inventory.tooltip.ClientTooltipComponent;
import net.minecraft.core.component.DataComponents;
import net.minecraft.world.inventory.tooltip.TooltipComponent;
import net.minecraft.world.item.ItemStack;

/** Shows what is in a shulker box while the mouse is over it. */
public final class Peek {
    private static final int WIDE = 9, CELL = 18;

    private record Goods(List<ItemStack> items) implements TooltipComponent {}

    private Peek() {}

    static void start() {
        ClientTooltipComponentCallback.EVENT.register(c -> c instanceof Goods g ? new Picture(g.items) : null);
    }

    public static Optional<TooltipComponent> into(ItemStack s) {
        if (Suite.settings == null || !Suite.settings.peeking) return Optional.empty();
        var c = s.get(DataComponents.CONTAINER);
        if (c == null) return Optional.empty();
        List<ItemStack> all = c.itemCopies().toList();
        return all.stream().allMatch(ItemStack::isEmpty) ? Optional.empty() : Optional.of(new Goods(all));
    }

    private record Picture(List<ItemStack> items) implements ClientTooltipComponent {
        private int rows() {
            return Math.max(3, (items.size() + WIDE - 1) / WIDE);
        }

        @Override
        public int getHeight(Font f) {
            return rows() * CELL + 6;
        }

        @Override
        public int getWidth(Font f) {
            return WIDE * CELL + 2;
        }

        @Override
        public void extractImage(Font f, int x, int y, int w, int h, GuiGraphicsExtractor g) {
            g.fill(x, y + 1, x + WIDE * CELL + 2, y + rows() * CELL + 3, 0x60000000);
            for (int i = 0; i < rows() * WIDE; i++) {
                int l = x + 1 + i % WIDE * CELL, t = y + 2 + i / WIDE * CELL;
                g.fill(l + 1, t + 1, l + CELL - 1, t + CELL - 1, 0x28FFFFFF);
                if (i >= items.size() || items.get(i).isEmpty()) continue;
                g.item(items.get(i), l + 1, t + 1);
                g.itemDecorations(f, items.get(i), l + 1, t + 1);
            }
        }
    }
}
