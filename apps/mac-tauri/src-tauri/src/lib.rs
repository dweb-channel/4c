//! 4C macOS Tauri 2 桌面壳主装配模块。
//!
//! 职责边界：
//! - 复用仓库 `web/dist` 与本地/外部 daemon Web UI，不复制前端业务代码。
//! - 协调 `SidecarManager`、`DaemonBridgeClient`、`TrayController`、`NotificationDispatcher`、
//!   全局快捷键与自动更新骨架。

mod client_bridge;
mod config;
mod notifications;
mod shortcut;
mod sidecar;
mod tray;
mod updater;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{
    AppHandle, Emitter, Manager, RunEvent, State, Url, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::Notify;

use crate::client_bridge::{
    DaemonBridgeClient, EVENT_DAEMON_STATUS_CHANGED, EVENT_NEEDS_YOU_UPDATED, GroupSummary,
    NeedsYouSnapshot, NeedsYouSource,
};
use crate::config::{DaemonMode, ShellConfig};
use crate::notifications::NotificationDispatcher;
use crate::sidecar::{DaemonStatus, SidecarManager};
use crate::tray::{
    MENU_CHECK_UPDATES, MENU_MODE_AUTO, MENU_MODE_EXTERNAL, MENU_MODE_MANAGED, MENU_NEEDS_YOU,
    MENU_OPEN_LOGS, MENU_OPEN_MAIN, MENU_QUIT, MENU_RESTART_DAEMON, TrayController,
};
use crate::updater::UpdateCheckResult;

const MAIN_WINDOW_LABEL: &str = "main";
const NEEDS_YOU_POLL_INTERVAL: Duration = Duration::from_secs(5);
const HEALTH_POLL_INTERVAL: Duration = Duration::from_secs(15);
const STREAM_RETRY_MIN: Duration = Duration::from_secs(2);
const STREAM_RETRY_MAX: Duration = Duration::from_secs(20);
const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

/// 全局共享桌面壳状态，注册到 Tauri `manage`。
#[derive(Clone)]
struct AppState {
    sidecar: SidecarManager,
    bridge: DaemonBridgeClient,
    tray: TrayController,
    notifications: NotificationDispatcher,
    needs_you: Arc<Mutex<NeedsYouSnapshot>>,
    refresh_notify: Arc<Notify>,
    quitting: Arc<AtomicBool>,
    last_navigated_url: Arc<Mutex<Option<String>>>,
}

impl AppState {
    fn new(config: ShellConfig, resource_dir: Option<std::path::PathBuf>) -> Self {
        Self {
            sidecar: SidecarManager::new(config, resource_dir),
            bridge: DaemonBridgeClient::new(),
            tray: TrayController::new(),
            notifications: NotificationDispatcher::new(),
            needs_you: Arc::new(Mutex::new(NeedsYouSnapshot::default())),
            refresh_notify: Arc::new(Notify::new()),
            quitting: Arc::new(AtomicBool::new(false)),
            last_navigated_url: Arc::new(Mutex::new(None)),
        }
    }

    fn current_needs_you(&self) -> NeedsYouSnapshot {
        match self.needs_you.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn set_needs_you(&self, snapshot: NeedsYouSnapshot) -> bool {
        let mut guard = match self.needs_you.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let changed = *guard != snapshot;
        *guard = snapshot;
        changed
    }
}

// ============================================================================
// Tauri Commands（为 #22 / #23 前端桥接预留的稳定接口）
// ============================================================================

#[tauri::command]
fn get_shell_status(state: State<'_, AppState>) -> DaemonStatus {
    state.sidecar.status()
}

#[tauri::command]
async fn get_needs_you(
    app: AppHandle,
    state: State<'_, AppState>,
    refresh: Option<bool>,
) -> Result<NeedsYouSnapshot, String> {
    if refresh.unwrap_or(false) {
        let snapshot = refresh_needs_you_once(&app, &state).await;
        return Ok(snapshot);
    }
    Ok(state.current_needs_you())
}

#[tauri::command]
async fn list_groups(state: State<'_, AppState>) -> Result<Vec<GroupSummary>, String> {
    let Some(base_url) = state.sidecar.active_base_url() else {
        return Err("当前未连接到任何 4C daemon。".to_owned());
    };
    state.bridge.fetch_groups(&base_url).await
}

#[tauri::command]
async fn switch_daemon_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: DaemonMode,
    external_url: Option<String>,
) -> Result<DaemonStatus, String> {
    state.notifications.reset_baseline();
    let status = state.sidecar.switch_mode(mode, external_url).await?;
    apply_daemon_status(&app, &state, &status);
    state.refresh_notify.notify_one();
    Ok(status)
}

#[tauri::command]
async fn restart_managed_daemon(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DaemonStatus, String> {
    state.notifications.reset_baseline();
    let status = state.sidecar.restart_managed().await?;
    apply_daemon_status(&app, &state, &status);
    state.refresh_notify.notify_one();
    Ok(status)
}

#[tauri::command]
fn open_logs_dir(app: AppHandle, state: State<'_, AppState>) -> Result<String, String> {
    let dir = state.sidecar.ensure_logs_dir()?;
    let path_str = dir.display().to_string();
    app.opener()
        .open_path(&path_str, None::<&str>)
        .map_err(|err| format!("打开日志目录失败: {err}"))?;
    Ok(path_str)
}

#[tauri::command]
fn focus_main_window(
    app: AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<(), String> {
    if let Some(target_path) = path.as_deref().map(str::trim).filter(|p| !p.is_empty())
        && let Some(base_url) = state.sidecar.active_base_url()
    {
        let suffix = target_path.trim_start_matches('/');
        let target_url = format!("{}/{suffix}", base_url.trim_end_matches('/'));
        navigate_main_window(&app, &state, &target_url);
    }
    show_and_focus_main(&app);
    Ok(())
}

#[tauri::command]
async fn check_for_updates(app: AppHandle) -> UpdateCheckResult {
    updater::check_for_updates(&app).await
}

// ============================================================================
// 应用入口与生命周期协调
// ============================================================================

pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            get_shell_status,
            get_needs_you,
            list_groups,
            switch_daemon_mode,
            restart_managed_daemon,
            open_logs_dir,
            focus_main_window,
            check_for_updates,
        ])
        .setup(|app| {
            let config = ShellConfig::load();
            let wake_shortcut = config.persisted.wake_shortcut.clone();
            let resource_dir = app.path().resource_dir().ok();
            let state = AppState::new(config, resource_dir);
            let initial_status = state.sidecar.status();

            app.manage(state.clone());

            // 创建主窗口（开发模式热连 devUrl，生产模式内嵌 web/dist 并于 daemon 就绪后切换）
            build_main_window(app.handle(), &state)?;

            // 初始化菜单栏托盘
            let tray_state = state.clone();
            state
                .tray
                .setup(app.handle(), &initial_status, move |handle, menu_id| {
                    handle_tray_menu(handle, &tray_state, menu_id);
                })?;

            // 注册全局唤醒快捷键（冲突时仅记录日志，不阻断启动）
            if let Err(err) = shortcut::register_wake_shortcut(app.handle(), &wake_shortcut) {
                eprintln!("[4c-mac-tauri] {err}");
            }

            // 启动后台协调任务：daemon 探测/拉起、SSE 订阅、needs-you 刷新与更新检查
            spawn_background_loops(app.handle().clone(), state);

            Ok(())
        });

    let app = match builder.build(tauri::generate_context!()) {
        Ok(app) => app,
        Err(err) => {
            eprintln!("[4c-mac-tauri] 构建应用失败: {err}");
            return;
        }
    };

    app.run(|app_handle, event| match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            show_and_focus_main(app_handle);
        }
        RunEvent::ExitRequested { .. } => {
            let state = app_handle.state::<AppState>();
            state.quitting.store(true, Ordering::SeqCst);
        }
        RunEvent::Exit => {
            // 仅清理本壳自己托管的 sidecar，绝不触碰外部 daemon
            let state = app_handle.state::<AppState>();
            state.sidecar.stop_managed();
        }
        _ => {}
    });
}

fn build_main_window(app: &AppHandle, state: &AppState) -> tauri::Result<WebviewWindow> {
    let nav_state = state.clone();
    let opener_app = app.clone();

    let window = WebviewWindowBuilder::new(app, MAIN_WINDOW_LABEL, WebviewUrl::default())
        .title("4C")
        .inner_size(1280.0, 840.0)
        .min_inner_size(900.0, 620.0)
        .resizable(true)
        .on_navigation(move |url| {
            if is_allowed_in_app_url(url, nav_state.sidecar.active_base_url().as_deref()) {
                return true;
            }
            // 非当前 daemon 与本地壳协议的外链，交由 macOS 默认浏览器打开
            if matches!(url.scheme(), "http" | "https" | "mailto") {
                let _ = opener_app.opener().open_url(url.as_str(), None::<&str>);
            }
            false
        })
        .build()?;

    let close_state = state.clone();
    let close_window = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event
            && !close_state.quitting.load(Ordering::SeqCst)
        {
            // 关闭窗口时隐藏到菜单栏常驻，保持后台通知与快捷键唤醒
            api.prevent_close();
            let _ = close_window.hide();
        }
    });

    Ok(window)
}

fn is_allowed_in_app_url(url: &Url, active_base_url: Option<&str>) -> bool {
    if matches!(url.scheme(), "tauri" | "about" | "data" | "blob") {
        return true;
    }
    if url.host_str() == Some("tauri.localhost") {
        return true;
    }
    // 开发模式允许 Vite devUrl
    if cfg!(debug_assertions)
        && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
        && url.port() == Some(5555)
    {
        return true;
    }
    if let Some(base) = active_base_url
        && let Ok(base_url) = Url::parse(base)
    {
        return url.scheme() == base_url.scheme()
            && url.host_str() == base_url.host_str()
            && url.port_or_known_default() == base_url.port_or_known_default();
    }
    false
}

fn handle_tray_menu(app: &AppHandle, state: &AppState, menu_id: &str) {
    match menu_id {
        MENU_OPEN_MAIN | MENU_NEEDS_YOU => show_and_focus_main(app),
        MENU_MODE_AUTO => spawn_mode_switch(app.clone(), state.clone(), DaemonMode::Auto),
        MENU_MODE_EXTERNAL => spawn_mode_switch(app.clone(), state.clone(), DaemonMode::External),
        MENU_MODE_MANAGED => {
            spawn_mode_switch(app.clone(), state.clone(), DaemonMode::ManagedSidecar)
        }
        MENU_RESTART_DAEMON => {
            let app_handle = app.clone();
            let app_state = state.clone();
            tauri::async_runtime::spawn(async move {
                app_state.notifications.reset_baseline();
                if let Ok(status) = app_state.sidecar.restart_managed().await {
                    apply_daemon_status(&app_handle, &app_state, &status);
                    app_state.refresh_notify.notify_one();
                }
            });
        }
        MENU_OPEN_LOGS => {
            if let Ok(dir) = state.sidecar.ensure_logs_dir() {
                let _ = app.opener().open_path(dir.to_string_lossy(), None::<&str>);
            }
        }
        MENU_CHECK_UPDATES => {
            let app_handle = app.clone();
            tauri::async_runtime::spawn(async move {
                let result = updater::check_for_updates(&app_handle).await;
                eprintln!("[4c-mac-tauri] 更新检查: {}", result.message);
            });
        }
        MENU_QUIT => {
            state.quitting.store(true, Ordering::SeqCst);
            state.sidecar.stop_managed();
            app.exit(0);
        }
        _ => {}
    }
}

fn spawn_mode_switch(app: AppHandle, state: AppState, mode: DaemonMode) {
    tauri::async_runtime::spawn(async move {
        state.notifications.reset_baseline();
        match state.sidecar.switch_mode(mode, None).await {
            Ok(status) => {
                apply_daemon_status(&app, &state, &status);
                state.refresh_notify.notify_one();
            }
            Err(err) => eprintln!("[4c-mac-tauri] 切换模式失败: {err}"),
        }
    });
}

fn spawn_background_loops(app: AppHandle, state: AppState) {
    // 1. 启动探活/拉起 daemon + 定期健康检查与 needs-you 轮询
    let poll_app = app.clone();
    let poll_state = state.clone();
    tauri::async_runtime::spawn(async move {
        let status = poll_state.sidecar.ensure_ready().await;
        apply_daemon_status(&poll_app, &poll_state, &status);
        let _ = refresh_needs_you_once(&poll_app, &poll_state).await;

        let mut health_tick = tokio::time::interval(HEALTH_POLL_INTERVAL);
        health_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut needs_tick = tokio::time::interval(NEEDS_YOU_POLL_INTERVAL);
        needs_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            if poll_state.quitting.load(Ordering::SeqCst) {
                break;
            }
            tokio::select! {
                _ = poll_state.refresh_notify.notified() => {
                    let _ = refresh_needs_you_once(&poll_app, &poll_state).await;
                }
                _ = needs_tick.tick() => {
                    let _ = refresh_needs_you_once(&poll_app, &poll_state).await;
                }
                _ = health_tick.tick() => {
                    let status = poll_state.sidecar.refresh_health().await;
                    apply_daemon_status(&poll_app, &poll_state, &status);
                }
            }
        }
    });

    // 2. SSE 实时事件流订阅：捕获待回复/审批变更后立刻触发刷新，降低通知延迟
    let sse_state = state.clone();
    tauri::async_runtime::spawn(async move {
        let mut backoff = STREAM_RETRY_MIN;
        loop {
            if sse_state.quitting.load(Ordering::SeqCst) {
                break;
            }
            let Some(base_url) = sse_state.sidecar.active_base_url() else {
                tokio::time::sleep(STREAM_RETRY_MIN).await;
                continue;
            };
            let notify = sse_state.refresh_notify.clone();
            let result = sse_state
                .bridge
                .watch_event_stream(&base_url, move || {
                    notify.notify_one();
                })
                .await;
            if result.is_ok() {
                backoff = STREAM_RETRY_MIN;
            } else {
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(STREAM_RETRY_MAX);
            }
        }
    });

    // 3. 定时更新检查（未配置真实公钥时直接跳过）
    let update_app = app;
    let update_state = state;
    tauri::async_runtime::spawn(async move {
        if !updater::is_updater_configured(&update_app) {
            return;
        }
        let mut tick = tokio::time::interval(UPDATE_CHECK_INTERVAL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            if update_state.quitting.load(Ordering::SeqCst) {
                break;
            }
            let _ = updater::check_for_updates(&update_app).await;
        }
    });
}

async fn refresh_needs_you_once(app: &AppHandle, state: &AppState) -> NeedsYouSnapshot {
    let snapshot = match state.sidecar.active_base_url() {
        Some(base_url) => state.bridge.fetch_needs_you(&base_url).await,
        None => NeedsYouSnapshot {
            source: NeedsYouSource::Offline,
            ..NeedsYouSnapshot::default()
        },
    };

    state.tray.update_needs_you(&snapshot);
    state.notifications.process_snapshot(app, &snapshot);

    if state.set_needs_you(snapshot.clone()) {
        let _ = app.emit(EVENT_NEEDS_YOU_UPDATED, &snapshot);
    }
    snapshot
}

fn apply_daemon_status(app: &AppHandle, state: &AppState, status: &DaemonStatus) {
    state.tray.update_daemon_status(status);
    let _ = app.emit(EVENT_DAEMON_STATUS_CHANGED, status);

    // 开发模式下保留 Vite devUrl 热重载；生产模式在 daemon 就绪后平滑导航至 daemon Web UI
    if !cfg!(debug_assertions)
        && let Some(web_ui_url) = status.web_ui_url.as_deref()
    {
        navigate_main_window(app, state, web_ui_url);
    }
}

fn navigate_main_window(app: &AppHandle, state: &AppState, target_url: &str) {
    let should_navigate = {
        let mut guard = match state.last_navigated_url.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if guard.as_deref() == Some(target_url) {
            false
        } else {
            *guard = Some(target_url.to_owned());
            true
        }
    };
    if !should_navigate {
        return;
    }
    if let Ok(parsed) = Url::parse(target_url)
        && let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL)
    {
        let _ = window.navigate(parsed);
    }
}

fn show_and_focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
