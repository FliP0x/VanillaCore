package voxspire;

import net.minecraft.client.Minecraft;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.inventory.Slot;
import net.minecraft.world.item.ItemStack;

/** Puts the next stack or tool into the hand when the last one is used up. */
final class Refill {
    private static ItemStack last = ItemStack.EMPTY;
    private static int slot = -1, busy;

    private Refill() {}

    static void forget() {
        last = ItemStack.EMPTY;
        slot = -1;
    }

    static void tick(Minecraft m) {
        Inventory bag = m.player.getInventory();
        ItemStack now = bag.getSelectedItem();
        boolean same = slot == bag.getSelectedSlot();
        // Whatever was used just now. Dropping and swapping hands empty the hand on purpose.
        if (m.options.keyUse.isDown() || m.options.keyAttack.isDown()) busy = 4;
        else if (busy > 0) busy--;
        if (m.options.keyDrop.isDown() || m.options.keySwapOffhand.isDown()) busy = 0;
        boolean spent = same && now.isEmpty() && !last.isEmpty() && busy > 0;
        if (spent && Suite.settings.refilling && m.gui.screen() == null && !m.player.hasInfiniteMaterials() && !m.player.isDeadOrDying() && m.player.containerMenu == m.player.inventoryMenu) {
            Slot from = next(m, bag);
            if (from != null) m.gameMode.handleContainerInput(m.player.inventoryMenu.containerId, from.index, bag.getSelectedSlot(), ContainerInput.SWAP, m.player);
            now = bag.getSelectedItem();
        }
        slot = bag.getSelectedSlot();
        last = now.copy();
    }

    /** The smallest stack of the same thing, or the least worn tool. Tools may differ in what they are enchanted with. */
    private static Slot next(Minecraft m, Inventory bag) {
        Slot best = null;
        for (Slot s : m.player.inventoryMenu.slots) {
            if (s.container != bag || s.getContainerSlot() < 9 || s.getContainerSlot() >= 36) continue;
            ItemStack i = s.getItem();
            boolean fits = last.isDamageableItem() ? i.is(last.getItem()) : ItemStack.isSameItemSameComponents(i, last);
            if (!fits || i.isEmpty()) continue;
            if (best == null || (last.isDamageableItem() ? i.getDamageValue() < best.getItem().getDamageValue() : i.getCount() < best.getItem().getCount())) best = s;
        }
        return best;
    }
}
