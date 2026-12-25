import Foundation

/// 伴侣客户端可离线入队的幂等操作类型。
public enum OfflineActionPayload: Codable, Sendable, Hashable {
    case approve(
        actorId: String,
        approvalId: String?,
        generation: String?,
        interactionKind: String?,
        sourceEventId: String?,
        note: String?
    )
    case deny(
        actorId: String,
        approvalId: String?,
        generation: String?,
        interactionKind: String?,
        sourceEventId: String?,
        reason: String?
    )
    case selectOption(sourceEventId: String?, optionId: String, note: String?)
    case reply(sourceEventId: String?, actorId: String, text: String)
    case markRead(actorId: String, eventId: String?)

    public var actionName: String {
        switch self {
        case .approve: return "approve"
        case .deny: return "deny"
        case .selectOption: return "select_option"
        case .reply: return "reply"
        case .markRead: return "mark_read"
        }
    }

    public var requiredScope: DeviceScope {
        switch self {
        case .approve, .deny:
            return .approve
        case .selectOption, .reply:
            return .reply
        case .markRead:
            return .read
        }
    }
}

/// 离线动作的投递生命周期。
public enum OfflineActionStatus: String, Codable, Sendable, Hashable {
    case pending
    case sending
    case failed
}

/// 带全局唯一 `idempotencyKey` 的持久化离线操作。
public struct OfflineAction: Codable, Sendable, Hashable, Identifiable {
    public let idempotencyKey: String
    public let hostId: String
    public let groupId: String
    public let targetItemId: String
    public let payload: OfflineActionPayload
    public let createdAt: Date
    public var attemptCount: Int
    public var status: OfflineActionStatus
    public var lastError: String?

    public init(
        idempotencyKey: String = UUID().uuidString.lowercased(),
        hostId: String,
        groupId: String,
        targetItemId: String,
        payload: OfflineActionPayload,
        createdAt: Date = Date(),
        attemptCount: Int = 0,
        status: OfflineActionStatus = .pending,
        lastError: String? = nil
    ) {
        self.idempotencyKey = idempotencyKey
        self.hostId = hostId
        self.groupId = groupId
        self.targetItemId = targetItemId
        self.payload = payload
        self.createdAt = createdAt
        self.attemptCount = attemptCount
        self.status = status
        self.lastError = lastError
    }

    public var id: String { idempotencyKey }
}
