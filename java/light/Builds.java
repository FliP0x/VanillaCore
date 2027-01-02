package light;

import java.io.*;
import java.net.URI;
import java.nio.file.*;
import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import java.util.zip.*;
import net.kyori.adventure.text.Component;
import org.bukkit.*;
import org.bukkit.block.BlockState;
import org.bukkit.block.structure.*;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.structure.*;
import org.bukkit.util.BlockVector;

/** Buildings that plugins copy, keep and put somewhere, in Mojang's own files, and links that players see in their menu. */
@SuppressWarnings({"unchecked", "rawtypes", "deprecation", "removal"})
final class Builds extends Light.Body {
    static final StructureManager all = Light.as(StructureManager.class, new Builds());
    private final Map<NamespacedKey, Structure> known = new ConcurrentHashMap<>();
    public Map getStructures() { return Collections.unmodifiableMap(known); } public Structure getStructure(NamespacedKey k) { return known.get(k); } public Structure registerStructure(NamespacedKey k, Structure s) { return known.put(k, s); } public Structure unregisterStructure(NamespacedKey k) { return known.remove(k); }
    public File getStructureFile(NamespacedKey k) { return Us.folder.toPath().resolve("world/generated/" + k.getNamespace() + "/structures/" + k.getKey() + ".nbt").normalize().toFile(); }
    public Structure loadStructure(NamespacedKey k) { return loadStructure(k, true); } public Structure loadStructure(NamespacedKey k, boolean keep) { var s = known.get(k); if (s != null) return s; var f = getStructureFile(k); if (!f.isFile()) return null; try { s = loadStructure(f); } catch (IOException e) { throw new UncheckedIOException(e); } if (keep) known.put(k, s); return s; }
    public void saveStructure(NamespacedKey k) { var s = known.get(k); if (s != null) try { saveStructure(k, s); } catch (IOException e) { throw new UncheckedIOException(e); } } public void saveStructure(NamespacedKey k, Structure s) throws IOException { saveStructure(getStructureFile(k), s); }
    public void deleteStructure(NamespacedKey k) throws IOException { deleteStructure(k, true); } public void deleteStructure(NamespacedKey k, boolean forget) throws IOException { if (forget) known.remove(k); Files.deleteIfExists(getStructureFile(k).toPath()); }
    public Structure loadStructure(File f) throws IOException { try (var i = new FileInputStream(f)) { return loadStructure(i); } }
    public Structure loadStructure(InputStream i) throws IOException { var s = new Built(); s.read(Nbt.readFile(new GZIPInputStream(i).readAllBytes())); return s.show(); }
    public void saveStructure(File f, Structure s) throws IOException { f.getParentFile().mkdirs(); try (var o = new FileOutputStream(f)) { saveStructure(o, s); } }
    public void saveStructure(OutputStream o, Structure s) throws IOException { var z = new GZIPOutputStream(o); z.write(Nbt.write(Light.body(s, Built.class).tag(), true)); z.finish(); }
    public Structure createStructure() { return new Built().show(); } public Structure copy(Structure s) { var n = new Built(); n.read(Light.body(s, Built.class).tag()); return n.show(); }

    record Part(int x, int y, int z, State s, Tag t) { }
    static final class Built extends Light.Body {
        BlockVector size = new BlockVector(); List<Part> parts = new ArrayList<>(); List<Tag> beings = new ArrayList<>(); private final Tag kept = new Tag(); Structure show() { return Light.as(Structure.class, this); }
        public BlockVector getSize() { return size.clone(); } public int getPaletteCount() { return parts.isEmpty() ? 0 : 1; } public int getEntityCount() { return beings.size(); } public List getEntities() { return new ArrayList<Object>(beings.stream().map(t -> (Object) Beings.picture(t.open("nbt")).createEntity(Bukkit.getWorlds().getFirst())).toList()); }
        public List getPalettes() { return parts.isEmpty() ? List.of() : List.of(Light.as(Palette.class, new Light.Body() { public List getBlocks() { return blocks(); } public int getBlockCount() { return parts.size(); } })); }
        List<BlockState> blocks() { return parts.stream().map(p -> Blocks.snap(new Blocks.Place(null, p.x, p.y, p.z), p.s.copy(), p.t == null ? new Tag() : p.t.copy())).toList(); }
        public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() { return Keep.of(kept, x -> kept.putAll(x)); }
        public void fill(Location a, Location b, boolean with) { fill(new Location(a.getWorld(), Math.min(a.getX(), b.getX()), Math.min(a.getY(), b.getY()), Math.min(a.getZ(), b.getZ())), new BlockVector(Math.abs(a.getBlockX() - b.getBlockX()), Math.abs(a.getBlockY() - b.getBlockY()), Math.abs(a.getBlockZ() - b.getBlockZ())), with); }
        public void fill(Location a, BlockVector n, boolean with) {
            size = n.clone(); parts.clear(); beings.clear(); var w = a.getWorld(); int x0 = a.getBlockX(), y0 = a.getBlockY(), z0 = a.getBlockZ(), wide = n.getBlockX(), high = n.getBlockY(), deep = n.getBlockZ(); if (wide < 1 || high < 1 || deep < 1) return;
            var c = Worlds.cells(w, x0, y0, z0, x0 + wide - 1, y0 + high - 1, z0 + deep - 1); if (c == null) throw new IllegalArgumentException("the place is not loaded, or too large");
            for (int y = 0; y < high; y++) for (int z = 0; z < deep; z++) for (int x = 0; x < wide; x++) {
                var s = State.read(c.get(x, y, z)); if (s.name.equals("structure_void")) continue; Tag t = null;
                if (Tables.blocks.get(s.name).bit(Tables.ENTITY)) { t = new Blocks.Place(w, x0 + x, y0 + y, z0 + z).see().copy(); List.of("state", "biome", "sky", "light", "power", "boxes", "x", "y", "z").forEach(t::remove); }
                parts.add(new Part(x, y, z, s, t));
            }
            if (with) for (var e : w.getNearbyEntities(new org.bukkit.util.BoundingBox(x0, y0, z0, x0 + wide, y0 + high, z0 + deep))) if (!(e instanceof Player)) { var l = e.getLocation(); beings.add(new Tag().with("pos", new ArrayList<Object>(List.of(l.getX() - x0, l.getY() - y0, l.getZ() - z0))).with("blockPos", new ArrayList<Object>(List.of(l.getBlockX() - x0, l.getBlockY() - y0, l.getBlockZ() - z0))).with("nbt", Nbt.parse(e.createSnapshot().getAsString()))); }
        }
        public void place(Location l, boolean with, StructureRotation r, Mirror m, int palette, float whole, Random dice) { place(l, with, r, m, palette, whole, dice, List.of(), List.of()); }
        public void place(RegionAccessor w, BlockVector v, boolean with, StructureRotation r, Mirror m, int palette, float whole, Random dice) { place(v.toLocation((World) w), with, r, m, palette, whole, dice); } public void place(RegionAccessor w, BlockVector v, boolean with, StructureRotation r, Mirror m, int palette, float whole, Random dice, Collection<?> a, Collection<?> b) { place(v.toLocation((World) w), with, r, m, palette, whole, dice, a, b); }
        private static double[] turn(double x, double z, StructureRotation r, Mirror m, double one) { if (m == Mirror.LEFT_RIGHT) z = one - z; if (m == Mirror.FRONT_BACK) x = one - x; return switch (r) { case NONE -> new double[]{x, z}; case CLOCKWISE_90 -> new double[]{one - z, x}; case CLOCKWISE_180 -> new double[]{one - x, one - z}; case COUNTERCLOCKWISE_90 -> new double[]{z, one - x}; }; }
        public void place(Location l, boolean with, StructureRotation r, Mirror m, int palette, float whole, Random dice, Collection<?> changes, Collection<?> more) {
            var w = l.getWorld(); int x0 = l.getBlockX(), y0 = l.getBlockY(), z0 = l.getBlockZ();
            for (var p : parts) {
                if (whole < 1 && dice.nextFloat() > whole) continue; var d = Blocks.data(p.s.copy()); d.mirror(m); d.rotate(r); var at = turn(p.x, p.z, r, m, 0); int x = x0 + (int) at[0], y = y0 + p.y, z = z0 + (int) at[1];
                BlockState s = Blocks.snap(new Blocks.Place(w, x, y, z), Blocks.state(d).copy(), p.t == null ? new Tag() : p.t.copy()); for (var c : changes) { var o = s; s = ((org.bukkit.util.BlockTransformer) c).transform(region(w), x, y, z, s, Light.as(org.bukkit.util.BlockTransformer.TransformationState.class, new Light.Body() { public BlockState getOriginal() { return o; } public BlockState getWorld() { return w.getBlockAt(x, y, z).getState(); } })); }
                s.update(true, false);
            }
            if (with) for (var t : beings) { var q = t.nums("pos"); var at = turn(q[0], q[2], r, m, 1); var to = new Location(w, x0 + at[0], y0 + q[1], z0 + at[1]); var e = Beings.picture(t.open("nbt")).createEntity(to); if (e != null && !more.isEmpty()) for (var c : more) if (!((org.bukkit.util.EntityTransformer) c).transform(region(w), x0, y0, z0, e, true)) { e.remove(); break; } }
        }
        private static org.bukkit.generator.LimitedRegion region(World w) { return Light.as(org.bukkit.generator.LimitedRegion.class, new Light.Body() { public int getBuffer() { return 0; } public boolean isInRegion(Location l) { return true; } public boolean isInRegion(int x, int y, int z) { return true; } @Override Object other(java.lang.reflect.Method m, Object[] a) throws Throwable { return m.getDeclaringClass().isInstance(w) ? m.invoke(w, a) : Light.NONE; } }); }
        Tag tag() {
            var names = new LinkedHashMap<String, Integer>(); var list = new ArrayList<Object>(); var l = new ArrayList<Object>();
            for (var p : parts) { int i = names.computeIfAbsent(p.s.toString(), k -> { var t = new Tag().with("Name", "minecraft:" + p.s.name); if (!p.s.props.isEmpty()) { var q = new Tag(); p.s.props.forEach(q::put); t.with("Properties", q); } list.add(t); return names.size(); }); l.add(new Tag().with("pos", new ArrayList<Object>(List.of(p.x, p.y, p.z))).with("state", i).with("nbt", p.t)); }
            return new Tag().with("DataVersion", Us.DATA).with("size", new ArrayList<Object>(List.of(size.getBlockX(), size.getBlockY(), size.getBlockZ()))).with("palette", list).with("blocks", l).with("entities", new ArrayList<Object>(beings));
        }
        void read(Tag t) {
            var n = t.nums("size"); if (n.length == 3) size = new BlockVector(n[0], n[1], n[2]); var all = t.list("palette").isEmpty() && !t.list("palettes").isEmpty() ? (List<?>) t.list("palettes").getFirst() : t.list("palette");
            var states = all.stream().map(o -> { var x = (Tag) o; var s = State.read(x.str("Name").replace("minecraft:", "")); x.open("Properties").forEach((k, v) -> s.props.put(k, v.toString())); return s; }).toList();
            for (var o : t.list("blocks")) { var x = (Tag) o; var p = x.nums("pos"); parts.add(new Part((int) p[0], (int) p[1], (int) p[2], states.get(x.num("state", 0)).copy(), x.tag("nbt"))); } t.list("entities").forEach(o -> beings.add((Tag) o));
        }
    }

    // ---- links ----
    static final class Links extends Light.Body {
        record One(ServerLinks.Type type, Component name, URI to) { } private final List<ServerLinks.ServerLink> list = new ArrayList<>(); final boolean own; Links(boolean own) { this.own = own; }
        private static ServerLinks.ServerLink one(ServerLinks.Type t, Component n, URI to) { return Light.as(ServerLinks.ServerLink.class, new Light.Body() { Object same() { return new One(t, n, to); } public ServerLinks.Type getType() { return t; } public Component displayName() { return n; } public String getDisplayName() { return Nbt.old(n); } public URI getUrl() { return to; } }); }
        private static Component name(ServerLinks.Type t) { return Component.translatable("known_server_link." + t.name().toLowerCase(Locale.ROOT).replace("report_bug", "report_bug")); }
        public List getLinks() { return List.copyOf(list); } public ServerLinks.ServerLink getLink(ServerLinks.Type t) { return list.stream().filter(l -> l.getType() == t).findFirst().orElse(null); } private ServerLinks.ServerLink put(ServerLinks.ServerLink l) { list.add(l); if (own) People.online().forEach(this::show); return l; }
        public ServerLinks.ServerLink setLink(ServerLinks.Type t, URI u) { list.removeIf(l -> l.getType() == t); return put(one(t, name(t), u)); } public ServerLinks.ServerLink addLink(ServerLinks.Type t, URI u) { return put(one(t, name(t), u)); } public ServerLinks.ServerLink addLink(Component c, URI u) { return put(one(null, c, u)); } public ServerLinks.ServerLink addLink(String s, URI u) { return addLink(Nbt.old(s), u); }
        public boolean removeLink(ServerLinks.ServerLink l) { boolean b = list.remove(l); if (b && own) People.online().forEach(this::show); return b; } public ServerLinks copy() { var n = new Links(false); n.list.addAll(list); return Light.as(ServerLinks.class, n); }
        void show(Player p) { var q = Packets.to("SERVER_LINKS").v(list.size()); for (var l : list) { q.bool(l.getType() != null); if (l.getType() != null) q.v(l.getType().ordinal()); else q.text(l.displayName()); q.str(l.getUrl().toString()); } Packets.show(p, q.all()); }
    }
    static final ServerLinks links = Light.as(ServerLinks.class, new Links(true));
    /** What plugins have made of them for somebody who is coming in. */
    static final Map<UUID, ServerLinks> theirs = new java.util.concurrent.ConcurrentHashMap<>();
    static void greet(Player p) { var own = theirs.remove(p.getUniqueId()); var l = Light.body(own == null ? links : own, Links.class); if (!l.list.isEmpty()) l.show(p); }
}
