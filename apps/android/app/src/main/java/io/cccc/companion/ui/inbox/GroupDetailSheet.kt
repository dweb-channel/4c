package io.cccc.companion.ui.inbox

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.Send
import androidx.compose.material.icons.outlined.Mic
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import io.cccc.companion.R
import io.cccc.companion.core.model.GroupTranscriptMessage
import io.cccc.companion.core.model.NeedsYouBucket
import io.cccc.companion.core.model.NeedsYouItem
import io.cccc.companion.core.model.NeedsYouKind
import io.cccc.companion.ui.DetailSheetState
import io.cccc.companion.ui.theme.RelativeTimeFormatter

/**
 * 按需懒加载的单群聊详情抽屉：仅在用户点击具体 NeedsYou 条目时拉取该群最近上下文，
 * 不把伴侣客户端做成常驻全量聊天软件。
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GroupDetailSheet(
    detailState: DetailSheetState,
    draft: String,
    sending: Boolean,
    onDismiss: () -> Unit,
    onRefresh: () -> Unit,
    onDraftChange: (String) -> Unit,
    onReply: (NeedsYouItem, String) -> Unit,
    onSendGroupMessage: (hostId: String, groupId: String, text: String) -> Unit,
    onApprove: (NeedsYouItem) -> Unit,
    onReject: (NeedsYouItem) -> Unit,
    onRequestVoiceInput: () -> Unit
) {
    val item = detailState.item
    val group = detailState.group
    if (item == null && group == null) return

    val context = LocalContext.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val hostId = item?.hostId ?: group!!.hostId
    val groupId = item?.groupId ?: group!!.groupId
    val groupTitle = item?.groupTitle?.ifBlank { item.groupId }
        ?: group!!.title.ifBlank { group.groupId }
    val hostLabel = detailState.hostName.ifBlank { item?.hostName.orEmpty() }.ifBlank { hostId }
    val subtitle = if (item != null) {
        "$hostLabel · @${item.actorId}"
    } else {
        "$hostLabel · @foreman"
    }
    val canSend = draft.isNotBlank() && !sending
    val replyTarget = item?.actorId ?: "foreman"

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = MaterialTheme.colorScheme.surface
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .padding(horizontal = 16.dp)
        ) {
            // 标题区 + 刷新按钮
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "#$groupTitle",
                        style = MaterialTheme.typography.titleMedium
                    )
                    Spacer(modifier = Modifier.height(2.dp))
                    Text(
                        text = subtitle,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
                IconButton(onClick = onRefresh, enabled = !detailState.isLoading) {
                    Icon(
                        imageVector = Icons.Outlined.Refresh,
                        contentDescription = stringResource(R.string.common_refresh)
                    )
                }
            }

            Spacer(modifier = Modifier.height(12.dp))
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant, thickness = 0.5.dp)

            // 懒加载消息区
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 160.dp, max = 380.dp)
            ) {
                when {
                    detailState.isLoading -> {
                        CircularProgressIndicator(
                            modifier = Modifier
                                .align(Alignment.Center)
                                .size(28.dp),
                            strokeWidth = 2.5.dp
                        )
                    }

                    detailState.error != null -> {
                        Text(
                            text = detailState.error.resolve(context),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.error,
                            modifier = Modifier
                                .align(Alignment.Center)
                                .padding(16.dp)
                        )
                    }

                    detailState.messages.isEmpty() -> {
                        Text(
                            text = stringResource(R.string.detail_empty_messages),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier
                                .align(Alignment.Center)
                                .padding(16.dp)
                        )
                    }

                    else -> {
                        LazyColumn(
                            contentPadding = PaddingValues(vertical = 12.dp),
                            verticalArrangement = Arrangement.spacedBy(10.dp)
                        ) {
                            items(detailState.messages, key = { it.id }) { msg ->
                                TranscriptBubble(msg)
                            }
                        }
                    }
                }
            }

            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant, thickness = 0.5.dp)
            Spacer(modifier = Modifier.height(10.dp))

            // 若是待审批条目，在详情底部保留直达按钮
            if (item != null &&
                item.kind == NeedsYouKind.WAITING_APPROVAL &&
                item.bucket == NeedsYouBucket.NEEDS_YOU
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Button(
                        onClick = {
                            onApprove(item)
                            onDismiss()
                        },
                        modifier = Modifier.weight(1f),
                        shape = RoundedCornerShape(12.dp)
                    ) {
                        Icon(Icons.Rounded.Check, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(modifier = Modifier.width(4.dp))
                        Text(stringResource(R.string.item_action_approve))
                    }
                    OutlinedButton(
                        onClick = {
                            onReject(item)
                            onDismiss()
                        },
                        modifier = Modifier.weight(1f),
                        shape = RoundedCornerShape(12.dp)
                    ) {
                        Icon(Icons.Rounded.Close, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(modifier = Modifier.width(4.dp))
                        Text(stringResource(R.string.item_action_reject))
                    }
                }
                Spacer(modifier = Modifier.height(10.dp))
            }

            // 底部回复 / 发消息栏（文字 + 语音）
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(bottom = 14.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                OutlinedTextField(
                    value = draft,
                    onValueChange = onDraftChange,
                    modifier = Modifier.weight(1f),
                    placeholder = {
                        Text(stringResource(R.string.item_reply_placeholder, replyTarget))
                    },
                    maxLines = 3,
                    shape = RoundedCornerShape(14.dp),
                    trailingIcon = {
                        IconButton(onClick = onRequestVoiceInput) {
                            Icon(
                                Icons.Outlined.Mic,
                                contentDescription = stringResource(R.string.item_cd_voice_input)
                            )
                        }
                    }
                )
                IconButton(
                    onClick = {
                        if (canSend) {
                            if (item != null) {
                                onReply(item, draft)
                            } else {
                                onSendGroupMessage(hostId, groupId, draft)
                            }
                        }
                    },
                    enabled = canSend
                ) {
                    Icon(
                        imageVector = Icons.AutoMirrored.Rounded.Send,
                        contentDescription = stringResource(R.string.common_send),
                        tint = if (canSend) {
                            MaterialTheme.colorScheme.primary
                        } else {
                            MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.4f)
                        }
                    )
                }
            }
        }
    }
}

@Composable
private fun TranscriptBubble(message: GroupTranscriptMessage) {
    val context = LocalContext.current
    val containerColor = if (message.isUser) {
        MaterialTheme.colorScheme.primaryContainer
    } else {
        MaterialTheme.colorScheme.surfaceContainerLow
    }
    Column(
        modifier = Modifier.fillMaxWidth(),
        horizontalAlignment = if (message.isUser) Alignment.End else Alignment.Start
    ) {
        Row(
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                text = message.sender,
                style = MaterialTheme.typography.labelMedium,
                fontWeight = FontWeight.Medium,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            Text(
                text = RelativeTimeFormatter.format(context, message.timestamp),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
        Spacer(modifier = Modifier.height(4.dp))
        Surface(
            color = containerColor,
            shape = RoundedCornerShape(12.dp)
        ) {
            Text(
                text = message.content,
                style = MaterialTheme.typography.bodyMedium,
                color = if (message.isUser) {
                    MaterialTheme.colorScheme.onPrimaryContainer
                } else {
                    MaterialTheme.colorScheme.onSurface
                },
                modifier = Modifier.padding(horizontal = 12.dp, vertical = 9.dp)
            )
        }
    }
}
