import Foundation

/// 单个 Host 的连接健康状态（单 Host 故障隔离，不阻塞其他 Host）。
public enum HostConnectionState: Codable, Sendable, Equatable {
    case online
    case syncing
    case offline(reason: String)
    case revoked

    public var isHealthy: Bool {
        switch self {
        case .online, .syncing: return true
        case .offline, .revoked: return false
        }
    }

    public var label: String {
        switch self {
        case .online: return "Connected"
        case .syncing: return "Syncing"
        case .offline: return "Offline"
        case .revoked: return "Revoked"
        }
    }
}

/// 已配对 Host 的本地元数据（bearer token 与 Ed25519 私钥仅存 Keychain，不落明文 JSON）。
public struct HostRecord: Codable, Sendable, Hashable, Identifiable {
    public let hostId: String
    public var displayName: String
    public var baseURL: URL
    public var hostPublicKey: String
    public var deviceId: String
    public var deviceName: String
    public var scopes: [DeviceScope]
    public var allowedGroups: [String]
    public var pairedAt: String
    public var lastSyncedAt: Date?
    public var isDemo: Bool
    public var isRevoked: Bool

    public init(
        hostId: String,
        displayName: String,
        baseURL: URL,
        hostPublicKey: String,
        deviceId: String,
        deviceName: String,
        scopes: [DeviceScope],
        allowedGroups: [String] = [],
        pairedAt: String = ISO8601DateParser.format(),
        lastSyncedAt: Date? = nil,
        isDemo: Bool = false,
        isRevoked: Bool = false
    ) {
        self.hostId = hostId
        self.displayName = displayName
        self.baseURL = baseURL
        self.hostPublicKey = hostPublicKey
        self.deviceId = deviceId
        self.deviceName = deviceName
        self.scopes = scopes
        self.allowedGroups = allowedGroups
        self.pairedAt = pairedAt
        self.lastSyncedAt = lastSyncedAt
        self.isDemo = isDemo
        self.isRevoked = isRevoked
    }

    public var id: String { hostId }

    public func hasScope(_ scope: DeviceScope) -> Bool {
        scopes.contains(scope)
    }
}

/// 跨 Host 聚合后的组摘要（同时支撑顶部筛选与 Working 分组展示）。
public struct GroupSummary: Codable, Sendable, Hashable, Identifiable {
    public let hostId: String
    public let hostName: String
    public let groupId: String
    public let title: String
    public let unreadCount: Int
    public let runningCount: Int
    public let needsYouCount: Int

    public init(
        hostId: String,
        hostName: String,
        groupId: String,
        title: String,
        unreadCount: Int,
        runningCount: Int,
        needsYouCount: Int
    ) {
        self.hostId = hostId
        self.hostName = hostName
        self.groupId = groupId
        self.title = title
        self.unreadCount = unreadCount
        self.runningCount = runningCount
        self.needsYouCount = needsYouCount
    }

    public var id: String { "\(hostId)::\(groupId)" }
}

/// 按需懒加载的群聊轻量消息条目（仅在用户打开详情展开上下文时拉取，首页绝不预拉）。
public struct ThreadMessage: Codable, Sendable, Hashable, Identifiable {
    public let id: String
    public let sender: String
    public let isUser: Bool
    public let text: String
    public let timestamp: String

    public init(
        id: String,
        sender: String,
        isUser: Bool,
        text: String,
        timestamp: String
    ) {
        self.id = id
        self.sender = sender
        self.isUser = isUser
        self.text = text
        self.timestamp = timestamp
    }

    public var date: Date? {
        ISO8601DateParser.parse(timestamp)
    }
}
