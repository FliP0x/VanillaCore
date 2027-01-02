package light;

import org.bukkit.util.Vector;
import java.lang.reflect.Method;
import java.util.*;
import java.util.concurrent.*;
import java.util.function.*;
import net.kyori.adventure.text.Component;
import org.bukkit.*;
import org.bukkit.block.*;
import org.bukkit.block.data.BlockData;
import org.bukkit.entity.*;
import org.bukkit.inventory.*;
import org.bukkit.util.*;

@SuppressWarnings({"unchecked", "rawtypes", "deprecation", "removal"})
final class Blocks {
    static Block at(World w, int x, int y, int z) { return Light.as(Block.class, new Place(w, x, y, z)); }
    /** What a block is, of whichever kind it is. */
    static State state(BlockData d) { var b = Light.body(d, Data.class); return b != null ? b.s : Light.deep != null && d != null ? Light.deep.state(d) : null; }
    static BlockData data(State s) { return Light.deep != null ? Light.deep.data(s) : Light.as((Class<BlockData>) Names.datas.getOrDefault(s.name, BlockData.class), new Data(s)); }
    static String text(BlockData d) { return state(d).toString(); }
    static Material material(String n) { var m = Material.matchMaterial(n); return m == null ? Material.STONE : m; }
    static final BlockFace[] ROUND = {BlockFace.SOUTH, BlockFace.SOUTH_SOUTH_WEST, BlockFace.SOUTH_WEST, BlockFace.WEST_SOUTH_WEST, BlockFace.WEST, BlockFace.WEST_NORTH_WEST, BlockFace.NORTH_WEST, BlockFace.NORTH_NORTH_WEST, BlockFace.NORTH, BlockFace.NORTH_NORTH_EAST, BlockFace.NORTH_EAST, BlockFace.EAST_NORTH_EAST, BlockFace.EAST, BlockFace.EAST_SOUTH_EAST, BlockFace.SOUTH_EAST, BlockFace.SOUTH_SOUTH_EAST};

    static final class Data extends Light.Body {
        final State s; Data(State s) { this.s = s; }
        Object same() { return s; }
        public Material getMaterial() { return material(s.name); }
        public Material getPlacementMaterial() { if (s.name.endsWith("_cauldron")) return Material.CAULDRON; if (s.name.equals("big_dripleaf_stem")) return Material.BIG_DRIPLEAF; var i = Tables.blocks.get(s.name).t().str("item"); return i == null ? Material.AIR : material(i); }
        public String getAsString() { return "minecraft:" + s; }
        public String getAsString(boolean less) {
            if (!less) return getAsString(); var first = Tables.blocks.get(s.name).first(); var c = s.copy(); c.props.entrySet().removeIf(e -> e.getValue().equals(first.props.get(e.getKey()))); return "minecraft:" + c;
        }
        public String toString() { return "CraftBlockData{" + getAsString() + "}"; }
        public Object clone() { return data(s.copy()); }
        public boolean matches(BlockData o) { var t = state(o); return t.name.equals(s.name) && t.props.equals(s.props); }
        public BlockData merge(BlockData o) { var c = s.copy(); var n = state(o); if (n.said == null) throw new IllegalArgumentException("Data not created via string parsing"); if (!n.name.equals(s.name)) throw new IllegalArgumentException("States have different types (got " + n + ", expected " + s + ")"); n.said.forEach(k -> c.props.put(k, n.props.get(k))); return data(c); }
        public void copyTo(BlockData o) { var t = state(o); s.props.forEach((k, v) -> { if (t.props.containsKey(k)) t.props.put(k, v); }); }
        private Tables.Block of() { return Tables.blocks.get(s.name); }
        public boolean isOccluding() { return of().is(s, Tables.S_OCCLUDES); } public int getLightEmission() { return of().state(s, 0) & 15; } public Color getMapColor() { return Color.fromRGB(Tables.COLOURS[Math.min(61, of().state(s, 3))]); }
        public boolean isReplaceable() { return Tables.blocks.get(s.name).bit(Tables.REPLACEABLE); }
        public boolean requiresCorrectToolForDrops() { return of().is(s, Tables.S_TOOL); }
        private Tag dig(ItemStack i) { return Light.more("dig", new Tag().with("state", s.toString()).with("tool", i == null || i.isEmpty() ? null : Thing.of(i).tag())); }
        public float getDestroySpeed(ItemStack i, boolean more) { float v = (float) dig(i).dec("speed", 1); int l = more && v > 1 && i != null ? i.getEnchantmentLevel((org.bukkit.enchantments.Enchantment) Names.one(org.bukkit.enchantments.Enchantment.class, "efficiency")) : 0; return l > 0 ? v + l * l + 1 : v; }
        private Tag shape() { return (Tag) Light.facts.computeIfAbsent(List.of("shape", s.toString()), x -> Light.more("shape", new Tag().with("state", s.toString()))); } public boolean isFaceSturdy(BlockFace f, org.bukkit.block.BlockSupport b) { int d = List.of(BlockFace.DOWN, BlockFace.UP, BlockFace.NORTH, BlockFace.SOUTH, BlockFace.WEST, BlockFace.EAST).indexOf(f); if (d < 0) throw new IllegalArgumentException("unsupported face " + f); return (shape().num("sturdy", 0) >> b.ordinal() * 6 + d & 1) != 0; }
        public VoxelShape getCollisionShape(Location l) { return Place.shape(shape().list("boxes")); }
        public boolean isPreferredTool(ItemStack i) { return !requiresCorrectToolForDrops() || dig(i).on("right"); }
        public boolean isSupported(Block b) { return true; } public boolean isSupported(Location l) { return true; }
        public boolean isRandomlyTicked() { return of().is(s, Tables.S_TICKS); }
        public BlockState createBlockState() { return snap(null, s.copy(), new Tag()); }
        public SoundGroup getSoundGroup() { return Light.as(SoundGroup.class, new Light.Body() { Object sound(String k) { var n = "block." + s.name + "." + k; return Names.one(Sound.class, Tables.lists.get("sound_event").contains(n) ? n : "block.stone." + k); } public float getVolume() { return 1; } public float getPitch() { return 1; } public Object getBreakSound() { return sound("break"); } public Object getStepSound() { return sound("step"); } public Object getPlaceSound() { return sound("place"); } public Object getHitSound() { return sound("hit"); } public Object getFallSound() { return sound("fall"); } }); }
        public PistonMoveReaction getPistonMoveReaction() { return switch (of().state(s, 2)) { case 1 -> PistonMoveReaction.PUSH_ONLY; case 2 -> PistonMoveReaction.BREAK; case 3 -> PistonMoveReaction.BLOCK; case 4 -> PistonMoveReaction.IGNORE; default -> PistonMoveReaction.MOVE; }; }
        Object kind() { return Names.one(BlockType.class, s.name); }

        public boolean hasFace(BlockFace f) { return !"false".equals(s.props.getOrDefault(f.name().toLowerCase(Locale.ROOT), "false")); }
        public void setFace(BlockFace f, boolean on) { s.props.replace(f.name().toLowerCase(Locale.ROOT), "" + on); }
        public Set<BlockFace> getAllowedFaces() { var r = EnumSet.noneOf(BlockFace.class); for (var f : BlockFace.values()) if (s.props.containsKey(f.name().toLowerCase(Locale.ROOT))) r.add(f); return r; }
        // Both list the instruments in the same order.
        public Instrument getInstrument() { return Instrument.values()[List.copyOf(all("instrument")).indexOf(s.props.get("instrument"))]; } public void setInstrument(Instrument i) { s.props.put("instrument", List.copyOf(all("instrument")).get(i.ordinal())); }
        public Note getNote() { return new Note(Integer.parseInt(s.props.get("note"))); } public void setNote(Note n) { s.props.put("note", "" + n.getId()); }
        public Set<BlockFace> getFaces() { if (s.props.containsKey("facing")) { var r = EnumSet.noneOf(BlockFace.class); all("facing").forEach(v -> r.add(BlockFace.valueOf(v.toUpperCase(Locale.ROOT)))); return r; } var r = getAllowedFaces(); r.removeIf(f -> !hasFace(f)); return r; }
        public Set<BlockFace> getVerticalDirections() { return EnumSet.of(BlockFace.UP, BlockFace.DOWN); } public Set<org.bukkit.block.data.Rail.Shape> getShapes() { var r = EnumSet.noneOf(org.bukkit.block.data.Rail.Shape.class); all("shape").forEach(v -> r.add(org.bukkit.block.data.Rail.Shape.valueOf(v.toUpperCase(Locale.ROOT)))); return r; }
        private boolean numbered(int i, String a, String b, Boolean to) { var k = a + i + b; if (!s.props.containsKey(k)) throw new IllegalArgumentException("there is no such place: " + i); if (to != null) s.props.put(k, "" + to); return s.props.get(k).equals("true"); } private Set<Integer> numbered(String a, String b) { var r = new TreeSet<Integer>(); for (int i = 0; i < 6; i++) if ("true".equals(s.props.get(a + i + b))) r.add(i); return r; }
        public Set<Integer> getBottles() { return numbered("has_bottle_", ""); } public int getMaximumBottles() { return 3; } public boolean hasBottle(int i) { return numbered(i, "has_bottle_", "", null); } public void setBottle(int i, boolean b) { numbered(i, "has_bottle_", "", b); } public Set<Integer> getOccupiedSlots() { return numbered("slot_", "_occupied"); } public int getMaximumOccupiedSlots() { return 6; } public boolean isSlotOccupied(int i) { return numbered(i, "slot_", "_occupied", null); } public void setSlotOccupied(int i, boolean b) { numbered(i, "slot_", "_occupied", b); }
        public void mirror(org.bukkit.block.structure.Mirror m) {
            if (m == org.bukkit.block.structure.Mirror.NONE) return; boolean lr = m == org.bukkit.block.structure.Mirror.LEFT_RIGHT; UnaryOperator<String> flip = d -> switch (d) { case "north" -> lr ? "south" : d; case "south" -> lr ? "north" : d; case "east" -> lr ? d : "west"; case "west" -> lr ? d : "east"; default -> d; };
            if (s.props.containsKey("facing")) { var old = s.props.get("facing"); s.props.put("facing", flip.apply(old)); if (s.props.containsKey("hinge")) s.props.compute("hinge", (k, v) -> v.equals("left") ? "right" : "left"); } if (s.props.containsKey("rotation")) s.props.compute("rotation", (k, v) -> "" + ((lr ? 8 : 16) - Integer.parseInt(v) + 16) % 16);
            if (s.props.containsKey("north")) { var old = new HashMap<>(s.props); List.of("north", "east", "south", "west").forEach(d -> s.props.put(flip.apply(d), old.get(d))); }
            if (s.props.containsKey("shape") && s.props.get("shape").matches("(inner|outer)_(left|right)")) s.props.compute("shape", (k, v) -> v.endsWith("left") ? v.replace("left", "right") : v.replace("right", "left"));
        }
        public Set<Axis> getAxes() { var r = EnumSet.noneOf(Axis.class); all("axis").forEach(v -> { if (v.length() == 1) r.add(Axis.valueOf(v.toUpperCase(Locale.ROOT))); }); return r; }
        public BlockFace getRotation() { return ROUND[Integer.parseInt(s.props.get("rotation"))]; }
        public void setRotation(BlockFace f) { s.props.put("rotation", "" + List.of(ROUND).indexOf(f)); }
        public void rotate(org.bukkit.block.structure.StructureRotation r) { int n = switch (r) { case NONE -> 0; case CLOCKWISE_90 -> 1; case CLOCKWISE_180 -> 2; case COUNTERCLOCKWISE_90 -> 3; }; while (n-- > 0) turn(); }
        private void turn() {
            var way = List.of("north", "east", "south", "west"); UnaryOperator<String> next = d -> way.contains(d) ? way.get((way.indexOf(d) + 1) % 4) : d;
            if (s.props.containsKey("facing")) s.props.compute("facing", (k, v) -> next.apply(v)); if (s.props.containsKey("axis")) s.props.compute("axis", (k, v) -> v.equals("x") ? "z" : v.equals("z") ? "x" : v); if (s.props.containsKey("rotation")) s.props.compute("rotation", (k, v) -> "" + (Integer.parseInt(v) + 4) % 16);
            if (s.props.containsKey("north")) { var old = new HashMap<>(s.props); way.forEach(d -> s.props.put(next.apply(d), old.get(d))); }
        }
        private List<String> all(String k) { return Tables.blocks.get(s.name).props().getOrDefault(k, List.of()); }
        /** Most are called after what they say, like `isPowered` and `setFacing`. */
        @Override Object other(Method m, Object[] a) {
            var n = m.getName(); int cut = n.startsWith("is") ? 2 : n.startsWith("get") || n.startsWith("set") || n.startsWith("has") ? 3 : 0; if (cut == 0) return Light.NONE;
            var k = Tables.snake(n.substring(cut));
            if (k.startsWith("maximum_") || k.startsWith("minimum_")) { var l = all(k.substring(8)); return l.isEmpty() ? Light.NONE : Integer.parseInt(k.startsWith("max") ? l.getLast() : l.getFirst()); }
            if (a != null && a[0] instanceof BlockFace f && (a.length > 1 || !n.startsWith("set"))) { var p = f.name().toLowerCase(Locale.ROOT); if (!s.props.containsKey(p)) return Light.NONE; if (a.length == 1) return read(s.props.get(p), m.getReturnType()); s.props.put(p, a[1].toString().toLowerCase(Locale.ROOT)); return null; }
            if (k.equals("attached_face")) k = "face"; if (!s.props.containsKey(k)) k = switch (k) { case "tilt" -> "tilt"; case "record" -> "has_record"; case "book" -> "has_book"; case "bottle_0", "bottle_1" -> "has_" + k; case "conditional" -> "conditional"; case "end_portal" , "eye" -> "eye"; case "vertical_direction" -> "vertical_direction"; default -> k; };
            var v = s.props.get(k); if (v == null) return Light.NONE;
            if (n.startsWith("set")) {
                var t = a[0].toString().toLowerCase(Locale.ROOT); var l = all(k);
                if (!l.contains(t)) t = switch (t) { case "top" -> "upper"; case "bottom" -> "lower"; default -> t; };
                if (!l.contains(t)) throw new IllegalArgumentException(k + " of " + s.name + " cannot be " + t); s.props.put(k, t); return null;
            }
            return read(v, m.getReturnType());
        }
        private static Object read(String v, Class<?> to) {
            if (to == boolean.class) return !v.equals("false") && !v.equals("none"); if (to == int.class) return Integer.parseInt(v); if (!to.isEnum()) { return Light.NONE; }
            var w = v.equals("upper") ? "top" : v.equals("lower") ? "bottom" : v; Object found = Light.NONE;
            for (Object e : to.getEnumConstants()) { var n = ((Enum) e).name(); if (n.equalsIgnoreCase(w) || n.equalsIgnoreCase(v)) found = e; }
            return found;
        }
    }

    /** What was found out about blocks, for as long as nothing can have changed. */
    private static final Map<Object, Tag> looked = new ConcurrentHashMap<>(); private static volatile int when;
    static Tag see(Place p) {
        if (Light.rest != null) Light.settle();
        if (when < Light.now() || looked.size() > 5000) { looked.clear(); when = Light.stamp; }
        return looked.computeIfAbsent(p.same(), k -> { var r = Light.see(Light.BLOCK, q -> q.str(Worlds.ours(p.w)).i32(p.x).i32(p.y).i32(p.z)); var t = r.maybe(r::tag); return t == null ? new Tag() : t; });
    }

    static class Place extends Light.Body {
        /** Whether it goes somewhere else than into the running world. */
        boolean keep(State s, Tag t) { return false; }
        final World w; final int x, y, z;
        Place(World w, int x, int y, int z) { this.w = w; this.x = x; this.y = y; this.z = z; }
        record K(World w, int x, int y, int z) {}
        Object same() { return new K(w, x, y, z); }
        Tag see() { return Blocks.see(this); }
        State state() { var s = see().str("state"); return s == null ? new State(y < w.getMinHeight() || y >= w.getMaxHeight() ? "void_air" : "air") : State.read(s); }
        Tables.Block kind() { return Tables.blocks.get(state().name); }
        public World getWorld() { return w; } public int getX() { return x; } public int getY() { return y; } public int getZ() { return z; }
        public Location getLocation() { return new Location(w, x, y, z); }
        public Location getLocation(Location l) { if (l != null) { l.set(x, y, z); l.setWorld(w); l.setYaw(0); l.setPitch(0); } return l; }
        public Chunk getChunk() { return w.getChunkAt(x >> 4, z >> 4); }
        public String toString() { return "Block{world=" + w.getName() + ",x=" + x + ",y=" + y + ",z=" + z + ",type=" + state().name + "}"; }
        public Block getRelative(int a, int b, int c) { return at(w, x + a, y + b, z + c); }
        public Block getRelative(BlockFace f) { return getRelative(f, 1); }
        public Block getRelative(BlockFace f, int n) { return getRelative(f.getModX() * n, f.getModY() * n, f.getModZ() * n); }
        public BlockFace getFace(Block o) { for (var f : BlockFace.values()) if (x + f.getModX() == o.getX() && y + f.getModY() == o.getY() && z + f.getModZ() == o.getZ()) return f; return null; }
        public Material getType() { return material(state().name); }
        public BlockData getBlockData() { return data(state()); }
        public byte getData() { return 0; }
        public BlockState getState() { return snap(this, state(), see().copy()); }
        public BlockState getState(boolean copy) { return getState(); }
        public void setType(Material m) { setType(m, true); }
        public void setType(Material m, boolean physics) { put(m.getKey().getKey(), physics); }
        public void setBlockData(BlockData d) { setBlockData(d, true); }
        public void setBlockData(BlockData d, boolean physics) { put(text(d), physics); }
        boolean put(String s, boolean physics) { return Light.ask(Light.PUT, p -> p.str(Worlds.ours(w)).i32(x).i32(y).i32(z).str(s).bool(physics)).bool(); }
        public Biome getBiome() { return Names.one(Biome.class, Objects.requireNonNullElse(see().str("biome"), "plains")); }
        public Biome getComputedBiome() { return getBiome(); }
        public void setBiome(Biome b) { w.setBiome(x, y, z, b); }
        public byte getLightFromSky() { return (byte) see().num("sky", 15); }
        public byte getLightFromBlocks() { return (byte) see().num("light", 0); }
        public byte getLightLevel() { return (byte) Math.max(getLightFromSky(), getLightFromBlocks()); }
        public boolean isBlockPowered() { return see().on("power"); } public boolean isBlockIndirectlyPowered() { return see().on("power"); }
        public boolean isBlockFacePowered(BlockFace f) { return isBlockPowered(); }
        public int getBlockPower() { return isBlockPowered() ? 15 : 0; } public int getBlockPower(BlockFace f) { return getBlockPower(); }
        public boolean isEmpty() { return state().name.endsWith("air") && getType().isAir(); }
        public boolean isLiquid() { return state().name.equals("water") || state().name.equals("lava"); }
        public boolean isBuildable() { return isSolid(); } public boolean isSolid() { return kind().bit(Tables.SOLID); }
        public boolean isBurnable() { return kind().bit(Tables.IGNITES); } public boolean isReplaceable() { return kind().bit(Tables.REPLACEABLE); }
        public boolean isCollidable() { return kind().bit(Tables.COLLIDES); } public boolean isPassable() { return boxes().isEmpty(); } public boolean isSuffocating() { return kind().is(state(), Tables.S_STIFLES); }
        public double getTemperature() { return 0.8; } public double getHumidity() { return 0.4; }
        public PistonMoveReaction getPistonMoveReaction() { return getBlockData().getPistonMoveReaction(); }
        public SoundGroup getBlockSoundGroup() { return getBlockData().getSoundGroup(); } public SoundGroup getBlockData_() { return null; }
        public String getTranslationKey() { return translationKey(); } public String translationKey() { return "block.minecraft." + state().name; }
        List<BoundingBox> boxes() { return boxes(see().list("boxes")); } static VoxelShape shape(List<?> all) { var l = boxes(all); return Light.as(VoxelShape.class, new Light.Body() { public Collection getBoundingBoxes() { return l; } public boolean overlaps(BoundingBox o) { return l.stream().anyMatch(b -> b.overlaps(o)); } }); }
        static List<BoundingBox> boxes(List<?> all) { var l = new ArrayList<BoundingBox>(); for (var b : all) { var n = Arrays.stream(b.toString().replaceAll("[^0-9.eE,-]", "").split(",")).mapToDouble(Double::parseDouble).toArray(); l.add(new BoundingBox(n[0], n[1], n[2], n[3], n[4], n[5])); } return l; }
        public BoundingBox getBoundingBox() { BoundingBox r = null; for (var b : boxes()) r = r == null ? b : r.union(b); return r == null ? new BoundingBox() : r.shift(x, y, z); }
        public VoxelShape getCollisionShape() { var l = boxes(); return Light.as(VoxelShape.class, new Light.Body() { public Collection getBoundingBoxes() { return l; } public boolean overlaps(BoundingBox o) { return l.stream().anyMatch(b -> b.overlaps(o)); } }); }
        public RayTraceResult rayTrace(Location from, Vector way, double most, FluidCollisionMode m) { RayTraceResult best = null; for (var b : boxes()) { var r = b.shift(x, y, z).rayTrace(from.toVector(), way, most); if (r != null && (best == null || r.getHitPosition().distanceSquared(from.toVector()) < best.getHitPosition().distanceSquared(from.toVector()))) best = r; } return best == null ? null : new RayTraceResult(best.getHitPosition(), (Block) me(), best.getHitBlockFace()); }
        private Tag here(ItemStack i, Entity e) { return new Tag().with("world", Worlds.ours(w)).with("x", x).with("y", y).with("z", z).with("tool", i == null ? null : i.isEmpty() ? new Tag() : Thing.of(i).tag()).with("who", e == null ? null : Nbt.ints(e.getUniqueId())); }
        public boolean breakNaturally() { return breakNaturally((ItemStack) null); } public boolean breakNaturally(ItemStack i) { return breakNaturally(i, false, false); } public boolean breakNaturally(boolean a, boolean b) { return breakNaturally(null, a, b); } public boolean breakNaturally(ItemStack i, boolean a, boolean b, boolean c) { return breakNaturally(i, a, b); }
        public boolean breakNaturally(ItemStack i, boolean seen, boolean xp) { return Light.more("break", here(i, null).with("xp", xp)).on("done"); }
        public float getBreakSpeed(Player p) { return (float) Light.more("speed", new Tag().with("state", state().toString()).with("who", Nbt.ints(p.getUniqueId()))).dec("speed", 0); } public float getDestroySpeed(ItemStack i) { return getDestroySpeed(i, false); } public float getDestroySpeed(ItemStack i, boolean b) { return getBlockData().getDestroySpeed(i, b); }
        public Collection<ItemStack> getDrops() { return getDrops(null); } public Collection<ItemStack> getDrops(ItemStack i) { return getDrops(i, null); }
        public Collection<ItemStack> getDrops(ItemStack i, Entity e) { return new ArrayList<>(Light.more("drops", here(i, e)).list("items").stream().map(o -> (ItemStack) Thing.read((Tag) o)).toList()); }
        public boolean isPreferredTool(ItemStack i) { return getBlockData().isPreferredTool(i); } public boolean isValidTool(ItemStack i) { return isPreferredTool(i); }
        boolean act(String what) { return Light.more("block", here(null, null).with("do", what)).on("done"); }
        public void tick() { act("tick"); } public void randomTick() { act("random tick"); } public void fluidTick() { act("tick"); } public boolean applyBoneMeal(BlockFace f) { return act("bone meal"); } public boolean isBlockFaceIndirectlyPowered(BlockFace f) { return isBlockIndirectlyPowered(); }
        public boolean canPlace(BlockData d) { return true; }
        public void setMetadata(String k, org.bukkit.metadata.MetadataValue v) { Keep.notes.set(same(), k, v); } public List getMetadata(String k) { return Keep.notes.get(same(), k); } public boolean hasMetadata(String k) { return !getMetadata(k).isEmpty(); } public void removeMetadata(String k, org.bukkit.plugin.Plugin p) { Keep.notes.remove(same(), k, p); }
    }

    // ---- what a block is and has at one moment ----
    static final Map<String, Class<?>> KINDS = new HashMap<>();
    static {
        Object[] l = {"chest", Chest.class, "trapped_chest", Chest.class, "barrel", Barrel.class, "furnace", Furnace.class, "blast_furnace", BlastFurnace.class, "smoker", Smoker.class, "hopper", Hopper.class, "dispenser", Dispenser.class, "dropper", Dropper.class, "crafter", Crafter.class, "brewing_stand", BrewingStand.class, "beacon", Beacon.class,
            "jukebox", Jukebox.class, "lectern", Lectern.class, "decorated_pot", DecoratedPot.class, "campfire", Campfire.class, "soul_campfire", Campfire.class, "command_block", CommandBlock.class, "chain_command_block", CommandBlock.class, "repeating_command_block", CommandBlock.class, "beehive", Beehive.class, "bee_nest", Beehive.class, "conduit", Conduit.class,
            "enchanting_table", EnchantingTable.class, "ender_chest", EnderChest.class, "end_gateway", EndGateway.class, "bell", Bell.class, "comparator", org.bukkit.block.Comparator.class, "daylight_detector", DaylightDetector.class, "sculk_sensor", SculkSensor.class, "sculk_catalyst", SculkCatalyst.class, "sculk_shrieker", SculkShrieker.class, "calibrated_sculk_sensor", CalibratedSculkSensor.class,
            "chiseled_bookshelf", ChiseledBookshelf.class, "trial_spawner", TrialSpawner.class, "vault", Vault.class, "spawner", CreatureSpawner.class, "jigsaw", Jigsaw.class, "structure_block", Structure.class, "suspicious_sand", BrushableBlock.class, "suspicious_gravel", BrushableBlock.class, "creaking_heart", CreakingHeart.class, "potent_sulfur", PotentSulfur.class, "test_block", TestBlock.class, "test_instance_block", TestInstanceBlock.class};
        for (int i = 0; i < l.length; i += 2) KINDS.put((String) l[i], (Class<?>) l[i + 1]);
    }
    static Class<?> kind(String n) {
        if (KINDS.containsKey(n)) return KINDS.get(n);
        return n.endsWith("copper_chest") ? Chest.class : n.endsWith("shulker_box") ? ShulkerBox.class : n.endsWith("hanging_sign") ? HangingSign.class : n.endsWith("_sign") ? Sign.class : n.endsWith("_banner") ? Banner.class : n.endsWith("_head") || n.endsWith("_skull") ? Skull.class : n.endsWith("_bed") ? Bed.class : n.endsWith("_shelf") ? Shelf.class : n.endsWith("copper_golem_statue") ? CopperGolemStatue.class
            : Tables.blocks.containsKey(n) && Tables.blocks.get(n).bit(Tables.ENTITY) ? TileState.class : BlockState.class;
    }
    static BlockState snap(Place p, State s, Tag t) { return (BlockState) Light.as(kind(s.name), new Snap(p, s, t)); }
    static BlockState inItem(Material m, Tag parts) {
        var t = parts.get("minecraft:block_entity_data") instanceof Tag x ? x.copy() : new Tag(); var name = m.getKey().getKey(); var s = snap(null, State.read(Tables.items.getOrDefault(name, new Tag()).str("block") == null ? "air" : Tables.items.get(name).str("block")), t); var b = Light.body(s, Snap.class);
        if (parts.get("minecraft:banner_patterns") != null) t.put("patterns", parts.get("minecraft:banner_patterns"));
        for (var o : Nbt.list(parts.get("minecraft:container"))) b.bag().put(((Tag) o).num("slot", 0), Thing.read(((Tag) o).tag("item")));
        return s;
    }
    static void toItem(BlockState s, Things.Meta m) {
        var b = Light.body(s, Snap.class); var t = b.t.copy(); List.of("state", "biome", "sky", "light", "power", "boxes", "x", "y", "z", "Items").forEach(t::remove);
        if (t.get("patterns") != null) m.part("banner_patterns", t.remove("patterns"));
        if (t.size() > 1 || t.size() == 1 && t.str("id") == null) { if (t.str("id") == null) t.put("id", "minecraft:" + (b.s.name.endsWith("shulker_box") ? "shulker_box" : b.s.name.endsWith("_sign") ? "sign" : b.s.name)); m.part("block_entity_data", t); } else m.part("block_entity_data", null);
        if (b.bag != null || b.p != null && b.self instanceof InventoryHolder) { var l = new ArrayList<Object>(); var all = b.bag(); for (int i = 0; i < all.size(); i++) { var x = all.get(i); if (x != null && !x.isEmpty()) l.add(new Tag().with("slot", i).with("item", x.tag())); } m.part("container", l); }
    }

    static final class Snap extends Tiles {
        Tag tag() { return t; } State state() { return s; } Place place() { return p; }
        final Place p; State s; final Tag t; Bags.Bag bag;
        Snap(Place p, State s, Tag t) { this.p = p; this.s = s; this.t = t; }
        Object same() { return p == null ? this : List.of(p.same(), s, t.toString()); }
        Place need() { if (p == null) throw new IllegalStateException("this is no block of a world"); return p; }
        public boolean isPlaced() { return p != null; }
        public Block getBlock() { return need().self == null ? at(p.w, p.x, p.y, p.z) : (Block) p.self; }
        public World getWorld() { return need().w; } public int getX() { return p == null ? 0 : p.x; } public int getY() { return p == null ? 0 : p.y; } public int getZ() { return p == null ? 0 : p.z; }
        public Location getLocation() { return p == null ? null : p.getLocation(); } public Location getLocation(Location l) { return p == null ? null : p.getLocation(l); }
        public Chunk getChunk() { return need().getChunk(); }
        public Material getType() { return material(s.name); }
        public void setType(Material m) { s = State.read(m.getKey().getKey()); }
        public BlockData getBlockData() { return data(s.copy()); }
        public void setBlockData(BlockData d) { s = Blocks.state(d).copy(); }
        public org.bukkit.material.MaterialData getData() { return new org.bukkit.material.MaterialData(getType()); } public void setData(org.bukkit.material.MaterialData d) { }
        public byte getRawData() { return 0; } public void setRawData(byte b) { }
        public byte getLightLevel() { return need().getLightLevel(); } public boolean isCollidable() { return Tables.blocks.get(s.name).bit(Tables.COLLIDES); } public boolean isSuffocating() { return Tables.blocks.get(s.name).is(s, Tables.S_STIFLES); } public boolean isSnapshot() { return true; }
        public int getLastFilledNumber() { return 0; } public long getLastFilled() { return -1; } public long getNextRefill() { return -1; } public boolean hasBeenFilled() { return false; } public boolean hasPendingRefill() { return false; } public boolean isRefillEnabled() { return false; } public boolean hasPlayerLooted(UUID u) { return false; } public boolean canPlayerLoot(UUID u) { return true; }
        public double getCookSpeedMultiplier() { return t.dec("Paper.CookSpeedMultiplier", 1); } public boolean isBlocked() { return p != null && p.getRelative(0, 1, 0).getBlockData().isOccluding(); } public Player getAllowedEditor() { return null; } public boolean isOperatorFeaturesAllowed() { return t.on("OperatorUtil"); }
        public BlockState copy() { return snap(null, s.copy(), t.copy()); } public BlockState copy(Location l) { return snap(new Place(l.getWorld(), l.getBlockX(), l.getBlockY(), l.getBlockZ()), s.copy(), t.copy()); }
        public Collection<ItemStack> getDrops(ItemStack i, Entity e) { return need().getDrops(i, e); }
        public boolean update() { return update(false); } public boolean update(boolean force) { return update(force, true); }
        public boolean update(boolean force, boolean physics) {
            if (loose() && shot != null && shot.touched) shot.write(t); if (p == null || p.keep(s, t)) return true; var now = p.state(); if (!now.name.equals(s.name) && !force) return false;
            if (!now.equals(s)) p.put(s.toString(), physics);
            if (Tables.blocks.get(s.name).bit(Tables.ENTITY)) { var c = t.copy(); List.of("state", "biome", "sky", "light", "power", "boxes", "x", "y", "z", "id").forEach(c::remove); Light.ask(Light.CHANGE, q -> q.u8(Light.BLOCK).str(Worlds.ours(p.w)).i32(p.x).i32(p.y).i32(p.z).bytes(Nbt.write(c))); }
            if (shot != null && shot.touched) { var o = new Bags.OfBlock(p, s, true); for (int i = 0; i < shot.items.length; i++) if (!Objects.equals(shot.items[i], o.get(shotFrom + i))) o.put(shotFrom + i, shot.items[i]); }
            return true;
        }
        /** All that has to be kept of it, with what somebody has put in. */
        Tag whole() { if (loose() && shot != null && shot.touched) shot.write(t); return t; }
        public String toString() { return "BlockState{" + s + "}"; }
        public void setMetadata(String k, org.bukkit.metadata.MetadataValue v) { need().setMetadata(k, v); } public List getMetadata(String k) { return p == null ? List.of() : p.getMetadata(k); } public boolean hasMetadata(String k) { return !getMetadata(k).isEmpty(); } public void removeMetadata(String k, org.bukkit.plugin.Plugin o) { need().removeMetadata(k, o); }
        public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() { return p == null ? Keep.of(t.tag("PublicBukkitValues"), x -> t.put("PublicBukkitValues", x)) : Keep.stored("block/" + Worlds.ours(p.w) + "/" + p.x + "," + p.y + "," + p.z); }

        // what lies in it
        private Bags.Own made() { var o = new Bags.Own(null, Bags.kind(s.name), Bags.size(s.name), null); o.block = true; return o; }
        Bags.Shot shot; private boolean loose() { return p instanceof Grounds.Spot; }
        /** The things as they were when this picture was taken. A chest that is half of a double one shows its own half. */
        private Bags.Shot shot() { if (shot == null) { if (p == null || loose()) shot = Bags.Shot.read(t, s.name, (InventoryHolder) self); else { var o = new Bags.OfBlock(p, s, true); var all = o.all(); int n = Math.min(all.size(), Bags.size(s.name)), from = all.size() > n && "right".equals(s.props.get("type")) ? 0 : all.size() - n; var a = new Thing[n]; for (int i = 0; i < n; i++) { var x = all.get(from + i); a[i] = x == null ? null : (Thing) x.clone(); } shot = new Bags.Shot(Bags.kind(s.name), a, (InventoryHolder) self); shot.touched = false; shotFrom = from; } } return shot; } private int shotFrom;
        Bags.Bag bag() { if (loose()) return shot(); if (bag == null) bag = p != null ? new Bags.OfBlock(p, s) : made(); return bag; }
        public Inventory getInventory() { return bag().show(); } public Inventory getSnapshotInventory() { return p == null ? bag().show() : shot().show(); } public Inventory getBlockInventory() { return p == null ? bag().show() : new Bags.OfBlock(p, s, true).show(); }
        public Component customName() { return Nbt.text(t.get("CustomName")); } public void customName(Component c) { t.with("CustomName", c == null ? null : Nbt.text(c)); }
        public String getCustomName() { return Nbt.old(customName()); } public void setCustomName(String n) { customName(Nbt.old(n)); }
        public boolean isLocked() { return t.get("lock") != null; } public String getLock() { return ""; } public void setLock(String l) { } public void setLockItem(ItemStack i) { }
        public boolean hasLootTable() { return t.str("LootTable") != null; } public org.bukkit.loot.LootTable getLootTable() { return hasLootTable() ? (org.bukkit.loot.LootTable) Services.loot(NamespacedKey.fromString(t.str("LootTable"))) : null; } public void setLootTable(org.bukkit.loot.LootTable l) { if (l == null) clearLootTable(); else t.put("LootTable", l.getKey().toString()); } public void clearLootTable() { t.remove("LootTable"); } public long getSeed() { return t.big("LootTableSeed"); }
        public short getBurnTime() { return (short) t.num("lit_time_remaining", 0); } public void setBurnTime(short n) { t.put("lit_time_remaining", n); } public short getCookTime() { return (short) t.num("cooking_time_spent", 0); } public void setCookTime(short n) { t.put("cooking_time_spent", n); } public int getCookTimeTotal() { return t.num("cooking_total_time", 0); } public void setCookTimeTotal(int n) { t.put("cooking_total_time", (short) n); }
        public int getBrewingTime() { return t.num("BrewTime", 0); } public void setBrewingTime(int n) { t.put("BrewTime", (short) n); } public int getFuelLevel() { return t.num("Fuel", 0); } public void setFuelLevel(int n) { t.put("Fuel", (byte) n); }

        // signs
        private Object side(org.bukkit.block.sign.Side d) { return Light.as(org.bukkit.block.sign.SignSide.class, new SignText(t, d == org.bukkit.block.sign.Side.FRONT ? "front_text" : "back_text")); }
        private SignText front() { return new SignText(t, "front_text"); }
        public Object getSide(org.bukkit.block.sign.Side d) { return side(d); } public Object getTargetSide(Player x) { return side(getInteractableSideFor(x)); }
        public org.bukkit.block.sign.Side getInteractableSideFor(Player x) { return getInteractableSideFor(x.getX(), x.getZ()); }
        public org.bukkit.block.sign.Side getInteractableSideFor(double x, double z) { double a = s.props.containsKey("rotation") ? Integer.parseInt(s.props.get("rotation")) * 22.5 : switch (s.props.getOrDefault("facing", "south")) { case "west" -> 90; case "north" -> 180; case "east" -> 270; default -> 0; }; double to = Math.toDegrees(Math.atan2(z - getZ() - 0.5, x - getX() - 0.5)) - 90; return Math.abs(((to - a) % 360 + 540) % 360 - 180) <= 90 ? org.bukkit.block.sign.Side.FRONT : org.bukkit.block.sign.Side.BACK; }
        public List<Component> lines() { return front().lines(); } public Component line(int i) { return front().line(i); } public void line(int i, Component c) { front().line(i, c); } public String[] getLines() { return front().getLines(); } public String getLine(int i) { return front().getLine(i); } public void setLine(int i, String x) { front().setLine(i, x); }
        public boolean isGlowingText() { return front().isGlowingText(); } public void setGlowingText(boolean b) { front().setGlowingText(b); }
        public boolean isWaxed() { return t.on("is_waxed"); } public void setWaxed(boolean b) { t.put("is_waxed", b); } public boolean isEditable() { return !isWaxed(); } public void setEditable(boolean b) { setWaxed(!b); }
        public UUID getAllowedEditorUniqueId() { return null; } public void setAllowedEditorUniqueId(UUID u) { }

        // heads, banners and the rest
        public DyeColor getColor() { for (var c : DyeColor.values()) if (s.name.startsWith(c.name().toLowerCase(Locale.ROOT) + "_")) return c; return self instanceof Sign ? front().getColor() : null; } public void setColor(DyeColor c) { front().setColor(c); }
        public DyeColor getBaseColor() { return getColor(); } public void setBaseColor(DyeColor c) { s.props.clear(); s = State.read(c.name().toLowerCase(Locale.ROOT) + (s.name.endsWith("wall_banner") ? "_wall_banner" : "_banner")); }
        public List getPatterns() { return Things.patterns(t.get("patterns")); } public void setPatterns(List l) { t.with("patterns", Things.patterns((List<org.bukkit.block.banner.Pattern>) l)); } public void addPattern(org.bukkit.block.banner.Pattern x) { var l = getPatterns(); l.add(x); setPatterns(l); } public org.bukkit.block.banner.Pattern getPattern(int i) { return (org.bukkit.block.banner.Pattern) getPatterns().get(i); } public int numberOfPatterns() { return getPatterns().size(); }
        public boolean hasOwner() { return t.get("profile") != null; } public com.destroystokyo.paper.profile.PlayerProfile getPlayerProfile() { return hasOwner() ? Profiles.read(t.get("profile")) : null; } public void setPlayerProfile(com.destroystokyo.paper.profile.PlayerProfile x) { t.with("profile", x == null ? null : Profiles.tag(x)); }
        public org.bukkit.profile.PlayerProfile getOwnerProfile() { return getPlayerProfile(); } public void setOwnerProfile(org.bukkit.profile.PlayerProfile x) { setPlayerProfile((com.destroystokyo.paper.profile.PlayerProfile) x); } public String getOwner() { return hasOwner() ? getPlayerProfile().getName() : null; } public OfflinePlayer getOwningPlayer() { return hasOwner() && getPlayerProfile().getId() != null ? Bukkit.getOfflinePlayer(getPlayerProfile().getId()) : null; } public void setOwningPlayer(OfflinePlayer o) { setPlayerProfile((com.destroystokyo.paper.profile.PlayerProfile) o.getPlayerProfile()); } public boolean setOwner(String n) { setOwningPlayer(Bukkit.getOfflinePlayer(n)); return true; }
        public SkullType getSkullType() { return s.name.startsWith("player") ? SkullType.PLAYER : s.name.startsWith("zombie") ? SkullType.ZOMBIE : s.name.startsWith("creeper") ? SkullType.CREEPER : s.name.startsWith("dragon") ? SkullType.DRAGON : s.name.startsWith("wither") ? SkullType.WITHER : s.name.startsWith("piglin") ? SkullType.PIGLIN : SkullType.SKELETON; }
        public EntityType getSpawnedType() { var d = t.tag("SpawnData"); var e = d == null ? null : d.tag("entity"); return e == null || e.str("id") == null ? null : EntityType.fromName(e.str("id").replace("minecraft:", "")); } public void setSpawnedType(EntityType e) { t.put("SpawnData", new Tag().with("entity", e == null ? new Tag() : new Tag().with("id", e.getKey().toString()))); t.remove("SpawnPotentials"); } public String getCreatureTypeName() { return getSpawnedType() == null ? null : getSpawnedType().getName(); } public void setCreatureTypeByName(String n) { setSpawnedType(EntityType.fromName(n)); }
        public int getDelay() { return t.num("Delay", 20); } public void setDelay(int n) { t.put("Delay", (short) n); } public int getMinSpawnDelay() { return t.num("MinSpawnDelay", 200); } public void setMinSpawnDelay(int n) { t.put("MinSpawnDelay", (short) n); } public int getMaxSpawnDelay() { return t.num("MaxSpawnDelay", 800); } public void setMaxSpawnDelay(int n) { t.put("MaxSpawnDelay", (short) n); } public int getSpawnCount() { return t.num("SpawnCount", 4); } public void setSpawnCount(int n) { t.put("SpawnCount", (short) n); } public int getMaxNearbyEntities() { return t.num("MaxNearbyEntities", 6); } public void setMaxNearbyEntities(int n) { t.put("MaxNearbyEntities", (short) n); } public int getRequiredPlayerRange() { return s.name.equals("trial_spawner") ? t.num("required_player_range", 14) : t.num("RequiredPlayerRange", 16); } public void setRequiredPlayerRange(int n) { if (s.name.equals("trial_spawner")) t.put("required_player_range", n); else t.put("RequiredPlayerRange", (short) n); } public int getSpawnRange() { return t.num("SpawnRange", 4); } public void setSpawnRange(int n) { t.put("SpawnRange", (short) n); }
        public String getCommand() { return Objects.requireNonNullElse(t.str("Command"), ""); } public void setCommand(String c) { t.put("Command", c == null ? "" : c); } public Component name() { return customName() == null ? Component.text("@") : customName(); } public String getName() { return "@"; }
        public ItemStack getRecord() { var i = getItem(0); return i == null ? new Thing(Material.AIR, 0, new Tag()) : i; } public void setRecord(ItemStack i) { setItem(0, i); s.props.put("has_record", "" + hasRecord()); } public Material getPlaying() { return getRecord().getType(); } public boolean isPlaying() { return hasRecord(); } public boolean hasRecord() { return getItem(0) != null; }
        public int getPage() { return t.num("Page", 0); } public void setPage(int n) { t.put("Page", n); }
        public int getEntityCount() { return t.list("bees").size(); } public boolean isFull() { return getEntityCount() >= getMaxEntities(); } public boolean isSedated() { return false; }
        // trials: who takes part is only known by their numbers
        private List<UUID> those(String k) { return new ArrayList<>(t.list(k).stream().map(Nbt::uuid).toList()); } private void those(String k, UUID u, boolean in) { var l = those(k); l.remove(u); if (in) l.add(u); t.put(k, new ArrayList<Object>(l.stream().map(Nbt::ints).toList())); }
        public boolean isTrackingEntity(Entity e) { return those("current_mobs").contains(e.getUniqueId()); } public void startTrackingEntity(Entity e) { those("current_mobs", e.getUniqueId(), true); } public void stopTrackingEntity(Entity e) { those("current_mobs", e.getUniqueId(), false); } public Collection getTrackedEntities() { return new ArrayList<Object>(those("current_mobs").stream().map(Bukkit::getEntity).filter(Objects::nonNull).toList()); }
        public boolean isTrackingPlayer(Player x) { return those("registered_players").contains(x.getUniqueId()); } public void startTrackingPlayer(Player x) { those("registered_players", x.getUniqueId(), true); } public void stopTrackingPlayer(Player x) { those("registered_players", x.getUniqueId(), false); } public Collection getTrackedPlayers() { return new ArrayList<Object>(those("registered_players").stream().map(Bukkit::getPlayer).filter(Objects::nonNull).toList()); }
        public boolean isOminous() { return "true".equals(s.props.get("ominous")); } public void setOminous(boolean b) { s.props.put("ominous", "" + b); } public long getCooldownEnd() { return t.big("cooldown_ends_at"); } public void setCooldownEnd(long n) { t.put("cooldown_ends_at", n); } public long getNextSpawnAttempt() { return t.big("next_mob_spawns_at"); } public void setNextSpawnAttempt(long n) { t.put("next_mob_spawns_at", n); } public int getCooldownLength() { return t.num("target_cooldown_length", 36000); } public void setCooldownLength(int n) { t.put("target_cooldown_length", n); }
        public Object getNormalConfiguration() { return Light.as(org.bukkit.spawner.TrialSpawnerConfiguration.class, new Plan(this, "normal_config")); } public Object getOminousConfiguration() { return Light.as(org.bukkit.spawner.TrialSpawnerConfiguration.class, new Plan(this, "ominous_config")); }
        public ItemStack getItem(int i) { for (var o : t.list("Items")) if (((Tag) o).num("Slot", -1) == i) return Thing.read((Tag) o); return null; } public int getSize() { return 4; }
        public ItemStack getItem() { return t.tag("item") == null ? null : Thing.read(t.tag("item")); }
    }
    /** One of the two configurations of a trial spawner. It is written out as soon as somebody changes it. */
    static final class Plan extends Light.Body {
        final Snap of; final String k; Plan(Snap of, String k) { this.of = of; this.k = k; }
        private Tag see() { return of.t.get(k) instanceof Tag t ? t : Light.more("trial", new Tag().with("name", of.t.str(k) == null ? "" : of.t.str(k))); }
        private void put(String n, Object v) { var t = see().copy(); if (v == null) t.remove(n); else t.put(n, v); of.t.put(k, t); }
        private float f(String n) { return (float) see().dec(n, 0); } private static Tag weighted(int n, Object d) { return new Tag().with("weight", n).with("data", d); }
        public float getBaseSpawnsBeforeCooldown() { return f("total_mobs"); } public void setBaseSpawnsBeforeCooldown(float n) { put("total_mobs", n); } public float getBaseSimultaneousEntities() { return f("simultaneous_mobs"); } public void setBaseSimultaneousEntities(float n) { put("simultaneous_mobs", n); }
        public float getAdditionalSpawnsBeforeCooldown() { return f("total_mobs_added_per_player"); } public void setAdditionalSpawnsBeforeCooldown(float n) { put("total_mobs_added_per_player", n); } public float getAdditionalSimultaneousEntities() { return f("simultaneous_mobs_added_per_player"); } public void setAdditionalSimultaneousEntities(float n) { put("simultaneous_mobs_added_per_player", n); }
        public int getDelay() { return see().num("ticks_between_spawn", 40); } public void setDelay(int n) { put("ticks_between_spawn", n); } public int getSpawnRange() { return see().num("spawn_range", 4); } public void setSpawnRange(int n) { put("spawn_range", n); } public int getRequiredPlayerRange() { return of.getRequiredPlayerRange(); } public void setRequiredPlayerRange(int n) { of.setRequiredPlayerRange(n); }
        public Map getPossibleRewards() { var m = new LinkedHashMap<Object, Object>(); for (var o : see().list("loot_tables_to_eject")) { var l = Bukkit.getLootTable(NamespacedKey.fromString(((Tag) o).str("data"))); if (l != null) m.put(l, ((Tag) o).num("weight", 1)); } return m; }
        public void setPossibleRewards(Map m) { var l = new ArrayList<Object>(); if (m != null) m.forEach((t, n) -> l.add(weighted((Integer) n, ((org.bukkit.loot.LootTable) t).getKey().toString()))); put("loot_tables_to_eject", l); } public void addPossibleReward(org.bukkit.loot.LootTable t, int n) { var m = getPossibleRewards(); m.put(t, n); setPossibleRewards(m); } public void removePossibleReward(org.bukkit.loot.LootTable t) { var m = getPossibleRewards(); m.remove(t); setPossibleRewards(m); }
        public List getPotentialSpawns() { return new ArrayList<Object>(see().list("spawn_potentials").stream().map(o -> (Object) Tiles.entry((Tag) o)).toList()); } public void setPotentialSpawns(Collection l) { var a = new ArrayList<Object>(); for (var o : l) { var e = (org.bukkit.block.spawner.SpawnerEntry) o; a.add(weighted(e.getSpawnWeight(), Tiles.entry(e))); } put("spawn_potentials", a); } public void addPotentialSpawn(org.bukkit.block.spawner.SpawnerEntry e) { var l = getPotentialSpawns(); l.add(e); setPotentialSpawns(l); } public void addPotentialSpawn(EntitySnapshot s, int w, org.bukkit.block.spawner.SpawnRule r) { addPotentialSpawn(new org.bukkit.block.spawner.SpawnerEntry(s, w, r)); }
        // What comes next is one matter of the block, and not of the configuration.
        private void next(Tag d) { if (d == null) of.t.remove("spawn_data"); else of.t.put("spawn_data", d); } public EntityType getSpawnedType() { var d = of.t.tag("spawn_data"); var e = d == null ? null : d.tag("entity"); if (e == null) for (var o : see().list("spawn_potentials")) { e = ((Tag) o).open("data").tag("entity"); break; } return e == null || e.str("id") == null ? null : EntityType.fromName(e.str("id").replace("minecraft:", "")); }
        public void setSpawnedType(EntityType y) { put("spawn_potentials", null); next(y == null ? null : new Tag().with("entity", new Tag().with("id", y.getKey().toString()))); if (y != null) put("spawn_potentials", new ArrayList<Object>(List.of(weighted(1, new Tag().with("entity", new Tag().with("id", y.getKey().toString())))))); }
        public Object getSpawnedEntity() { var d = of.t.tag("spawn_data"); var e = d == null ? null : d.tag("entity"); return e == null || e.str("id") == null ? null : Beings.picture(e); } public void setSpawnedEntity(EntitySnapshot s) { if (s == null) { next(null); return; } setSpawnedEntity(new org.bukkit.block.spawner.SpawnerEntry(s, 1, null)); } public void setSpawnedEntity(org.bukkit.block.spawner.SpawnerEntry e) { setPotentialSpawns(List.of(e)); next(Tiles.entry(e)); }
    }
    static final class SignText extends Light.Body {
        final Tag t; final String side; SignText(Tag t, String side) { this.t = t; this.side = side; }
        private Tag of() { return t.open(side); }
        private List<Object> all() { var l = of().list("messages"); while (l.size() < 4) l.add(""); of().put("messages", l); return l; }
        public List<Component> lines() { return all().stream().map(Nbt::text).toList(); } public Component line(int i) { return lines().get(i); } public void line(int i, Component c) { all().set(i, c == null ? new Tag().with("text", "") : Nbt.text(c)); }
        public String[] getLines() { return lines().stream().map(Nbt::old).toArray(String[]::new); } public String getLine(int i) { return getLines()[i]; } public void setLine(int i, String s) { line(i, Nbt.old(s == null ? "" : s)); }
        public boolean isGlowingText() { return of().on("has_glowing_text"); } public void setGlowingText(boolean b) { of().put("has_glowing_text", b); }
        public DyeColor getColor() { var c = of().str("color"); return c == null ? DyeColor.BLACK : DyeColor.valueOf(c.toUpperCase(Locale.ROOT)); } public void setColor(DyeColor c) { of().put("color", c.name().toLowerCase(Locale.ROOT)); }
    }
}
