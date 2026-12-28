package voxspire;

import com.mojang.blaze3d.platform.InputConstants;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import net.fabricmc.api.ClientModInitializer;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents;
import net.fabricmc.fabric.api.client.keymapping.v1.KeyMappingHelper;
import net.fabricmc.fabric.api.client.networking.v1.ClientPlayConnectionEvents;
import net.fabricmc.fabric.api.client.rendering.v1.hud.HudElementRegistry;
import net.fabricmc.loader.api.FabricLoader;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.core.BlockPos;
import net.minecraft.network.chat.Component;
import net.minecraft.resources.Identifier;
import net.minecraft.world.level.LightLayer;
import net.minecraft.world.level.levelgen.Heightmap;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import voxspire.login.Login;
import voxspire.sort.Sorting;

/** The mod: maps, party, sorting and login, and the keys for them. */
public final class Suite implements ClientModInitializer {
    static final Logger LOG = LoggerFactory.getLogger("Voxspire Suite");
    public static Settings settings;
    /** Both are null outside of a world. */
    static Atlas atlas;
    static Markers markers;
    static Portals portals;

    private static final Surveyor SURVEYOR = new Surveyor();
    static KeyMapping open, party, find, ping, zoom, accept, decline, whole, recipes;
    private static boolean held;
    private static KeyMapping marker, menu, toggle, closer, further;
    private static boolean dead;
    /** Ticks for which the player has been, or has not been, below ground. */
    private static int below;
    private static boolean inCave;
    private static long lastChunk;

    @Override
    public void onInitializeClient() {
        var config = FabricLoader.getInstance().getConfigDir();
        // What the mod has kept under its earlier names.
        move(config.resolve("vanillasuite.json"), config.resolve("voxspire.json"));
        move(config.resolve("vanillacore-map.json"), config.resolve("voxspire.json"));
        var game = FabricLoader.getInstance().getGameDir();
        move(game.resolve("vanillasuite"), game.resolve("voxspire"));
        move(game.resolve("vanillacore-map"), game.resolve("voxspire"));
        keepKeys(game.resolve("options.txt"));
        settings = Settings.load(config.resolve("voxspire.json"));
        Sorting.start();
        Peek.start();
        Login.start();
        var keys = KeyMapping.Category.register(Identifier.fromNamespaceAndPath("voxspire", "keys"));
        open = key("world", InputConstants.KEY_M, keys);
        party = key("party", InputConstants.KEY_U, keys);
        find = key("find", InputConstants.KEY_J, keys);
        ping = key("ping", InputConstants.KEY_B, keys);
        zoom = key("zoom", InputConstants.KEY_C, keys);
        whole = key("whole", InputConstants.KEY_GRAVE, keys);
        recipes = key("recipes", InputConstants.KEY_R, keys);
        accept = key("accept", InputConstants.KEY_Y, keys);
        decline = key("decline", InputConstants.KEY_N, keys);
        menu = key("settings", InputConstants.UNKNOWN.getValue(), keys);
        marker = key("marker", InputConstants.KEY_K, keys);
        toggle = key("minimap", InputConstants.UNKNOWN.getValue(), keys);
        closer = key("in", InputConstants.UNKNOWN.getValue(), keys);
        further = key("out", InputConstants.UNKNOWN.getValue(), keys);
        Land.start();
        HudElementRegistry.addLast(Identifier.fromNamespaceAndPath("voxspire", "minimap"), Minimap::draw);
        HudElementRegistry.addLast(Identifier.fromNamespaceAndPath("voxspire", "helpers"), Suite::helpers);
        // Ours takes the place of the game's symbols.
        HudElementRegistry.replaceElement(net.fabricmc.fabric.api.client.rendering.v1.hud.VanillaHudElements.MOB_EFFECTS, old -> (g, t) -> {
            if (!Status.effects()) old.extractRenderState(g, t);
        });
        ClientTickEvents.END_CLIENT_TICK.register(Suite::tick);
        ClientPlayConnectionEvents.DISCONNECT.register((l, m) -> m.execute(Suite::leave));
        net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientLifecycleEvents.CLIENT_STOPPING.register(m -> leave());
    }

    /** Whether the button for shops belongs on chests. */
    public static boolean sells() {
        return settings.selling && Land.has(Land.SHOPS) && Land.claimed > 0;
    }

    public static boolean recipeKey(net.minecraft.client.input.KeyEvent e) {
        return settings.recipes && recipes.matches(e);
    }

    private static void helpers(net.minecraft.client.gui.GuiGraphicsExtractor g, net.minecraft.client.DeltaTracker time) {
        Minecraft m = Minecraft.getInstance();
        if (m.player == null || m.level == null || m.debugEntries.isOverlayVisible()) return;
        if (m.gui.screen() == null || m.gui.screen() instanceof net.minecraft.client.gui.screens.ChatScreen) {
            Status.draw(g, m);
            Pings.draw(g, m);
        }
        Look.draw(g, m);
        Questions.draw(g, m);
    }

    /** Keys that players have chosen while the mod had its earlier name. The game reads the file after this. */
    private static void keepKeys(Path options) {
        String old = "key_key.vanillasuite.", now = "key_key.voxspire.";
        try {
            if (!Files.exists(options)) return;
            String text = Files.readString(options);
            if (!text.contains(old) || text.contains(now)) return;
            Path part = options.resolveSibling("options.voxspire.txt");
            Files.writeString(part, text.replace(old, now));
            Files.move(part, options, java.nio.file.StandardCopyOption.REPLACE_EXISTING);
        } catch (java.io.IOException e) {
            LOG.warn("Could not take over the keys you have chosen", e);
        }
    }

    private static KeyMapping key(String name, int k, KeyMapping.Category c) {
        return KeyMappingHelper.registerKeyMapping(new KeyMapping("key.voxspire." + name, k, c));
    }

    private static void move(Path old, Path now) {
        try {
            if (Files.exists(old) && !Files.exists(now)) Files.move(old, now);
        } catch (IOException e) {
            LOG.error("Could not take over {}", old, e);
        }
    }

    /** ` (M)`, or nothing for a key that is not set. */
    static String keyOf(KeyMapping k) {
        return k.isUnbound() ? "" : " (" + k.getTranslatedKeyMessage().getString() + ")";
    }

    /** Whether the server lets this player use commands such as `/tp`. */
    static boolean operator() {
        var p = Minecraft.getInstance().player;
        return p != null && p.permissions().hasPermission(net.minecraft.server.permissions.Permissions.COMMANDS_GAMEMASTER);
    }

    static boolean opens(net.minecraft.client.input.KeyEvent e) {
        return open.matches(e);
    }

    static void say(Component c) {
        var m = Minecraft.getInstance();
        if (m.gui.screen() instanceof MapScreen s) s.tell(c);
        else if (m.gui.screen() instanceof PartyScreen s) s.tell(c);
        else if (m.player != null) m.player.sendOverlayMessage(c);
    }

    /** `overworld`, or `mod:place` for dimensions that are not the game's own. */
    static String worldName(ClientLevel l) {
        Identifier i = l.dimension().identifier();
        return i.getNamespace().equals("minecraft") ? i.getPath() : i.toString();
    }

    private static void leave() {
        if (atlas != null) atlas.close();
        atlas = null;
        markers = null;
        portals = null;
        dead = false;
        Faces.forget();
        Land.forget();
        Finder.forget();
        Foresight.forget();
        held = false;
        Pings.forget();
        Questions.forget();
        Look.forget();
        Refill.forget();
        Wear.forget();
    }

    private static void enter(Minecraft m) {
        var server = m.getCurrentServer();
        String name = m.getSingleplayerServer() != null ? "local_" + m.getSingleplayerServer().getWorldData().getLevelName() : server != null ? server.ip : "unknown";
        Path folder = m.gameDirectory.toPath().resolve("voxspire").resolve(Disk.safe(name.toLowerCase(java.util.Locale.ROOT)));
        atlas = new Atlas(folder);
        markers = new Markers(folder);
        portals = new Portals(folder);
    }

    private static void tick(Minecraft m) {
        if (m.player == null || m.level == null) return;
        if (atlas == null) enter(m);
        Land.tick();
        atlas.tick();
        if (settings.portals) portals.tick(m);
        Finder.tick(m);
        Foresight.tick(m);
        Look.tick(m);
        Refill.tick(m);
        Wear.tick(m);
        if (m.level.getGameTime() % 200 == 0) Faces.forget();
        BlockPos at = m.player.blockPosition();
        // For half a second, so that a doorway does not make the map flicker.
        boolean now = settings.caves != Settings.Caves.NEVER && (settings.caves == Settings.Caves.ALWAYS || underground(m, at));
        below = now == inCave ? 0 : below + 1;
        if (below > 10) {
            inCave = now;
            below = 0;
        }
        long chunk = net.minecraft.world.level.ChunkPos.pack(at);
        if (chunk != lastChunk) SURVEYOR.moved();
        lastChunk = chunk;
        if (settings.minimap || settings.worldMap) SURVEYOR.tick(m, atlas, level(m));
        if (m.player.isDeadOrDying() != dead) {
            dead = !dead;
            if (dead && settings.deathMarkers) markers.died(worldName(m.level), at.getX(), at.getY(), at.getZ());
        }
        // Whoever has switched the world map off still finds the settings here.
        while (open.consumeClick()) m.gui.setScreen(settings.worldMap ? new MapScreen() : new SuiteScreen(null));
        while (party.consumeClick()) m.gui.setScreen(settings.parties ? new PartyScreen(null) : new SuiteScreen(null));
        while (find.consumeClick()) m.gui.setScreen(settings.finding ? new Finder() : new SuiteScreen(null));
        boolean dig = settings.felling && whole.isDown() && m.gui.screen() == null;
        if (dig != held && (Land.has(Land.FELLS) || Land.has(Land.VEINS))) Land.hold(held = dig);
        while (recipes.consumeClick()) if (settings.recipes) RecipeScreen.open(null, net.minecraft.world.item.ItemStack.EMPTY, false);
        while (ping.consumeClick()) if (settings.pinging) Pings.point(m);
        while (accept.consumeClick()) Questions.answer(true);
        while (decline.consumeClick()) Questions.answer(false);
        while (menu.consumeClick()) m.gui.setScreen(new SuiteScreen(null));
        while (marker.consumeClick()) m.gui.setScreen(new MarkerScreen(null, null, worldName(m.level), at.getX(), at.getY(), at.getZ()));
        while (toggle.consumeClick()) {
            settings.minimap = !settings.minimap;
            settings.save();
        }
        while (closer.consumeClick()) zoom(2);
        while (further.consumeClick()) zoom(.5f);
    }

    private static void zoom(float by) {
        settings.zoom = Math.clamp(settings.zoom * by, .25f, 4);
        settings.save();
    }

    /** In the dark below the surface. A house has windows and stays on the usual map. */
    private static boolean underground(Minecraft m, BlockPos p) {
        if (m.level.dimensionType().hasCeiling()) return true;
        BlockPos head = p.above();
        return m.level.getHeight(Heightmap.Types.MOTION_BLOCKING, p.getX(), p.getZ()) > head.getY() + 1 && m.level.getBrightness(LightLayer.SKY, head) == 0;
    }

    /** What the player is seeing now: the surface, or the caves at one height. */
    static int level(Minecraft m) {
        // In the Nether the surface is a roof of bedrock.
        boolean roofed = m.level.dimensionType().hasCeiling() && m.player.getY() < 126 && settings.caves != Settings.Caves.NEVER;
        return roofed || inCave ? Math.floorDiv(m.player.blockPosition().getY() + 1, 16) : Atlas.SURFACE;
    }
}
