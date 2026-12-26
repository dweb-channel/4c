package io.cccc.companion.ui.theme

import android.content.Context
import io.cccc.companion.R
import java.time.Duration
import java.time.Instant

/**
 * 本地化相对时间格式化（支持英 / 简中 / 日语）。
 */
object RelativeTimeFormatter {
    fun format(context: Context, isoTimestamp: String?, now: Instant = Instant.now()): String {
        if (isoTimestamp.isNullOrBlank()) return ""
        val target = runCatching { Instant.parse(isoTimestamp) }.getOrNull() ?: return ""
        val seconds = Duration.between(target, now).seconds.coerceAtLeast(0)
        return when {
            seconds < 45 -> context.getString(R.string.time_just_now)
            seconds < 3600 -> context.getString(R.string.time_minutes_ago, seconds / 60)
            seconds < 86400 -> context.getString(R.string.time_hours_ago, seconds / 3600)
            else -> context.getString(R.string.time_days_ago, seconds / 86400)
        }
    }
}
