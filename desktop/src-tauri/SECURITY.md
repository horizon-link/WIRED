# Security

WIRED is a peer-to-peer chat for a small group of people who trust each other.
There is no server: each member's app keeps the group's history and syncs it
with the others. This page says plainly what that protects and what it doesn't.

## What it does

- **Identity is a key pair on your computer** (Ed25519). Your public key is your
  ID. The private key never leaves your device unless you copy it with
  **Back up key**.
- **Every event is signed.** Messages, channels, invites and joins are all
  signed by their author. A friend passing a message along can't change it or
  invent one in someone else's name. An author can't quietly replace an event
  they already sent, because other devices refuse a second, different event
  with the same number.
- **Invites are single-use and expire.** An invite carries a random secret.
  Only a hash of it is written into the group's history, so reading the
  history doesn't let anyone join. Every device checks joins with the same
  rules, so nobody has to be trusted to decide.
- **Roles are checked by everyone.** Only the group's owner can make admins,
  change anonymity mode or delete the group, and only the owner and admins can change channels or
  remove people.
  Every device applies these rules to the signed history, so a member can't
  grant themselves more.
- **Deleting erases.** When a channel or the group is deleted, each member's
  app overwrites those messages in its database as soon as it hears about it,
  including members who were offline at the time.
- **Anonymity mode stays in memory.** What's sent while it's on is never
  written to disk, and is erased for everyone when the owner turns it off.
  Closing WIRED erases your own copy. In memory, messages and files are encrypted with a key made
  fresh each run and locked out of swap. The disk only notes that a member
  sent something, not what, when or where, and that the mode was used, not
  when. It doesn't hide who wrote something
  while it's on, and it can't take back what someone saved or copied.
- **Memory stays off the disk.** WIRED turns crash dumps off for itself and
  its window. On Linux with systemd, it also runs without swap.
- **A shared screen goes only to who watches it.** It's sent straight from one
  computer to the other, encrypted, and WIRED doesn't record it. Everyone in
  the call sees that it's shared, and you see how many are watching.
- **Removing someone cuts them off.** Members' apps stop talking to them,
  their old invites stop working, and their own app erases the group. It
  can't take back what they already copied elsewhere.
- **Only members connect.** A device accepts a connection only from a member,
  or from someone holding a valid, unused invite.
- **Encrypted in transit.** Connections use QUIC with TLS 1.3, authenticated by
  the devices' keys. When a direct connection isn't possible, traffic goes
  through a relay, but the relay only sees encrypted data.
- **Files are checked.** A message carries each file's BLAKE3 fingerprint, and
  the file only counts as received if its bytes match. Files are only sent to
  members, and only files that were shared in the group. WIRED opens programs
  and scripts only by saving them, never by running them.
- **Videos play from a private local server.** It listens only on 127.0.0.1,
  under a random path made fresh each time WIRED starts, and serves only files
  WIRED already has.
- **Voice goes only to the people in the channel.** Audio travels over the
  same encrypted connections as messages, only to members who are in the same
  voice channel, and is never recorded or stored. Your microphone is only on
  while you're in a voice channel or checking it in Settings. Muting stops
  sending at once. All voice processing, including noise suppression, runs
  on your computer.
- **Link previews are off by default.** Turning them on lets the sites you get
  links to see your IP address. WIRED never fetches addresses on your own
  computer or home network for a preview.
- **The app only shows its own bundled UI**, under a strict
  Content-Security-Policy. Links in messages open in your normal browser, and
  only `http(s)` links are clickable.

## Reporting a problem

Found a bug or a security problem? Open an issue on this repository.
