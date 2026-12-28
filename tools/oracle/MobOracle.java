import com.google.gson.*;
import io.netty.buffer.Unpooled;
import java.lang.reflect.*;
import java.nio.file.*;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.*;
import net.minecraft.core.registries.*;
import net.minecraft.gametest.framework.GameTestServer;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.syncher.*;
import net.minecraft.server.*;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.packs.repository.*;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.tags.TagKey;
import net.minecraft.world.entity.*;
import net.minecraft.world.entity.ai.goal.*;
import net.minecraft.world.item.*;
import net.minecraft.world.level.pathfinder.PathType;
import net.minecraft.world.level.storage.LevelStorageSource;

/** Exports what only a living mob knows: sounds, goals, default data, experience. Argument: output file. */
public class MobOracle {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Path world = Files.createTempDirectory(Path.of(args[0]).getParent(), "mobs");
        var storage = LevelStorageSource.createDefault(world).createAccess("oracle");
        PackRepository packs = ServerPacksSource.createPackRepository(storage);
        MinecraftServer server = MinecraftServer.spin(t -> GameTestServer.create(t, storage, packs, Optional.of("minecraft:always_pass"), false, 1));
        Field tracker = GameTestServer.class.getDeclaredField("testTracker");
        tracker.setAccessible(true);
        tracker.set(server, new net.minecraft.gametest.framework.MultipleTestTracker(List.of()) { @Override public boolean isDone() { return false; } });
        while (!server.isReady()) Thread.sleep(5);
        server.submit(() -> {
            int code = 0;
            try { Files.writeString(Path.of(args[0]), new GsonBuilder().setPrettyPrinting().create().toJson(run(server))); }
            catch (Throwable t) { Bootstrap.realStdoutPrintln("ERROR " + t); t.printStackTrace(); code = 1; }
            try { storage.close(); try (var all = Files.walk(world)) { for (Path f : all.sorted(Comparator.reverseOrder()).toList()) Files.deleteIfExists(f); } }
            catch (Throwable t) { Bootstrap.realStdoutPrintln("could not clean up: " + t); }
            Bootstrap.realStdoutPrintln("done");
            Runtime.getRuntime().halt(code);
        });
    }

    static Method method(Class<?> c, String name, Class<?>... types) {
        for (; c != null; c = c.getSuperclass()) try { Method m = c.getDeclaredMethod(name, types); m.setAccessible(true); return m; } catch (NoSuchMethodException e) { }
        return null;
    }

    static Object call(Object o, String name) {
        try { Method m = method(o.getClass(), name); return m == null ? null : m.invoke(o); } catch (Throwable t) { return null; }
    }

    static String soundName(Object s) { return s instanceof SoundEvent e ? BuiltInRegistries.SOUND_EVENT.getKey(e).toString() : null; }

    static String className(Class<?> c) {
        String n = c.getName().substring(c.getPackageName().length() + 1);
        return c.isAnonymousClass() ? n + ":" + className(c.getSuperclass()) : n;
    }

    /** Numbers, booleans, classes and names that a goal was made with. */
    static JsonObject fields(Object goal, Object mob) {
        JsonObject o = new JsonObject();
        for (Class<?> c = goal.getClass(); c != Goal.class && c != Object.class; c = c.getSuperclass()) for (Field f : c.getDeclaredFields()) {
            if (Modifier.isStatic(f.getModifiers()) || f.isSynthetic()) continue;
            try {
                f.setAccessible(true);
                Object v = f.get(goal);
                if (v instanceof Number n) o.addProperty(f.getName(), n);
                else if (v instanceof Boolean b) o.addProperty(f.getName(), b);
                else if (v instanceof Class<?> k) o.addProperty(f.getName(), k.getSimpleName());
                else if (v instanceof Class<?>[] ks) o.addProperty(f.getName(), String.join(",", Arrays.stream(ks).map(Class::getSimpleName).toList()));
                else if (v instanceof TagKey<?> t) o.addProperty(f.getName(), "#" + t.location());
                else if (v instanceof Item i) o.addProperty(f.getName(), BuiltInRegistries.ITEM.getKey(i).toString());
                else if (v instanceof Goal g) { JsonObject in = fields(g, mob); in.addProperty("goal", className(g.getClass())); o.add(f.getName(), in); }
                else if (v instanceof java.util.function.Predicate<?> p && c == TemptGoal.class) {
                    @SuppressWarnings("unchecked") var test = (java.util.function.Predicate<ItemStack>) p;
                    o.addProperty(f.getName(), String.join(",", BuiltInRegistries.ITEM.stream().filter(i -> test.test(new ItemStack(i))).map(i -> BuiltInRegistries.ITEM.getKey(i).getPath()).toList()));
                }
            } catch (Throwable t) { }
        }
        return o;
    }

    static JsonArray goals(Mob m, String name) throws Exception {
        Field f = Mob.class.getDeclaredField(name);
        f.setAccessible(true);
        JsonArray out = new JsonArray();
        for (WrappedGoal w : ((GoalSelector) f.get(m)).getAvailableGoals()) {
            JsonObject o = new JsonObject();
            o.addProperty("priority", w.getPriority());
            o.addProperty("goal", className(w.getGoal().getClass()));
            o.addProperty("flags", w.getGoal().getFlags().toString());
            o.add("with", fields(w.getGoal(), m));
            out.add(o);
        }
        return out;
    }

    static JsonObject run(MinecraftServer server) throws Exception {
        ServerLevel level = server.overworld();
        JsonObject root = new JsonObject();
        for (EntityType<?> t : BuiltInRegistries.ENTITY_TYPE) {
            JsonObject o = new JsonObject();
            Entity e;
            try { e = t.create(level, EntitySpawnReason.COMMAND); } catch (Throwable x) { e = null; }
            if (e == null) continue;
            root.add(EntityType.getKey(t).toString(), o);
            o.addProperty("class", className(e.getClass()));
            JsonArray data = new JsonArray();
            Field items = SynchedEntityData.class.getDeclaredField("itemsById");
            items.setAccessible(true);
            for (Object item : (Object[]) items.get(e.getEntityData())) {
                var v = ((SynchedEntityData.DataItem<?>) item).value();
                var b = new RegistryFriendlyByteBuf(Unpooled.buffer(), server.registryAccess());
                JsonObject d = new JsonObject();
                try {
                    v.write(b);
                    byte[] raw = new byte[b.readableBytes()];
                    b.readBytes(raw);
                    d.addProperty("bytes", HexFormat.of().formatHex(raw));
                } catch (Throwable x) { d.addProperty("error", x.toString()); }
                data.add(d);
            }
            o.add("data", data);
            JsonArray seats = new JsonArray();
            for (var at : t.getDimensions().attachments().getClass().getDeclaredFields()) if (Map.class.isAssignableFrom(at.getType())) {
                at.setAccessible(true);
                o.addProperty("attachments", String.valueOf(at.get(t.getDimensions().attachments())));
            }
            if (e instanceof LivingEntity l) {
                Method hurt = method(l.getClass(), "getHurtSound", net.minecraft.world.damagesource.DamageSource.class);
                o.addProperty("hurt_sound", soundName(hurt.invoke(l, level.damageSources().generic())));
                o.addProperty("death_sound", soundName(call(l, "getDeathSound")));
                o.addProperty("volume", (Number) call(l, "getSoundVolume"));
                o.addProperty("small_fall", soundName(l.getFallSounds().small()));
                o.addProperty("big_fall", soundName(l.getFallSounds().big()));
                var baby = l.getDimensions(Pose.STANDING);
                o.addProperty("width", baby.width());
                try {
                    if (l instanceof Mob m) {
                        m.setBaby(true);
                        var d = l.getDimensions(Pose.STANDING);
                        if (l.isBaby()) { o.addProperty("baby_width", d.width()); o.addProperty("baby_height", d.height()); o.addProperty("baby_eye", d.eyeHeight()); }
                        m.setBaby(false);
                    }
                } catch (Throwable x) { }
            }
            if (e instanceof Mob m) {
                o.addProperty("ambient_sound", soundName(call(m, "getAmbientSound")));
                o.addProperty("ambient_interval", m.getAmbientSoundInterval());
                for (String n : new String[]{"getMaxHeadXRot", "getMaxHeadYRot", "getHeadRotSpeed", "getMaxSpawnClusterSize", "getMaxFallDistance", "removeWhenFarAway", "isPersistenceRequired", "canPickUpLoot", "requiresCustomPersistence"}) {
                    Object v = n.equals("removeWhenFarAway") ? (Object) m.removeWhenFarAway(1e9) : call(m, n);
                    if (v instanceof Number x) o.addProperty(n, x);
                    if (v instanceof Boolean x) o.addProperty(n, x);
                }
                Field xp = Mob.class.getDeclaredField("xpReward");
                xp.setAccessible(true);
                o.addProperty("xp", xp.getInt(m));
                for (String n : new String[]{"moveControl", "lookControl", "jumpControl", "navigation"}) {
                    Field f = Mob.class.getDeclaredField(n);
                    f.setAccessible(true);
                    Object v = f.get(m);
                    if (v != null) o.addProperty(n, className(v.getClass()));
                }
                JsonObject malus = new JsonObject();
                for (PathType p : PathType.values()) if (m.getPathfindingMalus(p) != p.getMalus()) malus.addProperty(p.name(), m.getPathfindingMalus(p));
                o.add("malus", malus);
                o.add("goals", goals(m, "goalSelector"));
                o.add("targets", goals(m, "targetSelector"));
                var step = method(m.getClass(), "playStepSound", BlockPos.class, net.minecraft.world.level.block.state.BlockState.class);
                o.addProperty("step_from", step == null ? "" : step.getDeclaringClass().getSimpleName());
                if (m instanceof net.minecraft.world.entity.animal.Animal a) {
                    o.addProperty("food", String.join(",", BuiltInRegistries.ITEM.stream().filter(i -> { try { return a.isFood(new ItemStack(i)); } catch (Throwable x) { return false; } }).map(i -> BuiltInRegistries.ITEM.getKey(i).getPath()).toList()));
                }
                o.addProperty("placement", String.valueOf(SpawnPlacements.getPlacementType(t).getClass().getName()));
                o.addProperty("height_type", String.valueOf(SpawnPlacements.getHeightmapType(t)));
                o.addProperty("peaceful", t.isAllowedInPeaceful());
                o.addProperty("brain", method(m.getClass(), "customServerAiStep", ServerLevel.class) != null ? method(m.getClass(), "customServerAiStep", ServerLevel.class).getDeclaringClass().getSimpleName() : "");
            }
        }
        JsonObject malus = new JsonObject();
        for (PathType p : PathType.values()) malus.addProperty(p.name(), p.getMalus());
        root.add("path_types", malus);
        JsonObject categories = new JsonObject();
        for (MobCategory c : MobCategory.values()) {
            JsonObject o = new JsonObject();
            o.addProperty("max", c.getMaxInstancesPerChunk());
            o.addProperty("friendly", c.isFriendly());
            o.addProperty("persistent", c.isPersistent());
            o.addProperty("despawn", c.getDespawnDistance());
            o.addProperty("no_despawn", c.getNoDespawnDistance());
            categories.add(c.getName(), o);
        }
        root.add("categories", categories);
        return root;
    }
}
