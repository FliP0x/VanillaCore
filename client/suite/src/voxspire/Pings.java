package voxspire;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.world.entity.projectile.ProjectileUtil;
import net.minecraft.world.level.ClipContext;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.HitResult;
import net.minecraft.world.phys.Vec3;

/** Places that somebody in the party has just pointed at. */
final class Pings {
    private static final int FAR = 256;
    private static final long LASTS = 8000;

    record Ping(String who, String world, Vec3 at, String what, int colour, long until) {}

    private static final List<Ping> ALL = new ArrayList<>();

    private Pings() {}

    static void forget() {
        ALL.clear();
    }

    /** Points at whatever the player looks at. */
    static void point(Minecraft m) {
        if (!Land.has(Land.PINGS)) {
            Suite.say(net.minecraft.network.chat.Component.literal("This server cannot show places to a party"));
            return;
        }
        Vec3 eye = m.player.getEyePosition(), way = m.player.getViewVector(1), end = eye.add(way.scale(FAR));
        BlockHitResult block = m.level.clip(new ClipContext(eye, end, ClipContext.Block.OUTLINE, ClipContext.Fluid.ANY, m.player));
        if (block.getType() != HitResult.Type.MISS) end = block.getLocation();
        var seen = ProjectileUtil.getEntityHitResult(m.player, eye, end, m.player.getBoundingBox().expandTowards(way.scale(FAR)).inflate(1), e -> !e.isSpectator() && e.isPickable() && !e.isInvisibleTo(m.player), FAR * FAR);
        if (seen != null) {
            var e = seen.getEntity();
            Land.ping(e.position().add(0, e.getBbHeight() / 2, 0), e.getName().getString());
        } else if (block.getType() != HitResult.Type.MISS) {
            Land.ping(block.getLocation(), m.level.getBlockState(block.getBlockPos()).getBlock().getName().getString());
        }
    }

    static void hear(String who, String world, Vec3 at, String what, int colour) {
        Minecraft m = Minecraft.getInstance();
        ALL.removeIf(p -> p.who.equals(who));
        ALL.add(new Ping(who, world, at, what, 0xFF000000 | colour, System.currentTimeMillis() + LASTS));
        if (Suite.settings.pingSound && m.player != null && world.equals(Suite.worldName(m.level))) m.player.playSound(SoundEvents.EXPERIENCE_ORB_PICKUP, .5f, 1.6f);
    }

    static List<Ping> here(String world) {
        ALL.removeIf(p -> p.until < System.currentTimeMillis());
        return ALL.stream().filter(p -> p.world.equals(world)).toList();
    }

    static void draw(GuiGraphicsExtractor g, Minecraft m) {
        if (ALL.isEmpty()) return;
        var camera = m.gameRenderer.mainCamera();
        Vec3 eye = camera.position();
        var ahead = camera.forwardVector();
        for (Ping p : here(Suite.worldName(m.level))) {
            Vec3 d = p.at.subtract(eye);
            boolean front = d.x * ahead.x() + d.y * ahead.y() + d.z * ahead.z() > 0;
            Vec3 on = m.gameRenderer.projectPointToScreen(p.at);
            float w = g.guiWidth(), h = g.guiHeight(), x = (float) (on.x + 1) / 2 * w, y = (float) (1 - on.y) / 2 * h;
            if (!front) {
                x = w - x;
                y = h - 30;
            }
            // Whatever is out of sight waits at the edge.
            x = Math.clamp(x, 30, w - 30);
            y = Math.clamp(y, 20, h - 60);
            float beat = 9 + 2 * (float) Math.sin(System.currentTimeMillis() / 120.0);
            Canvas.sprite(g, Canvas.flag(), x, y, beat, 0, p.colour);
            double far = d.length();
            Canvas.label(g, p.who + ": " + p.what + "  " + (far < 1000 ? Math.round(far) + " m" : String.format(Locale.ROOT, "%.1f km", far / 1000)), x, y + 9, Canvas.TEXT);
        }
    }
}
