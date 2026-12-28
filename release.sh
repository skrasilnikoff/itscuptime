#!/bin/bash
# Tests, builds and packs all three versions into rust/dist. Runs on a Mac, publishes nothing.
set -euo pipefail
cd "$(dirname "$0")"
OUT="$PWD/rust/dist"
TMP=$(mktemp -d)
trap 'rm -r "$TMP"' EXIT

./build.sh --no-install
itscuptime.app/Contents/MacOS/itscuptime --selftest | tail -1
(cd rust && cargo test --locked --quiet)
rust/cross.sh

mkdir -p "$TMP/windows" "$TMP/linux/itscuptime"
cp rust/dist/itscuptime.exe "$TMP/windows/"
cp rust/dist/itscuptime-linux "$TMP/linux/itscuptime/itscuptime"

# license texts of the libraries built into each executable
notices() {
  (cd rust && cargo metadata --locked --format-version 1 --filter-platform "$1") | python3 -c '
import json, pathlib, sys
meta = json.load(sys.stdin)
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
seen, queue = set(), [meta["resolve"]["root"]]
while queue:
    node = queue.pop()
    if node not in seen:
        seen.add(node)
        queue += [d["pkg"] for d in nodes[node]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
seen.discard(meta["resolve"]["root"])
for p in sorted((p for p in meta["packages"] if p["id"] in seen), key=lambda p: p["name"]):
    print("=" * 78, p["name"] + " " + p["version"], "License: " + str(p["license"]), p["repository"] or "", sep="\n")
    for f in sorted(pathlib.Path(p["manifest_path"]).parent.iterdir()):
        if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")):
            print("\n" + f.read_text(errors="replace").strip() + "\n")
'
}
notices x86_64-pc-windows-gnullvm > "$TMP/windows/THIRD-PARTY-LICENSES.txt"
notices x86_64-unknown-linux-gnu > "$TMP/linux/itscuptime/THIRD-PARTY-LICENSES.txt"
cp LICENSE "$TMP/windows/LICENSE.txt"
cp LICENSE "$TMP/linux/itscuptime/"

rm -f "$OUT"/*.zip "$OUT"/*.tar.gz
ditto -c -k --norsrc --noextattr --keepParent itscuptime.app "$OUT/itscuptime-macos.zip"
(cd "$TMP/windows" && zip -qX "$OUT/itscuptime-windows.zip" ./*)
COPYFILE_DISABLE=1 tar --no-xattrs --uid 0 --gid 0 -czf "$OUT/itscuptime-linux.tar.gz" -C "$TMP/linux" itscuptime
cd "$OUT"
ls -lh ./*.zip ./*.tar.gz
shasum -a 256 ./*.zip ./*.tar.gz
