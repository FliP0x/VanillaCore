#!/usr/bin/env bash
# Builds light mode into target/light, whose `lib` has Paper's interface and what it uses.
cd "$(dirname "$0")/../.." && jdk=$(ls -d "$PWD"/reference/tools/jdk25/*/ | head -1)bin; to=target/light
rm -rf $to/marks $to/classes $to/made $to/classes.jsa; mkdir -p $to/classes/META-INF/services $to/made/light
# The classes that Paper looks for by their names, and the numbers of our packets.
services="io.papermc.paper.InternalAPIBridge io.papermc.paper.ServerBuildInfo io.papermc.paper.block.bed.BedEnterActionBridge io.papermc.paper.command.brigadier.argument.VanillaArgumentProvider
 io.papermc.paper.datacomponent.item.ItemComponentTypesBridge io.papermc.paper.datacomponent.item.attribute.AttributeModifierDisplayBridge io.papermc.paper.datacomponent.item.blocksattacks.BlocksAttacksBridge io.papermc.paper.datacomponent.item.consumable.ConsumableTypesBridge
 io.papermc.paper.plugin.lifecycle.event.types.LifecycleEventTypeProvider io.papermc.paper.registry.RegistryAccess io.papermc.paper.registry.data.RegistryBuilderProvider io.papermc.paper.registry.data.dialog.DialogInstancesProvider io.papermc.paper.registry.event.RegistryEventTypeProvider
 io.papermc.paper.registry.set.RegistrySetProvider io.papermc.paper.world.flag.FeatureFlagProvider org.bukkit.plugin.PluginLoader"
bases="+org.bukkit.enchantments.Enchantment +org.bukkit.potion.PotionEffectType +org.bukkit.GameRule +org.bukkit.GameEvent +org.bukkit.generator.structure.Structure +org.bukkit.generator.structure.StructureType +org.bukkit.MusicInstrument"
"$jdk/java" -cp "$to/lib/*" java/light/gen/Stubs.java $to/made $to/classes/META-INF/services $services $bases \
  "=org.bukkit.Server=org.bukkit.craftbukkit.CraftServer==private~org.bukkit.command.SimpleCommandMap~commandMap;~public~Object~getServer()~{~return~net.minecraft.server.dedicated.DedicatedServer.IT;~}" \
  "=org.bukkit.entity.Player=org.bukkit.craftbukkit.entity.CraftPlayer=org.bukkit.craftbukkit.entity.CraftHumanEntity" || exit 1
{ echo "package light; final class Ids { static final java.util.Map<String, Integer> all = new java.util.HashMap<>(); static int of(String n) { return all.get(n); } static {"
  awk '/pub mod play_out/{on=1} on&&/^}/{exit} on' crates/vs-data/src/ids.rs | sed -n 's/.*const \([A-Z_0-9]*\): i32 = \([0-9]*\);/all.put("\1", \2);/p'; awk '/pub mod configuration_out/{on=1} on&&/^}/{exit} on' crates/vs-data/src/ids.rs | sed -n 's/.*const FINISH_CONFIGURATION: i32 = \([0-9]*\);/all.put("CONFIGURATION_FINISH", \1);/p'; echo "} }"; } > $to/made/light/Ids.java
# Marks in the classes of others, without which the compiler breaks off.
mkdir -p $to/marks; for a in NotNull Nullable Contract Unmodifiable UnmodifiableView VisibleForTesting Range ApiStatus; do echo "package org.jetbrains.annotations; public @interface $a { String value() default \"\"; boolean pure() default false; long from() default 0; long to() default 0; String mutates() default \"\"; @interface Internal { } @interface Experimental { } @interface NonExtendable { } @interface OverrideOnly { } @interface Obsolete { String since() default \"\"; } @interface ScheduledForRemoval { String inVersion() default \"\"; } @interface AvailableSince { String value(); } }" > $to/marks/$a.java; done
"$jdk/javac" -proc:none -nowarn -d $to/marks $to/marks/*.java || exit 1
"$jdk/javac" -proc:none -nowarn -Xlint:none -XDshould-stop.ifError=ATTR -Xmaxerrs 500 -cp "$to/lib/*;$to/marks" -d $to/classes java/light/*.java java/light/also/*.java $(find $to/made -name "*.java") 2>&1 | grep -v "^Note\|^warning" > $to/errors.txt
grep -q "exception has occurred" $to/errors.txt && { head -3 $to/errors.txt; exit 1; }
grep -c "error:" $to/errors.txt && { grep "error:" $to/errors.txt | head -${1:-60}; exit 1; }
echo light.Messages > $to/classes/META-INF/services/io.papermc.paper.command.brigadier.MessageComponentSerializer
cp java/light/log4j2.xml $to/classes/
for s in legacy.LegacyComponentSerializer plain.PlainTextComponentSerializer; do echo light.Words > "$to/classes/META-INF/services/net.kyori.adventure.text.serializer.$s\$Provider"; done
echo light.Logs > $to/classes/META-INF/services/org.slf4j.spi.SLF4JServiceProvider
# Java starts faster with an archive of its classes, and that only works with jars.
# What only stands in for classes of Mojang and Paper goes by itself, as they can be there in earnest (`java/deep`).
rm -rf $to/small; mkdir -p $to/small; (cd $to/classes && tar cf - META-INF net com/mojang com/destroystokyo org io 2>/dev/null) | tar xf - -C $to/small; (cd $to/small && find . -name "Our*.class" -delete); (cd $to/classes && rm -rf META-INF net com/mojang com/destroystokyo; find io org -type f ! -name "Our*" -delete)
rm -f $to/light.jar $to/small.jar; "$jdk/jar" --create --file $to/light.jar -C $to/classes .; "$jdk/jar" --create --file $to/small.jar -C $to/small .; rm -rf $to/small
