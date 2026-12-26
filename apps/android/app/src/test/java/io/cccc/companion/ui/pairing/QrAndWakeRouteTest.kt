package io.cccc.companion.ui.pairing

import io.cccc.companion.core.model.NeedsYouItem
import io.cccc.companion.core.model.NeedsYouKind
import io.cccc.companion.core.model.PushWakeEventKind
import io.cccc.companion.nativecap.push.WakeNotificationRoute
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.nio.ByteBuffer

class QrAndWakeRouteTest {

    @Test
    fun extractTightYStripsRowStridePaddingIncludingShortFinalRow() {
        // 4x3 帧，rowStride = 6（行尾 2 字节硬件对齐填充），最后一行按高通常见布局省略尾填充
        val padded = byteArrayOf(
            1, 2, 3, 4, 99, 99,
            5, 6, 7, 8, 99, 99,
            9, 10, 11, 12
        )
        val tight = YuvLuminanceExtractor.extractTightY(
            buffer = ByteBuffer.wrap(padded),
            width = 4,
            height = 3,
            rowStride = 6,
            pixelStride = 1
        )
        assertArrayEquals(
            byteArrayOf(
                1, 2, 3, 4,
                5, 6, 7, 8,
                9, 10, 11, 12
            ),
            tight
        )
    }

    @Test
    fun extractTightYRespectsPixelStrideAndClockwiseRotation() {
        // 2x2 帧，pixelStride = 2, rowStride = 6
        val interleaved = byteArrayOf(
            10, 0, 20, 0, 99, 99,
            30, 0, 40, 0
        )
        val tight = YuvLuminanceExtractor.extractTightY(
            source = interleaved,
            width = 2,
            height = 2,
            rowStride = 6,
            pixelStride = 2
        )
        assertArrayEquals(byteArrayOf(10, 20, 30, 40), tight)

        // 顺时针旋转 90°: [[10, 20], [30, 40]] -> [[30, 10], [40, 20]]
        val r90 = YuvLuminanceExtractor.rotateClockwise(tight, 2, 2, 90)
        assertEquals(2, r90.width)
        assertEquals(2, r90.height)
        assertArrayEquals(byteArrayOf(30, 10, 40, 20), r90.data)

        // 顺时针旋转 180° -> [[40, 30], [20, 10]]
        val r180 = YuvLuminanceExtractor.rotateClockwise(tight, 2, 2, 180)
        assertArrayEquals(byteArrayOf(40, 30, 20, 10), r180.data)

        // 顺时针旋转 270° -> [[20, 40], [10, 30]]
        val r270 = YuvLuminanceExtractor.rotateClockwise(tight, 2, 2, 270)
        assertArrayEquals(byteArrayOf(20, 40, 10, 30), r270.data)
    }

    @Test
    fun wakeNotificationRouteParsesDeepLinkAndMatchesTargetByPriority() {
        val parsed = WakeNotificationRoute.fromUriString(
            "cccc://open?host_id=host_a&group_id=g_2&item_id=host_a%3A%3Ag_2%3A%3Adev%3A%3Aev2%3A%3AWAITING_APPROVAL"
        )
        assertEquals(
            WakeNotificationRoute(
                hostId = "host_a",
                groupId = "g_2",
                itemId = "host_a::g_2::dev::ev2::WAITING_APPROVAL"
            ),
            parsed
        )
        assertNull(WakeNotificationRoute.fromUriString("cccc://open?group_id=g_2"))
        assertNull(WakeNotificationRoute.fromUriString("cccc://pair?host_id=host_a"))

        val item1 = sampleItem("host_a", "g_1", "claude-1", "ev1", NeedsYouKind.WAITING_REPLY)
        val item2 = sampleItem("host_a", "g_2", "dev", "ev2", NeedsYouKind.WAITING_APPROVAL)
        val item3 = sampleItem("host_b", "g_2", "dev", "ev3", NeedsYouKind.WAITING_APPROVAL)
        val items = listOf(item1, item2, item3)

        assertEquals(item2, parsed!!.findMatchingItem(items))
        assertEquals(
            item2,
            WakeNotificationRoute(hostId = "host_a", groupId = "g_2").findMatchingItem(items)
        )
        assertEquals(
            item1,
            WakeNotificationRoute(hostId = "host_a", groupId = "g_missing").findMatchingItem(items)
        )
        assertEquals(
            item2,
            WakeNotificationRoute.pickTargetItem(items, "host_a", PushWakeEventKind.WAITING_APPROVAL)
        )
    }

    private fun sampleItem(
        hostId: String,
        groupId: String,
        actorId: String,
        eventId: String,
        kind: NeedsYouKind
    ) = NeedsYouItem(
        hostId = hostId,
        groupId = groupId,
        actorId = actorId,
        kind = kind,
        since = "2026-12-26T10:00:00Z",
        summary = "needs action",
        resolutionEventId = eventId
    )
}
