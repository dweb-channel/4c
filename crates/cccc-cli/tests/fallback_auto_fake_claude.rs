//! End-to-end test using a fake `claude` binary and the real `cccc` CLI binary
//! (without launching real Claude) to prove the complete pipeline:
//! launch settings merge (preserving user StopFailure hook & settings)
//! -> fake Claude fires StopFailure hooks with official JSON payload
//! -> real `cccc runtime claude-stop-failure` writes signal + diagnostic log
//! -> daemon auto-switch moves the member to its fallback Profile and notifies user as CCCC.
#![cfg(unix)]

use cccc_contracts::{Actor, ActorRuntime, DaemonRequest, GroupState};
use cccc_core::{
    GroupStore, HomeLayout, actors, fallback_auto, fallback_primaries, group_scope, ledger, scope,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

fn dispatch(home: &HomeLayout, op: &str, args: Value) -> Value {
    let request = DaemonRequest {
        v: 1,
        op: op.into(),
        args: args.as_object().cloned().unwrap_or_default(),
    };
    let response = cccc_daemon::handle_request(home, &request);
    assert!(response.ok, "op={op} failed: {:?}", response.error);
    Value::Object(response.result)
}

#[test]
fn fake_claude_stop_failure_end_to_end_preserves_user_hooks_and_triggers_auto_switch() {
    let temp = tempfile::tempdir().expect("tempdir");
    let workspace = temp.path().join("workspace");
    let claude_config_dir = temp.path().join("claude-config");
    fs::create_dir_all(&workspace).expect("workspace");
    fs::create_dir_all(&claude_config_dir).expect("claude config dir");

    let home = HomeLayout::from_path(temp.path().join("cccc-home")).expect("home");
    let store = GroupStore::new(home.clone()).expect("store");
    let created = store.create("Fake Claude E2E", "").expect("group");
    let mut group = group_scope::attach(
        &store,
        &created.group_id,
        scope::detect(&workspace).expect("scope"),
    )
    .expect("attach scope");
    group.running = true;
    group.state = GroupState::Active;
    let mut actor = Actor::new("dev");
    actor.title = "dev".into();
    actor.runtime = ActorRuntime::Claude;
    actor.command = vec!["sh".into(), "-c".into(), "exec sleep 30".into()];
    actor.env = BTreeMap::from([(
        "CLAUDE_CONFIG_DIR".into(),
        claude_config_dir.display().to_string(),
    )]);
    actor.enabled = true;
    actors::add(&mut group, actor).expect("add actor");
    store.save(&group).expect("save group");

    // Configure fallback Profile (AGY running a harmless sleep process).
    let agy_home = temp.path().join("agy-home");
    let mcp_path = agy_home.join(".gemini/config/mcp_config.json");
    fs::create_dir_all(mcp_path.parent().expect("mcp dir")).expect("mcp dir");
    fs::write(
        &mcp_path,
        r#"{"mcpServers":{"cccc":{"command":"cccc","args":["mcp"],"disabled":false}}}"#,
    )
    .expect("mcp config");
    let profiles = cccc_core::profiles::ProfileStore::new(home.clone()).expect("profiles");
    let mut profile = Map::new();
    profile.insert("id".into(), json!("fb-agy"));
    profile.insert("name".into(), json!("AGY Fallback"));
    profile.insert("scope".into(), json!("global"));
    profile.insert("owner_id".into(), json!(""));
    profile.insert("runtime".into(), json!("antigravity"));
    profile.insert("command".into(), json!(["sh", "-c", "exec sleep 30"]));
    profiles.upsert(profile, None).expect("upsert fallback");
    profiles
        .replace_secrets_ref(
            "fb-agy",
            "global",
            "",
            BTreeMap::from([("HOME".into(), agy_home.display().to_string())]),
        )
        .expect("agy home secret");

    dispatch(
        &home,
        "actor_update",
        json!({
            "group_id": created.group_id,
            "actor_id": "dev",
            "by": "user",
            "patch": {"fallback_profile_id": "fb-agy"}
        }),
    );

    // Prepare user's own `--settings` file with custom settings and their own StopFailure hook.
    let user_hook_marker = temp.path().join("user-hook-ran.json");
    let user_settings_path = temp.path().join("user-claude-settings.json");
    let user_settings = json!({
        "model": "sonnet",
        "permissions": {"allow": ["Read"]},
        "hooks": {
            "StopFailure": [
                {
                    "matcher": "billing_error",
                    "hooks": [
                        {
                            "type": "command",
                            "command": format!("cat > '{}'", user_hook_marker.display())
                        }
                    ]
                }
            ]
        }
    });
    fs::write(&user_settings_path, user_settings.to_string()).expect("write user settings");

    // Create a fake `claude` executable that parses merged `--settings`, checks user
    // settings are preserved, and executes every matching `hooks.StopFailure` entry
    // with an official StopFailure JSON payload.
    let fake_claude = temp.path().join("claude");
    let fake_script = r#"#!/usr/bin/env python3
import json, re, subprocess, sys

args = sys.argv[1:]
settings_raw = None
for i, arg in enumerate(args):
    if arg == "--settings" and i + 1 < len(args):
        settings_raw = args[i + 1]
    elif arg.startswith("--settings="):
        settings_raw = arg.split("=", 1)[1]

assert settings_raw is not None, f"missing --settings in {args}"
settings = json.loads(settings_raw)
assert settings.get("model") == "sonnet", f"user model lost: {settings}"
assert settings.get("permissions", {}).get("allow") == ["Read"], f"user permissions lost: {settings}"

payload = {
    "session_id": "sess-fake-123",
    "transcript_path": "/tmp/fake-transcript.jsonl",
    "cwd": "/tmp",
    "permission_mode": "default",
    "hook_event_name": "StopFailure",
    "error": "billing_error",
    "error_details": "Your credit balance is too low",
    "last_assistant_message": "Credit balance is too low to continue."
}
payload_bytes = json.dumps(payload).encode("utf-8")

ran = 0
for group in settings.get("hooks", {}).get("StopFailure", []):
    matcher = group.get("matcher", "")
    if matcher and not re.search(matcher, payload["error"]):
        continue
    for hook in group.get("hooks", []):
        if hook.get("type") == "command":
            proc = subprocess.run(
                ["/bin/sh", "-c", hook["command"]],
                input=payload_bytes,
                capture_output=True,
                check=False,
            )
            assert proc.returncode == 0, f"hook failed: {hook['command']} stderr={proc.stderr}"
            ran += 1

assert ran == 2, f"expected user hook + CCCC hook to both run, ran={ran}"
"#;
    fs::write(&fake_claude, fake_script).expect("write fake claude");
    fs::set_permissions(&fake_claude, fs::Permissions::from_mode(0o755)).expect("chmod");

    // Merge launch-only settings using CCCC's production injector pointing to the real `cccc` binary.
    let cccc_bin = env!("CARGO_BIN_EXE_cccc");
    let mut command = vec![
        fake_claude.display().to_string(),
        "--settings".into(),
        user_settings_path.display().to_string(),
    ];
    let env = BTreeMap::from([
        ("CCCC_CLI".into(), cccc_bin.to_owned()),
        ("CCCC_HOME".into(), home.root().display().to_string()),
        ("CCCC_GROUP_ID".into(), created.group_id.clone()),
        ("CCCC_ACTOR_ID".into(), "dev".into()),
        (
            "CLAUDE_CONFIG_DIR".into(),
            claude_config_dir.display().to_string(),
        ),
    ]);
    cccc_daemon::inject_claude_terminal_settings(&mut command, &env, &workspace);

    // Execute fake `claude` with the merged `--settings`.
    let output = Command::new(&command[0])
        .args(&command[1..])
        .envs(&env)
        .current_dir(&workspace)
        .output()
        .expect("run fake claude");
    assert!(
        output.status.success(),
        "fake claude failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    // 1. User's own StopFailure hook ran and received the exact payload.
    let user_hook_payload: Value =
        serde_json::from_str(&fs::read_to_string(&user_hook_marker).expect("user hook output"))
            .expect("valid json");
    assert_eq!(user_hook_payload["error"], json!("billing_error"));

    // 2. Real `cccc runtime claude-stop-failure` wrote signal and diagnostic log.
    let loaded_group = store.load(&created.group_id).expect("load group");
    let loaded_actor = actors::find(&loaded_group, "dev").expect("actor");
    let signal =
        fallback_auto::read_signal(&home, &created.group_id, loaded_actor).expect("signal on disk");
    assert_eq!(signal.error, "billing_error");
    assert_eq!(
        signal.last_assistant_message.as_deref(),
        Some("Credit balance is too low to continue.")
    );
    let diag_path = fallback_auto::diagnostics_path(&home, &created.group_id).expect("diag path");
    let diag_text = fs::read_to_string(&diag_path).expect("diag log");
    assert!(diag_text.contains("\"decision\":\"billing_exhausted\""));

    // 3. Daemon automatic-fallback tick switches `dev` to AGY and notifies the user as CCCC.
    let executed = cccc_daemon::run_fallback_auto_tick(&home);
    assert_eq!(executed, 1);

    let after_group = store.load(&created.group_id).expect("after group");
    let after_actor = actors::find(&after_group, "dev").expect("after actor");
    assert_eq!(after_actor.runtime, ActorRuntime::Antigravity);
    assert!(fallback_primaries::is_active(&after_group, after_actor));

    let ledger_path = store.ledger_path(&created.group_id).expect("ledger");
    let events = ledger::read_all(&ledger_path).expect("events");
    let user_notice = events
        .iter()
        .find(|event| event.kind == "chat.message" && event.data.contains_key("fallback_notice"))
        .expect("user fallback notice");
    assert_eq!(user_notice.data["sender_title"], json!("CCCC"));
    assert_eq!(user_notice.data["to"], json!(["user"]));
    let notice_text = user_notice.data["text"].as_str().expect("text");
    assert!(notice_text.contains("Claude"));
    assert!(notice_text.contains("余额用完了"));
    assert!(notice_text.contains("AGY"));

    let handoff = events
        .iter()
        .find(|event| {
            event.kind == "system.notify"
                && event.data.get("kind").and_then(Value::as_str) == Some("runtime_switch_handoff")
        })
        .expect("handoff notice");
    assert_eq!(handoff.data["target_actor_id"], json!("dev"));
    assert_eq!(handoff.data["auto_fallback_reason"], json!("billing_error"));
    let handoff_text = handoff.data["message"].as_str().expect("handoff text");
    assert!(handoff_text.contains("CCCC automatically switched"));
    assert!(handoff_text.contains("credit balance was exhausted"));
    assert!(!handoff_text.contains("The user switched"));
    assert!(handoff_text.contains("continue it immediately without waiting for the user"));
    assert!(handoff_text.contains("do not invent new tasks"));
    assert!(handoff_text.contains("CCCC already notified the user"));
    assert!(handoff_text.contains("do not send a message"));

    // Clean up any spawned fallback process.
    let _ = cccc_runtime::stop(&created.group_id, "dev");
}
