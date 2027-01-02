package io.cccc.companion.core.adapter

import io.cccc.companion.core.model.FlushReport
import io.cccc.companion.core.model.HostConnectionState
import io.cccc.companion.core.model.IdempotentActionReceipt
import io.cccc.companion.core.model.OfflineAction
import io.cccc.companion.core.model.OfflineActionStatus
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

/**
 * 离线幂等队列与草稿的持久化抽象（便于 Android SharedPreferences 与 JVM 单元测试解耦）。
 */
interface QueuePersistence {
    fun loadActions(): List<OfflineAction>
    fun saveActions(actions: List<OfflineAction>)
    fun loadDrafts(): Map<String, String>
    fun saveDrafts(drafts: Map<String, String>)
}

class InMemoryQueuePersistence : QueuePersistence {
    private var actions: List<OfflineAction> = emptyList()
    private var drafts: Map<String, String> = emptyMap()

    override fun loadActions(): List<OfflineAction> = actions
    override fun saveActions(actions: List<OfflineAction>) {
        this.actions = actions
    }

    override fun loadDrafts(): Map<String, String> = drafts
    override fun saveDrafts(drafts: Map<String, String>) {
        this.drafts = drafts
    }
}

/**
 * 基于 `idempotencyKey` 的本地离线幂等操作队列。
 *
 * 核心不变量：
 * 1. 同一 `idempotencyKey` 多次入队只保留一条记录；
 * 2. 同一 `itemKey + kind` 在尚未送达前去重，防止双击导致重复提交；
 * 3. 单 Host 离线或撤销仅阻塞该 Host 队列项，绝不影响其他 Host 冲刷。
 */
class OfflineActionQueue(
    private val persistence: QueuePersistence = InMemoryQueuePersistence()
) {
    private val mutex = Mutex()
    private val actions = persistence.loadActions().toMutableList()
    private val drafts = persistence.loadDrafts().toMutableMap()

    fun snapshotActions(): List<OfflineAction> = actions.toList()

    @Synchronized
    fun snapshotDrafts(): Map<String, String> = drafts.toMap()

    suspend fun enqueue(action: OfflineAction): OfflineAction = mutex.withLock {
        val existingByKey = actions.firstOrNull { it.idempotencyKey == action.idempotencyKey }
        if (existingByKey != null) {
            return existingByKey
        }
        val existingPendingSameTarget = actions.firstOrNull {
            it.itemKey == action.itemKey &&
                it.kind == action.kind &&
                it.status != OfflineActionStatus.CONFIRMED
        }
        if (existingPendingSameTarget != null) {
            return existingPendingSameTarget
        }

        val queued = action.copy(status = OfflineActionStatus.QUEUED)
        actions.add(queued)
        persistence.saveActions(actions.toList())
        queued
    }

    suspend fun removeByIdempotencyKey(idempotencyKey: String) = mutex.withLock {
        if (actions.removeAll { it.idempotencyKey == idempotencyKey }) {
            persistence.saveActions(actions.toList())
        }
    }

    suspend fun purgeHost(hostId: String) = mutex.withLock {
        if (actions.removeAll { it.hostId == hostId }) {
            persistence.saveActions(actions.toList())
        }
    }

    /**
     * 按先进先出顺序尝试冲刷队列。
     * `hostStateProvider` 返回目标 Host 状态，确保离线或撤销的 Host 不阻塞其他 Host。
     */
    suspend fun flush(
        hostStateProvider: (hostId: String) -> HostConnectionState?,
        executor: suspend (OfflineAction) -> Result<IdempotentActionReceipt>
    ): FlushReport = mutex.withLock {
        var confirmed = 0
        var blockedByRevoked = 0
        val remaining = mutableListOf<OfflineAction>()

        for (action in actions) {
            val hostState = hostStateProvider(action.hostId)
            when (hostState) {
                HostConnectionState.REVOKED, null -> {
                    blockedByRevoked++
                    remaining.add(
                        action.copy(
                            status = OfflineActionStatus.FAILED,
                            lastError = "主机已撤销配对，请重新扫码配对"
                        )
                    )
                }

                HostConnectionState.OFFLINE -> {
                    remaining.add(action.copy(status = OfflineActionStatus.QUEUED))
                }

                HostConnectionState.ONLINE, HostConnectionState.SYNCING -> {
                    val result = executor(action.copy(status = OfflineActionStatus.FLUSHING))
                    if (result.isSuccess) {
                        confirmed++
                    } else {
                        remaining.add(
                            action.copy(
                                status = OfflineActionStatus.QUEUED,
                                retryCount = action.retryCount + 1,
                                lastError = result.exceptionOrNull()?.message ?: "提交失败，等待重试"
                            )
                        )
                    }
                }
            }
        }

        actions.clear()
        actions.addAll(remaining)
        persistence.saveActions(actions.toList())

        FlushReport(
            confirmed = confirmed,
            remaining = remaining.size,
            blockedByRevokedHost = blockedByRevoked
        )
    }

    @Synchronized
    fun saveDraft(itemKey: String, text: String) {
        if (text.isBlank()) {
            drafts.remove(itemKey)
        } else {
            drafts[itemKey] = text
        }
        persistence.saveDrafts(drafts.toMap())
    }

    @Synchronized
    fun clearDraft(itemKey: String, sentText: String? = null) {
        if (sentText != null && drafts[itemKey]?.trim() != sentText.trim()) return
        if (drafts.remove(itemKey) != null) {
            persistence.saveDrafts(drafts.toMap())
        }
    }

    companion object {
        val json = Json {
            ignoreUnknownKeys = true
            encodeDefaults = true
        }

        fun encodeActions(actions: List<OfflineAction>): String = json.encodeToString(actions)
        fun decodeActions(raw: String): List<OfflineAction> =
            runCatching { json.decodeFromString<List<OfflineAction>>(raw) }.getOrDefault(emptyList())

        fun encodeDrafts(drafts: Map<String, String>): String = json.encodeToString(drafts)
        fun decodeDrafts(raw: String): Map<String, String> =
            runCatching { json.decodeFromString<Map<String, String>>(raw) }.getOrDefault(emptyMap())
    }
}
