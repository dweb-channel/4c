use super::*;
use std::path::PathBuf;

const FIRST: &str = "11111111-1111-4111-8111-111111111111";

struct Fixture {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    group: GroupDoc,
    actor: Actor,
    env: BTreeMap<String, String>,
    user: PathBuf,
    cwd: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let group = cccc_core::GroupStore::new(home.clone())
            .expect("store")
            .create("terminal", "")
            .expect("group");
        let mut actor = Actor::new("peer");
        actor.runtime = ActorRuntime::Antigravity;
        let (user, cwd) = (temp.path().join("user"), temp.path().join("work"));
        std::fs::create_dir_all(user.join(".gemini/antigravity-cli/conversations")).expect("data");
        std::fs::create_dir(&cwd).expect("cwd");
        let env = [
            ("HOME", user.to_string_lossy().into_owned()),
            ("CCCC_CLI", "/opt/it's/cccc".into()),
            ("CCCC_HOME", home.root().to_string_lossy().into_owned()),
            ("CCCC_GROUP_ID", group.group_id.clone()),
            ("CCCC_ACTOR_ID", "peer".into()),
        ]
        .map(|(key, value)| (key.to_owned(), value))
        .into();
        Self {
            _temp: temp,
            home,
            group,
            actor,
            env,
            user,
            cwd,
        }
    }

    fn launch(&self, words: &[&str], cwd: &Path, fresh: bool) -> (Launch, Vec<String>) {
        let mut command: Vec<_> = words.iter().map(|word| (*word).to_owned()).collect();
        let mut launch = Launch::default();
        launch.antigravity(
            &self.home,
            &self.group,
            &self.actor,
            &mut command,
            &self.env,
            cwd,
            fresh,
        );
        (launch, command)
    }

    fn record(&self) -> Record {
        terminal_conversation::read(&self.home, &self.group.group_id, "peer").expect("record")
    }

    /// The member's first message creates the conversation.
    fn talk(&self, id: &str) {
        let data = self.user.join(".gemini/antigravity-cli/conversations");
        std::fs::write(data.join(format!("{id}.db")), "").expect("conversation");
        let payload = json!({"product":"antigravity","conversation_id":id});
        let launch = self.record().launch_id;
        terminal_conversation::observe(&self.home, &self.group.group_id, "peer", &launch, &payload)
            .expect("observe");
    }

    fn noted(&self) -> Option<Vec<String>> {
        terminal_conversation::replaced(&self.home, &self.group.group_id, "peer")
            .map(|note| note.reasons)
    }
}

fn resumes(command: &[String]) -> Option<&str> {
    let at = command.iter().position(|arg| arg == "--conversation")?;
    Some(&command[at + 1])
}

#[test]
fn a_member_goes_on_with_its_conversation_until_a_new_session() {
    let f = Fixture::new();
    let (launch, command) = f.launch(&["agy"], &f.cwd, false);
    assert_eq!(resumes(&command), None);
    launch.started(&f.home, &f.group, &f.actor);
    // Nothing was said yet, so nothing is left behind either.
    let (launch, command) = f.launch(&["agy"], &f.cwd, false);
    assert_eq!(resumes(&command), None);
    launch.started(&f.home, &f.group, &f.actor);
    assert_eq!(f.noted(), None);

    f.talk(FIRST);
    assert!(saved(&f.home, &f.group, &f.actor));
    for _ in 0..2 {
        let (launch, command) = f.launch(&["agy", "--model", "m"], &f.cwd, false);
        assert_eq!(resumes(&command), Some(FIRST));
        launch.started(&f.home, &f.group, &f.actor);
        assert_eq!(f.noted(), None);
    }

    // A New Session that does not start keeps the conversation.
    let (launch, command) = f.launch(&["agy"], &f.cwd, true);
    assert_eq!(resumes(&command), None);
    launch.failed(&f.home);
    assert_eq!(f.record().conversation_id, FIRST);
    let (launch, _) = f.launch(&["agy"], &f.cwd, true);
    launch.started(&f.home, &f.group, &f.actor);
    assert_eq!(f.noted(), None, "the user asked for it");
    assert_eq!(f.record().conversation_id, "");
}

#[test]
fn the_user_learns_that_a_conversation_was_not_resumed() {
    let f = Fixture::new();
    let elsewhere = f.user.join("elsewhere");
    std::fs::create_dir(&elsewhere).expect("folder");
    f.launch(&["agy"], &f.cwd, false);
    f.talk(FIRST);
    let (launch, command) = f.launch(&["agy"], &elsewhere, false);
    assert_eq!(resumes(&command), None);
    launch.started(&f.home, &f.group, &f.actor);
    assert_eq!(f.noted(), Some(vec!["workspace".into()]));
    let fields = crate::ops::runtime_session::actor_fields(&f.home, &f.group.group_id, "peer");
    assert_eq!(
        fields["runtime_session_replaced_reasons"],
        json!(["workspace"])
    );

    f.talk(FIRST);
    let data = f.user.join(".gemini/antigravity-cli/conversations");
    std::fs::remove_file(data.join(format!("{FIRST}.db"))).expect("remove");
    let (launch, command) = f.launch(&["agy"], &elsewhere, false);
    assert_eq!(resumes(&command), None);
    launch.started(&f.home, &f.group, &f.actor);
    assert_eq!(f.noted(), Some(vec!["conversation_missing".into()]));
    let ledger = cccc_core::GroupStore::new(f.home.clone())
        .and_then(|store| store.ledger_path(&f.group.group_id))
        .expect("ledger");
    let notices = cccc_core::ledger::read_all(&ledger).expect("events");
    assert_eq!(
        notices.iter().filter(|e| e.kind == "system.notify").count(),
        2
    );
    let last = notices.iter().rfind(|e| e.kind == "system.notify");
    assert_eq!(
        last.expect("notice").data["message"],
        "peer started a new conversation. The saved one no longer exists."
    );
}

#[test]
fn a_conversation_the_command_names_wins() {
    let f = Fixture::new();
    f.launch(&["agy"], &f.cwd, false);
    f.talk(FIRST);
    for own in [
        "--continue",
        "-c",
        "--conversation=x",
        "-conversation=x",
        "-r=x",
    ] {
        let (launch, command) = f.launch(&["agy", own], &f.cwd, false);
        assert_eq!(resumes(&command), None, "{own}");
        assert!(launch.replaced.is_none());
        launch.failed(&f.home);
    }
    for other in [&["agy", "agentview"][..], &["my-agy"]] {
        let (_, command) = f.launch(other, &f.cwd, false);
        assert_eq!(command, other, "left as configured");
    }
}

#[test]
fn the_users_status_line_and_settings_keep_working() {
    let f = Fixture::new();
    let settings = |command: &[String]| -> Value {
        let at = command.iter().position(|arg| arg == "--settings").unwrap();
        serde_json::from_str(&command[at + 1]).expect("settings")
    };
    let (_, command) = f.launch(
        &["agy", "--settings", r#"{"a":1}"#, "--", "x"],
        &f.cwd,
        false,
    );
    assert_eq!(command.len(), 5);
    let merged = settings(&command);
    assert_eq!(merged["a"], 1);
    assert_eq!(merged["statusLine"]["stack_with_default"], true);
    let line = merged["statusLine"]["command"].as_str().unwrap();
    assert!(line.starts_with(r"'/opt/it'\''s/cccc' 'runtime' 'usage-statusline'"));
    assert!(line.contains(&format!(
        "'--antigravity-launch' '{}'",
        f.record().launch_id
    )));

    std::fs::write(
        f.user.join(".gemini/antigravity-cli/settings.json"),
        r#"{"statusLine":{"type":"command","command":"my line","padding":2}}"#,
    )
    .expect("settings");
    let (_, command) = f.launch(&["agy"], &f.cwd, false);
    let line = &settings(&command)["statusLine"];
    assert_eq!(line["padding"], 2);
    assert!(line.get("stack_with_default").is_none());
    assert!(
        line["command"]
            .as_str()
            .unwrap()
            .ends_with("'--forward' 'my line'")
    );

    let (_, command) = f.launch(&["agy", "--settings", "missing.json"], &f.cwd, false);
    assert_eq!(command, ["agy", "--settings", "missing.json"]);
}

#[test]
fn a_claude_member_goes_on_with_its_conversation() {
    let mut f = Fixture::new();
    f.actor.runtime = ActorRuntime::Claude;
    let config = f.user.join(".claude");
    let transcript = config.join("projects/work/sess-1.jsonl");
    std::fs::create_dir_all(transcript.parent().unwrap()).expect("projects");
    let observed = claude_pty_session::parse_statusline(
        &json!({"session_id":"sess-1","cwd":f.cwd,"transcript_path":transcript}),
        None,
        Some(&config),
    )
    .expect("observed");
    let generation = cccc_core::actors::generation_identity(&f.actor);
    let id = f.group.group_id.clone();
    claude_pty_session::record(&f.home, &id, "peer", &generation, observed).expect("record");
    let session = claude(&f.home, &f.group, &f.actor).expect("session");
    let command = vec!["claude".to_owned()];
    // Named by Claude at launch, before anything was said.
    assert!(!saved(&f.home, &f.group, &f.actor));
    assert_eq!(claude_left(&session, &command, &f.user), None);
    std::fs::write(&transcript, "{}\n").expect("transcript");
    assert!(saved(&f.home, &f.group, &f.actor));
    assert_eq!(claude_left(&session, &command, &f.user), Some("workspace"));

    // Once it ran under another runtime, a switch back begins a new conversation.
    f.actor.runtime = ActorRuntime::Antigravity;
    forget_others(&f.home, &id, &f.actor, true);
    f.actor.runtime = ActorRuntime::Claude;
    assert!(claude(&f.home, &f.group, &f.actor).is_none());
}
