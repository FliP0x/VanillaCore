package light;

import com.destroystokyo.paper.profile.*;
import com.google.gson.*;
import java.net.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.concurrent.*;
import org.bukkit.profile.PlayerTextures;

/** Who somebody is, and what they look like. */
@SuppressWarnings({"deprecation", "removal"})
final class Profiles implements PlayerProfile {
    private UUID id; private String name; private final Map<String, ProfileProperty> props = new LinkedHashMap<>();
    static PlayerProfile make(UUID id, String name) { var p = new Profiles(); p.id = id; p.name = name; return p; }
    static PlayerProfile read(Object o) {
        var p = new Profiles(); if (o instanceof String s) { p.name = s; return p; }
        var t = (Tag) o; p.id = t.get("id") == null ? null : Nbt.uuid(t.get("id")); p.name = t.str("name");
        for (var x : t.list("properties")) if (x instanceof Tag y && y.str("name") != null) p.setProperty(new ProfileProperty(y.str("name"), y.str("value"), y.str("signature"))); return p;
    }
    static Tag tag(org.bukkit.profile.PlayerProfile p) {
        var q = p instanceof Profiles o ? o : (Profiles) deserialize(((PlayerProfile) p).serialize()); var l = new ArrayList<>(); for (var x : q.props.values()) l.add(new Tag().with("name", x.getName()).with("value", x.getValue()).with("signature", x.getSignature()));
        return new Tag().with("name", q.name == null || q.name.isEmpty() ? null : q.name).with("id", q.id == null ? null : Nbt.ints(q.id)).with("properties", l);
    }
    public UUID getId() { return id; } public UUID getUniqueId() { return id; } public UUID setId(UUID u) { var o = id; id = u; return o; } public String getName() { return name; } public String setName(String s) { var o = name; name = s; return o; }
    public Set<ProfileProperty> getProperties() { return new AbstractSet<>() { public Iterator<ProfileProperty> iterator() { return props.values().iterator(); } public int size() { return props.size(); } @Override public boolean add(ProfileProperty p) { return props.put(p.getName(), p) == null; } }; }
    public boolean hasProperty(String s) { return props.containsKey(s); } public void setProperty(ProfileProperty p) { props.put(p.getName(), p); } public void setProperties(Collection<ProfileProperty> l) { l.forEach(this::setProperty); } public boolean removeProperty(String s) { return props.remove(s) != null; } public void clearProperties() { props.clear(); }
    public boolean isComplete() { return id != null && name != null && !name.isEmpty(); }
    public boolean completeFromCache() { return completeFromCache(false); } public boolean completeFromCache(boolean online) { return completeFromCache(true, online); }
    public boolean completeFromCache(boolean lookup, boolean online) {
        if (isComplete()) return true;
        for (var e : People.known().entrySet()) if (id == null ? e.getValue().equalsIgnoreCase(name) : e.getKey().equals(id)) { id = e.getKey(); name = e.getValue(); }
        return isComplete();
    }
    public boolean complete(boolean textures) { return complete(textures, true); }
    public boolean complete(boolean textures, boolean online) {
        completeFromCache(); if (id != null && People.here.contains(id) && textures && !hasTextures()) props.putAll(((Profiles) People.all.get(id).getPlayerProfile()).props);
        if (!online || isComplete() && (!textures || hasTextures())) return isComplete();
        // Mojang knows the rest, as with Paper.
        try {
            if (id == null && name != null) { var o = web("https://api.minecraftservices.com/minecraft/profile/lookup/name/" + URLEncoder.encode(name, StandardCharsets.UTF_8)); if (o != null) { id = dashes(o.get("id").getAsString()); name = o.get("name").getAsString(); } }
            if (id != null && id.version() == 4 && (textures || name == null)) { var o = web("https://sessionserver.mojang.com/session/minecraft/profile/" + id.toString().replace("-", "") + "?unsigned=false"); if (o != null) { name = o.get("name").getAsString(); for (var x : o.getAsJsonArray("properties")) { var y = x.getAsJsonObject(); setProperty(new ProfileProperty(y.get("name").getAsString(), y.get("value").getAsString(), y.has("signature") ? y.get("signature").getAsString() : null)); } } }
        } catch (java.io.IOException | RuntimeException e) { }
        return isComplete();
    }
    private static UUID dashes(String s) { return UUID.fromString(s.replaceFirst("(.{8})(.{4})(.{4})(.{4})(.{12})", "$1-$2-$3-$4-$5")); }
    private static JsonObject web(String u) throws java.io.IOException { var c = (HttpURLConnection) URI.create(u).toURL().openConnection(); c.setConnectTimeout(5000); c.setReadTimeout(5000); if (c.getResponseCode() != 200) return null; try (var in = c.getInputStream()) { return JsonParser.parseString(new String(in.readAllBytes(), StandardCharsets.UTF_8)).getAsJsonObject(); } }
    public CompletableFuture<PlayerProfile> update() { var c = (PlayerProfile) clone(); return CompletableFuture.supplyAsync(() -> { c.complete(true); return c; }, Tasks.pool); }
    public PlayerProfile clone() { var p = new Profiles(); p.id = id; p.name = name; p.props.putAll(props); return p; }
    public Map<String, Object> serialize() { var m = new LinkedHashMap<String, Object>(); if (id != null) m.put("uniqueId", id.toString()); if (name != null) m.put("name", name); if (!props.isEmpty()) m.put("properties", props.values().stream().map(p -> { var x = new LinkedHashMap<String, Object>(); x.put("name", p.getName()); x.put("value", p.getValue()); if (p.getSignature() != null) x.put("signature", p.getSignature()); return x; }).toList()); return m; }
    public static PlayerProfile deserialize(Map<String, Object> m) { var p = make(m.get("uniqueId") == null ? null : UUID.fromString(m.get("uniqueId").toString()), (String) m.get("name")); if (m.get("properties") instanceof List<?> l) for (var x : l) { var y = (Map<?, ?>) x; p.setProperty(new ProfileProperty((String) y.get("name"), (String) y.get("value"), (String) y.get("signature"))); } return p; }
    @Override public boolean equals(Object o) { return o instanceof Profiles p && Objects.equals(id, p.id) && Objects.equals(name, p.name) && props.equals(p.props); } @Override public int hashCode() { return Objects.hash(id, name); } @Override public String toString() { return "CraftPlayerProfile[id=" + id + ", name=" + name + "]"; }

    private JsonObject look() { var p = props.get("textures"); try { return p == null ? null : JsonParser.parseString(new String(Base64.getDecoder().decode(p.getValue()), StandardCharsets.UTF_8)).getAsJsonObject(); } catch (RuntimeException e) { return null; } }
    public PlayerTextures getTextures() { var l = new Look(); var o = look(); l.signed = props.get("textures") != null && props.get("textures").isSigned(); if (o != null) { if (o.has("timestamp")) l.time = o.get("timestamp").getAsLong(); if (o.has("textures")) { var t = o.getAsJsonObject("textures"); l.skin = url(t, "SKIN"); l.cape = url(t, "CAPE"); if (l.skin != null && t.getAsJsonObject("SKIN").has("metadata")) l.model = PlayerTextures.SkinModel.SLIM; } } return l; }
    private static URL url(JsonObject t, String k) { try { return t.has(k) ? URI.create(t.getAsJsonObject(k).get("url").getAsString()).toURL() : null; } catch (MalformedURLException | RuntimeException e) { return null; } }
    public void setTextures(PlayerTextures p) {
        if (p == null || p.isEmpty()) { props.remove("textures"); return; }
        var t = new JsonObject(); if (p.getSkin() != null) { var s = new JsonObject(); s.addProperty("url", p.getSkin().toString()); if (p.getSkinModel() == PlayerTextures.SkinModel.SLIM) { var m = new JsonObject(); m.addProperty("model", "slim"); s.add("metadata", m); } t.add("SKIN", s); } if (p.getCape() != null) { var s = new JsonObject(); s.addProperty("url", p.getCape().toString()); t.add("CAPE", s); }
        var o = new JsonObject(); o.add("textures", t); setProperty(new ProfileProperty("textures", Base64.getEncoder().encodeToString(o.toString().getBytes(StandardCharsets.UTF_8))));
    }
    static final class Look implements PlayerTextures {
        URL skin, cape; SkinModel model = SkinModel.CLASSIC; long time; boolean signed;
        public boolean isEmpty() { return skin == null && cape == null; } public void clear() { skin = cape = null; model = SkinModel.CLASSIC; signed = false; } public URL getSkin() { return skin; } public void setSkin(URL u) { setSkin(u, SkinModel.CLASSIC); } public void setSkin(URL u, SkinModel m) { skin = u; model = u == null || m == null ? SkinModel.CLASSIC : m; signed = false; } public SkinModel getSkinModel() { return model; } public URL getCape() { return cape; } public void setCape(URL u) { cape = u; signed = false; } public long getTimestamp() { return time; } public boolean isSigned() { return signed; }
    }
}
