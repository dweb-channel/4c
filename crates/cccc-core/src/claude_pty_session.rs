//! Passively observed Claude PTY session identity per Actor.
//!
//! Claude Code passes `session_id`, workspace paths and `transcript_path` on
//! stdin to `cccc runtime usage-statusline`. Recording the latest session here
//! lets a fallback restore resume the interrupted Claude PTY conversation with
//! `claude --resume <id>` without affecting ordinary start, stop, restart or
//! new-session flows.

use crate::HomeLayout;
use cccc_contracts::utc_now;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io;
use std::path::{Component, Path, PathBuf};

const SCHEMA_VERSION: u32 = 1;
const MAX_SESSION_ID_LEN: usize = 128;

/// Normalized session data extracted from one Claude status line payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedClaudeSession {
    pub session_id: String,
    pub cwd: String,
    pub config_dir: String,
    pub transcript_path: Option<String>,
}

/// Persisted passive observation for one Group member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaudePtySession {
    pub v: u32,
    pub group_id: String,
    pub actor_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub actor_generation: String,
    /// Present when recorded by a gated fallback `--resume` launch, proving
    /// that this specific PTY process reached Claude's statusLine callback.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub launch_id: String,
    pub session_id: String,
    pub cwd: String,
    pub config_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
    pub updated_at: String,
}

fn valid_group_id(value: &str) -> bool {
    value.starts_with("g_")
        && value.len() >= 5
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Validates a Claude session ID before storing it or passing it to `--resume`.
/// Rejects empty values, leading dashes (flag injection), path separators, and
/// control characters.
#[must_use]
pub fn is_valid_session_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_SESSION_ID_LEN
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Canonicalizes a path when it exists, falling back to lexical normalization.
#[must_use]
pub fn normalize_path(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| lexical_normalize(path));
    let rendered = resolved.to_string_lossy();
    if cfg!(windows) {
        rendered.to_ascii_lowercase()
    } else {
        rendered.into_owned()
    }
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolves Claude's effective config directory from `CLAUDE_CONFIG_DIR`,
/// `HOME/.claude`, or `USERPROFILE/.claude` (checking `environment` first, then
/// the current process environment).
#[must_use]
pub fn resolve_config_dir(environment: &BTreeMap<String, String>) -> Option<PathBuf> {
    let env_value = |key: &str| {
        environment
            .get(key)
            .cloned()
            .or_else(|| std::env::var_os(key).map(|value| value.to_string_lossy().into_owned()))
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    };
    let configured = env_value("CLAUDE_CONFIG_DIR").or_else(|| {
        env_value("HOME")
            .or_else(|| env_value("USERPROFILE"))
            .map(|home| {
                Path::new(&home)
                    .join(".claude")
                    .to_string_lossy()
                    .into_owned()
            })
    })?;
    let expanded = crate::path_input::expand_user_path(&configured).ok()?;
    expanded.is_absolute().then_some(expanded)
}

/// Extracts session identity and paths from a Claude status line JSON payload.
/// Succeeds even when `rate_limits` is absent.
#[must_use]
pub fn parse_statusline(
    payload: &Value,
    fallback_cwd: Option<&Path>,
    config_dir: Option<&Path>,
) -> Option<ObservedClaudeSession> {
    let session_id = payload
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::trim)?;
    if !is_valid_session_id(session_id) {
        return None;
    }
    let config_dir = config_dir.filter(|path| path.is_absolute())?;
    let cwd = extract_cwd(payload)
        .map(PathBuf::from)
        .or_else(|| fallback_cwd.map(Path::to_path_buf))
        .filter(|path| path.is_absolute())?;
    let expected_filename = format!("{session_id}.jsonl");
    let transcript_path = payload
        .get("transcript_path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|raw| !raw.is_empty())
        .map(PathBuf::from)
        .filter(|path| {
            path.is_absolute()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name == expected_filename)
        })
        .map(|path| normalize_path(&path));
    Some(ObservedClaudeSession {
        session_id: session_id.to_owned(),
        cwd: normalize_path(&cwd),
        config_dir: normalize_path(config_dir),
        transcript_path,
    })
}

fn extract_cwd(payload: &Value) -> Option<&str> {
    fn non_empty(value: Option<&Value>) -> Option<&str> {
        value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }
    non_empty(
        payload
            .get("workspace")
            .and_then(|ws| ws.get("project_dir")),
    )
    .or_else(|| non_empty(payload.get("cwd")))
    .or_else(|| {
        non_empty(
            payload
                .get("workspace")
                .and_then(|ws| ws.get("current_dir")),
        )
    })
}

/// Returns `true` when the user's Claude launch command already carries an
/// explicit session selection or persistence flag (`--resume`/`-r`,
/// `--continue`/`-c`, `--session-id`, `--no-session-persistence`).
#[must_use]
pub fn command_selects_session(command: &[String]) -> bool {
    command
        .iter()
        .skip(1)
        .take_while(|arg| arg.as_str() != "--")
        .any(|arg| {
            let flag = arg.split_once('=').map_or(arg.as_str(), |(flag, _)| flag);
            matches!(
                flag,
                "--resume"
                    | "-r"
                    | "--continue"
                    | "-c"
                    | "-cr"
                    | "-rc"
                    | "--session-id"
                    | "--no-session-persistence"
            )
        })
}

/// Verifies that the recorded Claude session transcript file exists inside
/// `<config_dir>/projects/`. Refuses missing files, symlinks outside
/// `projects/`, and ambiguous duplicate matches across project directories.
#[must_use]
pub fn session_file_exists(
    config_dir: &Path,
    session_id: &str,
    transcript_path: Option<&str>,
) -> bool {
    if !is_valid_session_id(session_id) {
        return false;
    }
    let Ok(projects_dir) = std::fs::canonicalize(config_dir.join("projects")) else {
        return false;
    };
    let expected_name = format!("{session_id}.jsonl");
    if let Some(raw_path) = transcript_path.map(str::trim).filter(|p| !p.is_empty()) {
        let candidate = Path::new(raw_path);
        if candidate.is_absolute()
            && candidate
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name == expected_name)
            && std::fs::metadata(candidate).is_ok_and(|meta| meta.is_file())
            && std::fs::canonicalize(candidate)
                .is_ok_and(|canonical| canonical.starts_with(&projects_dir))
        {
            return true;
        }
    }
    let Ok(entries) = std::fs::read_dir(&projects_dir) else {
        return false;
    };
    let mut matches = 0usize;
    for entry in entries.flatten() {
        // Never traverse symlinked project directories.
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let candidate = entry.path().join(&expected_name);
        if std::fs::metadata(&candidate).is_ok_and(|meta| meta.is_file())
            && std::fs::canonicalize(&candidate)
                .is_ok_and(|canonical| canonical.starts_with(&projects_dir))
        {
            matches += 1;
            if matches > 1 {
                return false;
            }
        }
    }
    matches == 1
}

/// Storage path for one Actor's observed Claude PTY session.
#[must_use]
pub fn record_path(home: &HomeLayout, group_id: &str, actor_id: &str) -> Option<PathBuf> {
    if !valid_group_id(group_id) || actor_id.trim().is_empty() {
        return None;
    }
    let digest = format!("{:x}", Sha256::digest(actor_id.as_bytes()));
    Some(
        home.groups_dir()
            .join(group_id)
            .join("state")
            .join("claude_pty_sessions")
            .join(format!("{}.json", &digest[..32])),
    )
}

/// Reads the member's latest valid passive session record.
#[must_use]
pub fn read(home: &HomeLayout, group_id: &str, actor_id: &str) -> Option<ClaudePtySession> {
    let path = record_path(home, group_id, actor_id)?;
    let record = crate::fs::read_json::<ClaudePtySession>(&path).ok()?;
    (record.v == SCHEMA_VERSION
        && record.group_id == group_id
        && record.actor_id == actor_id
        && is_valid_session_id(&record.session_id)
        && !record.cwd.is_empty()
        && !record.config_dir.is_empty())
    .then_some(record)
}

/// Stores the latest observed Claude PTY session for an existing Group member.
/// Skips rewriting when the observed fields are unchanged.
pub fn record(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    actor_generation: &str,
    observed: ObservedClaudeSession,
) -> io::Result<bool> {
    record_with_launch(home, group_id, actor_id, actor_generation, "", observed)
}

/// As [`record`], additionally recording the current launch's `launch_id` when
/// the status line runs inside a gated Claude fallback `--resume` PTY.
pub fn record_with_launch(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    actor_generation: &str,
    launch_id: &str,
    observed: ObservedClaudeSession,
) -> io::Result<bool> {
    let path = record_path(home, group_id, actor_id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid session owner"))?;
    if !home
        .groups_dir()
        .join(group_id)
        .join("group.yaml")
        .is_file()
    {
        return Err(io::Error::new(io::ErrorKind::NotFound, "group not found"));
    }
    let generation = actor_generation.trim();
    let launch_id = launch_id.trim();
    if let Some(previous) = read(home, group_id, actor_id)
        && previous.actor_generation == generation
        && previous.launch_id == launch_id
        && previous.session_id == observed.session_id
        && previous.cwd == observed.cwd
        && previous.config_dir == observed.config_dir
        && previous.transcript_path == observed.transcript_path
    {
        return Ok(false);
    }
    let record = ClaudePtySession {
        v: SCHEMA_VERSION,
        group_id: group_id.to_owned(),
        actor_id: actor_id.to_owned(),
        actor_generation: generation.to_owned(),
        launch_id: launch_id.to_owned(),
        session_id: observed.session_id,
        cwd: observed.cwd,
        config_dir: observed.config_dir,
        transcript_path: observed.transcript_path,
        updated_at: utc_now(),
    };
    crate::fs::write_json(&path, &record)?;
    Ok(true)
}

/// Deletes the member's passive session record if present.
pub fn remove(home: &HomeLayout, group_id: &str, actor_id: &str) -> io::Result<()> {
    let Some(path) = record_path(home, group_id, actor_id) else {
        return Ok(());
    };
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_session_ids_strictly() {
        assert!(is_valid_session_id("52b41c61-e23c-4b7c-8b60-809c347451b5"));
        assert!(is_valid_session_id("sess_01"));
        assert!(!is_valid_session_id(""));
        assert!(!is_valid_session_id("-resume"));
        assert!(!is_valid_session_id("../escape"));
        assert!(!is_valid_session_id("a/b"));
        assert!(!is_valid_session_id("a b"));
        assert!(!is_valid_session_id(&"a".repeat(MAX_SESSION_ID_LEN + 1)));
    }

    #[test]
    fn parses_statusline_without_rate_limits_and_prefers_project_dir() {
        let temp = tempfile::tempdir().expect("tempdir");
        let project_dir = temp.path().join("project");
        let current_dir = project_dir.join("sub");
        let config_dir = temp.path().join("claude-cfg");
        std::fs::create_dir_all(&current_dir).expect("dirs");
        std::fs::create_dir_all(&config_dir).expect("config");
        let transcript = config_dir.join("projects/ws/sess-1.jsonl");
        let payload = json!({
            "session_id": "sess-1",
            "cwd": current_dir,
            "workspace": {
                "project_dir": project_dir,
                "current_dir": current_dir,
            },
            "transcript_path": transcript,
        });
        let observed = parse_statusline(&payload, None, Some(&config_dir)).expect("parsed");
        assert_eq!(observed.session_id, "sess-1");
        assert_eq!(observed.cwd, normalize_path(&project_dir));
        assert_eq!(observed.config_dir, normalize_path(&config_dir));
        assert_eq!(
            observed.transcript_path.as_deref(),
            Some(normalize_path(&transcript).as_str())
        );
    }

    #[test]
    fn detects_existing_session_flags_and_ignores_args_after_double_dash() {
        let argv = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        for with_flag in [
            argv(&["claude", "--resume", "abc"]),
            argv(&["claude", "--resume=abc"]),
            argv(&["claude", "-r", "abc"]),
            argv(&["claude", "-r=abc"]),
            argv(&["claude", "--continue"]),
            argv(&["claude", "-c"]),
            argv(&["claude", "-cr"]),
            argv(&["claude", "--session-id", "abc"]),
            argv(&["claude", "--session-id=abc"]),
            argv(&["claude", "--no-session-persistence"]),
        ] {
            assert!(
                command_selects_session(&with_flag),
                "expected session flag in {with_flag:?}"
            );
        }
        for without_flag in [
            argv(&["claude"]),
            argv(&["claude", "--model", "opus"]),
            argv(&["claude", "--", "--resume", "abc"]),
            argv(&["claude", "--settings", r#"{"statusLine":{}}"#]),
        ] {
            assert!(
                !command_selects_session(&without_flag),
                "unexpected session flag in {without_flag:?}"
            );
        }
    }

    #[test]
    fn session_file_exists_checks_projects_containment_and_uniqueness() {
        let temp = tempfile::tempdir().expect("tempdir");
        let config_dir = temp.path().join("claude-cfg");
        let proj_a = config_dir.join("projects/a");
        let proj_b = config_dir.join("projects/b");
        std::fs::create_dir_all(&proj_a).expect("proj_a");
        std::fs::create_dir_all(&proj_b).expect("proj_b");

        let sid = "52b41c61-e23c-4b7c-8b60-809c347451b5";
        assert!(!session_file_exists(&config_dir, sid, None));

        let file_a = proj_a.join(format!("{sid}.jsonl"));
        std::fs::write(&file_a, "{}\n").expect("write a");
        assert!(session_file_exists(&config_dir, sid, None));
        assert!(session_file_exists(
            &config_dir,
            sid,
            Some(&file_a.to_string_lossy())
        ));

        // File outside config_dir/projects must not be trusted.
        let outside = temp.path().join(format!("{sid}.jsonl"));
        std::fs::write(&outside, "{}\n").expect("write outside");
        std::fs::remove_file(&file_a).expect("remove a");
        assert!(!session_file_exists(
            &config_dir,
            sid,
            Some(&outside.to_string_lossy())
        ));

        // Duplicate matches across two project dirs are refused as ambiguous.
        std::fs::write(&file_a, "{}\n").expect("restore a");
        std::fs::write(proj_b.join(format!("{sid}.jsonl")), "{}\n").expect("write b");
        assert!(!session_file_exists(&config_dir, sid, None));
    }

    #[test]
    fn record_deduplicates_writes_and_respects_group_existence() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = crate::GroupStore::new(home.clone())
            .expect("store")
            .create("pty-session", "")
            .expect("group");
        let observed = ObservedClaudeSession {
            session_id: "sess-1".into(),
            cwd: "/tmp/ws".into(),
            config_dir: "/tmp/.claude".into(),
            transcript_path: None,
        };
        assert!(
            record(
                &home,
                &group.group_id,
                "claude-1",
                "gen-1",
                observed.clone()
            )
            .expect("first")
        );
        assert!(
            !record(
                &home,
                &group.group_id,
                "claude-1",
                "gen-1",
                observed.clone()
            )
            .expect("unchanged skipped")
        );
        // A new launch_id on the same session_id must rewrite so resume gates observe it.
        assert!(
            record_with_launch(
                &home,
                &group.group_id,
                "claude-1",
                "gen-1",
                "launch-1",
                observed.clone(),
            )
            .expect("launch_id updates record")
        );
        let stored = read(&home, &group.group_id, "claude-1").expect("stored");
        assert_eq!(stored.session_id, "sess-1");
        assert_eq!(stored.actor_generation, "gen-1");
        assert_eq!(stored.launch_id, "launch-1");

        remove(&home, &group.group_id, "claude-1").expect("remove");
        assert!(read(&home, &group.group_id, "claude-1").is_none());

        assert!(record(&home, "g_missing_group", "claude-1", "gen-1", observed).is_err());
    }
}
