package voxspire;

import java.util.EnumMap;
import java.util.Map;
import net.minecraft.client.Minecraft;
import net.minecraft.network.chat.Component;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;

/** Warns before a tool, a piece of armour or an elytra breaks. */
final class Wear {
    /** Parts of the full durability at which it warns. */
    private static final double[] STEPS = { .1, .03 };

    private record Known(Item item, int step) {}

    private static final Map<EquipmentSlot, Known> KNOWN = new EnumMap<>(EquipmentSlot.class);

    private Wear() {}

    static void forget() {
        KNOWN.clear();
    }

    static int left(ItemStack s) {
        return s.getMaxDamage() - s.getDamageValue();
    }

    static void tick(Minecraft m) {
        if (Suite.settings.warning == Settings.Warning.OFF) return;
        for (EquipmentSlot at : EquipmentSlot.values()) {
            ItemStack s = m.player.getItemBySlot(at);
            if (!s.isDamageableItem()) {
                KNOWN.remove(at);
                continue;
            }
            int step = 0;
            for (double d : STEPS) if (left(s) <= Math.max(1, s.getMaxDamage() * d)) step++;
            Known old = KNOWN.put(at, new Known(s.getItem(), step));
            // A worn tool that is taken into the hand again only warns when it is really about to break.
            boolean same = old != null && old.item == s.getItem();
            if (step == 0 || same && step <= old.step || !same && step < STEPS.length) continue;
            if (Suite.settings.warning != Settings.Warning.SOUND) {
                m.player.sendOverlayMessage(Component.empty().append(s.getHoverName()).append(": only " + left(s) + " left").withColor(step > 1 ? 0xFF5555 : 0xFFC83D));
            }
            if (Suite.settings.warning != Settings.Warning.TEXT) m.player.playSound(SoundEvents.NOTE_BLOCK_PLING.value(), .7f, step > 1 ? .6f : .9f);
        }
    }
}
