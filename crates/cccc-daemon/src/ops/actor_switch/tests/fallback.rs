//! Integration tests for fallback Runtime Profile switching (`actor_fallback_switch`).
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

    // Fallback process must only see fallback Profile secrets, never primary env.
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

    // Private env file stays untouched on disk.
    let raw_private =
        actor_secrets::values(&fixture.home, &fixture.group_id, "x").expect("stored private env");
    assert_eq!(
        raw_private.get("PRIMARY_API_KEY").map(String::as_str),
        Some("sk-primary-123")
    );

    // Repeated activation must be idempotent and never overwrite the stashed primary.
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

    // Restoring a Profile-backed primary re-links its latest revision.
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

    // Simulate out-of-band removal of the primary Profile while fallback is active.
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

    assert_eq!(
        code(fixture.request(
            "actor_fallback_switch",
            json!({"actor_id": "x", "active": true, "start": false}),
        )),
        "fallback_not_configured"
    );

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

    // Recheck runtime conflict at activation in case the fallback Profile changed later.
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

    for args in [
        json!({"actor_id": "x", "patch": {"runtime": "claude"}}),
        json!({"actor_id": "x", "patch": {"command": ["other"]}}),
        json!({"actor_id": "x", "patch": {"env": {"A": "1"}}}),
        json!({"actor_id": "x", "patch": {"submit": "newline"}}),
        json!({"actor_id": "x", "profile_id": "other-claude", "patch": {}}),
        json!({"actor_id": "x", "profile_action": "convert_to_custom", "patch": {}}),
        json!({"actor_id": "x", "patch": {"fallback_profile_id": ""}}),
        // Must report `fallback_active` rather than `fallback_same_runtime`.
        json!({"actor_id": "x", "patch": {"fallback_profile_id": "fb-agy"}}),
    ] {
        assert_eq!(
            code(fixture.request("actor_update", args.clone())),
            "fallback_active",
            "expected fallback_active for {args}"
        );
    }

    assert_eq!(
        code(fixture.request(
            "actor_env_private_update",
            json!({"actor_id": "x", "set": {"K": "V"}}),
        )),
        "fallback_active"
    );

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

    let profiles = ProfileStore::new(fixture.home.clone()).expect("profiles");
    let fallback_usage = profiles.usage("p-fallback").expect("usage");
    assert_eq!(fallback_usage.len(), 1);
    assert_eq!(fallback_usage[0]["role"], json!("fallback"));
    assert_eq!(
        code(fixture.request("actor_profile_delete", json!({"profile_id": "p-fallback"}))),
        "profile_in_use"
    );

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

    // Once restored, force_detach clears only the idle fallback slot.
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

    // Even switching permanently to another Profile must drop the stash and clear private env.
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

    // Pre-commit busy refusal must leave primary and private env untouched.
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

    // Unconfirmed stop failure reports incomplete without touching primary or secrets.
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

    // Post-commit start failure keeps the committed fallback and remains restorable.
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

    // Pre-commit ledger I/O failure during handoff settlement leaves state unchanged.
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

    // Simulate a crash right after atomic commit, then recover via daemon startup's
    // `complete_stranded` and verify primary restore still recovers all fields and secrets.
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
        interrupted_event_id: None,
        fallback_restore: false,
    };
    let crash_plan = Plan {
        actor: fallback_actor,
        attach_scope: None,
        source: None,
        clear_private_env: false,
        fallback_mutation: FallbackMutation::Stash(
            Box::new(stashed),
            cccc_core::fallback_auto::AutoSwitchState::for_new(&current),
        ),
        interrupted_event_id: None,
        claude_resume: None,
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

#[test]
fn omitted_start_preserves_stopped_and_enabled_states() {
    let fixture = Fixture::new();
    upsert_profile(
        &fixture.home,
        "fb-stopped-check",
        "antigravity",
        &["/nonexistent/cccc-fallback-should-not-launch-when-stopped"],
        "global",
        "",
        BTreeMap::new(),
    );
    configure_custom_claude_primary(&fixture);
    assert!(
        fixture
            .request(
                "actor_update",
                json!({
                    "actor_id": "x",
                    "patch": {"fallback_profile_id": "fb-stopped-check", "enabled": false}
                }),
            )
            .ok
    );
    assert!(!fixture.actor().enabled);

    // Stopped member switching without `start` stays stopped instead of launching.
    let to_fallback = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": true}),
    );
    assert!(to_fallback.ok, "{:?}", to_fallback.error);
    assert_eq!(to_fallback.result["start"], json!("stopped"));
    assert_eq!(to_fallback.result["started"], json!(false));
    assert!(!fixture.actor().enabled);
    assert_eq!(fixture.actor().runtime, ActorRuntime::Antigravity);

    let to_primary = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": false}),
    );
    assert!(to_primary.ok, "{:?}", to_primary.error);
    assert_eq!(to_primary.result["start"], json!("stopped"));
    assert_eq!(to_primary.result["started"], json!(false));
    assert!(!fixture.actor().enabled);
    assert_eq!(fixture.actor().runtime, ActorRuntime::Claude);

    // Enabled member switching without `start` stays enabled and attempts startup.
    assert!(
        fixture
            .request(
                "actor_update",
                json!({"actor_id": "x", "patch": {"enabled": true}}),
            )
            .ok
    );
    let enabled_switch = fixture.request(
        "actor_fallback_switch",
        json!({"actor_id": "x", "active": true}),
    );
    assert!(enabled_switch.ok, "{:?}", enabled_switch.error);
    assert_eq!(enabled_switch.result["start"], json!("error"));
    assert!(fixture.actor().enabled);
}

#[test]
fn fallback_switch_keeps_usage_limits_tied_to_active_runtime_and_restores_primary_account_usage() {
    use cccc_core::usage_limits;

    let fixture = Fixture::new();
    let claude_dir = fixture.workspace.join("claude-account");
    let codex_dir = fixture.workspace.join("codex-account");
    std::fs::create_dir_all(&claude_dir).expect("claude dir");
    std::fs::create_dir_all(&codex_dir).expect("codex dir");

    upsert_profile(
        &fixture.home,
        "fb-codex",
        "codex",
        &["codex"],
        "global",
        "",
        BTreeMap::from([(
            "CODEX_HOME".into(),
            codex_dir.to_string_lossy().into_owned(),
        )]),
    );
    let setup = fixture.request(
        "actor_update",
        json!({
            "actor_id": "x",
            "patch": {
                "runtime": "claude",
                "command": ["claude"],
                "env": {
                    "CLAUDE_CONFIG_DIR": claude_dir.to_string_lossy(),
                },
                "fallback_profile_id": "fb-codex",
            }
        }),
    );
    assert!(setup.ok, "{:?}", setup.error);

    let list_usage = || {
        let listed = fixture.request("actor_list", json!({}));
        assert!(listed.ok, "{:?}", listed.error);
        listed.result["actors"][0]["usage_limits"].clone()
    };

    // Stage 1 (primary Claude): reports Claude account usage at 100%.
    let primary_actor = fixture.actor();
    let claude_scope = crate::ops::usage_limits::actor_account_scope(
        &fixture.home,
        &fixture.group_id,
        &primary_actor,
        ActorRuntime::Claude,
    )
    .expect("claude account scope");
    let claude_exhausted = usage_limits::claude_statusline::parse(&json!({
        "rate_limits": {
            "five_hour": {"used_percentage": 100, "resets_at": 4_102_444_800_i64}
        }
    }))
    .expect("claude report");
    usage_limits::record_now_for_scope(
        &fixture.home,
        &fixture.group_id,
        "x",
        Some(&claude_scope),
        claude_exhausted,
    )
    .expect("record claude usage");
    let primary_usage = list_usage();
    assert_eq!(primary_usage["source"], json!("claude_statusline"));
    assert_eq!(primary_usage["windows"][0]["used_percent"], json!(100.0));
    assert_eq!(primary_usage["windows"][0]["reached"], json!(true));

    // Stage 2 (switched to Codex fallback): stale Claude member record is removed
    // and never leaks under Codex; subsequent Codex reports show only Codex usage.
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": true, "start": false}),
            )
            .ok
    );
    assert!(
        usage_limits::read(&fixture.home, &fixture.group_id, "x").is_none(),
        "switching to fallback must clear the member's previous runtime usage file"
    );
    assert_eq!(list_usage(), Value::Null);

    let fallback_actor = fixture.actor();
    let codex_scope = crate::ops::usage_limits::actor_account_scope(
        &fixture.home,
        &fixture.group_id,
        &fallback_actor,
        ActorRuntime::Codex,
    )
    .expect("codex account scope");
    let codex_report = usage_limits::codex_app_server::merge(
        None,
        &json!({
            "limitId": "codex",
            "primary": {"usedPercent": 25, "windowDurationMins": 300, "resetsAt": 4_102_444_800_i64},
            "secondary": null,
            "planType": "pro"
        }),
    )
    .expect("codex report");
    usage_limits::record_now_for_scope(
        &fixture.home,
        &fixture.group_id,
        "x",
        Some(&codex_scope),
        codex_report,
    )
    .expect("record codex usage");
    let fallback_usage = list_usage();
    assert_eq!(fallback_usage["source"], json!("codex_app_server"));
    assert_eq!(fallback_usage["windows"][0]["used_percent"], json!(25.0));

    // Meanwhile, the shared Claude account refreshes on another member.
    let claude_refreshed = usage_limits::claude_statusline::parse(&json!({
        "rate_limits": {
            "five_hour": {"used_percentage": 12, "resets_at": 4_102_448_400_i64}
        }
    }))
    .expect("refreshed claude report");
    usage_limits::record_now_for_scope(
        &fixture.home,
        &fixture.group_id,
        "peer-on-same-claude",
        Some(&claude_scope),
        claude_refreshed,
    )
    .expect("record shared claude refresh");
    // While still on fallback, the member keeps showing Codex usage, not Claude's.
    assert_eq!(list_usage()["source"], json!("codex_app_server"));

    // Stage 3 (restored to primary Claude): Codex member record is cleared and
    // the member immediately sees the primary Claude account's shared usage.
    assert!(
        fixture
            .request(
                "actor_fallback_switch",
                json!({"actor_id": "x", "active": false, "start": false}),
            )
            .ok
    );
    assert!(
        usage_limits::read(&fixture.home, &fixture.group_id, "x").is_none(),
        "restoring primary must clear the member's fallback runtime usage file"
    );
    let restored_usage = list_usage();
    assert_eq!(restored_usage["source"], json!("claude_statusline"));
    assert_eq!(restored_usage["windows"][0]["used_percent"], json!(12.0));
    assert_eq!(restored_usage["windows"][0]["reached"], json!(false));
}
