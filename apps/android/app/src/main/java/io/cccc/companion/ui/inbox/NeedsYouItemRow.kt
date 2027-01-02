package io.cccc.companion.ui.inbox

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.Send
import androidx.compose.material.icons.outlined.Mic
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Schedule
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.cccc.companion.R
import io.cccc.companion.core.model.GroupSummary
import io.cccc.companion.core.model.NeedsYouBucket
import io.cccc.companion.core.model.NeedsYouItem
import io.cccc.companion.core.model.NeedsYouKind
import io.cccc.companion.ui.i18n.labelRes
import io.cccc.companion.ui.theme.LocalCompanionColors
import io.cccc.companion.ui.theme.RelativeTimeFormatter

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun NeedsYouItemRow(
    item: NeedsYouItem,
    draft: String,
    onApprove: () -> Unit,
    onReject: () -> Unit,
    onSelectOption: (optionId: String, label: String) -> Unit,
    onReply: (String) -> Unit,
    onAcknowledge: () -> Unit,
    onCancelReplyRequest: () -> Unit,
    onDraftChange: (String) -> Unit,
    onRequestVoiceInput: () -> Unit,
    onOpenDetail: () -> Unit,
    modifier: Modifier = Modifier
) {
    val context = LocalContext.current
    val semantic = LocalCompanionColors.current
    val haptic = LocalHapticFeedback.current
    var inlineReplyExpanded by rememberSaveable(item.stableKey) { mutableStateOf(draft.isNotBlank()) }

    val accentColor = when (item.kind) {
        NeedsYouKind.WAITING_APPROVAL -> semantic.approvalAccent
        NeedsYouKind.WAITING_REPLY -> semantic.replyAccent
        NeedsYouKind.MEMBER_ERROR -> semantic.errorAccent
        NeedsYouKind.DONE_UNREAD -> semantic.doneAccent
    }
    val badgeContainer = when (item.kind) {
        NeedsYouKind.WAITING_APPROVAL -> semantic.approvalContainer
        NeedsYouKind.WAITING_REPLY -> semantic.replyContainer
        NeedsYouKind.MEMBER_ERROR -> semantic.errorContainer
        NeedsYouKind.DONE_UNREAD -> semantic.doneContainer
    }

    Row(
        modifier = modifier
            .fillMaxWidth()
            .clickable(onClick = onOpenDetail)
            .padding(horizontal = 16.dp, vertical = 14.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        // 3dp 语义竖条：一眼区分审批 / 回复 / 异常 / 已完成，无需沉重卡片边框
        Box(
            modifier = Modifier
                .width(3.dp)
                .height(46.dp)
                .clip(RoundedCornerShape(999.dp))
                .background(
                    if (item.bucket == NeedsYouBucket.SETTLED) {
                        MaterialTheme.colorScheme.outline
                    } else {
                        accentColor
                    }
                )
        )

        Column(modifier = Modifier.weight(1f)) {
            // 第一行：状态标签 + Group · Host + 相对时间
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Surface(
                    shape = RoundedCornerShape(6.dp),
                    color = if (item.bucket == NeedsYouBucket.SETTLED) {
                        MaterialTheme.colorScheme.surfaceContainerHigh
                    } else {
                        badgeContainer
                    }
                ) {
                    Text(
                        text = if (item.bucket == NeedsYouBucket.SETTLED) {
                            stringResource(R.string.bucket_settled)
                        } else {
                            stringResource(item.kind.labelRes())
                        },
                        style = MaterialTheme.typography.labelSmall,
                        color = if (item.bucket == NeedsYouBucket.SETTLED) {
                            MaterialTheme.colorScheme.onSurfaceVariant
                        } else {
                            accentColor
                        },
                        modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp)
                    )
                }

                Text(
                    text = "${item.groupTitle.ifBlank { item.groupId }} · ${item.hostName.substringBefore(" · ")}",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )

                Text(
                    text = RelativeTimeFormatter.format(context, item.since),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }

            Spacer(modifier = Modifier.height(6.dp))

            // 第二行：核心单行/双行摘要
            Text(
                text = item.summary,
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis
            )

            Spacer(modifier = Modifier.height(4.dp))

            // 发起成员与离线排队标记
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Text(
                    text = "@${item.actorId}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                if (item.pendingOfflineActionId != null) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(3.dp)
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.Schedule,
                            contentDescription = null,
                            modifier = Modifier.size(13.dp),
                            tint = semantic.offlineDot
                        )
                        Text(
                            text = stringResource(R.string.item_queued_badge),
                            style = MaterialTheme.typography.labelSmall,
                            color = semantic.offlineDot
                        )
                    }
                }
            }

            // 主要动作区：只在待处理分组直接暴露，零额外跳转
            if (item.bucket == NeedsYouBucket.NEEDS_YOU && item.pendingOfflineActionId == null) {
                Spacer(modifier = Modifier.height(10.dp))

                when (item.kind) {
                    NeedsYouKind.WAITING_APPROVAL -> {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Button(
                                onClick = {
                                    haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                    onApprove()
                                },
                                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
                                shape = RoundedCornerShape(10.dp)
                            ) {
                                Icon(Icons.Rounded.Check, contentDescription = null, modifier = Modifier.size(16.dp))
                                Spacer(modifier = Modifier.width(4.dp))
                                Text(stringResource(R.string.item_action_approve))
                            }
                            OutlinedButton(
                                onClick = {
                                    haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                    onReject()
                                },
                                contentPadding = PaddingValues(horizontal = 14.dp, vertical = 8.dp),
                                shape = RoundedCornerShape(10.dp)
                            ) {
                                Icon(Icons.Rounded.Close, contentDescription = null, modifier = Modifier.size(16.dp))
                                Spacer(modifier = Modifier.width(4.dp))
                                Text(stringResource(R.string.item_action_reject))
                            }
                        }
                    }

                    NeedsYouKind.WAITING_REPLY -> {
                        if (item.options.isNotEmpty()) {
                            FlowRow(
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                verticalArrangement = Arrangement.spacedBy(8.dp)
                            ) {
                                item.options.forEach { opt ->
                                    if (opt.recommended) {
                                        FilledTonalButton(
                                            onClick = {
                                                haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                                onSelectOption(opt.id, opt.label)
                                            },
                                            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 7.dp),
                                            shape = RoundedCornerShape(10.dp)
                                        ) {
                                            Text(
                                                text = "${opt.id} · ${opt.label}",
                                                style = MaterialTheme.typography.labelLarge
                                            )
                                        }
                                    } else {
                                        OutlinedButton(
                                            onClick = {
                                                haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                                onSelectOption(opt.id, opt.label)
                                            },
                                            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 7.dp),
                                            shape = RoundedCornerShape(10.dp)
                                        ) {
                                            Text(
                                                text = "${opt.id} · ${opt.label}",
                                                style = MaterialTheme.typography.labelLarge
                                            )
                                        }
                                    }
                                }
                            }
                            Spacer(modifier = Modifier.height(6.dp))
                        }

                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(4.dp)
                        ) {
                            FilledTonalButton(
                                onClick = { inlineReplyExpanded = !inlineReplyExpanded },
                                contentPadding = PaddingValues(horizontal = 14.dp, vertical = 7.dp),
                                shape = RoundedCornerShape(10.dp)
                            ) {
                                Text(
                                    stringResource(
                                        if (inlineReplyExpanded) {
                                            R.string.item_action_hide_reply
                                        } else {
                                            R.string.item_action_quick_reply
                                        }
                                    )
                                )
                            }
                            OutlinedButton(
                                onClick = {
                                    inlineReplyExpanded = true
                                    onRequestVoiceInput()
                                },
                                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 7.dp),
                                shape = RoundedCornerShape(10.dp)
                            ) {
                                Icon(Icons.Outlined.Mic, contentDescription = null, modifier = Modifier.size(16.dp))
                                Spacer(modifier = Modifier.width(4.dp))
                                Text(stringResource(R.string.item_action_voice))
                            }
                            if (!item.resolutionEventId.isNullOrBlank()) {
                                TextButton(
                                    onClick = onCancelReplyRequest,
                                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 7.dp)
                                ) {
                                    Text(stringResource(R.string.item_action_cancel_reply))
                                }
                            }
                        }
                    }

                    NeedsYouKind.MEMBER_ERROR -> {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            FilledTonalButton(
                                onClick = onOpenDetail,
                                colors = ButtonDefaults.filledTonalButtonColors(
                                    containerColor = semantic.errorContainer,
                                    contentColor = semantic.errorAccent
                                ),
                                contentPadding = PaddingValues(horizontal = 14.dp, vertical = 7.dp),
                                shape = RoundedCornerShape(10.dp)
                            ) {
                                Text(stringResource(R.string.item_action_view_context))
                            }
                            OutlinedButton(
                                onClick = { inlineReplyExpanded = !inlineReplyExpanded },
                                contentPadding = PaddingValues(horizontal = 14.dp, vertical = 7.dp),
                                shape = RoundedCornerShape(10.dp)
                            ) {
                                Text(stringResource(R.string.item_action_send_command))
                            }
                        }
                    }

                    NeedsYouKind.DONE_UNREAD -> {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            FilledTonalButton(
                                onClick = {
                                    haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                    onAcknowledge()
                                },
                                contentPadding = PaddingValues(horizontal = 14.dp, vertical = 7.dp),
                                shape = RoundedCornerShape(10.dp)
                            ) {
                                Icon(Icons.Rounded.Check, contentDescription = null, modifier = Modifier.size(16.dp))
                                Spacer(modifier = Modifier.width(4.dp))
                                Text(stringResource(R.string.item_action_acknowledge))
                            }
                            OutlinedButton(
                                onClick = onOpenDetail,
                                contentPadding = PaddingValues(horizontal = 14.dp, vertical = 7.dp),
                                shape = RoundedCornerShape(10.dp)
                            ) {
                                Text(stringResource(R.string.item_action_view_result))
                            }
                        }
                    }
                }

                // 内联回复输入框（草稿实时本地保存）
                AnimatedVisibility(
                    visible = inlineReplyExpanded,
                    enter = expandVertically() + fadeIn(),
                    exit = shrinkVertically() + fadeOut()
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(top = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        OutlinedTextField(
                            value = draft,
                            onValueChange = onDraftChange,
                            modifier = Modifier.weight(1f),
                            placeholder = {
                                Text(stringResource(R.string.item_reply_placeholder, item.actorId))
                            },
                            maxLines = 3,
                            shape = RoundedCornerShape(12.dp),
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
                                if (draft.isNotBlank()) {
                                    haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                    onReply(draft)
                                    inlineReplyExpanded = false
                                }
                            },
                            enabled = draft.isNotBlank()
                        ) {
                            Icon(
                                imageVector = Icons.AutoMirrored.Rounded.Send,
                                contentDescription = stringResource(R.string.common_send),
                                tint = if (draft.isNotBlank()) {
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
    }
}

@Composable
fun WorkingGroupRow(
    group: GroupSummary,
    hostName: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier
) {
    val semantic = LocalCompanionColors.current
    val isActive = group.runningCount > 0
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 14.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.Top
    ) {
        Box(
            modifier = Modifier
                .padding(top = 6.dp)
                .size(9.dp)
                .clip(CircleShape)
                .background(if (isActive) semantic.onlineDot else semantic.offlineDot)
        )
        Column(modifier = Modifier.weight(1f)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = "#${group.title}",
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.weight(1f)
                )
                Text(
                    text = if (isActive) {
                        stringResource(R.string.working_members_running, group.runningCount)
                    } else {
                        stringResource(R.string.working_group_idle)
                    },
                    style = MaterialTheme.typography.labelMedium,
                    fontWeight = FontWeight.Medium,
                    color = if (isActive) semantic.onlineDot else MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            Spacer(modifier = Modifier.height(4.dp))
            if (group.statusNote.isNotBlank()) {
                Text(
                    text = group.statusNote,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                Spacer(modifier = Modifier.height(4.dp))
            }
            val actors = group.activeActors.joinToString(", ")
            val subtitle = if (actors.isNotBlank()) {
                "${hostName.substringBefore(" · ")} · $actors"
            } else {
                "${hostName.substringBefore(" · ")} · ${stringResource(R.string.working_group_tap_to_chat)}"
            }
            Text(
                text = subtitle,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
    }
}
