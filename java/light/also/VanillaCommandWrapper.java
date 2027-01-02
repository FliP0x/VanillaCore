package org.bukkit.craftbukkit.command;

/** Commands of the game itself. None of them are known to plugins, but some ask whether one is. */
public abstract class VanillaCommandWrapper extends org.bukkit.command.Command { protected VanillaCommandWrapper(String n) { super(n); } public static Object getListener(org.bukkit.command.CommandSender s) { return light.Shared.stack(s); } }
