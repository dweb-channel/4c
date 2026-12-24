//! 备用 Runtime Profile 切换（`actor_fallback_switch`）完整测试：
//! 覆盖寄存主配置、私有环境变量无损还原、备用进程隔离、Profile 主配置更新/缺失、
//! 只读保护、权限、Profile 引用与强删保护、永久切换清理、脱敏（group_show/事件/导出复制）、
//! 成员删除清理，以及停机失败、启动失败与写入后崩溃/重启恢复。
use super::*;
use cccc_contracts::{ActorRuntime, ActorSubmit, RuntimeMode};
use cccc_core::fallback_primaries;
use cccc_core::profiles::ProfileStore;
use std::collections::BTreeMap;

fn upsert_profile(
    home: &HomeLayout,
    id: &str,
    runtime: &str,
    command: &[&str],
    scope: &str,
    owner_id: &str,
    secrets: BTreeMap<String, String>,
) -> Value {
    let store = ProfileStore::new(home.clone()).expect("profile store");
    let mut map = serde_json::Map::new();
    map.insert("id".into(), json!(id));
    map.insert("name".into(), json!(format!("Profile {id}")));
    map.insert("scope".into(), json!(scope));
    map.insert("owner_id".into(), json!(owner_id));
    map.insert("runtime".into(), json!(runtime));
    map.insert("command".into(), json!(command));
    let saved = store.upsert(map, None).expect("upsert profile");
    if !secrets.is_empty() {
        store
            .replace_secrets_ref(id, scope, owner_id, secrets)
            .expect("profile secrets");
    }
    saved
}

fn configure_custom_claude_primary(fixture: &Fixture) -> Actor {
    let update = fixture.request(
        "actor_update",
        json!({
            "actor_id": "x",
            "patch": {
                "runtime": "claude",
                "command": ["claude", "--model", "opus"],
                "env": {
                    "PRIMARY_PUBLIC_TOKEN": "top-secret-public-marker",
                    "PRIMARY_REGION": "us-east"
                },
                "submit": "newline",
            }
        }),
    );
    assert!(update.ok, "setup primary: {:?}", update.error);
    actor_secrets::replace(
        &fixture.home,
        &fixture.group_id,
        "x",
        BTreeMap::from([
            ("PRIMARY_API_KEY".into(), "sk-primary-123".into()),
            ("SHARED_KEY".into(), "from-primary".into()),
        ]),
    )
    .expect("set primary private env");
    fixture.actor()
}

#[test]
fn custom_primary_with_private_env_switches_to_fallback_and_restores_verbatim() {
    let fixture = Fixture::new();
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
        &["agy", "--fallback"],
        "global",
        "",
        BTreeMap::from([
            ("FALLBACK_API_KEY".into(), "fb-key-999".into()),
            ("SHARED_KEY".into(), "from-fallback".into()),
        ]),
    );
    let _ = configure_custom_claude_primary(&fixture);
    let bind = fixture.request(
        "actor_update",
        json!({
            "actor_id": "x",
            "patch": {
                "fallback_profile_id": "fb-agy",
                "fallback_profile_scope": "global",
                "fallback_profile_owner": "",
            }
        }),
    );
    assert!(bind.ok, "bind fallback: {:?}", bind.error);
    let primary_before = fixture.actor();

    // 切至备用（start=false，验证不启动进程时也能完整提交和切换）。
    let switched = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": true, "start": false}),
    );
    assert!(switched.ok, "activate fallback: {:?}", switched.error);
    assert_eq!(switched.result["switched"], json!(true));
    assert_eq!(switched.result["fallback_active"], json!(true));
    assert_eq!(switched.result["completion"], json!("done"));
    assert_eq!(switched.result["started"], json!(false));
    assert_eq!(switched.result["start"], json!("stopped"));
    assert_eq!(switched.result["actor"]["runtime"], json!("antigravity"));
    assert_eq!(switched.result["actor"]["fallback_active"], json!(true));
    assert_eq!(switched.result["actor"]["primary_runtime"], json!("claude"));

    let during = fixture.actor();
    assert_eq!(during.runtime, ActorRuntime::Antigravity);
    assert_eq!(during.profile_id, "fb-agy");
    assert_eq!(during.command, vec!["agy", "--fallback"]);
    assert!(during.env.is_empty());
    assert!(fallback_primaries::is_active(&fixture.group(), &during));

    // 备用进程只能拿到备用 Profile 的环境变量，拿不到主配置的公开 env 和私有 env。
    let effective_during =
        actor_secrets::effective_values(&fixture.home, &fixture.group_id, &during)
            .expect("effective env in fallback");
    assert_eq!(
        effective_during.get("FALLBACK_API_KEY").map(String::as_str),
        Some("fb-key-999")
    );
    assert_eq!(
        effective_during.get("SHARED_KEY").map(String::as_str),
        Some("from-fallback")
    );
    assert!(!effective_during.contains_key("PRIMARY_PUBLIC_TOKEN"));
    assert!(!effective_during.contains_key("PRIMARY_API_KEY"));

    // 私有环境变量文件原地保留，没有被删除或改写。
    let raw_private =
        actor_secrets::values(&fixture.home, &fixture.group_id, "x").expect("stored private env");
    assert_eq!(
        raw_private.get("PRIMARY_API_KEY").map(String::as_str),
        Some("sk-primary-123")
    );

    // 再次请求 active=true 是幂等的，不得覆盖已寄存的主配置。
    let idempotent = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": true, "start": false}),
    );
    assert!(idempotent.ok, "idempotent activate: {:?}", idempotent.error);
    assert_eq!(idempotent.result["switched"], json!(false));
    assert_eq!(idempotent.result["fallback_active"], json!(true));
    assert_eq!(
        fallback_primaries::for_actor(&fixture.group(), &fixture.actor())
            .expect("stashed primary still Claude")
            .runtime,
        ActorRuntime::Claude
    );

    // 切回主配置，逐字段还原，私有环境变量重新生效。
    let restored = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": false, "start": false}),
    );
    assert!(restored.ok, "restore primary: {:?}", restored.error);
    assert_eq!(restored.result["switched"], json!(true));
    assert_eq!(restored.result["fallback_active"], json!(false));
    assert_eq!(restored.result["actor"]["runtime"], json!("claude"));
    assert_eq!(restored.result["actor"]["fallback_active"], json!(false));
    assert!(restored.result["actor"].get("primary_runtime").is_none());

    let after = fixture.actor();
    assert_eq!(after.runtime, primary_before.runtime);
    assert_eq!(after.runtime_mode, primary_before.runtime_mode);
    assert_eq!(after.runner, primary_before.runner);
    assert_eq!(after.submit, primary_before.submit);
    assert_eq!(after.command, primary_before.command);
    assert_eq!(after.env, primary_before.env);
    assert_eq!(after.profile_id, primary_before.profile_id);
    assert_eq!(after.profile_scope, primary_before.profile_scope);
    assert_eq!(after.profile_owner, primary_before.profile_owner);
    assert_eq!(after.fallback_profile_id, "fb-agy");
    assert!(!fallback_primaries::is_active(&fixture.group(), &after));
    assert!(fallback_primaries::records(&fixture.group()).is_empty());

    let effective_after = actor_secrets::effective_values(&fixture.home, &fixture.group_id, &after)
        .expect("effective env after restore");
    assert_eq!(
        effective_after
            .get("PRIMARY_PUBLIC_TOKEN")
            .map(String::as_str),
        Some("top-secret-public-marker")
    );
    assert_eq!(
        effective_after.get("PRIMARY_API_KEY").map(String::as_str),
        Some("sk-primary-123")
    );
    assert_eq!(
        effective_after.get("SHARED_KEY").map(String::as_str),
        Some("from-primary")
    );
    assert!(!effective_after.contains_key("FALLBACK_API_KEY"));
}

#[test]
fn profile_primary_relinks_latest_revision_and_refuses_when_missing() {
    let fixture = Fixture::new();
    upsert_profile(
        &fixture.home,
        "p-claude",
        "claude",
        &["claude", "--v1"],
        "global",
        "",
        BTreeMap::from([("CLAUDE_KEY".into(), "v1".into())]),
    );
    upsert_profile(
        &fixture.home,
        "p-agy",
        "antigravity",
        &["agy", "--fb"],
        "global",
        "",
        BTreeMap::new(),
    );
    let linked = fixture.request(
        "actor_update",
        json!({
            "actor_id": "x",
            "profile_id": "p-claude",
            "patch": {
                "fallback_profile_id": "p-agy",
            }
        }),
    );
    assert!(linked.ok, "link primary + fallback: {:?}", linked.error);
    assert_eq!(fixture.actor().command, vec!["claude", "--v1"]);

    // 切至备用，然后修改主 Profile（revision 递增，命令变为 --v2）。
    let activated = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": true, "start": false}),
    );
    assert!(activated.ok, "{:?}", activated.error);

    upsert_profile(
        &fixture.home,
        "p-claude",
        "claude",
        &["claude", "--v2"],
        "global",
        "",
        BTreeMap::from([("CLAUDE_KEY".into(), "v2".into())]),
    );

    // 切回主配置应按最新 revision 重新 link。
    let restored = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": false, "start": false}),
    );
    assert!(restored.ok, "{:?}", restored.error);
    let actor = fixture.actor();
    assert_eq!(actor.runtime, ActorRuntime::Claude);
    assert_eq!(actor.profile_id, "p-claude");
    assert_eq!(actor.command, vec!["claude", "--v2"]);
    assert_eq!(actor.profile_revision_applied, 2);

    // 再次切至备用，模拟主 Profile 意外从存储文件消失。
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": true, "start": false}),
            )
            .ok
    );
    let profiles_path = fixture
        .home
        .root()
        .join("state/actor_profiles/profiles.json");
    let mut doc: Value = cccc_core::fs::read_json(&profiles_path).expect("profiles doc");
    doc["profiles"]
        .as_object_mut()
        .expect("profiles map")
        .retain(|_, value| value["id"] != "p-claude");
    cccc_core::fs::write_json(&profiles_path, &doc).expect("write profiles doc");

    let missing = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": false, "start": false}),
    );
    assert_eq!(code(missing), "fallback_primary_unavailable");
    // 成员保持备用态且寄存记录未被破坏。
    assert_eq!(fixture.actor().runtime, ActorRuntime::Antigravity);
    assert!(fallback_primaries::is_active(
        &fixture.group(),
        &fixture.actor()
    ));
}

#[test]
fn fallback_validation_enforces_different_runtime_and_managed_non_web_model() {
    let fixture = Fixture::new();
    upsert_profile(
        &fixture.home,
        "same-codex",
        "codex",
        &["codex"],
        "global",
        "",
        BTreeMap::new(),
    );
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
        &["agy"],
        "global",
        "",
        BTreeMap::new(),
    );
    upsert_profile(
        &fixture.home,
        "web-prof",
        "web_model",
        &[],
        "global",
        "",
        BTreeMap::new(),
    );

    // 未配备用时切换 -> fallback_not_configured。
    assert_eq!(
        code(fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": true, "start": false}),
        )),
        "fallback_not_configured"
    );

    // 同运行时配置 -> fallback_same_runtime（actor_update 和 actor_add）。
    assert_eq!(
        code(fixture.request(
            "actor_update",
            json!({"actor_id": "x", "patch": {"fallback_profile_id": "same-codex"}}),
        )),
        "fallback_same_runtime"
    );
    assert_eq!(
        code(fixture.request(
            "actor_add",
            json!({
                "actor_id": "same-member",
                "runtime": "codex",
                "fallback_profile_id": "same-codex",
            }),
        )),
        "fallback_same_runtime"
    );

    // Web Model 成员不能配备用，Web Model Profile 也不能当备用。
    assert_eq!(
        code(fixture.request(
            "actor_add",
            json!({
                "actor_id": "web-member",
                "runtime": "web_model",
                "fallback_profile_id": "fb-agy",
            }),
        )),
        "invalid_args"
    );
    assert_eq!(
        code(fixture.request(
            "actor_update",
            json!({"actor_id": "x", "patch": {"fallback_profile_id": "web-prof"}}),
        )),
        "invalid_args"
    );

    // 配置时不同运行时，后续备用 Profile 被改回同运行时 -> 激活时拦下 fallback_same_runtime。
    assert!(
        fixture
            .request(
                "actor_update",
                json!({"actor_id": "x", "patch": {"fallback_profile_id": "fb-agy"}}),
            )
            .ok
    );
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "codex",
        &["codex"],
        "global",
        "",
        BTreeMap::new(),
    );
    assert_eq!(
        code(fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": true, "start": false}),
        )),
        "fallback_same_runtime"
    );

    // 原生会话成员不能配备用。
    let source = fixture.source("native-fb", true);
    fixture.switch(native_target(&source));
    assert_eq!(
        code(fixture.request(
            "actor_update",
            json!({"actor_id": "x", "patch": {"fallback_profile_id": "same-codex"}}),
        )),
        "external_session_owned"
    );
}

#[test]
fn fallback_active_locks_runtime_profile_and_private_env_while_allowing_metadata() {
    let fixture = Fixture::new();
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
        &["agy"],
        "global",
        "",
        BTreeMap::new(),
    );
    upsert_profile(
        &fixture.home,
        "other-claude",
        "claude",
        &["claude"],
        "global",
        "",
        BTreeMap::new(),
    );
    assert!(
        fixture
            .request(
                "actor_update",
                json!({"actor_id": "x", "patch": {"fallback_profile_id": "fb-agy"}}),
            )
            .ok
    );
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": true, "start": false}),
            )
            .ok
    );

    // 所有运行配置 / Profile / 备用 Profile 修改都优先返回 fallback_active。
    for args in [
        json!({"actor_id": "x", "patch": {"runtime": "claude"}}),
        json!({"actor_id": "x", "patch": {"command": ["other"]}}),
        json!({"actor_id": "x", "patch": {"env": {"A": "1"}}}),
        json!({"actor_id": "x", "patch": {"submit": "newline"}}),
        json!({"actor_id": "x", "profile_id": "other-claude", "patch": {}}),
        json!({"actor_id": "x", "profile_action": "convert_to_custom", "patch": {}}),
        json!({"actor_id": "x", "patch": {"fallback_profile_id": ""}}),
        // 即使改成与当前相同的备用 Profile，也先返回 fallback_active 而非 fallback_same_runtime。
        json!({"actor_id": "x", "patch": {"fallback_profile_id": "fb-agy"}}),
    ] {
        assert_eq!(
            code(fixture.request("actor_update", args.clone())),
            "fallback_active",
            "expected fallback_active for {args}"
        );
    }

    // 私有环境变量写操作优先返回 fallback_active。
    assert_eq!(
        code(fixture.request(
            "actor_env_private_update",
            json!({"actor_id": "x", "set": {"K": "V"}}),
        )),
        "fallback_active"
    );

    // 标题、模型声明、工作目录等非运行元数据照常可改可保存。
    let meta = fixture.request(
        "actor_update",
        json!({
            "actor_id": "x",
            "patch": {
                "title": "Renamed During Fallback",
                "model_label": "opus-4",
                "default_scope_key": "",
            }
        }),
    );
    assert!(meta.ok, "metadata edit in fallback: {:?}", meta.error);
    assert_eq!(
        meta.result["actor"]["title"],
        json!("Renamed During Fallback")
    );
    assert_eq!(meta.result["actor"]["fallback_active"], json!(true));
    assert_eq!(meta.result["actor"]["primary_runtime"], json!("codex"));

    // 切回主配置后，备用态改过的标题和模型声明依然保留。
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": false, "start": false}),
            )
            .ok
    );
    let restored = fixture.actor();
    assert_eq!(restored.title, "Renamed During Fallback");
    assert_eq!(restored.model_label, "opus-4");
}

#[test]
fn fallback_requires_admin_and_profile_link_permission() {
    let fixture = Fixture::new();
    upsert_profile(
        &fixture.home,
        "alice-agy",
        "antigravity",
        &["agy"],
        "user",
        "alice",
        BTreeMap::from([("ALICE_SECRET".into(), "only-alice".into())]),
    );
    upsert_profile(
        &fixture.home,
        "global-agy",
        "antigravity",
        &["agy"],
        "global",
        "",
        BTreeMap::new(),
    );

    // bob 无权读取 alice 的私有 Profile：配置为备用必须被拒绝。
    let denied_bind = fixture.request(
        "actor_update",
        json!({
            "actor_id": "x",
            "caller_id": "bob",
            "is_admin": false,
            "patch": {
                "fallback_profile_id": "alice-agy",
                "fallback_profile_scope": "user",
                "fallback_profile_owner": "alice",
            }
        }),
    );
    assert_eq!(code(denied_bind), "permission_denied");

    // 管理员可以配置 global-agy，但非管理员和云连接器不能调用 actor_fallback_switch。
    assert!(
        fixture
            .request(
                "actor_update",
                json!({"actor_id": "x", "patch": {"fallback_profile_id": "global-agy"}}),
            )
            .ok
    );
    assert_eq!(
        code(fixture.request(
            "actor_fallback_switch",
            json!({
                "actor_id": "x",
                "active": true,
                "start": false,
                "caller_id": "bob",
                "is_admin": false,
            }),
        )),
        "permission_denied"
    );
    assert_eq!(
        code(fixture.request(
            "actor_fallback_switch",
            json!({
                "actor_id": "x",
                "active": true,
                "start": false,
                "_cccc_web_binding": true,
            }),
        )),
        "permission_denied"
    );
}

#[test]
fn profile_usage_counts_fallback_and_stashed_primary_and_blocks_force_detach_when_active() {
    let fixture = Fixture::new();
    upsert_profile(
        &fixture.home,
        "p-primary",
        "claude",
        &["claude"],
        "global",
        "",
        BTreeMap::new(),
    );
    upsert_profile(
        &fixture.home,
        "p-fallback",
        "antigravity",
        &["agy"],
        "global",
        "",
        BTreeMap::new(),
    );
    assert!(
        fixture
            .request(
                "actor_update",
                json!({
                    "actor_id": "x",
                    "profile_id": "p-primary",
                    "patch": {"fallback_profile_id": "p-fallback"}
                }),
            )
            .ok
    );

    // 非备用态：usage_ref 计入备用引用；不带 force_detach 删除被拒。
    let profiles = ProfileStore::new(fixture.home.clone()).expect("profiles");
    let fallback_usage = profiles.usage("p-fallback").expect("usage");
    assert_eq!(fallback_usage.len(), 1);
    assert_eq!(fallback_usage[0]["role"], json!("fallback"));
    assert_eq!(
        code(fixture.request("actor_profile_delete", json!({"profile_id": "p-fallback"}))),
        "profile_in_use"
    );

    // 切至备用态：备用 Profile 和寄存的主 Profile 均计入 usage_ref，且两者均禁止删除（含 force_detach）。
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": true, "start": false}),
            )
            .ok
    );
    let active_fb_usage = profiles.usage("p-fallback").expect("usage fallback");
    assert_eq!(active_fb_usage.len(), 1);
    assert_eq!(active_fb_usage[0]["role"], json!("fallback"));
    assert_eq!(active_fb_usage[0]["fallback_active"], json!(true));

    let stashed_usage = profiles.usage("p-primary").expect("usage stashed primary");
    assert_eq!(stashed_usage.len(), 1);
    assert_eq!(stashed_usage[0]["role"], json!("stashed_primary"));
    assert_eq!(stashed_usage[0]["fallback_active"], json!(true));

    for pid in ["p-fallback", "p-primary"] {
        assert_eq!(
            code(fixture.request(
                "actor_profile_delete",
                json!({"profile_id": pid, "force_detach": true}),
            )),
            "fallback_active",
            "active fallback must block force_detach for {pid}"
        );
    }

    // 切回主配置后，对未激活的备用 Profile 执行 force_detach 只清除备用位，不动主配置。
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": false, "start": false}),
            )
            .ok
    );
    let deleted = fixture.request(
        "actor_profile_delete",
        json!({"profile_id": "p-fallback", "force_detach": true}),
    );
    assert!(
        deleted.ok,
        "force detach idle fallback: {:?}",
        deleted.error
    );
    let actor = fixture.actor();
    assert_eq!(actor.profile_id, "p-primary");
    assert!(actor.fallback_profile_id.is_empty());
}

#[test]
fn permanent_runtime_switch_in_fallback_drops_stash_and_clears_private_env() {
    let fixture = Fixture::new();
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
        &["agy"],
        "global",
        "",
        BTreeMap::new(),
    );
    let other = upsert_profile(
        &fixture.home,
        "perm-codex",
        "codex",
        &["codex"],
        "global",
        "",
        BTreeMap::new(),
    );
    configure_custom_claude_primary(&fixture);
    assert!(
        fixture
            .request(
                "actor_update",
                json!({"actor_id": "x", "patch": {"fallback_profile_id": "fb-agy"}}),
            )
            .ok
    );
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": true, "start": false}),
            )
            .ok
    );
    assert!(!fixture.private_keys().is_empty());

    // 在备用态下执行普通永久切换（即使目标也是 Profile），应清除寄存记录和主配置的私有环境变量。
    fixture.switch(json!({
        "kind": "managed",
        "profile_id": "perm-codex",
        "expected_profile_revision": other["revision"],
        "start": false,
    }));

    assert!(!fallback_primaries::is_active(
        &fixture.group(),
        &fixture.actor()
    ));
    assert!(fallback_primaries::records(&fixture.group()).is_empty());
    assert!(
        fixture.private_keys().is_empty(),
        "permanent switch from fallback must clear primary private env"
    );
}

#[test]
fn redacts_stashed_env_from_group_show_actor_list_events_and_group_copy_and_prunes_on_remove() {
    let fixture = Fixture::new();
    upsert_profile(
        &fixture.home,
        "fb-agy",
        "antigravity",
        &["agy"],
        "global",
        "",
        BTreeMap::new(),
    );
    configure_custom_claude_primary(&fixture);
    assert!(
        fixture
            .request(
                "actor_update",
                json!({"actor_id": "x", "patch": {"fallback_profile_id": "fb-agy"}}),
            )
            .ok
    );
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": true, "start": false}),
            )
            .ok
    );

    // 1. group_show 不得包含 fallback_primaries 或主配置 env 敏感值，但成员行含派生字段。
    let shown = fixture.request("group_show", json!({}));
    assert!(shown.ok, "{:?}", shown.error);
    let shown_json = serde_json::to_string(&shown.result).expect("serialize group_show");
    assert!(shown.result["group"].get(fallback_primaries::KEY).is_none());
    assert!(!shown_json.contains("top-secret-public-marker"));
    assert!(!shown_json.contains("sk-primary-123"));
    assert_eq!(
        shown.result["group"]["actors"][0]["fallback_active"],
        json!(true)
    );
    assert_eq!(
        shown.result["group"]["actors"][0]["primary_runtime"],
        json!("claude")
    );

    // 2. actor_list 不得泄露主配置 env，仅返回 fallback_active 与 primary_runtime。
    let listed = fixture.request("actor_list", json!({}));
    assert!(listed.ok, "{:?}", listed.error);
    let listed_json = serde_json::to_string(&listed.result).expect("serialize actor_list");
    assert!(!listed_json.contains("top-secret-public-marker"));
    assert!(!listed_json.contains("sk-primary-123"));
    assert_eq!(listed.result["actors"][0]["fallback_active"], json!(true));
    assert_eq!(
        listed.result["actors"][0]["primary_runtime"],
        json!("claude")
    );

    // 3. ledger 里的切换事件和交接通知也不得泄露主配置 env。
    let ledger_path = fixture
        .store()
        .ledger_path(&fixture.group_id)
        .expect("ledger");
    let ledger_text = std::fs::read_to_string(&ledger_path).expect("read ledger");
    assert!(!ledger_text.contains("sk-primary-123"));
    let switch_audit = fixture
        .events("actor.update")
        .into_iter()
        .find(|event| event.data.get("reason") == Some(&json!("runtime_switched")))
        .expect("switch audit event");
    assert!(
        !serde_json::to_string(&switch_audit)
            .expect("audit json")
            .contains("top-secret-public-marker")
    );

    // 4. group_copy::export -> import 到无对应 Profile 的新 Home 后：
    //    导入后的 group.yaml 不包含主配置 env 敏感值，缺失的 fallback_profile_id 被清理且 env 为空。
    let (zip_bytes, _manifest, _filename) =
        cccc_core::group_copy::export(&fixture.store(), &fixture.group_id).expect("export");
    let other_temp = tempfile::tempdir().expect("other home");
    let other_home = HomeLayout::from_path(other_temp.path().join("home")).expect("home");
    let other_store = GroupStore::new(other_home).expect("store");
    let imported =
        cccc_core::group_copy::import(&other_store, &zip_bytes, "", "Imported").expect("import");
    let imported_yaml = std::fs::read_to_string(
        other_store
            .group_dir(&imported.group_id)
            .expect("group dir")
            .join("group.yaml"),
    )
    .expect("read imported group.yaml");
    assert!(
        !imported_yaml.contains("top-secret-public-marker"),
        "exported/imported group copy must scrub stashed primary env"
    );
    assert!(!imported_yaml.contains("sk-primary-123"));
    let imported_doc = other_store.load(&imported.group_id).expect("imported doc");
    assert!(imported_doc.actors[0].fallback_profile_id.is_empty());
    let imported_stash = fallback_primaries::for_actor(&imported_doc, &imported_doc.actors[0])
        .expect("stashed primary kept without env");
    assert!(imported_stash.env.is_empty());

    // 5. 删除成员时同步清除其寄存记录。
    let removed = fixture.request("actor_remove", json!({"actor_id": "x"}));
    assert!(removed.ok, "remove actor: {:?}", removed.error);
    assert!(fallback_primaries::records(&fixture.group()).is_empty());
}

#[test]
fn handles_pre_commit_busy_start_failure_and_crash_after_commit_restart_restore() {
    let fixture = Fixture::new();
    upsert_profile(
        &fixture.home,
        "fb-bad-start",
        "antigravity",
        &["/nonexistent/cccc-fallback-binary-that-cannot-spawn"],
        "global",
        "",
        BTreeMap::new(),
    );
    let _ = configure_custom_claude_primary(&fixture);
    assert!(
        fixture
            .request(
                "actor_update",
                json!({"actor_id": "x", "patch": {"fallback_profile_id": "fb-bad-start"}}),
            )
            .ok
    );
    let before = fixture.actor();

    // 1. 提交前阻塞（模拟停机/围栏阶段失败，如 browser work lock 被占用）：原配置与私有 env 均不受影响。
    let lock = actor_runtime::hold_browser_work(&fixture.home, &fixture.group_id, "x")
        .expect("acquire browser lock");
    let busy = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": true, "start": false}),
    );
    assert_eq!(code(busy), "actor_browser_busy");
    drop(lock);
    assert_eq!(fixture.actor().runtime, before.runtime);
    assert!(!fallback_primaries::is_active(
        &fixture.group(),
        &fixture.actor()
    ));
    assert!(!fixture.private_keys().is_empty());

    // 2. 停机确认失败场景（incomplete）：不修改主配置也不删私有 env。
    let hold = Hold {
        _browser_work: actor_runtime::hold_browser_work(&fixture.home, &fixture.group_id, "x")
            .expect("hold"),
        _fence: actor_delivery::fence_actor(&fixture.group_id, "x"),
    };
    let stop_fail_req = DaemonRequest {
        v: 1,
        op: "actor_fallback_switch".into(),
        args: json!({"group_id": fixture.group_id, "actor_id": "x", "by": "user"})
            .as_object()
            .cloned()
            .expect("args"),
    };
    let stop_err = incomplete(
        &fixture.home,
        &stop_fail_req,
        &before,
        None,
        hold,
        OpError::new("stop_failed", "simulated stop failure"),
    );
    assert_eq!(stop_err.code, "actor_switch_incomplete");
    assert_eq!(stop_err.details["old_owner"], "unknown");
    assert_eq!(fixture.actor().runtime, ActorRuntime::Claude);
    assert!(!fixture.private_keys().is_empty());

    // 3. 提交成功但启动备用进程失败：切换已生效并报告 start=error，仍可无损切回主配置。
    let start_fail = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": true, "start": true}),
    );
    assert!(
        start_fail.ok,
        "commit stands on start failure: {:?}",
        start_fail.error
    );
    assert_eq!(start_fail.result["switched"], json!(true));
    assert_eq!(start_fail.result["fallback_active"], json!(true));
    assert_eq!(start_fail.result["started"], json!(false));
    assert_eq!(start_fail.result["start"], json!("error"));
    assert!(start_fail.result["start_error"].is_object());
    assert!(fallback_primaries::is_active(
        &fixture.group(),
        &fixture.actor()
    ));
    assert!(!fixture.private_keys().is_empty());

    // 切回主配置（start=false）后完全复原。
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": false, "start": false}),
            )
            .ok
    );
    assert_eq!(fixture.actor().runtime, ActorRuntime::Claude);
    assert_eq!(fixture.actor().submit, ActorSubmit::Newline);
    assert_eq!(fixture.actor().runtime_mode, RuntimeMode::Default);

    // 4. 提交前交接结算 I/O 失败（ledger 不可读）：安全回滚，原配置与私有 env 丝毫未动。
    let ledger_path = fixture
        .store()
        .ledger_path(&fixture.group_id)
        .expect("ledger");
    let saved_ledger = std::fs::read(&ledger_path).expect("read ledger backup");
    std::fs::remove_file(&ledger_path).expect("remove ledger");
    std::fs::create_dir(&ledger_path).expect("block ledger before commit");

    let pre_commit_io = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": true, "start": false}),
    );
    assert_eq!(code(pre_commit_io), "actor_switch_incomplete");
    assert_eq!(fixture.actor().runtime, ActorRuntime::Claude);
    assert!(!fallback_primaries::is_active(
        &fixture.group(),
        &fixture.actor()
    ));
    assert!(!fixture.private_keys().is_empty());

    std::fs::remove_dir(&ledger_path).expect("remove blocker dir");
    std::fs::write(&ledger_path, &saved_ledger).expect("restore ledger");

    // 5. 写入 Group 后、completion 完成前进程崩溃（模拟 commit 落盘后 daemon 退出再重启）：
    //    先用真实 commit() 原子写入备用态、寄存记录与 pending SwitchRecord，再模拟 daemon 重启执行 complete_stranded。
    let current = fixture.actor();
    let group_before = fixture.group();
    let stashed = fallback_primaries::StashedPrimary::capture(&current);
    let mut fallback_actor = current.clone();
    clear_managed_configuration(&mut fallback_actor);
    fallback_actor.profile_scope = "global".into();
    fallback_actor.profile_owner.clear();
    fallback_actor = actor_profile_runtime::link(&fixture.home, &fallback_actor, "fb-bad-start")
        .expect("link fallback");
    fallback_actor.enabled = false;
    let pending_record = SwitchRecord {
        op_id: uuid::Uuid::new_v4().simple().to_string(),
        actor_id: "x".into(),
        actor_generation: actors::generation_identity(&current),
        from: Endpoint::of(&current),
        to: Endpoint::of(&fallback_actor),
        at: utc_now(),
        pending: true,
        clear_private_env: false,
    };
    let crash_plan = Plan {
        actor: fallback_actor,
        attach_scope: None,
        source: None,
        clear_private_env: false,
        fallback_mutation: FallbackMutation::Stash(stashed),
    };
    commit(
        &fixture.home,
        &fixture.store(),
        &group_before.group_id,
        &current,
        &crash_plan,
        &pending_record,
    )
    .expect("commit io")
    .expect("commit accepted");

    assert!(runtime_switches::has_pending(&fixture.group(), "x"));
    assert!(fallback_primaries::is_active(
        &fixture.group(),
        &fixture.actor()
    ));
    assert_eq!(
        code(fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": false, "start": false}),
        )),
        "actor_switch_pending",
        "pending fallback switch must refuse further switches until completed"
    );
    assert!(
        !fixture.private_keys().is_empty(),
        "private env must stay intact across crash after commit"
    );

    // 模拟 daemon 启动恢复（complete_stranded）。
    complete_stranded(&fixture.home, &fixture.group());
    assert!(
        !runtime_switches::has_pending(&fixture.group(), "x"),
        "daemon restart recovery must settle pending fallback switch"
    );
    assert!(fallback_primaries::is_active(
        &fixture.group(),
        &fixture.actor()
    ));
    assert!(!fixture.private_keys().is_empty());

    // 重启恢复后仍能完整切回主配置，逐字段和私有环境变量不丢。
    let restored_after_restart = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": false, "start": false}),
    );
    assert!(
        restored_after_restart.ok,
        "restore after restart: {:?}",
        restored_after_restart.error
    );
    let final_actor = fixture.actor();
    assert_eq!(final_actor.runtime, ActorRuntime::Claude);
    assert_eq!(final_actor.command, vec!["claude", "--model", "opus"]);
    assert_eq!(
        final_actor
            .env
            .get("PRIMARY_PUBLIC_TOKEN")
            .map(String::as_str),
        Some("top-secret-public-marker")
    );
    assert_eq!(
        actor_secrets::values(&fixture.home, &fixture.group_id, "x")
            .expect("private env after restart restore")
            .get("PRIMARY_API_KEY")
            .map(String::as_str),
        Some("sk-primary-123")
    );
    assert!(fallback_primaries::records(&fixture.group()).is_empty());
}
