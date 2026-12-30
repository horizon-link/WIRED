//! WIRED's peer-to-peer core: identity, signed events, local storage and sync.
//!
//! There is no server. Each person's app keeps a full copy of the group and
//! syncs with whichever members are online. See [`node`] for how sync works.

pub mod event;
pub mod files;
pub mod node;
pub mod screen;
pub mod sealed;
pub mod state;
pub mod store;

pub use files::{AutoDownload, FileRef, FileSettings, Local, Storage};
pub use node::{
    Author, Found, Member, MessagePage, MessageView, Network, Node, NodeEvent, Options, ReplyView,
    Status, VoiceMember, VoicePacket, VoicePresence, VoiceState, now_ms, restore_identity,
};
pub use state::{ChannelInfo, GroupInfo};
