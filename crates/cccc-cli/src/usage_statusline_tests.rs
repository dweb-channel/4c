use super::{Owner, handle, handle_with_context, handle_with_launch_context};
use cccc_core::{GroupStore, HomeLayout, claude_pty_session, usage_limits};

fn fixture() -> (tempfile::TempDir, HomeLayout, String) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let group = GroupStore::new(home.clone())
        .expect("store")
        .create("usage", "")
        .expect("group");
    (temp, home, group.group_id)
}

#[test]
fn status_line_input_is_recorded_for_its_own_actor_only() {
    let (temp, home, group_id) = fixture();
    let owner = Owner::new(home.clone(), &group_id, "claude-1");
    let workspace = temp.path().join("ws");
    let config_dir = temp.path().join("claude-cfg");
    std::fs::create_dir_all(&workspace).expect("workspace");
    std::fs::create_dir_all(&config_dir).expect("config");
    let input = serde_json::json!({
        "session_id": "sess-with-limits",
        "cwd": workspace,
        "rate_limits": {
            "five_hour": {"used_percentage": 39, "resets_at": 1796055000},
            "seven_day": {"used_percentage": 27, "resets_at": 1796565600}
        }
    })
    .to_string();
    let line = handle_with_context(
        Some(&owner),
        input.as_bytes(),
        None,
        Some(&config_dir),
        "gen-1",
    );
    assert_eq!(line, "5h 39% \u{b7} 7d 27%");

    let record = usage_limits::read(&home, &group_id, "claude-1").expect("recorded");
    assert_eq!(record.source, "claude_statusline");
    assert_eq!(record.actor_id, "claude-1");
    assert_eq!(record.windows.len(), 2);
    assert_eq!(usage_limits::read(&home, &group_id, "peer"), None);

    let session = claude_pty_session::read(&home, &group_id, "claude-1").expect("session recorded");
    assert_eq!(session.session_id, "sess-with-limits");
    assert_eq!(session.cwd, claude_pty_session::normalize_path(&workspace));
    assert_eq!(
        session.config_dir,
        claude_pty_session::normalize_path(&config_dir)
    );
    assert_eq!(session.actor_generation, "gen-1");
    assert_eq!(claude_pty_session::read(&home, &group_id, "peer"), None);
}

#[test]
fn status_line_records_session_id_even_without_rate_limits() {
    let (temp, home, group_id) = fixture();
    let owner = Owner::new(home.clone(), &group_id, "claude-1");
    let workspace = temp.path().join("project");
    let config_dir = temp.path().join("claude-cfg");
    std::fs::create_dir_all(&workspace).expect("workspace");
    std::fs::create_dir_all(&config_dir).expect("config");
    let input = serde_json::json!({
        "session_id": "52b41c61-e23c-4b7c-8b60-809c347451b5",
        "workspace": {
            "project_dir": workspace,
            "current_dir": workspace.join("nested"),
        }
    })
    .to_string();

    let line = handle_with_context(
        Some(&owner),
        input.as_bytes(),
        None,
        Some(&config_dir),
        "gen-2",
    );
    assert_eq!(line, "");
    assert_eq!(usage_limits::read(&home, &group_id, "claude-1"), None);

    let session = claude_pty_session::read(&home, &group_id, "claude-1").expect("session recorded");
    assert_eq!(session.session_id, "52b41c61-e23c-4b7c-8b60-809c347451b5");
    assert_eq!(session.cwd, claude_pty_session::normalize_path(&workspace));
    assert_eq!(
        session.config_dir,
        claude_pty_session::normalize_path(&config_dir)
    );
    assert_eq!(session.actor_generation, "gen-2");
    assert_eq!(session.launch_id, "");

    // Recording from a gated fallback `--resume` launch persists launch_id even
    // when session_id and paths are unchanged, and also updates when session_id changes.
    let _ = handle_with_launch_context(
        Some(&owner),
        input.as_bytes(),
        None,
        Some(&config_dir),
        "gen-2",
        "resume-launch-42",
    );
    let updated = claude_pty_session::read(&home, &group_id, "claude-1").expect("launch updated");
    assert_eq!(updated.launch_id, "resume-launch-42");
}

#[test]
fn status_line_ignores_invalid_session_id_without_failing() {
    let (temp, home, group_id) = fixture();
    let owner = Owner::new(home.clone(), &group_id, "claude-1");
    let input = br#"{"session_id":"--evil","cwd":"/tmp/ws"}"#;
    let line = handle_with_context(Some(&owner), input, None, Some(temp.path()), "gen-3");
    assert_eq!(line, "");
    assert_eq!(claude_pty_session::read(&home, &group_id, "claude-1"), None);
    // Smoke-check default handle() entry does not panic on bad JSON.
    assert_eq!(handle(Some(&owner), b"not-json"), "");
}

#[cfg(unix)]
#[test]
fn the_users_own_status_line_is_shown_with_the_same_input() {
    let output = super::forward("read line; printf 'mine:%s' \"$line\"", b"payload\n");
    assert_eq!(output.as_deref(), Some("mine:payload"));
    assert_eq!(super::forward("exit 3", b""), None);
}
