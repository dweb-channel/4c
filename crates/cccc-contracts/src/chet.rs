//! Stable references for facts observed by the global assistant.
use serde::{Deserialize, Serialize};

/// Read-only host provenance on a Chet-authored Group event. Clients must not
/// supply it when sending; the host derives it from the current Group.
pub const GROUP_AUTHOR_GENERATION_FIELD: &str = "_cccc_chet_group_generation";

/// A Group message delivered to the assistant.
///
/// The Group ledger owns the message text and attachments. These fields
/// identify their source and the registrations observed at admission; they
/// do not themselves grant access or prove that either registration is live.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupInput {
    pub group_id: String,
    pub group_generation: String,
    pub event_id: String,
    pub sender: GroupInputSender,
    #[serde(default)]
    pub reply_to: Option<String>,
}

/// The host verifies the sender against its source before registration. A
/// stored `User` label alone does not identify an authenticated administrator.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GroupInputSender {
    User,
    Actor {
        actor_id: String,
        actor_generation: String,
    },
}

/// A private IM chat message given to the assistant.
///
/// Unlike a Group input, no Group ledger holds this text, so the record keeps
/// it. `(platform, robot_code, message_id)` identifies one delivery from the
/// IM provider: a redelivery, or the same robot bound in several Groups,
/// registers the same input once. `group_id` names the Group whose IM bridge
/// carried the message; it is a label, not a reply destination.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImInput {
    pub platform: String,
    pub robot_code: String,
    pub chat_id: String,
    pub message_id: String,
    pub sender_id: String,
    #[serde(default)]
    pub sender_name: String,
    pub group_id: String,
    pub text: String,
    #[serde(default)]
    pub has_attachments: bool,
    /// Files stored before the input was recorded. They are not part of the
    /// delivery identity: a redelivery whose downloads came out differently is
    /// the same input.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<ImAttachment>,
    /// Attachments whose download failed; the message is kept without them.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub attachments_failed: u32,
}

/// One file of an IM input, stored in the receiving Group's blob store.
/// `path` is relative to that Group's state directory, as for Group IM
/// attachments, and content-addressed.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImAttachment {
    pub kind: String,
    pub path: String,
    pub title: String,
    #[serde(default)]
    pub mime_type: String,
    pub bytes: u64,
    pub sha256: String,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// Whether the assistant's answer to an IM input reached the chat.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImDeliveryStatus {
    Sent,
    Failed,
    /// No message of its own: another reply, such as `/stop`'s, already
    /// reported this outcome to the chat.
    Covered,
}

/// Unattended mode: while it is on, Group messages addressed to the user are
/// also given to Chet, which acts for the user. It belongs to this instance's
/// user, not to any Group. The host sets `since` when the mode turns on and
/// copies only messages from that moment; a client never supplies it.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct UnattendedSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
}

impl UnattendedSettings {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}
