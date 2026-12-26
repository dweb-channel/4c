//! What the DingTalk bridge remembers of each chat. The Web shows it whether or
//! not the bridge itself is compiled in.
use cccc_core::HomeLayout;
use serde_json::{Value, json};
use std::collections::HashMap;

pub(super) const PLATFORM: &str = "dingtalk";

#[derive(Clone)]
pub(super) struct SessionWebhook {
    pub(super) url: String,
    pub(super) expires_at: i64,
    pub(super) robot_code: String,
    pub(super) conversation_type: String,
    pub(super) user_id: String,
    pub(super) user_name: String,
}

/// What the last message of each chat told about it: its conversation type,
/// and for a private chat the one person in it.
pub(super) struct ChatMeta {
    pub(super) conversation_type: String,
    pub(super) user_id: String,
    pub(super) user_name: String,
}

pub(super) fn chat_meta(home: &HomeLayout, group_id: &str) -> HashMap<String, ChatMeta> {
    load_sessions(home, group_id)
        .into_iter()
        .map(|(chat_id, session)| {
            (
                chat_id,
                ChatMeta {
                    conversation_type: session.conversation_type,
                    user_id: session.user_id,
                    user_name: session.user_name,
                },
            )
        })
        .collect()
}

pub(super) fn load_sessions(home: &HomeLayout, group_id: &str) -> HashMap<String, SessionWebhook> {
    let path = home
        .groups_dir()
        .join(group_id)
        .join("state/im_dingtalk_sessions.json");
    let Ok(raw) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&raw) else {
        return HashMap::new();
    };
    value
        .get("conversations")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(chat_id, entry)| {
            Some((
                chat_id.clone(),
                SessionWebhook {
                    url: entry.get("session_webhook")?.as_str()?.to_owned(),
                    expires_at: entry.get("session_webhook_expires_at")?.as_i64().or_else(
                        || {
                            entry
                                .get("session_webhook_expires_at")?
                                .as_f64()
                                .map(|value| value as i64)
                        },
                    )?,
                    robot_code: entry
                        .get("robot_code")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    conversation_type: entry
                        .get("conversation_type")
                        .and_then(Value::as_str)
                        .filter(|value| !value.trim().is_empty())
                        .map(str::to_owned)
                        .or_else(|| match entry.get("chat_type").and_then(Value::as_str) {
                            Some("p2p") => Some("1".to_owned()),
                            Some("group") => Some("2".to_owned()),
                            _ => None,
                        })
                        .unwrap_or_default(),
                    user_id: entry
                        .get("user_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    user_name: entry
                        .get("user_name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                },
            ))
        })
        .collect()
}

pub(super) fn save_session(
    home: &HomeLayout,
    group_id: &str,
    chat_id: &str,
    session: &SessionWebhook,
) -> Result<(), String> {
    let path = home
        .groups_dir()
        .join(group_id)
        .join("state/im_dingtalk_sessions.json");
    let mut value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or_else(|| json!({"conversations":{}}));
    if !value["conversations"].is_object() {
        value["conversations"] = json!({});
    }
    let mut entry = json!({
        "session_webhook":session.url,
        "session_webhook_expires_at":session.expires_at,
    });
    if !session.robot_code.is_empty() {
        entry["robot_code"] = json!(session.robot_code);
    }
    if !session.conversation_type.is_empty() {
        entry["conversation_type"] = json!(session.conversation_type);
    }
    if !session.user_id.is_empty() {
        entry["user_id"] = json!(session.user_id);
    }
    if !session.user_name.is_empty() {
        entry["user_name"] = json!(session.user_name);
    }
    value["conversations"][chat_id] = entry;
    cccc_core::fs::write_json(&path, &value).map_err(|error| error.to_string())
}
