package org.bukkit.craftbukkit.entity;

import org.bukkit.permissions.PermissibleBase;

/** Plugins for permissions put their own judge in here, as they do in Paper. */
public abstract class CraftHumanEntity {
    protected PermissibleBase perm;
    /** Some plugins say this way that somebody's client hears them. */
    public void addChannel(String c) { light.Shared.channel(this, c, true); }
    public void removeChannel(String c) { light.Shared.channel(this, c, false); }
}
