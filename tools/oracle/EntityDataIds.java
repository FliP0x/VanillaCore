import java.lang.reflect.*;
import java.nio.file.*;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.network.syncher.*;
import net.minecraft.server.Bootstrap;

/** Lists the number and type of every synchronised entity value: class, field, id, serializer id. */
public class EntityDataIds {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        List<String> out = new ArrayList<>();
        Path root = Path.of(args[1]);
        try (var files = Files.walk(root.resolve("net/minecraft/world/entity"))) {
            for (Path f : files.filter(p -> p.toString().endsWith(".java")).sorted().toList()) {
                String text = Files.readString(f);
                if (!text.contains("EntityDataAccessor<")) continue;
                String name = root.relativize(f).toString().replace('\\', '.').replace('/', '.').replaceAll("\\.java$", "");
                List<Class<?>> all = new ArrayList<>(List.of(Class.forName(name)));
                all.addAll(List.of(all.get(0).getDeclaredClasses()));
                for (Class<?> c : all) {
                    for (Field x : c.getDeclaredFields()) {
                        if (x.getType() != EntityDataAccessor.class || !Modifier.isStatic(x.getModifiers())) continue;
                        x.setAccessible(true);
                        var a = (EntityDataAccessor<?>) x.get(null);
                        out.add(c.getSimpleName() + " " + x.getName() + " " + a.id() + " " + EntityDataSerializers.getSerializedId(a.serializer()));
                    }
                }
            }
        }
        Files.write(Path.of(args[0]), out);
        System.exit(0);
    }
}
