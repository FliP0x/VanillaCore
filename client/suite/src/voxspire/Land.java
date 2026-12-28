package voxspire;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import net.fabricmc.fabric.api.client.networking.v1.ClientPlayNetworking;
import net.fabricmc.fabric.api.networking.v1.PayloadTypeRegistry;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.protocol.common.custom.CustomPacketPayload;
import net.minecraft.resources.Identifier;

/** Claims and parties, as a Voxspire server tells them. Other servers simply have none. */
public final class Land {
    private static final int VERSION = 5;
    /** What a server may have switched on. */
    static final int PINGS = 0, LOOKS = 1, TRADES = 2, SHOPS = 3, CRAFTS = 4, FELLS = 5, VEINS = 6, WAYSTONES = 7, STRUCTURES = 8, HOMES = 9, PLANS = 11;
    static final int CLAIM = 1, FREE = 2, FORCE = 3, UNFORCE = 4;

    record Claim(UUID owner, String name, String title, int colour, boolean forced) {
        String text() {
            return (title.isEmpty() ? name + "'s land" : title + " (" + name + ")") + (forced ? ", always loaded" : "");
        }
    }

    /** `world` is null while somebody is offline. */
    record Member(String id, String name, int rank, String world, double x, double y, double z) {}

    /** Somebody invited, a party allied to ours (with its owner), or one that has invited us. */
    record Named(String id, String name) {}

    private record Region(String world, int x, int z) {}

    /** Somebody trusted on the player's own land: 0 doors, 1 chests, 2 shops, 3 everything. */
    record Friend(String name, int trust) {}

    /** Everything on our channel, unread: what it is comes first. */
    record Packet(byte[] data) implements CustomPacketPayload {
        static final Type<Packet> TYPE = new Type<>(Identifier.parse("voxspire:map"));
        static final StreamCodec<FriendlyByteBuf, Packet> CODEC = StreamCodec.of((b, p) -> b.writeBytes(p.data), b -> {
            byte[] d = new byte[b.readableBytes()];
            b.readBytes(d);
            return new Packet(d);
        });

        @Override
        public Type<Packet> type() {
            return TYPE;
        }
    }

    private static final Map<Region, Claim[]> CLAIMS = new HashMap<>();
    static List<Member> party = List.of();
    static String partyName = "";
    static int claimed, mostClaimed, forced, mostForced, reach;
    static boolean ready;
    /** Whether the server can do what the party screen needs. */
    static boolean social;
    /** Whether it knows shared markers and portals. */
    static boolean shares;
    /** Whether it can search chests, and tell about deaths and costly chunks. */
    static boolean finds;
    /** Whether an operator wants to see which chunks take time. */
    static boolean heat;
    private static final Map<String, Map<Long, Hot>> HEAT = new HashMap<>();

    /** Microseconds in each tick, and what is there if it matters. */
    record Hot(float cost, String why) {}
    private static int features;
    static int craftReach;
    static List<Friend> friends = List.of();
    /** Markers of the party. */
    static List<Markers.Marker> marks = List.of();
    /** The party's own name, or empty. */
    static String ownName = "";
    static List<Named> invited = List.of(), allies = List.of(), callers = List.of();
    static String title = "";
    static int colour, allows;
    static boolean forServer, admin, operator;
    private static boolean asked;

    private Land() {}

    static void start() {
        PayloadTypeRegistry.serverboundPlay().register(Packet.TYPE, Packet.CODEC);
        PayloadTypeRegistry.clientboundPlay().register(Packet.TYPE, Packet.CODEC);
        ClientPlayNetworking.registerGlobalReceiver(Packet.TYPE, (p, context) -> {
            try {
                hear(new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(p.data)));
            } catch (RuntimeException e) {
                Suite.LOG.warn("The server has said something about claims that makes no sense", e);
            }
        });
    }

    static void forget() {
        CLAIMS.clear();
        party = List.of();
        partyName = ownName = title = "";
        invited = allies = callers = List.of();
        marks = List.of();
        HEAT.clear();
        friends = List.of();
        Places.forget();
        RecipeScreen.forget();
        Codex.forget();
        features = 0;
        ready = social = shares = finds = heat = asked = false;
    }

    /** Asks for the claims as soon as the server says that it knows this mod. */
    static void tick() {
        if (asked || !ClientPlayNetworking.canSend(Packet.TYPE)) return;
        asked = true;
        send(b -> b.writeByte(0).writeBytes(new byte[] { VERSION }));
    }

    private static void send(java.util.function.Consumer<FriendlyByteBuf> what) {
        var b = new FriendlyByteBuf(io.netty.buffer.Unpooled.buffer());
        what.accept(b);
        byte[] d = new byte[b.readableBytes()];
        b.readBytes(d);
        ClientPlayNetworking.send(new Packet(d));
    }

    /** From corner to corner, in chunks. */
    static void change(int what, int x0, int z0, int x1, int z1) {
        if (ready) send(b -> b.writeByte(what).writeInt(x0).writeInt(z0).writeInt(x1).writeInt(z1));
    }

    /** One of the commands `oparties` and `oclaims`. The answer comes back to the open screen instead of the chat. */
    static void order(String command) {
        if (social) send(b -> b.writeByte(5).writeUtf(command));
    }

    /** Takes an operator to a place, on the highest ground between two heights if there is any. */
    static void go(String world, int x, int z, int low, int high) {
        send(b -> b.writeByte(6).writeUtf(world).writeInt(x).writeInt(z).writeInt(low).writeInt(high));
    }

    /** Whether there is anybody to share a marker with. */
    static boolean canShare() {
        return shares && !partyName.isEmpty() && Suite.settings.parties;
    }

    static void share(Markers.Marker m) {
        if (canShare()) send(b -> b.writeByte(7).writeUtf(m.name).writeUtf(m.world).writeInt(m.x).writeInt(m.y).writeInt(m.z).writeInt(m.colour));
    }

    static void takeBack(Markers.Marker m) {
        if (shares) send(b -> b.writeByte(8).writeInt(m.shared));
    }

    static void portal(String world, int x, int y, int z) {
        if (shares) send(b -> b.writeByte(9).writeUtf(world).writeInt(x).writeInt(y).writeInt(z));
    }

    static void find() {
        send(b -> b.writeByte(11));
    }

    static boolean has(int feature) {
        return (features >> feature & 1) != 0;
    }

    static void ping(net.minecraft.world.phys.Vec3 p, String what) {
        send(b -> b.writeByte(12).writeDouble(p.x).writeDouble(p.y).writeDouble(p.z).writeUtf(what.length() > 60 ? what.substring(0, 60) : what));
    }

    static void answer(int question, boolean yes) {
        send(b -> b.writeByte(13).writeInt(question).writeBoolean(yes));
    }

    static void look(net.minecraft.core.BlockPos p) {
        send(b -> b.writeByte(14).writeInt(p.getX()).writeInt(p.getY()).writeInt(p.getZ()));
    }

    /** Whether the key for whole trees and veins is held. */
    static void hold(boolean on) {
        send(b -> b.writeByte(15).writeBoolean(on));
    }

    /** Asks what else would break with this block. */
    static void plan(net.minecraft.core.BlockPos p) {
        send(b -> b.writeByte(19).writeInt(p.getX()).writeInt(p.getY()).writeInt(p.getZ()));
    }

    static void travel(Places.Stone s) {
        send(b -> b.writeByte(16).writeInt(s.id()));
    }

    /** Asks what a recipe costs with everything in the chests around, or makes it. */
    static void craft(boolean really, String recipe, int times) {
        send(b -> b.writeByte(17).writeBoolean(really).writeUtf(recipe).writeVarInt(times));
    }

    /** Whether the open chest takes part in crafting: 0 it never does, 1 yes, 2 no. */
    public static int keeps;

    public static void keep(boolean change) {
        keeps = change ? keeps : 0;
        if (has(CRAFTS)) send(b -> b.writeByte(18).writeBoolean(change));
    }

    static void showHeat(boolean on) {
        heat = on;
        HEAT.clear();
        send(b -> b.writeByte(10).writeBoolean(on));
    }

    static Map<Long, Hot> heatOf(String world) {
        return heat ? HEAT.getOrDefault(world, Map.of()) : Map.of();
    }

    private static Map<Integer, Integer> goods(FriendlyByteBuf b) {
        Map<Integer, Integer> l = new java.util.LinkedHashMap<>();
        for (int n = b.readVarInt(); n > 0; n--) l.put(b.readVarInt(), b.readVarInt());
        return l;
    }

    static Claim at(String world, int x, int z) {
        Claim[] r = CLAIMS.get(new Region(world, x >> 5, z >> 5));
        return r == null ? null : r[(x & 31) << 5 | z & 31];
    }

    private static void hear(FriendlyByteBuf b) {
        switch (b.readByte()) {
            case 0 -> {
                int v = b.readVarInt();
                ready = v >= 1;
                social = v >= 2;
                shares = v >= 3;
                finds = v >= 4;
            }
            case 1 -> {
                Region r = new Region(b.readUtf(), b.readInt(), b.readInt());
                Claim[] kinds = new Claim[b.readVarInt()];
                for (int i = 0; i < kinds.length; i++) kinds[i] = new Claim(b.readUUID(), b.readUtf(), b.readUtf(), 0xFF000000 | b.readInt(), b.readBoolean());
                if (kinds.length == 0) {
                    CLAIMS.remove(r);
                    return;
                }
                Claim[] all = new Claim[1024];
                for (int i = 0; i < 1024; i++) {
                    int k = b.readVarInt();
                    all[i] = k == 0 ? null : kinds[k - 1];
                }
                CLAIMS.put(r, all);
            }
            case 2 -> {
                claimed = b.readVarInt();
                mostClaimed = b.readVarInt();
                forced = b.readVarInt();
                mostForced = b.readVarInt();
                reach = b.readVarInt();
            }
            case 3 -> {
                partyName = b.readUtf();
                List<Member> l = new ArrayList<>();
                for (int n = b.readVarInt(); n > 0; n--) {
                    String id = b.readUtf(), name = b.readUtf();
                    int rank = b.readByte();
                    boolean on = b.readBoolean();
                    l.add(new Member(id, name, rank, on ? b.readUtf() : null, on ? b.readDouble() : 0, on ? b.readDouble() : 0, on ? b.readDouble() : 0));
                }
                party = l;
            }
            case 4 -> {
                boolean good = b.readBoolean();
                Suite.say(Component.literal("The land " + b.readUtf()).withStyle(good ? net.minecraft.ChatFormatting.GREEN : net.minecraft.ChatFormatting.RED));
            }
            case 5 -> {
                ownName = b.readUtf();
                invited = named(b);
                allies = named(b);
                callers = named(b);
                title = b.readUtf();
                colour = 0xFF000000 | b.readInt();
                allows = b.readByte();
                forServer = b.readBoolean();
                admin = b.readBoolean();
                operator = b.readBoolean();
            }
            case 6 -> {
                boolean good = b.readBoolean();
                Suite.say(Component.literal(b.readUtf()).withStyle(good ? net.minecraft.ChatFormatting.GREEN : net.minecraft.ChatFormatting.RED));
            }
            case 7 -> {
                List<Markers.Marker> l = new ArrayList<>();
                for (int n = b.readVarInt(); n > 0; n--) {
                    Markers.Marker m = new Markers.Marker();
                    m.shared = b.readInt();
                    m.name = b.readUtf();
                    m.by = b.readUtf();
                    m.world = b.readUtf();
                    m.x = b.readInt();
                    m.y = b.readInt();
                    m.z = b.readInt();
                    m.colour = 0xFF000000 | b.readInt();
                    m.removable = b.readBoolean();
                    l.add(m);
                }
                marks = l;
            }
            case 8 -> {
                String world = b.readUtf();
                int x = b.readInt(), y = b.readInt(), z = b.readInt(), kind = b.readByte();
                String to = kind == 0 ? null : b.readUtf();
                int tx = kind == 0 ? 0 : b.readInt(), ty = kind == 0 ? 0 : b.readInt(), tz = kind == 0 ? 0 : b.readInt();
                if (Suite.portals != null) Suite.portals.answer(world, x, y, z, to, tx, ty, tz, kind == 2);
            }
            case 9 -> {
                for (int n = b.readVarInt(); n > 0; n--) {
                    String world = b.readUtf();
                    int x = b.readInt(), y = b.readInt(), z = b.readInt(), ticks = b.readInt();
                    boolean running = b.readBoolean();
                    var left = goods(b);
                    if (Suite.markers != null) Suite.markers.dropped(world, x, y, z, ticks, running, left);
                }
            }
            case 10 -> {
                Map<Long, Hot> l = new HashMap<>();
                String world = b.readUtf();
                for (int n = b.readVarInt(); n > 0; n--) l.put(net.minecraft.world.level.ChunkPos.pack(b.readInt(), b.readInt()), new Hot(b.readFloat(), b.readUtf()));
                HEAT.put(world, l);
            }
            case 11 -> {
                boolean first = b.readBoolean(), last = b.readBoolean();
                List<Finder.Box> l = new ArrayList<>();
                for (int n = b.readVarInt(); n > 0; n--) {
                    String world = b.readUtf();
                    var at = new net.minecraft.core.BlockPos(b.readInt(), b.readInt(), b.readInt());
                    // What kind of container it is.
                    b.readUtf();
                    l.add(new Finder.Box(world, at, goods(b)));
                }
                Finder.hear(l, first, last);
            }
            case 12 -> {
                String who = b.readUtf(), world = b.readUtf();
                var at = new net.minecraft.world.phys.Vec3(b.readDouble(), b.readDouble(), b.readDouble());
                Pings.hear(who, world, at, b.readUtf(), b.readInt());
            }
            case 13 -> Questions.hear(b.readInt(), b.readUtf(), b.readVarInt());
            case 14 -> Questions.over(b.readInt());
            case 15 -> {
                var at = new net.minecraft.core.BlockPos(b.readInt(), b.readInt(), b.readInt());
                switch (b.readByte()) {
                    case 1 -> {
                        int[][] slots = new int[3][];
                        for (int i = 0; i < 3; i++) slots[i] = new int[] { b.readVarInt(), b.readVarInt() };
                        Look.oven(at, slots, b.readVarInt(), b.readVarInt());
                    }
                    case 3 -> {
                        String owner = b.readUtf();
                        boolean mine = b.readBoolean();
                        List<Look.Offer> l = new ArrayList<>();
                        for (int n = b.readVarInt(); n > 0; n--) l.add(new Look.Offer(b.readVarInt(), b.readVarInt(), b.readVarInt(), b.readVarInt(), b.readVarInt(), b.readVarInt(), b.readBoolean()));
                        Look.shop(at, owner, mine, l);
                    }
                    case 2 -> Look.box(at, b.readVarInt(), b.readVarInt());
                    default -> Look.nothing(at);
                }
            }
            case 16 -> {
                List<Friend> l = new ArrayList<>();
                for (int n = b.readVarInt(); n > 0; n--) l.add(new Friend(b.readUtf(), b.readByte()));
                friends = l;
            }
            case 17 -> {
                features = b.readInt();
                craftReach = b.readVarInt();
            }
            case 18 -> {
                List<Places.Stone> l = new ArrayList<>();
                for (int n = b.readVarInt(); n > 0; n--) l.add(new Places.Stone(b.readInt(), b.readUtf(), b.readUtf(), b.readInt(), b.readInt(), b.readInt(), b.readBoolean()));
                Places.stones = l;
            }
            case 19 -> {
                List<Places.Seen> l = new ArrayList<>();
                for (int n = b.readVarInt(); n > 0; n--) l.add(new Places.Seen(b.readUtf(), b.readUtf(), b.readInt(), b.readInt()));
                Places.seen = l;
            }
            case 20 -> {
                String recipe = b.readUtf();
                int times = b.readVarInt();
                boolean done = b.readBoolean();
                String why = b.readUtf();
                int most = b.readVarInt();
                List<RecipeScreen.Part> l = new ArrayList<>();
                for (int n = b.readVarInt(); n > 0; n--) l.add(new RecipeScreen.Part(b.readVarInt(), b.readVarInt(), b.readVarInt(), b.readVarInt(), b.readVarInt()));
                RecipeScreen.hear(new RecipeScreen.Bill(recipe, times, done, why, most, l));
            }
            case 21 -> keeps = b.readByte();
            case 22 -> {
                var at = new net.minecraft.core.BlockPos(b.readInt(), b.readInt(), b.readInt());
                List<net.minecraft.core.BlockPos> l = new ArrayList<>();
                for (int n = b.readVarInt(); n > 0; n--) l.add(at.offset(b.readByte(), b.readByte(), b.readByte()));
                Foresight.hear(at, l);
            }
            default -> {}
        }
    }

    private static List<Named> named(FriendlyByteBuf b) {
        List<Named> l = new ArrayList<>();
        for (int n = b.readVarInt(); n > 0; n--) l.add(new Named(b.readUtf(), b.readUtf()));
        return l;
    }
}
