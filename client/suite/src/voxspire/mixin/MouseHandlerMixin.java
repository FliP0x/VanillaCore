package voxspire.mixin;

import net.minecraft.client.MouseHandler;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import voxspire.Zoom;

@Mixin(MouseHandler.class)
abstract class MouseHandlerMixin {
    @Shadow
    private double accumulatedDX;
    @Shadow
    private double accumulatedDY;

    @Inject(method = "onScroll", at = @At("HEAD"), cancellable = true)
    private void voxspire$zoom(long window, double x, double y, CallbackInfo ci) {
        if (y != 0 && Zoom.wheel(y)) ci.cancel();
    }

    @Inject(method = "turnPlayer", at = @At("HEAD"))
    private void voxspire$calm(double passed, CallbackInfo ci) {
        double by = Zoom.calm();
        accumulatedDX *= by;
        accumulatedDY *= by;
    }
}
