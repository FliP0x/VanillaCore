package voxspire;

import com.mojang.blaze3d.platform.NativeImage;
import com.mojang.blaze3d.systems.RenderSystem;
import com.mojang.renderpearl.api.GpuFormat;
import com.mojang.renderpearl.api.textures.FilterMode;
import net.minecraft.client.Minecraft;
import net.minecraft.client.renderer.texture.ExternalTextureProvider;
import net.minecraft.client.renderer.texture.TextureResources;
import net.minecraft.resources.Identifier;

/** A square picture on the graphics card that can be painted again. In memory it only exists while it is sent. */
final class Picture implements AutoCloseable {
    private final Identifier id;
    private final int size;
    private final TextureResources there;

    Picture(Identifier id, int size) {
        this.id = id;
        this.size = size;
        var device = RenderSystem.getDevice();
        var texture = device.createTexture(() -> "Voxspire Suite " + id.getPath(), 5, GpuFormat.RGBA8_UNORM, size, size, 1, 1);
        there = new TextureResources(texture, device.createTextureView(texture), RenderSystem.getSamplerCache().getRepeat(FilterMode.NEAREST));
        Minecraft.getInstance().getTextureManager().registerProvider(id, new ExternalTextureProvider(there));
    }

    /** Colours with their opacity first, row by row. */
    void show(int[] px) {
        try (NativeImage i = new NativeImage(size, size, false)) {
            for (int y = 0, n = 0; y < size; y++) for (int x = 0; x < size; x++) i.setPixel(x, y, px[n++]);
            i.writeToGpuTexture(RenderSystem.getDevice().createCommandEncoder(), there.texture());
        }
    }

    @Override
    public void close() {
        Minecraft.getInstance().getTextureManager().release(id);
        there.close();
    }
}
