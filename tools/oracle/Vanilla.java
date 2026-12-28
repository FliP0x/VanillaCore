import net.minecraft.SharedConstants;
import net.minecraft.commands.Commands;
import net.minecraft.core.LayeredRegistryAccess;
import net.minecraft.server.*;
import net.minecraft.server.packs.repository.*;
import net.minecraft.server.permissions.LevelBasedPermissionSet;
import net.minecraft.util.*;
import net.minecraft.world.level.WorldDataConfiguration;

/** Starts Mojang's code far enough to have all registries, tags and recipes, without a world. */
public class Vanilla {
    public record Loaded(ReloadableServerResources managers, LayeredRegistryAccess<RegistryLayer> registries, PackRepository packs) {}

    public static Loaded load() throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        PackRepository packs = ServerPacksSource.createVanillaTrustedRepository();
        var config = new WorldLoader.InitConfig(
            new WorldLoader.PackConfig(packs, WorldDataConfiguration.DEFAULT, false, true),
            Commands.CommandSelection.DEDICATED, LevelBasedPermissionSet.GAMEMASTER);
        return Util.<Loaded>blockUntilDone(executor -> WorldLoader.load(config,
            context -> new WorldLoader.DataLoadOutput<>(Unit.INSTANCE, context.datapackDimensions()),
            (resources, managers, registries, cookie) -> new Loaded(managers, registries, packs),
            Util.backgroundExecutor(), executor)).get();
    }
}
