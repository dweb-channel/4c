package io.cccc.companion.ui.inbox

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.Dns
import androidx.compose.material.icons.outlined.QrCodeScanner
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.rounded.CheckCircleOutline
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.cccc.companion.R
import io.cccc.companion.core.model.GroupSummary
import io.cccc.companion.core.model.HostConnectionState
import io.cccc.companion.core.model.NeedsYouBucket
import io.cccc.companion.core.model.NeedsYouItem
import io.cccc.companion.ui.InboxUiState
import io.cccc.companion.ui.i18n.labelRes
import io.cccc.companion.ui.theme.LocalCompanionColors

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun InboxScreen(
    state: InboxUiState,
    snackbarHostState: SnackbarHostState,
    onSelectBucket: (NeedsYouBucket) -> Unit,
    onSelectHost: (String?) -> Unit,
    onSelectGroup: (String?) -> Unit,
    onToggleSearch: (Boolean) -> Unit,
    onSearchQueryChange: (String) -> Unit,
    onRefresh: () -> Unit,
    onApprove: (NeedsYouItem) -> Unit,
    onReject: (NeedsYouItem) -> Unit,
    onSelectOption: (NeedsYouItem, String, String) -> Unit,
    onReply: (NeedsYouItem, String) -> Unit,
    onAcknowledge: (NeedsYouItem) -> Unit,
    onCancelReplyRequest: (NeedsYouItem) -> Unit,
    onSaveDraft: (String, String) -> Unit,
    onRequestVoiceInput: (NeedsYouItem) -> Unit,
    onOpenDetail: (NeedsYouItem) -> Unit,
    onOpenGroup: (GroupSummary, String) -> Unit,
    onFlushOfflineQueue: () -> Unit,
    onOpenHosts: () -> Unit,
    onOpenPair: () -> Unit,
    onOpenSettings: () -> Unit
) {
    val semantic = LocalCompanionColors.current
    val snapshot = state.snapshot
    val filter = state.filter

    val onlineCount = snapshot.hosts.count { it.state == HostConnectionState.ONLINE }
    val totalHostCount = snapshot.hosts.size

    Scaffold(
        containerColor = MaterialTheme.colorScheme.background,
        snackbarHost = { SnackbarHost(snackbarHostState) },
        topBar = {
            TopAppBar(
                colors = TopAppBarDefaults.topAppBarColors(
                    containerColor = MaterialTheme.colorScheme.background
                ),
                title = {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp)
                    ) {
                        Text(
                            text = stringResource(R.string.app_name),
                            style = MaterialTheme.typography.headlineSmall
                        )
                        // 紧凑的跨 Host 状态药丸，点击直达 Host 管理
                        Surface(
                            shape = RoundedCornerShape(999.dp),
                            color = MaterialTheme.colorScheme.surfaceContainerLow,
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .clickable(onClick = onOpenHosts)
                        ) {
                            Row(
                                modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(6.dp)
                            ) {
                                val dotColor = when {
                                    snapshot.isOfflineSimulated || onlineCount == 0 -> semantic.offlineDot
                                    onlineCount == totalHostCount -> semantic.onlineDot
                                    else -> semantic.approvalAccent
                                }
                                Box(
                                    modifier = Modifier
                                        .size(7.dp)
                                        .clip(CircleShape)
                                        .background(dotColor)
                                )
                                Text(
                                    text = stringResource(
                                        R.string.inbox_hosts_pill,
                                        onlineCount,
                                        totalHostCount
                                    ),
                                    style = MaterialTheme.typography.labelMedium,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                            }
                        }
                    }
                },
                actions = {
                    IconButton(onClick = { onToggleSearch(!filter.isSearchActive) }) {
                        Icon(
                            imageVector = if (filter.isSearchActive) Icons.Rounded.Close else Icons.Outlined.Search,
                            contentDescription = stringResource(R.string.inbox_cd_search)
                        )
                    }
                    IconButton(onClick = onOpenPair) {
                        Icon(
                            imageVector = Icons.Outlined.QrCodeScanner,
                            contentDescription = stringResource(R.string.inbox_cd_scan_pair)
                        )
                    }
                    IconButton(onClick = onOpenSettings) {
                        Icon(
                            imageVector = Icons.Outlined.Settings,
                            contentDescription = stringResource(R.string.inbox_cd_settings)
                        )
                    }
                }
            )
        }
    ) { innerPadding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
        ) {
            // 按需展开的搜索栏
            AnimatedVisibility(
                visible = filter.isSearchActive,
                enter = expandVertically() + fadeIn(),
                exit = shrinkVertically() + fadeOut()
            ) {
                OutlinedTextField(
                    value = filter.searchQuery,
                    onValueChange = onSearchQueryChange,
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 6.dp),
                    placeholder = { Text(stringResource(R.string.inbox_search_placeholder)) },
                    singleLine = true,
                    shape = RoundedCornerShape(14.dp),
                    trailingIcon = {
                        if (filter.searchQuery.isNotEmpty()) {
                            IconButton(onClick = { onSearchQueryChange("") }) {
                                Icon(
                                    Icons.Rounded.Close,
                                    contentDescription = stringResource(R.string.common_clear)
                                )
                            }
                        }
                    }
                )
            }

            // 离线或存在待同步幂等操作时滑入提示条
            AnimatedVisibility(
                visible = snapshot.isOfflineSimulated || snapshot.offlineQueue.isNotEmpty(),
                enter = expandVertically() + fadeIn(),
                exit = shrinkVertically() + fadeOut()
            ) {
                OfflineQueueBanner(
                    isOffline = snapshot.isOfflineSimulated,
                    queuedCount = snapshot.offlineQueue.size,
                    onFlush = onFlushOfflineQueue
                )
            }

            // 分段控制：待处理 / 进行中 / 已处理
            BucketSegmentedBar(
                selected = filter.selectedBucket,
                needsYouCount = snapshot.pendingNeedsYouCount,
                workingCount = snapshot.activeWorkingCount,
                settledCount = snapshot.settledCount,
                onSelect = onSelectBucket
            )

            // 紧凑的 Host / Group 筛选条
            FilterChipStrip(
                state = state,
                onSelectHost = onSelectHost,
                onSelectGroup = onSelectGroup,
                onOpenHosts = onOpenHosts
            )

            HorizontalDivider(
                color = MaterialTheme.colorScheme.outlineVariant,
                thickness = 0.5.dp
            )

            // 主列表区域（支持下拉刷新与列表项平滑动画）
            if (snapshot.hosts.isEmpty()) {
                OnboardingEmptyState(onOpenPair = onOpenPair)
            } else {
                PullToRefreshBox(
                    isRefreshing = snapshot.isRefreshing,
                    onRefresh = onRefresh,
                    modifier = Modifier.fillMaxSize()
                ) {
                    AnimatedContent(
                        targetState = filter.selectedBucket,
                        transitionSpec = { fadeIn() togetherWith fadeOut() },
                        label = "bucket_content"
                    ) { bucket ->
                        if (bucket == NeedsYouBucket.WORKING) {
                            WorkingGroupList(
                                state = state,
                                onOpenGroup = onOpenGroup,
                                onRefresh = onRefresh
                            )
                        } else {
                            NeedsYouList(
                                state = state,
                                onApprove = onApprove,
                                onReject = onReject,
                                onSelectOption = onSelectOption,
                                onReply = onReply,
                                onAcknowledge = onAcknowledge,
                                onCancelReplyRequest = onCancelReplyRequest,
                                onSaveDraft = onSaveDraft,
                                onRequestVoiceInput = onRequestVoiceInput,
                                onOpenDetail = onOpenDetail
                            )
                        }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun BucketSegmentedBar(
    selected: NeedsYouBucket,
    needsYouCount: Int,
    workingCount: Int,
    settledCount: Int,
    onSelect: (NeedsYouBucket) -> Unit
) {
    val buckets = listOf(
        NeedsYouBucket.NEEDS_YOU to needsYouCount,
        NeedsYouBucket.WORKING to workingCount,
        NeedsYouBucket.SETTLED to settledCount
    )
    SingleChoiceSegmentedButtonRow(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp)
    ) {
        buckets.forEachIndexed { index, (bucket, count) ->
            SegmentedButton(
                selected = selected == bucket,
                onClick = { onSelect(bucket) },
                shape = SegmentedButtonDefaults.itemShape(index = index, count = buckets.size),
                icon = {}
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp)
                ) {
                    Text(
                        text = stringResource(bucket.labelRes()),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.labelLarge
                    )
                    if (count > 0) {
                        Text(
                            text = count.toString(),
                            style = MaterialTheme.typography.labelSmall,
                            fontWeight = FontWeight.SemiBold,
                            color = if (selected == bucket) {
                                MaterialTheme.colorScheme.onSecondaryContainer
                            } else {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            }
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun FilterChipStrip(
    state: InboxUiState,
    onSelectHost: (String?) -> Unit,
    onSelectGroup: (String?) -> Unit,
    onOpenHosts: () -> Unit
) {
    val semantic = LocalCompanionColors.current
    val hosts = state.snapshot.hosts
    val filter = state.filter

    LazyRow(
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        item(key = "all_hosts") {
            FilterChip(
                selected = filter.selectedHostId == null && filter.selectedGroupId == null,
                onClick = { onSelectHost(null) },
                label = { Text(stringResource(R.string.common_all)) },
                colors = FilterChipDefaults.filterChipColors(
                    selectedContainerColor = MaterialTheme.colorScheme.secondaryContainer
                )
            )
        }

        items(hosts, key = { "host_${it.hostId}" }) { host ->
            val selected = filter.selectedHostId == host.hostId
            val dotColor = when (host.state) {
                HostConnectionState.ONLINE -> semantic.onlineDot
                HostConnectionState.SYNCING -> semantic.replyAccent
                HostConnectionState.OFFLINE -> semantic.offlineDot
                HostConnectionState.REVOKED -> semantic.revokedDot
            }
            FilterChip(
                selected = selected,
                onClick = {
                    if (host.state == HostConnectionState.REVOKED) {
                        onOpenHosts()
                    } else {
                        onSelectHost(if (selected) null else host.hostId)
                    }
                },
                leadingIcon = {
                    Box(
                        modifier = Modifier
                            .size(7.dp)
                            .clip(CircleShape)
                            .background(dotColor)
                    )
                },
                label = {
                    Text(
                        text = host.label.substringBefore(" · "),
                        maxLines = 1
                    )
                }
            )
        }

        if (state.availableGroups.size > 1) {
            items(state.availableGroups, key = { "grp_${it.hostId}_${it.groupId}" }) { group ->
                val selected = filter.selectedGroupId == group.groupId
                FilterChip(
                    selected = selected,
                    onClick = { onSelectGroup(if (selected) null else group.groupId) },
                    label = { Text("#${group.title}", maxLines = 1) }
                )
            }
        }
    }
    Spacer(modifier = Modifier.height(4.dp))
}

@Composable
private fun OfflineQueueBanner(
    isOffline: Boolean,
    queuedCount: Int,
    onFlush: () -> Unit
) {
    Surface(
        color = MaterialTheme.colorScheme.secondaryContainer,
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 4.dp),
        shape = RoundedCornerShape(12.dp)
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Icon(
                imageVector = Icons.Outlined.CloudOff,
                contentDescription = null,
                modifier = Modifier.size(18.dp),
                tint = MaterialTheme.colorScheme.onSecondaryContainer
            )
            Spacer(modifier = Modifier.width(8.dp))
            Text(
                text = when {
                    isOffline && queuedCount > 0 -> stringResource(R.string.inbox_offline_queued, queuedCount)
                    isOffline -> stringResource(R.string.inbox_offline_mode)
                    else -> stringResource(R.string.inbox_queued_pending, queuedCount)
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSecondaryContainer,
                modifier = Modifier.weight(1f)
            )
            if (queuedCount > 0 && !isOffline) {
                TextButton(onClick = onFlush, contentPadding = PaddingValues(horizontal = 8.dp)) {
                    Text(stringResource(R.string.inbox_sync_now))
                }
            }
        }
    }
}

@Composable
private fun OnboardingEmptyState(
    onOpenPair: () -> Unit
) {
    Box(
        modifier = Modifier
            .fillMaxSize()
            .padding(32.dp),
        contentAlignment = Alignment.Center
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            Icon(
                imageVector = Icons.Outlined.QrCodeScanner,
                contentDescription = null,
                modifier = Modifier.size(44.dp),
                tint = MaterialTheme.colorScheme.primary
            )
            Text(
                text = stringResource(R.string.inbox_onboarding_title),
                style = MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.onSurface
            )
            Text(
                text = stringResource(R.string.inbox_onboarding_subtitle),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            Spacer(modifier = Modifier.height(4.dp))
            Button(
                onClick = onOpenPair,
                shape = RoundedCornerShape(12.dp)
            ) {
                Icon(
                    imageVector = Icons.Outlined.QrCodeScanner,
                    contentDescription = null,
                    modifier = Modifier.size(18.dp)
                )
                Spacer(modifier = Modifier.width(8.dp))
                Text(stringResource(R.string.inbox_onboarding_action))
            }
        }
    }
}

@Composable
private fun NeedsYouList(
    state: InboxUiState,
    onApprove: (NeedsYouItem) -> Unit,
    onReject: (NeedsYouItem) -> Unit,
    onSelectOption: (NeedsYouItem, String, String) -> Unit,
    onReply: (NeedsYouItem, String) -> Unit,
    onAcknowledge: (NeedsYouItem) -> Unit,
    onCancelReplyRequest: (NeedsYouItem) -> Unit,
    onSaveDraft: (String, String) -> Unit,
    onRequestVoiceInput: (NeedsYouItem) -> Unit,
    onOpenDetail: (NeedsYouItem) -> Unit
) {
    if (state.visibleItems.isEmpty()) {
        EmptyStateView(
            bucket = state.filter.selectedBucket,
            hasSearch = state.filter.searchQuery.isNotBlank()
        )
        return
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(top = 6.dp, bottom = 32.dp)
    ) {
        items(
            items = state.visibleItems,
            key = { it.stableKey }
        ) { item ->
            NeedsYouItemRow(
                item = item,
                draft = state.snapshot.drafts[item.stableKey].orEmpty(),
                onApprove = { onApprove(item) },
                onReject = { onReject(item) },
                onSelectOption = { optId, label -> onSelectOption(item, optId, label) },
                onReply = { text -> onReply(item, text) },
                onAcknowledge = { onAcknowledge(item) },
                onCancelReplyRequest = { onCancelReplyRequest(item) },
                onDraftChange = { text -> onSaveDraft(item.stableKey, text) },
                onRequestVoiceInput = { onRequestVoiceInput(item) },
                onOpenDetail = { onOpenDetail(item) },
                modifier = Modifier.animateItem()
            )
            HorizontalDivider(
                modifier = Modifier.padding(start = 20.dp),
                color = MaterialTheme.colorScheme.outlineVariant,
                thickness = 0.5.dp
            )
        }
    }
}

@Composable
private fun WorkingGroupList(
    state: InboxUiState,
    onOpenGroup: (GroupSummary, String) -> Unit,
    onRefresh: () -> Unit
) {
    val groups = state.allGroups
    if (groups.isEmpty()) {
        EmptyStateView(
            bucket = NeedsYouBucket.WORKING,
            hasSearch = state.filter.searchQuery.isNotBlank()
        )
        return
    }

    val hostNameMap = state.snapshot.hosts.associate { it.hostId to it.label }
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(top = 6.dp, bottom = 32.dp)
    ) {
        items(
            items = groups,
            key = { "${it.hostId}::${it.groupId}" }
        ) { group ->
            val hostName = hostNameMap[group.hostId] ?: group.hostId
            WorkingGroupRow(
                group = group,
                hostName = hostName,
                onClick = { onOpenGroup(group, hostName) },
                modifier = Modifier.animateItem()
            )
            HorizontalDivider(
                modifier = Modifier.padding(start = 20.dp),
                color = MaterialTheme.colorScheme.outlineVariant,
                thickness = 0.5.dp
            )
        }
        item(key = "working_footer") {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(vertical = 16.dp),
                horizontalArrangement = Arrangement.Center
            ) {
                TextButton(onClick = onRefresh) {
                    Icon(Icons.Outlined.Refresh, contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(modifier = Modifier.width(6.dp))
                    Text(stringResource(R.string.inbox_refresh_working))
                }
            }
        }
    }
}

@Composable
private fun EmptyStateView(
    bucket: NeedsYouBucket,
    hasSearch: Boolean
) {
    Box(
        modifier = Modifier
            .fillMaxSize()
            .padding(32.dp),
        contentAlignment = Alignment.Center
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Icon(
                imageVector = if (bucket == NeedsYouBucket.WORKING) {
                    Icons.Outlined.Dns
                } else {
                    Icons.Rounded.CheckCircleOutline
                },
                contentDescription = null,
                modifier = Modifier.size(36.dp),
                tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.6f)
            )
            Text(
                text = when {
                    hasSearch -> stringResource(R.string.inbox_empty_search_title)
                    bucket == NeedsYouBucket.NEEDS_YOU -> stringResource(R.string.inbox_empty_needs_you_title)
                    bucket == NeedsYouBucket.WORKING -> stringResource(R.string.inbox_empty_working_title)
                    else -> stringResource(R.string.inbox_empty_settled_title)
                },
                style = MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.onSurface
            )
            Text(
                text = when {
                    hasSearch -> stringResource(R.string.inbox_empty_search_subtitle)
                    bucket == NeedsYouBucket.NEEDS_YOU -> stringResource(R.string.inbox_empty_needs_you_subtitle)
                    bucket == NeedsYouBucket.WORKING -> stringResource(R.string.inbox_empty_working_subtitle)
                    else -> stringResource(R.string.inbox_empty_settled_subtitle)
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
    }
}
