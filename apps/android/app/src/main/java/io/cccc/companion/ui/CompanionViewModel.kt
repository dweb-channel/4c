package io.cccc.companion.ui

import androidx.annotation.StringRes
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import io.cccc.companion.R
import io.cccc.companion.core.adapter.ClientCoreAdapter
import io.cccc.companion.core.adapter.NeedsYouAggregator
import io.cccc.companion.core.adapter.PairingPayloadParser
import io.cccc.companion.core.model.CompanionSnapshot
import io.cccc.companion.core.model.DevicePairingPayload
import io.cccc.companion.core.model.GroupSummary
import io.cccc.companion.core.model.GroupTranscriptMessage
import io.cccc.companion.core.model.NeedsYouBucket
import io.cccc.companion.core.model.NeedsYouItem
import io.cccc.companion.core.model.OfflineAction
import io.cccc.companion.core.model.OfflineActionKind
import io.cccc.companion.nativecap.push.WakeNotificationRoute
import io.cccc.companion.ui.i18n.UiText
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.time.Instant

data class InboxFilterState(
    val selectedBucket: NeedsYouBucket = NeedsYouBucket.NEEDS_YOU,
    val selectedHostId: String? = null,
    val selectedGroupId: String? = null,
    val searchQuery: String = "",
    val isSearchActive: Boolean = false
)

data class DetailSheetState(
    val item: NeedsYouItem? = null,
    val group: GroupSummary? = null,
    val hostName: String = "",
    val messages: List<GroupTranscriptMessage> = emptyList(),
    val isLoading: Boolean = false,
    val error: UiText? = null
) {
    val isOpen: Boolean get() = item != null || group != null
    val activeHostId: String? get() = item?.hostId ?: group?.hostId
    val activeGroupId: String? get() = item?.groupId ?: group?.groupId
    val draftKey: String?
        get() = item?.stableKey ?: group?.let { "group::${it.hostId}::${it.groupId}" }
}

data class InboxUiState(
    val snapshot: CompanionSnapshot = CompanionSnapshot(),
    val filter: InboxFilterState = InboxFilterState(),
    val visibleItems: List<NeedsYouItem> = emptyList(),
    val workingGroups: List<GroupSummary> = emptyList(),
    val allGroups: List<GroupSummary> = emptyList(),
    val availableGroups: List<GroupSummary> = emptyList()
)

class CompanionViewModel(
    private val adapter: ClientCoreAdapter,
    private val biometricLockStore: BiometricPreferenceStore,
    scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
) : ViewModel(scope) {

    private val _filter = MutableStateFlow(InboxFilterState())
    private val _detailSheet = MutableStateFlow(DetailSheetState())
    val detailSheet: StateFlow<DetailSheetState> = _detailSheet.asStateFlow()

    private val _biometricEnabled = MutableStateFlow(biometricLockStore.isEnabled())
    val biometricEnabled: StateFlow<Boolean> = _biometricEnabled.asStateFlow()

    private val _isLocked = MutableStateFlow(biometricLockStore.isEnabled())
    val isLocked: StateFlow<Boolean> = _isLocked.asStateFlow()

    private val _pendingNotificationRoute = MutableStateFlow<WakeNotificationRoute?>(null)
    val pendingNotificationRoute: StateFlow<WakeNotificationRoute?> = _pendingNotificationRoute.asStateFlow()

    private val _feedback = MutableSharedFlow<UiText>(extraBufferCapacity = 8)
    val feedback: SharedFlow<UiText> = _feedback.asSharedFlow()

    val uiState: StateFlow<InboxUiState> = combine(adapter.snapshot, _filter) { snap, filter ->
        val availableGroups = snap.groups.filter { group ->
            filter.selectedHostId == null || group.hostId == filter.selectedHostId
        }
        val effectiveGroupId = filter.selectedGroupId?.takeIf { gid ->
            availableGroups.any { it.groupId == gid }
        }
        val effectiveFilter = if (effectiveGroupId == filter.selectedGroupId) {
            filter
        } else {
            filter.copy(selectedGroupId = null)
        }

        val visibleItems = NeedsYouAggregator.filterItems(
            items = snap.items,
            hosts = snap.hosts,
            bucket = effectiveFilter.selectedBucket,
            selectedHostId = effectiveFilter.selectedHostId,
            selectedGroupId = effectiveFilter.selectedGroupId,
            searchQuery = effectiveFilter.searchQuery
        )
        val workingGroups = NeedsYouAggregator.filterWorkingGroups(
            groups = snap.groups,
            hosts = snap.hosts,
            selectedHostId = effectiveFilter.selectedHostId,
            selectedGroupId = effectiveFilter.selectedGroupId,
            searchQuery = effectiveFilter.searchQuery
        )
        val allGroups = NeedsYouAggregator.filterAllGroups(
            groups = snap.groups,
            hosts = snap.hosts,
            selectedHostId = effectiveFilter.selectedHostId,
            selectedGroupId = effectiveFilter.selectedGroupId,
            searchQuery = effectiveFilter.searchQuery
        )

        InboxUiState(
            snapshot = snap,
            filter = effectiveFilter,
            visibleItems = visibleItems,
            workingGroups = workingGroups,
            allGroups = allGroups,
            availableGroups = availableGroups
        )
    }.stateIn(
        scope = viewModelScope,
        started = SharingStarted.WhileSubscribed(5_000),
        initialValue = InboxUiState(snapshot = adapter.snapshot.value)
    )

    fun selectBucket(bucket: NeedsYouBucket) {
        _filter.update { it.copy(selectedBucket = bucket) }
    }

    fun selectHost(hostId: String?) {
        _filter.update { it.copy(selectedHostId = hostId, selectedGroupId = null) }
    }

    fun selectGroup(groupId: String?) {
        _filter.update { it.copy(selectedGroupId = groupId) }
    }

    fun toggleSearch(active: Boolean) {
        _filter.update {
            it.copy(
                isSearchActive = active,
                searchQuery = if (active) it.searchQuery else ""
            )
        }
    }

    fun updateSearchQuery(query: String) {
        _filter.update { it.copy(searchQuery = query) }
    }

    fun refreshAll() {
        viewModelScope.launch {
            adapter.refreshAll()
            val report = adapter.flushOfflineQueue()
            if (report.confirmed > 0) {
                emitFeedback(UiText.Resource(R.string.feedback_synced_offline_actions, report.confirmed))
            }
        }
    }

    fun refreshHost(hostId: String) {
        viewModelScope.launch {
            adapter.refreshHost(hostId)
            emitFeedback(R.string.feedback_host_refreshed)
        }
    }

    fun approveItem(item: NeedsYouItem) {
        submitItemAction(item, OfflineActionKind.APPROVE, successText = UiText.Resource(R.string.feedback_approved))
    }

    fun rejectItem(item: NeedsYouItem) {
        submitItemAction(item, OfflineActionKind.REJECT, successText = UiText.Resource(R.string.feedback_rejected))
    }

    fun selectOption(item: NeedsYouItem, optionId: String, optionLabel: String) {
        submitItemAction(
            item = item,
            kind = OfflineActionKind.SELECT_OPTION,
            optionId = optionId,
            text = optionLabel,
            successText = UiText.Resource(R.string.feedback_selected_option, optionId)
        )
    }

    fun replyItem(item: NeedsYouItem, text: String) {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) return
        submitItemAction(
            item = item,
            kind = OfflineActionKind.REPLY,
            text = trimmed,
            successText = UiText.Resource(R.string.feedback_replied)
        )
    }

    fun acknowledgeItem(item: NeedsYouItem) {
        submitItemAction(
            item,
            OfflineActionKind.ACKNOWLEDGE,
            successText = UiText.Resource(R.string.feedback_acknowledged)
        )
    }

    fun cancelReplyRequest(item: NeedsYouItem) {
        val eventId = item.resolutionEventId?.takeIf { it.isNotBlank() } ?: return
        viewModelScope.launch {
            val result = adapter.cancelReplyRequest(item.hostId, item.groupId, eventId)
            result.fold(
                onSuccess = {
                    emitFeedback(R.string.feedback_reply_cancelled)
                    if (_detailSheet.value.item?.stableKey == item.stableKey) {
                        closeItemDetail()
                    }
                },
                onFailure = { err ->
                    val msg = err.message?.takeIf { it.isNotBlank() }
                    emitFeedback(
                        if (msg != null) UiText.Dynamic(msg) else UiText.Resource(R.string.feedback_action_failed)
                    )
                }
            )
        }
    }

    private val _sendingGroups = MutableStateFlow<Set<Pair<String, String>>>(emptySet())
    val sendingGroups = _sendingGroups.asStateFlow()

    fun sendGroupMessage(hostId: String, groupId: String, text: String) {
        val trimmed = text.trim()
        val group = hostId to groupId
        if (trimmed.isEmpty()) return
        viewModelScope.launch {
            // Claim before the first suspension even when Compose hasn't redrawn yet.
            if (group in _sendingGroups.value) return@launch
            _sendingGroups.update { it + group }
            try {
                adapter.sendGroupMessage(hostId, groupId, trimmed).fold(
                    onSuccess = { receipt ->
                        if (receipt.queued) {
                            emitFeedback(R.string.feedback_queued_offline)
                        } else {
                            emitFeedback(R.string.feedback_message_sent)
                            val current = _detailSheet.value
                            if (current.activeHostId == hostId && current.activeGroupId == groupId) {
                                loadTranscript(hostId, groupId, current.draftKey)
                            }
                        }
                    },
                    onFailure = { err ->
                        val msg = err.message?.takeIf { it.isNotBlank() }
                        emitFeedback(
                            if (msg != null) UiText.Dynamic(msg) else UiText.Resource(R.string.feedback_action_failed)
                        )
                    }
                )
            } finally {
                _sendingGroups.update { it - group }
            }
        }
    }

    private fun submitItemAction(
        item: NeedsYouItem,
        kind: OfflineActionKind,
        text: String? = null,
        optionId: String? = null,
        successText: UiText
    ) {
        viewModelScope.launch {
            val action = OfflineAction(
                hostId = item.hostId,
                groupId = item.groupId,
                actorId = item.actorId,
                itemKey = item.stableKey,
                kind = kind,
                text = text,
                optionId = optionId,
                resolutionEventId = item.resolutionEventId,
                actionPayload = item.actionPayload,
                createdAt = Instant.now().toString()
            )
            val result = adapter.submitAction(action)
            result.fold(
                onSuccess = {
                    val isQueued = adapter.snapshot.value.offlineQueue.any {
                        it.idempotencyKey == action.idempotencyKey
                    }
                    emitFeedback(
                        if (isQueued) UiText.Resource(R.string.feedback_queued_offline) else successText
                    )
                    if (_detailSheet.value.item?.stableKey == item.stableKey) {
                        loadTranscript(item)
                    }
                },
                onFailure = { err ->
                    val msg = err.message?.takeIf { it.isNotBlank() }
                    emitFeedback(
                        if (msg != null) UiText.Dynamic(msg) else UiText.Resource(R.string.feedback_action_failed)
                    )
                }
            )
        }
    }

    fun flushOfflineQueue() {
        viewModelScope.launch {
            val report = adapter.flushOfflineQueue()
            when {
                report.confirmed > 0 ->
                    emitFeedback(UiText.Resource(R.string.feedback_queue_synced, report.confirmed))
                report.blockedByRevokedHost > 0 ->
                    emitFeedback(UiText.Resource(R.string.feedback_queue_revoked, report.blockedByRevokedHost))
                report.remaining > 0 ->
                    emitFeedback(UiText.Resource(R.string.feedback_queue_remaining, report.remaining))
                else -> emitFeedback(R.string.feedback_queue_empty)
            }
        }
    }

    fun saveDraft(itemKey: String, text: String) {
        adapter.saveDraft(itemKey, text)
    }

    /**
     * 按需懒加载单群聊详情，仅在用户点开时触发。
     */
    fun openItemDetail(item: NeedsYouItem) {
        _detailSheet.value = DetailSheetState(item = item, hostName = item.hostName, isLoading = true)
        loadTranscript(item.hostId, item.groupId, item.stableKey)
    }

    /**
     * 从群组列表直接打开群聊详情，支持查看上下文并向 `@foreman` 发送新指令。
     */
    fun openGroupDetail(group: GroupSummary, hostName: String) {
        val key = "group::${group.hostId}::${group.groupId}"
        _detailSheet.value = DetailSheetState(group = group, hostName = hostName, isLoading = true)
        loadTranscript(group.hostId, group.groupId, key)
    }

    fun refreshOpenDetail() {
        val current = _detailSheet.value
        val hostId = current.activeHostId ?: return
        val groupId = current.activeGroupId ?: return
        _detailSheet.update { it.copy(isLoading = true, error = null) }
        loadTranscript(hostId, groupId, current.draftKey)
    }

    fun closeItemDetail() {
        _detailSheet.value = DetailSheetState()
    }

    private fun loadTranscript(item: NeedsYouItem) {
        loadTranscript(item.hostId, item.groupId, item.stableKey)
    }

    private fun loadTranscript(hostId: String, groupId: String, expectedDraftKey: String?) {
        viewModelScope.launch {
            val result = adapter.fetchGroupTranscript(hostId, groupId)
            result.fold(
                onSuccess = { messages ->
                    _detailSheet.update { state ->
                        if (state.draftKey == expectedDraftKey) {
                            state.copy(messages = messages, isLoading = false, error = null)
                        } else state
                    }
                },
                onFailure = { err ->
                    val errText = err.message?.takeIf { it.isNotBlank() }?.let { UiText.Dynamic(it) }
                        ?: UiText.Resource(R.string.detail_load_failed)
                    _detailSheet.update { state ->
                        if (state.draftKey == expectedDraftKey) {
                            state.copy(isLoading = false, error = errText)
                        } else state
                    }
                }
            )
        }
    }

    fun parsePairingRaw(raw: String): Result<DevicePairingPayload> =
        PairingPayloadParser.parse(raw)

    fun confirmPairing(
        payload: DevicePairingPayload,
        deviceName: String,
        onComplete: (Boolean) -> Unit
    ) {
        viewModelScope.launch {
            val result = adapter.pairHost(payload, deviceName)
            result.fold(
                onSuccess = { host ->
                    emitFeedback(UiText.Resource(R.string.feedback_paired_host, host.label))
                    onComplete(true)
                },
                onFailure = { err ->
                    val msg = err.message?.takeIf { it.isNotBlank() }
                    emitFeedback(
                        if (msg != null) UiText.Dynamic(msg) else UiText.Resource(R.string.feedback_pair_failed)
                    )
                    onComplete(false)
                }
            )
        }
    }

    fun revokeHost(hostId: String) {
        viewModelScope.launch {
            adapter.revokeHost(hostId)
            emitFeedback(R.string.feedback_host_revoked)
        }
    }

    fun removeHost(hostId: String) {
        viewModelScope.launch {
            adapter.removeHost(hostId)
            emitFeedback(R.string.feedback_host_removed)
        }
    }

    fun updateHostRelay(hostId: String, relayUrl: String?, relayAuthToken: String?) {
        viewModelScope.launch {
            val result = adapter.setHostRelay(hostId, relayUrl, relayAuthToken)
            result.fold(
                onSuccess = {
                    val resId = if (relayUrl.isNullOrBlank()) {
                        R.string.feedback_relay_disabled
                    } else {
                        R.string.feedback_relay_updated
                    }
                    emitFeedback(resId)
                },
                onFailure = { err ->
                    val msg = err.message?.takeIf { it.isNotBlank() }
                    emitFeedback(
                        if (msg != null) UiText.Dynamic(msg) else UiText.Resource(R.string.feedback_relay_update_failed)
                    )
                }
            )
        }
    }

    fun toggleHostOffline(hostId: String) {
        viewModelScope.launch {
            adapter.toggleHostOfflineSimulation(hostId)
        }
    }

    fun setGlobalOffline(offline: Boolean) {
        viewModelScope.launch {
            adapter.setGlobalOfflineSimulation(offline)
            emitFeedback(
                if (offline) R.string.feedback_offline_on else R.string.feedback_offline_off
            )
        }
    }

    fun setBiometricLockEnabled(enabled: Boolean) {
        biometricLockStore.setEnabled(enabled)
        _biometricEnabled.value = enabled
        if (!enabled) {
            _isLocked.value = false
        }
        emitFeedback(
            if (enabled) R.string.feedback_biometric_on else R.string.feedback_biometric_off
        )
    }

    fun lockIfNeeded() {
        if (_biometricEnabled.value) {
            _isLocked.value = true
        }
    }

    fun unlock() {
        _isLocked.value = false
    }

    /**
     * 暂存来自唤醒通知或 `cccc://open` 深链的直达目标；若处于生物识别锁屏态则待解锁后自动消费。
     */
    fun queueNotificationRoute(route: WakeNotificationRoute) {
        _pendingNotificationRoute.value = route
    }

    fun consumePendingNotificationRouteIfUnlocked() {
        if (_isLocked.value) return
        val route = _pendingNotificationRoute.value ?: return
        _pendingNotificationRoute.value = null
        viewModelScope.launch {
            var matched = route.findMatchingItem(adapter.snapshot.value.items)
            if (matched == null) {
                adapter.refreshHost(route.hostId)
                matched = route.findMatchingItem(adapter.snapshot.value.items)
            }
            if (matched != null) {
                _filter.update { current ->
                    current.copy(
                        selectedBucket = matched.bucket,
                        selectedHostId = if (current.selectedHostId != null && current.selectedHostId != matched.hostId) {
                            matched.hostId
                        } else {
                            current.selectedHostId
                        },
                        selectedGroupId = if (current.selectedGroupId != null && current.selectedGroupId != matched.groupId) {
                            matched.groupId
                        } else {
                            current.selectedGroupId
                        }
                    )
                }
                openItemDetail(matched)
            } else {
                _filter.update { current ->
                    current.copy(
                        selectedHostId = route.hostId,
                        selectedGroupId = route.groupId
                    )
                }
            }
        }
    }

    fun emitFeedback(message: UiText) {
        _feedback.tryEmit(message)
    }

    fun emitFeedback(@StringRes resId: Int) {
        _feedback.tryEmit(UiText.Resource(resId))
    }

    fun emitFeedback(message: String) {
        _feedback.tryEmit(UiText.Dynamic(message))
    }

    class Factory(
        private val adapter: ClientCoreAdapter,
        private val biometricLockStore: BiometricPreferenceStore
    ) : ViewModelProvider.Factory {
        @Suppress("UNCHECKED_CAST")
        override fun <T : ViewModel> create(modelClass: Class<T>): T =
            CompanionViewModel(adapter, biometricLockStore) as T
    }
}

interface BiometricPreferenceStore {
    fun isEnabled(): Boolean
    fun setEnabled(enabled: Boolean)
}
