package voxspire.login;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.nio.file.attribute.PosixFilePermissions;
import java.security.GeneralSecurityException;
import java.security.KeyFactory;
import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.security.MessageDigest;
import java.security.PublicKey;
import java.security.Signature;
import java.security.spec.PKCS8EncodedKeySpec;
import java.security.spec.X509EncodedKeySpec;
import java.text.Normalizer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Base64;
import java.util.HexFormat;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.TreeMap;
import javax.crypto.SecretKeyFactory;
import javax.crypto.spec.PBEKeySpec;

/**
 * This computer's keys, one file for each server and player. A file holds the server's public key, so nobody can pose as
 * that server, and a token that changes with every login, so the server notices when two copies of a file are in use.
 */
public final class Vault {
    public static final String CHANNEL = "voxspire:login";
    public static final int VERSION = 2;
    public static final String PREFIX = "voxspire:";
    public static final int SHORTEST_PASSWORD = 8;
    private static final int ROUNDS = 600_000;
    /** What Java writes before the 32 bytes of a public key. */
    private static final byte[] HEAD = HexFormat.of().parseHex("302a300506032b6570032100");

    private final Path folder;

    public Vault(Path folder) {
        this.folder = folder;
    }

    /** Outside the game's folder, so a key does not end up in a copied profile or a shared modpack. */
    public static Path home() {
        Path now = home("Voxspire"), old = home("VanillaCore");
        // Moved, never copied: a server locks an account when two copies of its key are used.
        if (!Files.exists(now) && Files.isDirectory(old)) {
            try {
                Files.move(old, now);
            } catch (IOException e) {
                return old;
            }
        }
        return now;
    }

    private static Path home(String project) {
        String given = System.getProperty("voxspire.keys");
        if (given != null) return Path.of(given);
        String os = System.getProperty("os.name").toLowerCase(Locale.ROOT);
        Path user = Path.of(System.getProperty("user.home"));
        if (os.contains("win")) {
            String data = System.getenv("APPDATA");
            return (data != null ? Path.of(data) : user.resolve("AppData/Roaming")).resolve(project);
        }
        if (os.contains("mac")) return user.resolve("Library/Application Support/" + project);
        String data = System.getenv("XDG_DATA_HOME");
        return (data != null && !data.isBlank() ? Path.of(data) : user.resolve(".local/share")).resolve(project.toLowerCase(Locale.ROOT));
    }

    /** `server` and `code` are missing if the server lets Mojang check who somebody is: then it only says where to go. */
    public record Invite(byte[] server, byte[] code, String name, String address) {
        public boolean mojang() { return server == null; }

        /** Reads the line that the server's owner sent. The message of an exception is for the player. */
        public static Invite read(String line) {
            String text = line.replaceAll("\\s", "");
            if (!text.startsWith(PREFIX)) throw new IllegalArgumentException("An invite starts with " + PREFIX);
            try {
                byte[] all = Base64.getUrlDecoder().decode(text.substring(PREFIX.length()));
                byte[] body = Arrays.copyOf(all, all.length - 4);
                byte[] sum = Arrays.copyOf(MessageDigest.getInstance("SHA-256").digest(body), 4);
                if (!Arrays.equals(sum, Arrays.copyOfRange(all, body.length, all.length))) throw new IllegalArgumentException();
                ByteBuffer b = ByteBuffer.wrap(body);
                byte kind = b.get();
                if (kind != 1 && kind != 2) throw new IllegalArgumentException();
                byte[] server = kind == 1 ? take(b, 32) : null, code = kind == 1 ? take(b, 16) : null;
                String name = new String(take(b, b.get()), StandardCharsets.US_ASCII);
                String address = new String(take(b, b.remaining()), StandardCharsets.US_ASCII);
                if (!name.matches("\\w{1,16}") || address.isBlank()) throw new IllegalArgumentException();
                return new Invite(server, code, name, address);
            } catch (RuntimeException | GeneralSecurityException e) {
                throw new IllegalArgumentException("This invite is incomplete. Copy the whole line.");
            }
        }
    }

    public final class Entry {
        final Path file;
        final Map<String, String> lines;

        Entry(Path file, Map<String, String> lines) {
            this.file = file;
            this.lines = lines;
        }

        public String name() { return lines.get("name"); }
        public String address() { return lines.get("address"); }
        public byte[] server() { return bytes("server"); }
        public String id() { return file.getFileName().toString(); }
        private byte[] bytes(String what) { return Base64.getDecoder().decode(lines.get(what)); }

        /** Written beside the old file first, so a crash leaves one of the two intact. */
        void save() throws IOException {
            Files.createDirectories(folder);
            List<String> text = new ArrayList<>(List.of("# Your key for a Voxspire server. Never give this file away."));
            lines.forEach((k, v) -> text.add(k + "=" + v));
            Path part = file.resolveSibling(id() + ".new");
            Files.deleteIfExists(part);
            Files.createFile(part);
            try {
                Files.setPosixFilePermissions(part, PosixFilePermissions.fromString("rw-------"));
            } catch (UnsupportedOperationException e) {
                // On Windows the user's own folder is closed to other users already.
            }
            try (var out = java.nio.channels.FileChannel.open(part, java.nio.file.StandardOpenOption.WRITE)) {
                ByteBuffer b = ByteBuffer.wrap((String.join("\n", text) + "\n").getBytes(StandardCharsets.UTF_8));
                while (b.hasRemaining()) out.write(b);
                out.force(true);
            }
            Files.move(part, file, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        }

        /** What the server gets to see instead of the password. Slow on purpose. */
        public byte[] stretch(String password) throws GeneralSecurityException {
            // The name from the beginning: with another one, every password would be a different one.
            byte[] salt = join("VanillaCore password\0".getBytes(StandardCharsets.US_ASCII), server(), name().toLowerCase(Locale.ROOT).getBytes(StandardCharsets.US_ASCII));
            char[] text = Normalizer.normalize(password, Normalizer.Form.NFC).toCharArray();
            return SecretKeyFactory.getInstance("PBKDF2WithHmacSHA512").generateSecret(new PBEKeySpec(text, salt, ROUNDS, 256)).getEncoded();
        }

        byte[] answer(byte[] seen, byte[] password, String playing) throws GeneralSecurityException {
            boolean invited = lines.containsKey("code");
            byte[] body = join(new byte[] {VERSION, (byte) (invited ? 1 : 2)}, bytes("public"), password, bytes(invited ? "code" : "token"));
            Signature s = Signature.getInstance("Ed25519");
            s.initSign(KeyFactory.getInstance("Ed25519").generatePrivate(new PKCS8EncodedKeySpec(bytes("secret"))));
            s.update(join("client\0".getBytes(StandardCharsets.US_ASCII), seen, body, playing.getBytes(StandardCharsets.UTF_8)));
            return join(body, s.sign());
        }

        /** After this the invite, or the token before, is used up. */
        public void store(byte[] token) throws IOException {
            lines.put("token", Base64.getEncoder().encodeToString(token));
            lines.remove("code");
            save();
        }
    }

    /** Makes a new key for an invite. An older key for the same server and name is kept beside it. */
    public Entry accept(Invite i) throws IOException, GeneralSecurityException {
        KeyPair pair = KeyPairGenerator.getInstance("Ed25519").generateKeyPair();
        byte[] open = pair.getPublic().getEncoded();
        Map<String, String> l = new TreeMap<>();
        Base64.Encoder text = Base64.getEncoder();
        l.put("server", text.encodeToString(i.server));
        l.put("address", i.address);
        l.put("name", i.name);
        l.put("code", text.encodeToString(i.code));
        l.put("public", text.encodeToString(Arrays.copyOfRange(open, open.length - 32, open.length)));
        l.put("secret", text.encodeToString(pair.getPrivate().getEncoded()));
        Entry e = new Entry(file(i.server, i.name), l);
        if (Files.exists(e.file)) Files.move(e.file, e.file.resolveSibling(e.id() + ".old"), StandardCopyOption.REPLACE_EXISTING);
        e.save();
        return e;
    }

    /** Puts the key for a server aside that lets Mojang check who somebody is from now on. */
    public void retire(String address, String name) throws IOException {
        for (Entry e; (e = at(address, name)) != null; ) Files.move(e.file, e.file.resolveSibling(e.id() + ".old"), StandardCopyOption.REPLACE_EXISTING);
    }

    private Path file(byte[] server, String name) {
        return folder.resolve(HexFormat.of().formatHex(server, 0, 8) + "-" + name.toLowerCase(Locale.ROOT) + ".key");
    }

    private Entry read(Path file) throws IOException {
        Map<String, String> l = new TreeMap<>();
        for (String s : Files.readAllLines(file)) {
            int cut = s.indexOf('=');
            if (!s.startsWith("#") && cut > 0) l.put(s.substring(0, cut), s.substring(cut + 1));
        }
        if (!l.keySet().containsAll(List.of("server", "address", "name", "public", "secret")) || !l.containsKey("code") && !l.containsKey("token")) {
            throw new IOException("The key file is damaged: " + file);
        }
        return new Entry(file, l);
    }

    /** The key for a server that showed its public key, or null. */
    public Entry find(byte[] server, String name) throws IOException {
        Path f = file(server, name);
        return Files.exists(f) ? read(f) : null;
    }

    /** The key for the address a player typed, or null. */
    public Entry at(String address, String name) throws IOException {
        if (!Files.isDirectory(folder)) return null;
        Entry last = null;
        try (var files = Files.newDirectoryStream(folder, "*.key")) {
            for (Path f : files) {
                Entry e;
                try {
                    e = read(f);
                } catch (IOException damaged) {
                    continue;
                }
                boolean newer = last == null || Files.getLastModifiedTime(f).compareTo(Files.getLastModifiedTime(last.file)) > 0;
                if (plain(e.address()).equals(plain(address)) && e.name().equalsIgnoreCase(name) && newer) last = e;
            }
        }
        return last;
    }

    private static String plain(String address) {
        String a = address.strip().toLowerCase(Locale.ROOT);
        return a.endsWith(":25565") ? a.substring(0, a.length() - 6) : a;
    }

    /** What the server says first: who it is, signed for this very connection. */
    public static final class Greeting {
        public final byte[] server;
        final byte[] seen;

        private Greeting(byte[] server, byte[] seen) {
            this.server = server;
            this.seen = seen;
        }

        /** Null if it is of an unknown kind. Throws if the server only claims to be that server. */
        public static Greeting read(byte[] question, byte[] lock, byte[] challenge) throws GeneralSecurityException {
            if (question.length != 130 || question[0] != VERSION || question[1] != 1) return null;
            ByteBuffer b = ByteBuffer.wrap(question, 2, 128);
            byte[] server = take(b, 32), nonce = take(b, 32), signature = take(b, 64);
            MessageDigest d = MessageDigest.getInstance("SHA-256");
            d.update("Voxspire login 2\0".getBytes(StandardCharsets.US_ASCII));
            for (byte[] part : List.of(lock, challenge, nonce, server)) {
                d.update(ByteBuffer.allocate(4).putInt(part.length).flip());
                d.update(part);
            }
            byte[] seen = d.digest();
            PublicKey key = KeyFactory.getInstance("Ed25519").generatePublic(new X509EncodedKeySpec(join(HEAD, server)));
            Signature s = Signature.getInstance("Ed25519");
            s.initVerify(key);
            s.update(join("server\0".getBytes(StandardCharsets.US_ASCII), seen));
            if (!s.verify(signature)) throw new GeneralSecurityException("The server could not prove who it is");
            return new Greeting(server, seen);
        }

        public byte[] answer(Entry e, byte[] password, String playing) throws GeneralSecurityException {
            return e.answer(seen, password, playing);
        }
    }

    /** The new token in the server's second message, or null. */
    public static byte[] token(byte[] question) {
        return question.length == 34 && question[0] == VERSION && question[1] == 2 ? Arrays.copyOfRange(question, 2, 34) : null;
    }

    private static byte[] take(ByteBuffer b, int n) {
        byte[] out = new byte[n];
        b.get(out);
        return out;
    }

    private static byte[] join(byte[]... parts) {
        ByteBuffer b = ByteBuffer.allocate(Arrays.stream(parts).mapToInt(p -> p.length).sum());
        for (byte[] p : parts) b.put(p);
        return b.array();
    }
}
