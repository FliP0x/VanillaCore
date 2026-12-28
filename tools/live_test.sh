#!/usr/bin/env bash
# Compares recorded live scenes: live_test.sh <bytes of output per theme> <theme>...
export PATH="$PATH:$HOME/.cargo/bin"; n=$1; shift
cd "$(dirname "$0")/.." && cargo test --release -p vs-world --test live --no-run 2>&1 | grep -E '^(error|warning: unus)' -A9 | head -60
for t in "$@"; do
  cargo test --release -p vs-world --test live -- --nocapture --exact "$t" 2>&1 | grep -v '^warning\|Compiling\|^test \|panicked\|note:\|^$\|running\|Finished\|Running\|FAILED\|failures\|error: test' | cut -c1-420 | head -c "$n"; echo; echo ----
done
