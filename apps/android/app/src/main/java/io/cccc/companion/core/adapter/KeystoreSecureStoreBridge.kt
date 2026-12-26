package io.cccc.companion.core.adapter

import ai.cccc.clientcore.SecureStore
import ai.cccc.clientcore.SecureStoreException

/**
 * 将既有的 Android Keystore AES-256-GCM 凭据存储（[ByteSecretStore]）
 * 桥接为 `#23 crates/cccc-client-core` 所需的 UniFFI [SecureStore] 回调接口。
 *
 * 严格遵循 Rust 核心契约：
 * - key 不存在时 `load` 返回 `null`；
 * - Keystore 锁定、密文损坏或写入失败时抛出 [SecureStoreException.Failed]，避免被误判为密钥丢失。
 */
class KeystoreSecureStoreBridge(
    private val store: ByteSecretStore
) : SecureStore {

    override fun load(name: String): ByteArray? {
        return try {
            store.loadSecretBytes(name)
        } catch (e: Exception) {
            throw SecureStoreException.Failed(e.message ?: "无法读取设备安全存储")
        }
    }

    override fun save(name: String, secret: ByteArray) {
        try {
            store.saveSecretBytes(name, secret)
        } catch (e: Exception) {
            throw SecureStoreException.Failed(e.message ?: "无法写入设备安全存储")
        }
    }

    override fun delete(name: String) {
        try {
            store.deleteSecretBytes(name)
        } catch (e: Exception) {
            throw SecureStoreException.Failed(e.message ?: "无法删除设备安全存储条目")
        }
    }
}
