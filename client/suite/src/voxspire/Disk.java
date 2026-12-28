package voxspire;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;

final class Disk {
    private Disk() {}

    /** Either the whole new file is there afterwards or the old one, even if the game dies meanwhile. */
    static void write(Path file, byte[] data) throws IOException {
        Files.createDirectories(file.getParent());
        Path fresh = file.resolveSibling(file.getFileName() + ".new");
        Files.write(fresh, data);
        Files.move(fresh, file, StandardCopyOption.REPLACE_EXISTING);
    }

    /** A name for a file or folder, whatever a server is called. */
    static String safe(String name) {
        return name.replaceAll("[^A-Za-z0-9._-]", "_").replaceAll("^\\.+", "_");
    }
}
