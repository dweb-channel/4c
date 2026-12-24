//! 备用 Profile 切换时的主配置寄存记录，存储在 `GroupDoc.extra.fallback_primaries`。
//!
//! 参照 `runtime_switches` 按 `actor_id` 与 `actor_generation` 匹配：
//! - 切到备用 Profile 时在同一次 Group 写入中保存主配置（`runtime`、`runtime_mode`、
//!   `runner`、`submit`、`command`、`env`、`profile_id/scope/owner`）；
//! - 是否处于备用态由是否存在匹配记录派生，不额外保存布尔值；
//! - 私有环境变量文件原地保留，不在此处复制或删除；
//! - `group_show`、成员接口不得暴露本记录；导出/复制群组时必须清空其中的 `env`。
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
}

impl StashedPrimary {
    /// 从当前成员捕获主配置快照（不包含私有环境变量文件）。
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
        }
    }

    /// 是否匹配指定成员的当前 generation。
    #[must_use]
    pub fn names(&self, actor: &Actor) -> bool {
        self.actor_id == actor.id && self.actor_generation == actors::generation_identity(actor)
    }

    /// 寄存的主配置是否引用了指定 Profile。
    #[must_use]
    pub fn matches_profile(&self, profile_id: &str, scope: &str, owner: &str) -> bool {
        !self.profile_id.is_empty()
            && self.profile_id == profile_id
            && self.profile_scope == scope
            && self.profile_owner == owner
    }

    /// 将自定义主配置还原到成员上（不修改标题、工作目录、备用配置等非运行配置字段）。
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

/// 按存储顺序读取所有合法的寄存记录；损坏条目将被忽略。
#[must_use]
pub fn records(group: &GroupDoc) -> Vec<StashedPrimary> {
    group
        .extra
        .get(KEY)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|value| serde_json::from_value(value.clone()).ok())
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

/// 读取指定成员当前 generation 的寄存主配置记录。
#[must_use]
pub fn for_actor(group: &GroupDoc, actor: &Actor) -> Option<StashedPrimary> {
    records(group)
        .into_iter()
        .find(|record| record.names(actor))
}

/// 成员当前是否处于备用配置运行态（由寄存记录派生）。
#[must_use]
pub fn is_active(group: &GroupDoc, actor: &Actor) -> bool {
    for_actor(group, actor).is_some()
}

/// 写入或替换指定成员的寄存主配置记录。
pub fn stash(group: &mut GroupDoc, record: StashedPrimary) {
    let mut current = records(group);
    current.retain(|existing| existing.actor_id != record.actor_id);
    current.push(record);
    set_records(group, &current);
}

/// 移除并返回指定成员的寄存主配置记录。
pub fn remove(group: &mut GroupDoc, actor_id: &str) -> Option<StashedPrimary> {
    let mut current = records(group);
    let position = current
        .iter()
        .position(|existing| existing.actor_id == actor_id)?;
    let removed = current.remove(position);
    set_records(group, &current);
    Some(removed)
}

/// 清理已不存在或 generation 已变更的失效寄存记录。
pub fn prune(group: &mut GroupDoc) {
    let kept = records(group)
        .into_iter()
        .filter(|record| {
            actors::find(group, &record.actor_id).is_some_and(|actor| record.names(actor))
        })
        .collect::<Vec<_>>();
    set_records(group, &kept);
}

/// 导出/复制群组时保留的有效寄存记录：剥离所有 `env`，避免泄露配置环境变量。
#[must_use]
pub fn for_copy(group: &GroupDoc) -> Vec<StashedPrimary> {
    records(group)
        .into_iter()
        .filter(|record| {
            actors::find(group, &record.actor_id).is_some_and(|actor| record.names(actor))
        })
        .map(|mut record| {
            record.env.clear();
            record
        })
        .collect()
}

/// 同实例重置群组时保留仍匹配成员 generation 的寄存记录。
#[must_use]
pub fn for_reset(group: &GroupDoc) -> Vec<StashedPrimary> {
    records(group)
        .into_iter()
        .filter(|record| {
            actors::find(group, &record.actor_id).is_some_and(|actor| record.names(actor))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::ActorRuntime;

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

        let stashed = StashedPrimary::capture(&actor);
        stash(&mut group, stashed);
        assert!(is_active(&group, &actor));
        assert_eq!(
            for_actor(&group, &actor).expect("record").runtime,
            ActorRuntime::Claude
        );

        let copied = for_copy(&group);
        assert_eq!(copied.len(), 1);
        assert!(copied[0].env.is_empty());
        assert_eq!(copied[0].command, vec!["claude", "--flag"]);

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
        primary.command = vec!["claude".into()];
        primary.env = BTreeMap::from([("FOO".into(), "bar".into())]);
        let stashed = StashedPrimary::capture(&primary);

        let mut in_fallback = primary.clone();
        in_fallback.title = "Renamed while in fallback".into();
        in_fallback.runtime = ActorRuntime::Antigravity;
        in_fallback.profile_id = "p-agy".into();
        in_fallback.fallback_profile_id = "p-agy".into();
        in_fallback.command = vec!["agy".into()];
        in_fallback.env.clear();

        stashed.restore_custom_onto(&mut in_fallback);
        assert_eq!(in_fallback.runtime, ActorRuntime::Claude);
        assert_eq!(in_fallback.command, vec!["claude"]);
        assert_eq!(in_fallback.env.get("FOO").map(String::as_str), Some("bar"));
        assert!(in_fallback.profile_id.is_empty());
        assert_eq!(in_fallback.title, "Renamed while in fallback");
        assert_eq!(in_fallback.fallback_profile_id, "p-agy");
    }
}
