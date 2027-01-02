package light;

import io.papermc.paper.threadedregions.scheduler.*;
import java.util.*;
import java.util.concurrent.*;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Consumer;
import org.bukkit.*;
import org.bukkit.plugin.*;
import org.bukkit.scheduler.*;

/** Work for later. What has to be done with the server standing still waits for its tick, the rest has its own threads. */
@SuppressWarnings({"deprecation", "removal"})
public final class Tasks implements BukkitScheduler, GlobalRegionScheduler, RegionScheduler {
    static final Tasks one = new Tasks();
    static final AtomicInteger ids = new AtomicInteger(1), threads = new AtomicInteger();
    static final ExecutorService pool = Executors.newCachedThreadPool(r -> { var t = new Thread(r, "Craft Scheduler Thread - " + threads.incrementAndGet()); t.setDaemon(true); return t; });
    static final ScheduledExecutorService clock = Executors.newSingleThreadScheduledExecutor(r -> { var t = new Thread(r, "Light clock"); t.setDaemon(true); return t; });
    static final Map<Integer, Task> all = new ConcurrentHashMap<>();
    /** What somebody keeps who dies, until they are back. */
    static final Map<UUID, List<org.bukkit.inventory.ItemStack>> keeps = new ConcurrentHashMap<>();
    private static final Queue<Task> fresh = new ConcurrentLinkedQueue<>();
    private static final PriorityQueue<Task> due = new PriorityQueue<>(Comparator.<Task>comparingLong(t -> t.at).thenComparingInt(t -> t.id));
    private static volatile boolean ticking; private static volatile long now, seen = System.nanoTime(); private static long alarm = Long.MAX_VALUE;
    static int tick() { return (int) (now + (System.nanoTime() - seen) / 50_000_000); }
    static void stop() { clock.shutdownNow(); pool.shutdownNow(); }

    static final class Task implements BukkitTask {
        final int id = ids.getAndIncrement(); final Plugin p; final Consumer<Task> what; final boolean sync; long wait, every, at; volatile boolean over, running; Future<?> ring; final Beings.Being on; final Runnable gone; ScheduledTask folia;
        final Set<Thread> on_ = ConcurrentHashMap.newKeySet();
        Task(Plugin p, Consumer<Task> w, long wait, long every, boolean sync, Beings.Being on, Runnable gone) { this.p = p; what = Objects.requireNonNull(w, "Task cannot be null"); this.wait = wait; this.every = every; this.sync = sync; this.on = on; this.gone = gone; }
        public int getTaskId() { return id; } public Plugin getOwner() { return p; } public boolean isSync() { return sync; } public boolean isCancelled() { return over; }
        public void cancel() { over = true; all.remove(id); if (ring != null) ring.cancel(false); }
        void run() {
            if (over) return; if (every <= 0 && sync) all.remove(id);
            if (on != null && on.gone()) { cancel(); if (gone != null) gone.run(); return; }
            running = true; on_.add(Thread.currentThread());
            try { what.accept(this); } catch (Throwable t) { Light.trouble(p, t); }
            finally { on_.remove(Thread.currentThread()); running = !on_.isEmpty(); if (every <= 0) { over = !sync || over; all.remove(id); } }
        }
        ScheduledTask folia() { if (folia == null) folia = new Folia(this); return folia; }
    }
    static final class Folia implements ScheduledTask {
        final Task t; Folia(Task t) { this.t = t; }
        public Plugin getOwningPlugin() { return t.p; } public boolean isRepeatingTask() { return t.every > 0; } public ExecutionState getExecutionState() { return t.over ? ExecutionState.CANCELLED : t.running ? ExecutionState.RUNNING : all.containsKey(t.id) ? ExecutionState.IDLE : ExecutionState.FINISHED; }
        public CancelledState cancel() { if (t.over) return CancelledState.CANCELLED_ALREADY; if (!all.containsKey(t.id) && !t.running) return CancelledState.ALREADY_EXECUTED; boolean r = t.running; t.cancel(); return r && t.every <= 0 ? CancelledState.RUNNING : r ? CancelledState.NEXT_RUNS_CANCELLED : CancelledState.CANCELLED_BY_CALLER; }
    }
    static Task go(Plugin p, Consumer<Task> w, long wait, long every, boolean sync) { return go(p, w, wait, every, sync, null, null); }
    static Task go(Plugin p, Consumer<Task> w, long wait, long every, boolean sync, Beings.Being on, Runnable gone) {
        Objects.requireNonNull(p, "Plugin cannot be null"); if (!p.isEnabled()) throw new IllegalPluginAccessException("Plugin attempted to register task while disabled");
        var t = new Task(p, w, wait, every, sync, on, gone); all.put(t.id, t);
        if (!sync) return async(t, Math.max(0, wait) * 50, Math.max(0, every) * 50);
        if (ticking && Thread.currentThread() == Light.main) { t.at = now + Math.max(1, wait); due.add(t); } else { boolean first = fresh.isEmpty(); fresh.add(t); if (first) Light.send(2, new Light.Pack()); }
        return t;
    }
    /** One of our own, every tick. */
    static Task own(Runnable r) { var t = new Task(null, x -> r.run(), 1, 1, true, null, null); boolean first = fresh.isEmpty(); fresh.add(t); if (first && !ticking) Light.send(2, new Light.Pack()); return t; }
    static Task async(Task t, long wait, long every) {
        Runnable r = () -> { if (!t.over) pool.execute(t::run); };
        if (every > 0) t.ring = clock.scheduleAtFixedRate(r, wait, every, TimeUnit.MILLISECONDS); else if (wait > 0) t.ring = clock.schedule(r, wait, TimeUnit.MILLISECONDS); else pool.execute(t::run);
        return t;
    }
    private static final Queue<Runnable> asked = new ConcurrentLinkedQueue<>();
    /** Something of nobody's, the next time the server comes by. */
    static void soon(Runnable r) { boolean first = asked.isEmpty(); asked.add(r); if (first) Light.send(2, new Light.Pack()); }
    /** The server has come by, at its rest. */
    static void ring(long tick) {
        now = tick; seen = System.nanoTime(); ticking = true;
        try {
            for (Runnable r; (r = asked.poll()) != null; ) try { r.run(); } catch (Throwable t) { Light.trouble(null, t); }
            for (Task t; (t = fresh.poll()) != null; ) { t.at = now + Math.max(0, t.wait - 1); due.add(t); }
            while (!due.isEmpty() && due.peek().at <= now) { var t = due.poll(); if (t.over) continue; t.run(); if (!t.over && t.every > 0) { t.at = now + t.every; due.add(t); } }
            while (!due.isEmpty() && due.peek().over) due.poll();
            if (alarm <= now) alarm = Long.MAX_VALUE;
            if (!due.isEmpty() && due.peek().at < alarm) { alarm = due.peek().at; Light.ask(Light.AFTER, p -> p.i32((int) Math.min(alarm - now, 1 << 30)).bool(false).str("t")); }
            Worlds.arrived(); if (!Worlds.wanted.isEmpty()) { alarm = now + 1; Light.ask(Light.AFTER, p -> p.i32(1).bool(false).str("t")); }
        } finally { ticking = false; }
    }
    /** What plugins do beside everything else, such as saving, gets a moment to end before they are turned off. */
    static void settle() {
        long until = System.nanoTime() + 1_000_000_000;
        while (System.nanoTime() < until && all.values().stream().anyMatch(t -> !t.sync && !t.over && t.every <= 0 && t.wait <= 0)) Light.rest();
    }
    static void cancel(Plugin p) { all.values().forEach(t -> { if (t.p == p) t.cancel(); }); }

    // ---- Bukkit ----
    private static Consumer<Task> f(Runnable r) { Objects.requireNonNull(r, "Runnable cannot be null"); return t -> r.run(); } private static Consumer<Task> g(Consumer<? super BukkitTask> c) { return c::accept; } private static long e(long n) { return n < 0 ? -1 : Math.max(1, n); }
    public BukkitTask runTask(Plugin p, Runnable r) { return go(p, f(r), 0, -1, true); } public void runTask(Plugin p, Consumer<? super BukkitTask> c) { go(p, g(c), 0, -1, true); } public BukkitTask runTask(Plugin p, BukkitRunnable r) { return r.runTask(p); }
    public BukkitTask runTaskAsynchronously(Plugin p, Runnable r) { return go(p, f(r), 0, -1, false); } public void runTaskAsynchronously(Plugin p, Consumer<? super BukkitTask> c) { go(p, g(c), 0, -1, false); } public BukkitTask runTaskAsynchronously(Plugin p, BukkitRunnable r) { return r.runTaskAsynchronously(p); }
    public BukkitTask runTaskLater(Plugin p, Runnable r, long n) { return go(p, f(r), n, -1, true); } public void runTaskLater(Plugin p, Consumer<? super BukkitTask> c, long n) { go(p, g(c), n, -1, true); } public BukkitTask runTaskLater(Plugin p, BukkitRunnable r, long n) { return r.runTaskLater(p, n); }
    public BukkitTask runTaskLaterAsynchronously(Plugin p, Runnable r, long n) { return go(p, f(r), n, -1, false); } public void runTaskLaterAsynchronously(Plugin p, Consumer<? super BukkitTask> c, long n) { go(p, g(c), n, -1, false); } public BukkitTask runTaskLaterAsynchronously(Plugin p, BukkitRunnable r, long n) { return r.runTaskLaterAsynchronously(p, n); }
    public BukkitTask runTaskTimer(Plugin p, Runnable r, long n, long k) { return go(p, f(r), n, e(k), true); } public void runTaskTimer(Plugin p, Consumer<? super BukkitTask> c, long n, long k) { go(p, g(c), n, e(k), true); } public BukkitTask runTaskTimer(Plugin p, BukkitRunnable r, long n, long k) { return r.runTaskTimer(p, n, k); }
    public BukkitTask runTaskTimerAsynchronously(Plugin p, Runnable r, long n, long k) { return go(p, f(r), n, e(k), false); } public void runTaskTimerAsynchronously(Plugin p, Consumer<? super BukkitTask> c, long n, long k) { go(p, g(c), n, e(k), false); } public BukkitTask runTaskTimerAsynchronously(Plugin p, BukkitRunnable r, long n, long k) { return r.runTaskTimerAsynchronously(p, n, k); }
    public int scheduleSyncDelayedTask(Plugin p, Runnable r, long n) { return runTaskLater(p, r, n).getTaskId(); } public int scheduleSyncDelayedTask(Plugin p, BukkitRunnable r, long n) { return r.runTaskLater(p, n).getTaskId(); } public int scheduleSyncDelayedTask(Plugin p, Runnable r) { return runTask(p, r).getTaskId(); } public int scheduleSyncDelayedTask(Plugin p, BukkitRunnable r) { return r.runTask(p).getTaskId(); } public int scheduleSyncRepeatingTask(Plugin p, Runnable r, long n, long k) { return runTaskTimer(p, r, n, k).getTaskId(); } public int scheduleSyncRepeatingTask(Plugin p, BukkitRunnable r, long n, long k) { return r.runTaskTimer(p, n, k).getTaskId(); }
    public int scheduleAsyncDelayedTask(Plugin p, Runnable r, long n) { return runTaskLaterAsynchronously(p, r, n).getTaskId(); } public int scheduleAsyncDelayedTask(Plugin p, Runnable r) { return runTaskAsynchronously(p, r).getTaskId(); } public int scheduleAsyncRepeatingTask(Plugin p, Runnable r, long n, long k) { return runTaskTimerAsynchronously(p, r, n, k).getTaskId(); }
    public <T> Future<T> callSyncMethod(Plugin p, Callable<T> c) { var f = new FutureTask<>(c); runTask(p, (Runnable) f); return f; }
    public void cancelTask(int i) { var t = all.get(i); if (t != null) t.cancel(); } public void cancelTasks(Plugin p) { cancel(p); } public boolean isCurrentlyRunning(int i) { var t = all.get(i); return t != null && t.running; } public boolean isQueued(int i) { return all.containsKey(i); }
    public List<BukkitWorker> getActiveWorkers() { var l = new ArrayList<BukkitWorker>(); for (var t : all.values()) if (!t.sync) for (var th : t.on_) l.add(new BukkitWorker() { public int getTaskId() { return t.id; } public Plugin getOwner() { return t.p; } public Thread getThread() { return th; } }); return l; }
    public List<BukkitTask> getPendingTasks() { return new ArrayList<>(all.values()); } public Executor getMainThreadExecutor(Plugin p) { return r -> runTask(p, r); }

    // ---- Folia ----
    private static Consumer<Task> h(Consumer<ScheduledTask> c) { return t -> c.accept(t.folia()); }
    public void execute(Plugin p, Runnable r) { runTask(p, r); } public ScheduledTask run(Plugin p, Consumer<ScheduledTask> c) { return go(p, h(c), 1, -1, true).folia(); } public ScheduledTask runDelayed(Plugin p, Consumer<ScheduledTask> c, long n) { return go(p, h(c), n, -1, true).folia(); } public ScheduledTask runAtFixedRate(Plugin p, Consumer<ScheduledTask> c, long n, long k) { return go(p, h(c), n, k, true).folia(); }
    public void execute(Plugin p, World w, int x, int z, Runnable r) { execute(p, r); } public ScheduledTask run(Plugin p, World w, int x, int z, Consumer<ScheduledTask> c) { return run(p, c); } public ScheduledTask runDelayed(Plugin p, World w, int x, int z, Consumer<ScheduledTask> c, long n) { return runDelayed(p, c, n); } public ScheduledTask runAtFixedRate(Plugin p, World w, int x, int z, Consumer<ScheduledTask> c, long n, long k) { return runAtFixedRate(p, c, n, k); }
    static EntityScheduler entity(Beings.Being b) {
        return new EntityScheduler() {
            private ScheduledTask go(Plugin p, Consumer<Task> c, Runnable gone, long n, long k) { return b.gone() ? null : Tasks.go(p, c, n, k, true, b, gone).folia(); }
            public boolean execute(Plugin p, Runnable r, Runnable gone, long n) { return go(p, t -> r.run(), gone, n, -1) != null; } public ScheduledTask run(Plugin p, Consumer<ScheduledTask> c, Runnable gone) { return go(p, h(c), gone, 1, -1); } public ScheduledTask runDelayed(Plugin p, Consumer<ScheduledTask> c, Runnable gone, long n) { return go(p, h(c), gone, n, -1); } public ScheduledTask runAtFixedRate(Plugin p, Consumer<ScheduledTask> c, Runnable gone, long n, long k) { return go(p, h(c), gone, n, k); }
        };
    }
    static final AsyncScheduler async = new AsyncScheduler() {
        private ScheduledTask go(Plugin p, Consumer<ScheduledTask> c, long n, long k) { var t = new Task(p, h(c), 0, k, false, null, null); all.put(t.id, t); return Tasks.async(t, n, k).folia(); }
        public ScheduledTask runNow(Plugin p, Consumer<ScheduledTask> c) { return go(p, c, 0, 0); } public ScheduledTask runDelayed(Plugin p, Consumer<ScheduledTask> c, long n, TimeUnit u) { return go(p, c, u.toMillis(n), 0); } public ScheduledTask runAtFixedRate(Plugin p, Consumer<ScheduledTask> c, long n, long k, TimeUnit u) { return go(p, c, u.toMillis(n), Math.max(1, u.toMillis(k))); } public void cancelTasks(Plugin p) { cancel(p); }
    };
}
