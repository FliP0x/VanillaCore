package voxspire;

import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;

/** What the player has chosen, kept in config/voxspire.json. */
public final class Settings {
    enum Corner { TOP_LEFT, TOP_RIGHT, BOTTOM_LEFT, BOTTOM_RIGHT }
    enum Icons { SHIFT, ALWAYS, NEVER }
    enum Caves { AUTO, NEVER, ALWAYS }
    enum Warning { BOTH, TEXT, SOUND, OFF }
    enum Place { LEFT, LOW_LEFT, HOTBAR_LEFT, HOTBAR_RIGHT, LOW_RIGHT, RIGHT }

    /** The parts of the mod. */
    public boolean sorting = true, stowing = true, login = true;
    boolean finding = true;
    boolean parties = true;
    boolean places = true, recipes = true, selling = true, felling = true, foresight = true;
    boolean zooming = true, looking = true, refilling = true, peeking = true, pinging = true, pingSound = true;
    /** On the screen: what acts on the player, and what they wear and hold. */
    boolean effects = true, armour = true, held = true, arrows = true;
    Place gearPlace = Place.HOTBAR_RIGHT;
    Warning warning = Warning.BOTH;
    boolean minimap = true, worldMap = true, turning = false, coordinates = true;
    boolean monsters = true, animals = true, players = true, items = false, claims = true;
    boolean markersInWorld = true, deathMarkers = true, partyMarkers = true, portals = true, deathItems = true;
    /** How long found chests shine. */
    int lightSeconds = 60;
    /** Whether they stop once the player has walked up to them. */
    boolean lightEnds = true;
    /** Pop-ups come from the top right. */
    Corner corner = Corner.TOP_LEFT;
    Caves caves = Caves.AUTO;
    /** When mobs and players show their faces instead of dots. */
    Icons icons = Icons.SHIFT;
    int size = 110;
    /** Screen pixels (of the interface) for each block on the minimap. */
    float zoom = 1;

    private static final Gson GSON = new GsonBuilder().setPrettyPrinting().create();
    private transient Path file;

    boolean faces() {
        var m = net.minecraft.client.Minecraft.getInstance();
        return icons == Icons.ALWAYS || icons == Icons.SHIFT && (m.hasShiftDown() || m.options.keyShift.isDown());
    }

    static Settings load(Path file) {
        Settings s = null;
        try {
            if (Files.exists(file)) s = GSON.fromJson(Files.readString(file), Settings.class);
        } catch (IOException | RuntimeException e) {
            Suite.LOG.warn("The settings cannot be read, so these are the usual ones", e);
        }
        if (s == null) s = new Settings();
        // A file written by hand may leave things out.
        if (s.corner == null) s.corner = Corner.TOP_LEFT;
        if (s.icons == null) s.icons = Icons.SHIFT;
        if (s.gearPlace == null) s.gearPlace = Place.HOTBAR_RIGHT;
        if (s.warning == null) s.warning = Warning.BOTH;
        if (s.caves == null) s.caves = Caves.AUTO;
        s.size = Math.clamp(s.size, 60, 240);
        s.zoom = Math.clamp(s.zoom, .25f, 4);
        s.lightSeconds = Math.clamp(s.lightSeconds, 10, 600);
        s.file = file;
        return s;
    }

    void save() {
        try {
            Disk.write(file, GSON.toJson(this).getBytes(java.nio.charset.StandardCharsets.UTF_8));
        } catch (IOException e) {
            Suite.LOG.warn("The settings cannot be saved", e);
        }
    }

    public boolean recipes() {
        return recipes;
    }
}
