package io.cccc.companion.ui

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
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
    val messages: List<GroupTranscriptMessage> = emptyList(),
    val isLoading: Boolean = false,
    val error: String? = null
)

data class InboxUiState(
    val snapshot: CompanionSnapshot = CompanionSnapshot(),
    val filter: InboxFilterState = InboxFilterState(),
    val visibleItems: List<NeedsYouItem> = emptyList(),
    val workingGroups: List<GroupSummary> = emptyList(),
    val availableGroups: List<GroupSummary> = emptyList()
)

class CompanionViewModel(
    private val adapter: ClientCoreAdapter,
    private val biometricLockStore: BiometricPreferenceStore
) : ViewModel() {

    private val _filter = MutableStateFlow(InboxFilterState())
    private val _detailSheet = MutableStateFlow(DetailSheetState())
    val detailSheet: StateFlow<DetailSheetState> = _detailSheet.asStateFlow()

    private val _biometricEnabled = MutableStateFlow(biometricLockStore.isEnabled())
    val biometricEnabled: StateFlow<Boolean> = _biometricEnabled.asStateFlow()

    private val _isLocked = MutableStateFlow(biometricLockStore.isEnabled())
    val isLocked: StateFlow<Boolean> = _isLocked.asStateFlow()

    private val _feedback = MutableSharedFlow<String>(extraBufferCapacity = 8)
    val feedback: SharedFlow<String> = _feedback.asSharedFlow()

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

        InboxUiState(
            snapshot = snap,
            filter = effectiveFilter,
            visibleItems = visibleItems,
            workingGroups = workingGroups,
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
                emitFeedback("已同步 ${report.confirmed} 条离线操作")
            }
        }
    }

    fun refreshHost(hostId: String) {
        viewModelScope.launch {
            adapter.refreshHost(hostId)
            emitFeedback("已刷新主机状态")
        }
    }

    fun approveItem(item: NeedsYouItem) {
        submitItemAction(item, OfflineActionKind.APPROVE, successLabel = "已批准")
    }

    fun rejectItem(item: NeedsYouItem) {
        submitItemAction(item, OfflineActionKind.REJECT, successLabel = "已拒绝")
    }

    fun selectOption(item: NeedsYouItem, optionId: String, optionLabel: String) {
        submitItemAction(
            item = item,
            kind = OfflineActionKind.SELECT_OPTION,
            optionId = optionId,
            text = optionLabel,
            successLabel = "已选 $optionId"
        )
    }

    fun replyItem(item: NeedsYouItem, text: String) {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) return
        submitItemAction(
            item = item,
            kind = OfflineActionKind.REPLY,
            text = trimmed,
            successLabel = "已回复"
        )
    }

    fun acknowledgeItem(item: NeedsYouItem) {
        submitItemAction(item, OfflineActionKind.ACKNOWLEDGE, successLabel = "已归档")
    }

    private fun submitItemAction(
        item: NeedsYouItem,
        kind: OfflineActionKind,
        text: String? = null,
        optionId: String? = null,
        successLabel: String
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
                    emitFeedback(if (isQueued) "当前离线，已加入待同步队列" else successLabel)
                    if (_detailSheet.value.item?.stableKey == item.stableKey) {
                        loadTranscript(item)
                    }
                },
                onFailure = { err ->
                    emitFeedback(err.message ?: "操作未能提交")
                }
            )
        }
    }

    fun flushOfflineQueue() {
        viewModelScope.launch {
            val report = adapter.flushOfflineQueue()
            when {
                report.confirmed > 0 -> emitFeedback("已同步 ${report.confirmed} 条操作")
                report.blockedByRevokedHost > 0 -> emitFeedback("有 ${report.blockedByRevokedHost} 条操作因主机已撤销无法提交")
                report.remaining > 0 -> emitFeedback("主机仍离线，保留 ${report.remaining} 条待重试")
                else -> emitFeedback("队列已清空")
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
        _detailSheet.value = DetailSheetState(item = item, isLoading = true)
        loadTranscript(item)
    }

    fun closeItemDetail() {
        _detailSheet.value = DetailSheetState()
    }

    private fun loadTranscript(item: NeedsYouItem) {
        viewModelScope.launch {
            val result = adapter.fetchGroupTranscript(item.hostId, item.groupId)
            result.fold(
                onSuccess = { messages ->
                    _detailSheet.update { state ->
                        if (state.item?.stableKey == item.stableKey) {
                            state.copy(messages = messages, isLoading = false, error = null)
                        } else state
                    }
                },
                onFailure = { err ->
                    _detailSheet.update { state ->
                        if (state.item?.stableKey == item.stableKey) {
                            state.copy(isLoading = false, error = err.message ?: "无法加载群聊记录")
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
                    emitFeedback("已配对 ${host.label}")
                    onComplete(true)
                },
                onFailure = { err ->
                    emitFeedback(err.message ?: "配对失败")
                    onComplete(false)
                }
            )
        }
    }

    fun revokeHost(hostId: String) {
        viewModelScope.launch {
            adapter.revokeHost(hostId)
            emitFeedback("已撤销该主机授权，其他主机不受影响")
        }
    }

    fun removeHost(hostId: String) {
        viewModelScope.launch {
            adapter.removeHost(hostId)
            emitFeedback("已移除主机")
        }
    }

    fun updateHostRelay(hostId: String, relayUrl: String?, relayAuthToken: String?) {
        viewModelScope.launch {
            val result = adapter.setHostRelay(hostId, relayUrl, relayAuthToken)
            result.fold(
                onSuccess = {
                    val label = if (relayUrl.isNullOrBlank()) "已关闭远程中转" else "已更新加密中转配置"
                    emitFeedback(label)
                },
                onFailure = { err ->
                    emitFeedback(err.message ?: "更新远程中转失败")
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
            emitFeedback(if (offline) "已切换离线模式，操作将自动排队" else "已恢复网络")
        }
    }

    fun setBiometricLockEnabled(enabled: Boolean) {
        biometricLockStore.setEnabled(enabled)
        _biometricEnabled.value = enabled
        if (!enabled) {
            _isLocked.value = false
        }
        emitFeedback(if (enabled) "已开启生物识别锁" else "已关闭生物识别锁")
    }

    fun lockIfNeeded() {
        if (_biometricEnabled.value) {
            _isLocked.value = true
        }
    }

    fun unlock() {
        _isLocked.value = false
    }

    fun emitFeedback(message: String) {
        _feedback.tryEmit(message)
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
