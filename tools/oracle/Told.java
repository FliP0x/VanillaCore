import com.mojang.serialization.Codec;
import io.netty.buffer.Unpooled;
import java.nio.file.*;
import java.util.*;
import net.minecraft.core.component.*;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.*;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.resources.*;

/** Compares the bytes our server makes of the components of an item, and what it reads from them, with Mojang's: FILE.out of told::for_the_oracle. */
public class Told {
    public static void main(String[] a) throws Exception {
        var access = Vanilla.load().registries().compositeAccess(); var ops = RegistryOps.create(NbtOps.INSTANCE, access); int bad = 0, all = 0;
        for (var l : Files.readAllLines(Path.of(a[0]))) {
            var p = l.split("\t", -1); all++; String said = null;
            try {
                var type = (DataComponentType<Object>) BuiltInRegistries.DATA_COMPONENT_TYPE.getValue(Identifier.parse(p[0]));
                var tag = NbtOps.INSTANCE; Tag t = TagParser.create(NbtOps.INSTANCE).parseFully(p[1]);
                Object v = type.codecOrThrow().parse(ops, t).getOrThrow();
                var b = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
                net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.encode(b, new net.minecraft.world.item.ItemStack(net.minecraft.world.item.Items.STONE.builtInRegistryHolder(), 1, DataComponentPatch.builder().set(type, v).build()));
                var hex = HexFormat.of().formatHex(b.array(), 0, b.writerIndex());
                if (!hex.equals(p[2])) said = "Mojang writes " + hex + "\n       we write " + p[2];
                else {
                    int at = p[3].indexOf(' '); if (at < 0 || !p[3].startsWith("minecraft:")) said = "is not read back: " + p[3];
                    else { Object again = type.codecOrThrow().parse(ops, TagParser.create(NbtOps.INSTANCE).parseFully(p[3].substring(at + 1))).getOrThrow(); if (!again.equals(v)) said = "is read back as " + p[3]; }
                }
            } catch (Throwable e) { said = "Mojang does not take it: " + e; }
            if (said != null) { bad++; System.out.println("BAD " + p[0] + " " + p[1] + "\n    " + said); }
        }
        System.out.println(all - bad + " of " + all + " are the same"); System.exit(0);
    }
}
