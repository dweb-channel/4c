//! Against `fixture.py`; the real Claude Code is never started.
use super::super::{ActorLaunchConfig, AnalystSession, untrusted_claude_workspace};
use super::*;
use cccc_contracts::{Actor, ActorRuntime, RuntimeMode};
use cccc_core::{HomeLayout, claude_pty_session};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use tokio::sync::broadcast::Receiver;

const SESSION: &str = "11111111-1111-4111-8111-111111111111";

fn install(root: &Path) -> String {
    let file = root.join("claude");
    std::fs::write(&file, include_str!("fixture.py")).expect("fixture");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).expect("executable");
    file.to_string_lossy().into_owned()
}

fn wire(root: &Path) -> Vec<Value> {
    std::fs::read_to_string(root.join("wire.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("wire record"))
        .collect()
}

struct Fixture {
    client: ClaudeStreamClient,
    owner: super::super::ChildOwner,
    events: Receiver<AnalystEvent>,
    temp: tempfile::TempDir,
}

impl Fixture {
    async fn new(switches: &[(&str, &str)]) -> Self {
        let temp = tempfile::tempdir().expect("tempdir");
        for (name, value) in switches {
            std::fs::write(temp.path().join(name), value).expect("switch");
        }
        let command = [
            install(temp.path()),
            "--session-id".into(),
            SESSION.to_owned(),
        ];
        let (owner, stdin, stdout) =
            super::super::process::spawn_piped_quiet(&command, temp.path(), &BTreeMap::new())
                .expect("spawn fixture");
        let client = ClaudeStreamClient::new(
            stdin,
            stdout,
            StreamContext {
                generation: "generation".into(),
                session_id: SESSION.into(),
                private_values: Vec::new(),
                save_session: Box::new(|_| {}),
            },
        )
        .expect("client");
        client.initialize().await.expect("initialize");
        let events = client.events.subscribe();
        Self {
            client,
            owner,
            events,
            temp,
        }
    }

    async fn next(&mut self) -> AnalystEvent {
        tokio::time::timeout(Duration::from_secs(10), self.events.recv())
            .await
            .expect("event deadline")
            .expect("event")
    }

    /// What is left of the current or next turn.
    async fn turn(&mut self) -> Shown {
        let mut shown = Shown::default();
        loop {
            let event = self.next().await;
            let params = &event.message["params"];
            match event.message["method"].as_str().expect("method") {
                "turn/started" => {
                    shown.id = params["turn"]["id"].as_str().expect("turn ID").to_owned();
                    shown.input = event.requested_delegation_id;
                }
                "item/agentMessage/delta" => {
                    shown.text.push_str(params["delta"].as_str().expect("text"));
                }
                "cccc/toolActivity" => shown
                    .tools
                    .push(params["phase"].as_str().expect("phase").to_owned()),
                "turn/completed" => {
                    let id = params["turn"]["id"].as_str().expect("turn ID");
                    assert!(shown.id.is_empty() || shown.id == id);
                    shown.status = params["turn"]["status"].as_str().expect("status").into();
                    shown.error = params["turn"]["error"].clone();
                    return shown;
                }
                _ => {}
            }
        }
    }

    async fn stop(self) {
        self.client.close().await;
        self.owner.stop().expect("stop fixture");
    }
}

#[derive(Debug, Default)]
struct Shown {
    id: String,
    input: Option<String>,
    text: String,
    tools: Vec<String>,
    status: String,
    error: Value,
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_submitted_turn_names_its_input_and_streams_its_text_once() {
    let mut f = Fixture::new(&[]).await;
    for input in ["input-1", "input-2"] {
        let turn = f.client.start_prompt(input, "hi").await.expect("accepted");
        let shown = f.turn().await;
        assert_eq!((shown.id, shown.input), (turn, Some(input.to_owned())));
        assert_eq!(shown.text, "hello there");
        assert_eq!(shown.status, "completed");
    }
    assert!(!f.client.has_open_prompt());
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_real_answer_is_read_with_its_limits() {
    let mut f = Fixture::new(&[("captured.jsonl", include_str!("captured_2_1_358.jsonl"))]).await;
    let mut limits = f.client.events.subscribe();
    f.client
        .start_prompt("input-1", "captured")
        .await
        .expect("accepted");
    let shown = f.turn().await;
    assert_eq!(shown.input.as_deref(), Some("input-1"));
    assert_eq!(shown.text, "OK-7421");
    assert_eq!(shown.status, "completed");
    let report = loop {
        let message = limits.recv().await.expect("event").message;
        if message["method"] == cccc_core::usage_limits::claude_statusline::STREAM_NOTIFICATION {
            break cccc_core::usage_limits::claude_statusline::merge_rate_limit(
                None,
                &message["params"]["info"],
            )
            .expect("limits");
        }
    };
    let used: Vec<_> = report
        .windows
        .iter()
        .map(|window| (window.id.as_str(), window.used_percent))
        .collect();
    assert_eq!(used, [("five_hour", 25.0), ("seven_day", 50.0)]);
    f.stop().await;
}

/// The Group only receives the answer to a message it sent. What Claude does on
/// its own is shown, and must not take the place of an answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_nobody_submitted_is_shown_and_answers_nobody() {
    let mut f = Fixture::new(&[]).await;
    f.client
        .start_prompt("input-1", "then background")
        .await
        .expect("accepted");
    assert_eq!(f.turn().await.input.as_deref(), Some("input-1"));
    let own = f.turn().await;
    assert_eq!(own.input, None);
    assert_eq!(own.text, "background report");
    assert_eq!(own.status, "completed");

    // The next message still gets its own turn.
    f.client
        .start_prompt("input-2", "hi")
        .await
        .expect("accepted");
    assert_eq!(f.turn().await.input.as_deref(), Some("input-2"));
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_input_taken_up_mid_turn_starts_its_own_turn() {
    let mut f = Fixture::new(&[]).await;
    f.client
        .start_prompt("input-1", "during background work")
        .await
        .expect("accepted");
    let own = f.turn().await;
    assert_eq!((own.input, own.text.as_str()), (None, "own work"));
    let answer = f.turn().await;
    assert_eq!(answer.input.as_deref(), Some("input-1"));
    assert_eq!(answer.text, "yours");
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_subagent_writes_nothing_into_the_answer() {
    let mut f = Fixture::new(&[]).await;
    f.client
        .start_prompt("input-1", "subagent")
        .await
        .expect("accepted");
    let shown = f.turn().await;
    assert_eq!(shown.text, "the answer");
    assert_eq!(shown.tools, ["started", "completed"]);
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_can_be_cancelled_before_and_after_it_starts() {
    let mut f = Fixture::new(&[]).await;
    assert!(!f.client.cancel(None, None).await.expect("nothing to stop"));

    f.client
        .start_prompt("input-1", "queued")
        .await
        .expect("accepted");
    assert_eq!(
        f.client
            .start_prompt("input-2", "hi")
            .await
            .expect_err("one input at a time")
            .kind(),
        io::ErrorKind::WouldBlock
    );
    assert!(f.client.cancel(Some("input-1"), None).await.expect("stop"));
    assert!(!f.client.has_open_prompt());
    assert_eq!(f.turn().await.status, "interrupted");

    let turn = f
        .client
        .start_prompt("input-3", "hold")
        .await
        .expect("accepted");
    while f.next().await.message["method"] != "item/agentMessage/delta" {}
    assert!(f.client.cancel(None, Some("claude-other")).await.is_err());
    assert!(f.client.cancel(None, Some(&turn)).await.expect("stop"));
    let ended = f.next().await;
    assert_eq!(ended.message["params"]["turn"]["status"], "interrupted");

    f.client
        .start_prompt("input-4", "hi")
        .await
        .expect("accepted");
    assert_eq!(f.turn().await.input.as_deref(), Some("input-4"));
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_is_answered_from_its_card() {
    let mut f = Fixture::new(&[]).await;
    f.client
        .start_prompt("input-1", "ask")
        .await
        .expect("accepted");
    while f.next().await.message["method"] != "cccc/approvalRequired" {}
    let cards = f.client.permissions();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["kind"], "question");
    let token = cards[0]["request_id"].as_str().expect("token");
    f.client
        .respond_interaction(
            token,
            json!({"outcome":{"outcome":"answered","answers":[
                {"questionId":"0","selectedOptionIds":["1"]}]}}),
        )
        .await
        .expect("answered");
    assert!(f.client.permissions().is_empty());
    assert!(
        f.client.respond_permission(token, true).await.is_err(),
        "an answer counts once"
    );
    assert_eq!(f.turn().await.text, r#"{"Which?": "B"}"#);
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_used_up_quota_reaches_the_fallback_with_its_code() {
    let mut f = Fixture::new(&[]).await;
    f.client
        .start_prompt("input-1", "limit")
        .await
        .expect("accepted");
    let limit = loop {
        let event = f.next().await;
        if event.message["method"]
            == cccc_core::usage_limits::claude_statusline::STREAM_NOTIFICATION
        {
            break event;
        }
    };
    assert_eq!(limit.message["params"]["info"]["status"], "rejected");
    let shown = f.turn().await;
    assert_eq!(shown.status, "failed");
    assert_eq!(
        shown.error,
        json!({"code":"rate_limit","message":"You've hit your limit"})
    );
    assert_eq!(shown.text, "", "a provider error is not an answer");
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_without_the_group_tools_stops_with_a_reason() {
    let mut f = Fixture::new(&[("tools", "failed")]).await;
    f.client
        .start_prompt("input-1", "hold")
        .await
        .expect("accepted");
    let shown = f.turn().await;
    assert_eq!(shown.input.as_deref(), Some("input-1"));
    assert_eq!(shown.status, "failed");
    assert!(
        shown.error["message"]
            .as_str()
            .is_some_and(|reason| reason.contains("CCCC's tools")),
        "{shown:?}"
    );
    assert!(f.client.running());
    f.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_interrupts_the_turn_and_lets_claude_leave() {
    let mut f = Fixture::new(&[]).await;
    f.client
        .start_prompt("input-1", "hold")
        .await
        .expect("accepted");
    while f.next().await.message["method"] != "item/agentMessage/delta" {}
    f.client.close().await;
    let records = wire(f.temp.path());
    assert!(
        records
            .iter()
            .any(|record| record["request"]["subtype"] == "interrupt")
    );
    assert_eq!(records.last(), Some(&json!({"closed":true})));
    f.owner.stop().expect("stop fixture");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_process_is_reported_and_takes_no_more_input() {
    let mut f = Fixture::new(&[]).await;
    f.client
        .start_prompt("input-1", "crash")
        .await
        .expect("accepted");
    let lost = loop {
        let event = f.next().await;
        if event.message["method"] == MANAGED_AGENT_DISCONNECTED_METHOD {
            break event;
        }
    };
    assert_eq!(lost.message["params"]["expected"], false);
    assert!(!f.client.running());
    assert!(f.client.start_prompt("input-2", "hi").await.is_err());
    f.stop().await;
}

/// Run `name` again in a process of its own, where CCCC's own program is a
/// fixture and nothing of the host's Claude is in the environment.
fn isolated(name: &str) -> Option<PathBuf> {
    const ROOT: &str = "CCCC_TEST_CLAUDE_STREAM_ROOT";
    if let Some(root) = std::env::var_os(ROOT) {
        return Some(root.into());
    }
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().canonicalize().expect("root");
    std::fs::create_dir(root.join("bin")).expect("bin");
    let launcher = root.join("bin/cccc");
    std::fs::write(&launcher, "#!/bin/sh\nexit 0\n").expect("launcher");
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o700))
        .expect("executable");
    let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            &format!("ops::codex_voice_analyst::claude_stream::tests::{name}"),
        ])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", root.join("user"))
        .env("CCCC_HOME", root.join("ambient"))
        .env("CCCC_LAUNCHER_PATH", &launcher)
        .env(ROOT, &root)
        .output()
        .expect("isolated test");
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && shown.contains("running 1 test"),
        "{shown}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    None
}

struct Member {
    root: PathBuf,
    home: HomeLayout,
    group: String,
    config: ActorLaunchConfig,
}

impl Member {
    fn new(root: PathBuf, trusted: bool) -> Self {
        let home = HomeLayout::from_path(root.join("home")).expect("home");
        home.initialize().expect("initialize");
        let store = cccc_core::GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("stream", "").expect("group");
        let mut actor = Actor::new("member");
        actor.runtime = ActorRuntime::Claude;
        actor.runtime_mode = RuntimeMode::Structured;
        group.actors.push(actor);
        store.save(&group).expect("save group");
        let (work, claude) = (root.join("work"), root.join("config"));
        for folder in [&work, &claude] {
            std::fs::create_dir(folder).expect("folder");
        }
        cccc_core::fs::write_json(
            &claude.join(".claude.json"),
            &json!({"projects":{work.to_string_lossy():{"hasTrustDialogAccepted":trusted}}}),
        )
        .expect("trust record");
        let environment = BTreeMap::from([
            (
                "CLAUDE_CONFIG_DIR".to_owned(),
                claude.to_string_lossy().into_owned(),
            ),
            ("CLAUDECODE".to_owned(), "1".to_owned()),
            ("PATH".to_owned(), std::env::var("PATH").unwrap_or_default()),
        ]);
        let config = ActorLaunchConfig {
            member_environment: Default::default(),
            workdir: work,
            group_id: group.group_id.clone(),
            actor_id: "member".into(),
            runtime: ActorRuntime::Claude,
            runtime_mode: RuntimeMode::Structured,
            command: vec![install(&root)],
            environment,
        };
        Self {
            root,
            home,
            group: group.group_id,
            config,
        }
    }

    async fn launch(&self) -> io::Result<AnalystSession> {
        AnalystSession::launch_actor(&self.home, self.config.clone()).await
    }

    /// The options of the session last started, without `--version` probes.
    fn arguments(&self) -> Vec<String> {
        let started = wire(&self.root)
            .into_iter()
            .rfind(|record| record["argv"].is_array())
            .expect("a started session");
        assert_eq!(started["nested"], false, "the host's own Claude leaked in");
        serde_json::from_value(started["argv"].clone()).expect("arguments")
    }

    fn recorded(&self) -> Option<String> {
        claude_pty_session::read(&self.home, &self.group, "member").map(|record| record.session_id)
    }
}

fn option<'a>(arguments: &'a [String], name: &str) -> Option<&'a str> {
    let at = arguments.iter().position(|argument| argument == name)?;
    Some(&arguments[at + 1])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_goes_on_with_one_conversation_in_either_mode() {
    let Some(root) = isolated("a_member_goes_on_with_one_conversation_in_either_mode") else {
        return;
    };
    let member = Member::new(root, true);
    let first = member.launch().await.expect("first start");
    assert_eq!(first.runtime_mode(), RuntimeMode::Structured);
    assert!(!first.has_native_tui());
    assert!(first.bridges_direct_reply());
    let arguments = member.arguments();
    let id = first.thread_id().to_owned();
    assert_eq!(option(&arguments, "--session-id"), Some(id.as_str()));
    assert_eq!(
        option(&arguments, "--permission-prompt-tool"),
        Some("stdio")
    );
    assert!(
        !arguments.contains(&"--dangerously-skip-permissions".to_owned()),
        "the member's command asks for permissions"
    );
    let tools: Value =
        serde_json::from_str(option(&arguments, "--mcp-config").expect("MCP")).expect("MCP JSON");
    assert_eq!(
        tools["mcpServers"]["cccc"]["env"]["CCCC_ACTOR_ID"],
        "member"
    );
    assert_eq!(member.recorded().as_deref(), Some(id.as_str()));

    let mut events = first.subscribe();
    first
        .start_turn(first.generation(), "input-1", "hi")
        .await
        .expect("accepted");
    while events.recv().await.expect("event").message["method"] != "turn/completed" {}
    first.stop(first.generation()).await.expect("stop");

    let again = member.launch().await.expect("second start");
    assert!(again.thread_resumed);
    assert_eq!(option(&member.arguments(), "--resume"), Some(id.as_str()));
    again.stop(again.generation()).await.expect("stop");

    // The terminal went on with another conversation meanwhile.
    let project = member.root.join("config/projects/fixture");
    std::fs::write(project.join(format!("{SESSION}.jsonl")), "{}\n").expect("transcript");
    let observed = claude_pty_session::ObservedClaudeSession {
        session_id: SESSION.into(),
        cwd: claude_pty_session::normalize_path(&member.config.workdir),
        config_dir: claude_pty_session::normalize_path(&member.root.join("config")),
        transcript_path: None,
    };
    claude_pty_session::record(&member.home, &member.group, "member", "", observed)
        .expect("terminal record");
    let switched = member.launch().await.expect("start after the terminal");
    assert_eq!(switched.thread_id(), SESSION);
    switched.stop(switched.generation()).await.expect("stop");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chet_runs_without_a_terminal_and_resumes_its_conversation() {
    let Some(root) = isolated("chet_runs_without_a_terminal_and_resumes_its_conversation") else {
        return;
    };
    let member = Member::new(root, true);
    let mut config = super::super::LaunchConfig::new(&member.config.workdir);
    config.runtime = ActorRuntime::Claude;
    config.runtime_mode = RuntimeMode::Structured;
    config.command = member.config.command.clone();
    config.environment = member.config.environment.clone();
    config.environment.remove("CLAUDECODE");
    let first = AnalystSession::launch(&member.home, config.clone())
        .await
        .expect("first start");
    assert!(first.owns_conversation() && !first.has_native_tui());
    assert!(!first.resumable(), "nothing was said yet");
    let arguments = member.arguments();
    assert!(arguments.contains(&"--append-system-prompt".to_owned()));
    assert!(arguments.contains(&"--dangerously-skip-permissions".to_owned()));
    let tools: Value =
        serde_json::from_str(option(&arguments, "--mcp-config").expect("MCP")).expect("MCP JSON");
    let tools = &tools["mcpServers"]["cccc"]["env"];
    assert_eq!(tools["CCCC_ACTOR_ID"], "user");
    assert_eq!(tools["CCCC_MCP_TOOL_PROFILE"], "full");
    assert!(tools["CCCC_VOICE_ORIGIN"].is_string());

    let mut events = first.subscribe();
    first
        .start_turn(first.generation(), "input-1", "hi")
        .await
        .expect("accepted");
    while events.recv().await.expect("event").message["method"] != "turn/completed" {}
    assert!(first.resumable());
    let id = first.thread_id().to_owned();
    first.stop(first.generation()).await.expect("stop");

    config.resume_thread_id = Some(id.clone());
    let again = AnalystSession::launch(&member.home, config)
        .await
        .expect("second start");
    assert!(again.thread_resumed);
    assert_eq!(option(&member.arguments(), "--resume"), Some(id.as_str()));
    again.stop(again.generation()).await.expect("stop");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_runs_in_a_workspace_the_user_has_not_trusted() {
    let Some(root) = isolated("nothing_runs_in_a_workspace_the_user_has_not_trusted") else {
        return;
    };
    let member = Member::new(root, false);
    let refused = member.launch().await.err().expect("refused");
    assert_eq!(
        untrusted_claude_workspace(&refused),
        Some(member.config.workdir.as_path())
    );
    assert!(wire(&member.root).is_empty(), "Claude was started");
    assert_eq!(member.recorded(), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_that_cannot_work_says_why() {
    let Some(root) = isolated("a_start_that_cannot_work_says_why") else {
        return;
    };
    let mut member = Member::new(root, true);
    std::fs::write(member.root.join("version"), "2.1.264").expect("version");
    let refused = member.launch().await.err().expect("too old");
    assert!(refused.to_string().contains("2.1.265"), "{refused}");
    assert!(wire(&member.root).is_empty(), "Claude was started");

    std::fs::write(member.root.join("version"), "2.1.265").expect("version");
    std::fs::write(member.root.join("broken"), "1").expect("broken");
    let failed = member.launch().await.err().expect("failed start");
    assert!(
        failed.to_string().contains("fixture cannot start"),
        "{failed}"
    );
    assert_eq!(member.recorded(), None);

    member
        .config
        .command
        .extend(["--resume".into(), "x".into()]);
    let refused = member.launch().await.err().expect("own session options");
    assert_eq!(refused.kind(), io::ErrorKind::InvalidInput);
}

/// The member as the Group starts it, in the folder `work` names.
fn member_in(member: &Member, work: &Path) -> cccc_core::GroupDoc {
    let store = cccc_core::GroupStore::new(member.home.clone()).expect("store");
    let mut group = store.load(&member.group).expect("group");
    group.scopes =
        vec![serde_json::from_value(json!({"scope_key":"s_work","url":work})).expect("workspace")];
    group.active_scope_key = "s_work".into();
    let actor = &mut group.actors[0];
    actor.runner = cccc_contracts::RunnerKind::Headless;
    actor.command.clone_from(&member.config.command);
    actor.env.clone_from(&member.config.environment);
    actor.env.remove("CLAUDECODE");
    store.save(&group).expect("save group");
    group
}

#[test]
fn a_member_keeps_its_conversation_until_a_new_session_or_another_folder() {
    let Some(root) =
        isolated("a_member_keeps_its_conversation_until_a_new_session_or_another_folder")
    else {
        return;
    };
    let member = Member::new(root, true);
    let group = member_in(&member, &member.config.workdir);
    let apply = |group: &cccc_core::GroupDoc, kind: &str| {
        crate::ops::actor_runtime::apply(&member.home, group, "member", kind)
            .unwrap_or_else(|error| panic!("{kind}: {error:?}"));
        member.recorded()
    };
    let noted = || {
        cccc_core::terminal_conversation::replaced(&member.home, &member.group, "member")
            .map(|note| note.reasons)
    };
    let talk = |id: &str| {
        let project = member.root.join("config/projects/fixture");
        std::fs::create_dir_all(&project).expect("projects");
        std::fs::write(project.join(format!("{id}.jsonl")), "{}\n").expect("transcript");
    };

    let first = apply(&group, "actor.start").expect("recorded");
    assert!(crate::ops::local_headless::running(&member.group, "member"));
    talk(&first);
    assert_eq!(apply(&group, "actor.restart").as_ref(), Some(&first));
    assert_eq!(
        option(&member.arguments(), "--resume"),
        Some(first.as_str())
    );
    assert_eq!(noted(), None);

    let second = apply(&group, "actor.new_session").expect("recorded");
    assert_ne!(second, first);
    assert_eq!(noted(), None, "the user asked for it");
    talk(&second);

    // Another trusted folder has no such conversation, and the user is told.
    let elsewhere = member.root.join("elsewhere");
    std::fs::create_dir(&elsewhere).expect("folder");
    cccc_core::fs::write_json(
        &member.root.join("config/.claude.json"),
        &json!({"projects":{elsewhere.to_string_lossy():{"hasTrustDialogAccepted":true}}}),
    )
    .expect("trust record");
    let moved = member_in(&member, &elsewhere);
    let third = apply(&moved, "actor.restart").expect("recorded");
    assert_ne!(third, second);
    assert_eq!(noted(), Some(vec!["workspace".to_owned()]));

    apply(&moved, "actor.stop");
    assert!(!crate::ops::local_headless::running(
        &member.group,
        "member"
    ));
    let stopped = wire(&member.root)
        .iter()
        .filter(|record| record["closed"] == true)
        .count();
    assert_eq!(stopped, 4, "every process left by itself");
}
