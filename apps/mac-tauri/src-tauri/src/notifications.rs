//! 系统原生通知分发：聚焦 `waiting-approval` 与 `waiting-reply` 两类需人工介入事件。
//!
//! 体验策略：
//! - 首次同步仅建立基线，不对启动前已积压的旧条目集中轰炸。
//! - 后续仅对新增条目去重推送；单批新增超过 3 条时自动合并为一条摘要通知。

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

use crate::client_bridge::{NeedsYouItem, NeedsYouKind, NeedsYouSnapshot, NeedsYouSource};

const BATCH_MERGE_THRESHOLD: usize = 3;

#[derive(Default)]
struct DispatcherState {
    seeded: bool,
    notified_ids: HashSet<String>,
}

/// 线程安全的去重原生通知分发器。
#[derive(Clone, Default)]
pub struct NotificationDispatcher {
    state: Arc<Mutex<DispatcherState>>,
}

impl NotificationDispatcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// 消费最新 `needs-you` 快照，按需发送 macOS 原生通知。
    pub fn process_snapshot(&self, app: &AppHandle, snapshot: &NeedsYouSnapshot) {
        if snapshot.source == NeedsYouSource::Offline {
            return;
        }

        let new_items = self.collect_new_items(snapshot);
        if new_items.is_empty() {
            return;
        }

        if new_items.len() > BATCH_MERGE_THRESHOLD {
            let approvals = new_items
                .iter()
                .filter(|item| item.kind == NeedsYouKind::WaitingApproval)
                .count();
            let replies = new_items.len().saturating_sub(approvals);
            let body = match (approvals, replies) {
                (a, 0) => format!("新增 {a} 项审批等待处理"),
                (0, r) => format!("新增 {r} 条消息等待你回复"),
                (a, r) => format!("新增 {a} 项审批、{r} 条待回复消息"),
            };
            send_native_notification(app, "4C 有新的待处理事项", &body);
            return;
        }

        for item in new_items {
            let title = match item.kind {
                NeedsYouKind::WaitingApproval => format!("需要你审批 · {}", item.group_title),
                NeedsYouKind::WaitingReply => format!("等待你回复 · {}", item.group_title),
            };
            let body = item
                .summary
                .as_deref()
                .filter(|text| !text.is_empty())
                .unwrap_or(item.title.as_str());
            send_native_notification(app, &title, body);
        }
    }

    /// 切换 daemon 后重置基线，避免不同实例之间的 ID 互相干扰。
    pub fn reset_baseline(&self) {
        let mut guard = self.lock();
        guard.seeded = false;
        guard.notified_ids.clear();
    }

    fn collect_new_items(&self, snapshot: &NeedsYouSnapshot) -> Vec<NeedsYouItem> {
        let mut guard = self.lock();
        let current_ids: HashSet<String> =
            snapshot.items.iter().map(|item| item.id.clone()).collect();

        if !guard.seeded {
            guard.seeded = true;
            guard.notified_ids = current_ids;
            return Vec::new();
        }

        let mut newly_added = Vec::new();
        for item in &snapshot.items {
            if !guard.notified_ids.contains(&item.id) {
                newly_added.push(item.clone());
            }
        }

        // 保留仍然活跃的条目并加入新条目，已解决的条目自动回收
        guard.notified_ids = current_ids;
        newly_added
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, DispatcherState> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

fn send_native_notification(app: &AppHandle, title: &str, body: &str) {
    let _ = app.notification().builder().title(title).body(body).show();
}
