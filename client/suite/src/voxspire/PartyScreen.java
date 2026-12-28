package voxspire;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.components.PlayerFaceExtractor;
import net.minecraft.client.gui.components.Tooltip;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.multiplayer.PlayerInfo;
import net.minecraft.network.chat.Component;

/** The player's party and land. Every button is one of the server's commands, which decides whether it is allowed. */
final class PartyScreen extends Screen {
    private enum Page { PARTY, INVITE, ALLY, LAND, FRIENDS, TRUST, TRADE }

    /** One line of a list. `id` is null if there is no face to show. */
    private record Line(String id, String name, String note, int colour) {}

    private static final int ROW = 22, WIDE = 320, TOP = 58;
    private static final String[] RANKS = { "Member", "Claimer", "Moderator", "Admin" };
    private static final String[] ALLOWED = { "Explosions", "Mob griefing", "Fire spread", "Fire damage", "Raids" };
    private static final String[] WORDS = { "explosions", "mob_griefing", "fire_spread", "fire_damage", "raids" };
    private static final String[] TRUST = { "doors", "chests", "shops", "everything" };
    private static final int MODERATOR = 2, ADMIN = 3;

    private final Screen back;
    private Page page = Page.PARTY;
    private int from;
    private List<Line> shown = List.of();
    /** What was on the screen last, to notice news. */
    private String known = "";
    /** Typed so far, or null as long as the box shows what the server knows. */
    private String typedName, typedColour;
    /** Buttons that cannot be undone take two clicks. */
    private String sure = "";
    private Component news;
    private long newsEnd;

    PartyScreen(Screen back) {
        super(Component.literal("Party and land"));
        this.back = back;
    }

    void tell(Component c) {
        // One sees that it worked.
        if (c.getString().equals("Done")) return;
        news = c;
        newsEnd = System.currentTimeMillis() + 5000;
    }

    private String me() {
        return minecraft.player.getUUID().toString();
    }

    private int rank() {
        return Land.party.stream().filter(m -> m.id().equals(me())).mapToInt(Land.Member::rank).findFirst().orElse(0);
    }

    private boolean owner() {
        return !Land.party.isEmpty() && Land.party.getFirst().id().equals(me());
    }

    private int left() {
        return (width - WIDE) / 2;
    }

    private int rows() {
        return Math.max(1, (height - TOP - 48) / ROW);
    }

    /** Players who are here but not in the party. */
    private List<PlayerInfo> others() {
        return minecraft.player.connection.getOnlinePlayers().stream()
                .filter(p -> Land.party.stream().noneMatch(m -> m.id().equals(p.getProfile().id().toString())))
                .filter(p -> page != Page.TRUST || Land.friends.stream().noneMatch(f -> f.name().equals(p.getProfile().name())))
                .filter(p -> page != Page.INVITE || Land.invited.stream().noneMatch(i -> i.id().equals(p.getProfile().id().toString())))
                .sorted(Comparator.comparing(p -> p.getProfile().name(), String.CASE_INSENSITIVE_ORDER)).toList();
    }

    /** Everything that decides what is on the screen. Places are left out, as they change all the time. */
    private String state() {
        StringBuilder t = new StringBuilder();
        for (Land.Member m : Land.party) t.append(m.id()).append(m.name()).append(m.rank()).append(m.world() != null);
        t.append(Land.partyName).append(Land.ownName).append(Land.invited).append(Land.allies).append(Land.callers).append(Land.title).append(Land.colour).append(Land.allows);
        t.append(Land.forServer).append(Land.admin).append(Land.operator).append(Land.social).append(Land.claimed).append(Land.forced);
        t.append(Land.friends).append(Land.craftReach);
        if (page == Page.INVITE || page == Page.ALLY || page == Page.TRUST || page == Page.TRADE) others().forEach(p -> t.append(p.getProfile().name()));
        return t.toString();
    }

    @Override
    public void tick() {
        if (!state().equals(known)) rebuildWidgets();
    }

    @Override
    protected void init() {
        known = state();
        shown = List.of();
        int l = left();
        put("Party", l, 26, 50, page.ordinal() > 2 && page != Page.TRADE, "", () -> turn(Page.PARTY));
        put("My land", l + 53, 26, 54, page != Page.LAND, "", () -> turn(Page.LAND));
        put("Trusted", l + 110, 26, 54, page != Page.FRIENDS, "Who may use things on your land without being in your party", () -> turn(Page.FRIENDS));
        put("Done", l + WIDE - 60, height - 26, 60, true, "", this::onClose);
        if (!Land.social) return;
        switch (page) {
            case PARTY -> {
                party();
                if (Land.has(Land.TRADES)) put("Trade", l + WIDE - 114, height - 26, 50, true, "With somebody who stands next to you", () -> turn(Page.TRADE));
            }
            case INVITE, ALLY, TRUST, TRADE -> choose();
            case FRIENDS -> friends();
            case LAND -> land();
        }
    }

    private void turn(Page p) {
        page = p;
        from = 0;
        sure = "";
        typedName = typedColour = null;
        rebuildWidgets();
    }

    private void party() {
        int l = left(), low = height - 26;
        if (Land.party.isEmpty()) {
            put("Start a party", l, low, 100, true, "Its members may use each other's land and see each other on the map", () -> Land.order("oparties create"));
            page(Land.callers.stream().map(c -> new Line(null, c.name(), "has invited you", Canvas.ACCENT)).toList());
            for (int i = 0; i < shown.size(); i++) {
                String id = Land.callers.get(from + i).id();
                put("Join", l + WIDE - 60, TOP + i * ROW, 60, true, "", () -> Land.order("oparties join " + id));
            }
            return;
        }
        int mine = rank();
        if (mine >= ADMIN) {
            name(l + 170, Land.ownName, Land.partyName, 45, "oparties name ");
        }
        List<Line> all = new ArrayList<>();
        for (Land.Member m : Land.party) all.add(new Line(m.id(), m.name(), m.world() == null ? "offline" : "online", m.world() == null ? Canvas.FAINT : 0xFF7BD88F));
        for (Land.Named n : Land.invited) all.add(new Line(n.id(), n.name(), "invited", 0xFFF2C94C));
        for (Land.Named n : Land.allies) all.add(new Line(null, n.name(), "allied party", 0xFF56A8F5));
        page(all);
        int members = Land.party.size(), guests = Land.invited.size();
        for (int i = 0; i < shown.size(); i++) {
            int n = from + i, y = TOP + i * ROW, r = l + WIDE;
            if (n < members) {
                Land.Member m = Land.party.get(n);
                boolean self = m.id().equals(me()), below = !self && n > 0 && (owner() || mine > m.rank());
                // The rank of a claimer means nothing here, as land belongs to players.
                int most = owner() ? ADMIN : mine - 1, next = m.rank() == 0 ? MODERATOR : m.rank() + 1;
                int to = next > most ? 0 : next;
                put(n == 0 ? "Owner" : RANKS[m.rank()], r - 176, y, 62, below && to != m.rank(), "Members use the land. Moderators also invite and remove. Admins also rename the party", () -> Land.order("oparties rank " + RANKS[to].toLowerCase() + " " + m.name()));
                if (owner() && !self) twice("Make owner", r - 112, y, 60, m.id(), () -> Land.order("oparties transfer " + m.name() + " confirm"));
                if (below && mine >= MODERATOR) twice("Remove", r - 50, y, 50, m.id(), () -> Land.order("oparties kick " + m.name()));
            } else if (mine >= MODERATOR && n < members + guests) {
                Land.Named g = Land.invited.get(n - members);
                put("Withdraw", r - 60, y, 60, true, "", () -> Land.order("oparties kick " + g.name()));
            } else if (mine >= MODERATOR) {
                Land.Named a = Land.allies.get(n - members - guests);
                put("End", r - 50, y, 50, true, "", () -> Land.order("oparties ally remove " + a.id()));
            }
        }
        if (mine >= MODERATOR) {
            put("Invite", l, low, 56, true, "Somebody who is on the server", () -> turn(Page.INVITE));
            put("Add ally", l + 60, low, 56, true, "The party of somebody who is on the server", () -> turn(Page.ALLY));
        }
        if (owner()) twice("End party", l + 120, low, 60, "party", () -> Land.order("oparties destroy confirm"));
        else twice("Leave", l + 120, low, 60, "party", () -> Land.order("oparties leave"));
    }

    private void choose() {
        int l = left();
        boolean ally = page == Page.ALLY, trust = page == Page.TRUST, trade = page == Page.TRADE;
        List<PlayerInfo> all = others();
        page(all.stream().map(p -> new Line(p.getProfile().id().toString(), p.getProfile().name(), "", Canvas.FAINT)).toList());
        for (int i = 0; i < shown.size(); i++) {
            String who = shown.get(i).name();
            put(trade ? "Trade" : ally ? "Ally" : trust ? "Trust" : "Invite", l + WIDE - 60, TOP + i * ROW, 60, true, "", () -> Land.order((trade ? "trade " : ally ? "oparties ally add " : trust ? "oclaims trust " : "oparties invite ") + who));
        }
        put("Back", l, height - 26, 60, true, "", () -> turn(trust ? Page.FRIENDS : Page.PARTY));
    }

    private void friends() {
        int l = left();
        page(Land.friends.stream().map(f -> new Line(null, f.name(), "", Canvas.FAINT)).toList());
        for (int i = 0; i < shown.size(); i++) {
            Land.Friend f = Land.friends.get(from + i);
            put("May use: " + TRUST[f.trust()], l + WIDE - 180, TOP + i * ROW, 124, true, "Doors, buttons and levers. Then chests as well, then also running shops, then everything", () -> Land.order("oclaims trust " + f.name() + " " + TRUST[(f.trust() + 1) % TRUST.length]));
            put("Remove", l + WIDE - 50, TOP + i * ROW, 50, true, "", () -> Land.order("oclaims untrust " + f.name()));
        }
        put("Trust somebody", l, height - 26, 100, Land.has(Land.LOOKS) || Land.craftReach > 0, "Somebody who is on the server", () -> turn(Page.TRUST));
    }

    private void land() {
        int l = left(), y = TOP;
        name(l + 170, Land.title, "Name of your land", 100, "oclaims name ");
        for (int i = 0; i < Markers.COLOURS.length; i++) {
            int c = Markers.COLOURS[i] & 0xFFFFFF;
            Button b = addRenderableWidget(Button.builder(Component.literal("\u25C6").withColor(c), w -> Land.order(String.format("oclaims colour %06X", c))).bounds(l + i * 22, y, 20, 18).build());
            b.setTooltip(Tooltip.create(Component.literal("The colour of your land on the map")));
        }
        EditBox box = addRenderableWidget(new EditBox(font, l + 204, y, 60, 18, Component.literal("Colour")));
        box.setMaxLength(7);
        box.setValue(typedColour != null ? typedColour : String.format("%06X", Land.colour & 0xFFFFFF));
        box.setResponder(t -> typedColour = t);
        put("Set", l + 270, y, 50, true, "Six digits, such as 33AAFF", () -> {
            Land.order("oclaims colour " + box.getValue().strip());
            typedColour = null;
        });
        y += 36;
        for (int i = 0; i < ALLOWED.length; i++) {
            boolean on = (Land.allows >> i & 1) != 0;
            String word = WORDS[i];
            put(ALLOWED[i] + ": " + (on ? "allowed" : "off"), l + i % 2 * 162, y + i / 2 * 21, 158, true, "", () -> Land.order("oclaims allow " + word + " " + !on));
        }
        y += 68;
        if (Land.operator) {
            put("Claim for: " + (Land.forServer ? "the server" : "myself"), l, y, 158, true, "Land of the server has no limit", () -> Land.order("oclaims " + (Land.forServer ? "player" : "server") + "-claim-mode"));
            put("Claims of others: " + (Land.admin ? "ignored" : "respected"), l + 162, y, 158, true, "Whether you may build and break on everybody's land", () -> Land.order("oclaims admin-mode"));
        }
        if (Land.claimed > 0) twice("Give up all my land", l, height - 26, 120, "land", () -> Land.order("oclaims clear confirm"));
    }

    /** A box for a name with its button. An empty name stands for the usual one. */
    private void name(int x, String now, String hint, int most, String command) {
        EditBox box = addRenderableWidget(new EditBox(font, x, 27, 100, 18, Component.literal("Name")));
        box.setMaxLength(most);
        box.setHint(Component.literal(font.plainSubstrByWidth(hint, 88)).withColor(0x9AA5B1));
        box.setValue(typedName != null ? typedName : now);
        box.setResponder(t -> typedName = t);
        put("Rename", x + 102, 26, 48, true, "", () -> {
            Land.order(command + box.getValue().strip());
            typedName = null;
        });
    }

    /** Takes the lines that fit, with buttons to turn over. */
    private void page(List<Line> all) {
        int rows = rows(), last = Math.max(0, (all.size() - 1) / rows * rows);
        from = Math.clamp(from / rows * rows, 0, last);
        shown = all.subList(from, Math.min(all.size(), from + rows));
        if (last == 0) return;
        put("<", left() + 190, height - 26, 20, from > 0, "", () -> { from -= rows; rebuildWidgets(); });
        put(">", left() + 214, height - 26, 20, from < last, "", () -> { from += rows; rebuildWidgets(); });
    }

    private void put(String text, int x, int y, int w, boolean active, String hint, Runnable f) {
        Button b = addRenderableWidget(Button.builder(Component.literal(text), p -> {
            sure = "";
            f.run();
        }).bounds(x, y, w, 20).build());
        b.active = active;
        if (!hint.isEmpty()) b.setTooltip(Tooltip.create(Component.literal(hint)));
    }

    private void twice(String text, int x, int y, int w, String what, Runnable f) {
        String key = text + what;
        addRenderableWidget(Button.builder(Component.literal(sure.equals(key) ? "Sure?" : text), p -> {
            boolean now = sure.equals(key);
            sure = now ? "" : key;
            if (now) f.run();
            rebuildWidgets();
        }).bounds(x, y, w, 20).build());
    }

    @Override
    public void extractBackground(GuiGraphicsExtractor g, int mx, int my, float part) {
        super.extractBackground(g, mx, my, part);
        Canvas.panel(g, left() - 8, 3, left() + WIDE + 8, height - 2);
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor g, int mx, int my, float part) {
        super.extractRenderState(g, mx, my, part);
        int l = left();
        String head = switch (page) {
            case PARTY -> Land.partyName.isEmpty() ? "Party" : Land.partyName;
            case INVITE -> "Invite to " + Land.partyName;
            case ALLY -> "Whose party is an ally?";
            case TRUST -> "Whom do you trust?";
            case TRADE -> "Trade with whom? You have to stand together";
            case FRIENDS -> "Trusted on your land";
            case LAND -> "Claimed " + Land.claimed + " of " + Land.mostClaimed + " chunks, " + Land.forced + " of " + Land.mostForced + " always loaded";
        };
        g.centeredText(font, head, width / 2, 10, Canvas.TEXT);
        if (!Land.social) {
            g.centeredText(font, Land.ready ? "This needs a newer version of the server program" : "Parties and claims need a Voxspire server", width / 2, TOP + 6, Canvas.FAINT);
        } else if (page == Page.LAND) {
            g.text(font, "Allowed on your land:", l, TOP + 25, Canvas.FAINT, false);
        } else if (shown.isEmpty()) {
            g.centeredText(font, page == Page.PARTY ? "You are not in a party, and nobody has invited you yet" : page == Page.FRIENDS ? "Your party may use your land anyway. Here you can let others use some of it" : "Nobody else is on the server", width / 2, TOP + 6, Canvas.FAINT);
        }
        for (int i = 0; i < shown.size(); i++) {
            Line o = shown.get(i);
            int y = TOP + i * ROW, x = l;
            PlayerInfo p = o.id == null ? null : minecraft.player.connection.getPlayerInfo(java.util.UUID.fromString(o.id));
            if (p != null) PlayerFaceExtractor.extractRenderState(g, p.getSkin(), l, y + 2, 16);
            else if (o.id != null) g.fill(l, y + 2, l + 16, y + 18, 0xFF3A424D);
            if (o.id != null) x += 22;
            g.text(font, font.plainSubstrByWidth(o.name, 116), x, o.note.isEmpty() ? y + 6 : y + 1, Canvas.TEXT, false);
            g.text(font, o.note, x, y + 11, o.colour, false);
        }
        if (news != null && System.currentTimeMillis() < newsEnd) g.centeredText(font, news, width / 2, height - 40, 0xFFFFFFFF);
    }

    @Override
    public void onClose() {
        minecraft.gui.setScreen(back);
    }

    @Override
    public boolean isPauseScreen() {
        return false;
    }
}
