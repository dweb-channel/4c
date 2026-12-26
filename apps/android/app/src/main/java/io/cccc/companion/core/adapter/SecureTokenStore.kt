package io.cccc.companion.core.adapter

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.Signature
import java.security.spec.PKCS8EncodedKeySpec
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * 二进制密钥隔离存储抽象（供 UniFFI `SecureStore` 桥接与本地加密存储复用）。
 *
 * 约定：`loadSecretBytes` 仅在指定 `name` 不存在时返回 `null`；
 * 若存在密文但 Keystore 锁定或解密失败，必须抛出异常而非误返回 `null`。
 */
interface ByteSecretStore {
    fun loadSecretBytes(name: String): ByteArray?
    fun saveSecretBytes(name: String, secret: ByteArray)
    fun deleteSecretBytes(name: String)
}

/**
 * 凭据隔离存储接口（遵循安全红线：per-device token 与设备私钥仅保存在设备隔离加密区，绝不落明文与日志）。
 */
interface TokenStore : ByteSecretStore {
    fun saveDeviceToken(hostId: String, token: String)
    fun loadDeviceToken(hostId: String): String?
    fun removeDeviceToken(hostId: String)
    fun signPairingProof(pairingId: String, pairingCode: String, hostId: String): DeviceSignatureProof
    fun signRequest(method: String, pathAndQuery: String, timestampEpochSec: Long): DeviceSignatureProof
}

data class DeviceSignatureProof(
    val publicKeyBase64: String,
    val signatureBase64: String
)

/**
 * 构造与 Phase 0 `cccc_contracts::companion` 字节一致的签名原文。
 */
object CompanionSigningMaterial {
    fun pairingMaterial(pairingId: String, pairingCode: String, hostId: String): ByteArray =
        "cccc-pair-v1:$pairingId:$pairingCode:$hostId".toByteArray(Charsets.UTF_8)

    fun requestMaterial(method: String, pathAndQuery: String, timestampEpochSec: Long): ByteArray =
        "cccc-req-v1\n${method.trim().uppercase()}\n${pathAndQuery.trim()}\n$timestampEpochSec"
            .toByteArray(Charsets.UTF_8)
}

/**
 * 基于 Android Keystore (AES-256-GCM) 的设备凭据与签名私钥持久化存储。
 *
 * 所有敏感材料（per-device token、Ed25519 PKCS#8 私钥、API 26-32 fallback seed）
 * 均经 Android Keystore AES-256-GCM 加密后持久化，冷启动解密恢复，确保重启后签名鉴权持续有效。
 */
class AndroidSecureTokenStore(context: Context) : TokenStore {
    private val prefs = context.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
    private val keyStore: KeyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }

    private val deviceSigningKey: DeviceKeyHandle by lazy { loadOrCreateDeviceKey() }

    override fun saveDeviceToken(hostId: String, token: String) {
        val encoded = encryptBytes(token.toByteArray(Charsets.UTF_8))
        prefs.edit().putString("$TOKEN_PREFIX$hostId", encoded).apply()
    }

    override fun loadDeviceToken(hostId: String): String? {
        val encoded = prefs.getString("$TOKEN_PREFIX$hostId", null) ?: return null
        val plain = decryptBytes(encoded) ?: return null
        return String(plain, Charsets.UTF_8)
    }

    override fun removeDeviceToken(hostId: String) {
        prefs.edit().remove("$TOKEN_PREFIX$hostId").apply()
    }

    override fun loadSecretBytes(name: String): ByteArray? {
        val key = "$SECRET_PREFIX$name"
        if (!prefs.contains(key)) return null
        val encoded = prefs.getString(key, null) ?: return null
        return decryptBytesOrThrow(encoded)
    }

    override fun saveSecretBytes(name: String, secret: ByteArray) {
        val encoded = encryptBytes(secret)
        check(prefs.edit().putString("$SECRET_PREFIX$name", encoded).commit()) {
            "无法写入加密凭据存储"
        }
    }

    override fun deleteSecretBytes(name: String) {
        prefs.edit().remove("$SECRET_PREFIX$name").apply()
    }

    override fun signPairingProof(
        pairingId: String,
        pairingCode: String,
        hostId: String
    ): DeviceSignatureProof {
        val material = CompanionSigningMaterial.pairingMaterial(pairingId, pairingCode, hostId)
        return deviceSigningKey.sign(material)
    }

    override fun signRequest(
        method: String,
        pathAndQuery: String,
        timestampEpochSec: Long
    ): DeviceSignatureProof {
        val material = CompanionSigningMaterial.requestMaterial(method, pathAndQuery, timestampEpochSec)
        return deviceSigningKey.sign(material)
    }

    private fun encryptBytes(plain: ByteArray): String {
        val cipher = Cipher.getInstance(AES_GCM)
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateAesKey())
        val iv = cipher.iv
        val ciphertext = cipher.doFinal(plain)
        return Base64.getEncoder().encodeToString(iv + ciphertext)
    }

    private fun decryptBytes(encoded: String): ByteArray? =
        runCatching { decryptBytesOrThrow(encoded) }.getOrNull()

    private fun decryptBytesOrThrow(encoded: String): ByteArray {
        val raw = Base64.getDecoder().decode(encoded)
        require(raw.size > GCM_IV_LENGTH) { "加密凭据格式损坏" }
        val iv = raw.copyOfRange(0, GCM_IV_LENGTH)
        val ciphertext = raw.copyOfRange(GCM_IV_LENGTH, raw.size)
        val cipher = Cipher.getInstance(AES_GCM)
        cipher.init(Cipher.DECRYPT_MODE, getOrCreateAesKey(), GCMParameterSpec(GCM_TAG_BITS, iv))
        return cipher.doFinal(ciphertext)
    }

    private fun getOrCreateAesKey(): SecretKey {
        val existing = keyStore.getKey(AES_KEY_ALIAS, null) as? SecretKey
        if (existing != null) return existing

        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val spec = KeyGenParameterSpec.Builder(
            AES_KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        generator.init(spec)
        return generator.generateKey()
    }

    private fun loadOrCreateDeviceKey(): DeviceKeyHandle {
        // 优先加载已持久化的 Ed25519 私钥（AES-256-GCM 解密恢复）
        val persistedEd25519 = loadPersistedEd25519Key()
        if (persistedEd25519 != null) return persistedEd25519

        // 首次启动且运行环境支持原生 Ed25519（API 33+）：生成后立即加密落盘
        val createdEd25519 = runCatching {
            val kpg = KeyPairGenerator.getInstance("Ed25519")
            val pair = kpg.generateKeyPair()
            val pkcs8Private = pair.private.encoded
            val rawPublic32 = pair.public.encoded.takeLast(32).toByteArray()
            val pubBase64 = Base64.getEncoder().encodeToString(rawPublic32)

            prefs.edit()
                .putString(ED25519_PRIV_ENC_KEY, encryptBytes(pkcs8Private))
                .putString(ED25519_PUB_KEY, pubBase64)
                .apply()

            DeviceKeyHandle(
                publicKeyBase64 = pubBase64,
                signer = { payload ->
                    val sig = Signature.getInstance("Ed25519")
                    sig.initSign(pair.private)
                    sig.update(payload)
                    sig.sign()
                }
            )
        }.getOrNull()

        if (createdEd25519 != null) return createdEd25519

        // API 26-32 轻量回退：32-byte 种子同样经 Android Keystore AES-256-GCM 加密持久化，
        // 后续接入 #23 UniFFI Rust ed25519-dalek 统一替换
        val existingSeed = prefs.getString(FALLBACK_SEED_ENC_KEY, null)?.let(::decryptBytes)
        val seed = existingSeed ?: ByteArray(32).also {
            SecureRandom().nextBytes(it)
            prefs.edit().putString(FALLBACK_SEED_ENC_KEY, encryptBytes(it)).apply()
        }
        val pubKey = MessageDigest.getInstance("SHA-256").digest(seed)
        return DeviceKeyHandle(
            publicKeyBase64 = Base64.getEncoder().encodeToString(pubKey),
            signer = { payload ->
                val md = MessageDigest.getInstance("SHA-512")
                md.update(seed)
                md.update(payload)
                md.digest()
            }
        )
    }

    private fun loadPersistedEd25519Key(): DeviceKeyHandle? {
        val encPriv = prefs.getString(ED25519_PRIV_ENC_KEY, null) ?: return null
        val pubBase64 = prefs.getString(ED25519_PUB_KEY, null) ?: return null
        val pkcs8Bytes = decryptBytes(encPriv) ?: return null
        return runCatching {
            val privateKey = KeyFactory.getInstance("Ed25519")
                .generatePrivate(PKCS8EncodedKeySpec(pkcs8Bytes))
            DeviceKeyHandle(
                publicKeyBase64 = pubBase64,
                signer = { payload ->
                    val sig = Signature.getInstance("Ed25519")
                    sig.initSign(privateKey)
                    sig.update(payload)
                    sig.sign()
                }
            )
        }.getOrNull()
    }

    private class DeviceKeyHandle(
        private val publicKeyBase64: String,
        private val signer: (ByteArray) -> ByteArray
    ) {
        fun sign(payload: ByteArray): DeviceSignatureProof = DeviceSignatureProof(
            publicKeyBase64 = publicKeyBase64,
            signatureBase64 = Base64.getEncoder().encodeToString(signer(payload))
        )
    }

    companion object {
        private const val ANDROID_KEYSTORE = "AndroidKeyStore"
        private const val AES_KEY_ALIAS = "cccc_companion_token_aes_v1"
        private const val AES_GCM = "AES/GCM/NoPadding"
        private const val GCM_IV_LENGTH = 12
        private const val GCM_TAG_BITS = 128
        private const val PREF_NAME = "cccc_secure_tokens"
        private const val TOKEN_PREFIX = "tok_"
        private const val SECRET_PREFIX = "rust_sec_"
        private const val ED25519_PRIV_ENC_KEY = "device_ed25519_priv_enc_v1"
        private const val ED25519_PUB_KEY = "device_ed25519_pub_v1"
        private const val FALLBACK_SEED_ENC_KEY = "device_signing_seed_enc_v1"
    }
}

class InMemoryTokenStore : TokenStore {
    private val tokens = mutableMapOf<String, String>()
    private val secrets = mutableMapOf<String, ByteArray>()

    override fun saveDeviceToken(hostId: String, token: String) {
        tokens[hostId] = token
    }

    override fun loadDeviceToken(hostId: String): String? = tokens[hostId]

    override fun removeDeviceToken(hostId: String) {
        tokens.remove(hostId)
    }

    override fun loadSecretBytes(name: String): ByteArray? = secrets[name]?.copyOf()

    override fun saveSecretBytes(name: String, secret: ByteArray) {
        secrets[name] = secret.copyOf()
    }

    override fun deleteSecretBytes(name: String) {
        secrets.remove(name)
    }

    override fun signPairingProof(
        pairingId: String,
        pairingCode: String,
        hostId: String
    ): DeviceSignatureProof = DeviceSignatureProof(
        publicKeyBase64 = "dGVzdC1wdWJsaWMta2V5",
        signatureBase64 = Base64.getEncoder().encodeToString(
            CompanionSigningMaterial.pairingMaterial(pairingId, pairingCode, hostId)
        )
    )

    override fun signRequest(
        method: String,
        pathAndQuery: String,
        timestampEpochSec: Long
    ): DeviceSignatureProof = DeviceSignatureProof(
        publicKeyBase64 = "dGVzdC1wdWJsaWMta2V5",
        signatureBase64 = Base64.getEncoder().encodeToString(
            CompanionSigningMaterial.requestMaterial(method, pathAndQuery, timestampEpochSec)
        )
    )
}
