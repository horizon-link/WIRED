//! Group state, rebuilt from the event log: who's a member, their names and
//! roles, open invites and channels. Every device runs the same rules over the same
//! events, so they all agree without a server deciding.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::Serialize;

use crate::{event::Body, files::FileRef, store::StoredEvent};

/// Room for clocks that don't quite agree, like a join that seems to come a
/// little after its invite expired.
const CLOCK_SLACK_MS: i64 = 5 * 60 * 1000;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct GroupInfo {
    pub id: String,
    pub name: String,
    pub created_by: String,
    /// Anonymity mode's current session, while it's on.
    pub anonymous: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ChannelInfo {
    pub id: String,
    pub name: String,
    /// Talk here instead of typing.
    pub voice: bool,
}

/// Someone who was taken out of the group.
#[derive(Clone, Debug, PartialEq)]
pub struct Removed {
    /// Their name back then, for the messages they left.
    pub name: String,
    pub ts: i64,
    /// The id of the event that removed them.
    pub event: String,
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
    /// People who were removed and haven't come back.
    pub removed: BTreeMap<String, Removed>,
    pub channels: Vec<ChannelInfo>,
    /// Deleted channels. Their messages are erased wherever they turn up.
    pub deleted_channels: HashSet<String>,
    /// Anonymity mode sessions that are over. What was sent in them is erased
    /// wherever it turns up.
    pub ended_sessions: HashSet<String>,
    /// The owner deleted the group.
    pub deleted: bool,
    order: Vec<String>,
    /// token hash → when it expires and who made it
    invites: HashMap<String, (i64, String)>,
    /// token hash → who joined with it (nobody, once that person was removed)
    used_invites: HashMap<String, String>,
    /// Every (person, token hash) that showed up with a known invite.
    arrived: HashSet<(String, String)>,
}

pub fn token_hash(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

impl GroupState {
    /// `events` must be the group's non-message events ordered by `(ts, id)`.
    ///
    /// The owner (who created the group) and admins manage channels. Only the
    /// owner hands out admin, turns anonymity mode on and off, and can delete the
    /// group. Admins can remove members,
    /// and the owner can remove admins too.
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
            if let Body::Join { token, .. } = &p.body {
                let hash = self::token_hash(token);
                if state.invites.contains_key(&hash) {
                    state.arrived.insert((p.author.clone(), hash));
                }
            }
            match &p.body {
                Body::Genesis { group_name, name } if state.group.is_none() => {
                    state.group = Some(GroupInfo {
                        id: group_id.into(),
                        name: group_name.clone(),
                        created_by: p.author.clone(),
                        anonymous: None,
                    });
                    state.members.insert(p.author.clone(), name.clone());
                    state.joined.insert(p.author.clone(), p.ts);
                }
                Body::Invite {
                    token_hash,
                    expires,
                } if member => {
                    state
                        .invites
                        .insert(token_hash.clone(), (*expires, p.author.clone()));
                }
                Body::Join { token, name } if !member => {
                    let hash = self::token_hash(token);
                    let valid = state
                        .invites
                        .get(&hash)
                        .is_some_and(|(expires, _)| p.ts <= expires + CLOCK_SLACK_MS)
                        && !state.used_invites.contains_key(&hash);
                    if valid {
                        state.used_invites.insert(hash, p.author.clone());
                        state.members.insert(p.author.clone(), name.clone());
                        state.joined.insert(p.author.clone(), p.ts);
                        state.removed.remove(&p.author);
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
                Body::Remove { member } if state.can_remove(&p.author, member) => {
                    let name = state.members.remove(member).unwrap_or_default();
                    state.joined.remove(member);
                    state.avatars.remove(member);
                    state.admins.remove(member);
                    // Neither the invite they used nor the ones they made
                    // and nobody used yet can bring them back.
                    for who in state.used_invites.values_mut().filter(|w| *w == member) {
                        who.clear();
                    }
                    let used = &state.used_invites;
                    state
                        .invites
                        .retain(|hash, (_, by)| by != member || used.contains_key(hash));
                    state.removed.insert(
                        member.clone(),
                        Removed {
                            name,
                            ts: p.ts,
                            event: stored.event.id.clone(),
                        },
                    );
                }
                Body::DeleteGroup if owner => {
                    state.deleted = true;
                }
                _ => {}
            }
        }
        state.follow_anonymity(group_id, events);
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

    /// Turning anonymity mode on and off carries no time, so nobody's computer
    /// keeps when it happened. The owner's own numbering gives the order.
    fn follow_anonymity(&mut self, group_id: &str, events: &[StoredEvent]) {
        let mut changes: Vec<(u64, bool, &String)> = events
            .iter()
            .filter(|e| e.event.payload.group == group_id)
            .filter(|e| self.is_owner(&e.event.payload.author))
            .filter_map(|e| match e.event.payload.body {
                Body::Anonymous { on } => Some((e.event.payload.seq, on, &e.event.id)),
                _ => None,
            })
            .collect();
        changes.sort();
        let Some(group) = &mut self.group else { return };
        for (_, on, id) in changes {
            if !on {
                self.ended_sessions.extend(group.anonymous.take());
            } else if group.anonymous.is_none() {
                group.anonymous = Some(id.clone());
            }
        }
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

    /// The owner can remove anyone else, admins only regular members.
    pub fn can_remove(&self, who: &str, member: &str) -> bool {
        self.is_member(member)
            && who != member
            && (self.is_owner(who) || (self.admins.contains(who) && !self.can_manage(member)))
    }

    /// The name to show on something `author` wrote at `ts`. People who were
    /// removed keep it on what they wrote before that.
    pub fn author_name(&self, author: &str, ts: i64) -> Option<&String> {
        self.members.get(author).or_else(|| {
            self.removed
                .get(author)
                .filter(|r| ts <= r.ts + CLOCK_SLACK_MS)
                .map(|r| &r.name)
        })
    }

    /// Whether `who` showed up with this invite, and the invite is known.
    pub fn has_arrived(&self, who: &str, token: &str) -> bool {
        self.arrived.contains(&(who.into(), token_hash(token)))
    }

    /// Can someone holding `token` join (or finish joining) now?
    /// A token is accepted again for the same person, so a newcomer whose
    /// first connection dropped can still finish.
    pub fn invite_usable(&self, token: &str, who: &str, now: i64) -> bool {
        let hash = token_hash(token);
        let open = self
            .invites
            .get(&hash)
            .is_some_and(|(expires, _)| now <= *expires + CLOCK_SLACK_MS);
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
                    session: None,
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

        /// Like the real thing: anonymity mode's changes have no time, so they
        /// come before everything else.
        fn without_times(&self) -> GroupState {
            let mut events = self.events.clone();
            for e in &mut events {
                if matches!(e.event.payload.body, Body::Anonymous { .. }) {
                    e.event.payload.ts = 0;
                }
            }
            events.sort_by(|a, b| {
                let key = |e: &StoredEvent| (e.event.payload.ts, e.event.id.clone());
                key(a).cmp(&key(b))
            });
            GroupState::build("g", &events)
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

    fn remove(who: &SecretKey) -> Body {
        Body::Remove {
            member: key_hex(&who.public()),
        }
    }

    /// `by` invites `who`, who joins.
    fn join(log: &mut Log, by: &SecretKey, who: &SecretKey, token: &str) {
        log.add(
            by,
            Body::Invite {
                token_hash: token_hash(token),
                expires: i64::MAX / 2,
            },
        );
        log.add(
            who,
            Body::Join {
                token: token.into(),
                name: token.into(),
            },
        );
    }

    #[test]
    fn who_can_remove_whom() {
        let [owner, kei, mika, rei] = std::array::from_fn(|_| SecretKey::generate());
        let id = |k: &SecretKey| key_hex(&k.public());
        let mut log = group(&owner, &kei);
        join(&mut log, &owner, &mika, "mika");
        join(&mut log, &owner, &rei, "rei");

        log.add(&mika, remove(&rei));
        assert!(log.state().is_member(&id(&rei)), "members can't");

        for admin in [&kei, &mika] {
            log.add(
                &owner,
                Body::Role {
                    member: id(admin),
                    admin: true,
                },
            );
        }
        log.add(&kei, remove(&owner));
        log.add(&kei, remove(&mika));
        log.add(&owner, remove(&owner));
        let state = log.state();
        assert!(state.is_member(&id(&owner)));
        assert!(
            state.is_member(&id(&mika)),
            "admins can't remove each other"
        );

        log.add(&kei, remove(&rei));
        log.add(&owner, remove(&mika));
        let state = log.state();
        assert!(!state.is_member(&id(&rei)));
        assert!(!state.is_member(&id(&mika)));
        assert!(!state.can_manage(&id(&mika)));
        // What they wrote before keeps their name; what comes later doesn't show.
        let gone = &state.removed[&id(&rei)];
        assert_eq!(state.author_name(&id(&rei), gone.ts - 1).unwrap(), "rei");
        assert!(
            state
                .author_name(&id(&rei), gone.ts + CLOCK_SLACK_MS + 1)
                .is_none()
        );
    }

    #[test]
    fn only_a_new_invite_brings_someone_back() {
        let (owner, kei) = (SecretKey::generate(), SecretKey::generate());
        let id = key_hex(&kei.public());
        let mut log = group(&owner, &kei);
        // An invite kei made before leaving is no way back either.
        log.add(
            &kei,
            Body::Invite {
                token_hash: token_hash("own"),
                expires: i64::MAX / 2,
            },
        );
        log.add(&owner, remove(&kei));
        for token in ["t", "own"] {
            assert!(!log.state().invite_usable(token, &id, 0));
            log.add(
                &kei,
                Body::Join {
                    token: token.into(),
                    name: "kei".into(),
                },
            );
            assert!(!log.state().is_member(&id));
        }
        join(&mut log, &owner, &kei, "fresh");
        let state = log.state();
        assert!(state.is_member(&id));
        assert!(state.removed.is_empty());
        assert!(state.has_arrived(&id, "fresh"));
    }

    #[test]
    fn only_the_owner_changes_anonymity_mode() {
        let (owner, kei) = (SecretKey::generate(), SecretKey::generate());
        let mut log = group(&owner, &kei);
        let now = |log: &Log| log.state().group.unwrap().anonymous;
        log.add(
            &owner,
            Body::Role {
                member: key_hex(&kei.public()),
                admin: true,
            },
        );
        log.add(&kei, Body::Anonymous { on: true });
        assert_eq!(now(&log), None, "not even admins");

        log.add(&owner, Body::Anonymous { on: true });
        let first = now(&log).unwrap();
        // Turning it on twice is still the same session.
        log.add(&owner, Body::Anonymous { on: true });
        log.add(&kei, Body::Anonymous { on: false });
        assert_eq!(now(&log).as_ref(), Some(&first));
        assert!(log.state().ended_sessions.is_empty());

        log.add(&owner, Body::Anonymous { on: false });
        assert_eq!(now(&log), None);
        log.add(&owner, Body::Anonymous { on: true });
        assert_ne!(now(&log).unwrap(), first);
        assert_eq!(log.state().ended_sessions, HashSet::from([first.clone()]));

        let timeless = log.without_times();
        assert_eq!(timeless.group.unwrap().anonymous, now(&log));
        assert_eq!(timeless.ended_sessions, HashSet::from([first]));
    }
}
