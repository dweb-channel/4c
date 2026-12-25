use cccc_contracts::companion::DeviceScope;
use cccc_contracts::reply_question::Answer;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ClientError;

/// Something the user decided. It is stored first and sent when the Host can be
/// reached, always with the same key, so the Host applies it at most once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[cfg_attr(feature = "mobile", derive(uniffi::Enum))]
pub enum ActionRequest {
    /// Allows or denies one permission.
    Decide {
        group_id: String,
        actor_id: String,
        generation: String,
        request_id: String,
        allow: bool,
    },
    /// Answers a reply request, with a choice, with text, or a choice and a note.
    Answer {
        group_id: String,
        source_event_id: String,
        option_id: Option<String>,
        text: Option<String>,
    },
    Reply {
        group_id: String,
        event_id: String,
        text: String,
    },
    /// An empty `to` uses the Group's default recipient.
    Send {
        group_id: String,
        to: Vec<String>,
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Enum))]
pub enum ActionState {
    Pending,
    Done,
    /// The Host refused it. It is never sent again.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct ActionView {
    /// Also the idempotency key the Host sees.
    pub action_id: String,
    pub host_id: String,
    pub request: ActionRequest,
    pub state: ActionState,
    pub created_at: String,
    /// The Host's reason, for a failed action.
    pub error_code: Option<String>,
    pub error_detail: Option<String>,
}

impl ActionRequest {
    pub fn group_id(&self) -> &str {
        match self {
            Self::Decide { group_id, .. }
            | Self::Answer { group_id, .. }
            | Self::Reply { group_id, .. }
            | Self::Send { group_id, .. } => group_id,
        }
    }

    pub(crate) fn scope(&self) -> DeviceScope {
        match self {
            Self::Decide { .. } => DeviceScope::Approve,
            _ => DeviceScope::Reply,
        }
    }

    /// What this settles. Only one decision per subject can be under way.
    pub(crate) fn subject(&self) -> Option<String> {
        match self {
            Self::Decide {
                group_id,
                actor_id,
                generation,
                request_id,
                ..
            } => Some(decision_subject(group_id, actor_id, generation, request_id)),
            Self::Answer {
                group_id,
                source_event_id,
                ..
            } => Some(answer_subject(group_id, source_event_id)),
            Self::Reply { .. } | Self::Send { .. } => None,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), ClientError> {
        let filled = |values: &[&String]| values.iter().all(|value| !value.trim().is_empty());
        let valid = match self {
            Self::Decide {
                group_id,
                actor_id,
                generation,
                request_id,
                ..
            } => filled(&[group_id, actor_id, generation, request_id]),
            Self::Answer {
                group_id,
                source_event_id,
                option_id,
                text,
            } => {
                filled(&[group_id, source_event_id])
                    && (option_id.is_some() || text.is_some())
                    && option_id.iter().chain(text).all(|value| filled(&[value]))
            }
            Self::Reply {
                group_id,
                event_id,
                text,
            } => filled(&[group_id, event_id, text]),
            Self::Send { group_id, text, .. } => filled(&[group_id, text]),
        };
        if valid {
            Ok(())
        } else {
            Err(ClientError::invalid("the action is incomplete"))
        }
    }

    /// The path below `/api/v1` and the body.
    pub(crate) fn call(&self, key: &str) -> Result<(Vec<&str>, Value), ClientError> {
        Ok(match self {
            Self::Decide {
                group_id,
                actor_id,
                generation,
                request_id,
                allow,
            } => (
                vec![
                    "groups", group_id, "actors", actor_id, "headless", "control",
                ],
                json!({
                    "action": "permission",
                    "generation": generation,
                    "request_id": request_id,
                    "allow": allow,
                    "idempotency_key": key,
                }),
            ),
            Self::Answer {
                group_id,
                source_event_id,
                option_id,
                text,
            } => {
                // A choice with a note is version 2 of the answer format.
                let noted = option_id.is_some() && text.is_some();
                let answer = Answer {
                    v: if noted { 2 } else { 1 },
                    option_id: option_id.clone(),
                    text: text.clone().filter(|_| !noted),
                    note: text.clone().filter(|_| noted),
                };
                (
                    vec![
                        "groups",
                        group_id,
                        "messages",
                        source_event_id,
                        "reply-request",
                        "answer",
                    ],
                    json!({"answer": serde_json::to_value(answer)?, "client_id": key}),
                )
            }
            // `/send` reads only `client_id`; the other message routes accept it too.
            Self::Reply {
                group_id,
                event_id,
                text,
            } => (
                vec!["groups", group_id, "reply"],
                json!({"reply_to": event_id, "text": text, "client_id": key}),
            ),
            Self::Send { group_id, to, text } => {
                let mut body = json!({"text": text, "message_mode": "send", "client_id": key});
                if !to.is_empty() {
                    body["to"] = json!(to);
                }
                (vec!["groups", group_id, "send"], body)
            }
        })
    }
}

pub(crate) fn decision_subject(
    group_id: &str,
    actor_id: &str,
    generation: &str,
    request_id: &str,
) -> String {
    json!(["decide", group_id, actor_id, generation, request_id]).to_string()
}

pub(crate) fn answer_subject(group_id: &str, source_event_id: &str) -> String {
    json!(["answer", group_id, source_event_id]).to_string()
}
