//! 4C macOS Tauri 2 桌面壳主装配模块。
//!
//! 职责边界：
//! - 复用仓库 `web/dist` 与本地/外部 daemon Web UI，不复制前端业务代码。
//! - 远端多 Host 配对、纯 Ed25519 签名、SQLite 缓存、离线幂等队列与 `mark_read` 统一委托给 `crates/cccc-client-core`。
//! - 保留本机免配对回环 sidecar / 外部 daemon 的直连探测、SSE 唤醒与 WebView 导航体验。

mod client_bridge;
mod client_dto;
mod config;
mod notifications;
mod secure_store;
mod shortcut;
mod sidecar;
mod tray;
mod tray_icon;
mod updater;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{
    AppHandle, Emitter, Manager, RunEvent, State, Url, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::{Notify, broadcast::error::RecvError};

use crate::client_bridge::{
    ActionRequest, ActionViewDto, CoreEventDto, DaemonBridgeClient, EVENT_CLIENT_CORE,
    EVENT_DAEMON_STATUS_CHANGED, EVENT_NEEDS_YOU_UPDATED, GroupSummary, HostViewDto,
    NeedsYouSnapshot, RemoteInboxDto, RemoteMessageDto,
};
use crate::config::{DaemonMode, ShellConfig};
use crate::notifications::NotificationDispatcher;
use crate::sidecar::{DaemonStatus, SidecarManager};
use crate::tray::{
    MENU_CHECK_UPDATES, MENU_HIDE_TRAY, MENU_MODE_AUTO, MENU_MODE_EXTERNAL, MENU_MODE_MANAGED,
    MENU_NEEDS_YOU, MENU_OPEN_LOGS, MENU_OPEN_MAIN, MENU_QUIT, MENU_RESTART_DAEMON,
    MENU_TEST_NOTIFICATION, MENU_TOGGLE_KEEP_IN_TRAY, MENU_TOGGLE_NOTIFICATIONS, TrayController,
};
use crate::updater::UpdateCheckResult;

const MAIN_WINDOW_LABEL: &str = "main";
// 主要靠 `/api/v1/events/stream`（SSE）实时唤醒，定时器仅保留为断线兜底。
const NEEDS_YOU_POLL_INTERVAL: Duration = Duration::from_secs(30);
const HEALTH_POLL_INTERVAL: Duration = Duration::from_secs(15);
const STREAM_RETRY_MIN: Duration = Duration::from_secs(2);
const STREAM_RETRY_MAX: Duration = Duration::from_secs(20);
const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

/// 全局共享桌面壳状态，注册到 Tauri `manage`。
#[derive(Clone)]
struct AppState {
    config: Arc<Mutex<ShellConfig>>,
    sidecar: SidecarManager,
    bridge: DaemonBridgeClient,
    tray: TrayController,
    notifications: NotificationDispatcher,
    needs_you: Arc<Mutex<NeedsYouSnapshot>>,
    refresh_notify: Arc<Notify>,
    quitting: Arc<AtomicBool>,
    tray_hidden: Arc<AtomicBool>,
    last_navigated_url: Arc<Mutex<Option<String>>>,
}

impl AppState {
    fn new(config: ShellConfig, resource_dir: Option<std::path::PathBuf>) -> Result<Self, String> {
        let bridge = DaemonBridgeClient::open(&config.client_db_path)?;
        let notifications_enabled = config.persisted.notifications_enabled;
        let shared_config = Arc::new(Mutex::new(config));
        Ok(Self {
            sidecar: SidecarManager::new(Arc::clone(&shared_config), resource_dir),
            config: shared_config,
            bridge,
            tray: TrayController::new(),
            notifications: NotificationDispatcher::new(notifications_enabled),
            needs_you: Arc::new(Mutex::new(NeedsYouSnapshot::default())),
            refresh_notify: Arc::new(Notify::new()),
            quitting: Arc::new(AtomicBool::new(false)),
            tray_hidden: Arc::new(AtomicBool::new(false)),
            last_navigated_url: Arc::new(Mutex::new(None)),
        })
    }

    fn keep_in_tray_on_close(&self) -> bool {
        if self.tray_hidden.load(Ordering::SeqCst) {
            return false;
        }
        self.config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .persisted
            .keep_in_tray_on_close
    }

    fn toggle_notifications(&self) -> (bool, bool) {
        let mut cfg = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cfg.persisted.notifications_enabled = !cfg.persisted.notifications_enabled;
        let _ = cfg.save();
        let enabled = cfg.persisted.notifications_enabled;
        let keep_in_tray = cfg.persisted.keep_in_tray_on_close;
        drop(cfg);
        self.notifications.set_enabled(enabled);
        (enabled, keep_in_tray)
    }

    fn toggle_keep_in_tray(&self) -> (bool, bool) {
        let mut cfg = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cfg.persisted.keep_in_tray_on_close = !cfg.persisted.keep_in_tray_on_close;
        let _ = cfg.save();
        (
            cfg.persisted.notifications_enabled,
            cfg.persisted.keep_in_tray_on_close,
        )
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
// 既有 Tauri Commands（保持零退化兼容）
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
        let _ = state.bridge.refresh_hosts(None).await;
        let snapshot = refresh_needs_you_once(&app, &state).await;
        return Ok(snapshot);
    }
    Ok(state.current_needs_you())
}

#[tauri::command]
async fn list_groups(state: State<'_, AppState>) -> Result<Vec<GroupSummary>, String> {
    let local_base = state.sidecar.active_base_url();
    state.bridge.fetch_groups(local_base.as_deref()).await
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
// 共享 ClientCore 多 Host Tauri Commands（配对 / 签名请求 / 离线队列 / mark_read）
// ============================================================================

#[tauri::command]
async fn pair_remote_host(
    app: AppHandle,
    state: State<'_, AppState>,
    base_url: Option<String>,
    qr_payload: String,
    device_name: Option<String>,
    label: Option<String>,
    relay_auth_token: Option<String>,
) -> Result<HostViewDto, String> {
    let host = state
        .bridge
        .pair_host(
            base_url,
            qr_payload,
            device_name.unwrap_or_default(),
            label.unwrap_or_default(),
            relay_auth_token,
        )
        .await?;
    let _ = refresh_needs_you_once(&app, &state).await;
    Ok(host)
}

#[tauri::command]
fn list_remote_hosts(state: State<'_, AppState>) -> Result<Vec<HostViewDto>, String> {
    state.bridge.list_hosts()
}

#[tauri::command]
async fn set_remote_host_address(
    state: State<'_, AppState>,
    host_id: String,
    base_url: String,
) -> Result<(), String> {
    state.bridge.set_host_address(host_id, base_url).await
}

#[tauri::command]
async fn set_remote_host_relay(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
    relay_url: Option<String>,
    relay_auth_token: Option<String>,
) -> Result<(), String> {
    state
        .bridge
        .set_host_relay(host_id, relay_url, relay_auth_token)
        .await?;
    let _ = refresh_needs_you_once(&app, &state).await;
    Ok(())
}

#[tauri::command]
async fn remove_remote_host(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
) -> Result<(), String> {
    state.bridge.remove_host(host_id).await?;
    let _ = refresh_needs_you_once(&app, &state).await;
    Ok(())
}

#[tauri::command]
async fn refresh_remote_hosts(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: Option<String>,
) -> Result<NeedsYouSnapshot, String> {
    let _ = state.bridge.refresh_hosts(host_id).await?;
    Ok(refresh_needs_you_once(&app, &state).await)
}

#[tauri::command]
fn get_remote_inbox(state: State<'_, AppState>) -> Result<RemoteInboxDto, String> {
    state.bridge.remote_inbox()
}

#[tauri::command]
async fn get_remote_messages(
    state: State<'_, AppState>,
    host_id: String,
    group_id: String,
    limit: Option<u32>,
    sync: Option<bool>,
) -> Result<Vec<RemoteMessageDto>, String> {
    state
        .bridge
        .remote_messages(host_id, group_id, limit.unwrap_or(50), sync.unwrap_or(true))
        .await
}

#[tauri::command]
async fn mark_remote_read(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
    group_id: String,
    event_id: String,
) -> Result<(), String> {
    state.bridge.mark_read(host_id, group_id, event_id).await?;
    let _ = refresh_needs_you_once(&app, &state).await;
    Ok(())
}

#[tauri::command]
async fn submit_remote_action(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
    request: ActionRequest,
    idempotency_key: Option<String>,
) -> Result<ActionViewDto, String> {
    let view = state
        .bridge
        .submit_action(host_id, request, idempotency_key)
        .await?;
    let _ = refresh_needs_you_once(&app, &state).await;
    Ok(view)
}

#[tauri::command]
fn list_remote_actions(
    state: State<'_, AppState>,
    host_id: String,
) -> Result<Vec<ActionViewDto>, String> {
    state.bridge.list_actions(host_id)
}

#[tauri::command]
fn discard_remote_action(
    state: State<'_, AppState>,
    host_id: String,
    action_id: String,
) -> Result<bool, String> {
    state.bridge.discard_action(host_id, action_id)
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
            pair_remote_host,
            list_remote_hosts,
            set_remote_host_address,
            set_remote_host_relay,
            remove_remote_host,
            refresh_remote_hosts,
            get_remote_inbox,
            get_remote_messages,
            mark_remote_read,
            submit_remote_action,
            list_remote_actions,
            discard_remote_action,
        ])
        .setup(|app| {
            let config = ShellConfig::load();
            let wake_shortcut = config.persisted.wake_shortcut.clone();
            let notifications_enabled = config.persisted.notifications_enabled;
            let keep_in_tray_on_close = config.persisted.keep_in_tray_on_close;
            let resource_dir = app.path().resource_dir().ok();
            let state = AppState::new(config, resource_dir).map_err(std::io::Error::other)?;
            let initial_status = state.sidecar.status();

            app.manage(state.clone());

            // 创建主窗口（开发模式热连 devUrl，生产模式内嵌 web/dist 并于 daemon 就绪后切换）
            build_main_window(app.handle(), &state)?;

            // 初始化菜单栏托盘
            let tray_state = state.clone();
            state.tray.setup(
                app.handle(),
                &initial_status,
                notifications_enabled,
                keep_in_tray_on_close,
                move |handle, menu_id| {
                    handle_tray_menu(handle, &tray_state, menu_id);
                },
            )?;

            // 注册全局唤醒快捷键（冲突时仅记录日志，不阻断启动）
            if let Err(err) = shortcut::register_wake_shortcut(app.handle(), &wake_shortcut) {
                eprintln!("[4c-mac-tauri] {err}");
            }

            // 启动后台协调任务：ClientCore 多 Host 同步 + 本机免配对 daemon 探测与 SSE 唤醒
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
            // 停止 ClientCore 远端后台任务，并仅清理本壳自己托管的 sidecar，绝不触碰外部 daemon
            let state = app_handle.state::<AppState>();
            state.bridge.stop_core();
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
            && close_state.keep_in_tray_on_close()
        {
            // 允许用户通过菜单关闭「保留菜单栏」；仅开启常驻且托盘可见时隐藏到菜单栏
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
        MENU_TOGGLE_NOTIFICATIONS => {
            let (enabled, keep_in_tray) = state.toggle_notifications();
            state.tray.update_preferences(enabled, keep_in_tray);
        }
        MENU_TOGGLE_KEEP_IN_TRAY => {
            let (enabled, keep_in_tray) = state.toggle_keep_in_tray();
            state.tray.update_preferences(enabled, keep_in_tray);
        }
        MENU_TEST_NOTIFICATION => {
            state.notifications.send_test(app);
        }
        MENU_HIDE_TRAY => {
            // 用户主动关闭顶部菜单栏图标：确保主窗口可见，且下次关窗直接退出，避免后台失控。
            state.tray_hidden.store(true, Ordering::SeqCst);
            state.tray.set_visible(false);
            show_and_focus_main(app);
        }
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
            state.bridge.stop_core();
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
    // 1. 启动共享 ClientCore 多 Host 实时同步，并转发 CoreEvent 唤醒聚合刷新
    let core_app = app.clone();
    let core_state = state.clone();
    tauri::async_runtime::spawn(async move {
        let mut rx = core_state.bridge.subscribe_core_events();
        if let Err(err) = core_state.bridge.start_core().await {
            eprintln!("[4c-mac-tauri] 启动 client-core 失败: {err}");
        }
        loop {
            if core_state.quitting.load(Ordering::SeqCst) {
                break;
            }
            match rx.recv().await {
                Ok(event) => {
                    let dto = CoreEventDto::from(event);
                    let _ = core_app.emit(EVENT_CLIENT_CORE, &dto);
                    core_state.refresh_notify.notify_one();
                }
                Err(RecvError::Lagged(_)) => {
                    let _ = core_app.emit(EVENT_CLIENT_CORE, &CoreEventDto::Resync);
                    core_state.refresh_notify.notify_one();
                }
                Err(RecvError::Closed) => break,
            }
        }
    });

    // 2. 启动本机免配对回环 daemon 探活/拉起 + 定期健康检查与聚合 needs-you 轮询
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

    // 3. 本机免配对回环 daemon 的 SSE 唤醒（已配对远端 Host 的 SSE 由 ClientCore 内部接管）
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
                .watch_local_event_stream(&base_url, move || {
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

    // 4. 定时更新检查（未配置真实公钥时直接跳过）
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
    let local_base = state.sidecar.active_base_url();
    let snapshot = state.bridge.fetch_needs_you(local_base.as_deref()).await;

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
