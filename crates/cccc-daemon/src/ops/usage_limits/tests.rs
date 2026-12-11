use super::observe_managed_message;
use cccc_contracts::{Actor, DaemonRequest};
use cccc_core::{GroupDoc, GroupStore, HomeLayout, usage_limits};
use serde_json::{Map, Value, json};

fn fixture(actor_ids: &[&str]) -> (tempfile::TempDir, HomeLayout, GroupDoc) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group = store.create("usage", "").expect("group");
    for id in actor_ids {
        group.actors.push(Actor::new(*id));
    }
    store.save(&group).expect("save");
    (temp, home, group)
}

fn listed(home: &HomeLayout, group: &GroupDoc) -> Vec<Value> {
    let request = DaemonRequest {
        v: 1,
        op: "actor_list".into(),
        args: Map::new(),
    };
    super::super::actor_listing::list(home, group, &request).expect("actor_list")
}

#[test]
fn codex_rate_limit_notifications_reach_actor_list_for_that_actor_only() {
    let (_temp, home, group) = fixture(&["codex-1", "other"]);
    let notification = json!({
        "method": "account/rateLimits/updated",
        "params": {"rateLimits": {
            "limitId": "codex",
            "primary": {"usedPercent": 62, "windowDurationMins": 10080, "resetsAt": 4_102_444_800_i64},
            "secondary": null,
            "planType": "pro"
        }}
    });
    assert!(observe_managed_message(
        &home,
        &group.group_id,
        "codex-1",
        &notification
    ));
    assert!(!observe_managed_message(
        &home,
        &group.group_id,
        "codex-1",
        &json!({"method":"turn/completed","params":{}})
    ));

    let actors = listed(&home, &group);
    let usage = &actors[0]["usage_limits"];
    assert_eq!(usage["source"], "codex_app_server");
    assert_eq!(usage["plan"], "pro");
    assert_eq!(usage["windows"][0]["id"], "seven_day");
    assert_eq!(usage["windows"][0]["label_key"], "seven_day");
    assert_eq!(usage["windows"][0]["used_percent"], 62.0);
    assert_eq!(usage["windows"][0]["resets_at"], "2100-01-01T00:00:00Z");
    assert_eq!(usage["windows"][0]["reached"], false);
    assert_eq!(usage["windows"][0]["stale"], false);
    assert!(usage["updated_at"].is_string());
    // A member whose runtime never reported has no usage, not a guess.
    assert!(
        actors[1]
            .as_object()
            .expect("row")
            .contains_key("usage_limits")
    );
    assert_eq!(actors[1]["usage_limits"], Value::Null);
}

#[cfg(unix)]
#[test]
fn a_new_usage_report_publishes_actor_activity_without_a_state_change() {
    use cccc_contracts::RunnerKind;
    use cccc_core::ledger;
    use std::collections::BTreeMap;

    let (temp, home, mut group) = fixture(&[]);
    let store = GroupStore::new(home.clone()).expect("store");
    let mut actor = Actor::new("peer");
    actor.runner = RunnerKind::Pty;
    group.actors.push(actor);
    store.save(&group).expect("save");
    cccc_runtime::start(cccc_runtime::LaunchSpec {
        group_id: group.group_id.clone(),
        actor_id: "peer".into(),
        runner: RunnerKind::Pty,
        command: vec!["sh".into(), "-c".into(), "sleep 5".into()],
        cwd: temp.path().into(),
        env: BTreeMap::new(),
        cols: 80,
        rows: 24,
    })
    .expect("runtime");
    let mut publisher = super::super::actor_activity::Publisher::default();
    publisher.tick(&home).expect("initial tick");
    publisher.tick(&home).expect("unchanged tick");
    let report = usage_limits::claude_statusline::parse(
        &json!({"rate_limits":{"five_hour":{"used_percentage":100}}}),
    )
    .expect("report");
    usage_limits::record_now(&home, &group.group_id, "peer", report).expect("record");
    publisher.tick(&home).expect("usage tick");
    publisher.tick(&home).expect("stable tick");
    let _ = cccc_runtime::stop(&group.group_id, "peer");

    let events = ledger::read_all(&store.ledger_path(&group.group_id).expect("ledger"))
        .expect("events")
        .into_iter()
        .filter(|event| event.kind == "actor.activity")
        .collect::<Vec<_>>();
    assert_eq!(
        events.len(),
        2,
        "one initial snapshot, one for the new report"
    );
    assert_eq!(events[0].data["actors"][0]["usage_limits"], Value::Null);
    let usage = &events[1].data["actors"][0]["usage_limits"];
    assert_eq!(usage["source"], "claude_statusline");
    assert_eq!(usage["windows"][0]["reached"], true);
}

mod terminal_claude {
    use super::super::claude_statusline::inject_terminal_settings;
    use serde_json::Value;
    use std::collections::BTreeMap;

    fn environment(config_dir: &std::path::Path) -> BTreeMap<String, String> {
        [
            ("CCCC_CLI", "/fixture/cccc"),
            ("CCCC_HOME", "/fixture/home"),
            ("CCCC_GROUP_ID", "g_fixture"),
            ("CCCC_ACTOR_ID", "claude-1"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .chain([(
            "CLAUDE_CONFIG_DIR".to_owned(),
            config_dir.to_string_lossy().into_owned(),
        )])
        .collect()
    }

    fn status_command(settings: &str) -> String {
        let settings: Value = serde_json::from_str(settings).expect("settings JSON");
        assert_eq!(settings["statusLine"]["type"], "command");
        settings["statusLine"]["command"]
            .as_str()
            .expect("command")
            .to_owned()
    }

    #[test]
    fn a_terminal_claude_member_records_usage_through_launch_only_settings() {
        let temp = tempfile::tempdir().expect("tempdir");
        let env = environment(temp.path());
        let mut command: Vec<String> = ["claude", "--mcp-config", "{}", "--", "hi"]
            .map(String::from)
            .into();
        inject_terminal_settings(&mut command, &env, temp.path());
        assert_eq!(&command[..3], ["claude", "--mcp-config", "{}"]);
        assert_eq!(command[3], "--settings");
        assert_eq!(&command[5..], ["--", "hi"]);
        let line = status_command(&command[4]);
        assert!(line.contains("'runtime' 'usage-statusline'"));
        assert!(line.contains("'--actor' 'claude-1'"));
        assert!(!line.contains("--forward"));
    }

    #[test]
    fn the_users_settings_and_status_line_are_kept() {
        let temp = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            temp.path().join("settings.json"),
            r#"{"statusLine":{"type":"command","command":"my-line","padding":1}}"#,
        )
        .expect("user settings");
        let env = environment(temp.path());
        let mut inline: Vec<String> = ["claude", "--settings", r#"{"model":"opus"}"#]
            .map(String::from)
            .into();
        inject_terminal_settings(&mut inline, &env, temp.path());
        assert_eq!(
            inline.len(),
            3,
            "the given --settings is merged, not repeated"
        );
        let merged: Value = serde_json::from_str(&inline[2]).expect("merged");
        assert_eq!(merged["model"], "opus");
        assert_eq!(merged["statusLine"]["padding"], 1);
        assert!(status_command(&inline[2]).contains("'--forward' 'my-line'"));

        std::fs::write(temp.path().join("launch.json"), r#"{"model":"sonnet"}"#)
            .expect("settings file");
        let mut file: Vec<String> = ["claude", "--settings=launch.json"]
            .map(String::from)
            .into();
        inject_terminal_settings(&mut file, &env, temp.path());
        let merged = file[1].strip_prefix("--settings=").expect("same form");
        assert_eq!(
            serde_json::from_str::<Value>(merged).expect("merged")["model"],
            "sonnet"
        );

        // Settings that cannot be read leave the launch exactly as configured.
        let mut missing: Vec<String> = ["claude", "--settings", "missing.json"]
            .map(String::from)
            .into();
        inject_terminal_settings(&mut missing, &env, temp.path());
        assert_eq!(missing, ["claude", "--settings", "missing.json"]);
    }
}
