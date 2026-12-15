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
- **Only members connect.** A device accepts a connection only from a member,
  or from someone holding a valid, unused invite.
- **Encrypted in transit.** Connections use QUIC with TLS 1.3, authenticated by
  the devices' keys. When a direct connection isn't possible, traffic goes
  through a relay, but the relay only sees encrypted data.
- **The app only shows its own bundled UI**, under a strict
  Content-Security-Policy. Links in messages open in your normal browser, and
  only `http(s)` links are clickable.

## What it doesn't do (yet)

- **History is stored unencrypted on each member's computer.** Anyone with
  access to a member's disk can read the group. Use disk encryption.
- **Every member has everything.** Leaving a group, or removing someone, isn't
  supported yet, and a member can always keep what they've seen.
- **Losing your key means losing your identity.** Back it up. On a new
  computer, restore the key and join with a fresh invite from a friend. Your
  history then syncs back from them.
- **Not anonymous.** Friends you connect to directly see your IP address. The
  public relays from n0 see IP addresses and connection times (not content),
  and are meant for hobby use with no uptime guarantee.
- **Clocks are trusted.** A message shows the time its author's computer
  reported.
- **Not audited.** This is a personal project. Don't rely on it where a
  mistake could put someone in danger.

## Reporting a problem

Please use GitHub's **private vulnerability reporting** on this repository
(Security tab → "Report a vulnerability") instead of opening a public issue.
