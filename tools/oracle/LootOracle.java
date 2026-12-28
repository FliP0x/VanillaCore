import java.io.*;
import java.nio.file.*;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.*;
import net.minecraft.gametest.framework.*;
import net.minecraft.resources.*;
import net.minecraft.server.*;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.packs.repository.*;
import net.minecraft.world.*;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.enchantment.EnchantmentHelper;
import net.minecraft.world.level.levelgen.WorldOptions;
import net.minecraft.world.level.storage.*;
import net.minecraft.world.level.storage.loot.*;
import net.minecraft.world.level.storage.loot.parameters.*;
import net.minecraft.world.phys.Vec3;

/** Fills chests from every chest table with many seeds. Arguments: output file, seeds per table. */
public class LootOracle {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Path world = Files.createTempDirectory(Path.of(args[0]).getParent(), "loot");
        var storage = LevelStorageSource.createDefault(world).createAccess("oracle");
        PackRepository packs = ServerPacksSource.createPackRepository(storage);
        MinecraftServer server = MinecraftServer.spin(t -> TerrainOracle.create(t, storage, packs, new WorldOptions(1, false, false)));
        LiveOracle.field(GameTestServer.class, "testTracker").set(server, new MultipleTestTracker(List.of()) {
            @Override public boolean isDone() { return false; }
        });
        while (!server.isReady()) Thread.sleep(5);
        server.submit(() -> {
            int code = 0;
            try { run(server.overworld(), args); } catch (Throwable t) { Bootstrap.realStdoutPrintln("ERROR " + t); t.printStackTrace(); code = 1; }
            try { storage.close(); LiveOracle.delete(world); } catch (Throwable t) { Bootstrap.realStdoutPrintln("could not clean up: " + t); }
            Runtime.getRuntime().halt(code);
        });
    }

    static void run(ServerLevel level, String[] args) throws Exception {
        var tables = level.getServer().reloadableRegistries().lookup().lookupOrThrow(Registries.LOOT_TABLE);
        var names = new TreeSet<String>();
        tables.listElementIds().forEach(k -> { if (k.identifier().getPath().startsWith("chests/")) names.add(k.identifier().getPath()); });
        try (var out = new PrintWriter(args[0], "UTF-8")) {
            for (String n : names) for (long seed = 1; seed <= Integer.parseInt(args[1]); seed++) {
                var table = level.getServer().reloadableRegistries().getLootTable(ResourceKey.create(Registries.LOOT_TABLE, Identifier.withDefaultNamespace(n)));
                var chest = new SimpleContainer(27);
                table.fill(chest, new LootParams.Builder(level).withParameter(LootContextParams.ORIGIN, Vec3.ZERO).create(LootContextParamSets.CHEST), seed);
                var b = new StringBuilder(n + " " + seed);
                for (int i = 0; i < 27; i++) {
                    ItemStack s = chest.getItem(i);
                    if (s.isEmpty()) continue;
                    b.append(" ").append(i).append(":").append(BuiltInRegistries.ITEM.getKey(s.getItem()).getPath()).append("*").append(s.getCount()).append("/").append(s.getDamageValue());
                    var all = new TreeSet<String>();
                    EnchantmentHelper.getEnchantmentsForCrafting(s).entrySet().forEach(e -> all.add(e.getKey().unwrapKey().get().identifier().getPath() + "=" + e.getIntValue()));
                    for (String e : all) b.append("+").append(e);
                }
                out.println(b);
            }
        }
        Bootstrap.realStdoutPrintln(names.size() + " tables");
    }
}
