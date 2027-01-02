package light;

import java.util.function.Predicate;
import net.minecraft.world.entity.Entity;
import org.bukkit.craftbukkit.entity.CraftEntity;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.inventory.ItemStack;

/** Methods of theirs that are done differently here. */
@SuppressWarnings({"unchecked", "rawtypes"})
public final class Patches {
    // Items that lie somewhere in the world are ours, all others are theirs already.
    private static Thing ours(ItemStack s) { if (s instanceof Thing t) return t; try { return s != null && Thing.inner.get(s) instanceof Thing t ? t : null; } catch (IllegalAccessException e) { return null; } }
    /** After this, recipes that plugins have put into Mojang's own list are meant to work. */
    @In(value = net.minecraft.world.item.crafting.RecipeManager.class, maybe = true) public static Object finalizeRecipeLoading(net.minecraft.world.item.crafting.RecipeManager m, net.minecraft.world.flag.FeatureFlagSet f) { DeepCook.look(m); return Light.NONE; }
    @In(value = CraftItemStack.class, fixed = true, maybe = true) public static Object unwrap(ItemStack s) { var t = ours(s); return t == null ? Light.NONE : Deep.item(t); }
    @In(value = CraftItemStack.class, fixed = true, maybe = true) public static Object asNMSCopy(ItemStack s) { var t = ours(s); return t == null ? Light.NONE : Deep.item(t); }
    @In(value = CraftItemStack.class, fixed = true, maybe = true) public static Object getCraftStack(ItemStack s) { var t = ours(s); return t == null ? Light.NONE : CraftItemStack.asBukkitMirror(Deep.item(t)); }

    // Who somebody is, too.
    private static com.destroystokyo.paper.profile.CraftPlayerProfile whose(com.destroystokyo.paper.profile.PlayerProfile p) { if (!(p instanceof Profiles)) return null; var q = new com.destroystokyo.paper.profile.CraftPlayerProfile(p.getId(), p.getName()); q.setProperties(p.getProperties()); return q; }
    @In(value = com.destroystokyo.paper.profile.CraftPlayerProfile.class, fixed = true, maybe = true) public static Object asResolvableProfileCopy(com.destroystokyo.paper.profile.PlayerProfile p) { var q = whose(p); return q == null ? Light.NONE : q.buildResolvableProfile(); }
    @In(value = com.destroystokyo.paper.profile.CraftPlayerProfile.class, fixed = true, maybe = true) public static Object asAuthlibCopy(com.destroystokyo.paper.profile.PlayerProfile p) { var q = whose(p); return q == null ? Light.NONE : q.buildGameProfile(); }

    // Whoever is alive in Voxspire is one of ours for plugins too.
    @In(value = Entity.class, maybe = true) public static Object getBukkitEntity(Entity e) { return e.voxspire instanceof Beings.Being b && b.self != null ? b.self : Light.NONE; }
    @In(value = Entity.class, maybe = true) public static Object getBukkitEntityRaw(Entity e) { return getBukkitEntity(e); }

    private static double health(Beings.Being b) { return b.see().get("Health") instanceof Number n ? n.doubleValue() : 0; }
    // What plugins do to them with Mojang's methods happens in Voxspire.
    private static Beings.Being alive(Entity e) { return !Deep.quiet() && e.voxspire instanceof Beings.Being b && b.draft == null && Light.called ? b : null; }
    @In(value = net.minecraft.world.entity.LivingEntity.class, maybe = true) public static Object hurtServer(net.minecraft.world.entity.LivingEntity e, net.minecraft.server.level.ServerLevel l, net.minecraft.world.damagesource.DamageSource s, float n) { if (DeepOwn.reached(e, n)) return true; var b = alive(e); if (b == null) return Light.NONE; double had = health(b); b.damage(n, new org.bukkit.craftbukkit.damage.CraftDamageSource(s)); return b.gone() || health(b) < had; }
    @In(value = Entity.class, maybe = true) public static Object setRemoved(Entity e, Entity.RemovalReason r, org.bukkit.event.entity.EntityRemoveEvent.Cause c) { var b = alive(e); if (!(e.level() instanceof DeepLevel)) return Light.NONE; if (b != null && !(b instanceof People.Someone)) { b.remove(); DeepOwn.gone(e); } if (!Deep.quiet()) Deep.set(e, "removalReason", r); return null; }
    // Plugins keep what they have found, and change it later.
    @In(value = Entity.class, maybe = true) public static Object onSyncedDataUpdated(Entity e, net.minecraft.network.syncher.EntityDataAccessor a) { touch(e); return Light.NONE; }
    @In(value = Entity.class, maybe = true) public static Object setPosRaw(Entity e, double x, double y, double z, boolean f) { touch(e); return Light.NONE; }
    @In(value = Entity.class, maybe = true) public static Object setDeltaMovement(Entity e, net.minecraft.world.phys.Vec3 v) { touch(e); return Light.NONE; }
    @In(value = net.minecraft.world.entity.LivingEntity.class, maybe = true) public static Object onEquipItem(net.minecraft.world.entity.LivingEntity e, net.minecraft.world.entity.EquipmentSlot s, net.minecraft.world.item.ItemStack a, net.minecraft.world.item.ItemStack b, boolean q) { touch(e); return Light.NONE; }
    @In(value = net.minecraft.world.entity.LivingEntity.class, maybe = true) public static Object onAttributeUpdated(net.minecraft.world.entity.LivingEntity e, net.minecraft.core.Holder a) { touch(e); return Light.NONE; }
    private static void touch(Entity e) { if (e.voxspire instanceof Beings.Being b) DeepBack.touch(b, e); }
    @In(value = Entity.class, maybe = true) public static Object startRiding(Entity e, Entity on, boolean force, boolean tell) { var b = alive(e); if (b != null && DeepOwn.waits(e, on)) return true; var v = alive(on); return b == null || v == null ? Light.NONE : (Object) v.addPassenger((org.bukkit.entity.Entity) b.self); }
    // Who sits on whom.
    private static Beings.Being sits(Entity e) { return DeepBack.busy() ? null : alive(e); }
    @In(value = Entity.class, maybe = true) public static Object getVehicle(Entity e) { var b = sits(e); if (b == null) return Light.NONE; var v = b.getVehicle(); return v == null ? null : Deep.entity(v); }
    @In(value = Entity.class, maybe = true) public static Object isPassenger(Entity e) { var b = sits(e); return b == null ? Light.NONE : (Object) b.isInsideVehicle(); }
    @In(value = Entity.class, maybe = true) public static Object getPassengers(Entity e) { var b = sits(e); return b == null ? Light.NONE : b.getPassengers().stream().map(Deep::entity).filter(java.util.Objects::nonNull).toList(); }
    @In(value = Entity.class, maybe = true) public static Object getFirstPassenger(Entity e) { var b = sits(e); if (b == null) return Light.NONE; var l = b.getPassengers(); return l.isEmpty() ? null : Deep.entity(l.getFirst()); }
    @In(value = Entity.class, maybe = true) public static Object isVehicle(Entity e) { var b = sits(e); return b == null ? Light.NONE : (Object) !b.getPassengers().isEmpty(); }
    @In(value = Entity.class, maybe = true) public static Object stopRiding(Entity e, boolean force) { var b = alive(e); if (b == null) return Light.NONE; b.leaveVehicle(); return null; }
    @In(value = Entity.class, maybe = true) public static Object teleport(Entity e, net.minecraft.world.level.portal.TeleportTransition t) { var b = alive(e); if (b == null) return Light.NONE; var v = t.position(); b.teleport(new org.bukkit.Location(((DeepLevel) t.newLevel()).w.me(), v.x, v.y, v.z, t.yRot(), t.xRot())); return e; }

    // Paper would ask plugins for more commands, tags and packs while Mojang's data is read. Ours are asked by us.
    @In(io.papermc.paper.plugin.lifecycle.event.LifecycleEventRunner.class) public static void callEvent(io.papermc.paper.plugin.lifecycle.event.LifecycleEventRunner r, io.papermc.paper.plugin.lifecycle.event.types.LifecycleEventType t, io.papermc.paper.plugin.lifecycle.event.PaperLifecycleEvent e, Predicate f) { }

    @In(io.papermc.paper.PaperServerInternalAPIBridge.class) public static io.papermc.paper.plugin.lifecycle.event.LifecycleEventManager createPluginLifecycleEventManager(io.papermc.paper.PaperServerInternalAPIBridge b, org.bukkit.plugin.java.JavaPlugin p, java.util.function.BooleanSupplier s) { return (io.papermc.paper.plugin.lifecycle.event.LifecycleEventManager) new Services.Bridge().createPluginLifecycleEventManager(p, s); }

    // Voxspire has the world, and nobody else may.
    @In(net.minecraft.world.level.storage.LevelStorageSource.LevelStorageAccess.class) public static void checkLock(net.minecraft.world.level.storage.LevelStorageSource.LevelStorageAccess a) { }
    @In(value = org.bukkit.craftbukkit.entity.CraftPlayer.class, name = "channels") public static java.util.Set channels(org.bukkit.craftbukkit.entity.CraftPlayer p) { return Light.body(p, People.Someone.class).channels; }

    // What plugins keep with somebody alive is kept by us.
    @In(value = CraftEntity.class, maybe = true) public static Object getPersistentDataContainer(CraftEntity e) { var b = Light.body(e, Beings.Being.class); return b != null && b.getPersistentDataContainer() instanceof Keep k ? new DeepKeep(k) : Light.NONE; }
    @In(value = CraftEntity.class, maybe = true) public static Object readBukkitValues(CraftEntity e, net.minecraft.world.level.storage.ValueInput v) { return Light.by(e) != null ? null : Light.NONE; }
    @In(value = CraftEntity.class, maybe = true) public static Object storeBukkitValues(CraftEntity e, net.minecraft.world.level.storage.ValueOutput v) { return Light.by(e) != null ? null : Light.NONE; }

    // There is one thread on which everything may be asked, and it is not one that Paper made.
    @In(value = org.spigotmc.AsyncCatcher.class, fixed = true) public static void catchOp(String why) { if (Thread.currentThread() != Light.main && !Light.called) throw new IllegalStateException("Asynchronous " + why + "!"); }
    @In(value = ca.spottedleaf.moonrise.common.util.TickThread.class, fixed = true) public static boolean isTickThread() { return Thread.currentThread() == Light.main; }
    @In(value = ca.spottedleaf.moonrise.common.util.TickThread.class, fixed = true) public static boolean isTickThreadFor(net.minecraft.world.entity.Entity e) { return Thread.currentThread() == Light.main; }
    @In(value = ca.spottedleaf.moonrise.common.util.TickThread.class, fixed = true) public static boolean isTickThreadFor(net.minecraft.world.level.Level l, int x, int z) { return Thread.currentThread() == Light.main; }
    @In(value = ca.spottedleaf.moonrise.common.util.TickThread.class, fixed = true) public static boolean isTickThreadFor(net.minecraft.world.level.Level l, net.minecraft.core.BlockPos p) { return Thread.currentThread() == Light.main; }
}
