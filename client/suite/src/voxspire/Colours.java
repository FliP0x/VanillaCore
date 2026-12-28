package voxspire;

import com.mojang.blaze3d.platform.NativeImage;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.client.Minecraft;
import net.minecraft.client.color.block.BlockTintSource;
import net.minecraft.client.renderer.BiomeColors;
import net.minecraft.client.renderer.block.dispatch.BlockStateModel;
import net.minecraft.client.renderer.block.dispatch.BlockStateModelPart;
import net.minecraft.client.renderer.texture.TextureAtlasSprite;
import net.minecraft.client.resources.model.geometry.BakedQuad;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.tags.FluidTags;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.block.state.BlockState;
import voxspire.mixin.SpriteContentsAccessor;

/** The colour of a block from above: the average of the texture on its top, tinted as the biome wants. */
final class Colours {
    /** The average without tint, and which tint it gets, if any. */
    private record Look(int colour, int tint) {}

    /** Water takes its colour from the biome directly. */
    private static final int WATER = -2;

    private final Map<BlockState, Look> looks = new IdentityHashMap<>();
    private Object models;

    int of(Minecraft m, BlockState s, BlockPos p) {
        var set = m.getModelManager().getBlockStateModelSet();
        // Another resource pack has been chosen.
        if (models != set) {
            models = set;
            looks.clear();
        }
        Look l = looks.get(s);
        if (l == null) looks.put(s, l = look(m, s, set.get(s), p));
        if (l.tint == WATER) return times(l.colour, BiomeColors.getAverageWaterColor(m.level, p));
        if (l.tint < 0) return l.colour;
        BlockTintSource t = m.getBlockColors().getTintSource(s, l.tint);
        return t == null ? l.colour : times(l.colour, t.colorInWorld(s, m.level, p));
    }

    private static Look look(Minecraft m, BlockState s, BlockStateModel model, BlockPos p) {
        TextureAtlasSprite sprite = null;
        int tint = -1;
        // Water and lava have no model.
        if (!s.getFluidState().isEmpty() && s.getFluidState().createLegacyBlock().is(s.getBlock())) {
            tint = s.getFluidState().is(FluidTags.WATER) ? WATER : -1;
        } else {
            List<BlockStateModelPart> parts = new ArrayList<>();
            model.collectParts(RandomSource.create(s.getSeed(p)), parts);
            for (BlockStateModelPart part : parts) {
                // The last one lies on top, like snow or moss on something else.
                for (Direction d : new Direction[] { Direction.UP, null }) for (BakedQuad q : part.getQuads(d)) {
                    if (q.direction() != Direction.UP) continue;
                    sprite = q.materialInfo().sprite();
                    tint = q.materialInfo().isTinted() ? q.materialInfo().tintIndex() : -1;
                }
            }
        }
        if (sprite == null) {
            sprite = model.particleMaterial().sprite();
            if (tint == -1 && m.getBlockColors().getTintSource(s, 0) != null && !s.isSolidRender()) tint = 0;
        }
        int c = average(sprite);
        return c == 0 ? new Look(0xFF000000 | s.getMapColor(m.level, p).col, -1) : new Look(c, tint);
    }

    private static int average(TextureAtlasSprite sprite) {
        NativeImage i = ((SpriteContentsAccessor) sprite.contents()).voxspire$image();
        long r = 0, g = 0, b = 0, n = 0;
        // Only the first picture of an animation.
        int w = Math.min(sprite.contents().width(), i.getWidth()), h = Math.min(sprite.contents().height(), i.getHeight());
        for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) {
            int c = i.getPixel(x, y);
            if (c >>> 24 < 64) continue;
            r += c >> 16 & 255;
            g += c >> 8 & 255;
            b += c & 255;
            n++;
        }
        return n == 0 ? 0 : 0xFF000000 | (int) (r / n) << 16 | (int) (g / n) << 8 | (int) (b / n);
    }

    static int times(int a, int b) {
        int r = (a >> 16 & 255) * (b >> 16 & 255) / 255, g = (a >> 8 & 255) * (b >> 8 & 255) / 255, l = (a & 255) * (b & 255) / 255;
        return 0xFF000000 | r << 16 | g << 8 | l;
    }

    static int lit(int c, float f) {
        int r = Math.min(255, (int) ((c >> 16 & 255) * f)), g = Math.min(255, (int) ((c >> 8 & 255) * f)), b = Math.min(255, (int) ((c & 255) * f));
        return 0xFF000000 | r << 16 | g << 8 | b;
    }

    /** `share` of a over b. */
    static int mix(int a, int b, float share) {
        int r = (int) ((a >> 16 & 255) * share + (b >> 16 & 255) * (1 - share)), g = (int) ((a >> 8 & 255) * share + (b >> 8 & 255) * (1 - share));
        return 0xFF000000 | r << 16 | g << 8 | (int) ((a & 255) * share + (b & 255) * (1 - share));
    }
}
