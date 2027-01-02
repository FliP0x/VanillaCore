package light;

import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import net.minecraft.core.Holder;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.world.Container;
import net.minecraft.world.effect.*;
import net.minecraft.world.entity.*;
import net.minecraft.world.entity.ai.attributes.Attribute;
import net.minecraft.world.item.ItemStack;
import org.bukkit.Location;
import org.bukkit.craftbukkit.CraftEquipmentSlot;
import org.bukkit.craftbukkit.entity.CraftHumanEntity;
import org.bukkit.entity.HumanEntity;
import org.bukkit.inventory.InventoryHolder;

/** What plugins change in Mojang's objects themselves is found by comparing, and told to Voxspire. */
abstract class DeepBack {
    // Those that a plugin may have changed since it was looked at last.
    private static final Set<DeepBack> lent = new LinkedHashSet<>(); private static final Map<Object, DeepBack> all = new ConcurrentHashMap<>(); private static boolean busy; private static long swept;
    private static boolean mine() { return Thread.currentThread() == Light.main; }
    static boolean busy() { return busy; }
    void lend() { if (!busy && mine()) lent.add(this); }
    /** Somebody a plugin had from before. From now on it is kept up to date. */
    static void touch(Beings.Being b, Entity e) { if (busy || b.draft != null || Deep.quiet() || !mine()) return; var x = all.get(b.id); if (x == null || x.whose() != e) return; x.lend(); if (x instanceof Something s) s.kept = true; }
    /** Tells what has changed. */
    abstract void look();
    void now() { if (busy || !mine() || !lent.contains(this)) return; run(this); }
    private static void run(DeepBack b) { busy = true; try { b.look(); } finally { busy = false; } }
    /** Before somebody's things are looked up in another way. */
    static void of(Object who) { if (lent.isEmpty() || busy) return; var b = all.get(who); if (b != null) b.now(); }
    /** After a plugin has done something. Players it may have kept from before are looked at once in a tick. */
    static void end() {
        if (busy || !Light.called || !mine()) return;
        if (!lent.isEmpty()) { var l = List.copyOf(lent); for (var b : l) try { run(b); } catch (Throwable t) { Light.trouble(null, t); } lent.clear(); }
        long t = System.nanoTime(); if (t - swept < 45_000_000) return; swept = t;
        for (var b : all.values()) if (b instanceof Somebody s) { if (People.here.contains(s.p.id)) try { run(b); } catch (Throwable x) { Light.trouble(null, x); } else all.remove(s.p.id, s); } else if (b instanceof Something s) { if (s.e.isRemoved() || s.kept && s.b.gone()) all.remove(s.b.id, s); else if (s.kept) Deep.entity(s.b); }
        if (all.size() > 5000) all.values().removeIf(b -> !(b instanceof Somebody));
    }
    static DeepBack on(Beings.Being b, Entity e) { return all.compute(b.id, (k, had) -> had != null && had.whose() == e ? had : b instanceof People.Someone p ? new Somebody(p, (DeepPlayer) e) : new Something(b, e)); }
    abstract Object whose();
    /** Everything is as Voxspire has it. */
    abstract void fresh();

    static Tag effects(Map<Holder<MobEffect>, MobEffectInstance> had, Map<Holder<MobEffect>, MobEffectInstance> now, Tag t) {
        var l = new ArrayList<Object>(); for (var k : had.keySet()) if (!now.containsKey(k)) l.add(new Tag().with("id", k.getRegisteredName()).with("duration", 0));
        now.forEach((k, e) -> { if (!e.equals(had.get(k))) l.add(new Tag().with("id", k.getRegisteredName()).with("duration", e.getDuration()).with("amplifier", e.getAmplifier()).with("ambient", e.isAmbient()).with("show_particles", e.isVisible())); });
        if (!l.isEmpty()) t.with("effects", l); return t;
    }
    static Map<Holder<Attribute>, Double> bases(LivingEntity e) { var m = new HashMap<Holder<Attribute>, Double>(); for (var a : e.getAttributes().getSyncableAttributes()) m.put(a.getAttribute(), a.getBaseValue()); return m; }
    static void bases(Map<Holder<Attribute>, Double> had, LivingEntity e, Tag t) { var a = new Tag(); bases(e).forEach((k, v) -> { if (!v.equals(had.get(k))) a.with(k.unwrapKey().get().identifier().getPath(), v); }); if (!a.isEmpty()) t.with("attrs", a); }
    static List<Object> floats(float... f) { var l = new ArrayList<Object>(); for (var x : f) l.add(x); return l; } static List<Object> doubles(net.minecraft.world.phys.Vec3 v) { return new ArrayList<>(List.of(v.x, v.y, v.z)); }

    /** A player. This one is looked at often, so without writing anything down. */
    static final class Somebody extends DeepBack {
        final People.Someone p; final DeepPlayer e; private final ItemStack[] bag, box; private float health, soft, full, tired, exp, absorbs, walk, fly; private int food, level, total, slot, fire, air; private boolean mayfly, flying, unseen; private net.minecraft.world.phys.Vec3 at, goes; private Object mode; private Map<Holder<MobEffect>, MobEffectInstance> effects = Map.of(); private Map<Holder<Attribute>, Double> bases = Map.of(); private boolean there;
        Somebody(People.Someone p, DeepPlayer e) { this.p = p; this.e = e; bag = new ItemStack[e.getInventory().getContainerSize()]; box = new ItemStack[e.getEnderChestInventory().getContainerSize()]; }
        Object whose() { return e; }
        private static void copy(Container c, ItemStack[] to) { for (int i = 0; i < to.length; i++) to[i] = c.getItem(i).copy(); }
        void fresh() {
            copy(e.getInventory(), bag); copy(e.getEnderChestInventory(), box); health = e.getHealth(); food = e.getFoodData().getFoodLevel(); full = e.getFoodData().getSaturationLevel(); tired = e.getFoodData().exhaustionLevel; exp = e.experienceProgress; level = e.experienceLevel; total = e.totalExperience; slot = e.getInventory().getSelectedSlot(); absorbs = e.getAbsorptionAmount();
            fire = e.getRemainingFireTicks(); air = e.getAirSupply(); var a = e.getAbilities(); mayfly = a.mayfly; flying = a.flying; walk = a.getWalkingSpeed(); fly = a.getFlyingSpeed(); unseen = e.isInvisible(); at = e.position(); goes = e.getDeltaMovement(); mode = e.gameMode.getGameModeForPlayer(); var m = new HashMap<Holder<MobEffect>, MobEffectInstance>(); e.getActiveEffectsMap().forEach((k, v) -> m.put(k, new MobEffectInstance(v))); effects = m; bases = bases(e); there = true;
        }
        private static boolean items(Container c, ItemStack[] had, java.util.function.BiConsumer<Integer, Thing> to) { boolean any = false; for (int i = 0; i < had.length; i++) { var s = c.getItem(i); if (ItemStack.matches(s, had[i])) continue; had[i] = s.copy(); var t = Deep.item(s); to.accept(i, t.isEmpty() ? null : t); any = true; } return any; }
        void look() {
            if (System.getenv("DEBUG_BACK") != null) System.err.println("LOOK " + there + " " + e.getInventory().getItem(3) + " had " + bag[3] + " " + e.getActiveEffectsMap() + " had " + effects);
            if (!there) return; var t = new Tag(); var a = e.getAbilities(); var f = e.getFoodData();
            if (e.gameMode.getGameModeForPlayer() != mode) t.with("mode", e.gameMode.getGameModeForPlayer().getName());
            if (e.getHealth() != health) t.with("Health", e.getHealth()); if (f.getFoodLevel() != food) t.with("food", f.getFoodLevel()); if (f.getSaturationLevel() != full) t.with("saturation", f.getSaturationLevel()); if (f.exhaustionLevel != tired) t.with("exhaustion", f.exhaustionLevel);
            if (e.experienceLevel != level) t.with("level", e.experienceLevel); if (e.experienceProgress != exp) t.with("exp", e.experienceProgress); if (e.totalExperience != total) t.with("total", e.totalExperience); if (e.getInventory().getSelectedSlot() != slot) t.with("slot", e.getInventory().getSelectedSlot()); if (e.getAbsorptionAmount() != absorbs) t.with("absorption", e.getAbsorptionAmount());
            if (e.getRemainingFireTicks() != fire) t.with("Fire", (short) e.getRemainingFireTicks()); if (e.getAirSupply() != air) t.with("Air", (short) e.getAirSupply()); if (a.mayfly != mayfly) t.with("mayfly", a.mayfly); if (a.flying != flying) t.with("flying", a.flying); if (a.getWalkingSpeed() != walk) t.with("walk", a.getWalkingSpeed()); if (a.getFlyingSpeed() != fly) t.with("fly", a.getFlyingSpeed()); if (e.isInvisible() != unseen) t.with("invisible", e.isInvisible());
            if (!e.getDeltaMovement().equals(goes)) t.with("Motion", doubles(e.getDeltaMovement())); effects(effects, e.getActiveEffectsMap(), t); bases(bases, e, t);
            boolean moved = !e.position().equals(at), any = items(e.getInventory(), bag, new Bags.OfPlayer(p)::put) | items(e.getEnderChestInventory(), box, new Bags.Ender(p)::put);
            if (t.isEmpty() && !moved && !any) return; if (!t.isEmpty()) p.change(t); if (moved) p.teleport(new Location(p.getWorld(), e.getX(), e.getY(), e.getZ(), e.getYRot(), e.getXRot())); fresh();
        }
    }
    /** Something else that is alive or lies about. All that Mojang would write down of it counts. */
    static final class Something extends DeepBack {
        final Beings.Being b; final Entity e; boolean kept; private CompoundTag had; private Map<Holder<MobEffect>, MobEffectInstance> effects = Map.of(); private Map<Holder<Attribute>, Double> bases = Map.of();
        Something(Beings.Being b, Entity e) { this.b = b; this.e = e; } Object whose() { return e; }
        private CompoundTag write() { var o = net.minecraft.world.level.storage.TagValueOutput.createWithContext(net.minecraft.util.ProblemReporter.DISCARDING, Deep.all); e.saveWithoutId(o); return o.buildResult(); }
        void fresh() { had = write(); if (e instanceof LivingEntity l) { var m = new HashMap<Holder<MobEffect>, MobEffectInstance>(); l.getActiveEffectsMap().forEach((k, v) -> m.put(k, new MobEffectInstance(v))); effects = m; bases = bases(l); } }
        void look() {
            if (had == null || e.isRemoved()) return; var is = write(); if (is.equals(had)) return; var t = new Tag(); var l = e instanceof LivingEntity x ? x : null;
            var news = Deep.nbt(is); for (var k : is.keySet()) if (!Objects.equals(is.get(k), had.get(k)) && !NOT.contains(k)) t.with(k, news.get(k)); for (var k : had.keySet()) if (!is.contains(k) && !NOT.contains(k)) t.with(k, (byte) 0);
            if (!Objects.equals(is.get("AbsorptionAmount"), had.get("AbsorptionAmount"))) t.with("absorption", l.getAbsorptionAmount()); if (l != null) { effects(effects, l.getActiveEffectsMap(), t); bases(bases, l, t); }
            boolean moved = !Objects.equals(is.get("Pos"), had.get("Pos")) || !Objects.equals(is.get("Rotation"), had.get("Rotation")); var worn = l == null || Objects.equals(is.get("equipment"), had.get("equipment")) ? null : new Bags.Worn(b);
            had = is; if (!t.isEmpty()) b.change(t); if (worn != null) for (int i = 0; i < Bags.Worn.WORN.length; i++) { var s = Deep.item(l.getItemBySlot(CraftEquipmentSlot.getNMS(Bags.Worn.WORN[i]))); var o = worn.get(i); if (!Objects.equals(s.isEmpty() ? null : s, o == null || o.isEmpty() ? null : o)) worn.put(i, s.isEmpty() ? null : s); }
            if (moved) b.teleport(new Location(b.getWorld(), e.getX(), e.getY(), e.getZ(), e.getYRot(), e.getXRot())); fresh();
        }
        private static final Set<String> NOT = Set.of("Pos", "Rotation", "UUID", "Passengers", "equipment", "attributes", "active_effects", "AbsorptionAmount", "WorldUUIDLeast", "WorldUUIDMost", "Bukkit.updateLevel", "Spigot.ticksLived", "Paper.SpawnReason", "BukkitValues", "Paper.Origin", "Paper.OriginWorld", "fall_distance", "OnGround");
    }

    /** One of our inventories, as Mojang's classes see it. */
    static final class Chest extends DeepBack implements Container {
        final Bags.Bag b; private ItemStack[] is, had; private int stamp = -1; Chest(Bags.Bag b) { this.b = b; } Object whose() { return this; }
        private ItemStack[] get() { if (is == null || stamp < Light.now()) { now(); if (is == null || stamp < Light.now()) fresh(); } lend(); return is; }
        void fresh() { int n = b.size(), s = Light.stamp; var a = new ItemStack[n]; had = new ItemStack[n]; for (int i = 0; i < n; i++) { a[i] = Deep.item(b.get(i)); had[i] = a[i].copy(); } is = a; stamp = s; }
        void look() { if (is == null) return; boolean any = false; for (int i = 0; i < is.length; i++) if (!ItemStack.matches(is[i], had[i])) { had[i] = is[i].copy(); var t = Deep.item(is[i]); b.put(i, t.isEmpty() ? null : t); any = true; } if (any) stamp = Light.stamp; }
        public int getContainerSize() { return b.size(); } public boolean isEmpty() { for (var s : get()) if (!s.isEmpty()) return false; return true; } public ItemStack getItem(int i) { var a = get(); return i < 0 || i >= a.length ? ItemStack.EMPTY : a[i]; } public void setItem(int i, ItemStack s) { var a = get(); if (i >= 0 && i < a.length) { a[i] = s; setChanged(); } }
        public ItemStack removeItem(int i, int n) { var s = getItem(i); if (s.isEmpty() || n <= 0) return ItemStack.EMPTY; var r = s.split(n); setChanged(); return r; } public ItemStack removeItemNoUpdate(int i) { var s = getItem(i); setItem(i, ItemStack.EMPTY); return s; } public void clearContent() { for (int i = 0; i < b.size(); i++) setItem(i, ItemStack.EMPTY); }
        public void setChanged() { lend(); now(); } public boolean stillValid(net.minecraft.world.entity.player.Player p) { return true; } public int getMaxStackSize() { return b.most; } public void setMaxStackSize(int n) { b.most = n; } public List<ItemStack> getContents() { return Arrays.asList(get()); }
        public void onOpen(CraftHumanEntity p) { } public void onClose(CraftHumanEntity p) { } public List<HumanEntity> getViewers() { return b.getViewers(); } public InventoryHolder getOwner() { return b.holder(); } public Location getLocation() { return b.getLocation(); }
    }
    /** One item in the hands of a plugin that wants Paper's own class for it. */
    static final class Crafted extends DeepBack {
        final Thing t; final org.bukkit.craftbukkit.inventory.CraftItemStack c; private ItemStack had; Crafted(Thing t) { this.t = t; c = (org.bukkit.craftbukkit.inventory.CraftItemStack) Light.deep.theirs(t); had = Deep.item(t).copy(); } Object whose() { return t; } void fresh() { }
        static org.bukkit.inventory.ItemStack of(Thing t) { var x = new Crafted(t); x.lend(); return x.c; }
        void look() { var now = c.handle == null ? ItemStack.EMPTY : c.handle; if (ItemStack.matches(now, had)) return; had = now.copy(); t.become(Deep.item(now)); }
    }
    /** What lies in a crafting grid, without what comes out of it. */
    static final class Grid extends net.minecraft.world.SimpleContainer implements net.minecraft.world.inventory.CraftingContainer {
        final Chest all; Grid(Chest c) { super(0); all = c; } public int getContainerSize() { return all.getContainerSize() - 1; } public ItemStack getItem(int i) { return all.getItem(i + 1); } public void setItem(int i, ItemStack s) { all.setItem(i + 1, s); } public ItemStack removeItem(int i, int n) { return all.removeItem(i + 1, n); } public ItemStack removeItemNoUpdate(int i) { return all.removeItemNoUpdate(i + 1); } public void setChanged() { all.setChanged(); }
        public boolean isEmpty() { for (var s : getItems()) if (!s.isEmpty()) return false; return true; } public net.minecraft.core.NonNullList<ItemStack> getItems() { var l = net.minecraft.core.NonNullList.withSize(getContainerSize(), ItemStack.EMPTY); for (int i = 0; i < l.size(); i++) l.set(i, getItem(i)); return l; } public List<ItemStack> getContents() { return getItems(); } public void clearContent() { for (int i = 0; i < getContainerSize(); i++) setItem(i, ItemStack.EMPTY); }
        public int getWidth() { return getContainerSize() > 4 ? 3 : 2; } public int getHeight() { return getWidth(); } public void fillStackedContents(net.minecraft.world.entity.player.StackedItemContents c) { for (var s : getItems()) c.accountSimpleStack(s); }
    }
    static Container container(Bags.Bag b) {
        if (b instanceof Bags.OfPlayer o && Deep.entity(o.p) instanceof DeepPlayer e) return e.getInventory(); if (b instanceof Bags.Ender o && Deep.entity(o.p) instanceof DeepPlayer e) return e.getEnderChestInventory();
        if (b.deep == null) { var c = new Chest(b); b.deep = Bags.shape(b.type()) == org.bukkit.inventory.CraftingInventory.class && b.size() > 1 ? new Grid(c) : c; } return (Container) b.deep;
    }
}
