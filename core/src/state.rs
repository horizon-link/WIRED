//! Group state, rebuilt from the event log: who's a member, their names,
//! open invites and channels. Every device runs the same rules over the same
//! events, so they all agree without a server deciding.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;

use crate::{event::Body, store::StoredEvent};

/// A join may arrive a little after its invite expired because of clock drift.
const CLOCK_SLACK_MS: i64 = 5 * 60 * 1000;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct GroupInfo {
    pub id: String,
    pub name: String,
    pub created_by: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ChannelInfo {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default)]
pub struct GroupState {
    pub group: Option<GroupInfo>,
    /// author key → display name
    pub members: BTreeMap<String, String>,
    pub channels: Vec<ChannelInfo>,
    invites: HashMap<String, i64>,
    used_invites: HashMap<String, String>,
}

pub fn token_hash(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

impl GroupState {
    /// `events` must be the group's non-message events ordered by `(ts, id)`.
    pub fn build(group_id: &str, events: &[StoredEvent]) -> Self {
        let mut state = Self::default();
        for stored in events {
            let p = &stored.event.payload;
            if p.group != group_id {
                continue;
            }
            let member = state.members.contains_key(&p.author);
            match &p.body {
                Body::Genesis { group_name, name } if state.group.is_none() => {
                    state.group = Some(GroupInfo {
                        id: group_id.into(),
                        name: group_name.clone(),
                        created_by: p.author.clone(),
                    });
                    state.members.insert(p.author.clone(), name.clone());
                }
                Body::Invite {
                    token_hash,
                    expires,
                } if member => {
                    state.invites.insert(token_hash.clone(), *expires);
                }
                Body::Join { token, name } if !member => {
                    let hash = self::token_hash(token);
                    let valid = state
                        .invites
                        .get(&hash)
                        .is_some_and(|expires| p.ts <= expires + CLOCK_SLACK_MS)
                        && !state.used_invites.contains_key(&hash);
                    if valid {
                        state.used_invites.insert(hash, p.author.clone());
                        state.members.insert(p.author.clone(), name.clone());
                    }
                }
                Body::Profile { name } if member => {
                    state.members.insert(p.author.clone(), name.clone());
                }
                Body::Channel { channel, name }
                    if member && !state.channels.iter().any(|c| c.id == *channel) =>
                {
                    state.channels.push(ChannelInfo {
                        id: channel.clone(),
                        name: name.clone(),
                    });
                }
                _ => {}
            }
        }
        state
    }

    pub fn is_member(&self, key: &str) -> bool {
        self.members.contains_key(key)
    }

    /// Can someone holding `token` join (or finish joining) now?
    /// A token is accepted again for the same person, so a newcomer whose
    /// first connection dropped can still finish.
    pub fn invite_usable(&self, token: &str, who: &str, now: i64) -> bool {
        let hash = token_hash(token);
        let open = self
            .invites
            .get(&hash)
            .is_some_and(|expires| now <= *expires + CLOCK_SLACK_MS);
        match self.used_invites.get(&hash) {
            Some(user) => user == who,
            None => open,
        }
    }

    pub fn member_ids(&self) -> HashSet<String> {
        self.members.keys().cloned().collect()
    }
}
