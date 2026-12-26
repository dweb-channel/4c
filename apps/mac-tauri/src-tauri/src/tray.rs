//! macOS 菜单栏（Tray）：展示 `needs-you` 待处理计数、daemon 状态与高频快捷操作。

use std::sync::{Arc, Mutex};

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use crate::client_bridge::NeedsYouSnapshot;
use crate::config::DaemonMode;
use crate::sidecar::{ConnectionState, DaemonStatus};
use crate::tray_icon::{detect_dark_menu_bar, render_tray_icon};

pub const TRAY_ID: &str = "cccc-main-tray";

pub const MENU_OPEN_MAIN: &str = "open_main";
pub const MENU_NEEDS_YOU: &str = "status_needs_you";
pub const MENU_DAEMON_STATUS: &str = "status_daemon";
pub const MENU_MODE_AUTO: &str = "mode_auto";
pub const MENU_MODE_EXTERNAL: &str = "mode_external";
pub const MENU_MODE_MANAGED: &str = "mode_managed";
pub const MENU_RESTART_DAEMON: &str = "restart_daemon";
pub const MENU_OPEN_LOGS: &str = "open_logs";
pub const MENU_TOGGLE_NOTIFICATIONS: &str = "toggle_notifications";
pub const MENU_TOGGLE_KEEP_IN_TRAY: &str = "toggle_keep_in_tray";
pub const MENU_TEST_NOTIFICATION: &str = "test_notification";
pub const MENU_HIDE_TRAY: &str = "hide_tray";
pub const MENU_CHECK_UPDATES: &str = "check_updates";
pub const MENU_QUIT: &str = "quit_app";

struct TrayHandles {
    tray: TrayIcon<Wry>,
    needs_you_item: MenuItem<Wry>,
    daemon_status_item: MenuItem<Wry>,
    restart_item: MenuItem<Wry>,
    mode_auto_item: MenuItem<Wry>,
    mode_external_item: MenuItem<Wry>,
    mode_managed_item: MenuItem<Wry>,
    notifications_item: MenuItem<Wry>,
    keep_in_tray_item: MenuItem<Wry>,
    last_icon_state: Option<(usize, bool)>,
}

/// 菜单栏状态控制器，封装动态计数和状态文案刷新。
#[derive(Clone, Default)]
pub struct TrayController {
    handles: Arc<Mutex<Option<TrayHandles>>>,
}

impl TrayController {
    pub fn new() -> Self {
        Self::default()
    }

    /// 初始化托盘图标与菜单，并绑定菜单动作回调。
    pub fn setup<F>(
        &self,
        app: &AppHandle,
        initial_status: &DaemonStatus,
        notifications_enabled: bool,
        keep_in_tray_on_close: bool,
        on_menu: F,
    ) -> tauri::Result<()>
    where
        F: Fn(&AppHandle, &str) + Send + Sync + 'static,
    {
        let open_main = MenuItem::with_id(
            app,
            MENU_OPEN_MAIN,
            "打开 4C 主窗口",
            true,
            Some("CommandOrControl+Shift+C"),
        )?;
        let needs_you_item =
            MenuItem::with_id(app, MENU_NEEDS_YOU, "待处理：暂无", true, None::<&str>)?;
        let daemon_status_item = MenuItem::with_id(
            app,
            MENU_DAEMON_STATUS,
            daemon_status_text(initial_status),
            false,
            None::<&str>,
        )?;

        let mode_auto_item = MenuItem::with_id(
            app,
            MENU_MODE_AUTO,
            mode_label(DaemonMode::Auto, initial_status.mode),
            true,
            None::<&str>,
        )?;
        let mode_external_item = MenuItem::with_id(
            app,
            MENU_MODE_EXTERNAL,
            mode_label(DaemonMode::External, initial_status.mode),
            true,
            None::<&str>,
        )?;
        let mode_managed_item = MenuItem::with_id(
            app,
            MENU_MODE_MANAGED,
            mode_label(DaemonMode::ManagedSidecar, initial_status.mode),
            true,
            None::<&str>,
        )?;
        let mode_submenu = Submenu::with_items(
            app,
            "切换 Daemon 模式",
            true,
            &[&mode_auto_item, &mode_external_item, &mode_managed_item],
        )?;

        let notifications_item = MenuItem::with_id(
            app,
            MENU_TOGGLE_NOTIFICATIONS,
            toggle_label("桌面通知", notifications_enabled),
            true,
            None::<&str>,
        )?;
        let keep_in_tray_item = MenuItem::with_id(
            app,
            MENU_TOGGLE_KEEP_IN_TRAY,
            toggle_label("关闭窗口时保留菜单栏", keep_in_tray_on_close),
            true,
            None::<&str>,
        )?;
        let test_notification =
            MenuItem::with_id(app, MENU_TEST_NOTIFICATION, "发送测试通知", true, None::<&str>)?;
        let hide_tray = MenuItem::with_id(
            app,
            MENU_HIDE_TRAY,
            "关闭菜单栏图标（不退出主窗口）",
            true,
            None::<&str>,
        )?;
        let notify_submenu = Submenu::with_items(
            app,
            "通知与菜单栏",
            true,
            &[
                &notifications_item,
                &keep_in_tray_item,
                &test_notification,
                &hide_tray,
            ],
        )?;

        let restart_item = MenuItem::with_id(
            app,
            MENU_RESTART_DAEMON,
            "重启内置 Sidecar",
            initial_status.mode != DaemonMode::External,
            None::<&str>,
        )?;
        let open_logs = MenuItem::with_id(app, MENU_OPEN_LOGS, "打开日志目录", true, None::<&str>)?;
        let check_updates =
            MenuItem::with_id(app, MENU_CHECK_UPDATES, "检查更新", true, None::<&str>)?;
        let quit = MenuItem::with_id(app, MENU_QUIT, "退出 4C", true, Some("CommandOrControl+Q"))?;

        let sep1 = PredefinedMenuItem::separator(app)?;
        let sep2 = PredefinedMenuItem::separator(app)?;
        let sep3 = PredefinedMenuItem::separator(app)?;

        let menu = Menu::with_items(
            app,
            &[
                &open_main,
                &needs_you_item,
                &daemon_status_item,
                &sep1,
                &notify_submenu,
                &mode_submenu,
                &restart_item,
                &open_logs,
                &sep2,
                &check_updates,
                &sep3,
                &quit,
            ],
        )?;

        let initial_dark = detect_dark_menu_bar();
        let initial_icon = render_tray_icon(0, initial_dark);
        let tray = TrayIconBuilder::with_id(TRAY_ID)
            .icon_templated(initial_icon.image)
            .tooltip("4C")
            .menu(&menu)
            .show_menu_on_left_click(true)
            .on_menu_event(move |app_handle, event| {
                on_menu(app_handle, event.id.as_ref());
            })
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } = event
                {
                    focus_or_show_main(tray.app_handle());
                } else if let TrayIconEvent::Click {
                    button: MouseButton::Middle,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    focus_or_show_main(tray.app_handle());
                }
            })
            .build(app)?;

        let mut guard = self.lock();
        *guard = Some(TrayHandles {
            tray,
            needs_you_item,
            daemon_status_item,
            restart_item,
            mode_auto_item,
            mode_external_item,
            mode_managed_item,
            notifications_item,
            keep_in_tray_item,
            last_icon_state: Some((0, initial_dark)),
        });
        Ok(())
    }

    pub fn update_preferences(&self, notifications_enabled: bool, keep_in_tray_on_close: bool) {
        let guard = self.lock();
        let Some(handles) = guard.as_ref() else {
            return;
        };
        let _ = handles
            .notifications_item
            .set_text(toggle_label("桌面通知", notifications_enabled));
        let _ = handles
            .keep_in_tray_item
            .set_text(toggle_label("关闭窗口时保留菜单栏", keep_in_tray_on_close));
    }

    /// 隐藏或重新显示顶部菜单栏图标（允许用户主动关闭菜单栏常驻）。
    pub fn set_visible(&self, visible: bool) {
        let guard = self.lock();
        if let Some(handles) = guard.as_ref() {
            let _ = handles.tray.set_visible(visible);
        }
    }

    /// 刷新菜单栏待处理角标计数与文案。
    pub fn update_needs_you(&self, snapshot: &NeedsYouSnapshot) {
        let mut guard = self.lock();
        let Some(handles) = guard.as_mut() else {
            return;
        };

        // 待处理数字直接渲染在 Chet 图标右上角蓝色圆形角标上，移除图标旁冗余纯文本数字
        let _ = handles.tray.set_title(Some(String::new()));
        let dark_menu_bar = if snapshot.urgent_count > 0 {
            detect_dark_menu_bar()
        } else {
            false
        };
        let next_icon_state = (snapshot.urgent_count, dark_menu_bar);
        if handles.last_icon_state != Some(next_icon_state) {
            let rendered = render_tray_icon(snapshot.urgent_count, dark_menu_bar);
            if rendered.is_template {
                let _ = handles.tray.set_icon_templated(Some(rendered.image));
            } else {
                let _ = handles.tray.set_icon(Some(rendered.image));
            }
            handles.last_icon_state = Some(next_icon_state);
        }

        let tooltip = if snapshot.urgent_count > 0 {
            format!("4C · {} 项待处理", snapshot.urgent_count)
        } else if snapshot.done_unread > 0 {
            format!("4C · {} 项已完成未读", snapshot.done_unread)
        } else {
            "4C".to_owned()
        };
        let _ = handles.tray.set_tooltip(Some(tooltip));

        let item_text = format_needs_you_summary(snapshot);
        let _ = handles.needs_you_item.set_text(item_text);
    }

    /// 刷新菜单栏中的 daemon 连接状态与模式勾选状态。
    pub fn update_daemon_status(&self, status: &DaemonStatus) {
        let guard = self.lock();
        let Some(handles) = guard.as_ref() else {
            return;
        };

        let _ = handles
            .daemon_status_item
            .set_text(daemon_status_text(status));
        let _ = handles
            .restart_item
            .set_enabled(status.mode != DaemonMode::External);
        let _ = handles
            .mode_auto_item
            .set_text(mode_label(DaemonMode::Auto, status.mode));
        let _ = handles
            .mode_external_item
            .set_text(mode_label(DaemonMode::External, status.mode));
        let _ = handles
            .mode_managed_item
            .set_text(mode_label(DaemonMode::ManagedSidecar, status.mode));
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<TrayHandles>> {
        match self.handles.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

fn format_needs_you_summary(snapshot: &NeedsYouSnapshot) -> String {
    if snapshot.urgent_count == 0 {
        if snapshot.done_unread > 0 {
            return format!("待处理：暂无（已完成未读 {}）", snapshot.done_unread);
        }
        return "待处理：暂无".to_owned();
    }

    let mut parts = Vec::new();
    if snapshot.waiting_approval > 0 {
        parts.push(format!("审批 {}", snapshot.waiting_approval));
    }
    if snapshot.waiting_reply > 0 {
        parts.push(format!("回复 {}", snapshot.waiting_reply));
    }
    if snapshot.member_error > 0 {
        parts.push(format!("异常 {}", snapshot.member_error));
    }
    if parts.is_empty() {
        format!("待处理：{} 项", snapshot.urgent_count)
    } else {
        format!(
            "待处理：{} 项（{}）",
            snapshot.urgent_count,
            parts.join(" · ")
        )
    }
}

fn daemon_status_text(status: &DaemonStatus) -> String {
    let addr = status
        .base_url
        .as_deref()
        .map(|url| {
            url.trim_start_matches("http://")
                .trim_start_matches("https://")
        })
        .unwrap_or("未连接");
    match status.connection {
        ConnectionState::ConnectedExternal => format!("状态：已连接外部（{addr}）"),
        ConnectionState::RunningManaged => format!("状态：内置运行中（{addr}）"),
        ConnectionState::Starting => "状态：正在启动内置 Sidecar…".to_owned(),
        ConnectionState::Disconnected => "状态：Daemon 未连接".to_owned(),
        ConnectionState::Error => "状态：Daemon 启动异常（可查看日志）".to_owned(),
    }
}

fn toggle_label(label: &str, enabled: bool) -> String {
    let prefix = if enabled { "✓ " } else { "   " };
    format!("{prefix}{label}")
}

fn mode_label(item_mode: DaemonMode, current_mode: DaemonMode) -> String {
    let prefix = if item_mode == current_mode {
        "✓ "
    } else {
        "   "
    };
    format!("{prefix}{}", item_mode.as_label())
}

fn focus_or_show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
