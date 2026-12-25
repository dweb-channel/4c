package io.cccc.companion.core.adapter

import io.cccc.companion.core.model.PushWakeEventKind
import io.cccc.companion.core.model.PushWakePayload
import kotlinx.serialization.json.Json

/**
 * Wake-only 推送负载严格解析器（对齐 `PushWakePayload` 的 `#[serde(deny_unknown_fields)]`）。
 *
 * 安全不变量：FCM 通道绝不允许携带消息正文、群标题或成员名。
 * 任何包含未声明敏感字段（如 `body` / `content` / `message` / `summary`）的负载都会被严格拒绝。
 */
object WakePushPayloadParser {
    private val allowedKeys = setOf("host_id", "event_kind")
    private val strictJson = Json {
        ignoreUnknownKeys = false
        isLenient = false
    }

    fun parseMap(data: Map<String, String>): Result<PushWakePayload> = runCatching {
        val unexpectedKeys = data.keys - allowedKeys
        require(unexpectedKeys.isEmpty()) {
            "拒绝非 wake-only 推送负载：包含禁止字段 ${unexpectedKeys.joinToString()}"
        }
        val hostId = data["host_id"]?.trim().orEmpty()
        require(hostId.isNotEmpty()) { "推送负载缺少 host_id" }

        val kindRaw = data["event_kind"]?.trim().orEmpty()
        val eventKind = when (kindRaw) {
            "waiting_reply" -> PushWakeEventKind.WAITING_REPLY
            "waiting_approval" -> PushWakeEventKind.WAITING_APPROVAL
            "member_error" -> PushWakeEventKind.MEMBER_ERROR
            "done_unread" -> PushWakeEventKind.DONE_UNREAD
            else -> throw IllegalArgumentException("不支持的唤醒事件类型：$kindRaw")
        }
        PushWakePayload(hostId = hostId, eventKind = eventKind)
    }

    fun parseJson(raw: String): Result<PushWakePayload> = runCatching {
        val parsed = strictJson.decodeFromString(PushWakePayload.serializer(), raw)
        require(parsed.hostId.isNotBlank()) { "推送负载缺少 host_id" }
        parsed
    }
}
