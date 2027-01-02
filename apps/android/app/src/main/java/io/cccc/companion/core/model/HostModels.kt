package io.cccc.companion.core.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.Transient

/**
 * 配对设备的最小权限范围（对齐 `cccc_contracts::companion::DeviceScope`）。
 */
@Serializable
enum class DeviceScope(val label: String) {
    @SerialName("read")
    READ("只读查看"),

    @SerialName("reply")
    REPLY("发送回复"),

    @SerialName("approve")
    APPROVE("审批操作")
}

/**
 * 单 Host 隔离连接状态：一台 Host 离线或被撤销绝不影响其他 Host。
 */
@Serializable
enum class HostConnectionState(val label: String) {
    ONLINE("在线"),
    SYNCING("同步中"),
    OFFLINE("离线"),
    REVOKED("已撤销")
}

/**
 * 当前与主机的传输通道（对齐 `cccc_client_core::TransportMode`）。
 */
@Serializable
enum class HostTransportMode(val label: String) {
    @SerialName("direct")
    DIRECT("局域网直连"),

    @SerialName("relay")
    RELAY("加密中转"),

    @SerialName("offline")
    OFFLINE("离线")
}

/**
 * 已配对的远端 Host 记录。
 * 注意：敏感凭据 `device_token` 绝不存放在此模型中，而由 `SecureTokenStore` 隔离加密保管。
 */
@Serializable
data class HostRecord(
    @SerialName("host_id") val hostId: String,
    val label: String,
    @SerialName("base_url") val baseUrl: String,
    @SerialName("device_id") val deviceId: String,
    @SerialName("host_public_key") val hostPublicKey: String = "",
    @SerialName("relay_url") val relayUrl: String? = null,
    @SerialName("e2ee_fingerprint") val e2eeFingerprint: String? = null,
    @SerialName("transport_mode") val transportMode: HostTransportMode = HostTransportMode.DIRECT,
    val scopes: List<DeviceScope> = listOf(DeviceScope.READ, DeviceScope.REPLY, DeviceScope.APPROVE),
    @SerialName("allowed_groups") val allowedGroups: List<String> = emptyList(),
    val state: HostConnectionState = HostConnectionState.ONLINE,
    val lastSyncedAt: String? = null,
    val lastError: String? = null,
    val isDemo: Boolean = false
) {
    fun canApprove(): Boolean =
        state != HostConnectionState.REVOKED && DeviceScope.APPROVE in scopes

    fun canReply(): Boolean =
        state != HostConnectionState.REVOKED && DeviceScope.REPLY in scopes
}

/**
 * QR 扫码解析出的短期配对负载（对齐 `PairingSessionResponse` + 连接地址）。
 */
@Serializable
data class DevicePairingPayload(
    val v: Int = 1,
    @SerialName("pairing_id") val pairingId: String,
    @SerialName("pairing_code") val pairingCode: String,
    @SerialName("host_id") val hostId: String,
    @SerialName("host_public_key") val hostPublicKey: String = "",
    @SerialName("base_url") val baseUrl: String = "",
    @SerialName("lan_url") val lanUrl: String = "",
    @SerialName("relay_url") val relayUrl: String = "",
    @SerialName("host_e2ee_public_key") val hostE2eePublicKey: String = "",
    val label: String = "",
    val scopes: List<DeviceScope> = listOf(DeviceScope.READ, DeviceScope.REPLY, DeviceScope.APPROVE),
    @SerialName("allowed_groups") val allowedGroups: List<String> = emptyList(),
    @SerialName("expires_at") val expiresAt: String,
    @Transient val rawQrPayload: String? = null,
    @Transient val relayAuthToken: String? = null
)

/**
 * 向 Host 换取 per-device token 的请求体（对齐 `PairingExchangeRequest`）。
 */
@Serializable
data class PairingExchangeRequest(
    @SerialName("pairing_id") val pairingId: String,
    @SerialName("pairing_code") val pairingCode: String,
    @SerialName("device_name") val deviceName: String,
    @SerialName("public_key") val publicKey: String,
    val signature: String,
    @SerialName("issue_device_token") val issueDeviceToken: Boolean? = false
)

/**
 * 已配对设备的脱敏视图（对齐 `PairedDeviceView`）。
 */
@Serializable
data class PairedDeviceView(
    @SerialName("device_id") val deviceId: String,
    @SerialName("device_name") val deviceName: String,
    @SerialName("public_key") val publicKey: String,
    val scopes: List<DeviceScope>,
    @SerialName("allowed_groups") val allowedGroups: List<String> = emptyList(),
    @SerialName("paired_at") val pairedAt: String,
    @SerialName("last_seen_at") val lastSeenAt: String? = null,
    @SerialName("revoked_at") val revokedAt: String? = null
)

/**
 * 配对交换成功响应（对齐 `PairingExchangeResponse`）。
 */
@Serializable
data class PairingExchangeResponse(
    @SerialName("host_id") val hostId: String,
    val device: PairedDeviceView,
    @SerialName("device_token") val deviceToken: String = ""
)
