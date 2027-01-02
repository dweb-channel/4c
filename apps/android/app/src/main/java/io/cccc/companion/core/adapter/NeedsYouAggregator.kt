package io.cccc.companion.core.adapter

import io.cccc.companion.core.model.GroupSummary
import io.cccc.companion.core.model.HostConnectionState
import io.cccc.companion.core.model.HostRecord
import io.cccc.companion.core.model.NeedsYouBucket
import io.cccc.companion.core.model.NeedsYouItem
import java.time.Instant

/**
 * 跨 Host NeedsYou 列表的纯函数排序与筛选引擎。
 * 保证与 Phase 0 `NeedsYouKind::priority_rank` 一致：
 * 1. `waiting_approval` (0)
 * 2. `waiting_reply` (1)
 * 3. `member_error` (2)
 * 4. `done_unread` (3)
 * 同优先级下，等待更久（`since` 更早）的条目排在前面，避免老请求饿死。
 */
object NeedsYouAggregator {

    fun sortItems(items: List<NeedsYouItem>): List<NeedsYouItem> {
        return items.sortedWith(
            compareBy<NeedsYouItem> { it.kind.priorityRank }
                .thenBy { parseEpochMillis(it.since) }
                .thenBy { it.stableKey }
        )
    }

    fun filterItems(
        items: List<NeedsYouItem>,
        hosts: List<HostRecord>,
        bucket: NeedsYouBucket,
        selectedHostId: String?,
        selectedGroupId: String?,
        searchQuery: String
    ): List<NeedsYouItem> {
        val revokedHostIds = hosts
            .asSequence()
            .filter { it.state == HostConnectionState.REVOKED }
            .map { it.hostId }
            .toSet()

        val query = searchQuery.trim().lowercase()

        val filtered = items.filter { item ->
            if (item.hostId in revokedHostIds) return@filter false
            if (item.bucket != bucket) return@filter false
            if (selectedHostId != null && item.hostId != selectedHostId) return@filter false
            if (selectedGroupId != null && item.groupId != selectedGroupId) return@filter false
            if (query.isNotEmpty()) {
                val matched = item.summary.lowercase().contains(query) ||
                    item.groupTitle.lowercase().contains(query) ||
                    item.actorId.lowercase().contains(query) ||
                    item.hostName.lowercase().contains(query) ||
                    item.kind.label.lowercase().contains(query)
                if (!matched) return@filter false
            }
            true
        }
        return sortItems(filtered)
    }

    fun filterWorkingGroups(
        groups: List<GroupSummary>,
        hosts: List<HostRecord>,
        selectedHostId: String?,
        selectedGroupId: String?,
        searchQuery: String
    ): List<GroupSummary> {
        val revokedHostIds = hosts
            .asSequence()
            .filter { it.state == HostConnectionState.REVOKED }
            .map { it.hostId }
            .toSet()
        val query = searchQuery.trim().lowercase()

        return groups
            .filter { group ->
                if (group.hostId in revokedHostIds) return@filter false
                if (group.runningCount <= 0) return@filter false
                if (selectedHostId != null && group.hostId != selectedHostId) return@filter false
                if (selectedGroupId != null && group.groupId != selectedGroupId) return@filter false
                if (query.isNotEmpty()) {
                    val matched = group.title.lowercase().contains(query) ||
                        group.statusNote.lowercase().contains(query) ||
                        group.activeActors.any { it.lowercase().contains(query) }
                    if (!matched) return@filter false
                }
                true
            }
            .sortedByDescending { it.runningCount }
    }

    fun filterAllGroups(
        groups: List<GroupSummary>,
        hosts: List<HostRecord>,
        selectedHostId: String?,
        selectedGroupId: String?,
        searchQuery: String
    ): List<GroupSummary> {
        val revokedHostIds = hosts
            .asSequence()
            .filter { it.state == HostConnectionState.REVOKED }
            .map { it.hostId }
            .toSet()
        val query = searchQuery.trim().lowercase()

        return groups
            .filter { group ->
                if (group.hostId in revokedHostIds) return@filter false
                if (selectedHostId != null && group.hostId != selectedHostId) return@filter false
                if (selectedGroupId != null && group.groupId != selectedGroupId) return@filter false
                if (query.isNotEmpty()) {
                    val matched = group.title.lowercase().contains(query) ||
                        group.statusNote.lowercase().contains(query) ||
                        group.activeActors.any { it.lowercase().contains(query) }
                    if (!matched) return@filter false
                }
                true
            }
            .sortedWith(
                compareByDescending<GroupSummary> { it.runningCount }
                    .thenByDescending { it.needsYouCount }
                    .thenBy { it.title.lowercase() }
            )
    }

    private fun parseEpochMillis(iso: String): Long =
        runCatching { Instant.parse(iso).toEpochMilli() }.getOrDefault(Long.MAX_VALUE)
}
