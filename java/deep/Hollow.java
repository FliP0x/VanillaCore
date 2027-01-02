package light;

import java.lang.invoke.*;
import java.lang.reflect.Method;

/** Where the classes made ready by `Make` come to. */
public final class Hollow {
    private static final MethodHandle CALL, MAYBE;
    static { try { var l = MethodHandles.lookup(); CALL = l.findStatic(Hollow.class, "call", MethodType.methodType(Object.class, Method.class, MethodHandle.class, Class.class, Object[].class)); MAYBE = l.findStatic(Hollow.class, "first", MethodType.methodType(Object.class, MethodHandle.class, MethodHandle.class, Object[].class)); } catch (ReflectiveOperationException e) { throw new ExceptionInInitializerError(e); } }

    /** A method of Paper's interface on something that may be ours. */
    public static CallSite link(MethodHandles.Lookup l, String n, MethodType t, String iface) throws ReflectiveOperationException {
        var me = t.parameterType(0); var rest = t.dropParameterTypes(0, 1); var m = Class.forName(iface, false, me.getClassLoader()).getDeclaredMethod(n, rest.parameterArray()); m.setAccessible(m.getDeclaringClass() != Object.class);
        var theirs = l.findSpecial(me, n + "$paper", rest, me).asSpreader(Object[].class, t.parameterCount()).asType(MethodType.methodType(Object.class, Object[].class));
        return new ConstantCallSite(MethodHandles.insertArguments(CALL, 0, m, theirs, t.returnType()).asCollector(Object[].class, t.parameterCount()).asType(t));
    }
    static Object call(Method m, MethodHandle theirs, Class<?> back, Object[] a) throws Throwable {
        var by = Light.by(a[0]);
        if (by != null) { var r = by.alone(a[0], m, a.length == 1 ? NOTHING : java.util.Arrays.copyOfRange(a, 1, a.length)); if (r != Light.NONE) return Light.fit(r, back); }
        return theirs.invokeExact(a);
    }
    private static final Object[] NOTHING = {};

    /** Whether Mojang's part of a tick is not for this one. */
    public static boolean rests(Object o) { return DeepOwn.rests(o); }

    /** Another method of theirs, that ours in `Patches` may do instead. */
    public static CallSite maybe(MethodHandles.Lookup l, String n, MethodType t, String ours) throws ReflectiveOperationException {
        MethodHandle theirs; var c = l.lookupClass();
        try { theirs = l.findStatic(c, n + "$paper", t); } catch (NoSuchMethodException | IllegalAccessException e) { theirs = l.findSpecial(c, n + "$paper", t.dropParameterTypes(0, 1), c); }
        MethodHandle mine = null; for (var m : Patches.class.getDeclaredMethods()) if (m.getName().equals(ours) && m.getParameterCount() == t.parameterCount()) mine = MethodHandles.lookup().unreflect(m);
        int k = t.parameterCount(); var all = MethodType.methodType(Object.class, Object[].class);
        return new ConstantCallSite(MethodHandles.insertArguments(MAYBE, 0, mine.asSpreader(Object[].class, k).asType(all), theirs.asSpreader(Object[].class, k).asType(all)).asCollector(Object[].class, k).asType(t));
    }
    static Object first(MethodHandle ours, MethodHandle theirs, Object[] a) throws Throwable { Object r = ours.invokeExact(a); return r != Light.NONE ? r : theirs.invokeExact(a); }

    // What their objects look up in themselves.
    public static Object entity(Object o, Object had) { return Light.by(o) instanceof Light.By b && b.b() instanceof Beings.Being x ? Deep.entity(x) : had; }
    public static Object world(Object o, Object had) { return Light.by(o) instanceof Light.By b && b.b() instanceof Worlds w ? Deep.level(w) : had; }
    public static Object container(Object o, Object had) { return had == null && Light.by(o) instanceof Light.By b && b.b() instanceof Bags.Bag x ? DeepBack.container(x) : had; }
    public static Object server(Object o, Object had) { return Deep.server; }
    public static Object chunkWorld(Object o, Object had) { return o instanceof org.bukkit.Chunk c && Light.by(o) != null ? Deep.level(c.getWorld()) : had; }
    public static Object blockWorld(Object o, Object had) { return o instanceof org.bukkit.block.Block b && Light.by(o) != null ? Deep.level(b.getWorld()) : had; }
    public static Object blockPlace(Object o, Object had) { return o instanceof org.bukkit.block.Block b && Light.by(o) != null ? new net.minecraft.core.BlockPos(b.getX(), b.getY(), b.getZ()) : had; }
}
