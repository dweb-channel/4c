import Foundation

/// 统一的 `cccc://` 深链构造与解析（供配对链接、桌面小组件、灵动岛与主 App 共享）。
public enum CompanionDeepLink: Sendable, Equatable {
    case pair(rawURL: String)
    case item(hostId: String, groupId: String, itemId: String?)
    case inbox

    public static func itemURL(itemId: String, hostId: String = "", groupId: String = "") -> URL? {
        var components = URLComponents()
        components.scheme = "cccc"
        components.host = "item"
        var queryItems: [URLQueryItem] = []
        if !itemId.isEmpty {
            queryItems.append(URLQueryItem(name: "id", value: itemId))
        }
        if !hostId.isEmpty {
            queryItems.append(URLQueryItem(name: "host_id", value: hostId))
        }
        if !groupId.isEmpty {
            queryItems.append(URLQueryItem(name: "group_id", value: groupId))
        }
        components.queryItems = queryItems.isEmpty ? nil : queryItems
        return components.url
    }

    public static var inboxURL: URL {
        URL(string: "cccc://inbox")!
    }

    public static func parse(_ url: URL) -> CompanionDeepLink? {
        guard url.scheme?.lowercased() == "cccc" else { return nil }
        switch url.host?.lowercased() {
        case "pair":
            return .pair(rawURL: url.absoluteString)
        case "item":
            let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
            let map = Dictionary(
                items.compactMap { q -> (String, String)? in
                    guard let value = q.value, !value.isEmpty else { return nil }
                    return (q.name, value)
                },
                uniquingKeysWith: { _, latest in latest }
            )
            let itemId = map["id"]
            let hostId = map["host_id"] ?? ""
            let groupId = map["group_id"] ?? ""
            guard (itemId != nil && !(itemId?.isEmpty ?? true)) || (!hostId.isEmpty && !groupId.isEmpty) else {
                return .inbox
            }
            return .item(hostId: hostId, groupId: groupId, itemId: itemId)
        case "inbox":
            return .inbox
        default:
            return nil
        }
    }
}

/// 供 WidgetKit 桌面/锁屏小组件与 ActivityKit Live Activity 消费的轻量跨 Host 快照。
public struct CompanionWidgetSnapshot: Codable, Sendable, Equatable {
    public struct PreviewItem: Codable, Sendable, Equatable, Identifiable {
        public let id: String
        public let hostId: String
        public let groupId: String
        public let hostName: String
        public let groupTitle: String
        public let actorId: String
        public let kind: NeedsYouKind
        public let summary: String

        public init(
            id: String,
            hostId: String = "",
            groupId: String = "",
            hostName: String,
            groupTitle: String,
            actorId: String,
            kind: NeedsYouKind,
            summary: String
        ) {
            self.id = id
            self.hostId = hostId
            self.groupId = groupId
            self.hostName = hostName
            self.groupTitle = groupTitle
            self.actorId = actorId
            self.kind = kind
            self.summary = summary
        }

        private enum CodingKeys: String, CodingKey {
            case id, hostId, groupId, hostName, groupTitle, actorId, kind, summary
        }

        public init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            self.id = try container.decode(String.self, forKey: .id)
            self.hostId = try container.decodeIfPresent(String.self, forKey: .hostId) ?? ""
            self.groupId = try container.decodeIfPresent(String.self, forKey: .groupId) ?? ""
            self.hostName = try container.decode(String.self, forKey: .hostName)
            self.groupTitle = try container.decode(String.self, forKey: .groupTitle)
            self.actorId = try container.decode(String.self, forKey: .actorId)
            self.kind = try container.decode(NeedsYouKind.self, forKey: .kind)
            self.summary = try container.decode(String.self, forKey: .summary)
        }

        public var deepLinkURL: URL {
            CompanionDeepLink.itemURL(itemId: id, hostId: hostId, groupId: groupId)
                ?? CompanionDeepLink.inboxURL
        }
    }

    public let updatedAt: Date
    public let totalNeedsYouCount: Int
    public let waitingApprovalCount: Int
    public let waitingReplyCount: Int
    public let memberErrorCount: Int
    public let activeWorkingGroupsCount: Int
    public let onlineHostsCount: Int
    public let totalHostsCount: Int
    public let topItems: [PreviewItem]

    public init(
        updatedAt: Date = Date(),
        totalNeedsYouCount: Int,
        waitingApprovalCount: Int,
        waitingReplyCount: Int,
        memberErrorCount: Int,
        activeWorkingGroupsCount: Int,
        onlineHostsCount: Int,
        totalHostsCount: Int,
        topItems: [PreviewItem]
    ) {
        self.updatedAt = updatedAt
        self.totalNeedsYouCount = totalNeedsYouCount
        self.waitingApprovalCount = waitingApprovalCount
        self.waitingReplyCount = waitingReplyCount
        self.memberErrorCount = memberErrorCount
        self.activeWorkingGroupsCount = activeWorkingGroupsCount
        self.onlineHostsCount = onlineHostsCount
        self.totalHostsCount = totalHostsCount
        self.topItems = topItems
    }

    public static let placeholder = CompanionWidgetSnapshot(
        totalNeedsYouCount: 3,
        waitingApprovalCount: 1,
        waitingReplyCount: 1,
        memberErrorCount: 1,
        activeWorkingGroupsCount: 3,
        onlineHostsCount: 2,
        totalHostsCount: 2,
        topItems: [
            PreviewItem(
                id: "placeholder-1",
                hostName: "Mac Studio",
                groupTitle: "cccc-core",
                actorId: "release-bot",
                kind: .waitingApproval,
                summary: "Run cargo release dry-run & sign macOS artifact"
            ),
            PreviewItem(
                id: "placeholder-2",
                hostName: "Mac Studio",
                groupTitle: "mobile-companion",
                actorId: "architect",
                kind: .waitingReply,
                summary: "Choose push relay mode for iOS wake-only delivery"
            ),
        ]
    )
}

/// 通过 App Group 容器持久化小组件快照，避免扩展进程直接拉起完整状态机。
public enum SharedSnapshotBridge {
    private static let fileName = "widget_snapshot.json"

    public static func save(_ snapshot: CompanionWidgetSnapshot, directoryURL: URL? = nil) {
        let base = directoryURL ?? CompanionAppGroup.sharedDirectoryURL()
        let url = base.appendingPathComponent(fileName)
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        guard let data = try? encoder.encode(snapshot) else { return }
        try? FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        try? data.write(to: url, options: [.atomic])
    }

    public static func load(directoryURL: URL? = nil) -> CompanionWidgetSnapshot? {
        let base = directoryURL ?? CompanionAppGroup.sharedDirectoryURL()
        let url = base.appendingPathComponent(fileName)
        guard let data = try? Data(contentsOf: url) else { return nil }
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        return try? decoder.decode(CompanionWidgetSnapshot.self, from: data)
    }
}
