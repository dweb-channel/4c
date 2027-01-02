package io.cccc.companion.core.adapter

import ai.cccc.clientcore.ActionRequest
import ai.cccc.clientcore.ActionState
import ai.cccc.clientcore.ActionView
import ai.cccc.clientcore.Approval
import ai.cccc.clientcore.ClientCoreInterface
import ai.cccc.clientcore.DeviceScope as RustDeviceScope
import ai.cccc.clientcore.EventListener
import ai.cccc.clientcore.GroupSummary as RustGroupSummary
import ai.cccc.clientcore.HostStatus
import ai.cccc.clientcore.HostView
import ai.cccc.clientcore.Inbox
import ai.cccc.clientcore.InboxEntry
import ai.cccc.clientcore.Message
import ai.cccc.clientcore.NeedsYouKind as RustNeedsYouKind
import ai.cccc.clientcore.PushPlatform as RustPushPlatform
import ai.cccc.clientcore.TransportMode as RustTransportMode
import ai.cccc.clientcore.SecureStoreException
import io.cccc.companion.core.model.DevicePairingPayload
import io.cccc.companion.core.model.NeedsYouKind
import io.cccc.companion.core.model.OfflineAction
import io.cccc.companion.core.model.OfflineActionKind
import io.cccc.companion.R
import io.cccc.companion.ui.BiometricPreferenceStore
import io.cccc.companion.ui.CompanionViewModel
import io.cccc.companion.ui.i18n.UiText
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.setMain
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class RustClientCoreAdapterTest {

    @Test
    fun keystoreBridgePreservesMissingNullAndPropagatesFailure() {
        val backing = InMemoryTokenStore()
        val bridge = KeystoreSecureStoreBridge(backing)

        assertNull(bridge.load("missing_key"))

        val secret = byteArrayOf(1, 2, 3, 4)
        bridge.save("host_a", secret)
        assertArrayEquals(secret, bridge.load("host_a"))

        bridge.delete("host_a")
        assertNull(bridge.load("host_a"))

        val lockedBridge = KeystoreSecureStoreBridge(
            object : ByteSecretStore {
                override fun loadSecretBytes(name: String): ByteArray? {
                    throw IllegalStateException("keystore locked")
                }

                override fun saveSecretBytes(name: String, secret: ByteArray) = Unit
                override fun deleteSecretBytes(name: String) = Unit
            }
        )
        try {
            lockedBridge.load("host_a")
            fail("expected SecureStoreException.Failed")
        } catch (e: SecureStoreException.Failed) {
            assertTrue(e.detail.contains("keystore locked"))
        }
    }

    @Test
    fun nativeLoaderFallsBackSafelyWhenSoIsMissing() {
        val opened = CompanionAdapterFactory.tryOpenNativeCore(
            databasePath = "/tmp/nonexistent.sqlite3",
            tokenStore = InMemoryTokenStore(),
            libraryLoader = { throw UnsatisfiedLinkError("libcccc_client_core.so not found") },
            coreOpener = { _, _ -> fail("should not open core when library fails") as ClientCoreInterface }
        )
        assertNull(opened)
    }

    @Test
    fun rustAdapterMapsInboxPairMarkReadSubmitAndPush() = runTest {
        val fakeCore = FakeClientCore()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
        try {
            val adapter = RustClientCoreAdapter(
                core = fakeCore,
                draftPersistence = InMemoryQueuePersistence(),
                scope = scope
            )

            // 1. 验证多 Host Inbox 投影与 questionJson 解析
            val snap = adapter.snapshot.value
            assertEquals(1, snap.hosts.size)
            assertEquals(2, snap.items.size)
            val approvalItem = snap.items.first { it.kind == NeedsYouKind.WAITING_APPROVAL }
            assertEquals("req_7", approvalItem.actionPayload["request_id"]?.toString()?.trim('"'))
            val replyItem = snap.items.first { it.kind == NeedsYouKind.WAITING_REPLY }
            assertEquals(1, replyItem.options.size)
            assertEquals("A", replyItem.options.first().id)

            // 2. 验证审批 submit 映射到 ActionRequest.Decide
            val approveRes = adapter.submitAction(
                OfflineAction(
                    idempotencyKey = "k_appr_1",
                    hostId = "h1",
                    groupId = "g1",
                    actorId = "claude-1",
                    itemKey = approvalItem.stableKey,
                    kind = OfflineActionKind.APPROVE,
                    actionPayload = approvalItem.actionPayload,
                    createdAt = "2026-12-26T00:00:00Z"
                )
            )
            assertTrue(approveRes.isSuccess)
            val submittedDecide = fakeCore.submittedRequests.last()
            assertTrue(submittedDecide is ActionRequest.Decide)
            assertEquals("req_7", (submittedDecide as ActionRequest.Decide).requestId)

            // 3. 验证 ACKNOWLEDGE 走 markRead 而非 submit
            val markReadRes = adapter.submitAction(
                OfflineAction(
                    idempotencyKey = "k_read_1",
                    hostId = "h1",
                    groupId = "g1",
                    actorId = "tauri",
                    itemKey = "done_key",
                    kind = OfflineActionKind.ACKNOWLEDGE,
                    actionPayload = buildJsonObject { put("event_id", "evt_done_9") },
                    createdAt = "2026-12-26T00:01:00Z"
                )
            )
            assertTrue(markReadRes.isSuccess)
            assertEquals(Triple("h1", "g1", "evt_done_9"), fakeCore.lastMarkRead)

            // 4. 验证 pairHost：未修改二维码 base_url 时传 null 让 Rust 自动解析
            val qrJson = """{"v":1,"host_id":"h2","pairing_id":"p2","pairing_code":"654321","expires_at":"2026-12-26T01:00:00Z","base_url":"http://192.168.1.9:8848"}"""
            val payload = DevicePairingPayload(
                v = 1,
                pairingId = "p2",
                pairingCode = "654321",
                hostId = "h2",
                baseUrl = "http://192.168.1.9:8848",
                label = "Studio",
                expiresAt = "2026-12-26T01:00:00Z",
                rawQrPayload = qrJson
            )
            assertTrue(adapter.pairHost(payload, "Pixel").isSuccess)
            assertNull(fakeCore.lastPairBaseUrl)
            assertEquals(qrJson, fakeCore.lastPairQr)

            // 手动改写地址时传入 override base_url
            assertTrue(adapter.pairHost(payload.copy(baseUrl = "https://studio.ts.net"), "Pixel").isSuccess)
            assertEquals("https://studio.ts.net", fakeCore.lastPairBaseUrl)

            // 携带中转访问口令时走 pairWithRelayToken，并支持 setHostRelay 更新中转
            assertTrue(
                adapter.pairHost(
                    payload.copy(
                        baseUrl = "",
                        relayUrl = "https://relay.example.com",
                        hostE2eePublicKey = "pk_b64",
                        relayAuthToken = "relay_tok_1"
                    ),
                    "Pixel"
                ).isSuccess
            )
            assertEquals("relay_tok_1", fakeCore.lastRelayAuthToken)
            assertTrue(adapter.setHostRelay("h1", "https://relay2.example.com", "tok_2").isSuccess)
            assertEquals(Triple("h1", "https://relay2.example.com", "tok_2"), fakeCore.lastSetRelay)

            // 5. 验证 FCM 推送注册
            assertTrue(adapter.registerWakePushToken("h1", "fcm_tok_123").isSuccess)
            assertEquals(Pair("h1", RustPushPlatform.FCM), fakeCore.lastPushRegister)

            // 6. 验证服务端拒绝（ActionState.FAILED）必须返回失败且保留草稿
            adapter.saveDraft("fail_item", "别丢草稿")
            fakeCore.nextSubmitState = ActionState.FAILED
            val failedRes = adapter.submitAction(
                OfflineAction(
                    idempotencyKey = "k_fail_1",
                    hostId = "h1",
                    groupId = "g1",
                    actorId = "design",
                    itemKey = "fail_item",
                    kind = OfflineActionKind.REPLY,
                    text = "别丢草稿",
                    actionPayload = buildJsonObject { put("source_event_id", "evt_2") },
                    createdAt = "2026-12-26T00:03:00Z"
                )
            )
            assertTrue(failedRes.isFailure)
            assertEquals("别丢草稿", adapter.snapshot.value.drafts["fail_item"])
            // 7. 验证 cancelReplyRequest、sendGroupMessage 与 lan_url QR 透传
            fakeCore.nextSubmitState = ActionState.DONE
            assertTrue(adapter.cancelReplyRequest("h1", "g1", "evt_2").isSuccess)
            assertEquals(Triple("h1", "g1", "evt_2"), fakeCore.lastCancelReply)

            adapter.saveDraft("group::h1::g1", "请继续推进")
            assertTrue(adapter.sendGroupMessage("h1", "g1", "请继续推进").isSuccess)
            val sentReq = fakeCore.submittedRequests.last() as ActionRequest.Send
            assertEquals("g1", sentReq.groupId)
            assertEquals(listOf("@foreman"), sentReq.to)
            assertEquals("请继续推进", sentReq.text)
            assertNull(adapter.snapshot.value.drafts["group::h1::g1"])

            val uriPayload = DevicePairingPayload(
                v = 1,
                pairingId = "p3",
                pairingCode = "112233",
                hostId = "h3",
                baseUrl = "https://studio.example.com/ui/",
                lanUrl = "http://192.168.1.9:8848/ui",
                label = "Office",
                expiresAt = "2026-12-26T01:00:00Z"
            )
            assertTrue(adapter.pairHost(uriPayload, "Pixel").isSuccess)
            assertEquals("https://studio.example.com", fakeCore.lastPairBaseUrl)
            assertTrue(fakeCore.lastPairQr.orEmpty().contains(""""lan_url":"http://192.168.1.9:8848""""))
        } finally {
            scope.cancel()
        }
    }

    @Test
    fun olderSendCannotClearNewDraftAndFailureKeepsTheCurrentDraft() = runTest {
        val fake = FakeClientCore()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
        try {
            val adapter = RustClientCoreAdapter(fake, InMemoryQueuePersistence(), scope)
            val key = "group::h1::g1"
            adapter.saveDraft(key, "first")
            fake.onSubmit = { adapter.saveDraft(key, "second") }
            adapter.sendGroupMessage("h1", "g1", "first").getOrThrow()
            assertEquals("second", adapter.snapshot.value.drafts[key])
            fake.onSubmit = {}
            fake.nextSubmitState = ActionState.FAILED
            assertTrue(adapter.sendGroupMessage("h1", "g1", "second").isFailure)
            assertEquals("second", adapter.snapshot.value.drafts[key])
            fake.nextSubmitState = ActionState.PENDING
            assertTrue(adapter.sendGroupMessage("h1", "g1", "second").getOrThrow().queued)
            assertNull(adapter.snapshot.value.drafts[key])
        } finally {
            scope.cancel()
        }
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun pendingGroupSendLocksOnlyThatGroupAndReportsQueued() = runTest {
        Dispatchers.setMain(StandardTestDispatcher(testScheduler))
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
        val release = CompletableDeferred<Unit>()
        try {
            val fake = FakeClientCore()
            fake.nextSubmitState = ActionState.PENDING
            fake.onSubmit = { release.await() }
            val vm = CompanionViewModel(
                RustClientCoreAdapter(fake, InMemoryQueuePersistence(), scope),
                object : BiometricPreferenceStore {
                    override fun isEnabled() = false
                    override fun setEnabled(enabled: Boolean) = Unit
                }
            )
            val feedback = async { vm.feedback.first() }
            repeat(2) { vm.sendGroupMessage("h1", "g1", "send once") }
            runCurrent()
            assertEquals(setOf("h1" to "g1"), vm.sendingGroups.value)
            release.complete(Unit)
            assertEquals(R.string.feedback_queued_offline, (feedback.await() as UiText.Resource).resId)
            assertEquals(1, fake.submittedRequests.size)
            assertTrue(vm.sendingGroups.value.isEmpty())
        } finally {
            release.complete(Unit)
            scope.cancel()
            Dispatchers.resetMain()
        }
    }

    private class FakeClientCore : ClientCoreInterface {
        var onSubmit: suspend () -> Unit = {}
        val submittedRequests = mutableListOf<ActionRequest>()
        var lastMarkRead: Triple<String, String, String>? = null
        var lastCancelReply: Triple<String, String, String>? = null
        var lastPairBaseUrl: String? = "UNSET"
        var lastPairQr: String? = null
        var lastRelayAuthToken: String? = null
        var lastSetRelay: Triple<String, String?, String?>? = null
        var lastPushRegister: Pair<String, RustPushPlatform>? = null
        var nextSubmitState: ActionState = ActionState.DONE

        private val host = HostView(
            hostId = "h1",
            baseUrl = "http://192.168.1.8:8848",
            label = "Mac Studio",
            deviceId = "dev_1",
            scopes = listOf(RustDeviceScope.READ, RustDeviceScope.REPLY, RustDeviceScope.APPROVE),
            status = HostStatus.ONLINE,
            syncedAt = "2026-12-26T00:00:00Z",
            relayUrl = "https://relay.example.com",
            e2eeFingerprint = "AA11-BB22-CC33-DD44",
            transportMode = RustTransportMode.DIRECT
        )

        override fun actions(hostId: String): List<ActionView> = emptyList()
        override suspend fun cancelReplyRequest(hostId: String, groupId: String, sourceEventId: String) {
            lastCancelReply = Triple(hostId, groupId, sourceEventId)
        }
        override fun discardAction(hostId: String, actionId: String): Boolean = true
        override fun hosts(): List<HostView> = listOf(host)

        override fun inbox(): Inbox = Inbox(
            hosts = listOf(host),
            entries = listOf(
                InboxEntry(
                    key = "h1::g1::appr",
                    hostId = "h1",
                    groupId = "g1",
                    actorId = "claude-1",
                    kind = RustNeedsYouKind.WAITING_APPROVAL,
                    since = "2026-12-26T00:00:00Z",
                    summary = "批准发版",
                    eventId = "evt_1",
                    approval = Approval(generation = "2", requestId = "req_7"),
                    questionJson = null,
                    actionState = null
                ),
                InboxEntry(
                    key = "h1::g1::reply",
                    hostId = "h1",
                    groupId = "g1",
                    actorId = "design",
                    kind = RustNeedsYouKind.WAITING_REPLY,
                    since = "2026-12-26T00:01:00Z",
                    summary = "选择通知方案",
                    eventId = "evt_2",
                    approval = null,
                    questionJson = """{"options":[{"id":"A","label":"仅审批响铃"}],"recommended":{"option_id":"A"}}""",
                    actionState = null
                )
            ),
            groups = listOf(
                RustGroupSummary("h1", "g1", "release", 1u, 1u, 2u)
            )
        )

        override suspend fun markRead(hostId: String, groupId: String, eventId: String) {
            lastMarkRead = Triple(hostId, groupId, eventId)
        }

        override fun messages(hostId: String, groupId: String, limit: UInt): List<Message> = emptyList()

        override suspend fun pair(
            baseUrl: String?,
            qrPayload: String,
            deviceName: String,
            label: String
        ): HostView {
            lastPairBaseUrl = baseUrl
            lastPairQr = qrPayload
            lastRelayAuthToken = null
            return host.copy(hostId = "h2", label = label, baseUrl = baseUrl ?: "http://192.168.1.9:8848")
        }

        override suspend fun pairWithRelayToken(
            baseUrl: String?,
            qrPayload: String,
            deviceName: String,
            label: String,
            relayAuthToken: String?
        ): HostView {
            lastPairBaseUrl = baseUrl
            lastPairQr = qrPayload
            lastRelayAuthToken = relayAuthToken
            return host.copy(
                hostId = "h2",
                label = label,
                baseUrl = baseUrl.orEmpty(),
                transportMode = RustTransportMode.RELAY
            )
        }

        override suspend fun setHostRelay(
            hostId: String,
            relayUrl: String?,
            relayAuthToken: String?
        ) {
            lastSetRelay = Triple(hostId, relayUrl, relayAuthToken)
        }

        override suspend fun refresh(): Inbox = inbox()
        override suspend fun refreshHost(hostId: String) = Unit

        override suspend fun registerPush(
            hostId: String,
            platform: RustPushPlatform,
            pushToken: String,
            sandbox: Boolean
        ) {
            lastPushRegister = hostId to platform
        }

        override suspend fun removeHost(hostId: String) = Unit
        override suspend fun setHostAddress(hostId: String, baseUrl: String) = Unit

        override suspend fun submit(
            hostId: String,
            request: ActionRequest,
            idempotencyKey: String?
        ): ActionView {
            submittedRequests.add(request)
            onSubmit()
            val state = nextSubmitState
            nextSubmitState = ActionState.DONE
            return ActionView(
                actionId = idempotencyKey ?: "act_1",
                hostId = hostId,
                request = request,
                state = state,
                createdAt = "2026-12-26T00:02:00Z",
                errorCode = if (state == ActionState.FAILED) "rejected" else null,
                errorDetail = if (state == ActionState.FAILED) "主机拒绝了该操作" else null
            )
        }

        override suspend fun syncMessages(hostId: String, groupId: String, limit: UInt): List<Message> =
            emptyList()

        override suspend fun unregisterPush(hostId: String) = Unit
        override fun listen(): EventListener = throw UnsupportedOperationException("not needed in unit test")
        override suspend fun start() = Unit
        override fun stop() = Unit
    }
}
