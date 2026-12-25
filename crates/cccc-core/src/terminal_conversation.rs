//! Which conversation a terminal member is in, so that a later start goes on with it.
//!
//! Antigravity reports its conversation to `cccc runtime usage-statusline`, a status line
//! command CCCC sets for that launch only. A record belongs to one launch: a callback of an
//! earlier process never changes the record of the one that replaced it.
//!
//! A start that could not go on with the saved conversation leaves a note here, which the
//! member's listing shows until a later start resumes or asks for a new conversation.

use crate::HomeLayout;
use crate::claude_pty_session::{is_valid_session_id, normalize_path};
use cccc_contracts::utc_now;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};

const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub v: u32,
    pub group_id: String,
    pub actor_id: String,
    pub launch_id: String,
    /// Empty until the first message of a new conversation.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub conversation_id: String,
    pub cwd: String,
    pub updated_at: String,
}

/// A saved conversation that a start did not go on with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replaced {
    pub at: String,
    pub reasons: Vec<String>,
}

fn path(home: &HomeLayout, group_id: &str, actor_id: &str, kind: &str) -> io::Result<PathBuf> {
    crate::group::validate_group_id(group_id)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.to_string()))?;
    if actor_id.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "missing Actor ID",
        ));
    }
    let digest = format!("{:x}", Sha256::digest(actor_id.as_bytes()));
    Ok(home
        .groups_dir()
        .join(group_id)
        .join("state")
        .join("terminal_conversations")
        .join(format!("{}.{kind}.json", &digest[..32])))
}

fn remove_file(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[must_use]
pub fn read(home: &HomeLayout, group_id: &str, actor_id: &str) -> Option<Record> {
    let path = path(home, group_id, actor_id, "antigravity").ok()?;
    let record = crate::fs::read_json::<Record>(&path).ok()?;
    (record.v == VERSION
        && record.group_id == group_id
        && record.actor_id == actor_id
        && (record.conversation_id.is_empty() || is_valid_session_id(&record.conversation_id)))
    .then_some(record)
}

/// Start the record of a launch. `conversation_id` is empty for a new conversation.
pub fn begin(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    launch_id: &str,
    conversation_id: &str,
    cwd: &Path,
) -> io::Result<()> {
    save(
        home,
        &Record {
            v: VERSION,
            group_id: group_id.into(),
            actor_id: actor_id.into(),
            launch_id: launch_id.into(),
            conversation_id: conversation_id.into(),
            cwd: normalize_path(cwd),
            updated_at: utc_now(),
        },
    )
}

pub fn save(home: &HomeLayout, record: &Record) -> io::Result<()> {
    let path = path(home, &record.group_id, &record.actor_id, "antigravity")?;
    crate::fs::with_exclusive_lock(&path.with_extension("lock"), || {
        crate::fs::write_secret_json(&path, record)
    })
}

/// Take the conversation from one Antigravity status line input. Returns whether it changed.
pub fn observe(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    launch_id: &str,
    payload: &Value,
) -> io::Result<bool> {
    let Some(id) = payload["conversation_id"]
        .as_str()
        .map(str::trim)
        .filter(|id| payload["product"] == "antigravity" && is_valid_session_id(id))
    else {
        return Ok(false);
    };
    let path = path(home, group_id, actor_id, "antigravity")?;
    // Most calls change nothing.
    let current = |record: &Record| record.launch_id == launch_id && record.conversation_id != id;
    if !read(home, group_id, actor_id).is_some_and(|record| current(&record)) {
        return Ok(false);
    }
    crate::fs::with_exclusive_lock(&path.with_extension("lock"), || {
        let Some(mut record) = read(home, group_id, actor_id).filter(|record| current(record))
        else {
            return Ok(false);
        };
        record.conversation_id = id.into();
        record.updated_at = utc_now();
        crate::fs::write_secret_json(&path, &record)?;
        Ok(true)
    })
}

pub fn remove(home: &HomeLayout, group_id: &str, actor_id: &str) -> io::Result<()> {
    remove_file(&path(home, group_id, actor_id, "antigravity")?)
}

#[must_use]
pub fn replaced(home: &HomeLayout, group_id: &str, actor_id: &str) -> Option<Replaced> {
    crate::fs::read_json(&path(home, group_id, actor_id, "replaced").ok()?).ok()
}

pub fn set_replaced(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    note: Option<&Replaced>,
) -> io::Result<()> {
    let path = path(home, group_id, actor_id, "replaced")?;
    match note {
        Some(note) => crate::fs::write_secret_json(&path, note),
        None => remove_file(&path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FIRST: &str = "11111111-1111-4111-8111-111111111111";
    const SECOND: &str = "22222222-2222-4222-8222-222222222222";

    #[test]
    fn only_the_current_launch_names_the_conversation() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = crate::GroupStore::new(home.clone())
            .expect("store")
            .create("terminal", "")
            .expect("group")
            .group_id;
        let report = |id: &str| json!({"product":"antigravity","conversation_id":id});
        let see = |launch: &str, payload: &Value| {
            observe(&home, &group, "peer", launch, payload).expect("observe")
        };
        let saved = || read(&home, &group, "peer").expect("record").conversation_id;

        assert!(!see("one", &report(FIRST)), "nothing was launched");
        begin(&home, &group, "peer", "one", "", temp.path()).expect("begin");
        assert!(!see("one", &report("")));
        assert!(!see("one", &report("../escape")));
        assert!(!see("one", &json!({"conversation_id":FIRST})));
        assert!(see("one", &report(FIRST)));
        assert!(!see("one", &report(FIRST)));
        assert_eq!(saved(), FIRST);
        // The user opened another conversation in the terminal.
        assert!(see("one", &report(SECOND)));
        // The next launch starts a new one; the earlier process reports late.
        begin(&home, &group, "peer", "two", "", temp.path()).expect("begin");
        assert!(!see("one", &report(SECOND)));
        assert_eq!(saved(), "");
        remove(&home, &group, "peer").expect("remove");
        assert!(read(&home, &group, "peer").is_none());
    }
}
