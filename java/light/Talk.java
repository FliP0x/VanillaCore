package light;

import java.util.*;
import java.util.concurrent.atomic.AtomicInteger;
import org.bukkit.conversations.*;

/** Questions of a plugin that somebody answers in the chat, one after the other. */
@SuppressWarnings("deprecation")
final class Talk {
    static final AtomicInteger going = new AtomicInteger(); private final ArrayDeque<Conversation> queue = new ArrayDeque<>();
    synchronized boolean begin(Conversation c) { if (queue.contains(c)) return true; queue.addLast(c); if (going.getAndIncrement() == 0) Plugins.later(); if (queue.getFirst() == c) { c.begin(); c.outputNextPrompt(); } return true; }
    synchronized void abandon(Conversation c, ConversationAbandonedEvent why) { if (queue.isEmpty()) return; if (queue.getFirst() == c) c.abandon(why); if (queue.remove(c) && going.decrementAndGet() == 0) Plugins.later(); if (!queue.isEmpty()) queue.getFirst().outputNextPrompt(); }
    synchronized void end() { for (var c : List.copyOf(queue)) try { c.abandon(new ConversationAbandonedEvent(c, new ManuallyAbandonedConversationCanceller())); } catch (RuntimeException e) { Light.trouble(null, e); } going.addAndGet(-queue.size()); queue.clear(); Plugins.later(); }
    synchronized void say(String s) { if (!queue.isEmpty()) queue.getFirst().acceptInput(s); } synchronized boolean on() { return !queue.isEmpty(); } synchronized boolean alone() { return !queue.isEmpty() && queue.getFirst().isModal(); }
}
