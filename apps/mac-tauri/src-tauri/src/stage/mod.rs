//! 台前调度式主机切换：窗口左侧排着其他主机的缩略图，点一下就换到前面。
//!
//! - 缩略图栏是当前窗口的子窗口，跟着移动、隐藏和最小化。左边放不下时收起，鼠标移到边缘再滑出。
//! - 缩略图是主机的真实页面，没打开过的先在后台打开。画面只留在内存里，不写入磁盘。
//! - 动画由一层不接收点击的透明窗口播放，任何一步失败都直接切换，不影响使用。

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::Serialize;
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, Url, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tokio::sync::{mpsc, oneshot};

use crate::AppState;
use crate::host_manager_ui::STAGE_URL;
use crate::hosts::{LOCAL_HOST_ID, WorkspaceHost, pool_window_label_for_host, stable_id};
use crate::look::Look;

pub(crate) const LABEL_PREFIX: &str = "stage-";
const PLAY_LABEL: &str = "stage-play";

/// 缩略图四周留给阴影的空间，窗口其余地方不占位，不挡后面的内容。
const MARGIN: f64 = 24.0;
const RAIL_WIDTH: f64 = 190.0;
const LEFT: f64 = 18.0;
/// 缩略图下方名称的底边。
const NAME_BOTTOM: f64 = 30.0;
const THUMB_WIDTH: f64 = 148.0;
const MIN_THUMB_WIDTH: f64 = 72.0;
/// 名称和上下间隔。
const CAPTION: f64 = 46.0;
/// 动画层四周留给阴影的空间。
const PAD: f64 = 48.0;
const CORNER: f64 = 16.0;
/// 动画本身 280 毫秒，页面播完会告知。超过这个时间不再等。
const FLIGHT_LIMIT: Duration = Duration::from_millis(500);
/// 等新窗口画出画面的上限。
const PAINT_LIMIT: Duration = Duration::from_millis(300);
/// 截图或动画层超过这个时间没准备好，就不等了，直接切换。
const STEP_TIMEOUT: Duration = Duration::from_millis(200);
/// 后台更新缩略图不赶时间。
const BACKGROUND_TIMEOUT: Duration = Duration::from_secs(3);
/// 鼠标停在缩略图栏时提前截好当前画面，点下去不用再等。
const SHOT_REFRESH: Duration = Duration::from_millis(1200);
/// 4C 在最前面时，其他主机的缩略图隔这么久更新一次。
const SHOTS_EVERY: Duration = Duration::from_secs(20);
/// 页面打不开时，过这么久再试。
const RETRY: Duration = Duration::from_secs(300);
const SHOT_FRESH: Duration = Duration::from_millis(2500);

#[derive(Clone, Default)]
struct Shot {
    full: Option<Arc<str>>,
    small: Option<Arc<str>>,
    taken: Option<Instant>,
}

impl Shot {
    fn within(&self, age: Duration) -> bool {
        self.full.is_some() && self.taken.is_some_and(|at| at.elapsed() < age)
    }
}

struct Rail {
    label: String,
    parent: String,
    /// 左边放得下，常驻显示。
    docked: bool,
    shown: bool,
    /// 鼠标在缩略图之间的空白处，点击交给后面的窗口。
    through: bool,
    /// 正在拖动排序，期间不点穿也不收起。
    held: bool,
}

#[derive(Default)]
struct Inner {
    slots: Vec<String>,
    /// 已监听移动和缩放的窗口。
    watched: HashSet<String>,
    hosts: Vec<WorkspaceHost>,
    shots: HashMap<String, Shot>,
    rail: Option<Rail>,
    /// 上次尝试在后台打开的时间。
    tried: HashMap<String, Instant>,
    look: Look,
    rev: u64,
    /// 页面上次收到的内容。
    last: serde_json::Value,
}

#[derive(Default)]
pub(crate) struct Stage {
    inner: Mutex<Inner>,
    /// 动画层的回复。
    reply: Mutex<Option<(u64, mpsc::Sender<bool>)>>,
    following: AtomicBool,
    shooting: AtomicBool,
    refreshing: AtomicBool,
    waiting: AtomicUsize,
}

impl Stage {
    fn data(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// 连续切换时只为最后一次播放动画。
pub(crate) struct Turn(AppHandle);

impl Turn {
    pub(crate) fn new(app: &AppHandle) -> Self {
        app.state::<Stage>().waiting.fetch_add(1, Ordering::SeqCst);
        Self(app.clone())
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.0
            .state::<Stage>()
            .waiting
            .fetch_sub(1, Ordering::SeqCst);
    }
}

pub(crate) fn enabled(state: &AppState) -> bool {
    state
        .config
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .persisted
        .host_stage_enabled
}

pub(crate) fn set_enabled(app: &AppHandle, state: &AppState, on: bool) {
    let saved = state
        .config
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .update(|c| {
            c.host_stage_enabled = on;
            Ok(())
        });
    if let Err(err) = saved {
        eprintln!("[4c-mac-tauri] 无法保存主机缩略图设置: {err}");
    }
    state.app_menu.invalidate();
    crate::workspace_switcher::sync_hosts_ui(app, state);
}

pub(crate) fn set_host_shown(
    app: &AppHandle,
    state: &AppState,
    id: &str,
    on: bool,
) -> Result<(), String> {
    state
        .config
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .update(|c| {
            if on {
                c.host_stage_hidden.remove(id);
            } else {
                c.host_stage_hidden.insert(id.to_owned());
            }
            Ok(())
        })?;
    crate::workspace_switcher::sync_hosts_ui(app, state);
    Ok(())
}

/// 主机列表、待办数或当前主机变化后刷新。只在主线程调用。
pub(crate) fn sync(app: &AppHandle, state: &AppState, hosts: &[WorkspaceHost]) {
    let stage = app.state::<Stage>();
    // 只有一台，或其他主机都隐藏了，就什么也不显示。
    let show = enabled(state) && hosts.iter().any(|h| !h.active && !h.stage_hidden);
    let saved = state
        .config
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .persisted
        .host_stage_order
        .clone();
    {
        let mut inner = stage.data();
        let active = hosts.iter().find(|h| h.active).map(|h| h.id.as_str());
        let others: Vec<String> = hosts
            .iter()
            .filter(|h| !h.active && !h.stage_hidden)
            .map(|h| h.id.clone())
            .collect();
        inner.slots = arrange(&inner.slots, &others, active.unwrap_or_default(), &saved);
        inner
            .shots
            .retain(|id, _| show && hosts.iter().any(|h| h.id == *id));
        inner.hosts = hosts.to_vec();
    }
    if !show {
        let rail = stage.data().rail.take();
        for label in rail.map(|r| r.label).into_iter().chain([PLAY_LABEL.into()]) {
            if let Some(window) = app.get_webview_window(&label) {
                let _ = window.destroy();
            }
        }
        return;
    }
    let label = state.pool().active_window_label();
    if let Some(parent) = app.get_webview_window(&label) {
        attach(app, &parent);
    }
    if app.get_webview_window(PLAY_LABEL).is_none()
        && let Err(err) = build(app, PLAY_LABEL, None, "")
            .and_then(|window| window.set_ignore_cursor_events(true).map(|()| window))
    {
        eprintln!("[4c-mac-tauri] 无法准备切换动画: {err}");
    }
    if !stage.following.swap(true, Ordering::SeqCst) {
        tauri::async_runtime::spawn(follow(app.clone()));
    }
}

mod flight;
mod layout;
mod rail;
mod shots;

pub(crate) use flight::begin;

#[cfg(test)]
use layout::Rect;
use layout::{arrange, boxes, dock, frame, payload, reorder, screen_left};
use rail::{attach, build, follow, pick, pointer, redraw};
use shots::{prefetch, refresh, shoot};

#[cfg(test)]
mod tests;
