use super::{actor_account_scope, fingerprint, observe_managed_message};
use cccc_contracts::{Actor, ActorRuntime, DaemonRequest};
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
        None,
        &notification
    ));
    assert!(!observe_managed_message(
        &home,
        &group.group_id,
        "codex-1",
        None,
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
    actor.runtime = ActorRuntime::Claude;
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

#[test]
fn mismatched_runtime_hides_stale_usage_and_actor_update_removes_old_record() {
    let (temp, home, mut group) = fixture(&["testagy"]);
    let codex_home = temp.path().join("codex-home");
    std::fs::create_dir_all(&codex_home).expect("codex home");
    group.actors[0].runtime = ActorRuntime::Codex;
    group.actors[0].env.insert(
        "CODEX_HOME".into(),
        codex_home.to_string_lossy().into_owned(),
    );
    let store = GroupStore::new(home.clone()).expect("store");
    store.save(&group).expect("save");

    let scope = actor_account_scope(
        &home,
        &group.group_id,
        &group.actors[0],
        ActorRuntime::Codex,
    );
    assert!(observe_managed_message(
        &home,
        &group.group_id,
        "testagy",
        scope.as_deref(),
        &json!({
            "method": "account/rateLimits/updated",
            "params": {"rateLimits": {
                "limitId": "codex",
                "primary": {"usedPercent": 94, "windowDurationMins": 10080, "resetsAt": 4_102_444_800_i64},
                "planType": "pro"
            }}
        }),
    ));
    assert_eq!(
        listed(&home, &group)[0]["usage_limits"]["windows"][0]["used_percent"],
        94.0
    );

    // 即使磁盘上仍遗留旧 Codex 文件，只要 runtime 已不是 Codex，读取侧立即返回 null。
    group.actors[0].runtime = ActorRuntime::Antigravity;
    store.save(&group).expect("save antigravity");
    assert_eq!(listed(&home, &group)[0]["usage_limits"], Value::Null);
    assert!(usage_limits::read(&home, &group.group_id, "testagy").is_some());

    // 切回 Codex 再通过 actor_update 切换到 Antigravity，旧 per-actor 文件也会被直接清理。
    group.actors[0].runtime = ActorRuntime::Codex;
    group.actors[0].enabled = false;
    store.save(&group).expect("save codex disabled");
    let request = DaemonRequest {
        v: 1,
        op: "actor_update".into(),
        args: serde_json::from_value(json!({
            "group_id": group.group_id,
            "actor_id": "testagy",
            "patch": {"runtime": "antigravity"}
        }))
        .expect("args"),
    };
    let response = crate::dispatch::dispatch(&home, &request);
    assert!(response.ok, "actor_update failed: {:?}", response.error);
    assert_eq!(usage_limits::read(&home, &group.group_id, "testagy"), None);
}

#[test]
fn same_account_members_share_latest_usage_across_groups_while_isolated_configs_and_remote_sessions_do_not()
 {
    let (temp, home, mut group_a) = fixture(&[]);
    let store = GroupStore::new(home.clone()).expect("store");
    let mut group_b = store.create("group-b", "").expect("group b");

    let shared_codex_home = temp.path().join("codex-shared");
    let other_codex_home = temp.path().join("codex-other");
    std::fs::create_dir_all(&shared_codex_home).expect("shared");
    std::fs::create_dir_all(&other_codex_home).expect("other");

    let mut codex_a = Actor::new("codex-a");
    codex_a.runtime = ActorRuntime::Codex;
    codex_a.env.insert(
        "CODEX_HOME".into(),
        shared_codex_home.to_string_lossy().into_owned(),
    );

    let mut codex_isolated = Actor::new("codex-isolated");
    codex_isolated.runtime = ActorRuntime::Codex;
    codex_isolated.env.insert(
        "CODEX_HOME".into(),
        other_codex_home.to_string_lossy().into_owned(),
    );

    let mut codex_remote = Actor::new("codex-remote");
    codex_remote.runtime = ActorRuntime::Codex;
    codex_remote.external_session_id = "remote:node-1:codex:sess-1".into();

    group_a
        .actors
        .extend([codex_a.clone(), codex_isolated, codex_remote]);
    store.save(&group_a).expect("save group a");

    let mut codex_b = Actor::new("codex-b");
    codex_b.runtime = ActorRuntime::Codex;
    codex_b.env.insert(
        "CODEX_HOME".into(),
        shared_codex_home.to_string_lossy().into_owned(),
    );
    group_b.actors.push(codex_b);
    store.save(&group_b).expect("save group b");

    let shared_scope = actor_account_scope(&home, &group_a.group_id, &codex_a, ActorRuntime::Codex);
    assert!(shared_scope.is_some());
    assert!(observe_managed_message(
        &home,
        &group_a.group_id,
        "codex-a",
        shared_scope.as_deref(),
        &json!({
            "method": "account/rateLimits/updated",
            "params": {"rateLimits": {
                "limitId": "codex",
                "primary": {"usedPercent": 99, "windowDurationMins": 10080, "resetsAt": 4_102_444_800_i64},
                "planType": "pro"
            }}
        }),
    ));

    let rows_a = listed(&home, &group_a);
    let rows_b = listed(&home, &group_b);
    assert_eq!(
        rows_a[0]["usage_limits"]["windows"][0]["used_percent"],
        99.0
    );
    assert_eq!(
        rows_b[0]["usage_limits"]["windows"][0]["used_percent"], 99.0,
        "同机同 CODEX_HOME 的跨群成员应共享最新额度"
    );
    assert_eq!(
        rows_a[1]["usage_limits"],
        Value::Null,
        "不同 CODEX_HOME 的成员不得串用额度"
    );
    assert_eq!(
        rows_a[2]["usage_limits"],
        Value::Null,
        "远端设备上的外部会话不得套用本机共享额度"
    );
}

#[test]
fn fingerprint_changes_when_window_becomes_stale_or_clears() {
    let fresh = json!({
        "source": "claude_statusline",
        "plan": null,
        "updated_at": "2026-12-24T02:00:00Z",
        "windows": [{"id": "five_hour", "used_percent": 100.0, "reached": true, "stale": false}]
    });
    let stale = json!({
        "source": "claude_statusline",
        "plan": null,
        "updated_at": "2026-12-24T02:00:00Z",
        "windows": [{"id": "five_hour", "used_percent": 100.0, "reached": false, "stale": true}]
    });
    assert_ne!(fingerprint(&fresh), fingerprint(&stale));
    assert_eq!(fingerprint(&Value::Null), "");
}

#[test]
fn a_linked_profile_decides_the_account_over_dormant_private_values() {
    let (temp, home, mut group) = fixture(&["member"]);
    let dir = |name: &str| {
        let dir = temp.path().join(name);
        std::fs::create_dir_all(&dir).expect("config dir");
        dir.to_string_lossy().into_owned()
    };
    let (own, linked) = (dir("own"), dir("linked"));
    let store = cccc_core::profiles::ProfileStore::new(home.clone()).expect("profiles");
    let profile = store
        .upsert(
            json!({"name": "Linked", "runtime": "codex"})
                .as_object()
                .expect("profile object")
                .clone(),
            None,
        )
        .expect("profile");
    let profile_id = profile["id"].as_str().expect("id").to_owned();
    store
        .replace_secrets(
            &profile_id,
            std::collections::BTreeMap::from([("CODEX_HOME".to_owned(), linked.clone())]),
        )
        .expect("profile environment");
    crate::ops::actor_secrets::replace(
        &home,
        &group.group_id,
        "member",
        std::collections::BTreeMap::from([("CODEX_HOME".to_owned(), own)]),
    )
    .expect("dormant values");
    group.actors[0].profile_id = profile_id;

    let expected = usage_limits::account_scope_key_from_dir(
        ActorRuntime::Codex,
        std::path::Path::new(&linked),
        None,
    );
    assert!(expected.is_some());
    assert_eq!(
        actor_account_scope(
            &home,
            &group.group_id,
            &group.actors[0],
            ActorRuntime::Codex
        ),
        expected
    );
}
