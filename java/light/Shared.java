package light;

import java.nio.file.Path;
import java.util.List;

/** What our classes in Paper's packages need of ours. */
public final class Shared {
    private Shared() { }
    public static Object crafted(Object o) { return o instanceof Thing t && Light.deep != null ? Light.deep.crafted(t) : o; }
    /** What was called this before. */
    public static String now(String name, String of) { return Old.now(of, name); }
    public static List<Path> library(java.util.Collection<String> what, List<String> from) { return Maven.get(what, from); }
    public static void channel(Object who, String c, boolean on) { var s = Light.body(who, People.Someone.class); if (on) s.channels.add(c); else s.channels.remove(c); }
    public static Object stack(org.bukkit.command.CommandSender s) { return Plugins.Stack.of(s); }
}
