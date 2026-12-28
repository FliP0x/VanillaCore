package voxspire;

import java.util.ArrayList;
import java.util.List;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.Hud;
import net.minecraft.client.renderer.RenderPipelines;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.ProjectileWeaponItem;

/** What acts on the player, above the hotbar: the good on the left, the bad on the right. And what they wear. */
final class Status {
    private static final int GOOD = 0xFF7BD88F, BAD = 0xFFFF6B6B;

    private Status() {}

    static boolean effects() {
        return Suite.settings.effects;
    }

    static void draw(GuiGraphicsExtractor g, Minecraft m) {
        if (m.player.isSpectator() || m.gui.screen() != null && m.gui.screen().showsActiveEffects()) return;
        if (effects()) effects(g, m);
        gear(g, m);
    }

    private static void effects(GuiGraphicsExtractor g, Minecraft m) {
        List<MobEffectInstance> all = m.player.getActiveEffects().stream().filter(MobEffectInstance::showIcon)
                .sorted((a, b) -> Long.compare(a.isInfiniteDuration() ? Long.MAX_VALUE : a.getDuration(), b.isInfiniteDuration() ? Long.MAX_VALUE : b.getDuration())).toList();
        int good = 0, bad = 0, middle = g.guiWidth() / 2, low = g.guiHeight() - 78;
        for (MobEffectInstance e : all) {
            boolean helps = e.getEffect().value().isBeneficial();
            int i = helps ? good++ : bad++;
            // Four in a row, the shortest next to the middle.
            int x = helps ? middle - 26 - i % 4 * 24 : middle + 4 + i % 4 * 24, y = low - 22 - i / 4 * 32;
            boolean ends = e.endsWithin(200);
            int colour = helps ? GOOD : BAD;
            g.fill(x, y, x + 22, y + 22, Canvas.INK);
            g.outline(x, y, 22, 22, ends && System.currentTimeMillis() / 250 % 2 == 0 ? 0x40FFFFFF : colour);
            g.blitSprite(RenderPipelines.GUI_TEXTURED, Hud.getMobEffectSprite(e.getEffect()), x + 2, y + 2, 18, 18);
            if (e.getAmplifier() > 0) {
                String l = "" + (e.getAmplifier() + 1);
                g.text(m.font, l, x + 21 - m.font.width(l), y + 1, 0xFFFFFFFF);
            }
            String t = time(e);
            g.text(m.font, t, x + 11 - m.font.width(t) / 2, y + 23, ends ? BAD : Canvas.TEXT);
        }
    }

    private static String time(MobEffectInstance e) {
        if (e.isInfiniteDuration()) return "\u221e";
        int s = e.getDuration() / 20;
        return s < 60 ? s + "s" : s < 600 ? s / 60 + ":" + (s % 60 < 10 ? "0" : "") + s % 60 : s < 3600 ? s / 60 + "m" : s / 3600 + "h";
    }

    private record Piece(ItemStack item, String text, int colour) {}

    private static void gear(GuiGraphicsExtractor g, Minecraft m) {
        Settings s = Suite.settings;
        List<Piece> all = new ArrayList<>();
        if (s.armour) for (var at : new EquipmentSlot[] { EquipmentSlot.HEAD, EquipmentSlot.CHEST, EquipmentSlot.LEGS, EquipmentSlot.FEET }) piece(all, m.player.getItemBySlot(at));
        if (s.held) {
            piece(all, m.player.getMainHandItem());
            piece(all, m.player.getOffhandItem());
        }
        ItemStack hand = m.player.getMainHandItem();
        if (!(hand.getItem() instanceof ProjectileWeaponItem)) hand = m.player.getOffhandItem();
        if (s.arrows && hand.getItem() instanceof ProjectileWeaponItem w) {
            int n = 0;
            ItemStack next = m.player.getProjectile(hand);
            for (int i = 0; i < m.player.getInventory().getContainerSize(); i++) {
                ItemStack a = m.player.getInventory().getItem(i);
                if (w.getAllSupportedProjectiles().test(a)) n += a.getCount();
            }
            all.add(new Piece(next.isEmpty() ? new ItemStack(Items.ARROW) : next, "" + n, n == 0 ? BAD : n < 16 ? 0xFFFFC83D : Canvas.TEXT));
        }
        if (all.isEmpty()) return;
        int wide = 0;
        for (Piece p : all) wide = Math.max(wide, m.font.width(p.text));
        int high = all.size() * 17, w = g.guiWidth(), h = g.guiHeight();
        boolean right = s.gearPlace == Settings.Place.RIGHT || s.gearPlace == Settings.Place.LOW_RIGHT || s.gearPlace == Settings.Place.HOTBAR_RIGHT;
        int x = switch (s.gearPlace) {
            case LEFT, LOW_LEFT -> 4;
            case RIGHT, LOW_RIGHT -> w - 22 - wide;
            // Beside the hotbar, and the other hand.
            case HOTBAR_LEFT -> w / 2 - 91 - 34 - 20 - wide;
            case HOTBAR_RIGHT -> w / 2 + 91 + 30;
        };
        int y = s.gearPlace == Settings.Place.LEFT || s.gearPlace == Settings.Place.RIGHT ? (h - high) / 2 : h - high - 2;
        for (Piece p : all) {
            int tw = m.font.width(p.text);
            g.item(p.item, right && s.gearPlace != Settings.Place.HOTBAR_RIGHT ? x + wide + 3 : x, y);
            g.text(m.font, p.text, right && s.gearPlace != Settings.Place.HOTBAR_RIGHT ? x + wide - tw : x + 19, y + 4, p.colour);
            y += 17;
        }
    }

    private static void piece(List<Piece> l, ItemStack s) {
        if (!s.isDamageableItem()) return;
        int left = Wear.left(s);
        double part = left / (double) s.getMaxDamage();
        l.add(new Piece(s, "" + left, part <= .1 ? BAD : part <= .3 ? 0xFFFFC83D : Canvas.TEXT));
    }
}
