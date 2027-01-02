package light;

import java.util.*;
import net.minecraft.core.registries.Registries;
import net.minecraft.server.level.*;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.entity.*;

/**
 * Creatures whose class is one of a plugin: seats, boxes to hit, bodies that follow. Voxspire has them like any other, moves them and shows
 * them. What their class does otherwise than Mojang's is asked here.
 */
final class DeepOwn {
    private static final int TICK = 1, HURT = 2, TOUCH = 4, STRIKE = 8;
    private static final ClassValue<Integer> does = new ClassValue<>() {
        @Override protected Integer computeValue(Class<?> c) {
            if (theirs(c)) return -1; int n = 0;
            for (; !theirs(c); c = c.getSuperclass()) for (var m : c.getDeclaredMethods()) if (!m.isBridge()) n |= switch (m.getName() + m.getParameterCount()) { case "tick0" -> TICK; case "hurtServer3" -> HURT; case "interact3" -> TOUCH; case "skipAttackInteraction1" -> STRIKE; default -> 0; };
            return n;
        }
        private static boolean theirs(Class<?> c) { return c == Object.class || c.getName().startsWith("net.minecraft.") || c.getName().startsWith("light."); }
    };
    /** Whether its class comes from a plugin. */
    static boolean own(Entity e) { return e != null && does.get(e.getClass()) >= 0; }

    private static final Map<Entity, Beings.Being> here = new IdentityHashMap<>(); private static final Map<Entity, Integer> wrong = new IdentityHashMap<>(); private static final Map<Entity, List<Entity>> waiting = new IdentityHashMap<>(); private static int cares; private static Tasks.Task clock;
    private static void count() { cares = 0; for (var e : here.keySet()) cares |= does.get(e.getClass()); if (here.isEmpty() && clock != null) { clock.cancel(); clock = null; } else if (!here.isEmpty() && clock == null) clock = Tasks.own(DeepOwn::tick); }
    static boolean cares(String what) { return (cares & switch (what) { case "hurt" -> HURT; case "touch" -> TOUCH; default -> STRIKE; }) != 0; }

    /** Somebody gets on what is not in the world yet. That happens as soon as it is. */
    static boolean waits(Entity rider, Entity on) { if (on == null || on.voxspire != null || on.isRemoved()) return false; if (waiting.size() > 200) waiting.clear(); var l = waiting.computeIfAbsent(on, k -> new ArrayList<>()); if (!l.contains(rider)) l.add(rider); return true; }
    private static void mount(Entity rider, Entity on) { if (rider != null && on != null && rider.voxspire instanceof Beings.Being r && on.voxspire instanceof Beings.Being o && r.getVehicle() != o.self) o.addPassenger((org.bukkit.entity.Entity) r.self); }
    /** It has come into the world. */
    static void came(Entity e, Beings.Being b) {
        e.valid = true; if (!e.persist || !e.shouldBeSaved()) b.setPersistent(false);
        if (own(e)) { here.put(e, b); count(); }
        List<Entity> on = Deep.get(e, "passengers"); for (var x : List.copyOf(on)) mount(x, e); mount(e, Deep.get(e, "vehicle")); var l = waiting.remove(e); if (l != null) for (var x : l) mount(x, e);
    }
    static void gone(Entity e) { e.valid = false; waiting.remove(e); if (here.remove(e) != null) { wrong.remove(e); count(); } }
    /** Only what changes all the time. The rest is the plugin's. */
    static void fresh(Entity e, Tag t, org.bukkit.Location at) { e.setOldPosAndRot(); e.setPos(at.getX(), at.getY(), at.getZ()); e.setYRot(at.getYaw()); e.setXRot(at.getPitch()); if (e instanceof LivingEntity l && t.get("Health") instanceof Number n) l.setHealth(n.floatValue()); }

    private static void tick() {
        for (var x : List.copyOf(here.entrySet())) {
            var e = x.getKey(); var b = x.getValue(); if (b.gone() || e.isRemoved()) { gone(e); continue; } Deep.entity(b); if ((does.get(e.getClass()) & TICK) == 0) continue;
            e.tickCount++; try { e.tick(); } catch (Throwable t) { if (wrong.merge(e, 1, Integer::sum) == 1) Light.trouble(null, t); if (wrong.get(e) >= 5) { here.remove(e); count(); } }
        }
    }
    /** What Mojang's classes do in each tick is done by Voxspire. */
    static boolean rests(Object o) { return o instanceof Entity e && e.voxspire != null && own(e); }

    private static Entity asked; private static float let;
    /** Whether Mojang's part of being hurt has been reached, which is ours. */
    static boolean reached(Entity e, float n) { if (asked != e) return false; let = n; return true; }
    /** How much of it remains, or less than nothing if it is not hurt at all. */
    static double hurt(org.bukkit.entity.Entity t, org.bukkit.damage.DamageSource s, double n) {
        var e = Deep.entity(t); if (!own(e) || (does.get(e.getClass()) & HURT) == 0) return n; var l = (ServerLevel) e.level(); var key = net.minecraft.resources.Identifier.parse(s.getDamageType().getKey().toString());
        var type = l.registryAccess().lookupOrThrow(Registries.DAMAGE_TYPE).get(key); if (type.isEmpty()) return n;
        var was = asked; asked = e; let = -1; try { e.hurtServer(l, new DamageSource(type.get(), s.getDirectEntity() == null ? null : Deep.entity(s.getDirectEntity()), s.getCausingEntity() == null ? null : Deep.entity(s.getCausingEntity())), (float) n); return let; } finally { asked = was; }
    }
    /** Whether a click has done something already. */
    static boolean touched(org.bukkit.entity.Player p, org.bukkit.entity.Entity t, boolean off) {
        var e = Deep.entity(t); if (!own(e) || (does.get(e.getClass()) & TOUCH) == 0) return false;
        return e.interact((ServerPlayer) Deep.entity(p), off ? InteractionHand.OFF_HAND : InteractionHand.MAIN_HAND, new net.minecraft.world.phys.Vec3(0, e.getBbHeight() / 2, 0)).consumesAction();
    }
    static boolean spared(org.bukkit.entity.Player p, org.bukkit.entity.Entity t) { var e = Deep.entity(t); return own(e) && (does.get(e.getClass()) & STRIKE) != 0 && e.skipAttackInteraction(Deep.entity(p)); }
}
