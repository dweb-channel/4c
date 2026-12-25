package io.cccc.companion

import android.app.Application
import io.cccc.companion.core.adapter.AndroidSecureTokenStore
import io.cccc.companion.core.adapter.ClientCoreAdapter
import io.cccc.companion.core.adapter.DefaultClientCoreAdapter
import io.cccc.companion.core.adapter.LanHttpTransport
import io.cccc.companion.core.adapter.OfflineActionQueue
import io.cccc.companion.core.adapter.SharedPreferencesCompanionStorage
import io.cccc.companion.nativecap.push.WakePushCoordinator
import io.cccc.companion.nativecap.widget.WidgetSummaryCache
import io.cccc.companion.ui.BiometricPreferenceStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/**
 * CCCC Android 伴侣客户端应用入口。
 *
 * 严格保持纯伴侣定位：仅组合 `ClientCoreAdapter`、隔离加密存储与本地队列，
 * 绝不启动任何本地 daemon 或 agent 进程。
 */
class CcccCompanionApplication : Application() {
    private val appScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    lateinit var storage: SharedPreferencesCompanionStorage
        private set

    lateinit var adapter: ClientCoreAdapter
        private set

    lateinit var biometricPreferences: BiometricPreferenceStore
        private set

    override fun onCreate() {
        super.onCreate()
        WakePushCoordinator.ensureNotificationChannel(this)

        storage = SharedPreferencesCompanionStorage(this)
        val tokenStore = AndroidSecureTokenStore(this)
        val queue = OfflineActionQueue(storage)
        val transport = LanHttpTransport(tokenStore)

        adapter = DefaultClientCoreAdapter(
            transport = transport,
            tokenStore = tokenStore,
            queue = queue,
            persistedHostsLoader = { storage.loadHosts() },
            persistedHostsSaver = { hosts -> storage.saveHosts(hosts) },
            onSnapshotChanged = { snapshot ->
                appScope.launch {
                    WidgetSummaryCache.syncAndRefreshWidget(applicationContext, snapshot)
                }
            }
        )

        biometricPreferences = object : BiometricPreferenceStore {
            override fun isEnabled(): Boolean = storage.isBiometricLockEnabled()
            override fun setEnabled(enabled: Boolean) = storage.setBiometricLockEnabled(enabled)
        }
    }
}
