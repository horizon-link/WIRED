#!/bin/sh
# Screen sharing needs newer PipeWire headers than Ubuntu 22.04 has, where the
# releases are built. This gets only the headers. The app still links to the
# system's own library, so it runs on older distros too.
#
#   PKG_CONFIG_PATH=$(sh scripts/pipewire-headers.sh) cargo build --release
#
# Needs libpipewire-0.3-dev (any version) and git.
set -eu

version=1.0.5
root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/target-pipewire"
libdir=$(pkg-config --variable=libdir libpipewire-0.3)

if [ ! -d "$out/src" ]; then
    git clone --quiet --depth 1 --branch "$version" https://github.com/PipeWire/pipewire "$out/src" >&2
fi

rm -rf "$out/include" "$out/pkgconfig"
mkdir -p "$out/include/pipewire/extensions" "$out/pkgconfig"
cp -r "$out/src/spa/include/spa" "$out/include/spa"
(cd "$out/src/src/pipewire" && find . -name '*.h' | tar cf - -T -) | tar xf - -C "$out/include/pipewire"
sed -e 's/@PIPEWIRE_VERSION_MAJOR@/1/; s/@PIPEWIRE_VERSION_MINOR@/0/; s/@PIPEWIRE_VERSION_MICRO@/5/' \
    -e 's/@PIPEWIRE_API_VERSION@/"0.3"/' \
    "$out/src/src/pipewire/version.h.in" > "$out/include/pipewire/version.h"

cat > "$out/pkgconfig/libspa-0.2.pc" <<PC
Name: libspa
Description: Simple Plugin API
Version: 0.2
Cflags: -I$out/include -D_REENTRANT
PC
cat > "$out/pkgconfig/libpipewire-0.3.pc" <<PC
Name: libpipewire
Description: PipeWire Interface
Version: $version
Requires: libspa-0.2
Libs: -L$libdir -lpipewire-0.3
Cflags: -I$out/include -D_REENTRANT
PC
echo "$out/pkgconfig"
