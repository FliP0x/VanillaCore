import java.util.*;
import net.minecraft.core.BlockPos;

/** Fills hash sets with block positions close to each other and prints a number for the order of each set. */
public class SetOracle {
    public static void main(String[] args) {
        long r = 1;
        for (int round = 0; round < 2000; round++) {
            int[] wide = new int[3];
            for (int i = 0; i < 3; i++) { r = r * 6364136223846793005L + 1442695040888963407L; wide[i] = (int) (r >>> 33) % 24 + 1; }
            // Steps between positions make buckets crowded.
            int step = 1 << round % 7;
            var set = new HashSet<BlockPos>();
            for (int n = 0; n < 40 + round % 400; n++) {
                int[] p = new int[3];
                for (int i = 0; i < 3; i++) { r = r * 6364136223846793005L + 1442695040888963407L; p[i] = (int) (r >>> 33) % wide[i]; }
                set.add(new BlockPos(p[0] * step, p[1], p[2] * step - 9000));
            }
            long all = 0;
            var hashes = new HashSet<Integer>();
            for (BlockPos p : set) { all = all * 31 + p.getX() + p.getY() * 1000L + p.getZ() * 1000000L; hashes.add(p.hashCode()); }
            System.out.println(hashes.size() == set.size() ? all : 0);
        }
    }
}
