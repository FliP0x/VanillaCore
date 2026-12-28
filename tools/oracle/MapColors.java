import java.nio.file.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.Block;

/** Writes the colour of every block state on maps, one byte each, in the order of the state ids. */
public class MapColors {
    public static void main(String[] a) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        byte[] out = new byte[Block.BLOCK_STATE_REGISTRY.size()];
        for (int i = 0; i < out.length; i++) {
            out[i] = (byte) Block.stateById(i).getMapColor(EmptyBlockGetter.INSTANCE, BlockPos.ZERO).id;
        }
        Files.write(Path.of(a[0], "map_colors.bin"), out);
        System.out.println(out.length + " states");
    }
}
