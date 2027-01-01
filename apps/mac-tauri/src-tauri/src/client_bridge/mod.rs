//! Daemon 桥接层：基于共享 `crates/cccc-client-core` 统一管理多 Host 配对、Ed25519 签名、
//! SQLite 缓存、离线幂等动作队列与 `mark_read`，同时保留本机免配对回环 daemon 的兼容路径。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cccc_client_core::{ClientCore, CoreEvent};
pub use cccc_contracts::needs_you::NeedsYouKind;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

pub use crate::client_dto::{
    ActionViewDto, CoreEventDto, HostViewDto, RemoteInboxDto, RemoteMessageDto,
};
use crate::secure_store::MacKeychainStore;

pub use cccc_client_core::ActionRequest;

mod aggregate;
mod parsers;

use parsers::format_core_error;

pub const EVENT_NEEDS_YOU_UPDATED: &str = "cccc://needs-you-updated";
pub const EVENT_DAEMON_STATUS_CHANGED: &str = "cccc://daemon-status-changed";
pub const EVENT_CLIENT_CORE: &str = "cccc://client-core-event";
pub const EVENT_UPDATE_AVAILABLE: &str = "cccc://update-available";

const LOCAL_API_TIMEOUT: Duration = Duration::from_secs(5);
const LOCAL_STREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// 强提醒分类：菜单栏强角标与桌面弹窗仅聚焦需人工介入的 3 类，避免将 `done_unread` 误报。
pub fn is_urgent_kind(kind: NeedsYouKind) -> bool {
    matches!(
        kind,
        NeedsYouKind::WaitingApproval | NeedsYouKind::WaitingReply | NeedsYouKind::MemberError
    )
}

/// 单条需要用户关注的条目（聚合本机回环与 `ClientCore` 已配对远端 Host）。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NeedsYouItem {
    /// 跨 Host 唯一且刷新间稳定的去重键。
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_label: Option<String>,
    pub group_id: String,
    pub group_title: String,
    pub kind: NeedsYouKind,
    pub title: String,
    pub summary: Option<String>,
    pub actor_id: Option<String>,
    pub since: Option<String>,
}

/// 数据来源标记，便于前端与诊断区分共享核心、本机回环或兼容回退路径。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NeedsYouSource {
    /// 聚合自 `cccc-client-core`（含已配对远端 Host，可能同时合并本机免配对回环）。
    ClientCore,
    /// 本机免配对回环 `/api/v1/needs-you`。
    NeedsYouApi,
    /// 旧版未合入 `#22` 的本机 daemon 兼容回退。
    LegacyFallback,
    #[default]
    Offline,
}

/// 聚合后的 `needs-you` 快照，同时服务于菜单栏计数、原生通知与 Tauri Command。
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct NeedsYouSnapshot {
    pub total_count: usize,
    pub urgent_count: usize,
    pub waiting_approval: usize,
    pub waiting_reply: usize,
    pub member_error: usize,
    pub done_unread: usize,
    pub paired_host_count: usize,
    pub online_host_count: usize,
    pub items: Vec<NeedsYouItem>,
    pub source: NeedsYouSource,
    pub degraded_reason: Option<String>,
}

/// 面向桌面壳的轻量群组摘要（保持既有前端字段兼容，并附带可选 `host_id`）。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroupSummary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    pub group_id: String,
    pub title: String,
    pub state: Option<String>,
    pub running_actors: usize,
}

/// 统一桥接客户端：远端多 Host 全部委托给 `cccc_client_core::ClientCore`，
/// 同时保留本机免配对回环 daemon 的直连兼容路径。
#[derive(Clone)]
pub struct DaemonBridgeClient {
    core: Arc<ClientCore>,
    database_path: PathBuf,
    local_http: Client,
    local_stream_http: Client,
}

impl DaemonBridgeClient {
    /// 打开共享 `ClientCore`（SQLite 持久化 + macOS Keychain 私钥存储）并初始化本机回环 HTTP 客户端。
    pub fn open(database_path: &Path) -> Result<Self, String> {
        if let Some(parent) = database_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("创建 client-core 数据目录失败: {err}"))?;
        }
        let core = ClientCore::open(
            database_path.to_string_lossy().into_owned(),
            Arc::new(MacKeychainStore),
        )
        .map_err(format_core_error)?;

        let local_http = Client::builder()
            .timeout(LOCAL_API_TIMEOUT)
            .no_proxy()
            .build()
            .unwrap_or_else(|_| Client::new());
        let local_stream_http = Client::builder()
            .connect_timeout(LOCAL_STREAM_CONNECT_TIMEOUT)
            .no_proxy()
            .build()
            .unwrap_or_else(|_| Client::new());

        Ok(Self {
            core,
            database_path: database_path.to_owned(),
            local_http,
            local_stream_http,
        })
    }

    // ------------------------------------------------------------------------
    // 共享 ClientCore 生命周期与多 Host 能力
    // ------------------------------------------------------------------------

    pub async fn start_core(&self) -> Result<(), String> {
        self.core.clone().start().await.map_err(format_core_error)
    }

    pub fn stop_core(&self) {
        self.core.stop();
    }

    pub fn subscribe_core_events(&self) -> broadcast::Receiver<CoreEvent> {
        self.core.subscribe()
    }

    pub async fn pair_host(
        &self,
        base_url: Option<String>,
        qr_payload: String,
        device_name: String,
        label: String,
        relay_auth_token: Option<String>,
    ) -> Result<HostViewDto, String> {
        let name = if device_name.trim().is_empty() {
            "4C Mac".to_owned()
        } else {
            device_name
        };
        let token = relay_auth_token
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let res = if token.is_some() {
            self.core
                .clone()
                .pair_with_relay_token(base_url, qr_payload, name, label, token)
                .await
        } else {
            self.core
                .clone()
                .pair(base_url, qr_payload, name, label)
                .await
        };
        res.map(Into::into).map_err(format_core_error)
    }

    pub fn list_hosts(&self) -> Result<Vec<HostViewDto>, String> {
        let hosts = self.core.hosts().map_err(format_core_error)?;
        if hosts.is_empty() {
            return Ok(Vec::new());
        }
        let mut lan = self.paired_lan_urls().unwrap_or_default();
        Ok(hosts
            .into_iter()
            .map(|view| {
                let mut dto = HostViewDto::from(view);
                dto.lan_url = lan.remove(&dto.host_id);
                dto
            })
            .collect())
    }

    // HostView 尚未暴露核心动态学习的 LAN 地址。只读这两列，不另存容易过期的地址。
    // 若数据库忙或旧版本缺列，沿用 HostView 的直连地址。
    fn paired_lan_urls(&self) -> rusqlite::Result<HashMap<String, String>> {
        let db = rusqlite::Connection::open_with_flags(
            &self.database_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        db.busy_timeout(Duration::ZERO)?;
        let mut statement =
            db.prepare("SELECT host_id, lan_url FROM hosts WHERE lan_url IS NOT NULL")?;
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
    }

    pub async fn set_host_address(&self, host_id: String, base_url: String) -> Result<(), String> {
        self.core
            .clone()
            .set_host_address(host_id, base_url)
            .await
            .map_err(format_core_error)
    }

    pub async fn set_host_relay(
        &self,
        host_id: String,
        relay_url: Option<String>,
        relay_auth_token: Option<String>,
    ) -> Result<(), String> {
        self.core
            .clone()
            .set_host_relay(host_id, relay_url, relay_auth_token)
            .await
            .map_err(format_core_error)
    }

    pub async fn remove_host(&self, host_id: String) -> Result<(), String> {
        self.core
            .remove_host(host_id)
            .await
            .map_err(format_core_error)
    }

    pub async fn refresh_hosts(&self, host_id: Option<String>) -> Result<RemoteInboxDto, String> {
        if let Some(id) = host_id.filter(|v| !v.trim().is_empty()) {
            self.core
                .refresh_host(id)
                .await
                .map_err(format_core_error)?;
            return self.remote_inbox();
        }
        self.core
            .refresh()
            .await
            .map(Into::into)
            .map_err(format_core_error)
    }

    pub fn remote_inbox(&self) -> Result<RemoteInboxDto, String> {
        self.core.inbox().map(Into::into).map_err(format_core_error)
    }

    pub async fn remote_messages(
        &self,
        host_id: String,
        group_id: String,
        limit: u32,
        sync: bool,
    ) -> Result<Vec<RemoteMessageDto>, String> {
        let messages = if sync {
            self.core.sync_messages(host_id, group_id, limit).await
        } else {
            self.core.messages(host_id, group_id, limit)
        };
        messages
            .map(|list| list.into_iter().map(Into::into).collect())
            .map_err(format_core_error)
    }

    pub async fn mark_read(
        &self,
        host_id: String,
        group_id: String,
        event_id: String,
    ) -> Result<(), String> {
        self.core
            .mark_read(host_id, group_id, event_id)
            .await
            .map_err(format_core_error)
    }

    pub async fn submit_action(
        &self,
        host_id: String,
        request: ActionRequest,
        idempotency_key: Option<String>,
    ) -> Result<ActionViewDto, String> {
        self.core
            .submit(host_id, request, idempotency_key)
            .await
            .map(Into::into)
            .map_err(format_core_error)
    }

    pub fn list_actions(&self, host_id: String) -> Result<Vec<ActionViewDto>, String> {
        self.core
            .actions(host_id)
            .map(|list| list.into_iter().map(Into::into).collect())
            .map_err(format_core_error)
    }

    pub fn discard_action(&self, host_id: String, action_id: String) -> Result<bool, String> {
        self.core
            .discard_action(host_id, action_id)
            .map_err(format_core_error)
    }
}
