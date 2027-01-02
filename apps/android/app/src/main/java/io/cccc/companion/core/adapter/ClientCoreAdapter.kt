package io.cccc.companion.core.adapter

import io.cccc.companion.core.model.CompanionSnapshot
import io.cccc.companion.core.model.DevicePairingPayload
import io.cccc.companion.core.model.FlushReport
import io.cccc.companion.core.model.GroupTranscriptMessage
import io.cccc.companion.core.model.HostRecord
import io.cccc.companion.core.model.IdempotentActionReceipt
import io.cccc.companion.core.model.OfflineAction
import kotlinx.coroutines.flow.StateFlow

/**
 * 伴侣客户端核心协议边界。
 *
 * 当前由 `DefaultClientCoreAdapter`（真实 LAN HTTP + 本地幂等队列 + 演示数据源）实现；
 * 当 `#23 crates/cccc-client-core` 产出 UniFFI Kotlin 绑定后，只需新增 `UniFfiClientCoreAdapter`
 * 实现本接口并替换依赖注入入口，所有 Compose 界面与 ViewModel 零改动。
 */
interface ClientCoreAdapter {
    /** 跨 Host 聚合快照流（UI 层唯一状态来源）。 */
    val snapshot: StateFlow<CompanionSnapshot>

    /** 刷新所有未撤销 Host 的轻量 NeedsYou 聚合摘要。 */
    suspend fun refreshAll()

    /** 仅刷新指定 Host（用于 FCM wake-only 唤醒或单 Host 重试）。 */
    suspend fun refreshHost(hostId: String)

    /** 按需懒加载单群聊详情，绝不提前预拉全量逐字稿。 */
    suspend fun fetchGroupTranscript(
        hostId: String,
        groupId: String
    ): Result<List<GroupTranscriptMessage>>

    /**
     * 提交用户操作（审批 / 拒绝 / 选项点选 / 文字或语音回复 / 确认已读）。
     * - 在线且目标 Host 可用时立即带 `idempotencyKey` 提交；
     * - 离线或目标 Host 暂时不可达时自动落入本地幂等队列，恢复后自动重放；
     * - 若目标 Host 已被撤销，立即返回失败并隔离，不影响其他 Host。
     */
    suspend fun submitAction(action: OfflineAction): Result<IdempotentActionReceipt>

    /** 尝试冲刷本地离线幂等队列。 */
    suspend fun flushOfflineQueue(): FlushReport

    /** 取消一条仍在等待回复的请求，将其从待处理清单移除。 */
    suspend fun cancelReplyRequest(
        hostId: String,
        groupId: String,
        sourceEventId: String
    ): Result<Unit> = Result.failure(UnsupportedOperationException("当前模式暂不支持取消回复请求"))

    /** 向指定群组发送一条新消息（默认发给 `@foreman`）。 */
    suspend fun sendGroupMessage(
        hostId: String,
        groupId: String,
        text: String,
        to: List<String> = listOf("@foreman")
    ): Result<IdempotentActionReceipt> = submitAction(
        OfflineAction(
            hostId = hostId,
            groupId = groupId,
            actorId = to.firstOrNull().orEmpty().ifBlank { "@foreman" },
            itemKey = "group::$hostId::$groupId",
            kind = io.cccc.companion.core.model.OfflineActionKind.REPLY,
            text = text,
            createdAt = java.time.Instant.now().toString()
        )
    )

    /** 使用扫码或粘贴的配对负载执行 Ed25519 密钥交换并加密保存 per-device token。 */
    suspend fun pairHost(
        payload: DevicePairingPayload,
        deviceName: String
    ): Result<HostRecord>

    /** 撤销并隔离单个 Host（尝试远端吊销 + 清除本地 token），绝不影响其他 Host。 */
    suspend fun revokeHost(hostId: String): Result<Unit>

    /** 从列表移除已撤销或不再使用的 Host。 */
    suspend fun removeHost(hostId: String)

    /** 切换单个 Host 的离线演练状态（仅用于验证单 Host 离线隔离）。 */
    suspend fun toggleHostOfflineSimulation(hostId: String)

    /** 切换全局离线模拟（便于验证离线草稿与幂等队列）。 */
    suspend fun setGlobalOfflineSimulation(offline: Boolean)

    /** 保存单条目未发送的草稿文本。 */
    fun saveDraft(itemKey: String, text: String)

    /** 清除单条目草稿。 */
    fun clearDraft(itemKey: String)

    /** 注册 FCM wake-only 推送设备令牌。 */
    suspend fun registerWakePushToken(hostId: String, fcmToken: String): Result<Unit>

    /** 更新单个 Host 的远程中转地址与可选访问口令（传 null 关闭中转）。 */
    suspend fun setHostRelay(
        hostId: String,
        relayUrl: String?,
        relayAuthToken: String?
    ): Result<Unit> = Result.failure(UnsupportedOperationException("当前模式暂不支持修改远程中转"))

    /** 应用回到前台时启动后台实时事件跟进（默认空实现，供 Rust ClientCore 覆盖）。 */
    fun onAppForeground() {}

    /** 应用退到后台时断开实时连接并保留待发离线队列（默认空实现）。 */
    fun onAppBackground() {}
}
