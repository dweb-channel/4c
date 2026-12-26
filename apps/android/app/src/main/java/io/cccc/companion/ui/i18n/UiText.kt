package io.cccc.companion.ui.i18n

import android.content.Context
import androidx.annotation.StringRes
import io.cccc.companion.R
import io.cccc.companion.core.model.DeviceScope
import io.cccc.companion.core.model.HostConnectionState
import io.cccc.companion.core.model.HostTransportMode
import io.cccc.companion.core.model.NeedsYouBucket
import io.cccc.companion.core.model.NeedsYouKind
import io.cccc.companion.core.model.PushWakeEventKind

/**
 * 面向 ViewModel 的轻量本地化文本封装：ViewModel 仅发射资源 ID 与参数，由 UI 层的当前语言 Context 解析。
 */
sealed class UiText {
    data class Dynamic(val value: String) : UiText()
    class Resource(@StringRes val resId: Int, vararg val args: Any) : UiText()

    fun resolve(context: Context): String = when (this) {
        is Dynamic -> value
        is Resource -> if (args.isEmpty()) context.getString(resId) else context.getString(resId, *args)
    }
}

@StringRes
fun NeedsYouBucket.labelRes(): Int = when (this) {
    NeedsYouBucket.NEEDS_YOU -> R.string.bucket_needs_you
    NeedsYouBucket.WORKING -> R.string.bucket_working
    NeedsYouBucket.SETTLED -> R.string.bucket_settled
}

@StringRes
fun NeedsYouKind.labelRes(): Int = when (this) {
    NeedsYouKind.WAITING_APPROVAL -> R.string.kind_waiting_approval
    NeedsYouKind.WAITING_REPLY -> R.string.kind_waiting_reply
    NeedsYouKind.MEMBER_ERROR -> R.string.kind_member_error
    NeedsYouKind.DONE_UNREAD -> R.string.kind_done_unread
}

@StringRes
fun DeviceScope.labelRes(): Int = when (this) {
    DeviceScope.READ -> R.string.scope_read
    DeviceScope.REPLY -> R.string.scope_reply
    DeviceScope.APPROVE -> R.string.scope_approve
}

@StringRes
fun HostConnectionState.labelRes(): Int = when (this) {
    HostConnectionState.ONLINE -> R.string.host_state_online
    HostConnectionState.SYNCING -> R.string.host_state_syncing
    HostConnectionState.OFFLINE -> R.string.host_state_offline
    HostConnectionState.REVOKED -> R.string.host_state_revoked
}

@StringRes
fun HostTransportMode.labelRes(): Int = when (this) {
    HostTransportMode.DIRECT -> R.string.transport_direct
    HostTransportMode.RELAY -> R.string.transport_relay
    HostTransportMode.OFFLINE -> R.string.transport_offline
}

@StringRes
fun PushWakeEventKind.fallbackTitleRes(): Int = when (this) {
    PushWakeEventKind.WAITING_APPROVAL -> R.string.wake_title_approval
    PushWakeEventKind.WAITING_REPLY -> R.string.wake_title_reply
    PushWakeEventKind.MEMBER_ERROR -> R.string.wake_title_error
    PushWakeEventKind.DONE_UNREAD -> R.string.wake_title_done
}
