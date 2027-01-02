import com.google.gson.*;
import io.netty.buffer.*;
import java.io.*;
import java.nio.file.*;
import java.util.*;
import java.util.concurrent.*;
import net.minecraft.SharedConstants;
import net.minecraft.commands.Commands;
import net.minecraft.core.*;
import net.minecraft.core.registries.*;
import net.minecraft.nbt.*;
import net.minecraft.network.*;
import net.minecraft.network.protocol.common.ClientboundUpdateTagsPacket;
import net.minecraft.network.protocol.configuration.*;
import net.minecraft.network.protocol.game.ClientboundUpdateRecipesPacket;
import net.minecraft.resources.*;
import net.minecraft.server.*;
import net.minecraft.server.packs.repository.*;
import net.minecraft.server.permissions.*;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.tags.TagNetworkSerialization;
import net.minecraft.util.*;
import net.minecraft.world.entity.*;
import net.minecraft.world.entity.ai.attributes.*;
import net.minecraft.world.flag.*;
import net.minecraft.world.item.*;
import net.minecraft.world.item.crafting.RecipeManager;
import net.minecraft.world.level.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.*;
import net.minecraft.world.level.dimension.LevelStem;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.material.FluidState;
import net.minecraft.world.phys.shapes.*;

/** Writes the static data Voxspire loads at startup, taken from Mojang's own registries. */
public class GameData {
    static final BlockGetter NONE = EmptyBlockGetter.INSTANCE;
    static final BlockPos ZERO = BlockPos.ZERO;
    static final Map<String, Integer> shapeIds = new LinkedHashMap<>();
    static final JsonArray shapes = new JsonArray();

    interface Get<T> { T get(); }

    static <T> T or(T fallback, Get<T> get) {
        try { return get.get(); } catch (RuntimeException e) { return fallback; }
    }

    static int shape(Get<VoxelShape> get) {
        VoxelShape s = or(Shapes.empty(), get);
        JsonArray boxes = new JsonArray();
        for (var b : s.toAabbs()) {
            for (double v : new double[]{b.minX, b.minY, b.minZ, b.maxX, b.maxY, b.maxZ}) boxes.add(v);
        }
        return shapeIds.computeIfAbsent(boxes.toString(), k -> { shapes.add(boxes); return shapes.size() - 1; });
    }

    static JsonArray classes(Class<?> c) {
        JsonArray a = new JsonArray();
        for (; c != Object.class; c = c.getSuperclass()) a.add(c.getSimpleName());
        return a;
    }

    static int sound(Optional<Holder<SoundEvent>> s) { return s.map(h -> sound(h.value())).orElse(-1); }

    static int sound(SoundEvent s) { return BuiltInRegistries.SOUND_EVENT.getId(s); }

    static JsonObject sounds(BlockSetType t) {
        JsonObject o = new JsonObject();
        o.addProperty("by_hand", t.canOpenByHand());
        o.addProperty("by_wind", t.canOpenByWindCharge());
        o.addProperty("by_arrow", t.canButtonBeActivatedByArrows());
        o.addProperty("everything", t.pressurePlateSensitivity() == BlockSetType.PressurePlateSensitivity.EVERYTHING);
        o.addProperty("door_open", sound(t.doorOpen()));
        o.addProperty("door_close", sound(t.doorClose()));
        o.addProperty("trapdoor_open", sound(t.trapdoorOpen()));
        o.addProperty("trapdoor_close", sound(t.trapdoorClose()));
        o.addProperty("plate_on", sound(t.pressurePlateClickOn()));
        o.addProperty("plate_off", sound(t.pressurePlateClickOff()));
        o.addProperty("button_on", sound(t.buttonClickOn()));
        o.addProperty("button_off", sound(t.buttonClickOff()));
        return o;
    }

    static int bit(boolean b, int at) { return b ? 1 << at : 0; }

    static JsonArray state(BlockState s) {
        JsonArray a = new JsonArray();
        a.add(shape(() -> s.getCollisionShape(NONE, ZERO)));
        a.add(shape(() -> s.getShape(NONE, ZERO)));
        a.add(shape(s::getOcclusionShape));
        a.add(s.getLightEmission());
        a.add(s.getLightDampening());
        a.add(or(0F, () -> s.getDestroySpeed(NONE, ZERO)));
        int f = bit(s.isAir(), 0) | bit(s.canBeReplaced(), 1) | bit(s.requiresCorrectToolForDrops(), 2)
            | bit(or(false, () -> s.isRedstoneConductor(NONE, ZERO)), 3) | bit(s.isRandomlyTicking(), 4)
            | bit(s.propagatesSkylightDown(), 5) | bit(s.canOcclude(), 6)
            | bit(s.useShapeForLightOcclusion(), 8) | bit(or(false, () -> s.isSuffocating(NONE, ZERO)), 9)
            | bit(s.hasBlockEntity(), 10) | bit(s.isSignalSource(), 11) | bit(s.hasAnalogOutputSignal(), 12)
            | bit(s.ignitedByLava(), 13) | bit(s.isSolid(), 14);
        a.add(f);
        FluidState fluid = s.getFluidState();
        a.add(BuiltInRegistries.FLUID.getId(fluid.getType()));
        a.add(fluid.getAmount());
        a.add(s.getPistonPushReaction().ordinal());
        int sturdy = 0, i = 0;
        for (SupportType t : SupportType.values()) {
            for (Direction d : Direction.values()) sturdy |= bit(or(false, () -> s.isFaceSturdy(NONE, ZERO, d, t)), i++);
        }
        a.add(sturdy);
        a.add(s.instrument().ordinal());
        return a;
    }

    static void packet(DataOutputStream out, int id, java.util.function.Consumer<RegistryFriendlyByteBuf> body, RegistryAccess access) {
        RegistryFriendlyByteBuf buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        buf.writeVarInt(id);
        body.accept(buf);
        byte[] bytes = ByteBufUtil.getBytes(buf);
        try { out.writeInt(bytes.length); out.write(bytes); } catch (IOException e) { throw new UncheckedIOException(e); }
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    static void tagIds(RegistryAccess access, ResourceKey key, JsonObject out) {
        Registry<Object> registry = (Registry<Object>) access.lookupOrThrow(key);
        registry.getTags().forEach(tag -> {
            JsonArray ids = new JsonArray();
            for (Holder<Object> h : tag) ids.add(registry.getId(h.value()));
            out.add(tag.key().location().getPath(), ids);
        });
    }

    static DataOutputStream open(Path p) throws IOException {
        return new DataOutputStream(new BufferedOutputStream(Files.newOutputStream(p)));
    }

    public static void main(String[] args) throws Exception {
        Path dir = Path.of(args[0]);
        Files.createDirectories(dir);
        Vanilla.Loaded loaded = Vanilla.load();
        PackRepository packs = loaded.packs();
        RegistryAccess.Frozen access = loaded.registries().compositeAccess();

        List<KnownPack> known = packs.openAllSelected().stream().flatMap(p -> p.location().knownPackInfo().stream()).toList();
        var ops = access.createSerializationContext(NbtOps.INSTANCE);
        for (boolean knows : new boolean[]{true, false}) {
            try (var out = open(dir.resolve(knows ? "registries_known.bin" : "registries_full.bin"))) {
                RegistrySynchronization.packRegistries(ops, loaded.registries().getAccessFrom(RegistryLayer.WORLD), knows ? Set.copyOf(known) : Set.of(),
                    (key, entries) -> packet(out, 7, b -> ClientboundRegistryDataPacket.STREAM_CODEC.encode(b, new ClientboundRegistryDataPacket(key, entries)), access));
                packet(out, 14, b -> ClientboundUpdateTagsPacket.STREAM_CODEC.encode(b,
                    new ClientboundUpdateTagsPacket(TagNetworkSerialization.serializeTagsToNetwork(loaded.registries()))), access);
            }
        }
        try (var out = open(dir.resolve("packets.bin"))) {
            packet(out, 15, b -> ClientboundSelectKnownPacks.STREAM_CODEC.encode(b, new ClientboundSelectKnownPacks(known)), access);
            packet(out, 13, b -> ClientboundUpdateEnabledFeaturesPacket.STREAM_CODEC.encode(b,
                new ClientboundUpdateEnabledFeaturesPacket(FeatureFlags.REGISTRY.toNames(FeatureFlags.DEFAULT_FLAGS))), access);
            RecipeManager recipes = loaded.managers().getRecipeManager();
            recipes.finalizeRecipeLoading(FeatureFlags.DEFAULT_FLAGS);
            packet(out, 137, b -> ClientboundUpdateRecipesPacket.STREAM_CODEC.encode(b,
                new ClientboundUpdateRecipesPacket(recipes.getSynchronizedItemProperties(), recipes.getSynchronizedStonecutterRecipes())), access);
        }

        JsonObject root = new JsonObject();
        JsonArray states = new JsonArray();
        for (int i = 0; i < Block.BLOCK_STATE_REGISTRY.size(); i++) states.add(state(Block.BLOCK_STATE_REGISTRY.byId(i)));
        root.add("shapes", shapes);
        root.add("states", states);

        JsonArray blocks = new JsonArray();
        for (Block b : BuiltInRegistries.BLOCK) {
            JsonObject o = new JsonObject();
            o.addProperty("name", BuiltInRegistries.BLOCK.getKey(b).toString());
            o.add("classes", classes(b.getClass()));
            o.addProperty("resistance", b.getExplosionResistance());
            o.addProperty("friction", b.getFriction());
            o.addProperty("speed", b.getSpeedFactor());
            o.addProperty("jump", b.getJumpFactor());
            var s = b.defaultBlockState().getSounds().flatMap(access::get).map(Holder::value).orElse(net.minecraft.world.level.block.sounds.BlockSoundSet.EMPTY);
            o.addProperty("place_sound", sound(s.placeSound()));
            o.addProperty("volume", s.volume());
            o.addProperty("pitch", s.pitch());
            o.addProperty("break_sound", sound(s.breakSound()));
            o.addProperty("step_sound", sound(s.stepSound()));
            o.addProperty("hit_sound", sound(s.hitSound()));
            o.addProperty("fall_sound", sound(s.fallSound()));
            for (String odds : new String[]{"igniteOdds", "burnOdds"}) {
                var field = FireBlock.class.getDeclaredField(odds);
                field.setAccessible(true);
                o.addProperty(odds, ((it.unimi.dsi.fastutil.objects.Object2IntMap<?>) field.get(Blocks.FIRE)).getInt(b));
            }
            b.getLootTable().ifPresent(t -> o.addProperty("loot", t.identifier().getPath()));
            JsonObject refs = new JsonObject();
            for (Class<?> c = b.getClass(); c != Block.class; c = c.getSuperclass()) {
                for (var field : c.getDeclaredFields()) {
                    if (java.lang.reflect.Modifier.isStatic(field.getModifiers())) continue;
                    field.setAccessible(true);
                    Object v = field.get(b);
                    if (v instanceof Block other) refs.addProperty(field.getName(), BuiltInRegistries.BLOCK.getId(other));
                    if (v instanceof BlockState other) refs.addProperty(field.getName(), BuiltInRegistries.BLOCK.getId(other.getBlock()));
                    if (v instanceof ResourceKey<?> key && key.registryKey().equals(Registries.BLOCK)) {
                        refs.addProperty(field.getName(), BuiltInRegistries.BLOCK.getId(BuiltInRegistries.BLOCK.getValue(key.identifier())));
                    }
                    if (v instanceof net.minecraft.util.valueproviders.IntProvider n) {
                        JsonArray range = new JsonArray();
                        range.add(n.minInclusive());
                        range.add(n.maxInclusive());
                        o.add(field.getName(), range);
                    }
                    if (v instanceof Integer n) o.addProperty(field.getName(), n);
                    if (v instanceof BlockSetType t) o.add("sounds", sounds(t));
                    if (v instanceof WoodType t) {
                        JsonObject all = sounds(t.setType());
                        all.addProperty("open", sound(t.fenceGateOpen()));
                        all.addProperty("close", sound(t.fenceGateClose()));
                        o.add("sounds", all);
                    }
                }
            }
            o.add("refs", refs);
            blocks.add(o);
        }
        root.add("blocks", blocks);
        JsonArray instruments = new JsonArray();
        for (var i : net.minecraft.world.level.block.state.properties.NoteBlockInstrument.values()) {
            JsonObject o = new JsonObject();
            o.addProperty("name", i.getSerializedName());
            o.addProperty("above", i.worksAboveNoteBlock());
            o.addProperty("tunable", i.isTunable());
            o.addProperty("sound", sound(i.getSoundEvent().value()));
            instruments.add(o);
        }
        root.add("instruments", instruments);

        JsonArray items = new JsonArray();
        for (Item it : BuiltInRegistries.ITEM) {
            JsonObject o = new JsonObject();
            o.addProperty("name", BuiltInRegistries.ITEM.getKey(it).toString());
            o.add("classes", classes(it.getClass()));
            o.addProperty("max_stack", it.getDefaultMaxStackSize());
            if (it.getCraftingRemainder() != null) o.addProperty("remainder", BuiltInRegistries.ITEM.getId(it.getCraftingRemainder().item().value()));
            if (it instanceof BlockItem bi) o.addProperty("block", BuiltInRegistries.BLOCK.getKey(bi.getBlock()).toString());
            for (Class<?> c = it.getClass(); c != Object.class; c = c.getSuperclass()) {
                for (var field : c.getDeclaredFields()) {
                    if (java.lang.reflect.Modifier.isStatic(field.getModifiers())) continue;
                    field.setAccessible(true);
                    Object v = field.get(it);
                    if (v instanceof Block other && !field.getName().equals("block")) o.addProperty(field.getName(), BuiltInRegistries.BLOCK.getKey(other).toString());
                    if (v instanceof Direction d) o.addProperty(field.getName(), d.getName());
                    if (v instanceof EntityType<?> t) o.addProperty(field.getName(), EntityType.getKey(t).toString());
                }
            }
            items.add(o);
        }
        root.add("items", items);

        JsonArray entities = new JsonArray();
        for (EntityType<?> t : BuiltInRegistries.ENTITY_TYPE) {
            JsonObject o = new JsonObject();
            o.addProperty("name", EntityType.getKey(t).toString());
            o.addProperty("width", t.getWidth());
            o.addProperty("height", t.getHeight());
            o.addProperty("eye", t.getDimensions().eyeHeight());
            o.addProperty("category", t.getCategory().getName());
            o.addProperty("range", t.clientTrackingRange());
            o.addProperty("interval", t.hasUpdateInterval() ? t.updateInterval() : 0);
            o.addProperty("fire_immune", t.fireImmune());
            o.addProperty("track_deltas", t.trackDeltas());
            o.addProperty("serialize", t.canSerialize());
            if (DefaultAttributes.hasSupplier(t)) {
                @SuppressWarnings("unchecked") AttributeSupplier sup = DefaultAttributes.getSupplier((EntityType<? extends LivingEntity>) t);
                JsonObject at = new JsonObject();
                for (Attribute x : BuiltInRegistries.ATTRIBUTE) {
                    Holder<Attribute> h = BuiltInRegistries.ATTRIBUTE.wrapAsHolder(x);
                    if (sup.hasAttribute(h)) at.addProperty(BuiltInRegistries.ATTRIBUTE.getKey(x).toString(), sup.getBaseValue(h));
                }
                o.add("attributes", at);
            }
            // Where riders sit, and how high the entity's own seat point is.
            JsonArray seats = new JsonArray();
            var points = t.getDimensions().attachments();
            for (int i = 0; ; i++) {
                var at = points.getNullable(net.minecraft.world.entity.EntityAttachment.PASSENGER, i, 0);
                if (at == null || i >= 8) break;
                JsonArray xyz = new JsonArray();
                xyz.add(at.x);
                xyz.add(at.y);
                xyz.add(at.z);
                seats.add(xyz);
            }
            o.add("seats", seats);
            o.addProperty("ride", points.get(net.minecraft.world.entity.EntityAttachment.VEHICLE, 0, 0).y);
            entities.add(o);
        }
        root.add("entities", entities);

        JsonObject dynamic = new JsonObject();
        for (var key : List.of(Registries.BIOME, Registries.DIMENSION_TYPE, Registries.WORLD_CLOCK, Registries.DAMAGE_TYPE, Registries.CHAT_TYPE, Registries.ENCHANTMENT, Registries.BANNER_PATTERN,
            Registries.JUKEBOX_SONG, Registries.PAINTING_VARIANT, Registries.WOLF_VARIANT, Registries.CAT_VARIANT, Registries.PIG_VARIANT, Registries.COW_VARIANT, Registries.CHICKEN_VARIANT,
            Registries.FROG_VARIANT, Registries.TRIM_MATERIAL, Registries.TRIM_PATTERN)) {
            JsonArray names = new JsonArray();
            access.lookupOrThrow(key).listElements().forEach(e -> names.add(e.key().identifier().toString()));
            dynamic.add(key.identifier().toString(), names);
        }
        root.add("dynamic", dynamic);
        JsonObject tags = new JsonObject();
        for (var key : List.of(Registries.BLOCK, Registries.ITEM, Registries.FLUID, Registries.ENTITY_TYPE, Registries.BIOME, Registries.DAMAGE_TYPE, Registries.ENCHANTMENT, Registries.BANNER_PATTERN, Registries.PAINTING_VARIANT, Registries.POTION)) {
            JsonObject byTag = new JsonObject();
            tagIds(access, key, byTag);
            tags.add(key.identifier().getPath(), byTag);
        }
        root.add("tags", tags);
        Files.writeString(dir.resolve("gamedata.json"), new Gson().toJson(root));
        System.out.println("shapes " + shapes.size() + " states " + states.size() + " known packs " + known);
        System.exit(0);
    }
}
