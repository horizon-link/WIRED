# Changelog

What changed in each version of WIRED. Versions follow
[semantic versioning](https://semver.org): `major.minor.patch`.

## [Unreleased]

## [0.3.0] - 2026-12-16

### Added

- Appearance settings, in a new tab in Settings. Saved on your computer only.
- Themes: WIRED, Windows XP style, Amber, Light, Navi, and Custom, where you pick the main color on a color wheel.
- Message styles: Columns, IRC, and Grouped with initials avatars.
- Square or rounded corners, three text sizes, and compact or comfortable spacing.

### Changed

- Settings is split into General and Appearance tabs, and scrolls when the window is small.

## [0.2.0] - 2026-12-16

### Added

- Admins. The owner can make members admins and take it back. Admins manage channels; only the owner can delete the group.
- Rename, delete and drag to reorder channels. Deleting a channel erases it and its messages on everyone's computer, including people who were offline.
- The owner can delete the whole group. It's erased on every member's computer, even for those who come back online later.

### Changed

- New groups start with a channel called "chat".
- Simpler update section in Settings: your version, and an Update button when there's a new one.
- The first screen shows your version, and offers new versions there too.
- Shorter, plainer text throughout the app.
- Only the owner and admins can create channels.

### Removed

- The menu bar at the top of the window.
- Alt+↑/↓ to switch channels.
- The "Check for updates when WIRED starts" option. WIRED always checks at startup and when you open Settings.

## [0.1.0] - 2026-12-15

### Added

- Peer-to-peer groups with channels and full history, kept on each member's computer.
- Offline delivery: messages wait on your friends' computers and reach you the next time you're online together, with their original times.
- A "while you were away" view and an unread line in each channel.
- Single-use invites, signed messages, and backing up and restoring your key.
- Linux and Windows releases, built automatically from a version tag.
- Settings with your current version, the newest version and a button to update. Updates are checked for damage before they're installed.
