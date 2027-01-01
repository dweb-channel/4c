import Foundation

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
    func cachedMessages(hostId: String, groupId: String, limit: UInt32) throws -> [ThreadMessage]
    func markRead(hostId: String, groupId: String, eventId: String) async throws
    func cancelReplyRequest(hostId: String, groupId: String, sourceEventId: String) async throws
    func removeHost(hostId: String) async throws
    func registerPush(hostId: String, platform: PushPlatform, pushToken: String, sandbox: Bool) async throws
    func pendingActions(hostId: String) throws -> [OfflineAction]
    func discardAction(hostId: String, actionId: String) throws -> Bool
    func startListening(onEvent: @escaping @Sendable (CompanionLiveChange) -> Void) -> Task<Void, Never>?
    func start() async throws
    func stop()
}

public extension RustCoreBackend {
    func cachedMessages(hostId: String, groupId: String, limit: UInt32) throws -> [ThreadMessage] { [] }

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
    func startListening(onEvent: @escaping @Sendable (CompanionLiveChange) -> Void) -> Task<Void, Never>? { nil }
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
