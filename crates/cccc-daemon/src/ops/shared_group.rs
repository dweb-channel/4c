//! Shared Group administration (CCCC_SHARED_GROUP_V1 §17). User-only operations:
//! agents can use a shared Group but never create keys or admit members.
use super::operation::{Operation, Policy};
use crate::dispatch::{OpError, OpResult, object, required_arg};
use crate::shared_group_net;
use cccc_contracts::DaemonRequest;
use cccc_core::shared_group::SharedGroupStore;
use cccc_core::shared_group::join_key::JoinKey;
use cccc_core::{GroupStore, HomeLayout, instance_identity::InstanceIdentity};
use serde_json::{Value, json};

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "shared_group_status" | "shared_group_key_list" | "shared_group_key_copy" => {
            Operation::new(Policy::Read, read)
        }
        "shared_group_share"
        | "shared_group_key_reset"
        | "shared_group_key_create"
        | "shared_group_key_revoke"
        | "shared_group_leave"
        | "shared_group_remove_member"
        | "shared_group_stop_sharing"
        | "shared_group_dissolve" => Operation::new(Policy::Write, write),
        "shared_group_join" | "shared_group_join_cancel" => {
            Operation::new(Policy::GlobalWrite, join)
        }
        _ => return None,
    })
}

fn user(request: &DaemonRequest) -> Result<(), OpError> {
    if request
        .args
        .get("by")
        .and_then(Value::as_str)
        .unwrap_or("user")
        != "user"
    {
        return Err(OpError::new(
            "permission_denied",
            "Only the local administrator can manage shared Groups",
        ));
    }
    Ok(())
}

fn person_name(request: &DaemonRequest) -> String {
    request
        .args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .or_else(super::membership::initial_instance_name)
        .unwrap_or_else(|| "Member".into())
}

fn denied(error: std::io::Error) -> OpError {
    if error.kind() == std::io::ErrorKind::PermissionDenied {
        OpError::new("permission_denied", error.to_string())
    } else {
        OpError::io(error)
    }
}

fn summary(home: &HomeLayout, group_id: &str) -> Result<Value, OpError> {
    let Some(store) = SharedGroupStore::for_local(home, group_id).map_err(OpError::invalid)? else {
        return Ok(json!({"group_id": group_id, "shared": false}));
    };
    let roster = store.roster().map_err(OpError::io)?;
    let state = store.state().map_err(OpError::io)?;
    let own = InstanceIdentity::load(home)
        .ok()
        .and_then(|identity| roster.member_by_key(&identity.public_key_b64).cloned());
    let members: Vec<Value> = roster
        .members
        .iter()
        .map(|member| {
            // A removed member counts up to its final seq on every replica; any
            // later event this replica holds is revoked (§15).
            let held = state.head(&member.handle).seq;
            let final_seq = member.removed.as_ref().map(|removed| removed.final_seq);
            json!({
                "handle": member.handle,
                "name": member.name,
                "owner": member.key == roster.owner_key,
                "removed": member.removed.is_some(),
                "seq": final_seq.map_or(held, |last| held.min(last)),
                "revoked": final_seq.map_or(0, |last| held.saturating_sub(last)),
            })
        })
        .collect();
    Ok(json!({
        "group_id": group_id,
        "shared": true,
        "owner": own.as_ref().is_some_and(|own| own.key == roster.owner_key),
        "handle": own.as_ref().map(|own| own.handle.clone()),
        "read_only": store.read_only(&roster, own.as_ref()),
        "leaving": store.is_leaving() && own.as_ref().is_some_and(|own| own.removed.is_none()),
        "dissolved": roster.dissolved,
        "epoch": roster.epoch,
        "members": members,
        "errors": errors(home, &store, store.wire_id(), &state.conflicts),
    }))
}

/// Rejected events, then agents past the v1 limit (§19.1).
fn errors(
    home: &HomeLayout,
    store: &SharedGroupStore,
    group_id: &str,
    conflicts: &std::collections::BTreeMap<String, u64>,
) -> Vec<Value> {
    let mut errors = shared_group_net::recent_errors(home, group_id);
    errors.extend(conflicts.iter().map(|(author, seq)| json!({
        "author": author,
        "seq": seq,
        "reason": "conflicting signed events at the same sequence; imports from this author are paused",
    })));
    errors.extend(store.agent_limit().1.into_iter().map(|id| {
        json!({
            "agent": id,
            "reason": format!(
                "past the limit of {} agents: it does not count and cannot be addressed",
                cccc_core::shared_group::MAX_AGENTS
            ),
        })
    }));
    errors
}

fn read(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    user(request)?;
    if request.op == "shared_group_key_copy" {
        return existing_key(home, request);
    }
    if request.op == "shared_group_key_list" {
        let group_id = required_arg(request, "group_id")?;
        let Some(store) = SharedGroupStore::for_local(home, &group_id).map_err(OpError::invalid)?
        else {
            return object(json!({"keys":[]}));
        };
        let now = chrono::Utc::now();
        let keys: Vec<Value> = store
            .keys()
            .map_err(OpError::io)?
            .into_iter()
            .map(|key| {
                json!({
                    "key_id": key.key_id,
                    "copy_status":key.copy_status(now),
                    "expires_at": key.expires_at,
                    "max_uses": key.max_uses,
                    "uses": key.used_by.len(),
                    "revoked": key.revoked,
                    "created_at": key.created_at,
                })
            })
            .collect();
        return object(json!({"keys": keys}));
    }
    let groups = match request.args.get("group_id").and_then(Value::as_str) {
        Some(group_id) if !group_id.is_empty() => vec![summary(home, group_id)?],
        _ => {
            let mut groups = Vec::new();
            for id in SharedGroupStore::list(home).map_err(OpError::io)? {
                let store = SharedGroupStore::new(home, &id).map_err(OpError::io)?;
                // The original local directory is the sole listing entry for all its shares.
                if store.local_id().map_err(OpError::io)? == id {
                    let current = summary(home, &id)?;
                    if current["shared"] == true {
                        groups.push(current);
                    }
                }
            }
            groups
        }
    };
    let joining: Vec<Value> = shared_group_net::joining(home)
        .into_iter()
        .map(|pending| {
            json!({
                "group_id": pending.key.group_id,
                "error": pending.error,
                "refused": pending.refused,
            })
        })
        .collect();
    object(json!({
        "groups": groups,
        "joining": joining,
        "addresses": shared_group_net::local_addresses(home),
    }))
}

fn existing_key(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let reset = request.op == "shared_group_key_reset";
    if reset && request.args.get("confirm") != Some(&Value::Bool(true)) {
        return Err(OpError::new(
            "confirm_required",
            "confirm before resetting an invitation",
        ));
    }
    let group_id = required_arg(request, "group_id")?;
    let key_id = required_arg(request, "key_id")?;
    let store = SharedGroupStore::for_local(home, &group_id)
        .map_err(OpError::io)?
        .ok_or_else(|| OpError::invalid("this Group is not shared"))?;
    let key = shared_group_net::existing_key(home, &store, &key_id, reset).map_err(denied)?;
    object(json!({"key":key.encode(),"key_id":key.key_id}))
}

fn invite_limits(
    request: &DaemonRequest,
) -> Result<(Option<chrono::DateTime<chrono::Utc>>, Option<u32>), OpError> {
    let limit = |name: &str, default| match request.args.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(value) => value
            .as_u64()
            .ok_or_else(|| OpError::invalid(format!("{name} must be a non-negative integer"))),
    };
    let expires_at = match limit("expires_in_seconds", 86_400)? {
        0 => None,
        seconds => Some(
            i64::try_from(seconds)
                .ok()
                .and_then(chrono::Duration::try_seconds)
                .and_then(|delta| chrono::Utc::now().checked_add_signed(delta))
                .ok_or_else(|| OpError::invalid("expires_in_seconds is out of range"))?,
        ),
    };
    let max_uses = match limit("max_uses", 1)? {
        0 => None,
        uses => {
            Some(u32::try_from(uses).map_err(|_| OpError::invalid("max_uses is out of range"))?)
        }
    };
    Ok((expires_at, max_uses))
}

fn write(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    user(request)?;
    let group_id = required_arg(request, "group_id")?;
    let groups = GroupStore::new(home.clone()).map_err(OpError::io)?;
    groups.load(&group_id).map_err(OpError::not_found)?;
    match request.op.as_str() {
        "shared_group_key_reset" => return existing_key(home, request),
        "shared_group_share" => {
            SharedGroupStore::share(home, &group_id, &person_name(request)).map_err(denied)?;
            shared_group_net::wake(home);
            return object(summary(home, &group_id)?);
        }
        "shared_group_stop_sharing" | "shared_group_dissolve" => {
            SharedGroupStore::stop_sharing(home, &group_id).map_err(denied)?;
            shared_group_net::wake(home);
            return object(summary(home, &group_id)?);
        }
        _ => {}
    }
    let store = SharedGroupStore::for_local(home, &group_id)
        .map_err(OpError::io)?
        .ok_or_else(|| OpError::invalid("this Group is not shared"))?;
    match request.op.as_str() {
        "shared_group_key_create" => {
            let (expires_at, max_uses) = invite_limits(request)?;
            if shared_group_net::local_addresses(home).is_empty() {
                return Err(OpError::new(
                    "unavailable",
                    "The shared Group endpoint is still starting. Try again in a few seconds.",
                ));
            }
            let key = shared_group_net::create_key(home, store.wire_id(), expires_at, max_uses)
                .map_err(denied)?;
            object(json!({"key": key.encode(), "key_id": key.key_id}))
        }
        "shared_group_leave" => {
            let roster = store.roster().map_err(OpError::not_found)?;
            let identity = InstanceIdentity::load(home).map_err(OpError::io)?;
            if roster.owner_key == identity.public_key_b64 {
                return Err(OpError::invalid(
                    "The owner can stop sharing instead of leaving.",
                ));
            }
            if !store.read_only(&roster, roster.member_by_key(&identity.public_key_b64)) {
                store.set_leaving().map_err(OpError::io)?;
            }
            shared_group_net::wake(home);
            object(summary(home, &group_id)?)
        }
        "shared_group_remove_member" => {
            let handle = required_arg(request, "handle")?;
            shared_group_net::owner_change(home, store.wire_id(), |roster, state| {
                roster.remove(&handle, state.head(&handle).seq)
            })
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::PermissionDenied => denied(error),
                std::io::ErrorKind::InvalidInput => OpError::invalid(error.to_string()),
                _ => OpError::io(error),
            })?;
            object(summary(home, &group_id)?)
        }
        _ => {
            let key_id = required_arg(request, "key_id")?;
            store
                .locked(|| {
                    let mut keys = store.keys()?;
                    let Some(record) = keys.iter_mut().find(|record| record.key_id == key_id)
                    else {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::NotFound,
                            "no such key",
                        ));
                    };
                    record.revoked = true;
                    store.save_keys(&keys)
                })
                .map_err(OpError::not_found)?;
            object(json!({"revoked": true}))
        }
    }
}

fn join(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    user(request)?;
    if request.op == "shared_group_join_cancel" {
        let group_id = required_arg(request, "group_id")?;
        shared_group_net::cancel_join(home, &group_id).map_err(OpError::invalid)?;
        return object(json!({"cancelled": true}));
    }
    let key = JoinKey::decode(&required_arg(request, "key")?).map_err(OpError::invalid)?;
    if key.expired(chrono::Utc::now()) {
        return Err(OpError::invalid(
            "This key has expired. Ask the owner for a new one.",
        ));
    }
    let directory = join_directory(request)?;
    let group_id = key.group_id.clone();
    shared_group_net::begin_join(home, key, &person_name(request), directory).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            OpError::new("already_exists", error.to_string())
        } else if error.kind() == std::io::ErrorKind::InvalidInput {
            OpError::invalid(error.to_string())
        } else {
            OpError::io(error)
        }
    })?;
    object(json!({"group_id": group_id, "joining": true}))
}

/// The directory this member works in (§5 step 5), checked now so a typo
/// fails here rather than after the owner answers.
fn join_directory(request: &DaemonRequest) -> Result<Option<String>, OpError> {
    Ok(
        match request
            .args
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|path| !path.is_empty())
        {
            None => None,
            Some(path) => {
                // The daemon's own working directory means nothing to the caller.
                if !std::path::Path::new(path).is_absolute() {
                    return Err(OpError::invalid("path must be absolute"));
                }
                let scope = cccc_core::scope::detect(std::path::Path::new(path))
                    .map_err(OpError::invalid)?;
                if !std::path::Path::new(&scope.url).is_dir() {
                    return Err(OpError::invalid("path must be a directory"));
                }
                Some(scope.url)
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::{invite_limits, join_directory};
    use cccc_contracts::DaemonRequest;
    use serde_json::json;

    fn request(path: &str) -> DaemonRequest {
        serde_json::from_value(json!({"op": "shared_group_join", "args": {"path": path}}))
            .expect("request")
    }

    #[test]
    fn a_join_directory_must_be_absolute() {
        let error = join_directory(&request(".")).expect_err("relative");
        assert!(error.message.contains("absolute"), "{error:?}");
        let temp = tempfile::tempdir().expect("temp");
        let dir = join_directory(&request(&temp.path().to_string_lossy()))
            .expect("absolute")
            .expect("some");
        assert!(std::path::Path::new(&dir).is_absolute());
        assert!(join_directory(&request("")).expect("empty").is_none());
    }

    #[test]
    fn default_invitation_is_one_day_and_one_use_with_explicit_opt_out() {
        let limits = |args| {
            let request: DaemonRequest =
                serde_json::from_value(json!({"op":"shared_group_key_create","args":args}))
                    .unwrap();
            invite_limits(&request)
        };
        for args in [
            json!({}),
            json!({"expires_in_seconds":null,"max_uses":null}),
        ] {
            let now = chrono::Utc::now();
            let (until, uses) = limits(args).unwrap();
            assert_eq!(uses, Some(1));
            assert_eq!((until.unwrap() - now).num_seconds(), 86_400);
        }
        assert_eq!(
            limits(json!({"expires_in_seconds":0,"max_uses":0})).unwrap(),
            (None, None)
        );
        let (until, uses) = limits(json!({"expires_in_seconds":30,"max_uses":3})).unwrap();
        assert!(until.is_some());
        assert_eq!(uses, Some(3));
        for invalid in [json!(-1), json!("1"), json!(u64::MAX), json!(2.5)] {
            assert!(limits(json!({"max_uses":invalid})).is_err());
            assert!(limits(json!({"expires_in_seconds":invalid})).is_err());
        }
    }
}
