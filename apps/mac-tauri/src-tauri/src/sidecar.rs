//! Daemon 生命周期管理：支持绑定外部已有 daemon，也支持托管隔离的内置 sidecar。
//!
//! 核心约束：
//! - 外部 daemon 仅做探活与读写通信，绝不终止或覆盖其配置。
//! - 托管 sidecar 默认使用独立 `CCCC_HOME` 与自动挑选的空闲端口（18848..=18898），
//!   不触碰生产 `~/.cccc` 的 8848 实例。

use std::env;
use std::fs::{self, File};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use directories::BaseDirs;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{
    DEFAULT_MANAGED_PORT_END, DEFAULT_MANAGED_PORT_START, DEFAULT_WEB_HOST, DaemonMode,
    ShellConfig, format_http_origin, normalize_base_url, read_log_tail, web_ui_url_for,
};

const PROBE_TIMEOUT: Duration = Duration::from_millis(900);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(20);
const STARTUP_POLL_INTERVAL: Duration = Duration::from_millis(250);
const LOG_TAIL_LIMIT: usize = 2048;

/// 当前与 daemon 的连接状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    ConnectedExternal,
    RunningManaged,
    Starting,
    Disconnected,
    Error,
}

/// 暴露给托盘菜单和前端桥接层的只读状态快照。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub mode: DaemonMode,
    pub connection: ConnectionState,
    pub base_url: Option<String>,
    pub web_ui_url: Option<String>,
    pub version: Option<String>,
    pub managed_pid: Option<u32>,
    pub managed_port: Option<u16>,
    pub sidecar_path: Option<String>,
    pub sidecar_log_path: String,
    pub logs_dir: String,
    pub wake_shortcut: String,
    pub last_error: Option<String>,
}

/// 正在运行的内置 sidecar 句柄。
struct ManagedProcess {
    child: Child,
    base_url: String,
}

struct ManagerInner {
    managed: Option<ManagedProcess>,
    status: DaemonStatus,
    resource_dir: Option<PathBuf>,
}

/// 线程安全的 Daemon / Sidecar 生命周期管理器。
/// 与 `AppState` 共享同一份 `Arc<Mutex<ShellConfig>>`，避免多副本覆写 `shell-config.json`。
#[derive(Clone)]
pub struct SidecarManager {
    config: Arc<Mutex<ShellConfig>>,
    inner: Arc<Mutex<ManagerInner>>,
    http: Client,
}

impl SidecarManager {
    pub fn new(config: Arc<Mutex<ShellConfig>>, resource_dir: Option<PathBuf>) -> Self {
        let sidecar_path =
            discover_sidecar_binary(resource_dir.as_deref()).map(|p| p.display().to_string());
        let (mode, sidecar_log_path, logs_dir, wake_shortcut) = {
            let cfg = config
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (
                cfg.persisted.mode,
                cfg.sidecar_log_path.display().to_string(),
                cfg.logs_dir.display().to_string(),
                cfg.persisted.wake_shortcut.clone(),
            )
        };
        let status = DaemonStatus {
            mode,
            connection: ConnectionState::Disconnected,
            base_url: None,
            web_ui_url: None,
            version: None,
            managed_pid: None,
            managed_port: None,
            sidecar_path,
            sidecar_log_path,
            logs_dir,
            wake_shortcut,
            last_error: None,
        };
        let http = Client::builder()
            .timeout(PROBE_TIMEOUT)
            .no_proxy()
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            config,
            inner: Arc::new(Mutex::new(ManagerInner {
                managed: None,
                status,
                resource_dir,
            })),
            http,
        }
    }

    fn lock_config(&self) -> std::sync::MutexGuard<'_, ShellConfig> {
        match self.config.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// 返回当前状态快照。
    pub fn status(&self) -> DaemonStatus {
        let guard = self.lock();
        guard.status.clone()
    }

    /// 返回当前可用的 daemon base_url（如 `http://127.0.0.1:8848`）。
    pub fn active_base_url(&self) -> Option<String> {
        let guard = self.lock();
        guard.status.base_url.clone()
    }

    /// 返回当前配置中的日志目录，并在缺失时自动创建。
    pub fn ensure_logs_dir(&self) -> Result<PathBuf, String> {
        let logs_dir = self.lock_config().logs_dir.clone();
        fs::create_dir_all(&logs_dir).map_err(|err| format!("创建日志目录失败: {err}"))?;
        Ok(logs_dir)
    }

    /// 按当前策略确保 daemon 可用：
    /// - `External`：仅探测外部 daemon；
    /// - `ManagedSidecar`：复用或拉起隔离的内置 sidecar；
    /// - `Auto`：先探测外部 daemon，若未在线则拉起内置 sidecar。
    pub async fn ensure_ready(&self) -> DaemonStatus {
        let (mode, external_candidates) = {
            let cfg = self.lock_config();
            (cfg.persisted.mode, cfg.external_candidates())
        };

        match mode {
            DaemonMode::External => {
                // 切到外部模式时停止本壳托管进程，避免双实例占用资源
                self.stop_managed();
                self.probe_external_or_disconnect(&external_candidates)
                    .await
            }
            DaemonMode::ManagedSidecar => self.ensure_managed_running().await,
            DaemonMode::Auto => {
                // 如果已托管着健康运行中的内置 sidecar，优先保活；否则先探测外部 daemon
                if let Some(status) = self.check_existing_managed().await {
                    return status;
                }
                if let Some(status) = self.try_connect_external(&external_candidates).await {
                    return status;
                }
                self.ensure_managed_running().await
            }
        }
    }

    /// 切换运行模式并立即重连，同时持久化用户选择。
    pub async fn switch_mode(
        &self,
        mode: DaemonMode,
        external_url: Option<String>,
    ) -> Result<DaemonStatus, String> {
        {
            let mut cfg = self.lock_config();
            cfg.persisted.mode = mode;
            if let Some(raw_url) = external_url {
                let normalized = normalize_base_url(&raw_url);
                cfg.persisted.external_url = if normalized.is_empty() {
                    None
                } else {
                    Some(normalized)
                };
            }
            cfg.save()?;
        }
        {
            let mut guard = self.lock();
            guard.status.mode = mode;
            guard.status.last_error = None;
        }
        Ok(self.ensure_ready().await)
    }

    /// 重启本壳托管的内置 sidecar（外部 daemon 模式下不执行破坏性操作）。
    pub async fn restart_managed(&self) -> Result<DaemonStatus, String> {
        let mode = self.lock_config().persisted.mode;
        if mode == DaemonMode::External {
            return Err(
                "当前为外部 Daemon 模式，为避免影响外部会话，不直接重启外部进程。".to_owned(),
            );
        }
        self.stop_managed();
        Ok(self.ensure_managed_running().await)
    }

    /// 仅停止本壳自己拉起的 sidecar 子进程，绝不影响外部 daemon。
    pub fn stop_managed(&self) {
        let mut guard = self.lock();
        if let Some(mut managed) = guard.managed.take() {
            terminate_child(&mut managed.child);
        }
        guard.status.managed_pid = None;
        guard.status.managed_port = None;
        if guard.status.connection == ConnectionState::RunningManaged {
            guard.status.connection = ConnectionState::Disconnected;
            guard.status.base_url = None;
            guard.status.web_ui_url = None;
        }
    }

    /// 轻量健康刷新：供后台定时循环检查当前连接是否依然存活。
    pub async fn refresh_health(&self) -> DaemonStatus {
        let snapshot = self.status();
        if let Some(base_url) = snapshot.base_url.as_deref()
            && let Some(probe) = self.probe_daemon(base_url).await
        {
            let mut guard = self.lock();
            if probe.version.is_some() {
                guard.status.version = probe.version;
            }
            guard.status.last_error = None;
            return guard.status.clone();
        }
        // 连接断开后自动走一次策略恢复
        self.ensure_ready().await
    }

    async fn check_existing_managed(&self) -> Option<DaemonStatus> {
        let maybe_url = {
            let mut guard = self.lock();
            let managed = guard.managed.as_mut()?;
            match managed.child.try_wait() {
                Ok(Some(_)) | Err(_) => {
                    guard.managed = None;
                    guard.status.managed_pid = None;
                    guard.status.managed_port = None;
                    return None;
                }
                Ok(None) => Some(managed.base_url.clone()),
            }
        };

        let base_url = maybe_url?;
        let probe = self.probe_daemon(&base_url).await?;
        let mut guard = self.lock();
        guard.status.connection = ConnectionState::RunningManaged;
        guard.status.base_url = Some(base_url.clone());
        guard.status.web_ui_url = Some(web_ui_url_for(&base_url));
        if probe.version.is_some() {
            guard.status.version = probe.version;
        }
        guard.status.last_error = None;
        Some(guard.status.clone())
    }

    async fn try_connect_external(
        &self,
        candidates: &[crate::config::ExternalCandidate],
    ) -> Option<DaemonStatus> {
        for cand in candidates {
            if let Some(probe) = self.probe_daemon(&cand.base_url).await {
                let mut guard = self.lock();
                guard.status.connection = ConnectionState::ConnectedExternal;
                guard.status.base_url = Some(cand.base_url.clone());
                guard.status.web_ui_url = Some(web_ui_url_for(&cand.base_url));
                guard.status.version = probe.version.or_else(|| cand.version.clone());
                guard.status.managed_pid = None;
                guard.status.managed_port = None;
                guard.status.last_error = None;
                return Some(guard.status.clone());
            }
        }
        None
    }

    async fn probe_external_or_disconnect(
        &self,
        candidates: &[crate::config::ExternalCandidate],
    ) -> DaemonStatus {
        if let Some(connected) = self.try_connect_external(candidates).await {
            return connected;
        }
        let tried = candidates
            .iter()
            .map(|c| c.base_url.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let mut guard = self.lock();
        guard.status.connection = ConnectionState::Disconnected;
        guard.status.base_url = None;
        guard.status.web_ui_url = None;
        guard.status.version = None;
        guard.status.last_error = Some(format!(
            "未检测到运行中的外部 4C daemon（已探测：{tried}）。请先运行 `cccc` 或切换到内置 Sidecar 模式。"
        ));
        guard.status.clone()
    }

    async fn ensure_managed_running(&self) -> DaemonStatus {
        if let Some(running) = self.check_existing_managed().await {
            return running;
        }

        let resource_dir = {
            let mut guard = self.lock();
            guard.status.connection = ConnectionState::Starting;
            guard.status.last_error = None;
            guard.resource_dir.clone()
        };
        let (preferred_port, managed_home, sidecar_log_path) = {
            let cfg = self.lock_config();
            (
                cfg.persisted.managed_port,
                cfg.managed_home.clone(),
                cfg.sidecar_log_path.clone(),
            )
        };

        let Some(binary_path) = discover_sidecar_binary(resource_dir.as_deref()) else {
            let mut guard = self.lock();
            guard.status.connection = ConnectionState::Error;
            guard.status.sidecar_path = None;
            guard.status.last_error = Some(
                "未找到 `cccc` 可执行文件。请放入 bundle sidecar、设置 `CCCC_BIN`，或安装到 PATH 后重试。"
                    .to_owned(),
            );
            return guard.status.clone();
        };

        let port = match pick_available_port(preferred_port) {
            Ok(port) => port,
            Err(err) => {
                let mut guard = self.lock();
                guard.status.connection = ConnectionState::Error;
                guard.status.last_error = Some(err);
                return guard.status.clone();
            }
        };

        let base_url = format_http_origin(DEFAULT_WEB_HOST, port);
        let child = match spawn_sidecar(&binary_path, port, &managed_home, &sidecar_log_path) {
            Ok(child) => child,
            Err(err) => {
                let mut guard = self.lock();
                guard.status.connection = ConnectionState::Error;
                guard.status.sidecar_path = Some(binary_path.display().to_string());
                guard.status.last_error = Some(err);
                return guard.status.clone();
            }
        };

        let pid = child.id();
        {
            let mut guard = self.lock();
            guard.managed = Some(ManagedProcess {
                child,
                base_url: base_url.clone(),
            });
            guard.status.sidecar_path = Some(binary_path.display().to_string());
            guard.status.managed_pid = Some(pid);
            guard.status.managed_port = Some(port);
        }

        // 轮询 `/api/v1/ready` 等待就绪；如子进程提前退出则立即 fail-fast
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        while Instant::now() < deadline {
            if let Some(probe) = self.probe_daemon(&base_url).await {
                let mut guard = self.lock();
                guard.status.connection = ConnectionState::RunningManaged;
                guard.status.base_url = Some(base_url.clone());
                guard.status.web_ui_url = Some(web_ui_url_for(&base_url));
                guard.status.version = probe.version;
                guard.status.last_error = None;
                return guard.status.clone();
            }

            let exited = {
                let mut guard = self.lock();
                if let Some(managed) = guard.managed.as_mut() {
                    match managed.child.try_wait() {
                        Ok(Some(exit)) => {
                            guard.managed = None;
                            Some(format!("退出状态 {exit}"))
                        }
                        Err(err) => {
                            guard.managed = None;
                            Some(format!("读取进程状态失败: {err}"))
                        }
                        Ok(None) => None,
                    }
                } else {
                    Some("进程已被取消".to_owned())
                }
            };

            if let Some(reason) = exited {
                let tail = read_log_tail(&sidecar_log_path, LOG_TAIL_LIMIT)
                    .map(|text| format!("\n最近日志：\n{text}"))
                    .unwrap_or_default();
                let mut guard = self.lock();
                guard.status.connection = ConnectionState::Error;
                guard.status.managed_pid = None;
                guard.status.managed_port = None;
                guard.status.last_error =
                    Some(format!("内置 sidecar 启动失败（{reason}）。{tail}"));
                return guard.status.clone();
            }

            tokio::time::sleep(STARTUP_POLL_INTERVAL).await;
        }

        // 超时后清理未就绪的子进程，避免悬空进程占用端口
        self.stop_managed();
        let tail = read_log_tail(&sidecar_log_path, LOG_TAIL_LIMIT)
            .map(|text| format!("\n最近日志：\n{text}"))
            .unwrap_or_default();
        let mut guard = self.lock();
        guard.status.connection = ConnectionState::Error;
        guard.status.last_error = Some(format!(
            "内置 sidecar 在 {} 秒内未就绪（{base_url}）。{tail}",
            STARTUP_TIMEOUT.as_secs()
        ));
        guard.status.clone()
    }

    /// 探活 daemon：优先校验 `/api/v1/ready` 标准结构，再补充读取 `/api/v1/health` 版本信息。
    async fn probe_daemon(&self, base_url: &str) -> Option<ProbeResult> {
        let ready_url = format!("{}/api/v1/ready", base_url.trim_end_matches('/'));
        let response = self.http.get(&ready_url).send().await.ok()?;
        if !response.status().is_success() {
            return None;
        }
        let body: Value = response.json().await.ok()?;
        let is_ready = body.get("ok").and_then(Value::as_bool) == Some(true)
            && body
                .get("result")
                .and_then(|r| r.get("web"))
                .and_then(Value::as_str)
                == Some("ready");
        if !is_ready {
            return None;
        }

        // 顺带尝试拉取 `/api/v1/health` 获取版本（非阻断）
        let version = self.fetch_health_version(base_url).await;
        Some(ProbeResult { version })
    }

    async fn fetch_health_version(&self, base_url: &str) -> Option<String> {
        let health_url = format!("{}/api/v1/health", base_url.trim_end_matches('/'));
        let response = self.http.get(&health_url).send().await.ok()?;
        if !response.status().is_success() {
            return None;
        }
        let body: Value = response.json().await.ok()?;
        body.get("result")
            .and_then(|result| result.get("version"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ManagerInner> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

struct ProbeResult {
    version: Option<String>,
}

/// 端口冲突处理：优先尝试用户配置端口，冲突时在隔离端口段自动寻找可用端口。
fn pick_available_port(preferred: Option<u16>) -> Result<u16, String> {
    if let Some(port) = preferred
        && is_loopback_port_free(port)
    {
        return Ok(port);
    }
    for port in DEFAULT_MANAGED_PORT_START..=DEFAULT_MANAGED_PORT_END {
        if is_loopback_port_free(port) {
            return Ok(port);
        }
    }
    // 兜底由操作系统分配任意可用临时端口
    let listener = TcpListener::bind((DEFAULT_WEB_HOST, 0))
        .map_err(|err| format!("无法分配可用本地端口: {err}"))?;
    listener
        .local_addr()
        .map(|addr| addr.port())
        .map_err(|err| format!("读取本地分配端口失败: {err}"))
}

fn is_loopback_port_free(port: u16) -> bool {
    port > 0 && TcpListener::bind((DEFAULT_WEB_HOST, port)).is_ok()
}

/// 拉起隔离配置的 `cccc --headless` sidecar 子进程。
fn spawn_sidecar(
    binary: &Path,
    port: u16,
    managed_home: &Path,
    log_path: &Path,
) -> Result<Child, String> {
    fs::create_dir_all(managed_home).map_err(|err| format!("创建隔离数据目录失败: {err}"))?;
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("创建日志目录失败: {err}"))?;
    }

    let (stdout, stderr) = match File::create(log_path) {
        Ok(file) => match file.try_clone() {
            Ok(cloned) => (Stdio::from(file), Stdio::from(cloned)),
            Err(_) => (Stdio::from(file), Stdio::null()),
        },
        Err(_) => (Stdio::null(), Stdio::null()),
    };

    Command::new(binary)
        .arg("--headless")
        .env("CCCC_HOME", managed_home)
        .env("CCCC_WEB_HOST", DEFAULT_WEB_HOST)
        .env("CCCC_WEB_PORT", port.to_string())
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .map_err(|err| format!("启动 sidecar `{}` 失败: {err}", binary.display()))
}

fn terminate_child(child: &mut Child) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    // 优先发送 SIGTERM 让 cccc --headless 优雅清理其拉起的子 daemon，避免直接 SIGKILL 遗留孤儿进程。
    #[cfg(unix)]
    {
        let pid = child.id().to_string();
        let _ = Command::new("/bin/kill")
            .args(["-TERM", &pid])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let deadline = std::time::Instant::now() + Duration::from_millis(2500);
        while std::time::Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// 按优先级发现 `cccc` 可执行文件。
pub fn discover_sidecar_binary(resource_dir: Option<&Path>) -> Option<PathBuf> {
    // 1. 显式环境变量 CCCC_BIN
    if let Some(raw) = env::var_os("CCCC_BIN").filter(|v| !v.is_empty()) {
        let candidate = PathBuf::from(raw);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }

    let triple_names = [
        "cccc",
        "cccc-aarch64-apple-darwin",
        "cccc-x86_64-apple-darwin",
        "cccc-universal-apple-darwin",
    ];

    // 2. 当前 .app bundle 的 MacOS 目录（Tauri externalBin 标准输出位置）
    if let Ok(exe) = env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        for name in triple_names {
            let candidate = exe_dir.join(name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }

    // 3. Tauri Resource 目录下的 binaries/
    if let Some(res_dir) = resource_dir {
        for name in triple_names {
            let candidate = res_dir.join("binaries").join(name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }

    // 4. 用户目录 ~/.local/bin/cccc 与 ~/.cargo/bin/cccc
    if let Some(base) = BaseDirs::new() {
        for rel in [".local/bin/cccc", ".cargo/bin/cccc"] {
            let candidate = base.home_dir().join(rel);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }

    // 5. PATH 环境变量
    if let Some(path_env) = env::var_os("PATH") {
        for dir in env::split_paths(&path_env) {
            if !dir.is_absolute() {
                continue;
            }
            let candidate = dir.join("cccc");
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }

    None
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .map(|meta| meta.is_file() && (meta.permissions().mode() & 0o111 != 0))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PersistedShellConfig;

    #[tokio::test]
    async fn shared_config_prevents_mode_and_preference_saves_from_overwriting_each_other() {
        let dir = env::temp_dir().join(format!(
            "cccc-mac-tauri-config-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let config_path = dir.join("shell-config.json");
        let shared = Arc::new(Mutex::new(ShellConfig {
            persisted: PersistedShellConfig::default(),
            config_path: config_path.clone(),
            client_db_path: dir.join("client.sqlite3"),
            managed_home: dir.join("home"),
            logs_dir: dir.join("logs"),
            sidecar_log_path: dir.join("logs/sidecar.log"),
        }));
        let manager = SidecarManager::new(Arc::clone(&shared), None);

        // 1. Switch mode through SidecarManager -> persists `External`.
        let _ = manager
            .switch_mode(DaemonMode::External, Some("http://127.0.0.1:1".into()))
            .await
            .expect("switch mode");

        // 2. Toggle notification & tray preferences on the shared config -> persists both.
        {
            let mut cfg = shared.lock().unwrap();
            cfg.persisted.notifications_enabled = false;
            cfg.persisted.keep_in_tray_on_close = false;
            cfg.save().expect("save prefs");
        }

        let reloaded: PersistedShellConfig =
            serde_json::from_str(&fs::read_to_string(&config_path).expect("read saved config"))
                .expect("parse config");
        assert_eq!(reloaded.mode, DaemonMode::External);
        assert!(!reloaded.notifications_enabled);
        assert!(!reloaded.keep_in_tray_on_close);

        let _ = fs::remove_dir_all(&dir);
    }
}
