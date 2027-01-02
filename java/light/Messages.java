package light;

import com.mojang.brigadier.Message;
import net.kyori.adventure.text.*;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;

/** Texts within Brigadier. */
public final class Messages implements io.papermc.paper.command.brigadier.MessageComponentSerializer {
    record Said(Component c) implements Message { public String getString() { return PlainTextComponentSerializer.plainText().serialize(c); } }
    public Message serialize(Component c) { return new Said(c); }
    public Component deserialize(Message m) { return m instanceof Said s ? s.c : Component.text(m.getString()); }
}
