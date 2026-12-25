//! Stashed primary configurations for fallback Profile switches, stored in
//! `GroupDoc.extra.fallback_primaries`.
//!
//! Entries match by `actor_id` and `actor_generation`, like `runtime_switches`.
//! `fallback_active` is derived from whether a matching entry exists. Unparseable
//! entries are preserved verbatim on write because a record may be the only copy
//! of a member's primary configuration.
use cccc_contracts::{Actor, ActorRuntime, ActorSubmit, RunnerKind, RuntimeMode, utc_now};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use crate::{GroupDoc, actors};

pub const KEY: &str = "fallback_primaries";

fn global_scope() -> String {
    "global".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StashedClaudeSession {
    pub session_id: String,
    pub cwd: String,
    pub config_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StashedPrimary {
    pub actor_id: String,
    pub actor_generation: String,
    pub runtime: ActorRuntime,
    #[serde(default, skip_serializing_if = "RuntimeMode::is_default")]
    pub runtime_mode: RuntimeMode,
    #[serde(default)]
    pub runner: RunnerKind,
    #[serde(default)]
    pub submit: ActorSubmit,
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub profile_id: String,
    #[serde(default = "global_scope")]
    pub profile_scope: String,
    #[serde(default)]
    pub profile_owner: String,
    #[serde(default)]
    pub stashed_at: String,
    /// Passively observed Claude PTY session captured when entering fallback,
    /// used only when restoring back to the primary Claude PTY.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_session: Option<StashedClaudeSession>,
}

impl StashedPrimary {
    /// Captures the primary fields stored on `Actor`; private env stays in its
    /// own secret file rather than being duplicated here.
    #[must_use]
    pub fn capture(actor: &Actor) -> Self {
        Self {
            actor_id: actor.id.clone(),
            actor_generation: actors::generation_identity(actor),
            runtime: actor.runtime,
            runtime_mode: actor.runtime_mode,
            runner: actor.runner,
            submit: actor.submit,
            command: actor.command.clone(),
            env: actor.env.clone(),
            profile_id: actor.profile_id.clone(),
            profile_scope: if actor.profile_scope.is_empty() {
                global_scope()
            } else {
                actor.profile_scope.clone()
            },
            profile_owner: actor.profile_owner.clone(),
            stashed_at: utc_now(),
            claude_session: None,
        }
    }

    #[must_use]
    pub fn names(&self, actor: &Actor) -> bool {
        self.actor_id == actor.id && self.actor_generation == actors::generation_identity(actor)
    }

    #[must_use]
    pub fn matches_profile(&self, profile_id: &str, scope: &str, owner: &str) -> bool {
        !self.profile_id.is_empty()
            && self.profile_id == profile_id
            && self.profile_scope == scope
            && self.profile_owner == owner
    }

    /// Restores only primary runtime fields so metadata edited during fallback
    /// (title, notes, avatar, default scope, fallback binding) is preserved.
    pub fn restore_custom_onto(&self, actor: &mut Actor) {
        actor.runtime = self.runtime;
        actor.runtime_mode = self.runtime_mode;
        actor.runner = self.runner;
        actor.submit = self.submit;
        actor.command.clone_from(&self.command);
        actor.env.clone_from(&self.env);
        actor.profile_id.clear();
        actor.profile_scope = global_scope();
        actor.profile_owner.clear();
        actor.profile_revision_applied = 0;
        actor.normalize_runtime_constraints();
    }
}

fn raw_entries(group: &GroupDoc) -> Vec<Value> {
    group
        .extra
        .get(KEY)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn set_raw_entries(group: &mut GroupDoc, entries: Vec<Value>) {
    if entries.is_empty() {
        group.extra.remove(KEY);
    } else {
        group.extra.insert(KEY.into(), Value::Array(entries));
    }
}

/// Valid records in stored order; unparseable entries are skipped on read but
/// kept intact on targeted mutations.
#[must_use]
pub fn records(group: &GroupDoc) -> Vec<StashedPrimary> {
    raw_entries(group)
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect()
}

pub fn set_records(group: &mut GroupDoc, records: &[StashedPrimary]) {
    if records.is_empty() {
        group.extra.remove(KEY);
    } else {
        group.extra.insert(
            KEY.into(),
            serde_json::to_value(records).unwrap_or(Value::Array(Vec::new())),
        );
    }
}

#[must_use]
pub fn for_actor(group: &GroupDoc, actor: &Actor) -> Option<StashedPrimary> {
    records(group)
        .into_iter()
        .find(|record| record.names(actor))
}

#[must_use]
pub fn is_active(group: &GroupDoc, actor: &Actor) -> bool {
    for_actor(group, actor).is_some()
}

/// Replaces any parseable entry for `record.actor_id` while keeping unknown or
/// malformed entries verbatim so unrelated primary data is never lost.
pub fn stash(group: &mut GroupDoc, record: StashedPrimary) {
    let mut entries = raw_entries(group)
        .into_iter()
        .filter(
            |value| match serde_json::from_value::<StashedPrimary>(value.clone()) {
                Ok(existing) => existing.actor_id != record.actor_id,
                Err(_) => true,
            },
        )
        .collect::<Vec<_>>();
    if let Ok(encoded) = serde_json::to_value(record) {
        entries.push(encoded);
    }
    set_raw_entries(group, entries);
}

/// Removes the parseable entry for `actor_id` while preserving unparseable entries.
pub fn remove(group: &mut GroupDoc, actor_id: &str) -> Option<StashedPrimary> {
    let mut removed = None;
    let mut kept = Vec::new();
    for value in raw_entries(group) {
        match serde_json::from_value::<StashedPrimary>(value.clone()) {
            Ok(existing) if existing.actor_id == actor_id && removed.is_none() => {
                removed = Some(existing);
            }
            Ok(existing) if existing.actor_id == actor_id => {}
            _ => kept.push(value),
        }
    }
    if removed.is_some() {
        set_raw_entries(group, kept);
    }
    removed
}

/// Drops parseable entries whose member generation no longer exists; unparseable
/// entries stay untouched.
pub fn prune(group: &mut GroupDoc) {
    let entries = raw_entries(group);
    if entries.is_empty() {
        return;
    }
    let kept = entries
        .into_iter()
        .filter(
            |value| match serde_json::from_value::<StashedPrimary>(value.clone()) {
                Ok(record) => {
                    actors::find(group, &record.actor_id).is_some_and(|actor| record.names(actor))
                }
                Err(_) => true,
            },
        )
        .collect::<Vec<_>>();
    set_raw_entries(group, kept);
}

/// Scrubbed records for Group export/copy: clears `env` and host-local session
/// metadata so exported packages never carry secrets or local session paths.
#[must_use]
pub fn for_copy(group: &GroupDoc) -> Vec<StashedPrimary> {
    records(group)
        .into_iter()
        .filter(|record| {
            actors::find(group, &record.actor_id).is_some_and(|actor| record.names(actor))
        })
        .map(|mut record| {
            record.env.clear();
            record.claude_session = None;
            record
        })
        .collect()
}

/// Live records for an in-instance Group reset, which also copies private env
/// but drops prior conversation session ids so the reset Group starts fresh.
#[must_use]
pub fn for_reset(group: &GroupDoc) -> Vec<StashedPrimary> {
    records(group)
        .into_iter()
        .filter(|record| {
            actors::find(group, &record.actor_id).is_some_and(|actor| record.names(actor))
        })
        .map(|mut record| {
            record.claude_session = None;
            record
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::ActorRuntime;
    use serde_json::json;

    fn group_with(actor: &Actor) -> GroupDoc {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = crate::HomeLayout::from_path(temp.path().join("home")).expect("home");
        let mut group = crate::GroupStore::new(home)
            .expect("store")
            .create("fallback primaries", "")
            .expect("group");
        group.actors.push(actor.clone());
        group
    }

    #[test]
    fn stashed_primary_follows_generation_and_scrubs_env_on_copy() {
        let mut actor = Actor::new("x");
        actor.runtime = ActorRuntime::Claude;
        actor.command = vec!["claude".into(), "--flag".into()];
        actor.env = BTreeMap::from([("SECRET_HINT".into(), "keep-out".into())]);
        let mut group = group_with(&actor);

        let mut stashed = StashedPrimary::capture(&actor);
        stashed.claude_session = Some(StashedClaudeSession {
            session_id: "sess-1".into(),
            cwd: "/tmp/ws".into(),
            config_dir: "/tmp/.claude".into(),
            transcript_path: None,
        });
        stash(&mut group, stashed);
        assert!(is_active(&group, &actor));
        let stored = for_actor(&group, &actor).expect("record");
        assert_eq!(stored.runtime, ActorRuntime::Claude);
        assert_eq!(
            stored
                .claude_session
                .as_ref()
                .map(|s| s.session_id.as_str()),
            Some("sess-1")
        );

        let copied = for_copy(&group);
        assert_eq!(copied.len(), 1);
        assert!(copied[0].env.is_empty());
        assert!(copied[0].claude_session.is_none());
        assert_eq!(copied[0].command, vec!["claude", "--flag"]);

        let reset = for_reset(&group);
        assert_eq!(reset.len(), 1);
        assert!(reset[0].claude_session.is_none());

        group.actors[0].generation = "next".into();
        assert!(!is_active(&group, &group.actors[0]));
        assert!(for_copy(&group).is_empty());
        prune(&mut group);
        assert!(!group.extra.contains_key(KEY));
    }

    #[test]
    fn restore_custom_restores_primary_fields_without_touching_metadata() {
        let mut primary = Actor::new("x");
        primary.runtime = ActorRuntime::Claude;
        primary.runtime_mode = RuntimeMode::Structured;
        primary.command = vec!["claude".into()];
        primary.env = BTreeMap::from([("FOO".into(), "bar".into())]);
        let stashed = StashedPrimary::capture(&primary);

        let mut in_fallback = primary.clone();
        in_fallback.title = "Renamed while in fallback".into();
        in_fallback.runtime = ActorRuntime::Antigravity;
        in_fallback.runtime_mode = RuntimeMode::Default;
        in_fallback.profile_id = "p-agy".into();
        in_fallback.fallback_profile_id = "p-agy".into();
        in_fallback.command = vec!["agy".into()];
        in_fallback.env.clear();

        stashed.restore_custom_onto(&mut in_fallback);
        assert_eq!(in_fallback.runtime, ActorRuntime::Claude);
        assert_eq!(in_fallback.runtime_mode, RuntimeMode::Structured);
        assert_eq!(in_fallback.runner, RunnerKind::Headless);
        assert_eq!(in_fallback.command, vec!["claude"]);
        assert_eq!(in_fallback.env.get("FOO").map(String::as_str), Some("bar"));
        assert!(in_fallback.profile_id.is_empty());
        assert_eq!(in_fallback.title, "Renamed while in fallback");
        assert_eq!(in_fallback.fallback_profile_id, "p-agy");
    }

    #[test]
    fn writes_preserve_unparseable_entries() {
        let mut actor_a = Actor::new("a");
        actor_a.runtime = ActorRuntime::Claude;
        let mut actor_b = Actor::new("b");
        actor_b.runtime = ActorRuntime::Codex;
        let mut group = group_with(&actor_a);
        group.actors.push(actor_b.clone());

        let unknown = json!({
            "actor_id": "future-member",
            "actor_generation": "gen-future",
            "runtime": "future_unknown_runtime_v99",
            "command": ["future-cli"]
        });
        group
            .extra
            .insert(KEY.into(), Value::Array(vec![unknown.clone()]));

        stash(&mut group, StashedPrimary::capture(&actor_a));
        stash(&mut group, StashedPrimary::capture(&actor_b));
        assert!(raw_entries(&group).contains(&unknown));

        // Stale generation of `b` is pruned without dropping the unparseable entry.
        group.actors[1].generation = "next".into();
        prune(&mut group);
        let after_prune = raw_entries(&group);
        assert!(after_prune.contains(&unknown));
        assert_eq!(records(&group).len(), 1);
        assert_eq!(records(&group)[0].actor_id, "a");

        // Removing `a` leaves the unparseable entry intact.
        assert!(remove(&mut group, "a").is_some());
        assert_eq!(raw_entries(&group), vec![unknown]);
    }
}
