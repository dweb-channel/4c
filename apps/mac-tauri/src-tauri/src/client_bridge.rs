//! Daemon 桥接层：对齐 Epic #21 的 `#22`（`GET /api/v1/needs-you`）与 `#23`（`cccc-client-core`）契约。
//!
//! 当前阶段通过 HTTP/SSE 直接与本地或外部 daemon 通信，并对尚未合入 `#22` 的旧版 daemon
//! 优雅回退到 `/api/v1/reply-requests/summary` 与 `/api/v1/groups`。
//! 待 `#23` `crates/cccc-client-core` 落盘后，只需替换本模块内部传输实现，
//! 上层 Tauri Commands、菜单栏与原生通知接口保持零破坏性变更。

use std::collections::HashMap;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const EVENT_NEEDS_YOU_UPDATED: &str = "cccc://needs-you-updated";
pub const EVENT_DAEMON_STATUS_CHANGED: &str = "cccc://daemon-status-changed";
pub const EVENT_UPDATE_AVAILABLE: &str = "cccc://update-available";

const API_TIMEOUT: Duration = Duration::from_secs(5);
const STREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// 待处理项类型，对应 Issue #22 / #24 通知分类。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NeedsYouKind {
    WaitingApproval,
    WaitingReply,
}

impl NeedsYouKind {
    pub fn from_raw(raw: &str) -> Self {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.contains("approv") || lower.contains("confirm") || lower.contains("permission") {
            Self::WaitingApproval
        } else {
            Self::WaitingReply
        }
    }
}

/// 单条需要用户介入的条目。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NeedsYouItem {
    /// 稳定去重键（事件 ID、审批 ID 或兼容模式下的群组+修订号）。
    pub id: String,
    pub group_id: String,
    pub group_title: String,
    pub kind: NeedsYouKind,
    pub title: String,
    pub summary: Option<String>,
    pub actor_id: Option<String>,
    pub created_at: Option<String>,
}

/// 数据来源标记，方便前端与诊断区分 `#22` 正式接口与兼容回退路径。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NeedsYouSource {
    NeedsYouApi,
    LegacyFallback,
    #[default]
    Offline,
}

/// 聚合后的 `needs-you` 快照，同时服务于菜单栏计数、原生通知与 Tauri Command。
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct NeedsYouSnapshot {
    pub total: usize,
    pub waiting_approval: usize,
    pub waiting_reply: usize,
    pub items: Vec<NeedsYouItem>,
    pub source: NeedsYouSource,
    pub degraded_reason: Option<String>,
}

/// 面向桌面壳的轻量群组摘要。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroupSummary {
    pub group_id: String,
    pub title: String,
    pub state: Option<String>,
    pub running_actors: usize,
}

/// Daemon 桥接客户端。
#[derive(Clone)]
pub struct DaemonBridgeClient {
    http: Client,
    stream_http: Client,
}

impl DaemonBridgeClient {
    pub fn new() -> Self {
        let http = Client::builder()
            .timeout(API_TIMEOUT)
            .no_proxy()
            .build()
            .unwrap_or_else(|_| Client::new());
        // SSE 长连接不设整体读取超时，仅保留建连超时
        let stream_http = Client::builder()
            .connect_timeout(STREAM_CONNECT_TIMEOUT)
            .no_proxy()
            .build()
            .unwrap_or_else(|_| Client::new());
        Self { http, stream_http }
    }

    /// 拉取 `needs-you` 待处理快照：优先 `#22` 契约，404/501 时自动回退现有 API。
    pub async fn fetch_needs_you(&self, base_url: &str) -> NeedsYouSnapshot {
        let endpoint = format!("{}/api/v1/needs-you", base_url.trim_end_matches('/'));
        match self.http.get(&endpoint).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(json) = resp.json::<Value>().await
                    && let Some(snapshot) = parse_needs_you_v1(&json)
                {
                    return snapshot;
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
                // 当前 daemon 尚未实现 /api/v1/needs-you，静默走兼容回退
            }
            Ok(resp) => {
                return NeedsYouSnapshot {
                    source: NeedsYouSource::Offline,
                    degraded_reason: Some(format!("needs-you 接口返回状态 {}", resp.status())),
                    ..NeedsYouSnapshot::default()
                };
            }
            Err(err) => {
                return NeedsYouSnapshot {
                    source: NeedsYouSource::Offline,
                    degraded_reason: Some(format!("连接 daemon 失败: {err}")),
                    ..NeedsYouSnapshot::default()
                };
            }
        }

        self.fetch_needs_you_legacy(base_url).await
    }

    /// 兼容当前 main 分支 daemon：组合 `/api/v1/reply-requests/summary` 与 `/api/v1/groups`。
    async fn fetch_needs_you_legacy(&self, base_url: &str) -> NeedsYouSnapshot {
        let groups = self.fetch_groups(base_url).await.unwrap_or_default();
        let title_map: HashMap<String, String> = groups
            .into_iter()
            .map(|group| (group.group_id, group.title))
            .collect();

        let summary_url = format!(
            "{}/api/v1/reply-requests/summary",
            base_url.trim_end_matches('/')
        );
        let resp = match self.http.get(&summary_url).send().await {
            Ok(resp) => resp,
            Err(err) => {
                return NeedsYouSnapshot {
                    source: NeedsYouSource::Offline,
                    degraded_reason: Some(format!("拉取待回复摘要失败: {err}")),
                    ..NeedsYouSnapshot::default()
                };
            }
        };

        if !resp.status().is_success() {
            return NeedsYouSnapshot {
                source: NeedsYouSource::LegacyFallback,
                degraded_reason: Some(format!(
                    "兼容端点 /api/v1/reply-requests/summary 返回 {}",
                    resp.status()
                )),
                ..NeedsYouSnapshot::default()
            };
        }

        let body: Value = match resp.json().await {
            Ok(val) => val,
            Err(err) => {
                return NeedsYouSnapshot {
                    source: NeedsYouSource::LegacyFallback,
                    degraded_reason: Some(format!("解析待回复摘要失败: {err}")),
                    ..NeedsYouSnapshot::default()
                };
            }
        };

        parse_legacy_reply_summary(&body, &title_map)
    }

    /// 拉取群组列表，供托盘、通知标题与前端桥接复用。
    pub async fn fetch_groups(&self, base_url: &str) -> Result<Vec<GroupSummary>, String> {
        let url = format!("{}/api/v1/groups", base_url.trim_end_matches('/'));
        let resp = self
            .http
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

    /// 订阅 `/api/v1/events/stream`（SSE）；收到需要用户介入或群组变更信号时立即回调唤醒刷新。
    pub async fn watch_event_stream<F>(
        &self,
        base_url: &str,
        mut on_signal: F,
    ) -> Result<(), String>
    where
        F: FnMut(),
    {
        let url = format!("{}/api/v1/events/stream", base_url.trim_end_matches('/'));
        let resp = self
            .stream_http
            .get(&url)
            .header("Accept", "text/event-stream")
            .send()
            .await
            .map_err(|err| format!("连接事件流失败: {err}"))?;
        if !resp.status().is_success() {
            return Err(format!("事件流返回状态 {}", resp.status()));
        }

        let mut stream = resp.bytes_stream();
        let mut buffer = String::new();
        while let Some(chunk) = stream.next().await {
            let bytes = chunk.map_err(|err| format!("读取事件流中断: {err}"))?;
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
}

impl Default for DaemonBridgeClient {
    fn default() -> Self {
        Self::new()
    }
}

/// 解析 `#22` `GET /api/v1/needs-you` 响应。
fn parse_needs_you_v1(body: &Value) -> Option<NeedsYouSnapshot> {
    if body.get("ok").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let root = body.get("result").unwrap_or(body);
    if !root.is_object() {
        return None;
    }

    let raw_items = root
        .get("items")
        .or_else(|| root.get("entries"))
        .and_then(Value::as_array);

    let mut items = Vec::new();
    if let Some(entries) = raw_items {
        for (idx, entry) in entries.iter().enumerate() {
            let group_id = str_field(entry, &["group_id", "groupId"]).unwrap_or_default();
            let group_title = str_field(entry, &["group_title", "groupTitle", "group_name"])
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| {
                    if group_id.is_empty() {
                        "4C".to_owned()
                    } else {
                        group_id.clone()
                    }
                });
            let raw_kind = str_field(entry, &["kind", "category", "type", "state"])
                .unwrap_or_else(|| "waiting-reply".to_owned());
            let kind = NeedsYouKind::from_raw(&raw_kind);
            let id = str_field(entry, &["id", "event_id", "request_id"])
                .unwrap_or_else(|| format!("{group_id}:{raw_kind}:{idx}"));
            let title = str_field(entry, &["title", "subject"]).unwrap_or_else(|| match kind {
                NeedsYouKind::WaitingApproval => format!("{group_title} 需要审批"),
                NeedsYouKind::WaitingReply => format!("{group_title} 等待回复"),
            });
            let summary = str_field(entry, &["summary", "text", "preview", "message"]);
            let actor_id = str_field(entry, &["actor_id", "actorId", "from"]);
            let created_at = str_field(entry, &["created_at", "ts", "timestamp"]);

            items.push(NeedsYouItem {
                id,
                group_id,
                group_title,
                kind,
                title,
                summary,
                actor_id,
                created_at,
            });
        }
    }

    let counted_approvals = items
        .iter()
        .filter(|item| item.kind == NeedsYouKind::WaitingApproval)
        .count();
    let counted_replies = items
        .iter()
        .filter(|item| item.kind == NeedsYouKind::WaitingReply)
        .count();

    let waiting_approval = usize_field(
        root,
        &["waiting_approval", "waitingApproval", "approval_count"],
    )
    .unwrap_or(counted_approvals);
    let waiting_reply = usize_field(root, &["waiting_reply", "waitingReply", "reply_count"])
        .unwrap_or(counted_replies);
    let total = usize_field(root, &["total", "count"]).unwrap_or(
        waiting_approval
            .saturating_add(waiting_reply)
            .max(items.len()),
    );

    Some(NeedsYouSnapshot {
        total,
        waiting_approval,
        waiting_reply,
        items,
        source: NeedsYouSource::NeedsYouApi,
        degraded_reason: None,
    })
}

/// 将现有 `/api/v1/reply-requests/summary` 响应映射为统一的 `NeedsYouSnapshot`。
fn parse_legacy_reply_summary(
    body: &Value,
    title_map: &HashMap<String, String>,
) -> NeedsYouSnapshot {
    let groups = body
        .get("result")
        .and_then(|res| res.get("groups"))
        .and_then(Value::as_array);

    let Some(groups) = groups else {
        return NeedsYouSnapshot {
            source: NeedsYouSource::LegacyFallback,
            ..NeedsYouSnapshot::default()
        };
    };

    let mut items = Vec::new();
    let mut waiting_reply = 0usize;

    for group in groups {
        let Some(group_id) = group.get("group_id").and_then(Value::as_str) else {
            continue;
        };
        // 若启用了 Chet 无人值守分解统计，仅将真正需要用户介入的 `needs_user` 计入提醒
        let pending = group
            .get("chet_breakdown")
            .and_then(|bd| bd.get("needs_user"))
            .and_then(Value::as_u64)
            .or_else(|| group.get("pending").and_then(Value::as_u64))
            .unwrap_or(0) as usize;

        if pending == 0 {
            continue;
        }
        waiting_reply = waiting_reply.saturating_add(pending);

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
            group_id: group_id.to_owned(),
            group_title: group_title.clone(),
            kind: NeedsYouKind::WaitingReply,
            title: format!("{group_title} 有 {pending} 条待回复消息"),
            summary: Some("点击打开主窗口处理待回复请求".to_owned()),
            actor_id: None,
            created_at: oldest_ts,
        });
    }

    NeedsYouSnapshot {
        total: waiting_reply,
        waiting_approval: 0,
        waiting_reply,
        items,
        source: NeedsYouSource::LegacyFallback,
        degraded_reason: None,
    }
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
                group_id,
                title,
                state,
                running_actors,
            })
        })
        .collect()
}

fn is_relevant_stream_event(value: &Value) -> bool {
    let kind = value
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let user_flag = value.get("user").and_then(Value::as_str);
    user_flag == Some("request")
        || kind.contains("approval")
        || kind.contains("reply")
        || kind.contains("needs_you")
        || kind == "chat.message"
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

fn usize_field(obj: &Value, keys: &[&str]) -> Option<usize> {
    for key in keys {
        if let Some(num) = obj.get(*key).and_then(Value::as_u64) {
            return usize::try_from(num).ok();
        }
    }
    None
}
