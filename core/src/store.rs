//! Local storage. Each device keeps its own full copy of the group's events.

use std::{collections::BTreeMap, path::Path, sync::Mutex};

use rusqlite::{Connection, OptionalExtension, params};

use crate::event::{Event, SignedEvent};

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
             CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v TEXT NOT NULL);",
        )?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Self {
            db: Mutex::new(conn),
        })
    }

    /// Stores a verified event. `Ok(false)` if we already had it.
    pub fn insert(&self, event: &Event, received_at: i64) -> Result<bool, StoreError> {
        let db = self.db.lock().unwrap();
        let p = &event.payload;
        let existing: Option<String> = db
            .query_row(
                "SELECT id FROM events WHERE author = ?1 AND seq = ?2",
                params![p.author, p.seq as i64],
                |r| r.get(0),
            )
            .optional()?;
        match existing {
            Some(id) if id == event.id => return Ok(false),
            Some(_) => return Err(StoreError::Conflict),
            None => {}
        }
        db.execute(
            "INSERT INTO events (id, author, seq, ts, kind, channel, payload, sig, received_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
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
            ],
        )?;
        Ok(true)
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

    /// Events by `author` numbered above `after`, oldest first.
    pub fn by_author_after(
        &self,
        author: &str,
        after: u64,
        limit: usize,
    ) -> Result<Vec<SignedEvent>, StoreError> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare(
            "SELECT payload, sig FROM events WHERE author = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![author, after as i64, limit as i64], |r| {
            Ok(SignedEvent {
                payload: r.get(0)?,
                sig: r.get(1)?,
            })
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

    /// Everything except messages: small, and what group state is built from.
    pub fn control_events(&self) -> Result<Vec<StoredEvent>, StoreError> {
        self.load(
            "SELECT rid, payload, sig, received_at FROM events WHERE kind != 'message' ORDER BY ts, id",
            [],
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

    /// Messages in `channel` that arrived after `after_rid`, not written by `me`.
    pub fn unread(
        &self,
        channel: &str,
        after_rid: i64,
        me: &str,
    ) -> Result<Vec<StoredEvent>, StoreError> {
        self.load(
            "SELECT rid, payload, sig, received_at FROM events
             WHERE kind = 'message' AND channel = ?1 AND rid > ?2 AND author != ?3
             ORDER BY ts, id",
            params![channel, after_rid, me],
        )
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
