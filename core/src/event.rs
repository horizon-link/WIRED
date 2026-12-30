//! Signed events: the one thing peers exchange.
//!
//! Everything in a group, from creating it, to inviting and joining, to channels
//! and messages, is an event written by one member and signed with their key.
//! Events never change once written; each author numbers theirs 1, 2, 3…
//!
//! The signature covers the exact JSON text in `payload`, which is stored and
//! sent as-is. A future version can add fields or event kinds, and older apps
//! can still check signatures and pass those events along unchanged.

use iroh::{PublicKey, SecretKey, Signature};
use serde::{Deserialize, Serialize};

use crate::files::{FileRef, MAX_FILES_PER_MESSAGE};

/// Bumped only for changes older apps can't understand at all.
pub const FORMAT_VERSION: u32 = 1;
/// What's sent in anonymity mode. Apps from before it existed refuse this
/// version, so they never keep something they wouldn't know to erase.
pub const ANONYMOUS_VERSION: u32 = 2;

pub const MAX_TEXT_CHARS: usize = 4000;
/// A message can reply to this many others at once.
pub const MAX_REPLIES: usize = 5;
/// At most this many members mentioned in one message.
pub const MAX_MENTIONS: usize = 50;
pub const MAX_NAME_CHARS: usize = 32;
pub const MAX_CHANNELS: usize = 200;
/// Profile pictures are made small before sending; this is the most allowed.
pub const MAX_AVATAR_BYTES: u64 = 512 * 1024;
/// The kinds of picture a profile picture can be.
pub const AVATAR_MIMES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Body {
    /// The first event of a group, written by its creator.
    Genesis {
        group_name: String,
        name: String,
    },
    /// Changes the author's display name.
    Profile {
        name: String,
    },
    /// Announces an invite. Only a hash of the secret token is shared, so the
    /// group's history can't be used to forge a join.
    Invite {
        token_hash: String,
        expires: i64,
    },
    /// Written by a newcomer, proving they hold an invite token.
    Join {
        token: String,
        name: String,
    },
    Channel {
        channel: String,
        name: String,
        /// A voice channel. Older apps show it as a text channel.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        voice: bool,
    },
    Message {
        channel: String,
        text: String,
        /// Attached files. Older apps ignore this and show only the text.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<FileRef>,
        /// Ids of the messages this one replies to (up to [`MAX_REPLIES`]).
        /// Older apps ignore it and show only the text.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        replies: Vec<String>,
        /// Members mentioned with @name in the text, by key.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mentions: Vec<String>,
    },
    /// The owner makes a member an admin, or takes it back.
    Role {
        member: String,
        admin: bool,
    },
    /// The owner or an admin takes someone out of the group. What they wrote
    /// stays. They can come back with a new invite.
    Remove {
        member: String,
    },
    RenameChannel {
        channel: String,
        name: String,
    },
    /// Erases the channel and all its messages on every member's computer.
    DeleteChannel {
        channel: String,
    },
    /// The channel list's order, top to bottom.
    OrderChannels {
        channels: Vec<String>,
    },
    /// The owner erases the whole group on every member's computer.
    DeleteGroup,
    /// The owner turns anonymity mode on or off. Turning it off erases
    /// everything sent while it was on, on every member's computer. Its time is
    /// always 0: when it happened isn't anyone's to keep.
    Anonymous {
        on: bool,
    },
    /// The author's profile picture, or none to take it away. A small picture
    /// file that everyone downloads by itself. Older apps keep and pass it on.
    Avatar {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<FileRef>,
    },
    /// New text for one of the author's own messages. The latest one counts.
    Edit {
        channel: String,
        message: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mentions: Vec<String>,
    },
    /// Erases one of the author's own messages, and its edits, on every
    /// member's computer.
    Delete {
        channel: String,
        message: String,
    },
    /// Pins a message in its channel, or takes the pin off. Any member can.
    Pin {
        channel: String,
        message: String,
        pinned: bool,
    },
    /// A kind from a newer version. Kept and forwarded, not shown.
    #[serde(other)]
    Unknown,
}

impl Body {
    pub fn kind(&self) -> &'static str {
        match self {
            Body::Genesis { .. } => "genesis",
            Body::Profile { .. } => "profile",
            Body::Invite { .. } => "invite",
            Body::Join { .. } => "join",
            Body::Channel { .. } => "channel",
            Body::Message { .. } => "message",
            Body::Role { .. } => "role",
            Body::Remove { .. } => "remove",
            Body::RenameChannel { .. } => "rename_channel",
            Body::DeleteChannel { .. } => "delete_channel",
            Body::OrderChannels { .. } => "order_channels",
            Body::DeleteGroup => "delete_group",
            Body::Anonymous { .. } => "anonymous",
            Body::Avatar { .. } => "avatar",
            Body::Edit { .. } => "edit",
            Body::Delete { .. } => "delete",
            Body::Pin { .. } => "pin",
            Body::Unknown => "unknown",
        }
    }

    pub fn channel(&self) -> Option<&str> {
        match self {
            Body::Message { channel, .. }
            | Body::Channel { channel, .. }
            | Body::RenameChannel { channel, .. }
            | Body::DeleteChannel { channel }
            | Body::Edit { channel, .. }
            | Body::Delete { channel, .. }
            | Body::Pin { channel, .. } => Some(channel),
            _ => None,
        }
    }

    /// The message an edit, deletion or pin is about.
    pub fn target(&self) -> Option<&str> {
        match self {
            Body::Edit { message, .. }
            | Body::Delete { message, .. }
            | Body::Pin { message, .. } => Some(message),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Payload {
    pub v: u32,
    pub group: String,
    /// Hex-encoded public key of the writer.
    pub author: String,
    /// 1, 2, 3… per author. Lets peers see exactly what they're missing.
    pub seq: u64,
    /// When the author wrote it, in unix milliseconds (their clock). 0 for
    /// [`Body::Anonymous`].
    pub ts: i64,
    pub body: Body,
    /// The anonymity mode session this is part of: the id of the event that
    /// turned it on. Only messages and what's about them have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// What travels between peers and sits in the database.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SignedEvent {
    pub payload: String,
    pub sig: String,
}

/// A signed event whose signature has been checked.
#[derive(Clone, Debug)]
pub struct Event {
    /// BLAKE3 hash of the payload text.
    pub id: String,
    pub payload: Payload,
    pub signed: SignedEvent,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum EventError {
    #[error("payload is not valid JSON for this version")]
    BadPayload,
    #[error("unknown format version {0}")]
    Version(u32),
    #[error("bad author key")]
    BadAuthor,
    #[error("bad signature encoding")]
    BadSignature,
    #[error("signature does not match")]
    Forged,
    #[error("field too long")]
    TooLong,
}

pub fn key_hex(key: &PublicKey) -> String {
    hex::encode(key.as_bytes())
}

pub fn parse_key(hex_key: &str) -> Option<PublicKey> {
    let bytes: [u8; 32] = hex::decode(hex_key).ok()?.try_into().ok()?;
    PublicKey::from_bytes(&bytes).ok()
}

fn within_limits(body: &Body) -> bool {
    let short = |s: &str| s.chars().count() <= MAX_NAME_CHARS;
    match body {
        Body::Genesis { group_name, name } => short(group_name) && short(name),
        Body::Profile { name } | Body::Join { name, .. } => short(name),
        Body::Channel { name, .. } | Body::RenameChannel { name, .. } => short(name),
        Body::Message {
            text,
            files,
            replies,
            mentions,
            ..
        } => {
            text.chars().count() <= MAX_TEXT_CHARS
                && files.len() <= MAX_FILES_PER_MESSAGE
                && files.iter().all(FileRef::within_limits)
                && replies.len() <= MAX_REPLIES
                && replies.iter().all(|r| r.len() <= 64)
                && mentions.len() <= MAX_MENTIONS
                && mentions.iter().all(|m| m.len() <= 64)
        }
        Body::Edit {
            channel,
            message,
            text,
            mentions,
        } => {
            channel.len() <= 64
                && message.len() <= 64
                && text.chars().count() <= MAX_TEXT_CHARS
                && mentions.len() <= MAX_MENTIONS
                && mentions.iter().all(|m| m.len() <= 64)
        }
        Body::Delete { channel, message }
        | Body::Pin {
            channel, message, ..
        } => channel.len() <= 64 && message.len() <= 64,
        Body::Role { member, .. } | Body::Remove { member } => member.len() <= 64,
        Body::DeleteChannel { channel } => channel.len() <= 64,
        Body::OrderChannels { channels } => {
            channels.len() <= MAX_CHANNELS && channels.iter().all(|c| c.len() <= 64)
        }
        Body::Avatar { file } => file.as_ref().is_none_or(|f| {
            f.within_limits()
                && f.size <= MAX_AVATAR_BYTES
                && AVATAR_MIMES.contains(&f.mime.as_str())
        }),
        Body::Invite { .. } | Body::DeleteGroup | Body::Anonymous { .. } | Body::Unknown => true,
    }
}

impl SignedEvent {
    pub fn create(secret: &SecretKey, payload: &Payload) -> Self {
        let text = serde_json::to_string(payload).expect("payload serializes");
        let sig = secret.sign(text.as_bytes());
        SignedEvent {
            payload: text,
            sig: hex::encode(sig.to_bytes()),
        }
    }

    /// Checks the signature and limits, and returns the parsed event.
    pub fn verify(&self) -> Result<Event, EventError> {
        let payload: Payload =
            serde_json::from_str(&self.payload).map_err(|_| EventError::BadPayload)?;
        let version = if payload.session.is_some() {
            ANONYMOUS_VERSION
        } else {
            FORMAT_VERSION
        };
        if payload.v != version {
            return Err(EventError::Version(payload.v));
        }
        if let Some(session) = &payload.session {
            let body = &payload.body;
            if !matches!(body, Body::Message { .. }) && body.target().is_none() {
                return Err(EventError::BadPayload);
            }
            if session.len() > 64 {
                return Err(EventError::TooLong);
            }
        }
        let author = parse_key(&payload.author).ok_or(EventError::BadAuthor)?;
        let sig_bytes: [u8; 64] = hex::decode(&self.sig)
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or(EventError::BadSignature)?;
        author
            .verify(self.payload.as_bytes(), &Signature::from_bytes(&sig_bytes))
            .map_err(|_| EventError::Forged)?;
        if !within_limits(&payload.body) {
            return Err(EventError::TooLong);
        }
        Ok(Event {
            id: blake3::hash(self.payload.as_bytes()).to_hex().to_string(),
            payload,
            signed: self.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(secret: &SecretKey, body: Body) -> Payload {
        Payload {
            v: FORMAT_VERSION,
            group: "g".into(),
            author: key_hex(&secret.public()),
            seq: 1,
            ts: 1_700_000_000_000,
            body,
            session: None,
        }
    }

    #[test]
    fn signed_events_verify() {
        let key = SecretKey::generate();
        let p = payload(
            &key,
            Body::Message {
                channel: "c".into(),
                text: "hello".into(),
                files: Vec::new(),
                replies: Vec::new(),
                mentions: Vec::new(),
            },
        );
        let event = SignedEvent::create(&key, &p).verify().unwrap();
        assert_eq!(event.payload, p);
        assert_eq!(event.id.len(), 64);
    }

    #[test]
    fn edited_text_is_caught() {
        let key = SecretKey::generate();
        let p = payload(
            &key,
            Body::Message {
                channel: "c".into(),
                text: "hello".into(),
                files: Vec::new(),
                replies: Vec::new(),
                mentions: Vec::new(),
            },
        );
        let mut signed = SignedEvent::create(&key, &p);
        signed.payload = signed.payload.replace("hello", "hullo");
        assert_eq!(signed.verify().unwrap_err(), EventError::Forged);
    }

    #[test]
    fn someone_else_cannot_sign_as_you() {
        let me = SecretKey::generate();
        let impostor = SecretKey::generate();
        let p = payload(&me, Body::Profile { name: "me".into() });
        let forged = SignedEvent::create(&impostor, &p);
        assert_eq!(forged.verify().unwrap_err(), EventError::Forged);
    }

    #[test]
    fn oversized_messages_are_rejected() {
        let key = SecretKey::generate();
        let text = "x".repeat(MAX_TEXT_CHARS + 1);
        let p = payload(
            &key,
            Body::Message {
                channel: "c".into(),
                text,
                files: Vec::new(),
                replies: Vec::new(),
                mentions: Vec::new(),
            },
        );
        let signed = SignedEvent::create(&key, &p);
        assert_eq!(signed.verify().unwrap_err(), EventError::TooLong);
    }

    #[test]
    fn unknown_kinds_from_newer_versions_still_verify() {
        let key = SecretKey::generate();
        let p = payload(&key, Body::Profile { name: "x".into() });
        let text = serde_json::to_string(&p).unwrap().replace(
            r#""kind":"profile","name":"x""#,
            r#""kind":"reaction","emoji":"*""#,
        );
        let sig = hex::encode(key.sign(text.as_bytes()).to_bytes());
        let event = SignedEvent { payload: text, sig }.verify().unwrap();
        assert_eq!(event.payload.body, Body::Unknown);
    }
}
