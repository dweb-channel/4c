package io.cccc.companion.core.adapter

import io.cccc.companion.core.model.DevicePairingPayload
import io.cccc.companion.core.model.GroupTranscriptMessage
import io.cccc.companion.core.model.HostRecord
import io.cccc.companion.core.model.IdempotentActionReceipt
import io.cccc.companion.core.model.NeedsYouSummary
import io.cccc.companion.core.model.OfflineAction
import io.cccc.companion.core.model.PairingExchangeRequest
import io.cccc.companion.core.model.PairingExchangeResponse
import io.cccc.companion.core.model.PushDeviceRegisterRequest
import io.cccc.companion.core.model.PushPlatform
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.io.IOException
import java.time.Instant
import java.util.concurrent.TimeUnit

class HostRevokedException(val hostId: String, message: String) : IOException(message)
class HostUnreachableException(val hostId: String, message: String, cause: Throwable? = null) :
    IOException(message, cause)

/**
 * 真实局域网 / 隧道 HTTP 传输层。
 * 对齐 Phase 0 (Issue #22) Companion REST API，所有请求附加 per-device Bearer token
 * 与规范请求签名头，单 Host 401/403 或超时异常均精确隔离。
 */
class LanHttpTransport(
    private val tokenStore: TokenStore,
    private val client: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(6, TimeUnit.SECONDS)
        .readTimeout(10, TimeUnit.SECONDS)
        .writeTimeout(10, TimeUnit.SECONDS)
        .build()
) {
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }

    suspend fun fetchNeedsYou(host: HostRecord): Result<NeedsYouSummary> = withContext(Dispatchers.IO) {
        executeSignedRequest(host, "GET", "/api/v1/needs-you", null) { body ->
            json.decodeFromString(NeedsYouSummary.serializer(), body)
        }
    }

    suspend fun fetchGroupTranscript(
        host: HostRecord,
        groupId: String,
        limit: Int = 30
    ): Result<List<GroupTranscriptMessage>> = withContext(Dispatchers.IO) {
        val path = "/api/v1/groups/$groupId/messages?limit=$limit"
        executeSignedRequest(host, "GET", path, null) { body ->
            val envelope = json.decodeFromString(TranscriptEnvelope.serializer(), body)
            envelope.messages
        }
    }

    suspend fun submitAction(
        host: HostRecord,
        action: OfflineAction
    ): Result<IdempotentActionReceipt> = withContext(Dispatchers.IO) {
        val payload = json.encodeToString(
            CompanionActionRequest(
                idempotencyKey = action.idempotencyKey,
                groupId = action.groupId,
                actorId = action.actorId,
                action = action.kind.wireName,
                text = action.text,
                optionId = action.optionId,
                resolutionEventId = action.resolutionEventId
            )
        )
        executeSignedRequest(
            host = host,
            method = "POST",
            pathAndQuery = "/api/v1/companion/actions",
            bodyJson = payload,
            extraHeaders = mapOf("Idempotency-Key" to action.idempotencyKey)
        ) { body ->
            json.decodeFromString(IdempotentActionReceipt.serializer(), body)
        }
    }

    suspend fun exchangePairing(
        payload: DevicePairingPayload,
        deviceName: String
    ): Result<PairingExchangeResponse> = withContext(Dispatchers.IO) {
        runCatching {
            val proof = tokenStore.signPairingProof(
                pairingId = payload.pairingId,
                pairingCode = payload.pairingCode,
                hostId = payload.hostId
            )
            val requestBody = json.encodeToString(
                PairingExchangeRequest(
                    pairingId = payload.pairingId,
                    pairingCode = payload.pairingCode,
                    deviceName = deviceName,
                    publicKey = proof.publicKeyBase64,
                    signature = proof.signatureBase64
                )
            )
            val url = "${payload.baseUrl.trimEnd('/')}/api/v1/companion/pair/exchange"
            val request = Request.Builder()
                .url(url)
                .post(requestBody.toRequestBody(JSON_MEDIA_TYPE))
                .build()

            client.newCall(request).execute().use { response ->
                val text = response.body?.string().orEmpty()
                if (!response.isSuccessful) {
                    throw IOException("配对失败（HTTP ${response.code}）：${text.take(120)}")
                }
                json.decodeFromString(PairingExchangeResponse.serializer(), text)
            }
        }
    }

    suspend fun revokeDevice(host: HostRecord): Result<Unit> = withContext(Dispatchers.IO) {
        executeSignedRequest(
            host = host,
            method = "POST",
            pathAndQuery = "/api/v1/companion/devices/${host.deviceId}/revoke",
            bodyJson = "{}"
        ) { Unit }
    }

    suspend fun registerWakePushToken(
        host: HostRecord,
        fcmToken: String
    ): Result<Unit> = withContext(Dispatchers.IO) {
        val body = json.encodeToString(
            PushDeviceRegisterRequest(
                platform = PushPlatform.FCM,
                deviceToken = fcmToken,
                deviceId = host.deviceId,
                sandbox = false
            )
        )
        executeSignedRequest(
            host = host,
            method = "POST",
            pathAndQuery = "/api/v1/companion/push/register",
            bodyJson = body
        ) { Unit }
    }

    private fun <T> executeSignedRequest(
        host: HostRecord,
        method: String,
        pathAndQuery: String,
        bodyJson: String?,
        extraHeaders: Map<String, String> = emptyMap(),
        parser: (String) -> T
    ): Result<T> {
        val token = tokenStore.loadDeviceToken(host.hostId)
            ?: return Result.failure(HostRevokedException(host.hostId, "本地设备凭据不存在，请重新配对"))

        val timestamp = Instant.now().epochSecond
        val proof = tokenStore.signRequest(method, pathAndQuery, timestamp)
        val url = "${host.baseUrl.trimEnd('/')}$pathAndQuery"

        val builder = Request.Builder()
            .url(url)
            .header("Authorization", "Bearer $token")
            .header("X-CCCC-Device-Id", host.deviceId)
            .header("X-CCCC-Timestamp", timestamp.toString())
            .header("X-CCCC-Signature", proof.signatureBase64)

        extraHeaders.forEach { (k, v) -> builder.header(k, v) }

        when (method.uppercase()) {
            "GET" -> builder.get()
            "POST" -> builder.post((bodyJson ?: "{}").toRequestBody(JSON_MEDIA_TYPE))
            else -> builder.method(method, bodyJson?.toRequestBody(JSON_MEDIA_TYPE))
        }

        return try {
            client.newCall(builder.build()).execute().use { response ->
                val raw = response.body?.string().orEmpty()
                when (response.code) {
                    in 200..299 -> Result.success(parser(raw))
                    401, 403 -> Result.failure(
                        HostRevokedException(host.hostId, "该主机已撤销此设备授权（HTTP ${response.code}）")
                    )
                    else -> Result.failure(
                        HostUnreachableException(host.hostId, "主机返回 HTTP ${response.code}")
                    )
                }
            }
        } catch (e: IOException) {
            Result.failure(HostUnreachableException(host.hostId, "无法连接主机 ${host.label}", e))
        } catch (e: Exception) {
            Result.failure(e)
        }
    }

    @Serializable
    private data class TranscriptEnvelope(
        val messages: List<GroupTranscriptMessage> = emptyList()
    )

    @Serializable
    private data class CompanionActionRequest(
        @SerialName("idempotency_key") val idempotencyKey: String,
        @SerialName("group_id") val groupId: String,
        @SerialName("actor_id") val actorId: String,
        val action: String,
        val text: String? = null,
        @SerialName("option_id") val optionId: String? = null,
        @SerialName("resolution_event_id") val resolutionEventId: String? = null
    )

    companion object {
        private val JSON_MEDIA_TYPE = "application/json; charset=utf-8".toMediaType()
    }
}
