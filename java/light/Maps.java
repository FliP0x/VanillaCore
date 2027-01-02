package light;

import java.awt.Color;
import java.awt.Image;
import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.*;
import org.bukkit.entity.Player;
import org.bukkit.map.*;

/** Maps, and what plugins draw on them. */
@SuppressWarnings({"unchecked", "rawtypes", "deprecation", "removal"})
final class Maps extends Light.Body {
    private static final Map<Integer, MapView> all = new ConcurrentHashMap<>(); private static boolean ticks;
    final int id; private Tag seen; private final List<MapRenderer> renderers = new ArrayList<>(); private final MapRenderer own;
    /** What was last drawn and sent, by renderer and by player. Renderers that do not care who looks draw for all at once. */
    private final Map<MapRenderer, Map<UUID, Canvas>> drawn = new HashMap<>(); private final Map<UUID, byte[]> sent = new HashMap<>(); private final Map<UUID, Integer> signs = new HashMap<>(); private final Set<MapRenderer> begun = new HashSet<>();
    private Maps(int id, Tag t) { this.id = id; seen = t; own = new MapRenderer(false) { @Override public void render(MapView v, MapCanvas c, Player p) { var t = ask(new Tag().with("pixels", true)); if (t.get("pixels") instanceof byte[] b) System.arraycopy(b, 0, ((Canvas) Light.body(c, Canvas.class)).own, 0, 16384); } }; renderers.add(own); }
    Object same() { return id; } private Tag ask(Tag t) { return Light.more("map", t.with("id", id)); } private void set(String k, Object v) { seen = ask(new Tag().with(k, v)); }
    static MapView get(int id) { var m = all.get(id); if (m != null) return m; var t = Light.more("map", new Tag().with("id", id)); if (t.isEmpty()) return null; return all.computeIfAbsent(id, k -> Light.as(MapView.class, new Maps(id, t))); }
    static MapView make(World w) { var l = w.getSpawnLocation(); var t = Light.more("map", new Tag().with("new", Worlds.ours(w)).with("x", l.getBlockX()).with("z", l.getBlockZ()).with("scale", 3)); var m = get(t.num("id", 0)); Events.fire(new org.bukkit.event.server.MapInitializeEvent(m)); return m; }

    public int getId() { return id; } public boolean isVirtual() { return !renderers.contains(own); } public MapView.Scale getScale() { return MapView.Scale.valueOf((byte) seen.num("scale", 0)); } public void setScale(MapView.Scale s) { set("scale", (int) s.getValue()); }
    public int getCenterX() { return seen.num("x", 0); } public int getCenterZ() { return seen.num("z", 0); } public void setCenterX(int n) { set("x", n); } public void setCenterZ(int n) { set("z", n); } public World getWorld() { return Worlds.of(seen.str("world")); } public void setWorld(World w) { set("world", Worlds.ours(w)); }
    public boolean isTrackingPosition() { return seen.on("tracks"); } public void setTrackingPosition(boolean b) { set("tracks", b); } public boolean isUnlimitedTracking() { return seen.on("unlimited"); } public void setUnlimitedTracking(boolean b) { set("unlimited", b); } public boolean isLocked() { return seen.on("locked"); } public void setLocked(boolean b) { set("locked", b); }
    public List<MapRenderer> getRenderers() { return new ArrayList<>(renderers); }
    public void addRenderer(MapRenderer r) { if (renderers.contains(r)) return; renderers.add(r); r.initialize((MapView) self); foreign(); }
    public boolean removeRenderer(MapRenderer r) { if (!renderers.remove(r)) return false; drawn.remove(r); foreign(); return true; }
    private void foreign() { set("foreign", !renderers.equals(List.of(own))); if (!ticks) { ticks = true; Tasks.own(Maps::tick); } }

    static void tick() {
        if (all.values().stream().noneMatch(m -> !Light.body(m, Maps.class).renderers.equals(List.of(Light.body(m, Maps.class).own)))) return;
        Light.more("map", new Tag().with("seen", true)).forEach((k, v) -> { var m = all.get(Integer.parseInt(k)); if (m != null && v instanceof int[] l) for (int e : l) for (var p : People.online()) if (p.getEntityId() == e) Light.body(m, Maps.class).show(p, false); });
    }
    /** Draws the map for somebody and sends what is new to them. */
    void show(Player p, boolean whole) {
        var pixels = new byte[16384]; var cursors = new ArrayList<MapCursor>();
        for (var r : List.copyOf(renderers)) {
            var by = drawn.computeIfAbsent(r, k -> new HashMap<>()); var c = by.computeIfAbsent(r.isContextual() ? p.getUniqueId() : new UUID(0, 0), k -> { var x = new Canvas((MapView) self); Light.as(MapCanvas.class, x); return x; });
            System.arraycopy(pixels, 0, c.base, 0, 16384); if (begun.add(r) && r == own) r.initialize((MapView) self);
            try { r.render((MapView) self, (MapCanvas) c.self, p); } catch (RuntimeException | LinkageError e) { Light.trouble(null, e); }
            for (int i = 0; i < 16384; i++) if (c.own[i] != -1 || r == own) pixels[i] = c.own[i];
            for (int i = 0; i < c.cursors.size(); i++) if (c.cursors.getCursor(i).isVisible()) cursors.add(c.cursors.getCursor(i));
        }
        var old = whole ? null : sent.put(p.getUniqueId(), pixels); int a = 128, b = 128, x = -1, y = -1; if (whole) sent.put(p.getUniqueId(), pixels);
        for (int i = 0; i < 16384; i++) if (old == null || old[i] != pixels[i]) { a = Math.min(a, i & 127); x = Math.max(x, i & 127); b = Math.min(b, i >> 7); y = Math.max(y, i >> 7); }
        int now = cursors.stream().map(c -> List.of(c.getX(), c.getY(), c.getDirection(), c.getType(), Objects.toString(c.caption()))).toList().hashCode(); boolean news = !Objects.equals(signs.put(p.getUniqueId(), now), now) || old == null;
        if (x < 0 && !news) return;
        var q = Packets.to("MAP_ITEM_DATA").v(id).u8(getScale().getValue()).bool(isLocked()).bool(news);
        if (news) { q.v(cursors.size()); for (var c : cursors) q.v(Tables.lists.get("map_decoration_type").indexOf(c.getType().getKey().getKey())).u8(c.getX()).u8(c.getY()).u8(c.getDirection()).maybe(c.caption()); }
        if (x < 0) q.u8(0); else { q.u8(x - a + 1).u8(y - b + 1).u8(a).u8(b).v((x - a + 1) * (y - b + 1)); for (int j = b; j <= y; j++) for (int i = a; i <= x; i++) q.u8(pixels[j << 7 | i]); }
        Packets.show(p, q.all());
    }

    static final class Canvas extends Light.Body {
        final MapView of; final byte[] own = new byte[16384], base = new byte[16384]; MapCursorCollection cursors = new MapCursorCollection(); Canvas(MapView v) { of = v; Arrays.fill(own, (byte) -1); } private static boolean in(int x, int y) { return x >= 0 && y >= 0 && x < 128 && y < 128; }
        public MapView getMapView() { return of; } public MapCursorCollection getCursors() { return cursors; } public void setCursors(MapCursorCollection c) { cursors = c; }
        public void setPixel(int x, int y, byte c) { if (in(x, y)) own[y << 7 | x] = c; } public byte getPixel(int x, int y) { return in(x, y) ? own[y << 7 | x] : 0; } public byte getBasePixel(int x, int y) { return in(x, y) ? base[y << 7 | x] : 0; }
        public void setPixelColor(int x, int y, Color c) { setPixel(x, y, c == null ? -1 : MapPalette.matchColor(c)); } public Color getPixelColor(int x, int y) { byte b = getPixel(x, y); return b == -1 ? null : MapPalette.getColor(b); } public Color getBasePixelColor(int x, int y) { return MapPalette.getColor(getBasePixel(x, y)); }
        public void drawImage(int x, int y, Image i) { var b = MapPalette.imageToBytes(i); int wide = i.getWidth(null), tall = i.getHeight(null); for (int a = 0; a < wide; a++) for (int c = 0; c < tall; c++) setPixel(x + a, y + c, b[c * wide + a]); }
        public void drawText(int x, int y, MapFont f, String s) {
            if (!f.isValid(s)) throw new IllegalArgumentException("text contains invalid characters"); int left = x; byte c = 44;
            for (int i = 0; i < s.length(); i++) {
                char h = s.charAt(i); if (h == '\n') { x = left; y += f.getHeight() + 1; continue; }
                if (h == '\u00a7') { int j = s.indexOf(';', i); if (j >= 0) try { c = Byte.parseByte(s.substring(i + 1, j)); i = j; continue; } catch (NumberFormatException e) { } throw new IllegalArgumentException("Text contains unterminated color string"); }
                var g = f.getChar(h); for (int r = 0; r < f.getHeight(); r++) for (int k = 0; k < g.getWidth(); k++) if (g.get(r, k)) setPixel(x + k, y + r, c); x += g.getWidth() + 1;
            }
        }
    }
}
