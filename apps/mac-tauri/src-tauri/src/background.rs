//! Menu action dispatch, background health/SSE loops, and main-window navigation.

use std::sync::atomic::Ordering;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, Url};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{Instant, Interval, MissedTickBehavior, interval_at};

use crate::AppState;
use crate::client_bridge::{
    CoreEventDto, EVENT_CLIENT_CORE, EVENT_DAEMON_STATUS_CHANGED, EVENT_NEEDS_YOU_UPDATED,
    NeedsYouSnapshot,
};
use crate::config::DaemonMode;
use crate::hosts::{
    MAIN_WINDOW_LABEL, MENU_ADD_HOST, MENU_MANAGE_HOSTS, MENU_OPEN_ACTIVE_NEW_WINDOW,
    MENU_TOGGLE_STAGE, host_id_from_menu_id,
};
use crate::sidecar::DaemonStatus;
use crate::tray::{
    MENU_CHECK_UPDATES, MENU_HIDE_TRAY, MENU_MODE_AUTO, MENU_MODE_EXTERNAL, MENU_MODE_MANAGED,
    MENU_NEEDS_YOU, MENU_OPEN_LOGS, MENU_OPEN_MAIN, MENU_QUIT, MENU_RESTART_DAEMON,
    MENU_TEST_NOTIFICATION, MENU_TOGGLE_KEEP_IN_TRAY, MENU_TOGGLE_NOTIFICATIONS,
    MENU_UPDATE_NOTIFICATIONS,
};
use crate::{stage, updater, workspace_switcher};

// 主要靠 `/api/v1/events/stream`（SSE）实时唤醒，定时器仅保留为断线兜底。
pub(crate) const NEEDS_YOU_POLL_INTERVAL: Duration = Duration::from_secs(30);
pub(crate) const HEALTH_POLL_INTERVAL: Duration = Duration::from_secs(15);
const STREAM_RETRY_MIN: Duration = Duration::from_secs(2);
const STREAM_RETRY_MAX: Duration = Duration::from_secs(20);

pub(crate) fn handle_app_or_tray_menu(app: &AppHandle, state: &AppState, menu_id: &str) {
    if let Some(target_host_id) = host_id_from_menu_id(menu_id) {
        let app_handle = app.clone();
        let app_state = state.clone();
        let host_id = target_host_id.to_owned();
        tauri::async_runtime::spawn(async move {
            if let Err(err) =
                workspace_switcher::switch_to_host(&app_handle, &app_state, &host_id).await
            {
                eprintln!("[4c-mac-tauri] 切换主机失败: {err}");
            }
        });
        return;
    }

    match menu_id {
        MENU_ADD_HOST => workspace_switcher::open_host_manager(app, true),
        MENU_MANAGE_HOSTS => workspace_switcher::open_host_manager(app, false),
        MENU_OPEN_ACTIVE_NEW_WINDOW => {
            let app_handle = app.clone();
            let app_state = state.clone();
            let active_id = state.pool().active_host_id().to_owned();
            tauri::async_runtime::spawn(async move {
                if let Err(err) =
                    workspace_switcher::open_host_in_new_window(&app_handle, &app_state, &active_id)
                        .await
                {
                    eprintln!("[4c-mac-tauri] 在新窗口打开主机失败: {err}");
                }
            });
        }
        MENU_TOGGLE_STAGE => {
            stage::set_enabled(app, state, !stage::enabled(state));
        }
        MENU_OPEN_MAIN => workspace_switcher::show_and_focus_active(app, state),
        MENU_NEEDS_YOU => open_pending_inbox(app, state),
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
            // 用户主动关闭顶部菜单栏图标：确保活跃主窗口可见，且下次关窗直接退出，避免后台失控。
            state.tray_hidden.store(true, Ordering::SeqCst);
            state.tray.set_visible(false);
            workspace_switcher::show_and_focus_active(app, state);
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
        MENU_CHECK_UPDATES => updater::manual_check(app),
        MENU_UPDATE_NOTIFICATIONS => updater::toggle_automatic(app),
        MENU_QUIT => {
            state.quitting.store(true, Ordering::SeqCst);
            state.bridge.stop_core();
            state.sidecar.stop_managed();
            app.exit(0);
        }
        _ => {}
    }
}

pub(crate) fn spawn_mode_switch(app: AppHandle, state: AppState, mode: DaemonMode) {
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

pub(crate) fn fallback_interval(start: Instant, period: Duration) -> Interval {
    let mut interval = interval_at(start + period, period);
    interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
    interval
}

pub(crate) fn spawn_background_loops(app: AppHandle, state: AppState) {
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
        updater::restore_workspace(&poll_app, &poll_state).await;
        updater::start(poll_app.clone());
        let _ = refresh_needs_you_once(&poll_app, &poll_state).await;

        // Startup already read health and pending items. Keep the first badge sync
        // and leave any real event that arrived during startup queued on Notify.
        workspace_switcher::sync_custom_badges(&poll_app, &poll_state);
        let start = Instant::now();
        let mut health_tick = fallback_interval(start, HEALTH_POLL_INTERVAL);
        let mut needs_tick = fallback_interval(start, NEEDS_YOU_POLL_INTERVAL);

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
                    workspace_switcher::sync_custom_badges(&poll_app, &poll_state);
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
}

pub(crate) async fn refresh_needs_you_once(app: &AppHandle, state: &AppState) -> NeedsYouSnapshot {
    let local_base = state.sidecar.active_base_url();
    let (snapshot, local_host_id) = state.bridge.fetch_needs_you(local_base.as_deref()).await;
    *state
        .local_host_id_cache
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = local_host_id;

    let tray = state.tray.clone();
    let summary = snapshot.clone();
    let _ = app.run_on_main_thread(move || tray.update_needs_you(&summary));
    state.notifications.process_snapshot(app, &snapshot);

    if state.set_needs_you(snapshot.clone()) {
        let _ = app.emit(EVENT_NEEDS_YOU_UPDATED, &snapshot);
    }
    workspace_switcher::sync_hosts_ui(app, state);
    snapshot
}

pub(crate) fn apply_daemon_status(app: &AppHandle, state: &AppState, status: &DaemonStatus) {
    let tray = state.tray.clone();
    let current = status.clone();
    let _ = app.run_on_main_thread(move || tray.update_daemon_status(&current));
    workspace_switcher::sync_hosts_ui(app, state);
    let _ = app.emit(EVENT_DAEMON_STATUS_CHANGED, status);

    // 开发模式下保留 Vite devUrl 热重载；生产模式在 daemon 就绪后平滑导航至 daemon Web UI
    if !cfg!(debug_assertions)
        && let Some(web_ui_url) = status.web_ui_url.as_deref()
    {
        navigate_main_window(app, state, web_ui_url);
    }
}

pub(crate) fn navigate_main_window(app: &AppHandle, state: &AppState, target_url: &str) {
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
    let open_pending = state.pending_inbox_on_ready.swap(false, Ordering::SeqCst);
    let effective_url = if open_pending {
        append_pending_view_query(target_url)
    } else {
        target_url.to_owned()
    };
    if let Ok(parsed) = Url::parse(&effective_url)
        && let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL)
    {
        let _ = window.navigate(parsed);
    }
}

/// 拉起当前活跃窗口并切换到「待你决定」汇总页：
/// - 目标窗口已加载 Web UI：直接派发 `cccc:open-pending-inbox` 实现零刷新毫秒切换；
/// - 本机窗口尚未加载完成：记下待打开标记，并在首次导航至 Web UI 时携带 `?view=pending` 兜底打开。
pub(crate) fn open_pending_inbox(app: &AppHandle, state: &AppState) {
    workspace_switcher::show_and_focus_active(app, state);
    let active_label = state.pool().active_window_label();
    let is_local_window = active_label == MAIN_WINDOW_LABEL;
    let web_ui_loaded = !is_local_window
        || cfg!(debug_assertions)
        || state
            .last_navigated_url
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some();
    if web_ui_loaded {
        state.pending_inbox_on_ready.store(false, Ordering::SeqCst);
        if let Some(window) = app
            .get_webview_window(&active_label)
            .or_else(|| app.get_webview_window(MAIN_WINDOW_LABEL))
        {
            let _ =
                window.eval("window.dispatchEvent(new CustomEvent('cccc:open-pending-inbox'));");
        }
    } else {
        state.pending_inbox_on_ready.store(true, Ordering::SeqCst);
        if let Some(web_ui_url) = state.sidecar.status().web_ui_url.as_deref() {
            navigate_main_window(app, state, web_ui_url);
        }
    }
}

pub(crate) fn append_pending_view_query(base_url: &str) -> String {
    let Ok(mut parsed) = Url::parse(base_url) else {
        return base_url.to_owned();
    };
    let already_has_view = parsed.query_pairs().any(|(key, _)| key == "view");
    if !already_has_view {
        parsed.query_pairs_mut().append_pair("view", "pending");
    }
    parsed.into()
}
