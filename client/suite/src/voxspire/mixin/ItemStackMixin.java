package voxspire.mixin;

import java.util.Optional;
import net.minecraft.world.inventory.tooltip.TooltipComponent;
import net.minecraft.world.item.ItemStack;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;
import voxspire.Peek;

@Mixin(ItemStack.class)
abstract class ItemStackMixin {
    @Inject(method = "getTooltipImage", at = @At("RETURN"), cancellable = true)
    private void voxspire$peek(CallbackInfoReturnable<Optional<TooltipComponent>> ci) {
        if (ci.getReturnValue().isEmpty()) ci.setReturnValue(Peek.into((ItemStack) (Object) this));
    }
}
