package io.cccc.companion.nativecap.push

import android.content.Intent
import io.cccc.companion.core.model.NeedsYouItem
import io.cccc.companion.core.model.PushWakeEventKind
import java.net.URI
import java.net.URLDecoder
import java.nio.charset.StandardCharsets

/**
 * 唤醒通知点击直达路由（严守零正文原则，仅传递路由标识 ID）。
 */
data class WakeNotificationRoute(
    val hostId: String,
    val groupId: String? = null,
    val itemId: String? = null
) {
    /**
     * 在本地条目列表中按优先级查找直达目标：
     * 1. 精确匹配 itemId（stableKey）且属于同 host；
     * 2. 同 host + 同 group 的首条条目；
     * 3. 仅携带 hostId（或该群无具体条目）时，回退至同 host 首条条目。
     */
    fun findMatchingItem(items: List<NeedsYouItem>): NeedsYouItem? {
        val hostItems = items.filter { it.hostId == hostId }
        if (hostItems.isEmpty()) return null
        if (!itemId.isNullOrBlank()) {
            hostItems.firstOrNull { it.stableKey == itemId }?.let { return it }
        }
        if (!groupId.isNullOrBlank()) {
            hostItems.firstOrNull { it.groupId == groupId }?.let { return it }
        }
        return hostItems.firstOrNull()
    }

    fun requestCode(): Int =
        listOfNotNull(hostId, groupId, itemId).joinToString("|").hashCode()

    companion object {
        const val EXTRA_HOST_ID = "wake_host_id"
        const val EXTRA_GROUP_ID = "wake_group_id"
        const val EXTRA_ITEM_ID = "wake_item_id"

        fun fromParams(
            hostId: String?,
            groupId: String? = null,
            itemId: String? = null
        ): WakeNotificationRoute? {
            val cleanHost = hostId?.trim().orEmpty()
            if (cleanHost.isEmpty()) return null
            return WakeNotificationRoute(
                hostId = cleanHost,
                groupId = groupId?.trim()?.takeIf { it.isNotEmpty() },
                itemId = itemId?.trim()?.takeIf { it.isNotEmpty() }
            )
        }

        fun fromUriString(rawUri: String?): WakeNotificationRoute? {
            if (rawUri.isNullOrBlank()) return null
            val uri = runCatching { URI(rawUri.trim()) }.getOrNull() ?: return null
            if (!uri.scheme.equals("cccc", ignoreCase = true) ||
                !uri.host.equals("open", ignoreCase = true)
            ) {
                return null
            }
            val queryParams = parseQuery(uri.rawQuery)
            return fromParams(
                hostId = queryParams["host_id"],
                groupId = queryParams["group_id"],
                itemId = queryParams["item_id"]
            )
        }

        fun fromIntent(intent: Intent?): WakeNotificationRoute? {
            if (intent == null) return null
            fromUriString(intent.dataString)?.let { return it }
            return fromParams(
                hostId = intent.getStringExtra(EXTRA_HOST_ID),
                groupId = intent.getStringExtra(EXTRA_GROUP_ID),
                itemId = intent.getStringExtra(EXTRA_ITEM_ID)
            )
        }

        fun pickTargetItem(
            items: List<NeedsYouItem>,
            hostId: String,
            eventKind: PushWakeEventKind
        ): NeedsYouItem? {
            val hostItems = items.filter { it.hostId == hostId }
            if (hostItems.isEmpty()) return null
            return hostItems.firstOrNull { it.kind.name == eventKind.name } ?: hostItems.first()
        }

        private fun parseQuery(rawQuery: String?): Map<String, String> {
            if (rawQuery.isNullOrBlank()) return emptyMap()
            return rawQuery.split("&")
                .mapNotNull { pair ->
                    val idx = pair.indexOf('=')
                    if (idx <= 0) return@mapNotNull null
                    val key = decode(pair.substring(0, idx))
                    val value = decode(pair.substring(idx + 1))
                    key to value
                }
                .toMap()
        }

        private fun decode(raw: String): String =
            runCatching { URLDecoder.decode(raw, StandardCharsets.UTF_8.name()) }.getOrDefault(raw)
    }
}
