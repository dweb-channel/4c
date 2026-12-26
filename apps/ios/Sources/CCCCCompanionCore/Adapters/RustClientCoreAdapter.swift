import Foundation

#if canImport(CcccClientCoreBindings)
import CcccClientCoreBindings
#endif

// MARK: - Rust Core Bridge Abstraction

/// 与 `crates/cccc-client-core` 1:1 对应的平台无关快照结构，
/// 使 `RustClientCoreAdapter` 的映射、错误处理与桥接逻辑在有/无 `.xcframework` 环境下均可编译与测试。
public struct RustHostSnapshot: Sendable, Equatable {
    public enum Status: Sendable, Equatable {
        case online
        case offline
        case revoked
    }

    public let hostId: String
    public let baseUrl: String
    public let label: String
    public let deviceId: String
    public let scopes: [DeviceScope]
    public let status: Status
    public let transportMode: HostTransportMode
    public let relayUrl: String?
    public let e2eeFingerprint: String?
    public let syncedAt: String?

    public init(
        hostId: String,
        baseUrl: String,
        label: String,
        deviceId: String,
        scopes: [DeviceScope],
        status: Status,
        transportMode: HostTransportMode = .direct,
        relayUrl: String? = nil,
        e2eeFingerprint: String? = nil,
        syncedAt: String?
    ) {
        self.hostId = hostId
        self.baseUrl = baseUrl
        self.label = label
        self.deviceId = deviceId
        self.scopes = scopes
        self.status = status
        self.transportMode = transportMode
        self.relayUrl = relayUrl
        self.e2eeFingerprint = e2eeFingerprint
        self.syncedAt = syncedAt
    }
}

public struct RustInboxEntrySnapshot: Sendable, Equatable {
    public let key: String
    public let hostId: String
    public let groupId: String
    public let actorId: String
    public let kind: NeedsYouKind
    public let since: String
    public let summary: String
    public let eventId: String?
    public let approvalGeneration: String?
    public let approvalRequestId: String?
    public let questionJSON: String?
    public let isDone: Bool

    public init(
        key: String,
        hostId: String,
        groupId: String,
        actorId: String,
        kind: NeedsYouKind,
        since: String,
        summary: String,
        eventId: String? = nil,
        approvalGeneration: String? = nil,
        approvalRequestId: String? = nil,
        questionJSON: String? = nil,
        isDone: Bool = false
    ) {
        self.key = key
        self.hostId = hostId
        self.groupId = groupId
        self.actorId = actorId
        self.kind = kind
        self.since = since
        self.summary = summary
        self.eventId = eventId
        self.approvalGeneration = approvalGeneration
        self.approvalRequestId = approvalRequestId
        self.questionJSON = questionJSON
        self.isDone = isDone
    }
}

public struct RustGroupSnapshot: Sendable, Equatable {
    public let hostId: String
    public let groupId: String
    public let title: String
    public let unreadCount: Int
    public let runningCount: Int
    public let needsYouCount: Int

    public init(
        hostId: String,
        groupId: String,
        title: String,
        unreadCount: Int,
        runningCount: Int,
        needsYouCount: Int
    ) {
        self.hostId = hostId
        self.groupId = groupId
        self.title = title
        self.unreadCount = unreadCount
        self.runningCount = runningCount
        self.needsYouCount = needsYouCount
    }
}

public struct RustInboxSnapshot: Sendable, Equatable {
    public let hosts: [RustHostSnapshot]
    public let entries: [RustInboxEntrySnapshot]
    public let groups: [RustGroupSnapshot]

    public init(
        hosts: [RustHostSnapshot],
        entries: [RustInboxEntrySnapshot],
        groups: [RustGroupSnapshot]
    ) {
        self.hosts = hosts
        self.entries = entries
        self.groups = groups
    }
}

public enum RustActionCommand: Sendable, Equatable {
    case decide(groupId: String, actorId: String, generation: String, requestId: String, allow: Bool)
    case answer(groupId: String, sourceEventId: String, optionId: String?, text: String?)
    case reply(groupId: String, eventId: String, text: String)
    case send(groupId: String, to: [String], text: String)
}

/// Rust `cccc-client-core` 动作提交的精确投递状态（严格区分已送达 `.done`、离线排队 `.pending` 与被拒绝 `.failed`）。
public enum RustActionDeliveryState: String, Sendable, Equatable {
    case pending
    case done
    case failed
}

public struct RustActionSubmission: Sendable, Equatable {
    public let actionId: String
    public let state: RustActionDeliveryState
    public let errorCode: String?
    public let errorDetail: String?

    public init(
        actionId: String,
        state: RustActionDeliveryState,
        errorCode: String? = nil,
        errorDetail: String? = nil
    ) {
        self.actionId = actionId
        self.state = state
        self.errorCode = errorCode
        self.errorDetail = errorDetail
    }
}

/// Rust `cccc-client-core` 底层调用抽象，默认由 `LiveRustCoreBackend` 驱动真实 UniFFI 对象。
public protocol RustCoreBackend: Sendable {
    func hosts() throws -> [RustHostSnapshot]
    func inbox() throws -> RustInboxSnapshot
    func refresh() async throws -> RustInboxSnapshot
    func refreshHost(hostId: String) async throws
    func pair(baseUrl: String?, qrPayload: String, deviceName: String, label: String) async throws -> RustHostSnapshot
    func pairWithRelayToken(baseUrl: String?, qrPayload: String, deviceName: String, label: String, relayAuthToken: String?) async throws -> RustHostSnapshot
    func setHostRelay(hostId: String, relayUrl: String?, relayAuthToken: String?) async throws
    func submit(hostId: String, command: RustActionCommand, idempotencyKey: String?) async throws -> RustActionSubmission
    func syncMessages(hostId: String, groupId: String, limit: UInt32) async throws -> [ThreadMessage]
    func markRead(hostId: String, groupId: String, eventId: String) async throws
    func cancelReplyRequest(hostId: String, groupId: String, sourceEventId: String) async throws
    func removeHost(hostId: String) async throws
    func registerPush(hostId: String, platform: PushPlatform, pushToken: String, sandbox: Bool) async throws
    func pendingActions(hostId: String) throws -> [OfflineAction]
    func discardAction(hostId: String, actionId: String) throws -> Bool
    func startListening(onEvent: @escaping @Sendable () -> Void) -> Task<Void, Never>?
    func start() async throws
    func stop()
}

public extension RustCoreBackend {
    func pairWithRelayToken(
        baseUrl: String?,
        qrPayload: String,
        deviceName: String,
        label: String,
        relayAuthToken: String?
    ) async throws -> RustHostSnapshot {
        _ = relayAuthToken
        return try await pair(baseUrl: baseUrl, qrPayload: qrPayload, deviceName: deviceName, label: label)
    }

    func setHostRelay(hostId: String, relayUrl: String?, relayAuthToken: String?) async throws {
        _ = hostId
        _ = relayUrl
        _ = relayAuthToken
    }

    func pendingActions(hostId: String) throws -> [OfflineAction] { [] }
    func discardAction(hostId: String, actionId: String) throws -> Bool { false }
    func startListening(onEvent: @escaping @Sendable () -> Void) -> Task<Void, Never>? { nil }
    func cancelReplyRequest(hostId: String, groupId: String, sourceEventId: String) async throws {
        _ = hostId
        _ = groupId
        _ = sourceEventId
        throw ClientCoreError.serverRejected(
            statusCode: 501,
            code: "cancel_unsupported_in_core",
            message: L10n.t("error.dismiss_requires_update")
        )
    }
}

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
    private var liveEventHandler: (@Sendable () -> Void)?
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

    public func setOnLiveEvent(_ handler: (@Sendable () -> Void)?) async {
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
        let (previous, handler): (Task<Void, Never>?, (@Sendable () -> Void)?) = stateLock.withLock {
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

// MARK: - Live UniFFI Backend (Active When CcccClientCoreFFI.xcframework Is Present)

#if canImport(CcccClientCoreBindings)

/// 将 `KeychainSecretStore` 桥接为 UniFFI `SecureStore` 回调，
/// 严格区分「不存在（返回 nil）」与「锁屏/Keychain 错误（抛出 SecureStoreError.Failed）」。
private final class KeychainUniFFISecureStore: CcccClientCoreBindings.SecureStore, @unchecked Sendable {
    private let secretStore: any SecretStore

    init(secretStore: any SecretStore) {
        self.secretStore = secretStore
    }

    func load(name: String) throws -> Data? {
        do {
            return try secretStore.readSecretThrowing(account: name)
        } catch {
            throw CcccClientCoreBindings.SecureStoreError.Failed(detail: error.localizedDescription)
        }
    }

    func save(name: String, secret: Data) throws {
        do {
            try secretStore.writeSecret(secret, account: name)
        } catch {
            throw CcccClientCoreBindings.SecureStoreError.Failed(detail: error.localizedDescription)
        }
    }

    func delete(name: String) throws {
        do {
            try secretStore.deleteSecretThrowing(account: name)
        } catch {
            throw CcccClientCoreBindings.SecureStoreError.Failed(detail: error.localizedDescription)
        }
    }
}

/// 真实 `CcccClientCoreBindings.ClientCore` 驱动实现。
public final class LiveRustCoreBackend: RustCoreBackend, @unchecked Sendable {
    private let core: CcccClientCoreBindings.ClientCore

    public init(databasePath: String, secretStore: any SecretStore = KeychainSecretStore()) throws {
        let storeBridge = KeychainUniFFISecureStore(secretStore: secretStore)
        do {
            self.core = try CcccClientCoreBindings.ClientCore.open(
                databasePath: databasePath,
                secrets: storeBridge
            )
        } catch {
            throw Self.mapError(error)
        }
    }

    public func hosts() throws -> [RustHostSnapshot] {
        do {
            return try core.hosts().map(Self.mapHostView)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func inbox() throws -> RustInboxSnapshot {
        do {
            return Self.mapInbox(try core.inbox())
        } catch {
            throw Self.mapError(error)
        }
    }

    public func refresh() async throws -> RustInboxSnapshot {
        do {
            return Self.mapInbox(try await core.refresh())
        } catch {
            throw Self.mapError(error)
        }
    }

    public func refreshHost(hostId: String) async throws {
        do {
            try await core.refreshHost(hostId: hostId)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func pair(
        baseUrl: String?,
        qrPayload: String,
        deviceName: String,
        label: String
    ) async throws -> RustHostSnapshot {
        do {
            let view = try await core.pair(
                baseUrl: baseUrl,
                qrPayload: qrPayload,
                deviceName: deviceName,
                label: label
            )
            return Self.mapHostView(view)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func pairWithRelayToken(
        baseUrl: String?,
        qrPayload: String,
        deviceName: String,
        label: String,
        relayAuthToken: String?
    ) async throws -> RustHostSnapshot {
        do {
            let view = try await core.pairWithRelayToken(
                baseUrl: baseUrl,
                qrPayload: qrPayload,
                deviceName: deviceName,
                label: label,
                relayAuthToken: relayAuthToken
            )
            return Self.mapHostView(view)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func setHostRelay(
        hostId: String,
        relayUrl: String?,
        relayAuthToken: String?
    ) async throws {
        do {
            try await core.setHostRelay(
                hostId: hostId,
                relayUrl: relayUrl,
                relayAuthToken: relayAuthToken
            )
        } catch {
            throw Self.mapError(error)
        }
    }

    public func submit(
        hostId: String,
        command: RustActionCommand,
        idempotencyKey: String?
    ) async throws -> RustActionSubmission {
        let request: CcccClientCoreBindings.ActionRequest
        switch command {
        case .decide(let groupId, let actorId, let generation, let requestId, let allow):
            request = .decide(
                groupId: groupId,
                actorId: actorId,
                generation: generation,
                requestId: requestId,
                allow: allow
            )
        case .answer(let groupId, let sourceEventId, let optionId, let text):
            request = .answer(
                groupId: groupId,
                sourceEventId: sourceEventId,
                optionId: optionId,
                text: text
            )
        case .reply(let groupId, let eventId, let text):
            request = .reply(groupId: groupId, eventId: eventId, text: text)
        case .send(let groupId, let to, let text):
            request = .send(groupId: groupId, to: to, text: text)
        }

        do {
            let view = try await core.submit(
                hostId: hostId,
                request: request,
                idempotencyKey: idempotencyKey
            )
            let mappedState: RustActionDeliveryState
            switch view.state {
            case .pending: mappedState = .pending
            case .done: mappedState = .done
            case .failed: mappedState = .failed
            }
            return RustActionSubmission(
                actionId: view.actionId,
                state: mappedState,
                errorCode: view.errorCode,
                errorDetail: view.errorDetail
            )
        } catch {
            throw Self.mapError(error)
        }
    }

    public func syncMessages(hostId: String, groupId: String, limit: UInt32) async throws -> [ThreadMessage] {
        do {
            let messages = try await core.syncMessages(hostId: hostId, groupId: groupId, limit: limit)
            return messages.map { msg in
                ThreadMessage(
                    id: msg.eventId,
                    sender: msg.by,
                    isUser: msg.by == "user",
                    text: msg.text,
                    timestamp: msg.ts
                )
            }
        } catch {
            throw Self.mapError(error)
        }
    }

    public func markRead(hostId: String, groupId: String, eventId: String) async throws {
        do {
            try await core.markRead(hostId: hostId, groupId: groupId, eventId: eventId)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func cancelReplyRequest(hostId: String, groupId: String, sourceEventId: String) async throws {
        do {
            try await core.cancelReplyRequest(
                hostId: hostId,
                groupId: groupId,
                sourceEventId: sourceEventId
            )
        } catch {
            throw Self.mapError(error)
        }
    }

    public func removeHost(hostId: String) async throws {
        do {
            try await core.removeHost(hostId: hostId)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func registerPush(
        hostId: String,
        platform: PushPlatform,
        pushToken: String,
        sandbox: Bool
    ) async throws {
        let rustPlatform: CcccClientCoreBindings.PushPlatform
        switch platform {
        case .apns: rustPlatform = .apns
        case .fcm: rustPlatform = .fcm
        case .webPush: rustPlatform = .webPush
        }
        do {
            try await core.registerPush(
                hostId: hostId,
                platform: rustPlatform,
                pushToken: pushToken,
                sandbox: sandbox
            )
        } catch {
            throw Self.mapError(error)
        }
    }

    public func pendingActions(hostId: String) throws -> [OfflineAction] {
        do {
            return try core.actions(hostId: hostId)
                .filter { $0.state != .done }
                .map(Self.mapActionView)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func discardAction(hostId: String, actionId: String) throws -> Bool {
        do {
            return try core.discardAction(hostId: hostId, actionId: actionId)
        } catch {
            throw Self.mapError(error)
        }
    }

    public func startListening(onEvent: @escaping @Sendable () -> Void) -> Task<Void, Never>? {
        let listener = core.listen()
        return Task.detached(priority: .utility) {
            while !Task.isCancelled {
                guard (await listener.next()) != nil else {
                    break
                }
                if Task.isCancelled { break }
                onEvent()
            }
        }
    }

    public func start() async throws {
        do {
            try await core.start()
        } catch {
            throw Self.mapError(error)
        }
    }

    public func stop() {
        core.stop()
    }

    // MARK: - UniFFI Mapping Helpers

    private static func mapActionView(_ view: CcccClientCoreBindings.ActionView) -> OfflineAction {
        let groupId: String
        let payload: OfflineActionPayload
        switch view.request {
        case .decide(let gId, let actorId, let generation, let requestId, let allow):
            groupId = gId
            payload = allow
                ? .approve(
                    actorId: actorId,
                    approvalId: requestId,
                    generation: generation,
                    interactionKind: "permission",
                    sourceEventId: nil,
                    note: nil
                )
                : .deny(
                    actorId: actorId,
                    approvalId: requestId,
                    generation: generation,
                    interactionKind: "permission",
                    sourceEventId: nil,
                    reason: nil
                )
        case .answer(let gId, let sourceEventId, let optionId, let text):
            groupId = gId
            payload = .selectOption(
                sourceEventId: sourceEventId,
                optionId: optionId ?? "",
                note: text
            )
        case .reply(let gId, let eventId, let text):
            groupId = gId
            payload = .reply(sourceEventId: eventId, actorId: "assistant", text: text)
        case .send(let gId, let to, let text):
            groupId = gId
            payload = .reply(sourceEventId: nil, actorId: to.first ?? "assistant", text: text)
        }

        let status: OfflineActionStatus = (view.state == .failed) ? .failed : .pending
        let createdAt = ISO8601DateParser.parse(view.createdAt) ?? Date()
        return OfflineAction(
            idempotencyKey: view.actionId,
            hostId: view.hostId,
            groupId: groupId,
            targetItemId: "\(view.hostId)::\(groupId)::\(view.actionId)",
            payload: payload,
            createdAt: createdAt,
            attemptCount: 1,
            status: status,
            lastError: view.errorDetail ?? view.errorCode
        )
    }

    private static func mapHostView(_ view: CcccClientCoreBindings.HostView) -> RustHostSnapshot {
        let status: RustHostSnapshot.Status
        switch view.status {
        case .online: status = .online
        case .offline: status = .offline
        case .revoked: status = .revoked
        }
        let scopes: [DeviceScope] = view.scopes.map { scope in
            switch scope {
            case .read: return .read
            case .reply: return .reply
            case .approve: return .approve
            }
        }
        let transportMode: HostTransportMode
        switch view.transportMode {
        case .direct: transportMode = .direct
        case .relay: transportMode = .relay
        case .offline: transportMode = .offline
        }
        return RustHostSnapshot(
            hostId: view.hostId,
            baseUrl: view.baseUrl,
            label: view.label,
            deviceId: view.deviceId,
            scopes: scopes,
            status: status,
            transportMode: transportMode,
            relayUrl: view.relayUrl,
            e2eeFingerprint: view.e2eeFingerprint,
            syncedAt: view.syncedAt
        )
    }

    private static func mapInbox(_ inbox: CcccClientCoreBindings.Inbox) -> RustInboxSnapshot {
        let hosts = inbox.hosts.map(mapHostView)
        let entries = inbox.entries.map { entry -> RustInboxEntrySnapshot in
            let kind: NeedsYouKind
            switch entry.kind {
            case .waitingApproval: kind = .waitingApproval
            case .waitingReply: kind = .waitingReply
            case .memberError: kind = .memberError
            case .doneUnread: kind = .doneUnread
            }
            return RustInboxEntrySnapshot(
                key: entry.key,
                hostId: entry.hostId,
                groupId: entry.groupId,
                actorId: entry.actorId,
                kind: kind,
                since: entry.since,
                summary: entry.summary,
                eventId: entry.eventId,
                approvalGeneration: entry.approval?.generation,
                approvalRequestId: entry.approval?.requestId,
                questionJSON: entry.questionJson,
                isDone: entry.actionState == .done
            )
        }
        let groups = inbox.groups.map { group in
            RustGroupSnapshot(
                hostId: group.hostId,
                groupId: group.groupId,
                title: group.title,
                unreadCount: Int(group.unreadCount),
                runningCount: Int(group.runningCount),
                needsYouCount: Int(group.needsYouCount)
            )
        }
        return RustInboxSnapshot(hosts: hosts, entries: entries, groups: groups)
    }

    private static func mapError(_ error: any Error) -> ClientCoreError {
        guard let rustError = error as? CcccClientCoreBindings.ClientError else {
            return .hostUnreachable(error.localizedDescription)
        }
        switch rustError {
        case .InvalidInput(let detail):
            return detail.localizedCaseInsensitiveContains("expired")
                ? .pairingExpired
                : .invalidPairingPayload(detail)
        case .NotPaired:
            return .missingHostCredential("Host is not paired.")
        case .Revoked:
            return .unauthorizedRevoked
        case .Unavailable(let detail):
            return .hostUnreachable(detail)
        case .Busy(let code, let detail):
            return .serverRejected(statusCode: 503, code: code, message: detail)
        case .Rejected(let status, let code, let detail):
            return .serverRejected(statusCode: Int(status), code: code, message: detail)
        case .Conflict(let detail):
            return .conflict(detail)
        case .HostMismatch:
            return .hostMismatch
        case .SecureStorage(let detail):
            return .secureStorage(detail)
        case .Storage(let detail):
            return .invalidResponse(detail)
        }
    }
}
#endif
