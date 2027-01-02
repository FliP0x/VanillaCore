#!/usr/bin/env bash
# Records live scenes for the given themes: live.sh <scenes> <ticks> <seed> <theme>...
here=$(cd "$(dirname "$0")" && pwd); n=$1 t=$2 s=$3; shift 3
for theme in "$@"; do
  bash "$here/java.sh" LiveOracle "$(cygpath -w "$here/../../reference/26.4.1/oracle/live_$theme.bin")" "$theme" "$n" "$t" "$s" 2>&1 | grep -v 'INFO\|WARN' | tail -8 | cut -c1-250 &
  # Two at a time keeps the computer usable.
  [ "$(jobs -rp | wc -l)" -ge 2 ] && wait -n
done
wait
