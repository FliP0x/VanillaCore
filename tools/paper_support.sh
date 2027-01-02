#!/usr/bin/env bash
# Puts what plugins made for Paper need of ours into FOLDER/paper-support/ours (or another name there), after java/light/build.sh and java/deep/build.sh.
cd "$(dirname "$0")/.." && jdk=$(ls -d "$PWD"/reference/tools/jdk25/*/ | head -1)bin; to=${1:?folder}/paper-support/${2:-ours}
mkdir -p "$to" && cp target/light/light.jar target/light/small.jar target/deep/deep.jar "$to/" || exit 1
rm -f "$to/make.jar"; "$jdk/jar" --create --file "$to/make.jar" -C target/deep/make . || exit 1
# The libraries of the simple mode, without their versions.
ls target/light/lib | sed -E 's/-[0-9].*//' | sort -u > "$to/light.txt"
# The Paper that all of this was tried with.
echo "https://fill-data.papermc.io/v1/objects/63ed116cc87ad2741044ee235b12f1bbcceddbf5699dfbfda6b528e2acf64010/paper-26.4.1-94.jar 63ed116cc87ad2741044ee235b12f1bbcceddbf5699dfbfda6b528e2acf64010" > "$to/paper.txt"
