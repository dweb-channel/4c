//! What a managed adapter tells CCCC about a turn. Every name in these frames
//! is written here only: adapters build them and readers parse them.
//!
//! They share their shape with the Codex app-server, whose own frames pass
//! through unchanged, so a reader must expect fields these do not have.
use super::ToolFacts;
use serde::Deserialize;
use serde_json::{Value, json};
use std::borrow::Cow;

#[derive(Debug, PartialEq)]
pub(crate) enum ProtocolEvent<'a> {
    TurnStarted,
    TurnCompleted {
        status: &'a str,
        /// `null`, a reason, or an object with its `message` and `code`.
        error: Cow<'a, Value>,
    },
    MessageDelta {
        /// Which message this belongs to, when the provider tells them apart.
        item: Option<&'a str>,
        delta: &'a str,
    },
    ItemCompleted(Cow<'a, Value>),
    ThoughtDelta(&'a str),
    Plan(Cow<'a, [Value]>),
    ApprovalRequired {
        request_id: Option<&'a str>,
    },
    Tool(ToolActivity<'a>),
}

/// A tool call. One without both an item and a phase is passing progress,
/// which the journal leaves out.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct ToolActivity<'a> {
    pub(crate) title: &'a str,
    pub(crate) item: Option<&'a str>,
    /// `started`, `updated`, `completed` or `failed`.
    pub(crate) phase: Option<&'a str>,
    pub(crate) item_type: Option<&'a str>,
    pub(crate) detail: Option<&'a str>,
    pub(crate) facts: ToolFacts,
}

const TURN_STARTED: &str = "turn/started";
const TURN_COMPLETED: &str = "turn/completed";
const MESSAGE_DELTA: &str = "item/agentMessage/delta";
const ITEM_COMPLETED: &str = "item/completed";
const THOUGHT_DELTA: &str = "cccc/agentThought/delta";
const PLAN_UPDATED: &str = "cccc/planUpdated";
const APPROVAL_REQUIRED: &str = "cccc/approvalRequired";
const TOOL_ACTIVITY: &str = "cccc/toolActivity";

impl<'a> ProtocolEvent<'a> {
    pub(crate) fn completed(status: &'a str, error: impl Into<Value>) -> Self {
        Self::TurnCompleted {
            status,
            error: Cow::Owned(error.into()),
        }
    }

    /// The whole text of a finished message.
    pub(crate) fn message(item: Option<&str>, text: &str) -> Self {
        let mut message = json!({"type":"agentMessage","text":text});
        put(&mut message, "id", item);
        Self::item(message)
    }

    pub(crate) fn item(item: Value) -> Self {
        Self::ItemCompleted(Cow::Owned(item))
    }

    /// The text of a finished message, when that is what this is.
    pub(crate) fn finished_message(&self) -> Option<&str> {
        match self {
            Self::ItemCompleted(item) if item["type"] == "agentMessage" => {
                Some(item["text"].as_str().unwrap_or_default())
            }
            _ => None,
        }
    }

    pub(crate) fn frame(&self, thread: &str, turn: &str) -> Value {
        let mut params = json!({"turnId":turn});
        let method = match self {
            Self::TurnStarted => {
                params = json!({"turn":{"id":turn,"status":"inProgress"}});
                TURN_STARTED
            }
            Self::TurnCompleted { status, error } => {
                params = json!({"turn":{"id":turn,"status":status,"error":error}});
                TURN_COMPLETED
            }
            Self::MessageDelta { item, delta } => {
                put(&mut params, "itemId", *item);
                params["delta"] = json!(delta);
                MESSAGE_DELTA
            }
            Self::ItemCompleted(item) => {
                params["item"] = json!(item);
                ITEM_COMPLETED
            }
            Self::ThoughtDelta(delta) => {
                params["delta"] = json!(delta);
                THOUGHT_DELTA
            }
            Self::Plan(entries) => {
                params["entries"] = json!(entries);
                PLAN_UPDATED
            }
            Self::ApprovalRequired { request_id } => {
                put(&mut params, "request_id", *request_id);
                APPROVAL_REQUIRED
            }
            Self::Tool(call) => {
                params["title"] = json!(call.title);
                put(&mut params, "itemId", call.item);
                put(&mut params, "phase", call.phase);
                put(&mut params, "itemType", call.item_type);
                put(&mut params, "detail", call.detail);
                if call.facts != ToolFacts::default() {
                    params["facts"] = json!(call.facts);
                }
                TOOL_ACTIVITY
            }
        };
        params["threadId"] = json!(thread);
        json!({"method":method,"params":params})
    }

    /// `None` for every frame that is not one of these.
    pub(crate) fn parse(message: &'a Value) -> Option<Self> {
        let params = &message["params"];
        let text = |field: &str| params[field].as_str();
        Some(match message["method"].as_str()? {
            TURN_STARTED => Self::TurnStarted,
            TURN_COMPLETED => Self::TurnCompleted {
                // A turn that ended without saying how did not succeed.
                status: params["turn"]["status"].as_str().unwrap_or("failed"),
                error: Cow::Borrowed(&params["turn"]["error"]),
            },
            MESSAGE_DELTA => Self::MessageDelta {
                item: text("itemId"),
                delta: text("delta").unwrap_or_default(),
            },
            ITEM_COMPLETED => Self::ItemCompleted(Cow::Borrowed(&params["item"])),
            THOUGHT_DELTA => Self::ThoughtDelta(text("delta").unwrap_or_default()),
            PLAN_UPDATED => Self::Plan(Cow::Borrowed(
                params["entries"].as_array().map_or(&[], Vec::as_slice),
            )),
            APPROVAL_REQUIRED => Self::ApprovalRequired {
                request_id: text("request_id"),
            },
            TOOL_ACTIVITY => Self::Tool(ToolActivity {
                title: text("title").unwrap_or_default(),
                item: text("itemId"),
                phase: text("phase"),
                item_type: text("itemType"),
                detail: text("detail"),
                facts: ToolFacts::deserialize(&params["facts"]).unwrap_or_default(),
            }),
            _ => return None,
        })
    }
}

/// The turn a frame names, in either place the app-server puts it.
pub(crate) fn turn_id(message: &Value) -> Option<&str> {
    message
        .pointer("/params/turnId")
        .or_else(|| message.pointer("/params/turn/id"))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
}

fn put(object: &mut Value, field: &str, value: Option<&str>) {
    if let Some(value) = value {
        object[field] = json!(value);
    }
}
