package io.cccc.companion.core.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import java.util.UUID

/**
 * 伴侣端可执行的离线幂等操作类型。
 */
@Serializable
enum class OfflineActionKind(val wireName: String) {
    @SerialName("approve")
    APPROVE("approve"),

    @SerialName("reject")
    REJECT("reject"),

    @SerialName("select_option")
    SELECT_OPTION("select_option"),

    @SerialName("reply")
    REPLY("reply"),

    @SerialName("acknowledge")
    ACKNOWLEDGE("acknowledge")
}

@Serializable
enum class OfflineActionStatus {
    QUEUED,
    FLUSHING,
    CONFIRMED,
    FAILED
}

/**
 * 带 `idempotencyKey` 的离线幂等操作项。
 * 无论离线重发还是网络抖动重试，Host 侧按 `idempotency_key` 严格去重。
 */
@Serializable
data class OfflineAction(
    @SerialName("idempotency_key") val idempotencyKey: String = "act_${UUID.randomUUID()}",
    @SerialName("host_id") val hostId: String,
    @SerialName("group_id") val groupId: String,
    @SerialName("actor_id") val actorId: String,
    @SerialName("item_key") val itemKey: String,
    val kind: OfflineActionKind,
    val text: String? = null,
    @SerialName("option_id") val optionId: String? = null,
    @SerialName("resolution_event_id") val resolutionEventId: String? = null,
    @SerialName("action_payload") val actionPayload: JsonObject = JsonObject(emptyMap()),
    @SerialName("created_at") val createdAt: String,
    val status: OfflineActionStatus = OfflineActionStatus.QUEUED,
    val retryCount: Int = 0,
    val lastError: String? = null
)

/**
 * 服务端返回的幂等回执（对齐 `cccc_contracts::companion::IdempotentActionReceipt`）。
 */
@Serializable
data class IdempotentActionReceipt(
    @SerialName("idempotency_key") val idempotencyKey: String,
    val action: String,
    val replayed: Boolean = false,
    val receipt: JsonObject = JsonObject(emptyMap()),
    @SerialName("recorded_at") val recordedAt: String,
    // Local transport status, not part of the host's receipt format.
    @kotlinx.serialization.Transient val queued: Boolean = false
)

/**
 * 离线队列冲刷结果。
 */
data class FlushReport(
    val confirmed: Int = 0,
    val remaining: Int = 0,
    val blockedByRevokedHost: Int = 0
)

/**
 * 跨 Host 伴侣端聚合快照，是 UI 层的唯一事实源。
 */
data class CompanionSnapshot(
    val hosts: List<HostRecord> = emptyList(),
    val items: List<NeedsYouItem> = emptyList(),
    val groups: List<GroupSummary> = emptyList(),
    val offlineQueue: List<OfflineAction> = emptyList(),
    val drafts: Map<String, String> = emptyMap(),
    val isRefreshing: Boolean = false,
    val isOfflineSimulated: Boolean = false,
    val isDemoMode: Boolean = true,
    val lastUpdatedAt: String? = null
) {
    val pendingNeedsYouCount: Int
        get() = items.count { it.bucket == NeedsYouBucket.NEEDS_YOU }

    val activeWorkingCount: Int
        get() = groups.count { it.runningCount > 0 }

    val settledCount: Int
        get() = items.count { it.bucket == NeedsYouBucket.SETTLED }
}
