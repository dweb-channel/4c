use cccc_contracts::{Actor, utc_now};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::PathBuf;

use crate::{GroupDoc, GroupStore, Registry, Scope};

/// Read-only workspace projection. Runtime owners may replace the configured
/// selection with their immutable launch workspace; this is never Actor state.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EffectiveScope {
    pub scope_key: String,
    pub path: PathBuf,
    pub source: String,
}

#[must_use]
pub fn resolve_attached_scope<'a>(group: &'a GroupDoc, reference: &str) -> Option<&'a Scope> {
    let wanted = reference.trim();
    if wanted.is_empty() {
        return None;
    }
    let by_key = |key: &str| group.scopes.iter().find(|scope| scope.scope_key == key);
    if let Some(scope) = by_key(wanted) {
        return Some(scope);
    }
    let selected = group
        .scopes
        .iter()
        .find(|scope| scope.url == wanted || paths_resolve_to_same_location(&scope.url, wanted))?;
    // Only the key survives a save. In an imported Group a duplicate key could
    // otherwise select a different checkout when the member starts.
    by_key(&selected.scope_key).filter(|scope| scope.url == selected.url)
}

/// Next-launch configuration, not the workspace of an already running owner.
/// An empty default or no Actor follows Group active. An invalid selection is
/// unavailable, not permission to silently use another workspace.
#[must_use]
pub fn effective_scope<'a>(group: &'a GroupDoc, actor: Option<&Actor>) -> Option<&'a Scope> {
    let reference = actor
        .map(|actor| actor.default_scope_key.trim())
        .filter(|reference| !reference.is_empty())
        .unwrap_or(&group.active_scope_key);
    resolve_attached_scope(group, reference)
}

#[must_use]
pub fn configured_scope(group: &GroupDoc, actor: Option<&Actor>) -> Option<EffectiveScope> {
    effective_scope(group, actor).map(|scope| EffectiveScope {
        scope_key: scope.scope_key.clone(),
        path: PathBuf::from(&scope.url),
        source: if actor.is_some_and(|actor| !actor.default_scope_key.trim().is_empty()) {
            "actor_default"
        } else {
            "group_active"
        }
        .into(),
    })
}

pub fn normalize_actor_scope_keys(group: &mut GroupDoc) -> usize {
    let replacements = group
        .actors
        .iter()
        .enumerate()
        .filter_map(|(index, actor)| {
            let reference = actor.default_scope_key.trim();
            if reference.is_empty() {
                return None;
            }
            let scope_key =
                resolve_attached_scope(group, reference).map(|scope| scope.scope_key.clone())?;
            (scope_key != reference).then_some((index, scope_key))
        })
        .collect::<Vec<_>>();
    for (index, scope_key) in &replacements {
        group.actors[*index].default_scope_key.clone_from(scope_key);
    }
    replacements.len()
}

fn paths_resolve_to_same_location(left: &str, right: &str) -> bool {
    let Ok(left) = std::path::Path::new(left).canonicalize() else {
        return false;
    };
    let Ok(right) = std::path::Path::new(right).canonicalize() else {
        return false;
    };
    left == right
}

pub fn attach(store: &GroupStore, group_id: &str, scope: Scope) -> io::Result<GroupDoc> {
    attach_with_activation(store, group_id, scope, true)
}

/// A download can finish after the member has selected a different folder.
/// Check the selection under the same lock as the attachment.
pub fn attach_initial(store: &GroupStore, group_id: &str, scope: Scope) -> io::Result<GroupDoc> {
    attach_and_register(store, group_id, scope, |group| {
        group.active_scope_key.is_empty()
    })
}

/// Nonactivating attachment only extends the Group's available directories. It
/// does not select a workspace or claim any registry default, even if unclaimed.
pub fn attach_with_activation(
    store: &GroupStore,
    group_id: &str,
    scope: Scope,
    activate: bool,
) -> io::Result<GroupDoc> {
    attach_and_register(store, group_id, scope, |_| activate)
}

fn attach_and_register(
    store: &GroupStore,
    group_id: &str,
    scope: Scope,
    activate: impl FnOnce(&GroupDoc) -> bool,
) -> io::Result<GroupDoc> {
    attach_with(store, group_id, scope, activate, |result, activate| {
        Registry::mutate(store.home(), |registry| {
            if activate {
                registry
                    .defaults
                    .insert(result.active_scope_key.clone(), group_id.into());
            }
            if let Some(meta) = registry.groups.get_mut(group_id) {
                if activate {
                    meta.default_scope_key.clone_from(&result.active_scope_key);
                }
                meta.updated_at = utc_now();
            }
            Ok(())
        })
    })
}

fn attach_with(
    store: &GroupStore,
    group_id: &str,
    scope: Scope,
    activate: impl FnOnce(&GroupDoc) -> bool,
    update_registry: impl FnOnce(&GroupDoc, bool) -> io::Result<()>,
) -> io::Result<GroupDoc> {
    store.mutate_with_rollback(
        group_id,
        |group| {
            let activate = activate(group);
            if let Some(existing) = group
                .scopes
                .iter_mut()
                .find(|item| item.scope_key == scope.scope_key)
            {
                if !activate
                    && existing.url != scope.url
                    && !paths_resolve_to_same_location(&existing.url, &scope.url)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!(
                            "This project is already attached at {}. Use a separate Group for a different clone or worktree ({}).",
                            existing.url, scope.url
                        ),
                    ));
                }
                existing.clone_from(&scope);
            } else {
                group.scopes.push(scope.clone());
            }
            if activate {
                group.active_scope_key.clone_from(&scope.scope_key);
            }
            Ok((group.clone(), activate))
        },
        |(group, activate)| update_registry(group, *activate),
    ).map(|(group, _)| group)
}

pub fn detach(store: &GroupStore, group_id: &str, scope_key: &str) -> io::Result<GroupDoc> {
    detach_with(store, group_id, scope_key, |result| {
        Registry::mutate(store.home(), |registry| {
            if registry.defaults.get(scope_key).map(String::as_str) == Some(group_id) {
                registry.defaults.remove(scope_key);
            }
            if let Some(meta) = registry.groups.get_mut(group_id) {
                meta.default_scope_key.clone_from(&result.active_scope_key);
            }
            Ok(())
        })
    })
}

fn detach_with(
    store: &GroupStore,
    group_id: &str,
    scope_key: &str,
    update_registry: impl FnOnce(&GroupDoc) -> io::Result<()>,
) -> io::Result<GroupDoc> {
    store.mutate_with_rollback(
        group_id,
        |group| {
            let before = group.scopes.len();
            group.scopes.retain(|scope| scope.scope_key != scope_key);
            if before == group.scopes.len() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "scope not attached",
                ));
            }
            if group.active_scope_key == scope_key {
                group.active_scope_key = group
                    .scopes
                    .first()
                    .map(|scope| scope.scope_key.clone())
                    .unwrap_or_default();
            }
            // Keep explicit Actor selections unresolved until the operator
            // chooses a replacement. Detaching is not permission to switch repos.
            Ok(group.clone())
        },
        update_registry,
    )
}

pub fn activate(store: &GroupStore, group_id: &str, reference: &str) -> io::Result<GroupDoc> {
    activate_with(store, group_id, reference, |result| {
        Registry::mutate(store.home(), |registry| {
            registry
                .defaults
                .insert(result.active_scope_key.clone(), group_id.into());
            if let Some(meta) = registry.groups.get_mut(group_id) {
                meta.default_scope_key.clone_from(&result.active_scope_key);
            }
            Ok(())
        })
    })
}

fn activate_with(
    store: &GroupStore,
    group_id: &str,
    reference: &str,
    update_registry: impl FnOnce(&GroupDoc) -> io::Result<()>,
) -> io::Result<GroupDoc> {
    store.mutate_with_rollback(
        group_id,
        |group| {
            group.active_scope_key = resolve_attached_scope(group, reference)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "scope not attached"))?
                .scope_key
                .clone();
            Ok(group.clone())
        },
        update_registry,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HomeLayout;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn normalization_maps_legacy_attached_paths_and_preserves_detached_actor_pins() {
        let temp = tempfile::tempdir().expect("tempdir");
        let scope_path = temp.path().join("project");
        std::fs::create_dir(&scope_path).expect("project");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let template = GroupStore::new(home)
            .expect("store")
            .create("scope migration", "")
            .expect("group");
        for (case, key, active, configured, expected, changed) in [
            (
                "legacy attached path",
                "s_project",
                "",
                scope_path.to_string_lossy().into_owned(),
                "s_project",
                1,
            ),
            (
                "detached fixed key",
                "s_active",
                "s_active",
                "s_detached".to_owned(),
                "s_detached",
                0,
            ),
        ] {
            let mut group = template.clone();
            group.scopes.push(Scope {
                scope_key: key.into(),
                url: scope_path.to_string_lossy().into_owned(),
                label: "project".into(),
                git_remote: String::new(),
            });
            group.active_scope_key = active.into();
            let mut actor = Actor::new("peer");
            actor.default_scope_key = configured;
            group.actors.push(actor);
            assert_eq!(normalize_actor_scope_keys(&mut group), changed, "{case}");
            assert_eq!(group.actors[0].default_scope_key, expected, "{case}");
            assert_eq!(
                normalize_actor_scope_keys(&mut group),
                0,
                "{case}: idempotent"
            );
            assert_eq!(
                effective_scope(&group, Some(&group.actors[0])).map(|s| s.scope_key.as_str()),
                (changed == 1).then_some(key),
                "{case}"
            );
        }
    }

    #[test]
    fn legacy_actor_scope_paths_normalize_to_attached_scope_keys() {
        let temp = tempfile::tempdir().expect("tempdir");
        let scope_path = temp.path().join("project");
        std::fs::create_dir(&scope_path).expect("project");
        let mut group =
            GroupStore::new(HomeLayout::from_path(temp.path().join("home")).expect("home"))
                .expect("store")
                .create("scope migration", "")
                .expect("group");
        group.scopes.push(Scope {
            scope_key: "s_project".into(),
            url: scope_path.to_string_lossy().into_owned(),
            label: "project".into(),
            git_remote: String::new(),
        });
        let mut actor = cccc_contracts::Actor::new("peer");
        actor.default_scope_key = scope_path.to_string_lossy().into_owned();
        group.actors.push(actor);

        assert_eq!(normalize_actor_scope_keys(&mut group), 1);
        assert_eq!(group.actors[0].default_scope_key, "s_project");
        assert_eq!(normalize_actor_scope_keys(&mut group), 0);
    }

    #[test]
    fn selecting_by_directory_preserves_imported_keys_and_rejects_ambiguous_pins() {
        let temp = tempfile::tempdir().expect("fixture");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home).expect("store");
        let id = store.create("imported", "").expect("group").group_id;
        let dir = temp.path().join("Project");
        std::fs::create_dir(&dir).expect("directory");
        let scope = Scope {
            scope_key: "s_imported".into(),
            url: dir
                .canonicalize()
                .expect("root")
                .to_string_lossy()
                .into_owned(),
            label: "Project".into(),
            git_remote: String::new(),
        };
        attach_with_activation(&store, &id, scope.clone(), false).expect("attach");
        let mut group = activate(&store, &id, dir.to_str().expect("path")).expect("activate");
        assert_eq!(group.active_scope_key, "s_imported");
        assert_eq!(
            Registry::load(store.home()).expect("registry").defaults["s_imported"],
            id
        );
        #[cfg(windows)]
        {
            let plain = scope
                .url
                .strip_prefix(r"\\?\")
                .expect("canonical Windows path");
            assert_eq!(resolve_attached_scope(&group, plain), Some(&scope));
            let alias = temp.path().join("PROJECT");
            if alias.is_dir() {
                assert_eq!(
                    resolve_attached_scope(&group, alias.to_str().expect("path")),
                    Some(&scope)
                );
            }
        }
        let other = temp.path().join("other").to_string_lossy().into_owned();
        group.scopes.push(Scope {
            url: other.clone(),
            ..scope.clone()
        });
        assert!(resolve_attached_scope(&group, &other).is_none());
        assert_eq!(resolve_attached_scope(&group, "s_imported"), Some(&scope));
    }

    #[test]
    fn stale_actor_scope_keys_remain_unavailable_instead_of_switching_workspaces() {
        let temp = tempfile::tempdir().expect("tempdir");
        let scope_path = temp.path().join("project");
        std::fs::create_dir(&scope_path).expect("project");
        let mut group =
            GroupStore::new(HomeLayout::from_path(temp.path().join("home")).expect("home"))
                .expect("store")
                .create("scope repair", "")
                .expect("group");
        group.scopes.push(Scope {
            scope_key: "s_active".into(),
            url: scope_path.to_string_lossy().into_owned(),
            label: "project".into(),
            git_remote: String::new(),
        });
        group.active_scope_key = "s_active".into();
        let mut actor = cccc_contracts::Actor::new("peer");
        actor.default_scope_key = "s_detached".into();
        group.actors.push(actor);

        assert_eq!(normalize_actor_scope_keys(&mut group), 0);
        assert_eq!(group.actors[0].default_scope_key, "s_detached");
        assert!(effective_scope(&group, Some(&group.actors[0])).is_none());
    }

    #[test]
    fn detach_preserves_actor_pin_without_reassigning_it_to_the_remaining_scope() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home).expect("store");
        let group = store.create("scope detach", "").expect("group");
        store
            .mutate(&group.group_id, |group| {
                group.scopes = vec![
                    Scope {
                        scope_key: "s_old".into(),
                        url: temp.path().join("old").to_string_lossy().into_owned(),
                        label: "old".into(),
                        git_remote: String::new(),
                    },
                    Scope {
                        scope_key: "s_next".into(),
                        url: temp.path().join("next").to_string_lossy().into_owned(),
                        label: "next".into(),
                        git_remote: String::new(),
                    },
                ];
                group.active_scope_key = "s_old".into();
                let mut actor = cccc_contracts::Actor::new("peer");
                actor.default_scope_key = "s_old".into();
                group.actors.push(actor);
                Ok(())
            })
            .expect("configure group");

        let detached = detach_with(&store, &group.group_id, "s_old", |_| Ok(())).expect("detach");

        assert_eq!(detached.active_scope_key, "s_next");
        assert_eq!(detached.actors[0].default_scope_key, "s_old");
        assert!(effective_scope(&detached, Some(&detached.actors[0])).is_none());
    }

    #[test]
    fn detaching_shared_scope_from_non_default_group_preserves_current_default() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home).expect("store");
        let first = store.create("first", "").expect("first group");
        let second = store.create("second", "").expect("second group");
        let scope = Scope {
            scope_key: "s_shared".into(),
            url: temp.path().to_string_lossy().into_owned(),
            label: "shared".into(),
            git_remote: String::new(),
        };
        attach(&store, &first.group_id, scope.clone()).expect("attach first");
        attach(&store, &second.group_id, scope).expect("attach second");

        let detached = detach(&store, &first.group_id, "s_shared").expect("detach first");

        assert!(detached.scopes.is_empty());
        assert_eq!(
            Registry::load(store.home())
                .expect("registry")
                .defaults
                .get("s_shared"),
            Some(&second.group_id)
        );
    }

    #[test]
    fn failed_attach_restores_the_original_updated_at() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home).expect("store");
        let group = store.create("timestamp rollback", "").expect("group");
        let group_path = store
            .group_dir(&group.group_id)
            .expect("group dir")
            .join("group.yaml");
        let mut before = store.load(&group.group_id).expect("before");
        before.updated_at = "2000-01-01T00:00:00Z".into();
        crate::fs::write_yaml(&group_path, &before).expect("fixed timestamp");
        let scope = Scope {
            scope_key: "s_test".into(),
            url: temp.path().to_string_lossy().into_owned(),
            label: "test".into(),
            git_remote: String::new(),
        };

        for activate in [false, true] {
            let error = attach_with(
                &store,
                &group.group_id,
                scope.clone(),
                |_| activate,
                |_, _| Err(io::Error::other("injected registry failure")),
            )
            .expect_err("attach failure");

            assert!(error.to_string().contains("injected registry failure"));
            assert_eq!(store.load(&group.group_id).expect("stored"), before);
        }
    }

    #[test]
    fn failed_attach_rollback_does_not_overwrite_a_concurrent_group_update() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home).expect("store");
        let group = store.create("before", "").expect("group");
        let group_id = group.group_id.clone();
        let scope = Scope {
            scope_key: "s_test".into(),
            url: temp.path().to_string_lossy().into_owned(),
            label: "test".into(),
            git_remote: String::new(),
        };
        let (side_effect_started_tx, side_effect_started_rx) = mpsc::channel();
        let (fail_side_effect_tx, fail_side_effect_rx) = mpsc::channel();
        let (update_started_tx, update_started_rx) = mpsc::channel();
        let (update_finished_tx, update_finished_rx) = mpsc::channel();

        std::thread::scope(|threads| {
            let attach_store = store.clone();
            let attach_group_id = group_id.clone();
            let attach = threads.spawn(move || {
                attach_with(
                    &attach_store,
                    &attach_group_id,
                    scope,
                    |_| true,
                    |_, _| {
                        side_effect_started_tx.send(()).expect("signal");
                        fail_side_effect_rx.recv().expect("continue");
                        Err(io::Error::other("injected registry failure"))
                    },
                )
            });
            side_effect_started_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("side effect started");

            let update_store = store.clone();
            let update_group_id = group_id.clone();
            let update = threads.spawn(move || {
                update_started_tx.send(()).expect("update started");
                let result = update_store.update(&update_group_id, Some("concurrent"), None);
                update_finished_tx.send(()).expect("update finished");
                result
            });
            update_started_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("update started");
            assert!(
                update_finished_rx
                    .recv_timeout(Duration::from_millis(100))
                    .is_err(),
                "concurrent update must wait for the scope transaction"
            );
            fail_side_effect_tx.send(()).expect("fail side effect");

            let attach_error = attach.join().expect("attach thread").expect_err("failure");
            assert!(
                attach_error
                    .to_string()
                    .contains("injected registry failure")
            );
            update_finished_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("update finished after rollback");
            update
                .join()
                .expect("update thread")
                .expect("concurrent update");
        });

        let stored = store.load(&group_id).expect("stored group");
        assert_eq!(stored.title, "concurrent");
        assert!(stored.scopes.is_empty());
        assert!(stored.active_scope_key.is_empty());
    }
}
