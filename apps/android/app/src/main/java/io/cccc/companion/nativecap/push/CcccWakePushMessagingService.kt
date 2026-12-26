package io.cccc.companion.nativecap.push

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import io.cccc.companion.CcccCompanionApplication
import io.cccc.companion.MainActivity
import io.cccc.companion.R
import io.cccc.companion.core.adapter.ClientCoreAdapter
import io.cccc.companion.core.adapter.WakePushPayloadParser
import io.cccc.companion.core.model.PushWakeEventKind
import io.cccc.companion.core.model.PushWakePayload
import io.cccc.companion.ui.i18n.AppLocaleController
import io.cccc.companion.ui.i18n.fallbackTitleRes
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/**
 * Wake-only 推送协调器。
 *
 * 严格遵循零正文隐私架构：
 * 1. 远端 FCM data-only 负载仅携带 `{host_id, event_kind}`；
 * 2. 收到唤醒后，伴侣端直连对应 Host 拉取最新轻量 NeedsYou 摘要；
 * 3. 本地生成系统通知并刷新 Glance 桌面小组件；第三方推送通道全程不接触对话内容。
 */
object WakePushCoordinator {
    const val CHANNEL_ID = "cccc_needs_you_wake"

    fun ensureNotificationChannel(context: Context) {
        val localized = AppLocaleController.wrapContext(context)
        val manager = localized.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        // 总是调用 createNotificationChannel：在渠道已存在时系统会幂等更新其本地化名称与描述
        val channel = NotificationChannel(
            CHANNEL_ID,
            localized.getString(R.string.notification_channel_name),
            NotificationManager.IMPORTANCE_HIGH
        ).apply {
            description = localized.getString(R.string.notification_channel_description)
        }
        manager.createNotificationChannel(channel)
    }

    suspend fun handleWakeSignal(
        context: Context,
        adapter: ClientCoreAdapter,
        rawPayloadMap: Map<String, String>
    ): Result<PushWakePayload> {
        val localized = AppLocaleController.wrapContext(context)
        val parsed = WakePushPayloadParser.parseMap(rawPayloadMap)
        val payload = parsed.getOrElse { return Result.failure(it) }

        // 唤醒后直连目标主机刷新最新摘要
        adapter.refreshHost(payload.hostId)
        val snapshot = adapter.snapshot.value
        val latestForHost = WakeNotificationRoute.pickTargetItem(
            items = snapshot.items,
            hostId = payload.hostId,
            eventKind = payload.eventKind
        )
        val route = WakeNotificationRoute(
            hostId = payload.hostId,
            groupId = latestForHost?.groupId,
            itemId = latestForHost?.stableKey
        )

        val title = localized.getString(payload.eventKind.fallbackTitleRes())
        val body = latestForHost?.let { "${it.groupTitle} · ${it.summary}" }
            ?: localized.getString(R.string.notification_fallback_body)

        postLocalNotification(localized, payload, route, title, body)
        return Result.success(payload)
    }

    private fun postLocalNotification(
        context: Context,
        payload: PushWakePayload,
        route: WakeNotificationRoute,
        title: String,
        body: String
    ) {
        ensureNotificationChannel(context)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS)
            != PackageManager.PERMISSION_GRANTED
        ) {
            return
        }

        val launchIntent = Intent(context, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            putExtra(WakeNotificationRoute.EXTRA_HOST_ID, route.hostId)
            route.groupId?.let { putExtra(WakeNotificationRoute.EXTRA_GROUP_ID, it) }
            route.itemId?.let { putExtra(WakeNotificationRoute.EXTRA_ITEM_ID, it) }
        }
        val requestCode = route.requestCode()
        val pendingIntent = PendingIntent.getActivity(
            context,
            requestCode,
            launchIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val priority = if (payload.eventKind == PushWakeEventKind.WAITING_APPROVAL ||
            payload.eventKind == PushWakeEventKind.MEMBER_ERROR
        ) {
            NotificationCompat.PRIORITY_HIGH
        } else {
            NotificationCompat.PRIORITY_DEFAULT
        }

        val notification = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_launcher_foreground)
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setPriority(priority)
            .setAutoCancel(true)
            .setContentIntent(pendingIntent)
            .build()

        NotificationManagerCompat.from(context)
            .notify(payload.hostId.hashCode(), notification)
    }
}

/**
 * FCM wake-only 推送接收服务骨架。
 *
 * 接入真实 Firebase 项目时：
 * 1. 将 `google-services.json` 放置于 `app/`（已加入 `.gitignore`，绝不入库）；
 * 2. 启用 `firebase-messaging` 依赖并将本类基类切换为 `FirebaseMessagingService`；
 * 3. 在 `onNewToken` 中调用 `adapter.registerWakePushToken(hostId, token)`；
 * 4. 在 `onMessageReceived` 中直接转交 `WakePushCoordinator.handleWakeSignal(...)`。
 */
class CcccWakePushMessagingService : Service() {
    private val serviceScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val hostId = intent?.getStringExtra("host_id")
        val eventKind = intent?.getStringExtra("event_kind")
        if (!hostId.isNullOrBlank() && !eventKind.isNullOrBlank()) {
            val app = application as? CcccCompanionApplication
            if (app != null) {
                serviceScope.launch {
                    WakePushCoordinator.handleWakeSignal(
                        context = applicationContext,
                        adapter = app.adapter,
                        rawPayloadMap = mapOf("host_id" to hostId, "event_kind" to eventKind)
                    )
                    stopSelf(startId)
                }
                return START_NOT_STICKY
            }
        }
        stopSelf(startId)
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        serviceScope.cancel()
        super.onDestroy()
    }
}
