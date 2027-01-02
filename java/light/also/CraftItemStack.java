package org.bukkit.craftbukkit.inventory;

import org.bukkit.inventory.ItemStack;

/** Items here have no second form inside the server, so each is its own. */
public final class CraftItemStack {
    private CraftItemStack() { }
    public static Object asNMSCopy(ItemStack s) { return s == null ? null : s.clone(); }
    public static ItemStack asCraftCopy(ItemStack s) { return s == null ? null : s.clone(); }
    public static ItemStack asBukkitCopy(Object s) { return s == null ? null : ((ItemStack) s).clone(); }
    public static ItemStack asCraftMirror(Object s) { return (ItemStack) s; }
}
