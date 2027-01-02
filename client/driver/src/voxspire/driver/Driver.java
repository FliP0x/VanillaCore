package voxspire.driver;

import java.io.BufferedReader;
import java.io.File;
import java.io.InputStreamReader;
import java.io.PrintWriter;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import net.fabricmc.api.ClientModInitializer;
import net.minecraft.client.Minecraft;
import net.minecraft.client.Screenshot;
import net.minecraft.client.gui.components.AbstractWidget;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.components.events.ContainerEventHandler;
import net.minecraft.client.gui.components.events.GuiEventListener;
import net.minecraft.client.gui.screens.ConnectScreen;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.TitleScreen;
import net.minecraft.client.gui.screens.inventory.AbstractContainerScreen;
import net.minecraft.client.gui.screens.inventory.InventoryScreen;
import net.minecraft.client.gui.screens.multiplayer.JoinMultiplayerScreen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonEvent;
import net.minecraft.client.input.MouseButtonInfo;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.client.multiplayer.resolver.ServerAddress;
import net.minecraft.world.inventory.Slot;

/** Presses buttons in a real client for tests. One order for each line, one line back. */
public final class Driver implements ClientModInitializer {
    @Override
    public void onInitializeClient() {
        int port = Integer.getInteger("voxspire.driver", 0);
        if (port == 0) return;
        Thread t = new Thread(() -> serve(port), "Voxspire Driver");
        t.setDaemon(true);
        t.start();
    }

    private static void serve(int port) {
        try {
            // Until the loading screen is gone. It comes a moment after the first screen.
            for (int calm = 0; calm < 20; Thread.sleep(100)) {
                Minecraft m = Minecraft.getInstance();
                calm = m == null || m.gui == null || m.gui.screen() == null || m.gui.overlay() != null ? 0 : calm + 1;
            }
        } catch (InterruptedException e) {
            return;
        }
        try (ServerSocket s = new ServerSocket(port, 5, InetAddress.getLoopbackAddress())) {
            // A connection without orders is an attempt that the other side has given up already.
            for (boolean served = false; !served; ) {
                try (Socket c = s.accept()) {
                    var in = new BufferedReader(new InputStreamReader(c.getInputStream(), StandardCharsets.UTF_8));
                    var out = new PrintWriter(c.getOutputStream(), true, StandardCharsets.UTF_8);
                    for (String l; (l = in.readLine()) != null; served = true) out.println(answer(l).replace("\n", " / "));
                } catch (java.io.IOException e) {
                    // The next one, if this one has not said anything.
                }
            }
        } catch (Exception e) {
            e.printStackTrace();
        }
        Minecraft.getInstance().execute(Minecraft.getInstance()::stop);
    }

    private static String answer(String line) {
        Minecraft m = Minecraft.getInstance();
        CompletableFuture<String> done = new CompletableFuture<>();
        m.execute(() -> {
            try {
                run(m, line, done);
            } catch (Throwable e) {
                done.complete("FAILED " + e);
            }
        });
        try {
            return done.get(30, TimeUnit.SECONDS);
        } catch (Exception e) {
            return "FAILED " + e;
        }
    }

    private static void run(Minecraft m, String line, CompletableFuture<String> done) {
        String[] a = line.split(" ", 3);
        Screen s = m.gui.screen();
        switch (a[0]) {
            case "servers" -> m.gui.setScreen(new JoinMultiplayerScreen(new TitleScreen()));
            case "connect" -> ConnectScreen.startConnecting(new TitleScreen(), m, ServerAddress.parseString(a[1]), new ServerData("test", a[1], ServerData.Type.OTHER), false, null);
            case "leave" -> { m.disconnectWithProgressScreen(false); m.gui.setScreen(new TitleScreen()); }
            case "options" -> m.gui.setScreen(new net.minecraft.client.gui.screens.options.OptionsScreen(s, m.options));
            case "inventory" -> m.gui.setScreen(new InventoryScreen(m.player));
            case "deeds" -> m.gui.setScreen(new net.minecraft.client.gui.screens.advancements.AdvancementsScreen(m.player.connection.getAdvancements()));
            case "close" -> { if (s != null) s.onClose(); }
            case "command" -> m.player.connection.sendCommand(line.substring(8));
            case "type" -> boxes(s).get(Integer.parseInt(a[1])).setValue(a.length > 2 ? a[2] : "");
            case "click" -> {
                AbstractWidget w = widgets(s).stream().filter(x -> x.getMessage().getString().contains(line.substring(6))).findFirst().orElse(null);
                if (w == null || !w.active) { done.complete(w == null ? "no such button" : "not active"); return; }
                double x = w.getX() + w.getWidth() / 2.0, y = w.getY() + w.getHeight() / 2.0;
                // One that is scrolled out of sight is pressed all the same.
                if (y > 0 && y < s.height - 40) press(s, x, y);
                else w.mouseClicked(new MouseButtonEvent(x, y, new MouseButtonInfo(1, 0)), false);
            }
            case "middle" -> s.mouseClicked(new MouseButtonEvent(Double.parseDouble(a[1]), Double.parseDouble(a[2]), new MouseButtonInfo(2, 0)), false);
            // hotkey CODE: like pressing a key during the game.
            case "hotkey" -> net.minecraft.client.KeyMapping.click(com.mojang.blaze3d.platform.InputConstants.Type.KEYBOARD.getOrCreate(Integer.parseInt(a[1])));
            case "hold" -> {
                net.minecraft.client.KeyMapping.set(a[1].equals("use") ? com.mojang.blaze3d.platform.InputConstants.Type.MOUSE.getOrCreate(com.mojang.blaze3d.platform.InputConstants.MOUSE_BUTTON_RIGHT) : a[1].equals("attack") ? com.mojang.blaze3d.platform.InputConstants.Type.MOUSE.getOrCreate(com.mojang.blaze3d.platform.InputConstants.MOUSE_BUTTON_LEFT) : com.mojang.blaze3d.platform.InputConstants.Type.KEYBOARD.getOrCreate(Integer.parseInt(a[1])), a[2].equals("on"));
                if (a[1].equals("use")) m.options.keyUse.setDown(a[2].equals("on"));
                if (a[1].equals("attack")) m.options.keyAttack.setDown(a[2].equals("on"));
            }
            case "wheel" -> m.mouseHandler.onScroll(m.getWindow().handle(), 0, Double.parseDouble(a[1]));
            // Where the mouse is, in the interface's own pixels.
            case "mouse" -> {
                double by = m.getWindow().getScreenWidth() / (double) m.getWindow().getGuiScaledWidth();
                m.mouseHandler.onMove(m.getWindow().handle(), Double.parseDouble(a[1]) * by, Double.parseDouble(a[2]) * by, 0, 0);
            }
            case "fov" -> { done.complete("" + m.gameRenderer.mainCamera().getFov()); return; }
            case "overlay" -> { done.complete("" + m.gui.hud.getChat()); return; }
            case "held" -> m.player.getInventory().setSelectedSlot(Integer.parseInt(a[1]));
            case "sneak" -> m.options.keyShift.setDown(a[1].equals("on"));
            // drag left|right X0 Y0 X1 Y1, through everything a real mouse goes through.
            case "drag" -> {
                String[] n = line.split(" ");
                MouseButtonInfo b = new MouseButtonInfo(n[1].equals("left") ? com.mojang.blaze3d.platform.InputConstants.MOUSE_BUTTON_LEFT : com.mojang.blaze3d.platform.InputConstants.MOUSE_BUTTON_RIGHT, 0);
                double x0 = Double.parseDouble(n[2]), y0 = Double.parseDouble(n[3]), x1 = Double.parseDouble(n[4]), y1 = Double.parseDouble(n[5]);
                var w = m.getWindow();
                double k = (double) w.getScreenWidth() / w.getGuiScaledWidth();
                m.mouseHandler.onMove(w.handle(), x0 * k, y0 * k, 0, 0);
                m.mouseHandler.onButton(w.handle(), b, 1);
                if (x0 != x1 || y0 != y1) s.mouseDragged(new MouseButtonEvent(x1, y1, b), x1 - x0, y1 - y0);
                m.mouseHandler.onMove(w.handle(), x1 * k, y1 * k, 0, 0);
                m.mouseHandler.onButton(w.handle(), b, 0);
                if (Math.abs(m.mouseHandler.getScaledXPos(w) - x1) > 1) { done.complete("the mouse did not move"); return; }
            }
            case "scroll" -> s.mouseScrolled(s.width / 2.0, s.height / 2.0, 0, Double.parseDouble(a[1]));
            case "at" -> press(s, Double.parseDouble(a[1]), Double.parseDouble(a[2]));
            // chars TEXT: types into the screen, whatever has the focus.
            case "chars" -> { s.keyReleased(new KeyEvent(0, 0, 0, false)); line.substring(6).codePoints().forEach(x -> s.charTyped(new net.minecraft.client.input.CharacterEvent(x))); }
            case "key" -> s.keyPressed(new KeyEvent(Integer.parseInt(a[1]), 0, 0, false));
            case "shot" -> { Screenshot.takeScreenshot(m.gameRenderer.mainRenderTarget(), i -> {
                try (i) { i.writeToFile(new File(line.substring(5))); done.complete("ok"); } catch (Exception e) { done.complete("FAILED " + e); }
            }); return; }
            case "slots" -> {
                StringBuilder t = new StringBuilder();
                if (s instanceof AbstractContainerScreen<?> c) for (Slot x : c.getMenu().slots) if (x.hasItem()) t.append(x.index).append('=').append(x.getItem()).append(' ');
                done.complete(t.toString());
                return;
            }
            case "use" -> {
                var p = new net.minecraft.core.BlockPos(Integer.parseInt(a[1]), Integer.parseInt(a[2].split(" ")[0]), Integer.parseInt(a[2].split(" ")[1]));
                m.gameMode.useItemOn(m.player, net.minecraft.world.InteractionHand.MAIN_HAND, new net.minecraft.world.phys.BlockHitResult(net.minecraft.world.phys.Vec3.atCenterOf(p), net.minecraft.core.Direction.UP, p, false));
            }
            case "sortchest" -> { var w = widgets(s).stream().filter(x -> x.getMessage().getString().equals("\u2261")).reduce((x, y) -> y).get(); press(s, w.getX() + 6, w.getY() + 5); }
            case "quick" -> m.gameMode.handleContainerInput(m.player.containerMenu.containerId, Integer.parseInt(a[1]), 0, net.minecraft.world.inventory.ContainerInput.QUICK_MOVE, m.player);
            case "food" -> {
                var f = m.player.getFoodData();
                try {
                    var x = f.getClass().getDeclaredField("exhaustionLevel");
                    x.setAccessible(true);
                    done.complete(f.getFoodLevel() + " " + f.getSaturationLevel() + " " + x.getFloat(f));
                } catch (ReflectiveOperationException e) {
                    done.complete("FAILED " + e);
                }
                return;
            }
            case "turn" -> { m.player.setYRot(Float.parseFloat(a[1])); m.player.setXRot(Float.parseFloat(a[2])); }
            // The light of all blocks up to some chunks away, sky in the high half of each byte.
            case "lights" -> {
                int r = Integer.parseInt(a[1]), cx = m.player.chunkPosition().x(), cz = m.player.chunkPosition().z();
                var p = new net.minecraft.core.BlockPos.MutableBlockPos();
                try (var o = new java.io.BufferedOutputStream(new java.io.FileOutputStream(a[2]))) {
                    for (int y = -64; y < 320; y++) for (int z = (cz - r) * 16; z < (cz + r + 1) * 16; z++) for (int x = (cx - r) * 16; x < (cx + r + 1) * 16; x++) {
                        p.set(x, y, z);
                        o.write(m.level.getBrightness(net.minecraft.world.level.LightLayer.SKY, p) << 4 | m.level.getBrightness(net.minecraft.world.level.LightLayer.BLOCK, p));
                    }
                } catch (java.io.IOException e) { done.complete("FAILED " + e); return; }
                done.complete((cx - r) * 16 + " " + (cz - r) * 16);
                return;
            }
            // Microseconds this thread has worked so far, to measure what a mod costs.
            case "fps" -> {
                m.options.enableVsync().set(false);
                m.options.inactivityFpsLimit().set(net.minecraft.client.InactivityFpsLimit.MINIMIZED);
                m.options.framerateLimit().set(60);
                done.complete(java.lang.management.ManagementFactory.getThreadMXBean().getCurrentThreadCpuTime() / 1000 + " " + m.getFps());
                return;
            }
            case "items" -> {
                var l = new java.util.StringJoiner(" ");
                int all = 0;
                for (var e : m.level.entitiesForRendering()) {
                    all++;
                    if (e instanceof net.minecraft.world.entity.item.ItemEntity i) l.add(i.getItem().getHoverName().getString().replace(' ', '_') + "#" + e.getId() + "@" + e.getX() + "," + e.getY() + "," + e.getZ());
                }
                done.complete(all + " entities, items: " + l);
                return;
            }
            case "seen" -> { done.complete(m.level.getChunkSource().getLoadedChunksCount() + " view " + m.options.getEffectiveRenderDistance()); return; }
            case "look" -> {
                StringBuilder t = new StringBuilder(s == null ? "none" : s.getClass().getSimpleName() + " '" + s.getTitle().getString() + "'");
                for (AbstractWidget w : widgets(s)) t.append(" | ").append(w instanceof EditBox b ? "box:" + b.getValue() : w.getMessage().getString()).append(!w.isVisible() ? " (hidden)" : w.active ? "" : " (off)");
                if (m.player != null) t.append(String.format(Locale.ROOT, " | at %.1f %.1f %.1f", m.player.getX(), m.player.getY(), m.player.getZ()));
                done.complete(t.toString());
                return;
            }
            default -> { done.complete("unknown order"); return; }
        }
        done.complete("ok");
    }

    private static void press(Screen s, double x, double y) {
        MouseButtonEvent e = new MouseButtonEvent(x, y, new MouseButtonInfo(1, 0));
        s.mouseClicked(e, false);
        s.mouseReleased(e);
    }

    private static List<AbstractWidget> widgets(ContainerEventHandler s) {
        List<AbstractWidget> l = new ArrayList<>();
        if (s != null) for (GuiEventListener g : s.children()) {
            if (g instanceof AbstractWidget w && !(g instanceof ContainerEventHandler)) l.add(w);
            else if (g instanceof ContainerEventHandler c) l.addAll(widgets(c));
        }
        return l;
    }

    private static List<EditBox> boxes(Screen s) {
        return Arrays.asList(widgets(s).stream().filter(EditBox.class::isInstance).toArray(EditBox[]::new));
    }
}
