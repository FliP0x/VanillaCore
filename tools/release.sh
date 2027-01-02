#!/usr/bin/env bash
# Makes a release from the committed state: release.sh. The version stands in Cargo.toml.
# Everything happens in target/dist, apart from the development build. Nothing is uploaded.
set -euo pipefail
cd "$(dirname "$0")/.."; root=$PWD
[ -z "$(git status --porcelain)" ] || { echo "Commit your changes first."; exit 1; }
version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2); name=Voxspire-$version; dist=$root/target/dist; src=$dist/src
git worktree remove --force "$src" 2>/dev/null || true; rm -rf "$dist/$name" "$dist/$name.zip"; mkdir -p "$dist"
git worktree add --quiet --detach "$src" HEAD
trap 'cd "$root"; git worktree remove --force "$src"' EXIT
w() { cygpath -w "$1"; }
# No path of this computer goes into the program.
home=$(w "${CARGO_HOME:-$HOME/.cargo}"); sep=$'\x1f'
# C code sees the short form of the path, such as CARGO~1.
short=$(cygpath -d "$home")
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$home=cargo$sep--remap-path-prefix=$(w "$src")=src$sep--remap-path-prefix=$(w "$dist/target")=build$sep-Clink-arg=/PDBALTPATH:voxspire.pdb"
export CARGO_TARGET_DIR="$(w "$dist/target")" CFLAGS="/d1trimfile:$home\\ /d1trimfile:$short\\"
(cd "$src" && cargo build --release --locked -p vs-server)
out=$dist/$name; mkdir -p "$out/tools" "$out/client"
cp "$src"/release/files/* "$out"
cp "$dist/target/release/voxspire.exe" "$out"; mkdir -p "$dist/pdb"; cp "$dist/target/release/voxspire.pdb" "$dist/pdb/$version.pdb"
unset CARGO_ENCODED_RUSTFLAGS CARGO_TARGET_DIR CFLAGS
bash tools/setup_jar.sh "$out/tools/setup.jar"
# What plugins made for Paper need of ours. Paper itself is never part of a release.
bash java/light/build.sh > /dev/null && bash java/deep/build.sh > /dev/null
bash tools/paper_support.sh "$out"
python client/build.py suite; cp target/voxspire-suite.jar client/suite/README.md "$out/client"
python tools/credits.py "$(w "$out/LICENSES-OTHERS.txt")"
python tools/release_check.py "$(w "$out")"
(cd "$dist" && python -c "import shutil,sys; shutil.make_archive(sys.argv[1],'zip','.',sys.argv[1])" "$name")
(cd "$dist" && sha256sum "$name.zip" | tee "$name.zip.sha256")
