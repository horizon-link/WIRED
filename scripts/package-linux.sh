#!/bin/sh
# Packs the release build into release/wired-linux-x86_64-<version>.tar.gz.
# Build first:  cd client && npm ci && npm run build
#               cd desktop/src-tauri && cargo build --release --locked
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
version=$(sh "$root/scripts/version.sh")
name="wired-linux-x86_64-$version"
out="$root/release"
stage="$out/$name"
binary="$root/desktop/src-tauri/target/release/wired-desktop"

[ -f "$binary" ] || { echo "No release build at $binary. Build it first (see the top of this script)." >&2; exit 1; }

rm -rf "$stage" "$out/$name.tar.gz"
mkdir -p "$stage"
cp "$binary" "$stage/wired"
cp "$root/scripts/install.sh" "$stage/install.sh"
cp "$root/assets/icon-256.png" "$stage/wired.png"
cp "$root/LICENSE" "$stage/LICENSE"
echo "$version" > "$stage/VERSION"
chmod 755 "$stage/wired" "$stage/install.sh"

tar -C "$out" -czf "$out/$name.tar.gz" "$name"
rm -rf "$stage"
echo "$out/$name.tar.gz"
