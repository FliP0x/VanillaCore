import java.io.*;
import java.lang.reflect.*;
import java.nio.file.*;
import java.util.*;
import com.mojang.authlib.GameProfile;
import net.minecraft.core.*;
import net.minecraft.core.registries.*;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.*;
import net.minecraft.world.entity.player.*;
import net.minecraft.world.item.*;
import net.minecraft.world.item.context.*;
import net.minecraft.world.level.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import net.minecraft.world.level.material.*;
import net.minecraft.world.phys.*;
import net.minecraft.world.phys.shapes.*;
import net.minecraft.world.ticks.*;

/** Random neighbourhoods, with what Mojang's code says about the block in the middle of each. */
public class BlockOracle {
    static final int SIZE = 5, Y = 64;
    static final BlockPos MID = new BlockPos(8, Y + 2, 8);

    /** A level made of 125 blocks. Everything it is asked is answered here; no constructor ever runs. */
    static class Scene extends ServerLevel {
        BlockState[] states;
        RandomSource rnd;
        int light;
        List<int[]> ticks;
        Set<Long> pending;
        RegistryAccess access;

        Scene() { super(null, null, null, null, null, null, false, 0, null, false); }

        static int at(BlockPos p) {
            int x = p.getX() - 6, y = p.getY() - Y, z = p.getZ() - 6;
            return x < 0 || y < 0 || z < 0 || x >= SIZE || y >= SIZE || z >= SIZE ? -1 : (y * SIZE + z) * SIZE + x;
        }

        @Override public BlockState getBlockState(BlockPos p) { int i = at(p); return i < 0 ? Blocks.AIR.defaultBlockState() : states[i]; }
        @Override public FluidState getFluidState(BlockPos p) { return getBlockState(p).getFluidState(); }
        @Override public BlockEntity getBlockEntity(BlockPos p) { return null; }
        @Override public RandomSource getRandom() { return rnd; }
        @Override public int getRawBrightness(BlockPos p, int darken) { return light; }
        @Override public int getMinY() { return -64; }
        @Override public int getHeight() { return 384; }
        @Override public boolean isClientSide() { return false; }
        @Override public boolean hasChunkAt(BlockPos p) { return true; }
        @Override public RegistryAccess registryAccess() { return access; }
        @Override public boolean isUnobstructed(BlockState s, BlockPos p, CollisionContext c) { return true; }
        @Override public net.minecraft.world.flag.FeatureFlagSet enabledFeatures() { return net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS; }
        @Override public <T> ScheduledTick<T> createTick(BlockPos p, T t, int delay, TickPriority prio) { return new ScheduledTick<>(t, p, delay, prio, 0); }
        @Override public <T> ScheduledTick<T> createTick(BlockPos p, T t, int delay) { return new ScheduledTick<>(t, p, delay, 0); }
        // Swallows the only change placement may make: lifting entities.
        @Override public List<Entity> getEntities(Entity e, AABB box, java.util.function.Predicate<? super Entity> f) { return List.of(); }

        // No layers: every attribute has its default, as in the overworld.
        net.minecraft.world.attribute.EnvironmentAttributeSystem system;
        @Override public net.minecraft.world.attribute.EnvironmentAttributeSystem environmentAttributes() { return system; }
        net.minecraft.world.level.border.WorldBorder border;
        @Override public net.minecraft.world.level.border.WorldBorder getWorldBorder() { return border; }

        <T> LevelTicks<T> access(boolean fluid) {
            return new LevelTicks<T>(p -> true) {
                @Override public void schedule(ScheduledTick<T> t) {
                    int id = fluid ? BuiltInRegistries.FLUID.getId((Fluid) t.type()) : BuiltInRegistries.BLOCK.getId((Block) t.type());
                    ticks.add(new int[]{fluid ? 1 : 0, id, (int) t.triggerTick(), t.priority().getValue()});
                }
                @Override public boolean hasScheduledTick(BlockPos p, T type) { return false; }
                @Override public boolean willTickThisTick(BlockPos p, T type) { return false; }
            };
        }
        @Override public LevelTicks<Block> getBlockTicks() { return access(false); }
        @Override public LevelTicks<Fluid> getFluidTicks() { return access(true); }
    }

    static class Someone extends Player {
        float yaw, pitch;
        boolean sneaks;
        Someone() { super(null, new GameProfile(new UUID(0, 0), "x")); }
        @Override public GameType gameMode() { return GameType.CREATIVE; }
        @Override public boolean isSecondaryUseActive() { return sneaks; }
        @Override public float getViewXRot(float a) { return pitch; }
        @Override public float getViewYRot(float a) { return yaw; }
        @Override public float getXRot() { return pitch; }
        @Override public float getYRot() { return yaw; }
        @Override public boolean isShiftKeyDown() { return sneaks; }
        @Override public boolean isDescending() { return sneaks; }
        @Override public ItemStack getMainHandItem() { return ItemStack.EMPTY; }
        @Override public boolean canUseGameMasterBlocks() { return true; }
        @Override public Direction getDirection() { return Direction.fromYRot(yaw); }
    }

    static class Click extends BlockPlaceContext {
        Click(Level l, Player p, ItemStack s, BlockHitResult hit) { super(l, p, InteractionHand.MAIN_HAND, s, hit); }
    }

    static Method method(Class<?> c, String name, Class<?>... args) throws Exception {
        for (; c != null; c = c.getSuperclass()) {
            try { Method m = c.getDeclaredMethod(name, args); m.setAccessible(true); return m; } catch (NoSuchMethodException e) { }
        }
        throw new NoSuchMethodException(name);
    }

    static final int FAILED = 0xFFFF;

    static int id(BlockState s) { return s == null ? FAILED - 1 : Block.BLOCK_STATE_REGISTRY.getId(s); }

    public static void main(String[] args) throws Exception {
        Vanilla.Loaded loaded = Vanilla.load();
        var field = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
        field.setAccessible(true);
        var unsafe = (sun.misc.Unsafe) field.get(null);
        Scene w = (Scene) unsafe.allocateInstance(Scene.class);
        Someone who = (Someone) unsafe.allocateInstance(Someone.class);
        w.access = loaded.registries().compositeAccess();
        unsafe.putObject(who, unsafe.objectFieldOffset(Entity.class.getDeclaredField("position")), Vec3.ZERO);
        unsafe.putObject(who, unsafe.objectFieldOffset(Player.class.getDeclaredField("abilities")), new Abilities());
        w.system = net.minecraft.world.attribute.EnvironmentAttributeSystem.builder().build();
        w.border = new net.minecraft.world.level.border.WorldBorder();
        w.ticks = new ArrayList<>();
        w.states = new BlockState[SIZE * SIZE * SIZE];

        int count = Integer.parseInt(args[1]);
        Random r = new Random(Long.parseLong(args[2]));
        int total = Block.BLOCK_STATE_REGISTRY.size();
        List<BlockItem> items = new ArrayList<>();
        for (Item i : BuiltInRegistries.ITEM) if (i instanceof BlockItem b) items.add(b);
        // Common partners, so that connections happen often.
        List<BlockState> basics = new ArrayList<>();
        for (Block b : List.of(Blocks.STONE, Blocks.STONE, Blocks.STONE, Blocks.DIRT, Blocks.GRASS_BLOCK, Blocks.WATER, Blocks.WATER, Blocks.SAND, Blocks.OAK_LOG,
                Blocks.OAK_PLANKS, Blocks.LAVA, Blocks.REDSTONE_BLOCK, Blocks.FARMLAND, Blocks.GLASS, Blocks.OAK_LEAVES)) basics.add(b.defaultBlockState());
        for (Block b : List.of(Blocks.REDSTONE_WIRE, Blocks.REPEATER, Blocks.OAK_STAIRS, Blocks.OAK_SLAB, Blocks.OAK_FENCE, Blocks.COBBLESTONE_WALL, Blocks.LEVER))
            for (int i = 0; i < 2; i++) basics.add(b.defaultBlockState());
        Map<Class<?>, List<Block>> kin = new HashMap<>();
        for (Block b : BuiltInRegistries.BLOCK) kin.computeIfAbsent(b.getClass(), k -> new ArrayList<>()).add(b);

        Map<String, Integer> failures = new TreeMap<>();
        try (var out = new DataOutputStream(new BufferedOutputStream(Files.newOutputStream(Path.of(args[0])), 1 << 20))) {
            out.writeInt(count);
            for (int n = 0; n < count; n++) {
                BlockState mid = Block.BLOCK_STATE_REGISTRY.byId(n < total ? n : r.nextInt(total));
                List<Block> family = kin.get(mid.getBlock().getClass());
                double air = r.nextDouble() * 0.8;
                for (int i = 0; i < w.states.length; i++) {
                    BlockState s;
                    if (r.nextDouble() < air) s = Blocks.AIR.defaultBlockState();
                    else {
                        int k = r.nextInt(10);
                        if (k < 4) s = basics.get(r.nextInt(basics.size()));
                        else if (k < 6) { var all = mid.getBlock().getStateDefinition().getPossibleStates(); s = all.get(r.nextInt(all.size())); }
                        else if (k < 8) { var all = family.get(r.nextInt(family.size())).getStateDefinition().getPossibleStates(); s = all.get(r.nextInt(all.size())); }
                        else s = Block.BLOCK_STATE_REGISTRY.byId(r.nextInt(total));
                    }
                    w.states[i] = s;
                }
                int center = Scene.at(MID);
                w.states[center] = mid;
                w.light = r.nextInt(16);
                long seed = r.nextInt(1 << 30);
                w.rnd = new LegacyRandomSource(seed);
                for (BlockState s : w.states) out.writeShort(id(s));
                out.writeByte(w.light);
                out.writeInt((int) seed);

                out.writeByte(or(failures, "survive " + mid.getBlock().getClass().getSimpleName(), 2, () -> mid.canSurvive(w, MID) ? 1 : 0));
                out.writeByte(or(failures, "powered", 2, () -> w.hasNeighborSignal(MID) ? 1 : 0));
                for (Direction d : Direction.values()) {
                    out.writeByte(or(failures, "signal " + mid.getBlock().getClass().getSimpleName(), 99, () -> w.getSignal(MID, d)));
                    out.writeByte(or(failures, "strong " + mid.getBlock().getClass().getSimpleName(), 99, () -> mid.getDirectSignal(w, MID, d)));
                }
                for (Direction d : Direction.values()) {
                    w.ticks.clear();
                    BlockPos np = MID.relative(d);
                    out.writeShort(or(failures, "shape " + mid.getBlock().getClass().getSimpleName(), FAILED,
                        () -> id(mid.updateShape(w, w, MID, d, np, w.getBlockState(np), w.rnd))));
                    writeTicks(out, w);
                }

                // A click on a block next to the middle, or on the middle itself.
                BlockItem item = null;
                if (r.nextInt(4) != 0 && mid.getBlock().asItem() instanceof BlockItem b) item = b;
                if (item == null) item = items.get(r.nextInt(items.size()));
                if (r.nextInt(3) != 0 && !(mid.canBeReplaced() || r.nextInt(4) == 0)) w.states[center] = Blocks.AIR.defaultBlockState();
                Direction face = Direction.values()[r.nextInt(6)];
                BlockPos clicked = r.nextBoolean() ? MID : MID.relative(face.getOpposite());
                double[] at = {r.nextInt(17) / 16.0, r.nextInt(17) / 16.0, r.nextInt(17) / 16.0};
                at[face.getAxis().ordinal()] = face.getAxisDirection() == Direction.AxisDirection.POSITIVE ? 1 : 0;
                who.yaw = r.nextFloat() * 360 - 180;
                who.pitch = r.nextFloat() * 180 - 90;
                who.sneaks = r.nextInt(4) == 0;
                boolean inside = r.nextInt(8) == 0;
                Vec3 hit = new Vec3(clicked.getX() + at[0], clicked.getY() + at[1], clicked.getZ() + at[2]);
                out.writeShort(id(w.states[center]));
                out.writeShort(BuiltInRegistries.ITEM.getId(item));
                out.writeByte(face.ordinal());
                out.writeBoolean(clicked == MID);
                out.writeDouble(hit.x); out.writeDouble(hit.y); out.writeDouble(hit.z);
                out.writeFloat(who.yaw); out.writeFloat(who.pitch);
                out.writeBoolean(who.sneaks); out.writeBoolean(inside);
                w.ticks.clear();
                w.rnd = new LegacyRandomSource(seed);
                int result = FAILED;
                BlockPos target = MID;
                try {
                    BlockPlaceContext c = new Click(w, who, new ItemStack(item), new BlockHitResult(hit, face, clicked, inside));
                    result = FAILED - 1;
                    if (c.canPlace()) {
                        c = (BlockPlaceContext) method(item.getClass(), "updatePlacementContext", BlockPlaceContext.class).invoke(item, c);
                        if (c != null) {
                            target = c.getClickedPos();
                            result = id((BlockState) method(item.getClass(), "getPlacementState", BlockPlaceContext.class).invoke(item, c));
                        }
                    }
                } catch (InvocationTargetException | RuntimeException e) {
                    Throwable t = e instanceof InvocationTargetException i ? i.getCause() : e;
                    if (t instanceof StackOverflowError) throw e;
                    failures.merge("place " + item.getBlock().getClass().getSimpleName() + " " + t, 1, Integer::sum);
                    result = FAILED;
                }
                out.writeShort(result);
                out.writeByte(target.getX()); out.writeByte(target.getY()); out.writeByte(target.getZ());
                writeTicks(out, w);
                out.writeInt(w.rnd.nextInt());
            }
        }
        failures.forEach((k, v) -> System.out.println("not answered: " + k + " x" + v));
    }

    interface Ask { int get(); }

    static int or(Map<String, Integer> failures, String what, int fallback, Ask a) {
        try { return a.get(); } catch (RuntimeException e) {
            failures.merge(what + " " + e, 1, Integer::sum);
            return fallback;
        }
    }

    static void writeTicks(DataOutputStream out, Scene w) throws IOException {
        out.writeByte(w.ticks.size());
        for (int[] t : w.ticks) { out.writeByte(t[0]); out.writeShort(t[1]); out.writeByte(t[2]); out.writeByte(t[3]); }
    }
}
