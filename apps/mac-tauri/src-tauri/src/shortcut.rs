//! 全局唤醒快捷键注册（默认 `CommandOrControl+Shift+C`）。
//!
//! 若快捷键与其他应用冲突，记录错误并降级，不阻塞桌面壳启动。

use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

/// 注册全局唤醒快捷键：按下时若主窗口已聚焦则隐藏，否则显示并聚焦。
pub fn register_wake_shortcut(app: &AppHandle, shortcut_str: &str) -> Result<(), String> {
    let shortcut = shortcut_str.trim();
    if shortcut.is_empty() {
        return Ok(());
    }

    app.global_shortcut()
        .on_shortcut(shortcut, |app_handle, _shortcut, event| {
            if event.state() != ShortcutState::Pressed {
                return;
            }
            toggle_main_window(app_handle);
        })
        .map_err(|err| format!("注册全局快捷键 `{shortcut}` 失败: {err}"))
}

fn toggle_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let is_visible = window.is_visible().unwrap_or(false);
    let is_focused = window.is_focused().unwrap_or(false);

    if is_visible && is_focused {
        let _ = window.hide();
    } else {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
