package io.cccc.companion.ui.theme

import java.time.Duration
import java.time.Instant

/**
 * 简洁自然的中文相对时间展示。
 */
object RelativeTimeFormatter {
    fun format(isoTimestamp: String?, now: Instant = Instant.now()): String {
        if (isoTimestamp.isNullOrBlank()) return ""
        val target = runCatching { Instant.parse(isoTimestamp) }.getOrNull() ?: return ""
        val seconds = Duration.between(target, now).seconds.coerceAtLeast(0)
        return when {
            seconds < 45 -> "刚刚"
            seconds < 3600 -> "${seconds / 60} 分钟前"
            seconds < 86400 -> "${seconds / 3600} 小时前"
            else -> "${seconds / 86400} 天前"
        }
    }
}
