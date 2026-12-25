package io.cccc.companion.core.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/**
 * 推送平台枚举（对齐 `cccc_contracts::companion::PushPlatform`）。
 */
@Serializable
enum class PushPlatform {
    @SerialName("apns")
    APNS,

    @SerialName("fcm")
    FCM,

    @SerialName("web_push")
    WEB_PUSH
}

/**
 * Wake-only 推送事件分类（对齐 `PushWakeEventKind`）。
 */
@Serializable
enum class PushWakeEventKind {
    @SerialName("waiting_reply")
    WAITING_REPLY,

    @SerialName("waiting_approval")
    WAITING_APPROVAL,

    @SerialName("member_error")
    MEMBER_ERROR,

    @SerialName("done_unread")
    DONE_UNREAD;

    val fallbackTitle: String
        get() = when (this) {
            WAITING_APPROVAL -> "有待审批操作"
            WAITING_REPLY -> "有成员等待回复"
            MEMBER_ERROR -> "有成员遇到异常"
            DONE_UNREAD -> "有任务已完成"
        }
}

/**
 * 严格 Wake-only 推送负载（对齐 `PushWakePayload`）。
 * 仅允许携带 `host_id` 与 `event_kind`，绝不经过 FCM 透传任何消息正文、群标题或成员名。
 */
@Serializable
data class PushWakePayload(
    @SerialName("host_id") val hostId: String,
    @SerialName("event_kind") val eventKind: PushWakeEventKind
)

/**
 * 注册 FCM wake-only token 请求体（对齐 `PushDeviceRegisterRequest`）。
 */
@Serializable
data class PushDeviceRegisterRequest(
    val platform: PushPlatform = PushPlatform.FCM,
    @SerialName("device_token") val deviceToken: String,
    @SerialName("device_id") val deviceId: String? = null,
    val sandbox: Boolean = false
)
