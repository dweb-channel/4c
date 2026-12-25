//! The local cache. Every row belongs to one Host, and removing a Host's
//! partition is one transaction.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cccc_contracts::Event;
use cccc_contracts::companion::DeviceScope;
use cccc_contracts::needs_you::NeedsYouSummary;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::{ActionRequest, ActionState, ActionView, ClientError};

const SCHEMA_VERSION: i64 = 1;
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
}

pub(crate) struct Store(Mutex<Connection>);

impl Store {
    pub fn open(path: &Path) -> Result<Self, ClientError> {
        let mut db = Connection::open(path)?;
        // Overwrite deleted rows, so a revoked Host's messages do not linger.
        db.pragma_update(None, "secure_delete", true)?;
        db.pragma_update(None, "foreign_keys", true)?;
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match version {
            SCHEMA_VERSION => {}
            0 => {
                let tx = db.transaction()?;
                tx.execute_batch(SCHEMA)?;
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
                "INSERT INTO hosts (host_id, base_url, label, device_id, scopes, credential)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (host_id) DO UPDATE SET
                     base_url = excluded.base_url, label = excluded.label,
                     device_id = excluded.device_id, scopes = excluded.scopes,
                     credential = excluded.credential, push_device_id = NULL, revoked = 0",
                params![
                    host.host_id,
                    host.base_url,
                    host.label,
                    host.device_id,
                    serde_json::to_string(&host.scopes)?,
                    host.credential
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
            "UPDATE hosts SET base_url = ?2 WHERE host_id = ?1",
            [host_id, base_url],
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
        Ok(())
    }

    /// Clears everything held for a revoked pairing. Returns `false` when the
    /// refusal was for an older pairing that has already been replaced.
    pub fn revoke(&self, host: &Host) -> Result<bool, ClientError> {
        self.write(|tx| {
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
        })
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

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write<T>(
        &self,
        change: impl FnOnce(&Transaction<'_>) -> Result<T, ClientError>,
    ) -> Result<T, ClientError> {
        let mut db = self.db();
        let tx = db.transaction()?;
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
    })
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
