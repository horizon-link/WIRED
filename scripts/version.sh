#!/bin/sh
# Prints the app's version, and fails if the places that store it disagree.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cargo=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/desktop/src-tauri/Cargo.toml" | head -n 1)
tauri=$(sed -n 's/^  "version": "\(.*\)",/\1/p' "$root/desktop/src-tauri/tauri.conf.json" | head -n 1)
client=$(sed -n 's/^  "version": "\(.*\)",/\1/p' "$root/client/package.json" | head -n 1)
core=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/core/Cargo.toml" | head -n 1)

if [ "$cargo" != "$tauri" ] || [ "$cargo" != "$client" ] || [ "$cargo" != "$core" ]; then
    echo "Version mismatch: desktop $cargo, tauri.conf $tauri, client $client, core $core." >&2
    echo "Fix it with: sh scripts/set-version.sh <version>" >&2
    exit 1
fi
echo "$cargo"
