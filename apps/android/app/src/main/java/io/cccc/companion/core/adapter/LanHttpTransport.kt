package io.cccc.companion.core.adapter

import io.cccc.companion.core.model.DevicePairingPayload
import io.cccc.companion.core.model.GroupTranscriptMessage
import io.cccc.companion.core.model.HostRecord
import io.cccc.companion.core.model.IdempotentActionReceipt
import io.cccc.companion.core.model.NeedsYouSummary
import io.cccc.companion.core.model.OfflineAction
import io.cccc.companion.core.model.OfflineActionKind
import io.cccc.companion.core.model.PairingExchangeRequest
import io.cccc.companion.core.model.PairingExchangeResponse
import io.cccc.companion.core.model.PushDeviceRegisterRequest
import io.cccc.companion.core.model.PushPlatform
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.io.IOException
import java.time.Instant
import java.util.concurrent.TimeUnit

class HostRevokedException(val hostId: String, message: String) : IOException(message)
class HostPermissionDeniedException(val hostId: String, message: String) : IOException(message)
class HostUnreachableException(val hostId: String, message: String, cause: Throwable? = null) :
    IOException(message, cause)

/**
 * 真实局域网 / 隧道 HTTP 传输层（字节级对齐 Issue #22 后端 REST 契约）。
 *
 * - 所有 REST 成功响应统一剥离 `{"ok": true, "result": ...}` 外壳（同时兼容无外壳夹具）；
 * - 鉴权请求携带 `Authorization: Bearer dev_...` 及完整 Ed25519 签名头：
 *   `X-CCCC-Device-Id`、`X-CCCC-Device-Timestamp`、`X-CCCC-Device-Signature`；
 * - 严格区分 `401` / 明确 `revoked`（`HostRevokedException`）与普通 `403 scope_denied`
 *   （`HostPermissionDeniedException`），防止只读设备尝试审批时被误标为“已撤销”。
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
            decodeResultEnvelope(body, NeedsYouSummary.serializer())
        }
    }

    /**
     * 按需懒加载单群聊消息：`GET /api/v1/groups/{group_id}/ledger/tail?kind=chat&limit=30`，
     * 解析 `result.events` 并仅保留 `kind == "chat.message"`。
     */
    suspend fun fetchGroupTranscript(
        host: HostRecord,
        groupId: String,
        limit: Int = 30
    ): Result<List<GroupTranscriptMessage>> = withContext(Dispatchers.IO) {
        val path = "/api/v1/groups/$groupId/ledger/tail?kind=chat&limit=$limit"
        executeSignedRequest(host, "GET", path, null) { body ->
            parseLedgerTailMessages(body)
        }
    }

    suspend fun submitAction(
        host: HostRecord,
        action: OfflineAction
    ): Result<IdempotentActionReceipt> = withContext(Dispatchers.IO) {
        val (path, bodyJson) = buildActionRequest(action)
        executeSignedRequest(
            host = host,
            method = "POST",
            pathAndQuery = path,
            bodyJson = bodyJson,
            extraHeaders = mapOf("Idempotency-Key" to action.idempotencyKey)
        ) { body ->
            parseActionReceipt(body, action)
        }
    }

    suspend fun exchangePairing(
        payload: DevicePairingPayload,
        deviceName: String
    ): Result<PairingExchangeResponse> = withContext(Dispatchers.IO) {
        runCatching {
            require(payload.baseUrl.isNotBlank()) { "请填写主机地址（例如 http://192.168.1.10:8848）" }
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
                    signature = proof.signatureBase64,
                    issueDeviceToken = false
                )
            )
            val url = "${payload.baseUrl.trimEnd('/')}/api/v1/devices/pairing/exchange"
            val request = Request.Builder()
                .url(url)
                .post(requestBody.toRequestBody(JSON_MEDIA_TYPE))
                .build()

            client.newCall(request).execute().use { response ->
                val text = response.body?.string().orEmpty()
                if (!response.isSuccessful) {
                    throw IOException("配对失败（HTTP ${response.code}）：${text.take(120)}")
                }
                decodeResultEnvelope(text, PairingExchangeResponse.serializer())
            }
        }
    }

    suspend fun revokeDevice(host: HostRecord): Result<Unit> = withContext(Dispatchers.IO) {
        executeSignedRequest(
            host = host,
            method = "DELETE",
            pathAndQuery = "/api/v1/devices/${host.deviceId}",
            bodyJson = null
        ) { Unit }
    }

    suspend fun registerWakePushToken(
        host: HostRecord,
        fcmToken: String
    ): Result<String?> = withContext(Dispatchers.IO) {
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
            pathAndQuery = "/api/v1/push/devices",
            bodyJson = body
        ) { raw ->
            val result = unwrapResultElement(raw) as? JsonObject
            val pushDevice = (result?.get("push_device") as? JsonObject) ?: result
            pushDevice?.get("push_device_id")?.jsonPrimitive?.contentOrNull
        }
    }

    suspend fun unregisterWakePushDevice(
        host: HostRecord,
        pushDeviceId: String
    ): Result<Unit> = withContext(Dispatchers.IO) {
        executeSignedRequest(
            host = host,
            method = "DELETE",
            pathAndQuery = "/api/v1/push/devices/$pushDeviceId",
            bodyJson = null
        ) { Unit }
    }

    /**
     * 按动作类型分派至 Issue #22 真实后端路径与请求体。
     * 设为 internal 便于单元测试直接验证路由与字段。
     */
    internal fun buildActionRequest(action: OfflineAction): Pair<String, String> {
        val payload = action.actionPayload
        return when (action.kind) {
            OfflineActionKind.APPROVE, OfflineActionKind.REJECT -> {
                val generation = payload["generation"]?.jsonPrimitive?.contentOrNull.orEmpty()
                val requestId = payload["request_id"]?.jsonPrimitive?.contentOrNull
                    ?: action.resolutionEventId.orEmpty()
                val interactionKind = payload["interaction_kind"]?.jsonPrimitive?.contentOrNull
                    ?: "permission"
                val allow = action.kind == OfflineActionKind.APPROVE

                val body = buildJsonObject {
                    put("generation", generation)
                    put("action", interactionKind)
                    put("request_id", requestId)
                    put("allow", allow)
                    put("idempotency_key", action.idempotencyKey)
                }
                "/api/v1/groups/${action.groupId}/actors/${action.actorId}/headless/control" to
                    json.encodeToString(JsonObject.serializer(), body)
            }

            OfflineActionKind.SELECT_OPTION -> {
                val sourceEventId = payload["source_event_id"]?.jsonPrimitive?.contentOrNull
                    ?: action.resolutionEventId.orEmpty()
                val body = buildJsonObject {
                    put("idempotency_key", action.idempotencyKey)
                    put(
                        "answer",
                        buildJsonObject {
                            put("v", 1)
                            put("option_id", action.optionId.orEmpty())
                        }
                    )
                }
                "/api/v1/groups/${action.groupId}/messages/$sourceEventId/reply-request/answer" to
                    json.encodeToString(JsonObject.serializer(), body)
            }

            OfflineActionKind.REPLY -> {
                val replyTo = payload["source_event_id"]?.jsonPrimitive?.contentOrNull
                    ?: action.resolutionEventId?.takeIf { it.isNotBlank() }
                val text = action.text?.takeIf { it.isNotBlank() } ?: "收到"
                if (!replyTo.isNullOrBlank()) {
                    val body = buildJsonObject {
                        put("reply_to", replyTo)
                        put("text", text)
                        put("to", buildJsonArray { add(action.actorId) })
                        put("idempotency_key", action.idempotencyKey)
                    }
                    "/api/v1/groups/${action.groupId}/reply" to
                        json.encodeToString(JsonObject.serializer(), body)
                } else {
                    val body = buildJsonObject {
                        put("text", text)
                        put("to", buildJsonArray { add(action.actorId) })
                        put("idempotency_key", action.idempotencyKey)
                    }
                    "/api/v1/groups/${action.groupId}/send" to
                        json.encodeToString(JsonObject.serializer(), body)
                }
            }

            OfflineActionKind.ACKNOWLEDGE -> {
                val eventId = payload["event_id"]?.jsonPrimitive?.contentOrNull
                    ?: action.resolutionEventId.orEmpty()
                val body = buildJsonObject {
                    put("event_id", eventId)
                }
                "/api/v1/groups/${action.groupId}/inbox/user/read" to
                    json.encodeToString(JsonObject.serializer(), body)
            }
        }
    }

    internal fun parseLedgerTailMessages(raw: String): List<GroupTranscriptMessage> {
        val result = unwrapResultElement(raw) as? JsonObject ?: return emptyList()
        val events = (result["events"] as? JsonArray)
            ?: (result["messages"] as? JsonArray)
            ?: return emptyList()

        return events.mapNotNull { elem ->
            val obj = elem as? JsonObject ?: return@mapNotNull null
            val kind = obj["kind"]?.jsonPrimitive?.contentOrNull
            if (kind != null && kind != "chat.message") return@mapNotNull null

            val data = (obj["data"] as? JsonObject) ?: obj
            val text = data["text"]?.jsonPrimitive?.contentOrNull
                ?: data["content"]?.jsonPrimitive?.contentOrNull
                ?: return@mapNotNull null
            val by = obj["by"]?.jsonPrimitive?.contentOrNull
                ?: data["actor_id"]?.jsonPrimitive?.contentOrNull
                ?: data["sender"]?.jsonPrimitive?.contentOrNull
                ?: "unknown"
            val senderTitle = data["sender_title"]?.jsonPrimitive?.contentOrNull
            val isUser = by.equals("user", ignoreCase = true) ||
                (data["isUser"] as? JsonPrimitive)?.contentOrNull == "true"

            GroupTranscriptMessage(
                id = obj["id"]?.jsonPrimitive?.contentOrNull ?: "${by}_${obj["ts"]}",
                sender = if (isUser) "你" else (senderTitle?.takeIf { it.isNotBlank() } ?: by),
                role = if (isUser) "user" else (data["role"]?.jsonPrimitive?.contentOrNull ?: "peer"),
                content = text,
                timestamp = obj["ts"]?.jsonPrimitive?.contentOrNull
                    ?: obj["timestamp"]?.jsonPrimitive?.contentOrNull
                    ?: Instant.now().toString(),
                isUser = isUser
            )
        }
    }

    private fun parseActionReceipt(raw: String, action: OfflineAction): IdempotentActionReceipt {
        val unwrapped = unwrapResultElement(raw)
        return runCatching {
            json.decodeFromJsonElement(IdempotentActionReceipt.serializer(), unwrapped)
        }.getOrElse {
            IdempotentActionReceipt(
                idempotencyKey = action.idempotencyKey,
                action = action.kind.wireName,
                replayed = false,
                receipt = (unwrapped as? JsonObject) ?: JsonObject(emptyMap()),
                recordedAt = Instant.now().toString()
            )
        }
    }

    internal fun <T> decodeResultEnvelope(
        raw: String,
        deserializer: DeserializationStrategy<T>
    ): T {
        val element = unwrapResultElement(raw)
        return json.decodeFromJsonElement(deserializer, element)
    }

    internal fun unwrapResultElement(raw: String): JsonElement {
        if (raw.isBlank()) return JsonObject(emptyMap())
        val root = json.parseToJsonElement(raw)
        val obj = root as? JsonObject ?: return root
        val okFlag = (obj["ok"] as? JsonPrimitive)?.contentOrNull
        if (okFlag == "false") {
            val errorMsg = obj["error"]?.toString() ?: "请求被主机拒绝"
            throw IOException(errorMsg)
        }
        return obj["result"] ?: root
    }

    internal fun classifyHttpError(hostId: String, statusCode: Int, responseBody: String): IOException {
        val bodyLower = responseBody.lowercase()
        val isExplicitRevoked = bodyLower.contains("revoked") || bodyLower.contains("device_revoked")
        return when {
            statusCode == 401 || (statusCode == 403 && isExplicitRevoked) ->
                HostRevokedException(hostId, "该主机已撤销此设备授权（HTTP $statusCode）")

            statusCode == 403 ->
                HostPermissionDeniedException(hostId, "当前设备权限不足，无法执行此操作（HTTP 403）")

            else ->
                HostUnreachableException(hostId, "主机返回 HTTP $statusCode")
        }
    }

    private fun fetchHostIdentity(baseUrl: String): Pair<String, Long?>? {
        val url = "${baseUrl.trimEnd('/')}/api/v1/host/identity"
        val request = Request.Builder().url(url).get().build()
        return runCatching {
            client.newCall(request).execute().use { resp ->
                if (!resp.isSuccessful) return@use null
                val raw = resp.body?.string().orEmpty()
                val obj = unwrapResultElement(raw) as? JsonObject ?: return@use null
                val hostId = obj["host_id"]?.jsonPrimitive?.contentOrNull?.takeIf { it.isNotBlank() }
                    ?: return@use null
                val serverTime = obj["server_time"]?.jsonPrimitive?.longOrNull
                hostId to serverTime
            }
        }.getOrNull()
    }

    private fun buildSignedRequest(
        host: HostRecord,
        method: String,
        pathAndQuery: String,
        bodyJson: String?,
        timestamp: Long,
        legacyBearerToken: String?,
        extraHeaders: Map<String, String>
    ): Request {
        val proof = tokenStore.signRequest(method, pathAndQuery, timestamp)
        val url = "${host.baseUrl.trimEnd('/')}$pathAndQuery"

        val builder = Request.Builder()
            .url(url)
            .header("X-CCCC-Device-Id", host.deviceId)
            .header("X-CCCC-Device-Timestamp", timestamp.toString())
            .header("X-CCCC-Device-Signature", proof.signatureBase64)

        if (!legacyBearerToken.isNullOrBlank()) {
            builder.header("Authorization", "Bearer $legacyBearerToken")
        }

        extraHeaders.forEach { (k, v) -> builder.header(k, v) }

        when (method.uppercase()) {
            "GET" -> builder.get()
            "DELETE" -> if (bodyJson != null) {
                builder.delete(bodyJson.toRequestBody(JSON_MEDIA_TYPE))
            } else {
                builder.delete()
            }
            "POST" -> builder.post((bodyJson ?: "{}").toRequestBody(JSON_MEDIA_TYPE))
            else -> builder.method(method, bodyJson?.toRequestBody(JSON_MEDIA_TYPE))
        }
        return builder.build()
    }

    private fun <T> executeSignedRequest(
        host: HostRecord,
        method: String,
        pathAndQuery: String,
        bodyJson: String?,
        extraHeaders: Map<String, String> = emptyMap(),
        parser: (String) -> T
    ): Result<T> {
        val legacyBearerToken = tokenStore.loadDeviceToken(host.hostId)?.takeIf { it.isNotBlank() }
        val localTimestamp = Instant.now().epochSecond
        val request = buildSignedRequest(
            host = host,
            method = method,
            pathAndQuery = pathAndQuery,
            bodyJson = bodyJson,
            timestamp = localTimestamp,
            legacyBearerToken = legacyBearerToken,
            extraHeaders = extraHeaders
        )

        return try {
            client.newCall(request).execute().use { response ->
                val raw = response.body?.string().orEmpty()
                if (response.code in 200..299) {
                    return Result.success(parser(raw))
                }
                if (response.code != 401) {
                    return Result.failure(classifyHttpError(host.hostId, response.code, raw))
                }

                // 401 时先查公开主机身份：区分时钟偏差、换主机与真正撤销，避免误清离线队列。
                val identity = fetchHostIdentity(host.baseUrl)
                    ?: return Result.failure(HostUnreachableException(host.hostId, "无法核验主机身份，暂保留本地队列"))
                val (remoteHostId, serverTime) = identity
                if (remoteHostId != host.hostId) {
                    return Result.failure(HostUnreachableException(host.hostId, "当前地址对应的主机身份已变更"))
                }
                if (serverTime != null && kotlin.math.abs(serverTime - localTimestamp) > 60L) {
                    val retriedRequest = buildSignedRequest(
                        host = host,
                        method = method,
                        pathAndQuery = pathAndQuery,
                        bodyJson = bodyJson,
                        timestamp = serverTime,
                        legacyBearerToken = legacyBearerToken,
                        extraHeaders = extraHeaders
                    )
                    client.newCall(retriedRequest).execute().use { retryResp ->
                        val retryRaw = retryResp.body?.string().orEmpty()
                        return if (retryResp.code in 200..299) {
                            Result.success(parser(retryRaw))
                        } else {
                            Result.failure(classifyHttpError(host.hostId, retryResp.code, retryRaw))
                        }
                    }
                }
                Result.failure(classifyHttpError(host.hostId, response.code, raw))
            }
        } catch (e: IOException) {
            Result.failure(HostUnreachableException(host.hostId, "无法连接主机 ${host.label}", e))
        } catch (e: Exception) {
            Result.failure(e)
        }
    }

    companion object {
        private val JSON_MEDIA_TYPE = "application/json; charset=utf-8".toMediaType()
    }
}
