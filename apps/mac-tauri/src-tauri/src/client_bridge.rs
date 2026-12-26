//! Daemon 桥接层：基于共享 `crates/cccc-client-core` 统一管理多 Host 配对、Ed25519 签名、
//! SQLite 缓存、离线幂等动作队列与 `mark_read`，同时保留本机免配对回环 daemon 的兼容路径。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cccc_client_core::{ClientCore, ClientError, CoreEvent, HostStatus};
pub use cccc_contracts::needs_you::NeedsYouKind;
use cccc_contracts::needs_you::{NeedsYouItem as ContractNeedsYouItem, NeedsYouSummary};
use futures_util::StreamExt;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::broadcast;

pub use crate::client_dto::{
    ActionViewDto, CoreEventDto, HostViewDto, RemoteInboxDto, RemoteMessageDto,
};
use crate::secure_store::MacKeychainStore;

pub use cccc_client_core::ActionRequest;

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

fn kind_key(kind: NeedsYouKind) -> &'static str {
    match kind {
        NeedsYouKind::WaitingApproval => "waiting_approval",
        NeedsYouKind::WaitingReply => "waiting_reply",
        NeedsYouKind::MemberError => "member_error",
        NeedsYouKind::DoneUnread => "done_unread",
    }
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
        self.core
            .hosts()
            .map(|hosts| hosts.into_iter().map(Into::into).collect())
            .map_err(format_core_error)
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

    // ------------------------------------------------------------------------
    // 聚合视图：合并 ClientCore 已配对远端 Host + 本机免配对回环 daemon
    // ------------------------------------------------------------------------

    /// 拉取聚合后的 `needs-you` 快照：
    /// 1. 优先读取 `ClientCore` 本地 SQLite 缓存的已配对多 Host 收件箱（无阻塞）；
    /// 2. 如存在本机免配对回环 daemon 且其 `host_id` 未与已配对 Host 重复，则合并本机条目。
    pub async fn fetch_needs_you(&self, local_base_url: Option<&str>) -> NeedsYouSnapshot {
        let mut items: Vec<NeedsYouItem> = Vec::new();
        let mut paired_host_ids: HashSet<String> = HashSet::new();
        let mut paired_host_count = 0usize;
        let mut online_host_count = 0usize;
        let mut degraded_reason: Option<String> = None;

        match self.core.inbox() {
            Ok(inbox) => {
                paired_host_count = inbox.hosts.len();
                let mut host_labels: HashMap<String, String> = HashMap::new();
                for host in &inbox.hosts {
                    paired_host_ids.insert(host.host_id.clone());
                    if host.status == HostStatus::Online {
                        online_host_count = online_host_count.saturating_add(1);
                    }
                    let label = if host.label.trim().is_empty() {
                        host.host_id.clone()
                    } else {
                        host.label.clone()
                    };
                    host_labels.insert(host.host_id.clone(), label);
                }

                let mut group_titles: HashMap<(String, String), String> = HashMap::new();
                for group in &inbox.groups {
                    group_titles.insert(
                        (group.host_id.clone(), group.group_id.clone()),
                        group.title.clone(),
                    );
                }

                for entry in inbox.entries {
                    let group_title = group_titles
                        .get(&(entry.host_id.clone(), entry.group_id.clone()))
                        .cloned()
                        .unwrap_or_else(|| entry.group_id.clone());
                    let host_label = host_labels.get(&entry.host_id).cloned();
                    let title = default_item_title(entry.kind, &group_title);
                    items.push(NeedsYouItem {
                        id: entry.key,
                        host_id: Some(entry.host_id),
                        host_label,
                        group_id: entry.group_id,
                        group_title,
                        kind: entry.kind,
                        title,
                        summary: non_empty(&entry.summary),
                        actor_id: non_empty(&entry.actor_id),
                        since: non_empty(&entry.since),
                    });
                }
            }
            Err(err) => {
                degraded_reason = Some(format!("读取多 Host 缓存失败: {}", format_core_error(err)));
            }
        }

        let mut local_source = NeedsYouSource::Offline;
        if let Some(base_url) = local_base_url {
            let local_fetch = self.fetch_local_needs_you(base_url).await;
            local_source = local_fetch.source;
            if degraded_reason.is_none() {
                degraded_reason = local_fetch.degraded_reason;
            }
            let duplicate_host = local_fetch
                .host_id
                .as_deref()
                .is_some_and(|hid| paired_host_ids.contains(hid));
            if !duplicate_host {
                items.extend(local_fetch.items);
            }
        }

        // 按契约优先级排序：waiting_approval -> waiting_reply -> member_error -> done_unread，同级最新优先
        items.sort_by(|left, right| {
            left.kind
                .priority_rank()
                .cmp(&right.kind.priority_rank())
                .then_with(|| right.since.cmp(&left.since))
        });

        let waiting_approval = items
            .iter()
            .filter(|item| item.kind == NeedsYouKind::WaitingApproval)
            .count();
        let waiting_reply = items
            .iter()
            .filter(|item| item.kind == NeedsYouKind::WaitingReply)
            .count();
        let member_error = items
            .iter()
            .filter(|item| item.kind == NeedsYouKind::MemberError)
            .count();
        let done_unread = items
            .iter()
            .filter(|item| item.kind == NeedsYouKind::DoneUnread)
            .count();
        let urgent_count = waiting_approval
            .saturating_add(waiting_reply)
            .saturating_add(member_error);
        let total_count = items.len();

        let source = if paired_host_count > 0 {
            NeedsYouSource::ClientCore
        } else {
            local_source
        };

        NeedsYouSnapshot {
            total_count,
            urgent_count,
            waiting_approval,
            waiting_reply,
            member_error,
            done_unread,
            paired_host_count,
            online_host_count,
            items,
            source,
            degraded_reason,
        }
    }

    /// 拉取群组列表：合并本机免配对回环与 `ClientCore` 已配对远端 Host 群组。
    pub async fn fetch_groups(
        &self,
        local_base_url: Option<&str>,
    ) -> Result<Vec<GroupSummary>, String> {
        let mut results: Vec<GroupSummary> = Vec::new();
        let mut seen: HashSet<(Option<String>, String)> = HashSet::new();
        let mut paired_host_ids: HashSet<String> = HashSet::new();

        if let Ok(inbox) = self.core.inbox() {
            for host in &inbox.hosts {
                paired_host_ids.insert(host.host_id.clone());
            }
            for group in inbox.groups {
                let key = (Some(group.host_id.clone()), group.group_id.clone());
                if seen.insert(key) {
                    results.push(GroupSummary {
                        host_id: Some(group.host_id),
                        group_id: group.group_id,
                        title: group.title,
                        state: None,
                        running_actors: group.running_count as usize,
                    });
                }
            }
        }

        if let Some(base_url) = local_base_url {
            let duplicate_host = self
                .fetch_local_host_id(base_url)
                .await
                .as_deref()
                .is_some_and(|hid| paired_host_ids.contains(hid));
            if !duplicate_host && let Ok(local_groups) = self.fetch_local_groups(base_url).await {
                for group in local_groups {
                    if seen.insert((group.host_id.clone(), group.group_id.clone())) {
                        results.push(group);
                    }
                }
            }
        }

        if results.is_empty()
            && local_base_url.is_none()
            && self.list_hosts().unwrap_or_default().is_empty()
        {
            return Err("当前未连接本机 daemon，也未配对远端 Host。".to_owned());
        }
        Ok(results)
    }

    async fn fetch_local_host_id(&self, base_url: &str) -> Option<String> {
        let url = format!("{}/api/v1/host/identity", base_url.trim_end_matches('/'));
        let resp = self.local_http.get(&url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let body: Value = resp.json().await.ok()?;
        body.get("result")
            .and_then(|res| res.get("host_id"))
            .or_else(|| body.get("host_id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    }

    /// 订阅本机免配对回环 daemon 的 `/api/v1/events/stream`（SSE）；
    /// 已配对远端 Host 的事件流由 `ClientCore::start()` 内部自动托管。
    pub async fn watch_local_event_stream<F>(
        &self,
        base_url: &str,
        mut on_signal: F,
    ) -> Result<(), String>
    where
        F: FnMut(),
    {
        let url = format!("{}/api/v1/events/stream", base_url.trim_end_matches('/'));
        let resp = self
            .local_stream_http
            .get(&url)
            .header("Accept", "text/event-stream")
            .send()
            .await
            .map_err(|err| format!("连接本机事件流失败: {err}"))?;
        if !resp.status().is_success() {
            return Err(format!("本机事件流返回状态 {}", resp.status()));
        }

        let mut stream = resp.bytes_stream();
        let mut buffer = String::new();
        while let Some(chunk) = stream.next().await {
            let bytes = chunk.map_err(|err| format!("读取本机事件流中断: {err}"))?;
            buffer.push_str(&String::from_utf8_lossy(&bytes));

            while let Some(newline_pos) = buffer.find('\n') {
                let line = buffer[..newline_pos].trim_end_matches('\r').to_owned();
                buffer.drain(..=newline_pos);

                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                let payload = data.trim();
                if payload.is_empty() {
                    continue;
                }
                if let Ok(value) = serde_json::from_str::<Value>(payload)
                    && is_relevant_stream_event(&value)
                {
                    on_signal();
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------------
    // 本机免配对回环 daemon 兼容辅助（直接复用 cccc-contracts::needs_you）
    // ------------------------------------------------------------------------

    async fn fetch_local_needs_you(&self, base_url: &str) -> LocalNeedsYouResult {
        let endpoint = format!("{}/api/v1/needs-you", base_url.trim_end_matches('/'));
        match self.local_http.get(&endpoint).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(body) = resp.json::<Value>().await
                    && let Some(summary) = decode_contract_needs_you(&body)
                {
                    return convert_local_contract_summary(summary);
                }
            }
            Ok(resp)
                if matches!(
                    resp.status(),
                    StatusCode::NOT_FOUND
                        | StatusCode::NOT_IMPLEMENTED
                        | StatusCode::METHOD_NOT_ALLOWED
                ) =>
            {
                // 旧版 daemon 尚未提供 /api/v1/needs-you，走轻量兼容回退
            }
            Ok(resp) => {
                return LocalNeedsYouResult {
                    host_id: None,
                    items: Vec::new(),
                    source: NeedsYouSource::Offline,
                    degraded_reason: Some(format!("本机 needs-you 返回状态 {}", resp.status())),
                };
            }
            Err(err) => {
                return LocalNeedsYouResult {
                    host_id: None,
                    items: Vec::new(),
                    source: NeedsYouSource::Offline,
                    degraded_reason: Some(format!("连接本机 daemon 失败: {err}")),
                };
            }
        }

        self.fetch_local_needs_you_legacy(base_url).await
    }

    async fn fetch_local_needs_you_legacy(&self, base_url: &str) -> LocalNeedsYouResult {
        let groups = self.fetch_local_groups(base_url).await.unwrap_or_default();
        let title_map: HashMap<String, String> = groups
            .into_iter()
            .map(|group| (group.group_id, group.title))
            .collect();

        let summary_url = format!(
            "{}/api/v1/reply-requests/summary",
            base_url.trim_end_matches('/')
        );
        let resp = match self.local_http.get(&summary_url).send().await {
            Ok(resp) => resp,
            Err(err) => {
                return LocalNeedsYouResult {
                    host_id: None,
                    items: Vec::new(),
                    source: NeedsYouSource::Offline,
                    degraded_reason: Some(format!("拉取本机待回复摘要失败: {err}")),
                };
            }
        };
        if !resp.status().is_success() {
            return LocalNeedsYouResult {
                host_id: None,
                items: Vec::new(),
                source: NeedsYouSource::LegacyFallback,
                degraded_reason: Some(format!("本机待回复摘要返回状态 {}", resp.status())),
            };
        }
        let body: Value = match resp.json().await {
            Ok(val) => val,
            Err(err) => {
                return LocalNeedsYouResult {
                    host_id: None,
                    items: Vec::new(),
                    source: NeedsYouSource::LegacyFallback,
                    degraded_reason: Some(format!("解析本机待回复摘要失败: {err}")),
                };
            }
        };

        let items = parse_legacy_reply_items(&body, &title_map);
        LocalNeedsYouResult {
            host_id: None,
            items,
            source: NeedsYouSource::LegacyFallback,
            degraded_reason: None,
        }
    }

    async fn fetch_local_groups(&self, base_url: &str) -> Result<Vec<GroupSummary>, String> {
        let url = format!("{}/api/v1/groups", base_url.trim_end_matches('/'));
        let resp = self
            .local_http
            .get(&url)
            .send()
            .await
            .map_err(|err| format!("请求 /api/v1/groups 失败: {err}"))?;
        if !resp.status().is_success() {
            return Err(format!("/api/v1/groups 返回状态 {}", resp.status()));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|err| format!("解析 /api/v1/groups 失败: {err}"))?;
        Ok(parse_groups_payload(&body))
    }
}

struct LocalNeedsYouResult {
    host_id: Option<String>,
    items: Vec<NeedsYouItem>,
    source: NeedsYouSource,
    degraded_reason: Option<String>,
}

fn decode_contract_needs_you(body: &Value) -> Option<NeedsYouSummary> {
    if body.get("ok").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let result = body.get("result").unwrap_or(body).clone();
    serde_json::from_value::<NeedsYouSummary>(result).ok()
}

fn convert_local_contract_summary(summary: NeedsYouSummary) -> LocalNeedsYouResult {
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

fn parse_legacy_reply_items(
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

fn parse_groups_payload(body: &Value) -> Vec<GroupSummary> {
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

fn default_item_title(kind: NeedsYouKind, group_title: &str) -> String {
    match kind {
        NeedsYouKind::WaitingApproval => format!("{group_title} 需要审批"),
        NeedsYouKind::WaitingReply => format!("{group_title} 等待回复"),
        NeedsYouKind::MemberError => format!("{group_title} 成员异常"),
        NeedsYouKind::DoneUnread => format!("{group_title} 有已完成未读项"),
    }
}

fn is_relevant_stream_event(value: &Value) -> bool {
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

fn non_empty(raw: &str) -> Option<String> {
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

fn format_core_error(err: ClientError) -> String {
    err.to_string()
}
