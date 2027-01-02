package io.cccc.companion.ui.pairing

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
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
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import io.cccc.companion.BuildConfig
import io.cccc.companion.R
import io.cccc.companion.core.adapter.PairingPayloadParser
import io.cccc.companion.core.model.DevicePairingPayload
import io.cccc.companion.ui.i18n.labelRes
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
    val lifecycleOwner = LocalLifecycleOwner.current
    val activity = remember(context) { context.findActivity() }
    val defaultDeviceName = stringResource(R.string.pair_default_device_name)
    var hasCameraPermission by remember {
        mutableStateOf(
            ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA)
                == PackageManager.PERMISSION_GRANTED
        )
    }
    var cameraPermanentlyDenied by remember { mutableStateOf(false) }

    // 从系统设置页开启相机权限返回后自动刷新权限状态
    DisposableEffect(lifecycleOwner, context) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                val granted = ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
                    PackageManager.PERMISSION_GRANTED
                hasCameraPermission = granted
                if (granted) {
                    cameraPermanentlyDenied = false
                }
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        hasCameraPermission = granted
        cameraPermanentlyDenied = if (granted) {
            false
        } else {
            val shouldShowRationale = activity?.let {
                ActivityCompat.shouldShowRequestPermissionRationale(it, Manifest.permission.CAMERA)
            } ?: false
            !shouldShowRationale
        }
    }

    var manualInput by remember { mutableStateOf(initialRawPayload.orEmpty()) }
    var parseError by remember { mutableStateOf<String?>(null) }
    var pendingPayload by remember { mutableStateOf<DevicePairingPayload?>(null) }
    var isSubmitting by remember { mutableStateOf(false) }
    var deviceName by remember {
        mutableStateOf("${Build.MANUFACTURER} ${Build.MODEL}".trim().ifBlank { defaultDeviceName })
    }

    LaunchedEffect(initialRawPayload) {
        if (!initialRawPayload.isNullOrBlank()) {
            onParsePayload(initialRawPayload).fold(
                onSuccess = {
                    pendingPayload = it
                    parseError = null
                },
                onFailure = { parseError = it.message ?: context.getString(R.string.pair_parse_error) }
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
                parseError = err.message ?: context.getString(R.string.pair_parse_error)
            }
        )
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.pair_title)) },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(
                            Icons.AutoMirrored.Rounded.ArrowBack,
                            contentDescription = stringResource(R.string.common_back)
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
                            text = stringResource(
                                if (cameraPermanentlyDenied) {
                                    R.string.pair_camera_denied_hint
                                } else {
                                    R.string.pair_scan_hint
                                }
                            ),
                            style = MaterialTheme.typography.titleSmall,
                            textAlign = TextAlign.Center
                        )
                        if (cameraPermanentlyDenied) {
                            Button(
                                onClick = {
                                    val settingsIntent = Intent(
                                        Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                                        Uri.fromParts("package", context.packageName, null)
                                    ).apply {
                                        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                                    }
                                    runCatching { context.startActivity(settingsIntent) }
                                }
                            ) {
                                Text(stringResource(R.string.pair_open_settings))
                            }
                        } else {
                            Button(onClick = { permissionLauncher.launch(Manifest.permission.CAMERA) }) {
                                Text(stringResource(R.string.pair_open_camera))
                            }
                        }
                    }
                }
            }

            // 手动粘贴配对链接或 JSON
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    text = stringResource(R.string.pair_or_paste),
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
                    placeholder = { Text(stringResource(R.string.pair_input_placeholder)) },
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
                    horizontalArrangement = if (BuildConfig.DEBUG) {
                        Arrangement.SpaceBetween
                    } else {
                        Arrangement.End
                    },
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    if (BuildConfig.DEBUG) {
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
                            Text(stringResource(R.string.pair_fill_demo))
                        }
                    }

                    Button(
                        onClick = { handleRaw(manualInput) },
                        enabled = manualInput.isNotBlank()
                    ) {
                        Text(stringResource(R.string.pair_parse_verify))
                    }
                }
            }
        }
    }

    // 解析成功后的权限审查与确认弹窗
    val payload = pendingPayload
    if (payload != null) {
        val initialIsLoopback = PairingPayloadParser.isLoopbackHostUrl(payload.baseUrl)
        val hasLan = payload.lanUrl.isNotBlank()
        val initialEditableUrl = when {
            !initialIsLoopback && payload.baseUrl.isNotBlank() -> payload.baseUrl
            hasLan -> payload.lanUrl
            else -> ""
        }
        var hostBaseUrl by remember(payload.pairingId) { mutableStateOf(initialEditableUrl) }
        var relayAuthToken by remember(payload.pairingId) { mutableStateOf(payload.relayAuthToken.orEmpty()) }
        val hasRelay = payload.relayUrl.isNotBlank() && payload.hostE2eePublicKey.isNotBlank()
        val needsManualHostUrl = (payload.baseUrl.isBlank() || initialIsLoopback) && !hasLan && !hasRelay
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
                        text = stringResource(R.string.pair_confirm_title),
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
                        if (hasLan && payload.lanUrl != hostBaseUrl) {
                            Text(
                                text = stringResource(R.string.pair_lan_badge, payload.lanUrl),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                        if (hasRelay) {
                            Text(
                                text = stringResource(R.string.pair_relay_badge, payload.relayUrl),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.primary
                            )
                        }
                    }
                }

                if (needsManualHostUrl) {
                    OutlinedTextField(
                        value = hostBaseUrl,
                        onValueChange = { hostBaseUrl = it },
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text(stringResource(R.string.pair_host_url_label)) },
                        placeholder = { Text(stringResource(R.string.pair_host_url_placeholder)) },
                        supportingText = if (initialIsLoopback) {
                            { Text(stringResource(R.string.pair_loopback_hint)) }
                        } else {
                            null
                        },
                        singleLine = true,
                        shape = RoundedCornerShape(12.dp)
                    )
                }

                if (hasRelay) {
                    OutlinedTextField(
                        value = relayAuthToken,
                        onValueChange = { relayAuthToken = it },
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text(stringResource(R.string.pair_relay_token_label)) },
                        placeholder = { Text(stringResource(R.string.pair_relay_token_placeholder)) },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        shape = RoundedCornerShape(12.dp)
                    )
                }

                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        text = stringResource(R.string.pair_scopes_label),
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        payload.scopes.forEach { scope ->
                            AssistChip(
                                onClick = {},
                                label = { Text(stringResource(scope.labelRes())) }
                            )
                        }
                    }
                }

                OutlinedTextField(
                    value = deviceName,
                    onValueChange = { deviceName = it },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text(stringResource(R.string.pair_device_name_label)) },
                    singleLine = true,
                    shape = RoundedCornerShape(12.dp)
                )

                val normalizedBaseUrl = PairingPayloadParser.normalizeHostBaseUrl(hostBaseUrl)
                val validUrl =
                    ((normalizedBaseUrl.startsWith("http://") || normalizedBaseUrl.startsWith("https://")) &&
                        !PairingPayloadParser.isLoopbackHostUrl(normalizedBaseUrl)) ||
                        hasLan ||
                        hasRelay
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
                        Text(stringResource(R.string.common_cancel))
                    }
                    Button(
                        onClick = {
                            isSubmitting = true
                            val finalPayload = payload.copy(
                                baseUrl = normalizedBaseUrl,
                                relayAuthToken = relayAuthToken.trim().takeIf { it.isNotEmpty() }
                            )
                            onConfirmPairing(finalPayload, deviceName.ifBlank { defaultDeviceName }) { ok ->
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
                            Text(stringResource(R.string.pair_confirm_button))
                        }
                    }
                }
            }
        }
    }
}

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}
