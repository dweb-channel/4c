import Foundation

// MARK: - RustClientCoreAdapter

/// 基于 `#23 crates/cccc-client-core` Swift UniFFI 绑定的 `ClientCoreAdapter` 实现。
///
/// 优势（UI 与 `CompanionStore` 零重写）：
/// - 私钥经 `KeychainSecretStore` 回调仅存系统 Keychain（支持 App/Extension 共享 accessGroup，零明文 Bearer）；
/// - 401 校时与 `host_id` 校验防误删由 Rust `HostApi::call` 内置保障；
/// - 离线幂等动作队列与跨 Host 缓存持久化于 Rust SQLite；
/// - `pair(baseUrl:qrPayload:...)` 自动消费二维码内可达 `base_url`。
public final class RustClientCoreAdapter: ClientCoreAdapter, @unchecked Sendable {
    private let backend: any RustCoreBackend
    private let stateLock = NSLock()
    private var liveEventHandler: (@Sendable (CompanionLiveChange) -> Void)?
    private var listenTask: Task<Void, Never>?

    public init(backend: any RustCoreBackend) {
        self.backend = backend
    }

    public var managesOfflineQueue: Bool { true }
    public var usesPerHostDeviceKeys: Bool { true }

    /// 指示当前构建是否已链接 `CcccClientCoreFFI.xcframework`。
    public static var isNativeLibraryAvailable: Bool {
        #if canImport(CcccClientCoreBindings)
        return true
        #else
        return false
        #endif
    }

    /// 尝试打开 Rust 核心并返回明确结果：
    /// - 未链接 `.xcframework` 时返回 `nil`（允许干净检出环境回退 `LANHTTPClientAdapter`）；
    /// - 已链接 `.xcframework` 但打开 SQLite/Keychain 失败时返回 `.failure`，严禁静默跨密钥空间回退。
    public static func makeDefaultResult(
        secretStore: any SecretStore = KeychainSecretStore(),
        databaseURL: URL? = nil
    ) -> Result<RustClientCoreAdapter, ClientCoreError>? {
        #if canImport(CcccClientCoreBindings)
        let dbURL = databaseURL
            ?? CompanionAppGroup.sharedDirectoryURL().appendingPathComponent("cccc_client_core.sqlite3")
        do {
            let backend = try LiveRustCoreBackend(
                databasePath: dbURL.path,
                secretStore: secretStore
            )
            return .success(RustClientCoreAdapter(backend: backend))
        } catch let error as ClientCoreError {
            return .failure(error)
        } catch {
            return .failure(.invalidResponse(error.localizedDescription))
        }
        #else
        _ = secretStore
        _ = databaseURL
        return nil
        #endif
    }

    /// 若当前构建已包含 `CcccClientCoreFFI.xcframework` 且成功打开，返回适配器；否则返回 `nil`。
    public static func makeDefaultIfAvailable(
        secretStore: any SecretStore = KeychainSecretStore(),
        databaseURL: URL? = nil
    ) -> RustClientCoreAdapter? {
        guard case .success(let adapter) = makeDefaultResult(
            secretStore: secretStore,
            databaseURL: databaseURL
        ) else {
            return nil
        }
        return adapter
    }

    // MARK: - ClientCoreAdapter

    public func fetchNeedsYou(host: HostRecord) async throws -> NeedsYouSummary {
        try await backend.refreshHost(hostId: host.hostId)
        let snapshot = try backend.inbox()
        return Self.makeNeedsYouSummary(hostId: host.hostId, from: snapshot)
    }

    public func executeAction(
        _ action: OfflineAction,
        host: HostRecord
    ) async throws -> IdempotentActionReceipt {
        if case .markRead(_, let eventId) = action.payload {
            let targetEvent = eventId ?? action.targetItemId
            try await backend.markRead(hostId: host.hostId, groupId: action.groupId, eventId: targetEvent)
            return IdempotentActionReceipt(
                idempotencyKey: action.idempotencyKey,
                action: action.payload.actionName,
                replayed: false
            )
        }

        let command = try Self.makeActionCommand(from: action)
        let result = try await backend.submit(
            hostId: host.hostId,
            command: command,
            idempotencyKey: action.idempotencyKey
        )

        if result.state == .failed {
            throw ClientCoreError.serverRejected(
                statusCode: 400,
                code: result.errorCode,
                message: result.errorDetail ?? L10n.t("banner.action_rejected")
            )
        }

        return IdempotentActionReceipt(
            idempotencyKey: action.idempotencyKey,
            action: action.payload.actionName,
            replayed: false,
            receipt: .object([
                "action_id": .string(result.actionId),
                "state": .string(result.state.rawValue),
            ]),
            isQueued: result.state == .pending
        )
    }

    public func cachedGroupMessages(host: HostRecord, groupId: String, limit: Int) async -> [ThreadMessage] {
        (try? backend.cachedMessages(hostId: host.hostId, groupId: groupId, limit: UInt32(max(1, min(limit, 50))))) ?? []
    }

    public func fetchGroupContext(
        host: HostRecord,
        groupId: String,
        limit: Int
    ) async throws -> [ThreadMessage] {
        let clamped = UInt32(max(1, min(limit, 50)))
        return try await backend.syncMessages(hostId: host.hostId, groupId: groupId, limit: clamped)
    }

    public func exchangePairing(
        payload: DevicePairingPayload,
        endpoint: URL,
        deviceName: String,
        identity: DeviceSigningIdentity
    ) async throws -> PairingExchangeResponse {
        let hostView = try await backend.pair(
            baseUrl: endpoint.absoluteString,
            qrPayload: payload.canonicalQRPayloadJSON(),
            deviceName: deviceName,
            label: payload.hostLabel ?? endpoint.host ?? payload.hostId
        )
        let device = PairedDeviceView(
            deviceId: hostView.deviceId,
            deviceName: deviceName,
            publicKey: identity.publicKeyBase64,
            scopes: hostView.scopes,
            allowedGroups: [],
            pairedAt: ISO8601DateParser.format()
        )
        return PairingExchangeResponse(
            hostId: hostView.hostId,
            device: device,
            deviceToken: ""
        )
    }

    public func pairWithQR(
        payload: DevicePairingPayload,
        endpoint: URL?,
        hostDisplayName: String,
        deviceName: String,
        identityStore: DeviceIdentityStore
    ) async throws -> HostRecord {
        try await pairWithQR(
            payload: payload,
            endpoint: endpoint,
            hostDisplayName: hostDisplayName,
            deviceName: deviceName,
            relayAuthToken: nil,
            identityStore: identityStore
        )
    }

    public func pairWithQR(
        payload: DevicePairingPayload,
        endpoint: URL?,
        hostDisplayName: String,
        deviceName: String,
        relayAuthToken: String?,
        identityStore: DeviceIdentityStore
    ) async throws -> HostRecord {
        _ = identityStore
        let cleanLabel = hostDisplayName.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedLabel = cleanLabel.isEmpty
            ? (payload.hostLabel ?? endpoint?.host ?? payload.baseURL?.host ?? payload.relayURL?.host ?? payload.hostId)
            : cleanLabel
        let normalizedToken = relayAuthToken?.trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveToken = (normalizedToken?.isEmpty == false) ? normalizedToken : nil
        let hostView: RustHostSnapshot
        if effectiveToken != nil || payload.relayURL != nil {
            hostView = try await backend.pairWithRelayToken(
                baseUrl: endpoint?.absoluteString,
                qrPayload: payload.canonicalQRPayloadJSON(),
                deviceName: deviceName,
                label: resolvedLabel,
                relayAuthToken: effectiveToken
            )
        } else {
            hostView = try await backend.pair(
                baseUrl: endpoint?.absoluteString,
                qrPayload: payload.canonicalQRPayloadJSON(),
                deviceName: deviceName,
                label: resolvedLabel
            )
        }
        return Self.makeHostRecord(from: hostView, fallbackPublicKey: payload.hostPublicKey, deviceName: deviceName)
    }

    public func setHostRelay(
        host: HostRecord,
        relayUrl: String?,
        relayAuthToken: String?
    ) async throws {
        let trimmedUrl = relayUrl?.trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveUrl = (trimmedUrl?.isEmpty == false) ? trimmedUrl : nil
        let trimmedToken = relayAuthToken?.trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveToken = (trimmedToken?.isEmpty == false) ? trimmedToken : nil
        try await backend.setHostRelay(
            hostId: host.hostId,
            relayUrl: effectiveUrl,
            relayAuthToken: effectiveToken
        )
    }

    public func markRead(host: HostRecord, groupId: String, eventId: String) async throws {
        try await backend.markRead(hostId: host.hostId, groupId: groupId, eventId: eventId)
    }

    public func cancelReplyRequest(host: HostRecord, groupId: String, sourceEventId: String) async throws {
        try await backend.cancelReplyRequest(
            hostId: host.hostId,
            groupId: groupId,
            sourceEventId: sourceEventId
        )
    }

    public func revokeDevice(host: HostRecord, deviceId: String) async throws {
        _ = deviceId
        try await backend.removeHost(hostId: host.hostId)
    }

    public func registerPushToken(
        host: HostRecord,
        request: PushDeviceRegisterRequest
    ) async throws -> PushDeviceView {
        try await backend.registerPush(
            hostId: host.hostId,
            platform: request.platform,
            pushToken: request.deviceToken,
            sandbox: request.sandbox
        )
        let now = ISO8601DateParser.format()
        return PushDeviceView(
            pushDeviceId: "push_\(host.deviceId)",
            deviceId: host.deviceId,
            platform: request.platform,
            sandbox: request.sandbox,
            registeredAt: now,
            updatedAt: now
        )
    }

    public func loadManagedHosts() async -> [HostRecord]? {
        guard let hostViews = try? backend.hosts() else { return nil }
        return hostViews.map { Self.makeHostRecord(from: $0, fallbackPublicKey: "", deviceName: "iPhone") }
    }

    public func refreshManagedHosts(_ hosts: [HostRecord]) async -> [HostRefreshOutcome]? {
        guard !hosts.isEmpty else { return [] }
        do {
            let inbox = try await backend.refresh()
            return Self.makeRefreshOutcomes(requestedHosts: hosts, from: inbox)
        } catch let error as ClientCoreError {
            return hosts.map { host in
                HostRefreshOutcome(
                    hostId: host.hostId,
                    summary: nil,
                    connectionState: error == .unauthorizedRevoked
                        ? .revoked
                        : .offline(reason: error.localizedDescription),
                    error: error
                )
            }
        } catch {
            return hosts.map { host in
                HostRefreshOutcome(
                    hostId: host.hostId,
                    summary: nil,
                    connectionState: .offline(reason: error.localizedDescription),
                    error: .hostUnreachable(error.localizedDescription)
                )
            }
        }
    }

    public func loadManagedPendingActions(for hosts: [HostRecord]) async -> [OfflineAction]? {
        var collected: [OfflineAction] = []
        for host in hosts where !host.isDemo {
            if let hostActions = try? backend.pendingActions(hostId: host.hostId) {
                collected.append(contentsOf: hostActions)
            }
        }
        return collected
    }

    public func discardManagedAction(hostId: String, actionId: String) async -> Bool {
        (try? backend.discardAction(hostId: hostId, actionId: actionId)) ?? false
    }

    public func cachedRefreshOutcomes(for hosts: [HostRecord]) async -> [HostRefreshOutcome]? {
        guard !hosts.isEmpty else { return [] }
        guard let inbox = try? backend.inbox() else { return nil }
        return Self.makeRefreshOutcomes(requestedHosts: hosts, from: inbox)
    }

    public func setOnLiveEvent(_ handler: (@Sendable (CompanionLiveChange) -> Void)?) async {
        let shouldRestart: Bool = stateLock.withLock {
            liveEventHandler = handler
            return listenTask != nil
        }
        if shouldRestart {
            restartListener()
        }
    }

    public func startLiveSync() async {
        restartListener()
        try? await backend.start()
    }

    public func stopLiveSync() async {
        let existing: Task<Void, Never>? = stateLock.withLock {
            let task = listenTask
            listenTask = nil
            return task
        }
        existing?.cancel()
        backend.stop()
    }

    private func restartListener() {
        let (previous, handler): (Task<Void, Never>?, (@Sendable (CompanionLiveChange) -> Void)?) = stateLock.withLock {
            let old = listenTask
            listenTask = nil
            return (old, liveEventHandler)
        }
        previous?.cancel()
        guard let handler else { return }
        let task = backend.startListening(onEvent: handler)
        stateLock.withLock {
            listenTask = task
        }
    }

    // MARK: - Pure Model Conversions (Testable Without XCFramework)

    public static func makeActionCommand(from action: OfflineAction) throws -> RustActionCommand {
        switch action.payload {
        case .approve(let actorId, let approvalId, let generation, _, _, _):
            guard let requestId = approvalId, !requestId.isEmpty,
                  let generation, !generation.isEmpty
            else {
                throw ClientCoreError.invalidPairingPayload("Missing approval generation or request_id.")
            }
            return .decide(
                groupId: action.groupId,
                actorId: actorId,
                generation: generation,
                requestId: requestId,
                allow: true
            )

        case .deny(let actorId, let approvalId, let generation, _, _, _):
            guard let requestId = approvalId, !requestId.isEmpty,
                  let generation, !generation.isEmpty
            else {
                throw ClientCoreError.invalidPairingPayload("Missing approval generation or request_id.")
            }
            return .decide(
                groupId: action.groupId,
                actorId: actorId,
                generation: generation,
                requestId: requestId,
                allow: false
            )

        case .selectOption(let sourceEventId, let optionId, let note):
            let eventId = sourceEventId ?? action.targetItemId
            return .answer(
                groupId: action.groupId,
                sourceEventId: eventId,
                optionId: optionId,
                text: note
            )

        case .reply(let sourceEventId, let actorId, let text):
            if let sourceEventId, !sourceEventId.isEmpty {
                return .reply(groupId: action.groupId, eventId: sourceEventId, text: text)
            }
            let cleanedActor = actorId.trimmingCharacters(in: .whitespacesAndNewlines)
            return .send(groupId: action.groupId, to: cleanedActor.isEmpty ? [] : [cleanedActor], text: text)

        case .markRead:
            throw ClientCoreError.invalidResponse("markRead is executed directly, not queued.")
        }
    }

    public static func makeHostRecord(
        from view: RustHostSnapshot,
        fallbackPublicKey: String,
        deviceName: String
    ) -> HostRecord {
        let trimmedBase = view.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedRelay = view.relayUrl?.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedURL = URL(string: trimmedBase)
            ?? trimmedRelay.flatMap(URL.init(string:))
            ?? URL(string: "https://relay.invalid")!
        let fallbackName = URL(string: trimmedBase)?.host
            ?? trimmedRelay.flatMap(URL.init(string:))?.host
            ?? view.hostId
        return HostRecord(
            hostId: view.hostId,
            displayName: view.label.isEmpty ? fallbackName : view.label,
            baseURL: resolvedURL,
            hostPublicKey: fallbackPublicKey,
            deviceId: view.deviceId,
            deviceName: deviceName,
            scopes: view.scopes,
            allowedGroups: [],
            pairedAt: ISO8601DateParser.format(),
            lastSyncedAt: view.syncedAt.flatMap(ISO8601DateParser.parse),
            isDemo: false,
            isRevoked: view.status == .revoked,
            relayUrl: (trimmedRelay?.isEmpty == false) ? trimmedRelay : nil,
            e2eeFingerprint: view.e2eeFingerprint,
            transportMode: view.transportMode
        )
    }

    public static func makeNeedsYouSummary(
        hostId: String,
        from inbox: RustInboxSnapshot
    ) -> NeedsYouSummary {
        let hostEntries = inbox.entries.filter { $0.hostId == hostId }
        let hostGroups = inbox.groups.filter { $0.hostId == hostId }
        let items: [NeedsYouItem] = hostEntries.map { entry in
            var payloadObj: [String: JSONValue] = [:]
            if let eventId = entry.eventId {
                payloadObj["event_id"] = .string(eventId)
                payloadObj["source_event_id"] = .string(eventId)
            }
            if let generation = entry.approvalGeneration {
                payloadObj["generation"] = .string(generation)
            }
            if let requestId = entry.approvalRequestId {
                payloadObj["request_id"] = .string(requestId)
                payloadObj["interaction_kind"] = .string("permission")
            }
            if let qJSON = entry.questionJSON,
               let qData = qJSON.data(using: .utf8),
               let parsedQuestion = try? JSONDecoder().decode(JSONValue.self, from: qData)
            {
                payloadObj["question"] = parsedQuestion
            }
            return NeedsYouItem(
                hostId: entry.hostId,
                groupId: entry.groupId,
                actorId: entry.actorId,
                kind: entry.kind,
                since: entry.since,
                summary: entry.summary,
                actionPayload: .object(payloadObj),
                resolutionEventId: entry.isDone ? (entry.eventId ?? "resolved") : nil
            )
        }

        let groups = hostGroups.map {
            GroupNeedsYouCounts(
                groupId: $0.groupId,
                title: $0.title,
                unreadCount: $0.unreadCount,
                runningCount: $0.runningCount,
                needsYouCount: $0.needsYouCount
            )
        }

        let syncedAt = inbox.hosts.first(where: { $0.hostId == hostId })?.syncedAt
            ?? ISO8601DateParser.format()
        return NeedsYouSummary(
            hostId: hostId,
            generatedAt: syncedAt,
            totalCount: items.filter { !$0.isResolved && $0.kind.defaultBucket == .needsYou }.count,
            items: items,
            groups: groups
        )
    }

    public static func makeRefreshOutcomes(
        requestedHosts: [HostRecord],
        from inbox: RustInboxSnapshot
    ) -> [HostRefreshOutcome] {
        let viewById = Dictionary(uniqueKeysWithValues: inbox.hosts.map { ($0.hostId, $0) })
        return requestedHosts.map { host in
            guard let view = viewById[host.hostId] else {
                return HostRefreshOutcome(
                    hostId: host.hostId,
                    summary: nil,
                    connectionState: .offline(reason: L10n.t("error.host_not_in_core")),
                    error: .hostUnreachable(L10n.t("error.host_not_in_core"))
                )
            }
            let summary = makeNeedsYouSummary(hostId: host.hostId, from: inbox)
            switch view.status {
            case .online:
                return HostRefreshOutcome(
                    hostId: host.hostId,
                    summary: summary,
                    connectionState: .online,
                    transportMode: view.transportMode,
                    relayUrl: view.relayUrl,
                    e2eeFingerprint: view.e2eeFingerprint
                )
            case .offline:
                return HostRefreshOutcome(
                    hostId: host.hostId,
                    summary: summary,
                    connectionState: .offline(reason: L10n.t("error.offline_cached")),
                    error: nil,
                    transportMode: .offline,
                    relayUrl: view.relayUrl,
                    e2eeFingerprint: view.e2eeFingerprint
                )
            case .revoked:
                return HostRefreshOutcome(
                    hostId: host.hostId,
                    summary: nil,
                    connectionState: .revoked,
                    error: .unauthorizedRevoked,
                    transportMode: .offline,
                    relayUrl: view.relayUrl,
                    e2eeFingerprint: view.e2eeFingerprint
                )
            }
        }
    }
}
