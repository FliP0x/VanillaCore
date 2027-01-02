#!/usr/bin/env bash
# Compiles the tools that setup.ps1 runs on the user's computer: setup_jar.sh <out.jar>. Only our own classes go in.
set -e
root=$(cd "$(dirname "$0")/.." && pwd); ref=$root/reference/26.4.1; jdk=$(ls -d "$root"/reference/tools/jdk25/*/ | head -1); out=$(mktemp -d)
cp=$(cygpath -w "$ref/unpacked/META-INF/versions/26.4.1/server-26.4.1.jar")
while read -r j; do cp="$cp;$(cygpath -w "$j")"; done < <(find "$ref/unpacked/META-INF/libraries" -name '*.jar')
cd "$root/tools/oracle"
"$jdk/bin/javac" -g:none -nowarn -encoding UTF-8 -d "$(cygpath -w "$out")" -cp "$cp" GameData.java MapColors.java RecipeBook.java Advancements.java MobOracle.java Vanilla.java
"$jdk/bin/jar" --create --file "$(cygpath -w "$1")" -C "$(cygpath -w "$out")" .
rm -r "$out"
