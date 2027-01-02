package light;

import net.minecraft.commands.*;
import net.minecraft.network.chat.Component;
import net.minecraft.server.permissions.*;
import net.minecraft.world.phys.*;
import org.bukkit.Location;
import org.bukkit.command.CommandSender;
import org.bukkit.entity.Entity;

/** Who does a command, for plugins that take it for what Mojang's own commands get. */
public class DeepSource extends CommandSourceStack implements Light.Real {
    private Object by; private Plugins.Stack s;
    private DeepSource() { super(null, null, null, null, null, Component.empty(), null); }
    @Override public Object light() { return by; }
    @Override public void light(Object b) {
        by = b; s = (Plugins.Stack) ((Light.By) b).b(); var at = s.getLocation(); var e = s.getExecutor() == null ? null : Deep.entity(s.getExecutor()); var level = Deep.level(at.getWorld()); var who = s.getSender();
        var name = Component.literal(who.getName()); var rights = who.isOp() ? LevelBasedPermissionSet.OWNER : LevelBasedPermissionSet.ALL;
        var made = e != null ? new CommandSourceStack(from(who), new Vec3(at.getX(), at.getY(), at.getZ()), new Vec2(at.getPitch(), at.getYaw()), level, rights, Deep.server, e) : new CommandSourceStack(from(who), new Vec3(at.getX(), at.getY(), at.getZ()), new Vec2(at.getPitch(), at.getYaw()), level, rights, name, Deep.server);
        for (var f : CommandSourceStack.class.getDeclaredFields()) if (!java.lang.reflect.Modifier.isStatic(f.getModifiers())) try { f.setAccessible(true); f.set(this, f.get(made)); } catch (ReflectiveOperationException x) { throw new IllegalStateException(x); }
    }
    static CommandSource from(CommandSender who) {
        return new CommandSource() {
            @Override public void sendSystemMessage(Component c) { who.sendMessage(io.papermc.paper.adventure.PaperAdventure.asAdventure(c)); } @Override public boolean acceptsSuccess() { return true; } @Override public boolean acceptsFailure() { return true; } @Override public boolean shouldInformAdmins() { return false; } @Override public CommandSender getBukkitSender(CommandSourceStack s) { return who; }
        };
    }
    @Override public Location getLocation() { return s.getLocation(); } @Override public CommandSender getSender() { return s.getSender(); } @Override public CommandSender getBukkitSender() { return s.getSender(); } @Override public Entity getExecutor() { return s.getExecutor(); } @Override public Entity getBukkitEntity() { return s.getExecutor(); }
    @Override public CommandSourceStack withLocation(Location l) { return (CommandSourceStack) s.withLocation(l); } @Override public io.papermc.paper.command.brigadier.CommandSourceStack withExecutor(Entity e) { return (io.papermc.paper.command.brigadier.CommandSourceStack) s.withExecutor(e); }
}
