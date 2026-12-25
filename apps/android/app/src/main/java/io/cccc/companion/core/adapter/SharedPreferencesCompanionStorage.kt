package io.cccc.companion.core.adapter

import android.content.Context
import io.cccc.companion.core.model.HostRecord
import io.cccc.companion.core.model.OfflineAction
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

/**
 * 离线队列、草稿与已配对 Host 元数据持久化（不含任何敏感 token）。
 */
class SharedPreferencesCompanionStorage(context: Context) : QueuePersistence {
    private val prefs = context.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }

    override fun loadActions(): List<OfflineAction> {
        val raw = prefs.getString(KEY_ACTIONS, null) ?: return emptyList()
        return OfflineActionQueue.decodeActions(raw)
    }

    override fun saveActions(actions: List<OfflineAction>) {
        prefs.edit().putString(KEY_ACTIONS, OfflineActionQueue.encodeActions(actions)).apply()
    }

    override fun loadDrafts(): Map<String, String> {
        val raw = prefs.getString(KEY_DRAFTS, null) ?: return emptyMap()
        return OfflineActionQueue.decodeDrafts(raw)
    }

    override fun saveDrafts(drafts: Map<String, String>) {
        prefs.edit().putString(KEY_DRAFTS, OfflineActionQueue.encodeDrafts(drafts)).apply()
    }

    fun loadHosts(): List<HostRecord> {
        val raw = prefs.getString(KEY_HOSTS, null) ?: return emptyList()
        return runCatching { json.decodeFromString<List<HostRecord>>(raw) }.getOrDefault(emptyList())
    }

    fun saveHosts(hosts: List<HostRecord>) {
        prefs.edit().putString(KEY_HOSTS, json.encodeToString(hosts)).apply()
    }

    fun isBiometricLockEnabled(): Boolean = prefs.getBoolean(KEY_BIOMETRIC_LOCK, false)

    fun setBiometricLockEnabled(enabled: Boolean) {
        prefs.edit().putBoolean(KEY_BIOMETRIC_LOCK, enabled).apply()
    }

    companion object {
        private const val PREF_NAME = "cccc_companion_state"
        private const val KEY_ACTIONS = "offline_actions_v1"
        private const val KEY_DRAFTS = "drafts_v1"
        private const val KEY_HOSTS = "paired_hosts_v1"
        private const val KEY_BIOMETRIC_LOCK = "biometric_lock_enabled"
    }
}
