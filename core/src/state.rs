//! Group state, rebuilt from the event log: who's a member, their names and
//! roles, open invites and channels. Every device runs the same rules over the same
//! events, so they all agree without a server deciding.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::Serialize;

use crate::{event::Body, files::FileRef, store::StoredEvent};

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
    /// Talk here instead of typing.
    pub voice: bool,
}

#[derive(Clone, Debug, Default)]
pub struct GroupState {
    pub group: Option<GroupInfo>,
    /// author key → display name
    pub members: BTreeMap<String, String>,
    /// author key → their profile picture
    pub avatars: BTreeMap<String, FileRef>,
    /// author key → when they joined (their signed join time, ms)
    pub joined: BTreeMap<String, i64>,
    /// Members the owner made admins. The owner isn't listed here.
    pub admins: BTreeSet<String>,
    pub channels: Vec<ChannelInfo>,
    /// Deleted channels. Their messages are erased wherever they turn up.
    pub deleted_channels: HashSet<String>,
    /// The owner deleted the group.
    pub deleted: bool,
    order: Vec<String>,
    invites: HashMap<String, i64>,
    used_invites: HashMap<String, String>,
}

pub fn token_hash(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

impl GroupState {
    /// `events` must be the group's non-message events ordered by `(ts, id)`.
    ///
    /// The owner (who created the group) and admins manage channels. Only the
    /// owner hands out admin and can delete the group.
    pub fn build(group_id: &str, events: &[StoredEvent]) -> Self {
        let mut state = Self::default();
        for stored in events {
            let p = &stored.event.payload;
            if p.group != group_id {
                continue;
            }
            let member = state.members.contains_key(&p.author);
            let manager = state.can_manage(&p.author);
            let owner = state.is_owner(&p.author);
            match &p.body {
                Body::Genesis { group_name, name } if state.group.is_none() => {
                    state.group = Some(GroupInfo {
                        id: group_id.into(),
                        name: group_name.clone(),
                        created_by: p.author.clone(),
                    });
                    state.members.insert(p.author.clone(), name.clone());
                    state.joined.insert(p.author.clone(), p.ts);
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
                        state.joined.insert(p.author.clone(), p.ts);
                    }
                }
                Body::Profile { name } if member => {
                    state.members.insert(p.author.clone(), name.clone());
                }
                Body::Avatar { file } if member => match file {
                    Some(file) => {
                        state.avatars.insert(p.author.clone(), file.clone());
                    }
                    None => {
                        state.avatars.remove(&p.author);
                    }
                },
                Body::Channel {
                    channel,
                    name,
                    voice,
                } if manager
                    && !state.deleted_channels.contains(channel)
                    && !state.channels.iter().any(|c| c.id == *channel) =>
                {
                    state.channels.push(ChannelInfo {
                        id: channel.clone(),
                        name: name.clone(),
                        voice: *voice,
                    });
                }
                Body::RenameChannel { channel, name } if manager => {
                    if let Some(c) = state.channels.iter_mut().find(|c| c.id == *channel) {
                        c.name = name.clone();
                    }
                }
                Body::DeleteChannel { channel } if manager => {
                    state.channels.retain(|c| c.id != *channel);
                    state.deleted_channels.insert(channel.clone());
                }
                Body::OrderChannels { channels } if manager => {
                    state.order = channels.clone();
                }
                Body::Role { member, admin } if owner && state.is_member(member) => {
                    if *admin && !state.is_owner(member) {
                        state.admins.insert(member.clone());
                    } else {
                        state.admins.remove(member);
                    }
                }
                Body::DeleteGroup if owner => {
                    state.deleted = true;
                }
                _ => {}
            }
        }
        let order = std::mem::take(&mut state.order);
        state.channels.sort_by_key(|c| {
            order
                .iter()
                .position(|id| *id == c.id)
                .unwrap_or(usize::MAX)
        });
        state.order = order;
        state
    }

    pub fn is_owner(&self, key: &str) -> bool {
        self.group.as_ref().is_some_and(|g| g.created_by == key)
    }

    /// Owner or admin.
    pub fn can_manage(&self, key: &str) -> bool {
        self.is_owner(key) || self.admins.contains(key)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{FORMAT_VERSION, Payload, SignedEvent, key_hex};
    use iroh::SecretKey;

    struct Log {
        events: Vec<StoredEvent>,
        ts: i64,
    }

    impl Log {
        fn add(&mut self, key: &SecretKey, body: Body) {
            self.ts += 1;
            let event = SignedEvent::create(
                key,
                &Payload {
                    v: FORMAT_VERSION,
                    group: "g".into(),
                    author: key_hex(&key.public()),
                    seq: self.ts as u64,
                    ts: self.ts,
                    body,
                },
            )
            .verify()
            .unwrap();
            self.events.push(StoredEvent {
                rid: self.ts,
                event,
                received_at: 0,
            });
        }

        fn state(&self) -> GroupState {
            GroupState::build("g", &self.events)
        }
    }

    fn channel(id: &str, name: &str) -> Body {
        Body::Channel {
            channel: id.into(),
            name: name.into(),
            voice: false,
        }
    }

    /// Owner creates the group; `other` joins with an invite.
    fn group(owner: &SecretKey, other: &SecretKey) -> Log {
        let mut log = Log {
            events: Vec::new(),
            ts: 0,
        };
        log.add(
            owner,
            Body::Genesis {
                group_name: "friends".into(),
                name: "ana".into(),
            },
        );
        log.add(owner, channel("c1", "chat"));
        log.add(
            owner,
            Body::Invite {
                token_hash: token_hash("t"),
                expires: i64::MAX / 2,
            },
        );
        log.add(
            other,
            Body::Join {
                token: "t".into(),
                name: "kei".into(),
            },
        );
        log
    }

    #[test]
    fn only_managers_change_channels() {
        let (owner, kei) = (SecretKey::generate(), SecretKey::generate());
        let mut log = group(&owner, &kei);
        log.add(&kei, channel("c2", "kei-was-here"));
        log.add(
            &kei,
            Body::RenameChannel {
                channel: "c1".into(),
                name: "mine".into(),
            },
        );
        log.add(
            &kei,
            Body::DeleteChannel {
                channel: "c1".into(),
            },
        );
        let state = log.state();
        assert_eq!(state.channels.len(), 1);
        assert_eq!(state.channels[0].name, "chat");

        // Once kei is an admin, the same things work.
        log.add(
            &owner,
            Body::Role {
                member: key_hex(&kei.public()),
                admin: true,
            },
        );
        log.add(&kei, channel("c2", "games"));
        log.add(
            &kei,
            Body::RenameChannel {
                channel: "c1".into(),
                name: "talk".into(),
            },
        );
        log.add(
            &kei,
            Body::OrderChannels {
                channels: vec!["c2".into(), "c1".into()],
            },
        );
        let names: Vec<_> = log.state().channels.into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["games", "talk"]);

        log.add(
            &kei,
            Body::DeleteChannel {
                channel: "c2".into(),
            },
        );
        let state = log.state();
        assert_eq!(state.channels.len(), 1);
        assert!(state.deleted_channels.contains("c2"));
    }

    #[test]
    fn only_the_owner_hands_out_admin_and_deletes_the_group() {
        let (owner, kei) = (SecretKey::generate(), SecretKey::generate());
        let mut log = group(&owner, &kei);
        let kei_id = key_hex(&kei.public());
        log.add(
            &owner,
            Body::Role {
                member: kei_id.clone(),
                admin: true,
            },
        );
        assert!(log.state().can_manage(&kei_id));

        // An admin can't demote the owner, delete the group, or keep admin
        // once the owner takes it back.
        log.add(
            &kei,
            Body::Role {
                member: key_hex(&owner.public()),
                admin: false,
            },
        );
        log.add(&kei, Body::DeleteGroup);
        assert!(log.state().is_owner(&key_hex(&owner.public())));
        assert!(!log.state().deleted);

        log.add(
            &owner,
            Body::Role {
                member: kei_id.clone(),
                admin: false,
            },
        );
        assert!(!log.state().can_manage(&kei_id));

        log.add(&owner, Body::DeleteGroup);
        assert!(log.state().deleted);
    }
}
