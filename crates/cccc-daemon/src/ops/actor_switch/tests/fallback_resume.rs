//! Integration tests for resuming a Claude PTY conversation on fallback
//! restore (`actor_fallback_switch` with `active = false`), using a fake
//! `claude` executable rather than launching real Claude Code.

use super::*;
use cccc_core::claude_pty_session::{self, ObservedClaudeSession};
use cccc_core::fallback_primaries;
use cccc_core::profiles::ProfileStore;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub(super) const SESSION_ID: &str = "52b41c61-e23c-4b7c-8b60-809c347451b5";

struct PtyCleanup {
    home: HomeLayout,
    group_id: String,
}

impl Drop for PtyCleanup {
    fn drop(&mut self) {
        actor_delivery::shutdown_group(&self.group_id);
        if let Ok(group) =
            GroupStore::new(self.home.clone()).and_then(|store| store.load(&self.group_id))
        {
            let _ = actor_runtime::stop(&group, "x");
        }
    }
}

pub(super) struct FakeClaudeHarness {
    pub(super) fixture: Fixture,
    _cleanup: PtyCleanup,
    pub(super) fake_claude: PathBuf,
    pub(super) claude_config_dir: PathBuf,
    pub(super) invocations_log: PathBuf,
    pub(super) stdin_dir: PathBuf,
    pub(super) control_dir: PathBuf,
}

impl FakeClaudeHarness {
    pub(super) fn new() -> Self {
        let fixture = Fixture::new();
        let cleanup = PtyCleanup {
            home: fixture.home.clone(),
            group_id: fixture.group_id.clone(),
        };
        let root = fixture._temp.path();
        let bin_dir = root.join("bin");
        let claude_config_dir = root.join("claude-config");
        let stdin_dir = root.join("stdin-logs");
        let control_dir = root.join("control");
        let invocations_log = root.join("invocations.jsonl");
        std::fs::create_dir_all(&bin_dir).expect("bin dir");
        std::fs::create_dir_all(&claude_config_dir).expect("claude config dir");
        std::fs::create_dir_all(&stdin_dir).expect("stdin dir");
        std::fs::create_dir_all(&control_dir).expect("control dir");

        let fake_claude = bin_dir.join("claude");
        let script = r#"#!/usr/bin/env python3
import json, os, sys, select, tty

try:
    tty.setraw(sys.stdin.fileno())
except Exception:
    pass

log_path = os.environ["FAKE_CLAUDE_LOG"]
stdin_dir = os.environ["FAKE_CLAUDE_STDIN_DIR"]
control_dir = os.environ.get("FAKE_CLAUDE_CONTROL_DIR", "")
seq_path = os.path.join(stdin_dir, "seq")
try:
    with open(seq_path, "r") as f:
        run_no = int(f.read().strip()) + 1
except Exception:
    run_no = 1
with open(seq_path, "w") as f:
    f.write(str(run_no))

launch_id = os.environ.get("CCCC_CLAUDE_RESUME_LAUNCH_ID", "")
signal_path = os.environ.get("CCCC_CLAUDE_RESUME_SIGNAL_PATH", "")

record = {
    "run": run_no,
    "argv": sys.argv,
    "cwd": os.getcwd(),
    "claude_config_dir": os.environ.get("CLAUDE_CONFIG_DIR", ""),
    "resume_launch_id": launch_id,
}
with open(log_path, "a") as f:
    f.write(json.dumps(record) + "\n")
    f.flush()

def write_signal(session_id_override=None):
    if not (launch_id and signal_path):
        return
    try:
        with open(signal_path, "r") as sf:
            data = json.load(sf)
    except Exception:
        data = {
            "v": 1,
            "group_id": os.environ.get("CCCC_GROUP_ID", ""),
            "actor_id": os.environ.get("CCCC_ACTOR_ID", ""),
            "actor_generation": os.environ.get("CCCC_ACTOR_GENERATION", ""),
            "session_id": session_id_override or "resumed-session",
            "cwd": os.getcwd(),
            "config_dir": os.environ.get("CLAUDE_CONFIG_DIR", ""),
            "updated_at": "2026-12-24T16:00:00Z",
        }
    if session_id_override:
        data["session_id"] = session_id_override
    data["launch_id"] = launch_id
    os.makedirs(os.path.dirname(signal_path), exist_ok=True)
    tmp_path = signal_path + ".tmp"
    with open(tmp_path, "w") as sf:
        json.dump(data, sf)
    os.replace(tmp_path, signal_path)

mode_file = os.path.join(control_dir, "mode") if control_dir else ""
release_file = os.path.join(control_dir, "release") if control_dir else ""
early_signal_file = os.path.join(control_dir, "early_signal") if control_dir else ""
mode = ""
if mode_file and os.path.exists(mode_file):
    with open(mode_file, "r") as mf:
        mode = mf.read().strip()

rule = "─" * 60
sys.stdout.write("\x1b[?2004h")
if mode == "resume_dialog" and launch_id:
    sys.stdout.write(
        rule + "\r\n"
        " Resume this conversation?\r\n\r\n"
        " ❯ Resume this conversation\r\n"
        "   Resume from summary\r\n"
        "   Start a new conversation\r\n\r\n"
        " enter to confirm · esc to cancel\r\n"
    )
    sys.stdout.flush()
    if early_signal_file and os.path.exists(early_signal_file):
        write_signal()
elif mode == "unknown_modal" and launch_id:
    sys.stdout.write("Custom interactive prompt waiting for operator\r\n")
    sys.stdout.flush()
elif mode == "resumed_with_modal_history" and launch_id:
    renamed_top = ("─" * 44) + " demo-session-tag ─"
    sys.stdout.write(
        "❯ We discussed Trust this folder and Resume this conversation? dialogs\r\n"
        "⏺ Noted: Start a new conversation, Resume from summary, esc to cancel.\r\n"
        + renamed_top + "\r\n"
        "\x1b[m❯\u00a0\x1b[2mTry \"run unit tests\"\x1b[m\r\n"
        + rule + "\r\n"
        "  5h 3% · 7d 56%\r\n"
        "  ⏵⏵ bypass permissions on (shift+tab to cycle)\r\n"
    )
    sys.stdout.flush()
    write_signal()
else:
    sys.stdout.write(rule + "\r\n❯\r\n" + rule + "\r\n")
    sys.stdout.flush()
    if launch_id:
        write_signal()

released_dialog = False
out_path = os.path.join(stdin_dir, f"run-{run_no}.txt")
with open(out_path, "wb") as out:
    while True:
        if mode == "resume_dialog" and launch_id and not released_dialog and release_file and os.path.exists(release_file):
            with open(release_file, "r") as rf:
                choice = rf.read().strip()
            released_dialog = True
            sys.stdout.write("\x1b[2J\x1b[H")
            if choice.startswith("new:"):
                new_sid = choice.split(":", 1)[1].strip()
                sys.stdout.write(
                    rule + "\r\n\x1b[m❯\u00a0\x1b[2mTry \"fix typecheck errors\"\x1b[m\r\n" + rule + "\r\n"
                )
                sys.stdout.flush()
                write_signal(session_id_override=new_sid)
            else:
                sys.stdout.write(rule + "\r\n❯\r\n" + rule + "\r\n")
                sys.stdout.flush()
                write_signal()
        r, _, _ = select.select([sys.stdin.fileno()], [], [], 0.05)
        if r:
            chunk = os.read(sys.stdin.fileno(), 65536)
            if not chunk:
                break
            out.write(chunk)
            out.flush()
"#;
        std::fs::write(&fake_claude, script).expect("write fake claude");
        let mut perms = std::fs::metadata(&fake_claude)
            .expect("metadata")
            .permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&fake_claude, perms).expect("chmod fake claude");

        // Fallback profile using Antigravity PTY with an isolated HOME and a
        // fast fake CLI (answers `mcp` setup immediately, then runs a raw-mode sink).
        let agy_home = root.join("agy-home");
        let agy_cfg = agy_home.join(".gemini/config");
        let agy_cache = agy_home.join(".gemini/antigravity-cli/cache");
        std::fs::create_dir_all(&agy_cfg).expect("agy cfg");
        std::fs::create_dir_all(&agy_cache).expect("agy cache");
        std::fs::write(
            agy_cfg.join("mcp_config.json"),
            r#"{"mcpServers":{"cccc":{"command":"cccc","args":["mcp"]}}}"#,
        )
        .expect("agy mcp_config");
        std::fs::write(
            agy_cache.join("onboarding.json"),
            r#"{"onboardingComplete":true}"#,
        )
        .expect("agy onboarding");
        let fake_fallback = bin_dir.join("agy");
        let fb_script = r#"#!/usr/bin/env python3
import os, select, sys, tty
if len(sys.argv) > 1 and sys.argv[1] == "mcp":
    sys.exit(0)
try:
    tty.setraw(sys.stdin.fileno())
except Exception:
    pass
sys.stdout.write("\x1b[?2004h" + ("─" * 40) + "\r\n>\r\n" + ("─" * 40) + "\r\n")
sys.stdout.flush()
while True:
    r, _, _ = select.select([sys.stdin.fileno()], [], [], 0.1)
    if r:
        if not os.read(sys.stdin.fileno(), 65536):
            break
"#;
        std::fs::write(&fake_fallback, fb_script).expect("write fake fallback");
        let mut fb_perms = std::fs::metadata(&fake_fallback)
            .expect("fb metadata")
            .permissions();
        fb_perms.set_mode(0o755);
        std::fs::set_permissions(&fake_fallback, fb_perms).expect("chmod fake fallback");

        let profiles = ProfileStore::new(fixture.home.clone()).expect("profiles");
        let mut fallback = serde_json::Map::new();
        fallback.insert("id".into(), json!("fb-custom"));
        fallback.insert("name".into(), json!("Fallback AGY"));
        fallback.insert("scope".into(), json!("global"));
        fallback.insert("owner_id".into(), json!(""));
        fallback.insert("runtime".into(), json!("antigravity"));
        fallback.insert(
            "command".into(),
            json!([fake_fallback.to_string_lossy().into_owned()]),
        );
        profiles.upsert(fallback, None).expect("upsert fallback");
        profiles
            .replace_secrets_ref(
                "fb-custom",
                "global",
                "",
                BTreeMap::from([("HOME".into(), agy_home.to_string_lossy().into_owned())]),
            )
            .expect("fallback secrets");

        fixture.mutate(|doc| {
            doc.running = true;
        });

        Self {
            fixture,
            _cleanup: cleanup,
            fake_claude,
            claude_config_dir,
            invocations_log,
            stdin_dir,
            control_dir,
        }
    }

    pub(super) fn configure_custom_claude(&self, extra_args: &[&str]) {
        let mut command = vec![self.fake_claude.to_string_lossy().into_owned()];
        command.extend(extra_args.iter().map(|arg| (*arg).to_owned()));
        let response = self.fixture.request(
            "actor_update",
            json!({
                "actor_id": "x",
                "patch": {
                    "runtime": "claude",
                    "command": command,
                    "env": {
                        "CLAUDE_CONFIG_DIR": self.claude_config_dir.to_string_lossy(),
                        "FAKE_CLAUDE_LOG": self.invocations_log.to_string_lossy(),
                        "FAKE_CLAUDE_STDIN_DIR": self.stdin_dir.to_string_lossy(),
                        "FAKE_CLAUDE_CONTROL_DIR": self.control_dir.to_string_lossy(),
                    },
                    "fallback_profile_id": "fb-custom",
                    "fallback_profile_scope": "global",
                    "fallback_profile_owner": "",
                }
            }),
        );
        assert!(response.ok, "configure claude: {:?}", response.error);
    }

    fn upsert_claude_profile(&self, profile_id: &str, config_dir: &Path, extra_args: &[&str]) {
        let mut command = vec![self.fake_claude.to_string_lossy().into_owned()];
        command.extend(extra_args.iter().map(|arg| (*arg).to_owned()));
        let profiles = ProfileStore::new(self.fixture.home.clone()).expect("profiles");
        let mut map = serde_json::Map::new();
        map.insert("id".into(), json!(profile_id));
        map.insert("name".into(), json!(format!("Claude {profile_id}")));
        map.insert("scope".into(), json!("global"));
        map.insert("owner_id".into(), json!(""));
        map.insert("runtime".into(), json!("claude"));
        map.insert("command".into(), json!(command));
        profiles.upsert(map, None).expect("upsert claude profile");
        profiles
            .replace_secrets_ref(
                profile_id,
                "global",
                "",
                BTreeMap::from([
                    (
                        "CLAUDE_CONFIG_DIR".into(),
                        config_dir.to_string_lossy().into_owned(),
                    ),
                    (
                        "FAKE_CLAUDE_LOG".into(),
                        self.invocations_log.to_string_lossy().into_owned(),
                    ),
                    (
                        "FAKE_CLAUDE_STDIN_DIR".into(),
                        self.stdin_dir.to_string_lossy().into_owned(),
                    ),
                ]),
            )
            .expect("claude profile secrets");
    }

    pub(super) fn write_session_file(&self, config_dir: &Path, session_id: &str) -> PathBuf {
        let dir = config_dir.join("projects").join("ws");
        std::fs::create_dir_all(&dir).expect("projects/ws");
        let file = dir.join(format!("{session_id}.jsonl"));
        std::fs::write(&file, "{\"type\":\"user\"}\n").expect("session jsonl");
        file
    }

    pub(super) fn record_passive_session(
        &self,
        session_id: &str,
        cwd: &Path,
        config_dir: &Path,
        transcript: Option<&Path>,
    ) {
        let generation = actors::generation_identity(&self.fixture.actor());
        let observed = ObservedClaudeSession {
            session_id: session_id.to_owned(),
            cwd: claude_pty_session::normalize_path(cwd),
            config_dir: claude_pty_session::normalize_path(config_dir),
            transcript_path: transcript.map(claude_pty_session::normalize_path),
        };
        claude_pty_session::record(
            &self.fixture.home,
            &self.fixture.group_id,
            "x",
            &generation,
            observed,
        )
        .expect("record passive session");
    }

    pub(super) fn invocations(&self) -> Vec<Value> {
        let Ok(content) = std::fs::read_to_string(&self.invocations_log) else {
            return Vec::new();
        };
        content
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str::<Value>(line).expect("invocation json"))
            .collect()
    }

    pub(super) fn wait_for_invocations(&self, count: usize) -> Vec<Value> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let list = self.invocations();
            if list.len() >= count {
                return list;
            }
            assert!(
                Instant::now() < deadline,
                "expected {count} fake claude invocations, got {}",
                list.len()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub(super) fn read_stdin_log(&self, run_no: usize) -> String {
        let path = self.stdin_dir.join(format!("run-{run_no}.txt"));
        std::fs::read_to_string(&path).unwrap_or_default()
    }

    pub(super) fn wait_for_stdin_contains(&self, run_no: usize, needle: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let text = self.read_stdin_log(run_no);
            if text.contains(needle) {
                return text;
            }
            assert!(
                Instant::now() < deadline,
                "run {run_no} stdin did not receive {needle:?}; got:\n{text}"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    pub(super) fn wait_accepted(&self, event: &Event, label: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.fixture.delivery_state(event).as_deref() != Some("accepted") {
            assert!(
                Instant::now() < deadline,
                "{label}: expected accepted, got {:?}; invocations={:?}; stdin1_len={}; stdin2_len={}",
                self.fixture.delivery_state(event),
                self.invocations(),
                self.read_stdin_log(1).len(),
                self.read_stdin_log(2).len(),
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub(super) fn argv_of(invocation: &Value) -> Vec<String> {
        invocation["argv"]
            .as_array()
            .expect("argv array")
            .iter()
            .map(|v| v.as_str().expect("arg str").to_owned())
            .collect()
    }

    pub(super) fn resume_arg(argv: &[String]) -> Option<String> {
        argv.windows(2)
            .find(|pair| pair[0] == "--resume")
            .map(|pair| pair[1].clone())
    }
}

#[test]
fn fallback_restore_resumes_claude_without_replaying_old_messages_and_delivers_handoff_once() {
    let h = FakeClaudeHarness::new();
    h.configure_custom_claude(&["--model", "opus"]);

    // 1. Start primary Claude PTY and verify statusline --settings injection.
    let started = h.fixture.request("actor_start", json!({"actor_id": "x"}));
    assert!(started.ok, "start claude: {:?}", started.error);
    let first = &h.wait_for_invocations(1)[0];
    let first_argv = FakeClaudeHarness::argv_of(first);
    assert!(
        first_argv
            .iter()
            .any(|arg| arg.contains("runtime") && arg.contains("usage-statusline")),
        "expected usage-statusline in --settings: {first_argv:?}"
    );
    assert!(
        !first_argv.iter().any(|arg| arg == "--resume"),
        "fresh start must not pass --resume: {first_argv:?}"
    );

    // Deliver an old message to the first Claude session so it has a terminal receipt.
    let old_marker = "OLD-MSG-BEFORE-FALLBACK-9812";
    let old_msg = h
        .fixture
        .send(&h.fixture.group(), &h.fixture.actor(), old_marker.into());
    h.wait_for_stdin_contains(1, old_marker);
    h.wait_accepted(&old_msg, "old_msg");

    // Simulate Claude writing its transcript and invoking usage-statusline (without rate_limits).
    let transcript = h.write_session_file(&h.claude_config_dir, SESSION_ID);
    h.record_passive_session(
        SESSION_ID,
        &h.fixture.workspace,
        &h.claude_config_dir,
        Some(&transcript),
    );

    // 2. Switch to fallback: stashed primary captures the Claude session id.
    let to_fallback = h.fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": true, "start": true}),
    );
    assert!(to_fallback.ok, "to fallback: {:?}", to_fallback.error);
    assert_eq!(
        to_fallback.result["started"],
        json!(true),
        "fallback should start cleanly: {:?}",
        to_fallback.result
    );
    let stashed = fallback_primaries::for_actor(&h.fixture.group(), &h.fixture.actor())
        .expect("stashed primary");
    assert_eq!(
        stashed
            .claude_session
            .as_ref()
            .map(|s| s.session_id.as_str()),
        Some(SESSION_ID)
    );

    // Deliver a message during fallback so it also reaches terminal state under fallback.
    let during_marker = "FALLBACK-PERIOD-MSG-4419";
    let during_msg = h
        .fixture
        .send(&h.fixture.group(), &h.fixture.actor(), during_marker.into());
    h.wait_accepted(&during_msg, "during_msg");

    // 3. Restore back to primary Claude: must pass `--resume <SESSION_ID>`.
    let restored = h.fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": false, "start": true}),
    );
    assert!(restored.ok, "restore: {:?}", restored.error);
    assert_eq!(restored.result["started"], json!(true));

    let invocations = h.wait_for_invocations(2);
    let second_argv = FakeClaudeHarness::argv_of(&invocations[1]);
    assert_eq!(
        FakeClaudeHarness::resume_arg(&second_argv).as_deref(),
        Some(SESSION_ID),
        "fallback restore must pass --resume <id>: {second_argv:?}"
    );

    // Wait for the restore handoff notice to be delivered to the resumed Claude PTY.
    let restore_notice_id = restored.result["notice_event_id"]
        .as_str()
        .expect("restore notice_event_id");
    let restore_notice = h
        .fixture
        .notices()
        .into_iter()
        .find(|e| e.id == restore_notice_id)
        .expect("restore notice in ledger");
    h.wait_accepted(&restore_notice, "restore_notice");
    let second_stdin = h.wait_for_stdin_contains(
        2,
        "Another runtime handled this member while fallback was active",
    );

    // Triggering another unread dispatch pass must neither replay old messages nor resend the handoff.
    let extra = actor_delivery::dispatch_unread(&h.fixture.home, &h.fixture.group(), "x");
    assert_eq!(
        extra, 0,
        "no extra unread work should be queued after restore"
    );
    std::thread::sleep(Duration::from_millis(150));
    let final_second_stdin = h.read_stdin_log(2);
    assert!(
        !final_second_stdin.contains(old_marker),
        "old pre-fallback message must not be replayed:\n{final_second_stdin}"
    );
    assert!(
        !final_second_stdin.contains(during_marker),
        "fallback-period delivered message must not be replayed:\n{final_second_stdin}"
    );
    assert_eq!(
        final_second_stdin
            .matches("Another runtime handled this member while fallback was active")
            .count(),
        1,
        "handoff notice must be delivered exactly once:\n{second_stdin}"
    );

    // 4. Ordinary stop/start, restart, and new_session must NOT pass `--resume`.
    let stopped = h.fixture.request("actor_stop", json!({"actor_id": "x"}));
    assert!(stopped.ok, "stop: {:?}", stopped.error);
    let started_again = h.fixture.request("actor_start", json!({"actor_id": "x"}));
    assert!(started_again.ok, "start again: {:?}", started_again.error);
    let third_argv = FakeClaudeHarness::argv_of(&h.wait_for_invocations(3)[2]);
    assert!(
        !third_argv.iter().any(|arg| arg == "--resume"),
        "ordinary start must not pass --resume: {third_argv:?}"
    );

    // Even if a fresh passive session is recorded now, ordinary restart and new_session stay unchanged.
    h.record_passive_session(
        SESSION_ID,
        &h.fixture.workspace,
        &h.claude_config_dir,
        Some(&transcript),
    );
    let restarted = h.fixture.request("actor_restart", json!({"actor_id": "x"}));
    assert!(restarted.ok, "restart: {:?}", restarted.error);
    let fourth_argv = FakeClaudeHarness::argv_of(&h.wait_for_invocations(4)[3]);
    assert!(
        !fourth_argv.iter().any(|arg| arg == "--resume"),
        "ordinary restart must not pass --resume: {fourth_argv:?}"
    );
    // Restart cleared the stale passive session record so a subsequent switch cannot pick up old id.
    assert!(claude_pty_session::read(&h.fixture.home, &h.fixture.group_id, "x").is_none());

    h.record_passive_session(
        SESSION_ID,
        &h.fixture.workspace,
        &h.claude_config_dir,
        Some(&transcript),
    );
    let new_session = h
        .fixture
        .request("actor_new_session", json!({"actor_id": "x"}));
    assert!(new_session.ok, "new_session: {:?}", new_session.error);
    let fifth_argv = FakeClaudeHarness::argv_of(&h.wait_for_invocations(5)[4]);
    assert!(
        !fifth_argv.iter().any(|arg| arg == "--resume"),
        "actor_new_session must not pass --resume: {fifth_argv:?}"
    );
}

#[test]
fn fallback_restore_does_not_duplicate_user_supplied_session_flags() {
    for (label, user_args) in [
        ("resume", vec!["--resume", "user-chosen-id"]),
        ("continue", vec!["--continue"]),
        ("short-continue", vec!["-c"]),
        ("session-id", vec!["--session-id", "fixed-session-id"]),
        ("short-resume", vec!["-r", "user-short-id"]),
    ] {
        let h = FakeClaudeHarness::new();
        h.configure_custom_claude(&user_args);
        let transcript = h.write_session_file(&h.claude_config_dir, SESSION_ID);
        h.record_passive_session(
            SESSION_ID,
            &h.fixture.workspace,
            &h.claude_config_dir,
            Some(&transcript),
        );

        let to_fb = h.fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": true, "start": false}),
        );
        assert!(to_fb.ok, "{label} to_fb: {:?}", to_fb.error);

        let restored = h.fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": false, "start": true}),
        );
        assert!(restored.ok, "{label} restore: {:?}", restored.error);

        let argv = FakeClaudeHarness::argv_of(&h.wait_for_invocations(1)[0]);
        assert!(
            !argv.iter().any(|arg| arg == SESSION_ID),
            "{label}: must not append passive session_id when user supplied {user_args:?}; got {argv:?}"
        );
        let expected_resume_count = usize::from(user_args.contains(&"--resume"));
        assert_eq!(
            argv.iter().filter(|arg| arg.as_str() == "--resume").count(),
            expected_resume_count,
            "{label}: unexpected --resume count in {argv:?}"
        );
    }
}

#[test]
fn fallback_restore_starts_fresh_when_record_or_session_file_is_missing() {
    // Case A: no passive session recorded at all.
    {
        let h = FakeClaudeHarness::new();
        h.configure_custom_claude(&[]);
        let to_fb = h.fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": true, "start": false}),
        );
        assert!(to_fb.ok, "no-record to_fb: {:?}", to_fb.error);
        let restored = h.fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": false, "start": true}),
        );
        assert!(restored.ok, "no-record restore: {:?}", restored.error);
        let argv = FakeClaudeHarness::argv_of(&h.wait_for_invocations(1)[0]);
        assert!(
            !argv.iter().any(|arg| arg == "--resume"),
            "missing record must start fresh without --resume: {argv:?}"
        );
    }

    // Case B: session file was deleted before restore.
    {
        let h = FakeClaudeHarness::new();
        h.configure_custom_claude(&[]);
        let transcript = h.write_session_file(&h.claude_config_dir, SESSION_ID);
        h.record_passive_session(
            SESSION_ID,
            &h.fixture.workspace,
            &h.claude_config_dir,
            Some(&transcript),
        );
        let to_fb = h.fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": true, "start": false}),
        );
        assert!(to_fb.ok, "deleted-file to_fb: {:?}", to_fb.error);

        std::fs::remove_file(&transcript).expect("delete transcript");
        let restored = h.fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": false, "start": true}),
        );
        assert!(restored.ok, "deleted-file restore: {:?}", restored.error);
        let argv = FakeClaudeHarness::argv_of(&h.wait_for_invocations(1)[0]);
        assert!(
            !argv.iter().any(|arg| arg == "--resume"),
            "deleted session file must degrade to fresh session without --resume: {argv:?}"
        );
    }
}

#[test]
fn fallback_restore_starts_fresh_when_cwd_or_claude_config_dir_changed() {
    // Case C: working directory changed during fallback.
    {
        let h = FakeClaudeHarness::new();
        h.configure_custom_claude(&[]);
        let transcript = h.write_session_file(&h.claude_config_dir, SESSION_ID);
        h.record_passive_session(
            SESSION_ID,
            &h.fixture.workspace,
            &h.claude_config_dir,
            Some(&transcript),
        );

        let to_fb = h.fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": true, "start": false}),
        );
        assert!(to_fb.ok, "cwd-change to_fb: {:?}", to_fb.error);

        // Attach a second workspace and point member `x` at it while in fallback.
        let other_ws = h.fixture._temp.path().join("other-workspace");
        std::fs::create_dir_all(&other_ws).expect("other workspace");
        let attached = group_scope::attach(
            &h.fixture.store(),
            &h.fixture.group_id,
            scope::detect(&other_ws).expect("detect other scope"),
        )
        .expect("attach other scope");
        let other_scope_key = attached
            .scopes
            .iter()
            .find(|s| {
                claude_pty_session::normalize_path(Path::new(&s.url))
                    == claude_pty_session::normalize_path(&other_ws)
            })
            .expect("other scope")
            .scope_key
            .clone();
        let update_scope = h.fixture.request(
            "actor_update",
            json!({"actor_id": "x", "patch": {"default_scope_key": other_scope_key}}),
        );
        assert!(update_scope.ok, "update scope: {:?}", update_scope.error);

        let restored = h.fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": false, "start": true}),
        );
        assert!(restored.ok, "cwd-change restore: {:?}", restored.error);
        let argv = FakeClaudeHarness::argv_of(&h.wait_for_invocations(1)[0]);
        assert!(
            !argv.iter().any(|arg| arg == "--resume"),
            "changed cwd must degrade to fresh session without --resume: {argv:?}"
        );
    }

    // Case D: CLAUDE_CONFIG_DIR changed on the linked primary Profile during fallback.
    {
        let h = FakeClaudeHarness::new();
        let config_a = h.fixture._temp.path().join("claude-cfg-a");
        let config_b = h.fixture._temp.path().join("claude-cfg-b");
        std::fs::create_dir_all(&config_a).expect("cfg a");
        std::fs::create_dir_all(&config_b).expect("cfg b");
        h.upsert_claude_profile("primary-claude", &config_a, &[]);

        let bind = h.fixture.request(
            "actor_update",
            json!({
                "actor_id": "x",
                "profile_id": "primary-claude",
                "patch": {
                    "fallback_profile_id": "fb-custom",
                    "fallback_profile_scope": "global",
                    "fallback_profile_owner": "",
                }
            }),
        );
        assert!(bind.ok, "bind primary profile: {:?}", bind.error);

        let transcript_a = h.write_session_file(&config_a, SESSION_ID);
        // Even if the new config dir also happens to contain a file with the same id,
        // the config_dir mismatch alone must prevent resuming across config dirs.
        let _transcript_b = h.write_session_file(&config_b, SESSION_ID);
        h.record_passive_session(
            SESSION_ID,
            &h.fixture.workspace,
            &config_a,
            Some(&transcript_a),
        );

        let to_fb = h.fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": true, "start": false}),
        );
        assert!(to_fb.ok, "cfg-change to_fb: {:?}", to_fb.error);

        // Positive check: when CLAUDE_CONFIG_DIR stays unchanged on the Profile, restore resumes.
        let restored_same = h.fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": false, "start": true}),
        );
        assert!(
            restored_same.ok,
            "cfg-same restore: {:?}",
            restored_same.error
        );
        let argv_same = FakeClaudeHarness::argv_of(&h.wait_for_invocations(1)[0]);
        assert_eq!(
            FakeClaudeHarness::resume_arg(&argv_same).as_deref(),
            Some(SESSION_ID),
            "unchanged Profile CLAUDE_CONFIG_DIR must resume: {argv_same:?}"
        );

        // Switch back to fallback, then change the primary Profile's CLAUDE_CONFIG_DIR.
        let to_fb_again = h.fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": true, "start": false}),
        );
        assert!(
            to_fb_again.ok,
            "cfg-change to_fb_again: {:?}",
            to_fb_again.error
        );
        h.upsert_claude_profile("primary-claude", &config_b, &[]);

        let restored = h.fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": false, "start": true}),
        );
        assert!(restored.ok, "cfg-change restore: {:?}", restored.error);
        let argv = FakeClaudeHarness::argv_of(&h.wait_for_invocations(2)[1]);
        assert!(
            !argv.iter().any(|arg| arg == "--resume"),
            "changed CLAUDE_CONFIG_DIR must degrade to fresh session without --resume: {argv:?}"
        );
    }
}
