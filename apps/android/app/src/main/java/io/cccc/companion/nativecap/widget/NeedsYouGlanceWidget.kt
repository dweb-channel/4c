package io.cccc.companion.nativecap.widget

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.GlanceTheme
import androidx.glance.action.actionStartActivity
import androidx.glance.action.clickable
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import androidx.glance.appwidget.cornerRadius
import androidx.glance.appwidget.provideContent
import androidx.glance.appwidget.updateAll
import androidx.glance.background
import androidx.glance.layout.Alignment
import androidx.glance.layout.Column
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxSize
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.height
import androidx.glance.layout.padding
import androidx.glance.layout.width
import androidx.glance.text.FontWeight
import androidx.glance.text.Text
import androidx.glance.text.TextStyle
import io.cccc.companion.MainActivity
import io.cccc.companion.R
import io.cccc.companion.core.model.CompanionSnapshot
import io.cccc.companion.core.model.NeedsYouBucket
import io.cccc.companion.core.model.NeedsYouKind
import io.cccc.companion.ui.i18n.AppLocaleController

/**
 * 桌面小组件轻状态缓存（跨进程/AppWidgetProvider 安全读取）。
 */
object WidgetSummaryCache {
    private const val PREF_NAME = "cccc_widget_summary"
    private const val KEY_TOTAL = "total_needs_you"
    private const val KEY_APPROVAL = "approval_count"
    private const val KEY_REPLY = "reply_count"
    private const val KEY_ERROR = "error_count"
    private const val KEY_TOP_LINE = "top_line"

    data class WidgetSummary(
        val total: Int,
        val approvals: Int,
        val replies: Int,
        val errors: Int,
        val topLine: String
    )

    fun save(context: Context, snapshot: CompanionSnapshot) {
        val localized = AppLocaleController.wrapContext(context)
        val pending = snapshot.items.filter { it.bucket == NeedsYouBucket.NEEDS_YOU }
        val approvals = pending.count { it.kind == NeedsYouKind.WAITING_APPROVAL }
        val replies = pending.count { it.kind == NeedsYouKind.WAITING_REPLY }
        val errors = pending.count { it.kind == NeedsYouKind.MEMBER_ERROR }
        val top = pending.firstOrNull()?.let { "${it.groupTitle.ifBlank { it.groupId }} · ${it.summary}" }
            ?: localized.getString(R.string.widget_all_clear)

        context.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putInt(KEY_TOTAL, pending.size)
            .putInt(KEY_APPROVAL, approvals)
            .putInt(KEY_REPLY, replies)
            .putInt(KEY_ERROR, errors)
            .putString(KEY_TOP_LINE, top)
            .apply()
    }

    fun load(context: Context): WidgetSummary {
        val localized = AppLocaleController.wrapContext(context)
        val prefs = context.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
        return WidgetSummary(
            total = prefs.getInt(KEY_TOTAL, 0),
            approvals = prefs.getInt(KEY_APPROVAL, 0),
            replies = prefs.getInt(KEY_REPLY, 0),
            errors = prefs.getInt(KEY_ERROR, 0),
            topLine = prefs.getString(KEY_TOP_LINE, null)
                ?.takeIf { it.isNotBlank() }
                ?: localized.getString(R.string.widget_empty_hint)
        )
    }

    suspend fun syncAndRefreshWidget(context: Context, snapshot: CompanionSnapshot) {
        save(context, snapshot)
        runCatching { NeedsYouGlanceWidget().updateAll(context) }
    }
}

/**
 * Jetpack Glance Material 3 桌面小组件：展示跨 Host 待处理计数与最高优一条摘要。
 */
class NeedsYouGlanceWidget : GlanceAppWidget() {
    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val localized = AppLocaleController.wrapContext(context)
        val summary = WidgetSummaryCache.load(localized)
        val widgetTitle = localized.getString(R.string.widget_name)
        val approvalsLabel = localized.getString(R.string.widget_chip_approvals, summary.approvals)
        val repliesLabel = localized.getString(R.string.widget_chip_replies, summary.replies)
        val errorsLabel = localized.getString(R.string.widget_chip_errors, summary.errors)
        provideContent {
            GlanceTheme {
                WidgetContent(
                    title = widgetTitle,
                    total = summary.total,
                    approvalsLabel = approvalsLabel,
                    repliesLabel = repliesLabel,
                    errorsLabel = errorsLabel,
                    topLine = summary.topLine
                )
            }
        }
    }

    @Composable
    private fun WidgetContent(
        title: String,
        total: Int,
        approvalsLabel: String,
        repliesLabel: String,
        errorsLabel: String,
        topLine: String
    ) {
        Column(
            modifier = GlanceModifier
                .fillMaxSize()
                .background(GlanceTheme.colors.surface)
                .cornerRadius(20.dp)
                .clickable(actionStartActivity<MainActivity>())
                .padding(14.dp),
            verticalAlignment = Alignment.Top
        ) {
            Row(
                modifier = GlanceModifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = title,
                    style = TextStyle(
                        color = GlanceTheme.colors.onSurfaceVariant,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium
                    ),
                    modifier = GlanceModifier.defaultWeight()
                )
                Text(
                    text = total.toString(),
                    style = TextStyle(
                        color = GlanceTheme.colors.primary,
                        fontSize = 22.sp,
                        fontWeight = FontWeight.Bold
                    )
                )
            }

            Spacer(modifier = GlanceModifier.height(6.dp))

            Row(modifier = GlanceModifier.fillMaxWidth()) {
                MetricChip(approvalsLabel)
                Spacer(modifier = GlanceModifier.width(8.dp))
                MetricChip(repliesLabel)
                Spacer(modifier = GlanceModifier.width(8.dp))
                MetricChip(errorsLabel)
            }

            Spacer(modifier = GlanceModifier.height(8.dp))

            Text(
                text = topLine,
                maxLines = 2,
                style = TextStyle(
                    color = GlanceTheme.colors.onSurface,
                    fontSize = 13.sp
                )
            )
        }
    }

    @Composable
    private fun MetricChip(label: String) {
        Text(
            text = label,
            style = TextStyle(
                color = GlanceTheme.colors.onSecondaryContainer,
                fontSize = 11.sp,
                fontWeight = FontWeight.Medium
            ),
            modifier = GlanceModifier
                .background(GlanceTheme.colors.secondaryContainer)
                .cornerRadius(8.dp)
                .padding(horizontal = 7.dp, vertical = 3.dp)
        )
    }
}

class NeedsYouGlanceWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = NeedsYouGlanceWidget()
}
