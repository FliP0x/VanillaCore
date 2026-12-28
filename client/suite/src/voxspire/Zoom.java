package voxspire;

import net.minecraft.client.Minecraft;

/** Looking closer while a key is held. The mouse wheel changes how close. */
public final class Zoom {
    private static final double LEAST = 1.5, MOST = 40, USUAL = 4;
    private static double wanted = USUAL, now = 1;
    private static long last;

    private Zoom() {}

    static boolean held() {
        var m = Minecraft.getInstance();
        return Suite.settings != null && Suite.settings.zooming && Suite.zoom != null && Suite.zoom.isDown() && m.player != null && m.gui.screen() == null;
    }

    /** Turned by the wheel. Returns whether the wheel was meant for this. */
    public static boolean wheel(double by) {
        if (!held()) return false;
        wanted = Math.clamp(wanted * Math.pow(1.25, Math.signum(by)), LEAST, MOST);
        return true;
    }

    /** How much closer everything is in this frame. */
    public static float factor() {
        long t = System.nanoTime();
        double passed = Math.min((t - last) / 1e9, .1);
        last = t;
        double to = held() ? wanted : 1;
        if (to == 1) wanted = USUAL;
        // The same speed at any number of frames.
        now += (to - now) * (1 - Math.exp(-passed * 22));
        if (Math.abs(now - to) < .01) now = to;
        return (float) now;
    }

    /** What the mouse still moves the view by. */
    public static double calm() {
        return held() ? 1 / Math.max(1, now) : 1;
    }
}
