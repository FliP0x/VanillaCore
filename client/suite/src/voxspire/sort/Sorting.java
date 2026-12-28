package voxspire.sort;

import net.fabricmc.fabric.api.networking.v1.PayloadTypeRegistry;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.protocol.common.custom.CustomPacketPayload;
import net.minecraft.resources.Identifier;

/** Buttons for sorting. The server moves the items, so nothing can get lost or be copied. */
public final class Sorting {
    private Sorting() {}

    /** Asks the server to sort the part of an open screen that a slot is in. */
    public record Sort(int menu, int slot) implements CustomPacketPayload {
        public static final Type<Sort> TYPE = new Type<>(Identifier.parse("voxspire:sort"));
        static final StreamCodec<FriendlyByteBuf, Sort> CODEC = StreamCodec.of((b, s) -> b.writeVarInt(s.menu).writeVarInt(s.slot), b -> new Sort(b.readVarInt(), b.readVarInt()));

        @Override
        public Type<Sort> type() {
            return TYPE;
        }
    }

    /** Asks the server to move what the open chest already holds out of the inventory. */
    public record Stow(int menu) implements CustomPacketPayload {
        public static final Type<Stow> TYPE = new Type<>(Identifier.parse("voxspire:stow"));
        static final StreamCodec<FriendlyByteBuf, Stow> CODEC = StreamCodec.of((b, s) -> b.writeVarInt(s.menu), b -> new Stow(b.readVarInt()));

        @Override
        public Type<Stow> type() {
            return TYPE;
        }
    }

    public static void start() {
        PayloadTypeRegistry.serverboundPlay().register(Sort.TYPE, Sort.CODEC);
        PayloadTypeRegistry.serverboundPlay().register(Stow.TYPE, Stow.CODEC);
    }
}
