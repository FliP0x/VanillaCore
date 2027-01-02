import io.netty.buffer.Unpooled;
import java.nio.file.*;
import net.minecraft.advancements.*;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import net.minecraft.network.protocol.game.ClientboundUpdateAdvancementsPacket.PositionedAdvancement;

/** Writes every advancement with a display the way Mojang's server sends it, parents before children. */
public class Advancements {
    static RegistryFriendlyByteBuf out;
    static int count;

    static void write(AdvancementNode n) {
        AdvancementHolder h = n.holder();
        if (h.value().display().isEmpty()) return;
        DisplayInfo d = h.value().display().get();
        out.writeByte(1);
        out.writeUtf(h.id().getPath());
        out.writeUtf(h.value().parent().map(p -> p.getPath()).orElse(""));
        out.writeUtf(d.type().getSerializedName());
        out.writeBoolean(d.announceToChat());
        out.writeBoolean(d.hidden());
        for (int what = 0; what < 2; what++) {
            RegistryFriendlyByteBuf b = new RegistryFriendlyByteBuf(Unpooled.buffer(), out.registries(), out.ids());
            if (what == 0) PositionedAdvancement.STREAM_CODEC.encode(b, PositionedAdvancement.fromNode(n));
            else ComponentSerialization.TRUSTED_STREAM_CODEC.encode(b, Advancement.name(h));
            out.writeVarInt(b.readableBytes());
            out.writeBytes(b);
        }
        count++;
        n.children().forEach(Advancements::write);
    }

    public static void main(String[] args) throws Exception {
        var loaded = Vanilla.load();
        out = new RegistryFriendlyByteBuf(Unpooled.buffer(), loaded.registries().compositeAccess());
        AdvancementTree tree = loaded.managers().getAdvancements().tree();
        tree.roots().forEach(Advancements::write);
        out.writeByte(0);
        byte[] all = new byte[out.readableBytes()];
        out.readBytes(all);
        Files.write(Path.of(args[0], "advancements.bin"), all);
        System.out.println(count + " advancements");
        System.exit(0);
    }
}
