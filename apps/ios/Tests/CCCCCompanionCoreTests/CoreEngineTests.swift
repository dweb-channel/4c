import CCCCCompanionCore
import Foundation
import Testing

@Suite("CCCC Companion Core")
struct CoreEngineTests {
    @Test("Ed25519 pairing and request signatures match #22 signing material")
    func ed25519SigningMatchesContract() throws {
        let store = DeviceIdentityStore(secretStore: InMemorySecretStore())
        let identity = try store.loadOrCreateIdentity()

        let pairSig = try identity.signPairing(
            pairingId: "pair_abc123",
            pairingCode: "code_xyz",
            hostId: "host_01"
        )
        let pairMaterial = DeviceSigningIdentity.pairingSigningMaterial(
            pairingId: "pair_abc123",
            pairingCode: "code_xyz",
            hostId: "host_01"
        )
        #expect(
            DeviceSigningIdentity.verify(
                publicKeyBase64: identity.publicKeyBase64,
                signatureBase64: pairSig,
                message: pairMaterial
            )
        )

        let reqSig = try identity.signRequest(
            method: "post",
            pathAndQuery: "/api/v1/needs-you",
            timestamp: 1_766_680_000
        )
        let reqMaterial = DeviceSigningIdentity.requestSigningMaterial(
            method: "POST",
            pathAndQuery: "/api/v1/needs-you",
            timestamp: 1_766_680_000
        )
        #expect(
            DeviceSigningIdentity.verify(
                publicKeyBase64: identity.publicKeyBase64,
                signatureBase64: reqSig,
                message: reqMaterial
            )
        )
    }

    @Test("QRPairingParser parses #22 JSON, cccc:// URL, and rejects expired payloads")
    func qrPairingParser() throws {
        let future = ISO8601DateParser.format(Date().addingTimeInterval(300))
        let json = """
        {
          "v": 1,
          "host_id": "host_studio",
          "host_public_key": "pub_key_b64",
          "pairing_id": "pair_1",
          "pairing_code": "deadbeef",
          "expires_at": "\(future)"
        }
        """
        let parsedJSON = try QRPairingParser.parse(json)
        #expect(parsedJSON.hostId == "host_studio")
        #expect(parsedJSON.pairingId == "pair_1")

        let urlString = "cccc://pair?v=1&host_id=host_2&host_public_key=pk2&pairing_id=p2&pairing_code=c2&base_url=http://192.168.1.9:8848&expires_at=\(future)"
        let parsedURL = try QRPairingParser.parse(urlString)
        #expect(parsedURL.hostId == "host_2")
        #expect(parsedURL.baseURL?.absoluteString == "http://192.168.1.9:8848")

        let past = ISO8601DateParser.format(Date().addingTimeInterval(-60))
        let expiredJSON = """
        {
          "v": 1,
          "host_id": "host_old",
          "host_public_key": "pk",
          "pairing_id": "p_old",
          "pairing_code": "c_old",
          "expires_at": "\(past)"
        }
        """
        #expect(throws: ClientCoreError.pairingExpired) {
            _ = try QRPairingParser.parse(expiredJSON)
        }
    }

    @Test("OfflineActionQueue persists, deduplicates idempotency keys, and isolates unreachable hosts")
    func offlineQueueIsolationAndPersistence() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("cccc-ios-queue-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let hostOffline = HostRecord(
            hostId: "host_offline",
            displayName: "Offline Host",
            baseURL: URL(string: "http://10.0.0.1:8848")!,
            hostPublicKey: "pk1",
            deviceId: "d1",
            deviceName: "iPhone",
            scopes: [.read, .reply, .approve]
        )
        let hostOnline = HostRecord(
            hostId: "host_online",
            displayName: "Online Host",
            baseURL: URL(string: "http://10.0.0.2:8848")!,
            hostPublicKey: "pk2",
            deviceId: "d2",
            deviceName: "iPhone",
            scopes: [.read, .reply, .approve]
        )

        let queue1 = OfflineActionQueue(directoryURL: tempDir)
        let actionA = OfflineAction(
            idempotencyKey: "idem-key-1",
            hostId: hostOffline.hostId,
            groupId: "g1",
            targetItemId: "item1",
            payload: .approve(
                actorId: "release-bot",
                approvalId: "apr1",
                generation: "gen_1",
                interactionKind: "permission",
                sourceEventId: nil,
                note: nil
            )
        )
        let actionB = OfflineAction(
            idempotencyKey: "idem-key-2",
            hostId: hostOnline.hostId,
            groupId: "g2",
            targetItemId: "item2",
            payload: .reply(sourceEventId: "evt2", actorId: "dev", text: "Ship it")
        )

        _ = await queue1.enqueue(actionA)
        _ = await queue1.enqueue(actionA) // 重复 key 自动去重
        _ = await queue1.enqueue(actionB)
        #expect(await queue1.pendingActions().count == 2)

        // 从磁盘重新加载验证持久化
        let queue2 = OfflineActionQueue(directoryURL: tempDir)
        let report = await queue2.flush(
            hostsById: [hostOffline.hostId: hostOffline, hostOnline.hostId: hostOnline]
        ) { action, host in
            if host.hostId == hostOffline.hostId {
                throw ClientCoreError.hostUnreachable("timed out")
            }
            return IdempotentActionReceipt(
                idempotencyKey: action.idempotencyKey,
                action: action.payload.actionName,
                replayed: false
            )
        }

        #expect(report.deliveredKeys == ["idem-key-2"])
        #expect(report.retriedKeys == ["idem-key-1"])
        #expect(report.failedKeys.isEmpty)
        #expect(report.remainingCount == 1)
    }

    @Test("Multi-host refresh isolates revoked/offline hosts while keeping healthy hosts sorted by priority")
    func multiHostIsolationAndPriorityOrder() async {
        let adapter = CompositeClientAdapter(
            liveAdapter: StubMultiHostAdapter(),
            previewAdapter: PreviewClientAdapter()
        )
        let healthy = HostRecord(
            hostId: "host_healthy",
            displayName: "Studio",
            baseURL: URL(string: "http://192.168.1.10:8848")!,
            hostPublicKey: "pk_h",
            deviceId: "d_h",
            deviceName: "iPhone",
            scopes: [.read, .reply, .approve]
        )
        let revoked = HostRecord(
            hostId: "host_revoked",
            displayName: "Old Mac",
            baseURL: URL(string: "http://192.168.1.11:8848")!,
            hostPublicKey: "pk_r",
            deviceId: "d_r",
            deviceName: "iPhone",
            scopes: [.read]
        )

        let outcomes = await adapter.refreshAllHosts([healthy, revoked])
        let byId = Dictionary(uniqueKeysWithValues: outcomes.map { ($0.hostId, $0) })

        #expect(byId["host_revoked"]?.connectionState == .revoked)
        #expect(byId["host_healthy"]?.connectionState == .online)

        let items = byId["host_healthy"]?.summary?.items ?? []
        let sorted = items.sorted { $0.kind.priorityRank < $1.kind.priorityRank }
        #expect(sorted.map(\.kind) == [.waitingApproval, .waitingReply, .memberError])
    }

    @Test("NeedsYouItem parses #22 waiting_approval and nested question action_payload")
    func parsesIssue22ActionPayloads() {
        let approval = NeedsYouItem(
            hostId: "h1",
            groupId: "g1",
            actorId: "bot",
            kind: .waitingApproval,
            since: ISO8601DateParser.format(),
            summary: "Run deploy",
            actionPayload: .object([
                "generation": .string("gen_9"),
                "request_id": .string("req_42"),
                "interaction_kind": .string("permission"),
                "title": .string("cargo publish --dry-run"),
            ])
        )
        #expect(approval.generation == "gen_9")
        #expect(approval.approvalId == "req_42")
        #expect(approval.interactionKind == "permission")
        #expect(approval.detailPrompt == "cargo publish --dry-run")

        let reply = NeedsYouItem(
            hostId: "h1",
            groupId: "g1",
            actorId: "arch",
            kind: .waitingReply,
            since: ISO8601DateParser.format(),
            summary: "Choose mode",
            actionPayload: .object([
                "source_event_id": .string("evt_7"),
                "question": .object([
                    "prompt": .string("Which transport?"),
                    "recommended": .object(["option_id": .string("A")]),
                    "options": .array([
                        .object(["id": .string("A"), "label": .string("Direct")]),
                        .object(["id": .string("B"), "label": .string("Relay")]),
                    ]),
                ]),
            ])
        )
        #expect(reply.sourceEventId == "evt_7")
        #expect(reply.detailPrompt == "Which transport?")
        #expect(reply.quickOptions.count == 2)
        #expect(reply.quickOptions.first?.isRecommended == true)
    }

    @Test("Push registration unwraps #22 result.push_device and Keychain sanitizes unsigned access group")
    func pushUnwrapAndKeychainAccessGroupSanitization() throws {
        let wrappedJSON = """
        {
          "ok": true,
          "result": {
            "push_device": {
              "push_device_id": "pd_1",
              "device_id": "dev_1",
              "platform": "apns",
              "sandbox": true,
              "registered_at": "2026-12-25T17:50:00Z",
              "updated_at": "2026-12-25T17:50:00Z"
            }
          }
        }
        """
        let decoded = try LANHTTPClientAdapter.decodePushDeviceView(from: Data(wrappedJSON.utf8))
        #expect(decoded.pushDeviceId == "pd_1")
        #expect(decoded.platform == .apns)
        #expect(decoded.sandbox == true)

        #expect(KeychainSecretStore.sanitizeAccessGroup("$(AppIdentifierPrefix)io.cccc.companion.shared") == nil)
        #expect(KeychainSecretStore.sanitizeAccessGroup("TEAMID1234.io.cccc.companion.shared") == "TEAMID1234.io.cccc.companion.shared")
    }

    @Test("RustClientCoreAdapter maps multi-host refresh, QR pairing, actions, and markRead cleanly")
    func rustClientCoreAdapterBridge() async throws {
        let backend = StubRustCoreBackend()
        let adapter = RustClientCoreAdapter(backend: backend)

        let onlineHost = HostRecord(
            hostId: "host_a",
            displayName: "Studio",
            baseURL: URL(string: "http://192.168.1.24:8848")!,
            hostPublicKey: "pk_a",
            deviceId: "dev_a",
            deviceName: "iPhone",
            scopes: [.read, .reply, .approve]
        )
        let revokedHost = HostRecord(
            hostId: "host_b",
            displayName: "Old Mac",
            baseURL: URL(string: "http://192.168.1.25:8848")!,
            hostPublicKey: "pk_b",
            deviceId: "dev_b",
            deviceName: "iPhone",
            scopes: [.read]
        )

        let outcomes = await adapter.refreshManagedHosts([onlineHost, revokedHost])
        #expect(outcomes?.count == 2)
        let byId = Dictionary(uniqueKeysWithValues: (outcomes ?? []).map { ($0.hostId, $0) })
        #expect(byId["host_a"]?.connectionState == .online)
        #expect(byId["host_a"]?.summary?.items.first?.approvalId == "req_1")
        #expect(byId["host_b"]?.connectionState == .revoked)

        let approveAction = OfflineAction(
            idempotencyKey: "k_decide",
            hostId: "host_a",
            groupId: "g_1",
            targetItemId: "item_1",
            payload: .approve(
                actorId: "bot",
                approvalId: "req_1",
                generation: "gen_2",
                interactionKind: "permission",
                sourceEventId: nil,
                note: nil
            )
        )
        let receipt = try await adapter.executeAction(approveAction, host: onlineHost)
        #expect(receipt.idempotencyKey == "k_decide")
        #expect(receipt.isQueued == false)
        #expect(await backend.lastCommand == .decide(
            groupId: "g_1",
            actorId: "bot",
            generation: "gen_2",
            requestId: "req_1",
            allow: true
        ))

        await backend.setNextSubmitState(.pending)
        let queuedReceipt = try await adapter.executeAction(approveAction, host: onlineHost)
        #expect(queuedReceipt.isQueued == true)

        await backend.setNextSubmitState(.failed)
        await #expect(throws: ClientCoreError.self) {
            _ = try await adapter.executeAction(approveAction, host: onlineHost)
        }
        await backend.setNextSubmitState(.done)

        try await adapter.markRead(host: onlineHost, groupId: "g_1", eventId: "evt_99")
        #expect(await backend.lastMarkRead == "host_a::g_1::evt_99")

        let qrPayload = DevicePairingPayload(
            hostId: "host_c",
            hostPublicKey: "pk_c",
            pairingId: "pair_c",
            pairingCode: "code_c",
            expiresAt: ISO8601DateParser.format(Date().addingTimeInterval(300)),
            baseURL: URL(string: "http://192.168.1.30:8848")
        )
        let paired = try await adapter.pairWithQR(
            payload: qrPayload,
            endpoint: nil,
            hostDisplayName: "Office Mac",
            deviceName: "iPhone",
            identityStore: DeviceIdentityStore(secretStore: InMemorySecretStore())
        )
        #expect(paired.hostId == "host_c")
        #expect(paired.baseURL.absoluteString == "http://192.168.1.30:8848")
        #expect(await backend.lastPairBaseUrl == nil)

        // 验证纯中转 QR 解析、pairWithRelayToken、setHostRelay 及 E2EE/TransportMode 映射
        let relayQR = """
        {
          "v": 1,
          "host_id": "host_relay",
          "host_public_key": "pk_r",
          "pairing_id": "pair_r",
          "pairing_code": "code_r",
          "expires_at": "2099-01-01T00:00:00Z",
          "relay_url": "https://relay.example.com",
          "host_e2ee_public_key": "e2ee_pub_key_b64"
        }
        """
        let parsedRelayQR = try QRPairingParser.parse(relayQR)
        #expect(parsedRelayQR.relayURL?.absoluteString == "https://relay.example.com")
        #expect(parsedRelayQR.hostE2eePublicKey == "e2ee_pub_key_b64")

        let relayPaired = try await adapter.pairWithQR(
            payload: parsedRelayQR,
            endpoint: nil,
            hostDisplayName: "Remote Mac",
            deviceName: "iPhone",
            relayAuthToken: "secret-pass",
            identityStore: DeviceIdentityStore(secretStore: InMemorySecretStore())
        )
        #expect(relayPaired.transportMode == .relay)
        #expect(relayPaired.relayUrl == "https://relay.example.com")
        #expect(relayPaired.e2eeFingerprint == "ABCD-1234-EF56")
        #expect(await backend.lastRelayToken == "secret-pass")

        try await adapter.setHostRelay(
            host: relayPaired,
            relayUrl: "https://relay2.example.com",
            relayAuthToken: "new-pass"
        )
        #expect(await backend.lastSetRelay == "host_relay|https://relay2.example.com|new-pass")
    }

    @Test("LANHTTPClientAdapter uses inbox/user/read, supports tokenless pairing, and SecretStore distinguishes lock errors")
    func lanFallbackMarkReadAndTokenlessPairing() throws {
        let action = OfflineAction(
            idempotencyKey: "k_read",
            hostId: "h1",
            groupId: "g_alpha",
            targetItemId: "t1",
            payload: .markRead(actorId: "bot", eventId: "evt_42")
        )
        let parts = LANHTTPClientAdapter.buildActionRequestParts(action)
        #expect(parts.path == "/api/v1/groups/g_alpha/inbox/user/read")
        #expect(parts.body["event_id"]?.stringValue == "evt_42")

        let tokenlessJSON = """
        {
          "host_id": "host_1",
          "device": {
            "device_id": "dev_1",
            "device_name": "iPhone",
            "public_key": "pk",
            "scopes": ["read", "reply", "approve"],
            "allowed_groups": [],
            "paired_at": "2026-12-26T00:00:00Z"
          }
        }
        """
        let decoded = try JSONDecoder().decode(PairingExchangeResponse.self, from: Data(tokenlessJSON.utf8))
        #expect(decoded.deviceToken.isEmpty)

        let secretStore = InMemorySecretStore()
        #expect(try secretStore.readSecretThrowing(account: "missing") == nil)
        secretStore.setSimulatedFailure("Device is locked")
        #expect(throws: (any Error).self) {
            _ = try secretStore.readSecretThrowing(account: "missing")
        }

        // App Group 动态解析过滤未展开占位符，支持真机自定义 group ID
        #expect(CompanionAppGroup.sanitizeIdentifier("$(CCCC_APP_GROUP_ID)") == nil)
        #expect(CompanionAppGroup.sanitizeIdentifier("group.com.acme.cccc") == "group.com.acme.cccc")
    }

    @Test("Localization covers English, Simplified Chinese, and Japanese with zero missing keys")
    func trilingualLocalizationCompleteness() {
        #expect(L10n.missingKeys(for: .en).isEmpty)
        #expect(L10n.missingKeys(for: .zhHans).isEmpty)
        #expect(L10n.missingKeys(for: .ja).isEmpty)

        #expect(CompanionLanguage.resolveSystemPreferred(["zh-Hans-CN", "en-US"]) == .zhHans)
        #expect(CompanionLanguage.resolveSystemPreferred(["ja-JP", "en-US"]) == .ja)
        #expect(CompanionLanguage.resolveSystemPreferred(["en-GB"]) == .en)
        #expect(CompanionLanguage.resolveSystemPreferred(["fr-FR"]) == .en)

        #expect(L10n.t("inbox.title", language: .en) == "Needs you")
        #expect(L10n.t("inbox.title", language: .zhHans) == "待你处理")
        #expect(L10n.t("inbox.title", language: .ja) == "要対応")
        #expect(L10n.f("inbox.connected_to_host", "Mac Studio", language: .zhHans) == "已连接 Mac Studio")
        #expect(L10n.f("inbox.connected_to_host", "Mac Studio", language: .ja) == "Mac Studio に接続中")
    }

    @Test("Offline action semantic matcher bridges Rust action IDs and host removal clears group filter")
    @MainActor
    func offlineActionSemanticMatchingAndHostRemovalFilterReset() async {
        let item = NeedsYouItem(
            hostId: "host_1",
            groupId: "g_alpha",
            actorId: "release-bot",
            kind: .waitingApproval,
            since: ISO8601DateParser.format(),
            summary: "Approve build",
            actionPayload: .object([
                "generation": .string("gen_1"),
                "request_id": .string("req_77"),
            ])
        )
        let rustStyleAction = OfflineAction(
            idempotencyKey: "rust_act_99",
            hostId: "host_1",
            groupId: "g_alpha",
            targetItemId: "host_1::g_alpha::rust_act_99",
            payload: .approve(
                actorId: "release-bot",
                approvalId: "req_77",
                generation: "gen_1",
                interactionKind: "permission",
                sourceEventId: nil,
                note: nil
            )
        )
        let otherHostAction = OfflineAction(
            idempotencyKey: "rust_act_100",
            hostId: "host_2",
            groupId: "g_alpha",
            targetItemId: "host_2::g_alpha::rust_act_100",
            payload: .approve(
                actorId: "release-bot",
                approvalId: "req_77",
                generation: "gen_1",
                interactionKind: "permission",
                sourceEventId: nil,
                note: nil
            )
        )
        #expect(CompanionStore.offlineActionMatches(rustStyleAction, item: item))
        #expect(!CompanionStore.offlineActionMatches(otherHostAction, item: item))

        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("cccc-ios-store-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let store = CompanionStore(
            adapter: CompositeClientAdapter(liveAdapter: StubMultiHostAdapter(), previewAdapter: PreviewClientAdapter()),
            hostStore: HostStore(directoryURL: tempDir),
            identityStore: DeviceIdentityStore(secretStore: InMemorySecretStore()),
            offlineQueue: OfflineActionQueue(directoryURL: tempDir),
            snapshotDirectoryURL: tempDir,
            seedDemoIfEmpty: true
        )
        await store.bootstrap()
        let firstHost = store.hosts.first!
        store.selectedHostId = nil
        store.selectedGroupKey = "\(firstHost.hostId)::g_any"
        await store.revokeAndRemoveHost(firstHost)
        #expect(store.selectedGroupKey == nil)
    }

    @Test("Drafts persist across store reloads, clear on reply, and CompanionDeepLink round-trips widget items")
    @MainActor
    func draftsPersistenceAndWidgetDeepLink() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("cccc-ios-drafts-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let store1 = CompanionStore(
            adapter: CompositeClientAdapter(liveAdapter: StubMultiHostAdapter(), previewAdapter: PreviewClientAdapter()),
            hostStore: HostStore(directoryURL: tempDir),
            identityStore: DeviceIdentityStore(secretStore: InMemorySecretStore()),
            offlineQueue: OfflineActionQueue(directoryURL: tempDir),
            snapshotDirectoryURL: tempDir,
            seedDemoIfEmpty: true
        )
        await store1.bootstrap()
        let row = store1.needsYouRows.first!
        store1.saveDraft("Proceed with canary rollout", for: row.id)
        #expect(store1.needsYouRows.first(where: { $0.id == row.id })?.hasDraft == true)

        // 重建 Store 验证草稿跨冷启动持久化
        let store2 = CompanionStore(
            adapter: CompositeClientAdapter(liveAdapter: StubMultiHostAdapter(), previewAdapter: PreviewClientAdapter()),
            hostStore: HostStore(directoryURL: tempDir),
            identityStore: DeviceIdentityStore(secretStore: InMemorySecretStore()),
            offlineQueue: OfflineActionQueue(directoryURL: tempDir),
            snapshotDirectoryURL: tempDir,
            seedDemoIfEmpty: true
        )
        await store2.bootstrap()
        #expect(store2.draft(for: row.id) == "Proceed with canary rollout")

        let accepted = await store2.reply(to: row.item, text: store2.draft(for: row.id))
        #expect(accepted)
        #expect(store2.draft(for: row.id).isEmpty)

        // 深链往返与旧版 PreviewItem JSON 兼容解码
        let itemURL = CompanionDeepLink.itemURL(itemId: "h1::g1::e1", hostId: "h1", groupId: "g1")!
        #expect(CompanionDeepLink.parse(itemURL) == .item(hostId: "h1", groupId: "g1", itemId: "h1::g1::e1"))
        #expect(CompanionDeepLink.parse(CompanionDeepLink.inboxURL) == .inbox)

        let legacyItemJSON = """
        {"id":"old-1","hostName":"Studio","groupTitle":"core","actorId":"bot","kind":"waiting_approval","summary":"Approve"}
        """
        let decodedLegacy = try JSONDecoder().decode(
            CompanionWidgetSnapshot.PreviewItem.self,
            from: Data(legacyItemJSON.utf8)
        )
        #expect(decodedLegacy.hostId.isEmpty)
        #expect(decodedLegacy.groupId.isEmpty)
    }

    @Test("Group chat send routes via /send and Rust .send, appends message, and clears group draft")
    @MainActor
    func groupChatSendFlowAndContract() async throws {
        let sendAction = OfflineAction(
            idempotencyKey: "k_send",
            hostId: "h1",
            groupId: "g_core",
            targetItemId: CompanionStore.groupChatDraftKey(hostId: "h1", groupId: "g_core"),
            payload: .reply(sourceEventId: nil, actorId: "@foreman", text: "Check CI status")
        )
        let parts = LANHTTPClientAdapter.buildActionRequestParts(sendAction)
        #expect(parts.path == "/api/v1/groups/g_core/send")
        #expect(parts.body["to"]?.arrayValue?.first?.stringValue == "@foreman")

        let rustCmd = try RustClientCoreAdapter.makeActionCommand(from: sendAction)
        #expect(rustCmd == .send(groupId: "g_core", to: ["@foreman"], text: "Check CI status"))

        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("cccc-ios-groupchat-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let store = CompanionStore(
            adapter: CompositeClientAdapter(liveAdapter: StubMultiHostAdapter(), previewAdapter: PreviewClientAdapter()),
            hostStore: HostStore(directoryURL: tempDir),
            identityStore: DeviceIdentityStore(secretStore: InMemorySecretStore()),
            offlineQueue: OfflineActionQueue(directoryURL: tempDir),
            snapshotDirectoryURL: tempDir,
            seedDemoIfEmpty: true
        )
        await store.bootstrap()
        let targetGroup = store.workingGroups.first!
        let draftKey = CompanionStore.groupChatDraftKey(hostId: targetGroup.hostId, groupId: targetGroup.groupId)
        store.saveDraft("Run smoke tests", for: draftKey)

        let sent = await store.sendGroupMessage(
            hostId: targetGroup.hostId,
            groupId: targetGroup.groupId,
            recipient: "@foreman",
            text: "Run smoke tests"
        )
        #expect(sent)
        #expect(store.draft(for: draftKey).isEmpty)
        let threadKey = "\(targetGroup.hostId)::\(targetGroup.groupId)"
        #expect(store.threadMessagesByKey[threadKey]?.last?.text == "Run smoke tests")
    }

    @Test("AppVersion comparison, iOS-only release parsing, update banner dismissal and TestFlight fallback")
    @MainActor
    func appUpdateVersionParsingAndCheckerFlow() async throws {
        // 语义化版本与 build 号对比
        let v1b2 = try #require(AppVersion(shortVersion: "0.1.0", build: 2))
        let v1b3 = try #require(AppVersion(shortVersion: "ios-v0.1.0+3"))
        let v2 = try #require(AppVersion(shortVersion: "v0.2.0"))
        #expect(v1b2 < v1b3)
        #expect(v1b3 < v2)
        #expect(!(v2 < v1b2))

        // GitHub Releases 严格忽略桌面端 v0.4.87，仅匹配 ios-v* 并优先提取 TestFlight 链接
        let ghJSON = """
        [
          {
            "tag_name": "v0.4.87",
            "html_url": "https://github.com/dweb-channel/4c/releases/tag/v0.4.87",
            "body": "Desktop release"
          },
          {
            "tag_name": "ios-v0.1.0+3",
            "html_url": "https://github.com/dweb-channel/4c/releases/tag/ios-v0.1.0+3",
            "body": "## What's New\\nMarkdown bubbles and update checker.\\nhttps://testflight.apple.com/join/abcd1234"
          }
        ]
        """
        let parsedGH = try #require(AppUpdateParser.parseGitHubIOSReleases(Data(ghJSON.utf8)))
        #expect(parsedGH.version == "0.1.0")
        #expect(parsedGH.build == 3)
        #expect(parsedGH.downloadURL?.absoluteString == "https://testflight.apple.com/join/abcd1234")

        // App Store Lookup 解析
        let lookupJSON = """
        {
          "resultCount": 1,
          "results": [
            {
              "version": "0.2.0",
              "trackViewUrl": "https://apps.apple.com/app/id123456789",
              "releaseNotes": "Faster live sync."
            }
          ]
        }
        """
        let parsedStore = try #require(AppUpdateParser.parseAppStoreLookup(Data(lookupJSON.utf8)))
        #expect(parsedStore.version == "0.2.0")
        #expect(parsedStore.downloadURL?.absoluteString == "https://apps.apple.com/app/id123456789")

        // AppUpdateChecker 端到端：发现更新 → 同版本忽略 → TestFlight 无显式 URL 回退 itms-beta://
        let suiteName = "cccc.test.update.\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: suiteName))
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let manifestJSON = #"{"version":"0.1.0","build":4,"notes":"Bug fixes"}"#
        let checker = AppUpdateChecker(
            currentVersion: v1b2,
            bundleId: "io.cccc.companion.test",
            isTestFlightBuild: true,
            manifestURL: URL(string: "https://example.invalid/ios-latest.json"),
            githubReleasesURL: nil,
            userDefaults: defaults,
            fetchData: { _ in Data(manifestJSON.utf8) }
        )

        await checker.checkNow()
        let update = try #require(checker.bannerUpdate)
        #expect(update.updateIdentifier == "0.1.0+4")
        #expect(checker.resolvedActionURL(for: update) == AppUpdateChecker.testFlightAppURL)

        checker.dismissBanner(for: update)
        #expect(checker.bannerUpdate == nil)
        #expect(checker.availableUpdate == update)

        // 当 App Store 返回空结果且 GitHub 私有仓库返回 404 时，手动检查应判定为已是最新，不误报错误
        let upToDateChecker = AppUpdateChecker(
            currentVersion: v1b2,
            bundleId: "io.cccc.companion.unlisted",
            isTestFlightBuild: true,
            manifestURL: nil,
            githubReleasesURL: URL(string: "https://api.github.com/repos/example/private/releases"),
            userDefaults: defaults,
            fetchData: { url in
                if url.host?.contains("itunes.apple.com") == true {
                    return Data(#"{"resultCount":0,"results":[]}"#.utf8)
                }
                throw URLError(.fileDoesNotExist)
            }
        )
        await upToDateChecker.checkNow()
        if case .upToDate = upToDateChecker.status {
            #expect(true)
        } else {
            Issue.record("Expected .upToDate when unlisted app and 404 repo, got \(upToDateChecker.status)")
        }
    }

    @Test("Host rename alias and per-group last recipient persist across store restarts")
    @MainActor
    func hostRenameAndRecipientMemoryPersistence() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("cccc-ios-prefs-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let store1 = CompanionStore(
            adapter: CompositeClientAdapter(liveAdapter: StubMultiHostAdapter(), previewAdapter: PreviewClientAdapter()),
            hostStore: HostStore(directoryURL: tempDir),
            identityStore: DeviceIdentityStore(secretStore: InMemorySecretStore()),
            offlineQueue: OfflineActionQueue(directoryURL: tempDir),
            snapshotDirectoryURL: tempDir,
            seedDemoIfEmpty: true
        )
        await store1.bootstrap()
        let host = try #require(store1.hosts.first)
        await store1.renameHost(host, displayName: "Office Mac Studio")
        store1.saveLastRecipient("dev", forHostId: host.hostId, groupId: "g_core")
        #expect(store1.hosts.first(where: { $0.hostId == host.hostId })?.displayName == "Office Mac Studio")
        #expect(store1.lastRecipient(forHostId: host.hostId, groupId: "g_core") == "dev")

        // 重新启动新实例验证别名与收件人记忆持久化
        let store2 = CompanionStore(
            adapter: CompositeClientAdapter(liveAdapter: StubMultiHostAdapter(), previewAdapter: PreviewClientAdapter()),
            hostStore: HostStore(directoryURL: tempDir),
            identityStore: DeviceIdentityStore(secretStore: InMemorySecretStore()),
            offlineQueue: OfflineActionQueue(directoryURL: tempDir),
            snapshotDirectoryURL: tempDir,
            seedDemoIfEmpty: true
        )
        await store2.bootstrap()
        #expect(store2.hosts.first(where: { $0.hostId == host.hostId })?.displayName == "Office Mac Studio")
        #expect(store2.lastRecipient(forHostId: host.hostId, groupId: "g_core") == "dev")
    }

    @Test("NeedsYouSummaryFormatter strips markdown noise, collapses leading newlines, and falls back cleanly")
    func summaryFormatterCleansAndFallsBack() {
        let withMarkdown = NeedsYouSummaryFormatter.clean(
            "\n\n  本周定时更新草稿已发送，**尚未提交钉钉**。查看 [周报](https://example.com) 与 `T-5149`  \n第二行"
        )
        #expect(withMarkdown == "本周定时更新草稿已发送，尚未提交钉钉。查看 周报 与 T-5149")

        let emptyWithPrompt = NeedsYouItem(
            hostId: "h1",
            groupId: "g1",
            actorId: "claude-1",
            kind: .waitingReply,
            since: ISO8601DateParser.format(),
            summary: "\n   \n",
            actionPayload: .object([
                "question": .object(["prompt": .string("## 要不要合并 **自动切换**？")]),
            ])
        )
        #expect(emptyWithPrompt.displaySummary == "要不要合并 自动切换？")

        let totallyEmpty = NeedsYouItem(
            hostId: "h1",
            groupId: "g1",
            actorId: "claude-1",
            kind: .waitingReply,
            since: ISO8601DateParser.format(),
            summary: "   \n\t  "
        )
        #expect(!totallyEmpty.displaySummary.isEmpty)
    }

    @Test("Server rejection codes localize cleanly and never expose raw requester_unknown text")
    func serverRejectionLocalization() {
        let rawDetail = "the ledger cannot confirm the Actor that asked is still the same; close the request or send a new message"
        let byCode = ClientCoreError.serverRejected(
            statusCode: 400,
            code: "requester_unknown",
            message: rawDetail
        )
        #expect(byCode.isStaleRequesterError)
        #expect(!byCode.localizedDescription.contains("ledger"))

        let zhByCode = ClientCoreError.localizedServerRejection(
            statusCode: 400,
            code: "requester_unknown",
            message: rawDetail,
            language: .zhHans
        )
        #expect(zhByCode.contains("无法确认原提问成员"))

        let byLegacyMessage = ClientCoreError.serverRejected(
            statusCode: 400,
            code: nil,
            message: rawDetail
        )
        #expect(byLegacyMessage.isStaleRequesterError)
        let zhByLegacy = ClientCoreError.localizedServerRejection(
            statusCode: 400,
            code: nil,
            message: rawDetail,
            language: .zhHans
        )
        #expect(zhByLegacy == zhByCode)

        let closed = ClientCoreError.serverRejected(
            statusCode: 409,
            code: "reply_request_closed",
            message: "reply request is already cancelled"
        )
        #expect(closed.isRequestAlreadyClosed)
        let zhClosed = ClientCoreError.localizedServerRejection(
            statusCode: 409,
            code: "reply_request_closed",
            message: "reply request is already cancelled",
            language: .zhHans
        )
        #expect(zhClosed.contains("已答复或已关闭"))
    }

    @Test("Stale requester error marks row dismissible and dismissReplyRequest clears it via backend")
    @MainActor
    func staleRequesterMarksDismissibleAndDismisses() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("cccc-ios-dismiss-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let backend = StubRustCoreBackend()
        await backend.setNextSubmitResult(
            state: .failed,
            errorCode: "requester_unknown",
            errorDetail: "the ledger cannot confirm the Actor that asked is still the same"
        )
        await backend.seedWaitingReply(
            hostId: "host_a",
            groupId: "g_1",
            actorId: "claude-1",
            eventId: "evt_stale_1",
            summary: "「备用 Profile」做好了，要不要合并？"
        )

        let rustAdapter = RustClientCoreAdapter(backend: backend)
        let hostStore = HostStore(directoryURL: tempDir)
        let host = HostRecord(
            hostId: "host_a",
            displayName: "Studio",
            baseURL: URL(string: "http://192.168.1.24:8848")!,
            hostPublicKey: "pk",
            deviceId: "dev_a",
            deviceName: "iPhone",
            scopes: [.read, .reply, .approve]
        )
        try await hostStore.saveHosts([host])

        let store = CompanionStore(
            adapter: CompositeClientAdapter(liveAdapter: rustAdapter, previewAdapter: PreviewClientAdapter()),
            hostStore: hostStore,
            identityStore: DeviceIdentityStore(secretStore: InMemorySecretStore()),
            offlineQueue: OfflineActionQueue(directoryURL: tempDir),
            snapshotDirectoryURL: tempDir,
            seedDemoIfEmpty: false
        )
        await store.bootstrap()

        let row = try #require(store.needsYouRows.first(where: { $0.item.sourceEventId == "evt_stale_1" }))
        let accepted = await store.selectOption(
            item: row.item,
            option: QuickOption(id: "A", label: "合并构建")
        )
        #expect(!accepted)
        #expect(store.staleRequesterItemIds.contains(row.id))

        let dismissed = await store.dismissReplyRequest(item: row.item)
        #expect(dismissed)
        #expect(await backend.lastCancelled == "host_a::g_1::evt_stale_1")
        #expect(!store.staleRequesterItemIds.contains(row.id))
        #expect(!store.needsYouRows.contains(where: { $0.id == row.id }))
    }
}

private actor StubRustCoreBackend: RustCoreBackend {
    var lastCommand: RustActionCommand?
    var lastMarkRead: String?
    var lastCancelled: String?
    var lastPairBaseUrl: String?
    var lastRelayToken: String?
    var lastSetRelay: String?
    var nextSubmitState: RustActionDeliveryState = .done
    var nextSubmitErrorCode: String?
    var nextSubmitErrorDetail: String?
    private nonisolated(unsafe) var extraEntries: [RustInboxEntrySnapshot] = []

    func setNextSubmitState(_ state: RustActionDeliveryState) {
        nextSubmitState = state
        nextSubmitErrorCode = nil
        nextSubmitErrorDetail = state == .failed ? "Rejected by host" : nil
    }

    func setNextSubmitResult(
        state: RustActionDeliveryState,
        errorCode: String?,
        errorDetail: String?
    ) {
        nextSubmitState = state
        nextSubmitErrorCode = errorCode
        nextSubmitErrorDetail = errorDetail
    }

    func seedWaitingReply(
        hostId: String,
        groupId: String,
        actorId: String,
        eventId: String,
        summary: String
    ) {
        extraEntries.append(
            RustInboxEntrySnapshot(
                key: "\(hostId)::\(groupId)::\(eventId)",
                hostId: hostId,
                groupId: groupId,
                actorId: actorId,
                kind: .waitingReply,
                since: ISO8601DateParser.format(),
                summary: summary,
                eventId: eventId
            )
        )
    }

    nonisolated func hosts() throws -> [RustHostSnapshot] { [] }

    nonisolated func inbox() throws -> RustInboxSnapshot {
        RustInboxSnapshot(
            hosts: [
                RustHostSnapshot(
                    hostId: "host_a",
                    baseUrl: "http://192.168.1.24:8848",
                    label: "Studio",
                    deviceId: "dev_a",
                    scopes: [.read, .reply, .approve],
                    status: .online,
                    syncedAt: ISO8601DateParser.format()
                ),
                RustHostSnapshot(
                    hostId: "host_b",
                    baseUrl: "http://192.168.1.25:8848",
                    label: "Old Mac",
                    deviceId: "dev_b",
                    scopes: [.read],
                    status: .revoked,
                    syncedAt: nil
                ),
            ],
            entries: [
                RustInboxEntrySnapshot(
                    key: "host_a::g_1::req_1",
                    hostId: "host_a",
                    groupId: "g_1",
                    actorId: "bot",
                    kind: .waitingApproval,
                    since: ISO8601DateParser.format(),
                    summary: "Approve release",
                    eventId: "evt_1",
                    approvalGeneration: "gen_2",
                    approvalRequestId: "req_1"
                ),
            ] + extraEntries,
            groups: [
                RustGroupSnapshot(
                    hostId: "host_a",
                    groupId: "g_1",
                    title: "core",
                    unreadCount: 1,
                    runningCount: 2,
                    needsYouCount: 1
                ),
            ]
        )
    }

    func refresh() async throws -> RustInboxSnapshot { try inbox() }
    func refreshHost(hostId: String) async throws {}

    func pair(baseUrl: String?, qrPayload: String, deviceName: String, label: String) async throws -> RustHostSnapshot {
        lastPairBaseUrl = baseUrl
        return RustHostSnapshot(
            hostId: "host_c",
            baseUrl: baseUrl ?? "http://192.168.1.30:8848",
            label: label,
            deviceId: "dev_c",
            scopes: [.read, .reply, .approve],
            status: .online,
            syncedAt: ISO8601DateParser.format()
        )
    }

    func pairWithRelayToken(
        baseUrl: String?,
        qrPayload: String,
        deviceName: String,
        label: String,
        relayAuthToken: String?
    ) async throws -> RustHostSnapshot {
        lastPairBaseUrl = baseUrl
        lastRelayToken = relayAuthToken
        return RustHostSnapshot(
            hostId: "host_relay",
            baseUrl: baseUrl ?? "",
            label: label,
            deviceId: "dev_relay",
            scopes: [.read, .reply, .approve],
            status: .online,
            transportMode: .relay,
            relayUrl: "https://relay.example.com",
            e2eeFingerprint: "ABCD-1234-EF56",
            syncedAt: ISO8601DateParser.format()
        )
    }

    func setHostRelay(hostId: String, relayUrl: String?, relayAuthToken: String?) async throws {
        lastSetRelay = "\(hostId)|\(relayUrl ?? "")|\(relayAuthToken ?? "")"
    }

    func submit(hostId: String, command: RustActionCommand, idempotencyKey: String?) async throws -> RustActionSubmission {
        lastCommand = command
        return RustActionSubmission(
            actionId: idempotencyKey ?? "act_1",
            state: nextSubmitState,
            errorCode: nextSubmitErrorCode,
            errorDetail: nextSubmitErrorDetail ?? (nextSubmitState == .failed ? "Rejected by host" : nil)
        )
    }

    func syncMessages(hostId: String, groupId: String, limit: UInt32) async throws -> [ThreadMessage] { [] }

    func markRead(hostId: String, groupId: String, eventId: String) async throws {
        lastMarkRead = "\(hostId)::\(groupId)::\(eventId)"
    }

    func cancelReplyRequest(hostId: String, groupId: String, sourceEventId: String) async throws {
        lastCancelled = "\(hostId)::\(groupId)::\(sourceEventId)"
        extraEntries.removeAll { $0.hostId == hostId && $0.groupId == groupId && $0.eventId == sourceEventId }
    }

    func removeHost(hostId: String) async throws {}
    func registerPush(hostId: String, platform: PushPlatform, pushToken: String, sandbox: Bool) async throws {}
    func start() async throws {}
    nonisolated func stop() {}
}

private struct StubMultiHostAdapter: ClientCoreAdapter {
    func fetchNeedsYou(host: HostRecord) async throws -> NeedsYouSummary {
        if host.hostId == "host_revoked" {
            throw ClientCoreError.unauthorizedRevoked
        }
        return NeedsYouSummary(
            hostId: host.hostId,
            generatedAt: ISO8601DateParser.format(),
            totalCount: 3,
            items: [
                NeedsYouItem(
                    hostId: host.hostId,
                    groupId: "g1",
                    actorId: "ci",
                    kind: .memberError,
                    since: ISO8601DateParser.format(),
                    summary: "Build error"
                ),
                NeedsYouItem(
                    hostId: host.hostId,
                    groupId: "g1",
                    actorId: "architect",
                    kind: .waitingReply,
                    since: ISO8601DateParser.format(),
                    summary: "Pick design"
                ),
                NeedsYouItem(
                    hostId: host.hostId,
                    groupId: "g1",
                    actorId: "release",
                    kind: .waitingApproval,
                    since: ISO8601DateParser.format(),
                    summary: "Approve release"
                ),
            ],
            groups: []
        )
    }

    func executeAction(_ action: OfflineAction, host: HostRecord) async throws -> IdempotentActionReceipt {
        IdempotentActionReceipt(idempotencyKey: action.idempotencyKey, action: action.payload.actionName, replayed: false)
    }

    func fetchGroupContext(host: HostRecord, groupId: String, limit: Int) async throws -> [ThreadMessage] {
        []
    }

    func exchangePairing(
        payload: DevicePairingPayload,
        endpoint: URL,
        deviceName: String,
        identity: DeviceSigningIdentity
    ) async throws -> PairingExchangeResponse {
        throw ClientCoreError.invalidPairingPayload("stub")
    }

    func revokeDevice(host: HostRecord, deviceId: String) async throws {}

    func registerPushToken(host: HostRecord, request: PushDeviceRegisterRequest) async throws -> PushDeviceView {
        throw ClientCoreError.invalidResponse("stub")
    }
}
