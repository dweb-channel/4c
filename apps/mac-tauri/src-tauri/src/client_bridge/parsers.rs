use std::collections::HashMap;

use cccc_client_core::ClientError;
use cccc_contracts::needs_you::{NeedsYouItem as ContractNeedsYouItem, NeedsYouSummary};
use serde_json::Value;

use super::aggregate::LocalNeedsYouResult;
use super::{GroupSummary, NeedsYouItem, NeedsYouKind, NeedsYouSource};

fn kind_key(kind: NeedsYouKind) -> &'static str {
    match kind {
        NeedsYouKind::WaitingApproval => "waiting_approval",
        NeedsYouKind::WaitingReply => "waiting_reply",
        NeedsYouKind::MemberError => "member_error",
        NeedsYouKind::DoneUnread => "done_unread",
    }
}

pub(super) fn decode_contract_needs_you(body: &Value) -> Option<NeedsYouSummary> {
    if body.get("ok").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let result = body.get("result").unwrap_or(body).clone();
    serde_json::from_value::<NeedsYouSummary>(result).ok()
}

pub(super) fn convert_local_contract_summary(summary: NeedsYouSummary) -> LocalNeedsYouResult {
    let group_titles: HashMap<String, String> = summary
        .groups
        .into_iter()
        .map(|g| (g.group_id, g.title))
        .collect();
    let host_id = non_empty(&summary.host_id);

    let items = summary
        .items
        .into_iter()
        .map(|item| {
            let group_title = group_titles
                .get(&item.group_id)
                .cloned()
                .unwrap_or_else(|| item.group_id.clone());
            let id = stable_contract_item_id(&item);
            let title = default_item_title(item.kind, &group_title);
            NeedsYouItem {
                id,
                host_id: non_empty(&item.host_id).or_else(|| host_id.clone()),
                host_label: Some("本机".to_owned()),
                group_id: item.group_id,
                group_title,
                kind: item.kind,
                title,
                summary: non_empty(&item.summary),
                actor_id: non_empty(&item.actor_id),
                since: non_empty(&item.since),
            }
        })
        .collect();

    LocalNeedsYouResult {
        host_id,
        items,
        source: NeedsYouSource::NeedsYouApi,
        degraded_reason: None,
    }
}

fn stable_contract_item_id(item: &ContractNeedsYouItem) -> String {
    if let Some(id) = str_field(
        &item.action_payload,
        &["request_id", "source_event_id", "event_id"],
    ) {
        return format!("{}:{id}", item.host_id);
    }
    if let Some(res_id) = item
        .resolution_event_id
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        return format!("{}:{res_id}", item.host_id);
    }
    format!(
        "{}:{}:{}:{}:{}",
        item.host_id,
        item.group_id,
        item.actor_id,
        kind_key(item.kind),
        item.since
    )
}

pub(super) fn parse_legacy_reply_items(
    body: &Value,
    title_map: &HashMap<String, String>,
) -> Vec<NeedsYouItem> {
    let Some(groups) = body
        .get("result")
        .and_then(|res| res.get("groups"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };

    let mut items = Vec::new();
    for group in groups {
        let Some(group_id) = group.get("group_id").and_then(Value::as_str) else {
            continue;
        };
        let pending = group
            .get("chet_breakdown")
            .and_then(|bd| bd.get("needs_user"))
            .and_then(Value::as_u64)
            .or_else(|| group.get("pending").and_then(Value::as_u64))
            .unwrap_or(0) as usize;
        if pending == 0 {
            continue;
        }
        let group_title = title_map
            .get(group_id)
            .cloned()
            .unwrap_or_else(|| group_id.to_owned());
        let revision = group.get("revision").and_then(Value::as_str).unwrap_or("0");
        let oldest_ts = group
            .get("oldest_ts")
            .and_then(Value::as_str)
            .map(str::to_owned);

        items.push(NeedsYouItem {
            id: format!("legacy-reply:{group_id}:{revision}:{pending}"),
            host_id: None,
            host_label: Some("本机".to_owned()),
            group_id: group_id.to_owned(),
            group_title: group_title.clone(),
            kind: NeedsYouKind::WaitingReply,
            title: format!("{group_title} 有 {pending} 条待回复消息"),
            summary: Some("点击打开主窗口处理待回复请求".to_owned()),
            actor_id: None,
            since: oldest_ts,
        });
    }
    items
}

pub(super) fn parse_groups_payload(body: &Value) -> Vec<GroupSummary> {
    let list = body
        .get("result")
        .and_then(|res| res.get("groups"))
        .or_else(|| body.get("groups"))
        .and_then(Value::as_array);
    let Some(list) = list else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|item| {
            let group_id = str_field(item, &["group_id", "id"])?;
            let title = str_field(item, &["title", "name"]).unwrap_or_else(|| group_id.clone());
            let state = str_field(item, &["state", "status"]);
            let running_actors = item
                .get("running_actors")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .or_else(|| item.get("actors").and_then(Value::as_array).map(Vec::len))
                .unwrap_or(0);
            Some(GroupSummary {
                host_id: None,
                group_id,
                title,
                state,
                running_actors,
            })
        })
        .collect()
}

pub(super) fn default_item_title(kind: NeedsYouKind, group_title: &str) -> String {
    match kind {
        NeedsYouKind::WaitingApproval => format!("{group_title} 需要审批"),
        NeedsYouKind::WaitingReply => format!("{group_title} 等待回复"),
        NeedsYouKind::MemberError => format!("{group_title} 成员异常"),
        NeedsYouKind::DoneUnread => format!("{group_title} 有已完成未读项"),
    }
}

pub(super) fn is_relevant_stream_event(value: &Value) -> bool {
    if value.get("needs_you").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    let kind = value
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let user_flag = value.get("user").and_then(Value::as_str);
    matches!(user_flag, Some("request" | "message"))
        || kind.contains("approval")
        || kind.contains("reply")
        || kind.contains("needs_you")
        || kind == "chat.message"
        || kind == "group.deleted"
}

pub(super) fn non_empty(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn str_field(obj: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(text) = obj
            .get(*key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            return Some(text.to_owned());
        }
    }
    None
}

pub(super) fn format_core_error(err: ClientError) -> String {
    err.to_string()
}
