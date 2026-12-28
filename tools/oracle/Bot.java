import io.netty.buffer.*;
import java.io.*;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.concurrent.*;
import java.util.zip.Inflater;
import net.minecraft.core.*;
import net.minecraft.core.component.DataComponentPatch;
import net.minecraft.core.registries.*;
import net.minecraft.network.*;
import net.minecraft.network.chat.*;
import net.minecraft.network.protocol.*;
import net.minecraft.network.protocol.common.*;
import net.minecraft.network.protocol.configuration.*;
import net.minecraft.network.protocol.game.*;
import net.minecraft.network.protocol.handshake.*;
import net.minecraft.network.protocol.login.*;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.resources.Identifier;
import net.minecraft.server.level.ClientInformation;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.item.*;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.phys.*;

/**
 * A player without a screen. Every byte goes through Mojang's own packet classes, so a malformed packet fails here
 * just as it would in the game. Reads commands from standard input and answers each with one line.
 */
public class Bot {
    static Socket socket;
    static DataInputStream in;
    static OutputStream out;
    static int threshold = -1;
    static RegistryAccess access;
    static ProtocolInfo<ClientGamePacketListener> play;
    static ProtocolInfo<ServerGamePacketListener> playOut;
    static final Map<Long, LevelChunkSection[]> chunks = new ConcurrentHashMap<>();
    static final Map<Integer, Mob> entities = new ConcurrentHashMap<>();
    static final Map<Integer, byte[]> maps = new ConcurrentHashMap<>();
    static final Map<Integer, String> signs = new ConcurrentHashMap<>();
    static final Map<String, Integer> counts = new ConcurrentSkipListMap<>();
    static final Map<Integer, ItemStack> slots = new ConcurrentSkipListMap<>();
    static final List<String> bars = Collections.synchronizedList(new ArrayList<>());
    static final Map<Integer, String> heard = new ConcurrentHashMap<>();
    static volatile String dialog = "";
    static final List<String> hints = Collections.synchronizedList(new ArrayList<>());
    static final List<String> chat = Collections.synchronizedList(new ArrayList<>());
    static final Map<BlockPos, net.minecraft.nbt.CompoundTag> blockEntities = new ConcurrentHashMap<>();
    static volatile double x, y, z;
    static volatile float yaw, pitch, health = -1;
    static volatile int food = -1, id, container, state, sequence, acked;
    static volatile long time;
    static volatile String failure, menu = "none";
    static volatile boolean running, arriving;
    static volatile String world = "none";
    static volatile int worlds, low = -64, tall = 24;
    static final net.minecraft.advancements.AdvancementTree tree = new net.minecraft.advancements.AdvancementTree();
    static final Map<Identifier, net.minecraft.advancements.AdvancementProgress> deeds = new ConcurrentHashMap<>();
    static volatile String tab = "none";

    static List<String> list(Iterable<String> all) { List<String> l = new ArrayList<>(); all.forEach(l::add); Collections.sort(l); return l; }

    /** As `ClientAdvancements.update` does it. */
    static synchronized void deeds(ClientboundUpdateAdvancementsPacket c) {
        if (c.shouldReset()) { tree.clear(); deeds.clear(); }
        for (Identifier i : c.removed()) if (tree.get(i) == null) throw new IllegalStateException("removed unknown advancement " + i);
        tree.remove(c.removed());
        c.removed().forEach(deeds::remove);
        tree.addAll(c.added().stream().map(ClientboundUpdateAdvancementsPacket.PositionedAdvancement::advancement).toList());
        c.progress().forEach((i, p) -> {
            var node = tree.get(i);
            if (node == null) throw new IllegalStateException("progress of unknown advancement " + i);
            p.update(node.advancement().requirements());
            deeds.put(i, p);
        });
    }

    /** Folder with the login mod's keys. */
    static String key;
    static int spoil = -1;
    static ItemStack carried = ItemStack.EMPTY;
    static final Map<Integer, net.minecraft.world.item.crafting.display.RecipeDisplayEntry> recipes = new ConcurrentSkipListMap<>();
    static volatile String news = "none", ghost = "none", suggested = "none";
    static volatile com.mojang.brigadier.tree.RootCommandNode<Object> commands;
    static final ClientboundCommandsPacket.NodeBuilder<Object> NODES = new ClientboundCommandsPacket.NodeBuilder<>() {
        public com.mojang.brigadier.builder.ArgumentBuilder<Object, ?> createLiteral(String id) { return com.mojang.brigadier.builder.LiteralArgumentBuilder.literal(id); }
        public com.mojang.brigadier.builder.ArgumentBuilder<Object, ?> createArgument(String id, com.mojang.brigadier.arguments.ArgumentType<?> type, Identifier s) {
            var b = com.mojang.brigadier.builder.RequiredArgumentBuilder.<Object, Object>argument(id, (com.mojang.brigadier.arguments.ArgumentType<Object>) type);
            return s == null ? b : b.suggests((c, x) -> x.buildFuture());
        }
        public com.mojang.brigadier.builder.ArgumentBuilder<Object, ?> configure(com.mojang.brigadier.builder.ArgumentBuilder<Object, ?> b, boolean run, boolean restricted) { if (run) b.executes(c -> 0); return b; }
    };
    static final Object OPERATOR = (net.minecraft.server.permissions.PermissionSetSupplier) () -> net.minecraft.server.permissions.PermissionSet.ALL_PERMISSIONS;
    /** What the game says about a command line while it is typed. */
    static String check(String line) {
        var r = new com.mojang.brigadier.CommandDispatcher<>(commands).parse(line, OPERATOR);
        if (!r.getExceptions().isEmpty()) return "red: " + r.getExceptions().values().iterator().next().getMessage();
        if (r.getReader().canRead()) return "red at " + r.getReader().getCursor();
        return r.getContext().getCommand() == null ? "unfinished" : "ok";
    }

    static class Mob { String type; double x, y, z; int data; Map<Integer, Object> values = new TreeMap<>(); final VecDeltaCodec codec = new VecDeltaCodec(); }

    static synchronized void raw(ByteBuf body) throws IOException {
        byte[] b = ByteBufUtil.getBytes(body);
        ByteBuf f = Unpooled.buffer();
        if (threshold >= 0) {
            VarInt.write(f, b.length + 1);
            f.writeByte(0);
        } else VarInt.write(f, b.length);
        f.writeBytes(b);
        out.write(ByteBufUtil.getBytes(f));
        out.flush();
    }

    @SuppressWarnings("unchecked")
    static <T extends PacketListener> void send(ProtocolInfo<T> p, Packet<? super T> packet) {
        ByteBuf b = Unpooled.buffer();
        p.codec().encode(b, (Packet<T>) packet);
        try { raw(b); } catch (IOException e) { fail("cannot send: " + e); }
    }

    static ByteBuf receive() throws Exception {
        int len = 0, shift = 0, b;
        do { b = in.readUnsignedByte(); len |= (b & 127) << shift; shift += 7; } while ((b & 128) != 0);
        byte[] data = new byte[len];
        in.readFully(data);
        ByteBuf buf = Unpooled.wrappedBuffer(data);
        if (threshold < 0) return buf;
        int size = VarInt.read(buf);
        if (size == 0) return buf;
        if (size < threshold) throw new IOException("compressed below the threshold");
        Inflater inf = new Inflater();
        inf.setInput(data, buf.readerIndex(), buf.readableBytes());
        byte[] full = new byte[size];
        if (inf.inflate(full) != size) throw new IOException("bad compressed size");
        inf.end();
        return Unpooled.wrappedBuffer(full);
    }

    static <T extends PacketListener> Packet<? super T> decode(ProtocolInfo<T> p, ByteBuf b) {
        int size = b.readableBytes();
        byte[] all = ByteBufUtil.getBytes(b);
        try {
            Packet<? super T> packet = p.codec().decode(b);
            if (b.isReadable()) throw new IllegalStateException(b.readableBytes() + " bytes left of " + size + " after " + packet.type());
            counts.merge(packet.type().id().getPath(), 1, Integer::sum);
            if (packet instanceof ClientboundSoundPacket t) counts.merge("sound:" + t.getSound().getRegisteredName().replace("minecraft:", ""), 1, Integer::sum);
            if (packet instanceof ClientboundSoundEntityPacket t) counts.merge("sound:" + t.getSound().getRegisteredName().replace("minecraft:", ""), 1, Integer::sum);
            if (packet instanceof ClientboundLevelEventPacket t) counts.merge("level_event:" + t.getType(), 1, Integer::sum);
            return packet;
        } catch (RuntimeException e) {
            throw new IllegalStateException("packet id " + VarInt.read(Unpooled.wrappedBuffer(all)) + " (" + size + " bytes): " + e + " / " + e.getCause(), e);
        }
    }

    static void fail(String why) {
        if (failure == null) failure = why;
        running = false;
    }

    public static void main(String[] args) throws Exception {
        PrintStream console = new PrintStream(new FileOutputStream(FileDescriptor.out), true, StandardCharsets.UTF_8);
        Vanilla.Loaded loaded = Vanilla.load();
        access = loaded.registries().compositeAccess();
        play = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        playOut = GameProtocols.SERVERBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access), new GameProtocols.Context() { public boolean hasInfiniteMaterials() { return true; } public boolean canUseCommandBlocks() { return true; } });
        // Only answers may go to the standard output.
        System.setOut(System.err);
        console.println("ready");
        BufferedReader commands = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        for (String line; (line = commands.readLine()) != null; ) {
            String answer;
            try { answer = failure != null && !line.startsWith("join") ? "FAILED " + failure : run(line.trim().split(" ")); }
            catch (Throwable e) { StringWriter sw = new StringWriter(); e.printStackTrace(new PrintWriter(sw)); answer = "ERROR " + sw.toString().replace("\r", "").replace("\n", " | "); }
            console.println(answer.replace("\n", " / "));
        }
        System.exit(0);
    }

    /** What Open Parties and Claims keeps on a client. Its own packet classes read along if they are on the class path. */
    static class Claims {
        static final String CHANNEL = "openpartiesandclaims:main";
        static final String[] KINDS = new String[53];
        static { String c = "claims.Clientbound", p = "parties.Clientbound";
            KINDS[0] = "ServerLoginHandshakePacket"; KINDS[1] = "ClientboundPacDimensionHandshakePacket"; KINDS[4] = p + "PartyPacket"; KINDS[5] = p + "PartyPlayerPacket"; KINDS[6] = p + "PartyNamePacket"; KINDS[7] = p + "PartyAllyPacket"; KINDS[8] = "xaero.pac.common.parties.party.PartyMemberDynamicInfoSyncable"; KINDS[9] = "ClientboundLoadingPacket";
            KINDS[10] = c + "PlayerClaimsDimensionPacket"; KINDS[12] = c + "ClaimStatesPacket"; KINDS[13] = c + "ClaimsRegionPacket"; KINDS[14] = c + "ClaimsClaimUpdatePacket"; KINDS[15] = c + "SubClaimPropertiesPacket"; KINDS[17] = c + "ClaimLimitsPacket"; KINDS[19] = "claims.ClaimRegionsStartPacket"; KINDS[20] = c + "ClaimResultPacket";
            KINDS[22] = c + "ClaimModesPacket"; KINDS[26] = c + "ClaimOwnerPropertiesPacket"; KINDS[31] = c + "CurrentSubClaimPacket"; KINDS[45] = c + "ClaimPartyGeneralPacket"; KINDS[52] = p + "PartyActionResultPacket"; }
        static final Map<String, String> places = new ConcurrentSkipListMap<>();
        static final Map<Integer, String> states = new ConcurrentSkipListMap<>();
        static final Map<String, String> land = new ConcurrentSkipListMap<>();
        static final List<String> log = Collections.synchronizedList(new ArrayList<>());

        static void say(int kind, String tag) throws Exception {
            FriendlyByteBuf b = new FriendlyByteBuf(Unpooled.buffer());
            b.writeVarInt(22).writeUtf(CHANNEL).writeByte(kind);
            b.writeNbt(net.minecraft.nbt.TagParser.parseCompoundFully(tag.isEmpty() ? "{}" : tag));
            raw(b);
        }

        static boolean hears(ByteBuf in) throws Exception {
            FriendlyByteBuf b = new FriendlyByteBuf(in.duplicate());
            if (b.readVarInt() != 24) return false;
            String channel = b.readUtf();
            if (channel.equals("voxspire:map")) { byte[] d = new byte[b.readableBytes()]; b.readBytes(d); heard.put((int) d[0], java.util.HexFormat.of().formatHex(d, 1, d.length)); return true; }
            if (!channel.equals(CHANNEL)) return false;
            int kind = b.readByte();
            // Limits, modes and sub-claims need the rest of the mod to be read.
            if (Boolean.getBoolean("opac") && kind != 17 && kind != 22 && kind != 31) {
                String name = KINDS[kind] == null ? "none" : KINDS[kind].startsWith("xaero") ? KINDS[kind] : "xaero.pac.common.packet." + KINDS[kind];
                Class<?> found = Class.forName(name);
                Object reader = null;
                for (String field : new String[]{"DECODER", "CODEC"}) try { var f = found.getDeclaredField(field); f.setAccessible(true); reader = f.get(null); break; } catch (NoSuchFieldException e) { }
                if (reader == null) { var make = Class.forName(name + "$Codec").getDeclaredConstructor(); make.setAccessible(true); reader = make.newInstance(); }
                {
                    FriendlyByteBuf copy = new FriendlyByteBuf(b.duplicate());
                    @SuppressWarnings("unchecked") Object read = ((java.util.function.Function<FriendlyByteBuf, Object>) reader).apply(copy);
                    if (read == null || copy.isReadable()) throw new IllegalStateException("the mod cannot read packet " + kind);
                    counts.merge("mod_read", 1, Integer::sum);
                }
            }
            var t = (net.minecraft.nbt.CompoundTag) b.readNbt(net.minecraft.nbt.NbtAccounter.unlimitedHeap());
            if (b.isReadable()) throw new IllegalStateException("claims packet " + kind + " too long");
            if (kind == 8) places.put(String.format("%08x", t.getIntArray("i").get()[0]), t.getBooleanOr("a", false) ? Math.round(t.getDoubleOr("x", 0)) + "," + Math.round(t.getDoubleOr("z", 0)) : "gone"); else log.add(kind + t.toString());
            switch (kind) {
                case 0 -> { if (Boolean.getBoolean("claims")) say(0, "{v:9}"); }
                case 19 -> say(19, "{}");
                case 12 -> t.getListOrEmpty("l").forEach(e -> { var c = (net.minecraft.nbt.CompoundTag) e; states.put(c.getIntOr("i", -1), owner(c)); });
                case 13 -> {
                    int[] palette = t.getIntArray("p").get();
                    var bits = new net.minecraft.util.SimpleBitStorage(t.getByteOr("b", (byte) 0), 1024, t.getLongArray("d").get());
                    for (int i = 0; i < 1024; i++) if (bits.get(i) != 0) land.put((t.getIntOr("x", 0) * 32 + (i >> 5)) + "," + (t.getIntOr("z", 0) * 32 + (i & 31)), states.get(palette[bits.get(i) - 1]));
                }
                case 14 -> { String at = t.getIntOr("x", 0) + "," + t.getIntOr("z", 0); if (t.contains("i")) land.put(at, owner(t)); else land.remove(at); }
                default -> { }
            }
            return true;
        }

        static String owner(net.minecraft.nbt.CompoundTag c) { return String.format("%08x", c.getIntArray("p").get()[0]) + (c.getBooleanOr("f", false) ? "+" : ""); }
        static String show() { return land.toString(); }
        static String log() { String t = String.valueOf(log); log.clear(); return t; }
    }

    /** Answers like the login mod if there is a key, else like a client that does not know the question. */
    static boolean question(ByteBuf in, String name) throws Exception {
        FriendlyByteBuf b = new FriendlyByteBuf(in.duplicate());
        int kind = b.readVarInt();
        if (kind == 1) {
            ClientboundHelloPacket h = (ClientboundHelloPacket) decode(LoginProtocols.CLIENTBOUND, in);
            if (h.shouldAuthenticate()) throw new IOException("wants a Mojang login");
            var secret = net.minecraft.util.Crypt.generateSecretKey();
            lock = h.getPublicKey().getEncoded();
            challenge = h.getChallenge();
            send(LoginProtocols.SERVERBOUND, new ServerboundKeyPacket(secret, h.getPublicKey(), challenge));
            Bot.in = new DataInputStream(new javax.crypto.CipherInputStream(socket.getInputStream(), net.minecraft.util.Crypt.getCipher(2, secret)));
            Bot.out = new javax.crypto.CipherOutputStream(socket.getOutputStream(), net.minecraft.util.Crypt.getCipher(1, secret));
            return true;
        }
        if (kind != 4) return false;
        int id = b.readVarInt();
        if (!b.readUtf().equals("voxspire:login")) throw new IOException("unknown question");
        byte[] ask = new byte[b.readableBytes()];
        b.readBytes(ask);
        byte[] answer = key == null ? null : Vaults.answer(ask, name);
        FriendlyByteBuf out = new FriendlyByteBuf(Unpooled.buffer());
        out.writeVarInt(2).writeVarInt(id).writeBoolean(answer != null);
        if (answer != null) out.writeBytes(answer);
        raw(out);
        return true;
    }

    static byte[] lock, challenge;

    /** The login mod's own class. Apart, because most tests run without it. */
    static final class Vaults {
        static voxspire.login.Vault.Entry entry;
        static byte[] password;

        static String invite(String line, String pass) throws Exception {
            var i = voxspire.login.Vault.Invite.read(line);
            entry = new voxspire.login.Vault(java.nio.file.Path.of(key)).accept(i);
            password = entry.stretch(pass);
            return "invited " + i.name() + " to " + i.address();
        }

        static String password(String at, String name, String pass) throws Exception {
            password = new voxspire.login.Vault(java.nio.file.Path.of(key)).at(at, name).stretch(pass);
            return "typed";
        }

        static byte[] answer(byte[] ask, String name) throws Exception {
            byte[] token = voxspire.login.Vault.token(ask);
            if (token != null) {
                if (trick.equals("hangup")) { socket.close(); throw new IOException("hung up"); }
                if (trick.equals("nosave")) return new byte[0];
                entry.store(token);
                return trick.equals("nostore") ? null : new byte[0];
            }
            byte[] l = lock.clone();
            if (trick.equals("middle")) l = java.security.KeyPairGenerator.getInstance("RSA").generateKeyPair().getPublic().getEncoded();
            var g = voxspire.login.Vault.Greeting.read(ask, l, challenge);
            entry = new voxspire.login.Vault(java.nio.file.Path.of(key)).find(g.server, name);
            if (entry == null) return null;
            byte[] answer = g.answer(entry, password, name);
            if (spoil >= 0) answer[spoil] ^= 1;
            if (trick.equals("record")) recorded = answer;
            return trick.equals("replay") ? recorded : answer;
        }
        static byte[] recorded;
    }

    static String trick = "";

    static void join(int port, String name, boolean known) throws Exception {
        Claims.states.clear(); Claims.places.clear(); Claims.land.clear(); Claims.log.clear(); hints.clear(); chunks.clear(); entities.clear(); counts.clear(); slots.clear(); chat.clear(); blockEntities.clear();
        failure = null; threshold = -1; menu = "none"; container = 0;
        socket = new Socket("127.0.0.1", port);
        socket.setTcpNoDelay(true);
        socket.setSoTimeout(30000);
        in = new DataInputStream(new BufferedInputStream(socket.getInputStream()));
        out = socket.getOutputStream();
        send(HandshakeProtocols.SERVERBOUND, new ClientIntentionPacket(net.minecraft.SharedConstants.getProtocolVersion(), "localhost", port, ClientIntent.LOGIN));
        send(LoginProtocols.SERVERBOUND, new ServerboundHelloPacket(name, UUID.randomUUID()));
        while (true) {
            ByteBuf b = receive();
            if (question(b.duplicate(), name)) continue;
            Packet<?> p = decode(LoginProtocols.CLIENTBOUND, b);
            if (p instanceof ClientboundLoginDisconnectPacket d) throw new IOException("refused: " + d.reason().getString());
            if (p instanceof ClientboundLoginCompressionPacket c) threshold = c.getCompressionThreshold();
            else if (p instanceof ClientboundLoginFinishedPacket) break;
            else throw new IOException("unexpected " + p);
        }
        send(LoginProtocols.SERVERBOUND, ServerboundLoginAcknowledgedPacket.INSTANCE);
        var d = ClientInformation.createDefault();
        send(ConfigurationProtocols.SERVERBOUND, new ServerboundClientInformationPacket(new ClientInformation(d.language(), Integer.getInteger("view", 2), d.chatVisibility(), d.chatColors(), d.modelCustomisation(), d.mainHand(), d.textFilteringEnabled(), d.allowsListing(), d.particleStatus())));
        int registries = 0;
        while (true) {
            Packet<?> p = decode(ConfigurationProtocols.CLIENTBOUND, receive());
            if (p instanceof ClientboundSelectKnownPacks k) send(ConfigurationProtocols.SERVERBOUND, new ServerboundSelectKnownPacks(known ? k.knownPacks() : List.of()));
            if (p instanceof ClientboundRegistryDataPacket) registries++;
            if (p instanceof ClientboundFinishConfigurationPacket) break;
        }
        if (registries < 20) throw new IOException("only " + registries + " registries");
        send(ConfigurationProtocols.SERVERBOUND, ServerboundFinishConfigurationPacket.INSTANCE);
        running = true;
        Thread reader = new Thread(() -> {
            try { while (running) { ByteBuf b = receive(); if (!Claims.hears(b)) handle(decode(play, b)); } }
            catch (Throwable e) { if (running) { StringWriter sw = new StringWriter(); e.printStackTrace(new PrintWriter(sw)); fail(e + " " + sw.toString().lines().limit(14).toList()); } }
        });
        reader.setDaemon(true);
        reader.start();
        long end = System.currentTimeMillis() + 20000;
        while (running && chunks.size() < 9 && System.currentTimeMillis() < end) Thread.sleep(20);
        send(playOut, new ServerboundPlayerLoadedPacket());
    }

    static void handle(Packet<?> p) {
        switch (p) {
            case ClientboundLoginPacket l -> { id = l.playerId(); enter(l.commonPlayerSpawnInfo()); }
            case ClientboundRespawnPacket r -> {
                if (enter(r.commonPlayerSpawnInfo())) { chunks.clear(); entities.clear(); blockEntities.clear(); worlds++; arriving = true; }
            }
            case ClientboundKeepAlivePacket k -> send(playOut, new ServerboundKeepAlivePacket(k.getId()));
            case ClientboundPlayerPositionPacket t -> {
                var now = new net.minecraft.world.entity.PositionMoveRotation(new Vec3(x, y, z), Vec3.ZERO, yaw, pitch);
                var to = net.minecraft.world.entity.PositionMoveRotation.calculateAbsolute(now, t.change(), t.relatives());
                x = to.position().x; y = to.position().y; z = to.position().z;
                yaw = to.yRot(); pitch = to.xRot();
                send(playOut, new ServerboundAcceptTeleportationPacket(t.id(), x, y, z, yaw, pitch));
            }
            case ClientboundChunkBatchFinishedPacket c -> send(playOut, new ServerboundChunkBatchReceivedPacket(25));
            case ClientboundLevelChunkWithLightPacket c -> {
                FriendlyByteBuf buf = c.chunkData().getReadBuffer();
                LevelChunkSection[] s = new LevelChunkSection[tall];
                PalettedContainerFactory f = PalettedContainerFactory.create(access);
                for (int i = 0; i < tall; i++) { s[i] = new LevelChunkSection(f); s[i].read(buf); }
                if (buf.isReadable()) throw new IllegalStateException("chunk data too long");
                c.chunkData().forEachBlockEntityTag(c.x(), c.z(), (pos, type, tag) -> blockEntities.put(pos.immutable(), tag == null ? new net.minecraft.nbt.CompoundTag() : tag));
                chunks.put(net.minecraft.world.level.ChunkPos.pack(c.x(), c.z()), s);
                if (arriving && chunks.size() >= 9) { arriving = false; send(playOut, new ServerboundPlayerLoadedPacket()); }
            }
            case ClientboundForgetLevelChunkPacket c -> { if (chunks.remove(c.pos().pack()) == null) throw new IllegalStateException("forgot unknown chunk " + c.pos()); }
            case ClientboundBlockUpdatePacket b -> set(b.getPos(), b.getBlockState());
            case ClientboundSectionBlocksUpdatePacket b -> b.runUpdates((pos, s) -> set(pos.immutable(), s));
            case ClientboundMapItemDataPacket m -> {
                byte[] c = maps.computeIfAbsent(m.mapId().id(), k -> new byte[16384]);
                m.colorPatch().ifPresent(q -> { for (int i = 0; i < q.width(); i++) for (int j = 0; j < q.height(); j++) c[q.startX() + i + (q.startY() + j) * 128] = q.mapColors()[i + j * q.width()]; });
                m.decorations().ifPresent(d -> { StringBuilder t = new StringBuilder(); d.forEach(e -> t.append(e.type().unwrapKey().get().identifier().getPath()).append('@').append(e.x()).append(',').append(e.y()).append('/').append(e.rot()).append(e.name().map(n -> "=" + n.getString()).orElse("")).append(' ')); signs.put(m.mapId().id(), "scale " + m.scale() + " locked " + m.locked() + " " + t); });
            }
            case ClientboundBlockEntityDataPacket b -> blockEntities.put(b.getPos(), b.getTag());
            case ClientboundBlockChangedAckPacket a -> acked = a.sequence();
            case ClientboundSetTimePacket t -> time = t.gameTime();
            case ClientboundSetHealthPacket h -> { health = h.getHealth(); food = h.getFood(); }
            case ClientboundShowDialogPacket d -> dialog = d.dialog().value().toString();
            case ClientboundSystemChatPacket c -> (c.overlay() ? hints : chat).add(c.content().getString());
            case ClientboundBossEventPacket c -> c.dispatch(new ClientboundBossEventPacket.Handler() {
                public void add(UUID u, net.minecraft.network.chat.Component n, float f, net.minecraft.world.BossEvent.BossBarColor col, net.minecraft.world.BossEvent.BossBarOverlay o, boolean d, boolean m, boolean g) { bars.add("+" + n.getString() + " " + f + " " + col + " " + o); }
                public void remove(UUID u) { bars.add("-"); }
                public void updateProgress(UUID u, float f) { bars.add("" + f); }
                public void updateName(UUID u, net.minecraft.network.chat.Component n) { bars.add("=" + n); }
            });
            case ClientboundPlayerChatPacket c -> chat.add(c.body().content());
            case ClientboundDisconnectPacket d -> fail("disconnected: " + d.reason().getString());
            case ClientboundContainerSetContentPacket c -> {
                if (c.containerId() == container || c.containerId() == 0) {
                    slots.clear(); state = c.stateId(); carried = c.carriedItem();
                    for (int i = 0; i < c.items().size(); i++) slots.put(i, c.items().get(i));
                }
            }
            case ClientboundContainerSetSlotPacket c -> { if (c.getContainerId() == container) { slots.put(c.getSlot(), c.getItem()); state = c.getStateId(); } }
            case ClientboundUpdateAdvancementsPacket c -> deeds(c);
            case ClientboundSelectAdvancementsTabPacket c -> tab = String.valueOf(c.getTab());
            case ClientboundRecipeBookAddPacket c -> { for (var e : c.entries()) recipes.put(e.contents().id().index(), e.contents()); news = c.entries().size() + (c.replace() ? " all" : " new"); }
            case ClientboundPlaceGhostRecipePacket c -> ghost = c.recipeDisplay().getClass().getSimpleName();
            case ClientboundCommandsPacket c -> commands = c.getRoot(net.minecraft.commands.CommandBuildContext.simple(access, net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS), NODES);
            case ClientboundCommandSuggestionsPacket c -> suggested = c.toSuggestions().getList().stream().map(s -> s.getText()).toList().toString();
            case ClientboundSetCursorItemPacket c -> carried = c.contents();
            case ClientboundMountScreenOpenPacket o -> { menu = "mount" + o.getInventoryColumns(); container = o.getContainerId(); slots.clear(); }
            case ClientboundOpenScreenPacket o -> { menu = BuiltInRegistries.MENU.getKey(o.getType()).getPath(); container = o.getContainerId(); slots.clear(); }
            case ClientboundContainerClosePacket c -> { menu = "none"; container = 0; }
            case ClientboundAddEntityPacket e -> {
                Mob m = new Mob();
                m.type = EntityTypeName(e); m.x = e.getX(); m.y = e.getY(); m.z = e.getZ(); m.data = e.getData();
                m.codec.setBase(new Vec3(m.x, m.y, m.z));
                entities.put(e.getId(), m);
            }
            case ClientboundRemoveEntitiesPacket r -> r.entityIds().forEach(i -> { if (entities.remove((int) i) == null) throw new IllegalStateException("removed unknown entity " + i); });
            case ClientboundEntityPositionSyncPacket s -> { Mob m = entities.get(s.id()); if (m != null) at(m, s.position().endPosition()); }
            case ClientboundMoveEntityPacket mv -> moved(mv);
            case ClientboundSetEntityDataPacket d -> {
                Mob m = entities.get(d.id());
                if (m != null) d.packedItems().forEach(v -> m.values.put(v.id(), v.value()));
                else if (d.id() != id) throw new IllegalStateException("data for unknown entity " + d.id());
            }
            default -> {}
        }
    }

    static String EntityTypeName(ClientboundAddEntityPacket e) { return BuiltInRegistries.ENTITY_TYPE.getKey(e.getType()).getPath(); }

    static void at(Mob m, Vec3 v) { m.codec.setBase(v); m.x = v.x; m.y = v.y; m.z = v.z; }

    static void moved(ClientboundMoveEntityPacket p) {
        try {
            var f = ClientboundMoveEntityPacket.class.getDeclaredField("entityId");
            f.setAccessible(true);
            Mob m = entities.get(f.getInt(p));
            if (m == null) throw new IllegalStateException("moved unknown entity");
            if (p.hasPosition()) {
                var d = ClientboundMoveEntityPacket.class.getDeclaredField("delta");
                d.setAccessible(true);
                at(m, ((net.minecraft.network.protocol.game.VecDelta) d.get(p)).decode(m.codec).endPosition());
            }
        } catch (ReflectiveOperationException e) { throw new IllegalStateException(e); }
    }

    /** Takes over the dimension a packet names. Returns whether it is another one. */
    static boolean enter(CommonPlayerSpawnInfo i) {
        String to = i.dimension().identifier().getPath();
        var kind = i.dimensionType().value();
        low = kind.minY(); tall = kind.height() / 16;
        boolean other = !to.equals(world);
        world = to;
        return other;
    }

    static void set(BlockPos p, BlockState s) {
        LevelChunkSection[] c = chunks.get(net.minecraft.world.level.ChunkPos.pack(p.getX() >> 4, p.getZ() >> 4));
        if (c == null) throw new IllegalStateException("block update in unsent chunk at " + p);
        c[(p.getY() - low) >> 4].setBlockState(p.getX() & 15, p.getY() & 15, p.getZ() & 15, s, false);
        if (!s.hasBlockEntity()) blockEntities.remove(p);
    }

    static BlockState get(BlockPos p) {
        LevelChunkSection[] c = chunks.get(net.minecraft.world.level.ChunkPos.pack(p.getX() >> 4, p.getZ() >> 4));
        return c == null ? null : c[(p.getY() - low) >> 4].getBlockState(p.getX() & 15, p.getY() & 15, p.getZ() & 15);
    }

    static int i(String s) { return Integer.parseInt(s); }
    static boolean sneaks;

    static net.minecraft.network.FriendlyByteBuf command(int what) {
        var b = new net.minecraft.network.FriendlyByteBuf(io.netty.buffer.Unpooled.buffer());
        b.writeVarInt(id); b.writeVarInt(what); b.writeVarInt(0);
        return b;
    }

    static BlockPos pos(String[] a, int from) { return new BlockPos(i(a[from]), i(a[from + 1]), i(a[from + 2])); }
    static InteractionHand hand(String[] a, int at) { return a.length > at && a[at].equals("off") ? InteractionHand.OFF_HAND : InteractionHand.MAIN_HAND; }
    static String name(BlockState s) { String t = s.toString(); return t.replace("Block{minecraft:", "").replace("}", ""); }
    static String item(ItemStack s) { return s.isEmpty() ? "empty" : s.getCount() + "*" + BuiltInRegistries.ITEM.getKey(s.getItem()).getPath() + (s.getComponentsPatch().isEmpty() ? "" : s.getComponentsPatch()); }

    static String run(String[] a) throws Exception {
        switch (a[0]) {
            case "join" -> { join(i(a[1]), a[2], a.length < 4); return "joined " + id + " chunks " + chunks.size(); }
            // key FOLDER|none [BYTE to spoil]
            case "key" -> { key = a[1].equals("none") ? null : a[1]; spoil = a.length > 2 ? i(a[2]) : -1; }
            case "trick" -> trick = a.length > 1 ? a[1] : "";
            case "invite" -> { return Vaults.invite(a[1], a[2]); }
            case "password" -> { return Vaults.password(a[1], a[2], a[3]); }
            case "leave" -> { running = false; socket.close(); return "left"; }
            case "wait" -> { Thread.sleep(50L * i(a[1])); }
            case "until_chunks" -> { long end = System.currentTimeMillis() + 15000; while (chunks.size() < i(a[1]) && running && System.currentTimeMillis() < end) Thread.sleep(20); return "chunks " + chunks.size(); }
            case "maps" -> { StringBuilder t = new StringBuilder(); maps.forEach((k, c) -> { int n = 0; Map<Integer, Integer> h = new TreeMap<>(); for (byte v : c) if (v != 0) { n++; h.merge((v & 255) >> 2, 1, Integer::sum); } t.append(k + ": " + n + " drawn " + h + " " + signs.get(k) + " | "); }); return t.toString(); }
            case "savemap" -> { java.nio.file.Files.write(java.nio.file.Path.of(a[2]), maps.get(i(a[1]))); }
            case "counts" -> { return counts.toString(); }
            case "time" -> { return "" + time; }
            case "world" -> { return world + " " + worlds; }
            case "yaw" -> { return yaw + " " + pitch; }
            case "me" -> { return String.format(Locale.ROOT, "%.3f %.3f %.3f health %.1f food %d", x, y, z, health, food); }
            case "deeds" -> {
                if (a.length > 1) { var p = deeds.get(Identifier.parse(a[1])); return p == null ? "unknown" : p.isDone() + " " + list(p.getCompletedCriteria()) + " left " + list(p.getRemainingCriteria()); }
                return tree.nodes().size() + " shown, tab " + tab + ", done " + deeds.entrySet().stream().filter(e -> e.getValue().isDone()).map(e -> e.getKey().getPath()).sorted().toList();
            }
            case "seen" -> send(playOut, a.length > 1 ? new ServerboundSeenAdvancementsPacket(ServerboundSeenAdvancementsPacket.Action.OPENED_TAB, Identifier.parse(a[1])) : ServerboundSeenAdvancementsPacket.closedScreen());
            case "bars" -> { String t = bars.toString(); bars.clear(); return t; }
            case "hints" -> { String t = String.valueOf(hints); hints.clear(); return t; }
            // heard KIND: the last packet of that kind of our own mod.
            case "heard" -> { return heard.getOrDefault(i(a[1]), ""); }
            case "dialog" -> { return dialog; }
            // custom ID NBT: presses a button of a dialog.
            case "custom" -> send(playOut, new ServerboundCustomClickActionPacket(Identifier.parse(a[1]), a.length < 3 ? Optional.empty() : Optional.of(net.minecraft.nbt.TagParser.parseCompoundFully(String.join(" ", Arrays.copyOfRange(a, 2, a.length))))));
            // mod KIND NBT: a packet of Open Parties and Claims.
            case "mod" -> Claims.say(i(a[1]), String.join(" ", Arrays.copyOfRange(a, 2, a.length)));
            // map HEX: a packet of our own mod, as bytes.
            case "map" -> {
                FriendlyByteBuf b = new FriendlyByteBuf(Unpooled.buffer());
                b.writeVarInt(22).writeUtf("voxspire:map").writeBytes(java.util.HexFormat.of().parseHex(a[1]));
                raw(b);
            }
            case "claims" -> { return Claims.show(); }
            case "places" -> { return Claims.places.toString(); }
            case "modlog" -> { return Claims.log(); }
            case "chat" -> { return String.valueOf(chat); }
            case "block" -> { BlockState s = get(pos(a, 1)); return s == null ? "unloaded" : name(s); }
            case "blockentity" -> { return String.valueOf(blockEntities.get(pos(a, 1))); }
            case "entities" -> {
                StringBuilder b = new StringBuilder();
                entities.forEach((k, m) -> { if (a.length < 2 || m.type.equals(a[1])) b.append(String.format(Locale.ROOT, "%d:%s@%.3f,%.3f,%.3f ", k, m.type, m.x, m.y, m.z)); });
                return b.toString().trim();
            }
            case "data" -> { return String.valueOf(entities.get(i(a[1])).values); }
            case "move" -> { x = Double.parseDouble(a[1]); y = Double.parseDouble(a[2]); z = Double.parseDouble(a[3]); send(playOut, new ServerboundMovePlayerPacket.Pos(x, y, z, a.length < 5, false)); send(playOut, ServerboundClientTickEndPacket.INSTANCE); }
            case "fall" -> { x = Double.parseDouble(a[1]); y = Double.parseDouble(a[2]); z = Double.parseDouble(a[3]); send(playOut, new ServerboundMovePlayerPacket.Pos(x, y, z, a[4].equals("true"), false)); send(playOut, ServerboundClientTickEndPacket.INSTANCE); }
            case "glide" -> send(playOut, ServerboundPlayerCommandPacket.STREAM_CODEC.decode(command(6)));
            case "turn" -> { yaw = Float.parseFloat(a[1]); pitch = Float.parseFloat(a[2]); send(playOut, new ServerboundMovePlayerPacket.Rot(yaw, pitch, false, false)); }
            case "look" -> { yaw = Float.parseFloat(a[1]); pitch = Float.parseFloat(a[2]); send(playOut, new ServerboundMovePlayerPacket.Rot(yaw, pitch, true, false)); }
            case "sneak" -> { sneaks = a[1].equals("on"); send(playOut, new ServerboundPlayerInputPacket(new net.minecraft.world.entity.player.Input(false, false, false, false, false, sneaks, false))); }
            // use X Y Z FACE [hand] [cx cy cz]: right-click a block.
            case "use" -> {
                BlockPos p = pos(a, 1);
                Direction d = Direction.byName(a[4]);
                double cx = 0.5 + d.getStepX() * 0.5, cy = 0.5 + d.getStepY() * 0.5, cz = 0.5 + d.getStepZ() * 0.5;
                if (a.length > 8) { cx = Double.parseDouble(a[6]); cy = Double.parseDouble(a[7]); cz = Double.parseDouble(a[8]); }
                send(playOut, new ServerboundUseItemOnPacket(hand(a, 5), new BlockHitResult(new Vec3(p.getX() + cx, p.getY() + cy, p.getZ() + cz), d, p, false), ++sequence));
            }
            case "item" -> send(playOut, new ServerboundUseItemPacket(hand(a, 1), ++sequence, yaw, pitch));
            case "dig" -> send(playOut, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.valueOf(a[1].toUpperCase()), pos(a, 2), a.length > 5 ? Direction.byName(a[5]) : Direction.UP, ++sequence));
            case "held" -> send(playOut, new ServerboundSetCarriedItemPacket(i(a[1])));
            case "give" -> {
                ItemStack s = new ItemStack(BuiltInRegistries.ITEM.getValue(Identifier.withDefaultNamespace(a[2])), a.length > 3 ? i(a[3]) : 1);
                send(playOut, new ServerboundSetCreativeModeSlotPacket(i(a[1]), s));
            }
            case "say" -> send(playOut, new ServerboundChatPacket(String.join(" ", Arrays.copyOfRange(a, 1, a.length)), java.time.Instant.now(), 0, null == null ? Optional.empty() : null, new LastSeenMessages.Update(0, new BitSet(20), (byte) 0)));
            case "cmd" -> send(playOut, new ServerboundChatCommandPacket(String.join(" ", Arrays.copyOfRange(a, 1, a.length))));
            case "attack" -> { send(playOut, new ServerboundAttackPacket(i(a[1]))); }
            case "interact" -> send(playOut, new ServerboundInteractPacket(i(a[1]), hand(a, 2), new Vec3(0, 0.5, 0), sneaks));
            case "respawn" -> { send(playOut, new ServerboundClientCommandPacket(ServerboundClientCommandPacket.Action.PERFORM_RESPAWN)); Thread.sleep(200); send(playOut, new ServerboundPlayerLoadedPacket()); }
            case "recipes" -> {
                StringBuilder b = new StringBuilder(recipes.size() + " known, last " + news + ", ghost " + ghost + " ");
                recipes.forEach((k, r) -> { String n = r.display().result().toString(); if (a.length > 1 && n.contains(a[1])) b.append(k).append('=').append(n.replaceAll(".*minecraft:item / minecraft:([a-z_]*).*", "$1")).append(' '); });
                ghost = "none"; return b.toString();
            }
            case "place" -> send(playOut, new ServerboundPlaceRecipePacket(container, new net.minecraft.world.item.crafting.display.RecipeDisplayId(i(a[1])), a.length > 2));
            case "suggest" -> { String line = String.join(" ", Arrays.copyOfRange(a, 1, a.length)).replace("$", ""); suggested = "none"; send(playOut, new ServerboundCommandSuggestionPacket(7, line)); Thread.sleep(250); return suggested; }
            case "check" -> { return check(String.join(" ", Arrays.copyOfRange(a, 1, a.length))); }
            case "menu" -> { return menu + " " + container; }
            case "slots" -> { StringBuilder b = new StringBuilder(); slots.forEach((k, s) -> { if (!s.isEmpty()) b.append(k).append('=').append(item(s)).append(' '); }); return b + "carried=" + item(carried); }
            case "click" -> send(playOut, new ServerboundContainerClickPacket(container, state, (short) i(a[1]), (byte) i(a[2]), net.minecraft.world.inventory.ContainerInput.valueOf(a.length > 3 ? a[3] : "PICKUP"), new it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap<>(), HashedStack.EMPTY));
            case "button" -> send(playOut, new ServerboundContainerButtonClickPacket(container, i(a[1])));
            case "sign" -> send(playOut, new ServerboundEditBookPacket(i(a[1]), List.of("page one", "page two"), Optional.of(a[2])));
            case "jump" -> { var b = new net.minecraft.network.FriendlyByteBuf(io.netty.buffer.Unpooled.buffer()); b.writeVarInt(id); b.writeVarInt(3); b.writeVarInt(i(a[1])); send(playOut, ServerboundPlayerCommandPacket.STREAM_CODEC.decode(b)); }
            case "keys" -> send(playOut, ServerboundPlayerCommandPacket.STREAM_CODEC.decode(command(5)));
            case "deal" -> send(playOut, new ServerboundSelectTradePacket(i(a[1])));
            case "choose" -> send(playOut, new ServerboundSelectBundleItemPacket(i(a[1]), i(a[2])));
            case "close" -> { send(playOut, new ServerboundContainerClosePacket(container)); container = 0; menu = "none"; }
            default -> { return "unknown command " + a[0]; }
        }
        return "ok";
    }
}
