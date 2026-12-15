#!/bin/sh
# Sets the version everywhere and turns the CHANGELOG's "Unreleased" notes into
# that version's section, dated today.
#
#   sh scripts/set-version.sh 0.2.0
set -eu

version="${1:-}"
case "$version" in
    [0-9]*.[0-9]*.[0-9]*) ;;
    *) echo "Usage: sh scripts/set-version.sh <major.minor.patch>, for example 0.2.0" >&2; exit 1 ;;
esac

root=$(cd "$(dirname "$0")/.." && pwd)

# first `version = "..."` in each Cargo.toml is the package's own
for toml in "$root/core/Cargo.toml" "$root/desktop/src-tauri/Cargo.toml"; do
    awk -v v="$version" '!done && /^version = "/ { print "version = \"" v "\""; done = 1; next } { print }' \
        "$toml" > "$toml.tmp" && mv "$toml.tmp" "$toml"
done
for json in "$root/desktop/src-tauri/tauri.conf.json" "$root/client/package.json"; do
    sed "0,/^  \"version\": \".*\",/s//  \"version\": \"$version\",/" "$json" > "$json.tmp" && mv "$json.tmp" "$json"
done

# keep the lock files in step
for crate in "$root/core" "$root/desktop/src-tauri"; do
    if ! (cd "$crate" && cargo update --workspace --offline >/dev/null 2>&1); then
        (cd "$crate" && cargo update --workspace >/dev/null)
    fi
done
(cd "$root/client" && npm install --package-lock-only --no-audit --no-fund >/dev/null)

changelog="$root/CHANGELOG.md"
if ! grep -q "^## \[$version\]" "$changelog"; then
    today=$(date +%Y-%m-%d)
    awk -v v="$version" -v d="$today" '
        /^## \[Unreleased\]/ { print; print ""; print "## [" v "] - " d; next }
        { print }' "$changelog" > "$changelog.tmp" && mv "$changelog.tmp" "$changelog"
fi

sh "$root/scripts/version.sh" >/dev/null
echo "Version is now $version. Check CHANGELOG.md, then commit and tag:"
echo "  git commit -am \"Release $version\""
echo "  git tag v$version"
echo "  git push && git push --tags"
