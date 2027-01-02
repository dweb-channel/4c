package io.cccc.companion.core.adapter

import io.cccc.companion.core.model.ActionOption
import io.cccc.companion.core.model.CompanionSnapshot
import io.cccc.companion.core.model.DevicePairingPayload
import io.cccc.companion.core.model.FlushReport
import io.cccc.companion.core.model.GroupSummary
import io.cccc.companion.core.model.GroupTranscriptMessage
import io.cccc.companion.core.model.HostConnectionState
import io.cccc.companion.core.model.HostRecord
import io.cccc.companion.core.model.IdempotentActionReceipt
import io.cccc.companion.core.model.NeedsYouBucket
import io.cccc.companion.core.model.NeedsYouItem
import io.cccc.companion.core.model.OfflineAction
import io.cccc.companion.core.model.OfflineActionKind
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import java.time.Instant
import java.util.UUID

/**
 * `ClientCoreAdapter` 默认实现：
 * - 真实配对主机走 `LanHttpTransport`（OkHttp + 设备签名 + 隔离 token）
 * - 本地离线幂等队列与草稿走 `OfflineActionQueue`
 * - 首次启动无真实主机时自动注入 `DemoDataSource` 便于完整交互预览
 *
 * 后续接入 `#23 crates/cccc-client-core` UniFFI 绑定时，直接替换此实现即可。
 */
class DefaultClientCoreAdapter(
    private val transport: LanHttpTransport,
    private val tokenStore: TokenStore,
    private val queue: OfflineActionQueue,
    private val persistedHostsLoader: () -> List<HostRecord> = { emptyList() },
    private val persistedHostsSaver: (List<HostRecord>) -> Unit = {},
    private val onSnapshotChanged: (CompanionSnapshot) -> Unit = {}
) : ClientCoreAdapter {

    private val demoTranscriptCache = mutableMapOf<String, MutableList<GroupTranscriptMessage>>()
    private val _snapshot = MutableStateFlow(buildInitialSnapshot())
    override val snapshot: StateFlow<CompanionSnapshot> = _snapshot.asStateFlow()

    init {
        onSnapshotChanged(_snapshot.value)
    }

    private fun buildInitialSnapshot(): CompanionSnapshot {
        val savedHosts = persistedHostsLoader()
        val hasRealHosts = savedHosts.isNotEmpty()
        val now = Instant.now()
        return if (hasRealHosts) {
            CompanionSnapshot(
                hosts = savedHosts,
                items = emptyList(),
                groups = emptyList(),
                offlineQueue = queue.snapshotActions(),
                drafts = queue.snapshotDrafts(),
                isDemoMode = false,
                lastUpdatedAt = now.toString()
            )
        } else {
            CompanionSnapshot(
                hosts = DemoDataSource.initialHosts(now),
                items = NeedsYouAggregator.sortItems(DemoDataSource.initialItems(now)),
                groups = DemoDataSource.initialGroups(),
                offlineQueue = queue.snapshotActions(),
                drafts = queue.snapshotDrafts(),
                isDemoMode = true,
                lastUpdatedAt = now.toString()
            )
        }
    }

    override suspend fun refreshAll() {
        val current = _snapshot.value
        if (current.isOfflineSimulated) {
            return
        }
        updateSnapshot { it.copy(isRefreshing = true) }

        val realHosts = current.hosts.filter { !it.isDemo && it.state != HostConnectionState.REVOKED }
        if (realHosts.isEmpty()) {
            updateSnapshot {
                it.copy(
                    isRefreshing = false,
                    lastUpdatedAt = Instant.now().toString()
                )
            }
            return
        }

        coroutineScope {
            realHosts.map { host ->
                async { refreshSingleRealHost(host) }
            }.awaitAll()
        }

        updateSnapshot {
            it.copy(
                isRefreshing = false,
                lastUpdatedAt = Instant.now().toString()
            )
        }
    }

    override suspend fun refreshHost(hostId: String) {
        val host = _snapshot.value.hosts.firstOrNull { it.hostId == hostId } ?: return
        if (host.state == HostConnectionState.REVOKED || _snapshot.value.isOfflineSimulated) return
        if (host.isDemo) {
            updateSnapshot { snap ->
                snap.copy(
                    hosts = snap.hosts.map {
                        if (it.hostId == hostId && it.state != HostConnectionState.OFFLINE) {
                            it.copy(lastSyncedAt = Instant.now().toString(), lastError = null)
                        } else it
                    },
                    lastUpdatedAt = Instant.now().toString()
                )
            }
            return
        }
        refreshSingleRealHost(host)
    }

    private suspend fun refreshSingleRealHost(host: HostRecord) {
        updateHost(host.hostId) { it.copy(state = HostConnectionState.SYNCING) }
        val result = transport.fetchNeedsYou(host)
        result.fold(
            onSuccess = { summary ->
                val enrichedItems = summary.items.map { item ->
                    val groupTitle = summary.groups.firstOrNull { it.groupId == item.groupId }?.title
                        ?: item.groupId
                    val parsedOptions = if (item.options.isNotEmpty()) {
                        item.options
                    } else {
                        extractQuestionOptions(item.actionPayload)
                    }
                    item.copy(
                        hostName = host.label,
                        groupTitle = groupTitle,
                        options = parsedOptions
                    )
                }
                val enrichedGroups = summary.groups.map { it.copy(hostId = host.hostId) }
                updateSnapshot { snap ->
                    val otherItems = snap.items.filterNot {
                        it.hostId == host.hostId && it.bucket == NeedsYouBucket.NEEDS_YOU
                    }
                    val otherGroups = snap.groups.filterNot { it.hostId == host.hostId }
                    snap.copy(
                        hosts = snap.hosts.map {
                            if (it.hostId == host.hostId) {
                                it.copy(
                                    state = HostConnectionState.ONLINE,
                                    lastSyncedAt = summary.generatedAt,
                                    lastError = null
                                )
                            } else it
                        },
                        items = NeedsYouAggregator.sortItems(otherItems + enrichedItems),
                        groups = otherGroups + enrichedGroups
                    )
                }
            },
            onFailure = { err ->
                when (err) {
                    is HostRevokedException -> {
                        tokenStore.removeDeviceToken(host.hostId)
                        updateHost(host.hostId) {
                            it.copy(state = HostConnectionState.REVOKED, lastError = err.message)
                        }
                    }

                    is HostPermissionDeniedException -> {
                        // 普通 403 scope_denied 保持主机在线状态，仅透传错误，不误判为撤销
                        updateHost(host.hostId) {
                            it.copy(state = HostConnectionState.ONLINE, lastError = err.message)
                        }
                    }

                    else -> {
                        updateHost(host.hostId) {
                            it.copy(state = HostConnectionState.OFFLINE, lastError = err.message)
                        }
                    }
                }
            }
        )
    }

    override suspend fun fetchGroupTranscript(
        hostId: String,
        groupId: String
    ): Result<List<GroupTranscriptMessage>> {
        val host = _snapshot.value.hosts.firstOrNull { it.hostId == hostId }
            ?: return Result.failure(IllegalStateException("未找到对应主机"))

        if (host.state == HostConnectionState.REVOKED) {
            return Result.failure(HostRevokedException(hostId, "该主机已撤销此设备授权"))
        }

        if (host.isDemo) {
            val cacheKey = "$hostId::$groupId"
            val list = demoTranscriptCache.getOrPut(cacheKey) {
                DemoDataSource.demoTranscript(groupId).toMutableList()
            }
            return Result.success(list.toList())
        }

        return transport.fetchGroupTranscript(host, groupId)
    }

    override suspend fun submitAction(action: OfflineAction): Result<IdempotentActionReceipt> {
        val snap = _snapshot.value
        val host = snap.hosts.firstOrNull { it.hostId == action.hostId }
            ?: return Result.failure(IllegalStateException("未找到对应主机"))

        if (host.state == HostConnectionState.REVOKED) {
            return Result.failure(HostRevokedException(host.hostId, "主机已撤销，请重新扫码配对"))
        }

        // 检查权限 scope
        if ((action.kind == OfflineActionKind.APPROVE || action.kind == OfflineActionKind.REJECT) &&
            !host.canApprove()
        ) {
            return Result.failure(IllegalStateException("当前设备对该主机没有审批权限"))
        }
        if ((action.kind == OfflineActionKind.REPLY || action.kind == OfflineActionKind.SELECT_OPTION) &&
            !host.canReply()
        ) {
            return Result.failure(IllegalStateException("当前设备对该主机没有回复权限"))
        }

        val mustQueueOffline = snap.isOfflineSimulated || host.state == HostConnectionState.OFFLINE
        if (mustQueueOffline) {
            val queued = queue.enqueue(action)
            queue.clearDraft(action.itemKey, action.text)
            markItemQueued(action.itemKey, queued.idempotencyKey)
            return Result.success(
                IdempotentActionReceipt(
                    idempotencyKey = queued.idempotencyKey, queued = true,
                    action = queued.kind.wireName,
                    replayed = false,
                    recordedAt = Instant.now().toString()
                )
            )
        }

        val remoteResult = executeActionNow(host, action)
        return remoteResult.fold(
            onSuccess = { receipt ->
                queue.clearDraft(action.itemKey, action.text)
                applyActionLocally(action)
                Result.success(receipt)
            },
            onFailure = { err ->
                when (err) {
                    is HostRevokedException -> {
                        tokenStore.removeDeviceToken(host.hostId)
                        updateHost(host.hostId) {
                            it.copy(state = HostConnectionState.REVOKED, lastError = err.message)
                        }
                        Result.failure(err)
                    }

                    is HostPermissionDeniedException -> {
                        // 权限不足（403 scope_denied）直接提示用户，不撤销设备也不无限重试入队
                        Result.failure(err)
                    }

                    else -> {
                        // 网络瞬断：自动落入幂等队列，保证用户操作不丢
                        val queued = queue.enqueue(action)
                        queue.clearDraft(action.itemKey, action.text)
                        markItemQueued(action.itemKey, queued.idempotencyKey)
                        Result.success(
                            IdempotentActionReceipt(
                                idempotencyKey = queued.idempotencyKey, queued = true,
                                action = queued.kind.wireName,
                                replayed = false,
                                recordedAt = Instant.now().toString()
                            )
                        )
                    }
                }
            }
        )
    }

    override suspend fun cancelReplyRequest(
        hostId: String,
        groupId: String,
        sourceEventId: String
    ): Result<Unit> {
        val host = _snapshot.value.hosts.firstOrNull { it.hostId == hostId }
            ?: return Result.failure(IllegalStateException("未找到对应主机"))
        if (!host.isDemo) {
            return Result.failure(UnsupportedOperationException("当前回退模式暂不支持取消回复请求"))
        }
        updateSnapshot { snap ->
            snap.copy(
                items = snap.items.filterNot {
                    it.hostId == hostId && it.groupId == groupId && it.resolutionEventId == sourceEventId
                },
                lastUpdatedAt = Instant.now().toString()
            )
        }
        return Result.success(Unit)
    }

    override suspend fun flushOfflineQueue(): FlushReport {
        if (_snapshot.value.isOfflineSimulated) {
            return FlushReport(remaining = queue.snapshotActions().size)
        }
        val report = queue.flush(
            hostStateProvider = { hostId ->
                _snapshot.value.hosts.firstOrNull { it.hostId == hostId }?.state
            },
            executor = { action ->
                val host = _snapshot.value.hosts.firstOrNull { it.hostId == action.hostId }
                    ?: return@flush Result.failure(IllegalStateException("主机不存在"))
                executeActionNow(host, action).also { result ->
                    if (result.isSuccess) {
                        applyActionLocally(action)
                    }
                }
            }
        )
        updateSnapshot { it.copy(offlineQueue = queue.snapshotActions()) }
        return report
    }

    override suspend fun pairHost(
        payload: DevicePairingPayload,
        deviceName: String
    ): Result<HostRecord> {
        // 支持本地演示配对码（host_id 以 demo_ 开头），以及真实 LAN/HTTPS 主机配对
        if (payload.hostId.startsWith("demo_")) {
            val now = Instant.now().toString()
            val demoHost = HostRecord(
                hostId = payload.hostId,
                label = payload.label.ifBlank { payload.hostId },
                baseUrl = payload.baseUrl,
                deviceId = "dev_${UUID.randomUUID().toString().take(8)}",
                hostPublicKey = payload.hostPublicKey,
                scopes = payload.scopes,
                allowedGroups = payload.allowedGroups,
                state = HostConnectionState.ONLINE,
                lastSyncedAt = now,
                isDemo = true
            )
            tokenStore.saveDeviceToken(demoHost.hostId, "dev_demo_${UUID.randomUUID()}")
            upsertHost(demoHost)
            return Result.success(demoHost)
        }

        val exchange = transport.exchangePairing(payload, deviceName)
        return exchange.map { response ->
            tokenStore.saveDeviceToken(response.hostId, response.deviceToken)
            val record = HostRecord(
                hostId = response.hostId,
                label = payload.label.ifBlank { response.hostId },
                baseUrl = payload.baseUrl,
                deviceId = response.device.deviceId,
                hostPublicKey = payload.hostPublicKey,
                scopes = response.device.scopes,
                allowedGroups = response.device.allowedGroups,
                state = HostConnectionState.ONLINE,
                lastSyncedAt = Instant.now().toString(),
                isDemo = false
            )
            upsertHost(record)
            refreshSingleRealHost(record)
            record
        }
    }

    override suspend fun revokeHost(hostId: String): Result<Unit> {
        val host = _snapshot.value.hosts.firstOrNull { it.hostId == hostId }
            ?: return Result.failure(IllegalStateException("未找到对应主机"))

        if (!host.isDemo && host.state != HostConnectionState.REVOKED) {
            // 尽最大努力通知远端吊销，即便离线也立即撤销本地凭据实现隔离
            transport.revokeDevice(host)
        }
        tokenStore.removeDeviceToken(hostId)
        updateHost(hostId) {
            it.copy(
                state = HostConnectionState.REVOKED,
                lastError = "已在本机撤销授权，其他主机不受影响"
            )
        }
        return Result.success(Unit)
    }

    override suspend fun removeHost(hostId: String) {
        tokenStore.removeDeviceToken(hostId)
        queue.purgeHost(hostId)
        updateSnapshot { snap ->
            val nextHosts = snap.hosts.filterNot { it.hostId == hostId }
            persistRealHosts(nextHosts)
            snap.copy(
                hosts = nextHosts,
                items = snap.items.filterNot { it.hostId == hostId },
                groups = snap.groups.filterNot { it.hostId == hostId },
                offlineQueue = queue.snapshotActions()
            )
        }
    }

    override suspend fun toggleHostOfflineSimulation(hostId: String) {
        updateHost(hostId) { host ->
            if (host.state == HostConnectionState.REVOKED) return@updateHost host
            val next = if (host.state == HostConnectionState.OFFLINE) {
                HostConnectionState.ONLINE
            } else {
                HostConnectionState.OFFLINE
            }
            host.copy(
                state = next,
                lastError = if (next == HostConnectionState.OFFLINE) "已模拟单主机离线" else null
            )
        }
        if (_snapshot.value.hosts.firstOrNull { it.hostId == hostId }?.state == HostConnectionState.ONLINE) {
            flushOfflineQueue()
        }
    }

    override suspend fun setGlobalOfflineSimulation(offline: Boolean) {
        updateSnapshot { it.copy(isOfflineSimulated = offline) }
        if (!offline) {
            flushOfflineQueue()
        }
    }

    override fun saveDraft(itemKey: String, text: String) {
        queue.saveDraft(itemKey, text)
        updateSnapshot { it.copy(drafts = queue.snapshotDrafts()) }
    }

    override fun clearDraft(itemKey: String) {
        queue.clearDraft(itemKey)
        updateSnapshot { it.copy(drafts = queue.snapshotDrafts()) }
    }

    override suspend fun registerWakePushToken(hostId: String, fcmToken: String): Result<Unit> {
        val host = _snapshot.value.hosts.firstOrNull { it.hostId == hostId }
            ?: return Result.failure(IllegalStateException("未找到对应主机"))
        if (host.isDemo) return Result.success(Unit)
        return transport.registerWakePushToken(host, fcmToken).map { Unit }
    }

    private suspend fun executeActionNow(
        host: HostRecord,
        action: OfflineAction
    ): Result<IdempotentActionReceipt> {
        if (host.isDemo) {
            return Result.success(
                IdempotentActionReceipt(
                    idempotencyKey = action.idempotencyKey,
                    action = action.kind.wireName,
                    replayed = false,
                    recordedAt = Instant.now().toString()
                )
            )
        }
        return transport.submitAction(host, action)
    }

    private fun markItemQueued(itemKey: String, idempotencyKey: String) {
        updateSnapshot { snap ->
            snap.copy(
                items = snap.items.map { item ->
                    if (item.stableKey == itemKey) {
                        item.copy(pendingOfflineActionId = idempotencyKey)
                    } else item
                },
                offlineQueue = queue.snapshotActions(),
                drafts = queue.snapshotDrafts()
            )
        }
    }

    private fun applyActionLocally(action: OfflineAction) {
        val now = Instant.now().toString()
        val actionLabel = when (action.kind) {
            OfflineActionKind.APPROVE -> "已批准"
            OfflineActionKind.REJECT -> "已拒绝"
            OfflineActionKind.SELECT_OPTION -> "已选择 ${action.optionId ?: ""}".trim()
            OfflineActionKind.REPLY -> "已回复：${action.text.orEmpty().take(36)}"
            OfflineActionKind.ACKNOWLEDGE -> "已确认"
        }

        // 若该群在演示缓存中，同步追加用户回执消息以便立刻在群详情可见
        val cacheKey = "${action.hostId}::${action.groupId}"
        val transcript = demoTranscriptCache.getOrPut(cacheKey) {
            DemoDataSource.demoTranscript(action.groupId).toMutableList()
        }
        transcript.add(
            GroupTranscriptMessage(
                id = action.idempotencyKey,
                sender = "你",
                role = "user",
                content = action.text?.takeIf { it.isNotBlank() } ?: actionLabel,
                timestamp = now,
                isUser = true
            )
        )

        updateSnapshot { snap ->
            val updatedItems = snap.items.map { item ->
                if (item.stableKey == action.itemKey) {
                    item.copy(
                        bucket = NeedsYouBucket.SETTLED,
                        summary = "$actionLabel · ${item.summary}",
                        pendingOfflineActionId = null
                    )
                } else item
            }
            snap.copy(
                items = NeedsYouAggregator.sortItems(updatedItems),
                offlineQueue = queue.snapshotActions(),
                drafts = queue.snapshotDrafts(),
                lastUpdatedAt = now
            )
        }
    }

    private fun upsertHost(host: HostRecord) {
        updateSnapshot { snap ->
            // 一旦配对首个真实主机，平滑退出演示数据以免混淆真实生产环境
            val baseHosts = if (!host.isDemo && snap.isDemoMode) {
                emptyList()
            } else {
                snap.hosts.filterNot { it.hostId == host.hostId }
            }
            val nextHosts = baseHosts + host
            persistRealHosts(nextHosts)
            snap.copy(
                hosts = nextHosts,
                items = if (!host.isDemo && snap.isDemoMode) emptyList() else snap.items,
                groups = if (!host.isDemo && snap.isDemoMode) emptyList() else snap.groups,
                isDemoMode = nextHosts.all { it.isDemo }
            )
        }
    }

    private fun updateHost(hostId: String, transform: (HostRecord) -> HostRecord) {
        updateSnapshot { snap ->
            val nextHosts = snap.hosts.map { if (it.hostId == hostId) transform(it) else it }
            persistRealHosts(nextHosts)
            snap.copy(hosts = nextHosts)
        }
    }

    private fun persistRealHosts(hosts: List<HostRecord>) {
        persistedHostsSaver(hosts.filterNot { it.isDemo })
    }

    private fun updateSnapshot(transform: (CompanionSnapshot) -> CompanionSnapshot) {
        _snapshot.update(transform)
        onSnapshotChanged(_snapshot.value)
    }

    internal fun extractQuestionOptions(actionPayload: JsonObject): List<ActionOption> {
        val question = actionPayload["question"] as? JsonObject
        val recommendedId = (question?.get("recommended") as? JsonObject)
            ?.get("option_id")
            ?.jsonPrimitive
            ?.contentOrNull
        // 优先读取 action_payload["question"]["options"]，同时兼容顶层 action_payload["options"]
        val rawOptions = (question?.get("options") as? JsonArray)
            ?: (actionPayload["options"] as? JsonArray)
            ?: return emptyList()
        val labels = listOf("A", "B", "C", "D")
        return rawOptions.mapIndexedNotNull { idx, elem ->
            val obj = elem as? JsonObject ?: return@mapIndexedNotNull null
            val label = obj["label"]?.jsonPrimitive?.contentOrNull ?: return@mapIndexedNotNull null
            val id = obj["id"]?.jsonPrimitive?.contentOrNull ?: labels.getOrElse(idx) { "${idx + 1}" }
            ActionOption(
                id = id,
                label = label,
                consequence = obj["consequence"]?.jsonPrimitive?.contentOrNull,
                recommended = id == recommendedId
            )
        }
    }
}
