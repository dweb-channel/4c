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
