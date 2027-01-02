package light;

import com.mojang.brigadier.CommandDispatcher;
import com.mojang.brigadier.tree.CommandNode;
import io.papermc.paper.command.brigadier.*;
import java.util.Collection;

/** The commands of plugins, in the form in which some ask Paper for Mojang's own list. Both are one list here. */
final class DeepRoot extends ApiMirrorRootNode {
    private final CommandDispatcher<CommandSourceStack> all; DeepRoot(CommandDispatcher<CommandSourceStack> all) { this.all = all; }
    @SuppressWarnings({"unchecked", "rawtypes"}) @Override public CommandDispatcher<net.minecraft.commands.CommandSourceStack> getDispatcher() { return (CommandDispatcher) all; }
    @Override public void addChild(CommandNode<CommandSourceStack> n) { all.getRoot().addChild(n); }
    @Override public Collection<CommandNode<CommandSourceStack>> getChildren() { return all.getRoot().getChildren(); }
    @Override public CommandNode<CommandSourceStack> getChild(String n) { return all.getRoot().getChild(n); }
    @Override public void removeCommand(String n) { all.getRoot().removeCommand(n); }
}
