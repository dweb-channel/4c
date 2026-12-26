//! `cccc-client-core` 领域模型到 Tauri IPC JSON DTO 的薄映射层。
//!
//! 保持 `crates/cccc-client-core` 零侵入改动，同时为前端提供稳定的 serde 序列化格式。

use cccc_client_core::{
    ActionRequest, ActionState, ActionView, Approval, CoreEvent, GroupSummary as CoreGroupSummary,
    HostStatus, HostView, Inbox, InboxEntry, Message, TransportMode,
};
use cccc_contracts::companion::DeviceScope;
use cccc_contracts::needs_you::NeedsYouKind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostStatusDto {
    Online,
    Offline,
    Revoked,
}

impl From<HostStatus> for HostStatusDto {
    fn from(status: HostStatus) -> Self {
        match status {
            HostStatus::Online => Self::Online,
            HostStatus::Offline => Self::Offline,
            HostStatus::Revoked => Self::Revoked,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportModeDto {
    Direct,
    Relay,
    Offline,
}

impl From<TransportMode> for TransportModeDto {
    fn from(mode: TransportMode) -> Self {
        match mode {
            TransportMode::Direct => Self::Direct,
            TransportMode::Relay => Self::Relay,
            TransportMode::Offline => Self::Offline,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HostViewDto {
    pub host_id: String,
    pub base_url: String,
    pub label: String,
    pub device_id: String,
    pub scopes: Vec<DeviceScope>,
    pub status: HostStatusDto,
    pub synced_at: Option<String>,
    pub relay_url: Option<String>,
    pub e2ee_fingerprint: Option<String>,
    pub transport_mode: TransportModeDto,
}

impl From<HostView> for HostViewDto {
    fn from(view: HostView) -> Self {
        Self {
            host_id: view.host_id,
            base_url: view.base_url,
            label: view.label,
            device_id: view.device_id,
            scopes: view.scopes,
            status: view.status.into(),
            synced_at: view.synced_at,
            relay_url: view.relay_url,
            e2ee_fingerprint: view.e2ee_fingerprint,
            transport_mode: view.transport_mode.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionStateDto {
    Pending,
    Done,
    Failed,
}

impl From<ActionState> for ActionStateDto {
    fn from(state: ActionState) -> Self {
        match state {
            ActionState::Pending => Self::Pending,
            ActionState::Done => Self::Done,
            ActionState::Failed => Self::Failed,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActionViewDto {
    pub action_id: String,
    pub host_id: String,
    pub request: ActionRequest,
    pub state: ActionStateDto,
    pub created_at: String,
    pub error_code: Option<String>,
    pub error_detail: Option<String>,
}

impl From<ActionView> for ActionViewDto {
    fn from(view: ActionView) -> Self {
        Self {
            action_id: view.action_id,
            host_id: view.host_id,
            request: view.request,
            state: view.state.into(),
            created_at: view.created_at,
            error_code: view.error_code,
            error_detail: view.error_detail,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApprovalDto {
    pub generation: String,
    pub request_id: String,
}

impl From<Approval> for ApprovalDto {
    fn from(value: Approval) -> Self {
        Self {
            generation: value.generation,
            request_id: value.request_id,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InboxEntryDto {
    pub key: String,
    pub host_id: String,
    pub group_id: String,
    pub actor_id: String,
    pub kind: NeedsYouKind,
    pub since: String,
    pub summary: String,
    pub event_id: Option<String>,
    pub approval: Option<ApprovalDto>,
    pub question_json: Option<String>,
    pub action_state: Option<ActionStateDto>,
}

impl From<InboxEntry> for InboxEntryDto {
    fn from(entry: InboxEntry) -> Self {
        Self {
            key: entry.key,
            host_id: entry.host_id,
            group_id: entry.group_id,
            actor_id: entry.actor_id,
            kind: entry.kind,
            since: entry.since,
            summary: entry.summary,
            event_id: entry.event_id,
            approval: entry.approval.map(Into::into),
            question_json: entry.question_json,
            action_state: entry.action_state.map(Into::into),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteGroupSummaryDto {
    pub host_id: String,
    pub group_id: String,
    pub title: String,
    pub unread_count: u32,
    pub running_count: u32,
    pub needs_you_count: u32,
}

impl From<CoreGroupSummary> for RemoteGroupSummaryDto {
    fn from(group: CoreGroupSummary) -> Self {
        Self {
            host_id: group.host_id,
            group_id: group.group_id,
            title: group.title,
            unread_count: group.unread_count,
            running_count: group.running_count,
            needs_you_count: group.needs_you_count,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteInboxDto {
    pub hosts: Vec<HostViewDto>,
    pub entries: Vec<InboxEntryDto>,
    pub groups: Vec<RemoteGroupSummaryDto>,
}

impl From<Inbox> for RemoteInboxDto {
    fn from(inbox: Inbox) -> Self {
        Self {
            hosts: inbox.hosts.into_iter().map(Into::into).collect(),
            entries: inbox.entries.into_iter().map(Into::into).collect(),
            groups: inbox.groups.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteMessageDto {
    pub host_id: String,
    pub group_id: String,
    pub event_id: String,
    pub ts: String,
    pub by: String,
    pub text: String,
    pub reply_to: Option<String>,
    pub event_json: String,
}

impl From<Message> for RemoteMessageDto {
    fn from(msg: Message) -> Self {
        Self {
            host_id: msg.host_id,
            group_id: msg.group_id,
            event_id: msg.event_id,
            ts: msg.ts,
            by: msg.by,
            text: msg.text,
            reply_to: msg.reply_to,
            event_json: msg.event_json,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CoreEventDto {
    HostChanged { host_id: String },
    InboxChanged { host_id: String },
    MessagesChanged { host_id: String, group_id: String },
    ActionChanged { host_id: String, action_id: String },
    Resync,
}

impl From<CoreEvent> for CoreEventDto {
    fn from(event: CoreEvent) -> Self {
        match event {
            CoreEvent::HostChanged { host_id } => Self::HostChanged { host_id },
            CoreEvent::InboxChanged { host_id } => Self::InboxChanged { host_id },
            CoreEvent::MessagesChanged { host_id, group_id } => {
                Self::MessagesChanged { host_id, group_id }
            }
            CoreEvent::ActionChanged { host_id, action_id } => {
                Self::ActionChanged { host_id, action_id }
            }
            CoreEvent::Resync => Self::Resync,
        }
    }
}
