import Foundation

/// 单个 Host 当前实际生效的传输通道（与 Rust `cccc-client-core` `TransportMode` 1:1 对齐）。
public enum HostTransportMode: String, Codable, Sendable, Hashable {
    case direct
    case relay
    case offline

    public var displayLabel: String {
        switch self {
        case .direct: return L10n.t("transport.direct")
        case .relay: return L10n.t("transport.relay")
        case .offline: return L10n.t("transport.offline")
        }
    }
}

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
        case .online: return L10n.t("connection.connected")
        case .syncing: return L10n.t("connection.syncing")
        case .offline: return L10n.t("connection.offline")
        case .revoked: return L10n.t("connection.revoked")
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
    public var relayUrl: String?
    public var e2eeFingerprint: String?
    public var transportMode: HostTransportMode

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
        isRevoked: Bool = false,
        relayUrl: String? = nil,
        e2eeFingerprint: String? = nil,
        transportMode: HostTransportMode = .direct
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
        self.relayUrl = relayUrl
        self.e2eeFingerprint = e2eeFingerprint
        self.transportMode = transportMode
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.hostId = try container.decode(String.self, forKey: .hostId)
        self.displayName = try container.decode(String.self, forKey: .displayName)
        self.baseURL = try container.decode(URL.self, forKey: .baseURL)
        self.hostPublicKey = try container.decode(String.self, forKey: .hostPublicKey)
        self.deviceId = try container.decode(String.self, forKey: .deviceId)
        self.deviceName = try container.decode(String.self, forKey: .deviceName)
        self.scopes = try container.decode([DeviceScope].self, forKey: .scopes)
        self.allowedGroups = try container.decodeIfPresent([String].self, forKey: .allowedGroups) ?? []
        self.pairedAt = try container.decodeIfPresent(String.self, forKey: .pairedAt)
            ?? ISO8601DateParser.format()
        self.lastSyncedAt = try container.decodeIfPresent(Date.self, forKey: .lastSyncedAt)
        self.isDemo = try container.decodeIfPresent(Bool.self, forKey: .isDemo) ?? false
        self.isRevoked = try container.decodeIfPresent(Bool.self, forKey: .isRevoked) ?? false
        self.relayUrl = try container.decodeIfPresent(String.self, forKey: .relayUrl)
        self.e2eeFingerprint = try container.decodeIfPresent(String.self, forKey: .e2eeFingerprint)
        self.transportMode = try container.decodeIfPresent(HostTransportMode.self, forKey: .transportMode) ?? .direct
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
