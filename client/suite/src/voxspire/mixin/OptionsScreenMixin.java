package voxspire.mixin;

import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.options.OptionsScreen;
import net.minecraft.network.chat.Component;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import voxspire.SuiteScreen;

/** A way to our settings from the game's own, also from the title screen. */
@Mixin(OptionsScreen.class)
abstract class OptionsScreenMixin extends Screen {
    @Unique
    private Button voxspire$open;

    private OptionsScreenMixin(Component title) {
        super(title);
    }

    @Inject(method = "init", at = @At("TAIL"))
    private void voxspire$button(CallbackInfo ci) {
        voxspire$open = addRenderableWidget(Button.builder(Component.literal("Voxspire Suite"), b -> minecraft.gui.setScreen(new SuiteScreen(this))).size(80, 20).build());
        voxspire$place();
    }

    @Inject(method = "repositionElements", at = @At("TAIL"))
    private void voxspire$moved(CallbackInfo ci) {
        voxspire$place();
    }

    @Unique
    private void voxspire$place() {
        if (voxspire$open != null) voxspire$open.setPosition(width - 84, 4);
    }
}
