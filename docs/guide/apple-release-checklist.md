# Apple 双端发布清单（Mac 桌面端 & iOS TestFlight）

本清单覆盖 **4C macOS 桌面端（`.dmg` + 自动更新）** 与 **4C iOS 伴侣端（TestFlight / App Store）** 的正式签名发布步骤。

> **安全红线**：任何 Apple Team ID、`.p12` 证书、App 专用密码、APNs `.p8` 私钥、Tauri updater 私钥都**严禁写入代码仓库、文档或聊天记录**，仅保存在本机隔离目录 / 钥匙串或 GitHub Repository Secrets。

---

## 一、Mac 桌面端（`4C.app` / `.dmg`）

### 方式 1：GitHub Actions 一键发布（推荐）

1. **在 GitHub 仓库 → `Settings → Secrets and variables → Actions` 配置以下 Secrets**：
   - `APPLE_CERTIFICATE_BASE64`：`Developer ID Application` 导出的 `.p12` 文件 Base64 编码
   - `APPLE_CERTIFICATE_PASSWORD`：`.p12` 导出密码
   - `APPLE_SIGNING_IDENTITY`：证书全称（如 `Developer ID Application: Your Name (TEAMID)`）
   - 公证凭据（二选一）：
     - App Store Connect API Key：`APPLE_API_KEY`、`APPLE_API_ISSUER`、`APPLE_API_KEY_PATH`
     - 或 Apple ID：`APPLE_ID`、`APPLE_PASSWORD`（App 专用密码）、`APPLE_TEAM_ID`
   - 自动更新签名（可选，如开启自动更新）：
     - 本机运行 `cargo +1.94.0 tauri signer generate -w ~/.tauri/4c.key` 生成密钥对
     - 公钥填入 `TAURI_UPDATER_PUBKEY`（或直接替换 `apps/mac-tauri/src-tauri/tauri.conf.json` 中的占位符）
     - 私钥填入 `TAURI_SIGNING_PRIVATE_KEY`（及可选 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`）
2. **触发构建与发布**：
   - 推送版本 tag（如 `git tag v0.4.88 && git push fork v0.4.88`），或在 GitHub Actions 手动运行 **`Release Apple Apps (Mac & iOS)`** 工作流。
   - 未配证书 Secrets 时，工作流仍会产出可下载的未签名测试 `.dmg` 到 Workflow Artifacts。

### 方式 2：本机一键打出签名公证 `.dmg`

```bash
# 1. 构建 release 版 cccc sidecar
cargo build --release --locked --features standalone -p cccc --bin cccc

# 2. 在本机注入证书与公证环境变量后打包（示例环境变量，请替换为您本机实际值）
export APPLE_SIGNING_IDENTITY="Developer ID Application: Your Name (TEAMID)"
export APPLE_ID="your-apple-id@example.com"
export APPLE_PASSWORD="your-app-specific-password"
export APPLE_TEAM_ID="YOURTEAMID"
export SIDECAR_BIN="$PWD/target/release/cccc"

./apps/mac-tauri/scripts/build-dmg.sh
```

如需对已有 `.dmg` 单独执行公证与装订票据：

```bash
./apps/mac-tauri/scripts/notarize-dmg.sh apps/mac-tauri/src-tauri/target/release/bundle/dmg/4C_*.dmg
```

---

## 二、iOS 伴侣端（TestFlight）

### 1. Apple Developer 后台一次性准备（3 分钟）

1. 注册 1 个 **App Group**（例如 `group.com.yourorg.cccc.companion`）；
2. 注册 3 个 **App ID** 并统一勾选 **App Groups** + **Keychain Sharing**，其中主 App 额外勾选 **Push Notifications**：
   - 主 App：`<YOUR_PREFIX>`（例如 `com.yourorg.cccc.companion`）
   - 通知服务扩展：`<YOUR_PREFIX>.notification-service`
   - 桌面小组件/灵动岛：`<YOUR_PREFIX>.widgets`
3. 在 App Store Connect 新建对应主 App Bundle ID 的 App 记录；
4. 如需锁屏实时推送，在 Apple Developer → **Keys** 新建 1 把启用 **Apple Push Notifications service (APNs)** 的 `.p8` 密钥，妥善下载到本机隔离目录（权限 `0600`）。

### 2. 本机创建私有签名配置（已被 `.gitignore` 排除）

```bash
cat > apps/ios/Config/Signing.local.xcconfig <<'EOF'
DEVELOPMENT_TEAM = YOUR10CHARID
CCCC_BUNDLE_ID_PREFIX = com.yourorg.cccc.companion
CCCC_APP_GROUP_ID = group.com.yourorg.cccc.companion
CCCC_KEYCHAIN_GROUP_SUFFIX = com.yourorg.cccc.companion.shared
CCCC_APS_ENVIRONMENT = production
EOF
```

### 3. 一键构建并上传 TestFlight

```bash
./apps/ios/scripts/archive-testflight.sh
```

脚本会自动重编最新 release 双架构 `CcccClientCoreFFI.xcframework`、跑完 `swift test` 并生成 `apps/ios/build/CCCCCompanion.xcarchive`。随后执行：

```bash
open apps/ios/build/CCCCCompanion.xcarchive
```

在 Xcode Organizer 中点击 **Distribute App → TestFlight & App Store** 即可上传内测。

---

## 三、主机端开启真实 APNs 锁屏推送（可选）

在您的主力电脑本机创建 `~/.cccc/apns_config.yaml`（权限 `0600`，严禁入库）：

```yaml
key_id: "YOUR_APNS_KEY_ID"
team_id: "YOUR_TEAM_ID"
bundle_id: "com.yourorg.cccc.companion"
private_key_path: "/Users/yourname/.cccc/AuthKey_YOURKEYID.p8"
sandbox: false # TestFlight / App Store 用 false；Xcode Debug 真机直装用 true
```

保存后在 4C 网页端调用 `GET /api/v1/push/status` 确认 `apns_configured: true` 即生效。
