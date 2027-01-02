#!/bin/sh
# Packs a built hostfacts with the licence and the README, as
# hostfacts-<version>-<target>.tar.gz, or .zip for Windows.
#
#   packaging/archive.sh 0.1.0 x86_64-unknown-linux-musl target/x86_64-unknown-linux-musl/release dist
set -eu
version=$1
target=$2
folder=$3
out=$4

name=hostfacts-$version-$target
mkdir -p "$out/$name"
cp LICENSE README.md "$out/$name/"
cd "$out"
case $target in
  *-windows-*)
    cp "$OLDPWD/$folder/hostfacts.exe" "$name/"
    7z a -bso0 "$name.zip" "$name"
    ;;
  *)
    cp "$OLDPWD/$folder/hostfacts" "$name/"
    tar -czf "$name.tar.gz" "$name"
    ;;
esac
rm -r "$name"
