package voxspire;

import java.util.ArrayList;
import java.util.List;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.block.state.properties.IntegerProperty;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.EntityHitResult;

/** Says what the player is looking at, at the top of the screen. */
public final class Look {
    private static final int FINE = 0xFF7BD88F, GOLD = 0xFFFFC83D, RED = 0xFFFF6B6B;

    private record Line(String text, int colour) {}

    /** What the server has said about the block at `known`. */
    private static BlockPos known;
    private static final List<Line> SAID = new ArrayList<>();
    private static BlockPos at;
    private static long asked;

    private Look() {}

    static void forget() {
        known = at = null;
        SAID.clear();
    }

    /** Asks about blocks with something inside, once a second. */
    static void tick(Minecraft m) {
        BlockPos now = Suite.settings.looking && m.hitResult instanceof BlockHitResult b && b.getType() == net.minecraft.world.phys.HitResult.Type.BLOCK && m.level.getBlockState(b.getBlockPos()).hasBlockEntity() ? b.getBlockPos() : null;
        if (now == null) {
            at = known = null;
            return;
        }
        long t = m.level.getGameTime();
        if (now.equals(at) && t - asked < 20 && t >= asked) return;
        at = now;
        asked = t;
        if (Land.has(Land.LOOKS)) Land.look(now);
    }

    /** An oven: what goes in, burns and comes out, the ticks for the next piece, and those the fire lasts. */
    static void oven(BlockPos p, int[][] slots, int next, int fire) {
        start(p);
        if (slots[0][1] > 0) SAID.add(new Line(slots[0][1] + " \u00d7 " + name(slots[0][0]) + (next < 0 ? ", no fire" : ", next in " + (next + 19) / 20 + " s"), next < 0 ? RED : Canvas.TEXT));
        if (slots[2][1] > 0) SAID.add(new Line("Done: " + slots[2][1] + " \u00d7 " + name(slots[2][0]), FINE));
        if (slots[1][1] > 0) SAID.add(new Line("Fuel: " + slots[1][1] + " \u00d7 " + name(slots[1][0]), Canvas.FAINT));
        else if (fire > 0) SAID.add(new Line("Burns " + (fire + 19) / 20 + " s more", Canvas.FAINT));
        if (SAID.isEmpty()) SAID.add(new Line("Empty", Canvas.FAINT));
    }

    static void box(BlockPos p, int full, int all) {
        start(p);
        SAID.add(new Line(full == 0 ? "Empty" : full + " of " + all + " slots used", full == all ? RED : Canvas.FAINT));
    }

    record Offer(int item, int count, int price, int cost, int also, int more, boolean there) {}

    static void shop(BlockPos p, String owner, boolean mine, List<Offer> offers) {
        start(p);
        SAID.add(new Line(mine ? "Your shop" : owner.isEmpty() ? "Shop" : "Shop of " + owner, Canvas.ACCENT));
        for (int i = 0; i < Math.min(6, offers.size()); i++) {
            Offer o = offers.get(i);
            String cost = o.cost + " " + name(o.price) + (o.more > 0 ? " and " + o.more + " " + name(o.also) : "");
            SAID.add(new Line(o.count + " " + name(o.item) + " for " + cost + (o.there ? "" : " (sold out)"), o.there ? Canvas.TEXT : Canvas.FAINT));
        }
        if (offers.size() > 6) SAID.add(new Line("and " + (offers.size() - 6) + " more", Canvas.FAINT));
        SAID.add(new Line(mine ? "Sneak with empty hands to see it as a customer" : "Right-click to buy", Canvas.FAINT));
    }

    static void nothing(BlockPos p) {
        start(p);
    }

    private static void start(BlockPos p) {
        known = p;
        SAID.clear();
    }

    private static String name(int item) {
        return new ItemStack(BuiltInRegistries.ITEM.byId(item)).getHoverName().getString();
    }

    static void draw(GuiGraphicsExtractor g, Minecraft m) {
        // The list of players is in the same place.
        if (m.options.keyPlayerList.isDown()) return;
        if (!Suite.settings.looking || m.hitResult == null || m.gui.screen() != null) return;
        List<Line> l = new ArrayList<>();
        String name;
        ItemStack icon = ItemStack.EMPTY;
        float health = -1;
        if (m.hitResult instanceof EntityHitResult h) {
            Entity e = h.getEntity();
            if (e.isInvisibleTo(m.player)) return;
            name = e.getName().getString();
            if (e instanceof LivingEntity b) {
                health = b.getHealth() / b.getMaxHealth();
                String t = number(b.getHealth()) + " / " + number(b.getMaxHealth()) + " health";
                if (b.getArmorValue() > 0) t += ", " + b.getArmorValue() + " armour";
                l.add(new Line(t, Canvas.FAINT));
                if (b.isBaby() && !(b instanceof Player)) l.add(new Line("Still young", Canvas.FAINT));
            }
            if (e instanceof Player && Land.has(Land.TRADES)) l.add(new Line("Sneak + right-click to trade", Canvas.ACCENT));
        } else if (m.hitResult instanceof BlockHitResult h && h.getType() == net.minecraft.world.phys.HitResult.Type.BLOCK) {
            BlockPos p = h.getBlockPos();
            BlockState s = m.level.getBlockState(p);
            if (s.isAir()) return;
            name = s.getBlock().getName().getString();
            icon = s.getCloneItemStack(m.level, p, false);
            state(l, m, s);
            if (p.equals(known)) l.addAll(SAID);
        } else return;
        int text = m.font.width(name), pad = icon.isEmpty() ? 0 : 20;
        for (Line n : l) text = Math.max(text, m.font.width(n.text));
        int w = text + pad + 12, high = 14 + l.size() * 10 + (health >= 0 ? 4 : 0), x = (g.guiWidth() - w) / 2, y = 4 + bars(m) * 19;
        high = Math.max(high, pad > 0 ? 22 : 0);
        Canvas.panel(g, x, y, x + w, y + high);
        if (pad > 0) g.item(icon, x + 5, y + 3);
        g.text(m.font, name, x + 6 + pad, y + 4, Canvas.TEXT);
        int row = y + 14;
        if (health >= 0) {
            g.fill(x + 6, row, x + w - 6, row + 2, 0x60FFFFFF);
            g.fill(x + 6, row, x + 6 + Math.round((w - 12) * Math.clamp(health, 0, 1)), row + 2, health > .5 ? FINE : health > .25 ? GOLD : RED);
            row += 4;
        }
        for (Line n : l) {
            g.text(m.font, n.text, x + 6 + pad, row, n.colour);
            row += 10;
        }
    }

    private static int bars(Minecraft m) {
        return Math.min(3, ((voxspire.mixin.BossHealthOverlayAccessor) m.gui.hud.getBossOverlay()).voxspire$events().size());
    }

    private static String number(float v) {
        return v == Math.round(v) ? "" + Math.round(v) : String.format(java.util.Locale.ROOT, "%.1f", v);
    }

    private static void state(List<Line> l, Minecraft m, BlockState s) {
        Block b = s.getBlock();
        if (b instanceof CropBlock || b instanceof StemBlock || b instanceof NetherWartBlock || b instanceof CocoaBlock || b instanceof SweetBerryBushBlock) {
            for (var p : s.getProperties()) {
                if (!(p instanceof IntegerProperty n) || !n.getName().equals("age")) continue;
                int most = n.getPossibleValues().stream().mapToInt(i -> i).max().orElse(1), now = s.getValue(n);
                l.add(now == most ? new Line("Ripe", FINE) : new Line("Grown " + now * 100 / most + " %", Canvas.FAINT));
            }
        }
        if (s.hasProperty(BlockStateProperties.LEVEL_HONEY)) l.add(new Line("Honey " + s.getValue(BlockStateProperties.LEVEL_HONEY) + " of 5", s.getValue(BlockStateProperties.LEVEL_HONEY) == 5 ? FINE : Canvas.FAINT));
        if (b instanceof ComposterBlock) {
            int n = s.getValue(ComposterBlock.LEVEL);
            l.add(new Line(n >= 7 ? "Bone meal is ready" : "Full to " + n * 100 / 7 + " %", n >= 7 ? FINE : Canvas.FAINT));
        }
        if (b instanceof RedstoneWireBlock) l.add(new Line("Power " + s.getValue(BlockStateProperties.POWER), Canvas.FAINT));
        if (b instanceof RepeaterBlock) l.add(new Line("Delay " + s.getValue(BlockStateProperties.DELAY), Canvas.FAINT));
        if (b instanceof NoteBlock) l.add(new Line("Note " + s.getValue(BlockStateProperties.NOTE), Canvas.FAINT));
        if (s.requiresCorrectToolForDrops() && !m.player.hasInfiniteMaterials() && !m.player.hasCorrectToolForDrops(s)) l.add(new Line("Drops nothing with this tool", RED));
    }
}
