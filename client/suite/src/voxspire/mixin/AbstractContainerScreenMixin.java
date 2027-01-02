package voxspire.mixin;

import java.util.function.Predicate;
import net.fabricmc.fabric.api.client.networking.v1.ClientPlayNetworking;
import net.minecraft.ChatFormatting;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.components.Tooltip;
import net.minecraft.client.gui.components.inventory.SlotWidget;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.inventory.AbstractContainerScreen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonEvent;
import net.minecraft.network.chat.Component;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.inventory.AbstractContainerMenu;
import net.minecraft.world.inventory.ChestMenu;
import net.minecraft.world.inventory.CraftingMenu;
import net.minecraft.world.inventory.InventoryMenu;
import net.minecraft.world.inventory.ShulkerBoxMenu;
import net.minecraft.world.inventory.Slot;
import net.minecraft.world.item.ItemStack;
import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;
import voxspire.Land;
import voxspire.RecipeScreen;
import voxspire.Suite;
import voxspire.sort.Sorting.Sort;
import voxspire.sort.Sorting.Stow;

/** Puts a small button above the right end of the inventory and of a chest. */
@Mixin(AbstractContainerScreen.class)
abstract class AbstractContainerScreenMixin extends Screen {
    @Shadow
    protected int leftPos;
    @Shadow
    protected int topPos;
    @Shadow @Final
    protected int imageWidth;
    @Shadow
    protected AbstractContainerMenu menu;
    @Unique
    private Button voxspire$bag, voxspire$chest, voxspire$shop, voxspire$keep, voxspire$recipes;
    @Unique
    private Slot voxspire$bagEnd, voxspire$chestEnd;

    @Shadow
    protected abstract SlotWidget getHoveredSlot();
    /** The slot under the mouse, or else the one chosen with the keyboard. */
    @Shadow
    private SlotWidget getSlotWidgetToMove() { throw new AssertionError(); }

    private AbstractContainerScreenMixin(Component title) {
        super(title);
    }

    @Inject(method = "init", at = @At("TAIL"))
    private void voxspire$buttons(CallbackInfo ci) {
        voxspire$bag = voxspire$chest = voxspire$shop = voxspire$keep = voxspire$recipes = null;
        if ((menu instanceof InventoryMenu || menu instanceof CraftingMenu) && Suite.settings.recipes()) {
            voxspire$recipes = addRenderableWidget(Button.builder(Component.literal("Recipes"), b -> RecipeScreen.open(this, ItemStack.EMPTY, false)).bounds(0, 0, 46, 13)
                    .tooltip(Tooltip.create(Component.literal("All recipes, and crafting with what is in your chests"))).build());
        }
        // Windows for trading are made of chests as well.
        if (title.getString().startsWith("Trade with ") || title.getString().equals("What this chest sells")) return;
        boolean chest = menu instanceof ChestMenu || menu instanceof ShulkerBoxMenu;
        if (menu instanceof CraftingMenu) voxspire$place();
        // The creative screen has a menu of its own, which the server knows nothing about.
        if (!chest && !(menu instanceof InventoryMenu)) return;
        voxspire$bagEnd = voxspire$end(s -> s.container instanceof Inventory && s.getContainerSlot() >= 9 && s.getContainerSlot() < 36);
        voxspire$bag = voxspire$button("Sort inventory", voxspire$bagEnd);
        if (chest) {
            voxspire$chestEnd = voxspire$end(s -> !(s.container instanceof Inventory));
            voxspire$chest = voxspire$button("Sort chest" + (Suite.settings.stowing ? "\nMiddle-click anywhere: put away what is already in the chest" : ""), voxspire$chestEnd);
        }
        if (menu instanceof ChestMenu) {
            String what = "Sell things out of this chest. It has to stand on claimed land";
            Land.keep(false);
            voxspire$keep = addRenderableWidget(Button.builder(Component.literal("Craft"), b -> Land.keep(true)).bounds(0, 0, 32, 11)
                    .tooltip(Tooltip.create(Component.literal("Whether crafting may take things out of this chest from a distance"))).build());
            voxspire$shop = addRenderableWidget(Button.builder(Component.literal("Sell"), b -> minecraft.player.connection.sendCommand("shop"))
                    .bounds(0, 0, 28, 11).tooltip(Tooltip.create(Component.literal(what))).build());
        }
        voxspire$place();
    }

    /** A middle click puts things away. In Creative it still copies the item under the mouse. */
    @Inject(method = "mouseClicked", at = @At("HEAD"), cancellable = true)
    private void voxspire$stow(MouseButtonEvent event, boolean doubleClick, CallbackInfoReturnable<Boolean> ci) {
        if (!Suite.settings.stowing || event.button() != 2 || voxspire$chest == null || !menu.getCarried().isEmpty() || !ClientPlayNetworking.canSend(Stow.TYPE)) return;
        SlotWidget w = getHoveredSlot();
        Slot under = w == null ? null : w.slot();
        if (minecraft.player.hasInfiniteMaterials() && under != null && under.hasItem()) return;
        ClientPlayNetworking.send(new Stow(menu.containerId));
        ci.setReturnValue(true);
    }

    /** The recipes of the item under the mouse. */
    @Inject(method = "keyPressed", at = @At("HEAD"), cancellable = true)
    private void voxspire$look(KeyEvent event, CallbackInfoReturnable<Boolean> ci) {
        if (!Suite.recipeKey(event) || getFocused() instanceof EditBox) return;
        SlotWidget w = getSlotWidgetToMove();
        ItemStack about = w == null ? ItemStack.EMPTY : w.slot().getItem();
        RecipeScreen.open(this, about, event.hasShiftDown());
        ci.setReturnValue(true);
    }

    /** The recipe book moves the screen, and the server can switch sorting off at any time. */
    @Inject(method = "extractRenderState", at = @At("HEAD"))
    private void voxspire$follow(GuiGraphicsExtractor graphics, CallbackInfo ci) {
        voxspire$place();
    }

    @Unique
    private void voxspire$place() {
        if (voxspire$recipes != null) voxspire$recipes.setPosition(leftPos + imageWidth - 46, topPos - 14);
        if (voxspire$bag == null) return;
        if (voxspire$keep != null) {
            voxspire$keep.setVisible(Land.keeps != 0);
            voxspire$keep.setMessage(Component.literal("Craft").withStyle(Land.keeps == 1 ? ChatFormatting.GREEN : ChatFormatting.STRIKETHROUGH));
            voxspire$keep.setPosition(leftPos + voxspire$chestEnd.x - 61, topPos + voxspire$chestEnd.y - 13);
        }
        if (voxspire$shop != null) {
            voxspire$shop.setVisible(Suite.sells());
            voxspire$shop.setPosition(leftPos + voxspire$chestEnd.x - 27, topPos + voxspire$chestEnd.y - 13);
        }
        boolean on = Suite.settings.sorting && ClientPlayNetworking.canSend(Sort.TYPE);
        voxspire$move(voxspire$bag, voxspire$bagEnd, on);
        if (voxspire$chest != null) voxspire$move(voxspire$chest, voxspire$chestEnd, on);
    }

    @Unique
    private void voxspire$move(Button b, Slot end, boolean on) {
        b.setVisible(on);
        b.setPosition(leftPos + end.x + 4, topPos + end.y - 13);
    }

    /** The last slot of the top row. */
    @Unique
    private Slot voxspire$end(Predicate<Slot> part) {
        Slot end = null;
        for (Slot s : menu.slots) {
            if (part.test(s) && (end == null || s.y < end.y || s.y == end.y && s.x > end.x)) end = s;
        }
        return end;
    }

    @Unique
    private Button voxspire$button(String what, Slot slot) {
        return addRenderableWidget(Button.builder(Component.literal("\u2261"), b -> ClientPlayNetworking.send(new Sort(menu.containerId, slot.index)))
                .bounds(0, 0, 12, 11).tooltip(Tooltip.create(Component.literal(what))).createNarration(n -> Component.literal(what)).build());
    }
}
