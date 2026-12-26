use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Canonical urgency classification for the cross-group "Needs You" inbox.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum NeedsYouKind {
    WaitingReply,
    WaitingApproval,
    MemberError,
    DoneUnread,
}

impl NeedsYouKind {
    /// Priority rank used to sort the cross-group queue (lower comes first).
    #[must_use]
    pub const fn priority_rank(self) -> u8 {
        match self {
            Self::WaitingApproval => 0,
            Self::WaitingReply => 1,
            Self::MemberError => 2,
            Self::DoneUnread => 3,
        }
    }
}

/// Lightweight cross-group attention item. Carries only a short single-line
/// summary and structured action parameters — never full message transcripts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NeedsYouItem {
    pub host_id: String,
    pub group_id: String,
    pub actor_id: String,
    pub kind: NeedsYouKind,
    pub since: String,
    pub summary: String,
    pub action_payload: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution_event_id: Option<String>,
}

/// Per-group lightweight counters returned alongside the attention queue.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupNeedsYouCounts {
    pub group_id: String,
    pub title: String,
    pub unread_count: usize,
    pub running_count: usize,
    pub needs_you_count: usize,
}

/// A non-terminal task marked `waiting_on = "user"`, surfaced read-only in the
/// unified "Needs You" summary without triggering push alerts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NeedsYouWaitingTask {
    pub group_id: String,
    pub task_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub assignee: String,
    pub updated_at: String,
}

/// Pending confirmation or permission card owned by a Chet session.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NeedsYouChetApproval {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chet_id: Option<String>,
    pub generation: String,
    pub request_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    pub since: String,
}

/// Cross-group "Needs You" projection consumed by client-core and PWA Waiting UI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NeedsYouSummary {
    pub host_id: String,
    pub generated_at: String,
    pub total_count: usize,
    pub items: Vec<NeedsYouItem>,
    pub groups: Vec<GroupNeedsYouCounts>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting_tasks: Vec<NeedsYouWaitingTask>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chet_approvals: Vec<NeedsYouChetApproval>,
}
