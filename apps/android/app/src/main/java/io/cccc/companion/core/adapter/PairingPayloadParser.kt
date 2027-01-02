package io.cccc.companion.core.adapter

import io.cccc.companion.core.model.DevicePairingPayload
import io.cccc.companion.core.model.DeviceScope
import kotlinx.serialization.json.Json
import java.net.URI
import java.net.URLDecoder
import java.nio.charset.StandardCharsets
import java.time.Instant

/**
 * 解析并校验来自 QR 码或手动粘贴的配对负载。
 * 同时兼容两种格式：
 * 1. `cccc://pair?host_id=...&pairing_id=...&pairing_code=...&base_url=...&expires_at=...&scopes=read,reply,approve`
 * 2. Phase 0 `PairingSessionResponse` 扩展 JSON（含 `base_url`）
 */
object PairingPayloadParser {
    private val json = Json {
        ignoreUnknownKeys = true
        isLenient = true
    }

    fun parse(raw: String, now: Instant = Instant.now()): Result<DevicePairingPayload> {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) {
            return Result.failure(IllegalArgumentException("配对内容为空"))
        }

        val parsedResult = when {
            trimmed.startsWith("cccc://", ignoreCase = true) -> parseUri(trimmed)
            trimmed.startsWith("{") -> parseJson(trimmed)
            else -> Result.failure(IllegalArgumentException("无法识别的配对码格式，请扫描主机端二维码或粘贴 cccc://pair 链接"))
        }

        return parsedResult.mapCatching { payload ->
            validate(payload, now)
            payload
        }
    }

    private fun parseJson(raw: String): Result<DevicePairingPayload> = runCatching {
        val decoded = json.decodeFromString(DevicePairingPayload.serializer(), raw)
        decoded.copy(
            baseUrl = normalizeHostBaseUrl(decoded.baseUrl),
            lanUrl = normalizeHostBaseUrl(decoded.lanUrl),
            relayUrl = normalizeHostBaseUrl(decoded.relayUrl),
            rawQrPayload = raw
        )
    }

    private fun parseUri(raw: String): Result<DevicePairingPayload> = runCatching {
        val uri = URI(raw)
        require(uri.scheme.equals("cccc", ignoreCase = true)) { "不支持的协议：${uri.scheme}" }
        require(uri.host.equals("pair", ignoreCase = true)) { "不支持的配对路径：${uri.host}" }

        val params = parseQueryParams(uri.rawQuery.orEmpty())
        val pairingId = params["pairing_id"].orEmpty().trim()
        val pairingCode = params["pairing_code"].orEmpty().trim()
        val hostId = params["host_id"].orEmpty().trim()
        val baseUrl = normalizeHostBaseUrl(params["base_url"].orEmpty())
        val lanUrl = normalizeHostBaseUrl(params["lan_url"].orEmpty())
        val relayUrl = normalizeHostBaseUrl(params["relay_url"].orEmpty())
        val hostE2eePublicKey = params["host_e2ee_public_key"].orEmpty().trim()
        val expiresAt = params["expires_at"].orEmpty().trim()
        val label = params["label"].orEmpty().trim().ifEmpty { hostId }
        val hostPublicKey = params["host_public_key"].orEmpty().trim()

        val scopes = params["scopes"]
            ?.split(",")
            ?.mapNotNull { token -> parseScope(token.trim()) }
            ?.distinct()
            ?.takeIf { it.isNotEmpty() }
            ?: listOf(DeviceScope.READ, DeviceScope.REPLY, DeviceScope.APPROVE)

        val allowedGroups = params["allowed_groups"]
            ?.split(",")
            ?.map { it.trim() }
            ?.filter { it.isNotEmpty() }
            ?: emptyList()

        DevicePairingPayload(
            pairingId = pairingId,
            pairingCode = pairingCode,
            hostId = hostId,
            hostPublicKey = hostPublicKey,
            baseUrl = baseUrl,
            lanUrl = lanUrl,
            relayUrl = relayUrl,
            hostE2eePublicKey = hostE2eePublicKey,
            label = label,
            scopes = scopes,
            allowedGroups = allowedGroups,
            expiresAt = expiresAt
        )
    }

    /**
     * 规范化主机/中转地址：去掉空白、浏览器复制带来的 `/ui` 入口后缀及尾部斜杠。
     */
    fun normalizeHostBaseUrl(raw: String): String {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return ""
        val withoutTrailingSlash = trimmed.trimEnd('/')
        val lower = withoutTrailingSlash.lowercase()
        return if (lower.endsWith("/ui")) {
            withoutTrailingSlash.dropLast(3).trimEnd('/')
        } else {
            withoutTrailingSlash
        }
    }

    /**
     * 判断主机地址是否指向本机回环（例如 Host 端在 `localhost` 打开时生成的不可跨设备访问地址）。
     */
    fun isLoopbackHostUrl(raw: String): Boolean {
        val normalized = normalizeHostBaseUrl(raw)
        if (normalized.isEmpty()) return false
        val host = runCatching { URI(normalized).host?.lowercase()?.trim('[', ']') }.getOrNull()
            ?: return false
        return host == "localhost" ||
            host.endsWith(".localhost") ||
            host == "0.0.0.0" ||
            host == "::1" ||
            host.startsWith("127.")
    }

    private fun parseQueryParams(rawQuery: String): Map<String, String> {
        if (rawQuery.isBlank()) return emptyMap()
        return rawQuery.split("&")
            .mapNotNull { segment ->
                val idx = segment.indexOf('=')
                if (idx <= 0) null
                else {
                    val key = URLDecoder.decode(segment.substring(0, idx), StandardCharsets.UTF_8.name())
                    val value = URLDecoder.decode(segment.substring(idx + 1), StandardCharsets.UTF_8.name())
                    key to value
                }
            }
            .toMap()
    }

    private fun parseScope(raw: String): DeviceScope? = when (raw.lowercase()) {
        "read" -> DeviceScope.READ
        "reply" -> DeviceScope.REPLY
        "approve" -> DeviceScope.APPROVE
        else -> null
    }

    private fun validate(payload: DevicePairingPayload, now: Instant) {
        require(payload.hostId.isNotBlank()) { "配对码缺少 host_id" }
        require(payload.pairingId.isNotBlank()) { "配对码缺少 pairing_id" }
        require(payload.pairingCode.isNotBlank()) { "配对码缺少 pairing_code" }
        if (payload.baseUrl.isNotBlank()) {
            require(payload.baseUrl.startsWith("http://") || payload.baseUrl.startsWith("https://")) {
                "主机地址必须以 http:// 或 https:// 开头"
            }
        }
        if (payload.lanUrl.isNotBlank()) {
            require(payload.lanUrl.startsWith("http://") || payload.lanUrl.startsWith("https://")) {
                "局域网地址必须以 http:// 或 https:// 开头"
            }
        }
        require(payload.scopes.isNotEmpty()) { "至少需要授予一项设备权限" }

        if (payload.expiresAt.isNotBlank()) {
            val expires = runCatching { Instant.parse(payload.expiresAt) }.getOrNull()
                ?: throw IllegalArgumentException("配对码过期时间格式无效")
            if (expires.isBefore(now)) {
                throw IllegalArgumentException("配对码已过期，请在主机端重新生成二维码")
            }
        }
    }
}
