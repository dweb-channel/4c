//! 桌面壳配置与路径解析。
//!
//! 设计原则：
//! - 外部 daemon 探测只读读取 `<CCCC_HOME>/daemon/web_runtime.json` 与环境变量，不修改外部目录。
//! - 内置托管 sidecar 默认使用独立应用目录与隔离端口段（18848..=18898），避免干扰生产 `~/.cccc` 的 8848 实例。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use directories::BaseDirs;
use serde::{Deserialize, Serialize};

pub const APP_IDENTIFIER: &str = "ai.dweb.4c.mac";
pub const DEFAULT_WEB_HOST: &str = "127.0.0.1";
pub const DEFAULT_EXTERNAL_PORT: u16 = 8848;
pub const DEFAULT_MANAGED_PORT_START: u16 = 18848;
pub const DEFAULT_MANAGED_PORT_END: u16 = 18898;
pub const DEFAULT_WAKE_SHORTCUT: &str = "CommandOrControl+Shift+C";

/// Daemon 连接与托管策略。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DaemonMode {
    /// 优先绑定已运行的外部 daemon；未运行则启动内置隔离 sidecar。
    #[default]
    Auto,
    /// 仅连接外部 daemon（兼容 CLI / PWA / 远端），绝不拉起或停止 daemon。
    External,
    /// 强制使用本壳托管的隔离 sidecar（独立目录与空闲端口）。
    ManagedSidecar,
}

impl DaemonMode {
    pub fn as_label(self) -> &'static str {
        match self {
            Self::Auto => "自动（优先外部，离线启动内置）",
            Self::External => "外部 Daemon",
            Self::ManagedSidecar => "内置 Sidecar（隔离）",
        }
    }
}

/// 持久化在用户应用配置目录中的壳配置。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersistedShellConfig {
    #[serde(default)]
    pub mode: DaemonMode,
    #[serde(default)]
    pub external_url: Option<String>,
    #[serde(default)]
    pub managed_port: Option<u16>,
    #[serde(default = "default_wake_shortcut")]
    pub wake_shortcut: String,
    #[serde(default = "default_true")]
    pub notifications_enabled: bool,
    #[serde(default = "default_true")]
    pub keep_in_tray_on_close: bool,
}

fn default_wake_shortcut() -> String {
    DEFAULT_WAKE_SHORTCUT.to_owned()
}

fn default_true() -> bool {
    true
}

impl Default for PersistedShellConfig {
    fn default() -> Self {
        Self {
            mode: DaemonMode::Auto,
            external_url: None,
            managed_port: None,
            wake_shortcut: default_wake_shortcut(),
            notifications_enabled: true,
            keep_in_tray_on_close: true,
        }
    }
}

/// 运行时生效的完整配置。
#[derive(Clone, Debug)]
pub struct ShellConfig {
    pub persisted: PersistedShellConfig,
    pub config_path: PathBuf,
    pub client_db_path: PathBuf,
    pub managed_home: PathBuf,
    pub logs_dir: PathBuf,
    pub sidecar_log_path: PathBuf,
}

impl ShellConfig {
    /// 从磁盘和环境变量加载配置；磁盘缺失或损坏时安全回退默认值。
    pub fn load() -> Self {
        let (app_support, logs_dir) = resolve_macos_app_dirs();
        let config_path = app_support.join("shell-config.json");

        let mut persisted = fs::read_to_string(&config_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<PersistedShellConfig>(&raw).ok())
            .unwrap_or_default();

        // 允许环境变量临时覆盖（便于开发、测试与隔离调试）
        if let Ok(raw_mode) = env::var("CCCC_TAURI_MODE") {
            match raw_mode.trim().to_ascii_lowercase().as_str() {
                "auto" => persisted.mode = DaemonMode::Auto,
                "external" => persisted.mode = DaemonMode::External,
                "managed" | "sidecar" | "managed_sidecar" => {
                    persisted.mode = DaemonMode::ManagedSidecar;
                }
                _ => {}
            }
        }
        if let Ok(url) = env::var("CCCC_DESKTOP_URL") {
            let trimmed = normalize_base_url(&url);
            if !trimmed.is_empty() {
                persisted.external_url = Some(trimmed);
            }
        }
        if let Some(port) = parse_env_port("CCCC_TAURI_PORT") {
            persisted.managed_port = Some(port);
        }
        if let Ok(shortcut) = env::var("CCCC_TAURI_SHORTCUT") {
            let trimmed = shortcut.trim();
            if !trimmed.is_empty() {
                persisted.wake_shortcut = trimmed.to_owned();
            }
        }

        let managed_home = env::var_os("CCCC_TAURI_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| app_support.join("cccc-home"));
        let client_db_path = env::var_os("CCCC_TAURI_CLIENT_DB")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| app_support.join("client-core.sqlite3"));
        let sidecar_log_path = logs_dir.join("sidecar.log");

        Self {
            persisted,
            config_path,
            client_db_path,
            managed_home,
            logs_dir,
            sidecar_log_path,
        }
    }

    /// 将当前持久化字段写入应用配置目录。
    pub fn save(&self) -> Result<(), String> {
        if let Some(parent) = self.config_path.parent() {
            fs::create_dir_all(parent).map_err(|err| format!("创建配置目录失败: {err}"))?;
        }
        let body = serde_json::to_string_pretty(&self.persisted)
            .map_err(|err| format!("序列化配置失败: {err}"))?;
        fs::write(&self.config_path, body).map_err(|err| format!("写入配置失败: {err}"))
    }

    /// 推导外部 daemon 的候选地址列表（按优先级去重）。
    pub fn external_candidates(&self) -> Vec<ExternalCandidate> {
        let mut candidates = Vec::new();
        let mut push_unique = |cand: ExternalCandidate| {
            if !candidates
                .iter()
                .any(|item: &ExternalCandidate| item.base_url == cand.base_url)
            {
                candidates.push(cand);
            }
        };

        // 1. 显式配置的外部 URL
        if let Some(url) = self.persisted.external_url.as_deref() {
            let normalized = normalize_base_url(url);
            if !normalized.is_empty() {
                push_unique(ExternalCandidate {
                    base_url: normalized,
                    version: None,
                });
            }
        }

        // 2. 只读解析 `<CCCC_HOME>/daemon/web_runtime.json`
        if let Some(live) = read_external_web_runtime() {
            push_unique(live);
        }

        // 3. 环境变量 CCCC_WEB_HOST / CCCC_WEB_PORT 或默认 127.0.0.1:8848
        let env_host = env::var("CCCC_WEB_HOST")
            .ok()
            .and_then(|value| normalize_bind_host(&value))
            .unwrap_or_else(|| DEFAULT_WEB_HOST.to_owned());
        let env_port = parse_env_port("CCCC_WEB_PORT").unwrap_or(DEFAULT_EXTERNAL_PORT);
        push_unique(ExternalCandidate {
            base_url: format_http_origin(&env_host, env_port),
            version: None,
        });

        candidates
    }
}

/// 外部 daemon 的探测候选目标。
#[derive(Clone, Debug)]
pub struct ExternalCandidate {
    pub base_url: String,
    pub version: Option<String>,
}

/// 解析 macOS 标准的 Application Support 与 Logs 目录。
fn resolve_macos_app_dirs() -> (PathBuf, PathBuf) {
    if let Some(base) = BaseDirs::new() {
        let home = base.home_dir();
        let app_support = home
            .join("Library")
            .join("Application Support")
            .join(APP_IDENTIFIER);
        let logs = home.join("Library").join("Logs").join(APP_IDENTIFIER);
        return (app_support, logs);
    }
    let fallback = env::temp_dir().join(APP_IDENTIFIER);
    (fallback.join("support"), fallback.join("logs"))
}

/// 只读读取外部 daemon 写入的 `web_runtime.json`（不创建或修改任何文件）。
fn read_external_web_runtime() -> Option<ExternalCandidate> {
    let cccc_home = resolve_external_cccc_home()?;
    let runtime_path = cccc_home.join("daemon").join("web_runtime.json");
    let bytes = fs::read(runtime_path).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let raw_host = value.get("host")?.as_str()?;
    let port = u16::try_from(value.get("port")?.as_u64()?).ok()?;
    if port == 0 {
        return None;
    }
    let host = normalize_bind_host(raw_host)?;
    let version = value
        .get("version")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned);
    Some(ExternalCandidate {
        base_url: format_http_origin(&host, port),
        version,
    })
}

fn resolve_external_cccc_home() -> Option<PathBuf> {
    if let Some(raw) = env::var_os("CCCC_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(raw));
    }
    BaseDirs::new().map(|base| base.home_dir().join(".cccc"))
}

fn parse_env_port(key: &str) -> Option<u16> {
    env::var(key)
        .ok()
        .and_then(|raw| raw.trim().parse::<u16>().ok())
        .filter(|port| *port > 0)
}

/// 将 daemon 监听地址（含通配符 `0.0.0.0` / `::`）规范化为可连接的客户端主机。
pub fn normalize_bind_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('[').trim_end_matches(']');
    let host = match trimmed {
        "" | "0.0.0.0" | "::" | "localhost" => DEFAULT_WEB_HOST,
        other => other,
    };
    if host
        .chars()
        .any(|ch| ch.is_whitespace() || ch == '/' || ch == '@')
    {
        return None;
    }
    Some(host.to_owned())
}

pub fn format_http_origin(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("http://[{host}]:{port}")
    } else {
        format!("http://{host}:{port}")
    }
}

pub fn normalize_base_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_owned()
    } else {
        format!("http://{trimmed}")
    }
}

pub fn web_ui_url_for(base_url: &str) -> String {
    format!("{}/ui/", base_url.trim_end_matches('/'))
}

/// 读取日志文件尾部若干字节，用于在 sidecar 启动失败时提供精准报错。
pub fn read_log_tail(path: &Path, max_bytes: usize) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let start = bytes.len().saturating_sub(max_bytes);
    let text = String::from_utf8_lossy(&bytes[start..]).trim().to_owned();
    if text.is_empty() { None } else { Some(text) }
}
