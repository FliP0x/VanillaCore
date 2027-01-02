#!/usr/bin/env bash
# Runs one of the Java tools against Mojang's unpacked server: java.sh <Tool> [arguments]
# Tools may use the classes of the other tools next to them.
root=$(cd "$(dirname "$0")/../.." && pwd); ref=$root/reference/26.4.1
java=$(ls -d "$root"/reference/tools/jdk25/*/ | head -1)bin/java.exe
cp=$(cygpath -w "$ref/unpacked/META-INF/versions/26.4.1/server-26.4.1.jar")
while read -r j; do cp="$cp;$(cygpath -w "$j")"; done < <(find "$ref/unpacked/META-INF/libraries" -name '*.jar')
tool=$1; shift
cd "$ref" && exec "$java" --enable-native-access=ALL-UNNAMED --sun-misc-unsafe-memory-access=allow -Dfile.encoding=UTF-8 -cp "$cp" "$(cygpath -w "$root/tools/oracle/$tool.java")" "$@"
