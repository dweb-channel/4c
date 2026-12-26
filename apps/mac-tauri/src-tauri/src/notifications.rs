//! 系统原生通知分发：聚焦 `waiting_approval`、`waiting_reply` 与 `member_error` 需人工介入事件。
//!
//! 体验策略：
//! - 首次同步仅建立基线，不对启动前已积压的旧条目集中轰炸。
//! - 普通的 `done_unread` 不触发桌面弹窗，仅对强提醒分类的新增条目去重推送。
//! - 单批新增超过 3 条时自动合并为一条摘要通知。

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

use crate::client_bridge::{
    NeedsYouItem, NeedsYouKind, NeedsYouSnapshot, NeedsYouSource, is_urgent_kind,
};

const BATCH_MERGE_THRESHOLD: usize = 3;

#[derive(Default)]
struct DispatcherState {
    seeded: bool,
    enabled: bool,
    notified_ids: HashSet<String>,
}

/// 线程安全的去重原生通知分发器。
#[derive(Clone)]
pub struct NotificationDispatcher {
    state: Arc<Mutex<DispatcherState>>,
}

impl Default for NotificationDispatcher {
    fn default() -> Self {
        Self::new(true)
    }
}

impl NotificationDispatcher {
    pub fn new(enabled: bool) -> Self {
        Self {
            state: Arc::new(Mutex::new(DispatcherState {
                seeded: false,
                enabled,
                notified_ids: HashSet::new(),
            })),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        let mut guard = self.lock();
        guard.enabled = enabled;
    }

    pub fn is_enabled(&self) -> bool {
        self.lock().enabled
    }

    pub fn send_test(&self, app: &AppHandle) {
        send_native_notification(
            app,
            "4C 通知已就绪",
            "需要你审批或回复时，这里会第一时间提醒你。",
        );
    }

    /// 消费最新 `needs-you` 快照，按需发送 macOS 原生通知。
    pub fn process_snapshot(&self, app: &AppHandle, snapshot: &NeedsYouSnapshot) {
        if snapshot.source == NeedsYouSource::Offline {
            return;
        }

        let new_items = self.collect_new_items(snapshot);
        if !self.is_enabled() || new_items.is_empty() {
            return;
        }

        if new_items.len() > BATCH_MERGE_THRESHOLD {
            let approvals = new_items
                .iter()
                .filter(|item| item.kind == NeedsYouKind::WaitingApproval)
                .count();
            let replies = new_items
                .iter()
                .filter(|item| item.kind == NeedsYouKind::WaitingReply)
                .count();
            let errors = new_items
                .iter()
                .filter(|item| item.kind == NeedsYouKind::MemberError)
                .count();
            let mut parts = Vec::new();
            if approvals > 0 {
                parts.push(format!("{approvals} 项审批"));
            }
            if replies > 0 {
                parts.push(format!("{replies} 条待回复"));
            }
            if errors > 0 {
                parts.push(format!("{errors} 项成员异常"));
            }
            let body = format!("新增 {}", parts.join("、"));
            send_native_notification(app, "4C 有新的待处理事项", &body);
            return;
        }

        for item in new_items {
            let scope = match item.host_label.as_deref() {
                Some(label) if !label.is_empty() && label != "本机" => {
                    format!("[{label}] {}", item.group_title)
                }
                _ => item.group_title.clone(),
            };
            let title = match item.kind {
                NeedsYouKind::WaitingApproval => format!("需要你审批 · {scope}"),
                NeedsYouKind::WaitingReply => format!("等待你回复 · {scope}"),
                NeedsYouKind::MemberError => format!("成员异常 · {scope}"),
                NeedsYouKind::DoneUnread => continue,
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
        let urgent_items: Vec<&NeedsYouItem> = snapshot
            .items
            .iter()
            .filter(|item| is_urgent_kind(item.kind))
            .collect();
        let current_ids: HashSet<String> =
            urgent_items.iter().map(|item| item.id.clone()).collect();

        if !guard.seeded {
            guard.seeded = true;
            guard.notified_ids = current_ids;
            return Vec::new();
        }

        let mut newly_added = Vec::new();
        for item in urgent_items {
            if !guard.notified_ids.contains(&item.id) {
                newly_added.push(item.clone());
            }
        }

        // 保留仍然活跃的强提醒条目并加入新条目，已解决的条目自动回收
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
