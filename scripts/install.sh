#!/bin/sh
# Installs WIRED for you only (no root needed):
#   ~/.local/share/wired/wired       the program
#   ~/.local/bin/wired               a command to start it
#   a menu entry and an icon
#
#   sh install.sh            install or reinstall
#   sh install.sh --remove   uninstall
#
# Your identity and chats are stored separately and are never touched by this
# script, so reinstalling or removing WIRED keeps them.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
data="${XDG_DATA_HOME:-$HOME/.local/share}"
app="$data/wired"
bin="$HOME/.local/bin"
menu="$data/applications"
icons="$data/icons/hicolor/256x256/apps"
chats="$data/io.github.horizonlink.wired"
version=$(cat "$here/VERSION" 2>/dev/null || echo "")

if [ "${1:-}" = "--remove" ]; then
    rm -rf "$app"
    rm -f "$bin/wired" "$menu/wired.desktop" "$icons/wired.png"
    echo "WIRED is uninstalled."
    echo "Your identity and chats are still in $chats. Delete that folder too if you want them gone."
    exit 0
fi

if [ ! -f "$here/wired" ]; then
    echo "Run this from the folder you extracted, next to the 'wired' file." >&2
    exit 1
fi

mkdir -p "$app" "$bin" "$menu" "$icons"

# Copy next to the old one, then rename over it, so a running WIRED keeps working.
cp "$here/wired" "$app/.wired.new"
chmod 755 "$app/.wired.new"
mv -f "$app/.wired.new" "$app/wired"
cp "$here/wired.png" "$icons/wired.png"
ln -sf "$app/wired" "$bin/wired"

cat > "$menu/wired.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=WIRED
Comment=Peer-to-peer chat for you and your friends
Exec=$app/wired
Icon=wired
Terminal=false
Categories=Network;Chat;InstantMessaging;
EOF

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$menu" >/dev/null 2>&1 || true
fi

echo "WIRED ${version:+$version }is installed. Open it from your app menu, or run: wired"

case ":$PATH:" in
    *":$bin:"*) ;;
    *) echo "Note: $bin isn't in your PATH, so the 'wired' command won't work until you add it. The menu entry works either way." ;;
esac

if command -v ldconfig >/dev/null 2>&1 && ! ldconfig -p 2>/dev/null | grep -q 'libwebkit2gtk-4\.1'; then
    echo
    echo "WIRED needs WebKitGTK 4.1, which doesn't seem to be installed:"
    echo "  Arch, CachyOS:   sudo pacman -S webkit2gtk-4.1"
    echo "  Debian, Ubuntu:  sudo apt install libwebkit2gtk-4.1-0"
    echo "  Fedora:          sudo dnf install webkit2gtk4.1"
fi
