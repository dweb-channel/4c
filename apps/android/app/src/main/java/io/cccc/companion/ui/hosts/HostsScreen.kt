package io.cccc.companion.ui.hosts

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import io.cccc.companion.core.model.HostConnectionState
import io.cccc.companion.core.model.HostRecord
import io.cccc.companion.core.model.HostTransportMode
import io.cccc.companion.ui.theme.LocalCompanionColors
import io.cccc.companion.ui.theme.RelativeTimeFormatter

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun HostsScreen(
    hosts: List<HostRecord>,
    onRefreshHost: (String) -> Unit,
    onToggleOffline: (String) -> Unit,
    onUpdateHostRelay: (String, String?, String?) -> Unit,
    onRevokeHost: (String) -> Unit,
    onRemoveHost: (String) -> Unit,
    onOpenPair: () -> Unit,
    onBack: () -> Unit
) {
    val semantic = LocalCompanionColors.current
    var revokingTarget by remember { mutableStateOf<HostRecord?>(null) }
    var editingRelayTarget by remember { mutableStateOf<HostRecord?>(null) }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("已配对主机") },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Rounded.ArrowBack, contentDescription = "返回")
                    }
                },
                actions = {
                    IconButton(onClick = onOpenPair) {
                        Icon(Icons.Outlined.Add, contentDescription = "配对新主机")
                    }
                }
            )
        }
    ) { innerPadding ->
        LazyColumn(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding),
            contentPadding = PaddingValues(vertical = 8.dp)
        ) {
            items(hosts, key = { it.hostId }) { host ->
                val dotColor = when (host.state) {
                    HostConnectionState.ONLINE -> semantic.onlineDot
                    HostConnectionState.SYNCING -> semantic.replyAccent
                    HostConnectionState.OFFLINE -> semantic.offlineDot
                    HostConnectionState.REVOKED -> semantic.revokedDot
                }

                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 14.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp)
                    ) {
                        Box(
                            modifier = Modifier
                                .size(9.dp)
                                .clip(CircleShape)
                                .background(dotColor)
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = host.label,
                                style = MaterialTheme.typography.titleMedium
                            )
                            val endpointSummary = when {
                                host.baseUrl.isNotBlank() -> host.baseUrl
                                !host.relayUrl.isNullOrBlank() -> host.relayUrl
                                else -> host.hostId
                            }
                            Text(
                                text = endpointSummary,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                            if (!host.e2eeFingerprint.isNullOrBlank()) {
                                Text(
                                    text = "E2EE · ${host.e2eeFingerprint}",
                                    style = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace),
                                    color = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                            }
                        }
                        Surface(
                            shape = RoundedCornerShape(8.dp),
                            color = MaterialTheme.colorScheme.surfaceContainerLow
                        ) {
                            val badgeText = if (host.state == HostConnectionState.ONLINE) {
                                host.transportMode.label
                            } else {
                                host.state.label
                            }
                            Text(
                                text = badgeText,
                                style = MaterialTheme.typography.labelSmall,
                                color = dotColor,
                                modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp)
                            )
                        }
                    }

                    // 权限与上次同步时间
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        host.scopes.forEach { scope ->
                            Surface(
                                shape = RoundedCornerShape(6.dp),
                                color = MaterialTheme.colorScheme.surfaceContainerLowest
                            ) {
                                Text(
                                    text = scope.label,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    modifier = Modifier.padding(horizontal = 7.dp, vertical = 3.dp)
                                )
                            }
                        }
                        val synced = RelativeTimeFormatter.format(host.lastSyncedAt)
                        if (synced.isNotBlank()) {
                            Text(
                                text = "同步于 $synced",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.padding(top = 3.dp, start = 4.dp)
                            )
                        }
                    }

                    if (!host.lastError.isNullOrBlank()) {
                        Text(
                            text = host.lastError,
                            style = MaterialTheme.typography.bodySmall,
                            color = if (host.state == HostConnectionState.REVOKED) {
                                MaterialTheme.colorScheme.error
                            } else {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            }
                        )
                    }

                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (host.state != HostConnectionState.REVOKED) {
                            OutlinedButton(
                                onClick = { onRefreshHost(host.hostId) },
                                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp)
                            ) {
                                Text("刷新")
                            }
                            if (!host.isDemo) {
                                OutlinedButton(
                                    onClick = { editingRelayTarget = host },
                                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp)
                                ) {
                                    Text(if (host.relayUrl.isNullOrBlank()) "配置中转" else "中转设置")
                                }
                            }
                            if (host.isDemo) {
                                OutlinedButton(
                                    onClick = { onToggleOffline(host.hostId) },
                                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp)
                                ) {
                                    Text(if (host.state == HostConnectionState.OFFLINE) "恢复在线" else "模拟离线")
                                }
                            }
                            TextButton(onClick = { revokingTarget = host }) {
                                Text("撤销授权", color = MaterialTheme.colorScheme.error)
                            }
                        } else {
                            OutlinedButton(
                                onClick = onOpenPair,
                                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp)
                            ) {
                                Text("重新配对")
                            }
                            TextButton(onClick = { onRemoveHost(host.hostId) }) {
                                Text("移除")
                            }
                        }
                    }
                }

                HorizontalDivider(
                    modifier = Modifier.padding(start = 16.dp),
                    color = MaterialTheme.colorScheme.outlineVariant,
                    thickness = 0.5.dp
                )
            }
        }
    }

    val relayHost = editingRelayTarget
    if (relayHost != null) {
        var relayUrlInput by remember(relayHost.hostId) { mutableStateOf(relayHost.relayUrl.orEmpty()) }
        var relayTokenInput by remember(relayHost.hostId) { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { editingRelayTarget = null },
            title = { Text("远程中转（E2EE）· ${relayHost.label}") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        text = "同局域网优先直连；离开局域网自动走端到端加密中转。留空地址可关闭中转。",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    OutlinedTextField(
                        value = relayUrlInput,
                        onValueChange = { relayUrlInput = it },
                        label = { Text("中转服务器地址") },
                        placeholder = { Text("https://relay.example.com") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                    OutlinedTextField(
                        value = relayTokenInput,
                        onValueChange = { relayTokenInput = it },
                        label = { Text("访问口令（可选，留空保持不变）") },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        val trimmedUrl = relayUrlInput.trim().takeIf { it.isNotEmpty() }
                        val token = relayTokenInput.trim().takeIf { it.isNotEmpty() }
                        onUpdateHostRelay(relayHost.hostId, trimmedUrl, token)
                        editingRelayTarget = null
                    }
                ) {
                    Text("保存")
                }
            },
            dismissButton = {
                TextButton(onClick = { editingRelayTarget = null }) {
                    Text("取消")
                }
            }
        )
    }

    val target = revokingTarget
    if (target != null) {
        AlertDialog(
            onDismissRequest = { revokingTarget = null },
            title = { Text("撤销 ${target.label}？") },
            text = { Text("撤销后会立即删除本机凭据并隔离该主机，不影响其他已配对主机。") },
            confirmButton = {
                TextButton(
                    onClick = {
                        onRevokeHost(target.hostId)
                        revokingTarget = null
                    }
                ) {
                    Text("确认撤销", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { revokingTarget = null }) {
                    Text("取消")
                }
            }
        )
    }
}
