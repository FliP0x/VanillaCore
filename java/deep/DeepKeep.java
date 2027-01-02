package light;

import java.util.*;
import net.minecraft.nbt.CompoundTag;
import org.bukkit.NamespacedKey;
import org.bukkit.craftbukkit.persistence.*;
import org.bukkit.persistence.*;

/** What plugins keep with somebody, for those that ask for Paper's own class. */
@SuppressWarnings({"unchecked", "rawtypes"})
final class DeepKeep extends CraftPersistentDataContainer implements Kept {
    private static final CraftPersistentDataTypeRegistry types = new CraftPersistentDataTypeRegistry();
    private final Keep k; DeepKeep(Keep k) { super(types); this.k = k; }
    public Keep keep() { return k; }
    @Override public <P, C> void set(NamespacedKey n, PersistentDataType<P, C> t, C v) { k.set(n, t, v); } @Override public void remove(NamespacedKey n) { k.remove(n); } @Override public <P, C> C get(NamespacedKey n, PersistentDataType<P, C> t) { return (C) k.get(n, t); } @Override public <P, C> C getOrDefault(NamespacedKey n, PersistentDataType<P, C> t, C or) { return (C) k.getOrDefault(n, t, or); }
    @Override public <P, C> boolean has(NamespacedKey n, PersistentDataType<P, C> t) { return k.has(n, t); } @Override public boolean has(NamespacedKey n) { return k.has(n); } @Override public Set<NamespacedKey> getKeys() { return k.getKeys(); } @Override public boolean isEmpty() { return k.isEmpty(); } @Override public int getSize() { return k.getSize(); }
    @Override public void copyTo(PersistentDataContainer c, boolean over) { k.copyTo(c, over); } @Override public PersistentDataAdapterContext getAdapterContext() { return k; } @Override public byte[] serializeToBytes() { return k.serializeToBytes(); } @Override public void readFromBytes(byte[] d, boolean clear) { k.readFromBytes(d, clear); }
    @Override public void clear() { synchronized (k) { k.t.clear(); } k.touched(); } @Override public boolean equals(Object o) { return k.equals(o); } @Override public int hashCode() { return k.hashCode(); }
    @Override public CompoundTag toTagCompound() { synchronized (k) { return Deep.nbt(k.t); } } @Override public net.minecraft.nbt.Tag getTag(String n) { return toTagCompound().get(n); } @Override public Map<String, net.minecraft.nbt.Tag> getRaw() { var m = new HashMap<String, net.minecraft.nbt.Tag>(); var t = toTagCompound(); for (var n : t.keySet()) m.put(n, t.get(n)); return m; } @Override public Map<String, net.minecraft.nbt.Tag> getTagsCloned() { return getRaw(); }
    @Override public void put(String n, net.minecraft.nbt.Tag t) { var c = new CompoundTag(); c.put(n, t); putAll(c); } @Override public void putAll(Map<String, net.minecraft.nbt.Tag> m) { var c = new CompoundTag(); m.forEach(c::put); putAll(c); } @Override public void putAll(CompoundTag c) { synchronized (k) { k.t.putAll(Deep.nbt(c)); } k.touched(); } @Override public String serialize() { return toTagCompound().toString(); }
}
