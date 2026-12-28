package voxspire.driver.mixin;

import com.mojang.blaze3d.platform.Window;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.ModifyArg;

@Mixin(Window.class)
abstract class WindowMixin {
    /** SDL's flag for a hidden window, beside those the game asks for. */
    @ModifyArg(method = "createWindow", index = 3, at = @At(value = "INVOKE", target = "Lcom/mojang/renderpearl/api/device/GpuBackend;createWindow(Ljava/lang/String;IIJ)J"))
    private long hide(long flags) {
        return flags | 8L;
    }
}
