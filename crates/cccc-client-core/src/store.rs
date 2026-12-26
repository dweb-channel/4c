//! The local cache. Every row belongs to one Host, and removing a Host's
//! partition is one transaction.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cccc_contracts::Event;
use cccc_contracts::companion::DeviceScope;
use cccc_contracts::needs_you::NeedsYouSummary;
use rusqlite::{
    Connection, ErrorCode, OptionalExtension, Row, Transaction, TransactionBehavior, params,
};

use crate::api::Via;
use crate::{ActionRequest, ActionState, ActionView, ClientError};

const SCHEMA_VERSION: i64 = 2;
/// The app and its notification extension open the same file; one waits for the other.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const MESSAGES_KEPT_PER_GROUP: i64 = 500;
const FINISHED_ACTIONS_KEPT: i64 = 200;

const SCHEMA: &str = "
CREATE TABLE hosts (
    host_id TEXT PRIMARY KEY,
    base_url TEXT NOT NULL,
    label TEXT NOT NULL,
    device_id TEXT NOT NULL,
    scopes TEXT NOT NULL,
    credential TEXT NOT NULL,
    push_device_id TEXT,
    revoked INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE inboxes (
    host_id TEXT PRIMARY KEY REFERENCES hosts ON DELETE CASCADE,
    summary TEXT NOT NULL
);
CREATE TABLE messages (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    host_id TEXT NOT NULL REFERENCES hosts ON DELETE CASCADE,
    group_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    event TEXT NOT NULL,
    UNIQUE (host_id, group_id, event_id)
);
CREATE TABLE actions (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    host_id TEXT NOT NULL REFERENCES hosts ON DELETE CASCADE,
    action_id TEXT NOT NULL,
    subject TEXT,
    request TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending',
    attempted INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    error_code TEXT,
    error_detail TEXT,
    UNIQUE (host_id, action_id)
);
CREATE UNIQUE INDEX one_decision_per_subject
    ON actions (host_id, subject) WHERE subject IS NOT NULL AND state <> 'failed';
";

/// `relay_chosen` marks a relay the user set or turned off; the Host's own setting no
/// longer changes it. `transport_mode` is the way that worked last.
const RELAY_COLUMNS: &str = "
ALTER TABLE hosts ADD COLUMN relay_url TEXT;
ALTER TABLE hosts ADD COLUMN relay_chosen INTEGER NOT NULL DEFAULT 0;
ALTER TABLE hosts ADD COLUMN host_e2ee_public_key TEXT;
ALTER TABLE hosts ADD COLUMN transport_mode TEXT;
";

#[derive(Debug, Clone)]
pub(crate) struct Host {
    pub host_id: String,
    pub base_url: String,
    pub label: String,
    pub device_id: String,
    pub scopes: Vec<DeviceScope>,
    /// Name of the secret in secure storage, never the secret itself.
    pub credential: String,
    pub push_device_id: Option<String>,
    pub revoked: bool,
    pub relay_url: Option<String>,
    pub relay_chosen: bool,
    pub host_e2ee_public_key: Option<String>,
    pub via: Via,
}

pub(crate) struct Store(Mutex<Connection>);

impl Store {
    pub fn open(path: &Path) -> Result<Self, ClientError> {
        let mut db = Connection::open(path)?;
        db.busy_timeout(BUSY_TIMEOUT)?;
        use_write_ahead_log(&db)?;
        // Overwrite deleted rows, so a revoked Host's messages do not linger.
        db.pragma_update(None, "secure_delete", true)?;
        db.pragma_update(None, "foreign_keys", true)?;
        // Read the version under the write lock: two processes can open a new file together.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match version {
            SCHEMA_VERSION => drop(tx),
            0 | 1 => {
                if version == 0 {
                    tx.execute_batch(SCHEMA)?;
                }
                tx.execute_batch(RELAY_COLUMNS)?;
                tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
                tx.commit()?;
            }
            _ => {
                return Err(ClientError::Storage {
                    detail: format!("cache version {version} needs a newer app"),
                });
            }
        }
        Ok(Self(Mutex::new(db)))
    }

    /// Adds a Host or replaces its pairing. Cached content goes, because the new
    /// pairing may see fewer Groups; actions still waiting to be sent stay.
    pub fn put_host(&self, host: &Host) -> Result<(), ClientError> {
        self.write(|tx| {
            for table in ["inboxes", "messages"] {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE host_id = ?1"),
                    [&host.host_id],
                )?;
            }
            tx.execute(
                "INSERT INTO hosts (host_id, base_url, label, device_id, scopes, credential,
                     relay_url, host_e2ee_public_key, transport_mode)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT (host_id) DO UPDATE SET
                     base_url = excluded.base_url, label = excluded.label,
                     device_id = excluded.device_id, scopes = excluded.scopes,
                     credential = excluded.credential, push_device_id = NULL, revoked = 0,
                     relay_url = excluded.relay_url, relay_chosen = 0,
                     host_e2ee_public_key = excluded.host_e2ee_public_key,
                     transport_mode = excluded.transport_mode",
                params![
                    host.host_id,
                    host.base_url,
                    host.label,
                    host.device_id,
                    serde_json::to_string(&host.scopes)?,
                    host.credential,
                    host.relay_url,
                    host.host_e2ee_public_key,
                    via_name(host.via)
                ],
            )?;
            Ok(())
        })
    }

    pub fn hosts(&self) -> Result<Vec<Host>, ClientError> {
        let db = self.db();
        let mut query = db.prepare("SELECT * FROM hosts ORDER BY rowid")?;
        let hosts = query.query_map([], read_host)?.collect::<Result<_, _>>()?;
        Ok(hosts)
    }

    pub fn host(&self, host_id: &str) -> Result<Option<Host>, ClientError> {
        Ok(self
            .db()
            .query_row(
                "SELECT * FROM hosts WHERE host_id = ?1",
                [host_id],
                read_host,
            )
            .optional()?)
    }

    pub fn set_base_url(&self, host_id: &str, base_url: &str) -> Result<(), ClientError> {
        self.db().execute(
            "UPDATE hosts SET base_url = ?2, transport_mode = NULL WHERE host_id = ?1",
            [host_id, base_url],
        )?;
        Ok(())
    }

    /// Stores the relay settings of `host`, unless it was paired again meanwhile.
    pub fn set_relay(&self, host: &Host) -> Result<(), ClientError> {
        self.write(|tx| {
            require_current(tx, host)?;
            tx.execute(
                "UPDATE hosts SET relay_url = ?2, relay_chosen = ?3, host_e2ee_public_key = ?4
                 WHERE host_id = ?1",
                params![
                    host.host_id,
                    host.relay_url,
                    host.relay_chosen,
                    host.host_e2ee_public_key
                ],
            )?;
            Ok(())
        })
    }

    pub fn set_via(&self, host_id: &str, via: Via) -> Result<(), ClientError> {
        self.db().execute(
            "UPDATE hosts SET transport_mode = ?2 WHERE host_id = ?1",
            [host_id, via_name(via)],
        )?;
        Ok(())
    }

    pub fn set_push_device(&self, host: &Host, push_id: Option<&str>) -> Result<(), ClientError> {
        self.write(|tx| {
            require_current(tx, host)?;
            tx.execute(
                "UPDATE hosts SET push_device_id = ?2 WHERE host_id = ?1",
                params![host.host_id, push_id],
            )?;
            Ok(())
        })
    }

    pub fn remove_host(&self, host_id: &str) -> Result<(), ClientError> {
        self.db()
            .execute("DELETE FROM hosts WHERE host_id = ?1", [host_id])?;
        self.empty_log();
        Ok(())
    }

    /// Clears everything held for a revoked pairing. Returns `false` when the
    /// refusal was for an older pairing that has already been replaced.
    pub fn revoke(&self, host: &Host) -> Result<bool, ClientError> {
        let revoked = self.write(|tx| {
            let changed = tx.execute(
                "UPDATE hosts SET revoked = 1, push_device_id = NULL
                 WHERE host_id = ?1 AND device_id = ?2",
                [&host.host_id, &host.device_id],
            )?;
            if changed == 0 {
                return Ok(false);
            }
            for table in ["inboxes", "messages", "actions"] {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE host_id = ?1"),
                    [&host.host_id],
                )?;
            }
            Ok(true)
        })?;
        if revoked {
            self.empty_log();
        }
        Ok(revoked)
    }

    pub fn put_inbox(&self, host: &Host, summary: &NeedsYouSummary) -> Result<(), ClientError> {
        let summary = serde_json::to_string(summary)?;
        self.write(|tx| {
            require_current(tx, host)?;
            tx.execute(
                "INSERT INTO inboxes (host_id, summary) VALUES (?1, ?2)
                 ON CONFLICT (host_id) DO UPDATE SET summary = excluded.summary",
                [&host.host_id, &summary],
            )?;
            Ok(())
        })
    }

    pub fn inbox(&self, host_id: &str) -> Result<Option<NeedsYouSummary>, ClientError> {
        let summary: Option<String> = self
            .db()
            .query_row(
                "SELECT summary FROM inboxes WHERE host_id = ?1",
                [host_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(summary
            .map(|summary| serde_json::from_str(&summary))
            .transpose()?)
    }

    /// Appends messages in ledger order. `replace` drops the Group's older rows
    /// first, for when the new ones do not continue them.
    pub fn put_messages(
        &self,
        host: &Host,
        group_id: &str,
        events: &[Event],
        replace: bool,
    ) -> Result<(), ClientError> {
        self.write(|tx| {
            require_current(tx, host)?;
            if replace {
                tx.execute(
                    "DELETE FROM messages WHERE host_id = ?1 AND group_id = ?2",
                    [&host.host_id, group_id],
                )?;
            }
            for event in events {
                tx.execute(
                    "INSERT OR IGNORE INTO messages (host_id, group_id, event_id, event)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        host.host_id,
                        group_id,
                        event.id,
                        serde_json::to_string(event)?
                    ],
                )?;
            }
            tx.execute(
                "DELETE FROM messages WHERE host_id = ?1 AND group_id = ?2 AND seq <= (
                     SELECT seq FROM messages WHERE host_id = ?1 AND group_id = ?2
                     ORDER BY seq DESC LIMIT 1 OFFSET ?3)",
                params![host.host_id, group_id, MESSAGES_KEPT_PER_GROUP],
            )?;
            Ok(())
        })
    }

    /// The newest `limit` cached messages, oldest first.
    pub fn messages(
        &self,
        host_id: &str,
        group_id: &str,
        limit: u32,
    ) -> Result<Vec<Event>, ClientError> {
        let db = self.db();
        let mut query = db.prepare(
            "SELECT event FROM messages WHERE host_id = ?1 AND group_id = ?2
             ORDER BY seq DESC LIMIT ?3",
        )?;
        let rows = query
            .query_map(params![host_id, group_id, limit], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.iter()
            .rev()
            .map(|event| Ok(serde_json::from_str(event)?))
            .collect()
    }

    /// Stores an action once. The same key or the same decision returns the
    /// action already stored; a different one is a conflict.
    pub fn enqueue(
        &self,
        host: &Host,
        action_id: &str,
        request: &ActionRequest,
    ) -> Result<ActionView, ClientError> {
        let subject = request.subject();
        self.write(|tx| {
            require_current(tx, host)?;
            let earlier = tx
                .query_row(
                    "SELECT * FROM actions WHERE host_id = ?1
                     AND (action_id = ?2 OR (subject = ?3 AND state <> 'failed'))
                     ORDER BY action_id = ?2 DESC LIMIT 1",
                    params![host.host_id, action_id, subject],
                    read_action,
                )
                .optional()?;
            if let Some(earlier) = earlier {
                return if earlier.request == *request {
                    Ok(earlier)
                } else {
                    Err(ClientError::conflict(
                        "a different action was already recorded",
                    ))
                };
            }
            tx.execute(
                "INSERT INTO actions (host_id, action_id, subject, request, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    host.host_id,
                    action_id,
                    subject,
                    serde_json::to_string(request)?,
                    cccc_contracts::utc_now()
                ],
            )?;
            Ok(tx.query_row(
                "SELECT * FROM actions WHERE host_id = ?1 AND action_id = ?2",
                [&host.host_id, action_id],
                read_action,
            )?)
        })
    }

    pub fn actions(&self, host_id: &str) -> Result<Vec<ActionView>, ClientError> {
        let db = self.db();
        let mut query = db.prepare("SELECT * FROM actions WHERE host_id = ?1 ORDER BY seq")?;
        let actions = query
            .query_map([host_id], read_action)?
            .collect::<Result<_, _>>()?;
        Ok(actions)
    }

    /// Records that the Host may have received the action from now on. Returns
    /// `false` if it was discarded or settled in the meantime.
    pub fn begin_attempt(&self, host: &Host, action_id: &str) -> Result<bool, ClientError> {
        self.write(|tx| {
            require_current(tx, host)?;
            Ok(tx.execute(
                "UPDATE actions SET attempted = 1
                 WHERE host_id = ?1 AND action_id = ?2 AND state = 'pending'",
                [&host.host_id, action_id],
            )? == 1)
        })
    }

    /// Settles an action; `refusal` is the Host's code and reason.
    pub fn finish_action(
        &self,
        host: &Host,
        action_id: &str,
        refusal: Option<(&str, &str)>,
    ) -> Result<(), ClientError> {
        self.write(|tx| {
            require_current(tx, host)?;
            tx.execute(
                "UPDATE actions SET state = ?3, error_code = ?4, error_detail = ?5
                 WHERE host_id = ?1 AND action_id = ?2",
                params![
                    host.host_id,
                    action_id,
                    if refusal.is_some() { "failed" } else { "done" },
                    refusal.map(|(code, _)| code),
                    refusal.map(|(_, detail)| detail)
                ],
            )?;
            tx.execute(
                "DELETE FROM actions WHERE host_id = ?1 AND state <> 'pending' AND seq <= (
                     SELECT seq FROM actions WHERE host_id = ?1 AND state <> 'pending'
                     ORDER BY seq DESC LIMIT 1 OFFSET ?2)",
                params![host.host_id, FINISHED_ACTIONS_KEPT],
            )?;
            Ok(())
        })
    }

    /// Takes back an action the Host cannot have seen, or clears a failed one.
    pub fn discard_action(&self, host_id: &str, action_id: &str) -> Result<bool, ClientError> {
        Ok(self.db().execute(
            "DELETE FROM actions WHERE host_id = ?1 AND action_id = ?2
             AND (state = 'failed' OR (state = 'pending' AND attempted = 0))",
            [host_id, action_id],
        )? == 1)
    }

    /// The write-ahead log still holds what was just deleted. When another process is
    /// reading, the log stays until a later checkpoint; the deletion itself is done.
    fn empty_log(&self) {
        let emptied = self
            .db()
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                row.get::<_, i64>(0)
            });
        if !matches!(emptied, Ok(0)) {
            tracing::warn!("the cache log could not be emptied yet");
        }
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write<T>(
        &self,
        change: impl FnOnce(&Transaction<'_>) -> Result<T, ClientError>,
    ) -> Result<T, ClientError> {
        let mut db = self.db();
        // Taking the write lock up front waits for the other process. A transaction that
        // reads first fails at once if the other one wrote in between.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = change(&tx)?;
        tx.commit()?;
        Ok(result)
    }
}

/// A response can arrive after its pairing was revoked, removed or replaced.
/// It must not write into what is there now.
fn require_current(tx: &Transaction<'_>, host: &Host) -> Result<(), ClientError> {
    let revoked: Option<bool> = tx
        .query_row(
            "SELECT revoked FROM hosts WHERE host_id = ?1 AND device_id = ?2",
            [&host.host_id, &host.device_id],
            |row| row.get(0),
        )
        .optional()?;
    match revoked {
        Some(false) => Ok(()),
        Some(true) => Err(ClientError::Revoked),
        None => Err(ClientError::NotPaired),
    }
}

fn read_host(row: &Row<'_>) -> rusqlite::Result<Host> {
    Ok(Host {
        host_id: row.get("host_id")?,
        base_url: row.get("base_url")?,
        label: row.get("label")?,
        device_id: row.get("device_id")?,
        scopes: json_column(row, "scopes")?,
        credential: row.get("credential")?,
        push_device_id: row.get("push_device_id")?,
        revoked: row.get("revoked")?,
        relay_url: row.get("relay_url")?,
        relay_chosen: row.get("relay_chosen")?,
        host_e2ee_public_key: row.get("host_e2ee_public_key")?,
        via: match row.get::<_, Option<String>>("transport_mode")?.as_deref() {
            Some("relay") => Via::Relay,
            _ => Via::Direct,
        },
    })
}

fn via_name(via: Via) -> &'static str {
    match via {
        Via::Direct => "direct",
        Via::Relay => "relay",
    }
}

fn read_action(row: &Row<'_>) -> rusqlite::Result<ActionView> {
    Ok(ActionView {
        action_id: row.get("action_id")?,
        host_id: row.get("host_id")?,
        request: json_column(row, "request")?,
        state: match row.get::<_, String>("state")?.as_str() {
            "done" => ActionState::Done,
            "failed" => ActionState::Failed,
            _ => ActionState::Pending,
        },
        created_at: row.get("created_at")?,
        error_code: row.get("error_code")?,
        error_detail: row.get("error_detail")?,
    })
}

fn json_column<T: serde::de::DeserializeOwned>(row: &Row<'_>, name: &str) -> rusqlite::Result<T> {
    let text: String = row.get(name)?;
    serde_json::from_str(&text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
    })
}

/// SQLite does not apply its busy timeout to this switch, so two processes opening a new
/// file together need a wait here.
fn use_write_ahead_log(db: &Connection) -> rusqlite::Result<()> {
    let deadline = Instant::now() + BUSY_TIMEOUT;
    loop {
        match db.pragma_update(None, "journal_mode", "WAL") {
            Err(error)
                if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(id: &str) -> Host {
        Host {
            host_id: id.into(),
            base_url: "https://host.test/".into(),
            label: String::new(),
            device_id: "device".into(),
            scopes: Vec::new(),
            credential: "key".into(),
            push_device_id: None,
            revoked: false,
            relay_url: None,
            relay_chosen: false,
            host_e2ee_public_key: None,
            via: Via::Direct,
        }
    }

    #[test]
    fn a_cache_from_before_relays_keeps_everything() {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("cache.db");
        let old = Connection::open(&path).expect("open");
        old.execute_batch(SCHEMA).expect("old schema");
        old.execute_batch(
            "INSERT INTO hosts (host_id, base_url, label, device_id, scopes, credential)
             VALUES ('h', 'http://mac.test/', 'Mac', 'd', '[\"read\"]', 'key');
             INSERT INTO actions (host_id, action_id, request, created_at)
             VALUES ('h', 'a', '{}', '');
             PRAGMA user_version = 1;",
        )
        .expect("old data");
        drop(old);
        for _ in 0..2 {
            let store = Store::open(&path).expect("upgraded");
            let host = store.host("h").expect("read").expect("kept");
            assert_eq!(
                (host.label.as_str(), host.credential.as_str()),
                ("Mac", "key")
            );
            assert_eq!(host.relay_url, None);
            let waiting: i64 = store
                .db()
                .query_row("SELECT count(*) FROM actions", [], |row| row.get(0))
                .expect("actions");
            assert_eq!(waiting, 1);
        }
    }

    #[test]
    fn two_processes_share_the_cache_and_a_revocation_leaves_nothing_behind() {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("cache.db");
        // Each connection has its own locks, as in the app and its extension.
        std::thread::scope(|scope| {
            for writer in ["app", "extension"] {
                let path = &path;
                scope.spawn(move || {
                    let store = Store::open(path).expect("open");
                    let host = host(writer);
                    store.put_host(&host).expect("host");
                    for count in 0..100 {
                        let mut event = Event::new("chat.message", "g_1");
                        event.id = format!("{writer}-{count}");
                        event.data.insert("text".into(), "private words".into());
                        store
                            .put_messages(&host, "g_1", &[event], false)
                            .expect("write");
                        store.messages(writer, "g_1", 10).expect("read");
                    }
                });
            }
        });
        let store = Store::open(&path).expect("open");
        for writer in ["app", "extension"] {
            let kept = store.messages(writer, "g_1", 200).expect("messages");
            assert_eq!(kept.len(), 100);
            assert!(store.revoke(&host(writer)).expect("revoke"));
        }
        for file in std::fs::read_dir(folder.path()).expect("files") {
            let bytes = std::fs::read(file.expect("file").path()).expect("bytes");
            assert!(!bytes.windows(13).any(|part| part == b"private words"));
        }
    }
}
