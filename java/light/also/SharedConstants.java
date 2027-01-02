package net.minecraft;

/** Only which version this is, as many plugins look for that here. */
public final class SharedConstants {
    public record Now(String name, String id) { public String getName() { return name; } public String getId() { return id; } }
    public static Now getCurrentVersion() { var v = org.bukkit.Bukkit.getMinecraftVersion(); return new Now(v, v); }
}
