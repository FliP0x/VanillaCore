import java.io.*;
import java.nio.file.*;
import java.util.*;
import net.minecraft.core.*;
import net.minecraft.util.*;
import net.minecraft.world.level.levelgen.*;

/** Writes reference answers computed by Mojang's own classes, as big-endian 64-bit values. */
public class MathOracle {
    interface Body { void write(DataOutputStream out) throws IOException; }

    static void file(Path dir, String name, Body body) throws IOException {
        try (var out = new DataOutputStream(new BufferedOutputStream(Files.newOutputStream(dir.resolve(name + ".bin"))))) {
            body.write(out);
        }
    }

    static void d(DataOutputStream out, double v) throws IOException { out.writeLong(Double.doubleToRawLongBits(v)); }
    static void f(DataOutputStream out, float v) throws IOException { out.writeLong(Float.floatToRawIntBits(v)); }

    static void sequence(DataOutputStream out, RandomSource r, Random pick) throws IOException {
        for (int i = 0; i < 900; i++) {
            int bound = 1 + pick.nextInt(i % 2 == 0 ? 100 : Integer.MAX_VALUE - 1);
            out.writeLong(bound);
            out.writeLong(r.nextInt());
            out.writeLong(r.nextInt(bound));
            out.writeLong(r.nextInt(1 << (i % 31)));
            out.writeLong(r.nextLong());
            out.writeLong(r.nextBoolean() ? 1 : 0);
            f(out, r.nextFloat());
            d(out, r.nextDouble());
            d(out, r.nextGaussian());
        }
    }

    public static void main(String[] args) throws IOException {
        Path dir = Path.of(args[0]);
        Files.createDirectories(dir);
        Random pick = new Random(20261224);
        String[] names = {"minecraft:terrain", "minecraft:ore_iron", "octave_-7", "", "žluťoučký"};

        for (boolean xoro : new boolean[]{false, true}) {
            file(dir, xoro ? "xoroshiro" : "legacy", out -> {
                for (int i = 0; i < 200; i++) {
                    long seed = i < 4 ? new long[]{0, -1, Long.MIN_VALUE, 1}[i] : pick.nextLong();
                    out.writeLong(seed);
                    sequence(out, xoro ? new XoroshiroRandomSource(seed) : new LegacyRandomSource(seed), pick);
                    RandomSource base = xoro ? new XoroshiroRandomSource(seed) : new LegacyRandomSource(seed);
                    out.writeLong(base.fork().nextLong());
                    PositionalRandomFactory p = base.forkPositional();
                    int x = pick.nextInt(), y = pick.nextInt(384) - 64, z = pick.nextInt();
                    out.writeLong(x); out.writeLong(y); out.writeLong(z);
                    out.writeLong(p.at(x, y, z).nextLong());
                    for (String n : names) out.writeLong(p.fromHashOf(n).nextLong());
                }
            });
        }

        file(dir, "mth", out -> {
            for (int i = 0; i < 65536; i++) f(out, Mth.sin((i + 0.5) / 10430.378350470453));
            for (int i = 0; i < 300000; i++) {
                double scale = Math.pow(10, pick.nextInt(24) - 6);
                double a = (pick.nextDouble() - 0.5) * scale, b = (pick.nextDouble() - 0.5) * scale;
                d(out, a); d(out, b);
                f(out, Mth.sin(a)); f(out, Mth.cos(a));
                d(out, Mth.atan2(a, b));
            }
        });

        file(dir, "wire_order", out -> {
            for (int i = 0; i < 100000; i++) {
                int range = i % 2 == 0 ? 2000 : 60000000;
                BlockPos pos = new BlockPos(pick.nextInt(range) - range / 2, pick.nextInt(384) - 64, pick.nextInt(range) - range / 2);
                Set<BlockPos> set = com.google.common.collect.Sets.newHashSet();
                set.add(pos);
                for (Direction dir2 : Direction.values()) set.add(pos.relative(dir2));
                out.writeLong(pos.getX()); out.writeLong(pos.getY()); out.writeLong(pos.getZ());
                for (BlockPos p : set) {
                    out.writeLong(p.getX() - pos.getX()); out.writeLong(p.getY() - pos.getY()); out.writeLong(p.getZ() - pos.getZ());
                }
            }
        });

        // Plain java.lang.Math.
        file(dir, "java_math", out -> {
            for (int i = 0; i < 300000; i++) {
                double u = pick.nextDouble(), a = (pick.nextDouble() - 0.5) * 200, b = (pick.nextDouble() - 0.5) * 200;
                d(out, u); d(out, a); d(out, b);
                d(out, Math.log(u)); d(out, Math.sin(a)); d(out, Math.cos(a));
                d(out, Math.pow(u * 100, b / 20)); d(out, Math.atan2(a, b));
                d(out, Math.asin(u)); d(out, Math.acos(u));
            }
        });

        file(dir, "java_math_edges", out -> {
            double[] v = {0.0, -0.0, 1, -1, 2, -2, 0.5, -0.5, 3, -3, 1.0 / 3, 0.99999999, 1.00000001, 1e-5, 1e5, -1e5, 1e22, -1e22,
                1e300, -1e300, 1e-300, Double.MIN_VALUE, -Double.MIN_VALUE, Double.MIN_NORMAL, Double.MAX_VALUE, -Double.MAX_VALUE,
                Math.PI, Math.PI / 2, Math.PI / 4, 1024, 1023.5, -1074, 4503599627370497.0,
                Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, Double.NaN};
            for (int i = 0; i < 200000 + v.length * v.length; i++) {
                boolean fixed = i < v.length * v.length;
                double a = fixed ? v[i / v.length] : Double.longBitsToDouble(pick.nextLong());
                double b = fixed ? v[i % v.length] : (i % 2 == 0 ? pick.nextInt(41) - 20 : Double.longBitsToDouble(pick.nextLong()));
                d(out, a); d(out, b);
                d(out, Math.log(a)); d(out, Math.sin(a)); d(out, Math.cos(a)); d(out, Math.pow(a, b));
            }
        });
    }
}
