package io.cccc.companion.core.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject

/**
 * 与 Phase 0 (Issue #22) `cccc_contracts::needs_you::NeedsYouKind` 严格对齐的紧急度分类。
 * 优先级排序（数值越小越靠前）：waiting_approval < waiting_reply < member_error < done_unread。
 */
@Serializable
enum class NeedsYouKind(val priorityRank: Int) {
    @SerialName("waiting_approval")
    WAITING_APPROVAL(0),

    @SerialName("waiting_reply")
    WAITING_REPLY(1),

    @SerialName("member_error")
    MEMBER_ERROR(2),

    @SerialName("done_unread")
    DONE_UNREAD(3);

    val label: String
        get() = when (this) {
            WAITING_APPROVAL -> "待审批"
            WAITING_REPLY -> "待回复"
            MEMBER_ERROR -> "成员异常"
            DONE_UNREAD -> "已完成"
        }
}

/**
 * 首页三分段状态分组，与 iOS 伴侣端保持一致：
 * - NEEDS_YOU：需要用户立即决策或介入
 * - WORKING：团队正在推进中的活跃群组/任务
 * - SETTLED：已处理或已确认归档
 */
enum class NeedsYouBucket(val label: String) {
    NEEDS_YOU("待处理"),
    WORKING("进行中"),
    SETTLED("已处理")
}

/**
 * 选项型待回复的结构化选项。
 */
@Serializable
data class ActionOption(
    val id: String,
    val label: String,
    val consequence: String? = null,
    val recommended: Boolean = false
)

/**
 * 跨组轻量注意力条目（对齐 `NeedsYouItem`）。
 * 仅携带单行摘要与结构化操作负载，绝不携带完整聊天逐字稿。
 */
@Serializable
data class NeedsYouItem(
    @SerialName("host_id") val hostId: String,
    @SerialName("group_id") val groupId: String,
    @SerialName("actor_id") val actorId: String,
    val kind: NeedsYouKind,
    val since: String,
    val summary: String,
    @SerialName("action_payload") val actionPayload: JsonObject = JsonObject(emptyMap()),
    @SerialName("resolution_event_id") val resolutionEventId: String? = null,
    // 客户端聚合附加字段（从 GroupSummary / HostRecord 补全）
    val hostName: String = "",
    val groupTitle: String = "",
    val options: List<ActionOption> = emptyList(),
    val bucket: NeedsYouBucket = NeedsYouBucket.NEEDS_YOU,
    val pendingOfflineActionId: String? = null
) {
    /** 跨 Host 全局唯一键，用于列表 Diff、草稿绑定与去重。 */
    val stableKey: String
        get() = "$hostId::$groupId::$actorId::${resolutionEventId ?: since}::${kind.name}"
}

/**
 * 单群组轻量计数摘要（对齐 `GroupNeedsYouCounts`）。
 */
@Serializable
data class GroupSummary(
    @SerialName("host_id") val hostId: String = "",
    @SerialName("group_id") val groupId: String,
    val title: String,
    @SerialName("unread_count") val unreadCount: Int = 0,
    @SerialName("running_count") val runningCount: Int = 0,
    @SerialName("needs_you_count") val needsYouCount: Int = 0,
    val activeActors: List<String> = emptyList(),
    val statusNote: String = ""
)

/**
 * 单 Host 的 `GET /api/v1/needs-you` 聚合响应（对齐 `NeedsYouSummary`）。
 */
@Serializable
data class NeedsYouSummary(
    @SerialName("host_id") val hostId: String,
    @SerialName("generated_at") val generatedAt: String,
    @SerialName("total_count") val totalCount: Int,
    val items: List<NeedsYouItem>,
    val groups: List<GroupSummary>
)

/**
 * 按需懒加载的群聊消息详情条目（仅在用户点开某条 NeedsYouItem 详情时按需拉取）。
 */
@Serializable
data class GroupTranscriptMessage(
    val id: String,
    val sender: String,
    val role: String,
    val content: String,
    val timestamp: String,
    val isUser: Boolean = false,
    val metadata: Map<String, JsonElement> = emptyMap()
)
