package io.cccc.companion.core.adapter

import io.cccc.companion.core.model.GroupSummary
import io.cccc.companion.core.model.HostConnectionState
import io.cccc.companion.core.model.HostRecord
import io.cccc.companion.core.model.IdempotentActionReceipt
import io.cccc.companion.core.model.NeedsYouBucket
import io.cccc.companion.core.model.NeedsYouItem
import io.cccc.companion.core.model.NeedsYouKind
import io.cccc.companion.core.model.OfflineAction
import io.cccc.companion.core.model.OfflineActionKind
import io.cccc.companion.core.model.OfflineActionStatus
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant

class OfflineActionQueueAndAggregatorTest {

    @Test
    fun offlineQueueDeduplicatesByIdempotencyKeyAndTarget() = runTest {
        val queue = OfflineActionQueue(InMemoryQueuePersistence())
        val first = OfflineAction(
            idempotencyKey = "act_001",
            hostId = "h1",
            groupId = "g1",
            actorId = "claude-1",
            itemKey = "k1",
            kind = OfflineActionKind.APPROVE,
            createdAt = "2026-12-25T12:00:00Z"
        )
        queue.enqueue(first)
        // 相同幂等键重复提交必须去重
        queue.enqueue(first)
        // 相同条目与动作类型尚未送达前防止双击重复入队
        queue.enqueue(first.copy(idempotencyKey = "act_002"))

        assertEquals(1, queue.snapshotActions().size)
        assertEquals("act_001", queue.snapshotActions().first().idempotencyKey)
    }

    @Test
    fun flushIsolatesOfflineAndRevokedHostsWithoutBlockingOnlineHost() = runTest {
        val queue = OfflineActionQueue(InMemoryQueuePersistence())
        queue.enqueue(
            OfflineAction(
                idempotencyKey = "act_online",
                hostId = "h_online",
                groupId = "g1",
                actorId = "a1",
                itemKey = "k_online",
                kind = OfflineActionKind.APPROVE,
                createdAt = "2026-12-25T12:00:00Z"
            )
        )
        queue.enqueue(
            OfflineAction(
                idempotencyKey = "act_offline",
                hostId = "h_offline",
                groupId = "g2",
                actorId = "a2",
                itemKey = "k_offline",
                kind = OfflineActionKind.REPLY,
                text = "继续",
                createdAt = "2026-12-25T12:01:00Z"
            )
        )
        queue.enqueue(
            OfflineAction(
                idempotencyKey = "act_revoked",
                hostId = "h_revoked",
                groupId = "g3",
                actorId = "a3",
                itemKey = "k_revoked",
                kind = OfflineActionKind.REJECT,
                createdAt = "2026-12-25T12:02:00Z"
            )
        )

        val executed = mutableListOf<String>()
        val report = queue.flush(
            hostStateProvider = { hostId ->
                when (hostId) {
                    "h_online" -> HostConnectionState.ONLINE
                    "h_offline" -> HostConnectionState.OFFLINE
                    "h_revoked" -> HostConnectionState.REVOKED
                    else -> null
                }
            },
            executor = { action ->
                executed.add(action.idempotencyKey)
                Result.success(
                    IdempotentActionReceipt(
                        idempotencyKey = action.idempotencyKey,
                        action = action.kind.wireName,
                        recordedAt = Instant.now().toString()
                    )
                )
            }
        )

        assertEquals(listOf("act_online"), executed)
        assertEquals(1, report.confirmed)
        assertEquals(2, report.remaining)
        assertEquals(1, report.blockedByRevokedHost)

        val remainingByKey = queue.snapshotActions().associateBy { it.idempotencyKey }
        assertEquals(OfflineActionStatus.QUEUED, remainingByKey["act_offline"]?.status)
        assertEquals(OfflineActionStatus.FAILED, remainingByKey["act_revoked"]?.status)
    }

    @Test
    fun aggregatorSortsByPriorityAndIsolatesRevokedHostItems() {
        val hosts = listOf(
            HostRecord("h1", "Mac", "http://mac.local:8848", "d1", state = HostConnectionState.ONLINE),
            HostRecord("h2", "Revoked", "http://old.local:8848", "d2", state = HostConnectionState.REVOKED)
        )
        val items = listOf(
            NeedsYouItem("h1", "g1", "a1", NeedsYouKind.DONE_UNREAD, "2026-12-25T12:00:00Z", "done"),
            NeedsYouItem("h1", "g1", "a2", NeedsYouKind.WAITING_REPLY, "2026-12-25T12:05:00Z", "reply"),
            NeedsYouItem("h1", "g1", "a3", NeedsYouKind.WAITING_APPROVAL, "2026-12-25T12:10:00Z", "approve"),
            NeedsYouItem("h1", "g1", "a4", NeedsYouKind.MEMBER_ERROR, "2026-12-25T12:02:00Z", "error"),
            NeedsYouItem("h2", "g9", "a9", NeedsYouKind.WAITING_APPROVAL, "2026-12-25T11:00:00Z", "should hide")
        )

        val filtered = NeedsYouAggregator.filterItems(
            items = items,
            hosts = hosts,
            bucket = NeedsYouBucket.NEEDS_YOU,
            selectedHostId = null,
            selectedGroupId = null,
            searchQuery = ""
        )

        assertEquals(
            listOf(
                NeedsYouKind.WAITING_APPROVAL,
                NeedsYouKind.WAITING_REPLY,
                NeedsYouKind.MEMBER_ERROR,
                NeedsYouKind.DONE_UNREAD
            ),
            filtered.map { it.kind }
        )
        assertTrue(filtered.none { it.hostId == "h2" })
    }

    @Test
    fun filterAllGroupsIncludesIdleGroupsSortedAfterActiveAndIsolatesRevoked() {
        val hosts = listOf(
            HostRecord("h1", "Mac", "http://mac.local:8848", "d1", state = HostConnectionState.ONLINE),
            HostRecord("h2", "Revoked", "http://old.local:8848", "d2", state = HostConnectionState.REVOKED)
        )
        val groups = listOf(
            GroupSummary("h1", "g_idle", "Alpha", runningCount = 0, needsYouCount = 0),
            GroupSummary("h1", "g_busy", "Beta", runningCount = 2, needsYouCount = 1),
            GroupSummary("h1", "g_need", "Gamma", runningCount = 0, needsYouCount = 1),
            GroupSummary("h2", "g_rev", "RevokedGroup", runningCount = 3, needsYouCount = 2)
        )

        val all = NeedsYouAggregator.filterAllGroups(groups, hosts, null, null, "")
        assertEquals(listOf("g_busy", "g_need", "g_idle"), all.map { it.groupId })
    }
}
