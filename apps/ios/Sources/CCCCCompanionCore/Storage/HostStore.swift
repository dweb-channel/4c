import Foundation

/// App Group 共享路径常量，供主 App、Notification Service Extension 与 Widget Extension 共同使用。
///
/// 优先从各自 Info.plist 的 `CCCCAppGroupId`（由 `Signing.xcconfig` / `Signing.local.xcconfig` 的
/// `$(CCCC_APP_GROUP_ID)` 展开）动态解析，彻底避免真机更换 Team/App Group 后三进程共享目录断联。
public enum CompanionAppGroup {
    public static let infoPlistAppGroupKey = "CCCCAppGroupId"
    public static let defaultIdentifier = "group.io.cccc.companion"

    public static var identifier: String {
        resolveIdentifier()
    }

    public static func resolveIdentifier(bundle: Bundle = .main) -> String {
        let raw = bundle.object(forInfoDictionaryKey: infoPlistAppGroupKey) as? String
        return sanitizeIdentifier(raw) ?? defaultIdentifier
    }

    public static func sanitizeIdentifier(_ raw: String?) -> String? {
        guard let trimmed = raw?.trimmingCharacters(in: .whitespacesAndNewlines),
              !trimmed.isEmpty,
              !trimmed.contains("$("),
              trimmed.hasPrefix("group.")
        else {
            return nil
        }
        return trimmed
    }

    public static func sharedDirectoryURL(
        fileManager: FileManager = .default,
        bundle: Bundle = .main
    ) -> URL {
        let groupId = resolveIdentifier(bundle: bundle)
        if let container = fileManager.containerURL(forSecurityApplicationGroupIdentifier: groupId) {
            try? fileManager.createDirectory(at: container, withIntermediateDirectories: true)
            return container
        }
        let appSupport = fileManager.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? fileManager.temporaryDirectory
        let fallback = appSupport.appendingPathComponent("CCCCCompanion", isDirectory: true)
        try? fileManager.createDirectory(at: fallback, withIntermediateDirectories: true)
        return fallback
    }
}

/// 持久化管理已配对的 Host 列表（非敏感元数据落盘 JSON；token 与私钥由 `DeviceIdentityStore` 隔离存 Keychain）。
public actor HostStore {
    private let fileURL: URL
    private let demoRetiredMarkerURL: URL
    private let encoder: JSONEncoder
    private let decoder: JSONDecoder

    public init(directoryURL: URL? = nil) {
        let base = directoryURL ?? CompanionAppGroup.sharedDirectoryURL()
        self.fileURL = base.appendingPathComponent("hosts.json")
        self.demoRetiredMarkerURL = base.appendingPathComponent(".demo_retired")
        self.encoder = JSONEncoder()
        self.encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        self.encoder.dateEncodingStrategy = .iso8601
        self.decoder = JSONDecoder()
        self.decoder.dateDecodingStrategy = .iso8601
    }

    public func loadHosts() -> [HostRecord] {
        guard let data = try? Data(contentsOf: fileURL),
              let records = try? decoder.decode([HostRecord].self, from: data)
        else {
            return []
        }
        return records
    }

    public func saveHosts(_ hosts: [HostRecord]) throws {
        try FileManager.default.createDirectory(
            at: fileURL.deletingLastPathComponent(),
            withIntermediateDirectories: true
        )
        let data = try encoder.encode(hosts)
        try data.write(to: fileURL, options: [.atomic])
    }

    public func upsert(_ host: HostRecord) throws -> [HostRecord] {
        var hosts = loadHosts()
        if let idx = hosts.firstIndex(where: { $0.hostId == host.hostId }) {
            hosts[idx] = host
        } else {
            hosts.append(host)
        }
        try saveHosts(hosts)
        return hosts
    }

    public func remove(hostId: String) throws -> [HostRecord] {
        var hosts = loadHosts()
        hosts.removeAll { $0.hostId == hostId }
        try saveHosts(hosts)
        return hosts
    }

    /// 记录用户已配对过真实 Host 或主动清空列表，冷启动不再重新种入 Demo 数据。
    public func hasRetiredDemoHosts() -> Bool {
        FileManager.default.fileExists(atPath: demoRetiredMarkerURL.path)
    }

    public func markDemoHostsRetired() {
        try? FileManager.default.createDirectory(
            at: demoRetiredMarkerURL.deletingLastPathComponent(),
            withIntermediateDirectories: true
        )
        try? Data("1".utf8).write(to: demoRetiredMarkerURL, options: [.atomic])
    }
}
