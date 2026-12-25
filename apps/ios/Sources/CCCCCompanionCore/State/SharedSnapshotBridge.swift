import Foundation

/// 供 WidgetKit 桌面/锁屏小组件与 ActivityKit Live Activity 消费的轻量跨 Host 快照。
public struct CompanionWidgetSnapshot: Codable, Sendable, Equatable {
    public struct PreviewItem: Codable, Sendable, Equatable, Identifiable {
        public let id: String
        public let hostName: String
        public let groupTitle: String
        public let actorId: String
        public let kind: NeedsYouKind
        public let summary: String

        public init(
            id: String,
            hostName: String,
            groupTitle: String,
            actorId: String,
            kind: NeedsYouKind,
            summary: String
        ) {
            self.id = id
            self.hostName = hostName
            self.groupTitle = groupTitle
            self.actorId = actorId
            self.kind = kind
            self.summary = summary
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
