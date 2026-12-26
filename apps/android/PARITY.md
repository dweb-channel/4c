# Android ↔ iOS 伴侣客户端特性对齐清单（Issue #26 / #25 / #23）

本清单记录 `apps/android` 与 `apps/ios` 在 Epic #21 下的功能对齐状态、共享 Rust 核心接入情况及平台合理差异。

## 1. 共享产品红线与协议契约（100% 对齐）

| 维度 | iOS (`apps/ios`) | Android (`apps/android`) | 契约来源 |
| :--- | :--- | :--- | :--- |
| 产品定位 | 纯伴侣端，不跑 daemon / agent | 纯伴侣端，不跑 daemon / agent | Issue #21 / #26 |
| 共享 Rust 核心 | `crates/cccc-client-core` Swift UniFFI 绑定 | `crates/cccc-client-core` Kotlin UniFFI 绑定（`RustClientCoreAdapter` + `KeystoreSecureStoreBridge`），未打包 `.so` 时自动回退 `DefaultClientCoreAdapter`，UI 零重写 | Issue #23 |
| Needs You 分类与排序 | `waiting_approval` > `waiting_reply` > `member_error` > `done_unread` | 与 Phase 0 `NeedsYouKind::priority_rank` 及 Rust `Inbox` 排序完全一致 | `cccc-contracts/needs_you.rs` |
| 设备配对与最小权限 | 纯 Ed25519 签名配对 + 自动读二维码 `base_url`（或手动覆盖）+ `read`/`reply`/`approve` 权限审查 | 完整对齐；`RustClientCoreAdapter.pairHost` 透传 `qrPayload` 与可选 `baseUrl` 覆盖至 `ClientCore.pair` | `cccc-client-core/src/credentials.rs` |
| 单 Host 离线与撤销隔离 | 401 校时/身份核验防误删，单台离线或被吊销不影响其他 Host | 完整对齐；Rust 核心按 Host 隔离状态与队列，普通 403 `scope_denied` 不误标撤销 | Issue #22 / #23 |
| 离线草稿与幂等提交 | SQLite 持久化离线幂等队列 + `markRead` 幂等已读 | 委托 Rust `ClientCore.submit(..., idempotencyKey)` / `markRead(...)`，草稿本地持久保存 | Issue #23 |
| 隐私推送 | APNs wake-only（仅 `{host_id, event_kind}`，不含正文） | FCM wake-only 服务骨架（`WakePushPayloadParser` 严格拒绝正文，注册走 `ClientCore.registerPush`） | `cccc-contracts/companion.rs` |

## 2. 核心界面与交互对齐

| 能力 | iOS | Android | 状态 |
| :--- | :--- | :--- | :--- |
| 跨 Host `Needs You` 首屏 | `Needs you` / `Working` / `Settled` 分组、Host/Group 筛选、搜索、下拉刷新 | Material 3 `SingleChoiceSegmentedButtonRow` + 紧凑筛选条 + `LazyColumn` (`animateItem`) + `PullToRefreshBox` | 已对齐 |
| 一键操作 | 批准/拒绝、选项点选、文字/语音回复、确认归档 | 列表项内联一键审批/拒绝、选项按钮、内联回复（自动存草稿）+ 系统语音转文字 + 触觉反馈 | 已对齐 |
| 按需懒加载群聊详情 | 点开单条目时按需 `syncMessages`（离线回退缓存），不预拉全量历史 | `ModalBottomSheet` 打开时调用 `fetchGroupTranscript` → `ClientCore.syncMessages`（离线回退 `messages`） | 已对齐 |
| QR 扫码与主机管理 | 相机扫码 / 粘贴配对码 + Host 列表管理与撤销 | CameraX + ZXing 原生扫码（无 GMS 硬依赖）+ 粘贴配对码 + `cccc://pair` Deep Link + Host 管理页 | 已对齐 |

## 3. 平台合理差异说明

| 领域 | iOS 原生形态 | Android 原生形态 | 差异原因 |
| :--- | :--- | :--- | :--- |
| 设计语言 | SwiftUI + Apple HIG | Jetpack Compose + Material 3（Android 12+ 动态取色 + 深浅色回退色板） | 遵守各平台原生设计习惯与 `AGENTS.md` |
| 生物识别锁 | `LocalAuthentication`（Face ID / Touch ID） | AndroidX `BiometricPrompt`（强/弱生物识别 + 系统锁屏凭据回退） | Android 覆盖指纹/人脸/设备锁屏统一 API |
| 凭据隔离存储 | iOS Keychain (`SecureStore` 桥接) | Android Keystore（AES-256-GCM 加密，`KeystoreSecureStoreBridge` 实现 `SecureStore`）+ 禁止云备份 | 各平台硬件隔离安全存储最佳实践 |
| 桌面状态组件 | WidgetKit / Live Activity | Jetpack Glance Material 3 AppWidget（跨 Host 等待总数、分类计数与最高优摘要） | Android 原生桌面小组件标准架构 |
| 推送通道 | APNs wake-only | FCM wake-only 服务骨架（`google-services.json` 按安全红线不入库，留清接入点） | Android 推送标准通道与部署密钥隔离 |
| QR 扫码 | `AVFoundation` | CameraX + ZXing Core | 兼容无 Google Play 服务的 Android 设备 |

## 4. `#23 crates/cccc-client-core` UniFFI 接入与 JNI 构建说明

`apps/android` 已通过 Gradle `sourceSets` 直接编译主仓库生成的单源 UniFFI Kotlin 绑定（`crates/cccc-client-core/bindings/kotlin/ai/cccc/clientcore/cccc_client_core.kt`）并接入 `net.java.dev.jna:jna@aar`。

1. **构建原生 JNI 动态库（`arm64-v8a` / `x86_64`）**：
   ```bash
   cargo install cargo-ndk
   rustup target add aarch64-linux-android x86_64-linux-android
   ./apps/android/scripts/build-rust-jni.sh
   ```
   产物自动输出至 `apps/android/app/src/main/jniLibs/{arm64-v8a,x86_64}/libcccc_client_core.so`（已加入 `.gitignore`）。
2. **运行时自动切换与优雅回退**：
   - `CompanionAdapterFactory.create(...)` 启动时优先加载 `libcccc_client_core.so` 并通过 `KeystoreSecureStoreBridge` 打开 `ClientCore.open(...)`（使用 `RustClientCoreAdapter`）；
   - 在未打包 `.so` 的纯 Kotlin 开发或单测环境中，安全捕获 `UnsatisfiedLinkError` 并自动回退至 `DefaultClientCoreAdapter`，绝不崩溃。
3. **编译与单测验证**：
   ```bash
   JAVA_HOME=/opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home \
   ANDROID_HOME=$HOME/Library/Android/sdk \
   ./apps/android/gradlew -p apps/android testDebugUnitTest assembleDebug --no-daemon
   ```
