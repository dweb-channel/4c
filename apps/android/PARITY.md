# Android ↔ iOS 伴侣客户端特性对齐清单（Issue #26 / #25）

本清单记录 `apps/android` 与 `apps/ios` 在 Epic #21 下的功能对齐状态、共享协议边界及平台合理差异。

## 1. 共享产品红线与协议契约（100% 对齐）

| 维度 | iOS (`apps/ios`) | Android (`apps/android`) | 契约来源 |
| :--- | :--- | :--- | :--- |
| 产品定位 | 纯伴侣端，不跑 daemon / agent | 纯伴侣端，不跑 daemon / agent | Issue #21 / #26 |
| 核心隔离边界 | `ClientCoreAdapter` 协议接口 | `ClientCoreAdapter` 接口（`DefaultClientCoreAdapter` 实现，后续 `#23` UniFFI Kotlin 绑定直接替换，UI 零重写） | Issue #23 |
| Needs You 分类与排序 | `waiting_approval` > `waiting_reply` > `member_error` > `done_unread` | 与 Phase 0 `NeedsYouKind::priority_rank` 完全一致 | `cccc-contracts/needs_you.rs` |
| 设备配对与最小权限 | `cccc://pair` / JSON QR 解析 + Ed25519 密钥交换 + `read`/`reply`/`approve` 权限审查 | 完整对齐；`PairingPayloadParser` + 规范签名原文 `cccc-pair-v1:...` / `cccc-req-v1\n...` | `cccc-contracts/companion.rs` |
| 单 Host 离线与撤销隔离 | 单台离线或被吊销不影响其他 Host 聚合与操作 | 完整对齐；401/403 立即撤销本地 token 并标记 `REVOKED`，其余 Host 正常同步与冲刷队列 | Issue #22 / #26 |
| 离线草稿与幂等提交 | 本地 `idempotencyKey` 队列 + 草稿保留 + 恢复自动重放 | `OfflineActionQueue` + `Idempotency-Key` 请求头与 JSON 字段去重 | Issue #22 / #26 |
| 隐私推送 | APNs wake-only（仅 `{host_id, event_kind}`，不含正文） | FCM wake-only 骨架（`WakePushPayloadParser` 严格拒绝任何正文/未知字段，唤醒后直连 Host 拉取摘要） | `cccc-contracts/companion.rs` |

## 2. 核心界面与交互对齐

| 能力 | iOS | Android | 状态 |
| :--- | :--- | :--- | :--- |
| 跨 Host `Needs You` 首屏 | `Needs you` / `Working` / `Settled` 分组、Host/Group 筛选、搜索、下拉刷新 | Material 3 `SingleChoiceSegmentedButtonRow` + 紧凑筛选条 + `LazyColumn` (`animateItem`) + `PullToRefreshBox` | 已对齐 |
| 一键操作 | 批准/拒绝、选项点选、文字/语音回复、确认归档 | 列表项内联一键审批/拒绝、选项按钮、内联回复（自动存草稿）+ 系统语音转文字 + 触觉反馈 | 已对齐 |
| 按需懒加载群聊详情 | 点开单条目时按需拉取最近消息，不预拉全量历史 | `ModalBottomSheet` 打开时调用 `fetchGroupTranscript`，底部保留快速审批/回复 | 已对齐 |
| QR 扫码与主机管理 | 相机扫码 / 粘贴配对码 + Host 列表管理与撤销 | CameraX + ZXing 原生扫码（无 GMS 硬依赖）+ 粘贴配对码 + `cccc://pair` Deep Link + Host 管理页 | 已对齐 |

## 3. 平台合理差异说明

| 领域 | iOS 原生形态 | Android 原生形态 | 差异原因 |
| :--- | :--- | :--- | :--- |
| 设计语言 | SwiftUI + Apple HIG | Jetpack Compose + Material 3（Android 12+ 动态取色 + 深浅色回退色板） | 遵守各平台原生设计习惯与 `AGENTS.md` |
| 生物识别锁 | `LocalAuthentication`（Face ID / Touch ID） | AndroidX `BiometricPrompt`（强/弱生物识别 + 系统锁屏凭据回退） | Android 覆盖指纹/人脸/设备锁屏统一 API |
| 凭据隔离存储 | iOS Keychain | Android Keystore（AES-256-GCM 加密）+ `data_extraction_rules` 禁止云备份 | 各平台硬件隔离安全存储最佳实践 |
| 桌面状态组件 | WidgetKit / Live Activity | Jetpack Glance Material 3 AppWidget（跨 Host 等待总数、分类计数与最高优摘要） | Android 原生桌面小组件标准架构 |
| 推送通道 | APNs wake-only | FCM wake-only 服务骨架（`google-services.json` 按安全红线不入库，留清接入点） | Android 推送标准通道与部署密钥隔离 |
| QR 扫码 | `AVFoundation` | CameraX + ZXing Core | 兼容无 Google Play 服务的 Android 设备 |

## 4. 接入 `#23 crates/cccc-client-core`（UniFFI）步骤

1. 在 `apps/android/app/src/main/jniLibs/` 放入 `#23` 交叉编译产物 `libcccc_client_core.so` 与 UniFFI 生成的 Kotlin 绑定；
2. 新增 `UniFfiClientCoreAdapter : ClientCoreAdapter` 包装 UniFFI client 实例；
3. 在 `CcccCompanionApplication.onCreate()` 中将 `DefaultClientCoreAdapter` 替换为 `UniFfiClientCoreAdapter`；
4. 所有 Compose 页面、ViewModel、Glance 小组件与生物识别层均**零改动**。
