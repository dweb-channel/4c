#[cfg(unix)]
use super::super::SessionPurpose;
#[cfg(unix)]
use super::jobs::{Job, LIVE_SETTLE_TIMEOUT, STOP_TIMEOUT, await_settled, rollback_named_job};
use super::jobs::{
    LIVENESS_FAILURE_TIMEOUT, observe_live_job, retryable_liveness_error,
    sustained_liveness_failure,
};
use super::transcript_follower::PARTIAL_TAIL_TIMEOUT;
use super::*;
use serde_json::json;
#[cfg(unix)]
use std::collections::BTreeMap;
#[cfg(unix)]
use std::sync::Arc;
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
#[cfg(unix)]
use tokio::task::JoinHandle;

#[cfg(unix)]
#[tokio::test]
async fn only_native_prelaunch_refusals_prove_absence_after_an_unsuccessful_launch() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().expect("isolated test directory");
    for (detail, absent) in [
        (
            "--bg with bypassPermissions requires accepting the disclaimer first",
            true,
        ),
        ("background launcher failed unexpectedly", false),
    ] {
        let executable = temp.path().join("fake-claude");
        std::fs::write(&executable, format!("#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.281 (Claude Code)'; exit 0; fi\nprintf '%s\\n' '{detail}' >&2\nexit 1\n")).expect("write fixture file");
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
            .expect("make fake provider executable");
        let result = launch(
            command::PreparedClaude {
                executable: executable.to_string_lossy().into_owned(),
                arguments: Vec::new(),
                launch_environment: BTreeMap::new(),
                config_dir: temp.path().join("config"),
                settings_path: temp.path().join("settings.json"),
            },
            temp.path(),
            "test-generation",
            SessionPurpose::Actor,
            None,
            false,
            None,
        )
        .await;
        let Err(failure) = result else {
            panic!("fixture must refuse launch");
        };
        assert_eq!(failure.job_absence_confirmed, absent, "{detail}");
    }
}

#[cfg(unix)]
struct ControlDirectory(PathBuf);

#[cfg(unix)]
impl Drop for ControlDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Install a control key under `config_dir` and bind a control socket
/// where `control::Endpoint::resolve` looks for it. Returns the canonical
/// config directory that callers must resolve the endpoint from.
#[cfg(unix)]
fn bind_fake_control(config_dir: &Path) -> (PathBuf, tokio::net::UnixListener, ControlDirectory) {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    std::fs::create_dir_all(config_dir.join("daemon")).expect("daemon config");
    let control_key = config_dir.join("daemon/control.key");
    std::fs::write(&control_key, "0123456789abcdef0123456789abcdef\n").expect("control key");
    std::fs::set_permissions(&control_key, std::fs::Permissions::from_mode(0o600))
        .expect("control key permissions");
    let config_dir = config_dir.canonicalize().expect("canonical config");
    let digest = format!(
        "{:x}",
        Sha256::digest(config_dir.to_string_lossy().as_bytes())
    );
    let control_dir = Path::new("/tmp")
        .join(format!(
            "cc-daemon-{}",
            config_dir.metadata().expect("metadata").uid()
        ))
        .join(&digest[..8]);
    std::fs::create_dir_all(&control_dir).expect("control directory");
    std::fs::set_permissions(&control_dir, std::fs::Permissions::from_mode(0o700))
        .expect("control directory permissions");
    let guard = ControlDirectory(control_dir.clone());
    let listener =
        tokio::net::UnixListener::bind(control_dir.join("control.sock")).expect("control socket");
    (config_dir, listener, guard)
}

#[cfg(unix)]
async fn unconfirmed_after_logical_timeout(endpoint: &control::Endpoint, short: &str) -> io::Error {
    tokio::time::pause();
    let started = tokio::time::Instant::now();
    let error = kill_and_confirm(endpoint, short)
        .await
        .expect_err("unconfirmed stop must fail");
    // Every control request here fails at once, so the paused clock moves
    // only through the confirmation loop's own waits: this is the logical
    // time it actually waited.
    let waited = started.elapsed();
    assert!(
        waited >= STOP_TIMEOUT && waited < STOP_TIMEOUT + Duration::from_secs(1),
        "stop confirmation must wait the full configured timeout, waited {waited:?}"
    );
    error
}

#[cfg(unix)]
#[tokio::test]
async fn named_rollback_confirms_only_its_exact_job_and_refuses_incomplete_lists() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    for (initial, confirmed, kills) in [
        (json!([]), true, 0),
        (
            json!([{"name":"another-member","short":"11111111"}]),
            true,
            0,
        ),
        (
            json!([{"name":"cccc-actor-fixture","short":"abcdef12"},{"name":"another-member","short":"11111111"}]),
            true,
            1,
        ),
        (json!([{"short":"abcdef12"}]), false, 0),
        (
            json!([{"name":"cccc-actor-fixture","short":"bad"}]),
            false,
            0,
        ),
        (
            json!([{"name":"cccc-actor-fixture","short":"abcdef12"},{"name":"cccc-actor-fixture","short":"12345678"}]),
            false,
            0,
        ),
    ] {
        let temp = tempfile::tempdir().expect("isolated test directory");
        let (config, listener, _directory) = bind_fake_control(&temp.path().join("config"));
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded = seen.clone();
        let server = tokio::spawn(async move {
            let mut jobs = initial.as_array().expect("array result").clone();
            loop {
                let (stream, _) = listener
                    .accept()
                    .await
                    .expect("accept fake control connection");
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream
                    .read_line(&mut line)
                    .await
                    .expect("read fake control request");
                let request: Value =
                    serde_json::from_str(&line).expect("decode test protocol frame");
                let response = match request["op"].as_str().expect("string result") {
                    "list" => json!({"ok":true,"op":"list","jobs":jobs}),
                    "kill" => {
                        let short = request["short"].as_str().expect("string result").to_owned();
                        recorded
                            .lock()
                            .expect("fixture registry lock")
                            .push(short.clone());
                        jobs.retain(|job| job["short"] != short);
                        json!({"ok":true,"op":"kill"})
                    }
                    other => panic!("unexpected operation {other}"),
                };
                stream
                    .get_mut()
                    .write_all(format!("{response}\n").as_bytes())
                    .await
                    .expect("write fake control response");
            }
        });
        let result = rollback_named_job(&config, "cccc-actor-fixture").await;
        server.abort();
        assert_eq!(result.is_ok(), confirmed, "{result:?}");
        let seen = seen.lock().expect("fixture registry lock");
        assert_eq!(seen.len(), kills);
        assert!(seen.iter().all(|short| short == "abcdef12"));
    }
}

#[test]
fn control_startup_retries_only_transient_endpoint_errors() {
    assert!(retryable_control_error(&io::Error::new(
        io::ErrorKind::ConnectionRefused,
        "starting"
    )));
    assert!(!retryable_control_error(&io::Error::new(
        io::ErrorKind::PermissionDenied,
        "wrong owner"
    )));
    assert!(!retryable_control_error(&io::Error::new(
        io::ErrorKind::InvalidData,
        "protocol drift"
    )));
}

#[test]
fn liveness_accepts_supported_worker_upgrades_but_rejects_identity_changes() {
    let short = "1234abcd";
    let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
    let mut job = json!({
        "short":short, "sessionId":session_id, "cwd":"/tmp/workspace",
        "cliVersion":"2.1.261", "tempo":"idle",
    });
    for version in ["2.1.261", "2.1.263"] {
        job["cliVersion"] = json!(version);
        assert!(
            !observe_live_job(Ok(vec![job.clone()]), short, session_id)
                .expect("same session survives supported worker upgrade")
        );
    }
    let duplicate = observe_live_job(Ok(vec![job.clone(), job.clone()]), short, session_id)
        .expect_err("ambiguous identity");
    assert_eq!(duplicate.kind(), io::ErrorKind::InvalidData);
    job["cliVersion"] = json!("2.1.258");
    let outdated = observe_live_job(Ok(vec![job.clone()]), short, session_id)
        .expect_err("unsupported replacement worker");
    assert_eq!(outdated.kind(), io::ErrorKind::Unsupported);
    assert!(!retryable_liveness_error(&outdated));
    job["cliVersion"] = json!("2.1.263");
    job["sessionId"] = json!("52b41c61-e23c-4b7c-8b60-809c347451b6");
    assert_eq!(
        observe_live_job(Ok(vec![job]), short, session_id)
            .expect_err("same short ID cannot substitute another session")
            .kind(),
        io::ErrorKind::NotFound
    );
}

#[test]
fn liveness_absence_is_retryable_but_protocol_drift_is_not() {
    let short = "1234abcd";
    let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
    let missing = observe_live_job(Ok(Vec::new()), short, session_id).expect_err("missing job");
    assert!(retryable_liveness_error(&missing));

    let malformed = observe_live_job(
        Ok(vec![json!({
            "short":short,
            "sessionId":session_id,
            "cwd":"/tmp/workspace",
        })]),
        short,
        session_id,
    )
    .expect_err("missing version");
    assert_eq!(malformed.kind(), io::ErrorKind::InvalidData);
    assert!(!retryable_liveness_error(&malformed));

    assert!(
        observe_live_job(
            Ok(vec![json!({
                "short":short,
                "sessionId":session_id,
                "cwd":"/tmp/workspace",
                "cliVersion":"2.1.260",
                "tempo":"active",
            })]),
            short,
            session_id,
        )
        .expect("active observation")
    );
    assert!(
        !observe_live_job(
            Ok(vec![json!({
                "short":short,
                "sessionId":session_id,
                "cwd":"/tmp/workspace",
                "cliVersion":"2.1.260",
                "tempo":"idle",
            })]),
            short,
            session_id,
        )
        .expect("idle observation")
    );

    let now = tokio::time::Instant::now();
    let mut failure = None;
    assert!(sustained_liveness_failure(&mut failure, now, &missing).is_none());
    assert!(
        sustained_liveness_failure(
            &mut failure,
            now + LIVENESS_FAILURE_TIMEOUT - Duration::from_millis(1),
            &missing,
        )
        .is_none(),
        "one or more transient observations inside the grace period must keep the live TUI attached"
    );
    assert!(
        sustained_liveness_failure(&mut failure, now + LIVENESS_FAILURE_TIMEOUT, &missing,)
            .is_some(),
        "a sustained unverifiable session must eventually fail closed"
    );
}

#[tokio::test]
async fn resumed_follower_fences_history_before_accepting_new_work() {
    use std::io::Write as _;

    let temp = tempfile::tempdir().expect("tempdir");
    let config_dir = temp.path().join("config");
    let projects_dir = config_dir.join("projects/workspace");
    let job_dir = config_dir.join("jobs/1234abcd");
    let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
    std::fs::create_dir_all(&projects_dir).expect("projects");
    std::fs::create_dir_all(&job_dir).expect("job");
    let transcript_path = projects_dir.join(format!("{session_id}.jsonl"));
    std::fs::write(
        &transcript_path,
        format!(
            "{}\n",
            json!({
                "type":"user",
                "sessionId":session_id,
                "promptId":"old-prompt",
                "message":{"content":"old work"},
            })
        ),
    )
    .expect("old transcript");
    let state_path = job_dir.join("state.json");
    cccc_core::fs::write_json(&state_path, &json!({"linkScanPath":transcript_path}))
        .expect("state");

    let mut follower = TranscriptFollower::new(state_path, config_dir, session_id.into(), true);
    follower.initialize().await.expect("history fence");
    let next = json!({
        "type":"user",
        "sessionId":session_id,
        "promptId":"new-prompt",
        "message":{"content":"new work"},
    });
    let mut transcript = std::fs::OpenOptions::new()
        .append(true)
        .open(&transcript_path)
        .expect("open transcript");
    writeln!(transcript, "{next}").expect("append new record");

    assert_eq!(follower.poll().await.expect("new records"), [next]);
}

#[tokio::test]
async fn follower_rejects_transcript_rotation_and_stale_partial_tail() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config_dir = temp.path().join("config");
    let first_dir = config_dir.join("projects/first");
    let second_dir = config_dir.join("projects/second");
    let job_dir = config_dir.join("jobs/1234abcd");
    let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
    std::fs::create_dir_all(&first_dir).expect("first project");
    std::fs::create_dir_all(&second_dir).expect("second project");
    std::fs::create_dir_all(&job_dir).expect("job");
    let first = first_dir.join(format!("{session_id}.jsonl"));
    let second = second_dir.join(format!("{session_id}.jsonl"));
    std::fs::write(&first, b"{").expect("partial transcript");
    std::fs::write(&second, b"").expect("replacement transcript");
    let state_path = job_dir.join("state.json");
    cccc_core::fs::write_json(&state_path, &json!({"linkScanPath":first})).expect("initial state");

    let mut follower =
        TranscriptFollower::new(state_path.clone(), config_dir, session_id.into(), false);
    follower.initialize().await.expect("initialize");
    assert!(follower.poll().await.expect("read partial").is_empty());
    follower.partial_since = Some(tokio::time::Instant::now() - PARTIAL_TAIL_TIMEOUT);
    assert_eq!(
        follower
            .poll()
            .await
            .expect_err("stale partial tail")
            .kind(),
        io::ErrorKind::InvalidData
    );

    follower.partial.clear();
    follower.partial_since = None;
    cccc_core::fs::write_json(&state_path, &json!({"linkScanPath":second})).expect("rotated state");
    assert_eq!(
        follower
            .poll()
            .await
            .expect_err("rotated transcript")
            .kind(),
        io::ErrorKind::InvalidData
    );
}

#[cfg(unix)]
#[tokio::test]
async fn agent_view_launch_control_transcript_and_stop_share_one_session() {
    exercise_managed_session(false, true, false, ("2.1.259", "2.1.259"), false).await;
}

#[cfg(unix)]
#[tokio::test]
async fn transcript_failure_stops_the_owned_background_job() {
    exercise_managed_session(true, false, false, ("2.1.259", "2.1.259"), false).await;
}

#[cfg(unix)]
#[tokio::test]
async fn actor_transcript_failure_stops_job_and_releases_reader() {
    exercise_managed_session(true, true, false, ("2.1.259", "2.1.259"), false).await;
}

#[cfg(unix)]
#[tokio::test]
async fn resume_ack_keeps_managed_control_and_delivery_alive() {
    exercise_managed_session(false, true, true, ("2.1.259", "2.1.259"), false).await;
}

#[cfg(unix)]
#[tokio::test]
async fn upgraded_cli_can_start_with_a_supported_older_background_worker() {
    exercise_managed_session(false, true, false, ("2.1.263", "2.1.261"), false).await;
}

#[cfg(unix)]
#[tokio::test]
async fn upgraded_cli_can_readopt_and_use_a_supported_older_session() {
    exercise_managed_session(false, true, false, ("2.1.263", "2.1.261"), true).await;
}

#[cfg(unix)]
async fn exercise_managed_session(
    fail_transcript: bool,
    actor_reader: bool,
    resume_ack: bool,
    versions: (&str, &'static str),
    re_adopt: bool,
) {
    use std::os::unix::fs::PermissionsExt;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let temp = tempfile::tempdir().expect("tempdir");
    let config_dir = temp.path().join("config");
    let workspace = temp.path().join("workspace");
    let executable = temp.path().join("claude");
    let short = "abcdef12";
    let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
    std::fs::create_dir_all(config_dir.join("daemon")).expect("daemon config");
    std::fs::create_dir_all(config_dir.join("jobs").join(short)).expect("job state");
    std::fs::create_dir_all(config_dir.join("projects/workspace")).expect("projects");
    std::fs::create_dir(&workspace).expect("workspace");
    std::fs::write(
        &executable,
        format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  printf '{} (Claude Code)\\n'\nelse\n  printf 'started · abcdef12\\n'\nfi\n", versions.0),
    )
    .expect("fake Claude");
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
        .expect("executable permissions");
    let (config_dir, listener, _control_directory) = bind_fake_control(&config_dir);

    let transcript_path = config_dir
        .join("projects/workspace")
        .join(format!("{session_id}.jsonl"));
    let state_path = config_dir.join("jobs").join(short).join("state.json");
    let settings_path = temp.path().join("managed-settings.json");
    let arguments = vec![
        "--settings".to_owned(),
        settings_path.to_string_lossy().into_owned(),
        "--mcp-config".to_owned(),
        json!({"mcpServers":{"cccc":{"command":"cccc","args":["mcp"],"env":{
            "CCCC_HOME":"fixture","CCCC_GROUP_ID":"group","CCCC_ACTOR_ID":"actor"
        }}}})
        .to_string(),
    ];
    cccc_core::fs::write_json(
        &state_path,
        &json!({
            "sessionId":session_id,
            "daemonShort":short,
            "respawnFlags":arguments,
            "cwd":workspace,
            "inFlight":{"tasks":0,"queued":0},
            "tempo":"idle",
            "intent":"", "linkScanOffset":0, "linkScanPath":null, "output":null, "tokens":null,
            "outcome":null,
            "detail":"(idle — send a prompt to start)",
        }),
    )
    .expect("state");

    let transcript_release = Arc::new(tokio::sync::Notify::new());
    let server_transcript_release = Arc::clone(&transcript_release);
    let server_transcript = transcript_path.clone();
    let server_state = state_path.clone();
    let server_workspace = workspace.clone();
    let reject_control = Arc::new(AtomicBool::new(false));
    let server_reject_control = Arc::clone(&reject_control);
    let worker_version = versions.1;
    let server = tokio::spawn(async move {
        let mut stopped = false;
        // After a kill the real supervisor keeps answering `list` with an
        // empty job set — and it must: the session's liveness poll and
        // `kill_and_confirm` share this socket, so exiting on the first
        // post-kill `list` can strand whichever caller did not win the
        // race against a dead socket until STOP_TIMEOUT. Serve stragglers
        // for a bounded window, then exit so teardown can await this task.
        let mut post_kill_deadline = None;
        loop {
            let accepted = match post_kill_deadline {
                Some(deadline) => {
                    match tokio::time::timeout_at(deadline, listener.accept()).await {
                        Ok(accepted) => accepted.expect("accept"),
                        Err(_) => break,
                    }
                }
                None => listener.accept().await.expect("accept"),
            };
            let (stream, _) = accepted;
            let mut stream = BufReader::new(stream);
            let mut line = String::new();
            stream.read_line(&mut line).await.expect("request");
            let request: Value = serde_json::from_str(&line).expect("request JSON");
            let operation = request["op"].as_str().expect("operation");
            let response = match operation {
                "list" if server_reject_control.load(Ordering::Acquire) => {
                    json!({"ok":false,"op":"list","error":"test control failure"})
                }
                "list" => {
                    if stopped {
                        json!({"ok":true,"op":"list","jobs":[]})
                    } else {
                        json!({
                            "ok":true,
                            "op":"list",
                            "jobs":[{
                                "short":short,
                                "sessionId":session_id,
                                "cwd":server_workspace,
                                "cliVersion":worker_version,
                            }],
                        })
                    }
                }
                "reply" => {
                    let prompt = request["text"].as_str().expect("prompt").to_owned();
                    let transcript_path = server_transcript.clone();
                    let state_path = server_state.clone();
                    let workspace = server_workspace.clone();
                    let transcript_release = Arc::clone(&server_transcript_release);
                    tokio::spawn(async move {
                        transcript_release.notified().await;
                        let mut records = Vec::new();
                        if resume_ack {
                            records.extend([
                                json!({"type":"user","sessionId":session_id,"isMeta":true,
                                    "message":{"content":"Continue from where you left off."}}),
                                json!({"type":"assistant","sessionId":session_id,"isApiErrorMessage":false,
                                    "message":{"model":"<synthetic>","content":[{"type":"text","text":"No response requested."}]}}),
                            ]);
                        }
                        records.extend([
                            json!({
                                "type":"user",
                                "sessionId":session_id,
                                "promptId":"prompt-controlled",
                                "message":{"content":prompt},
                            }),
                            json!({
                                "type":"assistant",
                                "sessionId":session_id,
                                "message":{"content":[{"type":"text","text":"managed answer"}]},
                            }),
                            json!({
                                "type":"system",
                                "sessionId":session_id,
                                "subtype":"turn_duration",
                            }),
                        ]);
                        tokio::fs::write(&transcript_path, [])
                            .await
                            .expect("create transcript");
                        cccc_core::fs::write_json(
                            &state_path,
                            &json!({
                                "sessionId":session_id,
                                "daemonShort":short,
                                "cwd":workspace,
                                "linkScanPath":transcript_path,
                                "inFlight":{"tasks":1,"queued":0},
                                "tempo":"working",
                                "outcome":null,
                            }),
                        )
                        .expect("materialize transcript state");
                        let mut transcript = tokio::fs::OpenOptions::new()
                            .append(true)
                            .open(&transcript_path)
                            .await
                            .expect("open transcript");
                        for record in records {
                            transcript
                                .write_all(format!("{record}\n").as_bytes())
                                .await
                                .expect("append transcript");
                        }
                        transcript.flush().await.expect("flush transcript");
                    });
                    json!({"ok":true,"op":"reply"})
                }
                "kill" => {
                    stopped = true;
                    post_kill_deadline =
                        Some(tokio::time::Instant::now() + Duration::from_millis(1500));
                    json!({"ok":true,"op":"kill"})
                }
                other => panic!("unexpected control operation: {other}"),
            };
            let stream = stream.get_mut();
            stream
                .write_all(format!("{response}\n").as_bytes())
                .await
                .expect("response");
            stream.flush().await.expect("response flush");
        }
    });

    let launched = launch(
        command::PreparedClaude {
            executable: executable.to_string_lossy().into_owned(),
            arguments,
            launch_environment: BTreeMap::new(),
            config_dir,
            settings_path,
        },
        &workspace,
        "generation-12345678",
        SessionPurpose::Actor,
        re_adopt.then_some(session_id),
        false,
        None,
    )
    .await
    .expect("launch Agent View");
    assert_eq!(launched.session_id, session_id);
    assert_eq!(launched.resumed, re_adopt);
    assert_eq!(
        launched.tui_command,
        [
            executable.to_string_lossy().into_owned(),
            "attach".into(),
            short.into(),
        ]
    );
    let mut events = launched.protocol.events.subscribe();
    let turn_id = launched
        .protocol
        .start_prompt("delegation-1", "inspect this")
        .await
        .expect("controlled prompt");
    assert!(turn_id.starts_with("claude-"));
    assert!(
        events.try_recv().is_err(),
        "control acceptance must not wait for transcript publication"
    );
    transcript_release.notify_one();

    let mut final_text = None;
    let mut completed = false;
    while !completed {
        let event = tokio::time::timeout(Duration::from_secs(2), events.recv())
            .await
            .expect("event timeout")
            .expect("event");
        if event.message["method"] == "item/completed"
            && event.message["params"]["item"]["type"] == "agentMessage"
        {
            final_text = event.message["params"]["item"]["text"]
                .as_str()
                .map(str::to_owned);
        }
        completed = event.message["method"] == "turn/completed";
    }
    assert_eq!(final_text.as_deref(), Some("managed answer"));
    if !fail_transcript {
        transcript_autonomous_client_tests::verify_hidden_input_turn(
            &launched.protocol,
            &transcript_path,
        )
        .await;
        transcript_move_client_tests::verify_round_trip(
            &launched.protocol,
            &transcript_path,
            &state_path,
        )
        .await;
    }
    let session = Arc::new(super::super::AnalystSession {
        binding: super::super::WorkspaceBinding { root: workspace },
        generation: "generation-12345678".into(),
        runtime: cccc_contracts::ActorRuntime::Claude,
        endpoint: String::new(),
        thread_id: launched.session_id,
        remote_tui_prefix: Vec::new(),
        environment: launched.environment,
        protocol: super::super::ManagedProtocol::Claude(launched.protocol),
        process: None,
        auxiliary_processes: Vec::new(),
        native_tui_command: Some(launched.tui_command),
        cleanup_paths: launched.cleanup_paths,
        thread_resumed: launched.resumed,
        launch_mode: cccc_contracts::RuntimeMode::Default,
        delegations: tokio::sync::Mutex::new(Default::default()),
    });
    let _lifecycle = if fail_transcript && !actor_reader {
        let lifecycle = crate::ops::codex_voice_lifecycle::AnalystLifecycle::start(session);
        let mut transcript = tokio::fs::OpenOptions::new()
            .append(true)
            .open(&transcript_path)
            .await
            .expect("transcript");
        transcript
            .write_all(b"not-json\n")
            .await
            .expect("corrupt transcript");
        transcript.flush().await.expect("flush corruption");
        Some(lifecycle)
    } else {
        crate::ops::local_headless::verify_claude_reader_release(
            session,
            fail_transcript.then_some(transcript_path.as_path()),
            &reject_control,
        )
        .await;
        let ended = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let event = events.recv().await.expect("close event");
                if event.message["method"] == MANAGED_AGENT_DISCONNECTED_METHOD {
                    break event;
                }
            }
        })
        .await
        .expect("normal close must wake event readers");
        assert_eq!(ended.message["params"]["expected"], !fail_transcript);
        None
    };
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("server timeout")
        .expect("server");
}

/// A live Agent View job plus a control server that records every
/// control operation, so tests can prove attaching touches nothing.
#[cfg(unix)]
struct SettleFixture {
    _temp: tempfile::TempDir,
    _control_directory: ControlDirectory,
    config_dir: PathBuf,
    workspace: PathBuf,
    job: Job,
    operations: Arc<std::sync::Mutex<Vec<String>>>,
    server: JoinHandle<()>,
}

#[cfg(unix)]
impl SettleFixture {
    fn new(initial_state: Value) -> Self {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        let temp = tempfile::tempdir().expect("tempdir");
        let workspace = temp.path().join("workspace");
        std::fs::create_dir(&workspace).expect("workspace");
        let short = "abcdef12";
        let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
        let config_dir = temp.path().join("config");
        std::fs::create_dir_all(config_dir.join("jobs").join(short)).expect("job state");
        let (config_dir, listener, control_directory) = bind_fake_control(&config_dir);
        let state_path = config_dir.join("jobs").join(short).join("state.json");
        let mut state = initial_state;
        let object = state.as_object_mut().expect("state object");
        object.insert("sessionId".into(), json!(session_id));
        object.insert("daemonShort".into(), json!(short));
        cccc_core::fs::write_json(&state_path, &state).expect("state");

        let operations = Arc::new(std::sync::Mutex::new(Vec::new()));
        let listing = json!({
            "short":short,
            "sessionId":session_id,
            "cwd":workspace,
            "cliVersion":"2.1.260",
        });
        let server = {
            let operations = Arc::clone(&operations);
            tokio::spawn(async move {
                loop {
                    let (stream, _) = listener.accept().await.expect("accept");
                    let mut stream = BufReader::new(stream);
                    let mut line = String::new();
                    stream.read_line(&mut line).await.expect("request");
                    let request: Value = serde_json::from_str(&line).expect("request JSON");
                    let operation = request["op"].as_str().expect("operation").to_owned();
                    operations
                        .lock()
                        .expect("operations")
                        .push(operation.clone());
                    let response = match operation.as_str() {
                        "list" => json!({"ok":true,"op":"list","jobs":[listing.clone()]}),
                        "attach" => json!({"ok":true,"op":"attach"}),
                        "kill" => json!({"ok":true,"op":"kill"}),
                        other => panic!("unexpected control operation: {other}"),
                    };
                    stream
                        .get_mut()
                        .write_all(format!("{response}\n").as_bytes())
                        .await
                        .expect("response");
                    stream.get_mut().flush().await.expect("response flush");
                }
            })
        };
        Self {
            _temp: temp,
            _control_directory: control_directory,
            config_dir,
            job: Job {
                short: short.into(),
                session_id: session_id.into(),
                cwd: workspace.clone(),
                cli_version: (2, 1, 260),
            },
            workspace,
            operations,
            server,
        }
    }

    async fn settle(&self) -> io::Result<Value> {
        // Resolving the endpoint proves the fake control plane is reachable,
        // even though attaching must never need to talk to it.
        control::Endpoint::resolve(&self.config_dir).expect("endpoint");
        tokio::time::timeout(
            LIVE_SETTLE_TIMEOUT * 2,
            await_settled(&self.config_dir, &self.job, &self.workspace),
        )
        .await
        .expect("settle must finish within its own deadline")
    }

    fn operations(&self) -> Vec<String> {
        self.operations.lock().expect("operations").clone()
    }
}

#[cfg(unix)]
impl Drop for SettleFixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

#[cfg(unix)]
#[tokio::test]
async fn prompt_reply_survives_an_agent_view_stall_past_one_request_window() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::sync::oneshot;

    let temp = tempfile::tempdir().expect("tempdir");
    let (config_dir, listener, _control_directory) = bind_fake_control(&temp.path().join("config"));
    let endpoint = control::Endpoint::resolve(&config_dir).expect("control endpoint");
    let (seen, received) = oneshot::channel();
    let (release, released) = oneshot::channel();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept the reply");
        let mut stream = BufReader::new(stream);
        let mut request = String::new();
        stream.read_line(&mut request).await.expect("reply frame");
        seen.send(()).expect("frame received");
        released.await.expect("release delayed response");
        stream
            .get_mut()
            .write_all(b"{\"ok\":true,\"op\":\"reply\"}\n")
            .await
            .expect("late answer");
        (request, listener)
    });
    let pending =
        tokio::spawn(
            async move { control::reply(&endpoint, "abcdef12", "late but accepted").await },
        );
    received
        .await
        .expect("real socket accepted the complete frame");
    // Advance only while the server is holding an already received request.
    // Resume real time before the response crosses the socket.
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(7)).await;
    tokio::task::yield_now().await;
    assert!(
        !pending.is_finished(),
        "a live supervisor can reply after the shorter request window"
    );
    tokio::time::resume();
    release.send(()).expect("release reply");
    pending.await.expect("client task").expect("late answer");
    let (request, listener) = server.await.expect("control server");
    let request: Value = serde_json::from_str(&request).expect("reply frame JSON");
    assert_eq!(request["op"], "reply");
    assert_eq!(request["text"], "late but accepted");
    tokio::time::pause();
    let resent = tokio::time::timeout(Duration::from_secs(1), listener.accept())
        .await
        .is_ok();
    assert!(!resent, "the prompt must be written exactly once");
}

#[cfg(unix)]
#[tokio::test]
async fn idle_session_with_stale_bookkeeping_is_attached_untouched() {
    let fixture = SettleFixture::new(json!({
        "tempo":"blocked",
        "needs":"API unavailable — retry · API Error: Connection lost mid-response.",
        "inFlight":{"tasks":1,"queued":1,"kinds":["monitor"],"drainableMonitors":0},
        "fan":[{"id":"m1","kind":"monitor","label":"stale","startedAt":1}],
        "outcome":{"kind":"done","summary":"earlier turn"},
    }));
    fixture
        .settle()
        .await
        .expect("stale bookkeeping never blocks attaching");
    assert!(
        fixture.operations().is_empty(),
        "attaching must neither cancel nor stop the worker: {:?}",
        fixture.operations()
    );
}

#[cfg(unix)]
#[tokio::test]
async fn running_turn_is_reported_without_being_touched() {
    let fixture = SettleFixture::new(
        json!({"tempo":"active","inFlight":{"tasks":1,"queued":0,"kinds":["prompt"]}}),
    );
    let error = fixture
        .settle()
        .await
        .expect_err("a running turn is not adopted");
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    assert!(
        error.to_string().contains("claude stop abcdef12"),
        "{error}"
    );
    assert!(
        fixture.operations().is_empty(),
        "{:?}",
        fixture.operations()
    );
}

/// A missing endpoint cannot establish whether the managed job exited.
#[cfg(unix)]
#[tokio::test]
async fn stop_is_unconfirmed_when_the_endpoint_stays_missing() {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let temp = tempfile::tempdir().expect("tempdir");
    let config_dir = temp.path().join("config");
    std::fs::create_dir_all(config_dir.join("daemon")).expect("daemon config");
    let control_key = config_dir.join("daemon/control.key");
    std::fs::write(&control_key, "0123456789abcdef0123456789abcdef\n").expect("key");
    std::fs::set_permissions(&control_key, std::fs::Permissions::from_mode(0o600))
        .expect("key permissions");
    let config_dir = config_dir.canonicalize().expect("canonical config");
    let digest = format!(
        "{:x}",
        Sha256::digest(config_dir.to_string_lossy().as_bytes())
    );
    let control_dir = Path::new("/tmp")
        .join(format!(
            "cc-daemon-{}",
            config_dir.metadata().expect("metadata").uid()
        ))
        .join(&digest[..8]);
    std::fs::create_dir_all(&control_dir).expect("control directory");
    std::fs::set_permissions(&control_dir, std::fs::Permissions::from_mode(0o700))
        .expect("control directory permissions");
    let _guard = ControlDirectory(control_dir); // no control.sock is bound

    let endpoint = control::Endpoint::resolve(&config_dir).expect("endpoint resolves");
    let error = unconfirmed_after_logical_timeout(&endpoint, "deadbeef").await;
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(error.to_string().contains("stop unconfirmed"), "{error}");
}

/// A task that stays listed keeps the full timeout: a stuck Agent View
/// job must still fail the stop, not masquerade as gone.
#[cfg(unix)]
#[tokio::test]
async fn stop_still_times_out_when_the_task_stays_listed() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config_dir = temp.path().join("config");
    let (config_dir, listener, _guard) = bind_fake_control(&config_dir);
    let server = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut line = Vec::new();
            let mut byte = [0u8; 1];
            while tokio::io::AsyncReadExt::read(&mut stream, &mut byte)
                .await
                .expect("read")
                > 0
            {
                if byte[0] == b'\n' {
                    break;
                }
                line.push(byte[0]);
            }
            let request: Value = serde_json::from_slice(&line).expect("request json");
            let op = request.get("op").and_then(Value::as_str).unwrap_or("");
            let response = match op {
                "list" => json!({"ok":true,"op":"list","jobs":[{"short":"deadbeef"}]}),
                "kill" => json!({"ok":true,"op":"kill"}),
                _ => json!({"ok":false,"op":op,"code":"EPROTO","error":"unexpected op"}),
            };
            let mut bytes = serde_json::to_vec(&response).expect("response");
            bytes.push(b'\n');
            tokio::io::AsyncWriteExt::write_all(&mut stream, &bytes)
                .await
                .expect("write");
        }
    });
    let endpoint = control::Endpoint::resolve(&config_dir).expect("endpoint resolves");
    // Real time: while a reply is in flight a paused clock can jump to the
    // next timer, so logical time would not measure this loop.
    let started = std::time::Instant::now();
    let error = kill_and_confirm(&endpoint, "deadbeef")
        .await
        .expect_err("a stuck task still fails the stop");
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(error.to_string().contains("stop unconfirmed"), "{error}");
    assert!(started.elapsed() >= STOP_TIMEOUT, "{:?}", started.elapsed());
    server.abort();
}

/// A stale socket is not proof that the managed job has exited. Its owned
/// directory is still cleaned by the test's guard after the failed stop.
#[cfg(unix)]
#[tokio::test]
async fn stop_is_unconfirmed_when_a_stale_socket_refuses_connections() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (config_dir, listener, _guard) = bind_fake_control(&temp.path().join("config"));
    // The socket file outlives its listener, so connecting is refused.
    drop(listener);
    let endpoint = control::Endpoint::resolve(&config_dir).expect("endpoint resolves");
    let error = unconfirmed_after_logical_timeout(&endpoint, "deadbeef").await;
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(error.to_string().contains("stop unconfirmed"), "{error}");
    let socket = _guard.0.join("control.sock");
    assert!(socket.exists(), "unconfirmed stop preserves the socket");
    drop(_guard);
    assert!(!socket.exists(), "the owner can still clean a stale socket");
}

/// Neither missing nor refused observations confirm managed job removal.
#[cfg(unix)]
#[tokio::test]
async fn stop_is_unconfirmed_when_the_endpoint_alternates_missing_and_refused() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (config_dir, listener, guard) = bind_fake_control(&temp.path().join("config"));
    let socket = guard.0.join("control.sock");
    drop(listener);
    let alternating = Arc::new(AtomicBool::new(true));
    let alternate = {
        let alternating = Arc::clone(&alternating);
        let socket = socket.clone();
        tokio::spawn(async move {
            while alternating.load(Ordering::Acquire) {
                if socket.exists() {
                    // NotFound from here on.
                    let _ = std::fs::remove_file(&socket);
                } else {
                    // ConnectionRefused from here on: bound, never accepted.
                    drop(std::os::unix::net::UnixListener::bind(&socket).expect("rebind"));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
    };
    let endpoint = control::Endpoint::resolve(&config_dir).expect("endpoint resolves");
    let error = unconfirmed_after_logical_timeout(&endpoint, "deadbeef").await;
    alternating.store(false, Ordering::Release);
    alternate.await.expect("alternating endpoint");
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(error.to_string().contains("stop unconfirmed"), "{error}");
}
