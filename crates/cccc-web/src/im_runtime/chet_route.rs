//! Where an inbound private IM message goes: its Group, as before, or Chet.
//!
//! Only a direct (one-to-one) chat that its Group's administrator switched to
//! Chet, and only its owner's messages, reach Chet. Group chats, chats of
//! unknown type and chats never switched keep the Group route.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The kind of IM conversation, as recorded with an authorized chat.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum ChatType {
    #[serde(rename = "direct")]
    Direct,
    #[serde(rename = "group")]
    Group,
    /// A record from before chat types were stored, or an unrecognised value.
    #[default]
    #[serde(rename = "")]
    Unknown,
}

/// The destination chosen for an authorized chat. Absent means `Group`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ChatRoute {
    #[default]
    Group,
    Chet,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RouteContext<'a> {
    pub chat_type: ChatType,
    pub route: ChatRoute,
    pub owner_user_id: &'a str,
    pub sender_id: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InboundRoute {
    Group,
    Chet,
    /// A Chet-routed chat, but not from its owner: nothing reaches Chet.
    NotOwner,
}

pub(crate) fn inbound_route(context: &RouteContext<'_>) -> InboundRoute {
    if context.chat_type != ChatType::Direct || context.route != ChatRoute::Chet {
        return InboundRoute::Group;
    }
    let owner = context.owner_user_id.trim();
    if owner.is_empty() || owner != context.sender_id.trim() {
        return InboundRoute::NotOwner;
    }
    InboundRoute::Chet
}

pub(crate) fn chat_type_from_dingtalk(conversation_type: &str) -> ChatType {
    match conversation_type.trim() {
        "1" => ChatType::Direct,
        "2" => ChatType::Group,
        _ => ChatType::Unknown,
    }
}

/// `/stop`, written as IM commands are: any case, with an optional `@bot`.
pub(crate) fn is_stop_command(text: &str) -> bool {
    text.split_whitespace()
        .next()
        .and_then(|word| word.split('@').next())
        .is_some_and(|command| command.eq_ignore_ascii_case("/stop"))
}

pub(crate) const NOT_OWNER_NOTICE: &str = "此通道仅响应主人的指令，你的消息未发送给 Chet。";

/// At most one notice an hour per sender in each Group's bridge.
pub(crate) fn should_notify_not_owner(group_id: &str, sender_id: &str) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    static LAST: OnceLock<Mutex<HashMap<(String, String), Instant>>> = OnceLock::new();
    let mut last = LAST
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let now = Instant::now();
    last.retain(|_, at| now.duration_since(*at) < Duration::from_secs(3600));
    let key = (group_id.to_owned(), sender_id.to_owned());
    if last.contains_key(&key) {
        return false;
    }
    last.insert(key, now);
    true
}

/// The text returned to the chat for an IM input's outcome, as listed by the
/// daemon's `chet_history_im_work`. Every ending says something.
pub(crate) fn reply_text(outcome: &Value) -> String {
    match outcome["kind"].as_str() {
        Some("result") => {
            let result = &outcome["outcome"];
            let text = result["text"].as_str().unwrap_or_default().trim();
            let status = result["status"].as_str().unwrap_or_default();
            if status == "cancelled" {
                "已停止当前回复。".to_owned()
            } else if status == "completed" && !text.is_empty() {
                text.to_owned()
            } else if status == "completed" {
                "Chet 已完成处理，但没有返回文字内容。如需查看过程，请在 CCCC Web 的 Chet 对话中查看。"
                    .to_owned()
            } else {
                let reason = result["error"]
                    .as_str()
                    .filter(|error| !error.trim().is_empty())
                    .unwrap_or(status);
                format!(
                    "Chet 处理失败：{}。你可以直接重发，或在 CCCC Web 的 Chet 对话中查看详情。",
                    reason.trim()
                )
            }
        }
        _ => match outcome["reason"].as_str() {
            Some("cancelled") => "已取消，未开始处理。".to_owned(),
            _ => "Chet 暂时无法处理，这条消息没有执行，请稍后重新发送。".to_owned(),
        },
    }
}

/// One provider delivery, whichever Group bridge carried it. Chet history
/// enforces this identity when it registers the input.
#[cfg(test)]
pub(crate) fn im_idempotency_key(input: &cccc_contracts::chet::ImInput) -> String {
    format!(
        "im:{}:{}:{}",
        input.platform, input.robot_code, input.message_id
    )
}

/// The route fields stored with an authorized chat record.
pub(crate) fn stored_chat_type(item: &Value) -> ChatType {
    serde_json::from_value(item.get("chat_type").cloned().unwrap_or(Value::Null))
        .unwrap_or_default()
}

pub(crate) fn stored_route(item: &Value) -> ChatRoute {
    serde_json::from_value(item.get("route").cloned().unwrap_or(Value::Null)).unwrap_or_default()
}

/// Fill in each authorized chat's `chat_type`, `route`, `owner_user_id` and
/// `owner_name` for the Web. Values stored on the record win; otherwise a
/// DingTalk chat's type and, for a private chat, its one person come from
/// the last message the bridge saw in it.
pub(crate) fn enrich_authorized(home: &cccc_core::HomeLayout, group_id: &str, items: &mut [Value]) {
    let meta = super::dingtalk_sessions::chat_meta(home, group_id);
    for item in items.iter_mut() {
        let chat_id = item["chat_id"].as_str().unwrap_or_default().to_owned();
        let session = (item["platform"].as_str() == Some(super::dingtalk_sessions::PLATFORM))
            .then(|| meta.get(&chat_id))
            .flatten();
        let mut chat_type = stored_chat_type(item);
        if chat_type == ChatType::Unknown
            && let Some(session) = session
        {
            chat_type = chat_type_from_dingtalk(&session.conversation_type);
        }
        let mut owner_user_id = item["owner_user_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let mut owner_name = item["owner_name"].as_str().unwrap_or_default().to_owned();
        if chat_type == ChatType::Direct
            && owner_user_id.is_empty()
            && let Some(session) = session
        {
            owner_user_id = session.user_id.clone();
            owner_name = session.user_name.clone();
        }
        let route = stored_route(item);
        item["chat_type"] = serde_json::json!(chat_type);
        item["route"] = serde_json::json!(route);
        item["owner_user_id"] = Value::String(owner_user_id);
        item["owner_name"] = Value::String(owner_name);
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum RouteChangeError {
    NotFound,
    RequiresDirectChat,
    UnknownOwner,
}

/// Switch one authorized chat between its Group and Chet. Only a private chat
/// whose one person is known can go to Chet; that person becomes its owner,
/// fixed on the record so a later message cannot change who it is.
pub(crate) fn set_route(
    home: &cccc_core::HomeLayout,
    group_id: &str,
    state: &mut serde_json::Map<String, Value>,
    chat_id: &str,
    thread_id: &str,
    route: ChatRoute,
) -> Result<Value, RouteChangeError> {
    let authorized = state
        .get_mut("authorized")
        .and_then(Value::as_array_mut)
        .ok_or(RouteChangeError::NotFound)?;
    let item = authorized
        .iter_mut()
        .find(|item| cccc_core::im_state::same_chat_target(item, chat_id, thread_id))
        .ok_or(RouteChangeError::NotFound)?;
    let mut view = [item.clone()];
    enrich_authorized(home, group_id, &mut view);
    let [view] = view;
    if route == ChatRoute::Chet {
        if stored_chat_type(&view) != ChatType::Direct {
            return Err(RouteChangeError::RequiresDirectChat);
        }
        if view["owner_user_id"]
            .as_str()
            .unwrap_or_default()
            .is_empty()
        {
            return Err(RouteChangeError::UnknownOwner);
        }
        for key in ["chat_type", "owner_user_id", "owner_name"] {
            item[key] = view[key].clone();
        }
    }
    item["route"] = serde_json::json!(route);
    Ok(serde_json::json!({"route": route}))
}

/// The stored route and owner of the authorized chat a message came from.
pub(crate) fn chat_route(
    home: &cccc_core::HomeLayout,
    group_id: &str,
    chat_id: &str,
) -> (ChatRoute, String) {
    let Ok(store) = cccc_core::GroupStore::new(home.clone()) else {
        return (ChatRoute::Group, String::new());
    };
    cccc_core::im_state::load(&store, group_id)
        .ok()
        .and_then(|value| {
            value["authorized"].as_array().and_then(|items| {
                items
                    .iter()
                    .find(|item| cccc_core::im_state::same_chat_target(item, chat_id, ""))
                    .map(|item| {
                        (
                            stored_route(item),
                            item["owner_user_id"]
                                .as_str()
                                .unwrap_or_default()
                                .to_owned(),
                        )
                    })
            })
        })
        .unwrap_or((ChatRoute::Group, String::new()))
}

#[cfg(test)]
#[path = "chet_route_tests.rs"]
mod tests;

/// One stored Group IM attachment as an IM input lists it. A value missing a
/// stored path or digest was not stored and is left out.
pub(crate) fn im_attachment(value: &Value) -> Option<cccc_contracts::chet::ImAttachment> {
    let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default();
    let path = text("path");
    let sha256 = text("sha256");
    if path.is_empty() || sha256.is_empty() {
        return None;
    }
    Some(cccc_contracts::chet::ImAttachment {
        kind: text("kind").to_owned(),
        path: path.to_owned(),
        title: text("title").to_owned(),
        mime_type: text("mime_type").to_owned(),
        bytes: value
            .get("bytes")
            .and_then(Value::as_u64)
            .unwrap_or_default(),
        sha256: sha256.to_owned(),
    })
}
