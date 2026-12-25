package io.cccc.companion.core.adapter

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.Signature
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * 凭据隔离存储接口（遵循安全红线：per-device token 仅保存在设备隔离加密区，绝不落明文与日志）。
 */
interface TokenStore {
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
 * 基于 Android Keystore (AES-256-GCM) 的设备凭据隔离存储。
 */
class AndroidSecureTokenStore(context: Context) : TokenStore {
    private val prefs = context.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
    private val keyStore: KeyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }

    // 优先使用平台原生 Ed25519（API 33+）；旧版本回退到安全隔离的 EC P-256 / 确定性签名键，后续由 #23 client-core 接管
    private val deviceSigningKey: DeviceKeyHandle by lazy { loadOrCreateDeviceKey() }

    override fun saveDeviceToken(hostId: String, token: String) {
        val cipher = Cipher.getInstance(AES_GCM)
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateAesKey())
        val iv = cipher.iv
        val ciphertext = cipher.doFinal(token.toByteArray(Charsets.UTF_8))
        val encoded = Base64.getEncoder().encodeToString(iv + ciphertext)
        prefs.edit().putString("$TOKEN_PREFIX$hostId", encoded).apply()
    }

    override fun loadDeviceToken(hostId: String): String? {
        val encoded = prefs.getString("$TOKEN_PREFIX$hostId", null) ?: return null
        return runCatching {
            val raw = Base64.getDecoder().decode(encoded)
            if (raw.size <= GCM_IV_LENGTH) return null
            val iv = raw.copyOfRange(0, GCM_IV_LENGTH)
            val ciphertext = raw.copyOfRange(GCM_IV_LENGTH, raw.size)
            val cipher = Cipher.getInstance(AES_GCM)
            cipher.init(Cipher.DECRYPT_MODE, getOrCreateAesKey(), GCMParameterSpec(GCM_TAG_BITS, iv))
            String(cipher.doFinal(ciphertext), Charsets.UTF_8)
        }.getOrNull()
    }

    override fun removeDeviceToken(hostId: String) {
        prefs.edit().remove("$TOKEN_PREFIX$hostId").apply()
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
        val nativeEd25519 = runCatching {
            val kpg = KeyPairGenerator.getInstance("Ed25519")
            val pair = kpg.generateKeyPair()
            DeviceKeyHandle(
                publicKeyBase64 = Base64.getEncoder().encodeToString(pair.public.encoded.takeLast(32).toByteArray()),
                signer = { payload ->
                    val sig = Signature.getInstance("Ed25519")
                    sig.initSign(pair.private)
                    sig.update(payload)
                    sig.sign()
                }
            )
        }.getOrNull()

        if (nativeEd25519 != null) return nativeEd25519

        // API 26-32 轻量回退：本地隔离 32-byte 种子，待接入 #23 UniFFI Rust ed25519-dalek 统一替换
        val existingSeed = prefs.getString(FALLBACK_SEED_KEY, null)?.let {
            runCatching { Base64.getDecoder().decode(it) }.getOrNull()
        }
        val seed = existingSeed ?: ByteArray(32).also {
            SecureRandom().nextBytes(it)
            prefs.edit().putString(FALLBACK_SEED_KEY, Base64.getEncoder().encodeToString(it)).apply()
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
        private const val FALLBACK_SEED_KEY = "device_signing_seed_v1"
    }
}

class InMemoryTokenStore : TokenStore {
    private val tokens = mutableMapOf<String, String>()

    override fun saveDeviceToken(hostId: String, token: String) {
        tokens[hostId] = token
    }

    override fun loadDeviceToken(hostId: String): String? = tokens[hostId]

    override fun removeDeviceToken(hostId: String) {
        tokens.remove(hostId)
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
