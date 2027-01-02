#!/usr/bin/env bash
# Builds what lets plugins use Mojang's and Paper's own classes, into target/deep. After java/light/build.sh. PAPER is Paper's own jar.
cd "$(dirname "$0")/../.." && jdk=$(ls -d "$PWD"/reference/tools/jdk25/*/ | head -1)bin; to=target/deep; from=${PAPER:-target/deep_from/paper-26.4.1.jar}; light=target/light
rm -rf $to/classes $to/make $to/classes.jsa; mkdir -p $to/classes/META-INF/services $to/make $to/lib
"$jdk/javac" -nowarn -cp "$light/lib/*" -d $to/make java/deep/Make.java || exit 1
make() { "$jdk/java" -cp "$1;$light/lib/*" light.Make $from $to/lib $to/paper.jar; }
[ -f $to/paper.jar ] && [ -z "$ANEW" ] || make $to/make || exit 1
"$jdk/javac" -proc:none -nowarn -Xlint:none -XDshould-stop.ifError=ATTR -Xmaxerrs 500 -cp "$to/paper.jar;$light/light.jar;$light/lib/*;$to/lib/*;$light/marks" -d $to/classes $(ls java/deep/*.java | grep -v Make.java) 2>&1 | grep -v "^Note\|^warning" > $to/errors.txt
grep -c "error:" $to/errors.txt && { grep -A${CTX:-0} "error:" $to/errors.txt | head -${1:-60}; exit 1; }
make "$to/make;$to/classes" || exit 1
# Which of the things Paper finds by their names are its own, and which are ours.
s=$to/classes/META-INF/services; (cd $s && "$jdk/jar" xf ../../../../light/small.jar META-INF/services && mv META-INF/services/* . && rm -r META-INF)
for n in $("$jdk/jar" tf $from | sed -n 's|^META-INF/services/\(..*\)|\1|p'); do case $n in
  *RegistryAccess|*RegistryBuilderProvider|*DialogInstancesProvider|*RegistrySetProvider|*FeatureFlagProvider|*ItemComponentTypesBridge|*AttributeModifierDisplayBridge|*BlocksAttacksBridge|*ConsumableTypesBridge|*InternalAPIBridge|*PlatformHooks|*DataComponentValueConverterRegistry*|*GsonComponentSerializer*|*MiniMessage*|*ClickCallback*|*LegacyComponentSerializer*|*PlainTextComponentSerializer*) (cd $s && unzip -p ../../../../../$from "META-INF/services/$n" > "$n");;
  *) [ -f "$s/$n" ] || echo "left out: $n";; esac; done
rm -f $to/deep.jar; "$jdk/jar" --create --file $to/deep.jar -C $to/classes .
