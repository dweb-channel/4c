package io.cccc.companion.core.adapter

import io.cccc.companion.core.model.ActionOption
import io.cccc.companion.core.model.DeviceScope
import io.cccc.companion.core.model.GroupSummary
import io.cccc.companion.core.model.GroupTranscriptMessage
import io.cccc.companion.core.model.HostConnectionState
import io.cccc.companion.core.model.HostRecord
import io.cccc.companion.core.model.NeedsYouBucket
import io.cccc.companion.core.model.NeedsYouItem
import io.cccc.companion.core.model.NeedsYouKind
import java.time.Instant
import java.time.temporal.ChronoUnit

/**
 * 预览演示数据源：当用户尚未配对真实主机时，提供跨多 Host 的真实感状态，
 * 让首页收件箱、一键审批/选项/回复、懒加载群聊与单 Host 离线/撤销隔离都能开箱验证。
 */
object DemoDataSource {
    const val HOST_MAC_STUDIO = "host_mac_studio"
    const val HOST_DEV_BOX = "host_dev_box"
    const val HOST_EDGE_BUILDER = "host_edge_builder"

    fun initialHosts(now: Instant = Instant.now()): List<HostRecord> = listOf(
        HostRecord(
            hostId = HOST_MAC_STUDIO,
            label = "Mac Studio · 工作室",
            baseUrl = "http://mac-studio.local:8848",
            deviceId = "dev_android_studio_01",
            scopes = listOf(DeviceScope.READ, DeviceScope.REPLY, DeviceScope.APPROVE),
            state = HostConnectionState.ONLINE,
            lastSyncedAt = now.toString(),
            isDemo = true
        ),
        HostRecord(
            hostId = HOST_DEV_BOX,
            label = "Linux DevBox · 杭州",
            baseUrl = "https://devbox-hz.ts.net:8848",
            deviceId = "dev_android_devbox_02",
            scopes = listOf(DeviceScope.READ, DeviceScope.REPLY, DeviceScope.APPROVE),
            state = HostConnectionState.ONLINE,
            lastSyncedAt = now.minus(1, ChronoUnit.MINUTES).toString(),
            isDemo = true
        ),
        HostRecord(
            hostId = HOST_EDGE_BUILDER,
            label = "CI Builder · 备用机",
            baseUrl = "http://192.168.1.42:8848",
            deviceId = "dev_android_builder_03",
            scopes = listOf(DeviceScope.READ, DeviceScope.REPLY),
            state = HostConnectionState.OFFLINE,
            lastSyncedAt = now.minus(18, ChronoUnit.MINUTES).toString(),
            lastError = "局域网未连接，待恢复后自动同步",
            isDemo = true
        )
    )

    fun initialItems(now: Instant = Instant.now()): List<NeedsYouItem> = listOf(
        NeedsYouItem(
            hostId = HOST_MAC_STUDIO,
            hostName = "Mac Studio · 工作室",
            groupId = "g_release_048",
            groupTitle = "cccc-release",
            actorId = "claude-1",
            kind = NeedsYouKind.WAITING_APPROVAL,
            since = now.minus(4, ChronoUnit.MINUTES).toString(),
            summary = "请求批准执行 v0.4.87 预发布 Tag 校验与产物签名",
            resolutionEventId = "evt_appr_01",
            bucket = NeedsYouBucket.NEEDS_YOU
        ),
        NeedsYouItem(
            hostId = HOST_MAC_STUDIO,
            hostName = "Mac Studio · 工作室",
            groupId = "g_mobile_companion",
            groupTitle = "mobile-companion",
            actorId = "design",
            kind = NeedsYouKind.WAITING_REPLY,
            since = now.minus(9, ChronoUnit.MINUTES).toString(),
            summary = "确认手机端推送通知策略：默认仅静音唤醒还是高优审批响铃？",
            resolutionEventId = "evt_reply_02",
            options = listOf(
                ActionOption(
                    id = "A",
                    label = "仅待审批响铃，其余静音唤醒",
                    consequence = "减少打扰，关键审批不漏",
                    recommended = true
                ),
                ActionOption(
                    id = "B",
                    label = "全部静音，仅桌面小组件角标提示",
                    consequence = "专注模式下零打扰"
                ),
                ActionOption(
                    id = "C",
                    label = "待审批与成员异常均提醒",
                    consequence = "及时发现构建与运行时故障"
                )
            ),
            bucket = NeedsYouBucket.NEEDS_YOU
        ),
        NeedsYouItem(
            hostId = HOST_DEV_BOX,
            hostName = "Linux DevBox · 杭州",
            groupId = "g_contracts_api",
            groupTitle = "needs-you-api",
            actorId = "antigravity-1",
            kind = NeedsYouKind.WAITING_REPLY,
            since = now.minus(14, ChronoUnit.MINUTES).toString(),
            summary = "QR 配对会话有效期建议设为 5 分钟还是 10 分钟？请给一句结论。",
            resolutionEventId = "evt_reply_03",
            bucket = NeedsYouBucket.NEEDS_YOU
        ),
        NeedsYouItem(
            hostId = HOST_DEV_BOX,
            hostName = "Linux DevBox · 杭州",
            groupId = "g_rust_core",
            groupTitle = "rust-protocol",
            actorId = "dev",
            kind = NeedsYouKind.MEMBER_ERROR,
            since = now.minus(22, ChronoUnit.MINUTES).toString(),
            summary = "cargo test 阶段本地端口 18848 被旧测试进程占用，需确认是否清理",
            resolutionEventId = "evt_err_04",
            bucket = NeedsYouBucket.NEEDS_YOU
        ),
        NeedsYouItem(
            hostId = HOST_MAC_STUDIO,
            hostName = "Mac Studio · 工作室",
            groupId = "g_desktop_tauri",
            groupTitle = "mac-tauri",
            actorId = "tauri",
            kind = NeedsYouKind.DONE_UNREAD,
            since = now.minus(35, ChronoUnit.MINUTES).toString(),
            summary = "菜单栏托盘图标与 sidecar 健康探测已完成，dmg 打包验证通过",
            resolutionEventId = "evt_done_05",
            bucket = NeedsYouBucket.NEEDS_YOU
        ),
        NeedsYouItem(
            hostId = HOST_DEV_BOX,
            hostName = "Linux DevBox · 杭州",
            groupId = "g_contracts_api",
            groupTitle = "needs-you-api",
            actorId = "claude-1",
            kind = NeedsYouKind.DONE_UNREAD,
            since = now.minus(2, ChronoUnit.HOURS).toString(),
            summary = "已批准：Phase 0 契约字段按 snake_case 输出且 wake-only 禁止附带正文",
            resolutionEventId = "evt_settled_06",
            bucket = NeedsYouBucket.SETTLED
        )
    )

    fun initialGroups(): List<GroupSummary> = listOf(
        GroupSummary(
            hostId = HOST_MAC_STUDIO,
            groupId = "g_release_048",
            title = "cccc-release",
            unreadCount = 2,
            runningCount = 2,
            needsYouCount = 1,
            activeActors = listOf("claude-1", "testagy"),
            statusNote = "正在核对发布清单与二进制校验和"
        ),
        GroupSummary(
            hostId = HOST_MAC_STUDIO,
            groupId = "g_mobile_companion",
            title = "mobile-companion",
            unreadCount = 3,
            runningCount = 3,
            needsYouCount = 1,
            activeActors = listOf("ios", "android", "design"),
            statusNote = "iOS / Android 伴侣端界面与协议联调"
        ),
        GroupSummary(
            hostId = HOST_DEV_BOX,
            groupId = "g_contracts_api",
            title = "needs-you-api",
            unreadCount = 1,
            runningCount = 1,
            needsYouCount = 1,
            activeActors = listOf("antigravity-1"),
            statusNote = "实现跨组聚合与 Ed25519 设备配对接口"
        ),
        GroupSummary(
            hostId = HOST_DEV_BOX,
            groupId = "g_rust_core",
            title = "rust-protocol",
            unreadCount = 1,
            runningCount = 1,
            needsYouCount = 1,
            activeActors = listOf("dev"),
            statusNote = "等待端口清理后重跑协议层回归测试"
        ),
        GroupSummary(
            hostId = HOST_MAC_STUDIO,
            groupId = "g_desktop_tauri",
            title = "mac-tauri",
            unreadCount = 1,
            runningCount = 0,
            needsYouCount = 1,
            activeActors = listOf("tauri"),
            statusNote = "打包通过，等待审阅"
        )
    )

    fun demoTranscript(groupId: String, now: Instant = Instant.now()): List<GroupTranscriptMessage> {
        return when (groupId) {
            "g_release_048" -> listOf(
                GroupTranscriptMessage(
                    id = "m1",
                    sender = "testagy",
                    role = "peer",
                    content = "全量冒烟测试通过，未发现回退，预发布产物哈希已生成。",
                    timestamp = now.minus(12, ChronoUnit.MINUTES).toString()
                ),
                GroupTranscriptMessage(
                    id = "m2",
                    sender = "claude-1",
                    role = "foreman",
                    content = "准备给 v0.4.87 打预发布签名，待您确认后继续。",
                    timestamp = now.minus(4, ChronoUnit.MINUTES).toString()
                )
            )

            "g_mobile_companion" -> listOf(
                GroupTranscriptMessage(
                    id = "m3",
                    sender = "ios",
                    role = "peer",
                    content = "APNs wake-only 已验证：推送仅带 host_id 与 event_kind，唤醒后按需拉取摘要。",
                    timestamp = now.minus(16, ChronoUnit.MINUTES).toString()
                ),
                GroupTranscriptMessage(
                    id = "m4",
                    sender = "design",
                    role = "peer",
                    content = "确认手机端推送通知策略：默认仅静音唤醒还是高优审批响铃？",
                    timestamp = now.minus(9, ChronoUnit.MINUTES).toString()
                )
            )

            "g_contracts_api" -> listOf(
                GroupTranscriptMessage(
                    id = "m5",
                    sender = "antigravity-1",
                    role = "peer",
                    content = "设备配对支持一次性 code + Ed25519 签名校验。二维码有效期 5 分钟还是 10 分钟更顺手？",
                    timestamp = now.minus(14, ChronoUnit.MINUTES).toString()
                )
            )

            "g_rust_core" -> listOf(
                GroupTranscriptMessage(
                    id = "m6",
                    sender = "dev",
                    role = "peer",
                    content = "集成测试绑定 127.0.0.1:18848 失败（Address already in use），是否允许清理残留测试进程？",
                    timestamp = now.minus(22, ChronoUnit.MINUTES).toString()
                )
            )

            else -> listOf(
                GroupTranscriptMessage(
                    id = "m7",
                    sender = "tauri",
                    role = "peer",
                    content = "桌面端 sidecar 生命周期与托盘角标已对齐 needs-you 计数。",
                    timestamp = now.minus(35, ChronoUnit.MINUTES).toString()
                )
            )
        }
    }
}
