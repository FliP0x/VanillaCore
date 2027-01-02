package light;

import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.inventory.*;
import net.minecraft.world.item.ItemStack;
import org.bukkit.event.inventory.InventoryCloseEvent;
import org.bukkit.inventory.*;

/** Menus that plugins make with Mojang's classes. They live here, and what the player does in them comes here instead of to Voxspire. */
final class DeepMenus {
    /** Voxspire counts its menus up to 100. */
    static final int FROM = 101, TO = 200;
    private static final Set<UUID> open = ConcurrentHashMap.newKeySet(); private static Tasks.Task ticks;
    static boolean has(UUID u) { return open.contains(u); } static boolean has(People.Someone p) { return open.contains(p.id); }
    /** One that is ours only looks like Mojang's. */
    static final class Shown extends AbstractContainerMenu {
        final Bags.View v; Shown(int id, net.minecraft.world.inventory.MenuType<?> t, Bags.View v, DeepPlayer e) {
            super(t, id); this.v = v; var top = DeepBack.container(v.top); for (int i = 0; i < top.getContainerSize(); i++) addSlot(new Slot(top, i, 0, 0, Slot.Section.CONTAINER)); var i = e.getInventory(); for (int k = 9; k < 36; k++) addSlot(new Slot(i, k, 0, 0, Slot.Section.INVENTORY)); for (int k = 0; k < 9; k++) addSlot(new Slot(i, k, 0, 0, Slot.Section.HOTBAR));
        }
        public InventoryView getBukkitView() { return v.show(); } public ItemStack quickMoveStack(Player p, int i) { return ItemStack.EMPTY; } public boolean stillValid(Player p) { return true; }
    }
    /** What somebody has open in Voxspire. */
    static void fresh(DeepPlayer e, People.Someone p) {
        if (theirs(e)) return; int id = p.see().num("window", 0); if (id == 0) { e.containerMenu = e.inventoryMenu; return; } if (e.containerMenu instanceof Shown s && s.containerId == id) return;
        var n = p.see().str("kind_of_menu"); var t = n == null ? null : BuiltInRegistries.MENU.getValue(net.minecraft.resources.Identifier.parse(n)); e.containerMenu = new Shown(id, t, Bags.view(p), e);
    }
    static boolean theirs(DeepPlayer e) { return e.containerMenu != null && e.containerMenu != e.inventoryMenu && !(e.containerMenu instanceof Shown); }
    /** A plugin may open one by just setting it. */
    static void look(DeepPlayer e) {
        if (!theirs(e)) { open.remove(e.p.id); return; } if (!open.add(e.p.id)) return; var w = DeepWire.of(e.p.id); if (w != null) w.tap();
        if (ticks == null || ticks.over) ticks = Tasks.own(DeepMenus::tick);
    }
    private static void tick() {
        for (var u : open) { var s = People.all.get(u); if (!People.here.contains(u) || !(Deep.entity(s) instanceof DeepPlayer e) || !theirs(e)) { open.remove(u); continue; } e.containerMenu.broadcastChanges(); if (!e.containerMenu.stillValid(e)) e.closeContainer(InventoryCloseEvent.Reason.CANT_USE); }
        if (open.isEmpty()) ticks.cancel();
    }
    static InventoryView view(People.Someone p) { return has(p) && Deep.entity(p) instanceof DeepPlayer e && theirs(e) ? e.containerMenu.getBukkitView() : null; }
    static boolean close(People.Someone p, InventoryCloseEvent.Reason r) { if (!has(p) || !(Deep.entity(p) instanceof DeepPlayer e) || !theirs(e)) return false; e.closeContainer(r); look(e); return true; }
    /** Whoever leaves gets back what they hold. */
    static void left(People.Someone p) { if (has(p) && Deep.entity(p) instanceof DeepPlayer e && theirs(e)) { e.doCloseContainer(); look(e); } }

    /** Whether something a player does is about one of these. */
    static boolean took(DeepWire.Pipe w, Packet<?> k) {
        if (w.id == null || !open.contains(w.id)) return false;
        boolean ours = switch (k) {
            case ServerboundContainerClickPacket c -> c.containerId() >= FROM; case ServerboundContainerClosePacket c -> c.getContainerId() >= FROM; case ServerboundContainerButtonClickPacket c -> c.containerId() >= FROM; case ServerboundContainerSlotStateChangedPacket c -> c.containerId() >= FROM; case ServerboundPlaceRecipePacket c -> c.containerId() >= FROM;
            case ServerboundRenameItemPacket c -> true; case ServerboundSelectTradePacket c -> true; case ServerboundSetBeaconPacket c -> true; default -> false;
        };
        if (!ours) return false; var p = People.all.get(w.id);
        Tasks.soon(() -> { if (People.here.contains(p.id) && Deep.entity(p) instanceof DeepPlayer e) { ((Packet) k).handle(e.connection); look(e); } }); return true;
    }
}
