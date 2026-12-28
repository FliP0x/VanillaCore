package voxspire.mixin;

import net.minecraft.client.Camera;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;
import voxspire.Zoom;

@Mixin(Camera.class)
abstract class CameraMixin {
    @Inject(method = "calculateFov", at = @At("RETURN"), cancellable = true)
    private void voxspire$closer(float part, CallbackInfoReturnable<Float> ci) {
        float f = Zoom.factor();
        // Twice as large means half the width at the same distance, not half the angle.
        if (f > 1) ci.setReturnValue((float) Math.toDegrees(2 * Math.atan(Math.tan(Math.toRadians(ci.getReturnValueF()) / 2) / f)));
    }
}
