#![forbid(unsafe_code)]

//! 4C macOS Tauri 2 桌面壳主装配模块。
//!
//! 职责边界：
//! - 复用仓库 `web/dist` 与本地/外部 daemon Web UI，不复制前端业务代码。
//! - 远端多 Host 配对、纯 Ed25519 签名、SQLite 缓存、离线幂等队列与 `mark_read` 统一委托给 `crates/cccc-client-core`。
//! - 保留本机免配对回环 sidecar / 外部 daemon 的直连探测、SSE 唤醒与 WebView 导航体验。

mod app_menu;
mod background;
mod client_bridge;
mod client_dto;
mod commands;
mod config;
mod host_manager_ui;
mod hosts;
mod hosts_menu;
mod i18n;
mod look;
mod notifications;
mod secure_store;
mod shortcut;
mod sidecar;
mod stage;
mod tray;
mod tray_icon;
mod updater;
mod window_chrome;
mod workspace_switcher;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tauri::webview::{PermissionKind, PermissionResponse};
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use tokio::sync::Notify;

use crate::app_menu::AppMenuController;
#[cfg(test)]
use crate::background::{
    HEALTH_POLL_INTERVAL, NEEDS_YOU_POLL_INTERVAL, append_pending_view_query, fallback_interval,
};
use crate::background::{
    apply_daemon_status, handle_app_or_tray_menu, open_pending_inbox, spawn_background_loops,
};
use crate::client_bridge::{DaemonBridgeClient, NeedsYouSnapshot};
use crate::config::{DaemonMode, ShellConfig};
use crate::host_manager_ui::{SHELL_PROTOCOL_SCHEME, handle_protocol_request};
use crate::hosts::{HostWindowPool, MAIN_WINDOW_LABEL};
use crate::notifications::NotificationDispatcher;
use crate::sidecar::SidecarManager;
use crate::tray::TrayController;
#[cfg(test)]
use tokio::time::{Instant, MissedTickBehavior};

/// 全局共享桌面壳状态，注册到 Tauri `manage`。
#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) config: Arc<Mutex<ShellConfig>>,
    pub(crate) sidecar: SidecarManager,
    pub(crate) bridge: DaemonBridgeClient,
    pub(crate) tray: TrayController,
    pub(crate) app_menu: AppMenuController,
    pub(crate) host_pool: Arc<Mutex<HostWindowPool>>,
    host_operations: Arc<tokio::sync::Mutex<()>>,
    pub(crate) local_host_id_cache: Arc<Mutex<Option<String>>>,
    notifications: NotificationDispatcher,
    needs_you: Arc<Mutex<NeedsYouSnapshot>>,
    pub(crate) refresh_notify: Arc<Notify>,
    pub(crate) quitting: Arc<AtomicBool>,
    tray_hidden: Arc<AtomicBool>,
    pending_inbox_on_ready: Arc<AtomicBool>,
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
            app_menu: AppMenuController::new(),
            host_pool: Arc::new(Mutex::new(HostWindowPool::default())),
            host_operations: Arc::default(),
            local_host_id_cache: Arc::new(Mutex::new(None)),
            notifications: NotificationDispatcher::new(notifications_enabled),
            needs_you: Arc::new(Mutex::new(NeedsYouSnapshot::default())),
            refresh_notify: Arc::new(Notify::new()),
            quitting: Arc::new(AtomicBool::new(false)),
            tray_hidden: Arc::new(AtomicBool::new(false)),
            pending_inbox_on_ready: Arc::new(AtomicBool::new(false)),
            last_navigated_url: Arc::new(Mutex::new(None)),
        })
    }

    fn pool(&self) -> std::sync::MutexGuard<'_, HostWindowPool> {
        self.host_pool.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(crate) fn local_host_id(&self) -> Option<String> {
        self.local_host_id_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn keep_in_tray_on_close(&self) -> bool {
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

    pub(crate) fn current_needs_you(&self) -> NeedsYouSnapshot {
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

// Wry 在没有权限处理器时直接允许网页采集。Default 让 WebKit 按来源询问用户。
fn webview_permission(label: &str, kind: PermissionKind) -> PermissionResponse {
    let workspace = label == MAIN_WINDOW_LABEL
        || label.starts_with("workspace-")
        || label.starts_with("detached-");
    match kind {
        PermissionKind::Camera => PermissionResponse::Deny,
        PermissionKind::Microphone if !workspace => PermissionResponse::Deny,
        _ => PermissionResponse::Default,
    }
}

pub fn run() {
    let builder = tauri::Builder::default()
        .on_permission_request(|view, kind| webview_permission(view.label(), kind))
        .register_uri_scheme_protocol(SHELL_PROTOCOL_SCHEME, |ctx, req| {
            handle_protocol_request(ctx.webview_label(), req.uri())
        })
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            commands::get_shell_status,
            commands::get_needs_you,
            commands::list_groups,
            commands::switch_daemon_mode,
            commands::restart_managed_daemon,
            commands::open_logs_dir,
            commands::focus_main_window,
            commands::check_for_updates,
            commands::pair_remote_host,
            commands::list_remote_hosts,
            commands::set_remote_host_address,
            commands::set_remote_host_relay,
            commands::remove_remote_host,
            commands::refresh_remote_hosts,
            commands::get_remote_inbox,
            commands::get_remote_messages,
            commands::mark_remote_read,
            commands::submit_remote_action,
            commands::list_remote_actions,
            commands::discard_remote_action,
            commands::list_workspace_hosts,
            commands::switch_workspace_host,
            commands::open_workspace_host_in_new_window,
            commands::add_workspace_host,
            commands::rename_workspace_host,
            commands::delete_workspace_host,
            commands::get_host_stage,
            commands::set_host_stage,
            commands::set_host_on_stage,
        ])
        .on_page_load(|webview, payload| {
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                updater::sync_page(webview, payload.url());
            }
        })
        .on_menu_event(|app_handle, event| {
            let state = app_handle.state::<AppState>();
            handle_app_or_tray_menu(app_handle, &state, event.id().as_ref());
        })
        .setup(|app| {
            let config = ShellConfig::load();
            app.manage(updater::Updates::new(app.handle(), &config.persisted)?);
            let wake_shortcut = config.persisted.wake_shortcut.clone();
            let notifications_enabled = config.persisted.notifications_enabled;
            let keep_in_tray_on_close = config.persisted.keep_in_tray_on_close;
            let resource_dir = app.path().resource_dir().ok();
            let state = AppState::new(config, resource_dir).map_err(std::io::Error::other)?;
            let initial_status = state.sidecar.status();

            app.manage(state.clone());
            app.manage(stage::Stage::default());
            app.manage(hosts_menu::HostsMenu::default());

            // 创建本机主窗口（开发模式热连 devUrl，生产模式内嵌 web/dist 并于 daemon 就绪后切换）
            build_main_window(app.handle(), &state)?;

            // 初始化原生 macOS 应用顶栏菜单（「主机」+ ⌘1~⌘9 秒切，单主机自动保持克制）
            let initial_hosts = workspace_switcher::sync_hosts_ui(app.handle(), &state);

            // 点击待办通知跳转到「待你决定」。
            let notify_app = app.handle().clone();
            let notify_state = state.clone();
            if let Err(err) = app.notification().on_action(move |_| {
                let app_handle = notify_app.clone();
                let app_state = notify_state.clone();
                let _ = notify_app.run_on_main_thread(move || {
                    open_pending_inbox(&app_handle, &app_state);
                });
            }) {
                eprintln!("[4c-mac-tauri] 注册通知点击回调失败: {err}");
            }

            // 初始化菜单栏托盘
            let activate_state = state.clone();
            state.tray.setup(
                app.handle(),
                &initial_status,
                initial_hosts,
                notifications_enabled,
                keep_in_tray_on_close,
                move |handle| {
                    workspace_switcher::show_and_focus_active(handle, &activate_state);
                },
            )?;

            // 注册全局唤醒快捷键（冲突时仅记录日志，不阻断启动）
            let shortcut_state = state.clone();
            if let Err(err) =
                shortcut::register_wake_shortcut(app.handle(), &wake_shortcut, move |handle| {
                    workspace_switcher::toggle_active_window(handle, &shortcut_state);
                })
            {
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
            let state = app_handle.state::<AppState>();
            workspace_switcher::show_and_focus_active(app_handle, &state);
            // The user may have stopped the CLI since the last health tick.
            // Re-probe on a deliberate reopen, never restart an isolated session.
            if state.sidecar.status().mode == DaemonMode::Auto {
                let app = app_handle.clone();
                let state = state.inner().clone();
                tauri::async_runtime::spawn(async move {
                    let status = state.sidecar.ensure_ready().await;
                    apply_daemon_status(&app, &state, &status);
                    state.refresh_notify.notify_one();
                });
            }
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

    let builder = WebviewWindowBuilder::new(app, MAIN_WINDOW_LABEL, WebviewUrl::default())
        .title("4C")
        .inner_size(1280.0, 840.0)
        .min_inner_size(900.0, 620.0)
        .resizable(true)
        // 交由网页 HTML5 drag/drop 处理聊天、Chet 与工作区的文件拖入
        .disable_drag_drop_handler()
        .on_navigation(move |url| {
            if url.as_str() == window_chrome::HOST_MENU_URL {
                hosts_menu::toggle(&opener_app, MAIN_WINDOW_LABEL);
                return false;
            }
            if is_allowed_in_app_url(url, nav_state.sidecar.active_base_url().as_deref()) {
                return true;
            }
            // 非当前 daemon 与本地壳协议的外链，交由 macOS 默认浏览器打开
            if matches!(url.scheme(), "http" | "https" | "mailto") {
                let _ = opener_app.opener().open_url(url.as_str(), None::<&str>);
            }
            false
        });

    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(
            window_chrome::TRAFFIC_LIGHT_X,
            window_chrome::TRAFFIC_LIGHT_Y,
        ))
        .initialization_script(window_chrome::MACOS_CHROME_INIT_SCRIPT);

    let window = builder.build()?;

    workspace_switcher::bind_workspace_events(&window, state, true);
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

#[cfg(test)]
mod tests {
    use super::{
        HEALTH_POLL_INTERVAL, Instant, MissedTickBehavior, NEEDS_YOU_POLL_INTERVAL, PermissionKind,
        PermissionResponse, append_pending_view_query, fallback_interval, hosts,
        webview_permission,
    };

    #[test]
    fn voice_windows_prompt_for_microphone_and_never_grant_camera() {
        for label in [
            hosts::pool_window_label_for_host(hosts::LOCAL_HOST_ID),
            hosts::pool_window_label_for_host("remote"),
            hosts::detached_window_label_for_host("remote", 1),
        ] {
            assert_eq!(
                webview_permission(&label, PermissionKind::Microphone),
                PermissionResponse::Default
            );
            assert_eq!(
                webview_permission(&label, PermissionKind::Camera),
                PermissionResponse::Deny
            );
        }
        assert_eq!(
            webview_permission(hosts::HOST_MANAGER_WINDOW_LABEL, PermissionKind::Microphone),
            PermissionResponse::Deny
        );
    }

    #[tokio::test]
    async fn fallback_polls_first_tick_one_period_after_startup() {
        // Place the first deadline at now so no wall-clock delay is needed.
        let deadline = Instant::now();
        for period in [HEALTH_POLL_INTERVAL, NEEDS_YOU_POLL_INTERVAL] {
            let mut tick = fallback_interval(deadline - period, period);
            assert_eq!(tick.tick().await, deadline);
            assert_eq!(tick.period(), period);
            assert_eq!(tick.missed_tick_behavior(), MissedTickBehavior::Skip);
        }
    }

    #[test]
    fn appends_pending_view_query_without_duplicating_existing_view_param() {
        assert_eq!(
            append_pending_view_query("http://127.0.0.1:8848/ui/"),
            "http://127.0.0.1:8848/ui/?view=pending"
        );
        assert_eq!(
            append_pending_view_query("http://127.0.0.1:8848/ui/?foo=1"),
            "http://127.0.0.1:8848/ui/?foo=1&view=pending"
        );
        assert_eq!(
            append_pending_view_query("http://127.0.0.1:8848/ui/?view=pending"),
            "http://127.0.0.1:8848/ui/?view=pending"
        );
    }
}
