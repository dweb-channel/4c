import Foundation

/// 伴侣客户端底层传输错误模型（用于精确区分撤销、离线、权限不足与服务端拒绝）。
public enum ClientCoreError: Error, LocalizedError, Sendable, Equatable {
    case hostUnreachable(String)
    case unauthorizedRevoked
    case insufficientScope(DeviceScope)
    case invalidPairingPayload(String)
    case pairingExpired
    case invalidResponse(String)
    case serverRejected(statusCode: Int, message: String)
    case missingHostCredential(String)

    public var errorDescription: String? {
        switch self {
        case .hostUnreachable(let detail):
            return "Host unreachable: \(detail)"
        case .unauthorizedRevoked:
            return "Device access was revoked on this host."
        case .insufficientScope(let scope):
            return "This device does not have '\(scope.rawValue)' permission on this host."
        case .invalidPairingPayload(let reason):
            return "Invalid pairing code: \(reason)"
        case .pairingExpired:
            return "This pairing code has expired. Generate a new QR code on your host."
        case .invalidResponse(let detail):
            return "Unexpected host response: \(detail)"
        case .serverRejected(_, let message):
            return message
        case .missingHostCredential:
            return "Missing device credential in Keychain. Pair this host again."
        }
    }

    /// 标记是否适合保留在离线队列中等待下次重连重放。
    public var isRetryableOffline: Bool {
        switch self {
        case .hostUnreachable:
            return true
        case .serverRejected(let statusCode, _):
            return statusCode >= 500 || statusCode == 408 || statusCode == 429
        case .unauthorizedRevoked, .insufficientScope, .invalidPairingPayload, .pairingExpired,
            .invalidResponse, .missingHostCredential:
            return false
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
}

/// 单个 Host 刷新结果，确保多 Host 并发刷新时单点故障彼此完全隔离。
public struct HostRefreshOutcome: Sendable {
    public let hostId: String
    public let summary: NeedsYouSummary?
    public let connectionState: HostConnectionState
    public let error: ClientCoreError?

    public init(
        hostId: String,
        summary: NeedsYouSummary?,
        connectionState: HostConnectionState,
        error: ClientCoreError? = nil
    ) {
        self.hostId = hostId
        self.summary = summary
        self.connectionState = connectionState
        self.error = error
    }
}
