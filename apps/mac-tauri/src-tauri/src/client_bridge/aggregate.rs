use std::collections::{HashMap, HashSet};

use cccc_client_core::HostStatus;
use futures_util::StreamExt;
use reqwest::StatusCode;
use serde_json::Value;

use super::parsers::{
    convert_local_contract_summary, decode_contract_needs_you, default_item_title,
    format_core_error, is_relevant_stream_event, non_empty, parse_groups_payload,
    parse_legacy_reply_items,
};
use super::{
    DaemonBridgeClient, GroupSummary, NeedsYouItem, NeedsYouKind, NeedsYouSnapshot, NeedsYouSource,
};

impl DaemonBridgeClient {
    // ------------------------------------------------------------------------
    // 聚合视图：合并 ClientCore 已配对远端 Host + 本机免配对回环 daemon
    // ------------------------------------------------------------------------

    /// 拉取聚合后的 `needs-you` 快照：
    /// 1. 优先读取 `ClientCore` 本地 SQLite 缓存的已配对多 Host 收件箱（无阻塞）；
    /// 2. 如存在本机免配对回环 daemon 且其 `host_id` 未与已配对 Host 重复，则合并本机条目。
    pub async fn fetch_needs_you(
        &self,
        local_base_url: Option<&str>,
    ) -> (NeedsYouSnapshot, Option<String>) {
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
        let mut local_host_id = None;
        if let Some(base_url) = local_base_url {
            let local_fetch = self.fetch_local_needs_you(base_url).await;
            local_source = local_fetch.source;
            local_host_id = local_fetch.host_id.clone();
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

        (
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
            },
            local_host_id,
        )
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

    pub async fn fetch_local_host_id(&self, base_url: &str) -> Option<String> {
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
        Ok(parse_groups_payload(
            &self.local_groups_payload(base_url).await?,
        ))
    }

    pub(crate) async fn local_groups_payload(&self, base_url: &str) -> Result<Value, String> {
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
        Ok(body)
    }
}

pub(super) struct LocalNeedsYouResult {
    pub(super) host_id: Option<String>,
    pub(super) items: Vec<NeedsYouItem>,
    pub(super) source: NeedsYouSource,
    pub(super) degraded_reason: Option<String>,
}
