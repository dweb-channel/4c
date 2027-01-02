package io.cccc.companion

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.speech.RecognizerIntent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.fragment.app.FragmentActivity
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.rememberNavController
import io.cccc.companion.core.model.NeedsYouItem
import io.cccc.companion.nativecap.push.WakeNotificationRoute
import io.cccc.companion.nativecap.push.WakePushCoordinator
import io.cccc.companion.nativecap.security.BiometricLockManager
import io.cccc.companion.nativecap.widget.WidgetSummaryCache
import io.cccc.companion.ui.CompanionViewModel
import io.cccc.companion.ui.hosts.HostsScreen
import io.cccc.companion.ui.i18n.AppLanguage
import io.cccc.companion.ui.i18n.AppLocaleController
import io.cccc.companion.ui.i18n.UiText
import io.cccc.companion.ui.inbox.GroupDetailSheet
import io.cccc.companion.ui.inbox.InboxScreen
import io.cccc.companion.ui.lock.BiometricLockOverlay
import io.cccc.companion.ui.pairing.PairHostScreen
import io.cccc.companion.ui.settings.SettingsScreen
import io.cccc.companion.ui.theme.CcccCompanionTheme
import kotlinx.coroutines.launch

private object Routes {
    const val INBOX = "inbox"
    const val HOSTS = "hosts"
    const val PAIR = "pair"
    const val SETTINGS = "settings"
}

class MainActivity : FragmentActivity() {

    private val viewModel: CompanionViewModel by viewModels {
        val app = application as CcccCompanionApplication
        CompanionViewModel.Factory(app.adapter, app.biometricPreferences)
    }

    private var pendingPairDeepLink by mutableStateOf<String?>(null)

    override fun attachBaseContext(newBase: Context) {
        super.attachBaseContext(AppLocaleController.wrapContext(newBase))
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        consumeDeepLink(intent)
        WakePushCoordinator.ensureNotificationChannel(this)

        setContent {
            CcccCompanionTheme {
                CompanionAppRoot(
                    activity = this,
                    viewModel = viewModel,
                    deepLinkPairPayload = pendingPairDeepLink,
                    onDeepLinkConsumed = { pendingPairDeepLink = null }
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        consumeDeepLink(intent)
    }

    override fun onStart() {
        super.onStart()
        (application as? CcccCompanionApplication)?.adapter?.onAppForeground()
    }

    override fun onStop() {
        super.onStop()
        (application as? CcccCompanionApplication)?.adapter?.onAppBackground()
        viewModel.lockIfNeeded()
    }

    private fun consumeDeepLink(intent: Intent?) {
        val data = intent?.data
        if (data != null &&
            data.scheme.equals("cccc", ignoreCase = true) &&
            data.host.equals("pair", ignoreCase = true)
        ) {
            pendingPairDeepLink = data.toString()
            return
        }
        WakeNotificationRoute.fromIntent(intent)?.let { route ->
            viewModel.queueNotificationRoute(route)
        }
    }
}

@Composable
private fun CompanionAppRoot(
    activity: FragmentActivity,
    viewModel: CompanionViewModel,
    deepLinkPairPayload: String?,
    onDeepLinkConsumed: () -> Unit
) {
    val uiState by viewModel.uiState.collectAsStateWithLifecycle()
    val detailState by viewModel.detailSheet.collectAsStateWithLifecycle()
    val sendingGroups by viewModel.sendingGroups.collectAsStateWithLifecycle()
    val biometricEnabled by viewModel.biometricEnabled.collectAsStateWithLifecycle()
    val isLocked by viewModel.isLocked.collectAsStateWithLifecycle()
    val pendingNotificationRoute by viewModel.pendingNotificationRoute.collectAsStateWithLifecycle()

    val navController = rememberNavController()
    val snackbarHostState = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()

    var currentLanguage by remember { mutableStateOf(AppLocaleController.currentLanguage(activity)) }
    var voiceTargetDraftKey by remember { mutableStateOf<String?>(null) }

    val speechLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        val targetKey = voiceTargetDraftKey
        voiceTargetDraftKey = null
        if (result.resultCode == Activity.RESULT_OK && targetKey != null) {
            val spoken = result.data
                ?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)
                ?.firstOrNull()
                ?.trim()
            if (!spoken.isNullOrBlank()) {
                val existing = uiState.snapshot.drafts[targetKey].orEmpty()
                val merged = if (existing.isBlank()) spoken else "$existing $spoken"
                viewModel.saveDraft(targetKey, merged)
                viewModel.emitFeedback(R.string.feedback_voice_inserted)
            }
        }
    }

    fun launchVoiceInputForKey(draftKey: String, targetLabel: String) {
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(
                RecognizerIntent.EXTRA_LANGUAGE_MODEL,
                RecognizerIntent.LANGUAGE_MODEL_FREE_FORM
            )
            putExtra(RecognizerIntent.EXTRA_LANGUAGE, AppLocaleController.currentSpeechLocale(activity))
            putExtra(
                RecognizerIntent.EXTRA_PROMPT,
                activity.getString(R.string.voice_prompt_reply, targetLabel)
            )
        }
        val canHandle = intent.resolveActivity(activity.packageManager) != null
        if (!canHandle) {
            viewModel.emitFeedback(R.string.feedback_voice_unavailable)
            return
        }
        voiceTargetDraftKey = draftKey
        speechLauncher.launch(intent)
    }

    fun launchVoiceInput(item: NeedsYouItem) {
        launchVoiceInputForKey(item.stableKey, item.actorId)
    }

    fun requestUnlock() {
        BiometricLockManager.authenticate(
            activity = activity,
            onSuccess = { viewModel.unlock() },
            onFailure = { err -> viewModel.emitFeedback(err) }
        )
    }

    fun selectAppLanguage(language: AppLanguage) {
        if (language == currentLanguage) return
        currentLanguage = language
        AppLocaleController.applyLanguage(activity, language)
        scope.launch {
            val localized = AppLocaleController.wrapContext(activity.applicationContext)
            WakePushCoordinator.ensureNotificationChannel(localized)
            WidgetSummaryCache.syncAndRefreshWidget(localized, uiState.snapshot)
        }
    }

    // 统一消费一次性操作反馈
    LaunchedEffect(Unit) {
        viewModel.feedback.collect { message ->
            snackbarHostState.showSnackbar(message.resolve(activity))
        }
    }

    // 处理来自外部扫码/链接拉起的 cccc://pair 深链
    LaunchedEffect(deepLinkPairPayload) {
        if (!deepLinkPairPayload.isNullOrBlank()) {
            navController.navigate(Routes.PAIR) {
                launchSingleTop = true
            }
        }
    }

    // 若冷启动或回前台处于锁定态，自动拉起生物识别弹窗
    LaunchedEffect(isLocked) {
        if (isLocked) {
            requestUnlock()
        }
    }

    // 消费唤醒通知/深链直达路由：锁屏时保持暂存，解锁后立即切回首页并打开目标详情抽屉
    LaunchedEffect(pendingNotificationRoute, isLocked) {
        if (!isLocked && pendingNotificationRoute != null) {
            if (navController.currentDestination?.route != Routes.INBOX) {
                navController.popBackStack(Routes.INBOX, inclusive = false)
            }
            viewModel.consumePendingNotificationRouteIfUnlocked()
        }
    }

    Box(modifier = Modifier.fillMaxSize()) {
        NavHost(
            navController = navController,
            startDestination = Routes.INBOX,
            enterTransition = {
                slideInHorizontally(animationSpec = tween(260)) { it / 4 } + fadeIn(tween(220))
            },
            exitTransition = {
                fadeOut(tween(180))
            },
            popEnterTransition = {
                slideInHorizontally(animationSpec = tween(240)) { -it / 5 } + fadeIn(tween(200))
            },
            popExitTransition = {
                slideOutHorizontally(animationSpec = tween(240)) { it / 4 } + fadeOut(tween(180))
            }
        ) {
            composable(Routes.INBOX) {
                InboxScreen(
                    state = uiState,
                    snackbarHostState = snackbarHostState,
                    onSelectBucket = viewModel::selectBucket,
                    onSelectHost = viewModel::selectHost,
                    onSelectGroup = viewModel::selectGroup,
                    onToggleSearch = viewModel::toggleSearch,
                    onSearchQueryChange = viewModel::updateSearchQuery,
                    onRefresh = viewModel::refreshAll,
                    onApprove = viewModel::approveItem,
                    onReject = viewModel::rejectItem,
                    onSelectOption = viewModel::selectOption,
                    onReply = viewModel::replyItem,
                    onAcknowledge = viewModel::acknowledgeItem,
                    onCancelReplyRequest = viewModel::cancelReplyRequest,
                    onSaveDraft = viewModel::saveDraft,
                    onRequestVoiceInput = ::launchVoiceInput,
                    onOpenDetail = viewModel::openItemDetail,
                    onOpenGroup = viewModel::openGroupDetail,
                    onFlushOfflineQueue = viewModel::flushOfflineQueue,
                    onOpenHosts = { navController.navigate(Routes.HOSTS) },
                    onOpenPair = { navController.navigate(Routes.PAIR) },
                    onOpenSettings = { navController.navigate(Routes.SETTINGS) }
                )
            }

            composable(Routes.HOSTS) {
                HostsScreen(
                    hosts = uiState.snapshot.hosts,
                    onRefreshHost = viewModel::refreshHost,
                    onToggleOffline = viewModel::toggleHostOffline,
                    onUpdateHostRelay = viewModel::updateHostRelay,
                    onRevokeHost = viewModel::revokeHost,
                    onRemoveHost = viewModel::removeHost,
                    onOpenPair = { navController.navigate(Routes.PAIR) },
                    onBack = { navController.popBackStack() }
                )
            }

            composable(Routes.PAIR) {
                PairHostScreen(
                    initialRawPayload = deepLinkPairPayload,
                    onParsePayload = { raw ->
                        if (raw == deepLinkPairPayload) onDeepLinkConsumed()
                        viewModel.parsePairingRaw(raw)
                    },
                    onConfirmPairing = { payload, deviceName, onDone ->
                        onDeepLinkConsumed()
                        viewModel.confirmPairing(payload, deviceName, onDone)
                    },
                    onBack = {
                        onDeepLinkConsumed()
                        navController.popBackStack()
                    }
                )
            }

            composable(Routes.SETTINGS) {
                SettingsScreen(
                    currentLanguage = currentLanguage,
                    biometricEnabled = biometricEnabled,
                    isOfflineSimulated = uiState.snapshot.isOfflineSimulated,
                    queuedActionCount = uiState.snapshot.offlineQueue.size,
                    hostCount = uiState.snapshot.hosts.size,
                    onSelectLanguage = ::selectAppLanguage,
                    onToggleBiometric = { enable ->
                        if (enable) {
                            BiometricLockManager.authenticate(
                                activity = activity,
                                title = activity.getString(R.string.biometric_enable_title),
                                subtitle = activity.getString(R.string.biometric_enable_subtitle),
                                onSuccess = { viewModel.setBiometricLockEnabled(true) },
                                onFailure = { err -> viewModel.emitFeedback(err) }
                            )
                        } else {
                            viewModel.setBiometricLockEnabled(false)
                        }
                    },
                    onToggleOffline = viewModel::setGlobalOffline,
                    onFlushQueue = viewModel::flushOfflineQueue,
                    onTriggerWakeTest = {
                        val firstHost = uiState.snapshot.hosts.firstOrNull()?.hostId
                        if (firstHost == null) {
                            viewModel.emitFeedback(R.string.feedback_no_paired_hosts)
                        } else {
                            val app = activity.application as CcccCompanionApplication
                            scope.launch {
                                val res = WakePushCoordinator.handleWakeSignal(
                                    context = activity,
                                    adapter = app.adapter,
                                    rawPayloadMap = mapOf(
                                        "host_id" to firstHost,
                                        "event_kind" to "waiting_approval"
                                    )
                                )
                                val feedback = if (res.isSuccess) {
                                    UiText.Resource(R.string.feedback_wake_test_ok)
                                } else {
                                    res.exceptionOrNull()?.message?.takeIf { it.isNotBlank() }
                                        ?.let { UiText.Dynamic(it) }
                                        ?: UiText.Resource(R.string.feedback_wake_test_failed)
                                }
                                viewModel.emitFeedback(feedback)
                            }
                        }
                    },
                    onOpenHosts = { navController.navigate(Routes.HOSTS) },
                    onBack = { navController.popBackStack() }
                )
            }
        }

        // 按需懒加载单群聊详情抽屉（支持从待处理条目或任意群组进入）
        val activeDraftKey = detailState.draftKey
        if (detailState.isOpen && activeDraftKey != null) {
            val voiceTarget = detailState.item?.actorId ?: "foreman"
            GroupDetailSheet(
                detailState = detailState,
                draft = uiState.snapshot.drafts[activeDraftKey].orEmpty(),
                sending = detailState.group?.let { (it.hostId to it.groupId) in sendingGroups } == true,
                onDismiss = viewModel::closeItemDetail,
                onRefresh = viewModel::refreshOpenDetail,
                onDraftChange = { viewModel.saveDraft(activeDraftKey, it) },
                onReply = viewModel::replyItem,
                onSendGroupMessage = viewModel::sendGroupMessage,
                onApprove = viewModel::approveItem,
                onReject = viewModel::rejectItem,
                onRequestVoiceInput = { launchVoiceInputForKey(activeDraftKey, voiceTarget) }
            )
        }

        // 生物识别锁屏遮罩
        AnimatedVisibility(
            visible = isLocked,
            enter = fadeIn(tween(150)),
            exit = fadeOut(tween(200))
        ) {
            BiometricLockOverlay(onRequestUnlock = ::requestUnlock)
        }
    }
}
