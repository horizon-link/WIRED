//! Local storage. Each device keeps its own full copy of the group's events.
//!
//! Erasing (a deleted message, channel or group) wipes an event's content but,
//! except for groups, keeps a stub with its author and number. The stub tells peers
//! "this slot is gone on purpose", so they don't keep asking for it.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::Mutex,
};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    event::{Body, Event, Payload, SignedEvent},
    files::FileRef,
};

pub struct Store {
    db: Mutex<Connection>,
}

/// A stored message row with its local arrival information.
#[derive(Clone, Debug)]
pub struct StoredEvent {
    /// Local arrival order. Later arrivals get higher numbers.
    pub rid: i64,
    pub event: Event,
    /// When this device received it, in unix milliseconds.
    pub received_at: i64,
}

/// An erased event: who wrote it, its number, and the channel it was in.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ErasedSlot {
    pub author: String,
    pub seq: u64,
    pub id: String,
    pub channel: String,
    /// For an erased edit: the message it changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// What we send a peer for one slot of an author's events.
#[derive(Clone, Debug)]
pub enum Outgoing {
    Event(SignedEvent),
    Erased(ErasedSlot),
}

const ERASED: &str = "erased";

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Db(#[from] rusqlite::Error),
    #[error("author already wrote a different event with this number")]
    Conflict,
}

const SCHEMA_VERSION: i64 = 1;

impl Store {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Self::init(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self, StoreError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self, StoreError> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA secure_delete = ON;
             CREATE TABLE IF NOT EXISTS events (
                 rid         INTEGER PRIMARY KEY,
                 id          TEXT    NOT NULL UNIQUE,
                 author      TEXT    NOT NULL,
                 seq         INTEGER NOT NULL,
                 ts          INTEGER NOT NULL,
                 kind        TEXT    NOT NULL,
                 channel     TEXT,
                 payload     TEXT    NOT NULL,
                 sig         TEXT    NOT NULL,
                 received_at INTEGER NOT NULL,
                 UNIQUE (author, seq)
             );
             CREATE INDEX IF NOT EXISTS events_channel ON events (channel, ts);
             CREATE INDEX IF NOT EXISTS events_id ON events (id);
             CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v TEXT NOT NULL);",
        )?;
        // Added in 0.10: which message an edit, deletion or pin is about.
        let has_target = conn
            .prepare("SELECT 1 FROM pragma_table_info('events') WHERE name = 'target'")?
            .exists([])?;
        if !has_target {
            conn.execute("ALTER TABLE events ADD COLUMN target TEXT", [])?;
        }
        conn.execute(
            "CREATE INDEX IF NOT EXISTS events_target ON events (target, kind)",
            [],
        )?;
        Self::learn_new_kinds(&conn)?;
        Self::apply_deletions(&conn)?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Self {
            db: Mutex::new(conn),
        })
    }

    /// Events that an older version of the app stored without understanding
    /// them get their real kind now that this version does.
    fn learn_new_kinds(conn: &Connection) -> Result<(), StoreError> {
        let rows: Vec<(i64, SignedEvent)> = conn
            .prepare("SELECT rid, payload, sig FROM events WHERE kind = 'unknown'")?
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    SignedEvent {
                        payload: r.get(1)?,
                        sig: r.get(2)?,
                    },
                ))
            })?
            .collect::<Result<_, _>>()?;
        for (rid, signed) in rows {
            let Ok(event) = signed.verify() else { continue };
            let body = &event.payload.body;
            if body.kind() != "unknown" {
                conn.execute(
                    "UPDATE events SET kind = ?2, channel = ?3, target = ?4 WHERE rid = ?1",
                    params![rid, body.kind(), body.channel(), body.target()],
                )?;
            }
        }
        Ok(())
    }

    /// Erases every message (and edit) its author deleted.
    fn apply_deletions(conn: &Connection) -> Result<(), StoreError> {
        let n = conn.execute(
            "UPDATE events SET kind = ?1, payload = '', sig = ''
             WHERE kind IN ('message', 'edit') AND EXISTS (
                 SELECT 1 FROM events d WHERE d.kind = 'delete' AND d.author = events.author
                 AND d.target = COALESCE(events.target, events.id))",
            [ERASED],
        )?;
        if n > 0 {
            conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        }
        Ok(())
    }

    /// Stores a verified event. `Ok(false)` if we already had it.
    pub fn insert(&self, event: &Event, received_at: i64) -> Result<bool, StoreError> {
        let db = self.db.lock().unwrap();
        let p = &event.payload;
        let existing: Option<(String, String)> = db
            .query_row(
                "SELECT id, kind FROM events WHERE author = ?1 AND seq = ?2",
                params![p.author, p.seq as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match existing {
            Some((id, _)) if id == event.id => return Ok(false),
            // A stub someone made up for a slot that holds a real event.
            Some((_, kind)) if kind == ERASED => {
                db.execute(
                    "DELETE FROM events WHERE author = ?1 AND seq = ?2",
                    params![p.author, p.seq as i64],
                )?;
            }
            Some(_) => return Err(StoreError::Conflict),
            None => {}
        }
        db.execute(
            "INSERT INTO events (id, author, seq, ts, kind, channel, payload, sig, received_at, target)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                event.id,
                p.author,
                p.seq as i64,
                p.ts,
                p.body.kind(),
                p.body.channel(),
                event.signed.payload,
                event.signed.sig,
                received_at,
                p.body.target(),
            ],
        )?;
        Ok(true)
    }

    /// Records an erased slot. `Ok(false)` if the slot was already filled.
    pub fn insert_erased(&self, slot: &ErasedSlot, received_at: i64) -> Result<bool, StoreError> {
        let db = self.db.lock().unwrap();
        let added = db.execute(
            "INSERT OR IGNORE INTO events (id, author, seq, ts, kind, channel, payload, sig, received_at, target)
             VALUES (?1, ?2, ?3, 0, ?4, ?5, '', '', ?6, ?7)",
            params![
                slot.id,
                slot.author,
                slot.seq as i64,
                ERASED,
                slot.channel,
                received_at,
                slot.message,
            ],
        )?;
        Ok(added > 0)
    }

    /// Wipes everything written in `channel`. Returns how many events it erased.
    pub fn erase_channel(&self, channel: &str) -> Result<usize, StoreError> {
        let db = self.db.lock().unwrap();
        let n = db.execute(
            "UPDATE events SET kind = ?1, payload = '', sig = ''
             WHERE channel = ?2
             AND kind IN ('message', 'channel', 'rename_channel', 'edit', 'delete', 'pin')",
            params![ERASED, channel],
        )?;
        if n > 0 {
            db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        }
        Ok(n)
    }

    /// Wipes a message `author` wrote and its edits. Returns whether there was any.
    pub fn erase_message(&self, author: &str, id: &str) -> Result<bool, StoreError> {
        let db = self.db.lock().unwrap();
        let n = db.execute(
            "UPDATE events SET kind = ?1, payload = '', sig = ''
             WHERE author = ?2 AND ((id = ?3 AND kind = 'message') OR (target = ?3 AND kind = 'edit'))",
            params![ERASED, author, id],
        )?;
        if n > 0 {
            db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        }
        Ok(n > 0)
    }

    /// The author's own signed deletion of one of their messages, if there is one.
    pub fn deletion(&self, author: &str, id: &str) -> Result<Option<StoredEvent>, StoreError> {
        Ok(self
            .load(
                "SELECT rid, payload, sig, received_at FROM events
                 WHERE target = ?1 AND kind = 'delete' AND author = ?2 LIMIT 1",
                params![id, author],
            )?
            .pop())
    }

    /// The latest edit the author made to one of their messages.
    pub fn latest_edit(&self, author: &str, id: &str) -> Result<Option<StoredEvent>, StoreError> {
        // The + makes SQLite look up the message instead of walking through
        // everything the author ever wrote.
        Ok(self
            .load(
                "SELECT rid, payload, sig, received_at FROM events
                 WHERE target = ?1 AND kind = 'edit' AND author = ?2 ORDER BY +seq DESC LIMIT 1",
                params![id, author],
            )?
            .pop())
    }

    /// Pins and unpins of one message, oldest first.
    pub fn pins_of(&self, id: &str) -> Result<Vec<StoredEvent>, StoreError> {
        self.load(
            "SELECT rid, payload, sig, received_at FROM events
             WHERE target = ?1 AND kind = 'pin' ORDER BY ts, id",
            params![id],
        )
    }

    /// Pins and unpins in a channel, oldest first.
    pub fn pins_in(&self, channel: &str) -> Result<Vec<StoredEvent>, StoreError> {
        self.load(
            "SELECT rid, payload, sig, received_at FROM events
             WHERE channel = ?1 AND kind = 'pin' ORDER BY ts, id",
            params![channel],
        )
    }

    /// Erases every event and setting, except the keys starting with `keep`.
    pub fn wipe(&self, keep: &[&str]) -> Result<(), StoreError> {
        let db = self.db.lock().unwrap();
        db.execute("DELETE FROM events", [])?;
        let keys: Vec<String> = db
            .prepare("SELECT k FROM kv")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for key in keys {
            if !keep.iter().any(|prefix| key.starts_with(prefix)) {
                db.execute("DELETE FROM kv WHERE k = ?1", [key])?;
            }
        }
        db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;")?;
        Ok(())
    }

    pub fn next_seq(&self, author: &str) -> Result<u64, StoreError> {
        let db = self.db.lock().unwrap();
        let max: Option<i64> = db.query_row(
            "SELECT MAX(seq) FROM events WHERE author = ?1",
            [author],
            |r| r.get(0),
        )?;
        Ok(max.unwrap_or(0) as u64 + 1)
    }

    /// For each author, the highest number we hold with no gaps below it.
    /// Two peers compare these to work out what the other is missing.
    pub fn version_vector(&self) -> Result<BTreeMap<String, u64>, StoreError> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare("SELECT author, seq FROM events ORDER BY author, seq")?;
        let mut vector = BTreeMap::new();
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))
        })?;
        for row in rows {
            let (author, seq) = row?;
            let have = vector.entry(author).or_insert(0u64);
            if seq == *have + 1 {
                *have = seq;
            }
        }
        Ok(vector)
    }

    /// Events by `author` numbered above `after`, oldest first, with their numbers.
    pub fn by_author_after(
        &self,
        author: &str,
        after: u64,
        limit: usize,
    ) -> Result<Vec<(u64, Outgoing)>, StoreError> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare(
            "SELECT seq, kind, id, channel, payload, sig, target FROM events
             WHERE author = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![author, after as i64, limit as i64], |r| {
            let seq = r.get::<_, i64>(0)? as u64;
            let out = if r.get::<_, String>(1)? == ERASED {
                Outgoing::Erased(ErasedSlot {
                    author: author.to_string(),
                    seq,
                    id: r.get(2)?,
                    channel: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    message: r.get(6)?,
                })
            } else {
                Outgoing::Event(SignedEvent {
                    payload: r.get(4)?,
                    sig: r.get(5)?,
                })
            };
            Ok((seq, out))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn load(&self, sql: &str, args: impl rusqlite::Params) -> Result<Vec<StoredEvent>, StoreError> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare(sql)?;
        let rows = stmt.query_map(args, |r| {
            Ok((
                r.get::<_, i64>(0)?,
                SignedEvent {
                    payload: r.get(1)?,
                    sig: r.get(2)?,
                },
                r.get::<_, i64>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (rid, signed, received_at) = row?;
            // Everything in the table was verified on the way in.
            if let Ok(event) = signed.verify() {
                out.push(StoredEvent {
                    rid,
                    event,
                    received_at,
                });
            }
        }
        Ok(out)
    }

    /// Everything except messages and what's about them: small, and what group
    /// state is built from.
    pub fn control_events(&self) -> Result<Vec<StoredEvent>, StoreError> {
        self.load(
            "SELECT rid, payload, sig, received_at FROM events WHERE kind NOT IN ('message', 'erased', 'edit', 'delete', 'pin') ORDER BY ts, id",
            [],
        )
    }

    /// One message by its event id, if this computer has it (and it wasn't erased).
    pub fn message(&self, id: &str) -> Result<Option<StoredEvent>, StoreError> {
        Ok(self
            .load(
                "SELECT rid, payload, sig, received_at FROM events WHERE id = ?1 AND kind = 'message'",
                params![id],
            )?
            .pop())
    }

    /// Ids of the messages in one channel, or everywhere, that `wanted` says
    /// yes to, newest first. It gets the text as it is now and the attached
    /// file names. Signatures aren't checked again here, to stay fast.
    pub fn search(
        &self,
        channel: Option<&str>,
        wanted: impl Fn(&str, &[FileRef]) -> bool,
    ) -> Result<Vec<String>, StoreError> {
        let db = self.db.lock().unwrap();
        let body = |payload: String| {
            serde_json::from_str::<Payload>(&payload)
                .ok()
                .map(|p| p.body)
        };
        let mut edits: HashMap<(String, String), String> = HashMap::new();
        let mut stmt = db.prepare(
            "SELECT author, target, payload FROM events
             WHERE kind = 'edit' AND (?1 IS NULL OR channel = ?1) ORDER BY seq",
        )?;
        let mut rows = stmt.query([channel])?;
        while let Some(r) = rows.next()? {
            if let Some(Body::Edit { text, .. }) = body(r.get(2)?) {
                edits.insert((r.get(0)?, r.get(1)?), text);
            }
        }
        let mut found = Vec::new();
        let mut stmt = db.prepare(
            "SELECT id, author, payload FROM events
             WHERE kind = 'message' AND (?1 IS NULL OR channel = ?1) ORDER BY ts DESC, id DESC",
        )?;
        let mut rows = stmt.query([channel])?;
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            let Some(Body::Message { text, files, .. }) = body(r.get(2)?) else {
                continue;
            };
            let key = (r.get(1)?, id);
            let now = edits.get(&key).unwrap_or(&text);
            if wanted(now, &files) {
                found.push(key.1);
            }
        }
        Ok(found)
    }

    /// Messages that came with files, in one channel or everywhere, from one
    /// author or everyone.
    pub fn messages_with_files(
        &self,
        channel: Option<&str>,
        author: Option<&str>,
    ) -> Result<Vec<StoredEvent>, StoreError> {
        self.load(
            "SELECT rid, payload, sig, received_at FROM events
             WHERE kind = 'message' AND (?1 IS NULL OR channel = ?1)
             AND (?2 IS NULL OR author = ?2) AND payload LIKE '%\"files\":[%' ORDER BY ts, id",
            params![channel, author],
        )
    }

    /// A page of a channel's messages, newest last. `before` is a `(ts, id)` cursor.
    pub fn messages(
        &self,
        channel: &str,
        before: Option<(i64, &str)>,
        limit: usize,
    ) -> Result<Vec<StoredEvent>, StoreError> {
        let (ts, id) = before.unwrap_or((i64::MAX, ""));
        let mut page = self.load(
            "SELECT rid, payload, sig, received_at FROM events
             WHERE kind = 'message' AND channel = ?1 AND (ts < ?2 OR (ts = ?2 AND id < ?3))
             ORDER BY ts DESC, id DESC LIMIT ?4",
            params![
                channel,
                ts,
                if before.is_some() { id } else { "\u{10FFFF}" },
                limit as i64
            ],
        )?;
        page.reverse();
        Ok(page)
    }

    /// Messages in `channel` that arrived after `after_rid`, not written by
    /// `me`, oldest first: their id, author and time.
    pub fn unread(
        &self,
        channel: &str,
        after_rid: i64,
        me: &str,
    ) -> Result<Vec<(String, String, i64)>, StoreError> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare_cached(
            "SELECT id, author, ts FROM events
             WHERE kind = 'message' AND channel = ?1 AND rid > ?2 AND author != ?3
             ORDER BY ts, id",
        )?;
        let rows = stmt.query_map(params![channel, after_rid, me], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn last_rid(&self, channel: &str) -> Result<i64, StoreError> {
        let db = self.db.lock().unwrap();
        let max: Option<i64> = db.query_row(
            "SELECT MAX(rid) FROM events WHERE kind = 'message' AND channel = ?1",
            [channel],
            |r| r.get(0),
        )?;
        Ok(max.unwrap_or(0))
    }

    pub fn get(&self, key: &str) -> Result<Option<String>, StoreError> {
        let db = self.db.lock().unwrap();
        Ok(db
            .query_row("SELECT v FROM kv WHERE k = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let db = self.db.lock().unwrap();
        db.execute(
            "INSERT INTO kv (k, v) VALUES (?1, ?2) ON CONFLICT (k) DO UPDATE SET v = excluded.v",
            [key, value],
        )?;
        Ok(())
    }

    pub fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.db
            .lock()
            .unwrap()
            .execute("DELETE FROM kv WHERE k = ?1", [key])?;
        Ok(())
    }

    /// Clears the write-ahead log, where erased content could linger.
    pub fn flush(&self) -> Result<(), StoreError> {
        let db = self.db.lock().unwrap();
        db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }

    pub fn keys_with_prefix(&self, prefix: &str) -> Result<Vec<(String, String)>, StoreError> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare("SELECT k, v FROM kv WHERE k >= ?1 AND k < ?2")?;
        let upper = format!("{prefix}\u{10FFFF}");
        let rows = stmt.query_map([prefix, upper.as_str()], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Body, FORMAT_VERSION, Payload, key_hex};
    use iroh::SecretKey;

    fn event(key: &SecretKey, seq: u64, ts: i64, text: &str) -> Event {
        SignedEvent::create(
            key,
            &Payload {
                v: FORMAT_VERSION,
                group: "g".into(),
                author: key_hex(&key.public()),
                seq,
                ts,
                body: Body::Message {
                    channel: "c".into(),
                    text: text.into(),
                    files: Vec::new(),
                    replies: Vec::new(),
                    mentions: Vec::new(),
                },
            },
        )
        .verify()
        .unwrap()
    }

    #[test]
    fn duplicates_are_ignored_and_equivocation_is_refused() {
        let store = Store::in_memory().unwrap();
        let key = SecretKey::generate();
        let first = event(&key, 1, 10, "a");
        assert!(store.insert(&first, 0).unwrap());
        assert!(!store.insert(&first, 0).unwrap());
        let other = event(&key, 1, 11, "b");
        assert!(matches!(store.insert(&other, 0), Err(StoreError::Conflict)));
    }

    #[test]
    fn version_vector_stops_at_the_first_gap() {
        let store = Store::in_memory().unwrap();
        let key = SecretKey::generate();
        for seq in [1, 2, 4] {
            store.insert(&event(&key, seq, seq as i64, "m"), 0).unwrap();
        }
        let vector = store.version_vector().unwrap();
        assert_eq!(vector[&key_hex(&key.public())], 2);
        assert_eq!(store.next_seq(&key_hex(&key.public())).unwrap(), 5);
    }

    #[test]
    fn messages_page_by_time_not_arrival() {
        let store = Store::in_memory().unwrap();
        let key = SecretKey::generate();
        // arrives out of order: the 14:02 message shows up last
        store.insert(&event(&key, 2, 300, "later"), 0).unwrap();
        store.insert(&event(&key, 1, 100, "earlier"), 1).unwrap();
        let page = store.messages("c", None, 10).unwrap();
        let texts: Vec<_> = page
            .iter()
            .map(|e| match &e.event.payload.body {
                Body::Message { text, .. } => text.clone(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(texts, ["earlier", "later"]);

        let older = store
            .messages("c", Some((page[1].event.payload.ts, &page[1].event.id)), 10)
            .unwrap();
        assert_eq!(older.len(), 1);
    }
}

#[cfg(test)]
mod erase_tests {
    use super::*;
    use crate::event::{Body, FORMAT_VERSION, Payload, key_hex};
    use iroh::SecretKey;

    fn message(key: &SecretKey, seq: u64, channel: &str) -> Event {
        SignedEvent::create(
            key,
            &Payload {
                v: FORMAT_VERSION,
                group: "g".into(),
                author: key_hex(&key.public()),
                seq,
                ts: seq as i64,
                body: Body::Message {
                    channel: channel.into(),
                    text: "secret".into(),
                    files: Vec::new(),
                    replies: Vec::new(),
                    mentions: Vec::new(),
                },
            },
        )
        .verify()
        .unwrap()
    }

    #[test]
    fn erasing_a_channel_keeps_the_numbering_but_not_the_text() {
        let store = Store::in_memory().unwrap();
        let key = SecretKey::generate();
        let author = key_hex(&key.public());
        store.insert(&message(&key, 1, "keep"), 0).unwrap();
        store.insert(&message(&key, 2, "gone"), 0).unwrap();
        store.insert(&message(&key, 3, "keep"), 0).unwrap();
        assert_eq!(store.erase_channel("gone").unwrap(), 1);

        assert_eq!(store.messages("gone", None, 10).unwrap().len(), 0);
        assert_eq!(store.messages("keep", None, 10).unwrap().len(), 2);
        assert_eq!(store.version_vector().unwrap()[&author], 3);
        let out = store.by_author_after(&author, 0, 10).unwrap();
        assert!(matches!(&out[1], (2, Outgoing::Erased(slot)) if slot.channel == "gone"));
        let db = store.db.lock().unwrap();
        let leftover: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM events WHERE payload LIKE '%secret%' AND channel = 'gone'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(leftover, 0);
    }

    #[test]
    fn a_made_up_stub_gives_way_to_the_real_event() {
        let store = Store::in_memory().unwrap();
        let key = SecretKey::generate();
        let real = message(&key, 1, "keep");
        let fake = ErasedSlot {
            author: key_hex(&key.public()),
            seq: 1,
            id: "made-up".into(),
            channel: "gone".into(),
            message: None,
        };
        assert!(store.insert_erased(&fake, 0).unwrap());
        assert!(store.insert(&real, 0).unwrap());
        assert_eq!(store.messages("keep", None, 10).unwrap().len(), 1);
        // and a stub can't overwrite a real event
        assert!(!store.insert_erased(&fake, 0).unwrap());
    }

    #[test]
    fn wipe_keeps_only_what_it_is_told_to() {
        let store = Store::in_memory().unwrap();
        let key = SecretKey::generate();
        store.insert(&message(&key, 1, "c"), 0).unwrap();
        store.set("group", "g").unwrap();
        store.set("tombstone:g", "x").unwrap();
        store.wipe(&["tombstone:"]).unwrap();
        assert!(store.version_vector().unwrap().is_empty());
        assert_eq!(store.get("group").unwrap(), None);
        assert_eq!(store.get("tombstone:g").unwrap().as_deref(), Some("x"));
    }

    #[test]
    fn events_an_older_app_stored_blindly_take_effect_after_updating() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("wired.db");
        let key = SecretKey::generate();
        let first = message(&key, 1, "chat");
        let deletion = SignedEvent::create(
            &key,
            &Payload {
                v: FORMAT_VERSION,
                group: "g".into(),
                author: key_hex(&key.public()),
                seq: 2,
                ts: 2,
                body: Body::Delete {
                    channel: "chat".into(),
                    message: first.id.clone(),
                },
            },
        )
        .verify()
        .unwrap();
        {
            // What 0.9 leaves behind: no target column, kind "unknown".
            let store = Store::open(&path).unwrap();
            store.insert(&first, 0).unwrap();
            store.insert(&deletion, 0).unwrap();
            let db = store.db.lock().unwrap();
            db.execute_batch(
                "UPDATE events SET kind = 'unknown', channel = NULL WHERE seq = 2;
                 DROP INDEX events_target;
                 ALTER TABLE events DROP COLUMN target;",
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert!(store.messages("chat", None, 10).unwrap().is_empty());
        let author = key_hex(&key.public());
        assert_eq!(store.version_vector().unwrap()[&author], 2);
        assert!(store.deletion(&author, &first.id).unwrap().is_some());
    }
}
