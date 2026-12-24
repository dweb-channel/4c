use super::*;
use crate::{chet_history, codex_voice_settings};
use cccc_contracts::ActorRuntime;
use std::collections::BTreeMap;

fn home() -> (tempfile::TempDir, HomeLayout) {
    let temp = tempfile::tempdir().expect("temp");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    (temp, home)
}

fn antigravity() -> AgentRuntimeSettings {
    serde_json::from_value(serde_json::json!({"runtime":"antigravity","runtime_mode":"acp"}))
        .expect("settings")
}

#[test]
fn each_chet_keeps_its_own_settings_folder_and_conversation() {
    let (_temp, home) = home();
    let first_dir = codex_voice_settings::workdir(&home).expect("first folder");
    let ops = create(&home, " Ops  Bot ", antigravity()).expect("create");
    assert_eq!((ops.id.as_str(), ops.name.as_str()), ("ops-bot", "Ops Bot"));
    let other = create(&home, "小助手", Default::default()).expect("create");
    assert_eq!(other.id, "chet");
    let scoped = home.for_chet(&ops.id);

    let dir = codex_voice_settings::workdir(&scoped).expect("folder");
    assert!(dir.ends_with("chets/ops-bot"));
    let soul = std::fs::read_to_string(dir.join("SOUL.md")).expect("soul");
    assert!(soul.starts_with("# Ops Bot\n"));
    assert_ne!(dir, first_dir);

    assert_eq!(
        codex_voice_settings::load(&scoped)
            .expect("settings")
            .runtime,
        ActorRuntime::Antigravity
    );
    let secret = BTreeMap::from([("KEY".to_owned(), "value".to_owned())]);
    codex_voice_settings::replace_private_environment(&scoped, &secret).expect("environment");
    set_manually_stopped(&scoped, true).expect("stop");
    for untouched in [home.clone(), home.for_chet(&other.id)] {
        assert_eq!(
            codex_voice_settings::load(&untouched).expect("settings"),
            AgentRuntimeSettings::default()
        );
        assert!(
            codex_voice_settings::private_environment(&untouched)
                .expect("environment")
                .is_empty()
        );
        assert!(!manually_stopped(&untouched).expect("flag"));
    }
    assert!(manually_stopped(&scoped).expect("flag"));

    let id = uuid::Uuid::new_v4();
    let request = serde_json::from_value(serde_json::json!({"text":"hello","context":null}))
        .expect("request");
    chet_history::Store::for_home(&scoped)
        .register_input(id, request)
        .expect("register");
    for (scope, found) in [
        (&scoped, true),
        (&home, false),
        (&home.for_chet(&other.id), false),
    ] {
        assert_eq!(
            chet_history::Store::for_home(scope)
                .find_input(id)
                .expect("read")
                .is_some(),
            found
        );
    }
}

#[test]
fn names_are_unique_and_a_deleted_chet_is_never_reused() {
    let (_temp, home) = home();
    let ops = create(&home, "ops", Default::default()).expect("create");
    for taken in ["OPS", "chet"] {
        assert_eq!(
            create(&home, taken, Default::default())
                .expect_err("taken")
                .kind(),
            io::ErrorKind::AlreadyExists
        );
    }
    assert!(create(&home, "  ", Default::default()).is_err());
    assert_eq!(rename(&home, &ops.id, "Ops").expect("rename").name, "Ops");

    let scoped = home.for_chet(&ops.id);
    std::fs::write(folder(&home, &ops.id).join("MEMORY.md"), "kept").expect("memory");
    remove(&home, &ops.id).expect("remove");
    // A late request for the deleted Chet fails instead of reaching the first one.
    assert!(codex_voice_settings::load(&scoped).is_err());
    assert!(codex_voice_settings::save(&scoped, &Default::default()).is_err());
    assert!(codex_voice_settings::workdir(&scoped).is_err());
    assert!(set_manually_stopped(&scoped, true).is_err());

    let again = create(&home, "ops", Default::default()).expect("create again");
    assert_eq!(again.id, "ops-2");
    assert_eq!(
        std::fs::read_to_string(folder(&home, &ops.id).join("MEMORY.md")).expect("memory"),
        "kept"
    );
}

#[test]
fn an_id_cannot_leave_the_chets_folder() {
    for bad in ["", ".", "..", "../x", "a/b", "A", "-a", "a-", "a.b", "a\\b"] {
        assert!(!valid_id(bad), "{bad}");
    }
    assert!(valid_id("ops-2"));
}
