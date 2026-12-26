package io.cccc.companion.core.adapter

import ai.cccc.clientcore.ClientCore
import ai.cccc.clientcore.ClientCoreInterface
import android.content.Context
import android.util.Log
import io.cccc.companion.core.model.CompanionSnapshot
import kotlinx.coroutines.CoroutineScope
import java.io.File

/**
 * 伴侣端核心引擎工厂：
 * 优先尝试加载 `#23 crates/cccc-client-core` 原生共享库（`libcccc_client_core.so`）并构建
 * [RustClientCoreAdapter]；若当前构建尚未打包 JNI `.so`（如纯 JVM 单测或无 NDK 开发环境），
 * 则安全捕获 [UnsatisfiedLinkError] / [LinkageError] 并无缝回退到 [DefaultClientCoreAdapter]。
 */
object CompanionAdapterFactory {
    private const val TAG = "CcccCompanion"
    private const val NATIVE_LIB_NAME = "cccc_client_core"
    private const val DB_FILE_NAME = "cccc_client_core.sqlite3"

    data class AdapterResult(
        val adapter: ClientCoreAdapter,
        val usingRustCore: Boolean
    )

    fun create(
        context: Context,
        storage: SharedPreferencesCompanionStorage,
        tokenStore: AndroidSecureTokenStore,
        scope: CoroutineScope,
        onSnapshotChanged: (CompanionSnapshot) -> Unit
    ): AdapterResult {
        val dbFile = File(context.filesDir, DB_FILE_NAME)
        val rustCore = tryOpenNativeCore(
            databasePath = dbFile.absolutePath,
            tokenStore = tokenStore
        )

        if (rustCore != null) {
            Log.i(TAG, "已启用 Rust 共享核心 (crates/cccc-client-core UniFFI)")
            return AdapterResult(
                adapter = RustClientCoreAdapter(
                    core = rustCore,
                    draftPersistence = storage,
                    scope = scope,
                    onSnapshotChanged = onSnapshotChanged
                ),
                usingRustCore = true
            )
        }

        Log.w(TAG, "未检测到 lib$NATIVE_LIB_NAME.so，自动回退至 DefaultClientCoreAdapter")
        val queue = OfflineActionQueue(storage)
        val transport = LanHttpTransport(tokenStore)
        return AdapterResult(
            adapter = DefaultClientCoreAdapter(
                transport = transport,
                tokenStore = tokenStore,
                queue = queue,
                persistedHostsLoader = { storage.loadHosts() },
                persistedHostsSaver = { hosts -> storage.saveHosts(hosts) },
                onSnapshotChanged = onSnapshotChanged
            ),
            usingRustCore = false
        )
    }

    /**
     * 独立的可测试探针函数：任何动态库缺失或初始化失败都安全返回 `null`，绝不崩溃。
     */
    internal fun tryOpenNativeCore(
        databasePath: String,
        tokenStore: ByteSecretStore,
        libraryLoader: (String) -> Unit = { System.loadLibrary(it) },
        coreOpener: (String, KeystoreSecureStoreBridge) -> ClientCoreInterface = { path, store ->
            ClientCore.open(path, store)
        }
    ): ClientCoreInterface? {
        return try {
            libraryLoader(NATIVE_LIB_NAME)
            val bridge = KeystoreSecureStoreBridge(tokenStore)
            coreOpener(databasePath, bridge)
        } catch (err: Throwable) {
            // 明确吞掉 UnsatisfiedLinkError / LinkageError 等本机库缺失异常以触发优雅回退
            runCatching { Log.d(TAG, "原生核心未就绪，使用 Kotlin 回退实现: ${err.javaClass.simpleName}") }
            null
        }
    }
}
