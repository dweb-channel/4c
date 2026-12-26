use cccc_contracts::companion::DeviceScope;
use cccc_contracts::needs_you::NeedsYouKind;

use crate::ActionState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Enum))]
pub enum HostStatus {
    Online,
    Offline,
    /// Kept only so the app can say so; pair again or remove it.
    Revoked,
}

/// How the Host was last reached.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Enum))]
pub enum TransportMode {
    Direct,
    /// Through the relay, which cannot read what passes.
    Relay,
    #[default]
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct HostView {
    pub host_id: String,
    /// Empty for a Host that is only reachable through its relay.
    pub base_url: String,
    pub label: String,
    pub device_id: String,
    pub scopes: Vec<DeviceScope>,
    pub status: HostStatus,
    pub transport_mode: TransportMode,
    pub relay_url: Option<String>,
    /// For comparing with the one the Host shows. Absent until its key is known, and
    /// the relay is not used before then.
    pub e2ee_fingerprint: Option<String>,
    /// When the Host built the inbox data shown for it.
    pub synced_at: Option<String>,
}

/// A permission that can be allowed or denied in one tap.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct Approval {
    pub generation: String,
    pub request_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct InboxEntry {
    /// Unique across Hosts and stable between refreshes; use it as the list key.
    pub key: String,
    pub host_id: String,
    pub group_id: String,
    pub actor_id: String,
    pub kind: NeedsYouKind,
    pub since: String,
    pub summary: String,
    /// The message to reply to or open.
    pub event_id: Option<String>,
    /// Absent for approvals that need a form or an answer rather than yes or no.
    pub approval: Option<Approval>,
    /// The structured question (`reply_question`) as JSON, if one was asked.
    pub question_json: Option<String>,
    /// This device already answered; the Host has not confirmed it yet.
    pub action_state: Option<ActionState>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct GroupSummary {
    pub host_id: String,
    pub group_id: String,
    pub title: String,
    pub unread_count: u32,
    pub running_count: u32,
    pub needs_you_count: u32,
}

/// Every Host's inbox, most urgent first.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct Inbox {
    pub hosts: Vec<HostView>,
    pub entries: Vec<InboxEntry>,
    pub groups: Vec<GroupSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct Message {
    pub host_id: String,
    pub group_id: String,
    pub event_id: String,
    pub ts: String,
    pub by: String,
    pub text: String,
    pub reply_to: Option<String>,
    /// The whole ledger event, for attachments and other optional fields.
    pub event_json: String,
}

/// Something changed; read the matching data again.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Enum))]
pub enum CoreEvent {
    HostChanged {
        host_id: String,
    },
    InboxChanged {
        host_id: String,
    },
    MessagesChanged {
        host_id: String,
        group_id: String,
    },
    ActionChanged {
        host_id: String,
        action_id: String,
    },
    /// The listener was too slow and missed changes; read everything again.
    Resync,
}
