# 4C macOS Desktop Shell (`apps/mac-tauri`)

基于 Tauri 2 的 macOS 原生桌面壳（对齐 Epic #21 Phase 1 / Issue #24），复用仓库现有 React 前端产物（`web/dist`，`src-tauri` 相对路径 `../../../web/dist`），不复制前端代码，且作为独立 Cargo workspace 与主仓库完全隔离。

## 核心能力

- **前端零复制复用**：开发模式热连 Vite（`http://127.0.0.1:5555/ui/`），生产打包直接内嵌 `../../../web/dist` 并在 daemon 就绪后平滑载入同源 Web UI。
- **双模式 Daemon 生命周期管理（`src/sidecar.rs`）**：
  - `auto`（默认）：优先探测并附着外部已运行的 `cccc` daemon（只读解析 `<CCCC_HOME>/daemon/web_runtime.json` 或 `CCCC_WEB_PORT` / `8848`），未检测到时再启动隔离的内置 sidecar；
  - `external`：仅连接外部 daemon（兼容 CLI / PWA / 远端），绝不拉起或停止外部进程；
  - `managed_sidecar`：使用应用独立数据目录（`~/Library/Application Support/ai.dweb.4c.mac/cccc-home`）与隔离端口段（`18848..=18898`，端口冲突自动顺延）托管 `cccc --headless`，绝不触碰真实 `~/.cccc` 的 8848 实例。
- **菜单栏（`src/tray.rs`）+ 全局唤醒快捷键（`src/shortcut.rs`）+ 原生通知（`src/notifications.rs`）**：
  - 菜单栏实时显示 `needs-you` 待处理计数、状态摘要、模式切换、重启内置 sidecar、打开日志目录、检查更新与退出；
  - 默认全局唤醒快捷键 `⌘⇧C`（可通过 `CCCC_TAURI_SHORTCUT` 覆盖）；
  - 订阅 `/api/v1/events/stream`（SSE）并结合兜底轮询，对新增的 `waiting-approval` 与 `waiting-reply` 发送去重系统通知。
- **桥接层（`src/client_bridge.rs`、`src/secure_store.rs`）**：
  - 直接以路径依赖接入共享 `crates/cccc-client-core`（关闭 `mobile` feature，零 UniFFI 开销），统一承载多 Host 配对（`pair_remote_host`）、macOS Keychain Ed25519 私钥存储、401 校时、SQLite 本地缓存、离线幂等动作队列（`submit_remote_action`）与 `mark_remote_read`；
  - 同时保留本机免配对回环 sidecar / 外部 daemon 的直连探测、SSE 唤醒与 WebView 导航体验，并按 `host_id` 自动去重聚合本机与远端 `needs-you` 快照。

## 本地开发与校验

```bash
# 仅检查与编译 Rust 桌面壳（无需修改根 Cargo.toml）
cd apps/mac-tauri/src-tauri
cargo clippy -- -D warnings
cargo build

# 开发热连（先在仓库 web/ 启动 npm run dev，端口 5555）
cargo tauri dev
```

常用调试环境变量：

| 变量 | 说明 |
| --- | --- |
| `CCCC_TAURI_MODE` | `auto` / `external` / `managed_sidecar` |
| `CCCC_DESKTOP_URL` | 自定义外部 daemon 地址（如 `http://127.0.0.1:8848`） |
| `CCCC_TAURI_HOME` | 覆盖内置 sidecar 隔离数据目录 |
| `CCCC_TAURI_PORT` | 指定内置 sidecar 首选端口（冲突时自动顺延） |
| `CCCC_BIN` | 指定 `cccc` 可执行文件路径 |
| `CCCC_TAURI_SHORTCUT` | 覆盖全局唤醒快捷键（默认 `CommandOrControl+Shift+C`） |

## 打包、签名、公证与自动更新

仓库中不包含任何真实签名证书、公证凭据或更新私钥。

1. **构建未签名本地 DMG**：
   ```bash
   cd apps/mac-tauri
   ./scripts/build-dmg.sh
   # 如需将已编译的 cccc 一起打入 bundle：
   SIDECAR_BIN=../../target/release/cccc ./scripts/build-dmg.sh
   ```
2. **签名与公证（CI / 发布机注入环境变量，零硬编码密钥/Team ID）**：
   - `APPLE_SIGNING_IDENTITY`：Developer ID Application 证书名；
   - `APPLE_API_KEY`、`APPLE_API_ISSUER`、`APPLE_API_KEY_PATH`（或 `APPLE_ID` / `APPLE_PASSWORD` / `APPLE_TEAM_ID`）：Tauri 构建期自动公证环境变量；
   - 如需对已签名 DMG 单独执行 `xcrun notarytool` 公证并装订票据，可运行 `./scripts/notarize-dmg.sh <dmg-path>`（通过 `NOTARY_KEYCHAIN_PROFILE` 或 `NOTARY_KEY_PATH` / `NOTARY_KEY_ID` / `NOTARY_ISSUER_ID` 注入凭据）；
   - 权限声明文件位于 `src-tauri/entitlements.plist`，已启用 `hardenedRuntime: true`。
3. **自动更新（`tauri-plugin-updater`）**：
   - 使用 `cargo tauri signer generate` 生成 minisign 密钥对；
   - 将公钥填入 `src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey`（替换 `PLACEHOLDER_REPLACE_WITH_MINISIGN_PUBLIC_KEY`）；
   - 将私钥通过 `TAURI_SIGNING_PRIVATE_KEY` 注入发布环境，并将 `latest.json` 与签名产物上传至 GitHub Release。
