use super::*;
use cccc_contracts::{ActorRuntime, AgentRuntimeSettings, RuntimeMode};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;

/// A Claude that refuses every background launch as untrusted and otherwise waits, like
/// its interactive trust prompt. Each refused launch is counted in `$CLAUDE_CONFIG_DIR`.
const FAKE_CLAUDE: &str = "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  printf '2.1.286 (Claude Code)\\n'\n  exit 0\nfi\nfor arg in \"$@\"; do\n  if [ \"$arg\" = \"--bg\" ]; then\n    printf 'launch\\n' >> \"$CLAUDE_CONFIG_DIR/launches\"\n    printf 'Workspace not trusted\\n' >&2\n    exit 1\n  fi\ndone\nprintf 'Fixture workspace confirmation\\n'\nexec sleep 60\n";

/// Runs the named test alone in a child process. Other tests in this binary may leave the
/// process-wide ownership guard pointing at a removed temporary ledger, after which no PTY
/// can start here; a fresh process has no guard.
fn isolated(test: &str) -> bool {
    const CHILD: &str = "CCCC_TEST_CHET_CONFIRMATION_CHILD";
    if std::env::var(CHILD).ok().as_deref() == Some(test) {
        return false;
    }
    let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            &format!("codex_voice::chet_confirmation::tests::{test}"),
            "--nocapture",
        ])
        .env(CHILD, test)
        .output()
        .expect("isolated test child");
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "the isolated child ran no test"
    );
    true
}

struct Fixture {
    temp: tempfile::TempDir,
    home: HomeLayout,
    config: PathBuf,
    sessions: CodexVoiceSessions,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("fixture");
        let config = temp.path().join("claude-config");
        let provider_home = temp.path().join("provider-home");
        std::fs::create_dir_all(&config).expect("isolated Claude config");
        std::fs::create_dir_all(&provider_home).expect("isolated provider home");
        let executable = temp.path().join("claude");
        std::fs::write(&executable, FAKE_CLAUDE).expect("fake Claude");
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
            .expect("fake Claude permissions");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let settings = AgentRuntimeSettings {
            runtime: ActorRuntime::Claude,
            runtime_mode: RuntimeMode::Default,
            command: vec![executable.to_string_lossy().into_owned()],
            ..Default::default()
        };
        cccc_core::codex_voice_settings::save(&home, &settings).expect("Claude settings");
        let env = BTreeMap::from([
            (
                "CLAUDE_CONFIG_DIR".into(),
                config.to_string_lossy().into_owned(),
            ),
            ("HOME".into(), provider_home.to_string_lossy().into_owned()),
            ("PATH".into(), std::env::var("PATH").unwrap_or_default()),
        ]);
        cccc_core::codex_voice_settings::replace_private_environment(&home, &env)
            .expect("isolated environment");
        Self {
            temp,
            home,
            config,
            sessions: CodexVoiceSessions::default(),
        }
    }

    fn launches(&self) -> usize {
        std::fs::read_to_string(self.config.join("launches"))
            .map(|text| text.lines().count())
            .unwrap_or(0)
    }

    fn trust_records(&self) -> [PathBuf; 2] {
        [
            self.config.join(".claude.json"),
            self.temp.path().join("provider-home/.claude.json"),
        ]
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.sessions.chet_confirmation.close();
    }
}

fn status_generation(status: &serde_json::Value) -> Option<String> {
    status["confirmation_generation"]
        .as_str()
        .map(str::to_owned)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_trust_refusal_opens_claude_once_and_holds_chet_until_claude_records_an_answer() {
    if isolated("a_trust_refusal_opens_claude_once_and_holds_chet_until_claude_records_an_answer") {
        return;
    }
    let fixture = Fixture::new();
    let sessions = &fixture.sessions;

    assert!(
        sessions
            .prepare_chet_for_group_input(&fixture.home)
            .await
            .is_err(),
        "an untrusted workspace refuses Chet"
    );
    assert_eq!(fixture.launches(), 1);
    let status = sessions.chet_status().await;
    assert_eq!(
        status["start_problem"]["code"],
        "claude_workspace_untrusted"
    );
    assert_eq!(status["confirmation_terminal"], true);
    let first = status_generation(&status).expect("the prompt is reported");
    assert!(first.starts_with(GENERATION_PREFIX));
    assert!(
        sessions.chet_confirmation_terminal(&first).is_some(),
        "the browser can attach to the open prompt"
    );
    assert!(
        sessions
            .chet_confirmation_terminal("chet-confirm-other")
            .is_none()
    );

    // While the prompt waits, retries neither launch Chet nor open a second prompt, and the
    // start problem stays reported for the IM notice.
    for _ in 0..2 {
        assert!(
            sessions
                .prepare_chet_for_group_input(&fixture.home)
                .await
                .is_err()
        );
    }
    assert_eq!(
        fixture.launches(),
        1,
        "no Chet start while the prompt is open"
    );
    let status = sessions.chet_status().await;
    assert_eq!(status_generation(&status).as_deref(), Some(first.as_str()));
    assert_eq!(
        status["start_problem"]["code"],
        "claude_workspace_untrusted"
    );

    // CCCC never records the answer itself.
    for record in fixture.trust_records() {
        assert!(!record.exists(), "CCCC wrote {}", record.display());
    }

    // Claude records an answer: the prompt closes and the next attempt starts Chet again.
    std::fs::write(&fixture.trust_records()[0], "{}").expect("Claude's answer");
    assert!(
        sessions
            .prepare_chet_for_group_input(&fixture.home)
            .await
            .is_err(),
        "the fake Claude still refuses"
    );
    assert_eq!(fixture.launches(), 2, "a recorded answer retries the start");
    assert!(!running(&first), "the answered prompt is closed");
    let retried = status_generation(&sessions.chet_status().await)
        .expect("a fresh refusal opens a fresh prompt");
    assert_ne!(retried, first);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_the_prompt_without_an_answer_keeps_the_problem_and_retries_the_start() {
    if isolated("closing_the_prompt_without_an_answer_keeps_the_problem_and_retries_the_start") {
        return;
    }
    let fixture = Fixture::new();
    let sessions = &fixture.sessions;
    assert!(
        sessions
            .prepare_chet_for_group_input(&fixture.home)
            .await
            .is_err()
    );
    let generation =
        status_generation(&sessions.chet_status().await).expect("the prompt is reported");

    stop(&generation);
    let status = sessions.chet_status().await;
    assert_eq!(status["confirmation_terminal"], false);
    assert!(status["confirmation_generation"].is_null());
    assert_eq!(
        status["start_problem"]["code"], "claude_workspace_untrusted",
        "an unanswered prompt leaves the problem reported"
    );
    assert!(sessions.chet_confirmation_terminal(&generation).is_none());

    assert!(
        sessions
            .prepare_chet_for_group_input(&fixture.home)
            .await
            .is_err()
    );
    assert_eq!(
        fixture.launches(),
        2,
        "a closed prompt no longer holds Chet"
    );
}

#[test]
fn an_open_prompt_is_reused_and_an_ended_one_is_forgotten() {
    if isolated("an_open_prompt_is_reused_and_an_ended_one_is_forgotten") {
        return;
    }
    let temp = tempfile::tempdir().expect("workspace");
    let record = temp.path().join(".claude.json");
    let slot = ChetConfirmationSlot::default();
    let command = |script: &str| ClaudeConfirmationCommand {
        command: vec!["/bin/sh".into(), "-c".into(), script.into()],
        environment: BTreeMap::from([("PATH".into(), std::env::var("PATH").unwrap_or_default())]),
        records: vec![record.clone()],
    };

    assert!(slot.open_with(command("sleep 60"), temp.path()));
    let generation = slot.generation().expect("open prompt");
    assert!(slot.open_with(command("sleep 60"), temp.path()));
    assert_eq!(slot.generation().as_deref(), Some(generation.as_str()));
    assert!(slot.blocks_start());

    slot.close();
    assert!(slot.generation().is_none());
    assert!(!slot.blocks_start());

    assert!(slot.open_with(command("exit 0"), temp.path()));
    for _ in 0..50 {
        if slot.generation().is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(slot.generation().is_none(), "an exited prompt is forgotten");
    assert!(!slot.blocks_start());
    assert!(!record.exists());
}
