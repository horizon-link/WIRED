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
- **Roles are checked by everyone.** Only the group's owner can make admins
  or delete the group, and only the owner and admins can change channels.
  Every device applies these rules to the signed history, so a member can't
  grant themselves more.
- **Deleting erases.** When a channel or the group is deleted, each member's
  app overwrites those messages in its database as soon as it hears about it,
  including members who were offline at the time.
- **Only members connect.** A device accepts a connection only from a member,
  or from someone holding a valid, unused invite.
- **Encrypted in transit.** Connections use QUIC with TLS 1.3, authenticated by
  the devices' keys. When a direct connection isn't possible, traffic goes
  through a relay, but the relay only sees encrypted data.
- **The app only shows its own bundled UI**, under a strict
  Content-Security-Policy. Links in messages open in your normal browser, and
  only `http(s)` links are clickable.

## Reporting a problem

Found a bug or a security problem? Open an issue on this repository.
