package io.cccc.companion.core.adapter

import ai.cccc.clientcore.ActionRequest
import ai.cccc.clientcore.ActionState
import ai.cccc.clientcore.ActionView
import ai.cccc.clientcore.ClientCoreInterface
import ai.cccc.clientcore.ClientException
import ai.cccc.clientcore.HostStatus
import ai.cccc.clientcore.HostView
import ai.cccc.clientcore.Inbox
import ai.cccc.clientcore.InboxEntry
import ai.cccc.clientcore.Message
import io.cccc.companion.core.model.ActionOption
import io.cccc.companion.core.model.CompanionSnapshot
import io.cccc.companion.core.model.DevicePairingPayload
import io.cccc.companion.core.model.DeviceScope
import io.cccc.companion.core.model.FlushReport
import io.cccc.companion.core.model.GroupSummary
import io.cccc.companion.core.model.GroupTranscriptMessage
import io.cccc.companion.core.model.HostConnectionState
import io.cccc.companion.core.model.HostRecord
import io.cccc.companion.core.model.HostTransportMode
import io.cccc.companion.core.model.IdempotentActionReceipt
import io.cccc.companion.core.model.NeedsYouBucket
import io.cccc.companion.core.model.NeedsYouItem
import io.cccc.companion.core.model.NeedsYouKind
import io.cccc.companion.core.model.OfflineAction
import io.cccc.companion.core.model.OfflineActionKind
import io.cccc.companion.core.model.OfflineActionStatus
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import java.io.IOException
import java.time.Instant
import ai.cccc.clientcore.DeviceScope as RustDeviceScope
import ai.cccc.clientcore.GroupSummary as RustGroupSummary
import ai.cccc.clientcore.NeedsYouKind as RustNeedsYouKind
import ai.cccc.clientcore.PushPlatform as RustPushPlatform
import ai.cccc.clientcore.TransportMode as RustTransportMode

/**
 * 基于 `#23 crates/cccc-client-core` UniFFI Kotlin 绑定的 [ClientCoreAdapter] 实现。
 *
 * 将多 Host 聚合、纯 Ed25519 签名、401 校时/身份核验防误删、SQLite 缓存与离线幂等队列
 * 全部委托给共享 Rust 核心，上层 Compose UI 与 ViewModel 零改动。
 */
class RustClientCoreAdapter(
    private val core: ClientCoreInterface,
    private val draftPersistence: QueuePersistence = InMemoryQueuePersistence(),
    private val scope: CoroutineScope,
    private val onSnapshotChanged: (CompanionSnapshot) -> Unit = {}
) : ClientCoreAdapter {

    private val json = Json {
        ignoreUnknownKeys = true
        isLenient = true
    }

    private val settledCache = mutableMapOf<String, NeedsYouItem>()

    private val _snapshot = MutableStateFlow(CompanionSnapshot(isDemoMode = false, drafts = draftPersistence.loadDrafts()))
    override val snapshot: StateFlow<CompanionSnapshot> = _snapshot.asStateFlow()

    private var eventJob: Job? = null

    init {
        reprojectFromCache()
        startEventLoop()
    }

    private fun startEventLoop() {
        eventJob?.cancel()
        eventJob = scope.launch(Dispatchers.IO) {
            val listener = runCatching { core.listen() }.getOrNull() ?: return@launch
            try {
                while (isActive) {
                    val event = listener.next() ?: break
                    reprojectFromCache()
                }
            } catch (_: CancellationException) {
                // 正常取消
            } catch (_: Throwable) {
                // 事件流中断时不影响本地快照展示
            } finally {
                runCatching { listener.close() }
            }
        }
    }

    override fun onAppForeground() {
        scope.launch(Dispatchers.IO) {
            runCatching { core.start() }
            reprojectFromCache()
        }
    }

    override fun onAppBackground() {
        runCatching { core.stop() }
    }

    override suspend fun refreshAll() {
        updateSnapshot { it.copy(isRefreshing = true) }
        try {
            val inbox = withContext(Dispatchers.IO) { core.refresh() }
            applyInbox(inbox, isRefreshing = false)
        } catch (_: Throwable) {
            reprojectFromCache(isRefreshing = false)
        }
    }

    override suspend fun refreshHost(hostId: String) {
        withContext(Dispatchers.IO) {
            runCatching { core.refreshHost(hostId) }
        }
        reprojectFromCache()
    }

    override suspend fun fetchGroupTranscript(
        hostId: String,
        groupId: String
    ): Result<List<GroupTranscriptMessage>> = withContext(Dispatchers.IO) {
        runCatching {
            val messages = try {
                core.syncMessages(hostId, groupId, DEFAULT_MESSAGE_LIMIT)
            } catch (_: ClientException.Unavailable) {
                // 主机离线时优雅回退展示 SQLite 本地缓存消息
                core.messages(hostId, groupId, DEFAULT_MESSAGE_LIMIT)
            }
            messages.map(::mapMessage)
        }.recoverCatching { err ->
            throw mapClientException(err)
        }
    }

    override suspend fun submitAction(action: OfflineAction): Result<IdempotentActionReceipt> =
        withContext(Dispatchers.IO) {
            if (action.kind == OfflineActionKind.ACKNOWLEDGE) {
                return@withContext submitMarkRead(action)
            }

            val request = buildRustActionRequest(action)
                ?: return@withContext Result.failure(IllegalArgumentException("操作缺少必要参数"))

            runCatching {
                val view = core.submit(
                    hostId = action.hostId,
                    request = request,
                    idempotencyKey = action.idempotencyKey
                )
                if (view.state == ActionState.FAILED) {
                    reprojectFromCache()
                    val detail = view.errorDetail?.takeIf { it.isNotBlank() }
                        ?: view.errorCode?.takeIf { it.isNotBlank() }
                        ?: "操作被主机拒绝"
                    throw IOException(detail)
                }
                clearDraft(action.itemKey)
                if (view.state == ActionState.DONE) {
                    recordSettledLocally(action)
                }
                reprojectFromCache()
                IdempotentActionReceipt(
                    idempotencyKey = view.actionId,
                    action = action.kind.wireName,
                    replayed = false,
                    recordedAt = view.createdAt, queued = view.state == ActionState.PENDING
                )
            }.recoverCatching { err ->
                reprojectFromCache()
                throw mapClientException(err)
            }
        }

    private suspend fun submitMarkRead(action: OfflineAction): Result<IdempotentActionReceipt> {
        val eventId = action.actionPayload["event_id"]?.jsonPrimitive?.contentOrNull
            ?: action.resolutionEventId
            ?: return Result.failure(IllegalArgumentException("缺少已读事件标识"))

        return runCatching {
            core.markRead(action.hostId, action.groupId, eventId)
            recordSettledLocally(action)
            reprojectFromCache()
            IdempotentActionReceipt(
                idempotencyKey = action.idempotencyKey,
                action = action.kind.wireName,
                replayed = false,
                recordedAt = Instant.now().toString()
            )
        }.recoverCatching { err ->
            throw mapClientException(err)
        }
    }

    override suspend fun cancelReplyRequest(
        hostId: String,
        groupId: String,
        sourceEventId: String
    ): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            core.cancelReplyRequest(hostId, groupId, sourceEventId)
            reprojectFromCache()
        }.recoverCatching { err ->
            throw mapClientException(err)
        }
    }

    override suspend fun sendGroupMessage(
        hostId: String,
        groupId: String,
        text: String,
        to: List<String>
    ): Result<IdempotentActionReceipt> = withContext(Dispatchers.IO) {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) {
            return@withContext Result.failure(IllegalArgumentException("消息内容不能为空"))
        }
        val recipients = to.map { it.trim() }.filter { it.isNotEmpty() }.ifEmpty { listOf("@foreman") }
        val key = java.util.UUID.randomUUID().toString()
        runCatching {
            val view = core.submit(
                hostId = hostId,
                request = ActionRequest.Send(groupId = groupId, to = recipients, text = trimmed),
                idempotencyKey = key
            )
            if (view.state == ActionState.FAILED) {
                reprojectFromCache()
                val detail = view.errorDetail?.takeIf { it.isNotBlank() }
                    ?: view.errorCode?.takeIf { it.isNotBlank() }
                    ?: "消息被主机拒绝"
                throw IOException(detail)
            }
            clearSentDraft("group::$hostId::$groupId", trimmed)
            reprojectFromCache()
            IdempotentActionReceipt(
                idempotencyKey = view.actionId,
                action = OfflineActionKind.REPLY.wireName,
                replayed = false,
                recordedAt = view.createdAt, queued = view.state == ActionState.PENDING
            )
        }.recoverCatching { err ->
            reprojectFromCache()
            throw mapClientException(err)
        }
    }

    override suspend fun flushOfflineQueue(): FlushReport = withContext(Dispatchers.IO) {
        val hosts = runCatching { core.hosts() }.getOrDefault(emptyList())
        val beforePending = countPendingActions(hosts)
        var blockedByRevoked = 0

        for (host in hosts) {
            when (host.status) {
                HostStatus.REVOKED -> {
                    blockedByRevoked += runCatching {
                        core.actions(host.hostId).count { it.state != ActionState.DONE }
                    }.getOrDefault(0)
                }

                HostStatus.ONLINE, HostStatus.OFFLINE -> {
                    runCatching { core.refreshHost(host.hostId) }
                }
            }
        }

        val updatedHosts = runCatching { core.hosts() }.getOrDefault(hosts)
        val afterPending = countPendingActions(updatedHosts)
        reprojectFromCache()

        FlushReport(
            confirmed = (beforePending - afterPending).coerceAtLeast(0),
            remaining = afterPending,
            blockedByRevokedHost = blockedByRevoked
        )
    }

    override suspend fun pairHost(
        payload: DevicePairingPayload,
        deviceName: String
    ): Result<HostRecord> = withContext(Dispatchers.IO) {
        runCatching {
            val qrPayloadJson = buildPairingQrJson(payload)
            // 若二维码本身已含相同的 base_url 且未被手动改写，传 null 交给 Rust 核心自动解析
            val overrideBaseUrl = resolveBaseUrlOverride(payload)
            val label = payload.label.ifBlank { payload.hostId }
            val relayToken = payload.relayAuthToken?.trim()?.takeIf { it.isNotEmpty() }
            val hostView = if (relayToken != null) {
                core.pairWithRelayToken(
                    baseUrl = overrideBaseUrl,
                    qrPayload = qrPayloadJson,
                    deviceName = deviceName,
                    label = label,
                    relayAuthToken = relayToken
                )
            } else {
                core.pair(
                    baseUrl = overrideBaseUrl,
                    qrPayload = qrPayloadJson,
                    deviceName = deviceName,
                    label = label
                )
            }
            reprojectFromCache()
            mapHostView(hostView)
        }.recoverCatching { err ->
            throw mapClientException(err)
        }
    }

    override suspend fun revokeHost(hostId: String): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            core.removeHost(hostId)
            reprojectFromCache()
        }.recoverCatching { err ->
            throw mapClientException(err)
        }
    }

    override suspend fun setHostRelay(
        hostId: String,
        relayUrl: String?,
        relayAuthToken: String?
    ): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            val normalizedUrl = relayUrl?.trim()?.takeIf { it.isNotEmpty() }
            core.setHostRelay(hostId, normalizedUrl, relayAuthToken)
            reprojectFromCache()
        }.recoverCatching { err ->
            throw mapClientException(err)
        }
    }

    override suspend fun removeHost(hostId: String) {
        withContext(Dispatchers.IO) {
            runCatching { core.removeHost(hostId) }
        }
        reprojectFromCache()
    }

    override suspend fun toggleHostOfflineSimulation(hostId: String) {
        // 真实 Rust 核心按实际网络探测维护状态，直接触发一次单主机刷新
        refreshHost(hostId)
    }

    override suspend fun setGlobalOfflineSimulation(offline: Boolean) {
        if (offline) {
            core.stop()
        } else {
            onAppForeground()
            flushOfflineQueue()
        }
        updateSnapshot { it.copy(isOfflineSimulated = offline) }
    }

    @Synchronized
    override fun saveDraft(itemKey: String, text: String) {
        val before = _snapshot.value.drafts
        val next = if (text.isBlank()) before - itemKey else before + (itemKey to text)
        if (next == before) return
        draftPersistence.saveDrafts(next)
        updateSnapshot { it.copy(drafts = next) }
    }

    override fun clearDraft(itemKey: String) = saveDraft(itemKey, "")

    @Synchronized
    private fun clearSentDraft(key: String, sent: String) {
        if (_snapshot.value.drafts[key]?.trim() == sent) clearDraft(key)
    }

    override suspend fun registerWakePushToken(hostId: String, fcmToken: String): Result<Unit> =
        withContext(Dispatchers.IO) {
            runCatching {
                core.registerPush(
                    hostId = hostId,
                    platform = RustPushPlatform.FCM,
                    pushToken = fcmToken,
                    sandbox = false
                )
            }.recoverCatching { err ->
                throw mapClientException(err)
            }
        }

    internal fun buildRustActionRequest(action: OfflineAction): ActionRequest? {
        val payload = action.actionPayload
        return when (action.kind) {
            OfflineActionKind.APPROVE, OfflineActionKind.REJECT -> {
                val generation = payload["generation"]?.jsonPrimitive?.contentOrNull.orEmpty()
                val requestId = payload["request_id"]?.jsonPrimitive?.contentOrNull
                    ?: action.resolutionEventId.orEmpty()
                if (generation.isBlank() || requestId.isBlank()) return null
                ActionRequest.Decide(
                    groupId = action.groupId,
                    actorId = action.actorId,
                    generation = generation,
                    requestId = requestId,
                    allow = action.kind == OfflineActionKind.APPROVE
                )
            }

            OfflineActionKind.SELECT_OPTION -> {
                val sourceEventId = payload["source_event_id"]?.jsonPrimitive?.contentOrNull
                    ?: action.resolutionEventId.orEmpty()
                if (sourceEventId.isBlank()) return null
                ActionRequest.Answer(
                    groupId = action.groupId,
                    sourceEventId = sourceEventId,
                    optionId = action.optionId,
                    text = action.text
                )
            }

            OfflineActionKind.REPLY -> {
                val text = action.text?.trim().orEmpty()
                if (text.isEmpty()) return null
                val eventId = payload["source_event_id"]?.jsonPrimitive?.contentOrNull
                    ?: action.resolutionEventId
                if (!eventId.isNullOrBlank()) {
                    ActionRequest.Reply(
                        groupId = action.groupId,
                        eventId = eventId,
                        text = text
                    )
                } else {
                    ActionRequest.Send(
                        groupId = action.groupId,
                        to = listOf(action.actorId),
                        text = text
                    )
                }
            }

            OfflineActionKind.ACKNOWLEDGE -> null
        }
    }

    internal fun buildPairingQrJson(payload: DevicePairingPayload): String {
        val raw = payload.rawQrPayload?.trim()
        if (!raw.isNullOrBlank() && raw.startsWith("{")) {
            return raw
        }
        val obj = buildJsonObject {
            put("v", payload.v)
            put("host_id", payload.hostId)
            put("pairing_id", payload.pairingId)
            put("pairing_code", payload.pairingCode)
            put("expires_at", payload.expiresAt)
            if (payload.baseUrl.isNotBlank()) {
                put("base_url", PairingPayloadParser.normalizeHostBaseUrl(payload.baseUrl))
            }
            if (payload.lanUrl.isNotBlank()) {
                put("lan_url", PairingPayloadParser.normalizeHostBaseUrl(payload.lanUrl))
            }
            if (payload.relayUrl.isNotBlank()) {
                put("relay_url", PairingPayloadParser.normalizeHostBaseUrl(payload.relayUrl))
            }
            if (payload.hostE2eePublicKey.isNotBlank()) {
                put("host_e2ee_public_key", payload.hostE2eePublicKey)
            }
        }
        return json.encodeToString(JsonObject.serializer(), obj)
    }

    internal fun resolveBaseUrlOverride(payload: DevicePairingPayload): String? {
        val desired = PairingPayloadParser.normalizeHostBaseUrl(payload.baseUrl)
        if (desired.isEmpty() || PairingPayloadParser.isLoopbackHostUrl(desired)) return null
        val raw = payload.rawQrPayload?.trim()
        if (!raw.isNullOrBlank() && raw.startsWith("{")) {
            val embeddedUrl = runCatching {
                (json.parseToJsonElement(raw) as? JsonObject)
                    ?.get("base_url")
                    ?.jsonPrimitive
                    ?.contentOrNull
                    ?.let { PairingPayloadParser.normalizeHostBaseUrl(it) }
            }.getOrNull()
            if (embeddedUrl == desired) {
                return null
            }
        }
        return desired
    }

    private fun reprojectFromCache(isRefreshing: Boolean = _snapshot.value.isRefreshing) {
        val inbox = runCatching { core.inbox() }.getOrNull() ?: return
        applyInbox(inbox, isRefreshing = isRefreshing)
    }

    private fun applyInbox(inbox: Inbox, isRefreshing: Boolean) {
        val hosts = inbox.hosts.map(::mapHostView)
        val hostNames = hosts.associate { it.hostId to it.label }
        val groupTitles = inbox.groups.associate { "${it.hostId}::${it.groupId}" to it.title }

        val activeItems = inbox.entries.map { entry ->
            mapInboxEntry(
                entry = entry,
                hostName = hostNames[entry.hostId] ?: entry.hostId,
                groupTitle = groupTitles["${entry.hostId}::${entry.groupId}"] ?: entry.groupId
            )
        }
        val activeKeys = activeItems.map { it.stableKey }.toSet()
        val settledItems = settledCache.values.filterNot { it.stableKey in activeKeys }

        val groups = inbox.groups.map(::mapGroupSummary)
        val offlineActions = inbox.hosts.flatMap { host ->
            runCatching { core.actions(host.hostId) }
                .getOrDefault(emptyList())
                .filter { it.state != ActionState.DONE }
                .map(::mapActionView)
        }

        updateSnapshot { prev ->
            prev.copy(
                hosts = hosts,
                items = NeedsYouAggregator.sortItems(activeItems + settledItems),
                groups = groups,
                offlineQueue = offlineActions,
                isRefreshing = isRefreshing,
                isDemoMode = false,
                lastUpdatedAt = Instant.now().toString()
            )
        }
    }

    private fun recordSettledLocally(action: OfflineAction) {
        val existing = _snapshot.value.items.firstOrNull { it.stableKey == action.itemKey } ?: return
        val label = when (action.kind) {
            OfflineActionKind.APPROVE -> "已批准"
            OfflineActionKind.REJECT -> "已拒绝"
            OfflineActionKind.SELECT_OPTION -> "已选择 ${action.optionId ?: ""}".trim()
            OfflineActionKind.REPLY -> "已回复：${action.text.orEmpty().take(36)}"
            OfflineActionKind.ACKNOWLEDGE -> "已确认"
        }
        settledCache[existing.stableKey] = existing.copy(
            bucket = NeedsYouBucket.SETTLED,
            summary = "$label · ${existing.summary}",
            pendingOfflineActionId = null
        )
    }

    private fun countPendingActions(hosts: List<HostView>): Int =
        hosts.sumOf { host ->
            runCatching { core.actions(host.hostId).count { it.state == ActionState.PENDING } }
                .getOrDefault(0)
        }

    private fun mapHostView(view: HostView): HostRecord = HostRecord(
        hostId = view.hostId,
        label = view.label.ifBlank { view.hostId },
        baseUrl = view.baseUrl,
        deviceId = view.deviceId,
        relayUrl = view.relayUrl,
        e2eeFingerprint = view.e2eeFingerprint,
        transportMode = when (view.transportMode) {
            RustTransportMode.DIRECT -> HostTransportMode.DIRECT
            RustTransportMode.RELAY -> HostTransportMode.RELAY
            RustTransportMode.OFFLINE -> HostTransportMode.OFFLINE
        },
        scopes = view.scopes.map(::mapScope),
        state = when (view.status) {
            HostStatus.ONLINE -> HostConnectionState.ONLINE
            HostStatus.OFFLINE -> HostConnectionState.OFFLINE
            HostStatus.REVOKED -> HostConnectionState.REVOKED
        },
        lastSyncedAt = view.syncedAt,
        lastError = if (view.status == HostStatus.REVOKED) "主机已撤销此设备授权，请重新扫码配对" else null,
        isDemo = false
    )

    private fun mapScope(scope: RustDeviceScope): DeviceScope = when (scope) {
        RustDeviceScope.READ -> DeviceScope.READ
        RustDeviceScope.REPLY -> DeviceScope.REPLY
        RustDeviceScope.APPROVE -> DeviceScope.APPROVE
    }

    private fun mapKind(kind: RustNeedsYouKind): NeedsYouKind = when (kind) {
        RustNeedsYouKind.WAITING_APPROVAL -> NeedsYouKind.WAITING_APPROVAL
        RustNeedsYouKind.WAITING_REPLY -> NeedsYouKind.WAITING_REPLY
        RustNeedsYouKind.MEMBER_ERROR -> NeedsYouKind.MEMBER_ERROR
        RustNeedsYouKind.DONE_UNREAD -> NeedsYouKind.DONE_UNREAD
    }

    private fun mapInboxEntry(
        entry: InboxEntry,
        hostName: String,
        groupTitle: String
    ): NeedsYouItem {
        val actionPayload = buildJsonObject {
            entry.eventId?.let {
                put("source_event_id", it)
                put("event_id", it)
            }
            entry.approval?.let { approval ->
                put("generation", approval.generation)
                put("request_id", approval.requestId)
                put("interaction_kind", "permission")
            }
        }
        val options = parseQuestionOptions(entry.questionJson)
        val bucket = if (entry.actionState == ActionState.DONE) {
            NeedsYouBucket.SETTLED
        } else {
            NeedsYouBucket.NEEDS_YOU
        }
        val pendingMarker = if (entry.actionState == ActionState.PENDING) entry.key else null

        return NeedsYouItem(
            hostId = entry.hostId,
            groupId = entry.groupId,
            actorId = entry.actorId,
            kind = mapKind(entry.kind),
            since = entry.since,
            summary = entry.summary,
            actionPayload = actionPayload,
            resolutionEventId = entry.eventId,
            hostName = hostName,
            groupTitle = groupTitle,
            options = options,
            bucket = bucket,
            pendingOfflineActionId = pendingMarker
        )
    }

    private fun parseQuestionOptions(questionJson: String?): List<ActionOption> {
        if (questionJson.isNullOrBlank()) return emptyList()
        val obj = runCatching { json.parseToJsonElement(questionJson) as? JsonObject }.getOrNull()
            ?: return emptyList()
        val recommendedId = (obj["recommended"] as? JsonObject)
            ?.get("option_id")
            ?.jsonPrimitive
            ?.contentOrNull
        val rawOptions = obj["options"] as? JsonArray ?: return emptyList()
        val labels = listOf("A", "B", "C", "D")
        return rawOptions.mapIndexedNotNull { idx, elem ->
            val opt = elem as? JsonObject ?: return@mapIndexedNotNull null
            val label = opt["label"]?.jsonPrimitive?.contentOrNull ?: return@mapIndexedNotNull null
            val id = opt["id"]?.jsonPrimitive?.contentOrNull ?: labels.getOrElse(idx) { "${idx + 1}" }
            ActionOption(
                id = id,
                label = label,
                consequence = opt["consequence"]?.jsonPrimitive?.contentOrNull,
                recommended = id == recommendedId
            )
        }
    }

    private fun mapGroupSummary(group: RustGroupSummary): GroupSummary = GroupSummary(
        hostId = group.hostId,
        groupId = group.groupId,
        title = group.title,
        unreadCount = group.unreadCount.toInt(),
        runningCount = group.runningCount.toInt(),
        needsYouCount = group.needsYouCount.toInt()
    )

    private fun mapMessage(message: Message): GroupTranscriptMessage {
        val isUser = message.by.equals("user", ignoreCase = true)
        return GroupTranscriptMessage(
            id = message.eventId,
            sender = if (isUser) "你" else message.by,
            role = if (isUser) "user" else "peer",
            content = message.text,
            timestamp = message.ts,
            isUser = isUser
        )
    }

    private fun mapActionView(view: ActionView): OfflineAction {
        val (groupId, actorId, kind, text, optionId) = when (val req = view.request) {
            is ActionRequest.Decide -> ActionProjection(
                groupId = req.groupId,
                actorId = req.actorId,
                kind = if (req.allow) OfflineActionKind.APPROVE else OfflineActionKind.REJECT,
                text = null,
                optionId = null
            )

            is ActionRequest.Answer -> ActionProjection(
                groupId = req.groupId,
                actorId = "",
                kind = OfflineActionKind.SELECT_OPTION,
                text = req.text,
                optionId = req.optionId
            )

            is ActionRequest.Reply -> ActionProjection(
                groupId = req.groupId,
                actorId = "",
                kind = OfflineActionKind.REPLY,
                text = req.text,
                optionId = null
            )

            is ActionRequest.Send -> ActionProjection(
                groupId = req.groupId,
                actorId = req.to.firstOrNull().orEmpty(),
                kind = OfflineActionKind.REPLY,
                text = req.text,
                optionId = null
            )
        }

        val status = when (view.state) {
            ActionState.PENDING -> OfflineActionStatus.QUEUED
            ActionState.DONE -> OfflineActionStatus.CONFIRMED
            ActionState.FAILED -> OfflineActionStatus.FAILED
        }
        return OfflineAction(
            idempotencyKey = view.actionId,
            hostId = view.hostId,
            groupId = groupId,
            actorId = actorId,
            itemKey = "${view.hostId}::$groupId::${view.actionId}",
            kind = kind,
            text = text,
            optionId = optionId,
            createdAt = view.createdAt,
            status = status,
            lastError = view.errorDetail ?: view.errorCode
        )
    }

    private fun mapClientException(err: Throwable): Throwable = when (err) {
        is ClientException.Revoked -> HostRevokedException("", "主机已撤销此设备授权，请重新扫码配对")
        is ClientException.Unavailable -> IllegalStateException("暂时无法连接主机，操作已保存待恢复后同步")
        is ClientException.Rejected -> IllegalStateException("主机拒绝了此次操作（${err.code}）")
        is ClientException.Conflict -> IllegalStateException("该请求已被其他设备处理")
        is ClientException.Busy -> IllegalStateException("主机正忙，请稍后重试")
        is ClientException.InvalidInput -> IllegalArgumentException(err.detail)
        is ClientException.NotPaired -> IllegalStateException("尚未配对此主机")
        is ClientException.HostMismatch -> IllegalStateException("主机身份校验不匹配，请重新核对二维码")
        is ClientException.SecureStorage -> IllegalStateException("无法读取设备安全存储，请先解锁手机")
        is ClientException.Storage -> IllegalStateException("本地缓存读写失败")
        else -> err
    }

    private fun updateSnapshot(transform: (CompanionSnapshot) -> CompanionSnapshot) {
        _snapshot.update(transform)
        onSnapshotChanged(_snapshot.value)
    }

    private data class ActionProjection(
        val groupId: String,
        val actorId: String,
        val kind: OfflineActionKind,
        val text: String?,
        val optionId: String?
    )

    companion object {
        private const val DEFAULT_MESSAGE_LIMIT = 30u
    }
}
