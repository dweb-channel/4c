use super::*;

pub fn dispatch_unread(home: &HomeLayout, group: &GroupDoc, actor_id: &str) -> usize {
    if delivery_closed(group) {
        set_refill(&group.group_id, actor_id, false);
        return 0;
    }
    let Some(actor) = group.actors.iter().find(|actor| actor.id == actor_id) else {
        set_refill(&group.group_id, actor_id, false);
        return 0;
    };
    if !actor.enabled
        || held_for_switch(group, actor)
        || crate::ops::chet_members::waits(home, &group.group_id, actor)
    {
        set_refill(&group.group_id, actor_id, false);
        return 0;
    }
    let gap = gaps::resume_member(&group.group_id, actor_id);
    match crate::ops::actor_runtime::retirement(home, &group.group_id, actor) {
        Ok(Some(_)) => {
            set_refill(&group.group_id, actor_id, false);
            gaps::complete(&group.group_id, actor_id, gap.as_ref());
            return 0;
        }
        Ok(None) => {}
        Err(error) => {
            tracing::debug!(%error, %actor_id, "pending delivery target is not observable");
            record_member_catchup(group, actor);
            return 0;
        }
    }
    // Pull members need no pending-page read unless a running push owner takes their work.
    let saved_push = configured_for_push(actor);
    let observed =
        (!saved_push).then(|| crate::ops::actor_runtime::delivery_owner(&group.group_id, actor_id));
    if let Some(Ok(owner)) = &observed
        && !owner
            .as_ref()
            .is_some_and(|o| o.state == crate::ops::actor_runtime::OwnerState::Running)
    {
        set_refill(&group.group_id, actor_id, false);
        gaps::complete(&group.group_id, actor_id, gap.as_ref());
        return 0;
    }
    if let Some(Err(error)) = &observed {
        tracing::warn!(%error, group_id = %group.group_id, %actor_id,
            "failed to read the runtime owner for pending deliveries");
        record_member_catchup(group, actor);
        return 0;
    }
    let pause = if actor.external_session_id.is_empty() {
        crate::ops::actor_runtime::confirmation_pause_applies(home, &group.group_id, actor)
    } else {
        Ok(false)
    };
    match pause {
        Ok(false) => {}
        Ok(true) => {
            set_refill(&group.group_id, actor_id, false);
            gaps::complete(&group.group_id, actor_id, gap.as_ref());
            return 0;
        }
        Err(error) => {
            tracing::warn!(
                message = %error.message,
                group_id = %group.group_id,
                %actor_id,
                "failed to check confirmation pause for pending deliveries"
            );
            record_member_catchup(group, actor);
            return 0;
        }
    }
    let events = match crate::ops::runtime_delivery::pending_sources(
        home,
        group,
        actor,
        QUEUE_CAPACITY,
    ) {
        Ok(events) => events,
        Err(error) => {
            tracing::warn!(message = %error.message, %actor_id, "failed to load pending runtime deliveries");
            record_member_catchup(group, actor);
            return 0;
        }
    };
    if std::env::var_os("CCCC_DELIVERY_QUERY_PROBE").is_some_and(|value| value == "1") {
        let actor_index = group
            .actors
            .iter()
            .filter(|actor| actor.enabled)
            .position(|actor| actor.id == actor_id);
        cccc_runtime::diagnostic(format_args!(
            "CCCC_DELIVERY_QUERY {}",
            serde_json::json!({"group_id":group.group_id,"actor_index":actor_index,"selected":events.len()})
        ));
    }
    let native = !actor.external_session_id.is_empty();

    let full_page = events.len() == QUEUE_CAPACITY;
    if native {
        // Only a successful read consumes the previous refill request. A full
        // enqueue below can request another pass even for a partial page.
        set_refill(&group.group_id, actor_id, false);
    }
    if events.is_empty() {
        gaps::complete(&group.group_id, actor_id, gap.as_ref());
        return 0;
    }
    let transport = if native {
        "local_session"
    } else {
        let owner = observed.unwrap_or_else(|| {
            crate::ops::actor_runtime::delivery_owner(&group.group_id, actor_id)
        });
        let owner = match owner {
            Ok(owner) => owner,
            Err(error) => {
                tracing::warn!(%error, group_id = %group.group_id, %actor_id,
                    "failed to read the runtime owner for pending deliveries");
                gaps::record(group, actor, None);
                return 0;
            }
        };
        owner_transport(home, group, actor, owner.as_ref())
    };
    let mut queued = 0;
    let mut interrupted = false;
    let mut held = false;
    for event in events {
        let outcome = dispatch_to_inner_outcome(
            home,
            group,
            &event,
            std::slice::from_ref(actor),
            false,
            None,
            DispatchSource::Unread(transport),
        );
        queued += outcome.report.queued;
        if outcome.held {
            held = true;
            break;
        }
        if outcome.interrupted {
            interrupted = true;
            break;
        }
    }
    if held {
        return queued;
    }
    if !full_page && !interrupted {
        gaps::complete(&group.group_id, actor_id, gap.as_ref());
    }
    if full_page {
        // The whole page may already be in flight (or filled the queue). Its
        // tail still needs a later ledger read after those deliveries settle.
        record_member_catchup(group, actor);
    }
    queued
}

pub fn dispatch_group_unread(home: &HomeLayout, group: &GroupDoc) -> usize {
    group
        .actors
        .iter()
        .map(|actor| dispatch_unread(home, group, &actor.id))
        .sum()
}

pub fn mail_report() -> DispatchReport {
    DispatchReport {
        accepted: true,
        state: "mail",
        targeted: 0,
        online: 0,
        queued: 0,
    }
}

/// The channel that would take this Actor's work now. A failed owner query is
/// an error: claiming on a guessed channel records the wrong one.
pub(in crate::ops) fn delivery_transport(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
) -> std::io::Result<&'static str> {
    if !actor.external_session_id.is_empty() {
        return Ok("local_session");
    }
    let owner = crate::ops::actor_runtime::delivery_owner(&group.group_id, &actor.id)?;
    Ok(owner_transport(home, group, actor, owner.as_ref()))
}

/// The channel that takes an Actor's work: what runs, else what is saved.
pub(in crate::ops) fn owner_transport(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    owner: Option<&crate::ops::actor_runtime::RegisteredOwner>,
) -> &'static str {
    use crate::ops::actor_runtime::OwnerIdentity;
    match owner.map(|owner| &owner.identity) {
        Some(OwnerIdentity::DeepSeek { .. }) => "deepseek",
        Some(OwnerIdentity::Managed { .. }) => "managed_session",
        Some(OwnerIdentity::Pty { .. }) => "pty",
        None => saved_transport(home, group, actor),
    }
}

fn saved_transport(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> &'static str {
    if actor.runtime == ActorRuntime::ChatgptDots {
        "web_model_pull"
    } else if actor.runtime.is_web_model() {
        web_model_delivery_transport(home, group, actor)
    } else if crate::ops::local_headless::uses_managed_delivery(&group.group_id, actor) {
        "managed_session"
    } else {
        "pty"
    }
}

pub(super) fn web_model_delivery_transport(
    home: &HomeLayout,
    _group: &GroupDoc,
    actor: &Actor,
) -> &'static str {
    let setting = |names: &[&str]| {
        names
            .iter()
            .filter_map(|name| actor.env.get(*name))
            .map(|value| value.trim().to_ascii_lowercase())
            .find(|value| !value.is_empty())
            .or_else(|| {
                names
                    .iter()
                    .filter_map(|name| std::env::var(name).ok())
                    .map(|value| value.trim().to_ascii_lowercase())
                    .find(|value| !value.is_empty())
            })
            .unwrap_or_default()
    };
    if actor.runtime == ActorRuntime::GrokWebModel {
        return "web_model_pull";
    }

    let mode = setting(&["CCCC_WEB_MODEL_DELIVERY_MODE", "CCCC_WEB_MODEL_DELIVERY"]);
    if matches!(
        mode.as_str(),
        "pull" | "native" | "remote_mcp" | "off" | "disabled" | "none"
    ) {
        return "web_model_pull";
    }
    if matches!(
        mode.as_str(),
        "browser" | "chatgpt" | "chatgpt_browser" | "browser_delivery"
    ) {
        return "web_model_browser";
    }
    let mut provider = setting(&["CCCC_WEB_MODEL_PROVIDER", "CCCC_WEB_MODEL_BROWSER_PROVIDER"]);
    if provider.is_empty() {
        provider = cccc_core::web_model_connectors::load(home)
            .unwrap_or_default()
            .into_iter()
            .find(|connector| {
                connector["revoked"] != true && connector["provider"] == "chatgpt_web"
            })
            .and_then(|connector| connector["provider"].as_str().map(str::to_owned))
            .map(|value| value.trim().to_ascii_lowercase())
            .unwrap_or_default();
    }
    if matches!(
        provider.as_str(),
        "chatgpt" | "chatgpt_web" | "browser_web_model" | "chatgpt_browser"
    ) {
        "web_model_browser"
    } else {
        "web_model_pull"
    }
}

pub(super) fn report(targeted: usize, online: usize, queued: usize) -> DispatchReport {
    let state = if queued > 0 {
        "queued"
    } else if online > 0 {
        "queue_full"
    } else if targeted > 0 {
        "blocked"
    } else {
        "no_recipients"
    };
    DispatchReport {
        accepted: true,
        state,
        targeted,
        online,
        queued,
    }
}
