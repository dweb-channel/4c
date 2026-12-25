//! Per-group durable idempotency store for non-ledger mutating actions
//! (such as offline-retried permission approvals and interaction replies).
//!
//! Ledger-backed message replies already enforce idempotency via `client_id`
//! directly in the append-only ledger; this store fills the gap for control
//! operations that do not append a ledger event, preventing duplicate approvals
//! or conflicting retries.

use cccc_contracts::companion::IdempotentActionReceipt;
use cccc_contracts::utc_now;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use crate::fs::{read_json, with_exclusive_lock, write_secret_json};
use crate::{GroupStore, HomeLayout};

const MAX_KEY_CHARS: usize = 200;
const MAX_STORED_ENTRIES: usize = 512;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredEntry {
    idempotency_key: String,
    action: String,
    request_fingerprint: String,
    receipt: Value,
    recorded_at: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct IdempotencyDoc {
    #[serde(default)]
    entries: BTreeMap<String, StoredEntry>,
}

/// Outcome of checking an `idempotency_key` before executing a side effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdempotencyLookup {
    /// Key has not been used yet — caller may proceed and call `record`.
    Fresh,
    /// Identical `(action, request_fingerprint)` already succeeded — replay
    /// this receipt without executing the side effect again.
    Replay(IdempotentActionReceipt),
    /// Same key was previously used for a different action or payload.
    Conflict,
}

#[derive(Debug, Clone)]
pub struct ActionIdempotencyStore {
    home: HomeLayout,
}

impl ActionIdempotencyStore {
    pub fn new(home: HomeLayout) -> io::Result<Self> {
        Ok(Self { home })
    }

    pub fn validate_key(raw: &str) -> io::Result<&str> {
        let key = raw.trim();
        if key.is_empty() || key.chars().count() > MAX_KEY_CHARS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("idempotency_key must be 1..={MAX_KEY_CHARS} characters"),
            ));
        }
        Ok(key)
    }

    /// Computes a deterministic SHA-256 fingerprint for an action and payload.
    #[must_use]
    pub fn fingerprint(action: &str, payload: &Value) -> String {
        let encoded = serde_json::to_vec(payload).unwrap_or_default();
        let mut hasher = Sha256::new();
        hasher.update(action.as_bytes());
        hasher.update(b"\0");
        hasher.update(&encoded);
        let digest = hasher.finalize();
        let mut out = String::with_capacity(digest.len() * 2);
        for byte in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "{byte:02x}");
        }
        out
    }

    pub fn lookup(
        &self,
        group_id: &str,
        idempotency_key: &str,
        action: &str,
        request_fingerprint: &str,
    ) -> io::Result<IdempotencyLookup> {
        let key = Self::validate_key(idempotency_key)?;
        let path = self.path(group_id)?;
        if !path.exists() {
            return Ok(IdempotencyLookup::Fresh);
        }
        let doc: IdempotencyDoc = read_json(&path)?;
        let Some(entry) = doc.entries.get(key) else {
            return Ok(IdempotencyLookup::Fresh);
        };
        if entry.action == action && entry.request_fingerprint == request_fingerprint {
            Ok(IdempotencyLookup::Replay(IdempotentActionReceipt {
                idempotency_key: entry.idempotency_key.clone(),
                action: entry.action.clone(),
                replayed: true,
                receipt: entry.receipt.clone(),
                recorded_at: entry.recorded_at.clone(),
            }))
        } else {
            Ok(IdempotencyLookup::Conflict)
        }
    }

    pub fn record(
        &self,
        group_id: &str,
        idempotency_key: &str,
        action: &str,
        request_fingerprint: &str,
        receipt: Value,
    ) -> io::Result<IdempotentActionReceipt> {
        let key = Self::validate_key(idempotency_key)?.to_owned();
        let path = self.path(group_id)?;
        let lock = path.with_extension("json.lock");
        with_exclusive_lock(&lock, || {
            let mut doc: IdempotencyDoc = if path.exists() {
                read_json(&path)?
            } else {
                IdempotencyDoc::default()
            };
            if let Some(existing) = doc.entries.get(&key) {
                if existing.action == action && existing.request_fingerprint == request_fingerprint
                {
                    return Ok(IdempotentActionReceipt {
                        idempotency_key: existing.idempotency_key.clone(),
                        action: existing.action.clone(),
                        replayed: true,
                        receipt: existing.receipt.clone(),
                        recorded_at: existing.recorded_at.clone(),
                    });
                }
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "idempotency_key was already used for a different operation",
                ));
            }
            let recorded_at = utc_now();
            doc.entries.insert(
                key.clone(),
                StoredEntry {
                    idempotency_key: key.clone(),
                    action: action.to_owned(),
                    request_fingerprint: request_fingerprint.to_owned(),
                    receipt: receipt.clone(),
                    recorded_at: recorded_at.clone(),
                },
            );
            prune_oldest(&mut doc);
            write_secret_json(&path, &doc)?;
            Ok(IdempotentActionReceipt {
                idempotency_key: key,
                action: action.to_owned(),
                replayed: false,
                receipt,
                recorded_at,
            })
        })
    }

    fn path(&self, group_id: &str) -> io::Result<PathBuf> {
        Ok(GroupStore::new(self.home.clone())?
            .state_dir(group_id)?
            .join("action_idempotency.json"))
    }
}

fn prune_oldest(doc: &mut IdempotencyDoc) {
    while doc.entries.len() > MAX_STORED_ENTRIES {
        let oldest_key = doc
            .entries
            .iter()
            .min_by(|(_, a), (_, b)| a.recorded_at.cmp(&b.recorded_at))
            .map(|(k, _)| k.clone());
        match oldest_key {
            Some(key) => {
                doc.entries.remove(&key);
            }
            None => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn replays_identical_operation_and_rejects_conflicting_payload() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let group = GroupStore::new(home.clone())
            .expect("store")
            .create("idempotency test", "")
            .expect("group");
        let store = ActionIdempotencyStore::new(home).expect("idem store");

        let fp_allow = ActionIdempotencyStore::fingerprint(
            "headless_control.permission",
            &json!({"actor_id": "codex-1", "request_id": "req-1", "allow": true}),
        );
        let fp_deny = ActionIdempotencyStore::fingerprint(
            "headless_control.permission",
            &json!({"actor_id": "codex-1", "request_id": "req-1", "allow": false}),
        );

        assert_eq!(
            store
                .lookup(
                    &group.group_id,
                    "offline-key-1",
                    "headless_control.permission",
                    &fp_allow
                )
                .expect("fresh"),
            IdempotencyLookup::Fresh
        );

        let first = store
            .record(
                &group.group_id,
                "offline-key-1",
                "headless_control.permission",
                &fp_allow,
                json!({"responded": true}),
            )
            .expect("record");
        assert!(!first.replayed);

        let replay = store
            .lookup(
                &group.group_id,
                "offline-key-1",
                "headless_control.permission",
                &fp_allow,
            )
            .expect("replay");
        assert!(
            matches!(replay, IdempotencyLookup::Replay(r) if r.replayed && r.receipt["responded"] == true)
        );

        let conflict = store
            .lookup(
                &group.group_id,
                "offline-key-1",
                "headless_control.permission",
                &fp_deny,
            )
            .expect("conflict");
        assert_eq!(conflict, IdempotencyLookup::Conflict);
    }
}
