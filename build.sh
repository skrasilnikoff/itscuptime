#!/bin/bash
# Builds itscuptime.app next to the sources, signs it ad hoc and copies it to ~/Applications
# (without the copy: build.sh --no-install).
set -euo pipefail
cd "$(dirname "$0")"
APP=itscuptime.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp Info.plist "$APP/Contents/Info.plist"
cp -R Resources/. "$APP/Contents/Resources/"
# universal binary: Apple Silicon and Intel
TMP=$(mktemp -d)
trap 'rm -r "$TMP"' EXIT
for arch in arm64 x86_64; do
  swiftc -O -swift-version 5 -target "$arch-apple-macosx13.0" \
    -framework AppKit -framework ServiceManagement \
    Sources/main.swift -o "$TMP/$arch"
done
lipo -create "$TMP/arm64" "$TMP/x86_64" -output "$APP/Contents/MacOS/itscuptime"
# hardened runtime: blocks loading of foreign code through DYLD_INSERT_LIBRARIES
codesign --force --options runtime -s - "$APP"
codesign --verify --strict "$APP"
echo "built: $(pwd)/$APP"
[ "${1:-}" = --no-install ] && exit
mkdir -p "$HOME/Applications"
rm -rf "$HOME/Applications/itscuptime.app"
ditto "$APP" "$HOME/Applications/itscuptime.app"
echo "installed: $HOME/Applications/itscuptime.app"
