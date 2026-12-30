# Changelog

What changed in each version of WIRED. Versions follow
[semantic versioning](https://semver.org): `major.minor.patch`.

## [Unreleased]

## [0.18.0] - 2026-12-30

### Added

- While you watch a screen, its corner shows the size, the frames per second, and whether your graphics card (GPU) or processor (CPU) plays it.

### Changed

- On Linux, the graphics card plays a shared screen when it can.

## [0.17.0] - 2026-12-30

### Added

- Share your screen or one window in a call, with its sound. Up to 1440p, at 30 or 60 frames per second. Friends choose to watch, and each has a volume slider in the corner of the screen, full screen, and a small player that stays open in other channels. The graphics card compresses the video. Without one, or if it fails, the processor does. On Windows it needs Windows 10 version 2004 or later.
- Share an app's sound in a call, like music from TIDAL or Spotify. It joins as its own tile, where everyone can mute it or change its volume just for themselves. On Windows it needs Windows 10 version 2004 or later.

### Changed

- Calls play in stereo, and a busy computer or Bluetooth headphones cause fewer gaps in the sound.

### Fixed

- The circle on sliders stays inside the bar.

## [0.16.0] - 2026-12-29

### Added

- Anonymity mode. While the owner has it on (Settings, General), WIRED changes to contrasting colors for everyone, and turning it off erases every message and file sent in the meantime for everyone. Until then they're only kept in memory, encrypted, and never written to disk unless someone saves a file. Files can be up to 100 MB in it. Notifications don't say who wrote or what. Everyone needs this version: older ones don't receive these messages.

### Changed

- WIRED no longer leaves crash dumps, and on Linux with systemd it doesn't use swap.

### Fixed

- Sending a message while scrolled up takes you down to it.

## [0.15.0] - 2026-12-24

### Added

- WIRED asks before opening a link, and shows where it really goes. You can stop it for that site from there, or for every link in Settings, Files.
- WIRED asks before sending files, with their names and sizes, however you add them. You can turn it off from there, or in Settings, Files.

### Fixed

- Going to a message from the search or the pins works the first time, also when it's old.

## [0.14.0] - 2026-12-24

### Added

- Search messages and file names, in one channel or in all of them. Ctrl+F opens it, and results take you to the message.
- The owner and admins can remove someone from the group, from their card. The group is erased on their computer, their messages stay, and they need a new invite to come back. Everyone in the group needs this version for it to work.
- Text files show a preview like code does, whatever their extension.
- A Copy button on code and text previews, and on code blocks in messages. For a file, it copies all of it.

### Fixed

- Scrolling up works past the last 1000 messages.
- Opening and scrolling a channel with thousands of messages is fast again.
- Catching up on thousands of messages no longer freezes the app, and "While you were away" shows the latest ones even when there are more than 100.

## [0.13.0] - 2026-12-24

### Added

- Appearance has a Login screen option: WIRED's own scene, or your picture.

### Changed

- On the login screen, your picture shows without the poles and wires, and WIRED's name is easier to read over it.

## [0.12.0] - 2026-12-23

### Added

- WIRED opens on a login screen, where you can update before going in.
- An arrow in the corner of a channel takes you to the latest message, and counts new ones while you're reading further up.

### Changed

- The Appearance settings fit without scrolling. The color wheel opens from a button.
- Turning the background off turns it off in voice channels too.

## [0.11.0] - 2026-12-23

### Added

- Settings has a Files tab. Choose what downloads by itself (up to 10 MB, only pictures or nothing) and how much space downloads may take. When it's full, the oldest downloads are removed. Files you sent stay.
- See how much space WIRED uses, and remove all downloads at once.

## [0.10.1] - 2026-12-23

### Changed

- Deleting a message, a channel or the group erases its files too, on everyone's computer. Copies saved elsewhere stay.

### Fixed

- Files left behind by messages and channels deleted earlier are cleaned up the next time WIRED starts.

## [0.10.0] - 2026-12-23

### Added

- Edit and delete your own messages. Hover one for the buttons, or press the up arrow in an empty box to edit your last one. Deleting erases it on everyone's computer.
- Pin messages. The Pinned button at the top of a channel lists them.
- Desktop notifications while WIRED isn't in front. Choose all new messages, mentions only or none in Settings.

## [0.9.2] - 2026-12-22

### Changed

- Choosing the part of a profile picture happens in a bigger window that shows the whole picture.

### Fixed

- Choosing a profile picture said every picture couldn't be read.

## [0.9.1] - 2026-12-22

### Changed

- After choosing a profile picture, drag and zoom to pick the part of it to show.

### Fixed

- Letting go of a drag outside a window no longer closes it.

## [0.9.0] - 2026-12-22

### Added

- Profile pictures: click your name at the bottom left to choose one. Everyone gets it by themselves.
- See who's typing under the message box.

### Changed

- "My picture" backgrounds show behind voice channels too.

### Fixed

- The Fade slider's knob could slip past the ends of the bar.

## [0.8.0] - 2026-12-22

### Added

- Markdown in messages: **bold**, *italic*, ~~strike~~, ||spoilers||, quotes, lists and headings. Type `.markdown` to see how.

### Changed

- Reply quotes and link previews never show what's inside a spoiler.

## [0.7.0] - 2026-12-22

### Added

- Reply to messages: hover a message and press Reply. One message can answer up to 5 others, and each one can be taken off before sending. Click a quote to jump to the original.
- @mentions: typing @ suggests names, and messages that mention you are highlighted.

### Changed

- `.help` no longer explains the Enter key.

## [0.6.0] - 2026-12-22

### Added

- Click anyone's name to see their card: role, whether they're online, and when they joined.
- Mute someone for yourself, or set their volume, from their card. Saved on your computer only.

### Changed

- Making or removing admins moved to the person's card.
- If WIRED can't open its window on Windows, it now says why instead of not appearing, and offers Microsoft's WebView2 page when that's the cause.
- The README lists what to install first on each Linux distro and on Windows.

### Fixed

- Someone in a voice channel could stay invisible to a friend (or seem stuck in it after leaving) if one message got lost. Where you are in voice is now repeated every few seconds during a call.

## [0.5.0] - 2026-12-22

### Added

- Voice channels. Click one to join and talk; leave whenever you like. New groups start with one, and the owner and admins can make more (New channel, Voice).
- A call screen with everyone in the channel. Whoever is talking lights up, and you can set each person's volume.
- Mute, deafen and leave, on the call screen and in a bar at the bottom of the channel list while you're connected.
- Settings, Voice: choose your microphone and speakers, check your microphone with a level meter (and hear yourself), and set how loud counts as talking, or leave it automatic.
- Echo cancellation, noise suppression and automatic volume (WebRTC), each with its own switch. Anything switched off uses no processing at all.
- Strong noise suppression (DeepFilterNet), which also removes sudden and changing noise, even while you talk.
- Voice activation can ignore sounds that aren't speech.

### Security

- Voice only goes to members in the same voice channel, over the same encrypted connections as messages. Nothing is recorded.

## [0.4.0] - 2026-12-16

### Added

- Send files: pictures, videos, audio, code and documents, with small previews. Use the + button, drag them onto the chat, or paste with Ctrl+V (screenshots, copied pictures, and files copied in your file manager).
- An audio player with play, seek and volume.
- No size limit. Big files are shared straight from where they are, download when you click, and pick up where they stopped if the connection drops. Any friend who has a file can pass it on.
- Small files (up to 10 MB) download by themselves so previews show right away.
- Code files and ```code blocks``` get syntax colors.
- A picture viewer that fills the window: scroll to zoom toward the mouse, drag to move around, double-click to switch between fitting and actual size.
- Optional link previews (title and picture), off by default. YouTube links show the video's title, channel and thumbnail.
- Background picture behind the messages: the theme's own art or one of your pictures, with a fade slider.
- Settings has a button to open the folder where your files are kept.

### Changed

- Links open in your browser with a normal click.
- Channels are reordered by dragging them with the mouse, which now works alongside dropping files.

### Security

- Files are checked against their fingerprint, so a damaged or swapped file is thrown away.
- Programs and scripts can only be saved, not opened from WIRED.
- Files stay on your computer when their channel or group is deleted.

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
