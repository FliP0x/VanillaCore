package voxspire;

import java.util.ArrayList;
import java.util.List;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.sounds.SoundEvents;

/** What other players ask: whether they may come, or whether to trade. One key says yes, another one no. */
final class Questions {
    private record Question(int id, String text, long from, long until) {}

    private static final List<Question> ALL = new ArrayList<>();

    private Questions() {}

    static void forget() {
        ALL.clear();
    }

    static void hear(int id, String text, int seconds) {
        long now = System.currentTimeMillis();
        ALL.add(new Question(id, text, now, now + seconds * 1000L));
        var p = Minecraft.getInstance().player;
        if (p != null) p.playSound(SoundEvents.NOTE_BLOCK_BELL.value(), .6f, 1.2f);
    }

    static void over(int id) {
        ALL.removeIf(q -> q.id == id);
    }

    /** Answers the oldest question. */
    static void answer(boolean yes) {
        ALL.removeIf(q -> q.until < System.currentTimeMillis());
        if (!ALL.isEmpty()) Land.answer(ALL.removeFirst().id, yes);
    }

    static void draw(GuiGraphicsExtractor g, Minecraft m) {
        long now = System.currentTimeMillis();
        ALL.removeIf(q -> q.until < now);
        int y = g.guiHeight() / 2 - 60;
        for (int i = 0; i < Math.min(3, ALL.size()); i++) {
            Question q = ALL.get(i);
            String keys = i > 0 ? "" : "[" + Suite.accept.getTranslatedKeyMessage().getString() + "] Accept     [" + Suite.decline.getTranslatedKeyMessage().getString() + "] Decline";
            int w = Math.max(150, Math.max(m.font.width(q.text), m.font.width(keys)) + 16), h = i > 0 ? 18 : 32, x = g.guiWidth() - w - 6;
            Canvas.panel(g, x, y, x + w, y + h);
            g.text(m.font, q.text, x + 8, y + 6, Canvas.TEXT);
            g.text(m.font, keys, x + 8, y + 18, Canvas.ACCENT);
            int left = (int) ((w - 2) * (q.until - now) / (q.until - q.from));
            g.fill(x + 1, y + h - 2, x + 1 + left, y + h - 1, Canvas.ACCENT);
            y += h + 4;
        }
    }
}
