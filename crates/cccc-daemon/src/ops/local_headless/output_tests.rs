//! Turn outcomes through the actual managed Actor message entry point.
//! The provider transport is inert; these tests create no provider processes.

use super::*;
use crate::ops::codex_voice_analyst::AnalystSession;
use cccc_core::{GroupStore, HomeLayout};
use std::sync::{Arc, Mutex, atomic::AtomicBool};

#[tokio::test]
async fn only_a_matched_input_read_changes_the_active_turn_source() {
    let fixture = Fixture::new(true, "fixture-value");
    let session = &fixture.session;
    handle_message(
        session,
        json!({"method":"turn/started","params":{
            "threadId":"abcdef01","turn":{"id":"current"},"event_id":"initial"
        }}),
    );
    session
        .delivery_sources
        .lock()
        .expect("bindings")
        .bind("correction", "next".into());
    let read = |turn: &str| {
        handle_message(
            session,
            json!({"method":INPUT_READ_METHOD, "params":{
                "threadId":"abcdef01","turnId":turn,
                "clientId":format!("cccc-voice:{}:correction",session.managed.generation())
            }}),
        )
    };
    read("");
    read("stale");
    assert!(
        !fixture
            .events()
            .iter()
            .any(|e| e["type"] == "headless.turn.progress")
    );
    read("current");
    read("current");
    handle_message(
        session,
        json!({"method":"item/agentMessage/delta","params":{
            "threadId":"abcdef01","turnId":"current","itemId":"message","delta":"updated"
        }}),
    );
    let events = fixture.events();
    assert_eq!(
        events
            .iter()
            .filter(|e| e["type"] == "headless.turn.progress")
            .count(),
        1
    );
    let latest = events.last().expect("progress");
    assert_eq!(latest["type"], "headless.message.delta");
    assert_eq!(latest["data"]["event_id"], "initial");
    assert_eq!(latest["data"]["active_input_event_id"], "next");
    fixture.complete("current", "completed", Value::Null);
    let end = fixture.events();
    for kind in ["headless.message.completed", "headless.turn.completed"] {
        let frame = end.iter().find(|e| e["type"] == kind).expect("end frame");
        assert_eq!(frame["data"]["event_id"], "initial");
        assert_eq!(frame["data"]["active_input_event_id"], "next");
    }
}

struct Fixture {
    session: Session,
    _directory: crate::ops::local_headless::supervisor::control_fixture::ControlDirectory,
    _listener: tokio::net::UnixListener,
    _temp: tempfile::TempDir,
}

impl Fixture {
    fn new(structured: bool, private: &str) -> Self {
        let temp = tempfile::tempdir().expect("isolated output fixture");
        let config = temp.path().canonicalize().expect("canonical fixture path");
        let (listener, directory) =
            crate::ops::local_headless::supervisor::control_fixture::bind(&config);
        let home = HomeLayout::from_path(config.join("home")).expect("isolated home");
        let store = GroupStore::new(home.clone()).expect("isolated group store");
        let group = store
            .create("output outcome fixture", "")
            .expect("fixture group");
        // A private member setting, as the launch snapshot delivers it.
        let snapshot = std::collections::BTreeMap::from([(
            "OUTPUT_FIXTURE_PRIVATE".to_owned(),
            private.to_owned(),
        )]);
        let journal_private =
            journal_private_values(&snapshot, &BTreeMap::new(), std::iter::empty());
        let session = Session {
            home,
            group_id: group.group_id,
            actor_id: "fixture-actor".into(),
            usage_scope_key: None,
            workspace: Default::default(),
            managed: Arc::new(AnalystSession::for_output_test(
                &config, structured, private,
            )),
            has_terminal: AtomicBool::new(false),
            viewer: Mutex::new(None),
            status: Mutex::new(super::super::HeadlessStatus {
                status: "idle".into(),
                task_id: None,
                updated_at: String::new(),
                pid: None,
                reason: None,
            }),
            stopped: AtomicBool::new(false),
            stop_lock: Mutex::new(()),
            startup_prompt: Mutex::new(None),
            delivery_sources: Mutex::new(Default::default()),
            active_turn: Mutex::new(None),
            journal_private,
        };
        Self {
            session,
            _directory: directory,
            _listener: listener,
            _temp: temp,
        }
    }

    fn start(&self, turn_id: &str) {
        handle_message(
            &self.session,
            json!({"method":"turn/started","params":{"threadId":"abcdef01","turn":{"id":turn_id}}}),
        );
    }

    fn complete(&self, turn_id: &str, status: &str, error: Value) {
        handle_message(
            &self.session,
            json!({"method":"turn/completed","params":{"threadId":"abcdef01","turn":{"id":turn_id,"status":status,"error":error}}}),
        );
    }

    fn events(&self) -> Vec<Value> {
        let path = GroupStore::new(self.session.home.clone())
            .expect("read fixture store")
            .state_dir(&self.session.group_id)
            .expect("fixture state dir")
            .join("headless/events.jsonl");
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).expect("normalized journal event"))
            .collect()
    }

    fn terminals(&self) -> Vec<Value> {
        self.events()
            .into_iter()
            .filter(|event| {
                matches!(
                    event["type"].as_str(),
                    Some(
                        "headless.turn.completed"
                            | "headless.turn.failed"
                            | "headless.turn.cancelled"
                    )
                )
            })
            .collect()
    }
}

#[tokio::test]
async fn managed_failure_keeps_ordinary_inherited_values_and_redacts_credentials() {
    const MEMBER: &str = "member-pin-4821";
    const TOKEN: &str = "inherited-opaque-value";
    const AUTH_PROXY: &str = "http://probe-user:probe-password@proxy.example.test:8080";
    const AUTH_AUTHORITY: &str = "probe-user:probe-password@bare.example.test:8080";
    const PUBLIC_PROXY: &str = "https://proxy.example.test:443";
    const INHERITED_URI: &str = "redis://fixture:example@cache.example.test/0";
    const CONFIGURED_PATH: &str = "/private/first:/bin/cccc:/private/last";
    const LAUNCHED_PATH: &str = "/bin/cccc:/private/first:/private/last";
    let extra_credentials = [
        ("PGPASSWORD", "fixture-postgres-password"),
        ("MYSQL_PWD", "fixture-mysql-password"),
        ("npm_config__auth", "fixture-npm-basic-auth"),
        (
            "npm_config_//registry.example.test/:_auth",
            "fixture-scoped-npm-auth",
        ),
        ("DOCKER_AUTH_CONFIG", "fixture-docker-auth-config"),
        ("GIT_CONFIG_VALUE_0", "Authorization: Basic ZmljdHVyZQ=="),
        ("VENDOR_ENDPOINT", INHERITED_URI),
    ];
    let ordinary = format!(
        "attempt 1 of the dumb fixture {PUBLIC_PROXY} /workspace/fixture author@example.test /inherited/bin"
    );
    let mut f = Fixture::new(true, MEMBER);
    let snapshot = BTreeMap::from([
        ("DEPLOY_PIN".to_owned(), MEMBER.to_owned()),
        ("PATH".to_owned(), CONFIGURED_PATH.to_owned()),
    ]);
    let launch_environment = BTreeMap::from([("PATH".to_owned(), LAUNCHED_PATH.to_owned())]);
    let inherited = [
        ("SHLVL", "1"),
        ("TERM", "dumb"),
        ("GH_TOKEN", TOKEN),
        ("http_proxy", AUTH_PROXY),
        ("HTTPS_PROXY", AUTH_AUTHORITY),
        ("ALL_PROXY", PUBLIC_PROXY),
        ("PWD", "/workspace/fixture"),
        ("GIT_AUTHOR_EMAIL", "author@example.test"),
        ("PATH", "/inherited/bin"),
    ];
    f.session.journal_private = journal_private_values(
        &snapshot,
        &launch_environment,
        inherited
            .into_iter()
            .chain(extra_credentials)
            .map(|(key, value)| (key.to_owned(), value.to_owned())),
    );
    f.start("turn-origin");
    let credentials = [
        MEMBER,
        TOKEN,
        AUTH_PROXY,
        AUTH_AUTHORITY,
        CONFIGURED_PATH,
        LAUNCHED_PATH,
    ]
    .into_iter()
    .chain(extra_credentials.map(|(_, value)| value))
    .collect::<Vec<_>>();
    let diagnostic = format!("{ordinary}\n{}", credentials.join(" "));
    f.complete("turn-origin", "failed", json!({"message": diagnostic}));
    let expected = format!(
        "{ordinary}\n{}[redacted]",
        "[redacted] ".repeat(credentials.len() - 1)
    );
    assert_eq!(f.terminals()[0]["data"]["error"], expected);
    assert_eq!(
        f.session.status.lock().expect("state").reason.as_deref(),
        Some(expected.as_str())
    );
}

#[tokio::test]
async fn structured_failure_has_one_terminal_and_clears_on_the_next_turn() {
    let f = Fixture::new(true, "");
    f.start("turn-1");
    f.complete("turn-1", "failed", json!("fixture provider failure"));
    f.complete("turn-1", "failed", json!("duplicate provider notification"));
    let terminals = f.terminals();
    assert_eq!(terminals.len(), 1, "one failure has one journal terminal");
    assert_eq!(terminals[0]["type"], "headless.turn.failed");
    assert_eq!(terminals[0]["data"]["stream_id"], "abcdef01:turn-1");
    assert_eq!(terminals[0]["data"]["status"], "failed");
    assert_eq!(
        f.events()
            .iter()
            .filter(|event| event["type"] == "headless.message.completed")
            .count(),
        1,
        "message and turn are each closed once"
    );
    assert_eq!(f.session.status.lock().expect("state").status, "error");
    assert!(f.session.active_turn.lock().expect("active").is_none());
    f.start("turn-2");
    assert_eq!(f.session.status.lock().expect("state").status, "working");
    assert!(f.session.status.lock().expect("state").reason.is_none());
    f.complete("turn-2", "completed", Value::Null);
    assert_eq!(f.terminals().len(), 2);
    assert_eq!(f.terminals()[1]["type"], "headless.turn.completed");
    assert_eq!(f.session.status.lock().expect("state").status, "idle");
    assert!(f.session.status.lock().expect("state").reason.is_none());
}

#[tokio::test]
async fn native_failure_and_recovery_preserve_native_completion_semantics() {
    let f = Fixture::new(false, "");
    f.start("turn-1");
    f.complete("turn-1", "failed", json!("fixture provider failure"));
    assert!(f.session.active_turn.lock().expect("active").is_none());
    assert_eq!(f.session.status.lock().expect("state").status, "error");
    assert!(
        f.session.status.lock().expect("state").reason.as_deref()
            == Some("fixture provider failure")
    );
    assert_eq!(f.terminals().len(), 1);
    assert_eq!(f.terminals()[0]["data"]["stream_id"], "abcdef01:turn-1");
    f.start("turn-2");
    assert_eq!(f.session.status.lock().expect("state").status, "working");
    assert!(f.session.status.lock().expect("state").reason.is_none());
    f.complete("turn-2", "completed", Value::Null);
    assert_eq!(f.session.status.lock().expect("state").status, "idle");
    assert!(f.session.status.lock().expect("state").reason.is_none());
    assert_eq!(
        f.terminals().len(),
        1,
        "native success still only updates status"
    );
    assert!(
        f.events()
            .iter()
            .all(|event| event["type"] != "headless.message.completed")
    );
}

#[tokio::test]
async fn failed_outcomes_share_one_bounded_private_safe_diagnostic() {
    const PRIVATE: &str = "Synthetic-PRIVATE-Setting-7B35e99B05";
    const OPAQUE: &str = "unselected-provider-payload";
    for structured in [false, true] {
        let f = Fixture::new(structured, PRIVATE);
        f.start("turn-private");
        f.complete(
            "turn-private",
            "failed",
            json!({"message":format!("Provider rejected {PRIVATE}: {} {PRIVATE}", "界".repeat(1700)), "data":{"unselected":OPAQUE}}),
        );
        let reason = f
            .session
            .status
            .lock()
            .expect("state")
            .reason
            .clone()
            .expect("safe reason");
        assert!(
            !reason.contains(PRIVATE),
            "private setting must be redacted"
        );
        assert!(
            reason.contains("[redacted]"),
            "diagnostic retains safe redaction context"
        );
        assert_eq!(reason.chars().count(), 1600);
        assert!(
            f.terminals()[0]["data"]["error"].as_str() == Some(reason.as_str()),
            "status and journal must use the same sanitized diagnostic"
        );
        let journal = serde_json::to_string(&f.events()).expect("fixture journal JSON");
        assert!(
            !journal.contains(PRIVATE),
            "journal must not expose a private setting"
        );
        assert!(
            !journal.contains(OPAQUE),
            "journal must not expose arbitrary provider data"
        );

        f.start("turn-opaque");
        f.complete(
            "turn-opaque",
            "failed",
            json!({"opaque":{"private":PRIVATE,"data":OPAQUE}}),
        );
        let reason = f
            .session
            .status
            .lock()
            .expect("state")
            .reason
            .clone()
            .expect("generic reason");
        assert!(
            !reason.contains(PRIVATE) && !reason.contains(OPAQUE) && !reason.contains("opaque"),
            "unknown error JSON must become a generic diagnostic"
        );

        f.start("turn-status");
        f.complete("turn-status", PRIVATE, Value::Null);
        let journal = serde_json::to_string(&f.events()).expect("fixture journal JSON");
        assert!(
            !journal.contains(PRIVATE) && !journal.contains(&PRIVATE.to_ascii_lowercase()),
            "unknown provider status must not bypass redaction"
        );
        assert_eq!(f.terminals()[2]["data"]["status"], "failed");
    }
}

#[tokio::test]
async fn a_captured_pi_length_stop_without_a_reply_reads_as_an_error() {
    // A real Pi turn that hit the model's length limit before writing any text.
    let f = Fixture::new(true, "");
    let captured = crate::ops::codex_voice_analyst::CAPTURED_PI_LENGTH_STOP;
    for message in crate::ops::codex_voice_analyst::replay_captured_pi_turn(captured, "abcdef01") {
        handle_message(&f.session, message);
    }
    let terminals = f.terminals();
    assert_eq!(terminals.len(), 1);
    assert_eq!(terminals[0]["type"], "headless.turn.failed");
    let error = terminals[0]["data"]["error"].as_str().unwrap_or_default();
    assert!(error.contains("length limit"), "{error}");
    let state = f.session.status.lock().expect("state");
    assert_eq!(state.status, "error");
    assert_eq!(state.reason.as_deref(), Some(error));
}

#[tokio::test]
async fn a_tool_title_is_redacted_before_it_is_shortened() {
    let f = Fixture::new(true, "private-token");
    f.start("turn-1");
    // The 400-character cut falls inside the private value: shortening first
    // would keep a prefix that redaction no longer recognizes.
    let title = format!("{}private-token and the rest", "a".repeat(395));
    handle_message(
        &f.session,
        json!({"method":"cccc/toolActivity", "params":{
            "threadId":"abcdef01", "turnId":"turn-1", "title":title,
            "itemId":"call-1", "phase":"completed"
        }}),
    );
    let events = f.events();
    let activity = events
        .iter()
        .filter(|event| {
            event["type"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("headless.activity."))
        })
        .collect::<Vec<_>>();
    assert_eq!(activity.len(), 1, "a finish without a start is journaled");
    assert_eq!(activity[0]["type"], "headless.activity.completed");
    assert_eq!(activity[0]["data"]["activity_id"], "turn-1:call-1");
    for field in ["summary", "tool_name"] {
        let text = activity[0]["data"][field].as_str().expect("title field");
        assert_eq!(text.chars().count(), 400, "{field}");
        assert!(text.starts_with(&"a".repeat(395)), "{field}");
        assert!(
            !text.contains("priv"),
            "{field} keeps part of the private value: {text}"
        );
    }
}

#[tokio::test]
async fn the_journal_redacts_values_by_origin_and_keeps_ordinary_text() {
    let mut f = Fixture::new(true, "");
    let pairs = |entries: &[(&str, &str)]| {
        entries
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    // The launch snapshot: the member's settings, a private PATH among them,
    // and the fields the launch overwrites.
    let snapshot = pairs(&[
        ("DEPLOY_PIN", "4821"),
        ("NOTES_DIR", "/srv/private/notes"),
        ("PATH", "/srv/private/bin"),
        ("CCCC_HOME", "/home/u/.cccc"),
        ("CCCC_GROUP_ID", "g_fixture"),
        ("CCCC_ACTOR_ID", "fixture-actor"),
        ("CCCC_CLI", "/opt/cccc/cccc"),
        ("EMPTY", ""),
    ]);
    // Inherited values count only under a credential name.
    let inherited = pairs(&[
        ("SHLVL", "0"),
        ("HOME", "/home/u"),
        ("LANG", "C.UTF-8"),
        ("PI_SKIP_VERSION_CHECK", "1"),
        ("PI_TELEMETRY", "0"),
        ("GH_TOKEN", "private-token"),
    ]);
    f.session.journal_private = journal_private_values(&snapshot, &BTreeMap::new(), inherited);
    assert_eq!(
        f.session.journal_private,
        [
            "/srv/private/bin",
            "/srv/private/notes",
            "4821",
            "private-token"
        ]
    );

    f.start("turn-1");
    handle_message(
        &f.session,
        json!({"method":"cccc/toolActivity", "params":{
            "threadId":"abcdef01", "turnId":"turn-1", "itemId":"call-1", "phase":"failed",
            "title":"Read file1.txt --timeout 600 --pin 4821 --auth private-token /home/u/.cccc/groups/g_fixture/fixture-actor.md /srv/private/notes /srv/private/bin/deploy"
        }}),
    );
    let events = f.events();
    let finished = events
        .iter()
        .find(|event| event["type"] == "headless.activity.completed")
        .expect("finished call");
    let shown = "Read file1.txt --timeout 600 --pin [redacted] --auth [redacted] /home/u/.cccc/groups/g_fixture/fixture-actor.md [redacted] [redacted]/deploy";
    assert_eq!(finished["data"]["tool_name"], shown);
    assert_eq!(finished["data"]["summary"], format!("Failed: {shown}"));
}

#[tokio::test]
async fn the_facts_of_a_call_are_redacted_before_they_are_shortened() {
    let f = Fixture::new(true, "private-token");
    f.start("turn-1");
    let show = |facts: Value| {
        handle_message(
            &f.session,
            json!({"method":"cccc/toolActivity", "params":{
                "threadId":"abcdef01", "turnId":"turn-1", "title":"Run",
                "itemId":"call-1", "phase":"failed", "facts":facts
            }}),
        );
        f.events().last().expect("activity")["data"].clone()
    };
    // Each cut falls inside the private value.
    let data = show(json!({
        "kind":"command",
        "command":format!("{}private-token", "c".repeat(395)),
        "query":format!("{}private-token", "q".repeat(195)),
        "file_paths":["/w/private-token/a.rs"],
        "output":format!("{}private-token OPENAI_API_KEY=opaque", "o".repeat(1195)),
        "diff":[3, 1],
    }));
    assert_eq!(data["kind"], "command");
    assert_eq!(data["status"], "failed");
    assert_eq!(data["summary"], "Failed: Run");
    assert_eq!(
        (&data["diff_added"], &data["diff_removed"]),
        (&json!(3), &json!(1))
    );
    assert_eq!(data["file_paths"], json!(["/w/[redacted]/a.rs"]));
    for (field, limit) in [("command", 400), ("query", 200), ("output_preview", 1200)] {
        let text = data[field].as_str().expect(field);
        assert_eq!(text.chars().count(), limit, "{field}");
        assert!(!text.contains("priv"), "{field}: {text}");
    }
    assert_eq!(
        show(json!({"output":"OPENAI_API_KEY=opaque\nok"}))["output_preview"],
        "OPENAI_API_KEY=[redacted]\nok"
    );
    // What a credentials file holds has no shape to recognize it by.
    for facts in [
        json!({"command":"cat ./.env","output":"opaque"}),
        json!({"file_paths":["/w/.env.local"],"output":"+opaque"}),
    ] {
        assert!(show(facts).get("output_preview").is_none());
    }
}

/// A `turn/started` as the provider's reader receives it.
fn started(f: &Fixture, turn_id: &str, input: Option<&str>) {
    let mut event = crate::ops::codex_voice_analyst::AnalystEvent {
        generation: f.session.managed.generation().to_owned(),
        message: json!({"method":"turn/started","params":{"threadId":"abcdef01","turn":{"id":turn_id}}}),
        requested_delegation_id: input.map(str::to_owned),
    };
    bind_source(&f.session, &mut event);
    handle_message(&f.session, event.message);
}

fn bind(f: &Fixture, input: &str, event_id: &str) {
    f.session
        .delivery_sources
        .lock()
        .expect("sources")
        .bind(input, event_id.into());
}

#[tokio::test]
async fn only_the_turn_of_a_submitted_input_answers_its_message() {
    let f = Fixture::new(true, "secret-token");
    bind(&f, "input-1", "ev-1");
    bind(&f, "input-2", "ev-2");

    // Typed in the provider's terminal while two messages wait.
    started(&f, "turn-typed", None);
    f.complete("turn-typed", "completed", Value::Null);
    // The provider opens the second input first.
    started(&f, "turn-2", Some("input-2"));
    f.complete("turn-2", "completed", Value::Null);
    started(&f, "turn-1", Some("input-1"));
    f.complete("turn-1", "completed", Value::Null);
    // Resumed in the background, then an input this session never submitted.
    started(&f, "turn-resumed", None);
    f.complete("turn-resumed", "completed", Value::Null);
    started(&f, "turn-unknown", Some("input-other"));
    f.complete("turn-unknown", "completed", Value::Null);

    let sources: Vec<_> = f
        .terminals()
        .iter()
        .map(|event| event["data"]["event_id"].clone())
        .collect();
    assert_eq!(
        sources,
        [
            Value::Null,
            json!("ev-2"),
            json!("ev-1"),
            Value::Null,
            Value::Null
        ]
    );
}

#[tokio::test]
async fn an_overlapping_turn_does_not_take_a_waiting_message() {
    let f = Fixture::new(true, "secret-token");
    f.start("turn-1");
    bind(&f, "input-next", "ev-next");
    started(&f, "turn-overlap", None);
    assert_eq!(
        f.session
            .delivery_sources
            .lock()
            .expect("sources")
            .take("input-next")
            .as_deref(),
        Some("ev-next")
    );
}

#[test]
fn delivery_sources_forget_only_the_oldest_unopened_inputs() {
    let mut sources = super::super::DeliverySources::default();
    for index in 0..=super::super::DeliverySources::LIMIT {
        sources.bind(&format!("input-{index}"), format!("ev-{index}"));
    }
    assert_eq!(sources.take("input-0"), None);
    assert_eq!(sources.take("input-1").as_deref(), Some("ev-1"));
    assert_eq!(sources.take("input-1"), None);
}

#[tokio::test]
async fn codex_structured_bridges_submitted_turn_and_never_bridges_unsolicited_turn() {
    use futures_util::{SinkExt, StreamExt};
    use tokio::time::{Duration, timeout};
    use tokio_tungstenite::tungstenite::Message;

    let temp = tempfile::tempdir().expect("isolated codex structured bridge fixture");
    let config = temp.path().canonicalize().expect("canonical fixture path");
    let home = HomeLayout::from_path(config.join("home")).expect("isolated home");
    let store = GroupStore::new(home.clone()).expect("isolated group store");
    let mut group = store.create("codex structured bridge", "").expect("group");
    let mut actor = cccc_contracts::Actor::new("codex-1");
    actor.runtime = cccc_contracts::ActorRuntime::Codex;
    actor.runtime_mode = cccc_contracts::RuntimeMode::Structured;
    cccc_core::actors::add(&mut group, actor).expect("add codex actor");
    store.save(&group).expect("save group");

    let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
    let mut user_msg_1 = cccc_contracts::Event::new("chat.message", &group.group_id);
    user_msg_1.by = "user".into();
    user_msg_1.data.insert("text".into(), json!("check status"));
    user_msg_1.data.insert("to".into(), json!(["codex-1"]));
    cccc_core::ledger::append(&ledger_path, &user_msg_1).expect("append user msg 1");

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let endpoint = format!("ws://{}", listener.local_addr().expect("addr"));
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut socket = tokio_tungstenite::accept_async(stream)
            .await
            .expect("websocket");
        let mut turn_counter = 0usize;
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let req: Value = serde_json::from_str(&text).expect("json");
            match req["method"].as_str().unwrap_or_default() {
                "initialize" | "thread/name/set" => {
                    socket
                        .send(Message::Text(
                            json!({"id": req["id"], "result": {}}).to_string().into(),
                        ))
                        .await
                        .expect("ack");
                }
                "thread/start" => {
                    socket
                        .send(Message::Text(
                            json!({"id": req["id"], "result": {"thread": {"id": "th-bridge"}}})
                                .to_string()
                                .into(),
                        ))
                        .await
                        .expect("thread/start");
                }
                "thread/read" => {
                    socket
                        .send(Message::Text(
                            json!({"id": req["id"], "result": {"thread": {"id": "th-bridge", "turns": []}}})
                                .to_string()
                                .into(),
                        ))
                        .await
                        .expect("thread/read");
                }
                "turn/start" => {
                    turn_counter += 1;
                    let turn_id = format!("turn-{turn_counter}");
                    socket
                        .send(Message::Text(
                            json!({"id": req["id"], "result": {"turn": {"id": turn_id}}})
                                .to_string()
                                .into(),
                        ))
                        .await
                        .expect("turn/start ack");
                    let frames = if turn_counter == 1 {
                        // Submitted turn 1: commentary (must be dropped) + final_answer (must bridge),
                        // followed by an unsolicited background turn (must display in stream, never bridge).
                        vec![
                            json!({"method": "turn/started", "params": {"threadId": "th-bridge", "turn": {"id": "turn-1", "status": "inProgress"}}}),
                            json!({"method": "item/started", "params": {"threadId": "th-bridge", "turnId": "turn-1", "item": {"id": "c1", "type": "agentMessage", "phase": "commentary"}}}),
                            json!({"method": "item/agentMessage/delta", "params": {"threadId": "th-bridge", "turnId": "turn-1", "itemId": "c1", "delta": "Checking workspace..."}}),
                            json!({"method": "item/started", "params": {"threadId": "th-bridge", "turnId": "turn-1", "item": {"id": "f1", "type": "agentMessage", "phase": "final_answer"}}}),
                            json!({"method": "item/agentMessage/delta", "params": {"threadId": "th-bridge", "turnId": "turn-1", "itemId": "f1", "delta": "All services are healthy."}}),
                            json!({"method": "turn/completed", "params": {"threadId": "th-bridge", "turn": {"id": "turn-1", "status": "completed"}}}),
                            // Unsolicited background turn (nobody submitted)
                            json!({"method": "turn/started", "params": {"threadId": "th-bridge", "turn": {"id": "turn-unsolicited", "status": "inProgress"}}}),
                            json!({"method": "item/agentMessage/delta", "params": {"threadId": "th-bridge", "turnId": "turn-unsolicited", "itemId": "bg1", "delta": "Unsolicited background message."}}),
                            json!({"method": "turn/completed", "params": {"threadId": "th-bridge", "turn": {"id": "turn-unsolicited", "status": "completed"}}}),
                        ]
                    } else if turn_counter == 3 {
                        // Opened by a system notice; still running when a user message arrives.
                        vec![
                            json!({"method": "turn/started", "params": {"threadId": "th-bridge", "turn": {"id": "turn-3", "status": "inProgress"}}}),
                            json!({"method": "item/started", "params": {"threadId": "th-bridge", "turnId": "turn-3", "item": {"id": "u3", "type": "userMessage", "clientId": req["params"]["clientUserMessageId"], "content": []}}}),
                        ]
                    } else if turn_counter == 4 {
                        // The input joins turn-3: the acknowledged turn-4 never starts.
                        vec![
                            json!({"method": "item/started", "params": {"threadId": "th-bridge", "turnId": "turn-3", "item": {"id": "u4", "type": "userMessage", "clientId": req["params"]["clientUserMessageId"], "content": []}}}),
                            json!({"method": "item/started", "params": {"threadId": "th-bridge", "turnId": "turn-3", "item": {"id": "f3", "type": "agentMessage", "phase": "final_answer"}}}),
                            json!({"method": "item/agentMessage/delta", "params": {"threadId": "th-bridge", "turnId": "turn-3", "itemId": "f3", "delta": "已全部切换完成。"}}),
                            json!({"method": "turn/completed", "params": {"threadId": "th-bridge", "turn": {"id": "turn-3", "status": "completed"}}}),
                        ]
                    } else {
                        // Submitted turn 2: legacy unphased agentMessage falls back to direct_reply segmentation
                        vec![
                            json!({"method": "turn/started", "params": {"threadId": "th-bridge", "turn": {"id": "turn-2", "status": "inProgress"}}}),
                            json!({"method": "item/started", "params": {"threadId": "th-bridge", "turnId": "turn-2", "item": {"id": "l1", "type": "agentMessage"}}}),
                            json!({"method": "item/agentMessage/delta", "params": {"threadId": "th-bridge", "turnId": "turn-2", "itemId": "l1", "delta": "我先查一下日志..."}}),
                            json!({"method": "item/started", "params": {"threadId": "th-bridge", "turnId": "turn-2", "item": {"id": "cmd1", "type": "commandExecution", "command": "git status"}}}),
                            json!({"method": "item/completed", "params": {"threadId": "th-bridge", "turnId": "turn-2", "item": {"id": "cmd1", "type": "commandExecution", "command": "git status", "status": "completed", "exitCode": 0}}}),
                            json!({"method": "item/started", "params": {"threadId": "th-bridge", "turnId": "turn-2", "item": {"id": "l2", "type": "agentMessage"}}}),
                            json!({"method": "item/agentMessage/delta", "params": {"threadId": "th-bridge", "turnId": "turn-2", "itemId": "l2", "delta": "日志无异常，工作树干净。"}}),
                            json!({"method": "turn/completed", "params": {"threadId": "th-bridge", "turn": {"id": "turn-2", "status": "completed"}}}),
                        ]
                    };
                    for frame in frames {
                        socket
                            .send(Message::Text(frame.to_string().into()))
                            .await
                            .expect("emit");
                    }
                }
                _ => {}
            }
        }
    });

    let managed = Arc::new(
        AnalystSession::connect_structured_actor_for_test(
            crate::ops::codex_voice_analyst::WorkspaceBinding {
                root: config.clone(),
            },
            "gen-codex-bridge".into(),
            endpoint,
            vec!["codex".into()],
            None,
        )
        .await
        .expect("connect codex structured"),
    );
    let mut rx = managed.subscribe();
    let session = Session {
        home: home.clone(),
        group_id: group.group_id.clone(),
        actor_id: "codex-1".into(),
        usage_scope_key: None,
        workspace: Default::default(),
        managed: Arc::clone(&managed),
        has_terminal: AtomicBool::new(false),
        viewer: Mutex::new(None),
        status: Mutex::new(super::super::HeadlessStatus {
            status: "idle".into(),
            task_id: None,
            updated_at: String::new(),
            pid: None,
            reason: None,
        }),
        stopped: AtomicBool::new(false),
        stop_lock: Mutex::new(()),
        startup_prompt: Mutex::new(None),
        delivery_sources: Mutex::new(Default::default()),
        active_turn: Mutex::new(None),
        journal_private: Vec::new(),
    };

    // Submit turn 1 with bound source event
    let input_1 = format!("actor-delivery:{}", user_msg_1.id);
    session
        .delivery_sources
        .lock()
        .expect("sources")
        .bind(&input_1, user_msg_1.id.clone());
    managed
        .start_turn(managed.generation(), &input_1, "check status")
        .await
        .expect("start turn 1");

    // Pump events until both turn-1 and turn-unsolicited complete
    let mut completed_turns = Vec::new();
    while completed_turns.len() < 2 {
        let mut ev = timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("recv timeout")
            .expect("recv");
        if ev.message["method"] == "turn/completed" {
            completed_turns.push(
                ev.message["params"]["turn"]["id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            );
        }
        bind_source(&session, &mut ev);
        handle_message(&session, ev.message);
    }
    assert_eq!(completed_turns, ["turn-1", "turn-unsolicited"]);

    // User sends a second message after turn-1's reply (legacy unphased fallback)
    let mut user_msg_2 = cccc_contracts::Event::new("chat.message", &group.group_id);
    user_msg_2.by = "user".into();
    user_msg_2.data.insert("text".into(), json!("legacy turn"));
    user_msg_2.data.insert("to".into(), json!(["codex-1"]));
    cccc_core::ledger::append(&ledger_path, &user_msg_2).expect("append user msg 2");

    // Submit turn 2 (legacy unphased fallback)
    let input_2 = format!("actor-delivery:{}", user_msg_2.id);
    session
        .delivery_sources
        .lock()
        .expect("sources")
        .bind(&input_2, user_msg_2.id.clone());
    managed
        .start_turn(managed.generation(), &input_2, "legacy turn")
        .await
        .expect("start turn 2");
    loop {
        let mut ev = timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("recv timeout")
            .expect("recv");
        let done = ev.message["method"] == "turn/completed";
        bind_source(&session, &mut ev);
        handle_message(&session, ev.message);
        if done {
            break;
        }
    }

    // Verify group ledger: ONLY the two submitted turns bridged; unsolicited turn NEVER bridged!
    let ledger_events = cccc_core::ledger::tail(&ledger_path, 20).expect("tail ledger");
    let bridged: Vec<_> = ledger_events
        .iter()
        .filter(|ev| ev.kind == "chat.message" && ev.by == "codex-1")
        .collect();
    assert_eq!(
        bridged.len(),
        2,
        "expected exactly 2 bridged replies (no unsolicited turn), got: {bridged:?}"
    );
    assert_eq!(
        bridged[0].data["text"].as_str(),
        Some("All services are healthy.")
    );
    assert_eq!(
        bridged[0].data["reply_to"].as_str(),
        Some(user_msg_1.id.as_str())
    );
    assert_eq!(
        bridged[1].data["text"].as_str(),
        Some("日志无异常，工作树干净。")
    );
    assert_eq!(
        bridged[1].data["reply_to"].as_str(),
        Some(user_msg_2.id.as_str())
    );

    // Verify live journal DID display the unsolicited turn in the live stream!
    let journal_path = store
        .state_dir(&group.group_id)
        .expect("state dir")
        .join("headless/events.jsonl");
    let journal_raw = std::fs::read_to_string(&journal_path).expect("read journal");
    let journal_events: Vec<Value> = journal_raw
        .lines()
        .map(|line| serde_json::from_str(line).expect("journal line"))
        .collect();
    assert!(
        journal_events.iter().any(|ev| {
            ev["type"] == "headless.message.delta"
                && ev["data"]["turn_id"] == "turn-unsolicited"
                && ev["data"]["delta"] == "Unsolicited background message."
        }),
        "unsolicited turn must still be shown in the live stream"
    );
    assert!(
        !journal_events.iter().any(|ev| {
            ev["type"] == "headless.message.delta" && ev["data"]["delta"] == "Checking workspace..."
        }),
        "commentary delta must be suppressed in Structured Codex mode"
    );

    // A user message sent while a notice's turn runs is read by that turn, and gets its reply.
    let mut notice = cccc_contracts::Event::new("system.notify", &group.group_id);
    notice.by = "system".into();
    let mut user_msg_3 = cccc_contracts::Event::new("chat.message", &group.group_id);
    user_msg_3.by = "user".into();
    user_msg_3.data.insert("text".into(), json!("switch them"));
    user_msg_3.data.insert("to".into(), json!(["codex-1"]));
    for (event, until) in [(&notice, "turn/started"), (&user_msg_3, "turn/completed")] {
        cccc_core::ledger::append(&ledger_path, event).expect("append");
        let input = format!("actor-delivery:{}", event.id);
        session
            .delivery_sources
            .lock()
            .expect("sources")
            .bind(&input, event.id.clone());
        managed
            .start_turn(managed.generation(), &input, "input")
            .await
            .expect("submit");
        loop {
            let mut ev = timeout(Duration::from_secs(5), rx.recv())
                .await
                .expect("recv timeout")
                .expect("recv");
            let done = ev.message["method"] == until;
            bind_source(&session, &mut ev);
            handle_message(&session, ev.message);
            if done {
                break;
            }
        }
    }
    let replies: Vec<_> = cccc_core::ledger::tail(&ledger_path, 20)
        .expect("tail ledger")
        .into_iter()
        .filter(|ev| ev.kind == "chat.message" && ev.by == "codex-1")
        .collect();
    assert_eq!(replies.len(), 3, "{replies:?}");
    assert_eq!(replies[2].data["text"], "已全部切换完成。");
    assert_eq!(replies[2].data["reply_to"], user_msg_3.id.as_str());

    managed.stop(managed.generation()).await.expect("stop");
    server.await.expect("server");
}

#[tokio::test]
async fn only_cancelled_timers_and_background_commands_offer_drafts_without_publishing() {
    let fixture = Fixture::new(true, "local-fixture-value");
    let session = &fixture.session;
    let store = GroupStore::new(session.home.clone()).expect("store");
    let mut group = store.load(&session.group_id).expect("group");
    let mut actor = cccc_contracts::Actor::new(&session.actor_id);
    actor.runtime = cccc_contracts::ActorRuntime::Antigravity;
    actor.runtime_mode = cccc_contracts::RuntimeMode::Acp;
    actor.runner = cccc_contracts::RunnerKind::Headless;
    cccc_core::actors::add(&mut group, actor).expect("add actor");
    store.save(&group).expect("save group");
    let ledger_path = store.ledger_path(&session.group_id).expect("ledger");

    let append_user_msg = |text: &str| {
        let mut msg = cccc_contracts::Event::new("chat.message", &session.group_id);
        msg.by = "user".into();
        msg.data.insert("text".into(), json!(text));
        msg.data.insert("to".into(), json!([session.actor_id]));
        cccc_core::ledger::append(&ledger_path, &msg).expect("append user msg");
        msg.id
    };

    let tool_frame = |turn_id: &str, item: &str, title: &str, phase: &str| {
        ProtocolEvent::Tool(ToolActivity {
            title,
            item: Some(item),
            phase: Some(phase),
            item_type: Some("toolCall"),
            detail: None,
            facts: Default::default(),
        })
        .frame("abcdef01", turn_id)
    };

    // Case 1: Ordinary cancellation (no pending schedule timer) must NOT publish partial output.
    let user_1 = append_user_msg("先帮我检查一下今天的数据");
    handle_message(
        session,
        json!({"method":"turn/started","params":{"threadId":"abcdef01","turn":{"id":"turn-ordinary"},"event_id":user_1}}),
    );
    handle_message(
        session,
        json!({"method":"item/agentMessage/delta","params":{"threadId":"abcdef01","turnId":"turn-ordinary","itemId":"m1","delta":"这是一段写到一半被用户主动取消的正文，长度超过六十字节但不应被自动落盘发布。"}}),
    );
    fixture.complete("turn-ordinary", "cancelled", Value::Null);

    // Case 2: Schedule timer already completed before ordinary cancellation -> must NOT publish.
    let user_2 = append_user_msg("跑完定时后继续查一下");
    handle_message(
        session,
        json!({"method":"turn/started","params":{"threadId":"abcdef01","turn":{"id":"turn-done-schedule"},"event_id":user_2}}),
    );
    handle_message(
        session,
        tool_frame(
            "turn-done-schedule",
            "sched-done",
            "Run schedule",
            "started",
        ),
    );
    handle_message(
        session,
        tool_frame(
            "turn-done-schedule",
            "sched-done",
            "Run schedule",
            "completed",
        ),
    );
    handle_message(
        session,
        json!({"method":"item/agentMessage/delta","params":{"threadId":"abcdef01","turnId":"turn-done-schedule","itemId":"m2","delta":"定时器其实已经结束了，这段是在后续普通计算中途被取消的正文，不应误发。"}}),
    );
    fixture.complete("turn-done-schedule", "cancelled", Value::Null);

    // The second timer remains open. Even long output can be incomplete.
    let user_3 = append_user_msg("帮我盯盘并汇报半场结果");
    let expected_report =
        "半场验收报告已完成：开播前 10 分钟和半场指标整体达标，已梳理 2 处口误供立刻调整。";
    handle_message(
        session,
        json!({"method":"turn/started","params":{"threadId":"abcdef01","turn":{"id":"turn-scheduled"},"event_id":user_3}}),
    );
    handle_message(
        session,
        tool_frame("turn-scheduled", "sched-1", "Run schedule", "started"),
    );
    handle_message(
        session,
        tool_frame("turn-scheduled", "sched-2", "Run schedule", "started"),
    );
    handle_message(
        session,
        tool_frame("turn-scheduled", "sched-1", "Run schedule", "completed"),
    );
    handle_message(
        session,
        json!({"method":"item/agentMessage/delta","params":{"threadId":"abcdef01","turnId":"turn-scheduled","itemId":"m3","delta":expected_report}}),
    );
    fixture.complete("turn-scheduled", "cancelled", Value::Null);

    let user_4 = append_user_msg("核验后再汇报");
    handle_message(
        session,
        json!({"method":"turn/started","params":{"threadId":"abcdef01","turn":{"id":"cut"},"event_id":user_4}}),
    );
    handle_message(session, tool_frame("cut", "timer", "schedule", "started"));
    let fragment = "已经检查了全部三项数据，其中两项结果正常，第三项还需确认，最终建议是";
    handle_message(
        session,
        json!({"method":"item/agentMessage/delta","params":{"threadId":"abcdef01","turnId":"cut","itemId":"m4","delta":fragment}}),
    );
    fixture.complete("cut", "cancelled", Value::Null);

    let user_5 = append_user_msg("请先核对");
    handle_message(
        session,
        json!({"method":"turn/started","params":{"threadId":"abcdef01","turn":{"id":"private"},"event_id":user_5}}),
    );
    handle_message(
        session,
        tool_frame("private", "timer", "schedule", "started"),
    );
    handle_message(
        session,
        json!({"method":"item/agentMessage/delta","params":{"threadId":"abcdef01","turnId":"private","itemId":"m5","delta":format!("{fragment} local-fixture-value")}}),
    );
    fixture.complete("private", "cancelled", Value::Null);

    // Commands can outlive the work that followed them. Offer a draft only for
    // a confirmed cancellation while such a command is still outstanding.
    for (turn, finished, overlapped) in [
        ("foreground", false, false),
        ("finished", true, true),
        ("background", false, true),
    ] {
        let source = append_user_msg("Test a queued follow-up");
        handle_message(
            session,
            json!({"method":"turn/started","params":{
            "threadId":"abcdef01","turn":{"id":turn},"event_id":source}}),
        );
        let command = |phase| {
            ProtocolEvent::Tool(ToolActivity {
                title: "Run command",
                item: Some("command"),
                phase: Some(phase),
                item_type: Some("commandExecution"),
                detail: None,
                facts: Default::default(),
            })
            .frame("abcdef01", turn)
        };
        handle_message(session, command("started"));
        if overlapped {
            handle_message(session, tool_frame(turn, "other", "Read file", "started"));
            handle_message(session, tool_frame(turn, "other", "Read file", "completed"));
        }
        if finished {
            handle_message(session, command("completed"));
        }
        handle_message(
            session,
            json!({"method":"item/agentMessage/delta","params":{
            "threadId":"abcdef01","turnId":turn,"itemId":"draft","delta":expected_report}}),
        );
        fixture.complete(turn, "cancelled", Value::Null);
        let drafts = fixture
            .events()
            .into_iter()
            .filter(|ev| {
                ev["data"]["cancelled_command_draft"] == expected_report
                    && ev["data"]["event_id"] == source
            })
            .count();
        assert_eq!(drafts, usize::from(overlapped && !finished), "{turn}");
    }

    let notices: Vec<_> = fixture
        .events()
        .into_iter()
        .filter(|ev| ev["type"] == "headless.reply.unpublished")
        .collect();
    assert_eq!(notices.len(), 4);
    assert!(!notices[2].to_string().contains("local-fixture-value"));
    assert_eq!(notices[0]["data"]["event_id"], user_3);
    assert_eq!(
        notices[0]["data"]["cancelled_schedule_draft"],
        expected_report
    );
    assert_eq!(notices[1]["data"]["event_id"], user_4);
    assert_eq!(notices[1]["data"]["cancelled_schedule_draft"], fragment);

    assert!(
        cccc_core::ledger::tail(&ledger_path, 20)
            .expect("tail ledger")
            .iter()
            .all(|ev| ev.kind != "chat.message" || ev.by != session.actor_id),
        "cancelling must never publish the draft to chat"
    );
    assert!(
        fixture
            .terminals()
            .iter()
            .any(|ev| ev["type"] == "headless.turn.cancelled"
                && ev["data"]["turn_id"] == "turn-scheduled"),
        "turn must still settle as cancelled to release the delivery queue"
    );
}
