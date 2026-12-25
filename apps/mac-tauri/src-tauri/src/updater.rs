//! 自动更新骨架（基于 `tauri-plugin-updater`）。
//!
//! 在 `tauri.conf.json` 的 `plugins.updater.pubkey` 仍为占位符期间保持静默禁用，
//! 避免请求无效签名造成噪音；填入真实 minisign 公钥并配置 Release `latest.json` 后自动生效。

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::UpdaterExt;

use crate::client_bridge::EVENT_UPDATE_AVAILABLE;

const PLACEHOLDER_PUBKEY: &str = "PLACEHOLDER_REPLACE_WITH_MINISIGN_PUBLIC_KEY";

/// 更新检查结果。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub configured: bool,
    pub available: bool,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub message: String,
}

/// 判断 updater 是否已经配置真实公钥。
pub fn is_updater_configured(app: &AppHandle) -> bool {
    let Some(updater_cfg) = app.config().plugins.0.get("updater") else {
        return false;
    };
    let pubkey = updater_cfg
        .get("pubkey")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    !pubkey.is_empty() && pubkey != PLACEHOLDER_PUBKEY
}

/// 检查更新（不强制打断用户，发现新版本时向前端广播事件）。
pub async fn check_for_updates(app: &AppHandle) -> UpdateCheckResult {
    let current_version = app.package_info().version.to_string();
    if !is_updater_configured(app) {
        return UpdateCheckResult {
            configured: false,
            available: false,
            current_version,
            latest_version: None,
            message: "自动更新尚未配置签名公钥（当前为占位配置）。".to_owned(),
        };
    }

    let updater = match app.updater() {
        Ok(updater) => updater,
        Err(err) => {
            return UpdateCheckResult {
                configured: true,
                available: false,
                current_version,
                latest_version: None,
                message: format!("初始化更新器失败: {err}"),
            };
        }
    };

    match updater.check().await {
        Ok(Some(update)) => {
            let latest = update.version.clone();
            let result = UpdateCheckResult {
                configured: true,
                available: true,
                current_version,
                latest_version: Some(latest.clone()),
                message: format!("发现新版本 v{latest}"),
            };
            let _ = app.emit(EVENT_UPDATE_AVAILABLE, &result);
            result
        }
        Ok(None) => UpdateCheckResult {
            configured: true,
            available: false,
            current_version,
            latest_version: None,
            message: "当前已是最新版本。".to_owned(),
        },
        Err(err) => UpdateCheckResult {
            configured: true,
            available: false,
            current_version,
            latest_version: None,
            message: format!("检查更新失败: {err}"),
        },
    }
}
