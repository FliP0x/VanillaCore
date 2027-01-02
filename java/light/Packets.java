package light;

import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.function.Consumer;
import net.kyori.adventure.text.Component;
import org.bukkit.*;
import org.bukkit.block.data.BlockData;
import org.bukkit.entity.Player;
import org.bukkit.inventory.ItemStack;

/** What light mode says to the game of a player by itself, only things that nothing in the world depends on. */
final class Packets {
    static final class Out {
        final ByteArrayOutputStream b = new ByteArrayOutputStream(); final DataOutputStream d = new DataOutputStream(b);
        interface Io { void run() throws IOException; } private Out io(Io f) { try { f.run(); return this; } catch (IOException e) { throw new UncheckedIOException(e); } }
        Out() { } Out(String name) { v(Ids.of(name)); }
        Out v(int n) { return io(() -> { int x = n; while ((x & ~127) != 0) { d.write(x & 127 | 128); x >>>= 7; } d.write(x); }); }
        Out v64(long n) { return io(() -> { long x = n; while ((x & ~127L) != 0) { d.write((int) x & 127 | 128); x >>>= 7; } d.write((int) x); }); }
        Out u8(int n) { return io(() -> d.write(n)); } Out i32(int n) { return io(() -> d.writeInt(n)); } Out i64(long n) { return io(() -> d.writeLong(n)); } Out f32(double n) { return io(() -> d.writeFloat((float) n)); } Out f64(double n) { return io(() -> d.writeDouble(n)); } Out bool(boolean x) { return u8(x ? 1 : 0); }
        Out str(String s) { var x = s.getBytes(StandardCharsets.UTF_8); v(x.length); return io(() -> d.write(x)); } Out id(UUID u) { return i64(u.getMostSignificantBits()).i64(u.getLeastSignificantBits()); } Out text(Component c) { return io(() -> d.write(Nbt.write(Nbt.text(c == null ? Component.empty() : c)))); } Out maybe(Component c) { bool(c != null); return c == null ? this : text(c); }
        Out pos(int x, int y, int z) { return i64((x & 0x3FFFFFFL) << 38 | (z & 0x3FFFFFFL) << 12 | y & 0xFFFL); } byte[] all() { return b.toByteArray(); }
    }
    static Out to(String n) { return new Out(n); }
    static void show(Player p, byte[] d) { Light.body(p, People.Someone.class).put(d); }
    static String key(String s) { return s.contains(":") ? s : "minecraft:" + s; }

    static byte[] chat(Component c, boolean bar) { return to("SYSTEM_CHAT").text(c).bool(bar).all(); }
    static byte[] text(String n, Component c) { return to(n).text(c).all(); }
    static byte[] times(int a, int b, int c) { return to("SET_TITLES_ANIMATION").i32(a).i32(b).i32(c).all(); }
    static byte[] clear(boolean all) { return to("CLEAR_TITLES").bool(all).all(); }
    static byte[] tab(Component h, Component f) { return to("TAB_LIST").text(h).text(f).all(); }
    static byte[] listed(UUID u, Component c) { return to("PLAYER_INFO_UPDATE").u8(1 << 5).v(1).id(u).maybe(c).all(); }
    static byte[] sound(String s, int from, double x, double y, double z, double v, double p) { return to("SOUND").v(0).str(key(s)).bool(false).v(from).i32((int) (x * 8)).i32((int) (y * 8)).i32((int) (z * 8)).f32(v).f32(p).i64(java.util.concurrent.ThreadLocalRandom.current().nextLong()).all(); }
    static byte[] silence(String s, int from) { var o = to("STOP_SOUND").u8((from >= 0 ? 1 : 0) | (s != null ? 2 : 0)); if (from >= 0) o.v(from); if (s != null) o.str(key(s)); return o.all(); }
    static byte[] block(int x, int y, int z, BlockData d) { return to("BLOCK_UPDATE").pos(x, y, z).v(state(d)).all(); }
    static int state(BlockData d) { var s = Blocks.state(d); return Tables.blocks.get(s.name).id(s); }
    static byte[] crack(int by, Location l, float f) { return to("BLOCK_DESTRUCTION").v(by).pos(l.getBlockX(), l.getBlockY(), l.getBlockZ()).u8(f <= 0 ? 255 : (int) (f * 9)).all(); }
    static byte[] level(int k, int x, int y, int z, int d) { return to("LEVEL_EVENT").i32(k).pos(x, y, z).i32(d).bool(false).all(); }
    static byte[] event(int e, byte k) { return to("ENTITY_EVENT").i32(e).u8(k).all(); }
    static byte[] swing(int e, int k) { return to("ANIMATE").v(e).u8(k).all(); }
    static byte[] collect(int what, int who, int n) { return to("TAKE_ITEM_ENTITY").v(what).v(who).v(n).all(); }
    static byte[] hurt(int e, float f) { return to("HURT_ANIMATION").v(e).f32(f).all(); }
    static byte[] weather(int k, float f) { return to("GAME_EVENT").u8(k).f32(f).all(); }
    static byte[] spawn(Location l) { return to("SET_DEFAULT_SPAWN_POSITION").str("minecraft:" + Worlds.ours(l.getWorld())).pos(l.getBlockX(), l.getBlockY(), l.getBlockZ()).f32(0).f32(0).all(); }
    static byte[] time(long game, long day, boolean goes) { return to("SET_TIME").i64(game).v(1).v(Math.max(0, Tables.number("world_clock", "overworld"))).v64(day).f32(0).f32(goes ? 1 : 0).all(); }
    static byte[] xp(float f, int l, int t) { return to("SET_EXPERIENCE").f32(f).v(l).v(t).all(); }
    static byte[] cooldown(String k, int n) { return to("COOLDOWN").str(k).v(n).all(); }
    static byte[] transfer(String h, int p) { return to("TRANSFER").str(h).v(p).all(); }
    static byte[] pack(UUID i, String url, String hash, boolean must, Component c) { return to("RESOURCE_PACK_PUSH").id(i).str(url).str(hash == null ? "" : hash).bool(must).maybe(c).all(); }
    static byte[] unpack(UUID i) { var o = to("RESOURCE_PACK_POP").bool(i != null); return (i == null ? o : o.id(i)).all(); }
    /** A particle by itself, as what somebody is made of. */
    static byte[] look(Particle k, Object data) { var o = new Out(); kind(o, k, data); return o.all(); }
    private static void kind(Out o, Particle k, Object data) {
        o.v(Tables.number("particle_type", k.getKey().getKey()));
        switch (k) {
            case BLOCK, BLOCK_MARKER, FALLING_DUST, DUST_PILLAR, BLOCK_CRUMBLE -> o.v(state(data instanceof BlockData d ? d : data instanceof Material m ? m.createBlockData() : Material.STONE.createBlockData()));
            case DUST -> { var d = data instanceof Particle.DustOptions x_ ? x_ : new Particle.DustOptions(Color.RED, 1); o.i32(d.getColor().asRGB()).f32(d.getSize()); }
            case DUST_COLOR_TRANSITION -> { var d = data instanceof Particle.DustTransition x_ ? x_ : new Particle.DustTransition(Color.RED, Color.RED, 1); o.i32(d.getColor().asRGB()).i32(d.getToColor().asRGB()).f32(d.getSize()); }
            case ENTITY_EFFECT, TINTED_LEAVES, FLASH -> o.i32(data instanceof Color d ? d.asARGB() : -1);
            case EFFECT, INSTANT_EFFECT -> { var d = data instanceof Particle.Spell s ? s : new Particle.Spell(Color.WHITE, 1); o.i32(d.getColor().asRGB()).f32(d.getPower()); }
            case DRAGON_BREATH -> o.f32(data instanceof Float f ? f : 1); case SHRIEK -> o.v(data instanceof Integer i ? i : 0); case SCULK_CHARGE -> o.f32(data instanceof Float f ? f : 0);
            case ITEM -> { var d = data instanceof ItemStack i && !i.isEmpty() ? i : new ItemStack(Material.STONE); o.v(Tables.number("item", d.getType().getKey().getKey())).v(1).v(0).v(0); }
            case TRAIL -> { if (data instanceof Particle.Trail d) o.f64(d.getTarget().getX()).f64(d.getTarget().getY()).f64(d.getTarget().getZ()).i32(d.getColor().asRGB()).v(d.getDuration()); else throw new IllegalArgumentException("missing required data " + k.getDataType()); }
            default -> { if (k.getDataType() != Void.class) throw Light.missing("the particle " + k); }
        }
    }
    static byte[] particle(Particle k, double x, double y, double z, int n, double a, double b, double c, double extra, Object data, boolean force) { return particle(k, x, y, z, n, a, b, c, extra, extra, extra, data, force, 0); }
    static byte[] particle(Particle k, double x, double y, double z, int n, double a, double b, double c, double vx, double vy, double vz, Object data, boolean force, int how) {
        var o = to("LEVEL_PARTICLES"); kind(o, k, data);
        return o.bool(force).bool(force).f64(x).f64(y).f64(z).f32(a).f32(b).f32(c).f32(vx).f32(vy).f32(vz).v(n).v(how).all();
    }
}
