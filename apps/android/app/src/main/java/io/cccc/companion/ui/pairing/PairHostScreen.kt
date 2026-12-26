package io.cccc.companion.ui.pairing

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.outlined.CameraAlt
import androidx.compose.material.icons.outlined.VerifiedUser
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import io.cccc.companion.core.model.DevicePairingPayload
import java.time.Instant
import java.time.temporal.ChronoUnit

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun PairHostScreen(
    initialRawPayload: String?,
    onParsePayload: (String) -> Result<DevicePairingPayload>,
    onConfirmPairing: (DevicePairingPayload, String, (Boolean) -> Unit) -> Unit,
    onBack: () -> Unit
) {
    val context = LocalContext.current
    var hasCameraPermission by remember {
        mutableStateOf(
            ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA)
                == PackageManager.PERMISSION_GRANTED
        )
    }
    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        hasCameraPermission = granted
    }

    var manualInput by remember { mutableStateOf(initialRawPayload.orEmpty()) }
    var parseError by remember { mutableStateOf<String?>(null) }
    var pendingPayload by remember { mutableStateOf<DevicePairingPayload?>(null) }
    var isSubmitting by remember { mutableStateOf(false) }
    var deviceName by remember {
        mutableStateOf("${Build.MANUFACTURER} ${Build.MODEL}".trim().ifBlank { "Android 伴侣" })
    }

    LaunchedEffect(initialRawPayload) {
        if (!initialRawPayload.isNullOrBlank()) {
            onParsePayload(initialRawPayload).fold(
                onSuccess = {
                    pendingPayload = it
                    parseError = null
                },
                onFailure = { parseError = it.message }
            )
        }
    }

    fun handleRaw(raw: String) {
        onParsePayload(raw).fold(
            onSuccess = { payload ->
                parseError = null
                pendingPayload = payload
            },
            onFailure = { err ->
                parseError = err.message ?: "无法解析配对信息"
            }
        )
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("配对新主机") },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Rounded.ArrowBack, contentDescription = "返回")
                    }
                }
            )
        }
    ) { innerPadding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp)
        ) {
            // 原生 QR 扫码区
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(280.dp)
                    .clip(RoundedCornerShape(20.dp))
                    .background(MaterialTheme.colorScheme.surfaceContainerHigh),
                contentAlignment = Alignment.Center
            ) {
                if (hasCameraPermission && pendingPayload == null) {
                    QrScannerView(
                        onQrDetected = { code -> handleRaw(code) },
                        modifier = Modifier.fillMaxSize()
                    )
                } else {
                    Column(
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                        modifier = Modifier.padding(24.dp)
                    ) {
                        Icon(
                            imageVector = Icons.Outlined.CameraAlt,
                            contentDescription = null,
                            modifier = Modifier.size(32.dp),
                            tint = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                        Text(
                            text = "扫描主机端生成的配对二维码",
                            style = MaterialTheme.typography.titleSmall
                        )
                        Button(onClick = { permissionLauncher.launch(Manifest.permission.CAMERA) }) {
                            Text("开启相机扫码")
                        }
                    }
                }
            }

            // 手动粘贴配对链接或 JSON
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    text = "或粘贴配对链接",
                    style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                OutlinedTextField(
                    value = manualInput,
                    onValueChange = {
                        manualInput = it
                        parseError = null
                    },
                    modifier = Modifier.fillMaxWidth(),
                    placeholder = { Text("cccc://pair?host_id=... 或 JSON") },
                    minLines = 2,
                    maxLines = 4,
                    shape = RoundedCornerShape(14.dp)
                )

                AnimatedVisibility(visible = parseError != null) {
                    Text(
                        text = parseError.orEmpty(),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error
                    )
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    TextButton(
                        onClick = {
                            val expires = Instant.now().plus(10, ChronoUnit.MINUTES).toString()
                            val sample = "cccc://pair?host_id=demo_home_mac&label=Home%20Mac%20Mini" +
                                "&pairing_id=pair_9012&pairing_code=884219" +
                                "&base_url=http://home-mac.local:8848" +
                                "&scopes=read,reply,approve&expires_at=$expires"
                            manualInput = sample
                            handleRaw(sample)
                        }
                    ) {
                        Text("填入演示配对码")
                    }

                    Button(
                        onClick = { handleRaw(manualInput) },
                        enabled = manualInput.isNotBlank()
                    ) {
                        Text("解析并校验")
                    }
                }
            }
        }
    }

    // 解析成功后的权限审查与确认弹窗
    val payload = pendingPayload
    if (payload != null) {
        var hostBaseUrl by remember(payload.pairingId) { mutableStateOf(payload.baseUrl) }
        var relayAuthToken by remember(payload.pairingId) { mutableStateOf(payload.relayAuthToken.orEmpty()) }
        val hasRelay = payload.relayUrl.isNotBlank() && payload.hostE2eePublicKey.isNotBlank()
        ModalBottomSheet(
            onDismissRequest = {
                if (!isSubmitting) pendingPayload = null
            }
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 20.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Icon(
                        imageVector = Icons.Outlined.VerifiedUser,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.primary
                    )
                    Text(
                        text = "确认配对主机",
                        style = MaterialTheme.typography.titleMedium
                    )
                }

                Surface(
                    color = MaterialTheme.colorScheme.surfaceContainerLow,
                    shape = RoundedCornerShape(14.dp),
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Column(
                        modifier = Modifier.padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp)
                    ) {
                        Text(
                            text = payload.label.ifBlank { payload.hostId },
                            style = MaterialTheme.typography.titleMedium
                        )
                        if (hostBaseUrl.isNotBlank()) {
                            Text(
                                text = hostBaseUrl,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                        if (hasRelay) {
                            Text(
                                text = "端到端加密中转 · ${payload.relayUrl}",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.primary
                            )
                        }
                    }
                }

                if (payload.baseUrl.isBlank() && !hasRelay) {
                    OutlinedTextField(
                        value = hostBaseUrl,
                        onValueChange = { hostBaseUrl = it },
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text("主机地址") },
                        placeholder = { Text("http://192.168.1.10:8848") },
                        singleLine = true,
                        shape = RoundedCornerShape(12.dp)
                    )
                }

                if (hasRelay) {
                    OutlinedTextField(
                        value = relayAuthToken,
                        onValueChange = { relayAuthToken = it },
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text("中转访问口令（可选）") },
                        placeholder = { Text("仅在自建中转启用口令时填写") },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        shape = RoundedCornerShape(12.dp)
                    )
                }

                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        text = "授予权限",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        payload.scopes.forEach { scope ->
                            AssistChip(
                                onClick = {},
                                label = { Text(scope.label) }
                            )
                        }
                    }
                }

                OutlinedTextField(
                    value = deviceName,
                    onValueChange = { deviceName = it },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("本机显示名称") },
                    singleLine = true,
                    shape = RoundedCornerShape(12.dp)
                )

                val validUrl =
                    hostBaseUrl.startsWith("http://") || hostBaseUrl.startsWith("https://") || hasRelay
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(top = 4.dp, bottom = 20.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    OutlinedButton(
                        onClick = { pendingPayload = null },
                        enabled = !isSubmitting,
                        modifier = Modifier.weight(1f)
                    ) {
                        Text("取消")
                    }
                    Button(
                        onClick = {
                            isSubmitting = true
                            val finalPayload = payload.copy(
                                baseUrl = hostBaseUrl.trim(),
                                relayAuthToken = relayAuthToken.trim().takeIf { it.isNotEmpty() }
                            )
                            onConfirmPairing(finalPayload, deviceName.ifBlank { "Android 伴侣" }) { ok ->
                                isSubmitting = false
                                if (ok) {
                                    pendingPayload = null
                                    onBack()
                                }
                            }
                        },
                        enabled = !isSubmitting && validUrl,
                        modifier = Modifier.weight(1f)
                    ) {
                        if (isSubmitting) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(16.dp),
                                strokeWidth = 2.dp
                            )
                        } else {
                            Text("确认配对")
                        }
                    }
                }
            }
        }
    }
}
