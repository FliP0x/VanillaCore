package voxspire;

import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import net.minecraft.client.Minecraft;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.gizmos.Gizmos;
import net.minecraft.tags.BlockTags;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.HitResult;
import net.minecraft.world.phys.Vec3;

/** Thin lines around the tree or vein that would break, while the key for that is held. The server says what that is. */
final class Foresight {
    private record Edge(Vec3 from, Vec3 to) {}

    private static final int COLOUR = 0x8CFFF0C8;
    private static BlockPos at;
    private static ItemStack tool = ItemStack.EMPTY;
    private static int wait;
    private static List<Edge> edges = List.of();

    private Foresight() {}

    static void forget() {
        at = null;
        edges = List.of();
    }

    static void tick(Minecraft m) {
        boolean on = Suite.settings.felling && Suite.settings.foresight && Suite.whole.isDown() && m.gui.screen() == null && Land.has(Land.PLANS);
        BlockPos now = on && m.hitResult instanceof BlockHitResult b && b.getType() == HitResult.Type.BLOCK && counts(m.level.getBlockState(b.getBlockPos())) ? b.getBlockPos() : null;
        if (now == null) {
            forget();
            return;
        }
        if (!now.equals(at)) edges = List.of();
        // Again every half second, as the tree or the tool may have changed.
        if (!now.equals(at) || !ItemStack.isSameItem(tool, m.player.getMainHandItem()) || --wait <= 0) {
            at = now;
            tool = m.player.getMainHandItem().copy();
            wait = 10;
            Land.plan(now);
        }
        for (Edge e : edges) Gizmos.line(e.from, e.to, COLOUR, 1.5f).setAlwaysOnTop();
    }

    private static boolean counts(BlockState s) {
        String name = BuiltInRegistries.BLOCK.getKey(s.getBlock()).getPath();
        return s.is(BlockTags.LOGS) || name.endsWith("_ore") || name.equals("ancient_debris");
    }

    static void hear(BlockPos p, List<BlockPos> blocks) {
        if (p.equals(at)) edges = outline(new HashSet<>(blocks));
    }

    /** The edges of the whole shape, without those between two blocks that lie flat against each other. */
    private static List<Edge> outline(Set<BlockPos> all) {
        List<Edge> l = new ArrayList<>();
        Set<Edge> done = new HashSet<>();
        for (BlockPos p : all) for (Direction.Axis along : Direction.Axis.values()) {
            Direction a = Direction.get(Direction.AxisDirection.POSITIVE, along == Direction.Axis.X ? Direction.Axis.Y : Direction.Axis.X);
            Direction b = Direction.get(Direction.AxisDirection.POSITIVE, along == Direction.Axis.Z ? Direction.Axis.Y : Direction.Axis.Z);
            Direction c = Direction.get(Direction.AxisDirection.POSITIVE, along);
            for (int i = 0; i < 4; i++) {
                boolean u = (i & 1) != 0, v = (i & 2) != 0;
                boolean side = all.contains(p.relative(a, u ? 1 : -1)), other = all.contains(p.relative(b, v ? 1 : -1));
                boolean corner = all.contains(p.relative(a, u ? 1 : -1).relative(b, v ? 1 : -1));
                // Two of the four blocks around this edge side by side are flat, and all four are the inside.
                int n = (side ? 1 : 0) + (other ? 1 : 0) + (corner ? 1 : 0);
                if (n == 3 || n == 1 && !corner) continue;
                BlockPos q = p.relative(a, u ? 1 : 0).relative(b, v ? 1 : 0);
                Edge e = new Edge(Vec3.atLowerCornerOf(q), Vec3.atLowerCornerOf(q.relative(c)));
                if (done.add(e)) l.add(e);
            }
        }
        return l;
    }
}
