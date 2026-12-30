<p align="center">
  <img src="https://raw.githubusercontent.com/horizon-link/WIRED/main/assets/icon-256.png" width="96" alt="WIRED">
</p>

<h1 align="center">WIRED</h1>

<p align="center">
  Peer-to-peer chat for you and your friends. No servers, no accounts, written in Rust.
</p>

<p align="center">
  <a href="https://github.com/horizon-link/WIRED/actions/workflows/ci.yml"><img src="https://github.com/horizon-link/WIRED/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/license-MIT-7fe7ec" alt="MIT">
  <img src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows-7fe7ec" alt="Linux and Windows">
  <img src="https://img.shields.io/badge/built%20with-Rust-b7410e" alt="Rust">
</p>

---

Every friend's app keeps the group's history and talks directly to the others. There's nothing to host and nothing to pay for.

- Channels with full history, kept on each member's computer
- Reply to up to 5 messages at once, and @mention people by name
- Markdown: bold, italic, strike, spoilers, quotes, lists and headings
- Search messages and file names, in one channel or all of them
- Edit, delete and pin messages
- Profile pictures, and seeing who's typing
- Desktop notifications for all messages, mentions only or none
- Messages sent while you're offline wait on your friends' computers and reach you the next time you're online together, with their original times and a "while you were away" view
- If the person who wrote something is gone, any friend who has it passes it on
- Single-use invites, and every message is signed by its author
- The owner and admins manage channels and can remove people. Deleting a channel or the whole group erases it, files included, from everyone's computer
- Anonymity mode: the owner turns it on, everything sent is kept only in memory, and it's erased for everyone when it's turned off
- Connections are encrypted end to end and get through home routers on their own
- Send files of any size, with previews for pictures, videos, code and text. Big files resume if the connection drops
- Voice channels: join, talk, leave. Echo cancellation, and noise suppression with [DeepFilterNet](https://github.com/Rikorose/DeepFilterNet)
- Share an app's sound in a call, with its own volume and mute for each listener
- Share your screen or a window with its sound, compressed on the graphics card, or on the processor if there's none
- Make it yours: six themes including a Windows XP style and your own color, and IRC, column or grouped messages

![WIRED](docs/chat.png)

## Install

Download the latest version from [Releases](https://github.com/horizon-link/WIRED/releases/latest).

**Linux:** WIRED needs WebKitGTK. Most desktops have it; if not, install it first:

```sh
sudo pacman -S --needed webkit2gtk-4.1   # Arch, CachyOS, Manjaro
sudo apt install libwebkit2gtk-4.1-0     # Ubuntu 22.04+, Debian 12+, Mint
sudo dnf install webkit2gtk4.1           # Fedora
```

Then install WIRED to `~/.local` (no root; `sh install.sh --remove` uninstalls):

```sh
tar xzf wired-linux-x86_64-*.tar.gz && cd wired-linux-x86_64-*/ && sh install.sh
```

**Windows 10 and 11:** run the setup `.exe`. If Windows says "Windows protected your PC", click **More info**, then **Run anyway**. If Edge was removed from your Windows, install the [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2) first.

WIRED checks for new versions when it starts and only updates when you click **Update** in **Settings**.

## Use it

Create a group, then use **Invite someone** and send the invite to a friend. They paste it into **Join a group**.

## Build from source

On Arch-based distros (CachyOS, EndeavourOS, Arch):

```sh
sudo pacman -S --needed base-devel rustup nodejs npm webkit2gtk-4.1 alsa-lib pipewire clang cmake meson ninja nasm
rustup default stable
git clone https://github.com/horizon-link/WIRED.git
cd WIRED/client && npm install && npm run build && cd ..
cd desktop/src-tauri && cargo run --release
```

`meson` and `ninja` build WebRTC's echo cancellation. Without them, build with `cargo run --release --no-default-features` to get noise suppression only.

To try it alone, start a second copy with its own identity and history:

```sh
WIRED_DATA_DIR=/tmp/wired-2 cargo run --release
```

Copies built this way don't update themselves. Making a release is described in [docs/RELEASING.md](docs/RELEASING.md).

## How it works

Everything in a group, from invites to channels to messages, is an event signed by whoever wrote it. Each author numbers their events 1, 2, 3, so when two members connect they can see exactly what the other is missing and send it.
Peers find each other through [iroh](https://iroh.computer), which connects devices by their public keys. When a direct connection isn't possible, it falls back to n0's public relays, which only ever see encrypted traffic.

The code lives in [`core/`](core) (Rust: sync, storage, networking), [`desktop/`](desktop) (Tauri) and [`client/`](client) (React UI).

## Security

Your identity is a key stored on your computer. Use **Back up key** to save it, because there's no server to recover it from.
Everyone in a group keeps the full history on their own computer.
[SECURITY.md](SECURITY.md) has the details.

## Tests

```sh
cargo test --manifest-path core/Cargo.toml
npm --prefix client test
cargo test --manifest-path desktop/src-tauri/Cargo.toml
```

The core tests run several real nodes on one machine: joining, chatting, catching up after being offline, and relaying through a friend.

## License

[MIT](LICENSE)
