package light;

import io.papermc.paper.datapack.*;
import java.io.File;
import java.util.*;
import net.kyori.adventure.text.Component;

/** Data packs: those the server has read, and those that were put there since. */
final class Packs extends Light.Body {
    private static final Set<String> told = new HashSet<>();
    final String name; final boolean on; Packs(String n, boolean on) { name = n; this.on = on; }
    static Map<String, Datapack> all() {
        var l = new LinkedHashMap<String, Datapack>(); for (var x : Tables.server.list("packs")) l.put(x.toString(), make(x.toString(), true));
        var w = Worlds.all.values().iterator(); var d = w.hasNext() ? new File(w.next().getWorldFolder(), "datapacks").listFiles() : null;
        if (d != null) for (var f : d) if (!l.containsKey("file/" + f.getName()) && (f.getName().endsWith(".zip") || new File(f, "pack.mcmeta").exists())) {
            l.put("file/" + f.getName(), make("file/" + f.getName(), false)); if (told.add(f.getName())) Light.log.info("the data pack " + f.getName() + " is new. It counts from the next start on");
        }
        return l;
    }
    private static Datapack make(String n, boolean on) { return Light.as(Datapack.class, new Packs(n, on)); }
    @Override Object same() { return name; }
    public String getName() { return name; } public Component getTitle() { return Component.text(name); } public Component getDescription() { return Component.empty(); } public Component computeDisplayName() { return Component.text("[" + name + "]"); }
    public boolean isRequired() { return false; } public boolean isEnabled() { return on; } public void setEnabled(boolean b) { } public Datapack.Compatibility getCompatibility() { return Datapack.Compatibility.COMPATIBLE; } public Set getRequiredFeatures() { return Set.of(); }
    public DatapackSource getSource() { return name.startsWith("file/") ? DatapackSource.WORLD : DatapackSource.PLUGIN; }
}
