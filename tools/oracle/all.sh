#!/usr/bin/env bash
# A blank at the end of a line would tie it to the next one.
# Makes the answer files that the tests compare with, from Mojang's server, unless they are there: all.sh [part of a name]
here=$(cd "$(dirname "$0")" && pwd); o=$(cygpath -w "$here/../../reference/26.4.1/oracle"); log=$here/../../reference/26.4.1/logs; mkdir -p "$log"
export here log
while read -r tool file rest; do
  [ -n "$tool" ] && [[ "$file" == *"$1"* ]] && ! compgen -G "$here/../../reference/26.4.1/oracle/$file*" > /dev/null && echo "$tool $file $o\\$file $rest"
done <<'LIST' | tr '\\' '/' | sed 's/ *$//' | xargs -r -P ${JOBS:-4} -L 1 bash -c 'n=${1%%.*}; bash "$here/java.sh" "$0" "${@:2}" > "$log/$n.log" 2>&1; echo "$1: exit $? after $SECONDS s"'
LightOracle light.bin
BlockOracle blocks.bin 300000 11
LootOracle loot.txt 40
LiveOracle live_redstone.bin redstone 200 60 1
LiveOracle live_pistons.bin pistons 200 60 1
LiveOracle live_fluids.bin fluids 200 60 1
LiveOracle live_plants.bin plants 200 60 1
LiveOracle live_rails.bin rails 200 60 1
LiveOracle live_fire.bin fire 200 60 1
TerrainOracle terrain_a.bin 12345 terrain false 0 0 6 100 100 4 -300 200 4 1000 -1500 4
TerrainOracle terrain_b.bin -987654321 terrain false 0 0 5 500 500 4 -2000 800 4 3000 -3000 4
TerrainOracle terrain_c.bin 777 terrain false -1190 3008 3 -1190 2858 3 -1339 2557 3 -1641 3010 3
TerrainOracle terrain_d.bin 12345 terrain false 465 -566 3 735 -768 3
TerrainOracle terrain_e.bin 12345 terrain false 1136 -97 3 600 -566 3
TerrainOracle nether_a.bin 1234 terrain@the_nether false 20 20 6 -300 150 6 900 -900 5
TerrainOracle nether_b.bin -98765432101 terrain@the_nether false -40 60 5 5000 7000 5 -123456 98765 4
TerrainOracle end_a.bin 1234 terrain@the_end false -3 -3 6 70 20 7 -120 200 7 1500 -1500 5
TerrainOracle end_b.bin -98765432101 terrain@the_end false 5 5 4 -90 -90 6 5000 7000 6 -123456 98765 5
DecorOracle decor_a.bin -987654321 200 200 6 40
DecorOracle decor_b.bin 12345 400 -900 13 67
DecorOracle decor_c.bin 777 -3000 1500 13 151
DecorOracle decor_nether_a.bin 1234 the_nether 20 20 5 4 -300 150 5 4 900 -900 4 4
DecorOracle decor_nether_b.bin -98765432101 the_nether -40 60 5 4 5000 7000 5 4 -123456 98765 4 4
DecorOracle decor_end_a.bin 1234 the_end -3 -2 3 3 70 20 8 4 -120 200 6 4 1500 -1500 5 4
DecorOracle decor_end_b.bin -98765432101 the_end -1 -3 2 3 6 0 1 1 -90 -90 6 4 5000 7000 6 4
StructureOracle struct_a 1234 260 6 0
StructureOracle struct_b 1234 200 4 8
StructureOracle struct_c 8675309 200 4 8
StructureOracle struct_nether 4242 60 40 24 the_nether
StructureOracle struct_end 777 140 40 40 the_end end_city
LIST
