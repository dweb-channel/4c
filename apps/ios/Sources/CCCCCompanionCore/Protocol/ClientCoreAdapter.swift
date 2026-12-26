import Foundation

/// 伴侣客户端底层传输错误模型（用于精确区分撤销、离线、权限不足与服务端拒绝）。
public enum ClientCoreError: Error, LocalizedError, Sendable, Equatable {
    case hostUnreachable(String)
    case unauthorizedRevoked
    case insufficientScope(DeviceScope)
    case invalidPairingPayload(String)
    case pairingExpired
    case invalidResponse(String)
    case serverRejected(statusCode: Int, code: String? = nil, message: String)
    case missingHostCredential(String)
    case conflict(String)
    case hostMismatch
    case secureStorage(String)

    public var errorDescription: String? {
        switch self {
        case .hostUnreachable(let detail):
            return L10n.f("error.host_unreachable", detail)
        case .unauthorizedRevoked:
            return L10n.t("error.unauthorized_revoked")
        case .insufficientScope(let scope):
            return L10n.f("error.insufficient_scope", scope.displayName)
        case .invalidPairingPayload(let reason):
            return L10n.f("error.invalid_pairing", reason)
        case .pairingExpired:
            return L10n.t("error.pairing_expired")
        case .invalidResponse(let detail):
            return L10n.f("error.invalid_response", detail)
        case .serverRejected(let statusCode, let code, let message):
            return Self.localizedServerRejection(statusCode: statusCode, code: code, message: message)
        case .missingHostCredential:
            return L10n.t("error.missing_credential")
        case .conflict(let detail):
            return L10n.f("error.conflict", detail)
        case .hostMismatch:
            return L10n.t("error.host_mismatch")
        case .secureStorage(let detail):
            return L10n.f("error.secure_storage", detail)
        }
    }

    /// 标记是否适合保留在离线队列中等待下次重连重放。
    public var isRetryableOffline: Bool {
        switch self {
        case .hostUnreachable:
            return true
        case .serverRejected(let statusCode, _, _):
            return statusCode >= 500 || statusCode == 408 || statusCode == 429
        case .unauthorizedRevoked, .insufficientScope, .invalidPairingPayload, .pairingExpired,
            .invalidResponse, .missingHostCredential, .conflict, .hostMismatch, .secureStorage:
            return false
        }
    }

    /// 归一化后的服务端业务错误码（优先读取结构化 `code`，旧版底层未透传时回退匹配已知后端文案特征）。
    public var normalizedServerCode: String? {
        guard case .serverRejected(let statusCode, let code, let message) = self else {
            return nil
        }
        if let raw = code?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(), !raw.isEmpty {
            return raw
        }
        let lower = message.lowercased()
        if lower.contains("cannot confirm the actor") || lower.contains("requester_unknown") {
            return "requester_unknown"
        }
        if lower.contains("was removed or added again") || lower.contains("requester_unavailable") {
            return "requester_unavailable"
        }
        if lower.contains("reply_request_closed")
            || lower.contains("already answered")
            || lower.contains("already cancelled")
            || lower.contains("request is closed")
        {
            return "reply_request_closed"
        }
        if lower.contains("came from another group") || lower.contains("unsupported_request_source") {
            return "unsupported_request_source"
        }
        if lower.contains("cannot be read reliably") || lower.contains("question_unavailable") {
            return "question_unavailable"
        }
        if lower.contains("receives text only") || lower.contains("attachments_unsupported") {
            return "attachments_unsupported"
        }
        if statusCode == 403 && lower.contains("scope") {
            return "scope_denied"
        }
        return nil
    }

    /// 提问方已变更或无法确认身份，无法直接答复，需引导用户废弃该请求。
    public var isStaleRequesterError: Bool {
        guard let code = normalizedServerCode else { return false }
        return code == "requester_unknown" || code == "requester_unavailable"
    }

    /// 该提问请求已在主机端完成答复或被关闭。
    public var isRequestAlreadyClosed: Bool {
        normalizedServerCode == "reply_request_closed"
    }

    /// 将已知后端内部错误码转换为三语自然人话，避免在 iOS 端直接弹出原始英文长句。
    public static func localizedServerRejection(
        statusCode: Int,
        code: String?,
        message: String,
        language: CompanionLanguage? = nil
    ) -> String {
        let probe = ClientCoreError.serverRejected(statusCode: statusCode, code: code, message: message)
        switch probe.normalizedServerCode {
        case "requester_unknown":
            return L10n.t("error.requester_unknown", language: language)
        case "requester_unavailable":
            return L10n.t("error.requester_unavailable", language: language)
        case "reply_request_closed":
            return L10n.t("error.reply_request_closed", language: language)
        case "unsupported_request_source":
            return L10n.t("error.unsupported_request_source", language: language)
        case "question_unavailable":
            return L10n.t("error.question_unavailable", language: language)
        case "attachments_unsupported":
            return L10n.t("error.attachments_unsupported", language: language)
        case "scope_denied":
            return L10n.t("error.scope_denied", language: language)
        case "cancel_unsupported_in_core":
            return L10n.t("error.dismiss_requires_update", language: language)
        default:
            let trimmed = message.trimmingCharacters(in: .whitespacesAndNewlines)
            return trimmed.isEmpty ? L10n.t("banner.action_rejected", language: language) : trimmed
        }
    }
}

/// 核心传输与状态聚合协议边界。
///
/// 当前内置 `LANHTTPClientAdapter` 与 `PreviewClientAdapter`；
/// 后续 Issue #23 (`crates/cccc-client-core`) 产出 UniFFI Swift 绑定后，
/// 只需提供一个实现此协议的 `UniFFIClientAdapter`，UI 与 `CompanionStore` 零重写。
public protocol ClientCoreAdapter: Sendable {
    /// 拉取指定 Host 的跨组轻量 `NeedsYouSummary`（绝不拉取完整逐字稿）。
    func fetchNeedsYou(host: HostRecord) async throws -> NeedsYouSummary

    /// 执行一条带 `idempotencyKey` 的审批/快选/回复/已读动作。
    func executeAction(
        _ action: OfflineAction,
        host: HostRecord
    ) async throws -> IdempotentActionReceipt

    /// 按需懒加载单群最近消息上下文（仅详情页主动展开时触发）。
    func fetchGroupContext(
        host: HostRecord,
        groupId: String,
        limit: Int
    ) async throws -> [ThreadMessage]

    /// 通过扫码配对载荷完成 Ed25519 密钥所有权证明与设备令牌兑换。
    func exchangePairing(
        payload: DevicePairingPayload,
        endpoint: URL,
        deviceName: String,
        identity: DeviceSigningIdentity
    ) async throws -> PairingExchangeResponse

    /// 在目标 Host 上撤销当前或指定伴侣设备。
    func revokeDevice(host: HostRecord, deviceId: String) async throws

    /// 向已配对 Host 注册 wake-only APNs 推送令牌。
    func registerPushToken(
        host: HostRecord,
        request: PushDeviceRegisterRequest
    ) async throws -> PushDeviceView

    /// 使用扫码配对载荷与可选覆盖地址完成配对（Rust 核心可直接解析二维码内 `base_url`）。
    func pairWithQR(
        payload: DevicePairingPayload,
        endpoint: URL?,
        hostDisplayName: String,
        deviceName: String,
        identityStore: DeviceIdentityStore
    ) async throws -> HostRecord

    /// 使用扫码配对载荷、可选覆盖地址与可选中转口令完成配对（支持纯中转配对）。
    func pairWithQR(
        payload: DevicePairingPayload,
        endpoint: URL?,
        hostDisplayName: String,
        deviceName: String,
        relayAuthToken: String?,
        identityStore: DeviceIdentityStore
    ) async throws -> HostRecord

    /// 更新或清空指定 Host 的加密中转地址及可选访问口令。
    func setHostRelay(
        host: HostRecord,
        relayUrl: String?,
        relayAuthToken: String?
    ) async throws

    /// 将指定群组标记已读至 `eventId`（幂等安全，不入离线重放队列）。
    func markRead(
        host: HostRecord,
        groupId: String,
        eventId: String
    ) async throws

    /// 废弃/关闭指定待回复请求（幂等安全，不入离线重放队列）。
    func cancelReplyRequest(
        host: HostRecord,
        groupId: String,
        sourceEventId: String
    ) async throws

    /// 若底层核心（如 Rust `cccc-client-core`）自有 SQLite 持久化 Host 列表，返回其托管记录。
    func loadManagedHosts() async -> [HostRecord]?

    /// 若底层核心原生支持跨 Host 并发刷新与校时，返回聚合结果；返回 `nil` 时由上层逐 Host 并发拉取。
    func refreshManagedHosts(_ hosts: [HostRecord]) async -> [HostRefreshOutcome]?

    /// 底层核心是否自行持久化与重放离线队列（Rust 核心为 `true`，纯 HTTP 适配器为 `false`）。
    var managesOfflineQueue: Bool { get }

    /// 底层核心是否为每个 Host 独立生成 Ed25519 设备密钥（Rust 核心为 `true`）。
    var usesPerHostDeviceKeys: Bool { get }

    /// 若底层核心自行管理离线队列，返回其真实待发送/失败动作列表作为唯一真值。
    func loadManagedPendingActions(for hosts: [HostRecord]) async -> [OfflineAction]?

    /// 在底层核心中撤销/丢弃指定离线动作。
    func discardManagedAction(hostId: String, actionId: String) async -> Bool

    /// 从底层本地 SQLite 缓存无阻塞读取当前最新快照（用于 SSE 事件回流即时重投影）。
    func cachedRefreshOutcomes(for hosts: [HostRecord]) async -> [HostRefreshOutcome]?

    /// 注册底层实时事件流（如 Rust `core.listen()`）更新回调。
    func setOnLiveEvent(_ handler: (@Sendable () -> Void)?) async

    /// 启动/停止底层长连接同步（Rust 核心 SSE 实时流；纯 HTTP 适配器为空操作）。
    func startLiveSync() async
    func stopLiveSync() async
}

public extension ClientCoreAdapter {
    func pairWithQR(
        payload: DevicePairingPayload,
        endpoint: URL?,
        hostDisplayName: String,
        deviceName: String,
        identityStore: DeviceIdentityStore
    ) async throws -> HostRecord {
        guard let resolvedEndpoint = endpoint ?? payload.baseURL else {
            throw ClientCoreError.invalidPairingPayload("Missing host address in QR payload.")
        }
        let identity = try identityStore.loadOrCreateIdentity()
        let response = try await exchangePairing(
            payload: payload,
            endpoint: resolvedEndpoint,
            deviceName: deviceName,
            identity: identity
        )
        if !response.deviceToken.isEmpty {
            try identityStore.saveDeviceToken(response.deviceToken, for: response.hostId)
        }
        let cleanName = hostDisplayName.trimmingCharacters(in: .whitespacesAndNewlines)
        return HostRecord(
            hostId: response.hostId,
            displayName: cleanName.isEmpty ? (payload.hostLabel ?? resolvedEndpoint.host ?? response.hostId) : cleanName,
            baseURL: resolvedEndpoint,
            hostPublicKey: payload.hostPublicKey,
            deviceId: response.device.deviceId,
            deviceName: response.device.deviceName,
            scopes: response.device.scopes,
            allowedGroups: response.device.allowedGroups,
            pairedAt: response.device.pairedAt,
            lastSyncedAt: Date(),
            isDemo: false,
            isRevoked: false
        )
    }

    func pairWithQR(
        payload: DevicePairingPayload,
        endpoint: URL?,
        hostDisplayName: String,
        deviceName: String,
        relayAuthToken: String?,
        identityStore: DeviceIdentityStore
    ) async throws -> HostRecord {
        _ = relayAuthToken
        return try await pairWithQR(
            payload: payload,
            endpoint: endpoint,
            hostDisplayName: hostDisplayName,
            deviceName: deviceName,
            identityStore: identityStore
        )
    }

    func setHostRelay(host: HostRecord, relayUrl: String?, relayAuthToken: String?) async throws {
        _ = host
        _ = relayUrl
        _ = relayAuthToken
    }

    func markRead(host: HostRecord, groupId: String, eventId: String) async throws {
        let action = OfflineAction(
            hostId: host.hostId,
            groupId: groupId,
            targetItemId: "\(host.hostId)::\(groupId)::\(eventId)",
            payload: .markRead(actorId: "user", eventId: eventId)
        )
        _ = try await executeAction(action, host: host)
    }

    func cancelReplyRequest(host: HostRecord, groupId: String, sourceEventId: String) async throws {
        _ = host
        _ = groupId
        _ = sourceEventId
        throw ClientCoreError.serverRejected(
            statusCode: 501,
            code: "cancel_unsupported_in_core",
            message: L10n.t("error.dismiss_requires_update")
        )
    }

    var managesOfflineQueue: Bool { false }
    var usesPerHostDeviceKeys: Bool { false }
    func loadManagedPendingActions(for hosts: [HostRecord]) async -> [OfflineAction]? { nil }
    func discardManagedAction(hostId: String, actionId: String) async -> Bool { false }
    func cachedRefreshOutcomes(for hosts: [HostRecord]) async -> [HostRefreshOutcome]? { nil }
    func setOnLiveEvent(_ handler: (@Sendable () -> Void)?) async {}
    func loadManagedHosts() async -> [HostRecord]? { nil }
    func refreshManagedHosts(_ hosts: [HostRecord]) async -> [HostRefreshOutcome]? { nil }
    func startLiveSync() async {}
    func stopLiveSync() async {}
}

/// 单个 Host 刷新结果，确保多 Host 并发刷新时单点故障彼此完全隔离。
public struct HostRefreshOutcome: Sendable {
    public let hostId: String
    public let summary: NeedsYouSummary?
    public let connectionState: HostConnectionState
    public let error: ClientCoreError?
    public let transportMode: HostTransportMode?
    public let relayUrl: String?
    public let e2eeFingerprint: String?

    public init(
        hostId: String,
        summary: NeedsYouSummary?,
        connectionState: HostConnectionState,
        error: ClientCoreError? = nil,
        transportMode: HostTransportMode? = nil,
        relayUrl: String? = nil,
        e2eeFingerprint: String? = nil
    ) {
        self.hostId = hostId
        self.summary = summary
        self.connectionState = connectionState
        self.error = error
        self.transportMode = transportMode
        self.relayUrl = relayUrl
        self.e2eeFingerprint = e2eeFingerprint
    }
}
