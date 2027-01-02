package light;

import com.mojang.authlib.GameProfile;
import net.minecraft.network.*;
import net.minecraft.network.protocol.*;
import net.minecraft.server.level.*;
import net.minecraft.server.network.*;
import java.util.*;
import org.bukkit.Location;

/** Somebody who plays, as Mojang's classes see them. What is sent to them goes through us. */
public class DeepPlayer extends ServerPlayer {
    People.Someone p;
    private DeepPlayer(GameProfile g, DeepLevel l) { super(Deep.server, l, g, ClientInformation.createDefault()); }
    static DeepPlayer make(People.Someone p, DeepLevel l) {
        var e = new DeepPlayer(new GameProfile(p.id, p.name_), l); e.p = p; e.joining = false; e.setUUID(p.id); e.setId(p.getEntityId());
        var pipe = DeepWire.of(p.id); var line = pipe == null ? Deep.blank(Line.class) : pipe.line; line.p = p; if (pipe == null) Deep.set(line, "address", new java.net.InetSocketAddress(Us.addresses.getOrDefault(p.id, java.net.InetAddress.getLoopbackAddress()), 0));
        var c = Deep.blank(Ears.class); c.p = p; c.player = e; Deep.set(c, "connection", line); Deep.set(c, "server", Deep.server); Deep.set(c, "cserver", org.bukkit.Bukkit.getServer()); Deep.set(line, "packetListener", c); var g = (io.papermc.paper.connection.PaperPlayerGameConnection) p.getConnection(); Deep.set(g, "packetListener", c); Deep.set(g, "connection", line); Deep.set(c, "playerGameConnection", g); e.connection = c; return e;
    }
    static void fresh(DeepPlayer e, People.Someone p, DeepLevel l, Location at) {
        var t = p.see();
        if (e.level() != l) e.setServerLevel(l); e.setUUID(p.id); e.setId(p.getEntityId()); e.absSnapTo(at.getX(), at.getY(), at.getZ(), at.getYaw(), at.getPitch()); e.setYHeadRot(at.getYaw());
        var m = net.minecraft.world.level.GameType.byName(p.getGameMode().name().toLowerCase(java.util.Locale.ROOT)); Deep.set(e.gameMode, "gameModeForPlayer", m); m.updatePlayerAbilities(e.getAbilities()); var a = e.getAbilities(); a.mayfly = p.see().on("mayfly"); a.flying = p.see().on("flying");
        e.setHealth((float) num(t, "Health", 20)); e.setAbsorptionAmount((float) num(t, "absorption", 0)); e.setRemainingFireTicks(t.num("Fire", 0)); e.setAirSupply(t.num("Air", 300)); e.setOnGround(p.bit(6)); e.setInvisible(p.bit(3)); e.setGlowingTag(p.bit(4)); e.setShiftKeyDown(p.bit(0)); e.setSprinting(p.bit(1)); e.setPose(p.bit(5) ? net.minecraft.world.entity.Pose.FALL_FLYING : p.bit(2) ? net.minecraft.world.entity.Pose.SWIMMING : p.bit(0) ? net.minecraft.world.entity.Pose.CROUCHING : net.minecraft.world.entity.Pose.STANDING);
        var v = t.nums("Motion"); if (v.length == 3) e.setDeltaMovement(v[0], v[1], v[2]); e.getFoodData().setFoodLevel(t.num("food", 20)); e.getFoodData().setSaturation((float) num(t, "saturation", 0)); e.getFoodData().exhaustionLevel = (float) num(t, "exhaustion", 0); e.experienceLevel = t.num("level", 0); e.experienceProgress = (float) num(t, "exp", 0); e.totalExperience = t.num("total", 0); e.getInventory().setSelectedSlot(t.num("slot", 0));
        living(e, t);
        items(t.list("bag"), e.getInventory(), e.bag); items(t.list("box"), e.getEnderChestInventory(), e.box); DeepMenus.fresh(e, p);
    }
    /** Effects and attributes of anybody. */
    static void living(net.minecraft.world.entity.LivingEntity e, Tag t) {
        e.getActiveEffectsMap().clear(); for (var o : t.list("effects")) if (o instanceof Tag x) net.minecraft.core.registries.BuiltInRegistries.MOB_EFFECT.get(net.minecraft.resources.Identifier.parse(x.str("id"))).ifPresent(k -> e.getActiveEffectsMap().put(k, new net.minecraft.world.effect.MobEffectInstance(k, x.num("duration", 0), x.num("amplifier", 0), x.on("ambient"), x.on("show_particles"))));
        t.open("attrs").forEach((k, n) -> { var h = net.minecraft.core.registries.BuiltInRegistries.ATTRIBUTE.get(net.minecraft.resources.Identifier.withDefaultNamespace(k)); var i = h.isEmpty() ? null : e.getAttribute(h.get()); var d = t.open("attrs").nums(k); if (i != null && d.length > 0 && i.getBaseValue() != d[0]) i.setBaseValue(d[0]); });
    }
    private static double num(Tag t, String k, double or) { return t.get(k) instanceof Number n ? n.doubleValue() : or; }
    /** What was in each slot, as Voxspire has it and as Mojang does. Most of it stays the same. */
    private record Had(Tag t, net.minecraft.world.item.ItemStack s) { } private final Had[] bag = new Had[43], box = new Had[27];
    private static void items(List<?> l, net.minecraft.world.Container c, Had[] had) {
        var now = new Tag[had.length]; for (var o : l) if (o instanceof Tag x) { int i = x.num("Slot", 0) & 255; if (i < now.length) now[i] = x; }
        for (int i = 0; i < now.length; i++) { var s = c.getItem(i); var h = had[i]; if (now[i] == null ? s.isEmpty() : h != null && now[i].equals(h.t) && net.minecraft.world.item.ItemStack.matches(s, h.s)) continue; var n = now[i] == null ? net.minecraft.world.item.ItemStack.EMPTY : Deep.item(Thing.read(now[i])); had[i] = now[i] == null ? null : new Had(now[i], n.copy()); c.setItem(i, n); }
    }
    // Paper would ask the Bukkit side of a player for these, which asks here again.
    private float health = 20; @Override public float getHealth() { return health; } @Override public void setHealth(float h) { health = Math.clamp(h, 0, getMaxHealth()); } @Override public void setHealth(float h, boolean full) { setHealth(h); }
    @Override public void awardStat(net.minecraft.stats.Stat<?> s, int n) { }
    private static int counter; @Override public int nextContainerCounter() { int n = DeepMenus.FROM + counter++ % (DeepMenus.TO - DeepMenus.FROM); Deep.set(this, "containerCounter", n); return n; }
    @Override public void initMenu(net.minecraft.world.inventory.AbstractContainerMenu m) { super.initMenu(m); DeepMenus.look(this); }
    @Override public void closeContainer(org.bukkit.event.inventory.InventoryCloseEvent.Reason r) { if (DeepMenus.theirs(this)) super.closeContainer(r); else p.closeInventory(); }
    private boolean go(net.minecraft.world.entity.PositionMoveRotation to, java.util.Set<net.minecraft.world.entity.Relative> r, ServerLevel l, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause c) {
        var a = net.minecraft.world.entity.PositionMoveRotation.calculateAbsolute(net.minecraft.world.entity.PositionMoveRotation.of(this), to, r); var v = a.position(); return p.teleport(new Location(((DeepLevel) l).w.me(), v.x, v.y, v.z, a.yRot(), a.xRot()), c == null ? org.bukkit.event.player.PlayerTeleportEvent.TeleportCause.PLUGIN : c);
    }
    @Override public ServerPlayer teleport(net.minecraft.world.level.portal.TeleportTransition t) { go(net.minecraft.world.entity.PositionMoveRotation.of(t), t.relatives(), t.newLevel(), t.cause()); return this; }
    @Override public boolean teleportTo(ServerLevel l, double x, double y, double z, java.util.Set<net.minecraft.world.entity.Relative> r, float yaw, float pitch, boolean camera, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause c) { return go(new net.minecraft.world.entity.PositionMoveRotation(new net.minecraft.world.phys.Vec3(x, y, z), net.minecraft.world.phys.Vec3.ZERO, yaw, pitch), r, l, c); }
    @Override public boolean hurtServer(ServerLevel l, net.minecraft.world.damagesource.DamageSource s, float n) { float had = getHealth(); p.damage(n, new org.bukkit.craftbukkit.damage.CraftDamageSource(s)); return p.getHealth() < had; }
    @Override public boolean isImmobile() { return isDeadOrDying(); }
    @Override public boolean startRiding(net.minecraft.world.entity.Entity on, boolean force, boolean tell) { return DeepOwn.waits(this, on) || on.voxspire instanceof Beings.Being b && b.addPassenger((org.bukkit.entity.Entity) p.self); } @Override public void stopRiding(boolean f) { if (p != null) p.leaveVehicle(); }
    @Override public boolean equals(Object o) { return o == this; } @Override public int hashCode() { return getId(); }

    static class Ears extends ServerGamePacketListenerImpl {
        People.Someone p; private Ears() { super(null, null, null, null); }
        @Override public boolean teleport(net.minecraft.world.entity.PositionMoveRotation to, java.util.Set<net.minecraft.world.entity.Relative> r, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause c) { return ((DeepPlayer) player).go(to, r, player.level(), c); } @Override public void internalTeleport(net.minecraft.world.entity.PositionMoveRotation to, java.util.Set<net.minecraft.world.entity.Relative> r) { teleport(to, r, null); }
        @Override public void disconnect(net.minecraft.network.chat.Component c, org.bukkit.event.player.PlayerKickEvent.Cause w) { p.kick(io.papermc.paper.adventure.PaperAdventure.asAdventure(c), w); }
        @Override public void send(Packet<?> k) { Deep.send(p, k); } @Override public void send(Packet<?> k, io.netty.channel.ChannelFutureListener l) { Deep.send(p, k); } @Override public boolean isDisconnected() { return !p.isOnline(); } @Override public boolean isAcceptingMessages() { return p.isOnline(); } @Override public int latency() { return p.getPing(); }
    }
    static class Line extends net.minecraft.network.Connection {
        private void give(Packet<?> k) { if (p != null) Deep.send(p, k); else if (channel instanceof DeepWire.Pipe w) w.give(k); }
        /** Again what the class above has, for plugins that search the class of this for a field of such a type. */
        public io.netty.channel.Channel channel; public java.net.SocketAddress address;
        People.Someone p; private Line() { super(PacketFlow.SERVERBOUND); }
        @Override public void channelRead(io.netty.channel.ChannelHandlerContext c, Object o) { ((DeepWire.Pipe) c.channel()).in(o); } @Override public void channelActive(io.netty.channel.ChannelHandlerContext c) { c.fireChannelActive(); } @Override public void channelInactive(io.netty.channel.ChannelHandlerContext c) { c.fireChannelInactive(); }
        @Override public void exceptionCaught(io.netty.channel.ChannelHandlerContext c, Throwable t) { Light.log.log(java.util.logging.Level.WARNING, "a plugin cannot do something with a connection", t); }
        @Override public void send(Packet<?> k) { give(k); } @Override public void send(Packet<?> k, io.netty.channel.ChannelFutureListener l) { give(k); } @Override public void send(Packet<?> k, io.netty.channel.ChannelFutureListener l, boolean f) { give(k); } @Override public void flushChannel() { } @Override public boolean isConnected() { return p == null || p.isOnline(); } @Override public java.net.SocketAddress getRemoteAddress() { return address; } @Override public PacketFlow getReceiving() { return PacketFlow.SERVERBOUND; }
    }
}
