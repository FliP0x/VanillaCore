package light;

import com.google.gson.reflect.TypeToken;
import com.mojang.brigadier.*;
import com.mojang.brigadier.exceptions.*;
import java.util.*;
import java.util.function.Consumer;
import java.util.regex.Pattern;
import net.kyori.adventure.text.*;
import net.kyori.adventure.text.event.*;
import net.kyori.adventure.text.flattener.ComponentFlattener;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;

/** The English texts of the game, for whoever turns a component with only a key into plain text, and what is said about wrong commands. */
public final class Words implements LegacyComponentSerializer.Provider, PlainTextComponentSerializer.Provider, BuiltInExceptionProvider {
    private static volatile Map<String, String> all;
    static Map<String, String> all() {
        var a = all; if (a != null) return a;
        synchronized (Words.class) {
            if (all == null) { if (Tables.server == null) return Map.of(); all = Tables.words.length == 0 ? Map.of() : new com.google.gson.Gson().fromJson(new String(Tables.words, java.nio.charset.StandardCharsets.UTF_8), new TypeToken<HashMap<String, String>>() { }); Tables.words = null; }
            return all;
        }
    }
    private static final Pattern HOLE = Pattern.compile("%(?:(\\d+)\\$)?([sd%])");
    static final ComponentFlattener flat = ComponentFlattener.basic().toBuilder().complexMapper(TranslatableComponent.class, (t, to) -> {
        var text = all().get(t.key()); if (text == null) text = t.fallback() != null ? t.fallback() : t.key();
        var m = HOLE.matcher(text); int at = 0, next = 0; var with = t.arguments();
        while (m.find()) {
            if (m.start() > at) to.accept(Component.text(text.substring(at, m.start()))); at = m.end();
            if (m.group(2).equals("%")) { to.accept(Component.text("%")); continue; }
            int i = m.group(1) != null ? Integer.parseInt(m.group(1)) - 1 : next++; if (i >= 0 && i < with.size()) to.accept(with.get(i).asComponent());
        }
        if (at < text.length()) to.accept(Component.text(text.substring(at)));
    }).build();

    // ---- what turns components into text ----
    private static final Consumer<LegacyComponentSerializer.Builder> LEGACY = b -> b.flattener(flat);
    private static LegacyComponentSerializer legacy(char c) { return LegacyComponentSerializer.builder().flattener(flat).character(c).build(); }
    public LegacyComponentSerializer legacyAmpersand() { return legacy('&'); }
    public LegacyComponentSerializer legacySection() { return legacy('\u00a7'); }
    public Consumer<LegacyComponentSerializer.Builder> legacy() { return LEGACY; }
    public PlainTextComponentSerializer plainTextSimple() { return PlainTextComponentSerializer.builder().flattener(flat).build(); }
    public Consumer<PlainTextComponentSerializer.Builder> plainText() { return b -> b.flattener(flat); }

    // ---- what is wrong with a command ----
    static Component failed(Throwable t) {
        while (t instanceof org.bukkit.command.CommandException && t.getCause() != null) t = t.getCause();
        return Component.translatable("command.failed", NamedTextColor.RED).hoverEvent(HoverEvent.showText(Component.text(t.getMessage() == null ? t.getClass().getName() : t.getMessage())));
    }
    static Component wrong(CommandSyntaxException e, String line) {
        var c = Component.text().color(NamedTextColor.RED).append(new Messages().deserialize(e.getRawMessage())); if (e.getInput() == null || e.getCursor() < 0) return c.build();
        int n = Math.min(e.getInput().length(), e.getCursor()); var here = Component.text().color(NamedTextColor.GRAY).clickEvent(ClickEvent.suggestCommand("/" + line)); if (n > 10) here.append(Component.text("..."));
        here.append(Component.text(e.getInput().substring(Math.max(0, n - 10), n))); if (n < e.getInput().length()) here.append(Component.text(e.getInput().substring(n), NamedTextColor.RED, net.kyori.adventure.text.format.TextDecoration.UNDERLINED));
        return c.append(Component.newline()).append(here.append(Component.translatable("command.context.here", NamedTextColor.RED, net.kyori.adventure.text.format.TextDecoration.ITALIC))).build();
    }
    private static Message say(String key, Object... with) { return new Messages().serialize(Component.translatable(key, Arrays.stream(with).map(o -> Component.text(String.valueOf(o))).toList())); }
    private static SimpleCommandExceptionType of(String key) { return new SimpleCommandExceptionType(say(key)); }
    private static DynamicCommandExceptionType one(String key) { return new DynamicCommandExceptionType(a -> say(key, a)); }
    /** They come with what was found first, and are told with the bound first. */
    private static Dynamic2CommandExceptionType two(String key) { return new Dynamic2CommandExceptionType((found, bound) -> say(key, bound, found)); }
    private static final Dynamic2CommandExceptionType DL = two("argument.double.low"), DB = two("argument.double.big"), FL = two("argument.float.low"), FB = two("argument.float.big"), IL = two("argument.integer.low"), IB = two("argument.integer.big"), LL = two("argument.long.low"), LB = two("argument.long.big");
    private static final DynamicCommandExceptionType LITERAL = one("argument.literal.incorrect"), ESCAPE = one("parsing.quote.escape"), BOOL = one("parsing.bool.invalid"), INT = one("parsing.int.invalid"), LONG = one("parsing.long.invalid"), DOUBLE = one("parsing.double.invalid"), FLOAT = one("parsing.float.invalid"), SYMBOL = one("parsing.expected"), PARSE = one("command.exception");
    private static final SimpleCommandExceptionType START = of("parsing.quote.expected.start"), END = of("parsing.quote.expected.end"), NO_INT = of("parsing.int.expected"), NO_LONG = of("parsing.long.expected"), NO_DOUBLE = of("parsing.double.expected"), NO_FLOAT = of("parsing.float.expected"), NO_BOOL = of("parsing.bool.expected"), COMMAND = of("command.unknown.command"), ARGUMENT = of("command.unknown.argument"), SEPARATOR = of("command.expected.separator");
    public Dynamic2CommandExceptionType doubleTooLow() { return DL; } public Dynamic2CommandExceptionType doubleTooHigh() { return DB; } public Dynamic2CommandExceptionType floatTooLow() { return FL; } public Dynamic2CommandExceptionType floatTooHigh() { return FB; }
    public Dynamic2CommandExceptionType integerTooLow() { return IL; } public Dynamic2CommandExceptionType integerTooHigh() { return IB; } public Dynamic2CommandExceptionType longTooLow() { return LL; } public Dynamic2CommandExceptionType longTooHigh() { return LB; }
    public DynamicCommandExceptionType literalIncorrect() { return LITERAL; } public DynamicCommandExceptionType readerInvalidEscape() { return ESCAPE; } public DynamicCommandExceptionType readerInvalidBool() { return BOOL; } public DynamicCommandExceptionType readerInvalidInt() { return INT; } public DynamicCommandExceptionType readerInvalidLong() { return LONG; } public DynamicCommandExceptionType readerInvalidDouble() { return DOUBLE; } public DynamicCommandExceptionType readerInvalidFloat() { return FLOAT; } public DynamicCommandExceptionType readerExpectedSymbol() { return SYMBOL; } public DynamicCommandExceptionType dispatcherParseException() { return PARSE; }
    public SimpleCommandExceptionType readerExpectedStartOfQuote() { return START; } public SimpleCommandExceptionType readerExpectedEndOfQuote() { return END; } public SimpleCommandExceptionType readerExpectedInt() { return NO_INT; } public SimpleCommandExceptionType readerExpectedLong() { return NO_LONG; } public SimpleCommandExceptionType readerExpectedDouble() { return NO_DOUBLE; } public SimpleCommandExceptionType readerExpectedFloat() { return NO_FLOAT; } public SimpleCommandExceptionType readerExpectedBool() { return NO_BOOL; }
    public SimpleCommandExceptionType dispatcherUnknownCommand() { return COMMAND; } public SimpleCommandExceptionType dispatcherUnknownArgument() { return ARGUMENT; } public SimpleCommandExceptionType dispatcherExpectedArgumentSeparator() { return SEPARATOR; }
}
